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
                View{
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
                    // the tabs
                    tabs := View{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5}
                        a11y: {role: "tab_list" label: "About"}
                        tab_about := mod.widgets.FabUnderlineTab{ text: "About" a11y: {label: "About"} }
                        tab_licences := mod.widgets.FabUnderlineTab{ text: "External Resources and Licences" a11y: {label: "External Resources and Licences"} }
                    }
                    mod.widgets.FabHr{}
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
                        width: Fill height: 420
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
                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{x: 0.0 y: 0.5}
                        Filler{}
                        close := mod.widgets.FabButton{ text: "Close" }
                    }
                }
            }
        }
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
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            let modal = self.view.modal(cx, ids!(modal));
            if modal.dismissed(actions) || self.view.button(cx, ids!(modal.close)).clicked(actions) {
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
        if let Some(state) = scope.data.get::<AppState>() {
            if state.ui.about_open != self.shown {
                self.shown = state.ui.about_open;
                let modal = self.view.modal(cx, ids!(modal));
                if self.shown {
                    modal.open(cx);
                } else {
                    modal.close(cx);
                }
            }
            let same = self.tab.as_ref().is_some_and(|(tab, sources, net, tokens)| {
                *tab == state.ui.about_licences && *sources == state.model_sources && *net == state.firmware_net && *tokens == state.firmware_tokens
            });
            if !same {
                self.show(cx, state.ui.about_licences, &state.model_sources, &state.firmware_net, &state.firmware_tokens);
                self.tab = Some((state.ui.about_licences, state.model_sources.clone(), state.firmware_net.clone(), state.firmware_tokens.clone()));
            }
        }
        self.view.draw_walk(cx, scope, walk)
    }
}
