// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Editing the open song, without the window: the caret, and every change with
//! its undo. The commands themselves are the core's (`oxiguitar-edit`).

use std::sync::Arc;

use oxiguitar_edit::{
    Caret, Clip, Command, Effect, History, Paste, Region, Selection, VOICES, onsets,
};
use oxiguitar_host::api::event::{Position, Selection as Told};
use oxiguitar_layout::Hits;
use oxiguitar_model::{
    Bar, Beat, BeatKind, Bend, BendPoint, MasterBar, Note, NotePlace, Pitch, Ratio, Score, Slide,
    Staff, Track, Tuplet, Voice, drums,
};

use crate::player::At;

/// The pencil and what it has done to the open song.
#[derive(Debug, Default)]
pub(crate) struct Editor {
    /// Where the next change goes. None: the pencil is off, and nothing
    /// changes the song.
    caret: Option<Caret>,
    /// Where it was when the pencil was last put down.
    last: Option<Caret>,
    /// Beats of one voice, for what is done to more than one.
    selection: Option<Selection>,
    /// What was cut or copied.
    clip: Option<Arc<Clip>>,
    history: History,
}

impl Editor {
    /// For another song, into which what was copied can be pasted.
    pub(crate) fn for_another(&self) -> Editor {
        Editor {
            clip: self.clip.clone(),
            ..Editor::default()
        }
    }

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
        self.selection = None;
    }

    /// Moves the caret, away from what was selected.
    pub(crate) fn go_to(&mut self, caret: Caret) {
        self.caret = Some(caret);
        self.selection = None;
    }

    pub(crate) fn selection(&self) -> Option<Selection> {
        self.selection
    }

    /// Selects these bars, the last one too, in the caret's voice, or the
    /// caret's own; or nothing again.
    pub(crate) fn select(&mut self, score: &Score, bars: Option<(usize, usize)>) {
        let Some(caret) = self.caret.filter(|_| self.selection.is_none()) else {
            self.selection = None;
            return;
        };
        let (first, last) = bars.unwrap_or((caret.bar, caret.bar));
        let end = caret.to_bar(score, last);
        let beats = end.voice_in(score).map_or(0, |v| v.beats.len());
        self.selection = Some(Selection::Beats {
            track: caret.track,
            staff: caret.staff,
            voice: caret.voice,
            from: (first, 0),
            to: (last, beats.saturating_sub(1)),
        });
    }

    /// Moves an end of the selection, the first or the last, to a beat, but not
    /// past the other. Whether it moved.
    pub(crate) fn drag(&mut self, first: bool, beat: (usize, usize)) -> bool {
        let Some(Selection::Beats { from, to, .. }) = &mut self.selection else {
            return false;
        };
        let (end, beat) = if first {
            (from, beat.min(*to))
        } else {
            let beat = beat.max(*from);
            (to, beat)
        };
        std::mem::replace(end, beat) != beat
    }

    /// What is selected, or the caret, as plugins are told of it.
    pub(crate) fn told(&self) -> Option<Told> {
        let n = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let place = |(bar, beat)| Position {
            bar: n(bar),
            beat: n(beat),
        };
        let caret = self.caret?;
        Some(match self.selection {
            Some(Selection::Beats {
                track,
                staff,
                voice,
                from,
                to,
            }) => Told::Beats {
                track: n(track),
                staff: n(staff),
                voice: n(voice),
                from: place(from),
                to: place(to),
            },
            // The app selects beats only.
            _ => Told::Caret {
                track: n(caret.track),
                staff: n(caret.staff),
                voice: n(caret.voice),
                bar: n(caret.bar),
                beat: n(caret.beat),
                string: caret.string,
            },
        })
    }

    /// Whether there is anything to copy.
    pub(crate) fn can_copy(&self, score: &Score) -> bool {
        self.copied(score).is_some()
    }

    pub(crate) fn can_paste(&self) -> bool {
        self.clip.is_some()
    }

    fn copied(&self, score: &Score) -> Option<Clip> {
        oxiguitar_edit::copy(score, self.caret?, self.selection)
    }

    /// Copies what is selected, or the caret's beat.
    pub(crate) fn copy(&mut self, score: &Score) {
        if let Some(clip) = self.copied(score) {
            self.clip = Some(Arc::new(clip));
        }
    }

    /// Copies it and takes it out.
    pub(crate) fn cut(&mut self, score: &mut Score) -> bool {
        self.copy(score);
        self.apply_to_all(score, Command::Cut)
    }

    /// Puts what was copied over what is there, from the selection's start on
    /// or else from the caret's beat.
    pub(crate) fn paste(&mut self, score: &mut Score) -> bool {
        let Some(clip) = self.clip.clone() else {
            return false;
        };
        if let (Some(Selection::Beats { from, .. }), Some(caret)) = (self.selection, self.caret) {
            self.caret = Some(Caret {
                bar: from.0,
                beat: from.1,
                ..caret
            });
        }
        self.apply(score, Command::Paste(Paste { clip }))
    }

    /// Makes rests of what is selected, or of the caret's beat.
    pub(crate) fn rest(&mut self, score: &mut Score) -> bool {
        match self.selection {
            Some(_) => self.apply_to_all(score, Command::ClearBeats),
            None => self.apply(score, Command::Rest),
        }
    }

    /// The pencil works on a track that is on the page: the caret goes to the
    /// first of them when its own no longer is.
    pub(crate) fn keep_to(&mut self, score: &Score, tracks: &[usize]) {
        if let (Some(caret), Some(&first)) = (self.caret, tracks.first())
            && !tracks.contains(&caret.track)
        {
            self.go_to(caret.to_staff(score, first, 0));
        }
    }

    /// Writes the note of a key of the strip ([`keys`]) at the caret, which
    /// stays there: the next one may be of the same chord.
    pub(crate) fn write(&mut self, score: &mut Score, key: u8) -> bool {
        let Some(caret) = &mut self.caret else {
            return false;
        };
        let command = if is_drums(score, *caret) {
            // Each element has a line of its own.
            caret.string = drums::element(Pitch(key)).line;
            Command::Drum(key)
        } else {
            Command::Fret {
                fret: key,
                again: false,
            }
        };
        self.apply(score, command)
    }

    /// Goes to the next beat, or from the last one on to a new bar. Whether
    /// that changed the song. There is no bar after an empty one: a press too
    /// many would leave them behind.
    pub(crate) fn next(&mut self, score: &mut Score) -> bool {
        let Some(caret) = self.caret else {
            return false;
        };
        let next = caret.next_beat(score);
        self.go_to(next);
        let empty = caret.voice_in(score).is_none_or(|v| v.beats.is_empty());
        next == caret && !empty && self.apply(score, Command::AppendBar)
    }

    /// Ties the caret's note to the one before it on its string, or where
    /// there is no note yet everything that sounded before; or unties it.
    pub(crate) fn tie(&mut self, score: &mut Score) -> bool {
        let none = (self.caret)
            .and_then(|c| beat_at(score, c))
            .is_none_or(|b| b.notes.is_empty());
        self.apply(score, if none { Command::TieBeat } else { Command::Tie })
    }

    /// Bends by a tone, then by a semitone, then no longer. A bend of another
    /// shape, which the desktop makes, goes at once.
    pub(crate) fn bend(&mut self, score: &mut Score) -> bool {
        let Some(caret) = self.caret else {
            return false;
        };
        let bend = marked(score, caret, self.selection)
            .next()
            .and_then(|(_, n)| n.effects.bend.as_ref());
        let next = match bend {
            None => Some(bend_by(200)),
            Some(b) if *b == bend_by(200) => Some(bend_by(100)),
            Some(_) => None,
        };
        self.apply_to_all(score, Command::Bend(next))
    }

    /// Whether an effect has a note to be on.
    pub(crate) fn can_mark(&self, score: &Score) -> bool {
        (self.caret).is_some_and(|c| {
            let strings = !is_drums(score, c) && !keys(score, c).is_empty();
            strings && marked(score, c, self.selection).next().is_some()
        })
    }

    /// Deletes what [`deletes`] says.
    pub(crate) fn delete(&mut self, score: &mut Score) -> bool {
        if self.selection.is_some() {
            return self.apply_to_all(score, Command::DeleteBeats);
        }
        match self.caret.and_then(|c| deletes(score, c)) {
            Some(command) => self.apply(score, command),
            None => false,
        }
    }

    /// Makes a change at the caret, and leaves what was selected. Whether there
    /// was anything to change.
    pub(crate) fn apply(&mut self, score: &mut Score, command: Command) -> bool {
        self.selection = None;
        self.apply_to_all(score, command)
    }

    /// Makes a change to all that is selected, which stays so while it is
    /// there, or else at the caret. Whether there was anything to change.
    pub(crate) fn apply_to_all(&mut self, score: &mut Score, command: Command) -> bool {
        let gone = matches!(command, Command::Cut | Command::DeleteBeats);
        let edited = (self.caret).and_then(|c| {
            oxiguitar_edit::apply(score, &mut self.history, c, self.selection, command)
        });
        self.selection = self.selection.filter(|_| !gone);
        self.check_selection(score);
        if let Some(edited) = &edited {
            self.caret = Some(edited.caret);
        }
        edited.is_some()
    }

    /// Whether the song differs from when it was opened, or last
    /// [`Editor::is_saved`].
    pub(crate) fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    /// The song as it now is was saved.
    pub(crate) fn is_saved(&mut self) {
        self.history.mark_saved();
    }

    /// Puts another song in its place, which can be undone.
    pub(crate) fn replace(&mut self, score: &mut Score, by: Score) -> bool {
        (self.history).record(score, "Back to the File", vec![Region::Whole], |s| *s = by);
        self.settle(score);
        true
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
        self.check_selection(score);
    }

    /// Lets go of a selection whose beats are no longer there.
    fn check_selection(&mut self, score: &Score) {
        let there = |s: &Selection| {
            let Selection::Beats {
                track,
                staff,
                voice,
                from,
                to,
            } = *s
            else {
                return false;
            };
            [from, to].into_iter().all(|(bar, beat)| {
                (score.tracks.get(track))
                    .and_then(|t| t.staves.get(staff)?.bars.get(bar)?.voices.get(voice))
                    .is_some_and(|v| beat < v.beats.len().max(1))
            })
        };
        self.selection = self.selection.filter(there);
    }
}

