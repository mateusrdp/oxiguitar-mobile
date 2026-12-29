// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side: the open file, what is in sight and the tiles it needs.

mod editing;
mod playing;
mod saving;
mod still;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use oxiguitar_display::Rect;
use oxiguitar_host::SharedSettings;
use oxiguitar_host::api::event::Selection;
use oxiguitar_layout::Hits;
use oxiguitar_model::Score;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::canvas::{Sheets, TILE};
use crate::document::{CopiedText, Document, Instruments, Offer, Reader};
use crate::editor::Editor;
use crate::kept::{self, Ink, View};
use crate::page::{self, Ask, Colours, Shape, Tell};
use crate::place::{self, Place};
use crate::player::{Now, Player};
use crate::recent::{File, Recent};
use crate::sound::{Output, Prepare, Sound};
use crate::sounds;
use crate::ui::{AppWindow, Ink as LookInk, Language, Look, Panel, Paper, Tile};
use crate::work::{self, Keeper};

pub use saving::{SAVING, saved};
use still::{Canvas, Still};

/// Logical pixels per point of the vertical layout at 100 %, on a screen whose
/// shorter side is this many pixels. A phone is held close and has no room: 1.
/// A tablet stands at arm's length: its music is about as large as in print,
/// which is 2, and the same however it is turned.
fn px_per_pt(short: f32) -> f32 {
    (short / 400.0).clamp(1.0, 2.0)
}
/// How far a pinch can go.
const ZOOM: std::ops::RangeInclusive<f32> = 0.4..=4.0;

/// [`System::read`].
pub type ReadAgain = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// [`System::save`].
pub type SaveAs = Box<dyn Fn(&str, Option<&str>)>;

/// Bars of a song as text: [`Reader::copy_as_text`].
type CopyAsText = Box<dyn Fn(&Score, Selection, Language) -> Result<CopiedText, String>>;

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
    /// Reads a file again, by the address it came with. Nothing when it isn't
    /// there any more. Called on a thread that may wait.
    pub read: ReadAgain,
    /// The app won't read the file at an address again.
    pub forget: Box<dyn Fn(&str)>,
    /// Asks the user where to save a song under this name, near the file at an
    /// address if there is one, and puts there what is in the file [`SAVING`]
    /// of `data`. It says so through [`saved`], also after the app was ended
    /// and started again meanwhile.
    pub save: SaveAs,
    /// Puts a text on the system's clipboard.
    pub copy: Box<dyn Fn(&str)>,
    /// Opens the system's sound output.
    pub output: Output,
    /// The app is about to sound (`true`), or has stopped. Whether it may: not
    /// during a phone call, say. While it sounds, the system stops it with
    /// [`silence`].
    pub sounding: Box<dyn Fn(bool) -> bool>,
    /// The screen stays on, touched or not (`true`), or turns off when the
    /// system would have it so. Only while the app is in front.
    pub awake: Box<dyn Fn(bool)>,
    /// What is behind the system's own bars is now light (`true`) or dark, as
    /// it is at first, for the signs it draws there.
    pub light: Box<dyn Fn(bool)>,
    /// Asks the user for a sound set, a folder (`true`) or a file, and copies
    /// it into an empty folder. It says so through [`adding`] and
    /// [`sounds_added`].
    pub pick_sounds: Box<dyn Fn(bool, PathBuf)>,
}

/// A file, or a sentence saying why there is none.
type Given = Result<File, String>;

/// The file given to the app that the window hasn't taken yet: another app can
/// start this one with a file before there is a window. The newest wins.
static GIVEN: Mutex<Option<Given>> = Mutex::new(None);

fn given() -> std::sync::MutexGuard<'static, Option<Given>> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The user chose a file, or a sentence saying why it can't be read. Any
/// thread may say so, at any time.
pub fn opened(file: Result<File, String>) {
    *given() = Some(file);
    on_window(take_given);
}

/// The system's Back was used while something was open over the page.
pub fn back() {
    on_window(|_, ui| ui.set_panel(Panel::None));
}

/// Makes a song of a file's name and contents.
pub(crate) type Parse = Arc<dyn Fn(&str, &[u8]) -> Result<Document, String> + Send + Sync>;

/// Makes files of a song.
pub(crate) type Write = Arc<dyn Fn(&Document) -> Result<Vec<Offer>, String> + Send + Sync>;

/// The sound has to stop: another app needs to be heard, or the headphones it
/// played to are gone. Any thread may say so.
pub fn silence() {
    on_window(playing::silence);
}

/// The sound set called `name` is being copied: it can take minutes.
pub fn adding(name: String) {
    on_window(move |_, ui| {
        // The sheet would hide it, and lists nothing new yet.
        ui.set_panel(Panel::None);
        ui.set_message(slint::format!("Adding {name}…"));
    });
}

/// The sound set the user picked is in the folder that [`System::pick_sounds`]
/// was given, under this name; or a sentence saying why it isn't.
pub fn sounds_added(name: Result<String, String>) {
    on_window(move |state, ui| {
        let added = name.and_then(|name| {
            let s = state.borrow();
            let added = sounds::add(&s.data, &s.adding, &name);
            eprintln!("sounds added: {name}: {added:?}");
            added.map_err(|e| format!("{name} can't be used: {e}."))
        });
        let _ = std::fs::remove_dir_all(&state.borrow().adding);
        match added {
            Ok(()) => {
                state.borrow_mut().sounds_changed += 1;
                ui.set_message("".into());
                playing::show_sounds(&state.borrow(), ui);
                // To pick what it plays.
                ui.set_panel(Panel::Sounds);
                playing::play_again(state, ui);
            }
            Err(why) => ui.set_message(why.into()),
        }
    });
}

/// The user leaves the app, and the system may end it before long without
/// another word: stops the sound and remembers where the song is. Called on
/// the window's thread.
pub fn leaving() {
    if let Some((state, ui)) = here() {
        playing::close(&state, &ui);
        leave_song(&state, &ui);
        state.borrow().keeper.finish();
    }
}

struct State {
    data: PathBuf,
    /// Where a sound set is copied before it is known to be one.
    adding: PathBuf,
    /// Counts the changes of the sounds.
    sounds_changed: u64,
    parse: Parse,
    write: Write,
    copy_as_text: CopyAsText,
    copy: Box<dyn Fn(&str)>,
    save: SaveAs,
    read: ReadAgain,
    forget: Box<dyn Fn(&str)>,
    recent: Recent,
    /// Makes what gets songs ready to play, at the first Play.
    prepare: Box<dyn Fn() -> Prepare>,
    output: Output,
    sounding: Box<dyn Fn(bool) -> bool>,
    /// Whether the app has the system's sound, by `sounding`.
    has_sound: bool,
    awake: Box<dyn Fn(bool)>,
    /// What `awake` was last told.
    kept_awake: bool,
    light: Box<dyn Fn(bool)>,
    sound: Option<Sound>,
    /// The last note that was tried: its number, its track and how long it
    /// lasts, in seconds.
    tried: (u64, usize, f64),
    player: Player,
    /// Where the page was last left for the cursor to be in sight, and the
    /// top of the cursor's line of music then.
    turned: Option<((f32, f32), f32)>,
    settings: SharedSettings,
    view: View,
    document: Option<Document>,
    editor: Editor,
    /// Keeps what isn't saved.
    keeper: Keeper,
    /// Where that of the open song goes, if it is remembered.
    work: Option<PathBuf>,
    /// Whether the song was opened with changes that aren't in its file.
    reworked: bool,
    /// What it can be saved as, and which of its changes that was made of.
    offers: (u64, Vec<Offer>),
    /// Tells this window from those before it, as when the app was ended and
    /// started again.
    run: u64,
    /// Counts the changes of songs, and how many there were when it was last
    /// worked out when the song's bars play.
    revision: u64,
    timed: u64,
    /// The tracks on the page, in the score's order: at least one.
    tracks: Vec<usize>,
    page: Sender<Ask>,
    /// The newest engraving asked for: its number and what it is of.
    asked: (u64, Option<Of>),
    /// The one there is, by number, and where everything is on it.
    made: u64,
    sheets: Sheets,
    hits: Hits,
    /// The view's size when the tiles were last laid out, in logical pixels.
    size: (f32, f32),
    /// The shorter side of the window then.
    short: f32,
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
    /// What the tiles are of, at that scale and in which colours.
    drawn: Option<(Of, f32, Colours)>,
    /// The tiles there are, in the order of `shown`, which the window draws.
    tiles: Vec<(u32, u32)>,
    shown: Rc<VecModel<Tile>>,
    /// Those of them that a change of the song made wrong, until the new ones
    /// come.
    stale: Vec<(u32, u32)>,
    /// The tiles asked for that haven't come.
    missing: Vec<(u32, u32)>,
    /// What an eInk screen needs besides.
    still: Still,
    /// The newest file being opened: an older one that takes longer to read
    /// doesn't replace it.
    opening: u64,
    /// Whether it is still on its way.
    reading: bool,
    /// The message that a file is being opened, to take it back.
    said: SharedString,
}

