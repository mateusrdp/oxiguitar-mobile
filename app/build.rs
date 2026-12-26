// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Compiles the window, in the style Android apps use, always dark: the page
//! is what has a light and a dark side.

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("material-dark".into())
        // The names tests press buttons by. Tests don't run on phones.
        .with_debug_info(std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os != "android"));
    slint_build::compile_with_config("ui/app.slint", config).expect("ui/app.slint compiles");
}
