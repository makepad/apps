//! The plate's render mode as the tests drive it: the view bar's Render mode dropdown opens
//! Normal, Sliced and, on Design's plate, Force.

#![allow(dead_code)]

use makepad_test::{Role, Selector, TestApp};

/// Picks `mode` ("Normal", "Sliced" or "Force") from Render mode.
pub fn pick(app: &TestApp, mode: &str) {
    app.locator(Selector::role(Role::Button).name("Render mode")).wait_visible().press();
    app.locator(Selector::role(Role::MenuItem).name(mode)).wait_visible().press();
}