/// What an engraving is of: the same again needs no engraving.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    /// The opened file ([`State::opening`]) and its changes.
    file: u64,
    revision: u64,
    tracks: Vec<usize>,
    shape: Shape,
}

impl Of {
    /// Whether it is of the same tracks and shape of the same file.
    fn is_but_for_changes(&self, other: &Of) -> bool {
        (self.file, &self.tracks, self.shape) == (other.file, &other.tracks, other.shape)
    }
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
            self.view.zoom * px_per_pt(self.short)
        }
    }

    /// Whether the screen is eInk, by the user's word.
    fn is_still(&self) -> bool {
        self.view.ink != Ink::Off
    }

    fn colours(&self) -> Colours {
        Colours {
            dark: self.view.dark,
            ink: self.view.ink,
        }
    }

    /// Asks for tiles of the page there is, instead of those asked for before.
    fn ask_for(&mut self, tiles: Vec<(u32, u32)>) {
        self.missing.clone_from(&tiles);
        // It fails only once the page's thread has ended, with the app.
        let _ = self.page.send(Ask::Tiles {
            id: self.made,
            drawing: self.drawing,
            scale: self.scale,
            colours: self.colours(),
            tiles,
        });
    }

    /// Whether the page that was just made is the one that is drawn, but for a
    /// change of the song.
    fn is_edited(&self, ui: &AppWindow) -> bool {
        let (Some((old, scale, colours)), Some(new)) = (&self.drawn, &self.asked.1) else {
            return false;
        };
        let now = self.px(self.size.0) * ui.window().scale_factor();
        old.revision != new.revision
            && old.is_but_for_changes(new)
            && (*scale, *colours) == (now, self.colours())
    }

    /// Whether places on the page that is seen are told by `hits`: also while a
    /// change of the song is being engraved, which moves little of it.
    fn is_seen(&self) -> bool {
        let but_for_changes = match (&self.drawn, &self.asked.1) {
            (Some((old, ..)), Some(new)) => old.is_but_for_changes(new),
            _ => false,
        };
        (self.is_made() || but_for_changes) && !self.still.is_outdated()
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

/// The window and its state, on its thread, while there is one.
fn here() -> Option<(Shared, AppWindow)> {
    let (state, ui) = HERE.with_borrow(Clone::clone)?;
    Some((state, ui.upgrade()?))
}

/// Runs `f` on the window's thread, if there is a window.
fn on_window(f: impl FnOnce(&Shared, &AppWindow) + Send + 'static) {
    // It fails only while no window's loop runs, when there is nobody to tell.
    let _ = slint::invoke_from_event_loop(move || {
        if let Some((state, ui)) = here() {
            f(&state, &ui);
        }
    });
}

/// Runs the window until it closes. The system's crate has set Slint up.
pub fn run(system: System) -> Result<(), slint::PlatformError> {
    let settings = kept::settings(&system.data);
    let (data, cache) = (system.data.clone(), system.cache.clone());
    // The first file also looks for the plugins.
    let reader = move || Reader::new(&data, &cache);
    let parse = Arc::new({
        let reader = reader.clone();
        move |name: &str, bytes: &[u8]| reader().read(name, bytes)
    });
    let write = Arc::new({
        let reader = reader.clone();
        move |song: &Document| reader().offers(song)
    });
    let copy_as_text = Box::new({
        let reader = reader.clone();
        move |score: &Score, selection, language| reader().copy_as_text(score, selection, language)
    });
    let prepare = Box::new(move || -> Prepare {
        let reader = reader.clone();
        let mut instruments = None;
        Box::new(move |score, anew| {
            instruments
                .get_or_insert_with(|| Instruments::new(&reader()))
                .prepare(score, anew)
        })
    });
    let ui = window(
        system,
        settings,
        parse,
        write,
        copy_as_text,
        prepare,
        Rc::new(Instant::now),
    )?;
    let ran = ui.run();
    HERE.set(None);
    ran
}

/// Makes the window, over what was kept in `settings`. The page scrolls by the
/// clock `now`.
pub(crate) fn window(
    system: System,
    settings: SharedSettings,
    parse: Parse,
    write: Write,
    copy_as_text: CopyAsText,
    prepare: Box<dyn Fn() -> Prepare>,
    now: Now,
) -> Result<AppWindow, slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(State {
        recent: Recent::new(&system.data, settings.clone()),
        data: system.data,
        adding: system.cache.join("adding"),
        sounds_changed: 0,
        parse,
        write,
        copy_as_text,
        copy: system.copy,
        save: system.save,
        read: system.read,
        forget: system.forget,
        prepare,
        output: system.output,
        sounding: system.sounding,
        has_sound: false,
        awake: system.awake,
        kept_awake: false,
        light: system.light,
        sound: None,
        tried: (0, 0, 0.0),
        player: Player::new(now),
        turned: None,
        view: kept::get(&settings, View::KEY),
        settings,
        document: None,
        editor: Editor::default(),
        keeper: Keeper::start(|kept| on_window(move |_, ui| saving::kept(ui, kept))),
        work: None,
        reworked: false,
        offers: (0, Vec::new()),
        run: (std::time::UNIX_EPOCH.elapsed()).map_or(0, |t| t.as_nanos() as u64),
        revision: 0,
        timed: 0,
        tracks: vec![0],
        page: page::start(|t| on_window(move |s, ui| page_told(s, ui, t))),
        asked: (0, None),
        made: 0,
        sheets: Sheets::default(),
        hits: Hits::default(),
        size: (0.0, 0.0),
        short: 0.0,
        place: Place::TOP,
        kept_y: 0.0,
        drawing: 0,
        scale: 1.0,
        drawn: None,
        tiles: Vec::new(),
        shown: Rc::default(),
        stale: Vec::new(),
        missing: Vec::new(),
        still: Still::default(),
        opening: 0,
        reading: false,
        said: SharedString::new(),
    }));
    ui.set_tiles(state.borrow().shown.clone().into());
    show_view(&state.borrow(), &ui);
    ui.set_language(kept::get(&state.borrow().settings, editing::LANGUAGE));
    HERE.set(Some((state.clone(), ui.as_weak())));

    ui.on_open(system.pick);
    ui.on_covered(system.covered);
    ui.on_view_changed(with(&state, &ui, ask_tiles));
    ui.on_add_sound({
        let (state, pick) = (state.clone(), system.pick_sounds);
        move |folder| {
            let into = state.borrow().adding.clone();
            // What a copy that never ended left behind.
            let _ = std::fs::remove_dir_all(&into);
            pick(folder, into);
        }
    });
    ui.on_pick_sound({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |set, role| {
            if let (Some(ui), Ok(role)) = (ui.upgrade(), usize::try_from(role)) {
                playing::change_sounds(&state, &ui, set, |s, set| {
                    sounds::pick(&s.settings, role, set);
                    Ok(())
                });
            }
        }
    });
    ui.on_remove_sound({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |set| {
            if let Some(ui) = ui.upgrade() {
                playing::change_sounds(&state, &ui, set, |s, set| sounds::remove(&s.settings, set));
            }
        }
    });
    ui.on_play(with(&state, &ui, playing::toggle));
    ui.on_scroll(with(&state, &ui, playing::scroll));
    ui.on_switch_loop(with(&state, &ui, playing::switch_loop));
    ui.on_switch_count_in(with(&state, &ui, |s, ui| {
        playing::set(s, ui, |p| p.set_count_in(!p.count_in()));
    }));
    ui.on_switch_metronome(with(&state, &ui, |s, ui| {
        playing::set(s, ui, |p| p.set_metronome(!p.metronome()));
    }));
    ui.on_change_speed({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |percent| {
            if let Some(ui) = ui.upgrade() {
                let percent = u32::try_from(percent).unwrap_or(0);
                playing::set(&state, &ui, |p| p.set_speed(percent));
            }
        }
    });
    ui.on_move_loop({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |first, x, y| {
            if let Some(ui) = ui.upgrade() {
                if edits(&state) {
                    editing::drag(&state, &ui, first, x, y);
                } else {
                    playing::move_loop(&state, &ui, first, x, y);
                }
            }
        }
    });
    ui.on_frame(with(&state, &ui, playing::frame));
    ui.on_tapped({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |x, y| {
            if let Some(ui) = ui.upgrade() {
                if edits(&state) {
                    editing::tapped(&state, &ui, x, y);
                } else {
                    playing::tapped(&state, &ui, x, y);
                }
            }
        }
    });
    ui.on_switch_editing(with(&state, &ui, editing::switch));
    ui.on_write_note({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |key| {
            if let (Ok(key), Some(ui)) = (u8::try_from(key), ui.upgrade()) {
                editing::write(&state, &ui, key);
            }
        }
    });
    ui.on_use_tool({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |tool| {
            if let Some(ui) = ui.upgrade() {
                editing::use_tool(&state, &ui, tool);
            }
        }
    });
    ui.on_undo(with(&state, &ui, |s, ui| {
        editing::change(s, ui, Editor::undo);
    }));
    ui.on_redo(with(&state, &ui, |s, ui| {
        editing::change(s, ui, Editor::redo);
    }));
    ui.on_resized(with(&state, &ui, |s, ui| {
        if ui.get_view_width() == s.borrow().size.0 {
            // Taller or shorter only: the same page, more or less of it.
            ask_tiles(s, ui);
            editing::follow(s, ui);
        } else {
            lay_out(s, ui);
        }
    }));
    ui.on_pinched({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |by| {
            if let Some(ui) = ui.upgrade() {
                change_view(&state, &ui, |s| {
                    let zoom = (*s.zoom() * by).clamp(*ZOOM.start(), *ZOOM.end());
                    *s.zoom() = zoom;
                });
            }
        }
    });
    ui.on_turned({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |x, y| {
            if let Some(ui) = ui.upgrade() {
                still::turned(&state, &ui, (x, y));
            }
        }
    });
    ui.on_switch_ink(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| s.view.ink = s.view.ink.next());
    }));
    ui.on_switch_pages(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| s.view.pages = !s.view.pages);
    }));
    ui.on_switch_dark(with(&state, &ui, |s, ui| {
        change_view(s, ui, |s| s.view.dark = !s.view.dark);
    }));
    ui.on_switch_awake(with(&state, &ui, |s, ui| {
        let mut s = s.borrow_mut();
        s.view.awake = !s.view.awake;
        kept::set(&s.settings, View::KEY, &s.view);
        show_view(&s, ui);
        keep_awake(&mut s);
    }));
    ui.on_choose_track({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |track| {
            if let Some(ui) = ui.upgrade() {
                let track = usize::try_from(track).unwrap_or(0);
                change_tracks(&state, &ui, |tracks| *tracks = vec![track]);
            }
        }
    });
    ui.on_mark_track({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |track| {
            if let Some(ui) = ui.upgrade() {
                let track = usize::try_from(track).unwrap_or(0);
                change_tracks(&state, &ui, |tracks| mark(tracks, track));
            }
        }
    });
    ui.on_reopen({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |i| {
            if let (Ok(i), Some(ui)) = (usize::try_from(i), ui.upgrade()) {
                reopen(&state, &ui, i);
            }
        }
    });
    ui.on_save(with(&state, &ui, |s, _| saving::ask(&s.borrow())));
    ui.on_copy_as({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |language| {
            if let Some(ui) = ui.upgrade() {
                editing::copy_as_text(&state, &ui, language);
            }
        }
    });
    ui.on_save_as({
        let (state, ui) = (state.clone(), ui.as_weak());
        move |i| {
            if let (Ok(i), Some(ui)) = (usize::try_from(i), ui.upgrade()) {
                saving::choose(&state, &ui, i);
            }
        }
    });
    ui.on_revert(with(&state, &ui, |s, _| saving::revert(&s.borrow())));
    // Before the song it is of is opened.
    saving::take_saved(&state, &ui);
    list_recent(&state.borrow(), &ui);
    playing::forgive(&state.borrow(), &ui);
    playing::show_sounds(&state.borrow(), &ui);
    if given().is_none() {
        come_back(&state);
    }
    take_given(&state, &ui);
    Ok(ui)
}

