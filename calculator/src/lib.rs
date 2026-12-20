#![forbid(unsafe_code)]

//! calculator as a library: the expression engine, the one root widget, and
//! the module the window manager seats in-process.

pub use makepad_widgets;

pub mod ai;
pub mod math_ir;
pub mod lab_controls;
pub mod lab_shader;
pub mod lab_prog;
pub mod lab_2d;
pub mod lab_3d;
pub mod sound_dsp;
pub mod lab_sound;
pub mod engine;
pub mod model;
pub mod module;
pub mod seed;
pub mod view;

pub use module::{CalculatorModule, CALCULATOR_MODULE};
pub use view::CalculatorView;

use makepad_widgets::*;

pub fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
    lab_controls::script_mod(vm);
    lab_prog::script_mod(vm);
    lab_shader::script_mod(vm);
    lab_2d::script_mod(vm);
    lab_3d::script_mod(vm);
    lab_sound::script_mod(vm);
    view::script_mod(vm)
}
