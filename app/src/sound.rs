// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The sound's thread: what takes time or waits on a plugin or the system,
//! kept off the window's. It gets the instruments ready for a song and opens
//! and closes the output. It is made at the first Play, so that looking at a
//! song never costs a sound set's memory, and sleeps until asked.
//!
//! The engine lives here between streams and in the output's callback while
//! one is open, with its instruments, so opening the output again never gets
//! them ready again. (As the desktop's sound.rs, which it follows.)

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use oxiguitar_model::{Mix, Score};
use oxiguitar_play::engine::MASTER_USUAL;
use oxiguitar_play::{Control, Engine, Schedule, Sources, Timeline, TrackMix, engine};

/// The rate the app plays at, in frames a second.
pub const RATE: u32 = oxiguitar_play::engine::RATE;

/// The engine's largest piece, in frames.
pub(crate) const CAPACITY: usize = 512;

/// How long the output stays open after the sound stops, in frames: 2.5 s, for
/// the last notes to ring out.
const TAIL: usize = RATE as usize * 5 / 2;

/// Fills the output's next frames: left and right in turn, at [`RATE`], given
/// how many nanoseconds from now the first one is heard. For the system's
/// audio thread.
pub type Fill = Box<dyn FnMut(&mut [f32], u64) + Send>;

/// Says that an open output stopped, as when headphones are unplugged.
pub type Lost = Box<dyn Fn() + Send>;

/// Opens the system's output, which plays until what it returns is dropped.
/// The error is a sentence for the user.
pub type Output = Arc<dyn Fn(Fill, Lost) -> Result<Box<dyn Any>, String> + Send + Sync>;

/// A song ready to play.
pub struct Prepared {
    /// Its instruments, or none when those there are play it too.
    pub sources: Option<Sources>,
    /// When everything in it plays.
    pub timeline: Timeline,
    /// The same, as the engine reads it.
    pub schedule: Schedule,
    /// Why some of its tracks are silent, if any, in sentences.
    pub silent: Vec<String>,
}

/// Gets a song ready, with instruments made anew if asked to. The error is a
/// sentence for the user.
pub(crate) type Prepare = Box<dyn FnMut(&Score, bool) -> Result<Prepared, String> + Send>;

/// What instruments are ready for: the opened file, by number, which choice of
/// sounds, and how many times the song was changed.
pub(crate) type Of = (u64, u64, u64);

/// What the output opens for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum For {
    /// The song.
    Song,
    /// One note of it, that was just written: which, by number.
    Note(u64),
}

enum ToSound {
    /// Get the song ready, or a note of it, if it isn't, and open the output.
    Play {
        score: Arc<Score>,
        song: Of,
        what: For,
    },
    /// Close the output, whatever sounds.
    Close,
    /// The last notes have rung out.
    Quiet,
    /// The output stopped by itself.
    Lost,
    Quit,
}

/// What the thread tells the window.
pub(crate) enum FromSound {
    /// The song's instruments are ready: the window's half of the engine.
    Ready {
        song: Of,
        control: Control,
        silent: Vec<String>,
    },
    /// They play this too now: what there is to play.
    Changed(Arc<Schedule>),
    /// The output is open.
    Open(For),
    /// It can't play, or no longer: a sentence.
    Failed(For, String),
    /// The output is closed.
    Closed,
}

/// The thread, which ends with this.
pub(crate) struct Sound(Sender<ToSound>);

