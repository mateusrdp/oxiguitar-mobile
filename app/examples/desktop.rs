// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The app's window on a Linux desktop, to try changes without a phone:
//!
//! ```sh
//! python3 scripts/pack-plugins.py --out target/desktop/plugins
//! cp -r assets/soundfonts target/desktop/
//! cargo run -p oxiguitar-mobile --features desktop --example desktop -- target/desktop SONG
//! ```

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use oxiguitar_mobile::{File, Fill, Lost, RATE, SAVING, System, opened, run, saved};

/// An output that nobody hears: the app's sound is the phone's to open, and
/// this only has to move the cursor.
fn silence(mut fill: Fill, _: Lost) -> Result<Box<dyn Any>, String> {
    struct Stop(Arc<AtomicBool>);
    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let mut out = [0.0; RATE as usize / 100 * 2];
        while !stopped.load(Ordering::Relaxed) {
            fill(&mut out, 0);
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    Ok(Box::new(Stop(stop)))
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let Some(data) = args.next() else {
        eprintln!("usage: desktop FOLDER [SONG], with the plugins in FOLDER/plugins");
        std::process::exit(2);
    };
    let songs: Vec<PathBuf> = args.collect();
    let open = move || {
        for song in &songs {
            let name = song.file_name().unwrap_or_default().to_string_lossy();
            let file = std::fs::read(song).map(|contents| File {
                name: name.clone().into_owned(),
                contents,
                address: song.to_str().map(str::to_owned),
            });
            opened(file.map_err(|e| format!("{name} can't be read: {e}")));
        }
    };
    open();
    // Beside the app's own files, without a picker.
    let folder = data.clone();
    let save = move |name: &str, _: Option<&str>| {
        let to = folder.join(name);
        let copied = std::fs::copy(folder.join(SAVING), &to);
        saved(match copied {
            Ok(_) => Ok((name.to_owned(), to.to_str().map(str::to_owned))),
            Err(e) => Err(format!("{name} can't be saved: {e}.")),
        });
    };
    run(System {
        save: Box::new(save),
        cache: data.join("cache"),
        data,
        pick: Box::new(open),
        covered: Box::new(|_| {}),
        read: Arc::new(|address| std::fs::read(address).ok()),
        forget: Box::new(|_| {}),
        copy: Box::new(|text| println!("copied:\n{text}")),
        output: Arc::new(silence),
        sounding: Box::new(|_| true),
        awake: Box::new(|_| {}),
        light: Box::new(|_| {}),
        pick_sounds: Box::new(|_, _| {}),
    })
    .expect("the window runs");
}
