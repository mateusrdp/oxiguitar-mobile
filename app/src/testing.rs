// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window in tests: without a screen, on Slint's testing backend.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use oxiguitar_model::{Bar, Beat, Duration as Length, MasterBar, Note, NoteValue};
use oxiguitar_model::{Score, Staff, Track, Voice};
use slint::{ComponentHandle, Model, PhysicalSize, Timer, TimerMode};

use crate::document::Document;
use crate::kept;
use crate::recent::File;
use crate::ui::AppWindow;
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
        resume_unwind(why);
    }
}

/// The app, as large as a phone, over the folder `data`.
pub(crate) struct App {
    pub(crate) ui: AppWindow,
    /// What the app last said of [`System::covered`].
    pub(crate) covered: Rc<Cell<bool>>,
}

impl App {
    pub(crate) fn new(data: &Path) -> App {
        let covered = Rc::new(Cell::new(false));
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
        };
        let parse = Arc::new(|name: &str, _: &[u8]| Ok(song(name)));
        let ui = window(system, kept::load(data), parse).unwrap();
        ui.window().set_size(PhysicalSize::new(411, 860));
        ui.show().unwrap();
        App { ui, covered }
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

    /// Runs the window until something holds.
    pub(crate) fn until(&self, what: &str, holds: impl Fn(&AppWindow) -> bool + 'static) {
        let late = Instant::now() + Duration::from_secs(60);
        let (timer, ui) = (Timer::default(), self.ui.as_weak());
        let held = Rc::new(Cell::new(false));
        timer.start(TimerMode::Repeated, Duration::from_millis(5), {
            let held = held.clone();
            move || {
                held.set(ui.upgrade().is_some_and(|ui| holds(&ui)));
                if held.get() || Instant::now() > late {
                    slint::quit_event_loop().unwrap();
                }
            }
        });
        slint::run_event_loop_until_quit().unwrap();
        assert!(held.get(), "never: {what}");
    }
}

/// A file whose contents are its own name.
pub(crate) fn file(name: &str) -> File {
    File {
        name: name.to_owned(),
        contents: name.into(),
        address: None,
    }
}

/// Two tracks, "First" and "Second", of 160 bars of quarter notes.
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
    Document {
        name: name.to_owned(),
        score: Arc::new(Score {
            master_bars: vec![MasterBar::default(); 160],
            tracks: vec![track("First"), track("Second")],
            ..Score::new()
        }),
    }
}
