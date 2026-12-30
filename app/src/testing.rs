// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window in tests: without a screen, on Slint's testing backend.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use i_slint_core::input::TouchPhase;
use oxiguitar_host::api::event::Selection;
use oxiguitar_model::{Bar, Beat, Duration as Length, MasterBar, Note, NoteValue};
use oxiguitar_model::{Score, Staff, Track, Voice};
use oxiguitar_play::engine::Buffers;
use oxiguitar_play::realtime::{PitchPoint, RtEvent, RtEventKind};
use oxiguitar_play::{Route, Schedule, Slot, Source, Sources, Timeline};
use slint::{ComponentHandle, Model, PhysicalSize, Timer, TimerMode};

use crate::document::{CopiedText, Document, Offer};
use crate::kept;
use crate::recent::File;
use crate::sound::{CAPACITY, Fill, Lost, Output, Prepare, Prepared, RATE};
use crate::touch::Touches;
use crate::ui::{AppWindow, Language};
use crate::viewer::{System, opened, window};

type Job = Box<dyn FnOnce() + Send>;

/// Runs a test on the window's thread. A process has one, as an app does, so
/// tests take turns there.
pub(crate) fn on_window_thread(test: impl FnOnce() + Send + 'static) {
    static THREAD: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let (to, jobs) = channel::<Job>();
        std::thread::spawn(move || {
            init_integration_test_with_system_time();
            for job in jobs {
                job();
            }
        });
        Mutex::new(to)
    });
    let (done, ended) = channel();
    let job = Box::new(move || {
        let _ = done.send(catch_unwind(AssertUnwindSafe(test)));
    });
    thread.lock().unwrap().send(job).unwrap();
    if let Err(why) = ended.recv().unwrap() {
        // The harness shows what a test's own thread writes, and the panic was
        // on the window's.
        let text = (why.downcast_ref::<String>().map(String::as_str))
            .or_else(|| why.downcast_ref::<&str>().copied());
        eprintln!("on the window's thread: {}", text.unwrap_or("a panic"));
        resume_unwind(why);
    }
}

/// A name for a song's file, and the address of the one to begin at.
pub(crate) type Asked = (String, Option<String>);

/// The app, as large as a phone, over the folder `data`.
pub(crate) struct App {
    pub(crate) ui: AppWindow,
    /// What the app last said of [`System::covered`].
    pub(crate) covered: Rc<Cell<bool>>,
    pub(crate) speaker: Speaker,
    /// Whether the system lets the app sound, and what the app last said of
    /// [`System::sounding`].
    pub(crate) may_sound: Rc<Cell<bool>>,
    pub(crate) sounding: Rc<Cell<Option<bool>>>,
    /// What the app last said of [`System::awake`].
    pub(crate) awake: Rc<Cell<bool>>,
    /// What the app last said of [`System::light`].
    pub(crate) light: Rc<Cell<bool>>,
    /// How far the app's clock is ahead of the computer's.
    ahead: Rc<Cell<Duration>>,
    /// What the song was last asked to be saved as, and near which file.
    pub(crate) asked_save: Rc<Cell<Option<Asked>>>,
    /// What was last put on the system's clipboard.
    pub(crate) copied: Rc<RefCell<Option<String>>>,
    /// The folder a sound set was last asked for.
    pub(crate) asked_sounds: Rc<Cell<Option<PathBuf>>>,
    touches: Touches,
}

impl App {
    pub(crate) fn new(data: &Path) -> App {
        App::sized(data, 411, 860)
    }

    /// The app on a screen of another size, in logical pixels.
    pub(crate) fn sized(data: &Path, width: u32, height: u32) -> App {
        let covered = Rc::new(Cell::new(false));
        let speaker = Speaker::default();
        let may_sound = Rc::new(Cell::new(true));
        let sounding = Rc::new(Cell::new(None));
        let awake = Rc::new(Cell::new(false));
        let light = Rc::new(Cell::new(false));
        let asked_sounds = Rc::new(Cell::new(None));
        let asked_save = Rc::new(Cell::new(None));
        let copied = Rc::new(RefCell::new(None));
        let system = System {
            data: data.to_owned(),
            cache: data.join("cache"),
            pick: Box::new(|| {}),
            covered: Box::new({
                let covered = covered.clone();
                move |over| covered.set(over)
            }),
            read: Arc::new(|address| (address == "there").then(|| b"changed since".to_vec())),
            forget: Box::new(|_| {}),
            save: Box::new({
                let asked = asked_save.clone();
                move |name, near| asked.set(Some((name.to_owned(), near.map(str::to_owned))))
            }),
            copy: Box::new({
                let copied = copied.clone();
                move |text| {
                    copied.replace(Some(text.to_owned()));
                }
            }),
            output: speaker.output(),
            awake: Box::new({
                let awake = awake.clone();
                move |on| awake.set(on)
            }),
            light: Box::new({
                let light = light.clone();
                move |on| light.set(on)
            }),
            pick_sounds: Box::new({
                let asked = asked_sounds.clone();
                move |_, into| asked.set(Some(into))
            }),
            sounding: Box::new({
                let (may, said) = (may_sound.clone(), sounding.clone());
                move |on| {
                    let may = may.get() || !on;
                    if may {
                        said.set(Some(on));
                    }
                    may
                }
            }),
        };
        let ahead = Rc::new(Cell::new(Duration::ZERO));
        let now = Rc::new({
            let ahead = ahead.clone();
            move || Instant::now() + ahead.get()
        });
        let parse = Arc::new(|name: &str, _: &[u8]| Ok(song(name)));
        let write = Arc::new(|song: &Document| Ok(offers(song)));
        let ui = window(
            system,
            kept::load(data),
            parse,
            write,
            Box::new(as_text),
            Box::new(prepare),
            now,
        )
        .unwrap();
        ui.window().set_size(PhysicalSize::new(width, height));
        ui.show().unwrap();
        App {
            ui,
            covered,
            speaker,
            may_sound,
            sounding,
            awake,
            light,
            ahead,
            asked_save,
            copied,
            asked_sounds,
            touches: Touches::default(),
        }
    }

