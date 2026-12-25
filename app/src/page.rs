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
use oxiguitar_layout::{Layout, Options, engrave};
use oxiguitar_model::Score;
use oxiguitar_render::Raster;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::canvas::{Sheets, TILE};

/// The margin around the page, in points: a phone has no room for a sheet's.
const MARGIN: f32 = 10.0;

/// What the window asks for.
pub(crate) enum Ask {
    /// Engrave the score, `width` points wide. `id` names the engraving.
    Engrave {
        id: u64,
        score: Arc<Score>,
        width: f32,
    },
    /// Draw tiles of engraving `id`, at `scale` pixels per point.
    Tiles {
        id: u64,
        scale: f32,
        tiles: Vec<(u32, u32)>,
    },
}

/// What the thread answers.
pub(crate) enum Tell {
    /// Engraving `id` is done.
    Engraved { id: u64, sheets: Sheets },
    /// One tile of it.
    Tile {
        id: u64,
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
            Ask::Engrave { id, score, width } => {
                let options = Options {
                    layout: Layout::Vertical,
                    screen_width: width,
                    margin: MARGIN,
                    ..Options::default()
                };
                sheets = Sheets::stack(engrave(&score, &fonts, &meta, &options).pages);
                current = id;
                tell(Tell::Engraved {
                    id,
                    sheets: sheets.clone(),
                });
            }
            Ask::Tiles { id, scale, tiles } if id == current => {
                for at in tiles {
                    if let Some(drawn) =
                        sheets.draw_tile(&mut raster, &fonts, &Theme::LIGHT, at.0, at.1, scale)
                    {
                        // Copied here, so the window's thread only passes it on.
                        let pixels = SharedPixelBuffer::clone_from_slice(drawn.data(), TILE, TILE);
                        tell(Tell::Tile { id, at, pixels });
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

    fn engraving(id: u64) -> Ask {
        Ask::Engrave {
            id,
            score: Arc::default(),
            width: 400.0,
        }
    }

    fn tiles(id: u64) -> Ask {
        Ask::Tiles {
            id,
            scale: 1.0,
            tiles: vec![(0, 0)],
        }
    }

    #[test]
    fn only_the_newest_request_counts() {
        let queue = |asks: Vec<Ask>| VecDeque::from(asks);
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
        page.send(engraving(7)).unwrap();
        let Ok(Tell::Engraved { id: 7, sheets }) = told.recv() else {
            panic!("no engraving");
        };
        assert_eq!(sheets.size().0, 400.0, "as wide as asked");
        // Tiles of an engraving that is gone are left out.
        page.send(tiles(6)).unwrap();
        page.send(tiles(7)).unwrap();
        let Ok(Tell::Tile { id: 7, at, pixels }) = told.recv() else {
            panic!("no tile");
        };
        assert_eq!((at, pixels.width(), pixels.height()), ((0, 0), TILE, TILE));
        assert_eq!(pixels.as_slice()[0], Rgba8Pixel::new(255, 255, 255, 255));
    }
}
