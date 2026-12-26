// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The sound sets the user adds, and which instruments play them.
//!
//! The MIDI plugin finds the sets itself, in the `soundfonts` folder, and
//! plays what its own settings pick: this only puts files there and writes
//! those settings, as the plugin's window does on the desktop (its
//! settings.rs has the keys). Without a pick the plugin chooses: the largest
//! General MIDI set. An SFZ instrument plays only where it is picked.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

use oxiguitar_host::SharedSettings;
use serde_json::{Map, Value};

/// The plugin that plays the sets, whose settings these are.
const PLUGIN: &str = "oxiguitar.midi";
/// The folder it looks in.
pub(crate) const FOLDER: &str = "soundfonts";
/// The set the app comes with, which can't be removed.
const OURS: &str = "TimGM6mb.sf2";

/// The kinds of instrument a set is picked for, as the window lists them.
/// Each is one or more of the plugin's own.
pub(crate) const ROLES: [&[&str]; 5] = [
    &["nylon-guitars", "steel-guitars"],
    &["clean-guitars", "overdriven-guitars", "distorted-guitars"],
    &["basses"],
    &["drums"],
    &["other"],
];

/// A set that can be picked: a SoundFont, or an SFZ instrument.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Set {
    pub(crate) path: PathBuf,
    /// What the window calls it.
    pub(crate) name: String,
    /// What to delete to remove it: its file, or the folder it was added in.
    /// Nothing for the app's own.
    pub(crate) added: Option<PathBuf>,
}

/// Every set in the app's folder `data`, by name.
pub(crate) fn list(data: &Path) -> Vec<Set> {
    let folder = data.join(FOLDER);
    let mut sets = Vec::new();
    for top in entries(&folder) {
        let mut found = Vec::new();
        look(&top, &mut found);
        leave_out_included(&mut found);
        for path in found {
            // As the plugin names it: with every link followed.
            let Ok(real) = std::fs::canonicalize(&path) else {
                continue;
            };
            let stem = |p: &Path| {
                p.file_stem()
                    .map_or(String::new(), |s| s.to_string_lossy().into_owned())
            };
            let name = if path == top {
                stem(&path)
            } else {
                let folder = top.file_name().unwrap_or_default().to_string_lossy();
                format!("{folder}: {}", stem(&path))
            };
            sets.push(Set {
                path: real,
                name,
                added: Some(top.clone()).filter(|t| !t.ends_with(OURS)),
            });
        }
    }
    sets.sort_by_key(|s| s.name.to_lowercase());
    sets
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .collect()
}

fn extension(path: &Path) -> String {
    path.extension()
        .map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// The sets in a file or a folder.
fn look(place: &Path, found: &mut Vec<PathBuf>) {
    if place.is_dir() {
        for entry in entries(place) {
            look(&entry, found);
        }
    } else if ["sf2", "sf3", "dls", "sfz"].contains(&extension(place).as_str()) {
        found.push(place.to_owned());
    }
}

/// Leaves out the `.sfz` files that others include: parts of an instrument.
fn leave_out_included(found: &mut Vec<PathBuf>) {
    let mut included = Vec::new();
    for sfz in found.iter().filter(|p| extension(p) == "sfz") {
        let text = std::fs::read(sfz).unwrap_or_default();
        let folder = sfz.parent().unwrap_or(Path::new(""));
        for rest in String::from_utf8_lossy(&text).split("#include").skip(1) {
            if let Some(name) = rest.split('"').nth(1) {
                included.extend(std::fs::canonicalize(folder.join(name.replace('\\', "/"))));
            }
        }
    }
    found.retain(|p| std::fs::canonicalize(p).is_ok_and(|real| !included.contains(&real)));
}

/// Puts a set where the plugin finds it: `name`, a file or a folder in the
/// folder `from`. One of the same name is replaced. The error is why it isn't
/// one.
pub(crate) fn add(data: &Path, from: &Path, name: &str) -> Result<()> {
    let new = from.join(name);
    let mut found = Vec::new();
    look(&new, &mut found);
    if found.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "there is no SoundFont or SFZ instrument in it",
        ));
    }
    let folder = data.join(FOLDER);
    std::fs::create_dir_all(&folder)?;
    let to = folder.join(name);
    delete(&to)?;
    std::fs::rename(new, to)
}

