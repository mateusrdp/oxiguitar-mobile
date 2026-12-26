// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Opening files, through the same plugins and the same host as the desktop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use oxiguitar_host::api::message::{Level as Weight, LogEntry};
use oxiguitar_host::{Core, Folders, Level, NO_DISPLAY, OpenError, Plugins};
use oxiguitar_model::Score;
use oxiguitar_play::plugin_source::{self, Plan};
use oxiguitar_play::{Route, Schedule, Timeline};

use crate::kept;
use crate::player::Times;
use crate::sound::{CAPACITY, Prepared, RATE};

/// An open file.
#[derive(Clone, Debug)]
pub struct Document {
    /// The file's name, with its extension.
    pub name: String,
    /// What is in it.
    pub score: Arc<Score>,
    /// When it plays.
    pub(crate) times: Arc<Times>,
    /// The format of its file, by the plugin's name for it.
    pub(crate) format: String,
    /// What of the file isn't in the score, in words: it would be gone from a
    /// file that is written over.
    pub(crate) left_out: Vec<String>,
}

/// The song as a file that can be saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// The file's name, with its extension.
    pub name: String,
    /// What is in it.
    pub contents: Vec<u8>,
    /// Its format, by the plugin's name for it.
    pub format: String,
    /// What the format can't hold, in words.
    pub lost: Vec<String>,
}

/// The format that holds the most of what the app can write.
const FULLEST: &str = "gp";

impl Document {
    pub(crate) fn new(name: &str, score: Score) -> Document {
        Document {
            name: name.to_owned(),
            times: Arc::new(Times::new(&score)),
            score: Arc::new(score),
            format: extension(name),
            left_out: Vec::new(),
        }
    }

    /// The same file with another song in it: as it was edited.
    pub(crate) fn with_score(self, score: Score) -> Document {
        Document {
            times: Arc::new(Times::new(&score)),
            score: Arc::new(score),
            ..self
        }
    }

    /// What the window calls it: the song's title, or the file's name.
    #[must_use]
    pub fn title(&self) -> &str {
        match self.score.info.title.trim() {
            "" => &self.name,
            title => title,
        }
    }

    /// What the window calls each track: its name, or its number.
    pub fn track_names(&self) -> impl Iterator<Item = String> {
        (1..).zip(&self.score.tracks).map(|(n, t)| {
            let name = t.name.trim();
            if name.is_empty() {
                n.to_string()
            } else {
                name.to_owned()
            }
        })
    }
}

