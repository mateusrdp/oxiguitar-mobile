// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The player's controls, without the window: where playing starts, what is
//! heard now, and what each button does to the engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oxiguitar_model::Ratio;
use oxiguitar_play::{Control, Timeline};

/// A place in the score: a bar and a position in it, in whole notes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct At {
    pub(crate) bar: usize,
    pub(crate) offset: f64,
}

impl At {
    /// The song's first beat.
    const START: At = At {
        bar: 0,
        offset: 0.0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Stopped,
    /// Play was pressed: the sound's thread gets ready.
    Starting,
    Playing,
}

/// The engine's window half, and what it plays.
struct Song {
    control: Control,
    timeline: Arc<Timeline>,
}

/// The transport.
pub(crate) struct Player {
    state: State,
    song: Option<Song>,
    /// Where the cursor is, once something was played or tapped.
    at: Option<At>,
    /// The time paused at, which `at` alone doesn't tell in a repeat.
    time: Option<f64>,
    /// The engine's last jump, until the sound from there is heard.
    jump: Option<Jump>,
    sounding: Arc<AtomicBool>,
}

/// The engine was sent elsewhere. Until the sound from there reaches the
/// speaker, the clock goes on telling what sounded before.
struct Jump {
    /// The clock's time then, if it had one.
    from: Option<f64>,
    to: f64,
    at: Instant,
}

impl Jump {
    /// The most the new sound takes to be heard, whatever the output says.
    const LATEST: Duration = Duration::from_secs(1);
    /// How far ahead of the speaker the engine may have been when it jumped,
    /// in seconds: wireless headphones are the slowest.
    const AHEAD: f64 = 0.5;

    /// Whether the clock's `time` is still of the sound before it.
    fn is_ahead_of(&self, time: f64) -> bool {
        let passed = self.at.elapsed();
        // At most, at double speed.
        let gone = 2.0 * passed.as_secs_f64();
        let after = |start: f64, more: f64| (start - 1e-3..=start + gone + more).contains(&time);
        passed < Jump::LATEST
            && !after(self.to, 0.0)
            && self.from.is_some_and(|from| after(from, Jump::AHEAD))
    }
}

impl Player {
    pub(crate) fn new() -> Player {
        Player {
            state: State::Stopped,
            song: None,
            at: None,
            time: None,
            jump: None,
            sounding: Arc::default(),
        }
    }

    /// Whether the window wants sound, for the sound's thread.
    pub(crate) fn sounding(&self) -> Arc<AtomicBool> {
        self.sounding.clone()
    }

    /// Whether it plays, or is about to.
    pub(crate) fn plays(&self) -> bool {
        self.state != State::Stopped
    }

    pub(crate) fn at(&self) -> Option<At> {
        self.at
    }

    /// Another song is open: nothing is ready for it.
    pub(crate) fn new_song(&mut self) {
        self.pause();
        self.song = None;
        self.at = None;
        self.time = None;
    }

    /// Play was pressed: the sound's thread is to get ready.
    pub(crate) fn start(&mut self) {
        self.at.get_or_insert(At::START);
        self.state = State::Starting;
        self.sounding.store(true, Ordering::Relaxed);
    }

    /// The song's instruments are ready.
    pub(crate) fn ready(&mut self, control: Control, timeline: Arc<Timeline>) {
        self.song = Some(Song { control, timeline });
    }

    /// The output is open: plays, unless it was paused meanwhile.
    pub(crate) fn opened(&mut self) {
        if self.state != State::Starting {
            return;
        }
        let from = self.time.or_else(|| self.time_of(self.at?)).unwrap_or(0.0);
        let Some(song) = &mut self.song else {
            return;
        };
        let jump = Jump {
            from: song.control.heard(),
            to: from,
            at: Instant::now(),
        };
        song.control.play(from, false);
        self.state = State::Playing;
        self.jump = Some(jump);
    }

    /// Stops the sound where it is.
    pub(crate) fn pause(&mut self) {
        if self.state == State::Playing {
            self.time = self.heard().or(self.time);
            if let Some(song) = &mut self.song {
                song.control.pause();
            }
        }
        self.state = State::Stopped;
        self.jump = None;
        self.sounding.store(false, Ordering::Relaxed);
    }

    /// Moves to a place, playing or not.
    pub(crate) fn go_to(&mut self, at: At) {
        self.at = Some(at);
        self.time = None;
        if self.state == State::Playing
            && let Some(time) = self.time_of(at)
            && let Some(song) = &mut self.song
        {
            self.jump = Some(Jump {
                from: song.control.heard(),
                to: time,
                at: Instant::now(),
            });
            song.control.seek(time);
        }
    }

    /// A frame is drawn while it plays: moves the cursor to what is heard.
    /// Whether the song ended, which stops it with the cursor at its start.
    pub(crate) fn frame(&mut self) -> bool {
        if self.state != State::Playing {
            return false;
        }
        let ended = (self.song.as_mut()).is_some_and(|s| s.control.collect().ended);
        if ended {
            self.pause();
            self.time = None;
            self.at = Some(At::START);
        } else if let Some(time) = self.heard() {
            self.at = self.place_at(time).or(self.at);
        }
        ended
    }

    /// How long a bar is, in whole notes, when it is known.
    pub(crate) fn bar_length(&self, bar: usize) -> Option<f64> {
        Some(self.song.as_ref()?.timeline.map.bar_length(bar).to_f64())
    }

    /// The time heard now, or the one jumped to until it is heard.
    fn heard(&mut self) -> Option<f64> {
        let heard = self.song.as_ref()?.control.heard()?;
        if let Some(jump) = &self.jump {
            if jump.is_ahead_of(heard) {
                return Some(jump.to);
            }
            self.jump = None;
        }
        Some(heard)
    }

    /// When a place is first played, in seconds at 100 %.
    fn time_of(&self, at: At) -> Option<f64> {
        let timeline = &self.song.as_ref()?.timeline;
        let visit = (timeline.visits().iter()).position(|v| v.visit.bar == at.bar)?;
        let offset = Ratio::new((at.offset * FINEST).round() as i64, FINEST as i64)?;
        Some(timeline.map.time(visit, offset))
    }

    fn place_at(&self, time: f64) -> Option<At> {
        let timeline = &self.song.as_ref()?.timeline;
        let (visit, offset) = timeline.find(time)?;
        Some(At {
            bar: timeline.visits()[visit].visit.bar,
            offset,
        })
    }
}

/// Parts of a whole note that places are rounded to: every beat a file holds
/// starts on one (a 256th in a triplet and a quintuplet).
const FINEST: f64 = 3840.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_waits_for_the_sound_after_a_jump() {
        let jump = |from| Jump {
            from,
            to: 20.0,
            at: Instant::now(),
        };
        // Still the sound from before, 0.2 s of it on its way to the speaker.
        assert!(jump(Some(5.0)).is_ahead_of(5.2));
        // The sound from the new place, and from anywhere after it.
        assert!(!jump(Some(5.0)).is_ahead_of(20.0));
        assert!(!jump(Some(5.0)).is_ahead_of(30.0));
        // Nothing sounded before.
        assert!(!jump(None).is_ahead_of(5.0));
        // An output that never tells the new sound doesn't stop the cursor.
        let late = Jump {
            at: Instant::now() - Jump::LATEST,
            ..jump(Some(5.0))
        };
        assert!(!late.is_ahead_of(5.2));
    }
}
