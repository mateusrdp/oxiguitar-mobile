// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The page's thread: engraving, and drawing tiles. It sleeps until asked,
//! and only the newest request counts, so scrolling fast or pinching again
//! never waits for work nobody will see.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxiguitar_display::smufl::Metadata;
use oxiguitar_display::{DisplayList, FontSet, Item, Paint, Rect, Rgba, Theme};
use oxiguitar_layout::{Hits, Layout, Options, Paper, default_notation, engrave};
use oxiguitar_model::Score;
use oxiguitar_render::Raster;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::canvas::{Sheets, TILE};
use crate::kept::Ink;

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

/// What a page is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Colours {
    pub(crate) dark: bool,
    pub(crate) ink: Ink,
}

impl Colours {
    /// The colours of everything the file gives none.
    pub(crate) fn theme(self) -> &'static Theme {
        const WHITE: Rgba = Rgba::rgb(0xff, 0xff, 0xff);
        /// [`Theme::PRINT`] the other way round.
        const NIGHT: Theme = Theme {
            ink: WHITE,
            page: Rgba::rgb(0, 0, 0),
            accent: WHITE,
            muted: WHITE,
            warning: Theme::PRINT.warning,
        };
        match (self.ink, self.dark) {
            (Ink::Off, false) => &Theme::LIGHT,
            (Ink::Off, true) => &Theme::DARK,
            // Grey hardly shows on eInk: as on paper, everything is black.
            (_, false) => &Theme::PRINT,
            (_, true) => &NIGHT,
        }
    }
}

/// The sheets without a colour of the file's own: what has one is in ink, and
/// the tints that lie under some bars are left out.
fn plain(sheets: &Sheets) -> Sheets {
    let ink = |paint: &mut Paint| {
        if matches!(paint, Paint::Custom(_)) {
            *paint = Paint::Ink;
        }
    };
    let lists = sheets.lists.iter().map(|list| DisplayList {
        items: (list.items.iter())
            .filter(
                |item| !matches!(item, Item::Rect { paint: Paint::Custom(c), .. } if c.a < u8::MAX),
            )
            .cloned()
            .map(|mut item| {
                match &mut item {
                    Item::Glyphs(run) => ink(&mut run.paint),
                    Item::Line { paint, .. } | Item::Rect { paint, .. } => ink(paint),
                    Item::Path { fill, stroke, .. } => {
                        fill.iter_mut().for_each(ink);
                        stroke.iter_mut().for_each(|(_, paint)| ink(paint));
                    }
                    Item::Image { .. } => {}
                }
                item
            })
            .collect(),
        ..list.clone()
    });
    Sheets {
        lists: Arc::new(lists.collect()),
        rects: sheets.rects.clone(),
    }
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
        colours: Colours,
        tiles: Vec<(u32, u32)>,
    },
}

/// What the thread answers.
pub(crate) enum Tell {
    /// Engraving `id` is done, and is as the one before it but for what lies
    /// in `changed`, on the canvas in points.
    Engraved {
        id: u64,
        sheets: Sheets,
        hits: Hits,
        changed: Vec<Rect>,
    },
    /// One tile of it.
    Tile {
        drawing: u64,
        at: (u32, u32),
        pixels: SharedPixelBuffer<Rgba8Pixel>,
    },
}

