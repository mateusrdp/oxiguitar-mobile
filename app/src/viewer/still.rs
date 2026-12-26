// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The page on an eInk screen. Such a screen needs no power to keep a picture,
//! and takes a moment and a flash to change it. So the page changes as a whole
//! and as seldom as it can: it stays as it was until every tile of the next
//! one is drawn, and tiles that aren't in sight stay out of the window, which
//! would draw a frame for each.

use oxiguitar_display::Rect;
use slint::{Model, ModelRc, Timer, TimerMode, VecModel};

use super::{AppWindow, Shared, State, editing, here, playing};
use crate::canvas::Sheets;
use crate::place;
use crate::ui::{Paper, Tile};

/// What an eInk screen needs besides the page itself.
#[derive(Default)]
pub(super) struct Still {
    /// What the window is to show, once it is drawn.
    next: Option<Next>,
    /// Drawn tiles that the window doesn't have.
    held: Vec<((u32, u32), Tile)>,
    /// Wakes the app for the next line of music, and the song's time then. It
    /// is set anew for each: between two of them nothing runs.
    alarm: Timer,
    due: Option<f64>,
}

struct Next {
    /// Where the view goes.
    at: (f32, f32),
    /// The page, when it is drawn anew.
    page: Option<Canvas>,
}

/// The sheets of paper, and how large they are together, in pixels.
pub(super) struct Canvas {
    pub(super) papers: Vec<Paper>,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl Canvas {
    pub(super) fn show(self, ui: &AppWindow) {
        ui.set_papers(ModelRc::new(VecModel::from(self.papers)));
        ui.set_live(1.0);
        ui.set_canvas_width(self.width);
        ui.set_canvas_height(self.height);
    }
}

impl Still {
    /// The page is to be drawn anew: the tiles there are belong to the old one.
    pub(super) fn draw(&mut self, page: Canvas, at: (f32, f32)) {
        self.held.clear();
        self.next = Some(Next {
            at,
            page: Some(page),
        });
    }

    /// The view is to go elsewhere on the page.
    pub(super) fn go(&mut self, at: (f32, f32)) {
        let page = self.next.take().and_then(|n| n.page);
        self.next = Some(Next { at, page });
    }

    /// The page was changed in places: the tiles that `lasts` tells are those
    /// of the new one too, here and among `shown`, the window's.
    pub(super) fn change(
        &mut self,
        page: Canvas,
        at: (f32, f32),
        shown: impl Iterator<Item = ((u32, u32), Tile)>,
        lasts: impl Fn((u32, u32)) -> bool,
    ) {
        self.held.retain(|(tile, _)| lasts(*tile));
        // The window may still show an older page than the one that changed.
        if !self.is_outdated() {
            self.held.extend(shown.filter(|(tile, _)| lasts(*tile)));
        }
        self.next = Some(Next {
            at,
            page: Some(page),
        });
    }

    pub(super) fn hold(&mut self, at: (u32, u32), tile: Tile) {
        self.held.push((at, tile));
    }

    /// Whether the window still shows a page that is about to be replaced:
    /// its places are no longer those the program knows.
    pub(super) fn is_outdated(&self) -> bool {
        self.next.as_ref().is_some_and(|n| n.page.is_some())
    }

