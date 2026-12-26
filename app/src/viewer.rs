// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side: the open file, what is in sight and the tiles it needs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use oxiguitar_display::Rect;
use oxiguitar_host::SharedSettings;
use oxiguitar_layout::Hits;
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel};

use crate::canvas::{Sheets, TILE};
use crate::document::{Document, Reader};
use crate::kept::{self, View};
use crate::page::{self, Ask, Shape, Tell};
use crate::place::{self, Place};
use crate::ui::{AppWindow, Panel, Paper, Tile};

/// Logical pixels per point of the vertical layout at 100 %: a phone is held closer than a desktop's
/// screen, so less than the desktop's 4/3.
const PX_PER_PT: f32 = 1.0;
/// How far a pinch can go.
const ZOOM: std::ops::RangeInclusive<f32> = 0.4..=4.0;

/// Where the program is, and what only its system can do.
pub struct System {
    /// The app's own folder, with the plugins in its `plugins`.
    pub data: PathBuf,
    /// Its folder for what can be made again.
    pub cache: PathBuf,
    /// Asks the user for a file, which comes back through [`opened`].
    pub pick: Box<dyn Fn()>,
    /// Something is open over the page (`true`) or no longer is: until then
    /// the system's Back is for the app, which hears it through [`back`].
    pub covered: Box<dyn Fn(bool)>,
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

/// The system's Back was used while something was open over the page.
pub fn back() {
    on_window(|_, ui| ui.set_panel(Panel::None));
}

/// Reads a file, given its name and contents.
pub(crate) type Read = Arc<dyn Fn(&str, &[u8]) -> Result<Document, String> + Send + Sync>;

struct State {
    read: Read,
    settings: SharedSettings,
    view: View,
    document: Option<Document>,
    /// The track on the page.
    track: usize,
    page: Sender<Ask>,
    /// The newest engraving asked for: its number and what it is of.
    asked: (u64, Option<Of>),
    /// The one there is, by number, and where everything is on it.
    made: u64,
    sheets: Sheets,
    hits: Hits,
    /// The view's size when the tiles were last laid out, in logical pixels.
    size: (f32, f32),
    /// What the view goes to when the newest engraving comes.
    place: Place,
    /// How far down that was, as last drawn: while the view is still there,
    /// the place is the one it was brought to, not the first bar of the line
    /// that holds it now. So a layout and back again is the same place.
    kept_y: f32,
    /// Counts what makes every tile useless: another scale, theme or page.
    drawing: u64,
    /// Pixels per point the tiles are drawn at.
    scale: f32,
    /// The tiles there are, in the order of `shown`, which the window draws.
    tiles: Vec<(u32, u32)>,
    shown: Rc<VecModel<Tile>>,
    /// The tiles asked for that haven't come.
    missing: Vec<(u32, u32)>,
    /// The newest file being opened: an older one that takes longer to read
    /// doesn't replace it.
    opening: u64,
}

/// What an engraving is of: the same again needs no engraving.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Of {
    /// The opened file ([`State::opening`]).
    file: u64,
    track: usize,
    shape: Shape,
}

impl State {
    fn zoom(&mut self) -> &mut f32 {
        if self.view.pages {
            &mut self.view.pages_zoom
        } else {
            &mut self.view.zoom
        }
    }

    /// Logical pixels per point, without a pinch under way, in a view this
    /// wide.
    fn px(&self, width: f32) -> f32 {
        if self.view.pages {
            self.view.pages_zoom * width / page::paper_width()
        } else {
            self.view.zoom * PX_PER_PT
        }
    }

