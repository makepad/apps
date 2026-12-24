//! Stands in for the tutor in a build without the chat, as in the browser.

use crate::view::BookView;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.TutorView = View{width: Fill height: Fill}
}

pub const HERE: bool = false;

#[derive(Default)]
pub struct Tutor;

impl Tutor {
    pub fn is_typing(&self, _cx: &mut Cx, _view: &View) -> bool {
        false
    }

    pub fn still(&mut self) {}

    pub fn handle_actions(&mut self, _cx: &mut Cx, _view: &View, _actions: &Actions) {}

    pub fn handle_event(&mut self, _cx: &mut Cx, _book: &mut BookView, _event: &Event) {}
}