fn is_drums(score: &Score, caret: Caret) -> bool {
    (score.tracks.get(caret.track)).is_some_and(|t| t.instrument.percussion)
}

/// What the strip offers at the caret, in order: a string's frets, or on a drum
/// track the numbers of the kit's elements, as drum tablature has them, the
/// usual ones first. Nothing on a staff without strings.
pub(crate) fn keys(score: &Score, caret: Caret) -> Vec<u8> {
    /// From the bass drum to the ride cymbal.
    const USUAL: std::ops::RangeInclusive<u8> = 35..=59;
    if is_drums(score, caret) {
        let others = drums::KEYS.filter(|k| !USUAL.contains(k));
        return USUAL.chain(others).collect();
    }
    let staff = (score.tracks.get(caret.track)).and_then(|t| t.staves.get(caret.staff));
    match staff.filter(|s| s.string_count() > 0) {
        Some(staff) => (0..=staff.fret_count).collect(),
        None => Vec::new(),
    }
}

fn beat_at(score: &Score, caret: Caret) -> Option<&Beat> {
    caret.voice_in(score)?.beats.get(caret.beat)
}

/// Which of the strip's keys the note on the caret's string is, if there is
/// one.
pub(crate) fn key_here(score: &Score, caret: Caret) -> Option<u8> {
    let notes = &beat_at(score, caret)?.notes;
    notes.iter().find_map(|n| match n.place {
        NotePlace::Fretted { string, fret } => (string == caret.string).then_some(fret),
        NotePlace::Pitched(key) => {
            (is_drums(score, caret) && drums::element(key).line == caret.string).then_some(key.0)
        }
    })
}