/// Whether what is done on the page is the pencil's, not the player's.
fn edits(state: &Shared) -> bool {
    let s = state.borrow();
    s.editor.is_on() && !s.player.goes()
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
    let given = given().take();
    match given {
        Some(Ok(file)) => {
            let mut s = state.borrow_mut();
            say_opening(&mut s, ui, &file.name);
            let work = s.recent.work_of(&file);
            read(&mut s, move || Some((file, work)));
        }
        Some(Err(why)) => ui.set_message(why.into()),
        None => {}
    }
}

fn say_opening(s: &mut State, ui: &AppWindow, name: &str) {
    s.said = slint::format!("Opening {name}…");
    ui.set_message(s.said.clone());
}

/// Opens a remembered song: its file as it now is or, when that can't be
/// read, as it was.
fn reopen(state: &Shared, ui: &AppWindow, song: usize) {
    let mut s = state.borrow_mut();
    let Some(song) = s.recent.songs().get(song).cloned() else {
        return;
    };
    say_opening(&mut s, ui, &song.title);
    let (again, copy) = (s.read.clone(), s.recent.file(&song));
    if s.recent.has_work(&song) {
        // The changes are to the file as it was then.
        let work = s.recent.work(&song);
        read(&mut s, move || Some((copy?, Some(work))));
        return;
    }
    read(&mut s, move || {
        let file = match song.address.as_deref().and_then(|a| again(a)) {
            Some(contents) => Some(File {
                name: song.name,
                contents,
                address: song.address,
            }),
            None => copy,
        };
        Some((file?, None))
    });
}

/// Set while the last song is being opened by itself. Found set at the next
/// start, the song never came: one that brings the app down must not do so
/// at every start.
const COMING_BACK: &str = "coming_back";

/// Opens the song the app was left with, from its copy, which needs nobody
/// else.
fn come_back(state: &Shared) {
    let mut s = state.borrow_mut();
    if kept::get(&s.settings, COMING_BACK) {
        kept::set(&s.settings, COMING_BACK, &false);
        return;
    }
    let Some((file, work)) = s
        .recent
        .songs()
        .first()
        .and_then(|song| Some((s.recent.file(song)?, s.recent.work(song))))
    else {
        return;
    };
    kept::set(&s.settings, COMING_BACK, &true);
    read(&mut s, move || Some((file, Some(work))));
}

/// Gets a file and reads it, on a thread of its own: another app may take its
/// time to give it, and a long song takes a while.
///
/// With the file comes where changes to it may be kept.
fn read(s: &mut State, file: impl FnOnce() -> Option<(File, Option<PathBuf>)> + Send + 'static) {
    // It may be the song that is open.
    s.keeper.finish();
    s.reading = true;
    s.opening += 1;
    let (opening, parse) = (s.opening, s.parse.clone());
    std::thread::Builder::new()
        .name("read".into())
        .spawn(move || {
            let read = file()
                .ok_or_else(|| "The file isn't there any more.".to_owned())
                .and_then(|(file, work)| {
                    let song = parse(&file.name, &file.contents)?;
                    let work = work.map_or(Ok(None), |path| take_up(&path));
                    Ok((song, file, work))
                });
            on_window(move |s, ui| {
                if s.borrow().opening == opening {
                    show(s, ui, read);
                }
            });
        })
        .expect("the system makes threads");
}

/// The changes that are kept in a file, if any. Those that can't be read are put
/// aside, and why is a sentence for the user.
fn take_up(path: &std::path::Path) -> Result<Option<Score>, String> {
    work::read(path).map_err(|why| {
        let _ = std::fs::rename(path, path.with_extension("unread"));
        format!("The changes to this song can't be read: {why}.")
    })
}

/// A file that was read, and the changes that were kept of it.
type Opened = (Document, File, Result<Option<Score>, String>);

/// Shows the file that was read, or why it wasn't. What was open stays open
/// then.
fn show(state: &Shared, ui: &AppWindow, read: Result<Opened, String>) {
    state.borrow_mut().reading = false;
    let (document, file, work) = match read {
        Ok(read) => read,
        Err(why) => {
            eprintln!("not opened: {why}");
            ui.set_message(why.into());
            came_back(&state.borrow());
            saving::take_saved(state, ui);
            return;
        }
    };
    playing::stop(state, ui);
    leave_song(state, ui);
    let reworked = matches!(work, Ok(Some(_)));
    let document = match work {
        Ok(Some(score)) => document.with_score(score),
        Ok(None) => document,
        Err(why) => {
            ui.set_message(why.into());
            document
        }
    };
    let tracks: Vec<SharedString> = (document.track_names()).map(SharedString::from).collect();
    eprintln!(
        "opened {}: {} tracks, {} bars{}",
        document.name,
        tracks.len(),
        document.score.bar_count(),
        if reworked { ", with changes" } else { "" }
    );
    // Another message is still to be read.
    if ui.get_message() == state.borrow().said {
        ui.set_message("".into());
    }
    ui.set_panel(Panel::None);
    {
        let mut s = state.borrow_mut();
        (s.tracks, s.place) = match s.recent.add(&file, document.title()) {
            Ok(unused) => {
                unused.iter().for_each(|address| (s.forget)(address));
                let song = &s.recent.songs()[0];
                let there = song.tracks.iter().copied().filter(|t| *t < tracks.len());
                let there = (there.collect(), song.place);
                s.work = Some(s.recent.work(&s.recent.songs()[0]));
                there
            }
            Err(e) => {
                eprintln!("not remembered: {e}");
                s.work = None;
                (Vec::new(), Place::TOP)
            }
        };
        // A song that wasn't opened before, or whose file has fewer now.
        if s.tracks.is_empty() {
            s.tracks.push(0);
        }
        s.player.new_song(document.times.clone());
        s.document = Some(document);
        s.editor = s.editor.for_another();
        s.reworked = reworked;
        s.timed = s.revision;
        editing::show(&s, ui);
        keep_awake(&mut s);
        playing::show_controls(&s, ui);
        list_recent(&s, ui);
        ui.set_tracks(ModelRc::new(VecModel::from(tracks)));
        show_tracks(&s, ui);
        ui.set_has_document(true);
    }
    lay_out(state, ui);
    saving::take_saved(state, ui);
}

