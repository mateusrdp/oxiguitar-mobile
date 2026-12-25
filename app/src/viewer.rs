// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side: the open file, what is in sight and the tiles it needs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, PoisonError};

use oxiguitar_display::Rect;
use slint::{ComponentHandle, Image, VecModel};

use crate::canvas::{Sheets, TILE};
use crate::document::{Document, Reader};
use crate::page::{self, Ask, Tell};
use crate::ui::{AppWindow, Tile};

/// Logical pixels per point at 100 %: a phone is held closer than a desktop's
/// screen, so less than the desktop's 4/3.
const PX_PER_PT: f32 = 1.0;
/// How far a pinch can go.
const ZOOM: std::ops::RangeInclusive<f32> = 0.4..=4.0;

/// Where the program is, and what only its system can do.
pub struct Place {
    /// The app's own folder, with the plugins in its `plugins`.
    pub data: PathBuf,
    /// Its folder for what can be made again.
    pub cache: PathBuf,
    /// Asks the user for a file, which comes back through [`opened`].
    pub pick: Box<dyn Fn()>,
}

/// A file's name and contents, or a sentence saying why there are none.
type Given = Result<(String, Vec<u8>), String>;

/// The file given to the app that the window hasn't taken yet: another app can
/// start this one with a file before there is a window. The newest wins.
static GIVEN: Mutex<Option<Given>> = Mutex::new(None);

fn given() -> std::sync::MutexGuard<'static, Option<Given>> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The user chose a file: its name and contents, or a sentence saying why it
/// can't be read. Any thread may say so, at any time.
pub fn opened(file: Result<(String, Vec<u8>), String>) {
    *given() = Some(file);
    on_window(take_given);
}

struct State {
    data: PathBuf,
    cache: PathBuf,
    document: Option<Document>,
    sheets: Sheets,
    page: Sender<Ask>,
    /// The newest engraving asked for, and the one `sheets` is.
    asked: u64,
    made: u64,
    zoom: f32,
    /// The width the page was last asked at, in logical pixels.
    width: f32,
    /// Pixels per point the tiles are drawn at.
    scale: f32,
    /// How far down the page the view was when the newest engraving was asked
    /// for, as a part of its height.
    keep: f32,
    /// The tiles there are, in the order of `shown`, which the window draws.
    tiles: Vec<(u32, u32)>,
    shown: Rc<VecModel<Tile>>,
    /// The tiles asked for that haven't come.
    missing: Vec<(u32, u32)>,
    /// The newest file being opened: an older one that takes longer to read
    /// doesn't replace it.
    opening: u64,
}

type Shared = Rc<RefCell<State>>;

thread_local! {
    /// The window and its state, for what other threads tell it.
    static HERE: RefCell<Option<(Shared, slint::Weak<AppWindow>)>> = const { RefCell::new(None) };
}

/// Runs `f` on the window's thread, if there is a window.
fn on_window(f: impl FnOnce(&Shared, &AppWindow) + Send + 'static) {
    // It fails only while no window's loop runs, when there is nobody to tell.
    let _ = slint::invoke_from_event_loop(move || {
        let here = HERE.with_borrow(Clone::clone);
        if let Some((state, ui)) = here
            && let Some(ui) = ui.upgrade()
        {
            f(&state, &ui);
        }
    });
}

/// Runs the window until it closes. The system's crate has set Slint up.
pub fn run(place: Place) -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(State {
        data: place.data,
        cache: place.cache,
        document: None,
        sheets: Sheets::default(),
        page: page::start(|t| on_window(move |s, ui| page_told(s, ui, t))),
        asked: 0,
        made: 0,
        zoom: 1.0,
        width: 0.0,
        scale: 1.0,
        keep: 0.0,
        tiles: Vec::new(),
        shown: Rc::default(),
        missing: Vec::new(),
        opening: 0,
    }));
    ui.set_tiles(state.borrow().shown.clone().into());
    HERE.set(Some((state.clone(), ui.as_weak())));

    ui.on_open(place.pick);
    ui.on_view_changed(with(&state, &ui, ask_tiles));
    ui.on_resized(with(&state, &ui, |s, ui| {
        if ui.get_view_width() == s.borrow().width {
            // Taller or shorter only: the same page, more or less of it.
            ask_tiles(s, ui);
        } else {
            engrave(s, ui);
        }
    }));
    ui.on_pinched(with(&state, &ui, |s, ui| {
        {
            let mut s = s.borrow_mut();
            s.zoom = (s.zoom * ui.get_live()).clamp(*ZOOM.start(), *ZOOM.end());
        }
        engrave(s, ui);
    }));
    take_given(&state, &ui);
    let ran = ui.run();
    HERE.set(None);
    ran
}

/// A callback over the window and its state.
fn with(
    state: &Shared,
    ui: &AppWindow,
    f: impl Fn(&Shared, &AppWindow) + 'static,
) -> impl Fn() + 'static {
    let (state, ui) = (state.clone(), ui.as_weak());
    move || {
        if let Some(ui) = ui.upgrade() {
            f(&state, &ui);
        }
    }
}

/// Opens the file the app was given, if there is one.
fn take_given(state: &Shared, ui: &AppWindow) {
    match given().take() {
        Some(Ok((name, bytes))) => {
            ui.set_message(slint::format!("Opening {name}…"));
            read(&mut state.borrow_mut(), name, bytes);
        }
        Some(Err(why)) => ui.set_message(why.into()),
        None => {}
    }
}