/// What deleting takes away at the caret: the note on its string, which leaves
/// a rest when it was the last, or a rest with its time.
pub(crate) fn deletes(score: &Score, caret: Caret) -> Option<Command> {
    let beat = beat_at(score, caret)?;
    if beat.notes.is_empty() {
        return Some(Command::DeleteBeats);
    }
    if is_drums(score, caret) {
        return key_here(score, caret).map(Command::DeleteDrum);
    }
    let has_strings = !keys(score, caret).is_empty();
    (!has_strings || key_here(score, caret).is_some()).then_some(Command::DeleteNote)
}

/// The notes an effect goes on, each with its beat: those of the selection, or
/// the one on the caret's string.
fn marked(
    score: &Score,
    caret: Caret,
    selection: Option<Selection>,
) -> impl Iterator<Item = (&Beat, &Note)> {
    let all = selection.is_some();
    let here = Selection::Beats {
        track: caret.track,
        staff: caret.staff,
        voice: caret.voice,
        from: (caret.bar, caret.beat),
        to: (caret.bar, caret.beat),
    };
    (selection.unwrap_or(here).spans(score).into_iter())
        .filter_map(move |span| {
            let (voice, first, last) = span.beats?;
            let staff = score.tracks.get(span.at.track)?.staves.get(span.at.staff)?;
            let beats = &staff.bars.get(span.at.bar)?.voices.get(voice)?.beats;
            // The caret may be after the last one.
            beats.get(first..=last)
        })
        .flatten()
        .flat_map(|beat| beat.notes.iter().map(move |n| (beat, n)))
        .filter(move |(_, n)| all || n.string() == Some(caret.string))
}

