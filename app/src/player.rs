// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The player's controls, without the window: where playing starts, what is
//! heard now, and what each button does to the engine. Scrolling by itself is
//! the same without an engine: the song's time then comes from the system's
//! clock.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oxiguitar_model::{Ratio, Score};
use oxiguitar_play::{Control, TimeMap, Timeline};

/// Tells the time.
pub(crate) type Now = Rc<dyn Fn() -> Instant>;

/// When a song's bars play. It comes from the score alone, so it is there
/// without any sound.
#[derive(Clone, Debug)]
pub(crate) struct Times {
    map: TimeMap,
    /// How long the count-in is, in seconds at 100 %.
    count_in: f64,
}

impl Times {
    pub(crate) fn new(score: &Score) -> Times {
        // Its notes are let go of here: they are most of it, and the sound
        // makes its own.
        let timeline = Timeline::new(score);
        Times {
            map: timeline.map,
            count_in: timeline.count_in_length,
        }
    }
}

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
    /// It goes on without a sound.
    Scrolling(Clock),
}

/// The song's time without its sound: `from` seconds into it at `since`,
/// which is yet to come during a count-in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    since: Instant,
    from: f64,
}

/// The transport.
pub(crate) struct Player {
    now: Now,
    state: State,
    /// When the open song plays.
    times: Option<Arc<Times>>,
    /// The engine's window half, once its instruments are ready.
    control: Option<Control>,
    /// Where the cursor is, once something was played or tapped.
    at: Option<At>,
    /// The time paused at, which `at` alone doesn't tell in a repeat.
    time: Option<f64>,
    /// The engine's last jump, until the sound from there is heard.
    jump: Option<Jump>,
    sounding: Arc<AtomicBool>,
    /// The bars played over and over, the last one too.
    looped: Option<(usize, usize)>,
    count_in: bool,
    metronome: bool,
    /// In percent.
    speed: u32,
}

