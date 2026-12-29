// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side of the pencil: a tap puts the caret, buttons change the
//! song there, and the page shows it. With the pencil off nothing here runs.

use std::sync::Arc;

use oxiguitar_edit::{Command, Effect};
use oxiguitar_model::{Score, Tuplet};
use slint::{Model, ModelRc, VecModel};

use super::{AppWindow, Shared, State, lay_out, playing, saving, still};
use crate::cursor::MARGIN;
use crate::editor::{self, Editor};
use crate::kept;
use crate::player::At;
use crate::ui::{Caret, Language, Marks, Panel, Stretch, Tool};

/// Takes the pencil up, where the player is if that is in sight, else at the
/// top of the view; or puts it down.
pub(super) fn switch(state: &Shared, ui: &AppWindow) {
    playing::stop(state, ui);
    let (bar, at) = playing::in_sight(state, ui);
    {
        let mut s = state.borrow_mut();
        if s.editor.is_on() {
            // Playing goes on from there, as it did while editing.
            to_caret(&mut s);
            s.editor.put_down();
        } else {
            let State {
                editor,
                document: Some(document),
                tracks,
                ..
            } = &mut *s
            else {
                return;
            };
            let at = at.unwrap_or(At { bar, offset: 0.0 });
            let track = tracks.first().copied().unwrap_or(0);
            editor.take_up(&document.score, track, at);
        }
        show(&s, ui);
        playing::show_cursor(&s, ui);
        playing::show_controls(&s, ui);
    }
    follow(state, ui);
}

/// Has the player at the caret, if there is one.
pub(super) fn to_caret(s: &mut State) {
    if let (Some(caret), Some(d)) = (s.editor.caret(), &s.document) {
        s.player.go_to(editor::place_of(&d.score, caret));
    }
}

/// The page was tapped, at a point in its pixels: the caret goes there.
pub(super) fn tapped(state: &Shared, ui: &AppWindow, x: f32, y: f32) {
    let mut s = state.borrow_mut();
    let string = s.editor.caret().map_or(1, |c| c.string);
    let caret = playing::on_sheet(&s, ui, x, y).and_then(|point| {
        let score = &s.document.as_ref()?.score;
        editor::caret_at(score, &s.hits, point, string)
    });
    if let Some(caret) = caret {
        s.editor.go_to(caret);
        show(&s, ui);
        playing::show_cursor(&s, ui);
        playing::show_controls(&s, ui);
    }
    drop(s);
    follow(state, ui);
}

/// Changes the song. `change` says whether it did. Nothing is changed while
/// it plays or scrolls, whoever asks.
pub(super) fn change(
    state: &Shared,
    ui: &AppWindow,
    change: impl FnOnce(&mut Editor, &mut Score) -> bool,
) {
    let changed = {
        let mut s = state.borrow_mut();
        let State {
            editor,
            document: Some(document),
            player,
            ..
        } = &mut *s
        else {
            return;
        };
        if !editor.is_on() || player.goes() {
            return;
        }
        // Copied only while another thread still reads the last one.
        let changed = change(editor, Arc::make_mut(&mut document.score));
        if changed {
            s.revision += 1;
            saving::keep(&s, ui);
        }
        show(&s, ui);
        playing::show_cursor(&s, ui);
        if !changed {
            // It may have let go of a selection.
            playing::show_controls(&s, ui);
        }
        changed
    };
    if changed {
        // The caret is followed once the page is there.
        lay_out(state, ui);
    } else {
        follow(state, ui);
    }
}

/// A key of the strip was pressed: its note is written at the caret and heard,
/// with the others of its beat.
pub(super) fn write(state: &Shared, ui: &AppWindow, key: u8) {
    change(state, ui, |editor, score| editor.write(score, key));
    hear(state);
}

/// Plays the caret's beat.
fn hear(state: &Shared) {
    let mut s = state.borrow_mut();
    if s.player.goes() {
        return;
    }
    // Also when it was there already.
    let alone = (s.editor.caret()).and_then(|caret| {
        let score = &s.document.as_ref()?.score;
        Some((caret.track, editor::beat_alone(score, caret)?))
    });
    if let Some((track, (score, seconds))) = alone {
        playing::try_note(&mut s, score, track, seconds);
    }
}

/// A tool was pressed.
pub(super) fn use_tool(state: &Shared, ui: &AppWindow, tool: Tool) {
    let command = |command| {
        change(state, ui, |editor, score| {
            editor.apply_to_all(score, command)
        })
    };
    match tool {
        Tool::Left => go(state, ui, |score, caret| caret.prev_beat(score)),
        Tool::Up => go(state, ui, |_, caret| caret.string_up()),
        Tool::Down => go(state, ui, |score, caret| caret.string_down(score)),
        Tool::Right => change(state, ui, Editor::next),
        Tool::Rest => change(state, ui, Editor::rest),
        Tool::Tie => change(state, ui, Editor::tie),
        Tool::Longer => command(Command::Longer),
        Tool::Shorter => command(Command::Shorter),
        Tool::Dot => command(Command::Dot),
        Tool::Triplet => command(Command::Tuplet(Tuplet::TRIPLET)),
        Tool::Delete => change(state, ui, Editor::delete),
        Tool::Hammer => command(Command::Effect(Effect::HammerPull)),
        Tool::Slide => command(Command::Effect(editor::SLIDE)),
        // These two are heard in the note alone.
        Tool::Bend => {
            change(state, ui, Editor::bend);
            hear(state);
        }
        // The whole beat is muted if one of its notes is.
        Tool::Mute => {
            command(Command::Effect(Effect::PalmMuteBeat));
            hear(state);
        }
        Tool::Select => select(state, ui),
        Tool::Cut => change(state, ui, Editor::cut),
        Tool::Copy => copy(state, ui),
        Tool::Paste => change(state, ui, Editor::paste),
    }
}

/// Selects the bars of the loop, if there is one, or the caret's, for the two
/// ends to be dragged to where they should be; or nothing again.
fn select(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    if s.player.goes() {
        return;
    }
    let looped = s.player.looped();
    if let State {
        editor,
        document: Some(d),
        ..
    } = &mut *s
    {
        editor.select(&d.score, looped);
    }
    show(&s, ui);
    playing::show_controls(&s, ui);
}

/// An end of the selection was dragged to a point of the page's pixels.
pub(super) fn drag(state: &Shared, ui: &AppWindow, first: bool, x: f32, y: f32) {
    let mut s = state.borrow_mut();
    // It hangs from the staff's bottom corner.
    let beat = playing::on_sheet(&s, ui, x, y - 1.0)
        .and_then(|at| editor::beat_beside(&s.hits, s.editor.selection()?, first, at));
    if beat.is_some_and(|beat| s.editor.drag(first, beat)) {
        playing::show_controls(&s, ui);
    }
}

