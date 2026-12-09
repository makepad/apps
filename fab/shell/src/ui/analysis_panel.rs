//! Consolidated Analysis editor: **Slice**, **Strength**, **Force**, and **Mechanics** organized
//! into foldable `PropSection` accordions under one scrollable panel with shared search/filtering.
//!
//! Each top-level section reuses the existing domain state (`AppState::print`, `AppState::ui.strength`,
//! `AppState::force`, `AppState::mech`) and emits the exact same actions (`PrintAction`,
//! `StrengthAction`, `ForceAction`, `MechAction`, `PartAction`).

use crate::api::*;
use crate::print::panel::{export_failure, export_line, slice_status};
use crate::print::{ColorBy, PrintAction, PrintState, SliceStatus};
use crate::ui::busy::FabBusyLineWidgetRefExt;
use crate::ui::editors::Editor;
use crate::ui::force::{magnify, round_factor, FLOOR_ROWS, REFINE_TIP, START_HUB_TIP, STAT_ROWS};
use crate::ui::mechanics::{check_line, joint_lines, CHECK_TIP};
use crate::ui::popover::{dropdown_clicked, menu_picked, open_menu, MenuItem, MenuPlace};
use crate::ui::shell::ShowPanel;
use crate::ui::slice_panel::fixable_object;
use crate::ui::strength::StrengthAction;
use fab_printability::SurfaceOverlay;
use makepad_widgets_core::*;

const COLOR_MENU: LiveId = live_id!(fab_analysis_slice_color);
const STUDY_AS_MENU: LiveId = live_id!(fab_analysis_force_study_as);

const STATS: [&[LiveId]; STAT_ROWS] = [ids!(r0), ids!(r1), ids!(r2), ids!(r3), ids!(r4), ids!(r5), ids!(r6)];
const FLOOR: [&[LiveId]; FLOOR_ROWS] = [ids!(q0), ids!(q1), ids!(q2), ids!(q3), ids!(q4)];

