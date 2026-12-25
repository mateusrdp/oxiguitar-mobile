// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Files opened through the real plugin files, built for this computer the
//! way the APK's are.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use oxiguitar_mobile::Reader;

#[path = "../../tests/support/corpus.rs"]
mod corpus;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn reader() -> &'static Reader {
    static READER: OnceLock<Reader> = OnceLock::new();
    READER.get_or_init(|| {
        let data = Path::new(env!("CARGO_TARGET_TMPDIR")).join("app");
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

fn opens(extension: &str) {
    let name = format!("oxiguitar-test-song.{extension}");
    let bytes = std::fs::read(root().join("fixtures").join(&name)).expect("the fixture reads");
    let document = reader().read(&name, &bytes).expect("it opens");
    assert!(!document.score.tracks.is_empty(), "{name} has tracks");
    document.score.check_structure().expect("a sound score");
    let notes = |d: &oxiguitar_mobile::Document| {
        d.score
            .tracks
            .iter()
            .flat_map(|t| &t.staves)
            .flat_map(|s| &s.bars)
            .flat_map(|b| &b.voices)
            .flat_map(|v| &v.beats)
            .map(|b| b.notes.len())
            .sum::<usize>()
    };
    assert!(notes(&document) > 0, "{name} has notes");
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
fn a_file_with_the_wrong_name_still_opens() {
    let bytes = std::fs::read(root().join("fixtures/oxiguitar-test-song.gp5")).unwrap();
    assert!(reader().read("document", &bytes).is_ok());
}

#[test]
fn says_why_a_file_does_not_open() {
    let why = reader().read("notes.txt", b"not a song").unwrap_err();
    assert_eq!(why, "notes.txt isn't a Guitar Pro or MIDI file.");
    // Cut short: recognised, but damaged.
    let song = std::fs::read(root().join("fixtures/oxiguitar-test-song.gp5")).unwrap();
    let why = reader().read("cut.gp5", &song[..200]).unwrap_err();
    assert!(why.starts_with("cut.gp5 can't be opened: "), "{why}");
}

/// Every file of the corpus in one of the app's formats opens. Files other
/// programs wrote (scores.tar.gz's MuseScore ones, say) are left out.
#[test]
fn every_corpus_file_opens() {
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
        let document = reader().read(&name, data)?;
        document.score.check_structure()?;
        Ok(corpus::Outcome::Passed)
    });
}
