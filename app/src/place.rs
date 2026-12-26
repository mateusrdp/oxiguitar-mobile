// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The place in the song that is in sight, by bar: the same bar comes back to
//! the top after another zoom, layout or track, or when the phone is turned,
//! although every line of music then holds other bars.

use oxiguitar_display::Rect;
use oxiguitar_layout::{Hits, SystemHits};
use serde::{Deserialize, Serialize};

/// What is at the top of the view.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Place {
    /// The first bar of the line of music there.
    pub(crate) bar: usize,
    /// How far below that line's top the view starts, in points. Negative
    /// above the first line, in the song's header.
    pub(crate) below: f32,
}

impl Place {
    /// The very top of the song: further up than any header is tall, as
    /// each layout's has another height.
    pub(crate) const TOP: Place = Place {
        bar: 0,
        below: -1e6,
    };
}

fn top(system: &SystemHits, sheets: &[Rect]) -> f32 {
    sheets.get(system.sheet).map_or(0.0, |r| r.y) + system.top
}

/// The bars of a line of music, once for each staff.
pub(crate) fn bars(system: &SystemHits) -> impl Iterator<Item = usize> {
    system.staves.iter().flat_map(|s| &s.bars).map(|b| b.bar)
}

/// The place `y` points down the canvas whose sheets are at `sheets`.
pub(crate) fn at(hits: &Hits, sheets: &[Rect], y: f32) -> Place {
    if y <= 0.0 {
        return Place::TOP;
    }
    let system = (hits.systems.iter().rev())
        .find(|s| top(s, sheets) <= y)
        .or(hits.systems.first());
    system.map_or(Place::TOP, |s| Place {
        bar: bars(s).min().unwrap_or(0),
        below: y - top(s, sheets),
    })
}

/// How far down the canvas `place` is.
pub(crate) fn y_of(hits: &Hits, sheets: &[Rect], place: Place) -> f32 {
    (hits.systems.iter())
        .find(|s| bars(s).any(|b| b == place.bar))
        .map_or(0.0, |s| (top(s, sheets) + place.below).max(0.0))
}

/// Where a page turned by hand starts, given where the lines of music start and
/// end, what is seen now (its top and its height) and whether it goes on or
/// back. One line stays in sight.
pub(crate) fn turned(lines: &[(f32, f32)], (top, height): (f32, f32), on: bool) -> f32 {
    let bottom = top + height;
    // Rounding aside.
    let mut whole = (lines.iter()).filter(|l| l.0 >= top - 1.0 && l.1 <= bottom + 1.0);
    if on {
        // The last one goes to the top or, where that leads nowhere, the next.
        let kept = whole.next_back().filter(|l| l.0 > top + 1.0);
        let next = kept.or_else(|| lines.iter().find(|l| l.0 > top + 1.0));
        next.map_or(bottom, |l| l.0.min(bottom))
    } else {
        // The first one goes to the bottom, under as many as there is room
        // for. Above the first line of all is the song's header.
        let end = whole.next().map_or(top, |l| l.1);
        let start = end - height;
        match lines.iter().find(|l| l.0 >= start) {
            _ if start <= 0.0 => 0.0,
            Some(l) if l.0 < top - 1.0 => l.0,
            _ => (top - height).max(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxiguitar_layout::{BarHits, StaffHits};

    /// Lines of music with these bars, the first 100 points down a sheet.
    fn hits(lines: &[(usize, std::ops::Range<usize>)]) -> Hits {
        let mut hits = Hits::default();
        for (i, (sheet, bars)) in lines.iter().enumerate() {
            hits.systems.push(SystemHits {
                sheet: *sheet,
                top: 100.0 + 80.0 * i as f32,
                staves: vec![StaffHits {
                    bars: (bars.clone())
                        .map(|bar| BarHits {
                            bar,
                            ..BarHits::default()
                        })
                        .collect(),
                    ..StaffHits::default()
                }],
                ..SystemHits::default()
            });
        }
        hits
    }

    #[test]
    fn a_new_layout_keeps_the_place_in_the_song() {
        let sheets = [Rect::new(0.0, 0.0, 400.0, 1000.0)];
        let wide = hits(&[(0, 0..4), (0, 4..8), (0, 8..12)]);
        let narrow = hits(&[(0, 0..2), (0, 2..4), (0, 4..6), (0, 6..8), (0, 8..10)]);
        // 7 points into the line of bars 4 to 7.
        let place = at(&wide, &sheets, 187.0);
        assert_eq!(place, Place { bar: 4, below: 7.0 });
        assert_eq!(y_of(&narrow, &sheets, place), 267.0);
        // And back, from any line to the one that now holds its first bar.
        let place = at(&narrow, &sheets, 340.0);
        assert_eq!((place.bar, y_of(&wide, &sheets, place)), (6, 180.0));
    }

    #[test]
    fn a_page_turned_by_hand_keeps_one_line() {
        // Lines of 80 every 100, below a header of 50.
        let lines: Vec<_> = (0..20)
            .map(|i| (50.0 + 100.0 * i as f32, 130.0 + 100.0 * i as f32))
            .collect();
        let on = |top| turned(&lines, (top, 420.0), true);
        let back = |top| turned(&lines, (top, 420.0), false);
        // Three are whole at the top, and the third stays; then four are.
        assert_eq!((on(0.0), on(250.0)), (250.0, 550.0));
        assert_eq!((back(550.0), back(650.0)), (250.0, 350.0));
        assert_eq!(back(250.0), 0.0, "the header too");
        assert_eq!(back(0.0), 0.0);
        // Lines so tall that one is seen at a time, whole or not.
        let tall = [
            (0.0, 380.0),
            (400.0, 780.0),
            (800.0, 1400.0),
            (1500.0, 1600.0),
        ];
        let on = |top| turned(&tall, (top, 420.0), true);
        assert_eq!((on(0.0), on(400.0), on(800.0)), (400.0, 800.0, 1220.0));
        let back = |top| turned(&tall, (top, 420.0), false);
        assert_eq!((back(1220.0), back(800.0)), (800.0, 400.0));
    }

    #[test]
    fn the_place_counts_the_sheets_above() {
        let sheets = [
            Rect::new(0.0, 0.0, 400.0, 500.0),
            Rect::new(0.0, 518.0, 400.0, 500.0),
        ];
        let pages = hits(&[(0, 0..4), (1, 4..8)]);
        let place = at(&pages, &sheets, 518.0 + 180.0);
        assert_eq!(place, Place { bar: 4, below: 0.0 });
        assert_eq!(y_of(&pages, &sheets, place), 698.0);
    }

    #[test]
    fn the_top_of_the_song_stays_the_top() {
        let sheets = [Rect::new(0.0, 0.0, 400.0, 1000.0)];
        let song = hits(&[(0, 0..4)]);
        let mut lower = song.clone();
        lower.systems[0].top = 160.0;
        let top = at(&song, &sheets, 0.0);
        assert_eq!(y_of(&song, &sheets, top), 0.0);
        assert_eq!(y_of(&lower, &sheets, top), 0.0, "a taller header");
        // Nothing engraved, or a bar that isn't there.
        assert_eq!(at(&Hits::default(), &[], 50.0), Place::TOP);
        assert_eq!(y_of(&song, &sheets, Place { bar: 9, below: 1.0 }), 0.0);
    }
}
