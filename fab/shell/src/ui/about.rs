//! Fab's About screen, a modal panel with two tabs: About (Fab's name, version and credits), and
//! External Resources and Licences (every external resource Fab uses: what it takes, from where,
//! under which licence, whether it is on and when it was last used, with the firmware network's
//! projects and tokens before the built-in data: [`crate::model_sources::resources`],
//! [`crate::firmware_net::resource`]). Help › External Resources and Licences… opens it on the
//! second tab.
//!
//! Cost: per draw, the shown tab and the choices compared with the state's (no copy); the texts
//! are set, and the choices copied, only when they differ.

use crate::api::*;
use crate::firmware_net::{FirmwareNet, TokenEntry};
use crate::model_sources::{resources, ModelSources};
use makepad_widgets_core::*;

/// Target height (points) of the scrollable External Resources and Licences tab body.
const LICENCES_PAGE_H: f64 = 420.0;
/// Duration (seconds) of a full height transition when switching tabs.
const ABOUT_TAB_ANIM_S: f64 = 0.26;

/// Fast-launch, silky-settle quartic ease-out curve (`1 - (1 - t)^4`).
fn about_height_ease(t: f64) -> f64 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u * u
}

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    let Wrapped = mod.widgets.FabLabel{ width: Fill height: Fit flow: Right{wrap: true} }
    let Heading = mod.widgets.FabHeaderLabel{ width: Fill height: Fit margin: Inset{top: 6} }

    mod.widgets.FabAboutBase = #(FabAbout::register_widget(vm))
    mod.widgets.FabAbout = set_type_default() do mod.widgets.FabAboutBase{
        width: Fill
        height: Fill
        modal := Modal{
            a11y: {label: "About Fab"}
            content +: {
                width: 600
                height: Fit
                card := View{
                    width: Fill
                    height: Fit
                    flow: Down
                    padding: 14
                    spacing: 8
                    show_bg: true
                    draw_bg +: {
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius_lg)
                            sdf.fill_keep(fab.color_popover)
                            sdf.stroke(fab.color_popover_border, 1.0)
                            return sdf.result
                        }
                    }
                    // the tabs and top-right close button
                    header := View{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5}
                        tabs := View{
                            width: Fit height: Fit flow: Right align: Align{y: 0.5}
                            a11y: {role: "tab_list" label: "About"}
                            tab_about := mod.widgets.FabUnderlineTab{ text: "About" a11y: {label: "About"} }
                            tab_licences := mod.widgets.FabUnderlineTab{ text: "External Resources and Licences" a11y: {label: "External Resources and Licences"} }
                        }
                        Filler{}
                        close := mod.widgets.FabIconButton{
                            width: 24 height: 22
                            a11y: {label: "Close about dialog"}
                            draw_icon +: {color: fab.color_text_dim svg: crate_resource("self://resources/icons/close.svg")}
                        }
                    }
                    mod.widgets.FabHr{}
                    // Clipping body container whose height animates smoothly when switching tabs.
                    pages := View{
                        width: Fill
                        height: Fit
                        flow: Down
                        clip_x: true
                        clip_y: true
                        // Fab, its version and its credits
                        about_page := View{
                            width: Fill height: Fit flow: Down spacing: 8
                            mod.widgets.FabTitleLabel{ text: "Fab" }
                            mod.widgets.FabLabelMuted{ text: #(env!("CARGO_PKG_VERSION")) }
                            mod.widgets.FabLabel{ text: "The 3D modeler and slicer for printing." }
                            Wrapped{ text: "Exact geometry: derived from solidcore (Apache-2.0), a Rust port of NVIDIA SMLib; see CREDITS.md." }
                            Wrapped{ text: "Organic routing: ported from TiNRS Psychedelic Router 0.1.0 by Stijn Kuipers (MIT); see CREDITS.md." }
                            mod.widgets.FabLabel{ text: "Made with Makepad." }
                        }
                        // every external resource, scrolling within the panel
                        licences_page := mod.widgets.FabScroll{
                            visible: false
                            width: Fill height: Fill
                            View{
                                width: Fill height: Fit flow: Down spacing: 4 padding: Inset{right: 8}
                                r0 := Heading{ text: "" }
                                r0_text := Wrapped{ text: "" }
                                r1 := Heading{ text: "" }
                                r1_text := Wrapped{ text: "" }
                                r2 := Heading{ text: "" }
                                r2_text := Wrapped{ text: "" }
                                r3 := Heading{ text: "" }
                                r3_text := Wrapped{ text: "" }
                                r4 := Heading{ text: "" }
                                r4_text := Wrapped{ text: "" }
                                r5 := Heading{ text: "" }
                                r5_text := Wrapped{ text: "" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct AboutHeightAnim {
    /// Cached natural height of `about_page` once measured on draw.
    about_h: Option<f64>,
    /// Which tab this transition is settling onto (`false` = About, `true` = Licences).
    target_licences: bool,
    active: bool,
    /// Waiting one draw pass to measure `about_page` before starting the shrink transition.
    await_about_h: bool,
    from_h: f64,
    to_h: f64,
    current_h: f64,
    progress: f64,
    duration: f64,
    last: Option<f64>,
    frame: NextFrame,
}

impl AboutHeightAnim {
    fn snap(&mut self, cx: &mut Cx, view: &View, licences: bool) {
        self.target_licences = licences;
        self.active = false;
        self.await_about_h = false;
        self.progress = 1.0;
        self.last = None;
        self.frame = NextFrame::default();
        if licences {
            self.from_h = LICENCES_PAGE_H;
            self.to_h = LICENCES_PAGE_H;
            self.current_h = LICENCES_PAGE_H;
        } else if let Some(h) = self.about_h {
            self.from_h = h;
            self.to_h = h;
            self.current_h = h;
        }
        self.apply(cx, view);
    }

    fn transition(&mut self, cx: &mut Cx, view: &View, licences: bool) {
        let measured_pages = view.view(cx, ids!(modal.content.card.pages)).area().rect(cx).size.y;
        let from = if self.current_h > 1.0 {
            self.current_h
        } else if measured_pages > 1.0 {
            measured_pages
        } else if licences {
            self.about_h.unwrap_or(180.0)
        } else {
            LICENCES_PAGE_H
        };
        self.target_licences = licences;
        self.last = None;

        if !licences && self.about_h.is_none() {
            // Opened directly on External Resources and Licences: hold current height for one
            // draw pass so `about_page` lays out at its true natural height before easing down.
            self.from_h = from;
            self.to_h = from;
            self.current_h = from;
            self.active = false;
            self.await_about_h = true;
            self.progress = 0.0;
            self.frame = NextFrame::default();
            self.apply(cx, view);
            return;
        }

        let to = if licences { LICENCES_PAGE_H } else { self.about_h.unwrap() };
        self.start(cx, view, from, to);
    }

    fn start(&mut self, cx: &mut Cx, view: &View, from: f64, to: f64) {
        self.await_about_h = false;
        self.from_h = from;
        self.to_h = to;
        self.current_h = from;
        self.last = None;
        let delta = (to - from).abs();
        if delta <= 0.5 {
            self.current_h = to;
            self.progress = 1.0;
            self.active = false;
            self.frame = NextFrame::default();
            self.apply(cx, view);
            return;
        }
        let full_span = (LICENCES_PAGE_H - self.about_h.unwrap_or(180.0)).abs().max(40.0);
        let span_frac = (delta / full_span).clamp(0.45, 1.0);
        self.duration = ABOUT_TAB_ANIM_S * span_frac;
        self.progress = 0.0;
        self.active = true;
        self.apply(cx, view);
        self.frame = cx.new_next_frame();
    }

    fn tick(&mut self, cx: &mut Cx, view: &View, time: f64) {
        if !self.active {
            self.frame = NextFrame::default();
            self.last = None;
            return;
        }
        let dt = self.last.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.05));
        self.last = Some(time);
        let dur = self.duration.max(1e-3);
        self.progress = (self.progress + dt / dur).min(1.0);
        let eased = about_height_ease(self.progress);
        self.current_h = self.from_h + (self.to_h - self.from_h) * eased;
        if self.progress >= 1.0 - 1e-4 {
            self.progress = 1.0;
            self.current_h = self.to_h;
            self.active = false;
            self.last = None;
            self.frame = NextFrame::default();
        } else {
            self.frame = cx.new_next_frame();
        }
        self.apply(cx, view);
    }

    fn apply(&self, cx: &mut Cx, view: &View) {
        let pages = view.view(cx, ids!(modal.content.card.pages));
        let next_h = if self.active || self.await_about_h {
            Size::Fixed(self.current_h.max(1.0))
        } else if self.target_licences {
            Size::Fixed(LICENCES_PAGE_H)
        } else {
            Size::fit()
        };
        if let Some(mut inner) = pages.borrow_mut() {
            inner.walk.height = next_h;
        }
        pages.redraw(cx);
        view.modal(cx, ids!(modal)).redraw(cx);
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabAbout {
    #[deref]
    view: View,
    #[rust]
    shown: bool,
    /// The tab shown and the choices the licences' texts were made from.
    #[rust]
    tab: Option<(bool, ModelSources, FirmwareNet, Result<Vec<TokenEntry>, String>)>,
    #[rust]
    height_anim: AboutHeightAnim,
}

impl FabAbout {
    fn show(&mut self, cx: &mut Cx, licences: bool, sources: &ModelSources, net: &FirmwareNet, tokens: &Result<Vec<TokenEntry>, String>) {
        self.view.widget(cx, ids!(about_page)).set_visible(cx, !licences);
        self.view.widget(cx, ids!(licences_page)).set_visible(cx, licences);
        self.view.radio_button(cx, ids!(tab_about)).set_active(cx, !licences, Animate::No);
        self.view.radio_button(cx, ids!(tab_licences)).set_active(cx, licences, Animate::No);
        let mut rows = resources(sources);
        rows.insert(rows.len() - 1, crate::firmware_net::resource(net, tokens));
        for (i, (title, text)) in [(ids!(r0), ids!(r0_text)), (ids!(r1), ids!(r1_text)),
            (ids!(r2), ids!(r2_text)), (ids!(r3), ids!(r3_text)), (ids!(r4), ids!(r4_text)),
            (ids!(r5), ids!(r5_text))]
            .into_iter().enumerate()
        {
            let row = rows.get(i);
            self.view.label(cx, title).set_text(cx, row.map_or("", |r| r.title.as_str()));
            self.view.label(cx, text).set_text(cx, &row.map_or(String::new(), |r| r.lines.join("\n")));
        }
    }
}

impl Widget for FabAbout {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Some(ne) = self.height_anim.frame.is_event(event) {
            self.height_anim.tick(cx, &self.view, ne.time);
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            let modal = self.view.modal(cx, ids!(modal));
            if modal.dismissed(actions) || self.view.button(cx, ids!(modal.header.close)).clicked(actions) {
                cx.action(ShellAction::ShowAbout(false));
            }
            if self.view.radio_button(cx, ids!(tab_about)).clicked(actions) {
                cx.action(ShellAction::AboutTab(false));
            }
            if self.view.radio_button(cx, ids!(tab_licences)).clicked(actions) {
                cx.action(ShellAction::AboutTab(true));
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let mut active_licences = false;
        let mut is_open = self.shown;
        if let Some(state) = scope.data.get::<AppState>() {
            let was_open = self.shown;
            is_open = state.ui.about_open;
            active_licences = state.ui.about_licences;
            if is_open != self.shown {
                self.shown = is_open;
                let modal = self.view.modal(cx, ids!(modal));
                if self.shown {
                    self.height_anim.snap(cx, &self.view, active_licences);
                    modal.open(cx);
                } else {
                    self.height_anim.active = false;
                    self.height_anim.await_about_h = false;
                    self.height_anim.frame = NextFrame::default();
                    modal.close(cx);
                }
            }
            let prev_tab = self.tab.as_ref().map(|(tab, ..)| *tab);
            let same = self.tab.as_ref().is_some_and(|(tab, sources, net, tokens)| {
                *tab == active_licences && *sources == state.model_sources && *net == state.firmware_net && *tokens == state.firmware_tokens
            });
            if !same {
                self.show(cx, active_licences, &state.model_sources, &state.firmware_net, &state.firmware_tokens);
                self.tab = Some((active_licences, state.model_sources.clone(), state.firmware_net.clone(), state.firmware_tokens.clone()));
                if is_open {
                    if was_open && prev_tab.is_some_and(|p| p != active_licences) {
                        self.height_anim.transition(cx, &self.view, active_licences);
                    } else {
                        self.height_anim.snap(cx, &self.view, active_licences);
                    }
                }
            }
        }
        let step = self.view.draw_walk(cx, scope, walk);
        if is_open && !active_licences {
            let measured = self.view.view(cx, ids!(modal.content.card.pages.about_page)).area().rect(cx).size.y;
            if measured > 1.0 {
                self.height_anim.about_h = Some(measured);
                if self.height_anim.await_about_h {
                    let from = self.height_anim.from_h;
                    self.height_anim.start(cx, &self.view, from, measured);
                } else if !self.height_anim.active {
                    self.height_anim.current_h = measured;
                }
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::shell::tests::PartTest;

    struct ModalTarget {
        pass: DrawPass,
        list: DrawList2d,
        overlay: Overlay,
    }

    impl ModalTarget {
        fn new(cx: &mut Cx) -> Self {
            Self {
                pass: DrawPass::new(cx),
                list: DrawList2d::new(cx),
                overlay: cx.with_vm(|vm| Overlay::script_new(vm)),
            }
        }

        fn draw(&mut self, test: &mut PartTest) {
            use makepad_draw::cx_draw::CxDraw;
            let size = dvec2(900.0, 700.0);
            let cx = &mut test.cx;
            self.pass.set_size(cx, size);
            cx.redraw_all();
            let event = std::mem::take(&mut cx.new_draw_event);
            let mut draw = CxDraw::new(cx, &event);
            let mut frame = Cx2d::new(&mut draw);
            frame.begin_pass(&self.pass, Some(1.0));
            self.list.begin_always(&mut frame);
            self.overlay.begin(&mut frame);
            frame.begin_root_turtle(size, Layout::flow_down());
            test.root.draw_all(&mut frame, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            frame.end_pass_sized_turtle();
            self.overlay.end(&mut frame);
            self.list.end(&mut frame);
            frame.end_pass(&self.pass);
        }
    }

    #[test]
    fn about_dialog_uses_top_right_x_close_and_eases_height_across_tab_switches() {
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabAbout{} });
            WidgetRef::script_from_value(vm, value)
        });
        let mut target = ModalTarget::new(&mut test.cx);
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::ShowAbout(true));
        }
        target.draw(&mut test);

        // 1. Top-right X button lives on the header row aligned with the tabs (no bottom Close text button).
        let card = test.root.view(&test.cx, ids!(modal.content.card));
        let header = test.root.view(&test.cx, ids!(modal.content.card.header));
        let tabs = header.view(&test.cx, ids!(tabs));
        let close = header.button(&test.cx, ids!(close));
        let card_rect = card.area().rect(&test.cx);
        let tabs_rect = tabs.area().rect(&test.cx);
        let close_rect = close.area().rect(&test.cx);
        assert!(close_rect.size.x > 0.0 && close_rect.size.y > 0.0, "top-right X close button laid out: {close_rect:?}");
        assert!(close.text().is_empty(), "close button is an icon-only X button, not a 'Close' text button");
        assert!(
            close_rect.pos.x > tabs_rect.pos.x + tabs_rect.size.x
                && close_rect.pos.x + close_rect.size.x <= card_rect.pos.x + card_rect.size.x
                && (close_rect.pos.y - tabs_rect.pos.y).abs() < 6.0,
            "close X button sits at top-right of the dialog header: close={close_rect:?} tabs={tabs_rect:?} card={card_rect:?}"
        );

        let about_h = test.root.view(&test.cx, ids!(modal.content.card.pages.about_page)).area().rect(&test.cx).size.y;
        assert!(about_h > 40.0 && about_h < LICENCES_PAGE_H - 50.0, "about page is shorter than licences: {about_h}");

        let run_anim = |test: &mut PartTest, target: &mut ModalTarget, mut t: f64| -> (Vec<f64>, f64) {
            let mut heights = Vec::new();
            for _ in 0..40 {
                let frame = test.root.borrow::<FabAbout>().unwrap().height_anim.frame;
                if frame == NextFrame::default() {
                    break;
                }
                t += 0.02;
                let mut set = std::collections::HashSet::new();
                set.insert(frame);
                let ev = Event::NextFrame(NextFrameEvent { set, time: t, frame: 1 });
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                target.draw(test);
                let h = test.root.view(&test.cx, ids!(modal.content.card.pages)).area().rect(&test.cx).size.y;
                heights.push(h);
            }
            (heights, t)
        };

        // 2. Switching to External Resources and Licences smoothly eases height upward from about_h -> 420.
        test.state.borrow_mut().apply_core(&ShellAction::AboutTab(true));
        target.draw(&mut test);
        let start_h = test.root.view(&test.cx, ids!(modal.content.card.pages)).area().rect(&test.cx).size.y;
        assert!((start_h - about_h).abs() < 1.0, "no single-frame jump on tab switch: start={start_h} about={about_h}");
        let (grow, t1) = run_anim(&mut test, &mut target, 1.0);
        assert!(grow.len() >= 5, "height grows smoothly across multiple frames: {grow:?}");
        assert!(grow.windows(2).all(|w| w[1] >= w[0] - 1e-6), "growing height is monotonic: {grow:?}");
        let mid_frac = (grow[grow.len() / 2] - about_h) / (LICENCES_PAGE_H - about_h);
        assert!(mid_frac > 0.75, "quartic ease-out covers >75% of travel by midpoint (non-linear): frac={mid_frac:.2}, grow={grow:?}");
        assert!((*grow.last().unwrap() - LICENCES_PAGE_H).abs() < 0.5, "settles cleanly at licences height: {:?}", grow.last());

        // 3. Switching back to About smoothly eases height downward from 420 -> about_h.
        test.state.borrow_mut().apply_core(&ShellAction::AboutTab(false));
        target.draw(&mut test);
        let (shrink, _t2) = run_anim(&mut test, &mut target, t1 + 0.05);
        assert!(shrink.len() >= 5, "height shrinks smoothly across multiple frames: {shrink:?}");
        assert!(shrink.windows(2).all(|w| w[1] <= w[0] + 1e-6), "shrinking height is monotonic: {shrink:?}");
        let shrink_mid_frac = (LICENCES_PAGE_H - shrink[shrink.len() / 2]) / (LICENCES_PAGE_H - about_h);
        assert!(shrink_mid_frac > 0.75, "shrink uses quartic ease-out: frac={shrink_mid_frac:.2}, shrink={shrink:?}");
        assert!((*shrink.last().unwrap() - about_h).abs() < 1.0, "settles cleanly back to natural about height: {:?}", shrink.last());

        // 4. Clicking the top-right X button emits ShellAction::ShowAbout(false).
        let pos = close.area().rect(&test.cx).pos + close.area().rect(&test.cx).size * 0.5;
        let mut closed = false;
        for ev in [
            Event::MouseDown(MouseDownEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), handled: Default::default(), time: 5.0 }),
            Event::MouseUp(MouseUpEvent { abs: pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: Default::default(), time: 5.01 }),
        ] {
            let actions = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            if !actions.is_empty() {
                let follow = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(actions);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                if follow.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::ShowAbout(false)))) {
                    closed = true;
                }
            }
        }
        assert!(closed, "clicking top-right X button closes the About dialog");

        // 5. Opening directly on External Resources and Licences (about_h uncached) and switching
        //    to About measures about_page without jumping and smoothly eases down from 420 -> about_h.
        let mut direct = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabAbout{} });
            WidgetRef::script_from_value(vm, value)
        });
        let mut direct_target = ModalTarget::new(&mut direct.cx);
        direct.state.borrow_mut().apply_core(&ShellAction::ShowModelSources(Some(SourcesPage::Licences)));
        direct_target.draw(&mut direct);
        let initial_h = direct.root.view(&direct.cx, ids!(modal.content.card.pages)).area().rect(&direct.cx).size.y;
        assert!((initial_h - LICENCES_PAGE_H).abs() < 1.0, "opens directly at licences height: {initial_h}");
        direct.state.borrow_mut().apply_core(&ShellAction::AboutTab(false));
        direct_target.draw(&mut direct);
        let held_h = direct.root.view(&direct.cx, ids!(modal.content.card.pages)).area().rect(&direct.cx).size.y;
        assert!((held_h - LICENCES_PAGE_H).abs() < 1.0, "holds licences height during measure frame (zero jump): {held_h}");
        let (direct_shrink, _) = run_anim(&mut direct, &mut direct_target, 2.0);
        assert!(direct_shrink.len() >= 5, "animates smoothly down after measuring about_page: {direct_shrink:?}");
        assert!(direct_shrink.windows(2).all(|w| w[1] <= w[0] + 1e-6));
        assert!((*direct_shrink.last().unwrap() - about_h).abs() < 1.0, "settles at measured about height: {:?}", direct_shrink.last());
    }
}