    /// Has the app's clock go on at once, and the window catch up.
    pub(crate) fn pass(&self, seconds: f64) {
        self.ahead
            .set(self.ahead.get() + Duration::from_secs_f64(seconds));
        self.frames();
    }

    /// Lets the window draw what has changed.
    pub(crate) fn frames(&self) {
        // Two: a clock is read in one, and drawn by the next.
        let (n, drawn) = (Rc::new(Cell::new(0)), 2);
        self.until("frames are drawn", move |_| {
            n.set(n.get() + 1);
            n.get() > drawn
        });
    }

    /// Opens [`song`] under a name, and waits for it.
    pub(crate) fn open(&self, name: &str) {
        opened(Ok(file(name)));
        let name = name.to_owned();
        self.until("the song is open", move |ui| {
            ui.get_has_document() && ui.get_recent().row_data(0).is_some_and(|t| t == name)
        });
    }

    /// Presses the button, or the line of a list, with this name.
    pub(crate) fn press(&self, name: &str) {
        let mut found = ElementHandle::find_by_accessible_label(&self.ui, name);
        let button = found
            .next()
            .unwrap_or_else(|| panic!("no button is called {name}"));
        button.invoke_accessible_default_action();
    }

    /// One finger does something at a place of the window.
    pub(crate) fn touch(&self, id: i32, x: f32, y: f32, phase: TouchPhase) {
        self.touches.touch(self.ui.window(), id, x, y, phase);
    }

    /// Runs the window for some milliseconds.
    pub(crate) fn wait(&self, ms: u64) {
        let over = Instant::now() + Duration::from_millis(ms);
        self.until("time passes", move |_| Instant::now() >= over);
    }

    /// Runs the window until something holds.
    pub(crate) fn until(&self, what: &str, holds: impl Fn(&AppWindow) -> bool + 'static) {
        let late = Instant::now() + Duration::from_secs(60);
        let (timer, ui) = (Timer::default(), self.ui.as_weak());
        let (held, mut over) = (Rc::new(Cell::new(false)), false);
        timer.start(TimerMode::Repeated, Duration::from_millis(5), {
            let held = held.clone();
            move || {
                // On a busy computer the loop comes round again before it ends.
                // Told twice to end, it would end the next wait too.
                if over {
                    return;
                }
                held.set(ui.upgrade().is_some_and(|ui| holds(&ui)));
                over = held.get() || Instant::now() > late;
                if over {
                    slint::quit_event_loop().unwrap();
                }
            }
        });
        slint::run_event_loop_until_quit().unwrap();
        assert!(held.get(), "never: {what}");
    }
}

impl Drop for App {
    /// A window that is shown keeps itself, and would go on playing beside the
    /// next test's.
    fn drop(&mut self) {
        let _ = self.ui.hide();
    }
}

/// What a song can be saved as: a "gp" holds everything, and any other format
/// loses something, "gp3" even all of it. Its contents are its title.
fn offers(song: &Document) -> Vec<Offer> {
    let title = song.score.info.title.clone();
    let offer = |format: &str, lost: &[&str]| Offer {
        name: Path::new(&song.name)
            .with_extension(format)
            .to_string_lossy()
            .into_owned(),
        contents: title.clone().into_bytes(),
        format: format.into(),
        lost: lost.iter().map(|&l| l.into()).collect(),
    };
    match song.format.as_str() {
        "gp" | "gp3" => vec![offer("gp", &[])],
        other => vec![offer(other, &["colours (bar 1)"]), offer("gp", &[])],
    }
}

/// Which bars were asked for as text, without the plugin that writes them.
fn as_text(score: &Score, selection: Selection, language: Language) -> Result<CopiedText, String> {
    let (track, first, last) = match selection {
        Selection::Caret { track, bar, .. } => (track, bar, bar),
        Selection::Beats {
            track, from, to, ..
        } => (track, from.bar, to.bar),
        Selection::Bars { .. } => return Err("the app selects no whole bars".into()),
    };
    let name = &score.tracks[track as usize].name;
    Ok(CopiedText {
        text: format!("{name}: bars {first} to {last} as {language:?}"),
        said: format!("Copied bars {first} to {last}."),
    })
}

