// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! OxiGuitar for phones and tablets: the window and everything behind it.
//!
//! Nothing here knows which system it runs on. A system's own crate
//! (`android`) sets Slint up, says where the app's folders are and how to ask
//! for a file ([`System`]), calls [`run`], hands over the files the user
//! opens ([`opened`]), and says when the app is left ([`leaving`]) or has to
//! be silent ([`silence`]).

mod canvas;
mod cursor;
mod document;
mod editor;
mod kept;
mod page;
mod place;
mod player;
mod recent;
mod sound;
mod sounds;
#[cfg(test)]
mod testing;
mod touch;
mod viewer;
mod work;

pub use document::{CopiedText, Document, Instruments, Offer, Reader};
pub use recent::File;
pub use sound::{Fill, Lost, Output, Prepared, RATE};
pub use touch::Touches;
pub use ui::Language;
pub use viewer::{
    ReadAgain, SAVING, SaveAs, System, adding, back, leaving, opened, run, saved, silence,
    sounds_added,
};

#[allow(missing_docs, unreachable_pub, unsafe_code, clippy::all, clippy::todo)]
mod ui {
    slint::include_modules!();
}
