// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The sound output: AAudio, through cpal, as OxiGuitar's desktop outputs.
//!
//! It is here, not in a plugin, because cpal asks for Android's Java context,
//! which only the library that Android started has.

use std::any::Any;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, OutputCallbackInfo, StreamConfig};
use oxiguitar_mobile::{Fill, Lost, RATE};

/// Opens the phone's current output, which plays until the stream is dropped.
pub(crate) fn open(mut fill: Fill, lost: Lost) -> Result<Box<dyn Any>, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("This device has no audio output.")?;
    let config = StreamConfig {
        channels: 2,
        // Android converts it where the hardware runs at another.
        sample_rate: RATE,
        buffer_size: BufferSize::Default,
    };
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], info: &OutputCallbackInfo| {
                let times = info.timestamp();
                let delay = times.playback.duration_since(times.callback).as_nanos();
                fill(out, u64::try_from(delay).unwrap_or(0));
            },
            move |e: cpal::Error| match e.kind() {
                // It goes on after these.
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {}
                // Headphones came or went: AAudio ends the stream, and
                // another has to be opened.
                _ => {
                    eprintln!("the audio output stopped: {e}");
                    lost();
                }
            },
            None,
        )
        .map_err(|e| format!("The audio output didn't open: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("The audio output didn't start: {e}"))?;
    Ok(Box::new(stream))
}
