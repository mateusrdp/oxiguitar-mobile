// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side of the pencil: a tap puts the caret, buttons change the
//! song there, and the page shows it. With the pencil off nothing here runs.

use std::sync::Arc;

use oxiguitar_model::Score;
use slint::{Model, ModelRc, VecModel};

use super::{AppWindow, Shared, State, lay_out, playing, still};
use crate::cursor;
use crate::editor::{self, Editor};
use crate::player::At;
use crate::ui::Caret;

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
    }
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
        }
        show(&s, ui);
        playing::show_cursor(&s, ui);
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
        let view = (-x, -y, s.size.0, ui.get_view_height());
        cursor::follow(
            view,
            (caret.x + caret.width / 2.0) * live,
            caret.top * live,
            (caret.top + caret.height) * live,
        )
        .map(|to| playing::on_canvas(&s, ui, to))
        .filter(|to| *to != (x, y))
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
    use oxiguitar_edit::Command;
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
                app.until("the strip is there", move |ui| page(ui) == before - touch);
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
                // Next to the bar, with the open string at its start.
                let (x, y) = start();
                let (w, h) = (width as f32, height as f32);
                assert_eq!(
                    (x, y),
                    if wide {
                        (w - 2.0 * touch, 0.0)
                    } else {
                        (0.0, h - 2.0 * touch)
                    }
                );
                // A finger along it brings the higher ones, and writes none.
                let (x, y) = (x + 20.0, y + 20.0);
                let along = |by: f32| if wide { (x, y + by) } else { (x + by, y) };
                let far = 300.0;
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
                let all = 25.0 * touch - if wide { h } else { w };
                assert!(
                    moved < -100.0 && moved >= -all - 0.5,
                    "{moved} of {all} at {width}"
                );
                assert!(!app.ui.get_can_undo());

                app.press("Tools");
                app.until("the strip is gone", move |ui| page(ui) == before);
                assert!(app.ui.get_editing());
                app.press("Tools");
                app.until("the strip is back", move |ui| page(ui) == before - touch);
                app.press("Edit");
                app.until("reading has all the page", move |ui| page(ui) == before);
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