    /// Whether the newest engraving asked for is there.
    fn is_made(&self) -> bool {
        self.made == self.asked.0
    }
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
pub fn run(system: System) -> Result<(), slint::PlatformError> {
    let settings = kept::settings(&system.data);
    let (data, cache) = (system.data.clone(), system.cache.clone());
    // The first file also looks for the plugins.
    let read =
        Arc::new(move |name: &str, bytes: &[u8]| Reader::new(&data, &cache).read(name, bytes));
    let ui = window(system, settings, read)?;
    let ran = ui.run();
    HERE.set(None);
    ran
}

/// Makes the window, over what was kept in `settings`.
pub(crate) fn window(
    system: System,
    settings: SharedSettings,
    read: Read,
) -> Result<AppWindow, slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(State {
        read,
        view: kept::get(&settings, View::KEY),
        settings,
        document: None,
        track: 0,
        page: page::start(|t| on_window(move |s, ui| page_told(s, ui, t))),
        asked: (0, None),
        made: 0,
        sheets: Sheets::default(),
        hits: Hits::default(),
        size: (0.0, 0.0),
        place: Place::TOP,
        kept_y: 0.0,
        drawing: 0,
        scale: 1.0,
        tiles: Vec::new(),
        shown: Rc::default(),
        missing: Vec::new(),
        opening: 0,
    }));
    ui.set_tiles(state.borrow().shown.clone().into());
    show_view(&state.borrow(), &ui);
    HERE.set(Some((state.clone(), ui.as_weak())));

    ui.on_open(system.pick);
    ui.on_covered(system.covered);
    ui.on_view_changed(with(&state, &ui, ask_tiles));
    ui.on_resized(with(&state, &ui, |s, ui| {
        if ui.get_view_width() == s.borrow().size.0 {
            // Taller or shorter only: the same page, more or less of it.
            ask_tiles(s, ui);
        } else {
            lay_out(s, ui);
        }
    }));
    ui.on_pinched(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| {
            let zoom = (*s.zoom() * ui.get_live()).clamp(*ZOOM.start(), *ZOOM.end());
            *s.zoom() = zoom;
        });
    }));
    ui.on_switch_pages(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| s.view.pages = !s.view.pages);
    }));
    ui.on_switch_dark(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| s.view.dark = !s.view.dark);
    }));
    ui.on_choose_track({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |track| {
            if let Some(ui) = ui.upgrade() {
                note_place(&state, &ui);
                state.borrow_mut().track = usize::try_from(track).unwrap_or(0);
                ui.set_track(track);
                lay_out(&state, &ui);
            }
        }
    });
    take_given(&state, &ui);
    Ok(ui)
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

