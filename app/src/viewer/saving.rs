// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side of saving. Changes are kept in the app's own folder as
//! they are made; a file is written only when the user says so, through the
//! system's picker, and the kept changes go only once that has worked.

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use slint::{ModelRc, SharedString, VecModel};

use super::{AppWindow, File, Shared, State, editing, list_recent, on_window, read};
use crate::kept;
use crate::ui::Panel;
use crate::work;

/// The file in the app's own folder that is copied where the user wants it: the
/// system may end the app while its picker is there, and has the file all the
/// same.
pub const SAVING: &str = "saving";

/// The key of what [`SAVING`] is.
const KEY: &str = "saving";

/// A song that is being saved, which another run of the app may have to finish.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct Saving {
    /// The song, by its copy's name. Empty: none.
    copy: String,
    format: String,
    /// Which of its changes it was made of, in the run that `run` tells.
    revision: u64,
    run: u64,
}

/// A song was saved, or a sentence saying why not.
type Saved = Result<(String, Option<String>), String>;

/// The one the window hasn't heard of yet.
static SAVED: Mutex<Option<Saved>> = Mutex::new(None);

/// The system has put the song where the user wanted it, under this name, and
/// can read it again by this address, if by any; or a sentence saying why it
/// hasn't. Any thread may say so, at any time.
pub fn saved(file: Result<(String, Option<String>), String>) {
    *SAVED.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
    on_window(take_saved);
}

/// Whether the open song has changes that aren't in its file.
pub(super) fn is_worked(s: &State) -> bool {
    s.reworked || s.editor.is_modified()
}

/// The song was changed: keeps it as it now is, or no longer when it is as its
/// file again.
pub(super) fn keep(s: &State, ui: &AppWindow) {
    let (Some(d), Some(path)) = (&s.document, &s.work) else {
        kept(ui, Err("there is no room for the song".into()));
        return;
    };
    if is_worked(s) {
        s.keeper.keep(path.clone(), d.score.clone());
    } else {
        s.keeper.forget(path.clone());
    }
    if ui.get_worked() != is_worked(s) {
        list_recent(s, ui);
    }
}

/// Says so when changes can't be kept, until they can.
pub(super) fn kept(ui: &AppWindow, kept: Result<(), String>) {
    const WARNING: &str = "Your changes aren't safe yet. Save them.";
    match kept {
        Ok(()) if ui.get_message() == WARNING => ui.set_message("".into()),
        Ok(()) => {}
        Err(why) => {
            eprintln!("not kept: {why}");
            ui.set_message(WARNING.into());
        }
    }
}

/// Save was pressed: makes the files the song can be saved as, on a thread of
/// their own.
pub(super) fn ask(s: &State) {
    let Some(song) = s.document.clone() else {
        return;
    };
    let (write, revision) = (s.write.clone(), s.revision);
    std::thread::Builder::new()
        .name("write".into())
        .spawn(move || {
            let offers = write(&song);
            // The window changes the song in place once nobody else has it.
            drop(song);
            on_window(move |state, ui| match offers {
                Ok(offers) => offer(state, ui, (revision, offers)),
                Err(why) => ui.set_message(why.into()),
            });
        })
        .expect("the system makes threads");
}

/// Shows what the song can be saved as and what each would lose, unless there
/// is one that loses nothing: that is saved.
fn offer(state: &Shared, ui: &AppWindow, offers: (u64, Vec<crate::document::Offer>)) {
    if state.borrow().revision != offers.0 {
        // It was changed since.
        ask(&state.borrow());
        return;
    }
    let mut lines: Vec<SharedString> = Vec::new();
    let mut list = |title: String, lost: &[String]| {
        lines.push(title.into());
        lines.extend(lost.iter().map(|l| slint::format!("•  {l}")));
    };
    let is_whole = {
        let mut s = state.borrow_mut();
        let left_out = s.document.as_ref().map_or(&[][..], |d| &d.left_out);
        for o in &offers.1 {
            if o.lost.is_empty() {
                list(format!("{} holds all of it.", o.name), &[]);
            } else {
                list(format!("{} can't hold:", o.name), &o.lost);
            }
        }
        if !left_out.is_empty() {
            let name = s.document.as_ref().map_or("", |d| &d.name);
            list(
                format!("Left out when {name} was opened, so gone too:"),
                left_out,
            );
        }
        let is_whole = left_out.is_empty() && offers.1.iter().all(|o| o.lost.is_empty());
        s.offers = offers;
        is_whole
    };
    if is_whole {
        choose(state, ui, 0);
        return;
    }
    let names: Vec<SharedString> = (state.borrow().offers.1.iter())
        .map(|o| slint::format!(".{}", crate::document::extension(&o.name)))
        .collect();
    ui.set_losses(ModelRc::new(VecModel::from(lines)));
    ui.set_formats(ModelRc::new(VecModel::from(names)));
    ui.set_panel(Panel::Save);
}

