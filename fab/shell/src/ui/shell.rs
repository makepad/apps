//! The application shell: the header, the Dock with the one 3D view and the
//! panels around it, and the overlay layers (menus,
//! tooltips, modals, perf graph).
//!
//! A **workspace** is a tree of areas (design FABWS), each a stack of editors
//! like a Dock tab set: one editor shows no tab bar, only its area's nub; two or
//! more show the Dock's tab bar with the nub at its left end. The Dock's map is
//! derived from the tree ([`present`]) and every change to the tree is a
//! [`WorkspaceOp`] through the state: a tab or a nub dragged (the layout
//! reflows as if dropped, a ghost in the space, until the drop applies one
//! `Move`; leaving the Dock or Escape puts it back), the nub's menu, a sash, a
//! tab pressed. Switching swaps the Dock's node map (the bodies stay resident,
//! so the viewport's GPU caches survive) and never touches the document.

use crate::api::*;
use crate::print::trays::DrawFabChip;
use crate::ui::review_strip::{ReviewNext, ReviewStrip};
use fab_elec_view::snapshot::{ElecLive, ProposalId, ProposalView};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use crate::ui::device3d::FabDevice3d;
use crate::ui::keymap::{self, ShortcutId as Key};
use crate::ui::popover::{menu_picked, open_menu, MenuItem, MenuPlace};
use fab_elec_view::board::tools::{BoardStripAction, ARRANGEMENTS};
use fab_elec_view::explorer::tools::StripAction;
use fab_elec_view::board::BoardPane;
use fab_elec_view::explorer::view::ExplorerView;
use fab_elec_view::instruments::logic_view::LogicScope;
use fab_elec_view::live::controls_strip::{ControlsStripAction, ElecControlsStrip};
use fab_elec_view::live::views::{EditOrigin, ElecEditor, ElecOutsideEdit};
use crate::workspaces::{ListOp, ShownBy, WorkspaceDef, WorkspaceId, Workspaces};
#[cfg(test)]
use crate::ui::areas::present;
use crate::ui::areas::{ AreaId, AreaTree, DockMap, DropAt, Instance, Moving, Present, Side, WorkspaceOp, GHOST_TAB};
use crate::ui::editors::{Editor, MENU};
use crate::ui::stage::{StageAction, PART_SIDE_HYST, PART_SIDE_MIN_VIEW};
use crate::ui::elec_layouts as layouts;
use crate::ui::area_notch::{Corner, CornerPhase, FabAreaNotches, NotchedArea, NubAction, DRAG_DISTANCE};
use makepad_widgets_core::*;
use makepad_widgets_data::dock::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // An action on a canvas's tool strip: a momentary button the size of the strip's tools.
    let StripAct = mod.widgets.FabIconButton{
        width: 32
        height: 32
        padding: Inset{left: 8 right: 8 top: 8 bottom: 8}
    }
    let BoardSettingRow = View{
        width: Fill height: Fit flow: Down spacing: 2
        line := View{
            width: Fill height: 22 flow: Right spacing: 6 align: Align{y: 0.5}
            caption := mod.widgets.FabLabelDim{width: 87}
            value := mod.widgets.FabInput{width: Fill height: theme.prop_row_height}
            swatch := mod.widgets.ColorSwatch{visible: false width: 20 height: 20}
            limit := mod.widgets.FabLabelSmall{visible: false}
            raised := mod.widgets.FabLabelSmall{visible: false draw_text +: {color: fab.color_warning}}
        }
        refusal := RoundedView{
            visible: false width: Fill height: Fit padding: Inset{left: 5 right: 5 top: 2 bottom: 2}
            draw_bg +: {color: fab.color_panel border_color: fab.color_error border_size: 1.0 border_radius: fab.radius}
            reason := mod.widgets.FabLabelSmall{width: Fill draw_text +: {color: fab.color_error}}
        }
    }
    // A button on a canvas's status bar (zoom).
    let BarAct = mod.widgets.FabIconButton{ width: 24 height: 22 padding: Inset{left: 6 right: 6 top: 5 bottom: 5} }
    // The Board's status fields (V10): borderless wells, the value in the code face.
    let BoardBarField = mod.widgets.ComboBox{
        width: 72
        height: 18
        margin: 0
        padding: Inset{left: 6 right: 16 top: 0 bottom: 0}
        draw_bg +: {
            border_size: 0.0
            border_radius: fab.radius
            color: fab.color_input_field
            color_hover: fab.color_input_field_hover
            color_focus: fab.color_input_field_hover
            color_down: theme.prop_field_active
            arrow_color: fab.color_text_input_dim
            arrow_color_hover: fab.color_text_input_dim
        }
        input +: {
            draw_text +: {
                color: fab.color_text_input
                color_hover: fab.color_text_input_hover
                color_focus: fab.color_text_input_hover
                color_down: fab.color_text_input_down
                text_style: theme.font_code{font_size: fab.font_size_ui}
            }
        }
    }

    mod.widgets.BenchJackLoad = mod.widgets.BenchJackLoad{
        draw_bg +: {
            border_radius: fab.radius
            color: fab.color_input_field color_hover: fab.color_input_field_hover color_focus: fab.color_input_field
            arrow_color: fab.color_text_input arrow_color_hover: fab.color_text_input_hover
        }
        input +: {draw_text +: {
            color: fab.color_text_input color_hover: fab.color_text_input_hover
            color_focus: fab.color_text_input_hover color_down: fab.color_text_input_down
        }}
    }

    // A dock tab: the panel's name, half-way between the dim and the body ink at rest (a name to
    // read, not a caption), bright with an accent underline when it is the shown one. When
    // closable, its close button sits left of the label (`Tab::draw`).
    mod.widgets.FabPanelTab = mod.widgets.TabFlat{
        closeable: false
        height: 28
        padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
        margin: 0.
        close_button +: {
            width: 14.0
            height: 14.0
            margin: Inset{left: 0.0 right: 2.0 top: 0.0 bottom: 0.0}
            draw_button +: {
                color: fab.color_text_dim
                color_hover: fab.color_text_active
                color_active: mix(fab.color_text_dim, fab.color_text, 0.35)
                pixel: fn() {
                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                    sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, fab.radius)
                    sdf.fill(vec4(fab.color_button_hover.xyz, fab.color_button_hover.w * self.hover))
                    let mid = self.rect_size * 0.5
                    let half = 2.45
                    sdf.move_to(mid.x - half, mid.y - half)
                    sdf.line_to(mid.x + half, mid.y + half)
                    sdf.move_to(mid.x - half, mid.y + half)
                    sdf.line_to(mid.x + half, mid.y - half)
                    let ink = self.color
                        .mix(self.color_active, self.active)
                        .mix(self.color_hover, self.hover)
                    sdf.stroke(ink, 0.55)
                    return sdf.result
                }
            }
        }
        draw_text +: {
            text_style: theme.font_regular{ font_size: fab.font_size_ui }
            color: mix(fab.color_text_dim, fab.color_text, 0.5)
            color_hover: fab.color_text_hover
            color_active: fab.color_text_active
        }
        draw_bg +: {
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.rect(0.0, 0.0, self.rect_size.x, self.rect_size.y)
                sdf.fill(fab.color_header.mix(fab.color_toolbar, self.active))
                let w = self.rect_size.x - 12.0
                sdf.box(6.0, self.rect_size.y - 2.0, w, 2.0, 0.5)
                sdf.fill(vec4(fab.color_accent.xyz, fab.color_accent.w * self.active))
                return sdf.result
            }
        }
    }

    // The dock's tab bar: its ground, and a dark line along its foot, a whole point on device
    // pixels (the shown tab, drawn over it, stays open to its panel).
    mod.widgets.FabPanelTabBar = mod.widgets.TabBarFlat{
        height: 28
        CloseableTab := mod.widgets.FabPanelTab{
            closeable: true
            padding: Inset{left: 6 right: 10 top: 0 bottom: 0}
        }
        PermanentTab := mod.widgets.FabPanelTab{closeable: false}
        draw_bg +: {
            pixel: fn() {
                let y = self.pos.y * self.rect_size.y
                let line = step(self.rect_size.y - 1.0, y)
                return vec4(mix(fab.color_header.xyz, fab.color_header.xyz * 0.6, line), 1.0)
            }
        }
    }

    mod.widgets.FabShellBase = #(FabShell::register_widget(vm))
    mod.widgets.FabShell = set_type_default() do mod.widgets.FabShellBase{
        width: Fill
        height: Fill
        flow: Overlay
        show_bg: true
        draw_bg +: {
            color: fab.color_area
        }
        // a drag's chip looks like the app's tooltips
        draw_chip: mod.draw.FabTipChip{}
        draw_chip_text: mod.draw.FabTipText{}
        color_chip_text: #xdfe6ec
        color_chip_warn: fab.color_warning
        main := View{
            a11y: {role: "group" label: "Workspace"}
            width: Fill
            height: Fill
            flow: Down
            // The temporary layout's strip (FABWS 4b): over its areas while it shows, what it
            // shows, then Keep and Back. Part of its frame: the person's workspaces never show it.
            temp_strip := View{
                visible: false
                width: Fill height: 28
                flow: Right align: Align{y: 0.5} spacing: 8
                padding: Inset{left: 12 right: 6}
                show_bg: true
                draw_bg +: {
                    pixel: fn() {
                        let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                        sdf.rect(0.0, 0.0, self.rect_size.x, self.rect_size.y)
                        sdf.fill(fab.color_header)
                        sdf.rect(0.0, self.rect_size.y - 1.0, self.rect_size.x, 1.0)
                        sdf.fill(fab.color_border)
                        return sdf.result
                    }
                }
                spark := FabIcon{
                    icon_walk: Walk{width: 14 height: 14}
                    draw_icon +: {svg: crate_resource("self://resources/icons/spark.svg") color: fab.color_text_dim}
                }
                note := mod.widgets.FabLabel{text: ""}
                View{width: Fill height: 1}
                keep := mod.widgets.FabButton{text: "Keep" height: 22 a11y: {label: "Keep this layout"}}
                back := mod.widgets.FabButton{text: "Back" height: 22 a11y: {label: "Back to your workspace"}}
            }
            review_area := ScrollYView{
                visible: false width: Fill height: Fit{max: FitBound.Rel{base: Base.Full factor: 0.5}}
                flow: Down
                review := mod.widgets.ReviewStrip{}
            }
            dock := Dock{
                width: Fill
                height: Fill
                padding: Inset{left: 0 top: 0 right: 0 bottom: 0}
                // the bar holds only the area's tabs: the area's nub is in its editor's toolbar
                // (`FabEditorBar`) or corner (`FabAreaNotches`)
                tab_bar: mod.widgets.FabPanelTabBar{}
                round_corner +: { border_radius: 0. }
                // one-editor areas show no tab bar and still take a drag's drop
                drop_on_hidden_tab_bars: true
                // Every pane edge is a sash: a hairline, lit after a short rest of the pointer.
                splitter: mod.widgets.Sash{
                    size: fab.splitter_size
                    // The left column is never narrower than its tabs (Plates, Parts and
                    // the Slice view's): the floor of a side-by-side split's first pane.
                    min_vertical: #(FIRST_PANE_WIDTH)
                    max_vertical: #(SECOND_PANE_FLOOR)
                    // A pane above or below a split is never shorter than one row (the recorder's
                    // strip folds to one).
                    min_horizontal: #(FIRST_PANE_HEIGHT)
                    max_horizontal: #(SECOND_PANE_FLOOR)
                    draw_bg +: {
                        color: fab.color_border
                        color_hover: fab.color_accent
                        color_drag: fab.color_accent_hover
                    }
                }

                // Before the first draw only: the shown workspace's areas replace it (`present`).
                root := DockSplitter{
                    axis: SplitterAxis.Horizontal
                    align: SplitterAlign.FromA(280.0)
                    a: @left_split
                    b: @tabs_view
                }
                left_split := DockSplitter{
                    axis: SplitterAxis.Vertical
                    align: SplitterAlign.FromA(260.0)
                    a: @tabs_parts
                    b: @tabs_part
                }
                tabs_view := DockTabs{ tabs: [@tab_viewport] selected: 0 closable: false hide_tab_bar: true }
                tabs_parts := DockTabs{ tabs: [@tab_parts] selected: 0 closable: false }
                tabs_part := DockTabs{ tabs: [@tab_part] selected: 0 closable: false }

                tab_viewport := DockTab{ name: "3D" template: @CloseableTab kind: @Viewport }
                tab_parts := DockTab{ name: "Parts" template: @CloseableTab kind: @Parts }
                tab_part := DockTab{ name: "Part" template: @CloseableTab kind: @Part }

                Viewport := FabStage{}
                Device := FabDevice3d{}
                Plates := FabPlatesPanel{}
                Parts := FabPartsPanel{}
                Part := FabPartPanel{}
                Slicer := FabSlicerPanel{}
                Overrides := FabOverridesPanel{}
                Strength := FabStrengthPanel{}
                Library := FabLibraryPanel{}
                Checks := FabChecksPanel{}
                Requirements := FabRequirementsPanel{}
                Bom := FabBomPanel{}
                BoardControls := FabBoardControlsPanel{}
                ModelSources := FabModelSources{}
                Printer := FabPrinterPanel{}
                Mechanics := FabMechanicsPanel{}
                Features := FabFeaturesPanel{}
                Code := FabCodePanel{}
                Slice := FabSlicePanel{}
                Arm := FabArmPanel{}
                ArmCell := FabArmCell{}
                ArmCompare := FabArmCompare{}
                Scan := FabScanPanel{}
                ScanView := FabScanView{}
                Force := FabForcePanel{}
                Analysis := FabAnalysisPanel{}
                Ai := FabAiPanel{}
                Board := BoardPane{
                    flags +: {radius: fab.radius radius_lg: fab.radius_lg}
                    // The Board canvas's one tool strip, down its left edge
                    // (`fab_elec_view::board::tools` names its parts): the modes, then routing
                    // (Route all, Route selected, Clear routes, the method's flyout, the Shove
                    // switch), then the board's own actions. Groups part at a hairline.
                    // A pane too short for one column stands the board's actions beside the rest.
                    tools: View{
                        width: Fit
                        height: Fit
                        strip := mod.widgets.FabFloat{
                            new_batch: true
                            flow: Down
                            padding: 4
                            spacing: 1
                            a11y: {role: "toolbar" label: "Board tools"}
                            col_a := View{
                            width: Fit
                            height: Fit
                            flow: Down
                            spacing: 1
                            View{
                                width: Fit
                                height: Fit
                                flow: Down
                                spacing: 1
                                a11y: {role: "radio_group" label: "Board modes"}
                                FabTip{ place: TipPlace.Right text: "Select (V, Esc): click a part, Shift-click to add or remove a part, or drag to move"
                                    t_select := mod.widgets.FabTool{ a11y: {label: "Select"} draw_icon +: { svg: crate_resource("self://resources/icons/select.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Route a track (X): drag copper from a pad or a track's end, once. Double-click (or X twice) keeps it"
                                    t_route := mod.widgets.FabTool{ a11y: {label: "Route a track"} draw_icon +: { svg: crate_resource("self://resources/icons/route.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Route pair (Shift+X). Drag from either pad of a differential pair to draw both tracks"
                                    t_pair := mod.widgets.FabTool{ a11y: {label: "Route pair"} draw_icon +: { svg: crate_resource("self://resources/icons/route_pair.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Tune length (T). Drag along a track to select its span and sideways to set the fold height"
                                    t_tune := mod.widgets.FabTool{ a11y: {label: "Tune net length"} draw_icon +: { svg: crate_resource("self://resources/icons/tune.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Place a via: click where it goes; it takes the net of the copper there"
                                    t_via := mod.widgets.FabTool{ a11y: {label: "Place a via"} draw_icon +: { svg: crate_resource("self://resources/icons/via.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Draw a copper zone: drag its rectangle on the active copper layer; it fills with the net of the copper where the drag starts, else ground"
                                    t_zone := mod.widgets.FabTool{ a11y: {label: "Draw a copper zone"} draw_icon +: { svg: crate_resource("self://resources/icons/zone.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Drag a rectangle to replace the outer board outline"
                                    t_outline := mod.widgets.FabTool{ a11y: {label: "Outline"} draw_icon +: { svg: crate_resource("self://resources/icons/shape.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Drag a keepout for copper and parts on the active layer"
                                    t_keepout := mod.widgets.FabTool{ a11y: {label: "Keepout"} draw_icon +: { svg: crate_resource("self://resources/icons/no_connect.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Drag a rectangular cutout through the board"
                                    t_cutout := mod.widgets.FabTool{ a11y: {label: "Cutout"} draw_icon +: { svg: crate_resource("self://resources/icons/cut_box.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Measure a distance: drag from one point to another"
                                    t_measure := mod.widgets.FabTool{ a11y: {label: "Measure a distance"} draw_icon +: { svg: crate_resource("self://resources/icons/measure.svg") } }
                                }
                            }
                            mod.widgets.FabToolSep{ width: Fill margin: Inset{top: 3 bottom: 3} }
                            FabTip{ place: TipPlace.Right text: "Route all: route every unrouted connection"
                                a_route_all := StripAct{ a11y: {label: "Route all"} draw_icon +: { svg: crate_resource("self://resources/icons/route_all.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Route selected: route the connections of the selected parts"
                                a_route_selected := StripAct{ a11y: {label: "Route selected"} draw_icon +: { svg: crate_resource("self://resources/icons/route_selected.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Clear routes: remove every routed track"
                                a_clear_routes := StripAct{ a11y: {label: "Clear routes"} draw_icon +: { svg: crate_resource("self://resources/icons/trash.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Route method: Straight or Organic"
                                a_method := StripAct{ a11y: {label: "Route method"} draw_icon +: { svg: crate_resource("self://resources/icons/route_method.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Shove (S): copper you draw pushes the tracks in its way. Off, it walks round them"
                                a_shove := mod.widgets.FabIconCheck{ a11y: {label: "Shove"} width: 32 height: 32 padding: Inset{left: 8 right: 8 top: 8 bottom: 8} draw_icon +: { svg: crate_resource("self://resources/icons/shove.svg") } }
                            }
                            }
                            sep_b := mod.widgets.FabToolSep{ width: Fill margin: Inset{top: 3 bottom: 3} }
                            col_b := View{
                            width: Fit
                            height: Fit
                            flow: Down
                            spacing: 1
                            selection := View{
                                width: Fit
                                height: Fit
                                flow: Down
                                spacing: 1
                                a11y: {role: "group" label: "Selection"}
                                FabTip{ place: TipPlace.Right text: "Rotate 90° counter-clockwise (R). Shift+R turns clockwise."
                                    a_rotate := StripAct{ a11y: {label: "Rotate parts"} draw_icon +: { svg: crate_resource("self://resources/icons/rotate.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Flip to the other side of the board (B)"
                                    a_flip := StripAct{ a11y: {label: "Flip parts"} draw_icon +: { svg: crate_resource("self://resources/icons/drag_x.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Align or distribute selected parts by their courtyards"
                                    a_arrange := StripAct{ a11y: {label: "Arrange parts"} draw_icon +: { svg: crate_resource("self://resources/icons/arrange.svg") } }
                                }
                            }
                            mod.widgets.FabToolSep{ width: Fill margin: Inset{top: 3 bottom: 3} }
                            FabTip{ place: TipPlace.Right text: "Place: the placer puts the selected parts on again where their nets pull them; with none selected, the parts not on the board yet. Stop or Discard on the route line."
                                a_place := StripAct{ a11y: {label: "Place parts"} draw_icon +: { svg: crate_resource("self://resources/icons/place_parts.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Move selected parts to legal spots. With no parts selected, tidy the whole board."
                                a_tidy := StripAct{ a11y: {label: "Tidy: move parts to legal spots"} draw_icon +: { svg: crate_resource("self://resources/icons/place_plate.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Fill: pour the ground net over the board on the active copper layer (F pours the net under the pointer)"
                                a_fill := StripAct{ a11y: {label: "Fill"} draw_icon +: { svg: crate_resource("self://resources/icons/pour.svg") } }
                            }
                            stitch_options := View{
                                visible: false width: Fit height: Fit flow: Down spacing: 1
                                FabTip{ place: TipPlace.Right text: "Stitch the selected pour or the net under the pointer with through vias"
                                    a_stitch := mod.widgets.FabFlatButton{width: 42 height: 25 padding: 0 text: "Stitch" a11y: {label: "Stitch pours"}}
                                }
                                FabTip{ place: TipPlace.Right text: "Stitch grid pitch in millimetres"
                                    stitch_pitch := mod.widgets.FabInput{width: 42 height: theme.prop_row_height text: "5 mm" a11y: {label: "Stitch pitch in millimetres"}}
                                }
                            }
                            FabTip{ place: TipPlace.Right text: "Board stackup and base rules"
                                a_board := mod.widgets.FabFlatButton{width: 42 height: 25 padding: 0 text: "Board" a11y: {label: "Board settings"}}
                            }
                            FabTip{ place: TipPlace.Right text: "Check rules: the board's findings against its design rules"
                                a_check := StripAct{ a11y: {label: "Check rules"} draw_icon +: { svg: crate_resource("self://resources/icons/check.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Update from the circuit: place the circuit's parts the board does not have yet"
                                a_update := StripAct{ a11y: {label: "Update from the circuit"} draw_icon +: { svg: crate_resource("self://resources/icons/sync.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Export: write the board's fabrication files (Gerber, drill, BOM, placement) and check them read back"
                                a_export := StripAct{ a11y: {label: "Export board files"} draw_icon +: { svg: crate_resource("self://resources/icons/export.svg") } }
                            }
                            }
                        }
                    }
                    settings: mod.widgets.FabFloat{
                        visible: false width: 320 height: Fit flow: Down padding: 11 spacing: 4
                        a11y: {role: "group" label: "Board settings"}
                        factory := BoardSettingRow{line +: {
                            caption +: {text: "Factory"}
                            value +: {visible: false}
                            picker := PropDropDown{width: Fill height: 24 a11y: {label: "Board factory"}}
                        }}
                        mod.widgets.FabHeaderLabel{text: "Stackup"}
                        thickness := BoardSettingRow{line +: {
                            caption +: {text: "Thickness (mm)"}
                            value +: {a11y: {label: "Board thickness in millimetres"}}
                        }}
                        finish := BoardSettingRow{line +: {
                            caption +: {text: "Finish"}
                            value +: {visible: false}
                            picker := PropDropDown{width: Fill height: 24 a11y: {label: "Surface finish"}}
                        }}
                        mask := BoardSettingRow{line +: {
                            caption +: {text: "Mask colour"}
                            value +: {a11y: {label: "Solder mask colour"}}
                            swatch +: {visible: true}
                        }}
                        silk := BoardSettingRow{line +: {
                            caption +: {text: "Silk colour"}
                            value +: {a11y: {label: "Silkscreen colour"}}
                            swatch +: {visible: true}
                        }}
                        mod.widgets.FabToolSep{width: Fill}
                        mod.widgets.FabHeaderLabel{text: "Base rules (mm)"}
                        track := BoardSettingRow{line +: {
                            caption +: {text: "Track"}
                            value +: {empty_text: "Inherited" a11y: {label: "Minimum track width in millimetres"}}
                        }}
                        clearance := BoardSettingRow{line +: {
                            caption +: {text: "Clearance"}
                            value +: {empty_text: "Inherited" a11y: {label: "Minimum clearance in millimetres"}}
                        }}
                        drill := BoardSettingRow{line +: {
                            caption +: {text: "Drill"}
                            value +: {empty_text: "Inherited" a11y: {label: "Minimum drill in millimetres"}}
                        }}
                        annular := BoardSettingRow{line +: {
                            caption +: {text: "Annular ring"}
                            value +: {empty_text: "Inherited" a11y: {label: "Minimum annular ring in millimetres"}}
                        }}
                    }
                    status: View{
                        visible: true
                        width: Fill
                        height: 28
                        bar := View{
                            width: Fill
                            height: Fill
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 10 right: 4}
                            spacing: 3
                            show_bg: true
                            a11y: {role: "status" label: "Board status"}
                            draw_bg +: {
                                pixel: fn() {
                                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                    sdf.rect(0.0, 0.0, self.rect_size.x, self.rect_size.y)
                                    sdf.fill(fab.color_statusbar)
                                    sdf.rect(0.0, 0.0, self.rect_size.x, 1.0)
                                    sdf.fill(fab.color_border)
                                    return sdf.result
                                }
                            }
                            View{
                                width: Fill
                                height: Fit
                                clip_x: true
                                s_counts := mod.widgets.FabLabelSmall{ text: "" max_lines: 1 draw_text +: {color: fab.color_text} }
                            }
                            mod.widgets.FabLabelSmall{ text: "Layer" }
                            s_swatch := RoundedView{
                                width: 10 height: 10
                                draw_bg +: {color: #0000 border_radius: fab.radius material: 0.0}
                            }
                            s_layer := BoardBarField{ width: 104 accepts_typed: false a11y: {label: "Active layer"} }
                            mod.widgets.FabLabelSmall{ text: "Track" margin: Inset{left: 4} }
                            s_track := BoardBarField{ accepts_typed: true a11y: {label: "Track width"} }
                            mod.widgets.FabLabelSmall{ text: "Via" margin: Inset{left: 4} }
                            s_via := BoardBarField{ accepts_typed: true a11y: {label: "Via diameter"} }
                            mod.widgets.FabLabelSmall{ text: "Grid" margin: Inset{left: 4} }
                            s_grid := BoardBarField{ accepts_typed: true a11y: {label: "Grid spacing"} }
                        }
                    }
                }
                Circuit := ExplorerView{
                    flags +: {radius: fab.radius radius_lg: fab.radius_lg}
                    // The Circuit canvas's one tool strip, down its left edge
                    // (`fab_elec_view::explorer::tools` names its parts): the modes, then the
                    // place actions, and undo and redo at its foot. Groups part at a hairline.
                    tools: View{
                        width: Fit
                        height: Fill
                        strip := mod.widgets.FabFloat{
                            new_batch: true
                            flow: Down
                            height: Fill
                            padding: 3
                            spacing: 1
                            a11y: {role: "toolbar" label: "Circuit tools"}
                            View{
                                width: Fit
                                height: Fit
                                flow: Down
                                spacing: 1
                                a11y: {role: "radio_group" label: "Circuit modes"}
                                FabTip{ place: TipPlace.Right text: "Select (V, Esc): pick, and drag to move. A drag from a pin wires too"
                                    t_select := mod.widgets.FabTool{ a11y: {label: "Select"} draw_icon +: { svg: crate_resource("self://resources/icons/select.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Wire (W): drag a wire from a pin, once. Double-click (or W twice) keeps it"
                                    t_wire := mod.widgets.FabTool{ a11y: {label: "Wire"} draw_icon +: { svg: crate_resource("self://resources/icons/wire.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Net label (L): click a wire or a connected pin to name its net"
                                    t_label := mod.widgets.FabTool{ a11y: {label: "Net label"} draw_icon +: { svg: crate_resource("self://resources/icons/label.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Global label (Shift-L): click a pin to tie it to a net by name"
                                    t_glabel := mod.widgets.FabTool{ a11y: {label: "Global label"} draw_icon +: { svg: crate_resource("self://resources/icons/glabel.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "No-connect (Q): click a pin to mark it unconnected. X marks the pin under the pointer at once"
                                    t_no_connect := mod.widgets.FabTool{ a11y: {label: "No-connect"} draw_icon +: { svg: crate_resource("self://resources/icons/no_connect.svg") } }
                                }
                                FabTip{ place: TipPlace.Right text: "Probe (B): click a pin or a wire to probe its net"
                                    t_probe := mod.widgets.FabTool{ a11y: {label: "Probe"} draw_icon +: { svg: crate_resource("self://resources/icons/probe.svg") } }
                                }
                            }
                            mod.widgets.FabToolSep{ width: Fill margin: Inset{top: 3 bottom: 3} }
                            a_blocks_tip := FabTip{ place: TipPlace.Right text: "Blocks mode"
                                a_blocks := mod.widgets.FabIconCheck{ a11y: {label: "Blocks mode"} width: 32 height: 32 padding: Inset{left: 8 right: 8 top: 8 bottom: 8} draw_icon +: {svg: crate_resource("self://resources/icons/area_schematic.svg")} }
                            }
                            a_arch_tip := FabTip{ place: TipPlace.Right text: "Draft architecture"
                                a_arch := StripAct{ a11y: {label: "Draft architecture"} draw_icon +: {svg: crate_resource("self://resources/icons/spark.svg")} }
                            }
                            a_schematic_tip := FabTip{ place: TipPlace.Right text: "Draft schematic"
                                a_schematic := StripAct{ a11y: {label: "Draft schematic"} draw_icon +: {svg: crate_resource("self://resources/icons/split_pins.svg")} }
                            }
                            FabTip{ place: TipPlace.Right text: "Place a part (A): opens the Library with the cursor in its search"
                                a_place := StripAct{ a11y: {label: "Place part"} draw_icon +: { svg: crate_resource("self://resources/icons/add.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Power (P): pick a rail, then click pins to tie them to it"
                                a_power := StripAct{ a11y: {label: "Power"} draw_icon +: { svg: crate_resource("self://resources/icons/power.svg") } }
                            }
                            mod.widgets.FabToolSep{ width: Fill margin: Inset{top: 3 bottom: 3} }
                            FabTip{ place: TipPlace.Right text: "Annotate: number the parts R1, R2, C1 ... by their place on the sheet"
                                a_annotate := StripAct{ a11y: {label: "Annotate"} draw_icon +: { svg: crate_resource("self://resources/icons/annotate.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: "Check: the pins left unconnected and the rails with no supply, listed in the Checks editor"
                                a_check := StripAct{ a11y: {label: "Check"} draw_icon +: { svg: crate_resource("self://resources/icons/check.svg") } }
                            }
                            View{ width: Fit height: Fill }
                            FabTip{ place: TipPlace.Right text: #(keymap::tooltip(Key::Undo))
                                a_undo := StripAct{ a11y: {label: "Undo"} draw_icon +: { svg: crate_resource("self://resources/icons/undo.svg") } }
                            }
                            FabTip{ place: TipPlace.Right text: #(keymap::tooltip(Key::Redo))
                                a_redo := StripAct{ a11y: {label: "Redo"} draw_icon +: { svg: crate_resource("self://resources/icons/redo.svg") } }
                            }
                        }
                    }
                    // Its status bar along the bottom (V7): the pointer in mm, the grid, what the
                    // tool does, the counts, and zoom.
                    status: View{
                        width: Fill
                        height: 28
                        bar := View{
                            width: Fill
                            height: Fill
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 10 right: 4}
                            spacing: 14
                            show_bg: true
                            a11y: {role: "status" label: "Circuit status"}
                            draw_bg +: {
                                pixel: fn() {
                                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                                    sdf.rect(0.0, 0.0, self.rect_size.x, self.rect_size.y)
                                    sdf.fill(fab.color_statusbar)
                                    sdf.rect(0.0, 0.0, self.rect_size.x, 1.0)
                                    sdf.fill(fab.color_border)
                                    return sdf.result
                                }
                            }
                            s_pos := mod.widgets.FabLabelSmall{ width: 150 text: "" }
                            mod.widgets.FabLabelSmall{ text: "grid 1.27 mm" }
                            View{
                                width: Fill
                                height: Fit
                                clip_x: true
                                s_hint := mod.widgets.FabLabelSmall{ text: "" }
                            }
                            s_counts := mod.widgets.FabLabelSmall{ text: "" draw_text +: { color: fab.color_text } }
                            View{
                                width: Fit
                                height: Fit
                                flow: Right
                                spacing: 0
                                z_out := BarAct{ a11y: {label: "Zoom out"} draw_icon +: { svg: crate_resource("self://resources/icons/minus.svg") } }
                                z_in := BarAct{ a11y: {label: "Zoom in"} draw_icon +: { svg: crate_resource("self://resources/icons/plus.svg") } }
                                FabTip{ place: TipPlace.Top text: "Fit the sheet (F)"
                                    z_fit := BarAct{ a11y: {label: "Fit"} draw_icon +: { svg: crate_resource("self://resources/icons/fit.svg") } }
                                }
                            }
                        }
                    }
                    // Its Library (v10), floating over the sheet's top right: folds to a tab and
                    // swaps to the sheet's other side.
                    library: mod.widgets.FabLibraryFloat{}
                }
                // Fab's corners, never the sheet's raw one (square on a square sheet)
                Bench := BenchSetup{
                    color_card: fab.color_field
                    color_menu_hover: fab.color_menu_row_hover
                    color_text: fab.color_text color_dim: fab.color_text_dim color_muted: fab.color_text_dim
                    radius: fab.radius radius_lg: fab.radius_lg
                    controls_panel +: {radius: fab.radius radius_lg: fab.radius_lg}
                }
                Scope := LogicScope{radius: fab.radius radius_lg: fab.radius_lg color_chrome: fab.color_editor}
                // A drag's ghost: the room its drop would take, before it is dropped.
                Ghost := View{
                    width: Fill height: Fill
                    show_bg: true
                    draw_bg +: {
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(2.0, 2.0, self.rect_size.x - 4.0, self.rect_size.y - 4.0, fab.radius_lg)
                            sdf.fill_keep(vec4(fab.color_accent.xyz, 0.12))
                            sdf.stroke(vec4(fab.color_accent.xyz, 0.7), 1.5)
                            return sdf.result
                        }
                    }
                }
                // The recorder (V10.1) as an editor of its own: the run board's controls summed up
                // in a header (its press brings the Board controls editor forward; hidden while a
                // Bench shows them) over the take's timeline and the transport. Its area is as tall
                // as what it holds (`fit_transport`); the area's notch sits in the left gutter.
                Transport := View{
                    width: Fill height: Fill flow: Down
                    // past the area's notch (38 wide) and its fillet (8)
                    padding: Inset{left: 46}
                    show_bg: true draw_bg +: {color: fab.color_editor}
                    controls := mod.widgets.ElecControlsStrip{
                        hidden: true
                        color_head: fab.color_header
                        color_rule: fab.color_border
                        color_hover: fab.color_button_hover
                        color_title: fab.color_text_dim
                        color_text: fab.color_text_dim
                    }
                    recorder := mod.widgets.ElecTransport{}
                }
                Firmware := mod.widgets.FirmwarePane{
                    head +: {
                        // the steps start past the area's notch (38 wide) and its fillet (8)
                        padding: Inset{left: 46 right: 10 top: 6 bottom: 6}
                        // the steps' corners are the sheet's control radius
                        steps +: {
                            words +: {
                                statement +: {
                                    draw_bg +: { border_radius: fab.radius border_size: 0.0 color: vec4(0.0, 0.0, 0.0, 0.0) color_focus: vec4(0.0, 0.0, 0.0, 0.0) color_hover: fab.color_button_hover color_down: fab.color_button_down }
                                    draw_text +: {
                                        color: fab.color_flat_ink color_hover: fab.color_flat_ink_hover
                                        color_down: fab.color_flat_ink_down color_focus: fab.color_flat_ink_focus
                                    }
                                }
                                entry +: {
                                    draw_bg +: { border_radius: fab.radius border_size: 0.0 color: vec4(0.0, 0.0, 0.0, 0.0) color_focus: vec4(0.0, 0.0, 0.0, 0.0) color_hover: fab.color_button_hover color_down: fab.color_button_down }
                                    draw_text +: {
                                        color: fab.color_flat_ink color_hover: fab.color_flat_ink_hover
                                        color_down: fab.color_flat_ink_down color_focus: fab.color_flat_ink_focus
                                    }
                                }
                                out +: {
                                    draw_bg +: { border_radius: fab.radius border_size: 0.0 color: vec4(0.0, 0.0, 0.0, 0.0) color_focus: vec4(0.0, 0.0, 0.0, 0.0) color_hover: fab.color_button_hover color_down: fab.color_button_down }
                                    draw_text +: {
                                        color: fab.color_flat_ink color_hover: fab.color_flat_ink_hover
                                        color_down: fab.color_flat_ink_down color_focus: fab.color_flat_ink_focus
                                    }
                                }
                            }
                            icons +: {
                                statement_tip +: { statement_icon +: { draw_icon +: {color: fab.color_flat_icon_or_raw} } }
                                entry_tip +: { entry_icon +: { draw_icon +: {color: fab.color_flat_icon_or_raw} } }
                                out_tip +: { out_icon +: { draw_icon +: {color: fab.color_flat_icon_or_raw} } }
                            }
                        }
                        fold +: { draw_icon +: { color: fab.color_flat_icon_or_raw svg: crate_resource("self://resources/icons/chevron_down.svg") } }
                        unfold +: { draw_icon +: { color: fab.color_flat_icon_or_raw svg: crate_resource("self://resources/icons/chevron_up.svg") } }
                    }
                }
            }
        }
        // Each area's nub (V10.2, FABWS Q2), over the dock at the area's top left or its tab
        // bar's left end (a layer of the shell, so the workspace's flow never moves it; it takes
        // presses before the dock).
        area_nubs := mod.widgets.FabAreaNotches{}
        // the printer camera floating over the window (the Camera panel's Floating)
        camera_float := mod.widgets.FabCameraFloat{}
        keymap_help := FabKeymapHelp{}
        about := FabAbout{}
        trash_ask := FabTrashAsk{}
        save_ask := FabSaveAsk{}
        command_palette := FabCommandPalette{}
        // Menus sit under the tooltip layer and over everything else:
        // children handle events in reverse order, so only a top-of-shell
        // layer wins the press race against the dock.
        menu_layer := FabMenuLayer{}
        tip_layer := TipLayer{}
        cursor_spinner := mod.widgets.FabCursorSpinner{}
    }
}

/// The recorder's height before its first draw measures it (its single row).
const RECORDER_H: f64 = 55.0;

/// The owner id of an area's menu, and its rows past the editors.
const AREA_MENU: LiveId = live_id!(area_menu);
/// The owner id of a tab bar's new-tab menu (the editors, by group).
const ADD_MENU: LiveId = live_id!(area_add_menu);
const VIEW_DESIGN: LiveId = live_id!(area_view_design);
const VIEW_PRINT: LiveId = live_id!(area_view_print);
const VIEW_ANALYSIS: LiveId = live_id!(area_view_analysis);
const VIEW_PRODUCT: LiveId = live_id!(area_view_product);
const TOOLS: LiveId = live_id!(area_tools);

/// Top-level 3D viewport modes offered under "3D views" in the editor browser flyout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewportMenuMode {
    Design,
    Print,
    Analysis,
    Product,
}

impl ViewportMenuMode {
    const ALL: [Self; 4] = [Self::Design, Self::Analysis, Self::Print, Self::Product];

    fn id(self) -> LiveId {
        match self {
            Self::Design => VIEW_DESIGN,
            Self::Print => VIEW_PRINT,
            Self::Analysis => VIEW_ANALYSIS,
            Self::Product => VIEW_PRODUCT,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Design => "Design",
            Self::Print => "Print",
            Self::Analysis => "Analysis",
            Self::Product => "Product",
        }
    }

    fn of_id(id: LiveId) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    fn from_state(state: &AppState) -> Self {
        if state.product_mode() {
            Self::Product
        } else if state.analysis_mode() {
            Self::Analysis
        } else if state.modeling() {
            Self::Design
        } else {
            Self::Print
        }
    }

    fn apply(self, cx: &mut Cx, state: Option<&AppState>) {
        match self {
            Self::Design => {
                cx.action(ShellAction::SetModeling(true));
                cx.action(ShellAction::SetPlateMode(PlateMode::Design));
                if state.is_some_and(|s| s.print.test_mode) {
                    cx.action(crate::print::PrintAction::TestMode(false));
                }
                if let Some(s) = state {
                    if s.render_mode() == RenderMode::Slice {
                        cx.action(ShellAction::SetRenderMode(s.normal_mode()));
                    }
                }
            }
            Self::Print => {
                cx.action(ShellAction::SetModeling(false));
                cx.action(ShellAction::SetPlateMode(PlateMode::Design));
                if state.is_some_and(|s| s.print.test_mode) {
                    cx.action(crate::print::PrintAction::TestMode(false));
                }
                cx.action(ShellAction::SetRenderMode(RenderMode::Slice));
                if state.is_none_or(|s| !s.ui.on_screen(Editor::Slicer)) {
                    cx.action(ShowPanel(Editor::Slicer));
                }
            }
            Self::Analysis => {
                cx.action(ShellAction::SetPlateMode(PlateMode::Analysis));
            }
            Self::Product => {
                cx.action(ShellAction::SetPlateMode(PlateMode::Product));
            }
        }
    }
}
const SPLIT_RIGHT: LiveId = live_id!(area_split_right);
const SPLIT_DOWN: LiveId = live_id!(area_split_down);
const MAXIMIZE: LiveId = live_id!(area_maximize);
const RESTORE: LiveId = live_id!(area_restore);
const CLOSE_TAB: LiveId = live_id!(area_close_tab);
const CLOSE_AREA: LiveId = live_id!(area_close);
/// A Swap row's id: the other area's id mixed with this.
const SWAP_ROW: u64 = 0x5357_4150_524f_5753;
/// An Areas here row's id (a phone's area menu): the area's id mixed with this.
const HERE_ROW: u64 = 0x4845_5245_4152_4541;
/// Below this width only the area in use shows ([`FabShell::alone`]), and nothing drags.
const COMPACT: f64 = 520.0;

// Fab's sash floors, also used to decide if a proposed split has room along its axis.
const FIRST_PANE_WIDTH: f64 = 216.0;
const FIRST_PANE_HEIGHT: f64 = 28.0;
const SECOND_PANE_FLOOR: f64 = 50.0;

/// The sash width in Fab's Dock theme.
const DOCK_SPLITTER_W: f64 = 3.0;

/// First visible stack with the lowest rank. Walks the tree without cloning its stacks.
fn preferred_area(tree: &AreaTree, alone: Option<AreaId>,
                  rank: &impl Fn(AreaId, &[Instance], usize) -> u8) -> Option<(u8, AreaId)> {
    match tree {
        AreaTree::Area { id, tabs, selected } => {
            alone.is_none_or(|a| a == *id).then(|| (rank(*id, tabs, *selected), *id))
        }
        AreaTree::Split { a, b, .. } => {
            let left = preferred_area(a, alone, rank);
            if left.is_some_and(|(r, _)| r == 0) { return left; }
            let right = preferred_area(b, alone, rank);
            match (left, right) {
                (Some((l, _)), Some((r, _))) if r < l => right,
                _ => left.or(right),
            }
        }
    }
}

fn part_host_area(tree: &AreaTree, alone: Option<AreaId>) -> Option<AreaId> {
    preferred_area(tree, alone, &|_, tabs, selected| {
        if tabs.iter().any(|i| i.editor == Editor::Parts) { 0 }
        else if tabs.iter().any(|i| i.editor == Editor::Plates) { 1 }
        else if tabs.get(selected).is_some_and(|i| i.editor != Editor::Viewport) { 2 }
        else { 3 }
    }).map(|(_, id)| id)
}

/// The list the Slice editor joins while the slice is on: the parts where an area shows them,
/// else the plates (Design's default holds no Parts list).
fn slice_beside(tree: &AreaTree) -> Editor {
    if tree.showing(Editor::Parts).is_some() { Editor::Parts } else { Editor::Plates }
}

struct PartPlacement {
    offered: bool,
    want_tab: bool,
    host: Option<AreaId>,
    forward: bool,
    open_sidebar: bool,
}

fn side_placement(editor: Editor, tree: &AreaTree, width: f64, narrow: bool, alone: Option<AreaId>,
                  mode: Option<PlateMode>, tests_take_side: bool, page: Option<Editor>,
                  was_offered: bool, forward_on_fall: bool, was_tab_front: bool) -> PartPlacement {
    let design = mode == Some(PlateMode::Design) && page.is_none()
        && !tree.any_instance(&|i| i.editor == editor);
    let threshold = if was_offered { PART_SIDE_MIN_VIEW - PART_SIDE_HYST } else { PART_SIDE_MIN_VIEW };
    let fits = |area, view_alone| tree.area_width(
        area, width, narrow, view_alone, DOCK_SPLITTER_W, (FIRST_PANE_WIDTH, SECOND_PANE_FLOOR),
    ).is_some_and(|w| w >= threshold);
    let plate_fits = if let Some(area) = tree.lead_plate_area(alone) {
        fits(area, alone)
    } else {
        tree.plate_area(alone).is_some_and(|area| fits(area, alone))
            || (alone.is_some() && !narrow && tree.plate_area(None).is_some_and(|area| fits(area, None)))
    };
    let offered = design && !tests_take_side && plate_fits;
    let want_tab = design && !offered;
    let host = if want_tab { part_host_area(tree, alone) } else { None };
    PartPlacement { offered, want_tab, host, forward: want_tab && forward_on_fall,
        open_sidebar: offered && was_tab_front }
}

/// Which panels a node map shows.
#[cfg(test)]
fn panels_in(map: &DockMap) -> Vec<Editor> {
    Editor::all().filter(|p| map.contains_key(&p.tab())).collect()
}

/// A drag of a tab or an area's nub, from its start to its drop or its end.
struct AreaDrag {
    what: Moving,
    /// What it carries: the ghost shows where they would land.
    ghost: Vec<Instance>,
    /// Where its drop lands now: the node and the place on it, in the tree as it is.
    target: Option<(AreaId, DropAt)>,
    /// The tree that drop makes, shown (none: the tree as it is shows).
    shown: Option<AreaTree>,
    /// The dock drew what it shows now: its rects answer where the pointer is.
    drawn: bool,
    /// The pointer, where the chip naming what the drag carries rides.
    at: Option<DVec2>,
}

impl AreaDrag {
    fn new(what: Moving, ghost: Vec<Instance>) -> AreaDrag {
        AreaDrag { what, ghost, target: None, shown: None, drawn: true, at: None }
    }

    /// The chip's words: the editor it carries, and how many more ride with it.
    fn chip(&self) -> DropChip {
        let name = self.ghost.first().map_or("", |i| i.editor.name());
        let text = match self.ghost.len() {
            0 | 1 => name.to_string(),
            n => format!("{name} and {} more", n - 1),
        };
        DropChip { text, warn: false }
    }
}

/// Where a drop at the pointer lands, as the shown layout answers it.
enum Aim {
    /// On the drag's own ghost, or nowhere a drop could go: the target stays as it is.
    Keep,
    At(AreaId, DropAt),
}

#[derive(Clone, Copy, Debug)]
enum CornerAim {
    Undecided,
    Split { side: Side, align: SplitterAlign },
    Join { neighbour: AreaId },
}

/// Geometry at the press, before either preview could move an edge or hide the sibling.
struct CornerGesture {
    area: AreaId,
    rect: Rect,
    neighbours: Vec<(AreaId, Rect)>,
    preview: CornerPreview,
}

#[derive(Clone, Copy)]
enum CornerPreview {
    None,
    Split { side: Side, editor: Editor, align: SplitterAlign, splitter: LiveId },
    Join { neighbour: AreaId },
}

fn corner_align(rect: Rect, side: Side, at: DVec2) -> SplitterAlign {
    let offset = at - rect.pos;
    SplitterAlign::FromA(match side {
        Side::Left | Side::Right => offset.x,
        Side::Up | Side::Down => offset.y,
    })
}

/// Aim against the original layout, the way Blender reads an area corner: motion into the area
/// splits it, motion out of it across the corner's edge joins the area there. The motion's
/// dominant axis picks the edge. A split needs the pointer inside and room for both pane floors.
/// A join needs the single sibling across that edge and the pointer over it. The split decision
/// is O(1). The sibling and its original rectangle take O(areas) to find.
fn corner_aim(tree: &AreaTree, area: AreaId, rect: Rect, corner: Corner, start: DVec2, at: DVec2, neighbours: &[(AreaId, Rect)]) -> CornerAim {
    let motion = at - start;
    if motion.length() <= DRAG_DISTANCE {
        return CornerAim::Undecided;
    }
    let left = matches!(corner, Corner::BottomLeft);
    let up = matches!(corner, Corner::TopRight);
    let across = motion.x.abs() >= motion.y.abs();
    // Toward the corner's own edge on that axis: out of the area.
    let outward = if across { (motion.x < 0.0) == left } else { (motion.y < 0.0) == up };
    if !outward {
        if !rect.contains(at) {
            return CornerAim::Undecided;
        }
        let (side, room, floor) = if across {
            (if left { Side::Left } else { Side::Right }, rect.size.x, FIRST_PANE_WIDTH)
        } else {
            (if up { Side::Up } else { Side::Down }, rect.size.y, FIRST_PANE_HEIGHT)
        };
        if room < floor + SECOND_PANE_FLOOR {
            return CornerAim::Undecided;
        }
        return CornerAim::Split { side, align: corner_align(rect, side, at) };
    }
    let Some((parent, axis, _, second)) = tree.parent_split(area) else { return CornerAim::Undecided };
    let crossed = match axis {
        SplitterAxis::Horizontal if second => left && at.x < rect.pos.x,
        SplitterAxis::Horizontal => !left && at.x > rect.pos.x + rect.size.x,
        SplitterAxis::Vertical if second => up && at.y < rect.pos.y,
        SplitterAxis::Vertical => !up && at.y > rect.pos.y + rect.size.y,
    };
    if crossed {
        if let Some((_, a, b)) = tree.parts(parent) {
            let neighbour = if second { a } else { b };
            if tree.parts(neighbour).is_none() && neighbours.iter().any(|(id, r)| *id == neighbour && r.contains(at)) {
                return CornerAim::Join { neighbour };
            }
        }
    }
    CornerAim::Undecided
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabShell {
    #[deref]
    view: View,
    /// The dock can resume a draw after a child yields.
    #[rust]
    cameras_frame: Option<u64>,
    /// The Board pane and unit that opened the Arrange menu.
    #[rust]
    arrange_from: Option<(WidgetUid, fab_elec_core::BoardId)>,
    /// The editor shown alone over the workspace ([`crate::api::UiState::page`]), as laid out.
    #[rust]
    page: Option<Editor>,
    /// The workspace laid out, and its shape then ([`WorkspaceDef::shape`]).
    #[rust]
    shown: Option<(WorkspaceId, u64)>,
    /// The instance revision applied to the current dock layout. A layout load clears it.
    #[rust]
    instance_rev: Option<u64>,
    /// The opening plate's views until the dock creates their bodies.
    #[rust]
    sheet_restore: Option<SavedView2d>,
    #[rust]
    board_restore: Option<SavedView2d>,
    #[rust]
    scope_restore: std::collections::BTreeMap<u32, ScopeView>,
    /// Repeat Scope numbers seen in layouts. Their dock bodies can outlive the layout.
    #[rust]
    repeat_scopes: std::collections::BTreeSet<u32>,
    /// A layout loaded since the Plate views were bound ([`Self::bind_plates`]), and the list's
    /// revision they were bound at.
    #[rust(true)]
    plates_stale: bool,
    #[rust]
    plates_rev: Option<u64>,
    /// Its kind ([`WorkspaceDef::kind`]).
    #[rust]
    kind: Option<Workspace>,
    /// The areas on screen (the workspace's tree as last laid out, sash moves and tabs pressed
    /// since), and the one maximized.
    #[rust]
    areas: Option<AreaTree>,
    #[rust]
    maximized: Option<AreaId>,
    /// The area the last press landed in, with its workspace: a Reveal of a list no area near
    /// it holds puts it there ([`WorkspaceOp::Reveal`]).
    #[rust]
    pressed_area: Option<(WorkspaceId, AreaId)>,
    /// The dock area that currently holds dock focus in the shown workspace.
    #[rust]
    focused_area: Option<(WorkspaceId, AreaId)>,
    /// True when dock focus inside a `Viewport` area rests on its floating Parts/Part sidebar card.
    #[rust]
    focused_part_sidebar: bool,
    /// An editor whose area should take dock focus on the next layout load (after `Reveal` or `Split`).
    #[rust]
    focus_editor: Option<Editor>,
    /// The map the dock was last given, its fronts kept as tabs are pressed: the nubs and the
    /// menus read it.
    #[rust]
    layout: DockMap,
    /// A tab or a nub being dragged.
    #[rust]
    drag: Option<AreaDrag>,
    #[rust]
    corner: Option<CornerGesture>,
    /// What decided the recorder's area height last ([`Self::fit_transport`]).
    #[rust]
    transport_fit: Option<(bool, u64, Option<(usize, usize, bool)>, u64)>,
    /// The area whose menu is open.
    #[rust]
    area_menu: Option<AreaId>,
    /// The area whose new-tab menu is open.
    #[rust]
    add_menu: Option<AreaId>,
    /// Remembered top-level 3D mode (`Design`, `Print`, `Product`) per `Editor::Viewport` tab
    /// instance, so opening multiple 3D tabs in different modes preserves each tab's mode.
    #[rust]
    viewport_modes: HashMap<Instance, ViewportMenuMode>,
    /// Mode queued for a 3D tab being added or switched into `area` until `show_workspace` binds it.
    #[rust]
    pending_viewport_mode: Option<(AreaId, ViewportMenuMode)>,
    /// Last 3D viewport mode observed from `AppState`, used to keep toolbar switches synced into
    /// the active 3D tab's remembered mode.
    #[rust]
    last_viewport_mode: Option<ViewportMenuMode>,
    /// The dock's shown editors changed since the state last heard ([`Self::publish_screen`]).
    #[rust]
    screen_stale: bool,
    /// The window is under [`COMPACT`] wide: only the area in use shows, full size.
    #[rust]
    compact: bool,
    /// The Plate draws its header strip (in Mechanics): its nub is the strip's left end.
    #[rust]
    plate_strip: bool,
    /// The temporary layout's strip as last synced: its words and whether the AI opened it.
    #[rust]
    temp_strip: Option<(String, bool)>,
    #[rust]
    review_elec: bool,
    #[rust]
    review_proposals: Option<Weak<Vec<Arc<ProposalView>>>>,
    #[rust]
    review_notice: Option<Arc<str>>,
    #[rust]
    review_next: Option<Arc<(String, fab_elec_view::flow::NextStep)>>,
    /// At a phone's width, an editor asked for that no area held yet: the area its Reveal puts
    /// it in becomes the one in use.
    #[rust]
    follow: Option<Editor>,
    /// The window is under [`NARROW`] wide: pinned side columns keep at most a third.
    #[rust]
    narrow: bool,
    /// The width the narrow sashes were last fitted to.
    #[rust]
    narrow_fit: f64,
    /// Sliced and Force as the shell last saw them: when no area holds Analysis, it joins the
    /// stacks beside the parts/plates (Slice) or Slicer (Force) while the mode is on.
    #[rust]
    slice_shown: bool,
    #[rust]
    force_shown: bool,
    /// Deferred section to unfold inside `FabAnalysisPanel` once its dock body exists.
    #[rust]
    pending_analysis_section: Option<crate::ui::analysis_panel::AnalysisSection>,
    /// The mode's editor that came forward when its mode came on, until another tab of its
    /// stack is pressed.
    #[rust]
    extra_front: Vec<(AreaId, Editor)>,
    #[rust]
    part_side_offered: bool,
    #[rust]
    part_tab_shown: bool,
    #[rust]
    part_host: Option<AreaId>,
    #[rust]
    parts_side_offered: bool,
    #[rust]
    parts_tab_shown: bool,
    #[rust]
    parts_host: Option<AreaId>,
    /// View › Experimental's Arm and Scan, as the area menu offers their editors.
    #[rust]
    experimental: (bool, bool),
    /// A panel of a workspace to bring forward once that workspace's layout shows ([`ShowPanelIn`]).
    #[rust]
    panel_in: Option<(Workspace, Editor)>,
    /// The rails the Circuit's open Power flyout lists, by row ([`StripAction::PowerMenu`]).
    #[rust]
    power_rails: Vec<String>,
    #[rust]
    library_restored: bool,
    /// Place part asked for the Library editor: its search takes the keyboard after the next draw
    /// (the draw that brings the editor forward, or makes it).
    #[rust]
    library_search: bool,
    /// Opening or toggling the AI editor asks its composer input to take focus after the next draw.
    #[rust]
    focus_ai: bool,
    /// The window's width at the last draw.
    #[rust]
    width: f64,
    /// Files from outside dragged over the window, and where the pointer is: the chip saying
    /// what their drop does rides it ([`UiState::drop_chip`]).
    #[rust]
    file_drag: Option<(Vec<std::path::PathBuf>, DVec2)>,
    /// Active smooth collapse/maximize/restore animation for docked areas.
    #[rust]
    collapse_anim: Option<DockCollapseAnim>,
    /// Last laid-out size of `main.dock` (captured after `view.draw_walk` while its `RectArea` is live).
    #[rust]
    last_dock_size: DVec2,
    #[rust]
    chip_list: Option<DrawList2d>,
    #[live]
    draw_chip: DrawFabChip,
    #[live]
    draw_chip_text: DrawText,
    #[live]
    color_chip_text: Vec4f,
    #[live]
    color_chip_warn: Vec4f,
}

/// Below this width a pinned side column keeps at most a third of its split.
pub const NARROW: f64 = 1100.0;

/// Duration (seconds) of a docked area's smooth collapse/maximize/restore glide.
const DOCK_COLLAPSE_SECS: f64 = 0.28;
/// Smooth S-curve ease-in-out for dock splitter animations (responsive start, fluid glide, soft settle).
const DOCK_COLLAPSE_EASE: makepad_widgets_core::animator::Ease = makepad_widgets_core::animator::Ease::InOutQuad;

struct ClosedSplit {
    split_id: AreaId,
    collapse_a: bool,
    closing_areas: Vec<AreaId>,
    closing_tabs: Vec<LiveId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DockAnimKind {
    Close,
    Maximize(AreaId),
    Restore(AreaId),
}

struct AnimatedSplit {
    splitter_dock_id: LiveId,
    side_a: bool,
    start_pane: f64,
    end_pane: f64,
}

struct DockCollapseAnim {
    kind: DockAnimKind,
    target: WorkspaceDef,
    splits: Vec<AnimatedSplit>,
    closing_areas: Vec<AreaId>,
    closing_tabs: Vec<LiveId>,
    duration: f64,
    elapsed: f64,
    last_time: Option<f64>,
    next_frame: NextFrame,
}

struct AncestorSplit {
    split_id: AreaId,
    axis: SplitterAxis,
    align: SplitterAlign,
    /// True when the sibling pane being collapsed/expanded is side A (`target` lives in side B).
    side_a: bool,
}

/// Collects every ancestor split along the path from root down to `target` (root-to-leaf order).
fn ancestor_splits_of(tree: &AreaTree, target: AreaId) -> Vec<AncestorSplit> {
    fn walk(tree: &AreaTree, target: AreaId, out: &mut Vec<AncestorSplit>) -> bool {
        match tree {
            AreaTree::Area { id, .. } => *id == target,
            AreaTree::Split { id, axis, align, a, b } => {
                if walk(a, target, out) {
                    out.push(AncestorSplit { split_id: *id, axis: *axis, align: *align, side_a: false });
                    true
                } else if walk(b, target, out) {
                    out.push(AncestorSplit { split_id: *id, axis: *axis, align: *align, side_a: true });
                    true
                } else {
                    false
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(tree, target, &mut out);
    out.reverse();
    out
}

fn collect_other_areas_and_tabs(tree: &AreaTree, keep: AreaId, areas: &mut Vec<AreaId>, tabs: &mut Vec<LiveId>) {
    match tree {
        AreaTree::Area { id, tabs: insts, .. } => {
            if *id != keep {
                areas.push(*id);
                for inst in insts {
                    tabs.push(inst.tab());
                }
            }
        }
        AreaTree::Split { a, b, .. } => {
            collect_other_areas_and_tabs(a, keep, areas, tabs);
            collect_other_areas_and_tabs(b, keep, areas, tabs);
        }
    }
}

/// Mirrors `Splitter::resolve()` for Fab's dock sash floors so Restore animations land on the exact
/// un-maximized pixel position with zero jump on commit.
fn resolve_dock_split_pos(axis: SplitterAxis, align: SplitterAlign, span: f64) -> f64 {
    let span = span.max(0.0);
    let asked = match align {
        SplitterAlign::FromA(p) => p,
        SplitterAlign::FromB(p) => span - p,
        SplitterAlign::Weighted(w) => w * span,
    };
    let (min_a, min_b) = match axis {
        SplitterAxis::Horizontal => (FIRST_PANE_WIDTH, SECOND_PANE_FLOOR),
        SplitterAxis::Vertical => (FIRST_PANE_HEIGHT, SECOND_PANE_FLOOR),
    };
    let ceiling = span - min_b;
    if min_a <= ceiling {
        asked.clamp(min_a, ceiling)
    } else {
        span * 0.5
    }
}

fn collect_area_ids_and_tabs(tree: &AreaTree, areas: &mut Vec<AreaId>, tabs: &mut Vec<LiveId>) {
    match tree {
        AreaTree::Area { id, tabs: insts, .. } => {
            areas.push(*id);
            for inst in insts {
                tabs.push(inst.tab());
            }
        }
        AreaTree::Split { a, b, .. } => {
            collect_area_ids_and_tabs(a, areas, tabs);
            collect_area_ids_and_tabs(b, areas, tabs);
        }
    }
}

/// Structural equality between two area subtrees: matches area/split ids, axes, and tab lists
/// while tolerating sash `align` or front-tab `selected` drift on unrelated surviving branches.
fn same_tree_structure(a: &AreaTree, b: &AreaTree) -> bool {
    match (a, b) {
        (AreaTree::Area { id, tabs, .. }, AreaTree::Area { id: id2, tabs: tabs2, .. }) => {
            id == id2 && tabs == tabs2
        }
        (
            AreaTree::Split { id, axis, a: la, b: lb, .. },
            AreaTree::Split { id: id2, axis: axis2, a: ra, b: rb, .. },
        ) => id == id2 && axis == axis2 && same_tree_structure(la, ra) && same_tree_structure(lb, rb),
        _ => false,
    }
}

/// Detects when `new` is produced from `old` by collapsing one side of a single split
/// (the exact structural diff of closing a docked area), returning that split's id,
/// which side collapses (`collapse_a`), and all areas/tabs inside the closing side.
fn diff_closed_split(old: &AreaTree, new: &AreaTree) -> Option<ClosedSplit> {
    let AreaTree::Split { id, axis, a, b, .. } = old else {
        return None;
    };
    if same_tree_structure(b, new) {
        let mut closing_areas = Vec::new();
        let mut closing_tabs = Vec::new();
        collect_area_ids_and_tabs(a, &mut closing_areas, &mut closing_tabs);
        return Some(ClosedSplit {
            split_id: *id,
            collapse_a: true,
            closing_areas,
            closing_tabs,
        });
    }
    if same_tree_structure(a, new) {
        let mut closing_areas = Vec::new();
        let mut closing_tabs = Vec::new();
        collect_area_ids_and_tabs(b, &mut closing_areas, &mut closing_tabs);
        return Some(ClosedSplit {
            split_id: *id,
            collapse_a: false,
            closing_areas,
            closing_tabs,
        });
    }
    let AreaTree::Split { id: nid, axis: naxis, a: na, b: nb, .. } = new else {
        return None;
    };
    if id != nid || axis != naxis {
        return None;
    }
    if same_tree_structure(b, nb) {
        diff_closed_split(a, na)
    } else if same_tree_structure(a, na) {
        diff_closed_split(b, nb)
    } else {
        None
    }
}

const ELECTRONICS_PANELS: &[(Editor, fn(&WidgetRef, &mut Cx))] = &[
    (Editor::Board, |body, cx| { if let Some(mut pane) = body.borrow_mut::<BoardPane>() { pane.release(cx); } }),
    (Editor::Circuit, |body, cx| { if let Some(mut view) = body.borrow_mut::<ExplorerView>() { view.release(cx); } }),
];

/// Bodies that fit their content to their area when a layout is applied (a press of a layout or
/// its reset, never a sash drag; V9).
const ELECTRONICS_FIT: &[(Editor, fn(&WidgetRef, &mut Cx))] = &[
    (Editor::Board, |body, cx| { if let Some(mut pane) = body.borrow_mut::<BoardPane>() { pane.fit_when_shown(cx); } }),
    (Editor::Circuit, |body, cx| { if let Some(mut view) = body.borrow_mut::<ExplorerView>() { view.fit_when_shown(cx); } }),
];

/// Bodies to park when a layout switch leaves them off screen: each keeps its slot and state and
/// gives back what it holds on the GPU. O(entries) per load.
const ELECTRONICS_PARK: &[(Editor, fn(&WidgetRef, &mut Cx))] = &[
    (Editor::Device, |body, cx| {
        if let Some(mut device) = body.borrow_mut::<FabDevice3d>() { device.park(cx); }
    }),
];

impl FabShell {
    /// A focus from any electronics view (a Checks row, the explorer, code, the board itself) to
    /// the board pane, shown or dormant: it glides to what is focused (it ignores its own focuses
    /// and selections off its board) and lights the focused net of its board, or none for a focus
    /// that is no net. O(1) per focus action here; the pane's own cost is in `answer_focus`.
    /// The Circuit strip's Undo and Redo: the app's one history, sent as the caption's buttons
    /// send it. A dock lookup and two button lookups per action pass in the Electronics workspace.
    fn circuit_strip_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = Editor::Circuit.tab();
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        if body.button(cx, ids!(a_undo)).clicked(actions) {
            cx.action(ShellAction::Command("undo".into()));
        }
        if body.button(cx, ids!(a_redo)).clicked(actions) {
            cx.action(ShellAction::Command("redo".into()));
        }
    }

    /// Restores the Library once when its panel is ready. Saves user changes to its lists or place.
    fn library_prefs(&mut self, cx: &mut Cx, actions: &Actions, workspaces: Option<&Workspaces>) {
        use fab_elec_view::library::{EntryKey, LibraryAction, LibraryPanel};

        if let Some(workspaces) = workspaces.filter(|_| !self.library_restored) {
            let circuit = self.view.dock(cx, ids!(main.dock)).item(Editor::Circuit.tab());
            let panel = circuit.widget(cx, ids!(lib_open.library));
            let widgets = (circuit.borrow_mut::<ExplorerView>(), panel.borrow_mut::<LibraryPanel>());
            if let (Some(mut view), Some(mut library)) = widgets {
                let (pinned, recent) = crate::view_prefs::load_library();
                let keys = |pairs: Vec<(String, String)>| {
                    pairs.into_iter().map(|(lib, name)| EntryKey { lib, name }).collect()
                };
                library.set_remembered(cx, keys(pinned), keys(recent));
                let state = workspaces.instance_state(Instance::first(Editor::Circuit));
                view.set_library_place(cx, state.tools_left, !state.tools);
                self.library_restored = true;
            }
        }
        for action in actions.iter().filter_map(|a| a.downcast_ref::<LibraryAction>()) {
            match action {
                LibraryAction::Remember { pinned, recent } => {
                    // the Library editor's changes reach the float (the editor takes the float's)
                    let circuit = self.view.dock(cx, ids!(main.dock)).item(Editor::Circuit.tab());
                    if let Some(mut library) = circuit.widget(cx, ids!(lib_open.library)).borrow_mut::<LibraryPanel>() {
                        library.set_remembered(cx, pinned.clone(), recent.clone());
                    }
                    let pairs = |keys: &[EntryKey]| {
                        keys.iter().map(|key| (key.lib.clone(), key.name.clone())).collect::<Vec<_>>()
                    };
                    crate::view_prefs::save_library(&pairs(pinned), &pairs(recent));
                }
                LibraryAction::Place { left, folded } => cx.action(ShellAction::EditWorkspaces(ListOp::Region {
                    instance: Instance::first(Editor::Circuit), tools: Some(!*folded), left: Some(*left),
                })),
                LibraryAction::Arm(_) | LibraryAction::ChooseParts => {}
            }
        }
    }

    /// Open the Circuit's Power flyout to the button's right and return the picked rail or flag.
    fn power_flyout(&mut self, cx: &mut Cx, actions: &Actions) {
        for action in actions.iter().filter_map(|a| a.downcast_ref::<StripAction>()) {
            if let StripAction::PowerMenu { rails, has_power_flag, anchor } = action {
                self.power_rails = rails.iter().map(|(name, _)| name.clone()).collect();
                let mut items: Vec<_> = rails.iter().enumerate()
                    .map(|(i, (name, note))| MenuItem::new(LiveId(i as u64 + 1), name).note(note)).collect();
                if *has_power_flag {
                    if !items.is_empty() { items.push(MenuItem::sep()); }
                    items.push(MenuItem::new(live_id!(circuit_power_flag), "Power flag").note("supply from off the board"));
                }
                let at = Rect { pos: dvec2(anchor.pos.x + anchor.size.x + 4.0, anchor.pos.y), size: dvec2(0.0, 0.0) };
                open_menu(cx, live_id!(circuit_power), items, at, MenuPlace::At);
            }
        }
        if let Some(row) = menu_picked(actions, live_id!(circuit_power)) {
            if row == live_id!(circuit_power_flag) {
                cx.action(StripAction::PowerFlag);
            } else if let Some(name) = (row.0 as usize).checked_sub(1).and_then(|i| self.power_rails.get(i)) {
                cx.action(StripAction::Rail(name.clone()));
            }
        }
    }

    /// The Board opens its flyouts beside their buttons. An Arrange pick returns only
    /// to the pane and board that requested it, even when a second Board view is open.
    fn board_flyouts(&mut self, cx: &mut Cx, actions: &Actions) {
        for action in actions.iter().filter_map(|a| a.downcast_ref::<BoardStripAction>()) {
            let (owner, items, anchor) = match action {
                BoardStripAction::MethodMenu { rows, anchor } => {
                    let items = rows.iter().enumerate()
                        .map(|(i, (name, on))| MenuItem::new(LiveId(i as u64 + 1), *name).radio(*on)).collect();
                    (live_id!(board_route_method), items, anchor)
                }
                BoardStripAction::ArrangeMenu { pane, unit, enabled, anchor } => {
                    self.arrange_from = Some((*pane, *unit));
                    let items = ARRANGEMENTS.iter().enumerate()
                        .map(|(i, (name, _))| MenuItem::new(LiveId(i as u64 + 1), *name).enabled_if(enabled[i])).collect();
                    (live_id!(board_arrange), items, anchor)
                }
                _ => continue,
            };
            let at = Rect { pos: dvec2(anchor.pos.x + anchor.size.x + 4.0, anchor.pos.y), size: dvec2(0.0, 0.0) };
            open_menu(cx, owner, items, at, MenuPlace::At);
        }
        if let Some(LiveId(row)) = menu_picked(actions, live_id!(board_route_method)) {
            if let Some(i) = (row as usize).checked_sub(1) {
                cx.action(BoardStripAction::Method(i));
            }
        }
        if let Some(LiveId(row)) = menu_picked(actions, live_id!(board_arrange)) {
            if let (Some((pane, unit)), Some((_, command))) = (self.arrange_from.take(), (row as usize).checked_sub(1).and_then(|i| ARRANGEMENTS.get(i))) {
                cx.action(BoardStripAction::Arrange { pane, unit, command: *command });
            }
        }
    }

    fn answer_board_focus(&mut self, cx: &mut Cx, focus: &fab_elec_design::Focus) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = Editor::Board.tab();
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut pane) = body.borrow_mut::<fab_elec_view::board::BoardPane>() else { return };
        pane.answer_focus(cx, focus);
        let unit = pane.drawing().map(|draw| draw.unit);
        let net = match &focus.sel {
            fab_elec_core::Sel::Net(net) if Some(net.board) == unit => Some(net.net),
            _ => None,
        };
        pane.set_lit_net(cx, net);
    }

    /// Another view selected a group of parts (the schematic's box or its shift-clicks): the board
    /// pane selects the same parts, so its Place and arrange tools take them. O(selected).
    fn answer_board_group(&mut self, cx: &mut Cx, selected: &[fab_elec_core::Sel]) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = Editor::Board.tab();
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut pane) = body.borrow_mut::<fab_elec_view::board::BoardPane>() else { return };
        pane.set_selection(cx, selected);
    }

    /// A view cleared the selection: the board pane clears its own and its lit net.
    fn answer_board_unfocus(&mut self, cx: &mut Cx) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = Editor::Board.tab();
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut pane) = body.borrow_mut::<fab_elec_view::board::BoardPane>() else { return };
        pane.set_selection(cx, &[]);
        pane.set_lit_net(cx, None);
    }

    /// The Scope's selection lane follows the views' selection (V8.3).
    fn scope_follows(&mut self, cx: &mut Cx, sel: Option<&fab_elec_core::Sel>) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = Editor::Scope.tab();
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut scope) = body.borrow_mut::<fab_elec_view::instruments::logic_view::LogicScope>() else { return };
        scope.follow_selection(cx, sel);
    }

    /// Highlights the net's lane in the Scope (the one whose dock tab is `tab`) once it is
    /// available; `show` also brings the Scope forward (an explicit Scope button), a plain click on
    /// a wire never does.
    fn open_in_scope(&mut self, cx: &mut Cx, tab: LiveId, net: &str, show: bool) {
        if show {
            self.show_panel(cx, Editor::Scope);
        }
        let dock = self.view.dock(cx, ids!(main.dock));
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut scope) = body.borrow_mut::<fab_elec_view::instruments::logic_view::LogicScope>() else { return };
        scope.show_lane(cx, net);
    }

    /// Includes a tab body retained by the dock while another workspace is on screen.
    fn resident_body(&self, cx: &mut Cx, editor: Editor) -> WidgetRef {
        self.view.dock(cx, ids!(main.dock)).borrow_mut()
            .and_then(|mut dock| dock.items().get(&editor.tab()).map(|(_, body)| body.clone()))
            .unwrap_or_default()
    }

    fn resident_scopes(&self, cx: &mut Cx) -> Vec<(u32, WidgetRef)> {
        let dock = self.view.dock(cx, ids!(main.dock));
        let Some(mut dock) = dock.borrow_mut() else { return Vec::new() };
        let items = dock.items();
        std::iter::once(0).chain(self.repeat_scopes.iter().copied()).filter_map(|n| {
            let tab = Instance { editor: Editor::Scope, n }.tab();
            items.get(&tab).map(|(_, body)| (n, body.clone()))
        }).collect()
    }

    pub fn elec_views(&mut self, cx: &mut Cx) -> (Option<SavedView2d>, Option<SavedView2d>, Vec<(u32, ScopeView)>) {
        let sheet = self.resident_body(cx, Editor::Circuit).borrow::<ExplorerView>()
            .map_or(self.sheet_restore, |body| body.held_view());
        let board = self.resident_body(cx, Editor::Board).borrow::<BoardPane>()
            .map_or(self.board_restore, |body| body.held_view());
        let mut scopes = self.scope_restore.clone();
        for (n, body) in self.resident_scopes(cx) {
            if let Some(view) = body.borrow::<LogicScope>().and_then(|scope| scope.held_view(cx)) {
                scopes.entry(n).or_insert(view);
            }
        }
        (sheet, board, scopes.into_iter().collect())
    }

    pub fn restore_elec_views(&mut self, cx: &mut Cx, sheet: Option<SavedView2d>, board: Option<SavedView2d>, scopes: Vec<(u32, ScopeView)>) {
        self.sheet_restore = sheet;
        self.board_restore = board;
        self.scope_restore = scopes.into_iter().collect();
        self.hand_over_elec_views(cx, true);
    }

    /// At a switch, even an empty view supersedes the previous plate's. After a dock load,
    /// deliver any views that were waiting for a body.
    fn hand_over_elec_views(&mut self, cx: &mut Cx, switched: bool) {
        if switched || self.sheet_restore.is_some() {
            if let Some(mut body) = self.resident_body(cx, Editor::Circuit).borrow_mut::<ExplorerView>() {
                body.restore_view(cx, self.sheet_restore.take());
            }
        }
        if switched || self.board_restore.is_some() {
            if let Some(mut body) = self.resident_body(cx, Editor::Board).borrow_mut::<BoardPane>() {
                body.restore_view(cx, self.board_restore.take());
            }
        }
        if switched || !self.scope_restore.is_empty() {
            for (n, body) in self.resident_scopes(cx) {
                if let Some(mut scope) = body.borrow_mut::<LogicScope>() {
                    let view = self.scope_restore.remove(&n);
                    if switched || view.is_some() {
                        scope.restore_view(cx, view);
                    }
                }
            }
        }
    }

    /// Release electronics panes the load will drop because Drop has no Cx.
    /// The check costs O(electronics panels) map lookups per layout load, nothing per frame.
    fn load_layout(&mut self, cx: &mut Cx, map: DockMap) {
        let dock = self.view.dock(cx, ids!(main.dock));
        for &(panel, release) in ELECTRONICS_PANELS {
            let drops = match map.get(&panel.tab()) {
                Some(DockItem::Tab { kind, .. }) => *kind != panel.kind(),
                None => false,
                Some(_) => true,
            };
            if !drops {
                continue;
            }
            let mut body = dock.item(panel.tab());
            if body.is_empty() {
                // `item` hides dormant bodies; an id reused after another workspace still drops one.
                body = dock.borrow_mut().and_then(|mut dock| {
                    dock.items().get(&panel.tab()).map(|(_, body)| body.clone())
                }).unwrap_or_default();
            }
            release(&body, cx);
        }
        for &(panel, park) in ELECTRONICS_PARK {
            if dock.contains_item(panel.tab()) && !map.contains_key(&panel.tab()) {
                park(&dock.item(panel.tab()), cx);
            }
        }
        dock.load_state_preserving_items(cx, map.clone());
        self.hand_over_elec_views(cx, false);
        self.layout = map;
        self.instance_rev = None;
        self.screen_stale = true;
        self.plates_stale = true;
        self.transport_fit = None;
        self.narrow_fit = self.width;
        self.nubs(cx);
    }

    fn apply_layout(&mut self, cx: &mut Cx, map: DockMap) {
        self.load_layout(cx, map);
        self.view.redraw(cx);
    }

    /// An electronics editor is in one of the areas.
    fn shows_elec(&self) -> bool {
        self.areas.as_ref().is_some_and(|tree| tree.any_instance(&|i| i.editor.family() == Some(Family::Electronics)))
    }

    /// The Schematic and Board that `tree` shows fit their new areas at their next draw. Called
    /// when a layout is applied; a body not made yet fits on its first draw anyway. A plate's
    /// saved view not shown yet places them instead, the first time (7b). O(areas) lookups per
    /// applied layout.
    fn fit_elec_views(&mut self, cx: &mut Cx, tree: &AreaTree) {
        for &(panel, fit) in ELECTRONICS_FIT {
            if tree.area_of_tab(panel.tab()).is_none() {
                continue;
            }
            fit(&self.resident_body(cx, panel), cx);
        }
    }

    fn mode_extras(&self, _tree: &AreaTree) -> Vec<(Editor, Editor, bool)> {
        // Printability analysis now lives inside the 3D view (`PlateMode::Analysis`), so no
        // transient `Editor::Analysis` dock tab is injected behind other editors.
        Vec::new()
    }

    fn open_analysis_section(&mut self, cx: &mut Cx, section: crate::ui::analysis_panel::AnalysisSection) {
        let body = self.view.dock(cx, ids!(main.dock)).item(Editor::Analysis.tab());
        if let Some(mut panel) = body.borrow_mut::<crate::ui::analysis_panel::FabAnalysisPanel>() {
            panel.open_section(cx, section);
            self.pending_analysis_section = None;
        } else {
            self.pending_analysis_section = Some(section);
        };
    }

    fn bring_existing_analysis_forward(&mut self, cx: &mut Cx) {
        let tab = Editor::Analysis.tab();
        let Some(area) = self.areas.as_ref().and_then(|t| t.showing(Editor::Analysis)) else {
            return;
        };
        let Some(instance) = self.areas.as_ref().and_then(|t| t.instance_of_tab(tab)) else {
            return;
        };
        if self.areas.as_ref().and_then(|t| t.instance(area)) == Some(instance) {
            return;
        }
        self.view.dock(cx, ids!(main.dock)).select_tab(cx, tab);
        if let Some(set) = self.set_of_tab(tab) {
            if let Some(DockItem::Tabs { tabs, selected, .. }) = self.layout.get_mut(&set) {
                if let Some(k) = tabs.iter().position(|t| *t == tab) {
                    *selected = k;
                }
            }
        }
        if let Some(tree) = &mut self.areas {
            let op = WorkspaceOp::Select { area, instance };
            if tree.apply(op).is_ok() {
                cx.action(ShellAction::EditAreas(op));
            }
        }
        self.screen_stale = true;
        self.nubs(cx);
    }

    fn front_extra(&mut self, area: AreaId, editor: Editor) {
        self.extra_front.retain(|(a, e)| *a != area && *e != editor);
        self.extra_front.push((area, editor));
    }

    fn mode_changed(&mut self, tree: &AreaTree, beside: Editor, editor: Editor, on: bool) {
        self.extra_front.retain(|(_, e)| *e != editor);
        if on && !tree.any_instance(&|i| i.editor == editor) {
            if let Some(area) = tree.showing(beside) {
                self.front_extra(area, editor);
            }
        }
    }

    /// `tree` as the dock shows it now (the modes' editors, the window's width, the area
    /// maximized), the drag's `ghost` where its drop would put them. O(areas + tabs).
    fn present_now(&mut self, tree: &AreaTree, ghost: &[Instance]) -> DockMap {
        self.repeat_scopes.extend(tree.instances().into_iter().filter_map(|(_, i)| {
            (i.editor == Editor::Scope && i.n != 0).then_some(i.n)
        }));
        let extra = self.mode_extras(tree);
        let narrow = (self.narrow && self.width > 0.0).then_some(self.width);
        let mut area_extras = Vec::new();
        if let Some(area) = self.parts_host {
            area_extras.push((area, Editor::Parts, self.extra_front.contains(&(area, Editor::Parts))));
        }
        if let Some(area) = self.part_host {
            area_extras.push((area, Editor::Part, self.extra_front.contains(&(area, Editor::Part))));
        }
        Present { extra: &extra, ghost, narrow, maximized: self.alone(tree), page: self.page }.with_area_extras(tree, &area_extras)
    }

    /// The area shown alone: at a phone's width the one in use (the last pressed or picked in
    /// Areas here, else the maximized one, else the first a view fronts, else the first), else
    /// the maximized one. O(areas).
    fn alone(&self, tree: &AreaTree) -> Option<AreaId> {
        self.alone_for(tree, self.shown.map(|(id, _)| id), self.maximized, None)
    }

    fn alone_for(&self, tree: &AreaTree, ws: Option<WorkspaceId>, maximized: Option<AreaId>,
                 follow: Option<Editor>) -> Option<AreaId> {
        if !self.compact { return maximized; }
        let pressed = follow.and_then(|e| tree.showing(e)).or_else(|| {
            self.pressed_area.filter(|(id, _)| Some(*id) == ws).map(|(_, area)| area)
        });
        preferred_area(tree, None, &|id, tabs, selected| {
            if Some(id) == pressed { 0 }
            else if Some(id) == maximized { 1 }
            else if tabs.get(selected).is_some_and(|i| i.editor == Editor::Viewport) { 2 }
            else if tabs.get(selected).is_some_and(|i| i.editor.keeps_corner()) { 3 }
            else { 4 }
        }).map(|(_, area)| area)
    }

    /// Set placement before any layout load so the dock constructs the final tab sets once.
    /// A width-only change uses the returned flags to edit just the existing tab bar.
    fn update_part_placement(&mut self, state: &mut AppState, upcoming: Option<&WorkspaceDef>) -> (bool, bool) {
        let fresh = upcoming.is_some_and(|d| self.shown.is_none_or(|(id, _)| id != d.id));
        let (tree, alone) = if let Some(d) = upcoming {
            (&d.tree, self.alone_for(&d.tree, Some(d.id), d.maximized, self.follow))
        } else if let Some(tree) = &self.areas {
            (tree, self.alone(tree))
        } else {
            return (false, false);
        };
        let tests_take_side = state.print.test_mode || (state.ui.tests_sidebar && !state.test_prints.is_empty());
        let parts_was_front = self.parts_host.is_some_and(|a| self.extra_front.contains(&(a, Editor::Parts)));
        let part_was_front = self.part_host.is_some_and(|a| self.extra_front.contains(&(a, Editor::Part)));
        let next_parts = side_placement(Editor::Parts, tree, self.width, self.narrow, alone, state.ui.mode(), tests_take_side,
            self.page, !fresh && self.parts_side_offered, false, !fresh && parts_was_front);
        let next_part = side_placement(Editor::Part, tree, self.width, self.narrow, alone, state.ui.mode(), tests_take_side,
            self.page, !fresh && self.part_side_offered, !fresh && state.ui.part_side_shown, !fresh && part_was_front);

        self.parts_side_offered = next_parts.offered;
        state.ui.parts_side_offered = next_parts.offered;
        if !next_parts.offered { state.ui.parts_side_shown = false; }
        if next_parts.open_sidebar {
            state.ui.parts_sidebar = true;
            state.ui.part_sidebar = true;
            state.ui.part_side_tab = crate::api::PartSideTab::Parts;
        }
        let parts_changed = next_parts.want_tab != self.parts_tab_shown || next_parts.host != self.parts_host;
        if parts_changed || fresh {
            self.extra_front.retain(|(_, e)| *e != Editor::Parts);
            if let Some(area) = next_parts.host.filter(|_| next_parts.forward || (!fresh && parts_was_front)) {
                self.front_extra(area, Editor::Parts);
            }
        }
        self.parts_host = next_parts.host;
        self.parts_tab_shown = next_parts.want_tab;

        self.part_side_offered = next_part.offered;
        state.ui.part_side_offered = next_part.offered;
        if !next_part.offered { state.ui.part_side_shown = false; }
        if next_part.open_sidebar {
            state.ui.part_sidebar = true;
            state.ui.parts_sidebar = true;
            state.ui.part_side_tab = crate::api::PartSideTab::Part;
        }
        let part_changed = next_part.want_tab != self.part_tab_shown || next_part.host != self.part_host;
        if part_changed || fresh {
            self.extra_front.retain(|(_, e)| *e != Editor::Part);
            if let Some(area) = next_part.host.filter(|_| next_part.forward || (!fresh && part_was_front)) {
                self.front_extra(area, Editor::Part);
            }
        }
        self.part_host = next_part.host;
        self.part_tab_shown = next_part.want_tab;
        (parts_changed, part_changed)
    }

    fn sync_transient_side_tab(&mut self, cx: &mut Cx, editor: Editor, old_host: Option<AreaId>, new_host: Option<AreaId>) {
        let Some(tree) = self.areas.clone() else { return };
        let dock = self.view.dock(cx, ids!(main.dock));
        let tab = editor.tab();
        if !tree.any_instance(&|i| i.tab() == tab) {
            if let Some(set) = self.set_of_tab(tab) {
                let area = old_host.filter(|a| tree.stack_of(*a).is_some()).or_else(|| self.area_of_set(set));
                let underlying = area.and_then(|a| tree.instance(a));
                if let Some(DockItem::Tabs { tabs, selected, hide_tab_bar, .. }) = self.layout.get_mut(&set) {
                    let front = tabs.get(*selected).copied();
                    dock.close_tab_preserving_item(cx, tab);
                    tabs.retain(|t| *t != tab);
                    let restore = if front == Some(tab) { underlying.map(Instance::tab) } else { front };
                    if let Some(k) = restore.and_then(|t| tabs.iter().position(|x| *x == t)) {
                        *selected = k;
                        if front == Some(tab) { dock.bring_tab_to_front(cx, tabs[k]); }
                    } else {
                        *selected = (*selected).min(tabs.len().saturating_sub(1));
                    }
                    let hidden = tabs.len() == 1 && underlying.is_some_and(|i| i.editor.bare_alone());
                    if *hide_tab_bar != hidden {
                        *hide_tab_bar = hidden;
                        dock.set_tab_bar_hidden(cx, set, hidden);
                    }
                }
                self.layout.remove(&tab);
            }
        }
        if let Some(area) = new_host {
            let set = if self.alone(&tree) == Some(area) || tree.id() == area { live_id!(root) } else { area.area_live_id() };
            if let Some(DockItem::Tabs { tabs, selected, hide_tab_bar, .. }) = self.layout.get_mut(&set) {
                let after = match editor {
                    Editor::Parts => tabs.iter().position(|t| *t == Editor::Plates.tab()),
                    Editor::Part => tabs.iter().position(|t| *t == Editor::Parts.tab()),
                    _ => None,
                };
                let at = after.map_or(tabs.len(), |k| k + 1);
                let kind = editor.kind();
                let template = live_id!(PermanentTab);
                let name = editor.name().to_owned();
                dock.create_tab(cx, set, tab, kind, name.clone(), template, after);
                tabs.insert(at, tab);
                if self.extra_front.contains(&(area, editor)) {
                    *selected = at;
                    dock.bring_tab_to_front(cx, tab);
                } else if at <= *selected {
                    *selected += 1;
                }
                if *hide_tab_bar {
                    *hide_tab_bar = false;
                    dock.set_tab_bar_hidden(cx, set, false);
                }
                self.layout.insert(tab, DockItem::Tab { kind, name, template });
            }
        }
    }

    /// Keep the existing tab bar and every sash alive, including the one under the pointer.
    fn sync_part_placement(&mut self, cx: &mut Cx, state: &mut AppState) {
        let old_parts_host = self.parts_host;
        let old_part_host = self.part_host;
        let (parts_changed, part_changed) = self.update_part_placement(state, None);
        if !parts_changed && !part_changed { return; }
        if self.areas.is_none() { return; }
        let new_parts_host = self.parts_host;
        let new_part_host = self.part_host;
        if parts_changed {
            self.sync_transient_side_tab(cx, Editor::Parts, old_parts_host, new_parts_host);
        }
        if part_changed {
            self.sync_transient_side_tab(cx, Editor::Part, old_part_host, new_part_host);
        }
        let dock = self.view.dock(cx, ids!(main.dock));
        self.screen_stale = true;
        self.nubs(cx);
        dock.redraw(cx);
    }

    /// A signal can reach a layout without a viewport to invalidate. Request a draw then,
    /// and bind changed rows only as they are drawn. Unchanged identities cost O(1).
    fn sync_review(&mut self, cx: &mut Cx, drawing: bool) {
        let live = cx.get_global_ref::<ElecLive>().filter(|_| self.review_elec);
        let proposals = live.filter(|l| !l.proposals_reloading && !l.snap.proposals.is_empty()).map(|l| &l.snap.proposals);
        let notice = live.and_then(|l| l.ended_proposals.as_ref());
        let next = live.filter(|l| !l.proposals_reloading && l.snap.proposals.is_empty())
            .and_then(|_| cx.get_global_ref::<ReviewNext>()).and_then(|n| n.0.as_ref());
        if next.map(Arc::as_ptr) == self.review_next.as_ref().map(Arc::as_ptr)
            && proposals.map(Arc::as_ptr) == self.review_proposals.as_ref().map(Weak::as_ptr)
            && notice.map(Arc::as_ptr) == self.review_notice.as_ref().map(Arc::as_ptr) {
            return;
        }
        if !drawing {
            self.view.area().redraw(cx);
            return;
        }
        let was_visible = self.review_proposals.is_some() || self.review_notice.is_some() || self.review_next.is_some();
        self.review_next = next.cloned();
        let proposals = proposals.cloned();
        self.review_proposals = proposals.as_ref().map(Arc::downgrade);
        self.review_notice = notice.cloned();
        let area = self.view.view(cx, ids!(main.review_area));
        let visible = proposals.is_some() || self.review_notice.is_some() || self.review_next.is_some();
        if visible != was_visible {
            area.set_visible(cx, visible);
            self.view.area().redraw(cx);
        }
        let widget = area.widget(cx, ids!(review));
        if let Some(mut strip) = widget.borrow_mut::<ReviewStrip>() {
            strip.sync_next(cx, self.review_next.as_deref());
            strip.sync(cx, proposals.as_ref().map_or(&[], |p| p.as_slice()), self.review_notice.clone());
        };
    }

    /// The temporary layout's strip shown with `strip`'s words (the spark in the AI's colour when
    /// the AI opened it), or hidden. On a change only.
    fn sync_temp_strip(&mut self, cx: &mut Cx, strip: Option<(String, bool)>) {
        let view = self.view.view(cx, ids!(main.temp_strip));
        view.set_visible(cx, strip.is_some());
        if let Some((words, ai)) = &strip {
            view.label(cx, ids!(note)).set_text(cx, words);
            let color = if *ai {
                let ai = fab_elec_view::canvas::looks::Tokens::for_theme(base_theme(cx) != BaseTheme::Light).ai;
                vec4(ai[0], ai[1], ai[2], ai[3])
            } else {
                self.color_chip_text
            };
            let mut spark = view.widget(cx, ids!(spark));
            script_apply_eval!(cx, spark, { draw_icon +: { color: #(color) } });
        }
        self.temp_strip = strip;
        self.view.redraw(cx);
    }

    fn effective_maximized(&self) -> Option<AreaId> {
        self.collapse_anim.as_ref().map_or(self.maximized, |a| a.target.maximized)
    }

    fn is_closing_area(&self, area: AreaId) -> bool {
        self.collapse_anim.as_ref().is_some_and(|a| a.closing_areas.contains(&area))
    }

    fn is_closing_tab(&self, tab: LiveId) -> bool {
        self.collapse_anim.as_ref().is_some_and(|a| a.closing_tabs.contains(&tab))
    }

    fn extend_closing_tabs_from_layout(&self, closing_areas: &[AreaId], closing_tabs: &mut Vec<LiveId>) {
        for (set, item) in &self.layout {
            if let DockItem::Tabs { tabs, .. } = item {
                if self.area_of_set(*set).is_some_and(|a| closing_areas.contains(&a)) {
                    for &tab in tabs {
                        if !closing_tabs.contains(&tab) {
                            closing_tabs.push(tab);
                        }
                    }
                }
            }
        }
    }

    /// Cancels an active dock splitter animation without committing its target tree,
    /// restoring normal splitter clamping.
    fn cancel_collapse(&mut self, cx: &mut Cx) {
        if let Some(anim) = self.collapse_anim.take() {
            let dock = self.view.dock(cx, ids!(main.dock));
            for split in &anim.splits {
                dock.set_splitter_unclamp(cx, split.splitter_dock_id, false);
            }
            if let DockAnimKind::Restore(prev) = anim.kind {
                self.maximized = Some(prev);
            }
        }
    }

    /// Starts a smooth eased dock splitter animation for closing a docked area, maximizing an
    /// area, restoring a maximized area, or reversing a maximize/restore mid-flight.
    fn try_start_collapse(&mut self, cx: &mut Cx, def: &WorkspaceDef, state: Option<&mut AppState>) -> bool {
        let same_ws = self.shown.is_some_and(|(id, _)| id == def.id);
        let single_area_closed = same_ws
            && self.areas.as_ref().is_some_and(|old| old.areas().len() == def.tree.areas().len() + 1);
        if self.compact
            || self.page.is_some()
            || self.drag.is_some()
            || self.corner.is_some()
            || !same_ws
        {
            return false;
        }
        let Some(old_tree) = self.areas.clone() else {
            return false;
        };
        let prev_max = self.effective_maximized();
        let dock = self.view.dock(cx, ids!(main.dock));

        // 1. Maximizing an area (from rest or reversing a mid-flight Restore).
        if let Some(target_area) = def.maximized {
            if prev_max != Some(target_area)
                && same_tree_structure(&old_tree, &def.tree)
                && (self.maximized.is_none() || self.collapse_anim.is_some())
            {
                let ancestors = ancestor_splits_of(&old_tree, target_area);
                if ancestors.is_empty() {
                    return false;
                }
                let mut splits = Vec::with_capacity(ancestors.len());
                for anc in &ancestors {
                    let sid = Self::split_dock_id(&old_tree, anc.split_id);
                    if !dock.contains_item(sid) {
                        return false;
                    }
                    let Some((_, pos, span)) = dock.splitter_info(sid) else {
                        return false;
                    };
                    if span <= 1.0 {
                        return false;
                    }
                    let start_pane = if anc.side_a { pos } else { (span - pos).max(0.0) };
                    splits.push(AnimatedSplit {
                        splitter_dock_id: sid,
                        side_a: anc.side_a,
                        start_pane,
                        end_pane: 0.0,
                    });
                }
                if splits.iter().all(|s| s.start_pane <= 1.0) {
                    return false;
                }
                let mut duration = DOCK_COLLAPSE_SECS;
                if let Some(prev) = self.collapse_anim.take() {
                    let max_frac = splits
                        .iter()
                        .filter_map(|s| {
                            prev.splits
                                .iter()
                                .find(|p| p.splitter_dock_id == s.splitter_dock_id && p.end_pane > 1.0)
                                .map(|p| (s.start_pane / p.end_pane).clamp(0.0, 1.0))
                        })
                        .fold(0.0_f64, f64::max);
                    if max_frac > 0.0 {
                        duration = DOCK_COLLAPSE_SECS * max_frac.clamp(0.35, 1.0);
                    }
                    for old_s in &prev.splits {
                        if !splits.iter().any(|s| s.splitter_dock_id == old_s.splitter_dock_id) {
                            dock.set_splitter_unclamp(cx, old_s.splitter_dock_id, false);
                        }
                    }
                }
                let mut closing_areas = Vec::new();
                let mut closing_tabs = Vec::new();
                collect_other_areas_and_tabs(&old_tree, target_area, &mut closing_areas, &mut closing_tabs);
                self.extend_closing_tabs_from_layout(&closing_areas, &mut closing_tabs);
                for split in &splits {
                    dock.set_splitter_unclamp(cx, split.splitter_dock_id, true);
                }
                self.collapse_anim = Some(DockCollapseAnim {
                    kind: DockAnimKind::Maximize(target_area),
                    target: def.clone(),
                    splits,
                    closing_areas,
                    closing_tabs,
                    duration,
                    elapsed: 0.0,
                    last_time: None,
                    next_frame: cx.new_next_frame(),
                });
                self.screen_stale = true;
                self.nubs(cx);
                return true;
            }
            return false;
        }

        // 2. Restoring from a maximized area (from steady-state maximized or reversing mid-Maximize).
        if let Some(prev_area) = prev_max {
            if !same_tree_structure(&old_tree, &def.tree) {
                return false;
            }
            let ancestors = ancestor_splits_of(&def.tree, prev_area);
            if ancestors.is_empty() {
                return false;
            }
            let live_dock_size = dock.area().rect(cx).size;
            let dock_size = if live_dock_size.x > 1.0 && live_dock_size.y > 1.0 {
                live_dock_size
            } else {
                self.last_dock_size
            };
            if dock_size.x <= 1.0 || dock_size.y <= 1.0 {
                return false;
            }
            // Compute the exact target pixel span of each ancestor's sibling pane from the
            // un-maximized presentation (which includes narrow clamping if active).
            let saved_max = self.maximized;
            self.maximized = None;
            if self.collapse_anim.is_none() {
                if let Some(state) = state {
                    self.update_part_placement(state, Some(def));
                }
            }
            let mut map = self.present_now(&def.tree, &[]);
            let mut avail = dock_size;
            let mut targets = Vec::with_capacity(ancestors.len());
            for anc in &ancestors {
                let sid = Self::split_dock_id(&def.tree, anc.split_id);
                let (axis, align) = match map.get(&sid) {
                    Some(DockItem::Splitter { axis, align, .. }) => (*axis, *align),
                    _ => (anc.axis, anc.align),
                };
                let span = match axis {
                    SplitterAxis::Horizontal => avail.x,
                    SplitterAxis::Vertical => avail.y,
                };
                let pos = resolve_dock_split_pos(axis, align, span);
                let end_pane = if anc.side_a { pos } else { (span - pos).max(0.0) };
                let child_span = if anc.side_a {
                    (span - pos - DOCK_SPLITTER_W).max(0.0)
                } else {
                    pos
                };
                match axis {
                    SplitterAxis::Horizontal => avail.x = child_span,
                    SplitterAxis::Vertical => avail.y = child_span,
                }
                targets.push((sid, anc.side_a, end_pane));
            }
            if targets.iter().all(|(_, _, end_pane)| *end_pane <= 1.0) {
                self.maximized = saved_max;
                return false;
            }

            if self.collapse_anim.is_some() {
                // Mid-flight reversal from Maximize: splitters are already laid out in the dock.
                let mut splits = Vec::with_capacity(targets.len());
                for &(sid, side_a, end_pane) in &targets {
                    if !dock.contains_item(sid) {
                        self.maximized = saved_max;
                        return false;
                    }
                    let Some((_, pos, span)) = dock.splitter_info(sid) else {
                        self.maximized = saved_max;
                        return false;
                    };
                    if span <= 1.0 {
                        self.maximized = saved_max;
                        return false;
                    }
                    let start_pane = if side_a { pos } else { (span - pos).max(0.0) };
                    splits.push(AnimatedSplit {
                        splitter_dock_id: sid,
                        side_a,
                        start_pane,
                        end_pane,
                    });
                }
                let prev = self.collapse_anim.take().unwrap();
                for old_s in &prev.splits {
                    if !splits.iter().any(|s| s.splitter_dock_id == old_s.splitter_dock_id) {
                        dock.set_splitter_unclamp(cx, old_s.splitter_dock_id, false);
                    }
                }
                for split in &splits {
                    dock.set_splitter_unclamp(cx, split.splitter_dock_id, true);
                }
                let max_frac = splits
                    .iter()
                    .filter(|s| s.end_pane > 1.0)
                    .map(|s| ((s.end_pane - s.start_pane).abs() / s.end_pane).clamp(0.0, 1.0))
                    .fold(0.0_f64, f64::max);
                let duration = if max_frac > 0.0 {
                    DOCK_COLLAPSE_SECS * max_frac.clamp(0.35, 1.0)
                } else {
                    DOCK_COLLAPSE_SECS
                };
                let mut closing_areas = Vec::new();
                let mut closing_tabs = Vec::new();
                collect_other_areas_and_tabs(&def.tree, prev_area, &mut closing_areas, &mut closing_tabs);
                self.extend_closing_tabs_from_layout(&closing_areas, &mut closing_tabs);
                self.collapse_anim = Some(DockCollapseAnim {
                    kind: DockAnimKind::Restore(prev_area),
                    target: def.clone(),
                    splits,
                    closing_areas,
                    closing_tabs,
                    duration,
                    elapsed: 0.0,
                    last_time: None,
                    next_frame: cx.new_next_frame(),
                });
                self.screen_stale = true;
                self.nubs(cx);
                return true;
            }

            // Steady-state Restore: load the full split tree with every ancestor sibling clamped
            // cleanly to 0px so frame 0 matches the maximized view with zero snap, then expand.
            let mut splits = Vec::with_capacity(targets.len());
            for &(sid, side_a, end_pane) in &targets {
                if let Some(DockItem::Splitter { align, .. }) = map.get_mut(&sid) {
                    *align = if side_a {
                        SplitterAlign::FromA(0.0)
                    } else {
                        SplitterAlign::FromB(0.0)
                    };
                }
                splits.push(AnimatedSplit {
                    splitter_dock_id: sid,
                    side_a,
                    start_pane: 0.0,
                    end_pane,
                });
            }
            for split in &splits {
                dock.set_splitter_unclamp(cx, split.splitter_dock_id, true);
            }
            self.areas = Some(def.tree.clone());
            self.review_elec = self.shows_elec();
            let mut closing_areas = Vec::new();
            let mut closing_tabs = Vec::new();
            collect_other_areas_and_tabs(&def.tree, prev_area, &mut closing_areas, &mut closing_tabs);
            self.collapse_anim = Some(DockCollapseAnim {
                kind: DockAnimKind::Restore(prev_area),
                target: def.clone(),
                splits,
                closing_areas,
                closing_tabs,
                duration: DOCK_COLLAPSE_SECS,
                elapsed: 0.0,
                last_time: None,
                next_frame: cx.new_next_frame(),
            });
            self.apply_layout(cx, map);
            return true;
        }

        // 3. Closing one side of a single split.
        if self.collapse_anim.is_some() || self.maximized.is_some() {
            return false;
        }
        let Some(mut closed) = diff_closed_split(&old_tree, &def.tree) else {
            if single_area_closed {
                log!("fab dock collapse skipped: diff_closed_split mismatch");
            }
            return false;
        };
        let splitter_dock_id = Self::split_dock_id(&old_tree, closed.split_id);
        if !dock.contains_item(splitter_dock_id) {
            if single_area_closed {
                log!("fab dock collapse skipped: missing splitter item {:?}", splitter_dock_id);
            }
            return false;
        }
        let Some((_, pos, span)) = dock.splitter_info(splitter_dock_id) else {
            if single_area_closed {
                log!("fab dock collapse skipped: splitter not laid out {:?}", splitter_dock_id);
            }
            return false;
        };
        if span <= 1.0 {
            return false;
        }
        let start_pane = if closed.collapse_a { pos } else { (span - pos).max(0.0) };
        if start_pane <= 1.0 {
            return false;
        }
        self.extend_closing_tabs_from_layout(&closed.closing_areas, &mut closed.closing_tabs);
        dock.set_splitter_unclamp(cx, splitter_dock_id, true);
        self.collapse_anim = Some(DockCollapseAnim {
            kind: DockAnimKind::Close,
            target: def.clone(),
            splits: vec![AnimatedSplit {
                splitter_dock_id,
                side_a: closed.collapse_a,
                start_pane,
                end_pane: 0.0,
            }],
            closing_areas: closed.closing_areas,
            closing_tabs: closed.closing_tabs,
            duration: DOCK_COLLAPSE_SECS,
            elapsed: 0.0,
            last_time: None,
            next_frame: cx.new_next_frame(),
        });
        self.screen_stale = true;
        self.nubs(cx);
        true
    }

    /// Commits the target workspace of an active dock splitter animation immediately.
    fn finish_collapse(&mut self, cx: &mut Cx, state: Option<&mut AppState>) {
        let Some(anim) = self.collapse_anim.take() else {
            return;
        };
        let dock = self.view.dock(cx, ids!(main.dock));
        for split in &anim.splits {
            dock.set_splitter_unclamp(cx, split.splitter_dock_id, false);
        }
        if let Some(state) = state {
            self.update_part_placement(state, Some(&anim.target));
        }
        self.show_workspace(cx, &anim.target);
        let kind = anim.target.kind();
        if let Some((_, panel)) = self.panel_in.take_if(|(asked, _)| *asked == kind) {
            self.show_panel(cx, panel);
        }
    }

    /// Advances the active dock splitter animation by one frame along [`DOCK_COLLAPSE_EASE`].
    fn step_collapse(&mut self, cx: &mut Cx, time: f64, state: Option<&mut AppState>) {
        let updates: Option<Vec<(LiveId, SplitterAlign)>> = {
            let Some(anim) = self.collapse_anim.as_mut() else {
                return;
            };
            // Clamp per-frame dt so a heavy 3D viewport resize frame never skips most of the glide.
            let dt = anim.last_time.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.025));
            anim.last_time = Some(time);
            anim.elapsed = (anim.elapsed + dt).min(anim.duration);
            let t = (anim.elapsed / anim.duration.max(1e-4)).clamp(0.0, 1.0);
            let eased = DOCK_COLLAPSE_EASE.map(t);
            let done = t >= 1.0 - 1e-4
                || anim.splits.iter().all(|s| {
                    let cur = s.start_pane + (s.end_pane - s.start_pane) * eased;
                    (cur - s.end_pane).abs() <= 0.5
                });
            if done {
                None
            } else {
                anim.next_frame = cx.new_next_frame();
                let list = anim
                    .splits
                    .iter()
                    .map(|s| {
                        let pane = (s.start_pane + (s.end_pane - s.start_pane) * eased).max(0.0);
                        let align = if s.side_a {
                            SplitterAlign::FromA(pane)
                        } else {
                            SplitterAlign::FromB(pane)
                        };
                        (s.splitter_dock_id, align)
                    })
                    .collect();
                Some(list)
            }
        };
        let Some(updates) = updates else {
            self.finish_collapse(cx, state);
            return;
        };
        let dock = self.view.dock(cx, ids!(main.dock));
        for (splitter_dock_id, align) in updates {
            if let Some(DockItem::Splitter { align: stored, .. }) = self.layout.get_mut(&splitter_dock_id) {
                *stored = align;
            }
            dock.set_splitter_align(cx, splitter_dock_id, align, false);
        }
        dock.redraw(cx);
        self.view.widget(cx, ids!(area_nubs)).redraw(cx);
        self.view.redraw(cx);
    }

    /// The areas laid out again as they are (a mode came or went, the window crossed a width,
    /// a drag ended without a drop). A dock load, bodies kept.
    fn relayout(&mut self, cx: &mut Cx) {
        self.cancel_collapse(cx);
        if let Some(tree) = self.areas.clone() {
            let map = self.present_now(&tree, &[]);
            self.apply_layout(cx, map);
        }
    }

    /// Lays out workspace `def` (the caption's choice, or its areas changed shape) as its tree
    /// says. Every editor keeps its state (`load_state_preserving_items`). O(areas + tabs) and a
    /// dock load, on a switch or an edit.
    pub fn show_workspace(&mut self, cx: &mut Cx, def: &WorkspaceDef) {
        self.cancel_collapse(cx);
        self.shown = Some((def.id, def.shape));
        self.kind = Some(def.kind());
        self.maximized = def.maximized;
        self.drag = None;
        self.reset_corner(cx);
        self.fit_elec_views(cx, &def.tree);
        // the next load after a phone's Reveal is the tree it made
        if let Some(area) = self.follow.take().and_then(|editor| def.tree.showing(editor)) {
            self.pressed_area = Some((def.id, area));
        }
        self.areas = Some(def.tree.clone());
        if let Some((area, mode)) = self.pending_viewport_mode.take() {
            if let Some(inst) = def.tree.instance(area).filter(|i| i.editor == Editor::Viewport) {
                self.viewport_modes.insert(inst, mode);
            }
        }
        self.review_elec = self.shows_elec();
        let map = self.present_now(&def.tree, &[]);
        self.apply_layout(cx, map);
    }

    /// The shown workspace laid out again from the state's list (a test drives the shell so).
    #[cfg(test)]
    pub fn sync_with(&mut self, cx: &mut Cx, state: &mut AppState) {
        let def = state.ui.workspaces.current().clone();
        if self.shown != Some((def.id, def.shape)) {
            self.show_workspace(cx, &def);
        }
        self.bind_plates(cx, state);
        self.sync_regions(cx, &state.ui.workspaces);
    }

    /// Binds each Plate view the dock holds to its pane before it hears an event or draws
    /// (Plate 0 to pane 0, a later one to a pane it leases), and releases a later Plate view no
    /// workspace holds any more, in the list or the temporary layout: its pane and its
    /// viewport's passes and target go back. Then the state knows each bound Plate's pane
    /// ([`ViewportState::plate_instances`]). Once after each layout load or change of the list,
    /// O(resident bodies x the workspaces' tabs); one compare otherwise.
    pub(crate) fn bind_plates(&mut self, cx: &mut Cx, state: &mut AppState) {
        let rev = state.ui.workspaces.rev;
        if !self.plates_stale && self.plates_rev == Some(rev) {
            return;
        }
        self.plates_stale = false;
        self.plates_rev = Some(rev);
        let ws = &state.ui.workspaces;
        let mut held: Vec<Instance> = Vec::new();
        for tree in ws.list.iter().map(|d| &d.tree).chain(ws.temp.iter().map(|t| &t.def.tree)).chain(self.areas.iter()) {
            for (_, i) in tree.instances() {
                if i.editor == Editor::Viewport && !held.contains(&i) {
                    held.push(i);
                }
            }
        }
        let first = Instance::first(Editor::Viewport);
        let kind = Editor::Viewport.kind();
        let bodies: Vec<(LiveId, WidgetRef)> = self.view.dock(cx, ids!(main.dock)).borrow_mut().map(|mut dock| {
            dock.items().iter().filter(|(_, (k, _))| *k == kind).map(|(tab, (_, body))| (*tab, body.clone())).collect()
        }).unwrap_or_default();
        let mut bound = Vec::new();
        for (tab, body) in bodies {
            let Some(mut stage) = body.borrow_mut::<crate::ui::stage::FabStage>() else { continue };
            match held.iter().copied().find(|i| i.tab() == tab).or((tab == first.tab()).then_some(first)) {
                Some(instance) => stage.ensure_bound(cx, state, instance),
                None => stage.release(cx, state),
            }
            bound.extend(stage.bound_plate().filter(|(i, _)| i.n > 0).map(|(i, pane)| (i.n, pane)));
        }
        bound.sort_unstable_by_key(|(n, _)| *n);
        self.viewport_modes.retain(|inst, _| held.contains(inst));
        state.view.plate_instances = bound;
        // each later Plate view's link (to its source's pane, free while that is not bound) and
        // mode, as its instance keeps them (View › Underside view, View › Traced view)
        for (n, pane) in state.view.plate_instances.clone() {
            let kept = state.ui.workspaces.instance_state(Instance { editor: Editor::Viewport, n });
            let link = kept.link.and_then(|(how, source)| Some(PaneLink::Linked { how, to: state.view.plate_pane(source)? }));
            state.show_plate_view(pane, link.unwrap_or(PaneLink::Free), kept.traced);
        }
    }

    /// Apply shelves before drawing the dock, only when the instance revision changes or a
    /// layout load clears the key. An unchanged frame checks one counter and visits no bodies.
    fn sync_regions(&mut self, cx: &mut Cx, workspaces: &Workspaces) {
        if self.instance_rev == Some(workspaces.instance_rev) {
            return;
        }
        self.instance_rev = Some(workspaces.instance_rev);
        let dock = self.view.dock(cx, ids!(main.dock));
        let plates = self.areas.as_ref().map(|tree| tree.instances()).unwrap_or_default();
        for plate in plates.into_iter().map(|(_, i)| i).filter(|i| i.editor == Editor::Viewport) {
            if let Some(mut stage) = dock.item(plate.tab()).borrow_mut::<crate::ui::stage::FabStage>() {
                // Keep the 3D editor's tool rail always visible (paired secondary Underside/Traced
                // views remain rail-free so they don't duplicate the primary rail).
                let show_rail = plate.n == 0 || workspaces.instance_state(plate).link.is_none();
                stage.set_tools_shown(cx, show_rail);
            }
        }
        if self.library_restored {
            let circuit = Instance::first(Editor::Circuit);
            if let Some(mut view) = dock.item(circuit.tab()).borrow_mut::<ExplorerView>() {
                let state = workspaces.instance_state(circuit);
                view.set_library_place(cx, state.tools_left, !state.tools);
            }
        } else {
            self.library_prefs(cx, &[], Some(workspaces));
        }
    }

    /// The dock's id of a split in the tree being presented, including a preview tree.
    fn split_dock_id(tree: &AreaTree, split: AreaId) -> LiveId {
        if tree.id() == split { live_id!(root) } else { split.split_live_id() }
    }

    /// The area the dock's tab set `set` shows (its root: the area shown alone, or the only one).
    fn area_of_set(&self, set: LiveId) -> Option<AreaId> {
        let tree = self.areas.as_ref()?;
        if let (Some(area), true) = (self.alone(tree), set == live_id!(root)) {
            return Some(area);
        }
        tree.area_of_live_id(set)
    }

    /// The dock's tab set holding `tab` now.
    fn set_of_tab(&self, tab: LiveId) -> Option<LiveId> {
        self.layout.iter().find_map(|(id, item)| match item {
            DockItem::Tabs { tabs, .. } if tabs.contains(&tab) => Some(*id),
            _ => None,
        })
    }

    /// The area whose stack shows `tab` (a mode's editor shows in the stack it joined).
    fn area_of_shown_tab(&self, tab: LiveId) -> Option<AreaId> {
        self.set_of_tab(tab).and_then(|set| self.area_of_set(set))
    }

    /// The recorder's controls header hidden while a Bench is on screen (its front panel holds
    /// the same controls), and the recorder's area as tall as what it holds (the header over the
    /// recorder) when the area is the lower part of a split pinned from the bottom, as the
    /// defaults have it. Before each draw of an areas workspace showing the recorder: O(1).
    fn fit_transport(&mut self, cx: &mut Cx) {
        // under a page the recorder is not laid out: its area keeps its height
        if self.page.is_some() {
            return;
        }
        let dock = self.view.dock(cx, ids!(main.dock));
        let body = dock.item(Editor::Transport.tab());
        if body.is_empty() {
            // made at its first draw
            return;
        }
        let Some(tree) = &self.areas else { return };
        let bench = tree.showing(Editor::Bench).is_some();
        // The tab's own header strip, its direct child: the recorder below it has `controls` too.
        let strip = body.child(id!(controls));
        let Some(mut strip) = strip.borrow_mut::<ElecControlsStrip>() else { return };
        strip.set_hidden(cx, bench);
        let Some(area) = tree.showing(Editor::Transport) else { return };
        let Some((split, SplitterAxis::Vertical, SplitterAlign::FromB(h), true)) = tree.parent_split(area) else { return };
        let recorder = Some(body.widget(cx, ids!(recorder)).area().rect(cx).size.y).filter(|h| *h > 0.0).unwrap_or(RECORDER_H);
        let key = (bench, recorder.to_bits(), strip.shown_counts(), h.to_bits());
        if self.transport_fit == Some(key) {
            return;
        }
        self.transport_fit = Some(key);
        let want = (strip.wanted_height() + recorder).ceil();
        drop(strip);
        if (h - want).abs() < 0.5 {
            return;
        }
        let align = SplitterAlign::FromB(want);
        dock.set_splitter_align(cx, Self::split_dock_id(tree, split), align, true);
        if let Some(tree) = &mut self.areas {
            let _ = tree.apply(WorkspaceOp::Resize { split, align });
        }
        cx.action(ShellAction::EditAreas(WorkspaceOp::Resize { split, align }));
        self.view.redraw(cx);
    }

    /// Follow AI: an edit from outside the app changed editors the shown workspace does not show,
    /// so the first workspace that shows one of them comes forward. Nothing moves while Follow AI
    /// is off or the edit is on screen already. O(workspaces x areas), once per outside edit.
    fn follow_ai(&mut self, cx: &mut Cx, state: &AppState, edit: &ElecOutsideEdit) {
        if !state.ui.follow_ai {
            return;
        }
        let panels: Vec<Editor> = edit.editors.iter().map(|e| elec_editor(*e)).collect();
        let shows = |d: &WorkspaceDef| d.tree.areas().iter().any(|(_, shown)| panels.contains(&shown.editor));
        if shows(state.ui.workspaces.current()) {
            return;
        }
        if let Some(d) = state.ui.workspaces.list.iter().find(|d| state.ui.offered(d) && shows(d)) {
            cx.action(ShellAction::SwitchWorkspace(d.id));
        }
    }

    /// The areas that show what an outside edit changed light their outline for a few seconds
    /// (V9.3), whichever layout shows them by then.
    fn outline_edited(&mut self, cx: &mut Cx, edit: &ElecOutsideEdit) {
        let kinds: Vec<LiveId> = edit.editors.iter().map(|e| elec_editor(*e).kind()).collect();
        if let Some(mut nubs) = self.view.widget(cx, ids!(area_nubs)).borrow_mut::<FabAreaNotches>() {
            nubs.light(cx, &kinds, matches!(edit.origin, EditOrigin::Ai | EditOrigin::Agent));
        }
    }

    /// The Firmware pane washes the lines an outside edit changed in its document (V9.3).
    fn flash_firmware(&mut self, cx: &mut Cx, edit: &ElecOutsideEdit) {
        if edit.lines.is_empty() {
            return;
        }
        let dock = self.view.dock(cx, ids!(main.dock));
        let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&Editor::Firmware.tab()).map(|(_, body)| body.clone()));
        let Some(body) = body else { return };
        let Some(mut pane) = body.borrow_mut::<fab_elec_view::firmware::FirmwarePane>() else { return };
        for (doc, lines) in &edit.lines {
            pane.flash_lines(cx, doc, lines.clone());
        }
    }

    /// Each area the dock shows with its rectangle in window points, its tab bar included, as
    /// last drawn (fab.workspace tells the AI where each area is). O(tab sets).
    pub fn area_rects(&self, cx: &mut Cx) -> Vec<(AreaId, Rect)> {
        let dock = self.view.dock(cx, ids!(main.dock));
        self.layout.iter().filter_map(|(set, item)| match item {
            DockItem::Tabs { tabs, selected, hide_tab_bar, .. } => {
                let area = self.area_of_set(*set)?;
                let mut rect = dock.item(*tabs.get(*selected)?).area().rect(cx);
                if !*hide_tab_bar {
                    rect.pos.y -= crate::ui::area_notch::BAR_H;
                    rect.size.y += crate::ui::area_notch::BAR_H;
                }
                (rect.size.x > 0.0 && rect.size.y > 0.0).then_some((area, rect))
            }
            _ => None,
        }).collect()
    }

    /// The areas' nubs as the dock shows them: one per tab set at its front tab, in the corner
    /// of a set showing no tab bar, else at the bar's left end; none on a drag's ghost.
    /// O(tab sets), on a load or a tab pressed.
    fn nubs(&mut self, cx: &mut Cx) {
        let dock = self.view.dock(cx, ids!(main.dock));
        // a page over the workspace has Back, not an area's nub
        let layout = if self.page.is_some() { &DockMap::new() } else { &self.layout };
        let effective_max = self.effective_maximized();
        let total_areas = self.areas.as_ref().map_or(0, |tree| tree.areas().len());
        let closing_count = match self.collapse_anim.as_ref().map(|a| a.kind) {
            Some(DockAnimKind::Close) => self.collapse_anim.as_ref().map_or(0, |a| a.closing_areas.len()),
            _ => 0,
        };
        let remaining_areas = total_areas.saturating_sub(closing_count);
        let maximize = if self.compact {
            None
        } else if effective_max.is_some() {
            Some(true)
        } else if remaining_areas > 1 {
            Some(false)
        } else {
            None
        };
        let mut areas: Vec<(LiveId, NotchedArea)> = layout.iter().filter_map(|(set, item)| match item {
            DockItem::Tabs { tabs, selected, hide_tab_bar, .. } => {
                if self.area_of_set(*set).is_some_and(|a| self.is_closing_area(a)) {
                    return None;
                }
                let tab = *tabs.get(*selected)?;
                match layout.get(&tab) {
                    Some(DockItem::Tab { kind, .. }) if tab != GHOST_TAB => {
                        let strip = self.plate_strip && *kind == Editor::Viewport.kind();
                        let last = tabs.last().copied().filter(|_| !hide_tab_bar);
                        Some((*set, NotchedArea { tab, kind: *kind, bar: !hide_tab_bar, strip, last, maximize }))
                    }
                    _ => None,
                }
            }
            _ => None,
        }).collect();
        // a map is no order; the widget tree lists the nubs as the areas go
        areas.sort_by_key(|(set, _)| self.area_of_set(*set).map_or(u32::MAX, |a| a.0));
        let areas = areas.into_iter().map(|(_, nub)| nub).collect();
        if let Some(mut nubs) = self.view.widget(cx, ids!(area_nubs)).borrow_mut::<FabAreaNotches>() {
            // A maximized or animating area shows no sibling or sash to split or join with: no corners.
            nubs.set_corners_enabled(cx, !self.compact && effective_max.is_none() && self.collapse_anim.is_none());
            nubs.set_areas(cx, dock, areas);
        }
        self.sync_focus(cx);
    }

    fn active_viewport_instance(&self) -> Option<Instance> {
        let tree = self.areas.as_ref()?;
        if let Some((ws, area)) = self.focused_area {
            if self.shown.is_some_and(|(cur_ws, _)| cur_ws == ws) {
                if let Some(inst) = tree.instance(area).filter(|i| i.editor == Editor::Viewport) {
                    return Some(inst);
                }
            }
        }
        tree.areas().into_iter().find_map(|(_, i)| (i.editor == Editor::Viewport).then_some(i))
    }

    /// Show the offered editor groups in a foldable accordion under the nub. At a phone's width,
    /// where only this area shows, the first section is Areas here (each area by its front editor;
    /// a pick shows that one). O(editors + layout items + tabs + areas) per open.
    fn open_area_menu(&mut self, cx: &mut Cx, tab: LiveId, anchor: Rect, state: Option<&AppState>) {
        let Some(area) = self.area_of_shown_tab(tab) else { return };
        if self.is_closing_area(area) { return; }
        let Some(tree) = &self.areas else { return };
        let Some((tabs, selected)) = tree.stack_of(area) else { return };
        let front = tabs.get(selected).copied();
        let cur_mode = state.map(ViewportMenuMode::from_state).or(self.last_viewport_mode).unwrap_or(ViewportMenuMode::Design);
        let front_vp_mode = front
            .filter(|i| i.editor == Editor::Viewport)
            .map(|i| self.viewport_modes.get(&i).copied().unwrap_or(cur_mode));
        let (arm, scan) = self.experimental;
        let offered = |e: &Editor| match e.family() {
            Some(Family::Arm) => arm,
            Some(Family::Scan) => scan,
            _ => true,
        };
        let mut columns: Vec<(String, Vec<MenuItem>)> = Vec::new();
        if self.compact {
            let here = tree.areas().into_iter().map(|(a, i)| MenuItem::new(LiveId(a.0 as u64 ^ HERE_ROW), i.editor.title()).current(a == area)).collect();
            columns.push(("Areas here".to_owned(), here));
        }
        columns.extend(MENU.iter().filter_map(|(heading, editors)| {
            let rows: Vec<_> = if *heading == "3D views" {
                ViewportMenuMode::ALL
                    .into_iter()
                    .map(|m| MenuItem::new(m.id(), m.title()).current(front_vp_mode == Some(m)))
                    .collect()
            } else {
                editors.iter().filter(|e| offered(e))
                    .map(|e| MenuItem::new(e.tab(), e.title()).current(front.is_some_and(|i| i.editor == *e)))
                    .collect()
            };
            (!rows.is_empty()).then(|| ((*heading).to_owned(), rows))
        }));
        self.area_menu = Some(area);
        crate::ui::popover::open_menu_accordion(cx, AREA_MENU, columns, None, anchor, MenuPlace::Below);
    }

    /// A tab bar's new-tab menu: every editor the area menu offers, organized in a foldable accordion;
    /// those the area holds are marked (picking one brings it forward, or opens a 3D tab in that mode).
    fn open_add_menu(&mut self, cx: &mut Cx, tab: LiveId, anchor: Rect, state: Option<&AppState>) {
        let Some(area) = self.area_of_shown_tab(tab) else { return };
        if self.is_closing_area(area) { return; }
        let Some(tree) = &self.areas else { return };
        let Some((tabs, _)) = tree.stack_of(area) else { return };
        let cur_mode = state.map(ViewportMenuMode::from_state).or(self.last_viewport_mode).unwrap_or(ViewportMenuMode::Design);
        let has_vp_mode = |m: ViewportMenuMode| {
            tabs.iter().any(|i| {
                i.editor == Editor::Viewport
                    && self.viewport_modes.get(i).copied().unwrap_or(cur_mode) == m
            })
        };
        let (arm, scan) = self.experimental;
        let offered = |e: &Editor| match e.family() {
            Some(Family::Arm) => arm,
            Some(Family::Scan) => scan,
            _ => true,
        };
        let columns: Vec<(String, Vec<MenuItem>)> = MENU.iter().filter_map(|(heading, editors)| {
            let rows: Vec<_> = if *heading == "3D views" {
                ViewportMenuMode::ALL
                    .into_iter()
                    .map(|m| MenuItem::new(m.id(), m.title()).current(has_vp_mode(m)))
                    .collect()
            } else {
                editors.iter().filter(|e| offered(e))
                    .map(|e| MenuItem::new(e.tab(), e.title()).current(tabs.iter().any(|i| i.editor == *e)))
                    .collect()
            };
            (!rows.is_empty()).then(|| ((*heading).to_owned(), rows))
        }).collect();
        self.add_menu = Some(area);
        crate::ui::popover::open_menu_accordion(cx, ADD_MENU, columns, None, anchor, MenuPlace::Below);
    }

    /// A row of an area menu picked.
    fn area_menu_picked(&mut self, cx: &mut Cx, id: LiveId, state: Option<&AppState>) {
        let Some(area) = self.area_menu.take() else { return };
        if let (Ok(here), Some((ws, _))) = (u32::try_from(id.0 ^ HERE_ROW), self.shown) {
            // a phone's Areas here: that area is the one in use
            if here != area.0 {
                self.pressed_area = Some((ws, AreaId(here)));
                self.relayout(cx);
            }
            return;
        }
        let Some(tree) = &self.areas else { return };
        let front = tree.instance(area);
        if id == TOOLS {
            let workspaces = state.map(|s| &s.ui.workspaces);
            if let (Some(ws), Some(instance)) = (workspaces, front.filter(|i| i.editor.has_tools())) {
                cx.action(ShellAction::EditWorkspaces(ListOp::Region {
                    instance, tools: Some(!ws.instance_state(instance).tools), left: None,
                }));
            }
            return;
        }
        if let Some(mode) = ViewportMenuMode::of_id(id) {
            self.set_focused_area(cx, Some(area), false, true);
            if let Some(inst) = front.filter(|i| i.editor == Editor::Viewport) {
                self.viewport_modes.insert(inst, mode);
                self.last_viewport_mode = Some(mode);
                mode.apply(cx, state);
                return;
            }
            let cur = state.map(ViewportMenuMode::from_state).or(self.last_viewport_mode);
            if let (Some(cur), Some(active)) = (cur, self.active_viewport_instance()) {
                self.viewport_modes.entry(active).or_insert(cur);
            }
            self.pending_viewport_mode = Some((area, mode));
            self.last_viewport_mode = Some(mode);
            cx.action(ShellAction::EditAreas(WorkspaceOp::SetEditor { area, editor: Editor::Viewport }));
            mode.apply(cx, state);
            return;
        }
        let op = if let Some(editor) = Editor::all().find(|e| e.tab() == id) {
            self.set_focused_area(cx, Some(area), false, true);
            WorkspaceOp::SetEditor { area, editor }
        } else if id == SPLIT_RIGHT || id == SPLIT_DOWN {
            let side = if id == SPLIT_RIGHT { Side::Right } else { Side::Down };
            let editor = split_editor(tree, front.map(|i| i.editor));
            self.focus_editor = Some(editor);
            WorkspaceOp::Split { area, side, editor, align: SplitterAlign::Weighted(0.5) }
        } else if id == MAXIMIZE || id == RESTORE {
            if id == MAXIMIZE {
                self.set_focused_area(cx, Some(area), false, true);
            }
            WorkspaceOp::Maximize { area: (id == MAXIMIZE).then_some(area) }
        } else if id == CLOSE_TAB {
            let Some(instance) = front else { return };
            WorkspaceOp::CloseTab { area, instance }
        } else if id == CLOSE_AREA {
            WorkspaceOp::Close { area }
        } else {
            match u32::try_from(id.0 ^ SWAP_ROW) {
                Ok(other) => WorkspaceOp::Swap { a: area, b: AreaId(other) },
                Err(_) => return,
            }
        };
        cx.action(ShellAction::EditAreas(op));
    }

    /// A row of a tab bar's new-tab menu picked.
    fn add_menu_picked(&mut self, cx: &mut Cx, id: LiveId, state: Option<&AppState>) {
        let Some(area) = self.add_menu.take() else { return };
        if let Some(mode) = ViewportMenuMode::of_id(id) {
            let cur = state.map(ViewportMenuMode::from_state).or(self.last_viewport_mode);
            if let Some(cur) = cur {
                if let Some(front) = self.areas.as_ref().and_then(|t| t.instance(area)).filter(|i| i.editor == Editor::Viewport) {
                    self.viewport_modes.entry(front).or_insert(cur);
                } else if let Some(active) = self.active_viewport_instance() {
                    self.viewport_modes.entry(active).or_insert(cur);
                }
            }
            self.set_focused_area(cx, Some(area), false, true);
            self.pending_viewport_mode = Some((area, mode));
            self.last_viewport_mode = Some(mode);
            cx.action(ShellAction::EditAreas(WorkspaceOp::AddTab { area, editor: Editor::Viewport }));
            mode.apply(cx, state);
        } else if let Some(editor) = Editor::all().find(|e| e.tab() == id) {
            self.set_focused_area(cx, Some(area), false, true);
            cx.action(ShellAction::EditAreas(WorkspaceOp::AddTab { area, editor }));
        }
    }

    fn is_transient_tab(&self, tab: LiveId) -> bool {
        [Editor::Parts, Editor::Part, Editor::Analysis].into_iter().any(|e| e.tab() == tab)
            && self.areas.as_ref().is_some_and(|tree| !tree.any_instance(&|i| i.tab() == tab))
    }

    /// A tab pressed: it is in front of its area (the tree keeps it, the file once the hand lets
    /// go); a mode's editor stays in front until another tab of its stack is pressed.
    fn tab_pressed(&mut self, cx: &mut Cx, tab: LiveId, state: Option<&AppState>) {
        if self.is_closing_tab(tab) {
            return;
        }
        let prev_front = self.focused_tab().map(|(t, _)| t);
        if let Some(set) = self.set_of_tab(tab) {
            if let Some(DockItem::Tabs { tabs, selected, .. }) = self.layout.get_mut(&set) {
                if let Some(k) = tabs.iter().position(|t| *t == tab) {
                    *selected = k;
                }
            }
        }
        if let Some(area) = self.area_of_shown_tab(tab) {
            self.extra_front.retain(|(a, _)| *a != area);
            let mut switched_vp_mode: Option<ViewportMenuMode> = None;
            if self.is_transient_tab(tab) {
                if let Some(editor) = [Editor::Parts, Editor::Part, Editor::Analysis].into_iter().find(|e| e.tab() == tab) {
                    self.front_extra(area, editor);
                }
            } else if let Some(tree) = &mut self.areas {
                let prev_inst = tree.instance(area);
                if let Some(instance) = tree.instance_of_tab(tab) {
                    if instance.editor == Editor::Viewport && prev_inst != Some(instance) {
                        if let Some(prev) = prev_inst.filter(|p| p.editor == Editor::Viewport) {
                            if let Some(cur) = state.map(ViewportMenuMode::from_state).or(self.last_viewport_mode) {
                                self.viewport_modes.entry(prev).or_insert(cur);
                            }
                        }
                        switched_vp_mode = self.viewport_modes.get(&instance).copied();
                    }
                    let op = WorkspaceOp::Select { area, instance };
                    if tree.apply(op).is_ok() { cx.action(ShellAction::EditAreas(op)); }
                }
            }
            if let Some(mode) = switched_vp_mode {
                self.last_viewport_mode = Some(mode);
                mode.apply(cx, state);
            }
            if prev_front != Some(tab) {
                cx.set_key_focus(Area::Empty);
            }
            self.set_focused_area(cx, Some(area), false, false);
        }
        self.screen_stale = true;
        self.nubs(cx);
    }

    /// Dispatch the notch layer's actions in order. A batch with only these actions is fully
    /// handled here, so moving a corner sash never walks the editor and nub widgets a second time.
    fn nub_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let uid = self.view.widget(cx, ids!(area_nubs)).widget_uid();
        let mut handled = 0;
        for action in actions.filter_widget_actions_cast::<NubAction>(uid) {
            match action {
                NubAction::Drag(tab) => self.drag_area(cx, tab),
                NubAction::Corner { tab, corner, start, at, phase } => self.corner_action(cx, tab, corner, start, at, phase),
                NubAction::None => continue,
            }
            handled += 1;
        }
        handled > 0 && handled == actions.len()
    }

    /// The areas' own actions: the area menus, a nub pressed, the controls header
    /// pressed, a sash moved, a tab pressed.
    fn area_actions(&mut self, cx: &mut Cx, actions: &Actions, state: Option<&AppState>) {
        if let Some(id) = menu_picked(actions, AREA_MENU) {
            self.area_menu_picked(cx, id, state);
        }
        // a tab bar's new-tab menu: the editor picked opens as a new tab of that area
        if let Some(id) = menu_picked(actions, ADD_MENU) {
            self.add_menu_picked(cx, id, state);
        }
        let nubs = self.view.widget(cx, ids!(area_nubs));
        let pressed = nubs.borrow::<FabAreaNotches>().and_then(|n| n.pressed(cx, actions));
        if let Some((tab, chip)) = pressed {
            self.open_area_menu(cx, tab, chip, state);
        }
        let added = nubs.borrow::<FabAreaNotches>().and_then(|n| n.add_pressed(cx, actions));
        if let Some((tab, button)) = added {
            self.open_add_menu(cx, tab, button, state);
        }
        let max_toggled = nubs.borrow::<FabAreaNotches>().and_then(|n| n.max_clicked(cx, actions));
        if let Some(tab) = max_toggled {
            if let Some(area) = self.area_of_shown_tab(tab) {
                let maximize = self.effective_maximized().is_none();
                if maximize {
                    self.set_focused_area(cx, Some(area), false, true);
                }
                cx.action(ShellAction::EditAreas(WorkspaceOp::Maximize { area: maximize.then_some(area) }));
            }
        }
        let strip = self.view.dock(cx, ids!(main.dock)).item(Editor::Transport.tab()).child(id!(controls)).widget_uid();
        if let Some(ControlsStripAction::Pressed) = actions.find_widget_action(strip).map(|a| a.cast()) {
            self.show_panel(cx, Editor::BoardControls);
        }
        for action in actions {
            match action.as_widget_action().cast() {
                DockAction::SplitPanelChanged { panel_id, align, .. } => {
                    // a sash dragged: the tree takes its place (the dock has it already)
                    let split = self.areas.as_ref().and_then(|tree| tree.split_of_live_id(panel_id));
                    if let (Some(split), Some(tree)) = (split, self.areas.as_mut()) {
                        if tree.apply(WorkspaceOp::Resize { split, align }).is_ok() {
                            if let Some(DockItem::Splitter { align: stored, .. }) = self.layout.get_mut(&panel_id) {
                                *stored = align;
                            }
                            cx.action(ShellAction::EditAreas(WorkspaceOp::Resize { split, align }));
                            // the nubs follow their areas' corners
                            self.view.widget(cx, ids!(area_nubs)).redraw(cx);
                        }
                    }
                }
                DockAction::TabWasPressed(tab) => self.tab_pressed(cx, tab, state),
                DockAction::TabCloseWasPressed(tab) => {
                    if self.is_closing_tab(tab) {
                        continue;
                    }
                    if let Some((area, instance)) = self.areas.as_ref().and_then(|tree| {
                        tree.instances().into_iter().find(|(_, i)| i.tab() == tab)
                    }) {
                        cx.action(ShellAction::EditAreas(WorkspaceOp::CloseTab { area, instance }));
                    }
                }
                _ => {}
            }
        }
    }

    /// A tab's drag began: what it moves, the tab (a mode's editor as its first instance). At a
    /// phone's width the drag only carries its ghost: nothing takes its drop.
    fn drag_tab(&mut self, tab: LiveId) {
        if (tab == Editor::Parts.tab() || tab == Editor::Part.tab()) && self.is_transient_tab(tab) { return; }
        let Some(tree) = &self.areas else { return };
        let instance = tree.instance_of_tab(tab).or_else(|| Editor::all().find(|e| e.tab() == tab).map(Instance::first));
        self.drag = instance.filter(|_| !self.compact).map(|i| AreaDrag::new(Moving::Tab(i), vec![i]));
    }

    /// A nub's drag began: the whole area moves, its front editor first on the chip. At a
    /// phone's width there is no other area on screen to drop it by: nothing moves.
    fn drag_area(&mut self, cx: &mut Cx, tab: LiveId) {
        if self.compact || self.is_closing_tab(tab) {
            return;
        }
        if self.collapse_anim.is_some() {
            self.finish_collapse(cx, None);
        }
        // the chip's press opened the area's menu: a drag moves the area instead
        if let Some(mut layer) = self.view.widget(cx, ids!(menu_layer)).borrow_mut::<crate::ui::menu::FabMenuLayer>() {
            layer.close(cx);
        }
        let Some(area) = self.area_of_shown_tab(tab) else { return };
        let Some((mut tabs, selected)) = self.areas.as_ref().and_then(|tree| tree.stack_of(area)) else { return };
        if selected < tabs.len() {
            let front = tabs.remove(selected);
            tabs.insert(0, front);
        }
        cx.start_dragging(vec![DragItem::FilePath { path: String::new(), internal_id: Some(tab) }]);
        cx.set_cursor(MouseCursor::Grabbing);
        self.drag = Some(AreaDrag::new(Moving::Area(area), tabs));
    }

    /// An independent layout change supersedes the original press geometry and its preview.
    fn reset_corner(&mut self, cx: &mut Cx) {
        self.corner = None;
        if let Some(mut nubs) = self.view.widget(cx, ids!(area_nubs)).borrow_mut::<FabAreaNotches>() {
            nubs.cancel_corner(cx);
        }
    }

    fn corner_action(&mut self, cx: &mut Cx, tab: LiveId, corner: Corner, start: DVec2, at: DVec2, phase: CornerPhase) {
        let Some(mut gesture) = self.corner.take() else {
            // A maximized leaf fills the dock even after its tree is split. There is no
            // visible sibling or sash in that presentation to preview or commit.
            if matches!(phase, CornerPhase::Move) && start == at && !self.compact && self.maximized.is_none() && self.collapse_anim.is_none() {
                let Some(area) = self.area_of_shown_tab(tab) else { return };
                let neighbours = self.area_rects(cx);
                let Some(&(_, rect)) = neighbours.iter().find(|(id, _)| *id == area) else { return };
                self.corner = Some(CornerGesture { area, rect, neighbours, preview: CornerPreview::None });
            }
            return;
        };
        match phase {
            CornerPhase::Move => {
                self.move_corner(cx, &mut gesture, corner, start, at);
                self.corner = Some(gesture);
            }
            CornerPhase::End => match gesture.preview {
                CornerPreview::Split { side, editor, align, .. } => {
                    cx.action(ShellAction::EditAreas(WorkspaceOp::Split { area: gesture.area, side, editor, align }));
                }
                CornerPreview::Join { neighbour } => {
                    if gesture.neighbours.iter().any(|(id, r)| *id == neighbour && r.contains(at)) {
                        cx.action(ShellAction::EditAreas(WorkspaceOp::Close { area: neighbour }));
                    } else {
                        self.relayout(cx);
                    }
                }
                CornerPreview::None => {}
            },
            CornerPhase::Cancel => {
                if !matches!(gesture.preview, CornerPreview::None) {
                    self.relayout(cx);
                }
            }
        }
    }

    /// Load a split preview once. Later moves set that sash in O(1). Join targeting costs
    /// O(areas) per move against the press geometry and loads a layout only when the target
    /// changes, including when the pointer leaves the sibling and the original layout returns.
    fn move_corner(&mut self, cx: &mut Cx, gesture: &mut CornerGesture, corner: Corner, start: DVec2, at: DVec2) {
        if let CornerPreview::Split { side, splitter, align, .. } = &mut gesture.preview {
            *align = corner_align(gesture.rect, *side, at);
            self.view.dock(cx, ids!(main.dock)).set_splitter_align(cx, *splitter, *align, false);
            return;
        }
        let Some(base) = self.areas.as_ref() else { return };
        let aim = corner_aim(base, gesture.area, gesture.rect, corner, start, at, &gesture.neighbours);
        if let CornerPreview::Join { neighbour } = gesture.preview {
            if matches!(aim, CornerAim::Join { neighbour: target } if target == neighbour) {
                return;
            }
            // Coming back inside withdraws the join. The next move may choose a split.
            gesture.preview = CornerPreview::None;
            self.relayout(cx);
            return;
        }
        let area = gesture.area;
        let op = match aim {
            CornerAim::Split { side, align } => {
                let editor = split_editor(base, base.instance(area).map(|i| i.editor));
                WorkspaceOp::Split { area, side, editor, align }
            }
            CornerAim::Join { neighbour } => WorkspaceOp::Close { area: neighbour },
            CornerAim::Undecided => return,
        };
        let mut tree = base.clone();
        if tree.apply(op).is_err() {
            return;
        }
        let mut map = self.present_now(&tree, &[]);
        gesture.preview = match op {
            WorkspaceOp::Split { side, editor, align, .. } => {
                let Some((parent, ..)) = tree.parent_split(area) else { return };
                let splitter = Self::split_dock_id(&tree, parent);
                let Some(DockItem::Splitter { align: shown, .. }) = map.get_mut(&splitter) else { return };
                // The narrow layout normally fits pinned columns to a third. This sash is
                // under the pointer, including on the first draw of the preview.
                *shown = align;
                CornerPreview::Split { side, editor, align, splitter }
            }
            WorkspaceOp::Close { area: neighbour } => CornerPreview::Join { neighbour },
            _ => return,
        };
        self.apply_layout(cx, map);
    }

    /// Where a drop at `pos` lands in the tree as it is (`base`), read off the layout shown now
    /// (`shown`, a preview when `preview`): its tab sets and splits are base's but for the drag's
    /// own ghost (`ghost`), and over the ghost the target stays.
    fn aim(&self, base: &AreaTree, shown: &AreaTree, preview: bool, ghost: &[Instance], pos: DropPosition) -> Aim {
        let root = live_id!(root);
        // the preview's ghost: a new area (or split) whose id may be one the drag left
        let ghostly = |node: AreaId| preview && shown.stack_of(node).is_some_and(|(tabs, _)| tabs.iter().any(|i| ghost.contains(i)));
        match pos.part() {
            DropPart::Tab => {
                let tab = pos.id();
                if tab == GHOST_TAB {
                    return Aim::Keep;
                }
                if let Some(area) = base.area_of_tab(tab) {
                    let k = base.stack_of(area).and_then(|(tabs, _)| tabs.iter().position(|i| i.tab() == tab)).unwrap_or(0);
                    return Aim::At(area, DropAt::Before(k));
                }
                // a mode's editor: into the stack it joined
                match self.area_of_shown_tab(tab).filter(|a| base.stack_of(*a).is_some()) {
                    Some(area) => Aim::At(area, DropAt::Center),
                    None => Aim::Keep,
                }
            }
            DropPart::Bar => {
                let split = shown.split_of_live_id(pos.id());
                if split.and_then(|s| shown.parts(s)).is_some_and(|(_, a, b)| ghostly(a) || ghostly(b)) {
                    return Aim::Keep;
                }
                let parts = split.and_then(|split| base.parts(split));
                match parts {
                    Some((axis, a, _)) => Aim::At(a, DropAt::Side(if axis == SplitterAxis::Horizontal { Side::Right } else { Side::Down })),
                    None => Aim::Keep,
                }
            }
            part => {
                let at = match part {
                    DropPart::Left => DropAt::Side(Side::Left),
                    DropPart::Right => DropAt::Side(Side::Right),
                    DropPart::Top => DropAt::Side(Side::Up),
                    DropPart::Bottom => DropAt::Side(Side::Down),
                    _ => DropAt::Center,
                };
                let node = if pos.id() == root {
                    // the dock's root: the area maximized, else the shown tree's top (the whole
                    // tree for its outer band)
                    self.maximized.unwrap_or(shown.id())
                } else {
                    match shown.area_of_live_id(pos.id()) {
                        Some(area) => area,
                        None => return Aim::Keep,
                    }
                };
                if ghostly(node) {
                    return Aim::Keep;
                }
                let node = if base.contains(node) { node } else if pos.id() == root { base.id() } else { return Aim::Keep };
                if at == DropAt::Center && base.stack_of(node).is_none() {
                    return Aim::Keep;
                }
                Aim::At(node, at)
            }
        }
    }

    /// The pointer of a drag moved over the dock: where its drop would land, and when that
    /// changed, the layout as if it were dropped there, a ghost in its room. Per drag event an
    /// O(tab sets + splits) drop query and O(nodes) mapping; a tree edit and a dock load only
    /// when the target changes. The query waits until the last preview was drawn (its rects).
    fn drag_over(&mut self, cx: &mut Cx, abs: DVec2) {
        let Some(drag) = &self.drag else { return };
        if !drag.drawn {
            return;
        }
        let Some(base) = self.areas.clone() else { return };
        let Some(pos) = self.view.dock(cx, ids!(main.dock)).drop_position(cx, abs) else { return };
        let shown = drag.shown.as_ref().unwrap_or(&base);
        let target = match self.aim(&base, shown, drag.shown.is_some(), &drag.ghost, pos) {
            Aim::Keep => return,
            Aim::At(to, at) => Some((to, at)),
        };
        if target == drag.target {
            return;
        }
        let what = drag.what;
        let preview = target.and_then(|(to, at)| {
            let mut tree = base.clone();
            tree.apply(WorkspaceOp::Move { what, to, at }).ok().map(|_| tree)
        });
        let ghost = drag.ghost.clone();
        let was_shown = drag.shown.is_some();
        let map = match &preview {
            Some(tree) => Some(self.present_now(tree, &ghost)),
            // a drop there changes nothing: the areas as they are, loaded again only when a
            // preview shows
            None => was_shown.then(|| self.present_now(&base, &[])),
        };
        if let Some(drag) = &mut self.drag {
            drag.target = target;
            drag.shown = preview;
            drag.drawn = map.is_none();
        }
        if let Some(map) = map {
            self.apply_layout(cx, map);
        }
    }

    /// The drag left the dock: the areas as they are, nothing aimed at.
    fn drag_off(&mut self, cx: &mut Cx) {
        let Some(drag) = &mut self.drag else { return };
        if drag.target.take().is_none() {
            return;
        }
        if drag.shown.take().is_some() {
            drag.drawn = false;
            self.relayout(cx);
        }
    }

    /// The drag dropped on the dock: the one `Move` the preview showed, through the state (the
    /// shown layout is what it makes; the state lays it out again at its next draw). Nothing
    /// aimed at: the areas as they were.
    fn drop_areas(&mut self, cx: &mut Cx) {
        let Some(drag) = self.drag.take() else { return };
        match (drag.target, drag.shown.is_some()) {
            (Some((to, at)), true) => cx.action(ShellAction::EditAreas(WorkspaceOp::Move { what: drag.what, to, at })),
            (_, shown) => {
                if shown {
                    self.relayout(cx);
                }
            }
        }
    }

    /// What an outside edit asks of the screen, wherever it shows: Follow AI, the Firmware's
    /// washed lines, the areas' outlines.
    fn outside_edits(&mut self, cx: &mut Cx, state: Option<&AppState>, actions: &Actions) {
        for edit in actions.iter().filter_map(|a| a.downcast_ref::<ElecOutsideEdit>()) {
            if let Some(state) = state {
                self.follow_ai(cx, state, edit);
            }
            self.flash_firmware(cx, edit);
            self.outline_edited(cx, edit);
        }
    }

    /// Bring a panel forward: its tab in front where the dock shows it, else the areas change
    /// to show it (a [`WorkspaceOp::Reveal`] through the state, as every area edit goes).
    /// At a phone's width the area holding it becomes the one in use, or, held by none, the area
    /// its Reveal puts it in. Part is the exception: only the placement sync puts it on screen
    /// (its sidebar or its transient tab), so it is never revealed into the saved tree.
    pub fn show_panel(&mut self, cx: &mut Cx, panel: Editor) {
        if matches!(panel, Editor::Analysis | Editor::Strength) {
            cx.action(ShellAction::SetPlateMode(PlateMode::Analysis));
            cx.action(ShellAction::AnalysisSidebar(true));
            if let Some(vp) = self.areas.as_ref().and_then(|t| t.showing(Editor::Viewport)) {
                self.set_focused_area(cx, Some(vp), true, true);
            }
            return;
        }
        let (panel, analysis_section) = match panel {
            Editor::Slice => (Editor::Analysis, Some(crate::ui::analysis_panel::AnalysisSection::Slice)),
            Editor::Force => (Editor::Analysis, Some(crate::ui::analysis_panel::AnalysisSection::Force)),
            Editor::Mechanics => (Editor::Analysis, Some(crate::ui::analysis_panel::AnalysisSection::Mechanics)),
            other => (other, None),
        };
        if let Some(section) = analysis_section {
            self.open_analysis_section(cx, section);
        }
        if panel == Editor::Parts && !self.parts_tab_shown {
            if self.parts_side_offered {
                cx.action(StageAction::PartsSidebar(true));
                if let Some(vp) = self.areas.as_ref().and_then(|t| t.showing(Editor::Viewport)) {
                    self.set_focused_area(cx, Some(vp), true, true);
                } else if let Some((area, instance)) = self.areas.as_ref().and_then(|t| {
                    t.instances().into_iter().find(|(_, i)| i.editor == Editor::Viewport)
                }) {
                    cx.action(ShellAction::EditAreas(WorkspaceOp::Select { area, instance }));
                    self.set_focused_area(cx, Some(area), true, true);
                }
            }
            return;
        }
        if panel == Editor::Part && !self.part_tab_shown {
            if self.part_side_offered {
                cx.action(StageAction::PartSidebar(true));
                if let Some(vp) = self.areas.as_ref().and_then(|t| t.showing(Editor::Viewport)) {
                    self.set_focused_area(cx, Some(vp), true, true);
                } else if let Some((area, instance)) = self.areas.as_ref().and_then(|t| {
                    t.instances().into_iter().find(|(_, i)| i.editor == Editor::Viewport)
                }) {
                    cx.action(ShellAction::EditAreas(WorkspaceOp::Select { area, instance }));
                    self.set_focused_area(cx, Some(area), true, true);
                }
            }
            return;
        }
        if self.set_of_tab(panel.tab()).is_some() {
            self.view.dock(cx, ids!(main.dock)).select_tab(cx, panel.tab());
            self.screen_stale = true;
            self.tab_pressed(cx, panel.tab(), None);
            return;
        }
        if matches!(panel, Editor::Parts | Editor::Part) { return; }
        self.focus_editor = Some(panel);
        if self.compact {
            let held = self.areas.as_ref().and_then(|tree| tree.instances().into_iter().find(|(_, i)| i.editor == panel).map(|(area, i)| (area, i, tree.instance(area) == Some(i))));
            if let (Some((area, instance, front)), Some((ws, _))) = (held, self.shown) {
                self.pressed_area = Some((ws, area));
                self.set_focused_area(cx, Some(area), false, true);
                if front {
                    self.relayout(cx);
                } else {
                    // the tree's reload shows it, in front of the area now in use
                    cx.action(ShellAction::EditAreas(WorkspaceOp::Select { area, instance }));
                }
                return;
            }
            self.follow = Some(panel);
        }
        let from = self.pressed_area.filter(|(ws, _)| self.shown.is_some_and(|(shown, _)| shown == *ws)).map(|(_, area)| area);
        cx.action(ShellAction::EditAreas(WorkspaceOp::Reveal { editor: panel, from }));
    }

    fn press_area(&self, part: DropPart, id: LiveId) -> Option<AreaId> {
        let tree = self.areas.as_ref()?;
        match part {
            DropPart::Tab => tree.area_of_tab(id).or_else(|| self.area_of_shown_tab(id)),
            DropPart::Bar => None,
            _ => self.area_of_set(id),
        }
    }

    fn menu_open(&self, cx: &Cx) -> bool {
        self.view.widget(cx, ids!(menu_layer))
            .borrow::<crate::ui::menu::FabMenuLayer>()
            .is_some_and(|layer| layer.is_open())
    }

    /// Front `(tab_id, kind)` currently shown in `area` of the live dock layout.
    fn front_tab_of_area(&self, area: AreaId) -> Option<(LiveId, LiveId)> {
        self.layout.iter().find_map(|(set, item)| match item {
            DockItem::Tabs { tabs, selected, .. } if self.area_of_set(*set) == Some(area) => {
                let tab = *tabs.get(*selected)?;
                match self.layout.get(&tab) {
                    Some(DockItem::Tab { kind, .. }) if tab != GHOST_TAB => Some((tab, *kind)),
                    _ => None,
                }
            }
            _ => None,
        })
    }

    /// The dock area currently holding dock focus, if valid in the shown workspace.
    pub fn focused_area(&self) -> Option<AreaId> {
        let (shown_ws, _) = self.shown?;
        let (ws, area) = self.focused_area?;
        (ws == shown_ws && !self.is_closing_area(area) && self.front_tab_of_area(area).is_some()).then_some(area)
    }

    /// The front tab and editor of the dock area currently holding dock focus.
    pub fn focused_tab(&self) -> Option<(LiveId, Editor)> {
        let area = self.focused_area()?;
        let (tab, kind) = self.front_tab_of_area(area)?;
        Some((tab, Editor::of_kind(kind)?))
    }

    /// True when dock focus rests on the floating Parts/Part sidebar inside a 3D viewport area.
    pub fn focused_part_sidebar(&self) -> bool {
        self.focused_part_sidebar && self.focused_tab().is_some_and(|(_, editor)| editor == Editor::Viewport)
    }

    fn push_focus_to_notches(&self, cx: &mut Cx) {
        let tab = if self.page.is_some() { None } else { self.focused_tab().map(|(tab, _)| tab) };
        let sidebar = tab.is_some() && self.focused_part_sidebar();
        if let Some(mut nubs) = self.view.widget(cx, ids!(area_nubs)).borrow_mut::<FabAreaNotches>() {
            nubs.set_focus(cx, tab, sidebar);
        }
    }

    fn set_focused_area(&mut self, cx: &mut Cx, area: Option<AreaId>, part_sidebar: bool, clear_key_focus: bool) {
        let next = area.and_then(|area| self.shown.map(|(ws, _)| (ws, area)));
        let next_sidebar = next.is_some() && part_sidebar;
        let changed = self.focused_area != next || self.focused_part_sidebar != next_sidebar;
        self.focused_area = next;
        self.focused_part_sidebar = next_sidebar;
        if changed && clear_key_focus {
            cx.set_key_focus(Area::Empty);
        }
        self.push_focus_to_notches(cx);
    }

    /// Re-validates dock focus after a layout or tab change and syncs the visual focus outline.
    fn sync_focus(&mut self, cx: &mut Cx) {
        let Some((shown_ws, _)) = self.shown else {
            self.focused_area = None;
            self.focused_part_sidebar = false;
            self.push_focus_to_notches(cx);
            return;
        };
        if let Some(editor) = self.focus_editor.take() {
            if let Some(area) = self.areas.as_ref().and_then(|tree| tree.showing(editor)) {
                if self.front_tab_of_area(area).is_some() {
                    self.focused_area = Some((shown_ws, area));
                    self.focused_part_sidebar = false;
                }
            }
        }
        let valid = self.focused_area
            .filter(|(ws, area)| *ws == shown_ws && !self.is_closing_area(*area) && self.front_tab_of_area(*area).is_some());
        if valid.is_none() {
            // In a single-area layout, focus that sole pane automatically so typing works right away.
            let mut shown_areas = self.layout.iter().filter_map(|(set, item)| match item {
                DockItem::Tabs { tabs, selected, .. } if tabs.get(*selected).is_some_and(|t| *t != GHOST_TAB) => {
                    self.area_of_set(*set).filter(|a| !self.is_closing_area(*a))
                }
                _ => None,
            });
            let first = shown_areas.next();
            let second = shown_areas.next();
            self.focused_area = if second.is_none() { first.map(|a| (shown_ws, a)) } else { None };
            self.focused_part_sidebar = false;
        }
        if self.focused_part_sidebar && !self.focused_tab().is_some_and(|(_, e)| e == Editor::Viewport) {
            self.focused_part_sidebar = false;
        }
        self.push_focus_to_notches(cx);
    }

    fn point_in_part_sidebar(&self, cx: &Cx, area: AreaId, abs: DVec2) -> bool {
        let Some((tab, kind)) = self.front_tab_of_area(area) else { return false };
        if Editor::of_kind(kind) != Some(Editor::Viewport) {
            return false;
        }
        let body = self.view.dock(cx, ids!(main.dock)).item(tab);
        let flyout = body.view(cx, ids!(view_flyout));
        if flyout.visible() {
            let options_card = body.view(cx, ids!(view_flyout.options_card));
            if options_card.area().is_valid(cx) && options_card.area().rect(cx).contains(abs) {
                return false;
            }
        }
        let part_card = body.view(cx, ids!(model_ui.part_side.part_room.part_card));
        if body.view(cx, ids!(model_ui.part_side)).visible()
            && part_card.area().is_valid(cx)
            && part_card.area().rect(cx).contains(abs)
        {
            return true;
        }
        let analysis_card = body.view(cx, ids!(model_ui.analysis_side.analysis_card));
        body.view(cx, ids!(model_ui.analysis_side)).visible()
            && analysis_card.area().is_valid(cx)
            && analysis_card.area().rect(cx).contains(abs)
    }

    /// Resolves the toolbar search widget for the currently focused dock tab, if that tab has one.
    fn focused_search_target(&self, cx: &Cx) -> Option<DockSearchTarget> {
        if self.page.is_some() || self.menu_open(cx) {
            return None;
        }
        let (tab, editor) = self.focused_tab()?;
        let body = self.view.dock(cx, ids!(main.dock)).item(tab);
        if body.is_empty() {
            return None;
        }
        let pick_search = |path: &[LiveId]| -> Option<DockSearchTarget> {
            let w = body.widget(cx, path);
            (!w.is_empty() && w.visible()).then_some(DockSearchTarget::FabSearch(w))
        };
        match editor {
            Editor::Plates => pick_search(ids!(tools.search)),
            Editor::Parts => pick_search(ids!(tools.filter)),
            Editor::Part => pick_search(ids!(editor_bar.search)),
            Editor::Slicer => pick_search(ids!(bar.search)),
            Editor::Slice | Editor::Analysis => pick_search(ids!(editor_bar.search)),
            Editor::Printer => pick_search(ids!(editor_bar.search)),
            Editor::Library => {
                let w = body.widget(cx, ids!(library));
                (!w.is_empty() && w.visible()).then_some(DockSearchTarget::Library(w))
            }
            Editor::Viewport if self.focused_part_sidebar => {
                if body.view(cx, ids!(model_ui.analysis_side)).visible() {
                    if let Some(t) = pick_search(ids!(model_ui.analysis_side.analysis_card.analysis_panel.side_bar.search)) {
                        return Some(t);
                    }
                }
                if !body.view(cx, ids!(model_ui.part_side)).visible() {
                    return None;
                }
                pick_search(ids!(model_ui.part_side.part_room.part_card.side_body.side_bar.side_search_parts))
                    .or_else(|| pick_search(ids!(model_ui.part_side.part_room.part_card.side_body.side_bar.side_search_part)))
            }
            _ => None,
        }
    }

    /// Whether the currently focused dock tab (or floating Parts/Part sidebar) has a toolbar search
    /// input that `Cmd/Ctrl+F` can open and focus.
    pub fn has_focused_search(&self, cx: &Cx) -> bool {
        self.focused_search_target(cx).is_some()
    }

    /// Opens and focuses the toolbar search input of the currently focused dock tab (or floating
    /// Parts/Part sidebar). Returns true if a search target was opened and focused.
    pub fn open_focused_search(&mut self, cx: &mut Cx) -> bool {
        let Some(target) = self.focused_search_target(cx) else {
            return false;
        };
        match target {
            DockSearchTarget::FabSearch(widget) => {
                let Some(mut search) = widget.borrow_mut::<crate::ui::widgets::FabSearch>() else {
                    return false;
                };
                search.focus_search(cx);
                true
            }
            DockSearchTarget::Library(widget) => {
                let Some(mut lib) = widget.borrow_mut::<fab_elec_view::library::LibraryPanel>() else {
                    return false;
                };
                lib.focus_search(cx);
                true
            }
        }
    }

    /// Keeps the area a press lands in (a tab's, or the body's under it), updating both dock focus
    /// and the Reveal anchor. Per press: O(areas) rect checks (with drop query fallback).
    fn note_press(&mut self, cx: &mut Cx, abs: DVec2) {
        if self.menu_open(cx) {
            return;
        }
        let (Some((ws, _)), Some(_)) = (self.shown, self.areas.as_ref()) else { return };
        let area = self.area_rects(cx).into_iter()
            .find(|(_, rect)| rect.contains(abs))
            .map(|(area, _)| area)
            .or_else(|| {
                self.view.dock(cx, ids!(main.dock))
                    .drop_position(cx, abs)
                    .and_then(|pos| self.press_area(pos.part(), pos.id()))
            });
        if let Some(area) = area {
            if self.is_closing_area(area) {
                return;
            }
            self.pressed_area = Some((ws, area));
            let part_sidebar = self.point_in_part_sidebar(cx, area, abs);
            self.set_focused_area(cx, Some(area), part_sidebar, true);
        } else {
            let dock_rect = self.view.dock(cx, ids!(main.dock)).area().rect(cx);
            if dock_rect.size.x > 0.0 && dock_rect.size.y > 0.0 && !dock_rect.contains(abs) {
                self.set_focused_area(cx, None, false, false);
            }
        }
    }

    /// The dock's own actions: a tab's drag starts (the areas take its drop, `handle_event`), a
    /// file from outside dragged over or dropped (it opens).
    fn dock_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let dock = self.view.dock(cx, ids!(main.dock));
        for action in actions {
            let action = action.as_widget_action().cast();
            // a tab forward or a drop: what shows may have changed
            self.screen_stale |= matches!(action, DockAction::TabWasPressed(_) | DockAction::Drop(_) | DockAction::TabCloseWasPressed(_));
            match action {
                DockAction::ShouldTabStartDrag(tab_id) => {
                    if self.is_closing_tab(tab_id) {
                        continue;
                    }
                    if self.collapse_anim.is_some() {
                        self.finish_collapse(cx, None);
                    }
                    self.drag_tab(tab_id);
                    dock.tab_start_drag(cx, tab_id, DragItem::FilePath { path: String::new(), internal_id: Some(tab_id) });
                }
                // The dock is under every panel, so it sees a drag first: a file from outside
                // opens (the areas answer their own drags in `handle_event`).
                DockAction::Drag(drag) => {
                    if has_outside_file(&drag.items) {
                        *drag.response.lock().unwrap() = DragResponse::Copy;
                    }
                }
                DockAction::Drop(drop) => {
                    if !is_internal(&drop.items) {
                        open_dropped_files(cx, &drop.items);
                    }
                }
                _ => {}
            }
        }
    }

    /// A drag of the areas' own over the window: the preview follows it over the dock, leaving
    /// the dock puts the areas back, its drop applies its move, its end without one (Escape)
    /// puts them back.
    fn area_drag_event(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::Drag(e) if self.drag.is_some() && is_internal(&e.items) => {
                if let Some(drag) = &mut self.drag {
                    drag.at = Some(e.abs);
                }
                self.redraw_chip(cx);
                cx.set_cursor(MouseCursor::Grabbing);
                if self.view.dock(cx, ids!(main.dock)).area().rect(cx).contains(e.abs) {
                    *e.response.lock().unwrap() = DragResponse::Move;
                    self.drag_over(cx, e.abs);
                } else {
                    self.drag_off(cx);
                }
            }
            Event::Drop(e) if self.drag.is_some() && is_internal(&e.items) => {
                self.drop_areas(cx);
                self.redraw_chip(cx);
            }
            Event::DragEnd => {
                if let Some(drag) = self.drag.take() {
                    if drag.shown.is_some() {
                        self.relayout(cx);
                    }
                    self.redraw_chip(cx);
                }
            }
            _ => {}
        }
    }
}

enum DockSearchTarget {
    FabSearch(WidgetRef),
    Library(WidgetRef),
}

/// The editor an electronics view names.
fn elec_editor(e: ElecEditor) -> Editor {
    match e {
        ElecEditor::Schematic => Editor::Circuit,
        ElecEditor::Board => Editor::Board,
        ElecEditor::Firmware => Editor::Firmware,
        ElecEditor::Bench => Editor::Bench,
    }
}

/// What a split beside `front` shows: in electronics the first of its editors not on screen;
/// elsewhere the first editor of `front`'s group no area holds, else the first of any group
/// (but Experimental's), else another Scope.
fn split_editor(tree: &AreaTree, front: Option<Editor>) -> Editor {
    if front.is_some_and(|e| e.family() == Some(Family::Electronics)) {
        return layouts::next_editor(tree);
    }
    let free = |e: &&Editor| tree.showing(**e).is_none();
    let group = MENU.iter().find(|(_, editors)| front.is_some_and(|f| editors.contains(&f)));
    group.and_then(|(_, editors)| editors.iter().find(free))
        .or_else(|| MENU.iter().filter(|(name, _)| *name != "Experimental").flat_map(|(_, editors)| editors.iter()).find(free))
        .copied()
        .unwrap_or(Editor::Scope)
}

/// A drag the app started itself (a tab, a nub): its items carry an internal id.
fn is_internal(items: &[DragItem]) -> bool {
    matches!(items.first(), Some(DragItem::FilePath { internal_id: Some(_), .. }))
}

/// A file from outside the app (dock tab drags carry no path).
fn has_outside_file(items: &[DragItem]) -> bool {
    items.iter().any(|i| matches!(i, DragItem::FilePath { path, internal_id: None } if !path.is_empty()))
}

/// The files from outside the app a drag carries.
fn outside_files(items: &[DragItem]) -> Vec<std::path::PathBuf> {
    items.iter().filter_map(|i| match i {
        DragItem::FilePath { path, internal_id: None } if !path.is_empty() => Some(std::path::PathBuf::from(path)),
        _ => None,
    }).collect()
}

fn open_dropped_files(cx: &mut Cx, items: &[DragItem]) {
    let paths = outside_files(items);
    if !paths.is_empty() {
        cx.action(ShellAction::DropFiles(paths));
    }
}

/// Raise a panel from anywhere (menus, the header, the AI): the shell docks it.
#[derive(Clone, Copy, Debug)]
pub struct ShowPanel(pub Editor);

#[derive(Clone, Copy, Debug)]
pub struct RevealProposal(pub ProposalId);

/// Bring a panel of a workspace forward once that workspace's layout shows: at once when it shows
/// now, else right after the switch (which loads its own layout first). The newest wins.
#[derive(Clone, Copy, Debug)]
pub struct ShowPanelIn(pub Workspace, pub Editor);

/// The AI pointed a Scope at a net (`fab.workspace_edit`'s `focus`): the net's lane in the Scope
/// whose dock tab is `tab`, revealed and lit (the focus brought the tab forward already).
#[derive(Clone, Debug)]
pub struct ShowLane {
    pub tab: LiveId,
    pub net: String,
}

/// The editors an AI layout change pointed at: their areas take the fading AI outline
/// ([`FabAreaNotches::light`]), in the order named.
#[derive(Clone, Debug)]
pub struct LightEditors(pub Vec<Editor>);

impl Widget for FabShell {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::Signal) { self.sync_review(cx, false); }
        if let Event::NextFrame(ne) = event {
            if self.collapse_anim.as_ref().is_some_and(|a| ne.set.contains(&a.next_frame)) {
                let state = scope.data.get_mut::<AppState>();
                self.step_collapse(cx, ne.time, state);
            }
        }
        if let Event::Actions(actions) = event {
            if self.nub_actions(cx, actions) {
                return;
            }
        }
        if let Event::MouseDown(e) = event {
            self.note_press(cx, e.abs);
        } else if let Event::TouchUpdate(e) = event {
            if let Some(touch) = e.touches.iter().find(|t| t.state == makepad_widgets_core::event::TouchState::Start) {
                self.note_press(cx, touch.abs);
            }
        }
        // Cmd/Ctrl+F opens and focuses the toolbar search input for the focused dock tab
        // (or focused floating Parts/Part sidebar).
        if let Event::KeyDown(ke) = event {
            let m = ke.modifiers;
            let modal_open = scope.data.get::<AppState>().is_some_and(|s| {
                s.ui.keymap_help_open
                    || s.ui.about_open
                    || !s.ui.trash_ask.is_empty()
                    || s.ui.save_ask.is_some()
                    || s.ui.command_palette_open
            });
            if !keymap::capturing()
                && !modal_open
                && !ke.is_repeat
                && ke.key_code == KeyCode::KeyF
                && m.is_primary()
                && !m.shift
                && !m.alt
                && self.open_focused_search(cx)
            {
                return;
            }
        }
        self.view.handle_event(cx, event, scope);
        // Keep the resident AI dock panel's engine pumped on background events even when its tab
        // is closed or stacked behind another editor.
        if matches!(event, Event::Signal | Event::NextFrame(_) | Event::Timer(_) | Event::Actions(_))
            && !self.is_closing_tab(Editor::Ai.tab())
            && scope.data.get::<AppState>().is_none_or(|s| !s.ui.on_screen(Editor::Ai))
        {
            let resident_ai = {
                let dock = self.view.dock(cx, ids!(main.dock));
                dock.borrow_mut().and_then(|mut d| d.items().get(&Editor::Ai.tab()).map(|(_, body)| body.clone()))
            };
            if let Some(body) = resident_ai {
                body.handle_event(cx, event, scope);
            }
        }

        if let Event::Actions(actions) = event {
            // the temporary layout's strip: Keep moves it into the row, Back drops it
            if self.view.button(cx, ids!(temp_strip.keep)).clicked(actions) {
                cx.action(ShellAction::EditWorkspaces(ListOp::Keep(None)));
            }
            if self.view.button(cx, ids!(temp_strip.back)).clicked(actions) {
                cx.action(ShellAction::EditWorkspaces(ListOp::Dismiss));
            }
            self.dock_actions(cx, actions);
            for choice in actions.iter().filter_map(|a| a.downcast_ref::<fab_elec_view::live::transport::BenchChosen>()) {
                crate::view_prefs::save_bench(&choice.project, &choice.name);
            }
            let state = scope.data.get::<AppState>();
            let workspaces = state.map(|s| &s.ui.workspaces);
            self.area_actions(cx, actions, state);
            self.outside_edits(cx, state, actions);
            for a in actions.iter().filter_map(|a| a.downcast_ref::<ShowPanel>()) {
                self.show_panel(cx, a.0);
            }
            for reveal in actions.iter().filter_map(|a| a.downcast_ref::<RevealProposal>()) {
                let area = self.view.view(cx, ids!(main.review_area));
                let widget = area.widget(cx, ids!(review));
                let y = widget.borrow_mut::<ReviewStrip>().and_then(|mut strip| strip.reveal(cx, reveal.0));
                if let Some(y) = y { area.set_scroll_pos(cx, dvec2(0.0, y)); }
            }
            // an electronics view's ask for one of its editors
            for a in actions.iter().filter_map(|a| a.downcast_ref::<fab_elec_view::ElecPanel>()) {
                self.show_panel(cx, match a {
                    fab_elec_view::ElecPanel::Library => Editor::Library,
                    fab_elec_view::ElecPanel::Checks => Editor::Checks,
                    fab_elec_view::ElecPanel::BoardControls => Editor::BoardControls,
                });
                // Place part: the Library's search takes the keyboard
                self.library_search |= *a == fab_elec_view::ElecPanel::Library;
            }
            for &ShowPanelIn(ws, panel) in actions.iter().filter_map(|a| a.downcast_ref::<ShowPanelIn>()) {
                if self.kind == Some(ws) {
                    self.panel_in = None;
                    self.show_panel(cx, panel);
                } else {
                    self.panel_in = Some((ws, panel));
                }
            }
            if self.shows_elec() {
                self.circuit_strip_actions(cx, actions);
                self.library_prefs(cx, actions, workspaces);
                self.power_flyout(cx, actions);
                self.board_flyouts(cx, actions);
            }
            // A probe's card, or a wire clicked, on the sheet or the board shows its lane in the Scope.
            for a in actions.iter().filter_map(|a| a.downcast_ref::<fab_elec_view::live::flags::OpenInScope>()) {
                self.open_in_scope(cx, Editor::Scope.tab(), &a.0, false);
            }
            for a in actions.iter().filter_map(|a| a.downcast_ref::<fab_elec_view::instruments::logic_view::ShowInScope>()) {
                self.open_in_scope(cx, Editor::Scope.tab(), &a.0, true);
            }
            // The AI's `focus` on a Scope: its lane of the net in that Scope.
            for a in actions.iter().filter_map(|a| a.downcast_ref::<ShowLane>()) {
                self.open_in_scope(cx, a.tab, &a.net, false);
            }
            // The AI's layout change: the areas it pointed at take the fading AI outline.
            for a in actions.iter().filter_map(|a| a.downcast_ref::<LightEditors>()) {
                let kinds: Vec<LiveId> = a.0.iter().map(|editor| editor.kind()).collect();
                if let Some(mut nubs) = self.view.widget(cx, ids!(area_nubs)).borrow_mut::<FabAreaNotches>() {
                    nubs.light(cx, &kinds, true);
                }
            }
            // A part card's 3D model rows ask for the External Resources and Licences page.
            if actions.iter().any(|a| a.downcast_ref::<fab_elec_view::explorer::view::ShowModelSources>().is_some()) {
                cx.action(ShellAction::ShowModelSources(Some(crate::api::SourcesPage::Licences)));
            }
            if actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::ShowPlates))) {
                self.show_panel(cx, Editor::Plates);
            }
            if actions.iter().any(|a| match a.downcast_ref::<ShellAction>() {
                Some(ShellAction::ShowAi(true)) => true,
                Some(ShellAction::StartAiProject(p)) if !p.trim().is_empty() => true,
                // App::handle_actions already applied ToggleAi before widgets handle Actions.
                Some(ShellAction::ToggleAi) => state.is_some_and(|s| s.ui.ai_visible()),
                _ => false,
            }) {
                self.focus_editor = Some(Editor::Ai);
                self.focus_ai = true;
            }
            // An electronics view's focus, plain or from its widget: the board pane answers it.
            for a in actions.iter() {
                let view_action = a.downcast_ref::<fab_elec_view::ViewAction>()
                    .or_else(|| a.as_widget_action().and_then(|w| w.action.downcast_ref::<fab_elec_view::ViewAction>()));
                match view_action {
                    Some(fab_elec_view::ViewAction::Focus(focus)) => {
                        self.answer_board_focus(cx, focus);
                        self.scope_follows(cx, Some(&focus.sel));
                    }
                    Some(fab_elec_view::ViewAction::Unfocus) => {
                        self.answer_board_unfocus(cx);
                        self.scope_follows(cx, None);
                    }
                    _ => {}
                }
                if let Some(group) = a.as_widget_action().and_then(|w| w.action.downcast_ref::<fab_elec_view::ViewState>()) {
                    self.answer_board_group(cx, &group.selected);
                }
            }
        }

        if let Some(state) = scope.data.get_mut::<AppState>() {
            self.bind_plates(cx, state);
            self.publish_screen(cx, state);
            // a sash moved: the file keeps it once the hand lets go
            let let_go = match event {
                Event::MouseUp(_) | Event::KeyUp(_) => true,
                Event::TouchUpdate(e) => e.touches.iter().all(|t| matches!(t.state, makepad_widgets_core::event::TouchState::Stop | makepad_widgets_core::event::TouchState::Cancel)),
                _ => false,
            };
            if state.ui.workspaces.unsaved && let_go {
                state.ui.workspaces.save();
            }
        }
        self.area_drag_event(cx, event);
        self.follow_file_drag(cx, event);
        // Files dropped anywhere on the window open: over the panels through the dock
        // (`dock_actions`), elsewhere (the header) here.
        match event.drag_hits(cx, self.view.area()) {
            DragHit::Drag(drag) => {
                if has_outside_file(&drag.items) {
                    *drag.response.lock().unwrap() = DragResponse::Copy;
                }
            }
            DragHit::Drop(drop) => open_dropped_files(cx, &drop.items),
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let mut want_ws: Option<WorkspaceDef> = None;
        let mut relay = false;
        let mut open_analysis: Option<(crate::ui::analysis_panel::AnalysisSection, bool)> = None;
        if let Some(state) = scope.data.get_mut::<AppState>() {
            if self.cameras_frame != Some(cx.drawing_id()) {
                state.view.settle_cameras();
                self.cameras_frame = Some(cx.drawing_id());
            }
            let current = state.ui.workspaces.current();
            if self.shown.is_none_or(|(id, _)| id != current.id) { self.extra_front.clear(); }
            // When no area holds Analysis, it comes and goes beside the lists (`slice_beside`)
            // or Slicer; when an area already holds it, entering Slice or Force brings it forward
            // and opens its section.
            let slice = state.print.play.active && !state.modeling();
            if self.slice_shown != slice {
                self.slice_shown = slice;
                if slice {
                    self.mode_changed(&current.tree, slice_beside(&current.tree), Editor::Analysis, true);
                    open_analysis = Some((crate::ui::analysis_panel::AnalysisSection::Slice, true));
                } else if self.force_shown {
                    self.mode_changed(&current.tree, Editor::Slicer, Editor::Analysis, true);
                } else {
                    self.mode_changed(&current.tree, slice_beside(&current.tree), Editor::Analysis, false);
                }
                relay = true;
            }
            let force = state.force_shown();
            if self.force_shown != force {
                self.force_shown = force;
                if force {
                    self.mode_changed(&current.tree, Editor::Slicer, Editor::Analysis, true);
                    open_analysis = Some((crate::ui::analysis_panel::AnalysisSection::Force, true));
                } else if self.slice_shown {
                    self.mode_changed(&current.tree, slice_beside(&current.tree), Editor::Analysis, true);
                } else {
                    self.mode_changed(&current.tree, Editor::Slicer, Editor::Analysis, false);
                }
                relay = true;
            }
            self.experimental = (state.ui.arm_shown, state.ui.scan_shown);
            // the temporary layout's strip comes, goes or changes its words: O(1) per draw
            let temp = state.ui.workspaces.temp.as_ref().filter(|t| t.def.id == state.ui.workspaces.current).map(|t| match t.by {
                ShownBy::Ai => (format!("Shown by the AI: {}", t.def.name), true),
                ShownBy::Person => (format!("Temporary layout: {}", t.def.name), false),
            });
            if self.temp_strip != temp {
                self.sync_temp_strip(cx, temp);
            }
            // the Plate's header strip (Mechanics' controls) comes or goes: its nub's look
            let strip = state.ui.in_mode(PlateMode::Mechanics);
            if self.plate_strip != strip {
                self.plate_strip = strip;
                if strip && open_analysis.is_none() {
                    open_analysis = Some((crate::ui::analysis_panel::AnalysisSection::Mechanics, false));
                }
                self.nubs(cx);
            }
            // a page over the workspace comes or goes (Back): the dock laid out again, bodies kept
            if self.page != state.ui.page {
                self.page = state.ui.page;
                relay = true;
            }
            if self.shown != Some((current.id, current.shape)) {
                want_ws = Some(current.clone());
            }
            let cur_vp_mode = ViewportMenuMode::from_state(state);
            if self.last_viewport_mode != Some(cur_vp_mode) {
                self.last_viewport_mode = Some(cur_vp_mode);
                if self.pending_viewport_mode.is_none() {
                    if let Some(inst) = self.active_viewport_instance() {
                        self.viewport_modes.insert(inst, cur_vp_mode);
                    }
                }
            }
        }
        let width = cx.peek_walk_turtle(walk).size.x;
        if width > 0.0 {
            self.width = width;
            // a phone's width: the area in use alone
            let compact = width < COMPACT;
            let narrow = width < NARROW;
            if compact != self.compact || narrow != self.narrow {
                self.compact = compact;
                self.narrow = narrow;
                relay = true;
            }
        }
        let mut animating_collapse = false;
        if let Some(def) = &want_ws {
            if !relay
                && self.collapse_anim.as_ref().is_some_and(|a| a.target.id == def.id && a.target.shape == def.shape)
            {
                if let Some(anim) = &mut self.collapse_anim {
                    anim.target = def.clone();
                }
                animating_collapse = true;
            } else if !relay && self.try_start_collapse(cx, def, scope.data.get_mut::<AppState>()) {
                animating_collapse = true;
            } else if self.collapse_anim.is_some() {
                self.cancel_collapse(cx);
            }
        } else if self.collapse_anim.is_some() {
            self.cancel_collapse(cx);
        }
        if !animating_collapse {
            if let Some(state) = scope.data.get_mut::<AppState>() {
                if relay || want_ws.is_some() {
                    self.update_part_placement(state, want_ws.as_ref());
                } else {
                    self.sync_part_placement(cx, state);
                }
            }
            if let Some(def) = want_ws {
                self.show_workspace(cx, &def);
                let kind = def.kind();
                if let Some((_, panel)) = self.panel_in.take_if(|(asked, _)| *asked == kind) {
                    self.show_panel(cx, panel);
                }
            } else if relay {
                self.drag = None;
                self.reset_corner(cx);
                self.relayout(cx);
            } else if self.narrow && self.width != self.narrow_fit {
                // resized while narrow: the pinned columns keep their third, no load
                self.narrow_fit = self.width;
                if let Some(tree) = &self.areas {
                    let dock = self.view.dock(cx, ids!(main.dock));
                    if self.maximized.is_none() {
                        for (split, align) in tree.narrow_sizes(self.width) {
                            dock.set_splitter_align(cx, Self::split_dock_id(tree, split), align, false);
                        }
                    }
                }
            }
        }
        if let Some((section, bring_forward)) = open_analysis {
            if bring_forward {
                self.bring_existing_analysis_forward(cx);
            }
            self.open_analysis_section(cx, section);
        } else if let Some(section) = self.pending_analysis_section {
            self.open_analysis_section(cx, section);
        }
        if let Some(drag) = &mut self.drag {
            drag.drawn = true;
        }
        if let Some(state) = scope.data.get_mut::<AppState>() {
            self.bind_plates(cx, state);
            self.sync_regions(cx, &state.ui.workspaces);
            self.publish_screen(cx, state);
            self.fit_library(cx, state);
        }
        // Fitting the recorder can send a persistent Resize. Its measurements must come from
        // the workspace's own geometry once the corner gesture has settled.
        if self.corner.is_none() && self.collapse_anim.is_none() {
            self.fit_transport(cx);
        }
        self.sync_review(cx, true);
        let step = self.view.draw_walk(cx, scope, walk);
        if step.is_step() {
            return step;
        }
        let dock_size = self.view.dock(cx, ids!(main.dock)).area().rect(cx).size;
        if dock_size.x > 1.0 && dock_size.y > 1.0 {
            self.last_dock_size = dock_size;
        }
        if let Some(section) = self.pending_analysis_section {
            self.open_analysis_section(cx, section);
        }
        if std::mem::take(&mut self.library_search) {
            let library = self.view.dock(cx, ids!(main.dock)).item(Editor::Library.tab());
            library.widget(cx, ids!(library.search)).set_key_focus(cx);
        }
        if self.focus_ai && scope.data.get::<AppState>().is_some_and(|s| s.ui.on_screen(Editor::Ai)) {
            self.focus_ai = false;
            self.focus_ai_input(cx);
        }
        let chip = scope.data.get::<AppState>().and_then(|s| s.ui.drop_chip.clone());
        self.draw_drop_chip(cx, chip.as_ref());
        DrawStep::done()
    }
}

impl FabShell {
    /// Returns the resident `AiChatPanel` inside Fab's docked `FabAiPanel` (`Editor::Ai`),
    /// instantiating the dock item lazily on first access so the conversation and engine stay
    /// resident across tab closes and workspace switches.
    pub fn ai_panel(&self, cx: &mut Cx) -> Option<WidgetRef> {
        let dock = self.view.dock(cx, ids!(main.dock));
        let body = dock.item_or_create(cx, Editor::Ai.tab(), Editor::Ai.kind())?;
        let chat = body.widget(cx, ids!(chat));
        (!chat.is_empty()).then_some(chat)
    }

    /// Focuses the composer input of Fab's docked AI assistant (`Editor::Ai`).
    pub fn focus_ai_input(&self, cx: &mut Cx) {
        let dock = self.view.dock(cx, ids!(main.dock));
        let body = dock.item(Editor::Ai.tab());
        if let Some(ai) = body.borrow::<crate::ui::ai_panel::FabAiPanel>() {
            ai.focus_input(cx);
        };
    }

    /// The Schematic's Library float shows only while no Library editor is on screen (it is the
    /// Schematic's quick-open; the editor holds the same library). Before each draw: O(1).
    fn fit_library(&mut self, cx: &mut Cx, state: &AppState) {
        let circuit = self.view.dock(cx, ids!(main.dock)).item(Editor::Circuit.tab());
        if let Some(mut view) = circuit.borrow_mut::<ExplorerView>() {
            view.set_library_hidden(cx, state.ui.on_screen(Editor::Library));
        };
    }

    /// Tell the state which editors the dock shows ([`UiState::screen`]) and which Plate views
    /// it holds hidden ([`UiState::plates_hidden`]; they let go of the scene host), once after each change;
    /// a change redraws the dock, for a panel may offer what is not on screen (the Part panel's
    /// Parameters). O(resident bodies) per change, nothing otherwise.
    fn publish_screen(&mut self, cx: &mut Cx, state: &mut AppState) {
        if !std::mem::take(&mut self.screen_stale) {
            return;
        }
        let dock = self.view.dock(cx, ids!(main.dock));
        let (screen, plates_hidden, plates_shown) = {
            let Some(mut dock) = dock.borrow_mut() else { return };
            let shown: Vec<LiveId> = dock.visible_items().map(|(id, _)| id).collect();
            let items = dock.items();
            let plate = Editor::Viewport.kind();
            let hidden: Vec<LiveId> = items.iter().filter(|(id, (kind, _))| *kind == plate && !shown.contains(id)).map(|(id, _)| *id).collect();
            let plates: Vec<WidgetRef> = shown.iter().filter_map(|id| items.get(id).filter(|(kind, _)| *kind == plate)).map(|(_, body)| body.clone()).collect();
            let active_kinds = shown.iter()
                .filter(|id| !self.is_closing_tab(**id))
                .filter_map(|id| items.get(id).map(|(kind, _)| *kind));
            (Editor::screen_bits(active_kinds), hidden, plates)
        };
        // the Plate views on screen by instance number: the first leads ([`ViewportState::lead_plate`])
        let mut shown: Vec<(u32, PaneId)> = plates_shown.iter()
            .filter_map(|body| body.borrow::<crate::ui::stage::FabStage>().and_then(|stage| stage.bound_plate()))
            .map(|(i, pane)| (i.n, pane)).collect();
        shown.sort_unstable_by_key(|(n, _)| *n);
        let shown: Vec<PaneId> = shown.into_iter().map(|(_, pane)| pane).collect();
        if shown != state.view.shown_plates {
            // the lead's one-per-window chrome moves with it
            state.view.shown_plates = shown;
            for body in &plates_shown {
                body.redraw(cx);
            }
        }
        if plates_hidden != state.ui.plates_hidden {
            // A Plate the dock stops showing lets go of the scene host: the Plate on screen takes
            // it at its next draw, and with it the studio and environment work every pane's
            // picture shares. It keeps its tiles and passes for its return, and draws what
            // changed meanwhile when it is shown again.
            let newly: Vec<LiveId> = plates_hidden.iter().filter(|tab| !state.ui.plates_hidden.contains(tab)).copied().collect();
            let again: Vec<LiveId> = state.ui.plates_hidden.iter().filter(|tab| !plates_hidden.contains(tab)).copied().collect();
            state.ui.plates_hidden = plates_hidden;
            for (tab, hidden) in newly.into_iter().map(|tab| (tab, true)).chain(again.into_iter().map(|tab| (tab, false))) {
                let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&tab).map(|(_, body)| body.clone()));
                if let Some(body) = body {
                    if let Some(mut stage) = body.borrow_mut::<crate::ui::stage::FabStage>() {
                        if hidden { stage.hidden(state) } else { stage.shown_again(cx) }
                    }
                }
            }
        }
        if screen != state.ui.screen {
            // A Product view the dock stops showing (its tab behind another) parks, as one a
            // layout leaves off screen does: an unparked one would keep the shared layers (the
            // traced field parts) on the device's poses, so a part dragged on the plate would show
            // where it was until the drop.
            let device = 1u64 << Editor::Device as u64;
            if self.collapse_anim.is_none() && state.ui.screen & device != 0 && screen & device == 0 {
                for &(panel, park) in ELECTRONICS_PARK {
                    let body = dock.borrow_mut().and_then(|mut dock| dock.items().get(&panel.tab()).map(|(_, body)| body.clone()));
                    if let Some(body) = body { park(&body, cx); }
                }
            }
            state.ui.screen = screen;
            dock.redraw(cx);
        }
    }

    /// Files from outside over the window, wherever it is (the dock and the header both take
    /// their drop): the app hears of each new set and of the end, the chip follows the pointer.
    fn follow_file_drag(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::Drag(drag) => {
                let paths = outside_files(&drag.items);
                if paths.is_empty() {
                    return;
                }
                if self.file_drag.as_ref().is_none_or(|(shown, _)| *shown != paths) {
                    cx.action(ShellAction::DragFiles(paths.clone()));
                }
                self.file_drag = Some((paths, drag.abs));
                self.redraw_chip(cx);
            }
            Event::DragEnd if self.file_drag.take().is_some() => {
                cx.action(ShellAction::DragFilesEnd);
                self.redraw_chip(cx);
            }
            _ => {}
        }
    }

    /// The chip's overlay draws again (also once the drag ends, to erase it).
    fn redraw_chip(&mut self, cx: &mut Cx) {
        self.view.redraw(cx);
        if let Some(list) = &self.chip_list {
            list.redraw(cx);
        }
    }

    /// The chip at the pointer of a file drag: what the drop does, above everything.
    fn draw_drop_chip(&mut self, cx: &mut Cx2d, chip: Option<&DropChip>) {
        // a file's drop, else a tab's or an area's drag: what it carries
        let area_chip = self.drag.as_ref().and_then(|drag| Some((drag.at?, drag.chip())));
        let shown = self.file_drag.as_ref().map(|(_, at)| *at).zip(chip.cloned()).or(area_chip);
        if shown.is_none() && self.chip_list.is_none() {
            return;
        }
        let list = self.chip_list.get_or_insert_with(|| DrawList2d::new(cx));
        list.begin_overlay_last(cx);
        let pass = cx.current_pass_size();
        cx.begin_root_turtle(pass, Default::default());
        if let Some((at, chip)) = &shown {
            let at = *at;
            self.draw_chip_text.color = if chip.warn { self.color_chip_warn } else { self.color_chip_text };
            let tw = self.draw_chip_text.prepare_single_line_run(cx, &chip.text).map_or(120.0, |r| r.width_in_lpxs as f64);
            let size = dvec2(tw + 16.0, 24.0);
            // beside the pointer, below and right of it, kept inside the window
            let pos = dvec2((at.x + 16.0).min(pass.x - size.x - 4.0).max(4.0), (at.y + 18.0).min(pass.y - size.y - 4.0).max(4.0));
            self.draw_chip.draw_abs(cx, Rect { pos, size });
            self.draw_chip_text.draw_abs(cx, pos + dvec2(8.0, 6.0), &chip.text);
        }
        cx.end_pass_sized_turtle();
        list.end(cx);
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
pub(crate) mod tests;