/// A bend up by so many cents, reached half way, as the desktop makes it.
fn bend_by(cents: i32) -> Bend {
    let point = |at, cents| BendPoint {
        offset: Ratio::new(at, 2).unwrap_or(Ratio::ZERO),
        cents,
    };
    Bend {
        points: vec![point(0, 0), point(1, cents), point(2, cents)],
    }
}

/// What the caret's note and beat are, for the buttons that switch it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Marks {
    pub(crate) rest: bool,
    pub(crate) tie: bool,
    pub(crate) dot: bool,
    pub(crate) triplet: bool,
    pub(crate) hammer: bool,
    pub(crate) slide: bool,
    pub(crate) bend: bool,
    pub(crate) mute: bool,
}

/// Slides as the button makes them: into the next note, which isn't struck.
pub(crate) const SLIDE: Effect = Effect::Slide(Slide::Legato);

pub(crate) fn marks(score: &Score, caret: Caret) -> Marks {
    let Some(beat) = beat_at(score, caret) else {
        return Marks::default();
    };
    // On a staff without strings the caret is on all its notes.
    let note = (beat.notes.iter()).find(|n| n.string().is_none_or(|s| s == caret.string));
    Marks {
        rest: beat.kind == BeatKind::Rest,
        tie: note.is_some_and(|n| n.tie),
        dot: beat.duration.dots == 1,
        triplet: beat.duration.tuplets == [Tuplet::TRIPLET],
        hammer: note.is_some_and(|n| Effect::HammerPull.on_note(beat, n)),
        slide: note.is_some_and(|n| SLIDE.on_note(beat, n)),
        bend: note.is_some_and(|n| n.effects.bend.is_some()),
        mute: note.is_some_and(|n| Effect::PalmMute.on_note(beat, n)),
    }
}

