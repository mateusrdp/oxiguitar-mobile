// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! OxiGuitar for phones and tablets: the window and everything behind it.
//!
//! Nothing here knows which system it runs on. A system's own crate
//! (`android`) sets Slint up, says where the app's folders are and how to ask
//! for a file ([`System`]), calls [`run`], and hands over the files the user
//! opens ([`opened`]).

mod canvas;
mod document;
mod kept;
mod page;
mod place;
#[cfg(test)]
mod testing;
mod viewer;

pub use document::{Document, Reader};
pub use viewer::{System, back, opened, run};

#[allow(missing_docs, unreachable_pub, unsafe_code, clippy::all, clippy::todo)]
mod ui {
    slint::include_modules!();
}
