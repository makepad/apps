//! Where the parts of the remote are: the sticks under the thumbs, and the camera between them.
use crate::floor::RemoteFloorWidgetExt;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.RemoteDeckBase = #(RemoteDeck::register_widget(vm))
    mod.widgets.RemoteDeck = set_type_default() do mod.widgets.RemoteDeckBase{width: Fill height: Fill flow: Overlay}
}

/// The pages of the panel. The first is none: the whole room is the camera's.
pub const TABS: [&[LiveId]; 6] = [&[], ids!(page_drive), ids!(page_moods), ids!(page_voice), ids!(page_world), ids!(page_servos)];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Places {
    pub strip: Rect,
    pub estop: Rect,
    pub camera: Rect,
    pub tabs: Rect,
    /// Nothing while no page is open.
    pub panel: Rect,
    pub left: Rect,
    pub right: Rect,
    pub gear: Rect,
    pub head: Rect,
}

impl Places {
    fn parts(&self) -> [(&'static [LiveId], Rect); 9] {
        [(ids!(strip), self.strip), (ids!(estop_box), self.estop), (ids!(camera_box), self.camera), (ids!(tabs_box), self.tabs), (ids!(panel), self.panel),
            (ids!(left_box), self.left), (ids!(right_box), self.right), (ids!(gear_box), self.gear), (ids!(head_box), self.head)]
    }
}

/// How the remote is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold { Landscape, Portrait, Desk }

impl Hold {
    pub fn of(size: Vec2d) -> Self {
        if size.x < size.y * 0.9 { Self::Portrait } else if size.y < 560. { Self::Landscape } else { Self::Desk }
    }
}

const GAP: f64 = 8.;
/// The sticks' tools: one row.
const TOOLS: f64 = 38.;
const TABS_HIGH: f64 = 40.;

fn at(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { pos: dvec2(x.floor(), y.floor()), size: dvec2(w.max(0.).floor(), h.max(0.).floor()) }
}

/// Where everything is in a window of this size.
pub fn arrange(size: Vec2d, is_open: bool) -> Places {
    let Vec2d { x: w, y: h } = size;
    match Hold::of(size) {
        Hold::Landscape => {
            let (bar, estop) = (44., 104.);
            let side = (w * 0.225).clamp(130., 210.);
            let top = bar + GAP;
            let pad = (h - top - TOOLS - 2. * GAP).min(side + 46.);
            let (pad_y, tools_y) = (h - GAP - pad, h - 2. * GAP - pad - TOOLS);
            let (x, wide) = (side + 2. * GAP, w - 2. * side - 4. * GAP);
            let tabs_y = h - GAP - TABS_HIGH;
            let room = tabs_y - GAP - top;
            let panel = if is_open { (room * 0.68).max(140.).min(room) } else { 0. };
            let camera = if is_open { room - panel - GAP } else { room };
            Places {
                strip: at(0., 2., w - estop - GAP, bar - 2.), estop: at(w - estop - GAP, 5., estop, bar - 8.),
                camera: at(x, top, wide, camera), panel: at(x, top + camera + GAP, wide, panel), tabs: at(x, tabs_y, wide, TABS_HIGH),
                left: at(GAP, pad_y, side, pad), right: at(w - GAP - side, pad_y, side, pad),
                gear: at(GAP, tools_y, side, TOOLS), head: at(w - GAP - side, tools_y, side, TOOLS),
            }
        }
        Hold::Portrait => {
            let (bar, estop) = (72., 92.);
            let side = ((w - 3. * GAP) * 0.5).min(260.);
            let pad = (side + 46.).min(h * 0.27);
            let (pad_y, tools_y) = (h - GAP - pad, h - 2. * GAP - pad - TOOLS);
            let tabs_y = tools_y - GAP - TABS_HIGH;
            let (top, wide) = (bar + GAP, w - 2. * GAP);
            let room = tabs_y - GAP - top;
            let camera = if is_open { (wide * 0.6).min(room * 0.48) } else { room };
            Places {
                strip: at(0., 0., w - estop - GAP, bar), estop: at(w - estop - GAP, GAP, estop, bar - 2. * GAP),
                camera: at(GAP, top, wide, camera), panel: at(GAP, top + camera + GAP, wide, if is_open { room - camera - GAP } else { 0. }), tabs: at(GAP, tabs_y, wide, TABS_HIGH),
                left: at(GAP, pad_y, side, pad), right: at(w - GAP - side, pad_y, side, pad),
                gear: at(GAP, tools_y, side, TOOLS), head: at(w - GAP - side, tools_y, side, TOOLS),
            }
        }
        Hold::Desk => {
            let (bar, estop) = (52., 132.);
            let gap = 12.;
            let top = bar + gap;
            let page = if is_open { (w * 0.32).clamp(300., 440.) } else { 0. };
            let wide = w - 2. * gap - if is_open { page + gap } else { 0. };
            let pad = (h * 0.34).clamp(200., 290.);
            let side = (pad - 30.).min((wide - gap) * 0.5);
            let pad_y = h - gap - pad;
            let middle = wide - 2. * (side + gap);
            // The tools one over the other between the sticks if they fit there, else the camera gives them a row.
            let fits = middle >= 200.;
            let (half, full) = ((wide - gap) * 0.5, middle.min(360.));
            let tools_y = if fits { pad_y + (pad - 2. * TOOLS - gap) * 0.5 } else { pad_y - gap - TOOLS };
            let tabs_y = if fits { pad_y } else { tools_y } - gap - TABS_HIGH;
            let tools = |i: f64| if fits { at(gap + (wide - full) * 0.5, tools_y + i * (TOOLS + gap), full, TOOLS) } else { at(gap + i * (half + gap), tools_y, half, TOOLS) };
            Places {
                strip: at(0., 6., w - estop - gap, bar - 6.), estop: at(w - estop - gap, 8., estop, bar - 14.),
                camera: at(gap, top, wide, tabs_y - gap - top), panel: at(w - gap - page, top, page, h - gap - top), tabs: at(gap, tabs_y, wide, TABS_HIGH),
                left: at(gap, pad_y, side, pad), right: at(gap + wide - side, pad_y, side, pad), gear: tools(0.), head: tools(1.),
            }
        }
    }
}

/// Puts its children where [`arrange`] says, and shows the page of the chosen tab.
#[derive(Script, ScriptHook, Widget)]
pub struct RemoteDeck {
    #[deref] view: View,
    #[rust] shown: Option<(Rect, usize)>,
    /// None until the first draw tells how the remote is held.
    #[rust] tab: Option<usize>,
}

impl RemoteDeck {
    fn place(&mut self, cx: &mut Cx, rect: Rect) {
        // A phone held level begins with the camera. Everywhere else there is room for a page.
        let tab = *self.tab.get_or_insert((Hold::of(rect.size) != Hold::Landscape) as usize);
        if self.shown == Some((rect, tab)) { return; }
        self.shown = Some((rect, tab));
        let places = arrange(rect.size, tab > 0);
        for (id, part) in places.parts() {
            let view = self.view.view(cx, id);
            view.set_walk(cx, Walk::fixed(part.size.x, part.size.y).with_abs_pos(rect.pos + part.pos));
            view.set_visible(cx, part.size.x > 0. && part.size.y > 0.);
        }
        for (i, page) in TABS.iter().enumerate().skip(1) { self.view.widget(cx, page).set_visible(cx, i == tab); }
        // The whole map is seen at once.
        let room = places.panel.size;
        self.view.remote_floor(cx, ids!(floor)).set_height(cx, (room.x * 0.7).min(room.y - 20.).max(120.));
        self.view.segmented_control(cx, ids!(tabs)).set_selected(cx, tab);
    }
}

impl Widget for RemoteDeck {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            if let Some(tab) = self.view.segmented_control(cx, ids!(tabs)).selected(actions) {
                self.tab = Some(tab.min(TABS.len() - 1));
                self.view.redraw(cx);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.peek_walk_turtle(walk);
        self.place(cx, rect);
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps_or_leaves_the_window_on_any_screen() {
        for (w, h) in [(844., 390.), (667., 375.), (932., 430.), (390., 844.), (360., 640.), (430., 932.), (1280., 800.), (1024., 768.), (768., 1024.), (1920., 1080.), (900., 600.)] {
            for is_open in [false, true] {
                let size = dvec2(w, h);
                let parts = arrange(size, is_open).parts().map(|(_, rect)| rect);
                for (i, a) in parts.iter().enumerate() {
                    let (far, is_panel) = (a.pos + a.size, i == 4);
                    assert!(a.pos.x >= 0. && a.pos.y >= 0. && far.x <= w && far.y <= h, "{size:?} {is_open} part {i}: {a:?}");
                    assert!(is_panel && !is_open || a.size.x >= 90. && a.size.y >= 34., "{size:?} {is_open} part {i} is too small: {a:?}");
                    for (j, b) in parts.iter().enumerate().skip(i + 1) {
                        let apart = a.size.y == 0. || b.size.y == 0. || b.size.x == 0. || a.size.x == 0. || a.pos.x + a.size.x <= b.pos.x || b.pos.x + b.size.x <= a.pos.x
                            || a.pos.y + a.size.y <= b.pos.y || b.pos.y + b.size.y <= a.pos.y;
                        assert!(apart, "{size:?} {is_open}: {i} {a:?} over {j} {b:?}");
                    }
                }
                let places = arrange(size, is_open);
                assert!(places.left.size.x.min(places.left.size.y) >= 130. && places.left.size == places.right.size, "{size:?}: a thumb needs room: {:?}", places.left);
            }
        }
    }
}