fn copy(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    if let State {
        editor,
        document: Some(d),
        ..
    } = &mut *s
    {
        editor.copy(&d.score);
    }
    show(&s, ui);
}

/// The key of the language that bars were last copied in.
pub(super) const LANGUAGE: &str = "copies";

/// A language was picked, which stays so: puts the bars of what is selected, or
/// the caret's, on the system's clipboard in it, for another app.
pub(super) fn copy_as_text(state: &Shared, ui: &AppWindow, language: Language) {
    ui.set_panel(Panel::None);
    let s = state.borrow();
    if ui.get_language() != language {
        ui.set_language(language);
        kept::set(&s.settings, LANGUAGE, &language);
    }
    let (Some(d), Some(selection)) = (&s.document, s.editor.told()) else {
        return;
    };
    match (s.copy_as_text)(&d.score, selection, language) {
        Ok(copied) => {
            (s.copy)(&copied.text);
            ui.set_message(copied.said.into());
        }
        Err(why) => ui.set_message(why.into()),
    }
}

/// Where the selected beats are, a stretch for each line of music.
pub(super) fn selected(s: &State) -> Vec<Stretch> {
    let px = s.px(s.size.0);
    let mut lines: Vec<Stretch> = Vec::new();
    let score = s.document.as_ref().map(|d| &d.score);
    for span in (s.editor.selection().zip(score)).map_or(Vec::new(), |(s, score)| s.spans(score)) {
        let at = span.at;
        let Some((sheet, r)) = s.hits.span(at.track, at.staff, at.bar, span.beats) else {
            continue;
        };
        let Some(sheet) = s.sheets.rects.get(sheet) else {
            continue;
        };
        let bar = Stretch {
            x: (sheet.x + r.x) * px,
            y: (sheet.y + r.y) * px,
            width: r.width * px,
            height: r.height * px,
        };
        match lines.last_mut().filter(|line| line.y == bar.y) {
            Some(line) => line.width = bar.x + bar.width - line.x,
            None => lines.push(bar),
        }
    }
    lines
}

/// Moves the caret.
fn go(
    state: &Shared,
    ui: &AppWindow,
    to: impl FnOnce(&Score, oxiguitar_edit::Caret) -> oxiguitar_edit::Caret,
) {
    {
        let mut s = state.borrow_mut();
        let (Some(caret), Some(d)) = (s.editor.caret(), &s.document) else {
            return;
        };
        let to = to(&d.score, caret);
        if s.player.goes() {
            return;
        }
        s.editor.go_to(to);
        show(&s, ui);
        playing::show_cursor(&s, ui);
        playing::show_controls(&s, ui);
    }
    follow(state, ui);
}

/// Shows what the pencil can do.
pub(super) fn show(s: &State, ui: &AppWindow) {
    ui.set_editing(s.editor.is_on());
    let score = s.document.as_ref().map(|d| &d.score);
    let (keys, here) = (s.editor.caret().zip(score)).map_or((Vec::new(), None), |(c, score)| {
        (editor::keys(score, c), editor::key_here(score, c))
    });
    // The same again would draw the strip again.
    if !keys.iter().map(|k| i32::from(*k)).eq(ui.get_keys().iter()) {
        let keys: Vec<i32> = keys.into_iter().map(i32::from).collect();
        ui.set_keys(ModelRc::new(VecModel::from(keys)));
    }
    ui.set_key_here(here.map_or(-1, i32::from));
    let at = s.editor.caret().zip(score);
    let marks = at.map_or(editor::Marks::default(), |(c, score)| {
        editor::marks(score, c)
    });
    ui.set_marks(Marks {
        rest: marks.rest,
        tie: marks.tie,
        dot: marks.dot,
        triplet: marks.triplet,
        hammer: marks.hammer,
        slide: marks.slide,
        bend: marks.bend,
        mute: marks.mute,
    });
    ui.set_can_mark(at.is_some_and(|(_, score)| s.editor.can_mark(score)));
    let selected = s.editor.selection().is_some();
    ui.set_can_delete(at.is_some_and(|(c, score)| selected || editor::deletes(score, c).is_some()));
    ui.set_can_copy(at.is_some_and(|(_, score)| s.editor.can_copy(score)));
    ui.set_can_paste(s.editor.can_paste());
    ui.set_can_undo(s.editor.can_undo());
    ui.set_can_redo(s.editor.can_redo());
}

/// Draws the caret, unless something moves over the page. Until a changed page
/// is engraved the caret stays as it was.
pub(super) fn show_caret(s: &State, ui: &AppWindow) {
    if !s.editor.is_on() || s.player.goes() {
        ui.set_caret(Caret::default());
    } else if s.is_made() && !s.still.is_outdated() {
        ui.set_caret(caret_of(s).unwrap_or_default());
    }
}

fn caret_of(s: &State) -> Option<Caret> {
    let at = editor::found(&s.hits, s.editor.caret()?)?;
    let sheet = s.sheets.rects.get(at.sheet)?;
    let px = s.px(s.size.0);
    // Without tablature it is the whole beat.
    let string = at.string.unwrap_or(at.column);
    Some(Caret {
        shown: true,
        x: (sheet.x + at.column.x) * px,
        width: at.column.width * px,
        top: (sheet.y + at.column.y) * px,
        height: at.column.height * px,
        string_top: (sheet.y + string.y) * px,
        string_height: string.height * px,
    })
}

