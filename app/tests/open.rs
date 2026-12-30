// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Files opened and played through the real plugin files, built for this computer the
//! way the APK's are.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};

use oxiguitar_host::api::event::{Position, Selection};
use oxiguitar_mobile::{Instruments, Language, Prepared, RATE, Reader};
use oxiguitar_model::Score;
use oxiguitar_play::TrackMix;

#[path = "../../tests/support/corpus.rs"]
mod corpus;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn reader() -> &'static Reader {
    static READER: OnceLock<Reader> = OnceLock::new();
    READER.get_or_init(|| {
        let data = Path::new(env!("CARGO_TARGET_TMPDIR")).join("app");
        let sounds = data.join("soundfonts");
        std::fs::create_dir_all(&sounds).expect("a folder for the sound set");
        std::fs::copy(
            root().join("assets/soundfonts/TimGM6mb.sf2"),
            sounds.join("TimGM6mb.sf2"),
        )
        .expect("the sound set the APK carries");
        // An SFZ instrument that plays silence, picked for nylon-string
        // guitars as the app picks it (sounds.rs).
        let silent = sounds.join("Silent/silent.sfz");
        std::fs::create_dir_all(silent.parent().unwrap()).unwrap();
        std::fs::write(&silent, "<region> sample=silence.wav lokey=0 hikey=127\n").unwrap();
        std::fs::write(silent.with_file_name("silence.wav"), silence()).unwrap();
        let pick = std::fs::canonicalize(&silent).unwrap();
        std::fs::write(
            data.join("settings.json"),
            format!(r#"{{"oxiguitar.midi": {{"nylon-guitars": {pick:?}}}}}"#),
        )
        .unwrap();
        let packed = Command::new("python3")
            .arg(root().join("scripts/pack-plugins.py"))
            .args(["--debug", "--out"])
            .arg(data.join("plugins"))
            .status()
            .expect("python3 runs");
        assert!(packed.success(), "the plugins are built and packed");
        Reader::new(&data, &data.join("cache"))
    })
}

/// A score ready to play, with instruments of its own.
fn ready(score: &Score) -> Result<Prepared, String> {
    Instruments::new(reader()).prepare(score, true)
}

/// A tenth of a second of silence, as a WAV file.
fn silence() -> Vec<u8> {
    let bytes = 2 * RATE / 10;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 1].map(u16::to_le_bytes).concat());
    wav.extend([RATE, 2 * RATE].map(u32::to_le_bytes).concat());
    wav.extend([2u16, 16].map(u16::to_le_bytes).concat());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(wav.len() + bytes as usize, 0);
    wav
}

/// How loud the first second of a score is, one track alone.
fn loudness(score: &Score, track: usize) -> f32 {
    let mut alone = score.clone();
    alone.tracks[track].mix.solo = true;
    let ready = ready(&alone).expect("it is ready");
    assert!(ready.silent.is_empty(), "{:?}", ready.silent);
    let (mut engine, mut control) = oxiguitar_play::engine(RATE, 512);
    control.set_schedule(Arc::new(ready.schedule));
    control.set_sources(ready.sources.expect("new instruments"));
    for (t, track) in alone.tracks.iter().enumerate() {
        let mix = TrackMix {
            solo: track.mix.solo,
            ..TrackMix::default()
        };
        control.set_mix(t, mix);
    }
    control.play(0.0, false);
    let mut out = vec![0.0; RATE as usize * 2];
    engine.render(&mut out, 2, 0);
    out.iter().fold(0.0, |a, b| a.max(b.abs()))
}

/// How many notes there are, in every track and voice.
fn notes(score: &Score) -> usize {
    (score.tracks.iter())
        .flat_map(|t| &t.staves)
        .flat_map(|s| &s.bars)
        .flat_map(|b| &b.voices)
        .flat_map(|v| &v.beats)
        .map(|b| b.notes.len())
        .sum()
}

fn opens(extension: &str) {
    let name = format!("oxiguitar-test-song.{extension}");
    let bytes = std::fs::read(root().join("fixtures").join(&name)).expect("the fixture reads");
    let document = reader().read(&name, &bytes).expect("it opens");
    assert!(!document.score.tracks.is_empty(), "{name} has tracks");
    document.score.check_structure().expect("a sound score");
    assert!(notes(&document.score) > 0, "{name} has notes");
}

#[test]
fn opens_guitar_pro_3() {
    opens("gp3");
}

#[test]
fn opens_guitar_pro_4() {
    opens("gp4");
}

#[test]
fn opens_guitar_pro_5() {
    opens("gp5");
}

#[test]
fn opens_guitar_pro_6() {
    opens("gpx");
}

#[test]
fn opens_guitar_pro_7_and_8() {
    opens("gp");
}

#[test]
fn opens_midi_files() {
    opens("mid");
}

#[test]
fn opens_alphatex() {
    opens("atex");
}