pub(crate) fn extension(name: &str) -> String {
    (Path::new(name).extension()).map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// What a plugin says it left out, a line for each.
fn losses(log: &[LogEntry]) -> Vec<String> {
    let line = |e: &LogEntry| match (e.place.as_str(), e.count) {
        ("" | "the whole score", _) => e.message.clone(),
        (place, 0 | 1) => format!("{} ({place})", e.message),
        (place, n) => format!("{} ({place}, {n} times)", e.message),
    };
    (log.iter())
        .filter(|e| e.level != Weight::Info)
        .map(line)
        .collect()
}

/// Plugins' messages go to the system's log.
struct Log;

impl Core for Log {
    fn notify(&self, _: Level, text: String) {
        eprintln!("plugin: {text}");
    }
}

/// Reads files with the plugins in the app's folder.
#[derive(Clone)]
pub struct Reader(Plugins);

impl Reader {
    /// Finds the plugins in `data`'s `plugins` folder, the first time.
    ///
    /// There is one for the whole process: a plugin starts once per process,
    /// and Android keeps the process when the user leaves with Back, then
    /// runs the program again in it.
    ///
    /// The host's crash reports stay off: phones report crashes themselves.
    #[must_use]
    pub fn new(data: &Path, cache: &Path) -> Reader {
        static PLUGINS: OnceLock<Plugins> = OnceLock::new();
        Reader(PLUGINS.get_or_init(|| find(data, cache)).clone())
    }

    /// Reads a file's contents. The error is a sentence for the user.
    pub fn read(&self, name: &str, data: &[u8]) -> Result<Document, String> {
        let extension = Path::new(name).extension().and_then(|e| e.to_str());
        let opened = self.0.open(data, extension).map_err(|e| match e {
            // The host's own words are about installing plugins, which
            // the app has no way to do.
            OpenError::Unrecognised(_) => {
                format!("{name} isn't a Guitar Pro or MIDI file.")
            }
            OpenError::Read(e) => format!("{name} can't be opened: {e}"),
        })?;
        let left_out = losses(&opened.read.log);
        let mut score = oxiguitar_model::wire::from_wire(opened.read.score)
            .map_err(|e| format!("{name} holds a score this app can't show ({e})."))?;
        // As the desktop does: pitches get a string and a fret, and only the
        // spellings that differ from OxiGuitar's own are kept.
        oxiguitar_edit::finger_pitched(&mut score);
        oxiguitar_edit::plain_spellings(&mut score);
        Ok(Document {
            format: opened.format.spec.id.clone(),
            left_out,
            ..Document::new(name, score)
        })
    }

    /// The files a song can be saved as: its own format where a plugin writes
    /// it and, unless that holds all of the song, the one that holds the most.
    /// The error is a sentence for the user.
    pub fn offers(&self, song: &Document) -> Result<Vec<Offer>, String> {
        let score = oxiguitar_model::wire::to_wire(&song.score);
        let writers = self.0.writers();
        let write = |format: &str| -> Option<Result<Offer, String>> {
            let format = writers.iter().find(|f| f.spec.id == format)?;
            let extensions = &format.spec.extensions;
            let name = if extensions.contains(&extension(&song.name)) {
                song.name.clone()
            } else {
                let stem = Path::new(&song.name).file_stem().unwrap_or_default();
                let extension = extensions.first().map_or(FULLEST, String::as_str);
                format!("{}.{extension}", stem.to_string_lossy())
            };
            let written = (self.0.write(*format, &score)).map(|written| Offer {
                contents: written.data,
                format: format.spec.id.clone(),
                lost: losses(&written.losses),
                name: name.clone(),
            });
            Some(written.map_err(|e| format!("{name} can't be written: {e}")))
        };
        let own = write(&song.format).transpose()?;
        let is_whole = own.as_ref().is_some_and(|o| o.lost.is_empty());
        let mut offers: Vec<Offer> = own.into_iter().collect();
        if !is_whole && song.format != FULLEST {
            offers.extend(write(FULLEST).transpose()?);
        }
        if offers.is_empty() {
            return Err("This app can't write files.".into());
        }
        Ok(offers)
    }
}

/// Gets scores ready to play, with the plugins that play. An edited score
/// keeps the instruments it had: loading a sound set takes far longer than a
/// change does.
pub struct Instruments {
    plugins: Plugins,
    /// What the instruments there are were made for, and which of them each
    /// track plays.
    made: Option<(Plan, Vec<Option<Route>>, usize)>,
}

impl Instruments {
    /// None yet.
    #[must_use]
    pub fn new(reader: &Reader) -> Instruments {
        Instruments {
            plugins: reader.0.clone(),
            made: None,
        }
    }

    /// Gets a score ready: with new instruments when it needs others than the
    /// one before it, or when `anew`, as for another choice of sounds. The
    /// error is a sentence for the user.
    pub fn prepare(&mut self, score: &Score, anew: bool) -> Result<Prepared, String> {
        let mut timeline = Timeline::new(score);
        // As the plugins that play notes their own way play them.
        plugin_source::perform(&self.plugins, score, &mut timeline);
        let plan = plugin_source::plan(&self.plugins, score);
        let made = self.made.take().filter(|made| !anew && made.0 == plan);
        let (made, sources, silent) = match made {
            Some(made) => (made, None, Vec::new()),
            None => {
                let ready = plugin_source::prepare(&self.plugins, score, &plan, RATE, CAPACITY)?;
                let made = (plan, ready.routes, ready.count);
                (made, Some(ready.sources), ready.silent)
            }
        };
        let schedule = Schedule::new(&timeline, &made.1, made.2);
        self.made = Some(made);
        Ok(Prepared {
            sources,
            timeline,
            schedule,
            silent,
        })
    }
}

fn find(data: &Path, cache: &Path) -> Plugins {
    let folders = Folders {
        config: data.to_owned(),
        data: data.to_owned(),
        user_plugins: data.join("plugins"),
        cache: cache.to_owned(),
        system_plugins: Vec::<PathBuf>::new(),
        program_plugins: None,
    };
    let plugins = Plugins::discover(
        &folders.default_plugin_folders(),
        kept::settings(data),
        NO_DISPLAY,
        Arc::new(Log),
    );
    plugins.use_folders(folders);
    plugins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_without_a_title_goes_by_its_file() {
        let mut score = Score::new();
        let named = |score: &Score| Document::new("riff.gp5", score.clone());
        score.info.title = "  ".into();
        assert_eq!(named(&score).title(), "riff.gp5");
        score.info.title = "Riff".into();
        assert_eq!(named(&score).title(), "Riff");
    }

    #[test]
    fn a_track_without_a_name_goes_by_its_number() {
        let mut score = Score::new();
        score.tracks = vec![Default::default(); 2];
        score.tracks[0].name = " ".into();
        score.tracks[1].name = "Bass ".into();
        let document = Document::new("riff.gp5", score);
        assert_eq!(document.track_names().collect::<Vec<_>>(), ["1", "Bass"]);
    }
}