/// Brings the caret into sight, if it isn't.
pub(super) fn follow(state: &Shared, ui: &AppWindow) {
    let caret = ui.get_caret();
    if !caret.shown {
        return;
    }
    let to = {
        let s = state.borrow();
        let live = ui.get_live();
        let (x, y) = still::sight(&s, ui);
        // No further than it has to: who writes looks at what is around.
        let along = |view: f32, seen: f32, from: f32, long: f32| {
            let (from, to) = (from * live - MARGIN, (from + long) * live + MARGIN);
            view.min(from).max(to - seen).max(0.0)
        };
        let to = (
            along(-x, s.size.0, caret.x, caret.width),
            along(-y, ui.get_view_height(), caret.top, caret.height),
        );
        Some(playing::on_canvas(&s, ui, to)).filter(|to| *to != (x, y))
    };
    if let Some(to) = to {
        playing::look(state, ui, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::folder;
    use crate::testing::{App, on_window_thread};
    use crate::viewer::here;
    use crate::viewer::tests::{is_drawn, on_eink, picture};
    use slint::ComponentHandle;

    /// The song's score, as it now is.
    fn score() -> Arc<Score> {
        let (state, _) = here().unwrap();
        let s = state.borrow();
        s.document.as_ref().unwrap().score.clone()
    }

    /// The track, the bar, the beat and the string of the caret.
    fn at() -> Option<(usize, usize, usize, u8)> {
        let (state, _) = here().unwrap();
        let caret = state.borrow().editor.caret();
        caret.map(|c| (c.track, c.bar, c.beat, c.string))
    }

    fn command(command: Command) {
        let (state, ui) = here().unwrap();
        change(&state, &ui, |editor, score| editor.apply(score, command));
    }

    /// Taps the middle of a beat's string, wherever the page has it.
    fn tap(app: &App, bar: usize, beat: usize, string: u8) {
        let point = {
            let (state, _) = here().unwrap();
            let s = state.borrow();
            let caret = oxiguitar_edit::Caret {
                track: s.tracks[0],
                staff: 0,
                voice: 0,
                bar,
                beat,
                string,
            };
            let found = editor::found(&s.hits, caret).unwrap();
            let there = found.string.unwrap();
            let px = s.px(s.size.0);
            let sheet = s.sheets.rects[found.sheet];
            let x = sheet.x + there.x + there.width / 2.0;
            let y = sheet.y + there.y + there.height / 2.0;
            (x * px, y * px)
        };
        app.ui.invoke_tapped(point.0, point.1);
    }

    #[test]
    fn only_with_the_pencil_a_tap_puts_a_caret_on_a_string_and_a_beat() {
        on_window_thread(|| {
            let app = App::new(&folder("caret"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            let before = score();
            tap(&app, 1, 2, 4);
            assert!(app.ui.get_cursor().shown && !app.ui.get_caret().shown);
            assert_eq!(at(), None);

            // It starts where the player is.
            app.press("Edit");
            assert!(app.ui.get_editing());
            assert_eq!(at(), Some((0, 1, 2, 1)));
            tap(&app, 0, 3, 5);
            assert_eq!(at(), Some((0, 0, 3, 5)));
            let caret = app.ui.get_caret();
            assert!(caret.shown && !app.ui.get_cursor().shown, "one of them");
            assert!(caret.string_top > caret.top && caret.string_height < caret.height / 3.0);
            tap(&app, 0, 1, 5);
            assert!(app.ui.get_caret().x < caret.x);
            assert_eq!(app.ui.get_caret().string_top, caret.string_top);

            // Another track, and the caret on it, at the same place.
            app.press("Tracks");
            app.press("Second");
            app.until("the track is drawn", |ui| {
                ui.get_first_track() == 1 && is_drawn(ui)
            });
            assert_eq!(at(), Some((1, 0, 1, 5)));
            app.press("Edit");
            assert!(!app.ui.get_editing() && !app.ui.get_caret().shown);
            assert!(app.ui.get_cursor().shown, "where it was");
            assert_eq!(score(), before, "nothing was changed");
        });
    }

    #[test]
    fn the_pencil_starts_at_what_is_seen_and_leaves_the_other_buttons_where_they_are() {
        use i_slint_backend_testing::ElementHandle;
        on_window_thread(|| {
            for (width, height) in [
                (411, 860),
                (860, 411),
                (800, 1280),
                (1280, 800),
                (1024, 1366),
                (1366, 1024),
            ] {
                let app = App::sized(&folder("pencil"), width, height);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                app.ui.set_view_y(-900.0);
                app.until("the tiles are there", is_drawn);
                let places = || {
                    ["Hide the buttons", "Files", "Tracks", "Edit", "Play"].map(|name| {
                        let mut found = ElementHandle::find_by_accessible_label(&app.ui, name);
                        let place = found.next().unwrap().absolute_position();
                        (place.x, place.y)
                    })
                };
                let (before, tall) = (places(), app.ui.get_view_y());
                app.press("Edit");
                assert_eq!(places(), before, "at {width} x {height}");
                let (caret, top) = (app.ui.get_caret(), -app.ui.get_view_y());
                assert!(caret.shown && caret.top >= top, "{caret:?} {top}");
                assert!(caret.top + caret.height <= top + app.ui.get_view_height());
                for name in ["Undo", "Redo"] {
                    let mut found = ElementHandle::find_by_accessible_label(&app.ui, name);
                    assert!(found.next().is_some(), "{name} at {width}");
                }
                app.press("Edit");
                assert_eq!(places(), before);
                assert!((app.ui.get_view_y() - tall).abs() < 200.0);
            }
        });
    }

    #[test]
    fn a_change_is_undone_and_redone_and_only_its_line_is_drawn_again() {
        on_window_thread(|| {
            let app = App::sized(&folder("undo"), 800, 1280);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            assert!(!app.ui.get_can_undo() && !app.ui.get_can_redo());
            tap(&app, 1, 1, 2);
            let before = score();
            let tiles = || app.ui.get_tiles().iter().collect::<Vec<_>>();
            let old = tiles();
            command(Command::Fret {
                fret: 7,
                again: false,
            });
            assert_ne!(score(), before);
            // The page is never empty meanwhile.
            let count = old.len();
            app.until("the change is drawn", move |ui| {
                assert!(ui.get_tiles().row_count() >= count);
                is_drawn(ui)
            });
            let now = tiles();
            let other = old.iter().zip(&now).filter(|(a, b)| a.image != b.image);
            let changed = other.count();
            assert!((1..count).contains(&changed), "{changed} of {count} tiles");
            assert!(app.ui.get_can_undo() && !app.ui.get_can_redo());

            app.press("Undo");
            assert_eq!(score(), before);
            assert!(!app.ui.get_can_undo() && app.ui.get_can_redo());
            app.press("Redo");
            assert_ne!(score(), before);
            // Putting the pencil down doesn't forget.
            app.press("Edit");
            app.ui.invoke_undo();
            assert_ne!(score(), before, "nothing changes without the pencil");
            app.press("Edit");
            app.press("Undo");
            assert_eq!(score(), before);
            assert_eq!(at(), Some((0, 1, 1, 2)), "the caret stayed");
        });
    }

    #[test]
    fn nothing_is_changed_while_the_song_goes_on() {
        on_window_thread(|| {
            let app = App::new(&folder("goes-on"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            tap(&app, 2, 1, 2);
            command(Command::Rest);
            app.until("the change is drawn", is_drawn);
            let changed = score();
            let caret = app.ui.get_caret();
            for scrolls in [false, true] {
                let switch = || {
                    if scrolls {
                        app.ui.invoke_scroll();
                    } else {
                        app.ui.invoke_play();
                    }
                };
                switch();
                assert_eq!(
                    (app.ui.get_playing(), app.ui.get_scrolling()),
                    (!scrolls, scrolls)
                );
                assert!(!app.ui.get_caret().shown);
                assert_eq!(app.ui.get_cursor().top, caret.top, "from the caret");
                app.ui.invoke_undo();
                app.press("Write 5");
                command(Command::Rest);
                assert_eq!(score(), changed);
                switch();
                assert_eq!(app.ui.get_caret(), caret, "and it is back");
            }
            // Taking the pencil up stops the song.
            app.press("Edit");
            app.press("Scroll");
            app.press("Edit");
            assert!(!app.ui.get_scrolling() && app.ui.get_editing());
        });
    }

    /// The frets, and strings, of the first voice's beat.
    fn notes(bar: usize, beat: usize) -> Vec<(u8, u8)> {
        let score = score();
        let beat = &score.tracks[0].staves[0].bars[bar].voices[0].beats[beat];
        (beat.notes.iter())
            .filter_map(|n| match n.place {
                oxiguitar_model::NotePlace::Fretted { string, fret } => Some((string, fret)),
                oxiguitar_model::NotePlace::Pitched(_) => None,
            })
            .collect()
    }

    #[test]
    fn one_press_writes_a_fret_and_plays_it_and_a_few_make_a_chord() {
        on_window_thread(|| {
            let app = App::new(&folder("write"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            assert_eq!(app.ui.get_keys().row_count(), 25);
            tap(&app, 1, 2, 1);
            assert_eq!(app.ui.get_key_here(), 3, "the one that is there");
            app.press("Write 5");
            assert_eq!(notes(1, 2), [(1, 5)]);
            assert_eq!(app.ui.get_key_here(), 5);
            assert_eq!(app.sounding.get(), Some(true));
            until_heard(&app);
            assert!(!app.ui.get_playing());
            // A quarter at 120, and no more of the song.
            assert_eq!(app.speaker.play(1.5), 0.0);

            for string in [2, 3] {
                tap(&app, 1, 2, string);
                app.press("Write 0");
                assert_eq!(at(), Some((0, 1, 2, string)), "the caret stays");
            }
            assert_eq!(notes(1, 2), [(1, 5), (2, 0), (3, 0)]);
            // The same again only sounds.
            app.frames();
            app.speaker.play(0.6);
            app.press("Write 0");
            until_heard(&app);
            for _ in 0..3 {
                app.press("Undo");
            }
            assert_eq!(notes(1, 2), [(1, 3)]);
            assert!(!app.ui.get_can_undo());

            // The output closes by itself, and the sound is given back.
            let speaker = app.speaker.clone();
            app.until("it closes", move |_| {
                if speaker.is_open() {
                    speaker.play(0.01);
                }
                !speaker.is_open()
            });
            let sounding = app.sounding.clone();
            app.until("others may sound", move |_| sounding.get() == Some(false));
            // The song then plays as it now is, from the caret.
            app.press("Play");
            app.speaker.until_open(true);
            app.until("the cursor is there", |ui| ui.get_cursor().shown);
            app.frames();
            assert!(app.speaker.play(0.05) > 0.0);
            assert!(app.speaker.play(0.6) > 0.0, "the next beat too");
        });
    }

    /// Waits for a note, which the sound's thread gets ready.
    fn until_heard(app: &App) {
        let speaker = app.speaker.clone();
        app.until("a note is heard", move |_| {
            speaker.is_open() && speaker.play(0.01) > 0.0
        });
    }

    #[test]
    fn notes_written_faster_than_the_sound_gets_ready_are_heard() {
        on_window_thread(|| {
            let app = App::new(&folder("faster"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            for fret in ["Write 1", "Write 2", "Write 4"] {
                app.press(fret);
            }
            until_heard(&app);
            assert_eq!(app.speaker.play(0.6), 0.0, "the last of them alone");
        });
    }

    #[test]
    fn a_note_is_written_in_silence_during_a_call() {
        on_window_thread(|| {
            let app = App::new(&folder("in-call"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.may_sound.set(false);
            app.press("Write 2");
            assert_eq!(notes(0, 0), [(1, 2)]);
            app.frames();
            assert!(!app.speaker.is_open() && app.sounding.get().is_none());
            // One that comes while a note sounds ends it.
            app.may_sound.set(true);
            app.press("Write 0");
            until_heard(&app);
            crate::viewer::silence();
            let sounding = app.sounding.clone();
            app.until("it is given back", move |_| sounding.get() == Some(false));
            assert_eq!(app.speaker.play(0.3), 0.0);
        });
    }

    #[test]
    fn the_strip_scrolls_and_can_be_put_away() {
        use i_slint_backend_testing::ElementHandle;
        use i_slint_core::input::TouchPhase::{Ended, Moved, Started};
        on_window_thread(|| {
            for (width, height, ink) in [
                (411, 860, 0),
                (860, 411, 1),
                (800, 1280, 1),
                (1366, 1024, 0),
            ] {
                let app = App::sized(&folder("strip"), width, height);
                app.open("song.gp");
                (0..ink).for_each(|_| app.ui.invoke_switch_ink());
                app.until("the song is drawn", is_drawn);
                let wide = width > height && height < 600;
                let page = move |ui: &AppWindow| {
                    if wide {
                        ui.get_view_width()
                    } else {
                        ui.get_view_height()
                    }
                };
                let before = page(&app.ui);
                app.press("Edit");
                let touch = if width.min(height) >= 600 { 60.0 } else { 52.0 };
                // A tablet has the other tools beside it.
                let tablet = width.min(height) >= 600;
                let rows = if tablet { 2.0 } else { 1.0 };
                app.until("the strip is there", move |ui| {
                    page(ui) == before - rows * touch
                });
                // Where the open string is, or would be: only those in sight
                // are found.
                let start = || {
                    let found = (0..25u8).find_map(|n| {
                        let name = format!("Write {n}");
                        let mut found = ElementHandle::find_by_accessible_label(&app.ui, &name);
                        Some((f32::from(n) * touch, found.next()?.absolute_position()))
                    });
                    let (before, place) = found.unwrap();
                    if wide {
                        (place.x, place.y - before)
                    } else {
                        (place.x - before, place.y)
                    }
                };
                // Next to the bar, with the open string first, after Delete.
                let (x, y) = start();
                let (w, h) = (width as f32, height as f32);
                assert_eq!(
                    (x, y),
                    if wide {
                        (w - 2.0 * touch, touch)
                    } else {
                        (touch, h - 2.0 * touch)
                    }
                );
                // A finger along it brings the higher ones, and writes none.
                let (x, y) = (x + 20.0, y + 20.0);
                let along = |by: f32| if wide { (x, y + by) } else { (x + by, y) };
                let far = 230.0;
                let (from, to) = (along(far), along(20.0));
                app.touch(0, from.0, from.1, Started);
                for step in 1..=10 {
                    let part = step as f32 / 10.0;
                    let (x, y) = (
                        from.0 + (to.0 - from.0) * part,
                        from.1 + (to.1 - from.1) * part,
                    );
                    app.touch(0, x, y, Moved);
                    app.wait(15);
                }
                app.touch(0, to.0, to.1, Ended);
                app.wait(600);
                let moved = if wide { start().1 } else { start().0 };
                let beside = if tablet { 0.0 } else { touch };
                let all = 25.0 * touch - if wide { h } else { w } + beside;
                assert!(
                    moved < touch - 100.0 && moved >= -all - 0.5,
                    "{moved} of {all} at {width}"
                );
                assert!(!app.ui.get_can_undo());

                app.press("Tools");
                app.until("the strip is gone", move |ui| page(ui) == before);
                assert!(app.ui.get_editing());
                app.press("Tools");
                app.until("the strip is back", move |ui| {
                    page(ui) == before - rows * touch
                });
                app.press("Edit");
                app.until("reading has all the page", move |ui| page(ui) == before);
            }
        });
    }

    /// The value, the dots, whether it is a triplet and a rest.
    fn length(bar: usize, beat: usize) -> (oxiguitar_model::NoteValue, u8, bool, bool) {
        let score = score();
        let beat = &score.tracks[0].staves[0].bars[bar].voices[0].beats[beat];
        let duration = &beat.duration;
        let triplet = duration.tuplets == [Tuplet::TRIPLET];
        let rest = beat.kind == oxiguitar_model::BeatKind::Rest;
        (duration.value, duration.dots, triplet, rest)
    }

    #[test]
    fn rhythm_is_changed_at_the_caret() {
        use oxiguitar_model::NoteValue::{Eighth, Half, Quarter};
        on_window_thread(|| {
            let app = App::sized(&folder("rhythm"), 1366, 1024);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            tap(&app, 1, 1, 1);
            app.press("Shorter");
            assert_eq!(length(1, 1), (Eighth, 0, false, false));
            app.press("Longer");
            app.press("Longer");
            assert_eq!(length(1, 1), (Half, 0, false, false));
            app.press("Undo");
            assert_eq!(length(1, 1), (Quarter, 0, false, false));
            for (tool, there, lit) in [
                (
                    "Dot",
                    (Quarter, 1, false, false),
                    Marks {
                        dot: true,
                        ..Default::default()
                    },
                ),
                (
                    "Triplet",
                    (Quarter, 0, true, false),
                    Marks {
                        triplet: true,
                        ..Default::default()
                    },
                ),
            ] {
                app.press(tool);
                assert_eq!((length(1, 1), app.ui.get_marks()), (there, lit));
                app.press(tool);
                assert_eq!(length(1, 1), (Quarter, 0, false, false));
                assert_eq!(app.ui.get_marks(), Marks::default());
            }
            app.press("Rest");
            assert_eq!(length(1, 1), (Quarter, 0, false, true));
            assert!(app.ui.get_marks().rest && notes(1, 1).is_empty());
            // A rest that is tied is the note before it, held on.
            app.press("Tie");
            assert!(app.ui.get_marks().tie);
            assert_eq!((length(1, 1).3, notes(1, 1)), (false, vec![(1, 3)]));
            app.press("Tie");
            assert!(!app.ui.get_marks().tie);
            assert!(!app.speaker.is_open(), "only a note that is written sounds");
        });
    }

    #[test]
    fn what_is_deleted_depends_on_where_the_caret_is() {
        on_window_thread(|| {
            let app = App::new(&folder("delete"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            tap(&app, 1, 1, 3);
            assert!(!app.ui.get_can_delete(), "no note on this string");
            app.press("Write 2");
            assert!(app.ui.get_can_delete());
            app.press("Delete");
            assert_eq!(notes(1, 1), [(1, 3)]);
            tap(&app, 1, 1, 1);
            app.press("Delete");
            assert!(notes(1, 1).is_empty() && length(1, 1).3, "a rest is left");
            let beats = || score().tracks[0].staves[0].bars[1].voices[0].beats.len();
            assert_eq!(beats(), 4);
            app.press("Delete");
            assert_eq!((beats(), at()), (3, Some((0, 1, 1, 1))));
        });
    }

    #[test]
    fn arrows_go_on_and_add_bars_at_the_end() {
        on_window_thread(|| {
            let app = App::new(&folder("arrows"));
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.press("More tools");
            tap(&app, 0, 3, 1);
            app.press("Next beat");
            assert_eq!(at(), Some((0, 1, 0, 1)));
            app.press("Beat before");
            app.press("String below");
            app.press("String below");
            app.press("String above");
            assert_eq!(at(), Some((0, 0, 3, 2)));
            assert!(!app.ui.get_can_undo(), "moving changes nothing");

            let last = score().bar_count() - 1;
            assert_eq!(last, 159);
            {
                let (state, _) = here().unwrap();
                let mut s = state.borrow_mut();
                let caret = s.editor.caret().unwrap();
                s.editor.go_to(oxiguitar_edit::Caret {
                    bar: last,
                    beat: 3,
                    ..caret
                });
            }
            app.press("Next beat");
            assert_eq!(
                (score().bar_count(), at()),
                (last + 2, Some((0, last + 1, 0, 2)))
            );
            app.press("Next beat");
            assert_eq!(score().bar_count(), last + 2, "none after an empty one");
            // A beat after the other, as long as the one before.
            app.press("Write 1");
            app.press("Shorter");
            for _ in 0..3 {
                app.press("Next beat");
                app.press("Write 1");
            }
            assert_eq!(at(), Some((0, last + 1, 3, 2)));
            assert!((0..4).all(|b| length(last + 1, b).0 == oxiguitar_model::NoteValue::Eighth));
            app.until("the end is there", is_drawn);
            let caret = app.ui.get_caret();
            assert!(
                caret.shown
                    && caret.top + caret.height <= -app.ui.get_view_y() + app.ui.get_view_height()
            );
            // The player knows the new bar.
            app.press("Edit");
            app.press("Scroll");
            app.pass(0.3);
            assert!(app.ui.get_scrolling() && app.ui.get_cursor().shown);
            app.pass(3.0);
            assert!(!app.ui.get_scrolling(), "the song's new end");
        });
    }

    #[test]
    fn a_tablet_shows_every_tool_at_once_and_a_phone_opens_a_row() {
        use i_slint_backend_testing::ElementHandle;
        on_window_thread(|| {
            for (width, height) in [
                (411, 860),
                (860, 411),
                (800, 1280),
                (1280, 800),
                (1024, 1366),
                (1366, 1024),
            ] {
                let tablet = width.min(height) >= 600;
                let app = App::sized(&folder("tools"), width, height);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                app.press("Edit");
                let seen = || {
                    let is_in = |name: &&&str| {
                        let mut found = ElementHandle::find_by_accessible_label(&app.ui, name);
                        found.next().is_some_and(|b| {
                            let (place, size) = (b.absolute_position(), b.size());
                            place.x >= -2.0
                                && place.x + size.width <= width as f32 + 2.0
                                && place.y >= -2.0
                                && place.y + size.height <= height as f32 + 2.0
                        })
                    };
                    TOOLS.iter().filter(is_in).count()
                };
                let more = ElementHandle::find_by_accessible_label(&app.ui, "More tools").count();
                assert_eq!(more, usize::from(!tablet), "at {width}");
                if !tablet {
                    assert_eq!(seen(), 0);
                    app.press("More tools");
                    app.frames();
                    assert!(seen() >= 7, "{} at {width}", seen());
                    app.press("More tools");
                    assert_eq!(seen(), 0);
                } else {
                    assert_eq!(seen(), TOOLS.len(), "at {width} x {height}");
                    // Every one can be hit: they hardly overlap.
                    let mut places: Vec<(i32, i32)> = (TOOLS.iter())
                        .map(|t| {
                            let mut found = ElementHandle::find_by_accessible_label(&app.ui, t);
                            let place = found.next().unwrap().absolute_position();
                            (place.y.round() as i32, place.x.round() as i32)
                        })
                        .collect();
                    places.sort_unstable();
                    let apart = |p: &[(i32, i32)]| p[1].0 - p[0].0 >= 60 || p[1].1 - p[0].1 >= 55;
                    assert!(places.windows(2).all(apart), "{places:?}");
                }
            }
        });
    }

    /// The tools beyond the strip of frets.
    const TOOLS: &[&str] = &[
        "Beat before",
        "String above",
        "String below",
        "Next beat",
        "Rest",
        "Tie",
        "Longer",
        "Shorter",
        "Dot",
        "Triplet",
        "Hammer-on or pull-off",
        "Slide",
        "Bend",
        "Palm mute",
        "Select",
        "Cut",
        "Copy",
        "Paste",
        "Copy as text",
    ];

    /// Which beats are selected.
    fn selected_beats() -> Option<((usize, usize), (usize, usize))> {
        let (state, _) = here().unwrap();
        let selection = state.borrow().editor.selection();
        match selection {
            Some(oxiguitar_edit::Selection::Beats { from, to, .. }) => Some((from, to)),
            _ => None,
        }
    }

    /// Drags an end of the selection to just beside a beat, as a finger does.
    fn drag_to(app: &App, first: bool, bar: usize, beat: usize) {
        tapless(bar, beat, |x, y| {
            let x = if first { x - 4.0 } else { x + 4.0 };
            app.ui.invoke_move_loop(first, x, y);
        });
    }

    /// Where a beat's column is at the staff's bottom, in the page's pixels.
    fn tapless(bar: usize, beat: usize, then: impl Fn(f32, f32)) {
        let point = {
            let (state, _) = here().unwrap();
            let s = state.borrow();
            let caret = oxiguitar_edit::Caret {
                bar,
                beat,
                ..s.editor.caret().unwrap()
            };
            let found = editor::found(&s.hits, caret).unwrap();
            let px = s.px(s.size.0);
            let sheet = s.sheets.rects[found.sheet];
            (
                (sheet.x + found.column.x + found.column.width / 2.0) * px,
                (sheet.y + found.column.bottom()) * px,
            )
        };
        then(point.0, point.1);
    }

    #[test]
    fn beats_are_selected_with_two_ends_to_drag() {
        on_window_thread(|| {
            for ink in [0, 2] {
                let app = App::sized(&folder("select"), 1024, 1366);
                app.open("song.gp");
                (0..ink).for_each(|_| app.ui.invoke_switch_ink());
                app.until("the song is drawn", is_drawn);
                app.press("Edit");
                app.until("the tools are there", is_drawn);
                tap(&app, 2, 1, 1);
                app.press("Select");
                assert_eq!(selected_beats(), Some(((2, 0), (2, 3))), "its bar");
                assert_eq!(app.ui.get_loop().row_count(), 1);
                // Touched but not moved, an end stays.
                for first in [true, false] {
                    let line = app.ui.get_loop().row_data(0).unwrap();
                    let x = if first { line.x } else { line.x + line.width };
                    app.ui.invoke_move_loop(first, x, line.y + line.height);
                    assert_eq!(selected_beats(), Some(((2, 0), (2, 3))));
                }
                drag_to(&app, true, 1, 2);
                drag_to(&app, false, 2, 0);
                assert_eq!(selected_beats(), Some(((1, 2), (2, 0))));
                // Neither goes past the other.
                drag_to(&app, false, 0, 1);
                assert_eq!(selected_beats(), Some(((1, 2), (1, 2))));
                drag_to(&app, false, 30, 3);
                assert_eq!(selected_beats(), Some(((1, 2), (30, 3))));
                assert!(app.ui.get_loop().row_count() > 4, "a stretch for each line");
                assert!(!app.ui.get_can_undo());

                // It gives way to the song that plays, and a tap ends it.
                app.ui.invoke_play();
                assert_eq!(app.ui.get_loop().row_count(), 0);
                app.ui.invoke_play();
                assert!(app.ui.get_loop().row_count() > 4);
                tap(&app, 3, 0, 1);
                assert_eq!((selected_beats(), app.ui.get_loop().row_count()), (None, 0));

                // Where there is a loop it starts as that, and leaves it.
                app.press("Edit");
                app.ui.invoke_switch_loop();
                let looped = app.ui.get_loop();
                app.press("Edit");
                assert_eq!(app.ui.get_loop().row_count(), 0);
                app.press("Select");
                let (from, to) = selected_beats().unwrap();
                assert!(from == (0, 0) && to.0 > 2 && to.1 == 3, "{to:?}");
                app.press("Select");
                assert_eq!(selected_beats(), None);
                app.press("Edit");
                assert!(app.ui.get_loop().iter().eq(looped.iter()));
            }
        });
    }

    #[test]
    fn a_tool_goes_for_all_that_is_selected() {
        use oxiguitar_model::NoteValue::{Eighth, Quarter};
        on_window_thread(|| {
            let app = App::sized(&folder("for-all"), 1280, 800);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.until("the tools are there", is_drawn);
            tap(&app, 1, 0, 1);
            app.press("Select");
            drag_to(&app, false, 1, 1);
            app.press("Shorter");
            app.press("Dot");
            let lengths = |bar| [0, 1, 2, 3].map(|b| (length(bar, b).0, length(bar, b).1));
            let there = [(Eighth, 1), (Eighth, 1), (Quarter, 0), (Quarter, 0)];
            assert_eq!(lengths(1), there);
            assert_eq!(
                selected_beats(),
                Some(((1, 0), (1, 1))),
                "for the next tool"
            );
            app.press("Rest");
            assert_eq!([0, 1, 2].map(|b| length(1, b).3), [true, true, false]);
            assert_eq!(lengths(1), there);
            app.press("Delete");
            let beats = || score().tracks[0].staves[0].bars[1].voices[0].beats.len();
            assert_eq!((beats(), selected_beats()), (2, None));
            for _ in 0..4 {
                app.press("Undo");
            }
            assert_eq!((beats(), lengths(1)), (4, [(Quarter, 0); 4]));
        });
    }

    #[test]
    fn effects_go_on_the_note_and_off_again() {
        on_window_thread(|| {
            let app = App::sized(&folder("effects"), 800, 1280);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.until("the tools are there", is_drawn);
            let effects = |beat: usize| {
                let bar = score().tracks[0].staves[0].bars[1].clone();
                bar.voices[0].beats[beat].notes[0].effects.clone()
            };
            tap(&app, 1, 1, 4);
            assert!(!app.ui.get_can_mark(), "no note on this string");
            tap(&app, 1, 1, 1);
            assert!(app.ui.get_can_mark());
            app.press("Hammer-on or pull-off");
            assert!(effects(1).hammer_pull && app.ui.get_marks().hammer);
            app.press("Hammer-on or pull-off");
            app.press("Slide");
            assert!(!effects(1).hammer_pull && app.ui.get_marks().slide);
            app.press("Slide");
            assert!(!app.speaker.is_open(), "they lead to the next note");

            // A tone, a semitone, and none.
            for cents in [Some(200), Some(100), None] {
                app.press("Bend");
                let top = effects(1).bend.map(|b| b.points.last().unwrap().cents);
                assert_eq!((top, app.ui.get_marks().bend), (cents, cents.is_some()));
            }
            app.speaker.until_open(true);
            app.press("Palm mute");
            assert!(effects(1).palm_mute && app.ui.get_marks().mute);
            until_heard(&app);

            // On all of them, and then on none.
            app.until("the page is drawn", is_drawn);
            app.press("Select");
            app.press("Palm mute");
            assert!((0..4).all(|b| effects(b).palm_mute));
            app.press("Palm mute");
            assert!((0..4).all(|b| !effects(b).palm_mute));
            app.press("Bend");
            assert!((0..4).all(|b| effects(b).bend.is_some()));
        });
    }

    #[test]
    fn cut_copy_and_paste_beats() {
        on_window_thread(|| {
            let app = App::sized(&folder("clipboard"), 1024, 1366);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.until("the tools are there", is_drawn);
            assert!(!app.ui.get_can_paste() && app.ui.get_can_copy());
            for (beat, fret) in [(0, "Write 5"), (1, "Write 7")] {
                tap(&app, 1, beat, 1);
                app.press(fret);
            }
            // The caret's beat alone.
            app.press("Copy");
            assert!(app.ui.get_can_paste());
            tap(&app, 2, 3, 1);
            app.press("Paste");
            assert_eq!((notes(2, 2), notes(2, 3)), (vec![(1, 3)], vec![(1, 7)]));

            tap(&app, 1, 0, 1);
            app.press("Select");
            drag_to(&app, false, 1, 1);
            app.press("Copy");
            assert!(selected_beats().is_some());
            // Over the bar line, in the place of what was there.
            app.until("the page is drawn", is_drawn);
            tap(&app, 3, 3, 1);
            app.press("Paste");
            assert_eq!((notes(3, 2), notes(3, 3)), (vec![(1, 3)], vec![(1, 5)]));
            assert_eq!((notes(4, 0), notes(4, 1)), (vec![(1, 7)], vec![(1, 3)]));
            app.until("the page is drawn", is_drawn);
            tap(&app, 1, 1, 1);
            app.press("Select");
            app.press("Cut");
            assert_eq!(selected_beats(), None);
            let bar = score().tracks[0].staves[0].bars[1].clone();
            assert!(bar.voices[0].beats.is_empty());
            assert!(!app.ui.get_can_copy(), "nothing is left there");
            app.press("Paste");
            assert_eq!(
                (notes(1, 0), notes(1, 1), notes(1, 3)),
                (vec![(1, 5)], vec![(1, 7)], vec![(1, 3)])
            );
            score().check_structure().unwrap();
        });
    }

    #[test]
    fn bars_are_copied_as_text_for_another_app() {
        use i_slint_core::input::TouchPhase::{Ended, Moved, Started};
        on_window_thread(|| {
            for (width, height) in [(800, 1280), (411, 860)] {
                let app = App::sized(&folder("as-text"), width, height);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                app.press("Edit");
                if width < 600 {
                    app.press("More tools");
                    app.frames();
                    // The last of a row that scrolls, over the strip's.
                    let y = height as f32 - 2.5 * 52.0;
                    for _ in 0..3 {
                        app.touch(0, 390.0, y, Started);
                        for step in 1..=10 {
                            app.touch(0, 390.0 - 37.0 * step as f32, y, Moved);
                            app.frames();
                        }
                        app.touch(0, 20.0, y, Ended);
                        app.wait(300);
                    }
                }
                app.until("the tools are there", is_drawn);
                let before = score();
                // The caret's bar, then the bars of what is selected.
                tap(&app, 1, 1, 1);
                assert_eq!(app.ui.get_language(), Language::Musicxml);
                app.press("Copy as text");
                assert_eq!(app.copied.take(), None, "it opens the list");
                assert_eq!(app.ui.get_panel(), Panel::Copy);
                app.press("alphaTex");
                let copied = app.copied.take().unwrap();
                assert_eq!(copied, "First: bars 1 to 1 as Alphatex");
                assert_eq!(app.ui.get_panel(), Panel::None);
                assert_eq!(app.ui.get_message(), "Copied bars 1 to 1.");
                app.press("Select");
                drag_to(&app, false, 2, 1);
                // The one that is picked already copies too.
                assert_eq!(app.ui.get_language(), Language::Alphatex);
                app.press("Copy as text");
                app.press("alphaTex");
                let copied = app.copied.take().unwrap();
                assert_eq!(copied, "First: bars 1 to 2 as Alphatex");
                assert!(selected_beats().is_some(), "for the next tool");
                assert!(!app.ui.get_can_paste(), "the app's own copy is another");
                assert_eq!(score(), before);
            }
        });
    }

    /// The list of the combobox opens at its button, whole and in the window,
    /// on every screen. A tap beside it closes it and does nothing else.
    #[test]
    fn the_languages_drop_from_their_button() {
        use i_slint_backend_testing::ElementHandle;
        use i_slint_core::input::TouchPhase::{Ended, Started};
        on_window_thread(|| {
            for (width, height) in [(800, 1280), (1024, 1366), (1280, 800), (1366, 1024)] {
                let data = folder("languages");
                let app = App::sized(&data, width, height);
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                app.press("Edit");
                app.until("the tools are there", is_drawn);
                let place = |name: &str| {
                    let found = ElementHandle::find_by_accessible_label(&app.ui, name).next();
                    let found = found.unwrap_or_else(|| panic!("{name} is there"));
                    (found.absolute_position(), found.size())
                };
                app.press("Copy as text");
                let (button, _) = place("Copy as text");
                let (first, size) = place("MusicXML");
                let (last, _) = place("alphaTex");
                assert!(first.y > 0.0 && first.y < last.y);
                let gap = button.y - (last.y + size.height);
                assert!((0.0..=8.0).contains(&gap), "{gap} at {width} x {height}");
                assert!(first.x >= 0.0 && first.x + size.width <= width as f32);
                assert!((first.x..first.x + size.width).contains(&button.x));

                // On a button of the bar: that isn't pressed.
                let before = score();
                let (cut, _) = place("Cut");
                for phase in [Started, Ended] {
                    app.touch(0, cut.x + 30.0, cut.y + 30.0, phase);
                }
                app.until("it is closed", |ui| ui.get_panel() == Panel::None);
                assert_eq!(app.copied.take(), None);
                assert_eq!(score(), before);

                // What is picked is so the next time too.
                app.press("Copy as text");
                app.press("alphaTex");
                let kept: Language = kept::get(&kept::load(&data), LANGUAGE);
                assert_eq!(kept, Language::Alphatex);
            }
        });
    }

    #[test]
    fn what_was_copied_can_be_pasted_into_another_song() {
        on_window_thread(|| {
            let app = App::sized(&folder("another"), 1024, 1366);
            app.open("song.gp");
            app.until("the song is drawn", is_drawn);
            app.press("Edit");
            app.press("Write 9");
            app.press("Copy");
            app.open("other.gp");
            assert!(!app.ui.get_editing() && !app.ui.get_can_undo());
            app.until("the other one is drawn", is_drawn);
            app.press("Edit");
            tap(&app, 1, 1, 1);
            app.press("Paste");
            assert_eq!(notes(1, 1), [(1, 9)]);
        });
    }

    #[test]
    fn what_is_edited_stays_in_sight() {
        on_window_thread(|| {
            for ink in [0, 1] {
                let app = App::new(&folder("in-sight"));
                app.open("song.gp");
                (0..ink).for_each(|_| app.ui.invoke_switch_ink());
                app.until("the song is drawn", is_drawn);
                // On the last line in sight, which the tools then cover.
                let bar = {
                    let (state, ui) = here().unwrap();
                    let s = state.borrow();
                    let end = ui.get_view_height() / s.px(s.size.0);
                    let line = s.hits.systems.iter().rfind(|l| l.bottom < end - 4.0);
                    line.unwrap().staves[0].bars[0].bar
                };
                tap(&app, bar, 0, 1);
                app.press("Edit");
                app.press("More tools");
                let in_sight = |ui: &AppWindow| {
                    let (caret, y) = (ui.get_caret(), -ui.get_view_y());
                    caret.shown
                        && caret.top >= y
                        && caret.top + caret.height <= y + ui.get_view_height()
                };
                app.until("the page goes up", move |ui| {
                    ui.get_view_y() < 0.0 && in_sight(ui)
                });
                assert_eq!(at().unwrap().1, bar);
                app.until("it is drawn", is_drawn);
                // Many beats further, a line at a time.
                for _ in 0..40 {
                    app.press("Next beat");
                    app.until("it is in sight", in_sight);
                }
                app.ui.invoke_switch_pages();
                app.until("the pages are there", move |ui| {
                    is_drawn(ui) && in_sight(ui)
                });
            }
        });
    }

    #[test]
    fn a_changed_page_is_drawn_as_a_new_one_would_be() {
        on_window_thread(|| {
            for ink in [0, 2] {
                let app = App::new(&folder("as-new"));
                app.open("song.gp");
                app.until("the song is drawn", is_drawn);
                (0..ink).for_each(|_| app.ui.invoke_switch_ink());
                app.until("the song is drawn in it", is_drawn);
                app.press("Edit");
                // One after the other, some before the last is drawn.
                for (bar, beat, drawn) in [(0, 1, false), (3, 0, false), (1, 3, true), (6, 2, true)]
                {
                    app.until("the page can be tapped", |_| {
                        let (state, _) = here().unwrap();
                        let s = state.borrow();
                        s.is_made() && !s.still.is_outdated()
                    });
                    tap(&app, bar, beat, 3);
                    command(Command::Fret {
                        fret: 12,
                        again: false,
                    });
                    command(Command::Shorter);
                    if drawn {
                        app.until("the change is drawn", is_drawn);
                    }
                }
                let pixels = || {
                    let mut all: Vec<_> = (app.ui.get_tiles().iter())
                        .map(|t| {
                            let image = t.image.to_rgba8_premultiplied().unwrap();
                            ((t.y, t.x), image.as_bytes().to_vec())
                        })
                        .collect();
                    all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                    all
                };
                let changed = pixels();
                app.ui.invoke_switch_dark();
                app.until("it is dark", is_drawn);
                app.ui.invoke_switch_dark();
                app.until("it is drawn anew", is_drawn);
                let anew = pixels();
                for (at, tile) in &changed {
                    let same = anew.iter().find(|(place, _)| place == at);
                    assert!(same.is_some_and(|(_, t)| t == tile), "the tile at {at:?}");
                }
            }
        });
    }

    #[test]
    fn on_an_eink_screen_a_change_is_one_new_picture() {
        on_window_thread(|| {
            let app = on_eink("eink-edit", "song.gp", false);
            app.press("Edit");
            app.until("the row is gone", is_drawn);
            tap(&app, 0, 1, 2);
            let before = picture(&app.ui);
            app.wait(100);
            assert_eq!(picture(&app.ui), before);
            let images = |ui: &AppWindow| {
                let tiles: Vec<_> = ui.get_tiles().iter().map(|t| t.image).collect();
                tiles
            };
            let seen = std::rc::Rc::new(std::cell::RefCell::new(vec![images(&app.ui)]));
            command(Command::Rest);
            app.until("the change is drawn", {
                let seen = seen.clone();
                move |ui| {
                    let now = images(ui);
                    if seen.borrow().last() != Some(&now) {
                        seen.borrow_mut().push(now);
                    }
                    is_drawn(ui) && seen.borrow().len() > 1
                }
            });
            app.wait(100);
            assert_eq!(seen.borrow().len(), 2, "one change");
            assert_eq!(seen.borrow()[1], images(&app.ui));
            assert_eq!(app.ui.get_view_y(), 0.0, "at the same place");
            assert!(!app.ui.window().has_active_animations());
        });
    }
}
