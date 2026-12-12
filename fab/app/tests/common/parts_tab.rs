//! The Parts outliner is a sidebar choice on a wide plate. In a narrow
//! view Fab moves it into the Plates stack as a transient dock tab.

use makepad_test::{Role, Selector, TestApp};

/// Bring the outliner forward in the layout the user sees.
pub fn open(app: &TestApp) {
    let sidebar = app.locator(Selector::role(Role::Radio).name("Parts"));
    let tab = app.locator(Selector::role(Role::Tab).name("Parts"));
    app.wait_until(|| {
        (sidebar.count() == 0 && tab.count() == 0)
            .then(|| "waiting for the Parts sidebar or dock tab".into())
    });
    let panel = if sidebar.count() != 0 {
        sidebar.select();
        Role::Tree
    } else {
        tab.click();
        Role::TabPanel
    };
    app.locator(Selector::role(panel).name("Parts")).wait_visible();
}
