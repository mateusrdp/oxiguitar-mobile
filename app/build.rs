// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Compiles the window, in the style Android apps use, always dark: the page
//! is what has a light and a dark side.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("material-dark".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("ui/app.slint compiles");
}