/// Reads a file on a thread of its own: a long song takes a while, and the
/// first one also looks for the plugins.
fn read(s: &mut State, name: String, bytes: Vec<u8>) {
    s.opening += 1;
    let (opening, data, cache) = (s.opening, s.data.clone(), s.cache.clone());
    std::thread::Builder::new()
        .name("read".into())
        .spawn(move || {
            let read = Reader::new(&data, &cache).read(&name, &bytes);
            on_window(move |s, ui| {
                if s.borrow().opening == opening {
                    show(s, ui, read);
                }
            });
        })
        .expect("the system makes threads");
}

/// Shows the file that was read, or why it wasn't. What was open stays open
/// then.
fn show(state: &Shared, ui: &AppWindow, read: Result<Document, String>) {
    let document = match read {
        Ok(document) => document,
        Err(why) => {
            eprintln!("not opened: {why}");
            ui.set_message(why.into());
            return;
        }
    };
    eprintln!(
        "opened {}: {} tracks, {} bars",
        document.name,
        document.score.tracks.len(),
        document.score.bar_count()
    );
    ui.set_message("".into());
    ui.set_document(document.title().into());
    ui.set_has_document(true);
    state.borrow_mut().document = Some(document);
    ui.set_view_y(0.0);
    engrave(state, ui);
}

/// Has the page engraved for the view's width and the zoom.
fn engrave(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    let width = ui.get_view_width();
    let Some(document) = &s.document else { return };
    if width <= 0.0 {
        return;
    }
    let score = document.score.clone();
    s.width = width;
    s.keep = part_above(ui.get_view_y(), ui.get_canvas_height() * ui.get_live());
    s.asked += 1;
    // It fails only once the page's thread has ended, with the app.
    let _ = s.page.send(Ask::Engrave {
        id: s.asked,
        score,
        width: width / (PX_PER_PT * s.zoom),
    });
}

/// How much of a page `height` tall is above a view scrolled to `view_y`,
/// which is negative.
fn part_above(view_y: f32, height: f32) -> f32 {
    if height > 0.0 { -view_y / height } else { 0.0 }
}

/// Asks for the tiles in sight and just beyond that aren't there, and lets go
/// of those far away.
fn ask_tiles(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    let px = PX_PER_PT * s.zoom * ui.get_live();
    let view = Rect::new(
        -ui.get_view_x() / px,
        -ui.get_view_y() / px,
        ui.get_view_width() / px,
        ui.get_view_height() / px,
    );
    let (near, far) = Sheets::around(view);
    let scale = s.scale;
    // From the end, so that what is left to look at keeps its place.
    for i in (0..s.tiles.len()).rev() {
        let (c, r) = s.tiles[i];
        if !Sheets::tile_rect(c, r, scale).intersects(&far) {
            s.tiles.remove(i);
            s.shown.remove(i);
        }
    }
    let mut missing = s.sheets.tiles_for(near, scale);
    missing.retain(|t| !s.tiles.contains(t));
    // Every pixel scrolled comes here: the same tiles aren't asked for twice.
    if missing.is_empty() || missing.iter().all(|t| s.missing.contains(t)) {
        return;
    }
    s.missing.clone_from(&missing);
    let _ = s.page.send(Ask::Tiles {
        id: s.made,
        scale,
        tiles: missing,
    });
}

fn page_told(state: &Shared, ui: &AppWindow, told: Tell) {
    match told {
        Tell::Engraved { id, sheets } => {
            let keep = {
                let mut s = state.borrow_mut();
                if id != s.asked {
                    return;
                }
                let px = PX_PER_PT * s.zoom;
                let (width, height) = sheets.size();
                s.made = id;
                s.scale = px * ui.window().scale_factor();
                s.sheets = sheets;
                s.tiles.clear();
                s.shown.clear();
                s.missing.clear();
                ui.set_live(1.0);
                ui.set_canvas_width(width * px);
                ui.set_canvas_height(height * px);
                s.keep
            };
            // These call `view-changed`, so the state has to be free.
            ui.set_view_x(0.0);
            ui.set_view_y(-keep * ui.get_canvas_height());
            ask_tiles(state, ui);
        }
        Tell::Tile { id, at, pixels } => {
            let mut s = state.borrow_mut();
            if id != s.made || s.tiles.contains(&at) {
                return;
            }
            let size = TILE as f32 / ui.window().scale_factor();
            s.missing.retain(|t| *t != at);
            s.tiles.push(at);
            // One more at the end: the others keep their pictures in the
            // graphics memory.
            s.shown.push(Tile {
                x: at.0 as f32 * size,
                y: at.1 as f32 * size,
                size,
                image: Image::from_rgba8_premultiplied(pixels),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_zoom_keeps_the_place_in_the_song() {
        // Halfway down a page 2000 tall, then halfway down the next one.
        let keep = part_above(-1000.0, 2000.0);
        assert_eq!(-keep * 3000.0, -1500.0);
        // Nothing open yet.
        assert_eq!(part_above(0.0, 0.0), 0.0);
    }

    #[test]
    fn a_file_given_before_the_window_waits_for_it() {
        opened(Ok(("first.gp".into(), vec![1])));
        opened(Ok(("second.gp".into(), vec![2])));
        assert_eq!(given().take(), Some(Ok(("second.gp".into(), vec![2]))));
        assert_eq!(given().take(), None);
    }
}
