//! [`LiveFrameStage`] calls [`FrameRenderer::render`] from its draw. Put it
//! before the views, in the window's own pass, with a real size; a host that
//! prefers to call `render` itself does not need it. It is not the
//! scheduler: installs, clocks and acknowledgements run in
//! [`FrameRenderer::tick`], shown or not.

use crate::renderer::FrameRenderer;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.LiveFrameStageBase = #(LiveFrameStage::register_widget(vm))
    mod.widgets.LiveFrameStage = set_type_default() do mod.widgets.LiveFrameStageBase{
        width: 1
        height: 1
    }
}

#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct LiveFrameStage {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,
    #[rust]
    area: Area,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    renderer: Option<FrameRenderer>,
}

impl WidgetNode for LiveFrameStage {
    fn widget_uid(&self) -> WidgetUid {
        self.uid
    }
    fn walk(&mut self, _cx: &mut Cx) -> Walk {
        self.walk
    }
    fn area(&self) -> Area {
        self.area
    }
    fn redraw(&mut self, cx: &mut Cx) {
        self.area.redraw(cx);
    }
}

impl Widget for LiveFrameStage {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if self.next_frame.is_event(event).is_some() && self.renderer.as_ref().is_some_and(FrameRenderer::wants_frame) {
            self.area.redraw(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let _ = cx.walk_turtle_with_area(&mut self.area, walk);
        if let Some(renderer) = &self.renderer {
            // Outside a pass nothing can be encoded; the host's own call to
            // `render` is then the hook.
            let _ = renderer.render(cx);
            if renderer.wants_frame() {
                self.next_frame = cx.new_next_frame();
            }
        }
        DrawStep::done()
    }
}

impl LiveFrameStage {
    pub fn set_renderer(&mut self, cx: &mut Cx, renderer: Option<FrameRenderer>) {
        self.renderer = renderer;
        self.area.redraw(cx);
    }
}

impl LiveFrameStageRef {
    pub fn set_renderer(&self, cx: &mut Cx, renderer: Option<FrameRenderer>) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.set_renderer(cx, renderer);
        }
    }
}
