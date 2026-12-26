// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The window's side of the player: the play button, a tap on the page, the
//! cursor, and the page turning to keep it in sight.

use std::sync::Arc;

use oxiguitar_edit::onsets;
use oxiguitar_model::Score;
use oxiguitar_play::TrackMix;

use slint::{Model, ModelRc, VecModel};

use super::{
    AppWindow, Shared, State, ask_tiles, editing, keep_awake, note_place, on_window, still,
};
use crate::cursor;
use crate::kept;
use crate::player::{At, Player, Times};
use crate::sound::{For, FromSound, Of, Sound, mix_of};
use crate::sounds;
use crate::ui::{Cursor, SoundSet, Stretch};

/// Plays, or stops where it is. A page that scrolls by itself goes on with the
/// sound.
pub(super) fn toggle(state: &Shared, ui: &AppWindow) {
    if state.borrow().player.plays() {
        stop(state, ui);
        return;
    }
    {
        let mut s = state.borrow_mut();
        if !start(&mut s) {
            return;
        }
        set_loading(&s, true);
    }
    going(state, ui);
}

/// Has the sound's thread get the song ready and play it. Whether it may.
fn start(s: &mut State) -> bool {
    let Some(score) = s.document.as_ref().map(|d| d.score.clone()) else {
        return false;
    };
    if !take_sound(s) {
        return false;
    }
    get_ready(s);
    s.player.start();
    let song = song_of(s);
    sound(s).play(score, song, For::Song);
    true
}

/// The song has the system's sound, if it may. It keeps what it has.
fn take_sound(s: &mut State) -> bool {
    s.has_sound = s.has_sound || (s.sounding)(true);
    s.has_sound
}

/// Gives the system's sound back.
fn give_sound(s: &mut State) {
    if std::mem::take(&mut s.has_sound) {
        (s.sounding)(false);
    }
}

/// The sound's thread, made when it is first needed.
fn sound(s: &mut State) -> &Sound {
    let State {
        sound,
        prepare,
        output,
        player,
        ..
    } = s;
    sound.get_or_insert_with(|| {
        let tell = |m| on_window(move |s, ui| told(s, ui, m));
        Sound::start(prepare(), output.clone(), player.sounding(), tell)
    })
}

/// Has one note be heard, that was just written: `score` holds nothing else,
/// and it lasts so many seconds. Not while the system lets the app make no
/// sound.
pub(super) fn try_note(s: &mut State, score: Score, track: usize, seconds: f64) {
    if !take_sound(s) {
        return;
    }
    s.player.ask_note();
    s.tried = (s.tried.0 + 1, track, seconds);
    let (song, note) = (song_of(s), For::Note(s.tried.0));
    set_loading(s, true);
    sound(s).play(Arc::new(score), song, note);
}

/// What the sound's thread knows the song by.
fn song_of(s: &State) -> Of {
    (s.opening, s.sounds_changed, s.revision)
}

/// Before the song goes on: when its bars play, if it was changed since that
/// was last worked out, and from the caret while there is one.
fn get_ready(s: &mut State) {
    if s.timed != s.revision
        && let Some(d) = &mut s.document
    {
        d.times = Arc::new(Times::new(&d.score));
        s.player.changed_song(d.times.clone());
        s.timed = s.revision;
    }
    editing::to_caret(s);
}

/// Has the page scroll by itself, as it does while the song plays but without
/// a sound, or stops it where it is. A song that plays goes on so. Nothing of
/// the sound is touched: another app's goes on, a backing track say.
pub(super) fn scroll(state: &Shared, ui: &AppWindow) {
    let scrolls = state.borrow().player.scrolls();
    stop(state, ui);
    if !scrolls && state.borrow().document.is_some() {
        let mut s = state.borrow_mut();
        get_ready(&mut s);
        s.player.scroll();
        drop(s);
        going(state, ui);
    }
}

/// It has just started, one way or the other.
fn going(state: &Shared, ui: &AppWindow) {
    {
        let mut s = state.borrow_mut();
        // It goes to the cursor, wherever the page was scrolled to.
        s.turned = None;
        show_cursor(&s, ui);
        show_going(&mut s, ui);
    }
    moved(state, ui);
}

