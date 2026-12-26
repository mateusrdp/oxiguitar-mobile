// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! Fingers on the window, for every system's crate that hands them over.

use std::cell::Cell;

use i_slint_core::input::{BackendMouseEvent, TouchPhase};
use i_slint_core::items::PointerEventButton;
use i_slint_core::lengths::LogicalPoint;
use i_slint_core::platform::InternalEvent;
use slint::Window;
use slint::platform::WindowEvent;

/// Hands fingers over to Slint.
///
/// Upstream (i-slint-core 1.19.1): when a second finger lands, Slint releases
/// the first, and after a pinch it presses with the finger that is left. Both
/// count as a tap on what is under them. That release also carries the second
/// finger's number, so a press that a `Flickable` holds back for 100 ms stays,
/// and takes the pinch once it goes through. The finger is let go of outside
/// the window just before, which is no tap and ends that press too. On
/// update: see whether Slint's `TouchState` still does either.
#[derive(Debug, Default)]
pub struct Touches {
    /// The fingers that are down, a bit each.
    down: Cell<u32>,
    /// Whether there has been more than one since the first came down.
    many: Cell<bool>,
}

impl Touches {
    /// A finger does something at a place in the window's logical pixels.
    pub fn touch(&self, window: &Window, finger: i32, x: f32, y: f32, phase: TouchPhase) {
        let this = 1 << (finger & 31);
        let others = self.down.get() & !this;
        match phase {
            TouchPhase::Started => {
                // One that is down already never came up: the system lost it,
                // and any others with it.
                let others = if others == self.down.get() { others } else { 0 };
                self.many.set(others != 0);
                self.down.set(others | this);
                if others != 0 {
                    let_go(window, others.trailing_zeros() as i32);
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.down.set(others);
                if others == 0 && self.many.get() {
                    let_go(window, finger);
                }
            }
            TouchPhase::Moved => {}
        }
        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
            id: finger,
            position: LogicalPoint::new(x, y),
            phase,
            event_time: None,
            history: Default::default(),
        }));
    }
}

/// Ends what a finger has pressed, without a tap.
fn let_go(window: &Window, finger: i32) {
    window.dispatch_event(WindowEvent::PointerExited);
    let released = BackendMouseEvent::Released {
        position: LogicalPoint::new(-1.0, -1.0),
        button: PointerEventButton::Left,
        click_count: 0,
        // Slint's own numbers for fingers: 0 is the mouse.
        touch_finger_id: finger + 1,
    };
    window.dispatch_event(WindowEvent::internal(InternalEvent::Mouse(released)));
}
