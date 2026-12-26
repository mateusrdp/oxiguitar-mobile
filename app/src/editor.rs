// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Editing the open song, without the window: the caret, and every change with
//! its undo. The commands themselves are the core's (`oxiguitar-edit`).

use oxiguitar_edit::{Caret, History, VOICES, onsets};
use oxiguitar_layout::Hits;
use oxiguitar_model::Score;

use crate::player::At;

/// The pencil and what it has done to the open song.
#[derive(Debug, Default)]
pub(crate) struct Editor {
    /// Where the next change goes. None: the pencil is off, and nothing
    /// changes the song.
    caret: Option<Caret>,
    /// Where it was when the pencil was last put down.
    last: Option<Caret>,
    history: History,
}

impl Editor {
    pub(crate) fn is_on(&self) -> bool {
        self.caret.is_some()
    }

    pub(crate) fn caret(&self) -> Option<Caret> {
        self.caret
    }

    /// Takes the pencil up on a track, at the beat that sounds at a place:
    /// where it was, if that is the same beat.
    pub(crate) fn take_up(&mut self, score: &Score, track: usize, at: At) {
        let caret = caret_from(score, track, at);
        let same = |last: &Caret| last.track == track && place_of(score, *last) == at;
        self.caret = (self.last.and_then(|c| c.clamp(score)))
            .filter(same)
            .or(caret);
    }

    /// Puts the pencil down. What was done can still be undone when it is
    /// taken up again.
    pub(crate) fn put_down(&mut self) {
        self.last = self.caret.take();
    }

    /// Moves the caret.
    pub(crate) fn go_to(&mut self, caret: Caret) {
        self.caret = Some(caret);
    }

    /// The pencil works on a track that is on the page: the caret goes to the
    /// first of them when its own no longer is.
    pub(crate) fn keep_to(&mut self, score: &Score, tracks: &[usize]) {
        if let (Some(caret), Some(&first)) = (self.caret, tracks.first())
            && !tracks.contains(&caret.track)
        {
            self.caret = Some(caret.to_staff(score, first, 0));
        }
    }

    /// Makes a change at the caret. Whether there was anything to change.
    #[cfg(test)]
    pub(crate) fn apply(&mut self, score: &mut Score, command: oxiguitar_edit::Command) -> bool {
        let edited = (self.caret)
            .and_then(|c| oxiguitar_edit::apply(score, &mut self.history, c, None, command));
        if let Some(edited) = &edited {
            self.caret = Some(edited.caret);
        }
        edited.is_some()
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.history.undo_label().is_some()
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.history.redo_label().is_some()
    }

    /// Takes the last change back. Whether there was one.
    pub(crate) fn undo(&mut self, score: &mut Score) -> bool {
        let undone = self.history.undo(score).is_some();
        self.settle(score);
        undone
    }

    /// Makes the change again that was last taken back.
    pub(crate) fn redo(&mut self, score: &mut Score) -> bool {
        let redone = self.history.redo(score).is_some();
        self.settle(score);
        redone
    }

    /// The caret's beat or bar may be gone.
    fn settle(&mut self, score: &Score) {
        self.caret = self.caret.and_then(|c| c.clamp(score));
    }
}

/// Where the player is when it is at the caret.
pub(crate) fn place_of(score: &Score, caret: Caret) -> At {
    At {
        bar: caret.bar,
        offset: caret.onset(score).to_f64(),
    }
}

/// The caret on a track's first voice and top string, at the beat that sounds
/// at a place.
fn caret_from(score: &Score, track: usize, at: At) -> Option<Caret> {
    let start = Caret::at_start(score, track)?.to_bar(score, at.bar);
    let beat = start.voice_in(score).map_or(0, |v| {
        let after = |o: &oxiguitar_model::Ratio| o.to_f64() > at.offset + 1e-9;
        let starts = onsets(v);
        let next = starts.iter().position(after).unwrap_or(starts.len());
        next.saturating_sub(1)
    });
    Caret { beat, ..start }.clamp(score)
}