/// Shows whether it plays or scrolls.
fn show_going(s: &mut State, ui: &AppWindow) {
    ui.set_playing(s.player.plays());
    ui.set_scrolling(s.player.scrolls());
    if s.editor.is_on() {
        // What is selected gives way to the loop, and comes back.
        show_controls(s, ui);
    }
    keep_awake(s);
}

/// Stops the sound or the scrolling, if there is any, with the cursor where it
/// was.
pub(super) fn stop(state: &Shared, ui: &AppWindow) {
    let went = {
        let mut s = state.borrow_mut();
        if s.player.plays() {
            give_sound(&mut s);
        }
        let went = s.player.goes();
        s.player.pause();
        s.still.sleep();
        show_going(&mut s, ui);
        show_cursor(&s, ui);
        went
    };
    if went {
        // Back to what was being edited.
        editing::follow(state, ui);
    }
}

/// Stops the sound, if there is any.
pub(super) fn silence(state: &Shared, ui: &AppWindow) {
    if state.borrow().player.plays() {
        stop(state, ui);
    }
    let mut s = state.borrow_mut();
    // A note that is being tried.
    s.player.hush();
    give_sound(&mut s);
}

/// The app is left: no sound, and nothing that keeps the phone awake.
pub(super) fn close(state: &Shared, ui: &AppWindow) {
    stop(state, ui);
    let mut s = state.borrow_mut();
    s.player.hush();
    give_sound(&mut s);
    set_loading(&s, false);
    if let Some(sound) = &s.sound {
        sound.close();
    }
}

/// Set while the sounds the user picked are being loaded. An SFZ instrument
/// is kept whole in memory, and a phone ends an app that takes more than it
/// has: found set at the next start, the picks were too much.
const LOADING: &str = "loading_sounds";

fn set_loading(s: &State, on: bool) {
    if kept::get::<bool>(&s.settings, LOADING) != on && (!on || sounds::any_picked(&s.settings)) {
        kept::set(&s.settings, LOADING, &on);
    }
}

/// At a start: takes back the picks that ended the app, if they did.
pub(super) fn forgive(s: &State, ui: &AppWindow) {
    if kept::get(&s.settings, LOADING) {
        kept::set(&s.settings, LOADING, &false);
        sounds::pick_nothing(&s.settings);
        ui.set_message("The sounds that were picked need more memory than this device has.".into());
    }
}

/// Lists the sound sets.
pub(super) fn show_sounds(s: &State, ui: &AppWindow) {
    let sets: Vec<SoundSet> = (sounds::list(&s.data).iter())
        .map(|set| {
            let picked = |role| sounds::is_picked(&s.settings, role, set);
            SoundSet {
                name: set.name.as_str().into(),
                added: set.added.is_some(),
                acoustic: picked(0),
                electric: picked(1),
                bass: picked(2),
                drums: picked(3),
                other: picked(4),
            }
        })
        .collect();
    ui.set_sounds(ModelRc::new(VecModel::from(sets)));
}

/// Changes the sounds, with the set at a place of the list. A song that plays
/// goes on with the new ones.
pub(super) fn change_sounds(
    state: &Shared,
    ui: &AppWindow,
    set: i32,
    change: impl FnOnce(&State, &sounds::Set) -> std::io::Result<()>,
) {
    let changed = {
        let mut s = state.borrow_mut();
        let sets = sounds::list(&s.data);
        let Some(set) = usize::try_from(set).ok().and_then(|i| sets.get(i)) else {
            return;
        };
        let changed = change(&s, set);
        s.sounds_changed += 1;
        show_sounds(&s, ui);
        changed
    };
    if let Err(e) = changed {
        ui.set_message(slint::format!("The sounds can't be changed: {e}."));
    }
    play_again(state, ui);
}

/// A song that plays goes on, with the sounds as they now are.
pub(super) fn play_again(state: &Shared, ui: &AppWindow) {
    if state.borrow().player.plays() {
        stop(state, ui);
        toggle(state, ui);
    }
}

