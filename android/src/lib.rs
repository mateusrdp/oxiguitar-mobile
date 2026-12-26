// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! What Android needs around the app: its entry point and the files that come
//! in the APK (`activity`), a window for Slint (`backend`), and the sound
//! output (`audio`).
//!
//! Why the window has a backend of its own is in docs/design/android.md of
//! the OxiGuitar repository.

#[cfg(target_os = "android")]
#[expect(unsafe_code, reason = "Java calls these by name, and is called back")]
mod activity;
#[cfg(target_os = "android")]
mod audio;
#[cfg(target_os = "android")]
#[expect(unsafe_code, reason = "EGL takes the window's pointer")]
mod backend;