/// Has the system ask where to save the song, as one of the files offered.
pub(super) fn choose(state: &Shared, ui: &AppWindow, i: usize) {
    ui.set_panel(Panel::None);
    let mut s = state.borrow_mut();
    let (revision, offers) = std::mem::take(&mut s.offers);
    let (Some(offer), Some(song)) = (offers.get(i), s.recent.songs().first()) else {
        return;
    };
    if let Err(e) = work::write(&s.data.join(SAVING), &[&offer.contents]) {
        ui.set_message(slint::format!("{} can't be saved: {e}.", offer.name));
        return;
    }
    let saving = Saving {
        copy: song.copy.clone(),
        format: offer.format.clone(),
        revision,
        run: s.run,
    };
    kept::set(&s.settings, KEY, &saving);
    (s.save)(&offer.name, song.address.as_deref());
}

/// Hears whether a song was saved, once the window knows which song is open.
pub(super) fn take_saved(state: &Shared, ui: &AppWindow) {
    if state.borrow().reading {
        return;
    }
    let saved = (SAVED.lock().unwrap_or_else(PoisonError::into_inner)).take();
    match saved {
        Some(Ok((name, address))) => {
            if let Err(why) = finish(state, ui, name.clone(), address) {
                eprintln!("saved, but {why}");
            }
            eprintln!("saved {name}");
            ui.set_message(slint::format!("{name} is saved."));
        }
        // The changes stay where they are kept.
        Some(Err(why)) => {
            eprintln!("not saved: {why}");
            ui.set_message(why.into());
        }
        None => {}
    }
}

/// The song is the saved file from now on, without changes of its own unless
/// there have been others since.
fn finish(
    state: &Shared,
    ui: &AppWindow,
    name: String,
    address: Option<String>,
) -> Result<(), String> {
    let mut guard = state.borrow_mut();
    let s = &mut *guard;
    let saving: Saving = kept::get(&s.settings, KEY);
    let Some(song) = (s.recent.songs().iter()).find(|song| song.copy == saving.copy) else {
        return Err("the song isn't remembered any more".into());
    };
    let path = s.recent.work(song);
    let is_open = s.document.is_some() && s.work.as_ref() == Some(&path);
    let contents = std::fs::read(s.data.join(SAVING)).map_err(|e| e.to_string())?;
    let file = File {
        name: name.clone(),
        contents,
        address,
    };
    // First the file that the changes are in, then they may go.
    let unused = (s.recent.save_as(&saving.copy, file.clone())).map_err(|e| e.to_string())?;
    unused.iter().for_each(|address| (s.forget)(address));
    kept::set(&s.settings, KEY, &Saving::default());
    let same_run = saving.run == s.run;
    if let Some(d) = s.document.as_mut().filter(|_| is_open) {
        d.name = name;
        d.format = saving.format;
        d.left_out.clear();
    }
    if !is_open {
        s.keeper.forget(path);
    } else if same_run && saving.revision == s.revision {
        s.editor.is_saved();
        s.reworked = false;
        s.keeper.forget(path);
    } else if same_run || s.editor.is_modified() {
        // It was changed since. What the editor takes for the file isn't.
        s.reworked = true;
    } else {
        // The app was started again meanwhile, and opened the song with its
        // changes. They are in the file now.
        s.keeper.forget(path);
        read(s, move || Some((file, None)));
    }
    list_recent(s, ui);
    Ok(())
}