impl Sound {
    /// Starts it. `sounding` says whether the window wants sound: without it
    /// the output closes once the last notes have rung out. `tell` is called
    /// on the thread.
    pub(crate) fn start(
        prepare: Prepare,
        output: Output,
        sounding: Arc<AtomicBool>,
        tell: impl Fn(FromSound) + Send + 'static,
    ) -> Sound {
        let (to, from) = channel();
        let back = to.clone();
        std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                // Made here: a stream may be only for the thread that opens
                // it.
                let thread = Thread {
                    prepare,
                    output,
                    sounding,
                    tell: Box::new(tell),
                    to: back,
                    song: None,
                    what: For::Song,
                    engine: None,
                    home: Arc::default(),
                    stream: None,
                    rendered: Arc::default(),
                    rest: Arc::default(),
                };
                thread.run(&from);
            })
            .expect("the system makes threads");
        Sound(to)
    }

    /// Gets a song ready to play, or a note of it, and opens the output.
    /// `score` holds only what is to be played.
    pub(crate) fn play(&self, score: Arc<Score>, song: Of, what: For) {
        self.send(ToSound::Play { score, song, what });
    }

    pub(crate) fn close(&self) {
        self.send(ToSound::Close);
    }

    fn send(&self, m: ToSound) {
        // It fails only once the thread has ended, with the app.
        let _ = self.0.send(m);
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.send(ToSound::Quit);
    }
}

/// A track's mixer settings, as the engine takes them.
pub(crate) fn mix_of(mix: &Mix) -> TrackMix {
    TrackMix {
        volume: mix.volume,
        pan: mix.pan,
        mute: mix.mute,
        solo: mix.solo,
    }
}

/// The engine while a stream has it: it goes back to `home` when the stream
/// is dropped, which this thread does, never the audio thread.
struct Keeper {
    engine: Option<Engine>,
    home: Arc<Mutex<Option<Engine>>>,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        *self.home.lock().unwrap_or_else(PoisonError::into_inner) = self.engine.take();
    }
}

struct Thread {
    prepare: Prepare,
    output: Output,
    sounding: Arc<AtomicBool>,
    tell: Box<dyn Fn(FromSound)>,
    /// For the output's callbacks to say something here.
    to: Sender<ToSound>,
    /// What the engine is ready for: a song, and what of it.
    song: Option<Of>,
    what: For,
    /// The engine, while no stream has it.
    engine: Option<Engine>,
    home: Arc<Mutex<Option<Engine>>>,
    stream: Option<Box<dyn Any>>,
    /// Whether the open stream has played anything.
    rendered: Arc<AtomicBool>,
    /// How many frames ago the sound stopped, up to [`TAIL`]. It counts from
    /// the start again for each note that is tried, however short.
    rest: Arc<AtomicUsize>,
}

impl Thread {
    fn run(mut self, from: &Receiver<ToSound>) {
        while let Ok(m) = from.recv() {
            match m {
                ToSound::Play { score, song, what } => {
                    self.rest.store(0, Ordering::Relaxed);
                    let ready = self.ready(&score, song, what);
                    match ready.and_then(|()| self.open()) {
                        Ok(()) => (self.tell)(FromSound::Open(what)),
                        Err(why) => (self.tell)(FromSound::Failed(what, why)),
                    }
                }
                ToSound::Close => self.close(),
                ToSound::Quiet => {
                    // Something may have been played since.
                    if !self.sounding.load(Ordering::Relaxed)
                        && self.rest.load(Ordering::Relaxed) >= TAIL
                    {
                        self.close();
                    }
                }
                ToSound::Lost => {
                    let played = self.rendered.load(Ordering::Relaxed);
                    self.close();
                    if self.sounding.load(Ordering::Relaxed) {
                        // The sound goes on through whatever the system now
                        // plays to. An output that stops before it plays
                        // would stop again.
                        let opened = if played {
                            self.open()
                        } else {
                            Err("The audio output stopped.".to_owned())
                        };
                        if let Err(why) = opened {
                            (self.tell)(FromSound::Failed(For::Song, why));
                        }
                    }
                }
                ToSound::Quit => break,
            }
        }
        self.close();
    }

