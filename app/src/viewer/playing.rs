// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side of the player: the play button, a tap on the page, the
//! cursor, and the page turning to keep it in sight.

use oxiguitar_edit::onsets;

use super::{AppWindow, Shared, State, on_window};
use crate::cursor;
use crate::player::At;
use crate::sound::{FromSound, Sound};
use crate::ui::Cursor;

/// Plays, or stops where it is.
pub(super) fn toggle(state: &Shared, ui: &AppWindow) {
    if state.borrow().player.plays() {
        stop(state, ui);
        return;
    }
    let mut s = state.borrow_mut();
    let Some(score) = s.document.as_ref().map(|d| d.score.clone()) else {
        return;
    };
    s.player.start();
    if s.sound.is_none() {
        let sounding = s.player.sounding();
        let tell = |m| on_window(move |s, ui| told(s, ui, m));
        s.sound = Some(Sound::start(
            (s.prepare)(),
            s.output.clone(),
            sounding,
            tell,
        ));
    }
    if let Some(sound) = &s.sound {
        sound.play(score, s.opening);
    }
    // It goes to the cursor, wherever the page was scrolled to.
    s.turned = None;
    show_cursor(&s, ui);
    ui.set_playing(true);
}

/// Stops the sound, if there is any, with the cursor where it was heard.
pub(super) fn stop(state: &Shared, ui: &AppWindow) {
    let mut s = state.borrow_mut();
    s.player.pause();
    ui.set_playing(false);
    show_cursor(&s, ui);
}

/// The app is left: no sound, and nothing that keeps the phone awake.
pub(super) fn close(state: &Shared, ui: &AppWindow) {
    stop(state, ui);
    if let Some(sound) = &state.borrow().sound {
        sound.close();
    }
}

fn told(state: &Shared, ui: &AppWindow, m: FromSound) {
    let mut s = state.borrow_mut();
    match m {
        FromSound::Ready {
            song,
            control,
            timeline,
            silent,
        } => {
            // Of a song that isn't open any more: the next Play makes another.
            if song == s.opening {
                s.player.ready(control, timeline);
                if !silent.is_empty() {
                    ui.set_message(silent.join(" ").into());
                }
            }
        }
        FromSound::Open => s.player.opened(),
        FromSound::Failed(why) => {
            drop(s);
            eprintln!("not playing: {why}");
            ui.set_message(why.into());
            stop(state, ui);
        }
    }
}

/// The page was tapped, at a point in its pixels: the cursor goes there, and
/// the sound with it.
pub(super) fn tapped(state: &Shared, ui: &AppWindow, x: f32, y: f32) {
    let mut s = state.borrow_mut();
    let Some(at) = place_of(&s, ui, x, y) else {
        return;
    };
    s.player.go_to(at);
    show_cursor(&s, ui);
}

/// The beat nearest a point of the page.
fn place_of(s: &State, ui: &AppWindow, x: f32, y: f32) -> Option<At> {
    if !s.is_made() {
        return None;
    }
    let px = s.px(s.size.0) * ui.get_live();
    let (x, y) = (x / px, y / px);
    let sheet = (s.sheets.rects.iter()).position(|r| y >= r.y && y < r.bottom())?;
    let r = s.sheets.rects[sheet];
    let spot = s.hits.hit(sheet, x - r.x, y - r.y, 0)?;
    let bar = (s.document.as_ref()?.score.tracks.get(spot.track))
        .and_then(|t| t.staves.get(spot.staff))
        .and_then(|st| st.bars.get(spot.bar))?;
    let starts = bar.voices.first().map(onsets).unwrap_or_default();
    // After the last beat is still in it.
    let beat = spot.beat.unwrap_or(0).min(starts.len().saturating_sub(1));
    Some(At {
        bar: spot.bar,
        offset: starts.get(beat).map_or(0.0, |o| o.to_f64()),
    })
}

/// A frame is about to be drawn while it plays.
pub(super) fn frame(state: &Shared, ui: &AppWindow) {
    let turned = {
        let mut s = state.borrow_mut();
        if s.player.frame() {
            ui.set_playing(false);
        }
        show_cursor(&s, ui).and_then(|at| turn(&mut s, ui, at))
    };
    if let Some((x, y)) = turned {
        // These call `view-changed`, so the state has to be free.
        ui.set_view_x(x);
        ui.set_view_y(y);
    }
}

/// Draws the cursor where the player is. Returns it as drawn.
pub(super) fn show_cursor(s: &State, ui: &AppWindow) -> Option<Cursor> {
    let shown = cursor_at(s);
    ui.set_cursor(shown.clone().unwrap_or_default());
    shown
}

fn cursor_at(s: &State) -> Option<Cursor> {
    let at = s.player.at().filter(|_| s.is_made())?;
    let score = &s.document.as_ref()?.score;
    // Without a timeline the cursor is on a beat, where no length is needed.
    let length = s.player.bar_length(at.bar).unwrap_or(at.offset);
    let c = cursor::at(&s.hits, score, at.bar, at.offset, length)?;
    let sheet = s.sheets.rects.get(c.sheet)?;
    let px = s.px(s.size.0);
    Some(Cursor {
        shown: true,
        x: (sheet.x + c.x) * px,
        top: (sheet.y + c.top) * px,
        height: (c.bottom - c.top) * px,
        beat_x: (sheet.x + c.beat.x) * px,
        beat_width: c.beat.width * px,
    })
}

/// Where the view goes to keep the cursor in sight, if it has to. The user
/// may look elsewhere meanwhile: the page then stays until the next line of
/// music.
fn turn(s: &mut State, ui: &AppWindow, cursor: Cursor) -> Option<(f32, f32)> {
    let view = (ui.get_view_x(), ui.get_view_y());
    let live = ui.get_live();
    if let Some((left, top)) = s.turned
        && left != view
        && top == cursor.top
    {
        return None;
    }
    let to = cursor::follow(
        (-view.0, -view.1, s.size.0, ui.get_view_height()),
        cursor.x * live,
        cursor.top * live,
        (cursor.top + cursor.height) * live,
    )
    .map(|(x, y)| {
        let most = |canvas: f32, view: f32| (canvas * live - view).max(0.0);
        (
            -x.min(most(ui.get_canvas_width(), s.size.0)),
            -y.min(most(ui.get_canvas_height(), ui.get_view_height())),
        )
    })
    .filter(|to| *to != view);
    s.turned = Some((to.unwrap_or(view), cursor.top));
    to
}