/// The song being opened by itself came, or can't.
fn came_back(s: &State) {
    if kept::get(&s.settings, COMING_BACK) {
        kept::set(&s.settings, COMING_BACK, &false);
    }
}

/// Changes which tracks are on the page, at the same place in the song.
fn change_tracks(state: &Shared, ui: &AppWindow, change: impl FnOnce(&mut Vec<usize>)) {
    note_place(state, ui);
    {
        let mut s = state.borrow_mut();
        change(&mut s.tracks);
        let State {
            editor,
            document,
            tracks,
            ..
        } = &mut *s;
        if let Some(d) = document {
            editor.keep_to(&d.score, tracks);
        }
        show_tracks(&s, ui);
    }
    lay_out(state, ui);
}

/// Puts a track among those on the page, or takes it away, but for the last.
fn mark(tracks: &mut Vec<usize>, track: usize) {
    match tracks.binary_search(&track) {
        Ok(_) if tracks.len() == 1 => {}
        Ok(there) => {
            tracks.remove(there);
        }
        Err(place) => tracks.insert(place, track),
    }
}

/// Tells the window which tracks are on the page.
fn show_tracks(s: &State, ui: &AppWindow) {
    let all = s.document.as_ref().map_or(0, |d| d.score.tracks.len());
    let shown: Vec<bool> = (0..all).map(|t| s.tracks.contains(&t)).collect();
    ui.set_shown_tracks(ModelRc::new(VecModel::from(shown)));
    let first = s.tracks.first().copied().unwrap_or(0);
    ui.set_first_track(i32::try_from(first).unwrap_or(0));
}

/// Remembers the tracks and the place the open song is at.
fn leave_song(state: &Shared, ui: &AppWindow) {
    note_place(state, ui);
    let mut s = state.borrow_mut();
    if s.document.is_some() {
        let State {
            recent,
            tracks,
            place,
            ..
        } = &mut *s;
        recent.leave(tracks, *place);
    }
}

fn list_recent(s: &State, ui: &AppWindow) {
    let titles: Vec<SharedString> = s.recent.titles().map(SharedString::from).collect();
    ui.set_recent(ModelRc::new(VecModel::from(titles)));
    let is_open = |i| i == 0 && s.document.is_some();
    let worked: Vec<bool> = (s.recent.songs().iter().enumerate())
        // The open song's may still be on its way to the disk.
        .map(|(i, song)| {
            if is_open(i) {
                saving::is_worked(s)
            } else {
                s.recent.has_work(song)
            }
        })
        .collect();
    ui.set_worked(is_open(0) && saving::is_worked(s));
    ui.set_recent_worked(ModelRc::new(VecModel::from(worked)));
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
    let paper = s.colours().theme().page;
    let look = ui.global::<Look<'_>>();
    look.set_dark(s.view.dark);
    look.set_ink(match s.view.ink {
        Ink::Off => LookInk::Off,
        Ink::Colour => LookInk::Colour,
        Ink::Mono => LookInk::Mono,
    });
    // Behind them is the bars' colour, which only an eInk page shares.
    (s.light)(s.is_still() && !s.view.dark);
    ui.set_pages(s.view.pages);
    ui.set_dark(s.view.dark);
    ui.set_awake(s.view.awake);
    ui.set_paper_colour(Color::from_rgb_u8(paper.r, paper.g, paper.b));
}

/// Has the screen stay on, or not: a song lasts longer than a screen does by
/// itself, and who reads it has no hand free. Without a song there is nothing
/// to read.
fn keep_awake(s: &mut State) {
    let awake = s.document.is_some() && (s.view.awake || s.player.plays() || s.player.scrolls());
    if awake != s.kept_awake {
        s.kept_awake = awake;
        (s.awake)(awake);
    }
}

