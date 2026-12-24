#![forbid(unsafe_code)]

//! Makepad Maths: a book of formulas that stays alive while it is read.

pub use makepad_widgets;

#[cfg(feature = "ai")]
pub mod ai;
#[cfg(not(feature = "ai"))]
#[path = "ai_off.rs"]
pub mod ai;
pub mod controls;
pub mod course;
pub mod edit;
pub mod engine;
pub mod figure;
pub mod figure_view;
pub mod kernels;
mod land;
pub mod palette;
pub mod progress;
pub mod showcases;
pub mod steps;
pub mod view;

/// Registers the app's widgets, over the widget library's and the score's.
pub fn script_mod(vm: &mut makepad_widgets::ScriptVm) {
    palette::apply(vm);
    controls::script_mod(vm);
    figure_view::script_mod(vm);
    ai::script_mod(vm);
    view::script_mod(vm);
}
