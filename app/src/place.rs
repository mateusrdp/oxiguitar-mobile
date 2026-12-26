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

fn bars(system: &SystemHits) -> impl Iterator<Item = usize> {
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