/// The speeds there are, in percent.
const SPEEDS: std::ops::RangeInclusive<u32> = 25..=200;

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
    pub(crate) fn new(now: Now) -> Player {
        Player {
            now,
            state: State::Stopped,
            times: None,
            control: None,
            at: None,
            time: None,
            jump: None,
            sounding: Arc::default(),
            looped: None,
            count_in: false,
            metronome: false,
            speed: 100,
        }
    }

    /// Whether the window wants sound, for the sound's thread.
    pub(crate) fn sounding(&self) -> Arc<AtomicBool> {
        self.sounding.clone()
    }

    /// Whether it plays, or is about to.
    pub(crate) fn plays(&self) -> bool {
        matches!(self.state, State::Starting | State::Playing)
    }

    /// Whether it goes on without a sound.
    pub(crate) fn scrolls(&self) -> bool {
        matches!(self.state, State::Scrolling(_))
    }

    pub(crate) fn at(&self) -> Option<At> {
        self.at
    }

    /// Another song is open: no instruments are ready for it.
    pub(crate) fn new_song(&mut self, times: Arc<Times>) {
        self.pause();
        self.times = Some(times);
        self.control = None;
        self.at = None;
        self.time = None;
        self.looped = None;
        self.speed = 100;
    }

    /// Play was pressed: the sound's thread is to get ready.
    pub(crate) fn start(&mut self) {
        self.pause();
        self.at.get_or_insert(At::START);
        self.state = State::Starting;
        self.sounding.store(true, Ordering::Relaxed);
    }

    /// The song's instruments are ready.
    pub(crate) fn ready(&mut self, control: Control) {
        self.control = Some(control);
    }

    /// Goes on from where it is, without a sound.
    pub(crate) fn scroll(&mut self) {
        self.pause();
        self.at.get_or_insert(At::START);
        let count_in = match &self.times {
            Some(times) if self.count_in => times.count_in / self.rate(),
            _ => 0.0,
        };
        self.state = State::Scrolling(Clock {
            since: (self.now)() + Duration::from_secs_f64(count_in),
            from: self.start_time(),
        });
    }

    /// The time it goes on from.
    fn start_time(&self) -> f64 {
        let time = self.time.or_else(|| self.time_of(self.at?));
        into_loop(time.unwrap_or(0.0), self.loop_times())
    }

    /// How fast it goes, where 1 is the song's own speed.
    fn rate(&self) -> f64 {
        f64::from(self.speed) / 100.0
    }

    /// The output is open: plays, unless it was paused meanwhile.
    pub(crate) fn opened(&mut self) {
        if self.state != State::Starting {
            return;
        }
        // The engine hears of these only now: with no output open, nothing
        // takes them.
        let (from, looped, rate) = (self.start_time(), self.loop_times(), self.rate());
        let Some(control) = &mut self.control else {
            return;
        };
        let jump = Jump {
            from: control.heard(),
            to: from,
            at: Instant::now(),
        };
        control.set_loop(looped);
        control.set_speed(rate);
        control.set_metronome(self.metronome);
        control.play(from, self.count_in);
        self.state = State::Playing;
        self.jump = Some(jump);
    }

    /// Stops where it is.
    pub(crate) fn pause(&mut self) {
        self.time = self.heard().or(self.time);
        if let Some(control) = self.engine() {
            control.pause();
        }
        self.state = State::Stopped;
        self.jump = None;
        self.sounding.store(false, Ordering::Relaxed);
    }

    /// Moves to a place, playing or not.
    pub(crate) fn go_to(&mut self, at: At) {
        self.at = Some(at);
        self.time = None;
        if let Some(time) = self.time_of(at) {
            self.seek(time);
        }
    }

    /// Goes on from another time, if it goes on at all.
    fn seek(&mut self, to: f64) {
        if self.scrolls() {
            self.state = State::Scrolling(Clock {
                since: (self.now)(),
                from: to,
            });
        }
        let Some(control) = self.engine() else {
            return;
        };
        let from = control.heard();
        control.seek(to);
        self.jump = Some(Jump {
            from,
            to,
            at: Instant::now(),
        });
    }

    /// The engine, while it plays.
    fn engine(&mut self) -> Option<&mut Control> {
        let playing = self.state == State::Playing;
        self.control.as_mut().filter(|_| playing)
    }

    pub(crate) fn looped(&self) -> Option<(usize, usize)> {
        self.looped
    }

    /// Plays these bars over and over, or straight on. It goes into them when
    /// it is elsewhere.
    pub(crate) fn set_loop(&mut self, bars: Option<(usize, usize)>) {
        let heard = self.heard();
        self.anchor(self.speed);
        self.looped = bars;
        let times = self.loop_times();
        if let Some(c) = self.engine() {
            c.set_loop(times);
        }
        let to = heard.map(|t| into_loop(t, times));
        if let Some(to) = to.filter(|_| to != heard) {
            self.seek(to);
        }
    }

    /// Has the scrolling's clock go on from now, at another speed. What is
    /// left of a count-in takes that speed too.
    fn anchor(&mut self, speed: u32) {
        let State::Scrolling(clock) = self.state else {
            return;
        };
        let now = (self.now)();
        let left = clock.since.saturating_duration_since(now).as_secs_f64();
        let left = left * f64::from(self.speed) / f64::from(speed);
        self.state = State::Scrolling(Clock {
            since: now + Duration::from_secs_f64(left),
            from: self.scrolled(clock, now),
        });
        self.speed = speed;
    }

    /// The song's time by the scrolling's clock.
    fn scrolled(&self, clock: Clock, now: Instant) -> f64 {
        let passed = now.saturating_duration_since(clock.since).as_secs_f64();
        let time = clock.from + passed * self.rate();
        match self.loop_times() {
            Some((a, b)) if time >= b && b > a => a + (time - a) % (b - a),
            _ => time,
        }
    }

    pub(crate) fn count_in(&self) -> bool {
        self.count_in
    }

    /// A bar of clicks before the music, from the next Play.
    pub(crate) fn set_count_in(&mut self, on: bool) {
        self.count_in = on;
    }

    pub(crate) fn metronome(&self) -> bool {
        self.metronome
    }

    pub(crate) fn set_metronome(&mut self, on: bool) {
        self.metronome = on;
        if let Some(c) = self.engine() {
            c.set_metronome(on);
        }
    }

    pub(crate) fn speed(&self) -> u32 {
        self.speed
    }

    pub(crate) fn set_speed(&mut self, percent: u32) {
        let percent = percent.clamp(*SPEEDS.start(), *SPEEDS.end());
        self.anchor(percent);
        self.speed = percent;
        let rate = self.rate();
        if let Some(c) = self.engine() {
            c.set_speed(rate);
        }
    }

    /// From when to when the loop plays, the first time its bars come.
    fn loop_times(&self) -> Option<(f64, f64)> {
        let visits = &self.times.as_ref()?.map.visits;
        let (first, last) = self.looped?;
        let a = visits.iter().position(|v| v.visit.bar == first)?;
        let b = visits[a..].iter().find(|v| v.visit.bar == last)?;
        Some((visits[a].start, b.end))
    }

    /// A frame is drawn while it goes on: moves the cursor to where it is.
    /// Whether the song ended, which stops it with the cursor at its start.
    pub(crate) fn frame(&mut self) -> bool {
        let time = self.heard();
        let ended = match self.state {
            State::Scrolling(_) => time >= self.times.as_ref().map(|t| t.map.length()),
            _ => self.engine().is_some_and(|c| c.collect().ended),
        };
        if ended {
            self.pause();
            self.time = None;
            self.at = Some(At::START);
        } else if let Some(time) = time {
            self.at = self.place_at(time).or(self.at);
        }
        ended
    }

    /// How long a bar is, in whole notes, when it is known.
    pub(crate) fn bar_length(&self, bar: usize) -> Option<f64> {
        Some(self.times.as_ref()?.map.bar_length(bar).to_f64())
    }

    /// The time it is at now, while it goes on: the one heard or, just after
    /// a jump, the one jumped to until it is heard.
    fn heard(&mut self) -> Option<f64> {
        if let State::Scrolling(clock) = self.state {
            return Some(self.scrolled(clock, (self.now)()));
        }
        let heard = self.engine()?.heard()?;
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
        let map = &self.times.as_ref()?.map;
        let visit = (map.visits.iter()).position(|v| v.visit.bar == at.bar)?;
        let offset = Ratio::new((at.offset * FINEST).round() as i64, FINEST as i64)?;
        Some(map.time(visit, offset))
    }

    fn place_at(&self, time: f64) -> Option<At> {
        let map = &self.times.as_ref()?.map;
        let (visit, offset) = map.find(time)?;
        Some(At {
            bar: map.visits[visit].visit.bar,
            offset,
        })
    }
}