/// Reads a file on a thread of its own: a long song takes a while.
fn read(s: &mut State, name: String, bytes: Vec<u8>) {
    s.opening += 1;
    let (opening, reader) = (s.opening, s.read.clone());
    std::thread::Builder::new()
        .name("read".into())
        .spawn(move || {
            let read = reader(&name, &bytes);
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
    let tracks: Vec<SharedString> = (document.track_names()).map(SharedString::from).collect();
    eprintln!(
        "opened {}: {} tracks, {} bars",
        document.name,
        tracks.len(),
        document.score.bar_count()
    );
    ui.set_message("".into());
    ui.set_panel(Panel::None);
    ui.set_tracks(ModelRc::new(VecModel::from(tracks)));
    ui.set_track(0);
    ui.set_has_document(true);
    {
        let mut s = state.borrow_mut();
        s.document = Some(document);
        s.track = 0;
        s.place = Place::TOP;
    }
    lay_out(state, ui);
}

/// Changes how the page looks, at the same place in the song, and remembers
/// it.
fn change_view(state: &Shared, ui: &AppWindow, change: impl FnOnce(&mut State)) {
    note_place(state, ui);
    {
        let mut s = state.borrow_mut();
        change(&mut s);
        kept::set(&s.settings, View::KEY, &s.view);
        show_view(&s, ui);
    }
    lay_out(state, ui);
}

/// Tells the window what of the view it shows itself.
fn show_view(s: &State, ui: &AppWindow) {
    let paper = page::theme(s.view.dark).page;
    ui.set_pages(s.view.pages);
    ui.set_dark(s.view.dark);
    ui.set_paper_colour(Color::from_rgb_u8(paper.r, paper.g, paper.b));
}

/// Keeps what is in sight as the place to go back to. While an engraving is
/// on its way, the place it is for stays.
fn note_place(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    let moved = ui.get_view_y() != s.kept_y;
    if s.document.is_some() && s.is_made() && s.size.0 > 0.0 && moved {
        let px = s.px(s.size.0) * ui.get_live();
        s.place = place::at(&s.hits, &s.sheets.rects, -ui.get_view_y() / px);
    }
}

/// Has the page as the view now wants it: engraved when it is another one,
/// else only drawn again.
fn lay_out(state: &Shared, ui: &AppWindow) {
    let (width, height) = (ui.get_view_width(), ui.get_view_height());
    if state.borrow().document.is_none() || width <= 0.0 {
        return;
    }
    if state.borrow().size.0 != width {
        note_place(state, ui);
    }
    let made = {
        let mut s = state.borrow_mut();
        s.size = (width, height);
        let of = Of {
            file: s.opening,
            track: s.track,
            shape: if s.view.pages {
                Shape::Pages
            } else {
                Shape::Vertical(width / s.px(width))
            },
        };
        if s.asked.1 != Some(of) {
            s.asked = (s.asked.0 + 1, Some(of));
            if let Some(d) = &s.document {
                // It fails only once the page's thread has ended, with the
                // app.
                let _ = s.page.send(Ask::Engrave {
                    id: s.asked.0,
                    score: d.score.clone(),
                    track: of.track,
                    shape: of.shape,
                });
            }
        }
        s.is_made()
    };
    if made {
        draw(state, ui);
    }
}

/// Draws the engraved page again, at the zoom and in the colours of the view,
/// from the place in the song that was in sight.
fn draw(state: &Shared, ui: &AppWindow) {
    let (x, y) = {
        let mut s = state.borrow_mut();
        let px = s.px(s.size.0);
        s.drawing += 1;
        s.scale = px * ui.window().scale_factor();
        s.tiles.clear();
        s.shown.clear();
        s.missing.clear();
        // As far right as before: at the same zoom, or, after a pinch, what
        // was between the fingers.
        let before = ui.get_canvas_width() * ui.get_live();
        let (width, height) = s.sheets.size();
        let x = if before > 0.0 && s.view.pages {
            ui.get_view_x() * width * px / before
        } else {
            0.0
        };
        let papers: Vec<Paper> = (s.sheets.rects.iter())
            .map(|r| Paper {
                y: r.y * px,
                width: r.width * px,
                height: r.height * px,
            })
            .collect();
        ui.set_papers(ModelRc::new(VecModel::from(papers)));
        ui.set_live(1.0);
        ui.set_canvas_width(width * px);
        ui.set_canvas_height(height * px);
        let y = place::y_of(&s.hits, &s.sheets.rects, s.place) * px;
        let most = |canvas: f32, view: f32| (canvas - view).max(0.0);
        (
            x.clamp(-most(width * px, s.size.0), 0.0),
            -y.clamp(0.0, most(height * px, ui.get_view_height())),
        )
    };
    // These call `view-changed`, so the state has to be free.
    ui.set_view_x(x);
    ui.set_view_y(y);
    state.borrow_mut().kept_y = y;
    ask_tiles(state, ui);
}

/// Asks for the tiles in sight and just beyond that aren't there, and lets go
/// of those far away.
fn ask_tiles(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    // Tiles of a page that is about to be replaced are nobody's.
    if s.document.is_none() || !s.is_made() {
        return;
    }
    let px = s.px(s.size.0) * ui.get_live();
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
        drawing: s.drawing,
        scale,
        dark: s.view.dark,
        tiles: missing,
    });
}