fn delete(path: &Path) -> Result<()> {
    let gone = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match gone {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Removes a set the user added, with everything that was added with it.
pub(crate) fn remove(settings: &SharedSettings, set: &Set) -> Result<()> {
    let Some(added) = &set.added else {
        return Ok(());
    };
    // Its picks are real paths; read before it goes.
    let real = std::fs::canonicalize(added)?;
    delete(added)?;
    change(settings, |picks| {
        picks.retain(|_, pick| {
            !pick
                .as_str()
                .is_some_and(|p| Path::new(p).starts_with(&real))
        });
    });
    Ok(())
}

/// Whether a set is picked for a role.
pub(crate) fn is_picked(settings: &SharedSettings, role: usize, set: &Set) -> bool {
    let picks = settings.get(PLUGIN);
    ROLES[role].iter().all(|key| {
        (picks.as_ref())
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
            .is_some_and(|p| Path::new(p) == set.path)
    })
}

/// Picks a set for a role or, when it is picked, leaves the role to the
/// plugin again.
pub(crate) fn pick(settings: &SharedSettings, role: usize, set: &Set) {
    let on = !is_picked(settings, role, set);
    change(settings, |picks| {
        for key in ROLES[role] {
            if on {
                let path = set.path.to_string_lossy().into_owned();
                picks.insert((*key).to_owned(), path.into());
            } else {
                picks.remove(*key);
            }
        }
    });
}

/// Leaves every role to the plugin again.
pub(crate) fn pick_nothing(settings: &SharedSettings) {
    change(settings, |picks| {
        for key in ROLES.into_iter().flatten() {
            picks.remove(*key);
        }
    });
}

/// Whether anything is picked.
pub(crate) fn any_picked(settings: &SharedSettings) -> bool {
    (settings.get(PLUGIN))
        .is_some_and(|picks| ROLES.into_iter().flatten().any(|k| picks.get(k).is_some()))
}

fn change(settings: &SharedSettings, f: impl FnOnce(&mut Map<String, Value>)) {
    let changed = settings.update(PLUGIN, |old| {
        let mut all = match old {
            Some(Value::Object(all)) => all.clone(),
            _ => Map::new(),
        };
        f(&mut all);
        Value::Object(all)
    });
    if let Err(why) = changed {
        eprintln!("not remembered: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::{self, tests::folder};

    /// A set of two instruments, one of which includes a part, as the system
    /// hands it over.
    fn drums(from: &Path) {
        let set = from.join("Drums/Programs");
        std::fs::create_dir_all(set.join("parts")).unwrap();
        std::fs::write(set.join("Kit.sfz"), "#include \"parts/snare.sfz\"\n").unwrap();
        std::fs::write(set.join("Brushes.SFZ"), "<region> sample=a.wav\n").unwrap();
        std::fs::write(set.join("parts/snare.sfz"), "<region>\n").unwrap();
        std::fs::write(set.join("a.wav"), "").unwrap();
    }

    fn names(data: &Path) -> Vec<String> {
        list(data).into_iter().map(|s| s.name).collect()
    }

    #[test]
    fn sets_are_added_listed_and_removed() {
        let data = folder("sounds");
        let from = data.join("adding");
        std::fs::create_dir_all(data.join(FOLDER)).unwrap();
        std::fs::write(data.join(FOLDER).join(OURS), "").unwrap();
        drums(&from);
        add(&data, &from, "Drums").unwrap();
        std::fs::write(from.join("Big GM.sf2"), "").unwrap();
        add(&data, &from, "Big GM.sf2").unwrap();
        assert_eq!(
            names(&data),
            ["Big GM", "Drums: Brushes", "Drums: Kit", "TimGM6mb"],
            "without the part"
        );
        // The same again replaces it.
        drums(&from);
        std::fs::remove_file(from.join("Drums/Programs/Brushes.SFZ")).unwrap();
        add(&data, &from, "Drums").unwrap();
        assert_eq!(names(&data), ["Big GM", "Drums: Kit", "TimGM6mb"]);

        std::fs::create_dir_all(from.join("Photos")).unwrap();
        assert!(add(&data, &from, "Photos").is_err(), "not a set");

        let settings = SharedSettings::default();
        let sets = list(&data);
        pick(&settings, 3, &sets[1]);
        remove(&settings, &sets[1]).unwrap();
        assert!(!any_picked(&settings), "nor is it picked any more");
        remove(&settings, &sets[2]).unwrap();
        assert_eq!(names(&data), ["Big GM", "TimGM6mb"], "ours stays");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_set_is_picked_for_a_kind_of_instrument() {
        let data = folder("picks");
        let set = |name: &str| Set {
            path: data.join(name),
            name: name.into(),
            added: None,
        };
        let (one, two) = (set("one.sfz"), set("two.sfz"));
        let settings = kept::load(&data);
        // Something else the plugin keeps.
        let levels = serde_json::json!({"levels": {"drums": -3.0}});
        settings.set(PLUGIN, levels.clone()).unwrap();
        pick(&settings, 1, &one);
        pick(&settings, 3, &one);
        pick(&settings, 3, &two);
        let written = settings.get(PLUGIN).unwrap();
        assert_eq!(written["drums"], two.path.to_str().unwrap());
        // From the file, as the next start reads it.
        let settings = kept::load(&data);
        assert!(is_picked(&settings, 1, &one) && !is_picked(&settings, 0, &one));
        assert!(is_picked(&settings, 3, &two) && !is_picked(&settings, 3, &one));
        // Pressed again, it is the plugin's choice again.
        pick(&settings, 1, &one);
        assert!(!is_picked(&settings, 1, &one) && any_picked(&settings));
        pick_nothing(&settings);
        assert_eq!(settings.get(PLUGIN), Some(levels));
        std::fs::remove_dir_all(data).unwrap();
    }
}
