// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The songs opened last, each with the tracks and the place it was left at.
//!
//! The app keeps a copy of each file in its own folder. A system may let an
//! app read a file only once, or lose it (a chat's attachment, a card taken
//! out), and the song has to open again all the same.

use std::path::{Path, PathBuf};

use oxiguitar_host::SharedSettings;
use serde::{Deserialize, Serialize};

use crate::kept;
use crate::place::Place;
use crate::work;

/// How many songs are remembered.
const MOST: usize = 8;
const KEY: &str = "recent";

/// A file the user opens.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    /// Its name, with its extension.
    pub name: String,
    /// What is in it.
    pub contents: Vec<u8>,
    /// What the system can read it again by, if it lets the app do so.
    pub address: Option<String>,
}

/// A remembered song.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Song {
    /// Its copy's name.
    pub(crate) copy: String,
    /// Its file's.
    pub(crate) name: String,
    /// What the list calls it.
    pub(crate) title: String,
    pub(crate) address: Option<String>,
    /// The tracks on the page. None: whichever the app shows first.
    #[serde(default)]
    pub(crate) tracks: Vec<usize>,
    pub(crate) place: Place,
}

/// The remembered songs, the newest first.
pub(crate) struct Recent {
    folder: PathBuf,
    settings: SharedSettings,
    songs: Vec<Song>,
}

impl Recent {
    /// The songs kept in the app's folder `data`.
    pub(crate) fn new(data: &Path, settings: SharedSettings) -> Recent {
        let folder = data.join(KEY);
        let mut songs: Vec<Song> = kept::get(&settings, KEY);
        songs.retain(|s| folder.join(&s.copy).is_file());
        Recent {
            folder,
            settings,
            songs,
        }
    }

    pub(crate) fn songs(&self) -> &[Song] {
        &self.songs
    }

    /// What the list calls each song: its title, or its file's name when
    /// another song has the same title.
    pub(crate) fn titles(&self) -> impl Iterator<Item = &str> {
        self.songs.iter().map(|song| {
            let same = self.songs.iter().filter(|s| s.title == song.title);
            if same.count() > 1 {
                song.name.as_str()
            } else {
                song.title.as_str()
            }
        })
    }

    /// The file of a song, from its copy.
    pub(crate) fn file(&self, song: &Song) -> Option<File> {
        Some(File {
            name: song.name.clone(),
            contents: std::fs::read(self.folder.join(&song.copy)).ok()?,
            address: song.address.clone(),
        })
    }

    /// Where the changes of a song are kept that aren't in its file.
    pub(crate) fn work(&self, song: &Song) -> PathBuf {
        self.folder.join(format!("{}.work", song.copy))
    }

    pub(crate) fn has_work(&self, song: &Song) -> bool {
        self.work(song).is_file()
    }

    /// The changes that are kept of an opened file, if there are any. One that
    /// isn't as it was when they were made is another song.
    pub(crate) fn work_of(&self, file: &File) -> Option<PathBuf> {
        let song = self.songs.iter().find(|s| self.is(s, file))?;
        (self.has_work(song) && self.is_copy(song, file)).then(|| self.work(song))
    }

    /// A song was saved as `file`, which it is from now on. Returns the
    /// address that no song needs any more.
    pub(crate) fn save_as(&mut self, copy: &str, file: File) -> std::io::Result<Option<String>> {
        let Some(song) = self.songs.iter_mut().find(|s| s.copy == copy) else {
            return Ok(None);
        };
        work::write(&self.folder.join(copy), &[&file.contents])?;
        // One without a title goes by its file's name.
        if song.title == song.name {
            song.title.clone_from(&file.name);
        }
        song.name = file.name;
        let old = std::mem::replace(&mut song.address, file.address);
        let unused = old.filter(|old| self.songs.iter().all(|s| s.address.as_ref() != Some(old)));
        self.save();
        Ok(unused)
    }