/// Puts the song back as its file is, which can be undone.
pub(super) fn revert(s: &State) {
    let Some(file) = (s.recent.songs().first()).and_then(|song| s.recent.file(song)) else {
        return;
    };
    let (parse, opening) = (s.parse.clone(), s.opening);
    std::thread::Builder::new()
        .name("read".into())
        .spawn(move || {
            let song = parse(&file.name, &file.contents);
            on_window(move |state, ui| match song {
                Ok(song) if state.borrow().opening == opening => {
                    let score = (*song.score).clone();
                    drop(song);
                    let before = state.borrow().revision;
                    editing::change(state, ui, |editor, now| editor.replace(now, score));
                    let mut s = state.borrow_mut();
                    // Not without the pencil, nor while it plays.
                    if s.revision != before {
                        s.editor.is_saved();
                        s.reworked = false;
                        keep(&s, ui);
                    }
                }
                Ok(_) => {}
                Err(why) => ui.set_message(why.into()),
            });
        })
        .expect("the system makes threads");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::folder;
    use crate::opened;
    use crate::testing::{App, Asked, file, on_window_thread};
    use crate::viewer::here;
    use crate::viewer::tests::is_drawn;
    use slint::Model;
    use std::path::Path;

    /// The fret of the first note of the open song.
    fn fret() -> u8 {
        let (state, _) = here().unwrap();
        let s = state.borrow();
        let score = &s.document.as_ref().unwrap().score;
        let beat = &score.tracks[0].staves[0].bars[0].voices[0].beats[0];
        match beat.notes[0].place {
            oxiguitar_model::NotePlace::Fretted { fret, .. } => fret,
            oxiguitar_model::NotePlace::Pitched(_) => panic!("it is on a string"),
        }
    }

    /// Opens a song, takes the pencil and writes a note.
    fn edited(app: &App, name: &str, address: Option<&str>) {
        opened(Ok(File {
            address: address.map(str::to_owned),
            ..file(name)
        }));
        let there = name.to_owned();
        app.until("the song is open", move |ui| {
            ui.get_recent().row_data(0).is_some_and(|t| t == there) && is_drawn(ui)
        });
        app.press("Edit");
        app.press("Write 4");
        assert_eq!(fret(), 4);
        app.until("it is drawn", is_drawn);
    }

    /// What is kept in the app's folder, once it is.
    fn works(data: &Path) -> usize {
        here().unwrap().0.borrow().keeper.finish();
        (std::fs::read_dir(data.join("recent")).unwrap())
            .filter(|f| f.as_ref().unwrap().path().extension() == Some("work".as_ref()))
            .count()
    }

    fn asked(app: &App) -> Asked {
        app.until("the system is asked", {
            let asked = app.asked_save.clone();
            move |_| {
                let now = asked.take();
                let is_there = now.is_some();
                asked.set(now);
                is_there
            }
        });
        app.asked_save.take().unwrap()
    }

    fn says(app: &App, what: &str) {
        let what = what.to_owned();
        app.until("it says so", move |ui| ui.get_message() == what);
    }

    #[test]
    fn changes_are_kept_as_they_are_made_and_are_there_at_the_next_start() {
        on_window_thread(|| {
            let data = folder("kept-work");
            {
                let app = App::new(&data);
                edited(&app, "song.gp", None);
                // Nobody tells the app that it ends.
                assert_eq!(works(&data), 1);
                assert!(app.ui.get_worked());
            }
            let app = App::new(&data);
            app.until("the song is back", is_drawn);
            assert_eq!(fret(), 4);
            assert!(app.ui.get_worked() && !app.ui.get_editing());

            // Another song and back, from the list and as a file.
            for from_list in [true, false] {
                app.open("other.gp");
                assert_eq!(fret(), 3);
                assert!(!app.ui.get_worked());
                let marks: Vec<bool> = app.ui.get_recent_worked().iter().collect();
                assert_eq!(marks, [false, true]);
                if from_list {
                    app.press("Files");
                    app.press("song.gp");
                    app.until("it is open", |ui| {
                        ui.get_recent().row_data(0).is_some_and(|t| t == "song.gp")
                    });
                } else {
                    app.open("song.gp");
                }
                assert_eq!(fret(), 4);
            }
        });
    }

    #[test]
    fn a_song_as_its_file_again_is_not_kept() {
        on_window_thread(|| {
            let data = folder("undone-work");
            let app = App::new(&data);
            edited(&app, "song.gp", None);
            app.press("Undo");
            assert_eq!((fret(), works(&data)), (3, 0));
            assert!(!app.ui.get_worked());
            app.press("Redo");
            assert_eq!((fret(), works(&data)), (4, 1));

            // All at once, and that can be undone too.
            app.press("Files");
            app.press("Back to the file");
            app.until("it is as the file", |_| fret() == 3);
            assert_eq!(works(&data), 0);
            assert!(!app.ui.get_worked());
            app.press("Undo");
            assert_eq!((fret(), works(&data)), (4, 1));
            // Reading only, no touch can do it.
            app.press("Edit");
            app.press("Files");
            let mut found = i_slint_backend_testing::ElementHandle::find_by_accessible_label(
                &app.ui,
                "Back to the file",
            );
            assert!(found.next().is_none());
        });
    }

    #[test]
    fn a_song_its_format_holds_is_saved_without_a_question() {
        on_window_thread(|| {
            let data = folder("save");
            let app = App::new(&data);
            edited(&app, "song.gp", Some("here"));
            app.press("Files");
            app.press("Save");
            assert_eq!(asked(&app), ("song.gp".into(), Some("here".into())));
            assert_eq!(app.ui.get_panel(), Panel::None);
            assert!(data.join(SAVING).is_file());

            // It went wrong, and nothing is lost.
            saved(Err("The disk is full.".into()));
            says(&app, "The disk is full.");
            assert_eq!((fret(), works(&data)), (4, 1));
            assert!(app.ui.get_worked());

            // The picker was left without a word, and later it works.
            app.press("Files");
            app.press("Save");
            asked(&app);
            saved(Ok(("mine.gp".into(), Some("there".into()))));
            says(&app, "mine.gp is saved.");
            assert_eq!((fret(), works(&data)), (4, 0));
            assert!(!app.ui.get_worked());
            {
                let (state, _) = here().unwrap();
                let s = state.borrow();
                let song = &s.recent.songs()[0];
                assert_eq!(song.name, "mine.gp");
                assert_eq!(song.address.as_deref(), Some("there"));
                assert_eq!(s.recent.songs().len(), 1);
                assert_eq!(app.ui.get_recent().row_data(0).unwrap(), "mine.gp");
            }
            // What is said doesn't cover the sheet, and is there after it.
            let is_seen = || {
                let what = "mine.gp is saved.";
                let mut found =
                    i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, what);
                found.next().is_some()
            };
            assert!(is_seen());
            app.press("Files");
            assert!(!is_seen());
            crate::back();
            app.until("it is put away", |ui| ui.get_panel() == Panel::None);
            assert!(is_seen());
            // Before the change it isn't as the file any more.
            app.press("Undo");
            assert_eq!((fret(), works(&data)), (3, 1));
        });
    }

    #[test]
    fn what_a_format_cannot_hold_is_said_first() {
        on_window_thread(|| {
            let data = folder("lossy");
            let app = App::new(&data);
            edited(&app, "song.gp5", None);
            let choose = || {
                app.press("Files");
                app.press("Save");
                app.until("it asks", |ui| ui.get_panel() == Panel::Save);
            };
            choose();
            let lines: Vec<_> = app.ui.get_losses().iter().collect();
            assert_eq!(
                lines,
                [
                    "song.gp5 can't hold:",
                    "•  colours (bar 1)",
                    "song.gp holds all of it."
                ]
            );
            assert!(app.asked_save.take().is_none(), "nothing before a choice");
            crate::back();
            app.until("it is put away", |ui| ui.get_panel() == Panel::None);
            assert!(app.ui.get_worked());

            choose();
            app.press("Save as .gp");
            assert_eq!(asked(&app).0, "song.gp");
            saved(Ok(("song.gp".into(), None)));
            says(&app, "song.gp is saved.");
            // From now on it is the other file, which holds everything.
            app.press("Write 1");
            app.press("Files");
            app.press("Save");
            assert_eq!(asked(&app).0, "song.gp");
        });
    }

    #[test]
    fn a_change_made_while_a_song_is_saved_stays() {
        on_window_thread(|| {
            let data = folder("changed-while");
            let app = App::new(&data);
            edited(&app, "song.gp", None);
            app.press("Files");
            app.press("Save");
            asked(&app);
            app.press("Write 2");
            saved(Ok(("song.gp".into(), None)));
            says(&app, "song.gp is saved.");
            assert!(app.ui.get_worked());
            assert_eq!((fret(), works(&data)), (2, 1));
            // Even as the file was before: it isn't any more.
            app.press("Undo");
            app.press("Undo");
            assert_eq!((fret(), works(&data)), (3, 1));
        });
    }

    #[test]
    fn a_song_saved_after_the_app_was_ended_is_saved() {
        on_window_thread(|| {
            let data = folder("ended-while");
            {
                let app = App::new(&data);
                edited(&app, "song.gp3", None);
                app.press("Files");
                app.press("Save");
                assert_eq!(asked(&app).0, "song.gp");
                assert_eq!(works(&data), 1);
            }
            // The system tells the next one, before it has a window.
            saved(Ok(("song.gp".into(), Some("there".into()))));
            let app = App::new(&data);
            says(&app, "song.gp is saved.");
            app.until("it is open", |ui| {
                ui.get_recent().row_data(0).is_some_and(|t| t == "song.gp") && is_drawn(ui)
            });
            assert_eq!(works(&data), 0);
            assert!(!app.ui.get_worked());
        });
    }

    #[test]
    fn a_change_that_cannot_be_kept_is_said() {
        on_window_thread(|| {
            let data = folder("not-kept");
            let app = App::new(&data);
            edited(&app, "song.gp", None);
            assert_eq!(works(&data), 1);
            // As with a full disk: nothing can be written there.
            let folder = data.join("recent");
            std::fs::rename(&folder, data.join("away")).unwrap();
            app.press("Write 1");
            says(&app, "Your changes aren't safe yet. Save them.");
            assert_eq!(fret(), 1, "it goes on");
            std::fs::rename(data.join("away"), &folder).unwrap();
            app.press("Write 2");
            says(&app, "");
            assert_eq!(works(&data), 1);
        });
    }
}