    fn ready(&mut self, score: &Score, song: Of, what: For) -> Result<(), String> {
        if self.song == Some(song) && self.what == what {
            return Ok(());
        }
        let anew = self.song.is_none_or(|s| (s.0, s.1) != (song.0, song.1));
        if anew {
            self.close();
            // The old instruments go before the new ones come: a phone may
            // not have the memory for both.
            self.engine = None;
        }
        self.song = None;
        let ready = (self.prepare)(score, anew)?;
        self.what = what;
        let Some(mut sources) = ready.sources else {
            self.song = Some(song);
            (self.tell)(FromSound::Changed(Arc::new(ready.schedule)));
            return Ok(());
        };
        self.close();
        let (eng, mut control) = engine(RATE, CAPACITY);
        sources.fit(&ready.schedule);
        control.set_schedule(Arc::new(ready.schedule));
        control.set_sources(sources);
        control.set_master(MASTER_USUAL);
        for (t, track) in score.tracks.iter().enumerate() {
            control.set_mix(t, mix_of(&track.mix));
        }
        self.engine = Some(eng);
        self.song = Some(song);
        (self.tell)(FromSound::Ready {
            song,
            control,
            silent: ready.silent,
        });
        Ok(())
    }

    fn open(&mut self) -> Result<(), String> {
        if self.stream.is_some() {
            return Ok(());
        }
        let engine = self.engine.take().ok_or("The player isn't ready.")?;
        let mut keeper = Keeper {
            engine: Some(engine),
            home: self.home.clone(),
        };
        let (sounding, quiet) = (self.sounding.clone(), self.to.clone());
        self.rendered = Arc::default();
        let rendered = self.rendered.clone();
        self.rest.store(0, Ordering::Relaxed);
        let rest = self.rest.clone();
        let fill = move |out: &mut [f32], delay: u64| {
            if let Some(engine) = &mut keeper.engine {
                engine.render(
                    out,
                    2,
                    delay.saturating_mul(u64::from(RATE)) / 1_000_000_000,
                );
            }
            rendered.store(true, Ordering::Relaxed);
            if sounding.load(Ordering::Relaxed) {
                rest.store(0, Ordering::Relaxed);
            } else if rest.load(Ordering::Relaxed) < TAIL {
                let frames = out.len() / 2;
                if rest.fetch_add(frames, Ordering::Relaxed) + frames >= TAIL {
                    // Once, and into silence: the only time this thread is
                    // allowed to allocate.
                    let _ = quiet.send(ToSound::Quiet);
                }
            }
        };
        let lost = self.to.clone();
        let lost = move || {
            let _ = lost.send(ToSound::Lost);
        };
        let opened = (self.output)(Box::new(fill), Box::new(lost));
        match opened {
            Ok(stream) => {
                self.stream = Some(stream);
                Ok(())
            }
            Err(why) => {
                self.take_home();
                Err(why)
            }
        }
    }

    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            drop(stream);
            self.take_home();
            (self.tell)(FromSound::Closed);
        }
    }

    /// The engine, back from a stream that was dropped.
    fn take_home(&mut self) {
        let home = self
            .home
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.engine = home.or(self.engine.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Speaker, prepare, song};
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    fn started(speaker: &Speaker) -> (Sound, Arc<AtomicBool>, Receiver<FromSound>) {
        let (to, told) = channel();
        let sounding = Arc::new(AtomicBool::new(true));
        let sound = Sound::start(prepare(), speaker.output(), sounding.clone(), move |m| {
            let _ = to.send(m);
        });
        (sound, sounding, told)
    }

    /// What it says next, but for that the output was closed.
    fn next(told: &Receiver<FromSound>) -> FromSound {
        let open = |m: &FromSound| !matches!(m, FromSound::Closed);
        std::iter::repeat_with(|| told.recv_timeout(Duration::from_secs(60)).unwrap())
            .find(open)
            .unwrap()
    }

    #[test]
    fn a_song_is_made_ready_once_and_the_output_opens_for_it() {
        let speaker = Speaker::default();
        let (sound, _, told) = started(&speaker);
        let score = song("song.gp").score;
        sound.play(score.clone(), (1, 0, 0), For::Song);
        let FromSound::Ready {
            song: (1, 0, 0),
            mut control,
            ..
        } = next(&told)
        else {
            panic!("not ready");
        };
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        assert_eq!(speaker.play(0.1), 0.0, "nothing before Play");
        control.play(0.0, false);
        assert!(speaker.play(0.1) > 0.0, "it sounds");
        // Closed and opened again: the same engine goes on.
        sound.close();
        speaker.until_open(false);
        sound.play(score.clone(), (1, 0, 0), For::Song);
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        assert!(speaker.play(0.6) > 0.0, "and still does");
        // Another song needs its own instruments.
        sound.play(score.clone(), (2, 0, 0), For::Song);
        assert!(matches!(
            next(&told),
            FromSound::Ready {
                song: (2, 0, 0),
                ..
            }
        ));
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        // And so does another choice of sounds.
        sound.play(score, (2, 1, 0), For::Song);
        assert!(matches!(
            next(&told),
            FromSound::Ready {
                song: (2, 1, 0),
                ..
            }
        ));
    }

    #[test]
    fn a_changed_song_keeps_its_instruments_and_the_output() {
        let speaker = Speaker::default();
        let (sound, _, told) = started(&speaker);
        let score = song("song.gp").score;
        sound.play(score.clone(), (1, 0, 0), For::Song);
        let FromSound::Ready { mut control, .. } = next(&told) else {
            panic!("not ready");
        };
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        // Without its notes.
        let mut silent = (*score).clone();
        for track in &mut silent.tracks {
            (track.staves[0].bars.iter_mut()).for_each(|b| b.voices[0].beats.clear());
        }
        for (score, song, what, sounds) in [
            (Arc::new(silent), (1, 0, 1), For::Song, false),
            (score.clone(), (1, 0, 2), For::Song, true),
            (score, (1, 0, 2), For::Note(1), true),
        ] {
            sound.play(score, song, what);
            let FromSound::Changed(schedule) = next(&told) else {
                panic!("new instruments");
            };
            assert!(matches!(next(&told), FromSound::Open(w) if w == what));
            control.pause();
            control.set_schedule(schedule);
            control.play(0.0, false);
            assert_eq!(speaker.play(0.1) > 0.0, sounds, "{song:?}");
        }
        speaker.until_opened(1);
    }

    #[test]
    fn the_output_closes_once_the_last_notes_have_rung_out() {
        let speaker = Speaker::default();
        let (sound, sounding, told) = started(&speaker);
        sound.play(song("song.gp").score, (1, 0, 0), For::Song);
        assert!(matches!(next(&told), FromSound::Ready { .. }));
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        speaker.play(3.0);
        sounding.store(false, Ordering::Relaxed);
        speaker.play(2.0);
        assert!(speaker.is_open(), "the notes ring");
        // Playing again meanwhile starts the wait again.
        sounding.store(true, Ordering::Relaxed);
        speaker.play(0.1);
        sounding.store(false, Ordering::Relaxed);
        speaker.play(2.0);
        assert!(speaker.is_open());
        speaker.play(0.5);
        speaker.until_open(false);
    }

    #[test]
    fn the_sound_goes_on_through_another_output() {
        let speaker = Speaker::default();
        let (sound, _, told) = started(&speaker);
        sound.play(song("song.gp").score, (1, 0, 0), For::Song);
        let FromSound::Ready { mut control, .. } = next(&told) else {
            panic!("not ready");
        };
        assert!(matches!(next(&told), FromSound::Open(For::Song)));
        control.play(0.0, false);
        speaker.play(0.5);
        speaker.unplug();
        speaker.until_opened(2);
        assert!(speaker.play(0.6) > 0.0, "it goes on");
        // One that stops before it plays anything isn't tried for ever.
        speaker.unplug();
        speaker.until_opened(3);
        speaker.unplug();
        assert!(matches!(next(&told), FromSound::Failed(..)));
    }
}