/// Keeps what is in sight as the place to go back to. While an engraving is
/// on its way, the place it is for stays.
fn note_place(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    let y = still::sight(&s, ui).1;
    let moved = y != s.kept_y;
    if s.document.is_some() && s.is_made() && s.size.0 > 0.0 && moved {
        let px = s.px(s.size.0) * ui.get_live();
        s.place = place::at(&s.hits, &s.sheets.rects, -y / px);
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
        let window = ui.window().size().to_logical(ui.window().scale_factor());
        s.short = window.width.min(window.height);
        let of = Of {
            file: s.opening,
            revision: s.revision,
            tracks: s.tracks.clone(),
            shape: if s.view.pages {
                Shape::Pages
            } else {
                Shape::Vertical(width / s.px(width))
            },
        };
        if s.asked.1.as_ref() != Some(&of) {
            s.asked = (s.asked.0 + 1, Some(of.clone()));
            if let Some(d) = &s.document {
                // It fails only once the page's thread has ended, with the
                // app.
                let _ = s.page.send(Ask::Engrave {
                    id: s.asked.0,
                    score: d.score.clone(),
                    tracks: of.tracks,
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
    let (canvas, (x, y)) = {
        let mut s = state.borrow_mut();
        let px = s.px(s.size.0);
        s.drawing += 1;
        s.scale = px * ui.window().scale_factor();
        s.drawn = (s.asked.1.clone()).map(|of| (of, s.scale, s.colours()));
        s.missing.clear();
        s.stale.clear();
        // As far right as before: at the same zoom, or, after a pinch, what
        // was between the fingers.
        let before = ui.get_canvas_width() * ui.get_live();
        let (width, height) = s.sheets.size();
        let x = if before > 0.0 && s.view.pages {
            ui.get_view_x() * width * px / before
        } else {
            0.0
        };
        let canvas = canvas(&s);
        let y = place::y_of(&s.hits, &s.sheets.rects, s.place) * px;
        let most = |canvas: f32, view: f32| (canvas - view).max(0.0);
        let at = (
            x.clamp(-most(width * px, s.size.0), 0.0),
            -y.clamp(0.0, most(height * px, ui.get_view_height())),
        );
        s.kept_y = at.1;
        (canvas, at)
    };
    if state.borrow().is_still() {
        state.borrow_mut().still.draw(canvas, (x, y));
        still::update(state, ui);
        return;
    }
    {
        let mut s = state.borrow_mut();
        s.still = Still::default();
        s.tiles.clear();
        s.shown.clear();
    }
    canvas.show(ui);
    // These call `view-changed`, so the state has to be free.
    ui.set_view_x(x);
    ui.set_view_y(y);
    playing::show_cursor(&state.borrow(), ui);
    playing::show_controls(&state.borrow(), ui);
    ask_tiles(state, ui);
    editing::follow(state, ui);
}

/// The sheets of the page there is, in the window's pixels.
fn canvas(s: &State) -> Canvas {
    let px = s.px(s.size.0);
    let (width, height) = s.sheets.size();
    let papers = (s.sheets.rects.iter()).map(|r| Paper {
        y: r.y * px,
        width: r.width * px,
        height: r.height * px,
    });
    Canvas {
        papers: papers.collect(),
        width: width * px,
        height: height * px,
    }
}

/// Draws the page again where a change of the song `changed` it, with the view
/// where it is: the rest keeps its tiles, and each of the others its old one
/// until the new one is there, so nothing blinks.
fn redraw(state: &Shared, ui: &AppWindow, changed: &[Rect]) {
    let still = {
        let mut guard = state.borrow_mut();
        let s = &mut *guard;
        let scale = s.scale;
        let lasts = |(c, r): (u32, u32)| {
            let tile = Sheets::tile_rect(c, r, scale);
            !changed.iter().any(|there| there.intersects(&tile))
        };
        s.missing.clear();
        s.drawn = (s.asked.1.clone()).map(|of| (of, s.scale, s.colours()));
        let page = canvas(s);
        if s.is_still() {
            let (x, y) = still::sight(s, ui);
            let most = (page.height - ui.get_view_height()).max(0.0);
            let shown = s.tiles.iter().copied().zip(s.shown.iter());
            s.still.change(page, (x, y.max(-most)), shown, lasts);
            true
        } else {
            // What is below the end of a song that got shorter has no new tile.
            let (_, end) = s.sheets.size();
            for i in (0..s.tiles.len()).rev() {
                let (c, r) = s.tiles[i];
                if Sheets::tile_rect(c, r, scale).y >= end {
                    s.tiles.remove(i);
                    s.shown.remove(i);
                }
            }
            s.stale.retain(|t| s.tiles.contains(t));
            for tile in &s.tiles {
                if !lasts(*tile) && !s.stale.contains(tile) {
                    s.stale.push(*tile);
                }
            }
            page.show(ui);
            playing::show_cursor(s, ui);
            playing::show_controls(s, ui);
            false
        }
    };
    if still {
        still::update(state, ui);
    } else {
        ask_tiles(state, ui);
        editing::follow(state, ui);
    }
}

/// Asks for the tiles in sight and just beyond that aren't there, and lets go
/// of those far away.
fn ask_tiles(state: &Shared, ui: &AppWindow) {
    if state.borrow().is_still() {
        still::update(state, ui);
        return;
    }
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
            s.stale.retain(|t| *t != (c, r));
        }
    }
    let mut missing = s.sheets.tiles_for(near, scale);
    missing.retain(|t| !s.tiles.contains(t) || s.stale.contains(t));
    // Every pixel scrolled comes here: the same tiles aren't asked for twice.
    if missing.is_empty() || missing.iter().all(|t| s.missing.contains(t)) {
        return;
    }
    s.ask_for(missing);
}

fn page_told(state: &Shared, ui: &AppWindow, told: Tell) {
    match told {
        Tell::Engraved {
            id,
            sheets,
            hits,
            changed,
        } => {
            let edited = {
                let mut s = state.borrow_mut();
                if id != s.asked.0 {
                    return;
                }
                s.made = id;
                s.sheets = sheets;
                s.hits = hits;
                s.is_edited(ui)
            };
            if edited {
                redraw(state, ui, &changed);
            } else {
                draw(state, ui);
            }
            came_back(&state.borrow());
        }
        Tell::Tile {
            drawing,
            at,
            pixels,
        } => {
            let mut s = state.borrow_mut();
            if drawing != s.drawing {
                return;
            }
            let size = TILE as f32 / ui.window().scale_factor();
            s.missing.retain(|t| *t != at);
            let tile = Tile {
                x: at.0 as f32 * size,
                y: at.1 as f32 * size,
                size,
                image: Image::from_rgba8_premultiplied(pixels),
            };
            if s.is_still() {
                s.still.hold(at, tile);
                drop(s);
                still::settle(state, ui);
            } else if let Some(i) = s.tiles.iter().position(|t| *t == at) {
                if s.stale.contains(&at) {
                    s.stale.retain(|t| *t != at);
                    s.shown.set_row_data(i, tile);
                }
            } else {
                s.tiles.push(at);
                // One more at the end: the others keep their pictures in the
                // graphics memory.
                s.shown.push(tile);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::folder;
    use crate::testing::{App, file, on_window_thread};

    /// The first bar of the line of music at the top of the view.
    fn bar_on_top() -> usize {
        HERE.with_borrow(Clone::clone).map_or(0, |(s, ui)| {
            note_place(&s, &ui.upgrade().unwrap());
            s.borrow().place.bar
        })
    }

    pub(super) fn is_drawn(ui: &AppWindow) -> bool {
        let (s, _) = HERE.with_borrow(Clone::clone).unwrap();
        let s = s.borrow();
        let there = !s.tiles.is_empty()
            && s.missing.is_empty()
            && s.stale.is_empty()
            && !s.still.is_outdated();
        s.is_made() && there && ui.get_live() == 1.0
    }

    /// The tracks on the page.
    fn tracks(ui: &AppWindow) -> Vec<usize> {
        let shown = ui.get_shown_tracks();
        (0..shown.row_count())
            .filter(|&t| shown.row_data(t).unwrap())
            .collect()
    }

    #[test]
    fn several_tracks_are_shown_at_once_and_remembered() {
        on_window_thread(|| {
            let data = folder("tracks");
            {
                let app = App::new(&data);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                app.ui.set_view_y(-900.0);
                let bar = bar_on_top();
                app.press("Tracks");
                // The only one there is stays.
                app.press("Also First");
                assert_eq!(tracks(&app.ui), [0]);
                app.press("Also Second");
                assert_eq!(tracks(&app.ui), [0, 1]);
                assert_eq!(app.ui.get_panel(), Panel::Tracks, "for another");
                app.until("both are drawn", is_drawn);
                assert_eq!(bar_on_top(), bar);

                // The cursor and the loop go over both.
                app.press("Scroll");
                app.frames();
                let both = app.ui.get_cursor().height;
                app.press("Practice");
                app.press("Loop");
                let looped = app.ui.get_loop().row_data(0).unwrap().height;
                app.press("Loop");
                app.press("Also First");
                app.until("one is drawn", |ui| tracks(ui) == [1] && is_drawn(ui));
                assert!(app.ui.get_scrolling(), "it goes on");
                let one = app.ui.get_cursor().height;
                assert!(both > 1.8 * one, "{both} {one}");
                assert_eq!(looped, both);
                app.press("Also First");
                app.until("both are back", is_drawn);
                leaving();
                app.open("other.gp");
                assert_eq!(tracks(&app.ui), [0], "each song has its own");
            }
            let app = App::new(&data);
            app.press("song.gp");
            app.until("the song is back", |ui| {
                tracks(ui) == [0, 1] && is_drawn(ui)
            });
            app.press("Tracks");
            app.press("Second");
            assert_eq!(tracks(&app.ui), [1], "alone");
            assert_eq!(app.ui.get_panel(), Panel::None);
        });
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

            app.press("Screen");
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
                tracks(ui) == [1] && is_drawn(ui)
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
                app.press("Screen");
                app.press("Dark page");
                app.press("Pages");
            }
            let app = App::new(&data);
            assert!(app.ui.get_dark() && app.ui.get_pages());
            let paper = oxiguitar_display::Theme::DARK.page;
            assert_eq!(
                app.ui.get_paper_colour(),
                Color::from_rgb_u8(paper.r, paper.g, paper.b)
            );
        });
    }

    #[test]
    fn the_screen_stays_on_with_a_song_unless_it_is_switched_off() {
        on_window_thread(|| {
            let data = folder("awake");
            {
                let app = App::new(&data);
                assert!(!app.awake.get(), "nothing to read yet");
                app.open("song.gp");
                assert!(app.ui.get_awake() && app.awake.get(), "from the start");
                app.press("Screen");
                app.press("Keep the screen on");
                assert!(!app.ui.get_awake() && !app.awake.get());
                // Whoever plays along has no hand free.
                app.press("Play");
                assert!(app.awake.get(), "while it plays");
                app.press("Pause");
                assert!(!app.awake.get());
            }
            let app = App::new(&data);
            app.until("the song is back", is_drawn);
            assert!(!app.awake.get(), "remembered");
            app.press("Screen");
            app.press("Keep the screen on");
            assert!(app.awake.get());
        });
    }

    #[test]
    fn a_tablet_has_music_and_buttons_for_arms_length() {
        use i_slint_backend_testing::ElementHandle;
        on_window_thread(|| {
            // 10.1 and 13 inches, upright and turned, and a phone.
            for (width, height) in [
                (800, 1280),
                (1280, 800),
                (1024, 1366),
                (1366, 1024),
                (411, 860),
            ] {
                let tablet = width.min(height) >= 600;
                let app = App::sized(&folder("tablet"), width, height);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                let at = |name: &str| {
                    let button = ElementHandle::find_by_accessible_label(&app.ui, name).next();
                    let button = button.unwrap_or_else(|| panic!("no {name}"));
                    let (place, size) = (button.absolute_position(), button.size());
                    (place.x, place.y, size.width)
                };
                // Play is in the corner, and Hide at the start of the bar.
                let (play, hide) = (at("Play"), at("Hide the buttons"));
                let touch = if tablet { 60.0 } else { 52.0 };
                assert_eq!(play.2, touch);
                assert!((play.0 + play.2 - width as f32).abs() < 1.0, "{play:?}");
                assert!((play.1 + play.2 - height as f32).abs() < 1.0, "{play:?}");
                let there = |name: &str| {
                    let found = ElementHandle::find_by_accessible_label(&app.ui, name);
                    found.count() == 1
                };
                // A tablet's one bar has what a phone opens a second one for,
                // but for the screen's buttons where they don't fit.
                let (practice, screen) = (tablet, tablet && width > 800);
                assert!(there("Edit") && !there("Undo"), "the pencil is off");
                assert_eq!((there("Loop"), there("Practice")), (practice, !practice));
                assert_eq!((there("eInk"), there("Screen")), (screen, !screen));
                for (inside, opener, row) in [
                    (
                        screen,
                        "Screen",
                        &["Pages", "Dark page", "Keep the screen on", "eInk"][..],
                    ),
                    (
                        practice,
                        "Practice",
                        &["Loop", "Metronome", "Speed", "Sounds"][..],
                    ),
                ] {
                    let tall = app.ui.get_view_height();
                    if !inside {
                        app.press(opener);
                        app.until("the row is there", move |ui| ui.get_view_height() < tall);
                    }
                    if !tablet {
                        assert!(at(row[0]).0 < 1.0, "a phone's row has its whole width");
                    }
                    let mut last = 0.0;
                    for name in row {
                        let (x, y, _) = at(name);
                        // One after the other, none over another or outside.
                        assert!(x >= last && x + touch <= width as f32 + 1.0, "{name} {x}");
                        last = x + touch - 1.0;
                        assert_eq!((y - play.1).abs() < 1.0, inside, "{name} {y}");
                    }
                    if inside {
                        assert!(last <= play.0, "before Play");
                    } else {
                        app.press(opener);
                        app.until("the row is gone", move |ui| ui.get_view_height() == tall);
                    }
                }
                app.press("Hide the buttons");
                let show = at("Show the buttons");
                assert!((show.0 - hide.0).abs() < 1.0 && (show.1 - hide.1).abs() < 1.0);
                app.press("Show the buttons");

                let (s, _) = here().unwrap();
                let s = s.borrow();
                let bars = s.hits.systems[1].staves[0].bars.len();
                let most = if width > height { 9 } else { 6 };
                assert!((2..=most).contains(&bars), "{bars} bars at {width}");
                assert_eq!(s.px(s.size.0) == 2.0, tablet, "as large however turned");
            }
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

            for row in ["Screen", "Practice", "Screen"] {
                app.press(row);
                app.until("the row takes a line of the page", move |ui| {
                    ui.get_view_height() == tall - 52.0
                });
            }
            app.press("Screen");
            app.until("the row is gone", move |ui| ui.get_view_height() == tall);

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
    fn coming_back_shows_the_same_song_at_the_same_place() {
        on_window_thread(|| {
            let data = folder("come-back");
            let bar = {
                let app = App::new(&data);
                app.open("other.gp");
                app.open("song.gp");
                app.press("Tracks");
                app.press("Second");
                app.until("the track is drawn", is_drawn);
                app.ui.set_view_y(-1500.0);
                let bar = bar_on_top();
                assert!(bar > 8, "bar {bar}");
                leaving();
                bar
            };
            let app = App::new(&data);
            app.until("the song is back", is_drawn);
            assert_eq!((tracks(&app.ui), bar_on_top()), (vec![1], bar));
            // The other song is one of the recent ones, still at its top.
            app.press("Files");
            app.press("other.gp");
            app.until("the other song is open", |ui| {
                tracks(ui) == [0] && is_drawn(ui)
            });
            assert_eq!((bar_on_top(), app.ui.get_view_y()), (0, 0.0));
            // And the first is where it was, without having left the app.
            app.press("Files");
            app.press("song.gp");
            app.until("the song is open", |ui| tracks(ui) == [1] && is_drawn(ui));
            assert_eq!(bar_on_top(), bar);
        });
    }

    #[test]
    fn a_song_that_never_came_back_is_not_tried_at_every_start() {
        on_window_thread(|| {
            let data = folder("never-back");
            {
                let app = App::new(&data);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
            }
            // As a start that ended while the song was being opened.
            kept::set(&kept::load(&data), COMING_BACK, &true);
            {
                let app = App::new(&data);
                assert_eq!(app.ui.get_recent().row_count(), 1);
                // A press on it opens it; nothing did before.
                assert!(!app.ui.get_has_document());
                app.press("song.gp");
                app.until("it opens when it is asked for", is_drawn);
            }
            let app = App::new(&data);
            app.until("the next start opens it by itself again", is_drawn);
        });
    }

    #[test]
    fn a_recent_file_is_read_again_or_opens_from_its_copy() {
        on_window_thread(|| {
            let data = folder("again");
            let app = App::new(&data);
            for (n, name) in ["there.gp", "gone.gp"].into_iter().enumerate() {
                opened(Ok(File {
                    address: name.strip_suffix(".gp").map(str::to_owned),
                    ..file(name)
                }));
                app.until("it is listed", move |ui| {
                    ui.get_recent().row_count() == n + 1
                });
            }
            for name in ["there.gp", "gone.gp"] {
                app.press("Files");
                app.press(name);
                app.until("it is first", move |ui| {
                    ui.get_recent().row_data(0).is_some_and(|t| t == name)
                });
            }
            let copy = |i: usize| {
                let recent = Recent::new(&data, kept::load(&data));
                recent.file(&recent.songs()[i]).unwrap().contents
            };
            assert_eq!(copy(1), b"changed since", "read again");
            assert_eq!(copy(0), b"gone.gp", "from its copy");
        });
    }

    /// Opens a song with the eInk mode in colour, or else in black on white.
    pub(super) fn on_eink(name: &'static str, song: &str, colour: bool) -> App {
        let app = App::new(&folder(name));
        app.open(song);
        app.press("Screen");
        app.press("eInk");
        if !colour {
            app.press("eInk");
        }
        app.until("the song is drawn", is_drawn);
        app
    }

    /// Everything of the page that the window draws.
    pub(super) fn picture(ui: &AppWindow) -> impl PartialEq + std::fmt::Debug + use<> {
        let tiles: Vec<_> = ui.get_tiles().iter().map(|t| (t.x, t.y)).collect();
        let place = (ui.get_view_x(), ui.get_view_y(), ui.get_live());
        (place, tiles, ui.get_cursor(), ui.get_canvas_height())
    }

    #[test]
    fn an_eink_page_turns_at_once_when_the_finger_lifts() {
        use i_slint_core::input::TouchPhase::{Ended, Moved, Started};
        on_window_thread(|| {
            let app = on_eink("eink-turns", "song.gp", true);
            let drag = |by: f32| {
                let before = picture(&app.ui);
                app.touch(0, 200.0, 400.0, Started);
                for step in 1..=10 {
                    app.touch(0, 200.0, 400.0 + by * step as f32 / 10.0, Moved);
                    app.wait(10);
                    assert_eq!(picture(&app.ui), before, "it waits for the finger");
                }
                app.touch(0, 200.0, 400.0 + by, Ended);
                // The next screen was drawn before: no wait, and no fling.
                let there = picture(&app.ui);
                assert_ne!(there, before);
                app.wait(300);
                assert_eq!(picture(&app.ui), there, "nothing moves by itself");
                assert!(!app.ui.window().has_active_animations());
                assert!(!app.ui.get_cursor().shown, "a drag is no tap");
            };
            let tall = app.ui.get_view_height();
            app.until("the next screen is there", is_drawn);
            drag(-150.0);
            let first = -app.ui.get_view_y();
            assert!(
                first > tall * 0.6 && first < tall,
                "one line stays: {first}"
            );
            // The line at the top is the one a loop starts as.
            app.press("Practice");
            app.press("Loop");
            let looped = app.ui.get_loop().row_data(0).unwrap();
            assert!(looped.y >= first && looped.y < first + looped.height);
            app.press("Loop");
            app.press("Screen");
            app.until("the next screen is there", is_drawn);
            drag(-30.0);
            let second = -app.ui.get_view_y();
            assert!(second - first > tall * 0.6, "a short drag is a page too");
            app.until("the last screen is there", is_drawn);
            drag(100.0);
            assert_eq!(-app.ui.get_view_y(), first);
            // Only what is seen is in the window.
            for tile in app.ui.get_tiles().iter() {
                assert!(tile.y < first + tall && tile.y + tile.size > first);
            }
        });
    }

    #[test]
    fn an_eink_page_zooms_once_the_fingers_lift() {
        use i_slint_core::input::TouchPhase::{Ended, Moved, Started};
        on_window_thread(|| {
            let app = on_eink("eink-pinch", "song.gp", true);
            let before = picture(&app.ui);
            let fingers = |apart: f32| [(0, 300.0 - apart), (1, 300.0 + apart)];
            for (id, y) in fingers(50.0) {
                app.touch(id, 200.0, y, Started);
            }
            for step in 1..10 {
                for (id, y) in fingers(50.0 + 10.0 * step as f32) {
                    app.touch(id, 200.0, y, Moved);
                }
                app.wait(10);
                assert_eq!(picture(&app.ui), before);
            }
            for (id, y) in fingers(140.0) {
                app.touch(id, 200.0, y, Ended);
            }
            // Until the whole new page is drawn it is the old one.
            let seen = Rc::new(RefCell::new(Vec::new()));
            app.until("the page is drawn again", {
                let seen = seen.clone();
                move |ui| {
                    let now = format!("{:?}", picture(ui));
                    if seen.borrow().last() != Some(&now) {
                        seen.borrow_mut().push(now);
                    }
                    is_drawn(ui) && seen.borrow().len() > 1
                }
            });
            assert_eq!(seen.borrow().len(), 2, "one change: {seen:#?}");
            let zoom = here().unwrap().0.borrow().view.zoom;
            assert!(zoom > 1.5, "{zoom}");
        });
    }

    #[test]
    fn an_eink_page_follows_the_song_line_by_line_and_sleeps_between() {
        on_window_thread(|| {
            for button in ["Scroll", "Play"] {
                let app = on_eink("eink-follows", "fast.gp", button == "Play");
                app.press("Screen");
                app.until("the row is gone", is_drawn);
                app.ui.invoke_change_speed(200);
                app.press(button);
                if button == "Play" {
                    app.speaker.until_open(true);
                }
                let first = app.ui.get_cursor();
                assert!(first.shown && first.beat_width == 0.0, "only the line");
                let lines = Rc::new(RefCell::new(vec![first.top]));
                app.until("it has gone down a screen", {
                    let (lines, speaker) = (lines.clone(), app.speaker.clone());
                    move |ui| {
                        assert!(!ui.window().has_active_animations(), "it sleeps");
                        if ui.get_playing() {
                            speaker.play(0.005);
                        }
                        let (c, y) = (ui.get_cursor(), -ui.get_view_y());
                        if *lines.borrow().last().unwrap() != c.top {
                            lines.borrow_mut().push(c.top);
                            // The next line is there to read ahead.
                            assert!(c.top >= y, "{} {y}", c.top);
                            assert!(c.top + 2.0 * c.height < y + ui.get_view_height());
                        }
                        y > ui.get_view_height()
                    }
                });
                // Every line, in order: none was slept through.
                let lines = lines.borrow();
                let step = lines[2] - lines[1];
                assert!(lines.len() > 8, "{lines:?}");
                for two in lines.windows(2).skip(1) {
                    assert!((two[1] - two[0] - step).abs() < 1.0, "{lines:?}");
                }
                app.press(if button == "Play" {
                    "Pause"
                } else {
                    "Stop scrolling"
                });
                let paused = picture(&app.ui);
                assert!(app.ui.get_cursor().beat_width > 0.0, "where it goes on");
                app.wait(600);
                assert_eq!(picture(&app.ui), paused, "nothing is due any more");
            }
        });
    }

    #[test]
    fn the_eink_mode_goes_off_again_and_is_remembered() {
        on_window_thread(|| {
            let data = folder("eink-off");
            {
                let app = App::new(&data);
                app.open("song.gp");
                app.press("Screen");
                app.press("eInk");
            }
            let app = App::new(&data);
            app.until("the song is back", is_drawn);
            assert!(app.ui.global::<Look<'_>>().get_ink() == LookInk::Colour);
            assert!(app.light.get(), "behind the system's bars");
            app.press("Screen");
            app.press("eInk");
            assert!(app.ui.global::<Look<'_>>().get_ink() == LookInk::Mono);
            app.press("Dark page");
            assert!(!app.light.get());
            app.press("Dark page");
            // While it goes on: the cursor then moves by the frame again.
            app.press("Scroll");
            app.press("eInk");
            assert!(app.ui.global::<Look<'_>>().get_ink() == LookInk::Off);
            assert!(!app.light.get());
            app.until("the page is drawn again", is_drawn);
            let start = app.ui.get_cursor();
            app.pass(0.5);
            assert!(app.ui.get_cursor().x > start.x);
            // And the page scrolls under the finger.
            app.ui.set_view_y(-333.0);
            app.until("its tiles are there", is_drawn);
            assert_eq!(app.ui.get_view_y(), -333.0);
        });
    }

    #[test]
    fn a_pinch_zooms_and_is_not_a_tap() {
        use i_slint_core::input::TouchPhase::{Ended, Moved, Started};
        // At once, as a slow phone hands it over, and as slow fingers do it.
        // Fingers that land together may also rest before they move.
        for (pause, rest) in [(0, 0), (30, 0), (120, 0), (0, 200), (30, 200)] {
            on_window_thread(move || {
                let app = App::new(&folder("pinch"));
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                let wait = || {
                    if pause > 0 {
                        app.wait(pause);
                    }
                };
                let fingers = |apart: f32| [(0, 300.0 - apart), (1, 300.0 + apart)];
                for (id, y) in fingers(50.0) {
                    app.touch(id, 200.0, y, Started);
                    wait();
                }
                app.wait(rest);
                for step in 1..10 {
                    for (id, y) in fingers(50.0 + 10.0 * step as f32) {
                        app.touch(id, 200.0, y, Moved);
                    }
                    wait();
                }
                for (id, y) in fingers(140.0) {
                    app.touch(id, 200.0, y, Ended);
                    wait();
                }
                app.until("the page is drawn again", is_drawn);
                let (s, _) = HERE.with_borrow(Clone::clone).unwrap();
                let zoom = s.borrow().view.zoom;
                assert!(
                    zoom > 1.5,
                    "zoom {zoom} with {pause} ms between moves, {rest} ms before"
                );
                assert!(
                    !app.ui.get_cursor().shown,
                    "a tap, at {pause} and {rest} ms"
                );
            });
        }
    }

    /// Plays a little through the speaker and lets the window catch up.
    fn listen(app: &App, seconds: f64) {
        app.speaker.play(seconds);
        app.frames();
    }

    #[test]
    fn plays_from_the_beat_that_was_tapped_and_pauses_where_it_is() {
        on_window_thread(|| {
            let app = App::new(&folder("plays"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            assert!(!app.ui.get_cursor().shown, "no cursor for who only reads");

            // The song is at 120: a beat takes half a second.
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            let start = app.ui.get_cursor();
            assert!(app.speaker.play(0.1) > 0.0, "it sounds");
            listen(&app, 0.5);
            let next = app.ui.get_cursor();
            assert!(next.x > start.x && next.top == start.top, "it moves");
            app.press("Pause");
            let paused = app.ui.get_cursor();
            assert!(!app.ui.get_playing() && paused.shown);
            assert_eq!(app.speaker.play(1.0), 0.0, "silence");
            assert_eq!(app.ui.get_cursor(), paused, "the cursor stays");

            // A tap on the second line of music.
            app.ui
                .invoke_tapped(paused.x, paused.top + paused.height * 2.5);
            let tapped = app.ui.get_cursor();
            assert!(tapped.top > paused.top, "{tapped:?} {paused:?}");
            app.press("Play");
            app.until("it plays there", |ui| ui.get_playing());
            app.speaker.until_open(true);
            listen(&app, 0.2);
            let there = app.ui.get_cursor();
            assert!(there.top == tapped.top && there.x >= tapped.x);
            // And a tap while it plays.
            app.ui.invoke_tapped(start.x, start.top + 5.0);
            listen(&app, 0.2);
            assert_eq!(app.ui.get_cursor().top, start.top);
            assert!(app.ui.get_playing());
        });
    }

    #[test]
    fn the_page_turns_with_the_music_unless_the_user_looks_elsewhere() {
        on_window_thread(|| {
            let app = App::new(&folder("turns"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            // 45 bars of two seconds: far below the first screen.
            listen(&app, 90.0);
            app.until("the page has turned", |ui| ui.get_view_y() < 0.0);
            // The next line too, which is read before it is played.
            let in_sight = |ui: &AppWindow| {
                let (c, y) = (ui.get_cursor(), -ui.get_view_y());
                c.top >= y && c.top + 2.0 * c.height <= y + ui.get_view_height()
            };
            assert!(in_sight(&app.ui));
            // Back to the top by hand: it stays there for the rest of the
            // line, and turns with the next.
            app.ui.set_view_y(0.0);
            listen(&app, 0.1);
            assert_eq!(app.ui.get_view_y(), 0.0);
            listen(&app, 12.0);
            app.until("the next line turns it", in_sight);
        });
    }

    #[test]
    fn scrolls_by_itself_without_a_sound() {
        on_window_thread(|| {
            let app = App::new(&folder("scrolls"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.may_sound.set(false);
            app.press("Scroll");
            assert!(app.ui.get_scrolling() && app.awake.get());
            let start = app.ui.get_cursor();
            assert!(start.shown);
            app.pass(0.5);
            assert!(app.ui.get_cursor().x > start.x, "it moves");
            app.pass(90.0);
            let (c, y) = (app.ui.get_cursor(), -app.ui.get_view_y());
            assert!(y > 0.0, "the page has turned");
            // The line it is at and the one after it.
            assert!(c.top >= y && c.top + c.height * 2.0 < y + app.ui.get_view_height());
            // What stops a sound has nothing to stop.
            silence();
            app.frames();
            assert!(app.ui.get_scrolling());

            app.press("Stop scrolling");
            let paused = app.ui.get_cursor();
            app.pass(10.0);
            assert_eq!(app.ui.get_cursor(), paused);
            app.press("Scroll");
            leaving();
            assert!(!app.ui.get_scrolling(), "leaving pauses it");
            // The system was never asked for anything.
            assert_eq!(app.sounding.get(), None);
            assert!(HERE.with_borrow(|h| h.as_ref().unwrap().0.borrow().sound.is_none()));
        });
    }

    #[test]
    fn playing_and_scrolling_take_over_from_each_other() {
        on_window_thread(|| {
            let app = App::new(&folder("take-over"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Scroll");
            app.pass(21.0);
            // During a call it can't play, and the page goes on.
            app.may_sound.set(false);
            app.press("Play");
            assert!(app.ui.get_scrolling() && !app.ui.get_playing());
            app.may_sound.set(true);
            app.press("Play");
            assert!(app.ui.get_playing() && !app.ui.get_scrolling());
            app.speaker.until_open(true);
            listen(&app, 0.1);
            let there = app.ui.get_cursor();
            assert!(there.top > 200.0, "where it had scrolled to: {there:?}");
            app.press("Scroll");
            assert!(app.ui.get_scrolling() && !app.ui.get_playing());
            assert_eq!(app.sounding.get(), Some(false), "the sound is given back");
            app.frames();
            let on = app.ui.get_cursor();
            assert!(on.top == there.top && on.x >= there.x, "{on:?} {there:?}");
        });
    }

    #[test]
    fn the_song_ends_and_plays_again_from_its_start() {
        on_window_thread(|| {
            let app = App::new(&folder("ends"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            let start = app.ui.get_cursor();
            listen(&app, 321.0);
            app.until("it ended", |ui| !ui.get_playing());
            assert_eq!(app.ui.get_cursor(), start);
        });
    }

    #[test]
    fn a_loop_starts_as_a_line_and_its_ends_can_be_dragged() {
        on_window_thread(|| {
            let app = App::new(&folder("loop"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Practice");
            app.press("Loop");
            let line = app.ui.get_loop();
            assert_eq!(line.row_count(), 1);
            let line = line.row_data(0).unwrap();
            app.press("Play");
            app.speaker.until_open(true);
            // Far longer than the line's few bars of two seconds.
            listen(&app, 60.5);
            let cursor = app.ui.get_cursor();
            assert!(app.ui.get_playing(), "a loop never ends");
            assert!(cursor.top + cursor.height <= line.y + line.height + 1.0);
            assert!(cursor.x >= line.x && cursor.x <= line.x + line.width);

            // Its end to the middle of the next line, then its start too: it
            // can't pass the end.
            let next = line.y + line.height + line.height * 1.7;
            app.ui
                .invoke_move_loop(false, line.x + line.width / 2.0, next);
            assert_eq!(app.ui.get_loop().row_count(), 2);
            app.ui
                .invoke_move_loop(true, line.x + line.width - 5.0, next);
            let bar = app.ui.get_loop();
            assert_eq!(bar.row_count(), 1);
            let bar = bar.row_data(0).unwrap();
            assert!(bar.y > line.y && bar.width < line.width / 2.0);
            listen(&app, 9.0);
            let cursor = app.ui.get_cursor();
            assert!(cursor.top >= bar.y - 1.0, "it plays the bar that is left");
            assert!(cursor.x >= bar.x && cursor.x <= bar.x + bar.width);
            app.press("Loop");
            assert_eq!(app.ui.get_loop().row_count(), 0);
        });
    }

    #[test]
    fn plays_slower_and_faster() {
        on_window_thread(|| {
            let app = App::new(&folder("speed"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Practice");
            for _ in 0..10 {
                app.press("Slower");
            }
            assert_eq!(app.ui.get_speed(), 50);
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            let first = app.ui.get_cursor();
            // Half of the first beat, then two and a half beats at 100 %.
            listen(&app, 0.5);
            let slow = app.ui.get_cursor();
            assert_eq!(slow.beat_x, first.beat_x, "still the first beat");
            app.press("Speed");
            assert_eq!(app.ui.get_speed(), 100);
            listen(&app, 1.0);
            assert!(app.ui.get_cursor().beat_x > slow.beat_x);
            app.ui.invoke_change_speed(1000);
            assert_eq!(app.ui.get_speed(), 200);
            app.ui.invoke_change_speed(0);
            assert_eq!(app.ui.get_speed(), 25);
        });
    }

    #[test]
    fn counts_in_and_clicks_with_the_music() {
        on_window_thread(|| {
            let app = App::new(&folder("clicks"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Practice");
            app.press("Count-in");
            assert!(app.ui.get_count_in());
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            let start = app.ui.get_cursor();
            assert!(app.speaker.play(0.1) > 0.0, "a click");
            listen(&app, 1.7);
            assert_eq!(app.ui.get_cursor(), start, "not yet");
            listen(&app, 0.8);
            assert!(app.ui.get_cursor().x > start.x, "after a bar");

            // The test's notes alone, then with the metronome's clicks.
            let notes = app.speaker.play(1.0);
            app.press("Metronome");
            assert!(app.speaker.play(1.0) > notes);
            app.press("Metronome");
            app.speaker.play(0.1);
            assert_eq!(app.speaker.play(1.0), notes);
        });
    }

    #[test]
    fn sounds_only_while_the_system_lets_it() {
        on_window_thread(|| {
            let app = App::new(&folder("lets"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.may_sound.set(false);
            app.press("Play");
            assert!(!app.ui.get_playing(), "during a call");
            assert_eq!(app.sounding.get(), None, "nothing to take back");

            app.may_sound.set(true);
            app.press("Play");
            assert_eq!(app.sounding.get(), Some(true));
            app.speaker.until_open(true);
            listen(&app, 0.2);
            // The headphones are unplugged: it stays stopped, where it was.
            silence();
            app.until("it is silent", |ui| !ui.get_playing());
            assert_eq!(app.sounding.get(), Some(false));
            assert!(app.ui.get_cursor().shown);
            app.sounding.set(None);
            silence();
            leaving();
            assert_eq!(app.sounding.get(), None, "said once");
        });
    }

    #[test]
    fn a_sound_set_is_added_picked_and_removed_while_a_song_plays() {
        on_window_thread(|| {
            let data = folder("add-sounds");
            let app = App::new(&data);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Practice");
            app.press("Sounds");
            assert_eq!(app.ui.get_sounds().row_count(), 0);
            app.press("Add a folder");
            let into = app.asked_sounds.take().unwrap();
            adding("Strat".into());
            app.until("it says so", |ui| ui.get_message() == "Adding Strat…");
            std::fs::create_dir_all(into.join("Strat")).unwrap();
            std::fs::write(into.join("Strat/clean.sfz"), "").unwrap();
            app.press("Play");
            app.speaker.until_open(true);
            listen(&app, 0.2);
            sounds_added(Ok("Strat".into()));
            app.until("it is listed", |ui| ui.get_sounds().row_count() == 1);
            assert_eq!(app.ui.get_panel(), Panel::Sounds);
            assert!(!into.exists(), "nothing is left behind");

            app.press("Strat: clean, electric guitars");
            assert!(app.ui.get_sounds().row_data(0).unwrap().electric);
            assert!(app.ui.get_playing(), "it goes on");
            // With instruments made again for it.
            app.speaker.until_opened(3);
            app.press("Remove Strat: clean");
            assert_eq!(app.ui.get_sounds().row_count(), 0);

            sounds_added(Err("There is no room for it.".into()));
            app.until("it says why", |ui| {
                ui.get_message() == "There is no room for it."
            });
        });
    }

    #[test]
    fn sounds_that_ended_the_app_are_not_loaded_again() {
        on_window_thread(|| {
            let data = folder("too-big");
            std::fs::create_dir_all(data.join("soundfonts")).unwrap();
            std::fs::write(data.join("soundfonts/huge.sfz"), "").unwrap();
            {
                let app = App::new(&data);
                app.open("song.gp");
                app.press("Practice");
                app.press("Sounds");
                app.press("huge, drums");
                // Before the window hears that they are ready.
                app.press("Play");
            }
            let app = App::new(&data);
            assert!(!app.ui.get_sounds().row_data(0).unwrap().drums);
            assert!(app.ui.get_message().contains("memory"));
        });
    }

    #[test]
    fn leaving_or_opening_another_song_stops_the_sound() {
        on_window_thread(|| {
            let app = App::new(&folder("stops"));
            app.open("song.gp");
            app.press("Play");
            app.speaker.until_open(true);
            leaving();
            app.speaker.until_open(false);
            assert!(!app.ui.get_playing());
            app.press("Play");
            app.speaker.until_open(true);
            app.open("other.gp");
            assert!(!app.ui.get_playing() && !app.ui.get_cursor().shown);
        });
    }

    #[test]
    fn a_file_given_before_the_window_waits_for_it() {
        on_window_thread(|| {
            opened(Ok(file("first.gp")));
            opened(Ok(file("second.gp")));
            assert_eq!(given().take(), Some(Ok(file("second.gp"))));
            assert_eq!(given().take(), None);
        });
    }
}