#[test]
fn opens_musicxml() {
    opens("musicxml");
}

#[test]
fn opens_compressed_musicxml() {
    opens("mxl");
}

#[test]
fn copies_bars_as_alphatex() {
    copies_bars(Language::Alphatex, |text| {
        assert!(text.starts_with('\\'), "{text}");
        text.to_owned()
    });
}

/// What is copied is a whole code block, for a note.
#[test]
fn copies_bars_as_musicxml() {
    copies_bars(Language::Musicxml, |text| {
        let inside = text.strip_prefix("```musicxml\n").unwrap();
        inside.strip_suffix("\n```\n").unwrap().to_owned()
    });
}

/// Through the plugin's own tool, as the desktop's menu runs it. `song_in`
/// takes the song out of what was copied.
fn copies_bars(language: Language, song_in: fn(&str) -> String) {
    let copy = |score: &Score, selection| {
        let copied = reader().copy_as_text(score, selection, language).unwrap();
        assert!(copied.said.starts_with("Copied bar"), "{}", copied.said);
        // What another app pastes. The file's name doesn't matter.
        let pasted = song_in(&copied.text);
        reader().read("pasted", pasted.as_bytes()).unwrap().score
    };
    let bytes = std::fs::read(root().join("fixtures/oxiguitar-test-song.gp")).unwrap();
    let song = reader().read("song.gp", &bytes).unwrap();
    let place = |bar| Position { bar, beat: 0 };
    let selection = Selection::Beats {
        track: 0,
        staff: 0,
        voice: 0,
        from: place(1),
        to: place(2),
    };
    let bars = copy(&song.score, selection);
    assert_eq!((bars.tracks.len(), bars.master_bars.len()), (1, 2));
    let track = &song.score.tracks[0];
    assert_eq!(bars.tracks[0].staves[0].tuning, track.staves[0].tuning);
    let mut there = Score::clone(&song.score);
    there.tracks.truncate(1);
    for staff in &mut there.tracks[0].staves {
        staff.bars = staff.bars[1..=2].to_vec();
    }
    assert_eq!(notes(&bars), notes(&there));
    // Without a selection it is the caret's bar.
    let caret = Selection::Caret {
        track: 0,
        staff: 0,
        voice: 0,
        bar: 0,
        beat: 0,
        string: 1,
    };
    assert_eq!(copy(&song.score, caret).master_bars.len(), 1);
}

/// Every track of a guitar, a bass and drums sounds with the MIDI plugin and
/// the sound set the APK carries, alone.
#[test]
fn plays_every_track_with_the_sounds_the_app_comes_with() {
    let bytes = std::fs::read(root().join("fixtures/band.mid")).unwrap();
    let score = reader().read("band.mid", &bytes).unwrap().score;
    for track in 0..score.tracks.len() {
        let loudest = loudness(&score, track);
        assert!(loudest > 0.01, "track {track} is silent: {loudest}");
    }
}

/// An SFZ instrument plays the tracks it is picked for, and no other.
#[test]
fn plays_an_sfz_instrument_where_it_is_picked() {
    let bytes = std::fs::read(root().join("fixtures/band.mid")).unwrap();
    let mut score = (*reader().read("band.mid", &bytes).unwrap().score).clone();
    assert!(loudness(&score, 0) > 0.01, "a steel-string guitar");
    score.tracks[0].instrument.midi_program = 24;
    assert_eq!(loudness(&score, 0), 0.0, "a nylon-string one: silence");
}

/// After a change the instruments stay, unless a track gets another one.
#[test]
fn an_edited_song_keeps_its_instruments() {
    let bytes = std::fs::read(root().join("fixtures/band.mid")).unwrap();
    let mut score = (*reader().read("band.mid", &bytes).unwrap().score).clone();
    let mut instruments = Instruments::new(reader());
    let first = instruments.prepare(&score, false).unwrap();
    assert!(first.sources.is_some());
    score.tracks[0].staves[0].bars[0].voices[0].beats.remove(0);
    let edited = instruments.prepare(&score, false).unwrap();
    assert!(edited.sources.is_none());
    assert_eq!(
        edited.timeline.notes.len() + 1,
        first.timeline.notes.len(),
        "with the notes as they now are"
    );
    assert!(instruments.prepare(&score, true).unwrap().sources.is_some());
    score.tracks[0].instrument.midi_program = 24;
    assert!(
        instruments
            .prepare(&score, false)
            .unwrap()
            .sources
            .is_some()
    );
}