fn told(state: &Shared, ui: &AppWindow, m: FromSound) {
    let mut s = state.borrow_mut();
    // Ready or not, the app has survived it.
    set_loading(&s, false);
    match m {
        FromSound::Ready {
            song,
            control,
            silent,
        } => {
            // Of a song that isn't open any more: the next Play makes another.
            // The song may have been changed since: what is made ready for the
            // change comes after this.
            if (song.0, song.1) == (s.opening, s.sounds_changed) {
                s.player.ready(control);
                if !silent.is_empty() {
                    ui.set_message(silent.join(" ").into());
                }
            }
        }
        FromSound::Changed(schedule) => s.player.change(schedule),
        FromSound::Closed => {
            if !s.player.plays() {
                give_sound(&mut s);
            }
        }
        FromSound::Open(For::Note(note)) => {
            // A newer one is on its way else.
            let (last, track, seconds) = s.tried;
            if note == last {
                s.player.play_note(track, seconds);
            }
        }
        FromSound::Failed(For::Note(_), why) => {
            // Nobody asked for a sound: the note is written all the same.
            eprintln!("not heard: {why}");
            s.player.hush();
            give_sound(&mut s);
        }
        FromSound::Open(For::Song) => {
            let mix: Vec<TrackMix> = (s.document.iter())
                .flat_map(|d| &d.score.tracks)
                .map(|t| mix_of(&t.mix))
                .collect();
            s.player.opened(&mix);
            drop(s);
            moved(state, ui);
        }
        FromSound::Failed(For::Song, why) => {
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
    drop(s);
    moved(state, ui);
}

/// The sheet at a point of the page's pixels, and where on it, in points.
pub(super) fn on_sheet(s: &State, ui: &AppWindow, x: f32, y: f32) -> Option<(usize, f32, f32)> {
    if !s.is_seen() {
        return None;
    }
    let px = s.px(s.size.0) * ui.get_live();
    let (x, y) = (x / px, y / px);
    let sheet = (s.sheets.rects.iter()).position(|r| y >= r.y && y < r.bottom())?;
    let r = s.sheets.rects[sheet];
    Some((sheet, x - r.x, y - r.y))
}

/// The beat nearest a point of the page.
fn place_of(s: &State, ui: &AppWindow, x: f32, y: f32) -> Option<At> {
    let (sheet, x, y) = on_sheet(s, ui, x, y)?;
    let spot = s.hits.hit(sheet, x, y, 0)?;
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

/// Changes how it plays.
pub(super) fn set(state: &Shared, ui: &AppWindow, change: impl FnOnce(&mut Player)) {
    let mut s = state.borrow_mut();
    change(&mut s.player);
    show_controls(&s, ui);
    drop(s);
    moved(state, ui);
}

/// The bar who looks at the page is at: the cursor's, and the place in it, or
/// without a cursor in sight the first of the line at the top.
pub(super) fn in_sight(state: &Shared, ui: &AppWindow) -> (usize, Option<At>) {
    note_place(state, ui);
    let s = state.borrow();
    let cursor = ui.get_cursor();
    let top = -still::sight(&s, ui).1 / ui.get_live();
    let seen = top..top + ui.get_view_height() / ui.get_live();
    // While the page is made anew there is no cursor to go by.
    let at = (s.player.at())
        .filter(|_| !s.is_made() || (cursor.shown && seen.contains(&(cursor.top + cursor.height))));
    (at.map_or(s.place.bar, |at| at.bar), at)
}

/// Plays the line of music the cursor is on over and over, or straight on.
/// Without a cursor in sight it is the line at the top of the page. The
/// loop's ends are then dragged where they should be.
pub(super) fn switch_loop(state: &Shared, ui: &AppWindow) {
    let (bar, _) = in_sight(state, ui);
    let mut s = state.borrow_mut();
    let line = match s.player.looped() {
        Some(_) => None,
        None => line_of(&s, bar),
    };
    s.player.set_loop(line);
    show_controls(&s, ui);
    drop(s);
    moved(state, ui);
}

/// The first and the last bar of the line of music that holds a bar.
fn line_of(s: &State, bar: usize) -> Option<(usize, usize)> {
    s.hits.systems.iter().find_map(|system| {
        let bars = &system.staves.first()?.bars;
        let (first, last) = (bars.first()?.bar, bars.last()?.bar);
        (first..=last).contains(&bar).then_some((first, last))
    })
}

/// An end of the loop was dragged to a point of the page's pixels.
pub(super) fn move_loop(state: &Shared, ui: &AppWindow, first: bool, x: f32, y: f32) {
    let mut s = state.borrow_mut();
    // The end hangs from the staff's bottom corner: just inside is its bar.
    let inside = if first { 1.0 } else { -1.0 };
    let (Some(at), Some((from, to))) = (place_of(&s, ui, x + inside, y - 1.0), s.player.looped())
    else {
        return;
    };
    let bars = if first {
        (at.bar.min(to), to)
    } else {
        (from, at.bar.max(from))
    };
    if bars != (from, to) {
        s.player.set_loop(Some(bars));
        show_controls(&s, ui);
        drop(s);
        moved(state, ui);
    }
}

/// Shows how it plays.
pub(super) fn show_controls(s: &State, ui: &AppWindow) {
    ui.set_count_in(s.player.count_in());
    ui.set_metronome(s.player.metronome());
    ui.set_speed(i32::try_from(s.player.speed()).unwrap_or(100));
    let stretches = if s.editor.is_on() && !s.player.goes() {
        editing::selected(s)
    } else {
        s.player.looped().map_or(Vec::new(), |l| stretches(s, l))
    };
    // The same again would be another picture on an eInk screen.
    if !ui.get_loop().iter().eq(stretches.iter().cloned()) {
        ui.set_loop(ModelRc::new(VecModel::from(stretches)));
    }
}

/// Where the bars `first` to `last` are, a stretch for each line of music.
fn stretches(s: &State, (first, last): (usize, usize)) -> Vec<Stretch> {
    let px = s.px(s.size.0);
    (s.hits.systems.iter())
        .filter_map(|system| {
            let sheet = s.sheets.rects.get(system.sheet)?;
            let mut bars = (system.staves.first()?.bars.iter())
                .filter(|b| (first..=last).contains(&b.bar))
                .peekable();
            let left = bars.peek()?.start;
            let right = bars.last()?.end;
            let top = system.staves.first()?.top - 6.0;
            let bottom = system.staves.last()?.bottom + 6.0;
            Some(Stretch {
                x: (sheet.x + left) * px,
                y: (sheet.y + top) * px,
                width: (right - left) * px,
                height: (bottom - top) * px,
            })
        })
        .collect()
}

/// A frame is about to be drawn while it goes on.
pub(super) fn frame(state: &Shared, ui: &AppWindow) {
    follow(state, ui, Player::frame);
}

/// On an eInk screen, which no frame is drawn for: something changed while it
/// goes on, such as its place, its speed or the page.
pub(super) fn moved(state: &Shared, ui: &AppWindow) {
    let goes = |s: &State| s.is_still() && (s.player.plays() || s.player.scrolls());
    if goes(&state.borrow()) {
        frame(state, ui);
        still::wait(&mut state.borrow_mut(), None);
    }
}

/// On an eInk screen: the line of music that was waited for has come, at this
/// time of the song.
pub(super) fn arrived(state: &Shared, ui: &AppWindow, time: f64) {
    follow(state, ui, |p| p.arrive(time));
    still::wait(&mut state.borrow_mut(), Some(time));
}

/// Moves the player on, which says whether the song ended, and the cursor and
/// the page with it.
fn follow(state: &Shared, ui: &AppWindow, on: impl FnOnce(&mut Player) -> bool) {
    let (ended, turned) = {
        let mut s = state.borrow_mut();
        let played = s.player.plays();
        let ended = on(&mut s.player);
        if ended {
            if played {
                give_sound(&mut s);
            }
            show_going(&mut s, ui);
        }
        let cursor = show_cursor(&s, ui);
        (ended, cursor.and_then(|at| turn(&mut s, ui, at)))
    };
    if let Some(to) = turned {
        look(state, ui, to);
    }
    if ended {
        editing::follow(state, ui);
    }
}

/// Has the view go elsewhere on the page.
pub(super) fn look(state: &Shared, ui: &AppWindow, (x, y): (f32, f32)) {
    if state.borrow().is_still() {
        state.borrow_mut().still.go((x, y));
        ask_tiles(state, ui);
    } else {
        // These call `view-changed`, so the state has to be free.
        ui.set_view_x(x);
        ui.set_view_y(y);
    }
}

/// Draws the cursor where the player is, or the pencil's caret instead while
/// nothing goes on. Returns the cursor as drawn.
pub(super) fn show_cursor(s: &State, ui: &AppWindow) -> Option<Cursor> {
    editing::show_caret(s, ui);
    let shown = cursor_at(s);
    ui.set_cursor(shown.clone().unwrap_or_default());
    shown
}

fn cursor_at(s: &State) -> Option<Cursor> {
    let at = (s.player.at())
        .filter(|_| s.is_made() && !s.still.is_outdated())
        .filter(|_| s.player.goes() || !s.editor.is_on())?;
    let score = &s.document.as_ref()?.score;
    // Without a timeline the cursor is on a beat, where no length is needed.
    let length = s.player.bar_length(at.bar).unwrap_or(at.offset);
    let c = cursor::at(&s.hits, score, at.bar, at.offset, length)?;
    let sheet = s.sheets.rects.get(c.sheet)?;
    let px = s.px(s.size.0);
    let line = Cursor {
        shown: true,
        top: (sheet.y + c.top) * px,
        height: (c.bottom - c.top) * px,
        ..Cursor::default()
    };
    // The same for the whole line: another one would be another picture.
    if s.is_still() && (s.player.plays() || s.player.scrolls()) {
        return Some(line);
    }
    Some(Cursor {
        x: (sheet.x + c.x) * px,
        beat_x: (sheet.x + c.beat.x) * px,
        beat_width: c.beat.width * px,
        ..line
    })
}

/// How far down the page's pixels the line of music after the one of a bar
/// ends.
fn next_line(s: &State, bar: usize) -> Option<f32> {
    let line = (s.hits.systems.iter()).position(|l| {
        l.staves
            .iter()
            .any(|st| st.bars.iter().any(|b| b.bar == bar))
    })?;
    let next = s.hits.systems.get(line + 1)?;
    let sheet = s.sheets.rects.get(next.sheet)?;
    Some((sheet.y + next.staves.last()?.bottom) * s.px(s.size.0))
}

/// The view's place for a point of the canvas to be at its top left, or as near
/// as the canvas reaches.
pub(super) fn on_canvas(s: &State, ui: &AppWindow, (x, y): (f32, f32)) -> (f32, f32) {
    let most = |canvas: f32, view: f32| (canvas * ui.get_live() - view).max(0.0);
    (
        -x.min(most(ui.get_canvas_width(), s.size.0)),
        -y.min(most(ui.get_canvas_height(), ui.get_view_height())),
    )
}

/// Where the view goes to keep the cursor in sight, if it has to. The next
/// line of music is kept in sight too where the screen has room for both: who
/// plays reads ahead. The user may look elsewhere meanwhile: the page then
/// stays until the next line of music.
fn turn(s: &mut State, ui: &AppWindow, cursor: Cursor) -> Option<(f32, f32)> {
    let view = still::sight(s, ui);
    let live = ui.get_live();
    if let Some((left, top)) = s.turned
        && left != view
        && top == cursor.top
    {
        return None;
    }
    let room = ui.get_view_height() / live - cursor::MARGIN;
    let bottom = (s.player.at())
        .and_then(|at| next_line(s, at.bar))
        .filter(|next| next - cursor.top <= room)
        .unwrap_or(cursor.top + cursor.height);
    // A line of music is told as a whole on an eInk screen: which side of it
    // is seen is the user's choice.
    let x = if s.is_still() {
        s.size.0 / 2.0 - view.0
    } else {
        cursor.x * live
    };
    let to = cursor::follow(
        (-view.0, -view.1, s.size.0, ui.get_view_height()),
        x,
        cursor.top * live,
        bottom * live,
    )
    .map(|to| on_canvas(s, ui, to))
    .filter(|to| *to != view);
    s.turned = Some((to.unwrap_or(view), cursor.top));
    to
}
