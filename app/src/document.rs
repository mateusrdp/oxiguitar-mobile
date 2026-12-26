// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Opening files, through the same plugins and the same host as the desktop.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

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
}

impl Document {
    pub(crate) fn new(name: &str, score: Score) -> Document {
        Document {
            name: name.to_owned(),
            times: Arc::new(Times::new(&score)),
            score: Arc::new(score),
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
        let mut score = oxiguitar_model::wire::from_wire(opened.read.score)
            .map_err(|e| format!("{name} holds a score this app can't show ({e})."))?;
        // As the desktop does: pitches get a string and a fret, and only the
        // spellings that differ from OxiGuitar's own are kept.
        oxiguitar_edit::finger_pitched(&mut score);
        oxiguitar_edit::plain_spellings(&mut score);
        Ok(Document::new(name, score))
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