/// The formats a song can be saved in, and whether each loses something.
fn offers(name: &str, change: impl FnOnce(&mut Score)) -> Vec<(String, bool)> {
    let bytes = std::fs::read(root().join("fixtures").join(name)).unwrap();
    let mut song = reader().read(name, &bytes).unwrap();
    change(Arc::make_mut(&mut song.score));
    let offers = reader().offers(&song).unwrap();
    for offer in &offers {
        let read = reader().read(&offer.name, &offer.contents).unwrap();
        assert_eq!(
            read.score.bar_count(),
            song.score.bar_count(),
            "{}",
            offer.name
        );
        if offer.lost.is_empty() {
            assert_eq!(read.score, song.score, "{} holds all of it", offer.name);
        }
    }
    (offers.into_iter())
        .map(|o| (o.name, !o.lost.is_empty()))
        .collect()
}

/// Its own format where that holds the song, Guitar Pro 7's as well where it
/// doesn't, and that alone where nothing writes its own.
#[test]
fn a_song_is_offered_in_the_formats_that_hold_it() {
    let own = |name: &str, lost| (name.to_owned(), lost);
    assert_eq!(
        offers("oxiguitar-test-song.gp", |_| ()),
        [own("oxiguitar-test-song.gp", false)]
    );
    assert_eq!(
        offers("oxiguitar-test-song.gp5", |_| ()),
        [own("oxiguitar-test-song.gp5", false)]
    );
    let added =
        |score: &mut Score| score.tracks[0].staves[0].tuning = vec![oxiguitar_model::Pitch(64); 10];
    let both = offers("oxiguitar-test-song.gp5", added);
    assert_eq!(both[0], own("oxiguitar-test-song.gp5", true));
    assert_eq!(both[1].0, "oxiguitar-test-song.gp");
    for name in ["gp3", "gp4", "gpx"] {
        let one = offers(&format!("oxiguitar-test-song.{name}"), |_| ());
        assert_eq!(one.len(), 1, "{name}");
        assert_eq!(one[0].0, "oxiguitar-test-song.gp");
    }
    let midi = offers("band.mid", |_| ());
    assert_eq!(midi[0], own("band.mid", true));
    assert_eq!(midi[1].0, "band.gp");
}

#[test]
fn a_file_with_the_wrong_name_still_opens() {
    let bytes = std::fs::read(root().join("fixtures/oxiguitar-test-song.gp5")).unwrap();
    assert!(reader().read("document", &bytes).is_ok());
}

#[test]
fn says_why_a_file_does_not_open() {
    let why = reader().read("notes.txt", b"not a song").unwrap_err();
    assert_eq!(
        why,
        "notes.txt isn't a Guitar Pro, MIDI, MusicXML or alphaTex file."
    );
    // Cut short: recognised, but damaged.
    let song = std::fs::read(root().join("fixtures/oxiguitar-test-song.gp5")).unwrap();
    let why = reader().read("cut.gp5", &song[..200]).unwrap_err();
    assert!(why.starts_with("cut.gp5 can't be opened: "), "{why}");
}

/// Every file of the corpus in one of the app's formats opens, can be saved, and what
/// plays it gets ready and sounds. Files other programs wrote (scores.tar.gz's
/// MuseScore ones, say) are left out.
#[test]
fn every_corpus_file_opens_is_saved_and_plays() {
    const READ: [&str; 9] = [
        "gp3", "gp4", "gp5", "gpx", "gp", "mid", "midi", "kar", "rmi",
    ];
    corpus::check("mobile open", &root().join("corpus/files"), |path, data| {
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !READ.contains(&extension.as_str()) {
            return Ok(corpus::Outcome::NotTaken);
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let song = reader().read(&name, data)?;
        song.score.check_structure()?;
        // What is saved opens again. That a file holds what its format can is
        // for the plugins' own tests: the same song can be written in ways
        // that differ here, as notes of a chord in another order.
        for offer in reader().offers(&song)? {
            let saved = reader().read(&offer.name, &offer.contents)?.score;
            if offer.lost.is_empty()
                && (saved.bar_count(), notes(&saved))
                    != (song.score.bar_count(), notes(&song.score))
            {
                return Err(format!("{} lost something without a word", offer.name));
            }
        }
        let mut score = (*song.score).clone();
        // Nylon strings are silent in these tests (`reader`).
        for track in &mut score.tracks {
            if track.instrument.midi_program == 24 {
                track.instrument.midi_program = 25;
            }
        }
        let ready = ready(&score)?;
        let first = ready.timeline.notes.first().map(|n| n.start);
        let (mut engine, mut control) = oxiguitar_play::engine(RATE, 512);
        control.set_schedule(Arc::new(ready.schedule));
        control.set_sources(ready.sources.expect("new instruments"));
        if let Some(first) = first {
            control.play(first, false);
            // A song may fade in for a few bars.
            let mut out = vec![0.0; RATE as usize * 2];
            let sounds = (0..10).any(|_| {
                engine.render(&mut out, 2, 0);
                out.iter().any(|x| *x != 0.0)
            });
            if !sounds {
                return Err("its first ten seconds are silent".into());
            }
        }
        Ok(corpus::Outcome::Passed)
    });
}
