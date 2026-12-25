// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! What the app remembers, in settings.json in its own folder. The plugins
//! keep their settings in the same file, through the same copy of it.

use std::path::Path;
use std::sync::OnceLock;

use oxiguitar_host::{Settings, SharedSettings};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// settings.json, one for the whole process as the plugins are. One that
/// can't be read is left as it is: nothing is remembered then.
pub(crate) fn settings(data: &Path) -> SharedSettings {
    static SETTINGS: OnceLock<SharedSettings> = OnceLock::new();
    SETTINGS.get_or_init(|| load(data)).clone()
}

pub(crate) fn load(data: &Path) -> SharedSettings {
    let path = data.join("settings.json");
    match Settings::load(&path) {
        Ok(settings) => SharedSettings::new(settings, Some(path)),
        Err(why) => {
            eprintln!("not remembered: {why}");
            SharedSettings::default()
        }
    }
}

/// What is kept under `key`, or the default when nothing is, or nothing that
/// this version understands.
pub(crate) fn get<T: DeserializeOwned + Default>(settings: &SharedSettings, key: &str) -> T {
    (settings.get(key))
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Keeps `value` under `key`.
pub(crate) fn set(settings: &SharedSettings, key: &str, value: &impl Serialize) {
    let kept = serde_json::to_value(value)
        .map_err(|e| e.to_string())
        .and_then(|v| settings.set(key, v));
    if let Err(why) = kept {
        eprintln!("not remembered: {why}");
    }
}

/// Whether the screen is eInk, which only the user knows.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Ink {
    #[default]
    Off,
    /// In colour.
    Colour,
    /// Everything in black on white.
    Mono,
}

impl Ink {
    /// The one after it, for a button that goes through them.
    pub(crate) fn next(self) -> Ink {
        match self {
            Ink::Off => Ink::Colour,
            Ink::Colour => Ink::Mono,
            Ink::Mono => Ink::Off,
        }
    }
}

/// How the page and the screen are, for every song.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct View {
    /// On sheets of paper, rather than as wide as the screen.
    pub(crate) pages: bool,
    pub(crate) dark: bool,
    /// The screen stays on while a song is open, touched or not.
    pub(crate) awake: bool,
    pub(crate) ink: Ink,
    /// The zoom of the vertical layout and that of the pages, where 1 is a
    /// sheet as wide as the screen.
    pub(crate) zoom: f32,
    pub(crate) pages_zoom: f32,
}

impl View {
    /// Its key.
    pub(crate) const KEY: &str = "view";
}

impl Default for View {
    fn default() -> View {
        View {
            pages: false,
            dark: false,
            awake: true,
            ink: Ink::Off,
            zoom: 1.0,
            pages_zoom: 1.0,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// An empty folder of the test's own.
    pub(crate) fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("oxiguitar-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_look_of_the_page_is_remembered() {
        let data = folder("view");
        assert_eq!(get::<View>(&load(&data), View::KEY), View::default());
        let view = View {
            pages: true,
            dark: true,
            ink: Ink::Mono,
            zoom: 1.5,
            ..View::default()
        };
        set(&load(&data), View::KEY, &view);
        assert_eq!(get::<View>(&load(&data), View::KEY), view);
        // Keys of an older or newer version.
        let other = Settings::parse(r#"{"view": {"dark": true, "new": 1}}"#).unwrap();
        let read: View = get(&SharedSettings::new(other, None), View::KEY);
        assert!(read.dark && read.awake && read.zoom == 1.0);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_damaged_settings_file_is_left_alone() {
        let data = folder("damaged");
        let file = data.join("settings.json");
        std::fs::write(&file, "{half").unwrap();
        let settings = load(&data);
        set(&settings, View::KEY, &View::default());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{half");
        std::fs::remove_dir_all(data).unwrap();
    }
}