/// The caret's beat alone, in a score of one bar with the song's instruments,
/// and how long it lasts in seconds. Nothing for a rest. So a long song is
/// heard as soon as a short one.
pub(crate) fn beat_alone(score: &Score, caret: Caret) -> Option<(Score, f64)> {
    /// A long note is known long before it ends.
    const LONGEST: f64 = 2.0;
    let beat = beat_at(score, caret).filter(|b| !b.notes.is_empty())?;
    let master = score.master_bars.get(caret.bar)?;
    let here = caret.onset(score);
    let changes = |bar: usize, m: &MasterBar| {
        (m.tempo_changes.iter().rev())
            .find(|t| bar < caret.bar || t.position <= here)
            .map(|t| t.bpm)
    };
    let tempo = (score.master_bars[..=caret.bar].iter().enumerate().rev())
        .find_map(|(bar, m)| changes(bar, m))
        .unwrap_or(score.initial_tempo);
    let mut beat = beat.clone();
    beat.chord = None;
    // It is struck, with nothing before it that it could go on from.
    beat.notes.iter_mut().for_each(|n| n.tie = false);
    let length = beat.duration.length()?.to_f64() * 4.0 * 60.0 / tempo;
    let mut beat = Some(beat);
    let tracks = (score.tracks.iter().enumerate()).map(|(t, track)| Track {
        name: track.name.clone(),
        instrument: track.instrument,
        staves: (track.staves.iter().enumerate())
            .map(|(s, staff)| Staff {
                tuning: staff.tuning.clone(),
                capo: staff.capo,
                fret_count: staff.fret_count,
                transposition: staff.transposition,
                bars: vec![Bar {
                    voices: vec![Voice {
                        beats: ((t, s) == (caret.track, caret.staff))
                            .then(|| beat.take())
                            .flatten()
                            .into_iter()
                            .collect(),
                    }],
                    ..Bar::default()
                }],
                ..Staff::default()
            })
            .collect(),
        plugins: track.plugins.clone(),
        effects: track.effects.clone(),
        play_chords: track.play_chords,
        played_by: track.played_by.clone(),
        ..Track::default()
    });
    let alone = Score {
        initial_tempo: tempo,
        tracks: tracks.collect(),
        master_bars: vec![MasterBar {
            time_signature: master.time_signature,
            ..MasterBar::default()
        }],
        ..Score::new()
    };
    Some((alone, length.min(LONGEST)))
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
        let after = |o: &Ratio| o.to_f64() > at.offset + 1e-9;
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

/// The beat that an end of the selection, dragged to a point of a sheet, is
/// beside: the first one after it, or the last one before it, of the selected
/// voice.
pub(crate) fn beat_beside(
    hits: &Hits,
    selection: Selection,
    first: bool,
    (sheet, x, y): (usize, f32, f32),
) -> Option<(usize, usize)> {
    let Selection::Beats {
        track,
        staff,
        voice,
        ..
    } = selection
    else {
        return None;
    };
    let away = |l: &oxiguitar_layout::SystemHits| (l.top - y).max(y - l.bottom).max(0.0);
    let line = (hits.systems.iter())
        .filter(|l| l.sheet == sheet)
        .min_by(|a, b| away(a).total_cmp(&away(b)))?;
    let bars = &(line.staves.iter())
        .find(|s| (s.track, s.staff) == (track, staff))?
        .bars;
    // On a bar line it is the bar inside. Beside the music it is the line's
    // first or its last.
    let inside = if first { x + 1.0 } else { x - 1.0 };
    let bar = (bars.iter())
        .find(|b| inside < b.end)
        .or_else(|| bars.last())?;
    let beats = || bar.beats.iter().filter(|b| b.voice == voice);
    // A beat's end is where the next one is.
    let beat = if first {
        beats()
            .find(|b| b.x >= inside)
            .or_else(|| beats().next_back())
    } else {
        beats().rfind(|b| b.x < inside).or_else(|| beats().next())
    };
    Some((bar.bar, beat.map_or(0, |b| b.beat)))
}

/// Where the caret is drawn.
pub(crate) fn found(hits: &Hits, c: Caret) -> Option<oxiguitar_layout::Found> {
    hits.find(c.track, c.staff, c.bar, c.voice, c.beat, c.string, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxiguitar_model::{Duration, NoteValue};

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

    #[test]
    fn the_strip_offers_what_the_caret_can_take() {
        let mut score = two_voices();
        let caret = Caret::at_start(&score, 0).unwrap();
        score.tracks[0].staves[0].fret_count = 22;
        assert_eq!(keys(&score, caret), (0..=22).collect::<Vec<_>>());
        assert_eq!(key_here(&score, caret), Some(3));
        assert_eq!(key_here(&score, Caret { string: 2, ..caret }), None);
        score.tracks[0].staves[0].tuning.clear();
        assert_eq!(keys(&score, caret), [0u8; 0], "a piano");

        score.tracks[1].instrument.percussion = true;
        let caret = Caret { track: 1, ..caret };
        let kit = keys(&score, caret);
        assert_eq!((kit[0], kit.len()), (35, drums::KEYS.count()));
        let mut editor = Editor::default();
        editor.go_to(Caret { beat: 1, ..caret });
        // The bass drum and the snare, each on its line.
        for key in [36, 38] {
            assert!(editor.write(&mut score, key));
            assert_eq!(key_here(&score, editor.caret().unwrap()), Some(key));
        }
        let beat = beat_at(&score, editor.caret().unwrap()).unwrap();
        assert_eq!(beat.notes.len(), 2);
    }

    #[test]
    fn a_beat_alone_has_the_tempo_of_its_place() {
        let mut score = two_voices();
        let change = |position, bpm| oxiguitar_model::TempoChange {
            position: oxiguitar_model::Ratio::new(position, 4).unwrap(),
            bpm,
            label: String::new(),
            linear: false,
        };
        score.master_bars[1].tempo_changes = vec![change(0, 60.0), change(2, 240.0)];
        let seconds = |bar, beat| {
            let caret = Caret::at_start(&score, 1).unwrap();
            let (alone, seconds) = beat_alone(&score, Caret { bar, beat, ..caret }).unwrap();
            alone.check_structure().unwrap();
            let notes = oxiguitar_play::Timeline::new(&alone).notes;
            assert_eq!((notes.len(), notes[0].track, notes[0].start), (1, 1, 0.0));
            seconds
        };
        assert_eq!(
            [seconds(0, 3), seconds(1, 1), seconds(1, 2)],
            [0.5, 1.0, 0.25]
        );
        assert_eq!(seconds(9, 0), 0.25);
        // A rest is silent.
        score.tracks[1].staves[0].bars[0].voices[0].beats[0]
            .notes
            .clear();
        let caret = Caret::at_start(&score, 1).unwrap();
        assert!(beat_alone(&score, caret).is_none());
    }
}