    /// Puts an opened file first, where it was left if it is remembered.
    /// Returns the addresses that no song needs any more.
    pub(crate) fn add(&mut self, file: &File, title: &str) -> std::io::Result<Vec<String>> {
        let mut known = (self.songs.iter()).position(|s| self.is(s, file));
        if let Some(i) =
            known.filter(|&i| self.has_work(&self.songs[i]) && !self.is_copy(&self.songs[i], file))
        {
            // The file was changed elsewhere too. Its old self stays in the
            // list with the changes made here, and is no file any more.
            self.songs[i].address = None;
            known = None;
        }
        let mut unused = Vec::new();
        let mut song = match known {
            Some(i) => self.songs.remove(i),
            None => Song {
                copy: self.free_name(),
                name: String::new(),
                title: String::new(),
                address: None,
                tracks: Vec::new(),
                place: Place::TOP,
            },
        };
        song.name.clone_from(&file.name);
        title.clone_into(&mut song.title);
        if song.address != file.address && file.address.is_some() {
            unused.extend(song.address.take());
            song.address.clone_from(&file.address);
        }
        std::fs::create_dir_all(&self.folder)?;
        work::write(&self.folder.join(&song.copy), &[&file.contents])?;
        self.songs.insert(0, song);
        // One with changes that are in no file stays, however old.
        while self.songs.len() > MOST
            && let Some(old) = (self.songs.iter()).rposition(|s| !self.has_work(s))
            && old > 0
        {
            let old = self.songs.remove(old);
            // One that stays behind takes a little room, and no more.
            let _ = std::fs::remove_file(self.folder.join(&old.copy));
            unused.extend(old.address);
        }
        self.save();
        Ok(unused)
    }

    /// Remembers where the newest song was left.
    pub(crate) fn leave(&mut self, tracks: &[usize], place: Place) {
        if let Some(song) = self.songs.first_mut() {
            if song.tracks == tracks && song.place == place {
                return;
            }
            song.tracks = tracks.to_vec();
            song.place = place;
            self.save();
        }
    }

    /// Whether `file` is this song: from the same address, or the same in
    /// another place, as each app that hands a file over has its own address
    /// for it.
    fn is(&self, song: &Song, file: &File) -> bool {
        (song.address.is_some() && song.address == file.address)
            || (song.name == file.name && self.is_copy(song, file))
    }

    fn is_copy(&self, song: &Song, file: &File) -> bool {
        std::fs::read(self.folder.join(&song.copy)).is_ok_and(|copy| copy == file.contents)
    }

    fn free_name(&self) -> String {
        (0..)
            .map(|n: usize| n.to_string())
            // Not one with files left of a song that isn't remembered: they may
            // be all there is of it.
            .find(|n| {
                self.songs.iter().all(|s| s.copy != *n)
                    && !self.folder.join(n).exists()
                    && !self.folder.join(format!("{n}.work")).exists()
            })
            .unwrap_or_default()
    }