/// The time, or the loop's start when it is outside the loop.
fn into_loop(time: f64, looped: Option<(f64, f64)>) -> f64 {
    match looped {
        Some((a, b)) if !(a..b).contains(&time) => a,
        _ => time,
    }
}

/// Parts of a whole note that places are rounded to: every beat a file holds
/// starts on one (a 256th in a triplet and a quintuplet).
const FINEST: f64 = 3840.0;

#[cfg(test)]
mod tests {
    use super::*;
    use oxiguitar_model::{MasterBar, TempoChange};
    use std::cell::Cell;

    /// A player without an engine, and what makes its clock go on.
    fn scrolling() -> (Player, impl Fn(f64)) {
        let time = Rc::new(Cell::new(Instant::now()));
        let mut player = Player::new(Rc::new({
            let time = time.clone();
            move || time.get()
        }));
        player.new_song(Arc::new(Times::new(&song())));
        let pass = move |s| time.set(time.get() + Duration::from_secs_f64(s));
        (player, pass)
    }

    /// Four bars of 4/4 at 120, of which the second and third are repeated and
    /// the last is at 60: two seconds each, and four.
    fn song() -> Score {
        let mut bars = vec![MasterBar::default(); 4];
        bars[1].repeat_start = true;
        bars[2].repeat_end = Some(2);
        bars[3].tempo_changes = vec![TempoChange {
            position: Ratio::ZERO,
            bpm: 60.0,
            label: String::new(),
            linear: false,
        }];
        Score {
            initial_tempo: 120.0,
            master_bars: bars,
            ..Score::new()
        }
    }

    /// Where the player is, a frame later.
    fn seen(player: &mut Player) -> (usize, f64) {
        assert!(!player.frame(), "it goes on");
        let at = player.at().unwrap();
        (at.bar, (at.offset * 1000.0).round() / 1000.0)
    }

    #[test]
    fn scrolls_through_repeats_and_tempos_and_ends() {
        let (mut p, pass) = scrolling();
        p.scroll();
        assert_eq!(seen(&mut p), (0, 0.0));
        for (seconds, at) in [
            (3.0, (1, 0.5)),
            (2.0, (2, 0.5)),
            (2.0, (1, 0.5)),
            (2.0, (2, 0.5)),
            // A second into the last bar, at half the tempo.
            (2.0, (3, 0.25)),
        ] {
            pass(seconds);
            assert_eq!(seen(&mut p), at);
        }
        pass(3.5);
        assert!(p.frame(), "it ended");
        assert!(!p.scrolls());
        assert_eq!(p.at(), Some(At::START));
    }

    #[test]
    fn scrolling_pauses_in_the_pass_of_a_repeat_it_was_in() {
        let (mut p, pass) = scrolling();
        p.scroll();
        pass(7.0);
        p.pause();
        pass(60.0);
        p.scroll();
        assert_eq!(seen(&mut p), (1, 0.5));
        // The second time through: after these two bars comes the last.
        pass(4.0);
        assert_eq!(seen(&mut p).0, 3);
    }

    #[test]
    fn scrolling_counts_in_and_takes_the_speed_and_the_loop() {
        let (mut p, pass) = scrolling();
        p.set_count_in(true);
        p.scroll();
        pass(1.0);
        // The bar of the count-in is half over: the rest takes twice as long.
        p.set_speed(50);
        pass(1.9);
        assert_eq!(seen(&mut p), (0, 0.0));
        pass(1.1);
        assert_eq!(seen(&mut p), (0, 0.25));
        p.set_speed(100);
        pass(0.5);
        assert_eq!(seen(&mut p), (0, 0.5));
        // Elsewhere: into the loop, and round it.
        p.set_loop(Some((2, 2)));
        assert_eq!(seen(&mut p), (2, 0.0));
        pass(21.0);
        assert_eq!(seen(&mut p), (2, 0.5));
        // Straight on from there, not from where 21 seconds lead.
        p.set_loop(None);
        assert_eq!(seen(&mut p), (2, 0.5));
        p.go_to(At {
            bar: 0,
            offset: 0.5,
        });
        pass(0.5);
        assert_eq!(seen(&mut p), (0, 0.75));
    }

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
