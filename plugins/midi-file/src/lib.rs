// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! OxiGuitar's released midi-file plugin as a library for the system being built:
//! its `oxp` feature exports what the host looks for, and this crate only
//! gives it the `cdylib` type, which a dependency can't have.

pub use oxiguitar_midi_file_plugin as plugin;