/// A file whose contents are its own name.
pub(crate) fn file(name: &str) -> File {
    File {
        name: name.to_owned(),
        contents: name.into(),
        address: None,
    }
}

/// Two tracks, "First" and "Second", of 160 bars of quarter notes: at 120, or
/// so fast that a line of music lasts a moment in a song called "fast.gp".
pub(crate) fn song(name: &str) -> Document {
    let beat = Beat {
        duration: Length::new(NoteValue::Quarter),
        notes: vec![Note::fretted(1, 3)],
        ..Beat::default()
    };
    let bar = Bar {
        voices: vec![Voice {
            beats: vec![beat; 4],
        }],
        ..Bar::default()
    };
    let track = |name: &str| Track {
        name: name.into(),
        staves: vec![Staff {
            tuning: Staff::standard_guitar_tuning(),
            bars: vec![bar.clone(); 160],
            ..Staff::default()
        }],
        ..Track::default()
    };
    let score = Score {
        initial_tempo: if name == "fast.gp" { 1800.0 } else { 120.0 },
        master_bars: vec![MasterBar::default(); 160],
        tracks: vec![track("First"), track("Second")],
        ..Score::new()
    };
    Document::new(name, score)
}

/// An output that plays only when a test tells it to.
#[derive(Clone, Default)]
pub(crate) struct Speaker(Arc<(Mutex<Wires>, Condvar)>);

#[derive(Default)]
struct Wires {
    open: Option<(Fill, Lost)>,
    /// How many times it was opened.
    opened: usize,
}

impl Speaker {
    pub(crate) fn output(&self) -> Output {
        /// Closes the speaker when the app lets go of it.
        struct Stream(Speaker);
        impl Drop for Stream {
            fn drop(&mut self) {
                self.0.change(|w| w.open = None);
            }
        }
        let speaker = self.clone();
        Arc::new(move |fill, lost| {
            speaker.change(|w| {
                w.open = Some((fill, lost));
                w.opened += 1;
            });
            Ok(Box::new(Stream(speaker.clone())))
        })
    }

    fn change(&self, f: impl FnOnce(&mut Wires)) {
        f(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }

    fn until(&self, holds: impl Fn(&Wires) -> bool) {
        let wires = self.0.0.lock().unwrap();
        let waited = (self.0.1).wait_timeout_while(wires, Duration::from_secs(60), |w| !holds(w));
        assert!(!waited.unwrap().1.timed_out(), "the output never changed");
    }

    pub(crate) fn until_open(&self, open: bool) {
        self.until(|w| w.open.is_some() == open);
    }

    pub(crate) fn until_opened(&self, times: usize) {
        self.until(|w| w.opened == times && w.open.is_some());
    }

    pub(crate) fn is_open(&self) -> bool {
        self.0.0.lock().unwrap().open.is_some()
    }

    /// Plays this many seconds, 10 ms at a time, and says how loud the
    /// loudest frame was.
    pub(crate) fn play(&self, seconds: f64) -> f32 {
        let mut out = [0.0; RATE as usize / 100 * 2];
        let mut loudest = 0.0f32;
        for _ in 0..(seconds * 100.0).round() as usize {
            let mut wires = self.0.0.lock().unwrap();
            let (fill, _) = wires.open.as_mut().expect("the output is open");
            fill(&mut out, 0);
            loudest = out.iter().fold(loudest, |a, b| a.max(b.abs()));
        }
        loudest
    }

    /// The output stops by itself.
    pub(crate) fn unplug(&self) {
        let wires = self.0.0.lock().unwrap();
        let (_, lost) = wires.open.as_ref().expect("the output is open");
        lost();
    }
}

/// Instruments for [`song`] without a plugin: each note is a click on its
/// first frame.
pub(crate) fn prepare() -> Prepare {
    struct Clicks;
    impl Source for Clicks {
        fn render(
            &mut self,
            events: &[RtEvent],
            _: &[PitchPoint],
            _: f64,
            _: f64,
            _: bool,
            out: &mut Buffers,
        ) {
            let struck = events.iter().any(|e| e.kind == RtEventKind::NOTE_ON);
            if let Some((left, _)) = out.track(0)
                && struck
                && let Some(first) = left.first_mut()
            {
                *first = 0.5;
            }
        }
    }
    Box::new(|score, anew| {
        let timeline = Timeline::new(score);
        let routes = vec![Some(Route { source: 0, slot: 0 }); score.tracks.len() * 2];
        Ok(Prepared {
            sources: anew
                .then(|| Sources::new(vec![Slot::new(Box::new(Clicks), vec![0], CAPACITY)])),
            schedule: Schedule::new(&timeline, &routes, 1),
            timeline,
            silent: Vec::new(),
        })
    })
}
