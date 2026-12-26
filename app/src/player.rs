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
use oxiguitar_play::{Control, Schedule, TimeMap, Timeline, TrackMix};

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
    /// When the count-in of the song that plays is over, or was.
    counted: Option<Instant>,
    /// The engine's last jump, until the sound from there is heard.
    jump: Option<Jump>,
    sounding: Arc<AtomicBool>,
    /// The track whose mix a note that was tried has taken.
    soloed: Option<usize>,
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
            counted: None,
            jump: None,
            sounding: Arc::default(),
            soloed: None,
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

    /// Whether it does either: nothing changes the song meanwhile.
    pub(crate) fn goes(&self) -> bool {
        self.state != State::Stopped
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

    /// The song was changed: its bars may play at other times. Said before it
    /// goes on, never while it does.
    pub(crate) fn changed_song(&mut self, times: Arc<Times>) {
        let bars = times.map.visits.iter().map(|v| v.visit.bar).max();
        self.looped = self.looped.filter(|(_, last)| Some(*last) <= bars);
        self.times = Some(times);
        self.time = None;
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
        self.soloed = None;
    }

    /// The song's instruments have something else to play, now that nothing
    /// does.
    pub(crate) fn change(&mut self, schedule: Arc<Schedule>) {
        if let Some(control) = &mut self.control {
            // A note that was tried may still sound, and the engine takes
            // nothing new meanwhile.
            control.pause();
            control.set_schedule(schedule);
        }
    }

    /// The window wants a note to be heard: the output is to stay open.
    pub(crate) fn ask_note(&self) {
        self.sounding.store(true, Ordering::Relaxed);
    }

    /// The output is open for a note, which lasts so many seconds: plays it,
    /// unless the song goes on by now.
    pub(crate) fn play_note(&mut self, track: usize, seconds: f64) {
        if self.goes() {
            return;
        }
        if let Some(control) = &mut self.control {
            control.collect();
            control.set_loop(None);
            control.set_speed(1.0);
            control.set_metronome(false);
            // It is heard whatever the mixer says of its track.
            let alone = TrackMix {
                solo: true,
                ..TrackMix::default()
            };
            control.set_mix(track, alone);
            self.soloed = Some(track);
            control.play_until(0.0, Some(seconds), false);
        }
        self.sounding.store(false, Ordering::Relaxed);
    }

    /// Ends a note that is being tried.
    pub(crate) fn hush(&mut self) {
        if let Some(control) = self.control.as_mut().filter(|_| self.soloed.is_some()) {
            control.pause();
        }
        self.sounding.store(false, Ordering::Relaxed);
    }

    /// Goes on from where it is, without a sound.
    pub(crate) fn scroll(&mut self) {
        self.pause();
        self.at.get_or_insert(At::START);
        self.state = State::Scrolling(Clock {
            since: self.music_start(),
            from: self.start_time(),
        });
    }

    /// When the music starts, after a count-in if there is one, for what
    /// starts now.
    fn music_start(&self) -> Instant {
        let count_in = match &self.times {
            Some(times) if self.count_in => times.count_in / self.rate(),
            _ => 0.0,
        };
        (self.now)() + Duration::from_secs_f64(count_in)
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
    pub(crate) fn opened(&mut self, mix: &[TrackMix]) {
        if self.state != State::Starting {
            return;
        }
        // The engine hears of these only now: with no output open, nothing
        // takes them.
        let (from, looped, rate) = (self.start_time(), self.loop_times(), self.rate());
        let counted = self.music_start();
        let Some(control) = &mut self.control else {
            return;
        };
        let jump = Jump {
            from: control.heard(),
            to: from,
            at: Instant::now(),
        };
        // An end that nobody waited for isn't this one's.
        control.collect();
        if let Some(track) = self.soloed.take() {
            control.set_mix(track, mix.get(track).copied().unwrap_or_default());
        }
        control.set_loop(looped);
        control.set_speed(rate);
        control.set_metronome(self.metronome);
        control.play(from, self.count_in);
        self.state = State::Playing;
        self.counted = Some(counted);
        self.jump = Some(jump);
    }

    /// Stops where it is.
    pub(crate) fn pause(&mut self) {
        if let Some(time) = self.heard() {
            self.time = Some(time);
            self.at = self.place_at(time).or(self.at);
        }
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
        self.counted = None;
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
    /// left of a count-in takes that speed too, as the engine's does.
    fn anchor(&mut self, speed: u32) {
        let now = (self.now)();
        let left = self.count_in_left(now).as_secs_f64();
        let left = left * f64::from(self.speed) / f64::from(speed);
        let since = now + Duration::from_secs_f64(left);
        self.counted = Some(since);
        if let State::Scrolling(clock) = self.state {
            self.state = State::Scrolling(Clock {
                since,
                from: self.scrolled(clock, now),
            });
        }
        self.speed = speed;
    }

    /// How much of the count-in is still to come.
    fn count_in_left(&self, now: Instant) -> Duration {
        let over = match self.state {
            State::Scrolling(clock) => Some(clock.since),
            State::Playing => self.counted,
            State::Stopped | State::Starting => None,
        };
        over.map_or(Duration::ZERO, |t| t.saturating_duration_since(now))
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
            State::Scrolling(_) => time >= self.length(),
            _ => self.engine().is_some_and(|c| c.collect().ended),
        };
        self.reach(time, ended)
    }

    /// It is at the time that [`Player::next_line`] told, or near enough: the
    /// cursor goes there. Whether that is the song's end, as in
    /// [`Player::frame`].
    pub(crate) fn arrive(&mut self, time: f64) -> bool {
        let time = Some(time);
        self.reach(time, time >= self.length())
    }

    fn length(&self) -> Option<f64> {
        Some(self.times.as_ref()?.map.length())
    }

    fn reach(&mut self, time: Option<f64>, ended: bool) -> bool {
        if ended {
            self.pause();
            self.time = None;
            self.at = Some(At::START);
        } else if let Some(time) = time {
            self.at = self.place_at(time).or(self.at);
        }
        ended
    }

    /// When it comes to another line of music, while it goes on: how long from
    /// now, and the song's time then. For a screen that shows only that, and
    /// can sleep until then. `line` tells the line a bar is on, and `from` is
    /// the time it has just arrived at, which may be a little ahead of the
    /// sound. Nothing when no other line ever comes, as in a loop of one.
    pub(crate) fn next_line(
        &mut self,
        from: Option<f64>,
        line: impl Fn(usize) -> Option<usize>,
    ) -> Option<(Duration, f64)> {
        let heard = self.heard()?;
        let from = from.unwrap_or(heard);
        let looped = self.loop_times().filter(|(a, b)| (*a..*b).contains(&from));
        let visits = &self.times.as_ref()?.map.visits;
        let end = looped.map_or(self.length()?, |(_, b)| b);
        let here = visits.partition_point(|v| v.end <= from);
        let line_at = |i: usize| visits.get(i).and_then(|v| line(v.visit.bar));
        let next = (here..visits.len())
            .take_while(|&i| visits[i].start < end - 1e-9)
            .find(|&i| line_at(i) != line_at(here));
        // When it comes, and the song's time from then on.
        let (at, to) = match (next, looped) {
            (Some(i), _) => (visits[i].start, visits[i].start),
            (None, Some((a, b))) => {
                let first = visits.partition_point(|v| v.end <= a);
                if line_at(first) == line_at(here) {
                    return None;
                }
                (b, a)
            }
            (None, None) => (end, end),
        };
        // Just before a loop goes round, the sound is a whole one behind.
        let late = match (heard - from, looped) {
            (late, Some((a, b))) if late > (b - a) / 2.0 => late - (b - a),
            (late, _) => late,
        };
        let left = ((at - from - late) / self.rate()).max(0.0);
        let left = Duration::from_secs_f64(left) + self.count_in_left((self.now)());
        Some((left, to))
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
        let heard = self.engine()?.heard();
        if let Some(jump) = &self.jump {
            // An output that has just opened has no clock yet.
            if heard.is_none_or(|time| jump.is_ahead_of(time)) {
                return Some(jump.to);
            }
            self.jump = None;
        }
        heard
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
    fn says_when_the_next_line_of_music_comes() {
        let (mut p, pass) = scrolling();
        // Two bars a line.
        let line = |bar: usize| Some(bar / 2);
        let next = |p: &mut Player, from| {
            let (left, to) = p.next_line(from, line)?;
            Some((left.as_millis(), to))
        };
        assert_eq!(next(&mut p, None), None, "it doesn't go on");
        p.scroll();
        assert_eq!(next(&mut p, None), Some((4000, 4.0)));
        // Woken a little late: the next one is no later for it.
        pass(4.1);
        assert!(!p.arrive(4.0));
        assert_eq!(p.at().unwrap().bar, 2);
        // Back up for the repeat.
        assert_eq!(next(&mut p, Some(4.0)), Some((1900, 6.0)));
        pass(1.8);
        // A little early, as the sound is still on its way.
        assert!(!p.arrive(6.0));
        assert_eq!(p.at().unwrap().bar, 1);
        assert_eq!(next(&mut p, Some(6.0)), Some((2100, 8.0)));
        p.set_speed(200);
        assert_eq!(next(&mut p, Some(6.0)), Some((1050, 8.0)));
        p.set_speed(100);
        pass(2.1);
        assert!(!p.arrive(8.0));
        // Then only the end: two seconds and four.
        assert_eq!(next(&mut p, Some(8.0)), Some((6000, 14.0)));
        assert!(p.arrive(14.0));
        assert_eq!((p.at(), p.scrolls()), (Some(At::START), false));

        // A loop of one line needs nobody to wake up.
        p.set_loop(Some((0, 1)));
        p.set_count_in(true);
        p.scroll();
        assert_eq!(next(&mut p, None), None);
        // One of two goes round: after the count-in, a bar and a bar.
        p.pause();
        p.set_loop(Some((1, 2)));
        p.scroll();
        assert_eq!(next(&mut p, None), Some((4000, 4.0)));
        pass(3.9);
        assert!(!p.arrive(4.0));
        assert_eq!(next(&mut p, Some(4.0)), Some((2100, 2.0)));
        pass(2.0);
        assert!(!p.arrive(2.0));
        assert_eq!(p.at().unwrap().bar, 1);
        assert_eq!(next(&mut p, Some(2.0)), Some((2100, 4.0)));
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