/// The caret for a tap at a point of a sheet: on the string there, or `string`
/// where there is none, and the nearest beat of any voice. Of voices with a
/// beat there, the one whose note is on that string.
pub(crate) fn caret_at(
    score: &Score,
    hits: &Hits,
    (sheet, x, y): (usize, f32, f32),
    string: u8,
) -> Option<Caret> {
    /// Voices' beats this close, in points, are one above the other.
    const TOGETHER: f32 = 2.0;
    let near: Vec<(f32, bool, Caret)> = (0..VOICES)
        .filter_map(|voice| {
            let spot = hits.hit(sheet, x, y, voice)?;
            let caret = Caret {
                track: spot.track,
                staff: spot.staff,
                voice,
                bar: spot.bar,
                beat: spot.beat.unwrap_or(0),
                string: spot.string.unwrap_or(string),
            }
            .clamp(score)?;
            let beats = caret.voice_in(score).map_or(&[][..], |v| &v.beats);
            if beats.is_empty() && voice > 0 {
                return None;
            }
            let on = (beats.get(caret.beat))
                .is_some_and(|b| b.notes.iter().any(|n| n.string() == Some(caret.string)));
            let column = found(hits, caret)?.column;
            let far = (column.x + column.width / 2.0 - x).abs();
            Some((far, on, caret))
        })
        .collect();
    let nearest = near.iter().map(|n| n.0).fold(f32::INFINITY, f32::min);
    (near.into_iter())
        .filter(|n| n.0 <= nearest + TOGETHER)
        .min_by_key(|(_, on, caret)| (!on, caret.voice))
        .map(|(_, _, caret)| caret)
}

/// Where the caret is drawn.
pub(crate) fn found(hits: &Hits, c: Caret) -> Option<oxiguitar_layout::Found> {
    hits.find(c.track, c.staff, c.bar, c.voice, c.beat, c.string, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxiguitar_model::{Beat, Duration, Note, NoteValue, Voice};

    /// The first bar's second voice: a half note on string 5, then one on
    /// string 6. The first has four quarters on string 1.
    fn two_voices() -> Score {
        let mut score = (*crate::testing::song("song.gp").score).clone();
        let beat = |string| Beat {
            duration: Duration::new(NoteValue::Half),
            notes: vec![Note::fretted(string, 0)],
            ..Beat::default()
        };
        score.tracks[0].staves[0].bars[0].voices.push(Voice {
            beats: vec![beat(5), beat(6)],
        });
        score
    }

    #[test]
    fn a_tap_finds_the_beat_and_the_string_in_every_voice() {
        use oxiguitar_display::{FontSet, smufl::Metadata};
        let score = two_voices();
        let made = oxiguitar_layout::engrave(
            &score,
            &FontSet::bundled(),
            &Metadata::bravura().unwrap(),
            &oxiguitar_layout::Options {
                tracks: vec![0],
                ..Default::default()
            },
        );
        let hits = made.hits;
        let column = |voice, beat, string| {
            let caret = Caret {
                voice,
                beat,
                string,
                ..Caret::at_start(&score, 0).unwrap()
            };
            let found = found(&hits, caret).unwrap();
            let string = found.string.unwrap();
            (
                found.sheet,
                string.x + string.width / 2.0,
                string.y + string.height / 2.0,
            )
        };
        let tap = |point| {
            let c = caret_at(&score, &hits, point, 1).unwrap();
            (c.voice, c.beat, c.string)
        };
        assert_eq!(tap(column(0, 0, 1)), (0, 0, 1));
        assert_eq!(tap(column(0, 1, 4)), (0, 1, 4), "an empty string");
        // Where both voices have a beat, the one whose note is there.
        assert_eq!(tap(column(1, 1, 6)), (1, 1, 6));
        assert_eq!(tap(column(0, 2, 6)), (1, 1, 6));
        assert_eq!(tap(column(0, 2, 1)), (0, 2, 1));
        assert_eq!(caret_at(&score, &hits, (0, -50.0, 0.0), 1), None);
    }

    #[test]
    fn the_caret_starts_at_the_beat_that_sounds() {
        let score = two_voices();
        let at = |bar, offset| {
            let c = caret_from(&score, 1, At { bar, offset }).unwrap();
            assert_eq!(place_of(&score, c).bar, c.bar);
            (c.track, c.bar, c.beat)
        };
        assert_eq!(at(0, 0.0), (1, 0, 0));
        assert_eq!(at(3, 0.25), (1, 3, 1));
        assert_eq!(at(3, 0.4), (1, 3, 1));
        assert_eq!(at(3, 5.0), (1, 3, 3));
        assert_eq!(at(9999, 0.0).1, score.bar_count() - 1);
    }
}