/// Which top-level accordion section of the Analysis editor to focus/unfold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalysisSection {
    Slice,
    Strength,
    Force,
    Mechanics,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    use mod.widgets.*

    // A nested accordion inside one of Analysis's top-level sections: indented 10 px on the left,
    // aligned on the right with the enclosing section's header and grip, and spaced by the
    // standard 4 px section gap.
    let Sub = PropSection{
        margin: Inset{top: theme.prop_section_gap * 2.0}
        header +: {hdr +: {
            margin: Inset{left: 10.0}
            padding: Inset{left: theme.prop_label_gap right: theme.prop_pad}
        }}
        body +: {
            flow: Down
            spacing: 6
            padding: Inset{left: 10.0 top: 6 bottom: 8}
        }
    }

    // A third-level nested accordion (e.g. Legend's Feature and Material parts).
    let Sub2 = PropSection{
        grip: true
        margin: Inset{top: theme.prop_section_gap * 2.0}
        header +: {hdr +: {
            margin: Inset{left: 10.0}
            padding: Inset{left: theme.prop_label_gap right: theme.prop_pad}
        }}
        body: View{
            width: Fill height: Fit flow: Down
            padding: Inset{left: 10.0 top: 4 bottom: 6}
        }
    }

    let Seg = mod.widgets.FabSegmentTab{ height: 22 padding: Inset{left: 10 right: 10 top: 0 bottom: 0} }
    let Segs = mod.widgets.FabButtonGroup{
        width: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
        height: Fit
        flow: Right{wrap: true}
        spacing: 2
        wrap_spacing: 2
    }
    let Wrapped = mod.widgets.FabLabel{ width: Fill height: Fit flow: Right{wrap: true} text: "" }
    let StatRow = View{
        width: Fill height: Fit flow: Right spacing: theme.prop_label_gap visible: false
        stat := mod.widgets.FabLabelDim{ width: Fill{weight: 0 basis: "42%" max: theme.prop_label_width} height: Fit align: Align{x: 1.0} flow: Right text: "" }
        value := Wrapped{}
    }
    let Num = ValueInput{ width: Fill height: Fill min_height: 0 min: 0.0 max: 0.0 step: 1.0 precision: 2 }

    mod.widgets.FabAnalysisPanelBase = #(FabAnalysisPanel::register_widget(vm))
    mod.widgets.FabAnalysisPanel = set_type_default() do mod.widgets.FabAnalysisPanelBase{
        width: Fill
        height: Fill
        flow: Down
        show_bg: true
        draw_bg +: { color: fab.color_editor }
        editor_bar := mod.widgets.FabEditorBar{
            search := mod.widgets.FabSearch{width: Fill{min: 80} row +: {input +: {empty_text: "Filter"}}}
        }
        body := mod.widgets.FabScroll{
            padding: Inset{left: theme.prop_pad right: theme.prop_pad top: #(crate::ui::widgets::PANEL_TOP)}
            a11y: {role: "group" label: "Analysis"}

            // ---------------------------------------------------------------
            // 1. Slice
            // ---------------------------------------------------------------
            slice_slot := View{width: Fill height: Fit
                slice := PropSection{
                    header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/section.svg")}} title +: {text: "Slice"}}}
                    body +: {
                        spacing: 0
                        padding: Inset{left: theme.prop_pad right: theme.prop_pad top: 0 bottom: 6}
                        slice_status := mod.widgets.FabLabelDim{
                            width: Fill text: "" margin: Inset{top: 6 bottom: 2}
                            draw_text +: {
                                error: instance(0.0)
                                get_color: fn() { return fab.color_text_dim.mix(fab.color_error, self.error) }
                            }
                        }
                        slice_display := Sub{
                            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/eye.svg")}} title +: {text: "Display"}}}
                            body +: {
                                shows_row := mod.widgets.FabFieldRow{
                                    height: Fit
                                    name +: {text: "Show"}
                                    shows := mod.widgets.FabButtonGroup{
                                        a11y: {role: "radio_group" label: "Sliced shows"}
                                        mod.widgets.FabTip{ text: "The toolpaths, move by move"
                                            show_paths := mod.widgets.FabSegmentTab{ text: "Toolpaths" }
                                        }
                                        mod.widgets.FabTip{ text: "The parts as they print, layer by layer up to the layer slider"
                                            show_surface := mod.widgets.FabSegmentTab{ text: "Printed surface" }
                                        }
                                    }
                                }
                                colors := mod.widgets.FabFieldRow{
                                    name +: {text: "Colour by"}
                                    color_by := mod.widgets.FabDropdownButton{ tag: @fab_analysis_slice_color owner: @fab_analysis_slice_color label +: { text: "Feature" } }
                                }
                                resin := mod.widgets.FabFieldRow{
                                    visible: false
                                    name +: {text: "Plate"}
                                    mod.widgets.FabTip{ text: "Show the part hanging from the plate, the way it prints; off, upright on it"
                                        hang := mod.widgets.FabCheckBox{ text: "On top" a11y: {label: "Plate on top"} }
                                    }
                                }
                                shading_row := mod.widgets.FabFieldRow{
                                    height: Fit
                                    name +: {text: "Shading"}
                                    shading := mod.widgets.FabButtonGroup{
                                        a11y: {role: "radio_group" label: "Surface shading overlay"}
                                        mod.widgets.FabTip{ text: "No surface shading overlay"
                                            ov_none := mod.widgets.FabSegmentTab{ text: "Off" a11y: {label: "No shading overlay"} }
                                        }
                                        mod.widgets.FabTip{ text: "Shade overhanging faces on the part"
                                            ov_overhangs := mod.widgets.FabSegmentTab{ text: "Overhangs" a11y: {label: "Overhang shading"} }
                                        }
                                        mod.widgets.FabTip{ text: "Shade walls thinner than the extrusion width"
                                            ov_thin_walls := mod.widgets.FabSegmentTab{ text: "Thin walls" a11y: {label: "Thin walls shading"} }
                                        }
                                    }
                                }
                                markers_row := mod.widgets.FabFieldRow{
                                    name +: {text: "Markers"}
                                    mod.widgets.FabTip{ text: "Show printability issue markers on the plate"
                                        markers := mod.widgets.FabCheckBox{ text: "Show issue markers" a11y: {label: "Show issue markers"} }
                                    }
                                }
                            }
                        }
                        slice_compare := Sub{
                            visible: false
                            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/section.svg")}} title +: {text: "Compare"}}}
                            body +: {
                                compare_controls := View{
                                    visible: false width: Fill height: Fit flow: Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                                    compare_box := View{
                                        visible: false width: Fill height: Fit flow: Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                                        compare_modes := mod.widgets.FabButton{ text: "Compare with modes off" a11y: {label: "Compare with modes off"} }
                                        compare_label := mod.widgets.FabLabel{ text: "Modes on" }
                                    }
                                    compare_planar := mod.widgets.FabCheckBox{ visible: false text: "Planar ghost" a11y: {label: "Planar ghost"} }
                                }
                                mode_stats := mod.widgets.FabLabelDim{ visible: false width: Fill text: "" a11y: {label: "Mode comparison"} }
                            }
                        }
                        slice_legend := Sub{
                            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/palette.svg")}} title +: {text: "Legend"}}}
                            body +: {
                                spacing: 0
                                padding: Inset{left: 10.0 top: 0 bottom: 0}
                                legend_parts := View{
                                    width: Fill height: Fit flow: Down
                                    key_box_slot := View{width: Fill height: Fit
                                        key_box := Sub2{
                                            header +: {hdr +: {title +: {text: "Feature"}}}
                                            body +: { legend := mod.widgets.FabSliceLegend{part: 1} }
                                        }
                                    }
                                    material_box_slot := View{width: Fill height: Fit
                                        material_box := Sub2{
                                            header +: {hdr +: {title +: {text: "Material"}}}
                                            body +: { materials := mod.widgets.FabSliceLegend{part: 2} }
                                        }
                                    }
                                }
                            }
                        }
                        slice_printability := Sub{
                            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/printer.svg")}} title +: {text: "Printability"}}}
                            body +: {
                                issues := mod.widgets.FabIssueSummary{ headless: true }
                                fix := mod.widgets.FabButton{ visible: false text: "Make imported part printable" }
                            }
                        }
                        slice_overhangs := Sub{
                            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/supports.svg")}} title +: {text: "Overhangs"}}}
                            body +: {
                                supports := mod.widgets.FabSupportList{ headless: true }
                            }
                        }
                    }
                }
            }

            // ---------------------------------------------------------------
            // 2. Strength
            // ---------------------------------------------------------------
            strength_slot := View{width: Fill height: Fit
                strength := PropSection{
                    header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/warning.svg")}} title +: {text: "Strength"}}}
                    body +: {
                        spacing: 6
                        find_row := View{
                            width: Fill height: Fit flow: Right{wrap: true} spacing: 6
                            align: Align{y: 0.5}
                            min_tip := FabTip{text: "How thin counts as weak. Left empty: 6% of the part's longest side"
                                min_row := View{
                                    width: Fit height: Fit flow: Right spacing: 4
                                    align: Align{y: 0.5}
                                    mod.widgets.FabLabelSmall{text: "Minimum thickness"}
                                    min := mod.widgets.FabInput{width: 44 empty_text: "auto" a11y: {label: "Minimum thickness in millimetres"}}
                                    mod.widgets.FabLabelSmall{text: "mm"}
                                }
                            }
                            find_tip := FabTip{text: "What would break first and which way up helps, from the current slice"
                                find := mod.widgets.FabButton{
                                    text: "Find" a11y: {label: "Find what would break first"}
                                    height: theme.prop_row_height padding: Inset{left: 8 right: 8}
                                }
                            }
                        }
                        goal_row := View{
                            width: Fill height: Fit flow: Right{wrap: true} spacing: 6
                            align: Align{y: 0.5}
                            goal_tip := FabTip{text: "What the way up is chosen for: its limbs lying flat, or the least support"
                                goal_view := View{
                                    width: Fit height: Fit flow: Right spacing: 4
                                    align: Align{y: 0.5}
                                    mod.widgets.FabLabelSmall{text: "Orient for"}
                                    goal := PropDropDown{width: 96 labels: ["Strength" "Least support"] a11y: {label: "Orient for"}}
                                }
                            }
                            max_tip := FabTip{text: "The most a limb is offered a turn at its joint. Past it, it's left alone and says so"
                                max_view := View{
                                    width: Fit height: Fit flow: Right spacing: 4
                                    align: Align{y: 0.5}
                                    mod.widgets.FabLabelSmall{text: "Max angle"}
                                    max_angle := mod.widgets.FabInput{width: 36 empty_text: "15" a11y: {label: "Max angle in degrees"}}
                                    mod.widgets.FabLabelSmall{text: "deg"}
                                }
                            }
                        }
                        strength_note := mod.widgets.FabLabelDim{width: Fill text: ""}
                        strength_after := mod.widgets.FabLabelDim{width: Fill text: ""}
                        strength_list := mod.widgets.FabStrengthList{}
                        apply_row := View{
                            width: Fill height: Fit flow: Right spacing: 6
                            align: Align{y: 0.5}
                            apply_tip := FabTip{text: "Apply the ticked fixes as one undo step; the plate reslices and the list says what they did"
                                apply := mod.widgets.FabButton{
                                    text: "Apply" a11y: {label: "Apply the ticked fixes"}
                                    height: theme.prop_row_height padding: Inset{left: 8 right: 8}
                                }
                            }
                        }
                    }
                }
            }

            // ---------------------------------------------------------------
            // 3. Force
            // ---------------------------------------------------------------
            force_slot := View{width: Fill height: Fit
                force := PropSection{
                    header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/force.svg")}} title +: {text: "Force"}}}
                    body +: {
                        spacing: 6
                        head := View{
                            width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                            part := Wrapped{}
                            mod.widgets.FabTip{ wrap_width: 300. text: "Set in Job › COLOURS: the part's filament comes from its print colour, the tray it is mapped to on the printer, else the process's filament"
                                to_job := mod.widgets.FabIconButton{ a11y: {label: "Set the filament in Job › COLOURS"} draw_icon +: { svg: crate_resource("self://resources/icons/go_to.svg") } }
                            }
                        }
                        busy := mod.widgets.FabBusyLine{}
                        force_status := Wrapped{}
                        study_as_row := View{
                            width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5} visible: false
                            mod.widgets.FabLabelDim{ width: Fit height: Fit text: "Study as" }
                            study_as := mod.widgets.FabDropdownButton{ tag: @fab_analysis_force_study_as owner: @fab_analysis_force_study_as label +: { text: "Pick one" } }
                        }
                        r0 := StatRow{} r1 := StatRow{} r2 := StatRow{} r3 := StatRow{} r4 := StatRow{} r5 := StatRow{} r6 := StatRow{}
                        force_subs := View{
                            width: Fill height: Fit flow: Down spacing: 0
                            force_display := Sub{
                                header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/eye.svg")}} title +: {text: "Display"}}}
                                body +: {
                                    fields := Segs{ f_vm := Seg{ text: "Von Mises" } f_p1 := Seg{ text: "Principal" } f_sf := Seg{ text: "Safety factor" } f_u := Seg{ text: "Displacement" } }
                                    deform_row := View{
                                        width: Fill height: 22 flow: Right spacing: 8 align: Align{y: 0.5}
                                        mod.widgets.FabLabelDim{ width: Fit height: Fit text: "Deformed" }
                                        deform := Num{ min: 0.0 max: 1.0 step: 0.05 precision: 2 show_fill: true }
                                        deform_note := mod.widgets.FabLabelDim{ width: 90 height: Fit text: "" }
                                    }
                                }
                            }
                            force_floor := Sub{
                                header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/layers.svg")}} title +: {text: "Infill floor"}}}
                                body +: {
                                    floor_actions := View{
                                        width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                                        mod.widgets.FabTip{ wrap_width: 300. text: "How sparse the infill can go: the density where the safety factor falls to 1 (it breaks) and to 2, and other wall loop counts, on the study's samples"
                                            find_floor := mod.widgets.FabButton{ text: "Find" height: 22 a11y: {label: "Find the infill floor"} }
                                        }
                                    }
                                    floor_status := Wrapped{}
                                    q0 := StatRow{} q1 := StatRow{} q2 := StatRow{} q3 := StatRow{} q4 := StatRow{}
                                }
                            }
                            force_options := Sub{
                                header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/gear.svg")}} title +: {text: "Options"}}}
                                body +: {
                                    solid := mod.widgets.FabCheckBox{ text: "Solid plastic: no walls, infill or layers, as moulded" }
                                }
                            }
                        }
                    }
                }
            }

            // ---------------------------------------------------------------
            // 4. Mechanics
            // ---------------------------------------------------------------
            mechanics_slot := View{width: Fill height: Fit
                mechanics := PropSection{
                    header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/grab.svg")}} title +: {text: "Mechanics"}}}
                    body +: {
                        spacing: 6
                        mech_status := mod.widgets.FabLabelDim{ width: Fill height: Fit flow: Right{wrap: true} text: "" }
                        verdict := mod.widgets.FabLabel{ width: Fill height: Fit flow: Right{wrap: true} text: "" }
                        joints := mod.widgets.FabLabel{ width: Fill height: Fit flow: Right{wrap: true} text: "" }
                        mech_subs := View{
                            width: Fill height: Fit flow: Down spacing: 0
                            mech_motors := Sub{
                                visible: false
                                header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/gear.svg")}} title +: {text: "Motors"}}}
                                body +: {
                                    motors := mod.widgets.FabMechMotors{}
                                }
                            }
                            mech_check := Sub{
                                visible: false
                                header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/check.svg")}} title +: {text: "Joint check"}}}
                                body +: {
                                    check := mod.widgets.FabBusyLine{}
                                    check_rows := mod.widgets.FabLabel{ width: Fill height: Fit flow: Right{wrap: true} text: "" }
                                }
                            }
                        }
                        pieces := mod.widgets.FabSupportPieces{}
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabAnalysisPanel {
    #[deref]
    view: View,
    #[rust]
    initialized: bool,
    #[rust]
    pending_open: Option<AnalysisSection>,
    #[rust]
    slice_synced: Option<(Option<u64>, Option<u64>, bool, bool)>,
    #[rust]
    status_synced: Option<(u64, bool)>,
    #[rust]
    last_modes: (bool, bool, bool),
}

impl FabAnalysisPanel {
    /// Open one of the four top-level analysis sections (called when entering a mode or opening a
    /// retired analysis editor).
    pub fn open_section(&mut self, cx: &mut Cx, section: AnalysisSection) {
        if !self.initialized {
            self.pending_open = Some(section);
            self.view.redraw(cx);
            return;
        }
        let path = match section {
            AnalysisSection::Slice => ids!(body.slice_slot.slice),
            AnalysisSection::Strength => ids!(body.strength_slot.strength),
            AnalysisSection::Force => ids!(body.force_slot.force),
            AnalysisSection::Mechanics => ids!(body.mechanics_slot.mechanics),
        };
        let w = self.view.widget(cx, path);
        if !w.as_prop_section().is_open(cx) {
            w.as_prop_section().set_is_open(cx, true, Animate::No);
            self.view.redraw(cx);
        }
    }

    fn init_folds(&mut self, cx: &mut Cx, state: &AppState) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        let force_on = state.force_shown();
        let mech_on = state.ui.in_mode(PlateMode::Mechanics);
        let requested = self.pending_open.take();
        let slice_on = requested == Some(AnalysisSection::Slice)
            || state.print.play.active
            || (requested.is_none() && !force_on && !mech_on);
        let strength_on = requested == Some(AnalysisSection::Strength);
        let force_open = requested == Some(AnalysisSection::Force) || force_on;
        let mech_open = requested == Some(AnalysisSection::Mechanics) || mech_on;
        self.view.widget(cx, ids!(body.slice_slot.slice)).as_prop_section().set_is_open(cx, slice_on, Animate::No);
        self.view.widget(cx, ids!(body.strength_slot.strength)).as_prop_section().set_is_open(cx, strength_on, Animate::No);
        self.view.widget(cx, ids!(body.force_slot.force)).as_prop_section().set_is_open(cx, force_open, Animate::No);
        self.view.widget(cx, ids!(body.mechanics_slot.mechanics)).as_prop_section().set_is_open(cx, mech_open, Animate::No);
        // Solid plastic option starts folded unless currently active.
        self.view.widget(cx, ids!(body.force_slot.force.force_subs.force_options))
            .as_prop_section()
            .set_is_open(cx, !state.force.as_printed, Animate::No);
        self.last_modes = (state.print.play.active, force_on, mech_on);
    }

    fn sync_slice_status(&mut self, cx: &mut Cx, p: &PrintState, has: bool) {
        let key = (p.revision, has);
        if self.status_synced == Some(key) {
            return;
        }
        self.status_synced = Some(key);
        let line = if has {
            export_line(p)
        } else {
            Some((slice_status(p).0, matches!(p.status, SliceStatus::Failed(_)) || export_failure(p).is_some()))
        };
        let label = self.view.label(cx, ids!(body.slice_slot.slice.slice_status));
        label.set_visible(cx, line.is_some());
        let (text, error) = line.unwrap_or_default();
        label.set_text(cx, &text);
        if let Some(mut lbl) = label.borrow_mut() {
            lbl.draw_text.set_dyn_instance(cx, live_id!(error), &[if error { 1.0 } else { 0.0 }]);
        };
    }

    fn sync_radios(&self, cx: &mut Cx, host: &ViewRef, ids: &[&[LiveId]], on: Option<usize>) {
        for (i, id) in ids.iter().enumerate() {
            let r = host.radio_button(cx, id);
            if r.active(cx) != (on == Some(i)) {
                r.set_active(cx, on == Some(i), Animate::No);
            }
        }
    }

    fn all_headers(&self, cx: &Cx) -> Vec<WidgetRef> {
        [
            ids!(body.slice_slot.slice) as &[LiveId],
            ids!(body.slice_slot.slice.slice_display),
            ids!(body.slice_slot.slice.slice_compare),
            ids!(body.slice_slot.slice.slice_legend),
            ids!(body.slice_slot.slice.slice_legend.legend_parts.key_box_slot.key_box),
            ids!(body.slice_slot.slice.slice_legend.legend_parts.material_box_slot.material_box),
            ids!(body.slice_slot.slice.slice_printability),
            ids!(body.slice_slot.slice.slice_overhangs),
            ids!(body.strength_slot.strength),
            ids!(body.force_slot.force),
            ids!(body.force_slot.force.force_subs.force_display),
            ids!(body.force_slot.force.force_subs.force_floor),
            ids!(body.force_slot.force.force_subs.force_options),
            ids!(body.mechanics_slot.mechanics),
            ids!(body.mechanics_slot.mechanics.mech_subs.mech_motors),
            ids!(body.mechanics_slot.mechanics.mech_subs.mech_check),
        ]
        .into_iter()
        .map(|path| self.view.widget(cx, path))
        .collect()
    }
}

impl Widget for FabAnalysisPanel {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Analysis");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::Actions(actions) = event {
            if self.view.text_input(cx, ids!(editor_bar.search.row.input)).changed(actions).is_some() {
                self.view.redraw(cx);
            }
        }
        // Drag-reorder top-level analysis sections and nested legend parts.
        if matches!(event, Event::MouseDown(_) | Event::MouseMove(_) | Event::MouseUp(_) | Event::NextFrame(_)) {
            let order: Vec<(LiveId, WidgetRef, WidgetRef)> = [
                (live_id!(slice_slot), live_id!(slice)),
                (live_id!(strength_slot), live_id!(strength)),
                (live_id!(force_slot), live_id!(force)),
                (live_id!(mechanics_slot), live_id!(mechanics)),
            ]
            .into_iter()
            .map(|(slot, id)| (slot, self.view.widget(cx, &[id]), self.view.widget(cx, &[slot])))
            .collect();
            crate::ui::widgets::section_reorder(cx, event, live_id!(analysis_sections), &order, self.view.area());

            let nested: Vec<(LiveId, WidgetRef, WidgetRef)> = [
                (live_id!(key_box_slot), live_id!(key_box)),
                (live_id!(material_box_slot), live_id!(material_box)),
            ]
            .into_iter()
            .map(|(slot, id)| (slot, self.view.widget(cx, &[id]), self.view.widget(cx, &[slot])))
            .collect();
            crate::ui::widgets::section_reorder(cx, event, live_id!(analysis_legend_parts), &nested, self.view.area());
        }
        // Section header hover and swipe-fold across every top-level and nested section.
        if matches!(event, Event::MouseMove(_) | Event::MouseDown(_) | Event::MouseUp(_) | Event::MouseLeave(_) | Event::ClearHover) {
            let sections = self.all_headers(cx);
            crate::ui::widgets::section_headers(cx, event, &sections);
        }

        self.view.handle_event(cx, event, scope);
        let Event::Actions(actions) = event else { return };
        let Some(state) = scope.data.get::<AppState>() else { return };

        // ---- Slice actions ----
        let slice = self.view.widget(cx, ids!(body.slice_slot.slice));
        if let Some(anchor) = dropdown_clicked(actions, COLOR_MENU) {
            let items = ColorBy::ALL.iter().map(|c| MenuItem::new(c.id(), c.label()).checked(*c == state.print.play.color)).collect();
            open_menu(cx, COLOR_MENU, items, anchor, MenuPlace::Below);
        }
        if let Some(id) = menu_picked(actions, COLOR_MENU) {
            if let Some(c) = ColorBy::ALL.iter().find(|c| c.id() == id) {
                cx.action(PrintAction::SetColorBy(*c));
            }
        }
        let shows = slice.view(cx, ids!(slice_display.shows_row.shows));
        if shows.radio_button(cx, ids!(show_paths)).clicked(actions) {
            cx.action(PrintAction::PrintedSurface(false));
        }
        if shows.radio_button(cx, ids!(show_surface)).clicked(actions) {
            cx.action(PrintAction::PrintedSurface(true));
        }
        if slice.button(cx, ids!(slice_compare.compare_controls.compare_box.compare_modes)).clicked(actions) {
            cx.action(PrintAction::Compare(!state.print.showing_b));
        }
        if let Some(on) = slice.check_box(cx, ids!(slice_compare.compare_controls.compare_planar)).changed(actions) {
            cx.action(PrintAction::ComparePlanar(on));
        }
        if let Some(on) = slice.check_box(cx, ids!(slice_display.resin.hang)).changed(actions) {
            cx.action(PrintAction::ResinUpright(!on));
        }
        let shading = slice.view(cx, ids!(slice_display.shading_row.shading));
        for (path, overlay) in [
            (ids!(ov_none), SurfaceOverlay::None),
            (ids!(ov_overhangs), SurfaceOverlay::Overhangs),
            (ids!(ov_thin_walls), SurfaceOverlay::ThinWalls),
        ] {
            if shading.radio_button(cx, path).clicked(actions) {
                cx.action(PrintAction::SurfaceOverlay(overlay));
            }
        }
        if let Some(on) = slice.check_box(cx, ids!(slice_display.markers_row.markers)).changed(actions) {
            cx.action(PrintAction::Markers(on));
        }
        if slice.button(cx, ids!(slice_printability.fix)).clicked(actions) {
            if let Some(object) = fixable_object(state) {
                cx.action(PartAction::MakePrintable { object });
            }
        }

        // ---- Strength actions ----
        if state.ui.on_screen(Editor::Analysis) {
            let strength = self.view.widget(cx, ids!(body.strength_slot.strength));
            if let Some(text) = strength.text_input(cx, ids!(min)).changed(actions) {
                cx.action(StrengthAction::MinThickness(text));
            }
            if let Some(text) = strength.text_input(cx, ids!(max_angle)).changed(actions) {
                cx.action(StrengthAction::MaxAngle(text));
            }
            if let Some(goal) = strength.drop_down(cx, ids!(goal)).changed(actions) {
                cx.action(StrengthAction::Goal(goal));
            }
            if strength.button(cx, ids!(find)).clicked(actions) {
                cx.action(StrengthAction::Find);
            }
            if strength.button(cx, ids!(apply)).clicked(actions) {
                cx.action(StrengthAction::Apply);
            }
        }

        // ---- Force actions ----
        let force = self.view.widget(cx, ids!(body.force_slot.force));
        if force.button(cx, ids!(to_job)).clicked(actions) {
            cx.action(ShowPanel(Editor::Printer));
            cx.action(crate::print::panel::ShowJobTab);
        }
        if let Some(anchor) = dropdown_clicked(actions, STUDY_AS_MENU) {
            let items = state.force.filaments.iter().enumerate().map(|(i, n)| MenuItem::new(LiveId(i as u64 + 1), n)).collect();
            open_menu(cx, STUDY_AS_MENU, items, anchor, MenuPlace::Below);
        }
        if let Some(id) = menu_picked(actions, STUDY_AS_MENU) {
            cx.action(ForceAction::StudyAs(id.0 as usize - 1));
        }
        if let Some(on) = force.check_box(cx, ids!(solid)).changed(actions) {
            cx.action(ForceAction::AsPrinted(!on));
        }
        if let Some(i) = force.radio_button_set(cx, ids_array!(f_vm, f_p1, f_sf, f_u)).selected(cx, actions) {
            cx.action(ForceAction::Field(ForceField::ALL[i]));
        }
        if let Some(d) = force.value_input(cx, ids!(deform)).changed(actions) {
            cx.action(ForceAction::Deform(d));
        }
        if force.button(cx, ids!(find_floor)).clicked(actions) {
            cx.action(ForceAction::FindFloor);
        }
        if force.fab_busy_line(cx, ids!(busy)).acted(actions) {
            let missing = state.force.hub == ForceHub::Missing;
            cx.action(if missing { ForceAction::StartHub } else { ForceAction::Refine });
        }

        // ---- Mechanics actions ----
        let mech = self.view.widget(cx, ids!(body.mechanics_slot.mechanics));
        if mech.fab_busy_line(cx, ids!(check)).acted(actions) {
            cx.action(MechAction::CheckJoints);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let body = self.view.widget(cx, ids!(body));
        crate::ui::widgets::apply_section_order(cx, live_id!(analysis_sections), &body);
        let legend_parts = self.view.widget(cx, ids!(body.slice_slot.slice.slice_legend.legend_parts));
        crate::ui::widgets::apply_section_order(cx, live_id!(analysis_legend_parts), &legend_parts);

        if let Some(state) = scope.data.get::<AppState>() {
            self.init_folds(cx, state);

            // Auto-unfold the relevant section when entering Slice, Force, or Mechanics mode.
            let modes = (state.print.play.active, state.force_shown(), state.ui.in_mode(PlateMode::Mechanics));
            if modes.0 && !self.last_modes.0 {
                self.open_section(cx, AnalysisSection::Slice);
            }
            if modes.1 && !self.last_modes.1 {
                self.open_section(cx, AnalysisSection::Force);
            }
            if modes.2 && !self.last_modes.2 {
                self.open_section(cx, AnalysisSection::Mechanics);
            }
            self.last_modes = modes;

            // ---- Sync Slice ----
            let p = &state.print;
            let slice = self.view.widget(cx, ids!(body.slice_slot.slice));
            let has = p.showing().is_some();
            let key = (p.preview.as_ref().map(|pv| pv.id), p.compare.as_ref().map(|pv| pv.id), p.showing_b, p.play.compare_planar);
            if self.slice_synced != Some(key) {
                self.slice_synced = Some(key);
                let has_planar = p.preview.as_ref().is_some_and(|pv| pv.modes.iter().any(|m| m.mode == 8));
                slice.view(cx, ids!(slice_compare.compare_controls)).set_visible(cx, p.compare.is_some() || has_planar);
                slice.view(cx, ids!(slice_compare.compare_controls.compare_box)).set_visible(cx, p.compare.is_some());
                slice.label(cx, ids!(slice_compare.compare_controls.compare_box.compare_label))
                    .set_text(cx, if p.showing_b { "Modes off" } else { "Modes on" });
                let planar = slice.check_box(cx, ids!(slice_compare.compare_controls.compare_planar));
                planar.set_visible(cx, has_planar);
                planar.set_active(cx, p.play.compare_planar, Animate::No);
                let stats = slice.label(cx, ids!(slice_compare.mode_stats));
                stats.set_visible(cx, !p.mode_stats.is_empty());
                stats.set_text(cx, &p.mode_stats);
                slice.widget(cx, ids!(slice_compare)).set_visible(cx, p.compare.is_some() || has_planar || !p.mode_stats.is_empty());
            }
            let resin = p.resin_shown().is_some();
            slice.view(cx, ids!(slice_display.shows_row)).set_visible(cx, !resin);
            let shows = slice.view(cx, ids!(slice_display.shows_row.shows));
            shows.radio_button(cx, ids!(show_paths)).set_active(cx, !p.finish, Animate::No);
            shows.radio_button(cx, ids!(show_surface)).set_active(cx, p.finish, Animate::No);
            slice.view(cx, ids!(slice_display.colors)).set_visible(cx, !p.finish && !resin);
            slice.view(cx, ids!(slice_display.colors.color_by)).label(cx, ids!(label)).set_text(cx, p.play.color.label());
            slice.view(cx, ids!(slice_display.resin)).set_visible(cx, resin);
            slice.check_box(cx, ids!(slice_display.resin.hang)).set_active(cx, !p.upright, Animate::No);
            let shading = slice.view(cx, ids!(slice_display.shading_row.shading));
            shading.radio_button(cx, ids!(ov_none)).set_active(cx, p.overlay == SurfaceOverlay::None, Animate::No);
            shading.radio_button(cx, ids!(ov_overhangs)).set_active(cx, p.overlay == SurfaceOverlay::Overhangs, Animate::No);
            shading.radio_button(cx, ids!(ov_thin_walls)).set_active(cx, p.overlay == SurfaceOverlay::ThinWalls, Animate::No);
            slice.check_box(cx, ids!(slice_display.markers_row.markers)).set_active(cx, !p.hide_markers, Animate::No);
            let fixable = fixable_object(state).is_some();
            slice.button(cx, ids!(slice_printability.fix)).set_visible(cx, fixable);
            slice.widget(cx, ids!(slice_legend)).set_visible(cx, has);
            let legend_title = match p.overlay {
                SurfaceOverlay::Overhangs if !p.play.active => "Overhang",
                SurfaceOverlay::ThinWalls if !p.play.active => "Thin Walls",
                _ => p.play.color.label(),
            };
            slice.label(cx, ids!(slice_legend.legend_parts.key_box_slot.key_box.hdr.title)).set_text(cx, legend_title);
            slice.widget(cx, ids!(slice_legend.legend_parts.material_box_slot.material_box))
                .set_visible(cx, has && crate::print::timeline::legend_has_materials(state));
            slice.widget(cx, ids!(slice_printability)).set_visible(cx, fixable || crate::print::timeline::issues_shown(p));
            slice.widget(cx, ids!(slice_overhangs)).set_visible(cx, crate::print::support_list::has_lines(p));
            self.sync_slice_status(cx, p, has);

            // ---- Sync Strength ----
            let st_w = self.view.widget(cx, ids!(body.strength_slot.strength));
            let st = &state.ui.strength;
            st_w.widget(cx, ids!(find)).set_disabled(cx, state.plate.parts.is_empty() || st.busy.is_some());
            let said = match st.busy {
                Some(busy) => busy.to_string(),
                None if st.stale => format!("{} The plate has changed: Find again.", st.note),
                None => st.note.clone(),
            };
            st_w.widget(cx, ids!(strength_note)).set_visible(cx, !said.is_empty());
            st_w.label(cx, ids!(strength_note)).set_text(cx, &said);
            let ticked = st.ticked().len();
            st_w.widget(cx, ids!(apply_row)).set_visible(cx, st.rows.iter().any(|r| !r.fixes.is_empty()));
            st_w.widget(cx, ids!(apply)).set_disabled(cx, ticked == 0 || st.busy.is_some() || st.stale);
            st_w.button(cx, ids!(apply)).set_text(cx, &match ticked {
                0 => "Apply".to_string(),
                1 => "Apply 1 fix".to_string(),
                count => format!("Apply {count} fixes"),
            });
            st_w.widget(cx, ids!(strength_after)).set_visible(cx, !st.after.is_empty());
            st_w.label(cx, ids!(strength_after)).set_text(cx, &st.after.join("\n"));
            let min_in = st_w.text_input(cx, ids!(min));
            if min_in.text() != st.min_thickness {
                min_in.set_text(cx, &st.min_thickness);
            }
            let max_in = st_w.text_input(cx, ids!(max_angle));
            if max_in.text() != st.max_angle {
                max_in.set_text(cx, &st.max_angle);
            }
            st_w.drop_down(cx, ids!(goal)).set_selected_item(cx, st.goal);

            // ---- Sync Force ----
            let f_w = self.view.widget(cx, ids!(body.force_slot.force));
            let f = &state.force;
            let named = f.note.is_empty() && !f.part.is_empty();
            let head = match (named, f.material.is_empty()) {
                (false, _) => f.note.clone(),
                (true, true) => f.part.clone(),
                (true, false) => format!("{} · {}", f.part, f.material),
            };
            let part_lbl = f_w.label(cx, ids!(part));
            part_lbl.set_visible(cx, !head.is_empty());
            part_lbl.set_text(cx, &head);
            f_w.widget(cx, ids!(to_job)).set_visible(cx, named && !f.material.is_empty());
            f_w.view(cx, ids!(study_as_row)).set_visible(cx, f.strengthless.is_some());
            let picked = f.study_as.and_then(|i| f.filaments.get(i)).map_or("Pick one", |n| n.as_str());
            f_w.view(cx, ids!(study_as)).label(cx, ids!(label)).set_text(cx, picked);
            f_w.check_box(cx, ids!(solid)).set_active(cx, !f.as_printed, Animate::No);
            if !f.as_printed {
                let opts = f_w.widget(cx, ids!(force_subs.force_options));
                if !opts.as_prop_section().is_open(cx) {
                    opts.as_prop_section().set_is_open(cx, true, Animate::No);
                }
            }
            let fields_host = f_w.view(cx, ids!(force_subs.force_display.fields));
            self.sync_radios(cx, &fields_host, &[ids!(f_vm), ids!(f_p1), ids!(f_sf), ids!(f_u)], ForceField::ALL.iter().position(|x| *x == f.field));
            let (headline, rest) = match &f.refine {
                Some(_) => ("Not converged".to_string(), f.status.as_str()),
                None => (f.headline(), f.status.split_once(": ").map_or("", |(_, rest)| rest)),
            };
            let act = match f.hub {
                ForceHub::Missing => Some("Start AI Hub"),
                ForceHub::Starting => None,
                ForceHub::Answering if f.stopped => Some("Refine"),
                ForceHub::Answering => f.refine.as_deref(),
            };
            let does = match f.hub {
                ForceHub::Missing => Some(START_HUB_TIP),
                _ => f.refine.as_ref().map(|_| REFINE_TIP),
            };
            let mut tip: Vec<String> = does.map(|d| format!("{d}\n")).into_iter().collect();
            tip.extend((!f.print.is_empty()).then(|| f.print.clone()));
            tip.extend(f.how.iter().map(|(k, v)| format!("{k}: {v}")));
            f_w.fab_busy_line(cx, ids!(busy)).set(cx, f.busy, &headline, &tip.join("\n"), act);
            let status_lbl = f_w.label(cx, ids!(force_status));
            status_lbl.set_visible(cx, !rest.is_empty());
            status_lbl.set_text(cx, rest);
            for (rows, ids) in [(&f.stats, &STATS[..]), (&f.floor.rows, &FLOOR[..])] {
                for (i, id) in ids.iter().enumerate() {
                    let row = f_w.view(cx, id);
                    row.set_visible(cx, i < rows.len());
                    if let Some((name, value)) = rows.get(i) {
                        row.label(cx, ids!(stat)).set_text(cx, name);
                        row.label(cx, ids!(value)).set_text(cx, value);
                    }
                }
            }
            f_w.widget(cx, ids!(find_floor)).set_visible(cx, !f.floor.running);
            let floor_lbl = f_w.label(cx, ids!(floor_status));
            floor_lbl.set_visible(cx, !f.floor.status.is_empty());
            floor_lbl.set_text(cx, &f.floor.status);
            let deform_in = f_w.value_input(cx, ids!(deform));
            if !deform_in.is_interacting() && deform_in.value() != f.deform {
                deform_in.set_value(cx, f.deform);
            }
            let note = match f.scene.as_ref().filter(|s| s.answer.is_some()) {
                Some(s) => format!("x{}", round_factor(magnify(s, f.deform))),
                None => String::new(),
            };
            f_w.label(cx, ids!(deform_note)).set_text(cx, &note);

            // ---- Sync Mechanics ----
            let m_w = self.view.widget(cx, ids!(body.mechanics_slot.mechanics));
            let m = &state.mech;
            let c = &m.check;
            m_w.widget(cx, ids!(mech_subs.mech_check)).set_visible(cx, c.joints > 0);
            m_w.fab_busy_line(cx, ids!(mech_subs.mech_check.check)).set(cx, c.job, &check_line(c), CHECK_TIP, Some("Check joints"));
            m_w.label(cx, ids!(mech_subs.mech_check.check_rows)).set_visible(cx, c.joints > 0 && !c.rows.is_empty());
            m_w.label(cx, ids!(mech_subs.mech_check.check_rows)).set_text(cx, &c.rows.join("\n"));
            let m_status = if m.ready {
                let mut status = format!("{:.2} s", m.time);
                if m.lead.is_some() {
                    status.push_str("  led by the board's bench");
                } else if (m.speed - 1.0).abs() > 1e-6 {
                    status.push_str(&format!(" at {}x", m.speed));
                }
                status
            } else {
                m.status.clone()
            };
            let m_status = if m.ready && !m.pinned.is_empty() { format!("{m_status}  {} pinned", m.pinned.len()) } else { m_status };
            let m_status = if m.ready && !m.status.is_empty() { format!("{m_status}  {}", m.status) } else { m_status };
            m_w.label(cx, ids!(mech_status)).set_text(cx, &m_status);
            m_w.label(cx, ids!(verdict)).set_visible(cx, !m.verdict.is_empty());
            m_w.label(cx, ids!(verdict)).set_text(cx, &m.verdict);
            m_w.label(cx, ids!(joints)).set_visible(cx, !m.joints.is_empty() || !m.strings.is_empty());
            m_w.label(cx, ids!(joints)).set_text(cx, &joint_lines(m));
            m_w.widget(cx, ids!(mech_subs.mech_motors)).set_visible(cx, m.joints.iter().any(|j| j.motor.is_some()));
        }

        // Toolbar search filters across all four analysis sections.
        let query = self.view.text_input(cx, ids!(editor_bar.search.row.input)).text();
        let top_sections = [
            ids!(body.slice_slot.slice),
            ids!(body.strength_slot.strength),
            ids!(body.force_slot.force),
            ids!(body.mechanics_slot.mechanics),
        ]
        .map(|path| self.view.widget(cx, path));
        crate::ui::widgets::filter_sections(cx, live_id!(analysis_sections), &query, &top_sections);
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::shell::tests::PartTest;

    #[test]
    fn analysis_panel_organizes_all_four_editors_into_aligned_accordions() {
        let mut test = PartTest::new(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
                makepad_widgets_fab::fab_mod,
                makepad_widgets_pickers::pickers_mod,
                makepad_widgets_data::dock_mod,
                makepad_widgets_data::data_mod,
                makepad_widgets_extras::glass_mod,
                makepad_widgets_extras::color_mod,
                makepad_widgets_extras::charts_mod,
                makepad_widgets_rich_text::rich_text_mod,
            ]);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabAnalysisPanel{} });
            WidgetRef::script_from_value(vm, value)
        });
        let size = dvec2(360.0, 1200.0);
        test.draw_sized(size);
        test.draw_incremental(size);

        // All four top-level analysis sections exist and default to Slice open, others folded.
        let slice = test.root.widget(&test.cx, ids!(body.slice_slot.slice));
        let strength = test.root.widget(&test.cx, ids!(body.strength_slot.strength));
        let force = test.root.widget(&test.cx, ids!(body.force_slot.force));
        let mech = test.root.widget(&test.cx, ids!(body.mechanics_slot.mechanics));
        assert!(slice.as_prop_section().is_open(&test.cx), "Slice opens by default");
        assert!(!strength.as_prop_section().is_open(&test.cx), "Strength starts folded");
        assert!(!force.as_prop_section().is_open(&test.cx), "Force starts folded");
        assert!(!mech.as_prop_section().is_open(&test.cx), "Mechanics starts folded");

        // Top-level header right edge and grip align with nested Sub header right edge and grip.
        let slice_hdr = slice.widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        let slice_grip = slice.widget(&test.cx, ids!(hdr.grip)).area().rect(&test.cx);
        let disp_hdr = slice.widget(&test.cx, ids!(slice_display.hdr)).area().rect(&test.cx);
        let disp_grip = slice.widget(&test.cx, ids!(slice_display.hdr.grip)).area().rect(&test.cx);
        assert!(slice_hdr.size.x > 0.0 && disp_hdr.size.x > 0.0);
        assert!((disp_hdr.pos.x + disp_hdr.size.x - (slice_hdr.pos.x + slice_hdr.size.x)).abs() < 0.5, "nested Display right edge must match Slice header");
        assert!((disp_grip.pos.x - slice_grip.pos.x).abs() < 0.5, "nested Display grip must align with Slice grip");

        // Folded sibling top-level sections have exact 4 px spacing.
        let str_hdr = strength.widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        let frc_hdr = force.widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        let mch_hdr = mech.widget(&test.cx, ids!(hdr)).area().rect(&test.cx);
        assert!((frc_hdr.pos.y - (str_hdr.pos.y + str_hdr.size.y) - 4.0).abs() < 0.5, "Strength -> Force gap must be 4 px");
        assert!((mch_hdr.pos.y - (frc_hdr.pos.y + frc_hdr.size.y) - 4.0).abs() < 0.5, "Force -> Mechanics gap must be 4 px");

        // Entering Force mode automatically unfolds the Force section.
        {
            let mut s = test.state.borrow_mut();
            s.force.active = true;
        }
        test.draw_sized(size);
        test.draw_incremental(size);
        assert!(force.as_prop_section().is_open(&test.cx), "Force mode must auto-unfold the Force section");
        let f_disp_hdr = force.widget(&test.cx, ids!(force_subs.force_display.hdr)).area().rect(&test.cx);
        let f_disp_grip = force.widget(&test.cx, ids!(force_subs.force_display.hdr.grip)).area().rect(&test.cx);
        assert!((f_disp_hdr.pos.x + f_disp_hdr.size.x - (slice_hdr.pos.x + slice_hdr.size.x)).abs() < 0.5, "Force nested Display right edge must align");
        assert!((f_disp_grip.pos.x - slice_grip.pos.x).abs() < 0.5, "Force nested Display grip must align");
    }
}