/// Where two engravings differ. A change of a note leaves the lines of music
/// before it as they were, and mostly those after it, and what is drawn is
/// listed line after line.
fn differences(old: &Sheets, new: &Sheets) -> Vec<Rect> {
    let mut all = Vec::new();
    for i in 0..old.rects.len().max(new.rects.len()) {
        let (Some(a), Some(b)) = (old.rects.get(i), new.rects.get(i)) else {
            all.extend(old.rects.get(i).or(new.rects.get(i)));
            continue;
        };
        if (a.x, a.y, a.width) != (b.x, b.y, b.width) {
            all.extend([*a, *b]);
            continue;
        }
        if a.height != b.height {
            let y = a.bottom().min(b.bottom());
            all.push(Rect::new(b.x, y, b.width, a.bottom().max(b.bottom()) - y));
        }
        let (one, two) = (&old.lists[i].items, &new.lists[i].items);
        let before = one.iter().zip(two).take_while(|(a, b)| a == b).count();
        let (one, two) = (&one[before..], &two[before..]);
        let after = (one.iter().rev().zip(two.iter().rev()))
            .take_while(|(a, b)| a == b)
            .count();
        let bounds = (one[..one.len() - after].iter())
            .chain(&two[..two.len() - after])
            .map(Item::bounds)
            .reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                let (right, bottom) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
                Rect::new(x, y, right - x, bottom - y)
            });
        // On the canvas, and not empty where a line is thin.
        all.extend(bounds.map(|r| Rect::new(b.x + r.x, b.y + r.y, r.width, r.height).inflate(1.0)));
    }
    all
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
    // The same without colours, once they are asked for.
    let mut uncoloured = None;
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
                let old = std::mem::replace(&mut sheets, Sheets::stack(made.pages));
                uncoloured = None;
                current = id;
                tell(Tell::Engraved {
                    id,
                    sheets: sheets.clone(),
                    hits: made.hits,
                    changed: differences(&old, &sheets),
                });
            }
            Ask::Tiles {
                id,
                drawing,
                scale,
                colours,
                tiles,
            } if id == current => {
                let sheets = if colours.ink == Ink::Mono {
                    uncoloured.get_or_insert_with(|| plain(&sheets))
                } else {
                    &sheets
                };
                for at in tiles {
                    if let Some(drawn) =
                        sheets.draw_tile(&mut raster, &fonts, colours.theme(), at.0, at.1, scale)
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

    fn tiles(id: u64, colours: Colours) -> Ask {
        Ask::Tiles {
            id,
            drawing: 70 + id,
            scale: 1.0,
            colours,
            tiles: vec![(0, 0)],
        }
    }

    #[test]
    fn only_the_newest_request_counts() {
        let queue = |asks: Vec<Ask>| VecDeque::from(asks);
        let engraving = |id| engraving(id, Shape::Vertical(400.0));
        let tiles = |id| tiles(id, Colours::default());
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
        page.send(tiles(6, Colours::default())).unwrap();
        for (dark, ink, colour) in [
            (false, Ink::Off, Theme::LIGHT.page),
            (true, Ink::Off, Theme::DARK.page),
            (false, Ink::Colour, Rgba::rgb(255, 255, 255)),
            (true, Ink::Mono, Rgba::rgb(0, 0, 0)),
        ] {
            page.send(tiles(7, Colours { dark, ink })).unwrap();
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
    fn a_changed_note_leaves_the_rest_of_the_page_as_it_was() {
        let (to, told) = channel();
        let page = start(move |t| {
            let _ = to.send(t);
        });
        let mut score = (*crate::testing::song("song.gp").score).clone();
        let mut engraved = |id, change: &dyn Fn(&mut Score)| {
            change(&mut score);
            let ask = Ask::Engrave {
                id,
                score: Arc::new(score.clone()),
                tracks: vec![0],
                shape: Shape::Vertical(400.0),
            };
            page.send(ask).unwrap();
            let Ok(Tell::Engraved {
                hits,
                changed,
                sheets,
                ..
            }) = told.recv()
            else {
                panic!("no engraving");
            };
            (hits, changed, sheets.size().1)
        };
        engraved(1, &|_| {});
        assert!(engraved(2, &|_| {}).1.is_empty(), "nothing changed");
        let (hits, changed, _) = engraved(3, &|s| {
            let beat = &mut s.tracks[0].staves[0].bars[20].voices[0].beats[1];
            beat.notes[0] = oxiguitar_model::Note::fretted(1, 5);
        });
        let line = (hits.systems.iter())
            .find(|l| crate::place::bars(l).any(|b| b == 20))
            .unwrap();
        assert_eq!(changed.len(), 1);
        assert!(changed[0].y > line.top - 20.0 && changed[0].bottom() < line.bottom + 20.0);
        // A song that gets longer: its end, and nothing above it.
        let before = hits.systems.last().unwrap().top;
        let (_, changed, _) = engraved(4, &|s| {
            for _ in 0..12 {
                s.master_bars.push(s.master_bars[0].clone());
                for staff in s.tracks.iter_mut().flat_map(|t| &mut t.staves) {
                    staff.bars.push(staff.bars[0].clone());
                }
            }
        });
        assert!(!changed.is_empty() && changed.iter().all(|r| r.y > before - 40.0));
    }

    #[test]
    fn a_monochrome_page_has_no_colour_but_the_edges_grey() {
        let mut score = (*crate::testing::song("song.gp").score).clone();
        let red = oxiguitar_model::Color { r: 220, g: 0, b: 0 };
        score.master_bars[0].bar_fill = Some(red);
        score.master_bars[1].bar_color = Some(red);
        let (to, told) = channel();
        let page = start(move |t| {
            let _ = to.send(t);
        });
        page.send(Ask::Engrave {
            id: 1,
            score: Arc::new(score),
            tracks: vec![0],
            shape: Shape::Vertical(400.0),
        })
        .unwrap();
        assert!(matches!(told.recv(), Ok(Tell::Engraved { .. })));
        let drawn = |ink| {
            let colours = Colours { dark: false, ink };
            page.send(tiles(1, colours)).unwrap();
            let Ok(Tell::Tile { pixels, .. }) = told.recv() else {
                panic!("no tile");
            };
            pixels
        };
        let coloured = |pixels: &SharedPixelBuffer<Rgba8Pixel>| {
            let differs = |p: &&Rgba8Pixel| p.r.abs_diff(p.g).max(p.g.abs_diff(p.b)) > 2;
            pixels.as_slice().iter().filter(differs).count()
        };
        assert!(coloured(&drawn(Ink::Colour)) > 1000, "the file's colours");
        let mono = drawn(Ink::Mono);
        assert_eq!(coloured(&mono), 0);
        // The tile reaches further than the page.
        let page: Vec<u8> = (mono.as_slice().iter())
            .filter(|p| p.a == 255)
            .map(|p| p.r)
            .collect();
        let paper = page.iter().filter(|p| **p == 255).count();
        assert!(paper > page.len() * 8 / 10, "no tint is left as grey");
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
