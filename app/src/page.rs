// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The page's thread: engraving, and drawing tiles. It sleeps until asked,
//! and only the newest request counts, so scrolling fast or pinching again
//! never waits for work nobody will see.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxiguitar_display::smufl::Metadata;
use oxiguitar_display::{FontSet, Theme};
use oxiguitar_layout::{Hits, Layout, Options, Paper, default_notation, engrave};
use oxiguitar_model::Score;
use oxiguitar_render::Raster;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::canvas::{Sheets, TILE};

/// The margin around the page, in points: a phone has no room for a sheet's.
const MARGIN: f32 = 10.0;

/// How the bars are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    /// On sheets of paper, one below the other.
    Pages,
    /// On one long sheet this many points wide.
    Vertical(f32),
}

/// The width of a sheet of [`Shape::Pages`], in points.
pub(crate) fn paper_width() -> f32 {
    Paper::default().size().0
}

/// The colours of a dark or a light page.
pub(crate) fn theme(dark: bool) -> &'static Theme {
    if dark { &Theme::DARK } else { &Theme::LIGHT }
}

fn options(score: &Score, tracks: Vec<usize>, shape: Shape) -> Options {
    let base = Options {
        // As the desktop: tablature where there is one, else the staff.
        notation: (tracks.iter())
            .filter_map(|&i| Some((i, default_notation(score.tracks.get(i)?))))
            .collect(),
        tracks,
        ..Options::default()
    };
    match shape {
        Shape::Pages => base.with_paper(Paper::default()),
        Shape::Vertical(width) => Options {
            layout: Layout::Vertical,
            screen_width: width,
            margin: MARGIN,
            ..base
        },
    }
}

/// What the window asks for.
pub(crate) enum Ask {
    /// Engrave these tracks of the score, one below the other. `id` names the engraving.
    Engrave {
        id: u64,
        score: Arc<Score>,
        tracks: Vec<usize>,
        shape: Shape,
    },
    /// Draw tiles of engraving `id`, at `scale` pixels per point. `drawing`
    /// comes back with each: tiles of another scale or theme are not mixed.
    Tiles {
        id: u64,
        drawing: u64,
        scale: f32,
        dark: bool,
        tiles: Vec<(u32, u32)>,
    },
}

/// What the thread answers.
pub(crate) enum Tell {
    /// Engraving `id` is done.
    Engraved { id: u64, sheets: Sheets, hits: Hits },
    /// One tile of it.
    Tile {
        drawing: u64,
        at: (u32, u32),
        pixels: SharedPixelBuffer<Rgba8Pixel>,
    },
}

/// Starts the thread, which ends when the sender is dropped. `tell` is called
/// on it.
pub(crate) fn start(tell: impl Fn(Tell) + Send + 'static) -> Sender<Ask> {
    let (to, from) = channel();
    std::thread::Builder::new()
        .name("page".into())
        .spawn(move || run(&from, &tell))
        .expect("the system makes threads");
    to
}

/// Whether something that waits makes `ask` useless: a new engraving replaces
/// everything before it, and new tiles replace older tiles.
fn outdated(ask: &Ask, waiting: &VecDeque<Ask>) -> bool {
    waiting.iter().any(|w| {
        matches!(w, Ask::Engrave { .. })
            || matches!((w, ask), (Ask::Tiles { .. }, Ask::Tiles { .. }))
    })
}

