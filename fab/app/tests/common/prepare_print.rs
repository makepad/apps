//! Print mode's Prepare print as the tests press it: the 3D view's toolbar has the button in its
//! Print mode alone, so any other mode goes there first.

#![allow(dead_code)]

use makepad_test::{Selector, TestApp};

fn button() -> Selector {
    Selector::id("prepare_print")
}

/// Goes to Print mode where the 3D view is in another, and presses Prepare print.
pub fn press(app: &TestApp) {
    if app.locator(button()).try_snapshot().is_err() {
        app.locator(Selector::id("m_print")).wait_visible().press();
    }
    app.locator(button()).wait_visible().press();
}
