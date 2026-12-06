//! The popup buttons: the header dropdown (label + SVG chevron,
//! `FabDropdownButton`) and the menu-bar title (`FabMenuButton`, which opens
//! on press and switches on hover). Hover/press lit; the one whose menu is up
//! carries the menu highlight.
//!
//! Pressing one is deliberately opinion-free: it reports
//! `FabUiAction::DropdownClicked` or `MenuBarOpen`. Whoever
//! owns that tag or owner builds the item list and raises the menu, and it keeps one
//! button style behind every menu in the app.
//!
//! The open look is never a per-button toggle. The button mirrors the menu
//! layer's `MenuOpened` / `MenuClosed` broadcast for its `owner`
//! ([`open_after`]), so a menu going down for *any* reason — a pick, Escape,
//! a click outside, another popup opening over it, focus loss — returns the
//! button to idle in the same pass. A `MenuClickAway` landing on this button
//! re-presses it: the press that dismissed a neighbour's menu opens this one
//! on that same click instead of needing a second. (Hover cannot linger
//! either: the layer clears hover tree-wide on every popup transition,
//! because its modal grab is what kept the hover-outs from arriving.)
//!
//! Registered with the control kit (before every panel) so panels can place it.

use crate::ui::popover::{open_after, ui_actions, FabUiAction};
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabDropdownButtonBase = #(FabDropdownButton::register_widget(vm))
    mod.widgets.FabDropdownButton = set_type_default() do mod.widgets.FabDropdownButtonBase{
        width: Fit
        height: theme.prop_row_height
        flow: Right
        // The Fit-height label is centred on its ink. The SDF chevron fills its
        // full-height slot and computes its own pixel-snapped optical centre at
        // every button height, avoiding deferred turtle shifts.
        align: Align{x: 0.0 y: 0.5}
        padding: Inset{left: 6 right: 5 top: 0 bottom: 0}
        spacing: fab.chevron_gap
        cursor: MouseCursor.Hand
        show_bg: true
        tag: @editor_type
        draw_bg +: {
            hover: instance(0.0)
            down: instance(0.0)
            open: instance(0.0)
            focus: instance(0.0)
            disabled: instance(0.0)
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                let fill = vec4(fab.color_button_hover.xyz, fab.color_button_hover.w * (self.hover * 0.85 + self.down * 0.15))
                    .mix(vec4(fab.color_editor_alt.xyz, 0.4), self.disabled)
                sdf.fill(fill)
                return sdf.result
            }
        }
        animator: Animator{
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {hover: 0.0} }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: { draw_bg: {hover: 1.0} }
                }
            }
            down: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {down: 0.0} }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: { draw_bg: {down: 1.0} }
                }
            }
            open: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {open: 0.0} }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: { draw_bg: {open: 1.0} }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {focus: 0.0} }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: { draw_bg: {focus: 1.0} }
                }
            }
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: { draw_bg: {disabled: 0.0} }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {disabled: 1.0} }
                }
            }
        }
        label := mod.widgets.FabLabel{ height: Fit text: "Menu" }
        chevron_slot := View{
            width: fab.chevron_size
            height: Fill
            chevron := View{
                width: Fill
                height: Fill
                show_bg: true
                draw_bg +: {
                    lit: instance(0.0)
                    color_rest: uniform(fab.color_text_muted)
                    color_lit: uniform(fab.color_text_hover)
                    pixel: fn() {
                        let dpi = self.draw_pass.dpi_factor
                        let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                        let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                        let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                        // Pixel-snapped symmetric 45° chevron centred optically on mixed-case UI text.
                        let rx = floor(2.5 * dpi) / dpi
                        let dy_top = floor(rx * 0.5 * dpi) / dpi
                        let dy_bot = rx - dy_top
                        let cx = (floor((self.rect_pos.x + (lo.x + hi.x) * 0.5) * dpi) + 0.5) / dpi - self.rect_pos.x
                        let cy = (floor((self.rect_pos.y + (lo.y + hi.y) * 0.5 + 0.25) * dpi) + 0.5) / dpi - self.rect_pos.y
                        let p0 = vec2(cx - rx, cy - dy_top)
                        let p1 = vec2(cx, cy + dy_bot)
                        let p2 = vec2(cx + rx, cy - dy_top)
                        sdf.move_to(p0.x, p0.y)
                        sdf.line_to(p1.x, p1.y)
                        sdf.line_to(p2.x, p2.y)
                        let col = self.color_rest.mix(self.color_lit, self.lit)
                        sdf.stroke(col, 0.5)
                        return sdf.result
                    }
                }
            }
        }
    }

    // Menu-bar titles open on press and switch while a sibling menu is up.
    mod.widgets.FabMenuButton = mod.widgets.FabDropdownButton{
        menu_bar: true
        align: Align{x: 0.5 y: 0.5}
        padding: Inset{left: 7 right: 7 top: 0 bottom: 0}
        spacing: 0
        chevron_slot +: { visible: false }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabDropdownButton {
    #[deref]
    view: View,
    #[live(live_id!(editor_type))]
    tag: LiveId,
    /// The menu-owner id the host raises this button's menu under. The
    /// button mirrors the layer's `MenuOpened` / `MenuClosed` for it. Hosts
    /// with a fixed menu set it in the DSL (`owner: @fab_vp_mode`);
    /// `FabArea` stamps its per-slot id onto the editor-type buttons.
    #[live(LiveId(0))]
    owner: LiveId,
    #[live]
    menu_bar: bool,
    /// Mirror of "my owner's menu is up" — written only from the broadcast.
    #[rust]
    open: bool,
    /// A menu-bar menu is up, as reported by the layer.
    #[rust]
    bar_open: bool,
    /// The label as last drawn (its accessible name).
    #[rust]
    label_text: String,
    /// Whether the label/chevron is currently lit (`fab.color_text_hover`) for open/hover/down/focus.
    #[rust]
    lit: bool,
}

impl FabDropdownButton {
    fn press(&mut self, cx: &mut Cx, press: Option<Vec2d>) {
        let anchor = self.view.area().rect(cx);
        if self.menu_bar {
            cx.action(FabUiAction::MenuBarOpen { owner: self.owner, anchor, press });
        } else {
            cx.action(FabUiAction::DropdownClicked { tag: self.tag, anchor });
        }
    }

    pub fn set_open(&mut self, cx: &mut Cx, open: bool) {
        self.sync_open(cx, open);
    }

    fn sync_open(&mut self, cx: &mut Cx, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        if open {
            self.view.animator_play(cx, ids!(open.on));
        } else {
            self.view.animator_play(cx, ids!(open.off));
        }
        self.sync_ink(cx);
    }

    fn sync_ink(&mut self, cx: &mut Cx) {
        let want = self.open
            || self.view.animator_in_state(cx, ids!(hover.on))
            || self.view.animator_in_state(cx, ids!(down.on))
            || self.view.animator_in_state(cx, ids!(focus.on))
            || (!self.view.area().is_empty() && cx.has_key_focus(self.view.area()));
        if self.lit == want {
            return;
        }
        self.lit = want;
        let mut lbl = self.view.widget(cx, ids!(label));
        if lbl.borrow::<Label>().is_some() {
            script_apply_eval!(cx, lbl, {
                draw_text +: { color: if #(want) { mod.fab.color_text_hover } else { mod.fab.color_text } }
            });
            lbl.redraw(cx);
        } else {
            let mut word = lbl.widget(cx, ids!(word));
            if word.borrow::<Label>().is_some() {
                script_apply_eval!(cx, word, {
                    draw_text +: { color: if #(want) { mod.fab.color_text_hover } else { mod.fab.color_text } }
                });
                word.redraw(cx);
            }
        }
        let mut chev = self.view.widget(cx, ids!(chevron_slot.chevron));
        if chev.borrow::<View>().is_some() {
            let lit_val: f32 = if want { 1.0 } else { 0.0 };
            script_apply_eval!(cx, chev, {
                draw_bg +: { lit: #(lit_val) }
            });
            chev.redraw(cx);
        }
    }
}

impl Widget for FabDropdownButton {
    /// A button that opens a menu; its name is its label (or its tooltip's
    /// `a11y` label for an icon-only one).
    fn semantics(&self, cx: &Cx, node: &mut a11y_tree::Node) {
        let _ = cx;
        node.role = a11y_tree::Role::Button;
        // The label is what the button shows: its name, unless the instance names the button
        // itself (`a11y: {label: ..}`), and always its value, so a choice button reports its
        // choice ("Render mode" = "Sliced").
        if !self.label_text.is_empty() {
            makepad_platform::a11y::set_string(&mut node.name, &self.label_text);
            makepad_platform::a11y::set_string(&mut node.value, &self.label_text);
        }
        node.states = a11y_tree::States::FOCUSABLE | a11y_tree::States::HAS_POPUP;
        node.states.set(a11y_tree::States::EXPANDED, self.open);
        node.actions = a11y_tree::Actions::PRESS | a11y_tree::Actions::FOCUS | a11y_tree::Actions::SHOW_MENU;
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, _scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        if request.action == Actions::PRESS || request.action == Actions::SHOW_MENU {
            self.press(cx, None);
            return ActionResult::Handled;
        }
        ActionResult::Unhandled
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        self.sync_ink(cx);
        if let Event::MouseMove(e) = event {
            if self.menu_bar && self.bar_open && !self.open && self.view.visible
                && self.view.area().clipped_rect(cx).contains(e.abs)
            {
                self.press(cx, None);
            }
        }
        let Event::Actions(actions) = event else {
            return;
        };
        if let Some(action) = actions.find_widget_action(self.view.widget_uid()) {
            match action.cast::<ViewAction>() {
                ViewAction::FingerDown(e) if self.menu_bar && e.device.is_primary_hit() => {
                    self.press(cx, e.device.is_mouse().then_some(e.abs));
                }
                ViewAction::FingerUp(e) if !self.menu_bar && e.is_over && e.device.is_primary_hit() => {
                    self.press(cx, None);
                }
                _ => {}
            }
        }
        // `was_open` is the state before this pass: a click-away's
        // `MenuClosed` rides the same pass as its `MenuClickAway`, and the
        // press that toggled this button's own menu closed must not also
        // re-open it.
        let was_open = self.open;
        for a in ui_actions(actions) {
            if let FabUiAction::MenuClickAway { at } = a {
                if !was_open
                    && self.view.visible
                    && self.view.area().clipped_rect(cx).contains(*at)
                {
                    self.press(cx, Some(*at));
                }
            }
            match a {
                FabUiAction::MenuOpened { menu_bar, .. } => self.bar_open = *menu_bar,
                FabUiAction::MenuClosed { .. } => self.bar_open = false,
                _ => {}
            }
        }
        if let Some(open) = open_after(ui_actions(actions), self.owner) {
            self.sync_open(cx, open);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let text = self.view.label(cx, ids!(label)).text();
        if text != self.label_text {
            self.label_text = text;
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_button_lights_label_without_blue_fill_when_open() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let (btn, text_rest, text_hot, chev_size) = cx.with_vm(|vm| {
            let entry = makepad_widgets_core::desktop_style::DesktopStyle::Macos.sheet(true);
            makepad_widgets_core::desktop_style::install(
                vm,
                fab_controls::theme::toned(makepad_widgets_core::desktop_style::StyleSheet::load(entry)),
            );
            makepad_widgets_core::script_mod_with(vm, makepad_widgets_core::WindowFamilies::default(), &[
                makepad_widgets_fab::fab_mod,
            ]);
            fab_controls::theme::script_mod(vm);
            crate::ui::script_mod_kit(vm);
            let fab = vm.module(id!(fab));
            let text_rest = Vec4f::script_from_value(vm, vm.value(fab, id!(color_text)));
            let text_hot = Vec4f::script_from_value(vm, vm.value(fab, id!(color_text_hover)));
            let chev_size = f64::script_from_value(vm, vm.value(fab, id!(chevron_size)));
            let val = vm.eval(script! {
                mod.widgets.FabDropdownButton{
                    tag: @test_dd
                    owner: @test_dd
                    label +: { text: "Design" }
                }
            });
            (WidgetRef::script_from_value(vm, val), text_rest, text_hot, chev_size)
        });

        assert_eq!(chev_size, 7.0, "compact dropdown chevron slot width");
        let slot = btn.view(&cx, ids!(chevron_slot));
        assert_eq!(slot.borrow().unwrap().layout.padding.top, 0.0, "chevron slot has no hardcoded vertical padding");
        assert!(btn.view(&cx, ids!(chevron_slot.chevron)).borrow().is_some(), "self-centering chevron view exists");

        let label_color = |cx: &Cx| btn.label(cx, ids!(label)).borrow().unwrap().draw_text.color;
        assert_eq!(text_hot, Vec4f::from_u32(0xffffffff), "dark hover/focus ink is #ffffff");
        assert_ne!(text_rest, text_hot, "resting label is subtly dimmed below #ffffff");
        assert_eq!(label_color(&cx), text_rest, "resting dropdown label uses subtly dimmed color_text");
        assert!(!btn.borrow::<FabDropdownButton>().unwrap().lit);

        btn.borrow_mut::<FabDropdownButton>().unwrap().set_open(&mut cx, true);
        assert_eq!(label_color(&cx), text_hot, "active/open dropdown label brightens to #ffffff");
        assert!(btn.borrow::<FabDropdownButton>().unwrap().lit);

        btn.borrow_mut::<FabDropdownButton>().unwrap().set_open(&mut cx, false);
        assert_eq!(label_color(&cx), text_rest, "closed dropdown label returns to color_text");
        assert!(!btn.borrow::<FabDropdownButton>().unwrap().lit);
    }
}