fn run(from: &Receiver<Ask>, tell: &dyn Fn(Tell)) {
    let fonts = FontSet::bundled();
    let meta = Metadata::bravura().expect("the bundled font's metadata reads");
    let mut raster = Raster::new();
    let mut sheets = Sheets::default();
    let mut current = 0;
    let mut waiting = VecDeque::new();
    loop {
        if waiting.is_empty() {
            match from.recv() {
                Ok(ask) => waiting.push_back(ask),
                Err(_) => return,
            }
        }
        waiting.extend(from.try_iter());
        let Some(ask) = waiting.pop_front() else {
            continue;
        };
        if outdated(&ask, &waiting) {
            continue;
        }
        match ask {
            Ask::Engrave {
                id,
                score,
                tracks,
                shape,
            } => {
                let made = engrave(&score, &fonts, &meta, &options(&score, tracks, shape));
                sheets = Sheets::stack(made.pages);
                current = id;
                tell(Tell::Engraved {
                    id,
                    sheets: sheets.clone(),
                    hits: made.hits,
                });
            }
            Ask::Tiles {
                id,
                drawing,
                scale,
                dark,
                tiles,
            } if id == current => {
                for at in tiles {
                    if let Some(drawn) =
                        sheets.draw_tile(&mut raster, &fonts, theme(dark), at.0, at.1, scale)
                    {
                        // Copied here, so the window's thread only passes it on.
                        let pixels = SharedPixelBuffer::clone_from_slice(drawn.data(), TILE, TILE);
                        tell(Tell::Tile {
                            drawing,
                            at,
                            pixels,
                        });
                    }
                    waiting.extend(from.try_iter());
                    if !waiting.is_empty() {
                        break;
                    }
                }
            }
            Ask::Tiles { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engraving(id: u64, shape: Shape) -> Ask {
        Ask::Engrave {
            id,
            score: Arc::default(),
            tracks: vec![0],
            shape,
        }
    }

    fn tiles(id: u64, dark: bool) -> Ask {
        Ask::Tiles {
            id,
            drawing: 70 + id,
            scale: 1.0,
            dark,
            tiles: vec![(0, 0)],
        }
    }

    #[test]
    fn only_the_newest_request_counts() {
        let queue = |asks: Vec<Ask>| VecDeque::from(asks);
        let engraving = |id| engraving(id, Shape::Vertical(400.0));
        let tiles = |id| tiles(id, false);
        assert!(outdated(&tiles(1), &queue(vec![tiles(1)])));
        assert!(outdated(&tiles(1), &queue(vec![engraving(2)])));
        assert!(outdated(
            &engraving(1),
            &queue(vec![tiles(1), engraving(2)])
        ));
        // An engraving that only its own tiles wait for is still needed.
        assert!(!outdated(&engraving(1), &queue(vec![tiles(1)])));
        assert!(!outdated(&tiles(1), &queue(vec![])));
    }

    #[test]
    fn a_page_is_engraved_and_its_tiles_drawn() {
        let (to, told) = channel();
        let page = start(move |t| {
            let _ = to.send(t);
        });
        page.send(engraving(7, Shape::Vertical(400.0))).unwrap();
        let Ok(Tell::Engraved { id: 7, sheets, .. }) = told.recv() else {
            panic!("no engraving");
        };
        assert_eq!(sheets.size().0, 400.0, "as wide as asked");
        // Tiles of an engraving that is gone are left out.
        page.send(tiles(6, false)).unwrap();
        for (dark, colour) in [(false, Theme::LIGHT.page), (true, Theme::DARK.page)] {
            page.send(tiles(7, dark)).unwrap();
            let Ok(Tell::Tile {
                drawing: 77,
                at,
                pixels,
            }) = told.recv()
            else {
                panic!("no tile");
            };
            assert_eq!((at, pixels.width(), pixels.height()), ((0, 0), TILE, TILE));
            assert_eq!(
                pixels.as_slice()[0],
                Rgba8Pixel::new(colour.r, colour.g, colour.b, 255)
            );
        }
    }

    #[test]
    fn a_page_shows_its_tracks_on_paper_or_on_one_long_sheet() {
        let score = crate::testing::song("song.gp").score;
        let made = |tracks: &[usize], shape| {
            let (fonts, meta) = (FontSet::bundled(), Metadata::bravura().unwrap());
            engrave(
                &score,
                &fonts,
                &meta,
                &options(&score, tracks.to_vec(), shape),
            )
        };
        let pages = made(&[1], Shape::Pages);
        assert!(pages.pages.len() > 1, "{} pages", pages.pages.len());
        assert_eq!(pages.pages[0].width, paper_width());
        let long = made(&[1], Shape::Vertical(300.0));
        assert_eq!((long.pages.len(), long.pages[0].width), (1, 300.0));
        for made in [pages, long] {
            let mut staves = made.hits.systems.iter().flat_map(|s| &s.staves);
            assert!(staves.all(|s| s.track == 1 && s.tablature.is_some()));
        }
        // Several share every line of music, in the score's order.
        let both = made(&[0, 1], Shape::Vertical(300.0));
        for line in &both.hits.systems {
            let staves: Vec<_> = line.staves.iter().map(|s| s.track).collect();
            assert_eq!(staves, [0, 1]);
            assert!(line.staves[0].bottom < line.staves[1].top);
            assert!(line.staves[1].tablature.is_some());
        }
    }
}