fn page_told(state: &Shared, ui: &AppWindow, told: Tell) {
    match told {
        Tell::Engraved { id, sheets, hits } => {
            {
                let mut s = state.borrow_mut();
                if id != s.asked.0 {
                    return;
                }
                s.made = id;
                s.sheets = sheets;
                s.hits = hits;
            }
            draw(state, ui);
        }
        Tell::Tile {
            drawing,
            at,
            pixels,
        } => {
            let mut s = state.borrow_mut();
            if drawing != s.drawing || s.tiles.contains(&at) {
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
    use crate::kept::tests::folder;
    use crate::testing::{App, on_window_thread};

    /// The first bar of the line of music at the top of the view.
    fn bar_on_top() -> usize {
        HERE.with_borrow(Clone::clone).map_or(0, |(s, ui)| {
            note_place(&s, &ui.upgrade().unwrap());
            s.borrow().place.bar
        })
    }

    fn is_drawn(ui: &AppWindow) -> bool {
        let (s, _) = HERE.with_borrow(Clone::clone).unwrap();
        let s = s.borrow();
        s.is_made() && !s.tiles.is_empty() && s.missing.is_empty() && ui.get_live() == 1.0
    }

    #[test]
    fn every_layout_and_track_keeps_the_place_in_the_song() {
        on_window_thread(|| {
            let data = folder("layouts");
            let app = App::new(&data);
            app.open("song.gp");
            app.until("the page is drawn", is_drawn);
            assert_eq!(bar_on_top(), 0);
            app.ui.set_view_y(-900.0);
            let bar = bar_on_top();
            assert!(bar > 4, "bar {bar}");

            app.press("Pages");
            app.until("the pages are drawn", |ui| ui.get_pages() && is_drawn(ui));
            assert_eq!(bar_on_top(), bar);
            app.press("Pages");
            app.until("the long sheet is back", |ui| {
                !ui.get_pages() && is_drawn(ui)
            });
            assert_eq!(bar_on_top(), bar);
            app.press("Tracks");
            app.press("Second");
            app.until("the other track is drawn", |ui| {
                ui.get_track() == 1 && is_drawn(ui)
            });
            assert_eq!(app.ui.get_panel(), Panel::None);
            assert_eq!(bar_on_top(), bar);
        });
    }

    #[test]
    fn the_dark_page_and_the_layout_stay_for_the_next_time() {
        on_window_thread(|| {
            let data = folder("next-time");
            {
                let app = App::new(&data);
                app.open("song.gp");
                app.press("Dark page");
                app.press("Pages");
            }
            let app = App::new(&data);
            assert!(app.ui.get_dark() && app.ui.get_pages());
            let paper = page::theme(true).page;
            assert_eq!(
                app.ui.get_paper_colour(),
                Color::from_rgb_u8(paper.r, paper.g, paper.b)
            );
        });
    }

    #[test]
    fn everything_over_the_page_can_be_put_away() {
        on_window_thread(|| {
            let app = App::new(&folder("put-away"));
            app.open("song.gp");
            let tall = app.ui.get_view_height();
            app.press("Tracks");
            assert_eq!(app.ui.get_panel(), Panel::Tracks);
            let covered = app.covered.clone();
            app.until("Back is ours", move |_| covered.get());
            back();
            app.until("the tracks are gone", |ui| ui.get_panel() == Panel::None);
            let covered = app.covered.clone();
            app.until("Back is the system's", move |_| !covered.get());

            app.press("Tracks");
            app.press("Hide the buttons");
            app.until("the page has the screen", move |ui| {
                ui.get_view_height() > tall
            });
            assert_eq!(app.ui.get_panel(), Panel::None);
            app.press("Show the buttons");
            app.until("the bar is back", move |ui| ui.get_view_height() == tall);
        });
    }

    #[test]
    fn a_file_given_before_the_window_waits_for_it() {
        on_window_thread(|| {
            opened(Ok(("first.gp".into(), vec![1])));
            opened(Ok(("second.gp".into(), vec![2])));
            assert_eq!(given().take(), Some(Ok(("second.gp".into(), vec![2]))));
            assert_eq!(given().take(), None);
        });
    }
}
