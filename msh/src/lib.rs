//! msh as a library: the shell surface [`app::MshView`], and for a host that
//! links it the module ([`module`]) the window manager seats in a tile. The
//! standalone binary (`src/main.rs`, feature `standalone`) is the same crate
//! with a `Window` around `MshView{}`.

#![forbid(unsafe_code)]

pub use makepad_widgets;

pub mod app;
pub mod drag;
pub mod module;
pub mod prompt;
pub mod providers;
pub mod render;
pub mod scrollback;
pub mod selection;
pub mod session_worker;
pub mod theme;

pub use app::MshView;
pub use module::{MshModule, MSH_MODULE};

use makepad_widgets::*;

/// This crate's widget families. Call after host widget registration and the
/// system stylesheet; do not register `makepad_widgets` again.
pub fn script_mod(vm: &mut ScriptVm) {
    makepad_file_preview::script_mod(vm);
    render::script_mod(vm);
    prompt::script_mod(vm);
    app::script_mod(vm);
}