    /// Nothing is due any more.
    pub(super) fn sleep(&mut self) {
        self.alarm.stop();
        self.due = None;
    }
}

/// Where the view is, or is about to be.
pub(super) fn sight(s: &State, ui: &AppWindow) -> (f32, f32) {
    let next = s.still.next.as_ref().map(|n| n.at);
    next.unwrap_or_else(|| (ui.get_view_x(), ui.get_view_y()))
}

/// What is seen of the canvas from there, in points.
fn seen(s: &State, ui: &AppWindow) -> Rect {
    let (x, y) = sight(s, ui);
    let px = s.px(s.size.0);
    Rect::new(
        -x / px,
        -y / px,
        ui.get_view_width() / px,
        ui.get_view_height() / px,
    )
}

/// Brings the window up to date with where the view is or goes: at once when
/// the tiles for it are there, else when the last of them comes.
pub(super) fn update(state: &Shared, ui: &AppWindow) {
    {
        let mut s = state.borrow_mut();
        // Tiles of a page that is about to be replaced are nobody's.
        if s.document.is_none() || !s.is_made() {
            return;
        }
        if s.still.next.is_none() {
            let at = sight(&s, ui);
            s.still.go(at);
        }
        ask(&mut s, ui);
    }
    settle(state, ui);
}

/// Asks for the tiles in sight and then for a screen above and one below, so
/// that a page turns without a wait. Lets go of those further away.
fn ask(s: &mut State, ui: &AppWindow) {
    let view = seen(s, ui);
    let around = Rect {
        y: view.y - view.height,
        height: 3.0 * view.height,
        ..view
    };
    let scale = s.scale;
    (s.still.held).retain(|((c, r), _)| Sheets::tile_rect(*c, *r, scale).intersects(&around));
    let mut missing = s.sheets.tiles_for(view, scale);
    for tile in s.sheets.tiles_for(around, scale) {
        if !missing.contains(&tile) {
            missing.push(tile);
        }
    }
    let new = s.still.is_outdated();
    missing.retain(|t| {
        let shown = !new && s.tiles.contains(t);
        !shown && !s.still.held.iter().any(|(at, _)| at == t)
    });
    if missing.iter().all(|t| s.missing.contains(t)) {
        return;
    }
    s.ask_for(missing);
}

/// Has the window show what comes next, if every tile of it is there: in one
/// go, so that the screen changes once.
pub(super) fn settle(state: &Shared, ui: &AppWindow) {
    let (next, new) = {
        let mut s = state.borrow_mut();
        if s.still.next.is_none() || !s.is_made() {
            return;
        }
        let new = s.still.is_outdated();
        let wanted = s.sheets.tiles_for(seen(&s, ui), s.scale);
        let there = |t: &(u32, u32)| {
            (!new && s.tiles.contains(t)) || s.still.held.iter().any(|(at, _)| at == t)
        };
        if !wanted.iter().all(there) {
            return;
        }
        let same =
            !new && s.tiles.len() == wanted.len() && wanted.iter().all(|t| s.tiles.contains(t));
        if !same {
            let mut all = std::mem::take(&mut s.still.held);
            if !new {
                all.extend(s.tiles.iter().copied().zip(s.shown.iter()));
            }
            let (seen, held): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|(at, _)| wanted.contains(at));
            let (tiles, shown): (Vec<_>, Vec<_>) = seen.into_iter().unzip();
            s.still.held = held;
            s.tiles = tiles;
            s.shown.set_vec(shown);
        }
        (s.still.next.take(), new)
    };
    let Some(Next { at: (x, y), page }) = next else {
        return;
    };
    if let Some(page) = page {
        page.show(ui);
    }
    // These call `view-changed`, so the state has to be free.
    ui.set_view_x(x);
    ui.set_view_y(y);
    if new {
        playing::show_cursor(&state.borrow(), ui);
        playing::show_controls(&state.borrow(), ui);
        // The lines of music hold other bars now.
        playing::moved(state, ui);
        editing::follow(state, ui);
    }
    ask(&mut state.borrow_mut(), ui);
}

/// A finger that went this far was lifted: turns the page, as in a book when
/// it went sideways.
pub(super) fn turned(state: &Shared, ui: &AppWindow, by: (f32, f32)) {
    let (view, at) = {
        let s = state.borrow();
        if !s.is_made() || s.still.is_outdated() {
            return;
        }
        let px = s.px(s.size.0);
        let (x, y) = sight(&s, ui);
        let (width, height) = (s.size.0, ui.get_view_height());
        let (more, tall) = (
            ui.get_canvas_width() - width,
            ui.get_canvas_height() - height,
        );
        let across = by.0.abs() > by.1.abs();
        let at = if across && more > 1.0 {
            // Some of what was seen stays.
            let step = (width * 0.8).copysign(by.0);
            ((x + step).clamp(-more, 0.0), y)
        } else {
            // From a line's very top, so that it is the line the page is at.
            let lines: Vec<(f32, f32)> = (s.hits.systems.iter())
                .map(|l| {
                    let sheet = s.sheets.rects.get(l.sheet).map_or(0.0, |r| r.y);
                    ((sheet + l.top) * px, (sheet + l.bottom) * px)
                })
                .collect();
            let on = if across { by.0 < 0.0 } else { by.1 < 0.0 };
            let top = place::turned(&lines, (-y, height), on);
            (x, -top.clamp(0.0, tall.max(0.0)))
        };
        ((x, y), at)
    };
    if at != view {
        state.borrow_mut().still.go(at);
        update(state, ui);
    }
}

/// Sleeps until the next line of music comes, if one does. `from` is the
/// song's time that was just waited for.
pub(super) fn wait(s: &mut State, from: Option<f64>) {
    s.still.sleep();
    let State {
        player,
        hits,
        still,
        ..
    } = s;
    let line = |bar| {
        let holds = |l: &oxiguitar_layout::SystemHits| place::bars(l).any(|b| b == bar);
        hits.systems.iter().position(holds)
    };
    if let Some((left, to)) = player.next_line(from, line) {
        still.due = Some(to);
        still.alarm.start(TimerMode::SingleShot, left, || {
            if let Some((state, ui)) = here() {
                let due = state.borrow_mut().still.due.take();
                if let Some(to) = due {
                    playing::arrived(&state, &ui, to);
                }
            }
        });
    }
}
