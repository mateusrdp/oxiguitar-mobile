// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Work that isn't saved to a file yet, kept in the app's own folder after
//! every change: a system ends an app without a word, and nothing may be lost
//! then.
//!
//! A song is kept as the plugin interface encodes it, which holds all of it
//! and changes only with the interface's major version. It is far smaller and
//! quicker than JSON (1 MB rather than 16, in 4 ms, for the longest song of
//! the corpus).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxiguitar_host::api;
use oxiguitar_model::{Score, wire};

/// What every kept song starts with: whose it is, and the interface's major
/// version.
const START: &[u8] = b"OxiGuitar work 3\n";

/// The song kept in a file, if there is one there.
pub(crate) fn read(path: &Path) -> Result<Option<Score>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let song = bytes
        .strip_prefix(START)
        .ok_or("another version kept them")?;
    let score = api::message::decode(song).map_err(|e| e.to_string())?;
    let score = wire::from_wire(score)?;
    score.check_structure()?;
    Ok(Some(score))
}

/// Writes a file whole or not at all: the old one stays until the new one is
/// complete.
pub(crate) fn write(path: &Path, contents: &[&[u8]]) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    let mut file = std::fs::File::create(&new)?;
    contents.iter().try_for_each(|part| file.write_all(part))?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

enum Do {
    Keep(PathBuf, Arc<Score>),
    Forget(PathBuf),
    /// Say when everything before this is done.
    Tell(Sender<()>),
}

/// The thread that keeps songs, so that a change never waits for the disk. It
/// sleeps until there is one, and ends with this.
pub(crate) struct Keeper(Sender<Do>);

impl Keeper {
    /// Starts it. `tell` hears, on the thread, whether each song could be kept.
    pub(crate) fn start(tell: impl Fn(Result<(), String>) + Send + 'static) -> Keeper {
        let (to, from) = channel();
        std::thread::Builder::new()
            .name("keep".into())
            .spawn(move || run(&from, &tell))
            .expect("the system makes threads");
        Keeper(to)
    }

    /// Keeps a song in a file.
    pub(crate) fn keep(&self, path: PathBuf, score: Arc<Score>) {
        self.send(Do::Keep(path, score));
    }

    /// The song in a file is no longer needed.
    pub(crate) fn forget(&self, path: PathBuf) {
        self.send(Do::Forget(path));
    }

    /// Waits until everything asked for so far is done.
    pub(crate) fn finish(&self) {
        let (done, told) = channel();
        self.send(Do::Tell(done));
        let _ = told.recv();
    }

    fn send(&self, what: Do) {
        // It fails only once the thread has ended, with the app.
        let _ = self.0.send(what);
    }
}

fn run(from: &Receiver<Do>, tell: &dyn Fn(Result<(), String>)) {
    let mut next = None;
    while let Some(what) = next.take().or_else(|| from.recv().ok()) {
        match what {
            Do::Keep(path, score) => {
                // One that was changed again meanwhile needn't be written.
                next = from.try_recv().ok();
                if matches!(&next, Some(Do::Keep(newer, _)) if *newer == path) {
                    continue;
                }
                let song = wire::to_wire(&score);
                // The window changes it in place once nobody else has it.
                drop(score);
                let kept = api::message::encode(&song)
                    .map_err(|e| e.to_string())
                    .and_then(|song| write(&path, &[START, &song]).map_err(|e| e.to_string()));
                tell(kept);
            }
            Do::Forget(path) => {
                // It is there only if there was something to keep.
                let _ = std::fs::remove_file(path);
            }
            Do::Tell(done) => {
                let _ = done.send(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::folder;

    #[test]
    fn a_kept_song_is_whole_and_the_newest() {
        let data = folder("keeper");
        let path = data.join("0.work");
        let (to, told) = channel();
        let keeper = Keeper::start(move |kept| {
            let _ = to.send(kept);
        });
        assert_eq!(read(&path), Ok(None));
        let mut score = (*crate::testing::song("song.gp").score).clone();
        for title in ["One", "Two", "Three"] {
            score.info.title = title.into();
            keeper.keep(path.clone(), Arc::new(score.clone()));
        }
        keeper.finish();
        assert_eq!(read(&path), Ok(Some(score.clone())));
        assert!(told.try_iter().all(|kept| kept.is_ok()));
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1);
        keeper.forget(path.clone());
        keeper.finish();
        assert_eq!(read(&path), Ok(None));

        // A place that can't be written to, as on a full disk.
        keeper.keep(data.join("none/0.work"), Arc::new(score));
        assert!(told.recv().unwrap().is_err());
        // Cut short, or of another version.
        std::fs::write(&path, [START, b"\x01\x02"].concat()).unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, b"OxiGuitar work 9\n").unwrap();
        assert!(read(&path).is_err());
        std::fs::remove_dir_all(data).unwrap();
    }

    /// `fixtures/kept.work` was written by the first version that kept songs:
    /// one kept before an update has to open after it.
    #[test]
    fn a_song_kept_before_an_update_still_opens() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/kept.work");
        let song = crate::testing::song("song.gp");
        let mut score = (*song.score).clone();
        for track in &mut score.tracks {
            track.staves[0].bars.truncate(2);
        }
        score.master_bars.truncate(2);
        if std::env::var_os("OXIGUITAR_BLESS").is_some() {
            let song = api::message::encode(&wire::to_wire(&score)).unwrap();
            write(&path, &[START, &song]).unwrap();
        }
        assert_eq!(read(&path), Ok(Some(score)));
    }
}
