// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The app's window on a Linux desktop, to try changes without a phone:
//!
//! ```sh
//! python3 scripts/pack-plugins.py --out target/desktop/plugins
//! cargo run -p oxiguitar-mobile --features desktop --example desktop -- target/desktop SONG
//! ```

use std::path::PathBuf;

use oxiguitar_mobile::{System, opened, run};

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
            opened(
                std::fs::read(song)
                    .map(|bytes| (name.clone().into_owned(), bytes))
                    .map_err(|e| format!("{name} can't be read: {e}")),
            );
        }
    };
    open();
    run(System {
        cache: data.join("cache"),
        data,
        pick: Box::new(open),
        covered: Box::new(|_| {}),
    })
    .expect("the window runs");
}