    fn save(&self) {
        kept::set(&self.settings, KEY, &self.songs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::folder;

    fn file(name: &str, contents: &str, address: Option<&str>) -> File {
        File {
            name: name.into(),
            contents: contents.into(),
            address: address.map(Into::into),
        }
    }

    fn titles(recent: &Recent) -> Vec<&str> {
        recent.titles().collect()
    }

    #[test]
    fn recent_songs_open_from_their_copies_where_they_were_left() {
        let data = folder("recent");
        let (one, two) = (file("one.gp", "1", None), file("two.gp", "2", Some("b")));
        let place = Place { bar: 7, below: 3.0 };
        {
            let mut recent = Recent::new(&data, kept::load(&data));
            recent.add(&one, "One").unwrap();
            recent.leave(&[0, 2], place);
            recent.add(&two, "Two").unwrap();
        }
        let mut recent = Recent::new(&data, kept::load(&data));
        assert_eq!(titles(&recent), ["Two", "One"]);
        let song = &recent.songs()[1];
        assert_eq!((&song.tracks[..], song.place), (&[0, 2][..], place));
        assert_eq!(recent.file(song), Some(one.clone()));
        // Opened again: first, and still where it was left.
        recent.add(&one, "One").unwrap();
        assert_eq!(titles(&recent), ["One", "Two"]);
        assert_eq!(recent.songs()[0].place, place);
        // A song whose copy is gone isn't offered.
        std::fs::remove_file(data.join(KEY).join(&recent.songs()[1].copy)).unwrap();
        assert_eq!(titles(&Recent::new(&data, kept::load(&data))), ["One"]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_file_is_known_by_its_address_or_by_what_is_in_it() {
        let data = folder("known");
        let mut recent = Recent::new(&data, kept::load(&data));
        recent.add(&file("a.gp", "1", Some("x")), "A").unwrap();
        // Changed since, at the same address: the new contents are kept.
        recent.add(&file("a.gp", "2", Some("x")), "A2").unwrap();
        assert_eq!(titles(&recent), ["A2"]);
        assert_eq!(recent.file(&recent.songs()[0]).unwrap().contents, b"2");
        // The same file through another app: one that can't be read again
        // keeps the address that can.
        recent.add(&file("a.gp", "2", None), "A2").unwrap();
        assert_eq!(recent.songs()[0].address.as_deref(), Some("x"));
        let unused = recent.add(&file("a.gp", "2", Some("y")), "A2").unwrap();
        assert_eq!((titles(&recent).len(), unused), (1, vec!["x".to_owned()]));
        // The same name, another song.
        recent.add(&file("a.gp", "3", None), "B").unwrap();
        assert_eq!(titles(&recent), ["B", "A2"]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_song_with_changes_stays_whatever_becomes_of_its_file() {
        let data = folder("worked");
        let mut recent = Recent::new(&data, kept::load(&data));
        let mine = file("a.gp", "1", Some("x"));
        recent.add(&mine, "A").unwrap();
        assert_eq!(recent.work_of(&mine), None);
        let work = recent.work(&recent.songs()[0]);
        std::fs::write(&work, "changes").unwrap();
        assert_eq!(recent.work_of(&mine), Some(work.clone()));

        // Its file was changed elsewhere: that is another song now.
        let other = file("a.gp", "2", Some("x"));
        assert_eq!(recent.work_of(&other), None);
        assert_eq!(recent.add(&other, "A").unwrap(), [""; 0]);
        assert_eq!(recent.songs().len(), 2);
        let old = &recent.songs()[1];
        assert_eq!((recent.work(old), &old.address), (work.clone(), &None));
        assert_eq!(recent.file(old).unwrap().contents, b"1");

        // However many are opened after it.
        for n in 0..MOST + 2 {
            let name = n.to_string();
            recent.add(&file(&name, &name, None), &name).unwrap();
        }
        assert_eq!(recent.songs().len(), MOST);
        assert!(recent.songs().iter().any(|s| recent.work(s) == work));
        assert!(work.is_file());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_saved_song_is_its_new_file() {
        let data = folder("saved-as");
        let mut recent = Recent::new(&data, kept::load(&data));
        recent.add(&file("a.gp5", "1", Some("x")), "A").unwrap();
        let copy = recent.songs()[0].copy.clone();
        let saved = file("b.gp", "2", Some("y"));
        let unused = recent.save_as(&copy, saved.clone()).unwrap();
        assert_eq!(unused.as_deref(), Some("x"));
        let recent = Recent::new(&data, kept::load(&data));
        assert_eq!(recent.file(&recent.songs()[0]), Some(saved));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn songs_with_one_title_go_by_their_files() {
        let data = folder("titles");
        let mut recent = Recent::new(&data, kept::load(&data));
        recent.add(&file("a.gp", "1", None), "Song").unwrap();
        recent.add(&file("b.gp", "2", None), "Song").unwrap();
        recent.add(&file("c.gp", "3", None), "Other").unwrap();
        assert_eq!(titles(&recent), ["Other", "b.gp", "a.gp"]);
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn only_a_few_songs_are_remembered() {
        let data = folder("few");
        let mut recent = Recent::new(&data, kept::load(&data));
        let mut unused = Vec::new();
        for n in 0..MOST + 2 {
            let name = n.to_string();
            unused.extend(recent.add(&file(&name, &name, Some(&name)), &name).unwrap());
        }
        assert_eq!(titles(&recent).len(), MOST);
        assert_eq!(unused, ["0", "1"], "the oldest are let go of");
        let copies = std::fs::read_dir(data.join(KEY)).unwrap().count();
        assert_eq!(copies, MOST);
        std::fs::remove_dir_all(data).unwrap();
    }
}
