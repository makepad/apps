//! The plate's modes as the tests drive them, in the 3D view's toolbar: its 3D mode group picks
//! Design or Print, and its Render mode dropdown opens Normal, Sliced and, on Design's plate,
//! Force, its value the mode that shows. The bar scrolls sideways when the view is too narrow for
//! it (the tests' window is): its mode groups are at its left end, its dropdowns at its right.

#![allow(dead_code)]

use makepad_test::{Role, Selector, States, TestApp};

/// The Render mode dropdown.
pub fn control() -> Selector {
    Selector::role(Role::Button).name("Render mode")
}

/// The group of Design, Print, Analysis and Product.
pub fn mode_group() -> Selector {
    Selector::role(Role::RadioGroup).name("3D mode")
}

/// The group of Print's own modes: Plate, Test prints, Monitor and Mechanics.
fn print_group() -> Selector {
    Selector::role(Role::RadioGroup).name("Print mode")
}

/// Picks `mode` ("Normal", "Sliced" or "Force") from Render mode, and waits until it shows.
pub fn pick(app: &TestApp, mode: &str) {
    // (Sliced is Print's: Design models, and nothing is sliced there)
    if mode == "Sliced" {
        pick_print(app);
    }
    press_dropdown(app, control());
    app.locator(Selector::role(Role::MenuItem).name(mode)).wait_visible().press();
    wait_shown(app, mode);
}

/// Picks Print from the 3D mode group, and waits until the bar shows Print's own modes. Print
/// already picked stays as it is, its Test prints too.
pub fn pick_print(app: &TestApp) {
    let print = Selector::role(Role::Radio).name("Print");
    reveal_left(app, print.clone());
    app.locator(print.clone()).select();
    app.locator(print.state("selected")).wait_visible();
    app.locator(print_group()).wait_visible();
}

/// Presses a dropdown of the bar's right end, scrolled to.
pub fn press_dropdown(app: &TestApp, selector: Selector) {
    reveal_right(app, selector.clone());
    app.locator(selector).press();
}

/// Waits until `selector`, a control of the bar's left end, is on screen, the bar scrolled there.
pub fn reveal_left(app: &TestApp, selector: Selector) {
    reveal(app, selector, -BAR_END);
}

/// Waits until `selector`, a control of the bar's right end, is on screen, the bar scrolled there.
pub fn reveal_right(app: &TestApp, selector: Selector) {
    reveal(app, selector, BAR_END);
}

/// A wheel's distance past any bar's length: the bar stops at its end.
const BAR_END: f64 = 10_000.0;

fn reveal(app: &TestApp, selector: Selector, dx: f64) {
    app.wait_until(|| {
        if app.locator(selector.clone()).count() > 0 {
            return None;
        }
        // The wheel turns over whichever of these is on screen, at a point of one look at the
        // tree: the bar may scroll or lay out anew before the wheel comes.
        let nodes = app.widget_snapshot().nodes();
        let on_bar = nodes.iter().find(|n| n.visible() && ["3D mode", "Print mode", "Render mode", "View options"].contains(&n.name.as_str()));
        if let Some(n) = on_bar {
            let b = n.node.bounds;
            app.scroll_at((b.x + b.w * 0.5) as f64, (b.y + b.h * 0.5) as f64, dx, 0.0, None);
        }
        Some(format!("waiting for {} in the 3D view's toolbar", selector.as_query()))
    });
}

/// Waits until the render mode is `mode`.
pub fn wait_shown(app: &TestApp, mode: &str) {
    app.wait_until(|| (!shown(app, mode)).then(|| format!("waiting for the render mode {mode}")));
}

/// Waits until the render mode is anything but `mode`.
pub fn wait_not_shown(app: &TestApp, mode: &str) {
    app.wait_until(|| shown(app, mode).then(|| format!("waiting for the render mode to leave {mode}")));
}

/// Whether the render mode is `mode` now, its dropdown in the bar (scrolled out of view or not).
pub fn shown(app: &TestApp, mode: &str) -> bool {
    app.widget_snapshot().nodes().iter().any(|n| n.role == Role::Button && n.name == "Render mode" && n.node.value == mode && !n.node.states.contains(States::HIDDEN))
}
