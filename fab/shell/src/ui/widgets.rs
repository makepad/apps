//! The Fab control kit: every reusable styled widget the panels
//! compose. Fab density (20 px rows, 4–6 px paddings, 1 px borders,
//! 4 px corners), every control with hover / press / focus / disabled states
//! and a tooltip that carries its shortcut.
//!
//! The rule here is *restyle, never re-implement*: momentary buttons are
//! `Button`, toggles and segmented controls are `RadioButton` (it already
//! owns the `active` animator state), checkboxes are `CheckBox`, tooltips are
//! `Tip` over the shell's single `TipLayer`. The controls that add shell-level
//! behaviour are the overlay menus (`popover.rs`, `menu.rs`).

use makepad_widgets_core::*;
use makepad_widgets_core::widget_tree::CxWidgetExt;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // =====================================================================
    // Type
    // =====================================================================

    // The stock `Label` carries `padding: theme.mspace_1` (3 px all round),
    // which makes its box ~25 px tall at our 8.5 pt type. In a 20 px Fab
    // row that overflows, `align.y` clamps to 0, and every label lands ~2.5 px
    // below the row's centreline while the buttons beside it (whose own text is
    // `ink_centered`) sit on it. Zero padding, and the ink centres.
    mod.widgets.FabLabel = Label{
        width: Fit
        height: Fit
        padding: Inset{left: 0 right: 0 top: 0 bottom: 0}
        draw_text +: {
            ink_centered: true
            color: fab.color_text
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
    }

    mod.widgets.FabLabelDim = mod.widgets.FabLabel{
        draw_text +: {
            color: fab.color_text_dim
        }
    }

    // A property row's read-only value: in the row label's size and line, so the two share a
    // baseline (a smaller face centred beside it sits off the label's), in the second voice.
    mod.widgets.FabPropValue = mod.widgets.FabLabel{
        draw_text +: {
            color: fab.color_text_dim
            text_style: theme.font_regular{font_size: theme.prop_font_size line_spacing: 1.0}
        }
    }

    mod.widgets.FabLabelMuted = mod.widgets.FabLabel{
        draw_text +: {
            color: fab.color_text_dim
        }
    }

    mod.widgets.FabLabelSmall = mod.widgets.FabLabel{
        draw_text +: {
            color: fab.color_text_dim
            text_style: theme.font_regular{
                font_size: fab.font_size_small
            }
        }
    }

    mod.widgets.FabHeaderLabel = Label{
        width: Fit
        height: Fit
        padding: Inset{left: 0 right: 0 top: 0 bottom: 0}
        draw_text +: {
            ink_centered: true
            color: fab.color_text_header
            text_style: theme.font_bold{
                font_size: fab.font_size_header
            }
        }
    }

    mod.widgets.FabTitleLabel = Label{
        width: Fit
        height: Fit
        padding: Inset{left: 0 right: 0 top: 0 bottom: 0}
        draw_text +: {
            ink_centered: true
            color: fab.color_text_active
            text_style: theme.font_bold{
                font_size: fab.font_size_title
            }
        }
    }

    // =====================================================================
    // Tooltip wrapper — one `TipLayer{}` lives in the shell overlay.
    // =====================================================================

    mod.widgets.FabTip = Tip{
        width: Fit
        height: Fit
    }

    // =====================================================================
    // Buttons (momentary) — `Button` owns hover / down / focus / disabled.
    // =====================================================================

    mod.widgets.FabButton = ButtonFlatter{
        height: theme.prop_row_height
        width: Fit
        // Text-only: y-align is safe. DrawVector icons must not sit here.
        align: Align{x: 0.5 y: 0.5}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 9 right: 9 top: 0 bottom: 0}
        label_walk: Walk{ width: Fit height: Fit }
        // No fill and no outline at rest (solid dark fills visually encode inputs);
        // subtle hover/press feedback only.
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 0.0
            border_color: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_hover: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_down: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
        }
        draw_text +: {
            ink_centered: true
            color: fab.color_flat_ink
            color_hover: fab.color_flat_ink_hover
            color_down: fab.color_flat_ink_down
            color_focus: fab.color_flat_ink_focus
            color_disabled: fab.color_disabled_ink
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                    }
                }
            }
        }
    }

    mod.widgets.FabButtonAccent = ButtonFlat{
        height: theme.prop_row_height
        width: Fit
        // Text-only: y-align is safe. DrawVector icons must not sit here.
        align: Align{x: 0.5 y: 0.5}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 9 right: 9 top: 0 bottom: 0}
        label_walk: Walk{ width: Fit height: Fit }
        draw_bg +: {
            color: fab.color_accent
            color_hover: fab.color_accent_hover
            color_down: fab.color_accent_down
            color_focus: fab.color_accent
            color_disabled: fab.color_editor_alt
            border_radius: fab.radius
            border_size: 1.0
            border_color: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_hover: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_down: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_focus: fab.color_focus_ring
            border_color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
        }
        // its words on the accent's bright face: black, under the pointer and pressed too
        draw_text +: {
            ink_centered: true
            color: fab.color_text_on_accent
            color_hover: fab.color_text_on_accent
            color_down: fab.color_text_on_accent
            color_focus: fab.color_text_on_accent
            color_disabled: fab.color_disabled_ink
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                    }
                }
            }
        }
    }

    // Flat momentary text button: no chrome until hovered. Text-only:
    // y-align is safe. (Popup-opening header entries are `FabMenuButton` in
    // `dropdown.rs` — they carry the shared open-state machine.)
    mod.widgets.FabFlatButton = ButtonFlatter{
        height: theme.prop_row_height
        width: Fit
        align: Align{x: 0.5 y: 0.5}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 7 right: 7 top: 0 bottom: 0}
        label_walk: Walk{ width: Fit height: Fit }
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 0.0
        }
        draw_text +: {
            ink_centered: true
            color: fab.color_flat_ink
            color_hover: fab.color_flat_ink_hover
            color_down: fab.color_flat_ink_down
            color_focus: fab.color_flat_ink_focus
            color_disabled: fab.color_disabled_ink
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                    }
                }
            }
        }
    }

    // Icon-only momentary button (16 px glyph in a 22 px well).
    // The glyph is centred by align at any button size.
    mod.widgets.FabIconButton = ButtonFlatterIcon{
        width: 22
        height: 22
        align: Align{x: 0.5 y: 0.5}
        spacing: 0.0
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 0 right: 0 top: 0 bottom: 0}
        text: ""
        label_walk: Walk{ width: 0 height: 0 }
        icon_walk: Walk{ width: fab.icon_size height: fab.icon_size }
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            // off: no face of its own, its icon dimmed (`draw_icon`'s color_disabled)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 0.0
        }
        draw_icon +: {
            focus: instance(0.0)
            focus_tint: uniform(fab.flat_focus_tint)
            hover: instance(0.0)
            down: instance(0.0)
            disabled: instance(0.0)
            color: fab.color_flat_ink
            color_focus: fab.color_flat_ink_focus
            color_hover: fab.color_flat_ink_hover
            color_down: fab.color_flat_ink_down
            color_disabled: fab.color_disabled_ink
            get_color: fn() {
                return self.color
                    .mix(self.color_focus, self.focus * self.focus_tint)
                    .mix(self.color_hover, self.hover)
                    .mix(self.color_down, self.down)
                    .mix(self.color_disabled, self.disabled)
            }
        }
        // The stock Button animator only drives draw_bg/draw_text; the icon
        // needs the same states or it would sit at one flat tint.
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                        draw_icon: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                        draw_icon: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                        draw_icon: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                        draw_icon: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                        draw_icon: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                        draw_icon: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                        draw_icon: {focus: 1.0}
                    }
                }
            }
        }
    }


    // A light icon button for a panel's action strip: no frame, the glyph at the icon size
    // on its own grid in the quiet ink, a field-coloured face only under the pointer.
    mod.widgets.FabActionButton = mod.widgets.FabIconButton{
        width: 26
        height: 22
        icon_walk: Walk{ width: fab.icon_size height: fab.icon_size }
        draw_bg +: {
            color_hover: fab.color_field_hover
            color_down: fab.color_action_down
            border_radius: fab.radius
        }
        draw_icon +: {
            color: fab.color_action_ink
            color_hover: fab.color_flat_ink_hover
            color_down: fab.color_flat_ink_down
        }
    }

    // =====================================================================
    // Toggles / segmented — `RadioButton` owns the `active` state.
    // =====================================================================

    // Container for a horizontal group of mutually exclusive segment buttons: no dark input fill,
    // just a subtle rounded outline framing the group while the active segment wears its highlight
    // fill (`fab.color_choice_on`). Can contain plain segments (`FabSegmentTab`) as well as
    // expandable branches (`FabButtonGroupBranch`) that host a nested `FabSubButtonGroup`.
    mod.widgets.FabButtonGroup = View{
        width: Fit
        height: Fit
        flow: Right
        align: Align{y: 0.5}
        spacing: 1
        padding: Inset{left: 2 right: 2 top: 2 bottom: 2}
        show_bg: true
        draw_bg +: {
            outline_color: uniform(fab.color_group_border)
            radius: uniform(fab.radius_lg)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos + vec2(0.5)
                let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos - vec2(0.5)
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                sdf.stroke(self.outline_color, 0.5)
                return sdf.result
            }
        }
    }

    // A choice inside a `FabButtonGroup` that owns a collapsible `sub := FabSubButtonGroup`.
    // Collapsed, `sub` is hidden so its trigger button matches sibling segments; expanded, the
    // parent trigger carries the active blue pill while `sub` sits beside it.
    mod.widgets.FabButtonGroupBranchBase = #(FabButtonGroupBranch::register_widget(vm))
    mod.widgets.FabButtonGroupBranch = set_type_default() do mod.widgets.FabButtonGroupBranchBase{
        width: Fit
        height: Fit
        flow: Right
        align: Align{y: 0.5}
        spacing: 0
        padding: Inset{}
        show_bg: true
        draw_bg +: {
            expanded: instance(0.0)
            pixel: fn() {
                return vec4(0.0, 0.0, 0.0, 0.0)
            }
        }
    }

    // Nested sub-button-group inside an active `FabButtonGroupBranch`: sits flush at the outer
    // group's 20pt inner height with a recessed ground and hairline border so parent and child
    // levels read clearly without increasing toolbar height.
    mod.widgets.FabSubButtonGroup = View{
        visible: false
        width: Fit
        height: Fit
        flow: Right
        align: Align{y: 0.5}
        spacing: 1
        margin: Inset{left: 2 right: 1 top: 0 bottom: 0}
        padding: Inset{left: 2 right: 2 top: 1 bottom: 1}
        show_bg: true
        draw_bg +: {
            bg_color: uniform(fab.color_toolbar)
            outline_color: uniform(fab.color_group_border)
            radius: uniform(fab.radius)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos + vec2(0.5)
                let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos - vec2(0.5)
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                sdf.fill_keep(self.bg_color)
                sdf.stroke(self.outline_color, 0.5)
                return sdf.result
            }
        }
    }

    // Text pill (workspaces, N-panel tabs). Text-only: y-align is safe.
    mod.widgets.FabSegmentTab = RadioButtonTab{
        height: theme.prop_row_height
        width: Fit
        align: Align{x: 0.5 y: 0.5}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 9 right: 9 top: 0 bottom: 0}
        // RadioButtonTabFlat indents the label 12 px for its (absent) check
        // mark — that is what pushed every pill's ink off-centre.
        label_walk: Walk{ width: Fit height: Fit margin: Inset{left: 0 right: 0 top: 0 bottom: 0} }
        label_align: Align{x: 0.5 y: 0.5}
        icon_walk: Walk{ width: 0 height: 0 }
        // No fill and no outline at rest (solid dark fills encode inputs); the active choice gets
        // the highlight pill in the full ink, the others sit cleanly in the quiet ink.
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_active: fab.color_choice_on
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 0.0
            border_color: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_hover: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_down: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_active: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
        }
        draw_text +: {
            ink_centered: true
            color: fab.color_segment_ink
            color_hover: fab.color_segment_ink_hover
            color_down: fab.color_segment_ink_down
            color_active: fab.color_segment_ink_active
            color_focus: fab.color_segment_ink_active
            color_disabled: fab.color_disabled_ink
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
        // a pill that shows an icon (a row too narrow for its words): the icon in the text's inks
        draw_icon +: {
            hover: instance(0.0)
            down: instance(0.0)
            active: instance(0.0)
            disabled: instance(0.0)
            color: fab.color_segment_ink
            color_hover: fab.color_segment_ink_hover
            color_down: fab.color_segment_ink_down
            color_active: fab.color_segment_ink_active
            color_disabled: fab.color_disabled_ink
            // premultiplied with the glyph's coverage, as DrawSvg's own colour is (the inks carry
            // alpha)
            get_color: fn() {
                let base = self.eval_gradient()
                let ink = self.color
                    .mix(self.color_hover, self.hover * (1.0 - self.active))
                    .mix(self.color_down, self.down * (1.0 - self.active))
                    .mix(self.color_active, self.active)
                    .mix(self.color_disabled, self.disabled)
                return vec4(ink.rgb * ink.a * base.a, ink.a * base.a) * self.opacity
            }
        }
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                        draw_icon: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                        draw_icon: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                        draw_icon: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                        draw_icon: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                        draw_icon: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            active: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {active: 0.0}
                        draw_text: {active: 0.0}
                        draw_icon: {active: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {active: 1.0}
                        draw_text: {active: 1.0}
                        draw_icon: {active: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                    }
                }
            }
        }
    }

    // Icon toggle (shading modes, x-ray, overlays, lock, tools).
    // 16 px glyph in a 24×20 well: centre with padding, never turtle-align
    // (DrawSvg is DrawVector).
    // A toolbar's tab (the Printers editor's Printers / Jobs): no face, its name half-lit at rest and lit under the pointer, the chosen
    // one in the full ink over an accent underline.
    mod.widgets.FabUnderlineTab = mod.widgets.FabSegmentTab{
        height: 24
        padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
        draw_bg +: {
            vertex: fn() { self.vertex_pos = self.clip_and_transform_vertex(self.rect_pos, self.rect_size) }
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(6.0, self.rect_size.y - 2.0, self.rect_size.x - 12.0, 2.0, 0.5)
                sdf.fill(vec4(fab.color_accent.xyz, fab.color_accent.w * self.active))
                return sdf.result
            }
        }
        draw_text +: {
            pixel: fn() { return self.sample_text_pixel() }
            color: mix(fab.color_text_dim, fab.color_text, 0.5)
            color_hover: fab.color_text_hover
            color_down: fab.color_text_hover
            color_active: fab.color_text_active
            // (the one just clicked keeps the keyboard: it reads as chosen, not as rest)
            color_focus: fab.color_text_active
        }
    }
    mod.widgets.FabIconToggle = RadioButtonTab{
        width: 24
        height: theme.prop_row_height
        align: Align{x: 0.0 y: 0.0}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        padding: Inset{left: 4 right: 4 top: 2 bottom: 2}
        text: ""
        label_walk: Walk{ width: 0 height: 0 margin: Inset{left: 0 right: 0 top: 0 bottom: 0} }
        icon_walk: Walk{ width: fab.icon_size height: fab.icon_size }
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_active: fab.color_button_active
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 0.0
            border_color: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_hover: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_down: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_active: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
        }
        draw_icon +: {
            hover: instance(0.0)
            down: instance(0.0)
            active: instance(0.0)
            disabled: instance(0.0)
            color: fab.color_toggle_ink
            color_hover: fab.color_toggle_ink_hover
            color_down: fab.color_toggle_ink_down
            // on the accent's bright face, while on: black (the sheet's ink on the accent)
            color_active: fab.color_toggle_ink_active
            color_disabled: fab.color_disabled_ink
            get_color: fn() {
                return self.color
                    .mix(self.color_hover, self.hover * (1.0 - self.active))
                    .mix(self.color_down, self.down * (1.0 - self.active))
                    .mix(self.color_active, self.active)
                    .mix(self.color_disabled, self.disabled)
            }
        }
        animator: Animator{
            disabled: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {disabled: 0.0}
                        draw_text: {disabled: 0.0}
                        draw_icon: {disabled: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {disabled: 1.0}
                        draw_text: {disabled: 1.0}
                        draw_icon: {disabled: 1.0}
                    }
                }
            }
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 0.0}
                        draw_text: {down: snap(0.0), hover: 0.0}
                        draw_icon: {down: snap(0.0), hover: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(0.0), hover: 1.0}
                        draw_text: {down: snap(0.0), hover: 1.0}
                        draw_icon: {down: snap(0.0), hover: 1.0}
                    }
                }
                down: AnimatorState{
                    from: {all: Snap}
                    apply: {
                        draw_bg: {down: snap(1.0), hover: 1.0}
                        draw_text: {down: snap(1.0), hover: 1.0}
                        draw_icon: {down: snap(1.0), hover: 1.0}
                    }
                }
            }
            active: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {active: 0.0}
                        draw_text: {active: 0.0}
                        draw_icon: {active: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {active: 1.0}
                        draw_text: {active: 1.0}
                        draw_icon: {active: 1.0}
                    }
                }
            }
            focus: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: {
                        draw_bg: {focus: 0.0}
                        draw_text: {focus: 0.0}
                    }
                }
                on: AnimatorState{
                    from: {all: Forward {duration: 0.0}}
                    apply: {
                        draw_bg: {focus: 1.0}
                        draw_text: {focus: 1.0}
                    }
                }
            }
        }
    }

    // The Electronics recorder's two icon controls in its 22 px row, the glyph centred by padding:
    // auto re-record (an edit renders the take again from where it is heard) and the power cycle
    // (⏻: the board restarted from power-on; a momentary button).
    mod.widgets.FabRerecordToggle = mod.widgets.FabIconToggle{
        independent: true width: 22 height: 22 padding: 3
        draw_icon +: { svg: crate_resource("self://resources/icons/refresh.svg") }
    }
    mod.widgets.FabPowerCycleButton = mod.widgets.FabIconButton{
        draw_icon +: { svg: crate_resource("self://resources/icons/power_cycle.svg") }
    }

    // An icon that stands for a boolean of its own (a chip over the view)
    // rather than one choice among several: it must switch OFF on a second
    // click, which a radio in a group deliberately does not do.
    mod.widgets.FabIconCheck = mod.widgets.FabIconToggle{
        independent: true
    }

    // Accent-highlighted main segment inside a toolbar mode `FabButtonGroup` (20pt tall inside
    // the 24pt group): wears the blue active pill.
    mod.widgets.FabModeTab = mod.widgets.FabSegmentTab{
        height: 20
        padding: Inset{left: 9 right: 9 top: 0 bottom: 0}
        draw_bg +: {
            color_active: fab.color_button_active
        }
        draw_text +: {
            color_active: fab.color_text_on_accent
            get_color: fn() {
                return self.color
                    .mix(self.color_hover, self.hover * (1.0 - self.active))
                    .mix(self.color_down, self.down * (1.0 - self.active))
                    .mix(self.color_active, self.active)
                    .mix(self.color_disabled, self.disabled)
            }
        }
    }

    // Parent trigger segment inside a `FabButtonGroupBranch` (Print, Product): wears the same
    // blue active pill as sibling main options like Design.
    mod.widgets.FabBranchTab = mod.widgets.FabModeTab{}

    // Text segment inside a sub-mode `FabButtonGroup` (20pt tall inside the 24pt group):
    // no active pill fill — the selected sub-option is marked solely by its blue label.
    mod.widgets.FabSubSegmentTab = mod.widgets.FabSegmentTab{
        height: 20
        padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
        draw_bg +: {
            color_active: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: 2.0
        }
        draw_text +: {
            color_active: fab.color_button_active
            get_color: fn() {
                return self.color
                    .mix(self.color_hover, self.hover * (1.0 - self.active))
                    .mix(self.color_down, self.down * (1.0 - self.active))
                    .mix(self.color_active, self.active)
                    .mix(self.color_disabled, self.disabled)
            }
        }
    }

    // Icon + text segment inside a sub-mode `FabButtonGroup` (20pt tall inside the 24pt group):
    // shares `FabSubSegmentTab`'s pill-less active look with blue label + icon when active.
    mod.widgets.FabSubIconTab = mod.widgets.FabSubSegmentTab{
        padding: Inset{left: 6 right: 8 top: 0 bottom: 0}
        icon_walk: Walk{width: 13 height: 13}
        label_walk: Walk{width: Fit height: Fit margin: Inset{left: 4}}
        label_align: Align{x: 0.0 y: 0.5}
        draw_icon +: {
            color_active: fab.color_button_active
        }
    }

    // The 3D view's Print mode: the button that starts printing the plate. It opens the Printers
    // editor's confirm card, whose Start print is the one press that sends anything.
    mod.widgets.FabPreparePrint = mod.widgets.FabButton{
        text: "Prepare print"
        height: 24
        padding: Inset{left: 12 right: 12}
        a11y: {label: "Prepare print"}
        draw_bg +: {
            color: vec4(0.0, 0.0, 0.0, 0.0)
            color_hover: fab.color_button_hover
            color_down: fab.color_button_down
            color_focus: vec4(0.0, 0.0, 0.0, 0.0)
            color_disabled: vec4(0.0, 0.0, 0.0, 0.0)
            border_radius: fab.radius
            border_size: 1.0
            border_color: fab.color_accent
            border_color_hover: fab.color_accent_hover
            border_color_down: fab.color_accent_hover
            border_color_focus: fab.color_focus_ring
            border_color_disabled: fab.color_group_border
        }
        draw_text +: {
            color: fab.color_accent
            color_hover: fab.color_accent_hover
            color_down: fab.color_accent_hover
            color_focus: fab.color_accent
            color_disabled: fab.color_disabled_ink
        }
    }

    // The 3D editor's mode button groups: main modes (Design, Analysis, Print, Monitor, Product) stay
    // fixed in the leftmost `FabButtonGroup`, while the active mode's sub-modes sit in a
    // separate sibling `FabButtonGroup` immediately to its right. Shared between the stage
    // toolbar and Mechanics' header strip so the leftmost mode switch never jumps across modes.
    mod.widgets.FabViewportModeGroup = View{
        width: Fit
        height: Fit
        flow: Right
        align: Align{y: 0.5}
        spacing: 6
        main := mod.widgets.FabButtonGroup{
            a11y: {role: "radio_group" label: "3D mode"}
            FabTip{ text: "Design: model parts and sketches free of the printer plate"
                m_design := mod.widgets.FabModeTab{ text: "Design" a11y: {label: "Design"} }
            }
            FabTip{ text: "Analysis: inspect printability — overhangs, thin walls, flimsy details, bed stability, narrow gaps and mesh health"
                m_analysis := mod.widgets.FabModeTab{ text: "Analysis" a11y: {label: "Analysis"} }
            }
            FabTip{ text: "Print: arrange on the plate, slice, test prints and mechanics"
                m_print := mod.widgets.FabModeTab{ text: "Print" a11y: {label: "Print"} }
            }
            FabTip{ text: "Monitor: the printer's own camera and job"
                m_monitor := mod.widgets.FabModeTab{ text: "Monitor" a11y: {label: "Monitor"} }
            }
            FabTip{ text: "Product: assembled device, kit layout, build steps and product shot"
                m_product := mod.widgets.FabModeTab{ text: "Product" a11y: {label: "Product"} }
            }
        }
        sub_print := mod.widgets.FabButtonGroup{
            visible: false
            a11y: {role: "radio_group" label: "Print mode"}
            FabTip{ text: "Plate: arrange the parts on the plate and slice them"
                pm_plate := mod.widgets.FabSubSegmentTab{ text: "Plate" a11y: {label: "Plate"} }
            }
            FabTip{ text: "Test prints: small prints that try a setting before the whole plate"
                pm_tests := mod.widgets.FabSubSegmentTab{ text: "Test prints" a11y: {label: "Test prints"} }
            }
            FabTip{ text: "Mechanics: the plate in a physics sim, to put parts on it the way they stand"
                pm_mechanics := mod.widgets.FabSubIconTab{
                    text: "Mechanics"
                    a11y: {label: "Mechanics"}
                    draw_icon +: { svg: crate_resource("self://resources/icons/shake.svg") }
                }
            }
        }
        sub_product := mod.widgets.FabButtonGroup{
            visible: false
            a11y: {role: "radio_group" label: "Product view"}
            FabTip{ text: "Assembled: the finished product with its boards and case together"
                pr_assembled := mod.widgets.FabSubSegmentTab{ text: "Assembled" a11y: {label: "Assembled"} }
            }
            FabTip{ text: "Kit: the parts and bought boards laid out before assembly"
                pr_kit := mod.widgets.FabSubSegmentTab{ text: "Kit" a11y: {label: "Kit"} }
            }
        }
    }

    // =====================================================================
    // Tool strips — the card that floats over a view, its tool buttons and
    // its divider. The Design plate's strip and the electronics canvases'
    // strips are one widget, each with its own tool list.
    // =====================================================================

    // A floating card's ground (the tool strips, the plate view's tool rows, menus and
    // popovers): its fill and outline, and a soft drop shadow round it. The quad grows past the
    // card by the shadow's reach, so the shadow falls outside its rect; presses still take the
    // card's rect alone. `fade` dims all of it (a closing menu).
    mod.draw.FabFloatBg = mod.draw.DrawQuad{
        color: uniform(fab.color_float)
        border_color: uniform(fab.color_float_border)
        radius: uniform(fab.radius_lg)
        shadow_color: uniform(fab.color_float_shadow)
        shadow_radius: uniform(10.0)
        shadow_offset: uniform(vec2(0.0, 3.0))
        fade: instance(1.0)
        vertex: fn() {
            let lo = min(self.shadow_offset, vec2(0.0, 0.0)) - vec2(self.shadow_radius, self.shadow_radius)
            let hi = max(self.shadow_offset, vec2(0.0, 0.0)) + vec2(self.shadow_radius, self.shadow_radius)
            let pos = self.rect_pos + lo
            let size = self.rect_size + hi - lo
            // the card's own clip (its rect, when it clips its content) grown by the shadow's
            // reach, so the shadow shows round it; the view's clip still holds
            let clipped = clamp(
                clamp(self.geom.pos * size + pos, self.draw_clip.xy + lo, self.draw_clip.zw + hi)
                + self.draw_list.view_shift,
                self.draw_list.view_clip.xy,
                self.draw_list.view_clip.zw
            )
            self.pos = (clipped - pos) / size
            self.world = self.draw_list.view_transform * vec4(clipped.x, clipped.y, self.draw_depth + self.draw_call.zbias, 1.0)
            return self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
        }
        pixel: fn() {
            let dpi = max(self.draw_pass.dpi_factor, 1.0)
            let lo = min(self.shadow_offset, vec2(0.0, 0.0)) - vec2(self.shadow_radius, self.shadow_radius)
            let hi = max(self.shadow_offset, vec2(0.0, 0.0)) + vec2(self.shadow_radius, self.shadow_radius)
            // this pixel in the card's own points (0,0 its top left)
            let p = self.pos * (self.rect_size + hi - lo) + lo
            let shade = GaussShadow.rounded_box_shadow(self.shadow_offset, self.rect_size + self.shadow_offset, p, self.shadow_radius * 0.5, self.radius)
            let sdf = Sdf2d.viewport_px(p, dpi)
            sdf.clear(self.shadow_color * shade)
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.radius)
            sdf.fill_keep(self.color)
            sdf.stroke(self.border_color, 0.5)
            return sdf.result * self.fade
        }
    }

    mod.widgets.FabFloat = View{
        width: Fit
        height: Fit
        cursor: MouseCursor.Default
        show_bg: true
        draw_bg: mod.draw.FabFloatBg{}
    }
    mod.widgets.FabTool = mod.widgets.FabIconToggle{
        width: 32
        height: 32
        padding: Inset{left: 8 right: 8 top: 8 bottom: 8}
    }
    mod.widgets.FabToolSep = View{ width: 20 height: 1 margin: Inset{left: 6 top: 4 bottom: 4} show_bg: true draw_bg +: { color: fab.color_border_light } }

    // =====================================================================
    // Checkbox — a text field's well: a #00000020 fill, its outline #00000040 at rest, #ffffff20
    // under the pointer and with focus; the tick in the text's ink, lit under the pointer.
    // The property kit's PropCheckBox (the slicer's rows, Global, Advanced) draws the same.
    // =====================================================================

    mod.widgets.FabCheckBox = CheckBox{
        // As wide as its label, up to the room left on its line; a longer label wraps there
        // and the box grows a row, so a narrow panel never clips it.
        height: Fit{min: theme.prop_row_height}
        width: Fit{max: FitBound.Rel{base: Base.Line factor: 1.0}}
        flow: Right{wrap: true}
        align: Align{x: 0.0 y: 0.5}
        padding: Inset{left: 0 right: 0 top: 0 bottom: 0}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        label_walk: Walk{ width: Fit height: Fit margin: Inset{left: 19 right: 0 top: 0 bottom: 0} }
        draw_bg +: {
            size: uniform(13.0)
            border_radius: uniform(fab.radius)
            mark_at_end: uniform(0.0)
            color: uniform(fab.color_field)
            border_color: uniform(#x00000000)
            border_color_hover: uniform(#xffffff20)
            border_color_focus: uniform(#xffffff20)
            mark_color_active: uniform(fab.color_text)
            mark_color_hover: uniform(fab.color_text_hover)
            mark_color_disabled: uniform(fab.color_text_dim)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let px = 1.0 / dpi
                let origin = self.rect_pos + vec2((self.rect_size.x - self.size) * self.mark_at_end, (self.rect_size.y - self.size) * 0.5 + self.mark_box_offset_y)
                let lo = floor(origin * dpi + 0.5) / dpi - self.rect_pos
                let hi = floor((origin + vec2(self.size)) * dpi + 0.5) / dpi - self.rect_pos
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                // The well and its 1 pt outline, as a text field's, covered per device pixel: the
                // SDF's own soft edge would leave a 1 pt line at half strength.
                let q = self.pos * self.rect_size
                let r = self.border_radius
                let e = max(lo - q, q - hi) + vec2(r, r)
                let d = length(max(e, vec2(0.0, 0.0))) + min(max(e.x, e.y), 0.0) - r
                let outer = clamp(0.5 - d * dpi, 0.0, 1.0)
                let ring = outer - clamp(0.5 - (d + 1.0) * dpi, 0.0, 1.0)
                let f = self.color * (1.0 - self.disabled * 0.5)
                let line = self.border_color.mix(self.border_color_hover, self.hover).mix(self.border_color_focus, max(self.focus, self.down)).mix(self.border_color, self.disabled)
                let well = vec4(f.rgb * f.a, f.a) * outer
                sdf.result = vec4(line.rgb * line.a, line.a) * ring + well * (1.0 - line.a * ring)
                let c = (lo + hi) * 0.5
                let ink = self.mark_color_active.mix(self.mark_color_hover, self.hover).mix(self.mark_color_disabled, self.disabled)
                // The tick (or a mixed dash) is 1.5 pt wide, in the text's ink.
                if self.mixed > 0.5 {
                    sdf.move_to(lo.x + 3.0, c.y)
                    sdf.line_to(hi.x - 3.0, c.y)
                    sdf.stroke(ink, 0.75)
                } else if self.active > 0.5 {
                    sdf.move_to(c.x - 3.0, c.y)
                    sdf.line_to(c.x - 1.0, c.y + 2.0)
                    sdf.line_to(c.x + 3.0, c.y - 2.0)
                    sdf.stroke(ink, 0.75)
                }
                return sdf.result
            }
        }
        draw_text +: {
            ink_centered: true
            color: fab.color_text
            color_hover: fab.color_text_hover
            color_down: fab.color_text_hover
            color_focus: fab.color_text_hover
            color_active: fab.color_text
            color_disabled: fab.color_text_dim
            get_color: fn() {
                return self.color
                    .mix(self.color_active, self.active)
                    .mix(self.color_focus, self.focus)
                    .mix(self.color_hover, self.hover)
                    .mix(self.color_down, self.down)
                    .mix(self.color_error, self.error)
                    .mix(self.color_disabled, self.disabled)
            }
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
    }

    mod.widgets.PropCheckBox = mod.widgets.PropCheckBox{
        label_walk: Walk{width: Fill height: Fit margin: Inset{left: 19}}
        draw_text +: {
            color: fab.color_text
            color_hover: fab.color_text_hover
            color_down: fab.color_text_hover
            color_focus: fab.color_text_hover
            color_active: fab.color_text
            color_disabled: fab.color_text_dim
            get_color: fn() {
                return self.color
                    .mix(self.color_active, self.active)
                    .mix(self.color_focus, self.focus)
                    .mix(self.color_hover, self.hover)
                    .mix(self.color_down, self.down)
                    .mix(self.color_error, self.error)
                    .mix(self.color_disabled, self.disabled)
            }
        }
        draw_bg +: {
            size: uniform(13.0)
            border_radius: uniform(fab.radius)
            mark_at_end: uniform(0.0)
            color: uniform(fab.color_field)
            border_color: uniform(#x00000000)
            border_color_hover: uniform(#xffffff20)
            border_color_focus: uniform(#xffffff20)
            mark_color_active: uniform(fab.color_text)
            mark_color_hover: uniform(fab.color_text_hover)
            mark_color_disabled: uniform(fab.color_text_dim)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let px = 1.0 / dpi
                let origin = self.rect_pos + vec2((self.rect_size.x - self.size) * self.mark_at_end, (self.rect_size.y - self.size) * 0.5 + self.mark_box_offset_y)
                let lo = floor(origin * dpi + 0.5) / dpi - self.rect_pos
                let hi = floor((origin + vec2(self.size)) * dpi + 0.5) / dpi - self.rect_pos
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                // The well and its 1 pt outline, as a text field's, covered per device pixel: the
                // SDF's own soft edge would leave a 1 pt line at half strength.
                let q = self.pos * self.rect_size
                let r = self.border_radius
                let e = max(lo - q, q - hi) + vec2(r, r)
                let d = length(max(e, vec2(0.0, 0.0))) + min(max(e.x, e.y), 0.0) - r
                let outer = clamp(0.5 - d * dpi, 0.0, 1.0)
                let ring = outer - clamp(0.5 - (d + 1.0) * dpi, 0.0, 1.0)
                let f = self.color * (1.0 - self.disabled * 0.5)
                let line = self.border_color.mix(self.border_color_hover, self.hover).mix(self.border_color_focus, max(self.focus, self.down)).mix(self.border_color, self.disabled)
                let well = vec4(f.rgb * f.a, f.a) * outer
                sdf.result = vec4(line.rgb * line.a, line.a) * ring + well * (1.0 - line.a * ring)
                let c = (lo + hi) * 0.5
                let ink = self.mark_color_active.mix(self.mark_color_hover, self.hover).mix(self.mark_color_disabled, self.disabled)
                // The tick (or a mixed dash) is 1.5 pt wide, in the text's ink.
                if self.mixed > 0.5 {
                    sdf.move_to(lo.x + 3.0, c.y)
                    sdf.line_to(hi.x - 3.0, c.y)
                    sdf.stroke(ink, 0.75)
                } else if self.active > 0.5 {
                    sdf.move_to(c.x - 3.0, c.y)
                    sdf.line_to(c.x - 1.0, c.y + 2.0)
                    sdf.line_to(c.x + 3.0, c.y - 2.0)
                    sdf.stroke(ink, 0.75)
                }
                return sdf.result
            }
        }
    }

    // =====================================================================
    // Text fields
    // =====================================================================

    // The row sets the height, as for the property kit's fields: a desktop sheet gives a
    // TextInput a field's height of its own, which stood the field taller than its row (a button
    // beside it, a tree row it renames in) and put the text below the row's middle.
    // Flat input well matching `ValueInput` / `PropDropDown`: no bevel, no outline at rest,
    // subtle `#ffffff20` hairline outline under the pointer and while focused.
    mod.widgets.FabInput = TextInputFlat{
        height: theme.prop_row_height
        min_height: 0
        width: Fill
        padding: Inset{left: 6 right: 6 top: 0 bottom: 0}
        margin: Inset{top: 0 bottom: 0 left: 0 right: 0}
        empty_text: ""
        draw_bg +: {
            color: fab.color_input_field
            color_hover: uniform(fab.color_input_field_hover)
            color_focus: uniform(fab.color_input_field_hover)
            color_down: uniform(fab.color_input_field_hover)
            color_empty: uniform(fab.color_input_field)
            color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
            border_size: 1.0
            border_radius: fab.radius
            border_color: uniform(#x00000000)
            border_color_hover: uniform(#xffffff20)
            border_color_focus: uniform(#xffffff20)
            border_color_down: uniform(#xffffff20)
            border_color_empty: uniform(#x00000000)
            border_color_disabled: uniform(#x00000000)
            border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
        }
        draw_text +: {
            ink_centered: true
            color: fab.color_value_unfocused
            color_hover: fab.color_value_unfocused
            color_focus: fab.color_text_input_hover
            color_down: fab.color_text_input_down
            color_disabled: fab.color_text_input_muted
            color_empty: fab.color_text_input_dim
            color_empty_hover: fab.color_text_input_dim
            color_empty_focus: fab.color_text_input_dim
            text_style: theme.font_regular{
                font_size: fab.font_size_ui
            }
        }
        draw_cursor +: {
            color: fab.color_text_input
        }
    }

    // Search field with the magnifier inside the well. The well's outline is a FabButton's face
    // (kept a ring's width back from its rect for the focus ring), so a search beside a button
    // shares its top and bottom. The input is the library's WellInput: the
    // chrome-less input a well holds, which no desktop sheet gives a field height of its own (a
    // TextInput takes the sheet's, and stood taller than the well with its line centred low).
    // A section's row as the Part editor's are: its name (`name`) right-aligned in the label column
    // every editor's rows share (`param_panel::LABEL_W`), in the body ink, then its fields (the
    // row's other children). The Job and Slice editors' rows.
    mod.widgets.FabFieldRow = View{
        width: Fill
        height: theme.prop_row_height
        flow: Right
        align: Align{x: 0.0 y: 0.5}
        spacing: theme.prop_label_gap
        // (a property row's label: fit to its words, centred by their ink)
        name := Label{
            width: Fill{weight: 0 basis: "42%" max: #(crate::ui::param_panel::LABEL_W)}
            height: Fit padding: Inset{} align: Align{x: 1.0 y: 0.5}
            text: "" max_lines: 1 text_overflow: TextOverflow.Ellipsis
            draw_text +: {
                ink_centered: true
                color: fab.color_text
                text_style: theme.font_regular{font_size: theme.prop_font_size line_spacing: 1.0}
            }
        }
    }

    // A toolbar's vertical rule, between groups of its tools (a light line: the theme's separator
    // inks sit on the panel's own value). A View's quad paints nothing of itself, so the rule says
    // how.
    mod.widgets.FabVRule = View{width: 1 height: 20 show_bg: true draw_bg +: {
        color: uniform(#xffffff1a)
        pixel: fn() { return vec4(self.color.xyz * self.color.w, self.color.w) }
    }}

    // A panel editor's toolbar: the row across its top whose left end is its area's editor
    // selector (the notch layer draws that chip there: `area_notch::TOOLBAR_SLOT`), then the
    // editor's own tools (its toggles and actions), its search always last. Every panel editor
    // starts with one, so the tab bar above holds only the area's tabs.
    // A row of tools that scrolls sideways once it is wider than its room: a drag (from a button
    // too) or the mouse wheel moves it, with no bar drawn. `mask` covers its side padding with
    // the editor ground, so tools scrolled under the area's selector go under.
    mod.widgets.FabToolScrollBase = #(FabToolScroll::register_widget(vm))
    mod.widgets.FabToolScroll = set_type_default() do mod.widgets.FabToolScrollBase{
        width: Fill height: Fit flow: Right
        scroll_bars: mod.widgets.ScrollBars{
            show_scroll_x: true show_scroll_y: false
            scroll_bar_x.drag_scrolling: true
            scroll_bar_x.use_vertical_finger_scroll: true
            scroll_bar_x.show_handle: false
        }
        draw_pill: mod.draw.FabFloatBg{}
        draw_mask +: {
            color: uniform(fab.color_toolbar)
            pixel: fn() { return vec4(self.color.xyz * self.color.w, self.color.w) }
        }
    }

    // Classic full-width flat tab toolbar for all non-3D editors: solid toolbar ground, subtle
    // foot line, no outer margin or floating pill chrome.
    mod.widgets.FabEditorBar = mod.widgets.FabToolScroll{
        mask: true
        segmented: false
        width: Fill height: #(crate::ui::area_notch::TOOLBAR_H)
        flow: Right align: Align{y: 0.5} spacing: 6
        show_bg: true
        draw_bg +: {
            color: uniform(fab.color_toolbar)
            line: uniform(0.15)
            pixel: fn() {
                let foot = step(self.rect_size.y - 1.0, self.pos.y * self.rect_size.y) * self.line
                let g = self.color
                return vec4(g.xyz * g.w * (1.0 - foot), g.w + foot * (1.0 - g.w))
            }
        }
        padding: Inset{left: #(crate::ui::area_notch::TOOLBAR_SLOT) right: #(crate::ui::area_notch::TOOLBAR_END)}
        rule := mod.widgets.FabVRule{}
    }

    // Segmented floating tab toolbar for 3D views: wraps each contiguous group of controls in its
    // own rounded floating pill (`FabFloatBg`) with no connecting empty bar across flexible gaps,
    // automatically merging into one scrollable bar when narrow.
    mod.widgets.FabFloatingEditorBar = mod.widgets.FabToolScroll{
        mask: true
        segmented: true
        width: Fill height: #(crate::ui::area_notch::TOOLBAR_FLOAT_BAR_H)
        margin: Inset{
            left: #(crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_X)
            right: #(crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_X)
            top: #(crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_TOP)
            bottom: #(crate::ui::area_notch::TOOLBAR_FLOAT_MARGIN_BOTTOM)
        }
        flow: Right align: Align{y: 0.5} spacing: 6
        show_bg: false
        padding: Inset{left: #(crate::ui::area_notch::TOOLBAR_SLOT) right: #(crate::ui::area_notch::TOOLBAR_END)}
        draw_mask +: {
            color: uniform(fab.color_float)
            border_color: uniform(fab.color_float_border)
            radius: uniform(fab.radius_lg)
            bar_offset_x: instance(0.0)
            bar_width: instance(0.0)
            pixel: fn() {
                let dpi = max(self.draw_pass.dpi_factor, 1.0)
                let bw = max(self.bar_width, self.rect_size.x)
                let p = self.pos * self.rect_size + vec2(self.bar_offset_x, 0.0)
                let sdf = Sdf2d.viewport_px(p, dpi)
                sdf.box(0.5, 0.5, bw - 1.0, self.rect_size.y - 1.0, self.radius)
                sdf.fill_keep(self.color)
                sdf.stroke(self.border_color, 0.5)
                return sdf.result
            }
        }
        // a rule after the selector: hidden automatically when the selector sits alone in its pill
        rule := mod.widgets.FabVRule{}
    }

    // Embedded flat header bar inside an already-floating sidebar card (Parts/Part, Printability):
    // keeps horizontal scroll without duplicating outer margins or drop shadow.
    mod.widgets.FabCardBar = mod.widgets.FabToolScroll{
        mask: false
        width: Fill height: #(crate::ui::area_notch::TOOLBAR_FLOAT_BAR_H)
        flow: Right align: Align{y: 0.5} spacing: 4
        show_bg: false
        padding: Inset{left: 2 right: 2}
    }

    // A search field (a toolbar's): at rest only its magnifier, a button at the toolbar's right
    // end; pressed, it opens leftward into the field (`FabSearch`). The input is the box (a
    // #00000020 fill; its outline #00000040 at rest, #ffffff20 under the pointer and with
    // focus), the magnifier over its left end; a toolbar's field's height (28: room above and
    // below the words), wherever it is.
    mod.widgets.FabSearchBase = #(FabSearch::register_widget(vm))
    mod.widgets.FabSearch = set_type_default() do mod.widgets.FabSearchBase{
        width: Fill
        height: #(SEARCH_REST)
        flow: Overlay
        row := View{
            width: Fill
            height: Fill
            flow: Overlay
            align: Align{x: 0.0 y: 0.5}
            input := TextInputFlat{
                width: Fill
                height: Fill
                min_height: 0
                margin: 0.0
                // the words start past the magnifier
                padding: Inset{left: 10 + 16 right: 6 top: 0 bottom: 0}
                empty_text: "Search"
                draw_bg +: {
                    border_radius: fab.radius
                    border_size: 1.0
                    color: fab.color_input_field
                    color_hover: uniform(fab.color_input_field_hover)
                    color_focus: uniform(fab.color_input_field_hover)
                    color_down: uniform(fab.color_input_field_hover)
                    color_empty: uniform(fab.color_input_field)
                    color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
                    border_color: uniform(#x00000000)
                    border_color_hover: uniform(#xffffff20)
                    border_color_focus: uniform(#xffffff20)
                    border_color_down: uniform(#xffffff20)
                    border_color_empty: uniform(#x00000000)
                    border_color_disabled: uniform(#x00000000)
                    border_color_2: uniform(vec4(-1.0, -1.0, -1.0, -1.0))
                }
                draw_text +: {
                    ink_centered: true
                    color: fab.color_value_unfocused
                    color_hover: fab.color_value_unfocused
                    color_focus: fab.color_text_input_hover
                    color_down: fab.color_text_input_down
                    color_disabled: fab.color_text_input_muted
                    color_empty: fab.color_text_input_dim
                    color_empty_hover: fab.color_text_input_dim
                    color_empty_focus: fab.color_text_input_dim
                    text_style: theme.font_regular{
                        font_size: fab.font_size_ui
                    }
                }
                draw_cursor +: {
                    color: fab.color_text_input
                }
            }
            // the magnifier, as big as the toolbars' icons, centred in the search at rest (28)
            glyph_slot := View{
                width: Fit
                height: Fill
                padding: Inset{left: 6}
                align: Align{x: 0.0 y: 0.5}
                glyph := mod.widgets.FabIconMuted{
                    width: 16
                    height: 16
                    icon_walk: Walk{ width: 16 height: 16 }
                    draw_icon +: {
                        svg: crate_resource("self://resources/icons/search.svg")
                    }
                }
            }
        }
    }

    // =====================================================================
    // Chrome: area headers, panels, rows, rules
    // =====================================================================

    mod.widgets.FabHr = View{
        width: Fill
        height: 1
        show_bg: true
        draw_bg +: {
            color: fab.color_border
        }
    }

    // Panel header: disclosure triangle + title + pin, hover-lit, clickable.
    mod.widgets.FabPanelHeader = View{
        width: Fill
        height: 22
        flow: Right
        // Chevron and title share the row's centre line. Aligned to the top
        // they each sat at their own height and the label rode above the
        // arrow.
        align: Align{x: 0.0 y: 0.5}
        padding: Inset{left: 4 right: 4 top: 0 bottom: 0}
        spacing: 3
        cursor: MouseCursor.Hand
        show_bg: true
        draw_bg +: {
            hover: instance(0.0)
            down: instance(0.0)
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                sdf.fill(fab.color_panel.mix(fab.color_button_hover, self.hover * 0.5).mix(fab.color_button_down, self.down))
                return sdf.result
            }
        }
        animator: Animator{
            hover: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {hover: 0.0} title: { draw_text: {hover: 0.0} } }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: { draw_bg: {hover: 1.0} title: { draw_text: {hover: 1.0} } }
                }
            }
            down: {
                default: @off
                off: AnimatorState{
                    from: {all: Forward {duration: fab.anim_fast}}
                    apply: { draw_bg: {down: 0.0} title: { draw_text: {down: 0.0} } }
                }
                on: AnimatorState{
                    from: {all: Snap}
                    apply: { draw_bg: {down: 1.0} title: { draw_text: {down: 1.0} } }
                }
            }
        }
        // One chevron, rotated — a second SVG for "closed" would be two files
        // that must agree; `IconRotated` keeps it one glyph and one truth.
        // The row centres its children, so the glyph needs no hand-set pad:
        // a fixed 12x12 slot centred on the same line as the title's ink.
        tri_slot := View{
            width: fab.icon_size_sm
            height: fab.icon_size_sm
            padding: Inset{top: 0 bottom: 0 left: 0 right: 0}
            tri := IconRotated{
                width: fab.icon_size_sm
                height: fab.icon_size_sm
                align: Align{x: 0.5 y: 0.5}
                icon_walk: Walk{ width: fab.icon_size_sm height: fab.icon_size_sm }
                draw_icon +: {
                    color: fab.color_text_dim
                    svg: crate_resource("self://resources/icons/chevron_down.svg")
                    rotation_angle: uniform(0.0)
                }
            }
        }
        title := mod.widgets.FabHeaderLabel{
            height: Fit
            text: "Panel"
            draw_text +: {
                hover: instance(0.0)
                down: instance(0.0)
                color_hover: uniform(fab.color_text_hover)
                get_color: fn() {
                    return self.color.mix(self.color_hover, max(self.hover, self.down))
                }
            }
        }
        Filler{}
    }

    // A collapsible properties panel: header + animated body.
    //
    // `FoldHeader` flattens its `header` / `body` when children are visited —
    // `self.header.children(visit)`, not `visit(header)` — so a panel's own
    // header would have no path from outside. The header therefore sits in a
    // one-child wrapper: from anywhere above, the header is `<panel>.hdr` and
    // the body's rows are `<panel>.<row>` directly.
    mod.widgets.FabPanel = FoldHeader{
        width: Fill
        height: Fit
        body_walk: Walk{ width: Fill height: Fit }
        header: View{
            width: Fill
            height: Fit
            flow: Down
            hdr := mod.widgets.FabPanelHeader{}
        }
        body: View{
            width: Fill
            height: Fit
            flow: Down
            padding: Inset{left: 0 right: 0 top: 2 bottom: 6}
            spacing: 1
        }
    }

    // The input rows' names ("Position", "Layer height", a feature's "Width") in the body ink: a
    // parameter's name is what the row is, not a caption to it. Defined again here, after the
    // shared sheet and before every panel, so all of the app's rows take it.
    mod.widgets.PropRow = mod.widgets.PropRow{ label +: { draw_text +: { color: fab.color_text } } }
    mod.widgets.PropNumberRow = mod.widgets.PropNumberRow{ label +: { draw_text +: { color: fab.color_text } } }
    mod.widgets.PopupMenuItem = mod.widgets.PopupMenuItem{
        draw_bg +: {
            color_hover: uniform(fab.color_menu_row_hover)
            color_active: uniform(fab.color_menu_row_hover)
        }
        draw_text +: {
            color: fab.color_text
            color_hover: uniform(fab.color_text_hover)
            color_active: uniform(fab.color_text_active)
            color_disabled: uniform(fab.color_text_dim)
        }
    }
    mod.widgets.PropDropDown = mod.widgets.PropDropDown{
        draw_bg +: {
            color: uniform(fab.color_field)
            border_radius: uniform(fab.radius)
            arrow_color: uniform(fab.color_text_muted)
            arrow_color_hot: uniform(fab.color_text_hover)
            arrow_color_disabled: uniform(fab.color_text_dim)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let px = 1.0 / dpi
                let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                let face = self.color.mix(self.color_hover, self.hover).mix(self.color_disabled, self.disabled)
                sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.border_radius)
                sdf.fill(face.mix(self.accent, self.marked * 0.18))
                if self.keyboard_focus > 0.5 {
                    sdf.box(lo.x + px * 0.5, lo.y + px * 0.5, hi.x - lo.x - px, hi.y - lo.y - px, self.border_radius)
                    sdf.stroke(self.focus_color, px * 0.5)
                }
                let rx = floor(2.5 * dpi) / dpi
                let dy_top = floor(rx * 0.5 * dpi) / dpi
                let dy_bot = rx - dy_top
                let cx = (floor((self.rect_pos.x + hi.x - 7.0 - rx) * dpi) + 0.5) / dpi - self.rect_pos.x
                let cy = (floor((self.rect_pos.y + (lo.y + hi.y) * 0.5 + 0.25) * dpi) + 0.5) / dpi - self.rect_pos.y
                let p0 = vec2(cx - rx, cy - dy_top)
                let p1 = vec2(cx, cy + dy_bot)
                let p2 = vec2(cx + rx, cy - dy_top)
                sdf.move_to(p0.x, p0.y)
                sdf.line_to(p1.x, p1.y)
                sdf.line_to(p2.x, p2.y)
                let hot = max(max(self.hover, self.down), self.focus)
                let ink = self.arrow_color.mix(self.arrow_color_hot, hot).mix(self.arrow_color_disabled, self.disabled)
                sdf.stroke(ink, 0.5)
                return sdf.result
            }
        }
        draw_text +: {
            color: fab.color_value_unfocused
            color_hover: fab.color_text_hover
            color_dim: uniform(fab.color_text_dim)
            get_color: fn() {
                let hot = max(self.down, self.focus)
                return self.color
                    .mix(self.color_dim, self.mixed)
                    .mix(self.color_hover, hot)
                    .mix(self.color_disabled, self.disabled)
            }
        }
    }
    mod.widgets.PropSegmented = mod.widgets.PropSegmented{
        draw_bg +: {
            color: #x00000000
            radius: fab.radius
            outline_color: uniform(fab.color_group_border)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos + vec2(0.5)
                let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos - vec2(0.5)
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                if self.marked > 0.0 {
                    sdf.fill_keep(vec4(self.accent.rgb, self.accent.a * self.marked * 0.18))
                }
                sdf.stroke(self.outline_color, 0.5)
                return sdf.result
            }
        }
        draw_pill +: {
            color: fab.color_choice_on
            color_hover: uniform(fab.color_menu_row_hover)
            radius: fab.radius * 0.8
        }
        draw_text +: { color: fab.color_text }
        draw_text_selected +: { color: fab.color_text_active }
    }
    mod.widgets.PropChoice = mod.widgets.PropChoice{
        seg +: {
            draw_bg +: {
                color: #x00000000
                radius: fab.radius
                outline_color: uniform(fab.color_group_border)
                pixel: fn() {
                    let dpi = self.draw_pass.dpi_factor
                    let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos + vec2(0.5)
                    let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos - vec2(0.5)
                    let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                    sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                    if self.marked > 0.0 {
                        sdf.fill_keep(vec4(self.accent.rgb, self.accent.a * self.marked * 0.18))
                    }
                    sdf.stroke(self.outline_color, 0.5)
                    return sdf.result
                }
            }
            draw_pill +: {
                color: fab.color_choice_on
                color_hover: uniform(fab.color_menu_row_hover)
                radius: fab.radius * 0.8
            }
            draw_text +: { color: fab.color_text }
            draw_text_selected +: { color: fab.color_text_active }
        }
        pick +: {
            draw_bg +: {
                color: uniform(fab.color_field)
                border_radius: uniform(fab.radius)
                arrow_color: uniform(fab.color_text_muted)
                arrow_color_hot: uniform(fab.color_text_hover)
                arrow_color_disabled: uniform(fab.color_text_dim)
                pixel: fn() {
                    let dpi = self.draw_pass.dpi_factor
                    let px = 1.0 / dpi
                    let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                    let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                    let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                    let face = self.color.mix(self.color_hover, self.hover).mix(self.color_disabled, self.disabled)
                    sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.border_radius)
                    sdf.fill(face.mix(self.accent, self.marked * 0.18))
                    if self.keyboard_focus > 0.5 {
                        sdf.box(lo.x + px * 0.5, lo.y + px * 0.5, hi.x - lo.x - px, hi.y - lo.y - px, self.border_radius)
                        sdf.stroke(self.focus_color, px * 0.5)
                    }
                    let rx = floor(2.5 * dpi) / dpi
                    let dy_top = floor(rx * 0.5 * dpi) / dpi
                    let dy_bot = rx - dy_top
                    let cx = (floor((self.rect_pos.x + hi.x - 7.0 - rx) * dpi) + 0.5) / dpi - self.rect_pos.x
                    let cy = (floor((self.rect_pos.y + (lo.y + hi.y) * 0.5 + 0.25) * dpi) + 0.5) / dpi - self.rect_pos.y
                    let p0 = vec2(cx - rx, cy - dy_top)
                    let p1 = vec2(cx, cy + dy_bot)
                    let p2 = vec2(cx + rx, cy - dy_top)
                    sdf.move_to(p0.x, p0.y)
                    sdf.line_to(p1.x, p1.y)
                    sdf.line_to(p2.x, p2.y)
                    let hot = max(max(self.hover, self.down), self.focus)
                    let ink = self.arrow_color.mix(self.arrow_color_hot, hot).mix(self.arrow_color_disabled, self.disabled)
                    sdf.stroke(ink, 0.5)
                    return sdf.result
                }
            }
            draw_text +: {
                color: fab.color_value_unfocused
                color_hover: fab.color_text_hover
                color_dim: uniform(fab.color_text_dim)
                get_color: fn() {
                    let hot = max(self.down, self.focus)
                    return self.color
                        .mix(self.color_dim, self.mixed)
                        .mix(self.color_hover, hot)
                        .mix(self.color_disabled, self.disabled)
                }
            }
        }
    }
    mod.widgets.PropDropDownRow = mod.widgets.PropDropDownRow{
        label +: { draw_text +: { color: fab.color_text } }
        value +: { pick +: {
            draw_bg +: {
                color: uniform(fab.color_field)
                border_radius: uniform(fab.radius)
                arrow_color: uniform(fab.color_text_muted)
                arrow_color_hot: uniform(fab.color_text_hover)
                arrow_color_disabled: uniform(fab.color_text_dim)
                pixel: fn() {
                    let dpi = self.draw_pass.dpi_factor
                    let px = 1.0 / dpi
                    let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                    let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                    let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                    let face = self.color.mix(self.color_hover, self.hover).mix(self.color_disabled, self.disabled)
                    sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.border_radius)
                    sdf.fill(face.mix(self.accent, self.marked * 0.18))
                    if self.keyboard_focus > 0.5 {
                        sdf.box(lo.x + px * 0.5, lo.y + px * 0.5, hi.x - lo.x - px, hi.y - lo.y - px, self.border_radius)
                        sdf.stroke(self.focus_color, px * 0.5)
                    }
                    let rx = floor(2.5 * dpi) / dpi
                    let dy_top = floor(rx * 0.5 * dpi) / dpi
                    let dy_bot = rx - dy_top
                    let cx = (floor((self.rect_pos.x + hi.x - 7.0 - rx) * dpi) + 0.5) / dpi - self.rect_pos.x
                    let cy = (floor((self.rect_pos.y + (lo.y + hi.y) * 0.5 + 0.25) * dpi) + 0.5) / dpi - self.rect_pos.y
                    let p0 = vec2(cx - rx, cy - dy_top)
                    let p1 = vec2(cx, cy + dy_bot)
                    let p2 = vec2(cx + rx, cy - dy_top)
                    sdf.move_to(p0.x, p0.y)
                    sdf.line_to(p1.x, p1.y)
                    sdf.line_to(p2.x, p2.y)
                    let hot = max(max(self.hover, self.down), self.focus)
                    let ink = self.arrow_color.mix(self.arrow_color_hot, hot).mix(self.arrow_color_disabled, self.disabled)
                    sdf.stroke(ink, 0.5)
                    return sdf.result
                }
            }
            draw_text +: {
                color: fab.color_value_unfocused
                color_hover: fab.color_text_hover
                color_dim: uniform(fab.color_text_dim)
                get_color: fn() {
                    let hot = max(self.down, self.focus)
                    return self.color
                        .mix(self.color_dim, self.mixed)
                        .mix(self.color_hover, hot)
                        .mix(self.color_disabled, self.disabled)
                }
            }
        } }
    }
    mod.widgets.PropSegmentedRow = mod.widgets.PropSegmentedRow{
        label +: { draw_text +: { color: fab.color_text } }
        value +: { choice +: {
            seg +: {
                draw_bg +: {
                    color: #x00000000
                    radius: fab.radius
                    outline_color: uniform(fab.color_group_border)
                    pixel: fn() {
                        let dpi = self.draw_pass.dpi_factor
                        let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos + vec2(0.5)
                        let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos - vec2(0.5)
                        let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                        sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                        if self.marked > 0.0 {
                            sdf.fill_keep(vec4(self.accent.rgb, self.accent.a * self.marked * 0.18))
                        }
                        sdf.stroke(self.outline_color, 0.5)
                        return sdf.result
                    }
                }
                draw_pill +: {
                    color: fab.color_choice_on
                    color_hover: uniform(fab.color_menu_row_hover)
                    radius: fab.radius * 0.8
                }
                draw_text +: { color: fab.color_text }
                draw_text_selected +: { color: fab.color_text_active }
            }
            pick +: {
                draw_bg +: {
                    color: uniform(fab.color_field)
                    border_radius: uniform(fab.radius)
                    arrow_color: uniform(fab.color_text_muted)
                    arrow_color_hot: uniform(fab.color_text_hover)
                    arrow_color_disabled: uniform(fab.color_text_dim)
                    pixel: fn() {
                        let dpi = self.draw_pass.dpi_factor
                        let px = 1.0 / dpi
                        let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                        let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                        let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                        let face = self.color.mix(self.color_hover, self.hover).mix(self.color_disabled, self.disabled)
                        sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.border_radius)
                        sdf.fill(face.mix(self.accent, self.marked * 0.18))
                        if self.keyboard_focus > 0.5 {
                            sdf.box(lo.x + px * 0.5, lo.y + px * 0.5, hi.x - lo.x - px, hi.y - lo.y - px, self.border_radius)
                            sdf.stroke(self.focus_color, px * 0.5)
                        }
                        let rx = floor(2.5 * dpi) / dpi
                        let dy_top = floor(rx * 0.5 * dpi) / dpi
                        let dy_bot = rx - dy_top
                        let cx = (floor((self.rect_pos.x + hi.x - 7.0 - rx) * dpi) + 0.5) / dpi - self.rect_pos.x
                        let cy = (floor((self.rect_pos.y + (lo.y + hi.y) * 0.5 + 0.25) * dpi) + 0.5) / dpi - self.rect_pos.y
                        let p0 = vec2(cx - rx, cy - dy_top)
                        let p1 = vec2(cx, cy + dy_bot)
                        let p2 = vec2(cx + rx, cy - dy_top)
                        sdf.move_to(p0.x, p0.y)
                        sdf.line_to(p1.x, p1.y)
                        sdf.line_to(p2.x, p2.y)
                        let hot = max(max(self.hover, self.down), self.focus)
                        let ink = self.arrow_color.mix(self.arrow_color_hot, hot).mix(self.arrow_color_disabled, self.disabled)
                        sdf.stroke(ink, 0.5)
                        return sdf.result
                    }
                }
                draw_text +: {
                    color: fab.color_value_unfocused
                    color_hover: fab.color_text_hover
                    color_dim: uniform(fab.color_text_dim)
                    get_color: fn() {
                        let hot = max(self.down, self.focus)
                        return self.color
                            .mix(self.color_dim, self.mixed)
                            .mix(self.color_hover, hot)
                            .mix(self.color_disabled, self.disabled)
                    }
                }
            }
        } }
    }
    mod.widgets.PropCheckRow = mod.widgets.PropCheckRow{
        label +: { draw_text +: { color: fab.color_text } }
        value +: { check +: { draw_bg +: { color: uniform(fab.color_field) } } }
    }
    // A section has no plate: its header alone carries a shade under the panel
    // (`fab.color_section`), square, no line, and answers the pointer with its title, not a lit
    // box (lit by `section_headers`). The bar is inset as the rows are (`prop_pad` each side), so
    // it spans the labels to the fields' end, its chevron a gap in from its start (a nested
    // section's bar starts further in: `param_panel`'s Group). Its title is bold, so the sections
    // read apart from their rows; its rows have room above and below; twice the theme's gap below
    // each.
    // A number field's (a slider's) fill: a faint white over its well (#ffffff10), brighter under the
    // pointer and brighter still while pressed or dragged. Fab's own fields and the property
    // kit's number rows (`PropNumberRow`'s field, made before Fab) alike.
    mod.widgets.ValueInput = mod.widgets.ValueInput{
        // the room at each end for the hover chevrons (5 pt in, 4 pt wide): an axis label or a
        // value starts just past them, not the library's wider 14 pt in
        arrow_zone: 10.0
        // the name inside the field (a number's, an axis's): at its left in the first voice, the
        // value dimmed while unfocused and lighting up when focused, scrubbed, or typed
        draw_label +: {color: fab.color_text text_style: theme.font_regular{font_size: theme.prop_font_size line_spacing: 1.0}}
        draw_text +: {color: fab.color_text_hover}
        draw_arrows +: {color_hover: uniform(fab.color_text_hover)}
        text_input +: {
            draw_text +: {
                get_color: fn() { return self.color.mix(fab.color_text_hover, self.focus) }
            }
        }
        labelled_value_color: fab.color_value_unfocused
        unfocused_value_color: fab.color_value_unfocused
        muted_color: fab.color_value_unfocused
        draw_bg +: {
            color: uniform(fab.color_field)
            radius: uniform(fab.radius)
            fill_color: uniform(#xffffff10)
            fill_color_hover: uniform(#xffffff28)
            fill_color_drag: uniform(#xffffff40)
            outline_color: uniform(#xffffff20)
            pixel: fn() {
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, self.draw_pass.dpi_factor)
                let w = self.rect_size.x
                let h = self.rect_size.y
                let hairline = 1.0 / self.draw_pass.dpi_factor
                let inset = hairline * 0.5
                let top = self.radius * self.round_top
                let bottom = self.radius * self.round_bottom
                let base = self.color.mix(self.color_hover, self.hover).mix(self.color_drag, self.drag)
                sdf.box_y(inset, inset, w - hairline, h - hairline, top, bottom)
                let reveal = mix(1.0, max(self.hover, max(self.drag, self.focus)), self.flat)
                sdf.fill_keep(vec4(base.rgb, base.a * reveal))
                if self.fill >= 0.0 {
                    // The fill's edge on a device pixel: a crisp line at any scale, never a soft column.
                    let fill_x = floor((1.0 + (w - 2.0) * self.fill) * self.draw_pass.dpi_factor + 0.5) / self.draw_pass.dpi_factor
                    let ink = self.fill_color.mix(self.fill_color_hover, self.hover).mix(self.fill_color_drag, self.drag)
                    let wash = vec4(ink.xyz, ink.w * step(self.pos.x * w, fill_x))
                    sdf.fill_keep(wash)
                }
                sdf.fill_keep(vec4(self.color_marked.rgb, self.color_marked.a * self.marked * 0.18))
                // the outline every field shows under the pointer and while focused (a text
                // field's too: `FabInput`); SDF strokes take a half-width
                if max(self.hover, self.focus) > 0.5 {
                    sdf.stroke_keep(self.outline_color, hairline * 0.5)
                }
                if self.invalid > 0.0 {
                    sdf.stroke(vec4(self.color_invalid.rgb, self.color_invalid.a * self.invalid), 1.5)
                }
                return sdf.result
            }
        }
        draw_chip +: {
            pixel: fn() {
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, self.draw_pass.dpi_factor)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, fab.radius)
                sdf.fill(theme.prop_field_active)
                return sdf.result
            }
        }
    }
    mod.widgets.PropNumberRow = mod.widgets.PropNumberRow{
        label +: { draw_text +: { color: fab.color_text } }
        value +: {
            num := mod.widgets.ValueInput{width: Fill height: Fill min_height: 0}
        }
    }
    mod.widgets.PropTextInput = mod.widgets.PropTextInput{
        draw_bg +: {
            border_radius: fab.radius
        }
        draw_text +: {
            color: fab.color_value_unfocused
            color_hover: fab.color_value_unfocused
            color_focus: fab.color_text_hover
            color_down: fab.color_text_hover
        }
    }

    mod.widgets.PropSection = mod.widgets.PropSection{
        margin: Inset{bottom: theme.prop_section_gap * 2.0}
        // a grip at the header's right end: a drag on it moves the section among its editor's
        // others (`section_reorder`); a section whose place is fixed turns it off
        grip: true
        draw_bg +: {color: #x00000000}
        // room above and below the rows, so they stand clear of the bars
        body +: {padding: Inset{top: 6 bottom: 8 left: theme.prop_pad right: theme.prop_pad}}
        header +: {hdr +: {
            margin: Inset{left: theme.prop_pad right: theme.prop_pad}
            padding: Inset{left: theme.prop_label_gap right: theme.prop_pad}
            // subtly rounded, as the fields are, at all four corners open or shut (no body card
            // hangs under it here, so its foot never squares off)
            draw_bg +: {
                color: fab.color_section color_hover: fab.color_section radius: fab.radius
                pixel: fn() {
                    let dpi = self.draw_pass.dpi_factor
                    let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                    let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                    sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, self.radius)
                    sdf.fill(self.color.mix(self.color_hover, self.hover))
                    return sdf.result
                }
            }
            title +: {draw_text +: {text_style: theme.font_bold{font_size: theme.prop_font_size}}}
            grip +: {cursor: MouseCursor.Move}
        }}
    }

    // Fab's number rows: their fields carry units, so a field keeps room for `-360.0 mm`
    // between its arrow zones before its row puts it under the label.
    mod.widgets.FabNumberRow = mod.widgets.PropNumberRow{value_min: 84}

    // Label-left / value-right row.
    mod.widgets.FabPropRow = View{
        width: Fill
        height: theme.prop_row_height
        flow: Right
        align: Align{x: 0.0 y: 0.5}
        padding: Inset{}
        spacing: 0
        // One line each, always: a key or value that does not fit elides —
        // it never wraps into the next row's space.
        name := mod.widgets.FabLabelDim{
            width: theme.prop_label_width
            height: Fill
            align: Align{x: 1.0 y: 0.5}
            text: "Name"
            max_lines: 1
            text_overflow: TextOverflow.Ellipsis
        }
        gap := View{width: theme.prop_label_gap height: Fill}
        value := mod.widgets.FabLabel{
            width: Fill
            text: "—"
            max_lines: 1
            text_overflow: TextOverflow.Ellipsis
        }
        trail := View{width: theme.prop_trail_width height: Fill}
    }

    // A key-cap chip (tooltips, keymap help, palette rows).
    mod.widgets.FabKeyCap = View{
        width: Fit
        height: 16
        flow: Right
        align: Align{x: 0.5 y: 0.5}
        padding: Inset{left: 5 right: 5 top: 0 bottom: 0}
        show_bg: true
        draw_bg +: {
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                sdf.fill_keep(fab.color_editor_alt)
                sdf.stroke(fab.color_border_light, 1.0)
                return sdf.result
            }
        }
        cap := mod.widgets.FabLabelSmall{
            text: ""
            draw_text +: {
                color: fab.color_text_dim
                text_style: theme.font_code{
                    font_size: fab.font_size_small
                }
            }
        }
    }

    // Colour swatch (a filament's colour).
    mod.widgets.FabSwatch = View{
        width: fab.swatch_width
        height: 16
        cursor: MouseCursor.Hand
        show_bg: true
        draw_bg +: {
            hover: instance(0.0)
            swatch: instance(vec4(0.8, 0.8, 0.8, 1.0))
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, fab.radius)
                sdf.fill_keep(vec4(self.swatch.xyz, 1.0))
                sdf.stroke(fab.color_border.mix(fab.color_focus_ring, self.hover), 1.0)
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
        }
    }

    // Progress bar (load / bake / render).
    mod.widgets.FabProgress = View{
        width: 120
        height: 6
        show_bg: true
        draw_bg +: {
            progress: instance(0.0)
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, 1.5)
                sdf.fill_keep(fab.color_input)
                sdf.stroke(fab.color_border, 1.0)
                sdf.box(1.0, 1.0, max(2.0, (self.rect_size.x - 2.0) * self.progress), self.rect_size.y - 2.0, 1.0)
                sdf.fill(fab.color_accent)
                return sdf.result
            }
        }
    }

    // The scroll body every editor uses.
    // A panel's scrolling body. Scrolled down, a shadow comes up along its top edge (under the
    // editor's toolbar), so the toolbar reads as above the content passing under it; at the top
    // there is none. It ramps in over the first stretch scrolled (`fade_ramp`) rather than
    // switching on. The same shade as a list's (`draw_scroll_shade`).
    mod.widgets.FabScroll = ScrollShadowView{
        width: Fill
        height: Fill
        flow: Down
        // a baseline gap under the editor's toolbar, so its first row never touches it (a body
        // that sets its own padding keeps at least this at its top)
        padding: Inset{top: #(PANEL_TOP)}
        fade_size: #(SCROLL_SHADE_H)
        fade_ramp: #(SCROLL_SHADE_RAMP)
        fade_top: true
        fade_bottom: false
        fade_left: false
        fade_right: false
        bars: mod.widgets.ScrollBars{
            show_scroll_x: false
            show_scroll_y: true
            scroll_bar_y.drag_scrolling: true
            // a mouse drag that starts on a control (a section's header: its fold drag) is that
            // control's, never a scroll; the wheel, the bar and a touch still scroll
            scroll_bar_y.mouse_drags_from_widgets: false
        }
        draw_fade +: {color: uniform(fab.color_scroll_shade) falloff: uniform(1.6)}
    }

    // A list's shadow along its top edge, scrolled down (`draw_scroll_shade`): FabScroll's look.
    mod.draw.FabScrollShade = mod.draw.DrawQuad{
        weight: instance(0.0)
        pixel: fn() {
            let a = pow(clamp(1.0 - self.pos.y, 0.0, 1.0), 1.6) * self.weight * fab.color_scroll_shade.w
            return vec4(fab.color_scroll_shade.xyz * a, a)
        }
    }
}

/// A progress bar's fill, for a `draw_walk` to set before the bar draws. Not by an apply: that
/// asks for a redraw, and one asked while drawing draws the next frame too, and so on for ever.
pub fn set_progress(cx: &Cx, bar: &ViewRef, fraction: f32) {
    if let Some(mut bar) = bar.borrow_mut() {
        bar.draw_bg.set_dyn_instance(cx, live_id!(progress), &[fraction]);
    }
}

/// Point a panel's chevron down (open) or right (closed).
pub fn set_panel_chevron(view: &View, cx: &mut Cx, panel: &[LiveId], open: bool) {
    let mut path = panel.to_vec();
    path.push(live_id!(hdr));
    path.push(live_id!(tri_slot));
    path.push(live_id!(tri));
    let mut tri = view.widget(cx, &path);
    if tri.is_empty() {
        return;
    }
    let a: f32 = if open {
        0.0
    } else {
        -std::f32::consts::FRAC_PI_2
    };
    script_apply_eval!(cx, tri, {
        draw_icon +: { rotation_angle: #(a) }
    });
}

/// Reconcile generated rows under their section, keeping the semantic tree in step.
pub(crate) fn section_rows(cx: &mut Cx, section: &WidgetRef, rows: Vec<(LiveId, WidgetRef)>) {
    let body = section.widget(cx, ids!(content));
    let uid = body.widget_uid();
    if let Some(mut view) = body.borrow_mut::<View>() {
        if view.children.len() == rows.len()
            && view.children.iter().zip(&rows).all(|((a, x), (b, y))| a == b && x.widget_uid() == y.widget_uid()) {
            return;
        }
        view.children = rows.into_iter().collect();
        for (id, child) in &view.children {
            cx.widget_tree_insert_child(uid, *id, child.clone());
        }
        view.redraw(cx);
    }
    cx.widget_tree_mark_dirty(uid);
}

/// The section titles lit now (their widgets' uids), and a fold drag under way: one shared state,
/// so each panel lights and folds only its own headers, a drag runs on across panels (Transform
/// into the parameter groups), and nothing needs a field of its own.
#[derive(Default)]
struct Headers {
    lit: Vec<WidgetUid>,
    drag: Option<FoldDrag>,
    /// A section held by its grip, moving with the pointer, or settling into its place.
    moving: Option<SectionMove>,
}

/// How wide the press zone at a header's right end is that holds the section (its grip and the
/// room around it): a grip alone is too small a target.
const GRIP_ZONE: f64 = 28.0;

/// A section moving: held by its grip it follows the pointer, drawn last so it lies over the
/// others, while they slide (animated) to open the place it would land in; released, it settles
/// into that place and the editor keeps the order (`SectionOrder`). The stack's layout never
/// changes while it moves: each section's offset is its slot's top margin, given back by its
/// bottom margin, so nothing after it moves with it.
struct SectionMove {
    key: LiveId,
    id: LiveId,
    /// The pointer's height below the held section's top at the press, and the pointer now.
    grab: f64,
    pointer: f64,
    /// The room the held section takes (its top to the next one's).
    room: f64,
    /// The others in order: where each sits with the held one out of the stack (its top), and
    /// its room.
    others: Vec<(LiveId, f64, f64)>,
    /// Where the stack lays the held section out while it is held (last).
    natural: f64,
    /// How high and how low its top may go: within its stack (a subsection never leaves the
    /// section it is in), from the first one's top to the last place's.
    lo: f64,
    hi: f64,
    /// Where it would land: how many of the others go before it.
    slot: usize,
    /// The others' offsets: now, and where each is going.
    offsets: std::collections::HashMap<LiveId, (f64, f64)>,
    /// Released: the held section's own offset as it settles (to 0); the move ends at rest.
    settle: Option<f64>,
    frame: NextFrame,
    last: Option<f64>,
    /// What to redraw as it moves (the editor).
    redraw: Area,
}

impl SectionMove {
    /// The held section's top as the pointer holds it, kept within its stack.
    fn held_top(&self) -> f64 {
        (self.pointer - self.grab).clamp(self.lo, self.hi.max(self.lo))
    }
}

/// Each editor's order of its sections, as the person dragged them (by the editor's key; the
/// section ids in order). An editor shows its sections in this order, any it does not name after
/// in their own order. For this run of the app.
#[derive(Default)]
struct SectionOrder(std::collections::HashMap<LiveId, Vec<LiveId>>);

/// Where `id` stands in editor `key`'s order (`usize::MAX` when it was never moved), for an
/// editor that lays its sections out itself to sort them by.
pub(crate) fn section_rank(cx: &mut Cx, key: LiveId, id: LiveId) -> usize {
    cx.global::<SectionOrder>().0.get(&key).and_then(|order| order.iter().position(|o| *o == id)).unwrap_or(usize::MAX)
}

/// The section of editor `key` held by its grip now (not one settling), to draw last.
pub(crate) fn held_section(cx: &mut Cx, key: LiveId) -> Option<LiveId> {
    cx.global::<Headers>().moving.as_ref().filter(|m| m.key == key && m.settle.is_none()).map(|m| m.id)
}

/// The offset section `id` of editor `key` is drawn at this frame (its slot's top margin; its
/// bottom margin gives it back): 0 unless a section is moving.
pub(crate) fn section_offset(cx: &mut Cx, key: LiveId, id: LiveId) -> f64 {
    let Some(m) = cx.global::<Headers>().moving.as_ref().filter(|m| m.key == key) else { return 0.0 };
    if m.id == id {
        return m.settle.unwrap_or(m.held_top() - m.natural);
    }
    m.offsets.get(&id).map_or(0.0, |(now, _)| *now)
}

/// Lay out `container`'s sections (its children named in editor `key`'s order) in that order, the
/// held one last, each at its offset (`section_offset`, as its slot's margins: the slots are
/// plain boxes round the sections). Call before the editor draws. O(children).
pub(crate) fn apply_section_order(cx: &mut Cx, key: LiveId, container: &WidgetRef) {
    let order = cx.global::<SectionOrder>().0.get(&key).cloned();
    let held = held_section(cx, key);
    let ids: Vec<LiveId> = with_children(container, |children| {
        if let Some(order) = &order {
            let slots: Vec<usize> = (0..children.len()).filter(|i| order.contains(&children[*i].0)).collect();
            let mut placed: Vec<(LiveId, WidgetRef)> = slots.iter().map(|i| children[*i].clone()).collect();
            placed.sort_by_key(|(id, _)| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
            for (i, child) in slots.iter().zip(placed) {
                children[*i] = child;
            }
        }
        // the held section last: drawn over the others
        if let Some(held) = held {
            if let Some(i) = children.iter().position(|(id, _)| *id == held) {
                let child = children.remove(i);
                children.push(child);
            }
        }
        children.iter().map(|(id, _)| *id).collect()
    })
    .unwrap_or_default();
    for id in ids {
        let offset = section_offset(cx, key, id);
        let slot = container.widget(cx, &[id]);
        if let Some(mut view) = slot.borrow_mut::<View>() {
            if view.walk.margin.top != offset {
                view.walk.margin.top = offset;
                view.walk.margin.bottom = -offset;
            }
        };
    }
}

/// A box's children, a plain one's or a scrolling one's (`FabScroll`).
fn with_children<R>(w: &WidgetRef, f: impl FnOnce(&mut SmallVec<[(LiveId, WidgetRef); 2]>) -> R) -> Option<R> {
    if let Some(mut view) = w.borrow_mut::<View>() {
        return Some(f(&mut view.children));
    }
    if let Some(mut view) = w.borrow_mut::<ScrollShadowView>() {
        return Some(f(&mut view.children));
    }
    None
}

/// The grips of editor `key`'s `sections` (each its id, the section, and the slot it is laid out
/// in: a plain box round it, or the section itself where the editor draws them): a press at a
/// header's right end (`GRIP_ZONE`) holds its section, which follows the pointer while the others
/// slide aside (`SectionMove`). Call from the editor's `handle_event` with every event (its
/// animation runs on its frames), before `section_headers` and before the sections get it: the
/// press is the grip's, so its header neither folds nor starts a fold drag. `redraw` is the
/// editor's area. Returns `true` when the drag or settle state updated and requested a redraw
/// (callers whose sections live inside a nested `new_batch` view must redraw that batch too).
/// O(sections) per event.
pub(crate) fn section_reorder(cx: &mut Cx, event: &Event, key: LiveId, sections: &[(LiveId, WidgetRef, WidgetRef)], redraw: Area) -> bool {
    match event {
        Event::MouseDown(e) if e.button.is_primary() && cx.global::<Headers>().moving.is_none() => {
            // the sections shown, top to bottom, and which one's grip the press is on
            let mut shown: Vec<(LiveId, Rect, Option<Area>)> = Vec::new();
            for (id, section, slot) in sections {
                if !section.visible() { continue; }
                let hdr = section.as_prop_section().header().widget(cx, ids!(hdr)).area();
                let rect = slot.area().rect(cx);
                if !hdr.is_valid(cx) || rect.size.y <= 0.0 { continue; }
                let h = hdr.rect(cx);
                let clipped = hdr.clipped_rect(cx);
                let zone = Rect { pos: dvec2(h.pos.x + h.size.x - GRIP_ZONE, h.pos.y), size: dvec2(GRIP_ZONE, h.size.y) };
                let on = section.as_prop_section().header().widget(cx, ids!(hdr.grip)).visible()
                    && clipped.contains(e.abs)
                    && zone.contains(e.abs);
                shown.push((*id, rect, on.then_some(hdr)));
            }
            shown.sort_by(|a, b| a.1.pos.y.total_cmp(&b.1.pos.y));
            let Some(k) = shown.iter().position(|s| s.2.is_some()) else { return false };
            if let Some(hdr) = shown[k].2 {
                e.handled.set(hdr);
            }
            // each one's room: its top to the next one's (the last, its height and the gap)
            let gap = if shown.len() >= 2 { (shown[1].1.pos.y - shown[0].1.pos.y - shown[0].1.size.y).max(0.0) } else { 0.0 };
            let rooms: Vec<f64> = (0..shown.len())
                .map(|i| if i + 1 < shown.len() { shown[i + 1].1.pos.y - shown[i].1.pos.y } else { shown[i].1.size.y + gap })
                .collect();
            let room = rooms[k];
            let top = shown[k].1.pos.y;
            let bottom = shown.last().map_or(top + room, |s| s.1.pos.y) + rooms[shown.len() - 1];
            let mut others = Vec::new();
            let mut offsets = std::collections::HashMap::new();
            for (i, (id, rect, _)) in shown.iter().enumerate() {
                if i == k { continue; }
                // out of the stack, the held one leaves a gap the ones after it close (their
                // offset holds them where they were until it moves)
                let after = i > k;
                others.push((*id, rect.pos.y - if after { room } else { 0.0 }, rooms[i]));
                let at = if after { room } else { 0.0 };
                offsets.insert(*id, (at, at));
            }
            cx.global::<Headers>().moving = Some(SectionMove {
                key, id: shown[k].0, grab: e.abs.y - top, pointer: e.abs.y, room, others,
                natural: bottom - room, lo: shown[0].1.pos.y, hi: bottom - room, slot: k, offsets, settle: None,
                frame: cx.new_next_frame(), last: None, redraw,
            });
            cx.redraw_area(redraw);
            true
        }
        Event::MouseMove(e) => {
            let Some(m) = cx.global::<Headers>().moving.as_mut().filter(|m| m.key == key && m.settle.is_none()) else { return false };
            m.pointer = e.abs.y;
            // Crossing neighbor j swaps held_top between top_j (above j) and top_j + room_j
            // (below j); the symmetric midpoint for held_top is top_j + room_j * 0.5 regardless
            // of how tall the held section itself is.
            let top_now = m.held_top();
            let slot = m.others.iter().filter(|(_, top, room)| top + room * 0.5 < top_now).count();
            if slot != m.slot {
                m.slot = slot;
                for (j, (id, _, _)) in m.others.iter().enumerate() {
                    if let Some(o) = m.offsets.get_mut(id) {
                        o.1 = if j >= slot { m.room } else { 0.0 };
                    }
                }
            }
            let redraw = m.redraw;
            e.handled.set(redraw);
            cx.set_cursor(MouseCursor::Move);
            let next = cx.new_next_frame();
            if let Some(m) = cx.global::<Headers>().moving.as_mut() { m.frame = next; }
            cx.redraw_area(redraw);
            true
        }
        Event::MouseUp(_) => {
            let Some(m) = cx.global::<Headers>().moving.as_mut().filter(|m| m.key == key && m.settle.is_none()) else { return false };
            // the order kept: the others, the held one at its place
            let mut order: Vec<LiveId> = m.others.iter().map(|(id, _, _)| *id).collect();
            order.insert(m.slot.min(order.len()), m.id);
            // laid out in its place now: it settles there from where it was dropped, and the
            // ones after it, laid out a room lower, settle from where they were drawn
            let place = m.others.get(m.slot).map_or(m.natural, |(_, top, _)| *top);
            m.settle = Some(m.held_top() - place);
            for (j, (id, _, _)) in m.others.iter().enumerate() {
                if let Some(o) = m.offsets.get_mut(id) {
                    if j >= m.slot { o.0 -= m.room; }
                    o.1 = 0.0;
                }
            }
            let redraw = m.redraw;
            let next = cx.new_next_frame();
            if let Some(m) = cx.global::<Headers>().moving.as_mut() { m.frame = next; }
            cx.global::<SectionOrder>().0.insert(key, order);
            cx.redraw_area(redraw);
            true
        }
        Event::NextFrame(ne) => {
            let Some(m) = cx.global::<Headers>().moving.as_mut().filter(|m| m.key == key && ne.set.contains(&m.frame)) else { return false };
            let dt = m.last.map_or(1.0 / 60.0, |t| (ne.time - t).clamp(0.0, 0.05));
            m.last = Some(ne.time);
            // eased toward where each is going (about 80 ms to all but there)
            let k = 1.0 - (-dt / 0.035).exp();
            let mut moving = false;
            for (now, to) in m.offsets.values_mut() {
                *now += (*to - *now) * k;
                if (*to - *now).abs() < 0.5 { *now = *to; } else { moving = true; }
            }
            if let Some(s) = &mut m.settle {
                *s -= *s * k;
                if s.abs() < 0.5 { *s = 0.0; } else { moving = true; }
            }
            let redraw = m.redraw;
            let done = m.settle.is_some() && !moving;
            if done {
                cx.global::<Headers>().moving = None;
            } else if moving || m.settle.is_none() {
                let next = cx.new_next_frame();
                if let Some(m) = cx.global::<Headers>().moving.as_mut() { m.frame = next; }
            }
            cx.redraw_area(redraw);
            true
        }
        _ => false,
    }
}

/// A press on a section's header, dragged on: every header the pointer then reaches takes the
/// state the pressed one went to (`open`), once per header per drag, and so does every header
/// between it and the one set last (`last`), in their order on screen. Folding moves what is below
/// up (and a scrolled panel back down) between two moves, so a header can pass the pointer without
/// ever being under it; the order catches it. Only the state is kept, not the pressed section: it
/// can hold the panel handling the move (Parameters holds its groups), and is busy then.
struct FoldDrag {
    open: bool,
    done: Vec<WidgetUid>,
    last: WidgetUid,
}

/// The section headers' pointer behaviour beyond a click, for the PropSections in `sections`
/// (call from the panel's `handle_event` with every event, before the sections get it: a press
/// reads the state the section will leave):
/// - the header under the pointer lights its title in the hover ink (no lit ground);
/// - a press on a header dragged over others folds or unfolds them all with that one gesture.
/// O(sections log sections) per mouse event; other events return at once.
pub(crate) fn section_headers<'a>(cx: &mut Cx, event: &Event, sections: impl IntoIterator<Item = &'a WidgetRef>) {
    let at = match event {
        Event::MouseMove(e) => (cx.global::<Headers>().moving.is_none() && e.handled.get().is_empty()).then_some(e.abs),
        Event::MouseDown(e) if e.button.is_primary() => (cx.global::<Headers>().moving.is_none() && e.handled.get().is_empty()).then_some(e.abs),
        Event::MouseUp(_) => {
            cx.global::<Headers>().drag = None;
            return;
        }
        Event::MouseLeave(_) | Event::ClearHover => None,
        _ => return,
    };
    // the headers shown, in their order down the panel
    let all: Vec<WidgetRef> = sections.into_iter().cloned().collect();
    let mut heads: Vec<(WidgetRef, Rect)> = all
        .iter()
        .filter_map(|section| {
            let area = section.as_prop_section().header().widget(cx, ids!(hdr)).area();
            area.is_valid(cx).then(|| (section.clone(), area.rect(cx)))
        })
        .collect();
    heads.sort_by(|a, b| a.1.pos.y.total_cmp(&b.1.pos.y));
    let under = at.and_then(|p| heads.iter().position(|(_, r)| r.contains(p)));
    match (event, under) {
        // a press starts a drag from this header (unless over a header trail button): the section
        // toggles itself on the press, after this, so the drag's state is the one it is leaving, turned
        (Event::MouseDown(e), Some(h)) if e.handled.get().is_empty() => {
            let (section, _) = &heads[h];
            let hdr = section.as_prop_section().header();
            let over_action = [ids!(hdr.trail.use_row), ids!(hdr.trail.pop_tip)].into_iter().any(|p| {
                let w = hdr.widget(cx, p);
                w.visible() && w.area().is_valid(cx) && w.area().rect(cx).contains(e.abs)
            });
            if !over_action {
                let open = !section.as_prop_section().is_open(cx);
                let uid = section.widget_uid();
                cx.global::<Headers>().drag = Some(FoldDrag { open, done: vec![uid], last: uid });
            }
        }
        // dragged onto a header: it and every header between it and the last one set take the
        // drag's state (the last one may be another panel's: then this one alone)
        (Event::MouseMove(_), Some(h)) => {
            if let Some(drag) = &cx.global::<Headers>().drag {
                let (open, last) = (drag.open, drag.last);
                let from = heads.iter().position(|(s, _)| s.widget_uid() == last).unwrap_or(h);
                for i in from.min(h)..=from.max(h) {
                    let (section, _) = &heads[i];
                    let uid = section.widget_uid();
                    let Some(drag) = &mut cx.global::<Headers>().drag else { break };
                    if drag.done.contains(&uid) { continue; }
                    drag.done.push(uid);
                    if section.as_prop_section().is_open(cx) != open {
                        section.as_prop_section().set_is_open(cx, open, Animate::Yes);
                        cx.widget_action(uid, if open { FoldHeaderAction::Opening } else { FoldHeaderAction::Closing });
                    }
                }
                if let Some(drag) = &mut cx.global::<Headers>().drag { drag.last = heads[h].0.widget_uid(); }
            }
        }
        _ => {}
    }
    // the title under the pointer lit, the others put back (a hidden one too)
    let hot = under.map(|h| heads[h].0.widget_uid());
    for section in &all {
        let want = hot == Some(section.widget_uid());
        let mut title = section.as_prop_section().header().widget(cx, ids!(hdr.title));
        let uid = title.widget_uid();
        let lit = cx.global::<Headers>().lit.contains(&uid);
        if want == lit { continue; }
        let lit = &mut cx.global::<Headers>().lit;
        if want { lit.push(uid); } else { lit.retain(|u| *u != uid); }
        script_apply_eval!(cx, title, {draw_text +: {color: if #(want) {mod.theme.color_text_hover} else {mod.theme.color_text}}});
        title.redraw(cx);
    }
}

/// The gap at the top of an editor's body, under its toolbar ([`FabScroll`]'s and every body's).
pub const PANEL_TOP: f64 = 8.0;

/// The shadow under an editor's toolbar while its content is scrolled down: how deep it is, and
/// how far the content must be scrolled for it to reach full strength.
pub(crate) const SCROLL_SHADE_H: f64 = 10.0;
pub(crate) const SCROLL_SHADE_RAMP: f64 = 24.0;

/// A list's shadow along the top of `rect` (a `PortalList`'s), `scrolled` points down it (its
/// first row's index and offset: past the first row is all the way): the shade `FabScroll` draws
/// for a scrolled body, none at the top. Call after the list draws, so it lies over the rows.
pub(crate) fn draw_scroll_shade(cx: &mut Cx2d, draw: &mut DrawQuad, rect: Rect, first_id: usize, first_scroll: f64) {
    let scrolled = if first_id > 0 { SCROLL_SHADE_RAMP } else { (-first_scroll).max(0.0) };
    let weight = (scrolled / SCROLL_SHADE_RAMP).clamp(0.0, 1.0) as f32;
    if weight <= 0.0 || rect.size.x <= 0.0 {
        return;
    }
    draw.set_dyn_instance(cx, live_id!(weight), &[weight]);
    draw.draw_abs(cx, Rect { pos: rect.pos, size: dvec2(rect.size.x, SCROLL_SHADE_H) });
}

/// What each editor's filter hid (by the editor's key), to show again when it no longer matches
/// out: only what the filter hid comes back, never what the editor hid itself.
#[derive(Default)]
struct Filtered(std::collections::HashMap<LiveId, Vec<WidgetRef>>);

/// Filter editor `key`'s `sections` by `query` (its toolbar's search): a section whose title
/// holds every word shows whole; else each row (a box with a `label` or `name` label) shows only
/// when its name holds every word, a parameter panel filters its own drawn rows
/// ([`crate::ui::param_panel::FabParamPanel::set_filter`]), and a section (or a group in it) with
/// no row left hides. An
/// empty query shows all it hid. Call in the editor's `draw_walk` after it set its own
/// visibilities. Visibility is touched only where it changes. O(widgets in the sections).
pub(crate) fn filter_sections(cx: &mut Cx, key: LiveId, query: &str, sections: &[WidgetRef]) {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    let before = cx.global::<Filtered>().0.remove(&key).unwrap_or_default();
    let was = |w: &WidgetRef| before.iter().any(|b| b.widget_uid() == w.widget_uid());
    let mut hide: Vec<WidgetRef> = Vec::new();
    // (also with no words: a panel that filters its own rows hears the search was cleared)
    for section in sections {
        filter_tree(cx, section, &words, false, &was, &mut hide);
    }
    let now = |w: &WidgetRef| hide.iter().any(|h| h.widget_uid() == w.widget_uid());
    for w in &before {
        if !now(w) && !w.visible() {
            w.set_visible(cx, true);
        }
    }
    for w in &hide {
        if w.visible() {
            w.set_visible(cx, false);
        }
    }
    cx.global::<Filtered>().0.insert(key, hide);
}

/// Whether anything under `w` matches `words` (every one), marking what to hide in `hide`: a
/// section (a PropSection) by its title, a row by its name; `whole` shows a matched section's
/// rows. Only what shows (or the filter itself hid, `was`) is marked.
fn filter_tree(cx: &mut Cx, w: &WidgetRef, words: &[String], whole: bool, was: &dyn Fn(&WidgetRef) -> bool, hide: &mut Vec<WidgetRef>) -> bool {
    let shown = |w: &WidgetRef| w.visible() || was(w);
    let holds = |text: &str| { let t = text.to_lowercase(); words.iter().all(|w| t.contains(w.as_str())) };
    // a parameter panel draws its rows itself: it filters them, and says whether any matched
    if let Some(mut panel) = w.borrow_mut::<crate::ui::param_panel::FabParamPanel>() {
        return panel.set_filter(cx, if whole { &[] } else { words }) || whole;
    }
    let mut children: Vec<(LiveId, WidgetRef)> = Vec::new();
    w.children(&mut |id, c| children.push((id, c)));
    if w.borrow::<PropSection>().is_some() {
        if !shown(w) { return false; }
        let title = w.as_prop_section().header().widget(cx, ids!(hdr.title)).text();
        let whole = whole || holds(&title);
        let mut any = false;
        for (_, c) in &children {
            any |= filter_tree(cx, c, words, whole, was, hide);
        }
        if !(any || whole) { hide.push(w.clone()); }
        return any || whole;
    }
    // a row: a box whose name is its `label` or `name` label
    let name = children.iter().find(|(id, c)| (*id == live_id!(label) || *id == live_id!(name)) && c.borrow::<Label>().is_some()).map(|(_, c)| c.text());
    if let Some(name) = name {
        if !shown(w) { return false; }
        let keep = whole || holds(&name);
        if !keep { hide.push(w.clone()); }
        return keep;
    }
    let mut any = false;
    for (_, c) in &children {
        any |= filter_tree(cx, c, words, whole, was, hide);
    }
    any
}

/// How long a search takes to open or close, in seconds.
const SEARCH_OPEN_S: f64 = 0.16;

/// A toolbar's search that rests as its magnifier alone and opens into the field when pressed:
/// it grows leftward from the toolbar's right end (eased), the field taking the keyboard as it
/// opens; it closes again on a press outside it or when the field lets go of the keyboard,
/// either empty, or on Escape (which clears it). A search with words in it stays open. Its
/// field is `row.input`, as before.
/// A row of tools that scrolls sideways when it is clipped ([`FabToolScroll`] in the script):
/// the app turns a mouse drag's scrolling off everywhere (a drag selects, folds or moves), and
/// this row turns it back on for the presses that start in it, so a drag that starts on a
/// button scrolls the row (a click still clicks). The wheel scrolls it as well.
/// A branch inside a `FabButtonGroup` pairing a parent choice button with a collapsible nested
/// `sub := FabSubButtonGroup`. Calling [`FabButtonGroupBranch::set_expanded`] toggles `sub`'s
/// visibility and lights the unified active highlight behind the branch.
#[derive(Script, ScriptHook, Widget)]
pub struct FabButtonGroupBranch {
    #[deref]
    view: View,
    #[rust]
    expanded: bool,
}

impl FabButtonGroupBranch {
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    pub fn set_expanded(&mut self, cx: &mut Cx, expanded: bool) {
        let changed = self.expanded != expanded;
        self.expanded = expanded;
        self.view.draw_bg.set_dyn_instance(cx, live_id!(expanded), &[if expanded { 1.0 } else { 0.0 }]);
        self.view.widget(cx, ids!(sub)).set_visible(cx, expanded);
        if changed {
            self.view.redraw(cx);
        }
    }
}

impl Widget for FabButtonGroupBranch {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_bg.set_dyn_instance(cx.cx, live_id!(expanded), &[if self.expanded { 1.0 } else { 0.0 }]);
        self.view.draw_walk(cx, scope, walk)
    }
}

/// Expand or collapse a `FabButtonGroupBranch` widget by reference.
pub fn set_branch_expanded(cx: &mut Cx, branch: &WidgetRef, expanded: bool) {
    if let Some(mut b) = branch.borrow_mut::<FabButtonGroupBranch>() {
        b.set_expanded(cx, expanded);
    }
}

/// Horizontal anchor for one floating toolbar segment so left and right pills track dock
/// resize/maximize animations smoothly without trailing frames.
#[derive(Clone, Copy, Debug)]
enum PillAnchor {
    Left(f64, f64),
    Right(f64, f64),
    Full,
}

impl PillAnchor {
    fn approx_eq(self, other: Self) -> bool {
        match (self, other) {
            (Self::Full, Self::Full) => true,
            (Self::Left(a, b), Self::Left(c, d)) | (Self::Right(a, b), Self::Right(c, d)) => {
                (a - c).abs() <= 0.5 && (b - d).abs() <= 0.5
            }
            _ => false,
        }
    }

    fn rect(self, bar: Rect) -> Rect {
        let right = bar.pos.x + bar.size.x;
        let (x0, x1) = match self {
            Self::Left(a, b) => (bar.pos.x + a, bar.pos.x + b),
            Self::Right(far, near) => (right - far, right - near),
            Self::Full => (bar.pos.x, right),
        };
        let x0 = x0.clamp(bar.pos.x, right);
        let x1 = x1.clamp(x0, right);
        Rect { pos: dvec2(x0, bar.pos.y), size: dvec2(x1 - x0, bar.size.y) }
    }
}

fn is_empty_toolbar_spacer(id: LiveId, view: &View) -> bool {
    !view.show_bg
        && view.children.is_empty()
        && matches!(view.walk.width, Size::Fill { .. })
        && id != live_id!(tab_strip)
}

fn is_transparent_toolbar_wrapper(view: &View) -> bool {
    !view.show_bg
        && !view.children.is_empty()
        && matches!(view.walk.width, Size::Fill { .. })
        && matches!(view.layout.flow, Flow::Right { .. })
}

fn collect_toolbar_spans(
    cx: &Cx,
    children: &[(LiveId, WidgetRef)],
    skip_rule: bool,
    out: &mut Vec<(f64, f64)>,
) {
    for (id, child) in children {
        if skip_rule && *id == live_id!(rule) {
            continue;
        }
        if !child.visible() {
            continue;
        }
        if let Some(tip) = child.borrow::<makepad_widgets_core::tip::Tip>() {
            let mut inner: Vec<(LiveId, WidgetRef)> = Vec::new();
            tip.children(&mut |cid, w| inner.push((cid, w)));
            if !inner.is_empty() {
                collect_toolbar_spans(cx, &inner, false, out);
                continue;
            }
        }
        if let Some(view) = child.borrow::<View>() {
            if is_empty_toolbar_spacer(*id, &view) {
                continue;
            }
            if is_transparent_toolbar_wrapper(&view) {
                collect_toolbar_spans(cx, &view.children, false, out);
                continue;
            }
        }
        let area = child.area();
        if area.is_valid(cx) {
            let r = area.rect(cx);
            if r.size.x > 0.5 && r.size.y > 0.5 {
                out.push((r.pos.x, r.pos.x + r.size.x));
            }
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabToolScroll {
    #[deref]
    view: View,
    /// Its side padding covered with the pill ground while horizontally scrolling.
    #[live]
    mask: bool,
    /// Draw individual floating pills around contiguous control groups, leaving empty gaps open.
    #[live]
    segmented: bool,
    #[live]
    draw_pill: DrawQuad,
    #[live]
    draw_mask: DrawQuad,
    #[rust]
    pills: Vec<PillAnchor>,
    #[rust]
    pill_areas: Vec<Area>,
    #[rust]
    overflowing: bool,
}

impl FabToolScroll {
    /// True when this toolbar renders floating segmented pills.
    pub fn is_segmented(&self) -> bool {
        self.segmented
    }

    /// Current screen-space rectangles of the floating toolbar pills.
    pub fn pill_rects(&self, cx: &Cx) -> Vec<Rect> {
        let bar = self.view.area().rect(cx);
        if bar.size.x <= 0.0 || bar.size.y <= 0.0 {
            return Vec::new();
        }
        if !self.segmented {
            return vec![bar];
        }
        self.pills
            .iter()
            .map(|p| p.rect(bar))
            .filter(|r| r.size.x > 1.0)
            .collect()
    }

    /// True when `at` falls inside any visible floating pill of this toolbar.
    pub fn contains_pill(&self, cx: &Cx, at: DVec2) -> bool {
        if !self.view.visible {
            return false;
        }
        if !self.segmented || self.overflowing {
            return self.view.area().clipped_rect(cx).contains(at);
        }
        if !self.pill_areas.is_empty() {
            return self.pill_areas.iter().any(|a| a.clipped_rect(cx).contains(at));
        }
        self.pill_rects(cx).into_iter().any(|r| r.contains(at))
    }

    fn compute_pills(&mut self, cx: &mut Cx, rect: Rect, overflowing: bool) -> (Vec<PillAnchor>, bool) {
        let pad = self.view.layout.padding;
        let pill_pad = pad.right.max(crate::ui::area_notch::TOOLBAR_END);
        let right = rect.pos.x + rect.size.x;
        let mut spans = Vec::new();
        collect_toolbar_spans(cx, &self.view.children, true, &mut spans);
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));

        // Merge pills when their padded edges come within `MERGE_GAP` of each other so adjacent
        // controls in a group stay together and separate pills merge smoothly on narrow panes.
        const MERGE_GAP: f64 = 12.0;
        let slot_end = rect.pos.x + pad.left;
        let has_left_control = spans
            .first()
            .is_some_and(|&(x0, _)| x0 - pill_pad <= slot_end + MERGE_GAP + 14.0);
        let show_rule = has_left_control || overflowing;
        let mut rule_changed = false;
        if let Some((_, rule)) = self.view.children.iter().find(|(id, _)| *id == live_id!(rule)) {
            if rule.visible() != show_rule {
                rule.set_visible(cx, show_rule);
                rule_changed = true;
            }
        }

        if overflowing {
            return (vec![PillAnchor::Full], rule_changed);
        }

        let mut merged: Vec<(f64, f64)> = Vec::new();
        if pad.left > 0.5 {
            merged.push((rect.pos.x, slot_end.min(right)));
        }
        for (cx0, cx1) in spans {
            let p0 = (cx0 - pill_pad).max(rect.pos.x);
            let p1 = (cx1 + pill_pad).min(right);
            if p1 <= p0 + 0.5 {
                continue;
            }
            // Account for the `rule` width (1px + 2 * 6px spacing) between the chip slot and first item.
            let join_gap = if merged.len() == 1 && merged[0].1 <= slot_end + 0.5 && show_rule {
                MERGE_GAP + 14.0
            } else {
                MERGE_GAP
            };
            if let Some(last) = merged.last_mut() {
                if p0 <= last.1 + join_gap {
                    last.1 = last.1.max(p1);
                    continue;
                }
            }
            merged.push((p0, p1));
        }

        let anchors = merged
            .into_iter()
            .map(|(mut x0, mut x1)| {
                if x0 <= rect.pos.x + 2.0 {
                    x0 = rect.pos.x;
                }
                if x1 >= right - 2.0 {
                    x1 = right;
                }
                if x0 <= rect.pos.x + 0.5 && x1 >= right - 0.5 {
                    PillAnchor::Full
                } else if (right - x1) <= 2.0 && (x0 - rect.pos.x) > 4.0 {
                    PillAnchor::Right(right - x0, right - x1)
                } else {
                    PillAnchor::Left(x0 - rect.pos.x, x1 - rect.pos.x)
                }
            })
            .collect();
        (anchors, rule_changed)
    }
}

impl Widget for FabToolScroll {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.view.visible {
            self.view.handle_event(cx, event, scope);
            return;
        }
        let drag_scroll = matches!(
            event,
            Event::MouseDown(e) if (!self.segmented || self.overflowing) && self.contains_pill(cx, e.abs)
        );
        if drag_scroll {
            cx.set_mouse_drag_scrolling(true);
        }
        let skip_gap_scroll = self.segmented
            && !self.overflowing
            && matches!(event, Event::Scroll(e) if !self.contains_pill(cx, e.abs));
        if !skip_gap_scroll {
            self.view.handle_event(cx, event, scope);
        }
        if drag_scroll {
            cx.set_mouse_drag_scrolling(false);
        }
        // Absorb hover/clicks strictly over each floating pill's background so padding inside a
        // pill never leaks clicks through to the 3D scene while the empty gap stays pass-through.
        if self.segmented {
            for &area in &self.pill_areas {
                match event.hits(cx, area) {
                    Hit::FingerHoverIn(_) | Hit::FingerHoverOver(_) | Hit::FingerDown(_) => {
                        cx.set_cursor(MouseCursor::Default);
                    }
                    _ => {}
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.view.visible {
            self.pill_areas.clear();
            return DrawStep::done();
        }
        self.pill_areas.clear();
        if self.segmented && !self.pills.is_empty() {
            let peek = cx.peek_walk_turtle(walk);
            if peek.size.x > 1.0 && peek.size.y > 1.0 {
                for &anchor in &self.pills {
                    let r = anchor.rect(peek);
                    if r.size.x > 1.0 {
                        self.draw_pill.draw_vars.area = Area::Empty;
                        self.draw_pill.draw_abs(cx, r);
                        self.pill_areas.push(self.draw_pill.area());
                    }
                }
            }
        }
        while self.view.draw_walk(cx, scope, walk).is_step() {}
        let rect = self.view.area().rect(cx);
        let overflowing = self
            .view
            .scroll_extent()
            .is_some_and(|e| e.max().x > 1.0 || e.pos.x > 0.5);
        if self.segmented && rect.size.x > 1.0 && rect.size.y > 1.0 {
            let (new_pills, rule_changed) = self.compute_pills(cx.cx, rect, overflowing);
            let pills_changed = new_pills.len() != self.pills.len()
                || new_pills
                    .iter()
                    .zip(self.pills.iter())
                    .any(|(a, b)| !a.approx_eq(*b));
            if pills_changed || rule_changed || self.overflowing != overflowing {
                self.pills = new_pills;
                self.overflowing = overflowing;
                self.view.redraw(cx);
            }
        } else {
            self.overflowing = overflowing;
        }
        if self.mask && (!self.segmented || self.overflowing) {
            let pad = self.view.layout.padding;
            let h = rect.size.y.max(0.0);
            self.draw_mask.new_draw_call(cx);
            for (x, w, off_x) in [
                (rect.pos.x, pad.left, 0.0),
                (rect.pos.x + rect.size.x - pad.right, pad.right, (rect.size.x - pad.right).max(0.0)),
            ] {
                if w > 0.0 {
                    if self.segmented {
                        self.draw_mask.set_dyn_instance(cx.cx, live_id!(bar_offset_x), &[off_x as f32]);
                        self.draw_mask.set_dyn_instance(cx.cx, live_id!(bar_width), &[rect.size.x as f32]);
                    }
                    self.draw_mask.draw_abs(cx, Rect { pos: dvec2(x, rect.pos.y), size: dvec2(w, h) });
                }
            }
        }
        DrawStep::done()
    }
}

#[derive(Script, Widget)]
pub struct FabSearch {
    #[deref]
    view: View,
    /// How open it is (0 the magnifier alone, 1 the whole field), and where it is going.
    #[rust]
    open: f64,
    #[rust]
    to: f64,
    #[rust]
    frame: NextFrame,
    #[rust]
    last: Option<f64>,
    #[rust]
    label_text: String,
    #[rust]
    focus_on_draw: bool,
    #[rust]
    glyph_open: Option<bool>,
}

impl ScriptHook for FabSearch {
    fn on_before_apply(&mut self, _vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        if apply.is_reload() {
            self.label_text.clear();
            self.glyph_open = None;
        }
    }
}

impl FabSearch {
    fn input(&self, cx: &Cx) -> TextInputRef {
        self.view.text_input(cx, ids!(row.input))
    }

    fn is_open(&self) -> bool {
        self.open > 0.0 || self.to > 0.5
    }

    fn open_search(&mut self, cx: &mut Cx) {
        self.go(cx, 1.0);
        let input = self.input(cx);
        input.set_visible(cx, true);
        // On the first press the field has never drawn and has no focus area yet.
        self.focus_on_draw = !input.area().is_valid(cx);
        if !self.focus_on_draw {
            input.set_key_focus(cx);
        }
        self.view.redraw(cx);
    }

    /// Opens the search field, gives it keyboard focus, and selects any existing query so the user
    /// can immediately type or replace the filter (triggered by Cmd/Ctrl+F on a focused tab).
    pub fn focus_search(&mut self, cx: &mut Cx) {
        self.open_search(cx);
        let input = self.input(cx);
        if input.area().is_valid(cx) && !input.text().is_empty() {
            if let Some(mut field) = input.borrow_mut() {
                field.select_all(cx);
            }
        }
    }

    /// Whether a typed filter is currently waiting for its field to finish taking focus.
    pub(crate) fn is_taking_focus(&self, cx: &Cx) -> bool {
        let input = self.input(cx);
        self.focus_on_draw || (input.area().is_valid(cx) && cx.keyboard.next_key_focus() == input.area())
    }

    /// Opens the search field, puts `text` into it (appending if focus is still settling from a
    /// preceding character, otherwise starting a fresh query), places the caret at the end, and
    /// notifies listeners.
    pub fn type_into(&mut self, cx: &mut Cx, text: &str) {
        let input = self.input(cx);
        let next = if self.is_taking_focus(cx) {
            format!("{}{text}", input.text())
        } else {
            text.to_owned()
        };
        self.open_search(cx);
        input.set_text(cx, &next);
        input.set_cursor(
            cx,
            makepad_widgets_core::makepad_draw::text::selection::Cursor {
                index: next.len(),
                prefer_next_row: false,
            },
            false,
        );
        cx.widget_action(input.widget_uid(), TextInputAction::Changed(next));
    }

    fn go(&mut self, cx: &mut Cx, to: f64) {
        if self.to != to {
            self.to = to;
            self.last = None;
            self.frame = cx.new_next_frame();
        }
    }
}

impl Widget for FabSearch {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        use a11y_tree::{Actions, Role, States};
        makepad_platform::a11y::set_string(&mut node.name, if self.label_text.is_empty() { "Search" } else { &self.label_text });
        if self.is_open() {
            node.role = Role::Group;
            node.states = States::empty();
            node.actions = Actions::empty();
        } else {
            node.role = Role::Button;
            node.states = States::FOCUSABLE;
            node.actions = Actions::PRESS | Actions::FOCUS;
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, _scope: &mut Scope) -> a11y_tree::ActionResult {
        if !self.is_open() && request.action == a11y_tree::Actions::PRESS {
            self.open_search(cx);
            return a11y_tree::ActionResult::Handled;
        }
        a11y_tree::ActionResult::Unhandled
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::NextFrame(ne) = event {
            if ne.set.contains(&self.frame) {
                let dt = self.last.map_or(1.0 / 60.0, |t| (ne.time - t).clamp(0.0, 0.05));
                self.last = Some(ne.time);
                let step = dt / SEARCH_OPEN_S;
                self.open = if self.to > self.open { (self.open + step).min(self.to) } else { (self.open - step).max(self.to) };
                if self.open != self.to {
                    self.frame = cx.new_next_frame();
                }
                self.view.redraw(cx);
            }
        }
        // open, a press anywhere outside it lets its field go of the keyboard (unless what was
        // pressed took it already) and, the field empty, closes it; with words in it, it stays
        // open, so a filter in force always shows
        if let Event::MouseDown(e) = event {
            let area = self.view.area();
            if self.to > 0.5 && area.is_valid(cx) && !area.rect(cx).contains(e.abs) {
                let input = self.input(cx);
                if cx.has_key_focus(input.area()) {
                    cx.set_key_focus(Area::Empty);
                }
                if input.text().trim().is_empty() {
                    self.go(cx, 0.0);
                }
            }
        }
        // at rest, a press anywhere on it opens it and gives its field the keyboard
        if self.to < 0.5 {
            match event.hits(cx, self.view.area()) {
                Hit::FingerHoverIn(_) | Hit::FingerHoverOver(_) => cx.set_cursor(MouseCursor::Hand),
                Hit::FingerDown(fe) if fe.is_primary_hit() => {
                    self.open_search(cx);
                    return;
                }
                _ => {}
            }
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            let input = self.input(cx);
            if input.escaped(actions) {
                input.set_text(cx, "");
                cx.widget_action(input.widget_uid(), TextInputAction::Changed(String::new()));
                if cx.has_key_focus(input.area()) {
                    cx.set_key_focus(Area::Empty);
                }
                self.go(cx, 0.0);
            } else if input.key_focus_lost(actions) && input.text().trim().is_empty() {
                self.go(cx, 0.0);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let input = self.input(cx);
        if self.label_text.is_empty() {
            if let Some(field) = input.borrow() {
                let mut node = a11y_tree::Node::default();
                makepad_widgets_core::semantics::apply_overrides(&*field, None, cx, &mut node);
                self.label_text = node.name;
                if self.label_text.is_empty() {
                    self.label_text.push_str(field.empty_text());
                }
            }
            if self.label_text.is_empty() {
                self.label_text.push_str("Search");
            }
        }
        // a search with words in it (set from outside, or kept) shows open
        if self.to < 0.5 && !input.text().is_empty() {
            self.to = 1.0;
            self.open = 1.0;
        }
        let full = cx.peek_walk_turtle(walk).size.x.max(0.0);
        // at rest it is square: its height wide
        let rest = SEARCH_REST.min(full);
        let eased = 1.0 - (1.0 - self.open).powi(3);
        let width = rest + (full - rest) * eased;
        let open = self.is_open();
        if input.visible() != open {
            input.set_visible(cx, open);
        }
        if self.glyph_open != Some(open) {
            self.glyph_open = Some(open);
            let mut glyph = self.view.widget(cx, ids!(row.glyph_slot.glyph));
            script_apply_eval!(cx, glyph, {
                draw_icon +: { color: if #(open) { mod.fab.color_text_input_dim } else { mod.fab.color_text_muted } }
            });
        }
        let mut walk = walk;
        walk.margin.left += full - width;
        walk.width = Size::Fixed(width);
        let step = self.view.draw_walk(cx, scope, walk);
        if self.focus_on_draw && !step.is_step() {
            self.focus_on_draw = false;
            if self.to > 0.5 {
                let len = input.text().len();
                input.set_cursor(
                    cx,
                    makepad_widgets_core::makepad_draw::text::selection::Cursor {
                        index: len,
                        prefer_next_row: false,
                    },
                    false,
                );
                input.set_key_focus(cx);
            }
        }
        step
    }
}

/// A search at rest: its magnifier's square, the toolbar field's height.
pub(crate) const SEARCH_REST: f64 = 28.0;

#[cfg(test)]
#[test]
fn fab_search_closed_is_named_button_and_press_opens_text_field() {
    use makepad_widgets_core::makepad_draw::cx_draw::CxDraw;
    use a11y_tree::{ActionArg, ActionRequest, ActionResult, Actions, Node, NodeId, Role, States};

    let mut cx = Cx::new(Box::new(|_, _| {}));
    let fields = cx.with_vm(|vm| {
        makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[makepad_widgets_fab::fab_mod]);
        crate::theme::script_mod(vm);
        crate::ui::script_mod_kit(vm);
        let labelled = vm.eval(script! { mod.widgets.FabSearch{row +: {input +: {empty_text: "Filter" a11y: {label: "Search plates"}}}} });
        let placeholder = vm.eval(script! { mod.widgets.FabSearch{row +: {input +: {empty_text: "Filter"}}} });
        let unnamed = vm.eval(script! { mod.widgets.FabSearch{row +: {input +: {empty_text: ""}}} });
        [labelled, placeholder, unnamed].map(|value| WidgetRef::script_from_value(vm, value))
    });
    let pass = DrawPass::new(&mut cx);
    let mut list = DrawList2d::new(&mut cx);
    let size = dvec2(160.0, 40.0);
    pass.set_size(&mut cx, size);
    let mut draw = |cx: &mut Cx, field: &WidgetRef| {
        let event = DrawEvent::default();
        let mut drawing = CxDraw::new(cx, &event);
        let mut frame = Cx2d::new(&mut drawing);
        frame.begin_pass(&pass, None);
        list.begin_always(&mut frame);
        frame.begin_root_turtle(size, Layout::flow_overlay());
        field.draw_all(&mut frame, &mut Scope::empty());
        frame.end_pass_sized_turtle();
        list.end(&mut frame);
        frame.end_pass(&pass);
    };
    for (field, name) in fields.iter().zip(["Search plates", "Filter", "Search"]) {
        draw(&mut cx, field);
        let input = field.text_input(&cx, ids!(row.input));
        let mut node = Node::default();
        field.borrow::<FabSearch>().unwrap().semantics(&cx, &mut node);
        assert_eq!((node.role, node.name.as_str()), (Role::Button, name));
        assert_eq!(node.states, States::FOCUSABLE);
        assert!(node.actions.contains(Actions::PRESS));
        assert!(!input.visible());
        let press = ActionRequest { req: 1, node: NodeId::NONE, action: Actions::PRESS, arg: ActionArg::None };
        assert_eq!(field.borrow_mut::<FabSearch>().unwrap().handle_action(&mut cx, &press, &mut Scope::empty()), ActionResult::Handled);
        assert!(field.borrow::<FabSearch>().unwrap().is_open() && input.visible());
        draw(&mut cx, field);
        assert!(input.visible(), "the first frame after the press shows the field");
        field.borrow::<FabSearch>().unwrap().semantics(&cx, &mut node);
        assert_eq!((node.role, node.actions, node.states), (Role::Group, Actions::empty(), States::empty()));
        input.borrow().unwrap().semantics(&cx, &mut node);
        assert_eq!(node.role, Role::TextField);
        field.icon(&cx, ids!(row.glyph_slot.glyph)).borrow().unwrap().semantics(&cx, &mut node);
        assert_eq!(node.role, Role::Image);
    }
}

#[cfg(test)]
#[test]
fn fab_inputs_use_fab_control_corner_radius() {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    let (fab_r, radii) = cx.with_vm(|vm| {
        makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[makepad_widgets_fab::fab_mod]);
        crate::theme::script_mod(vm);
        crate::ui::script_mod_kit(vm);
        let fab_r = vm.eval(script! { mod.fab.radius }).as_f64().unwrap();
        let names_and_vals = [
            ("ValueInput", vm.eval(script! { mod.widgets.ValueInput.draw_bg.radius })),
            ("FabInput", vm.eval(script! { mod.widgets.FabInput.draw_bg.border_radius })),
            ("FabSearch", vm.eval(script! { mod.widgets.FabSearch.row.input.draw_bg.border_radius })),
            ("PropTextInput", vm.eval(script! { mod.widgets.PropTextInput.draw_bg.border_radius })),
            ("PropDropDown", vm.eval(script! { mod.widgets.PropDropDown.draw_bg.border_radius })),
            ("PropChoice.pick", vm.eval(script! { mod.widgets.PropChoice.pick.draw_bg.border_radius })),
            ("PropChoice.seg", vm.eval(script! { mod.widgets.PropChoice.seg.draw_bg.radius })),
            ("PropDropDownRow", vm.eval(script! { mod.widgets.PropDropDownRow.value.pick.draw_bg.border_radius })),
            ("PropSegmented", vm.eval(script! { mod.widgets.PropSegmented.draw_bg.radius })),
            ("PropSegmentedRow.pick", vm.eval(script! { mod.widgets.PropSegmentedRow.value.choice.pick.draw_bg.border_radius })),
            ("PropSegmentedRow.seg", vm.eval(script! { mod.widgets.PropSegmentedRow.value.choice.seg.draw_bg.radius })),
            ("FabCheckBox", vm.eval(script! { mod.widgets.FabCheckBox.draw_bg.border_radius })),
            ("PropCheckBox", vm.eval(script! { mod.widgets.PropCheckBox.draw_bg.border_radius })),
            ("FabActionButton", vm.eval(script! { mod.widgets.FabActionButton.draw_bg.border_radius })),
        ];
        let mut out = Vec::new();
        for (name, v) in names_and_vals {
            let r = v.as_f64().or_else(|| {
                let obj = v.as_object()?;
                vm.bx.heap.proto(obj).as_f64()
            });
            out.push((name, r, format!("{v:?}")));
        }
        // Instantiate ValueInput to confirm its shader + script properties apply cleanly.
        let vi = vm.eval(script! { mod.widgets.ValueInput{label: "Height"} });
        let vi_ref = WidgetRef::script_from_value(vm, vi);
        assert!(!vi_ref.is_empty());
        (fab_r, out)
    });
    assert!(fab_r > 2.0, "expected fab.radius (~2.5), got {fab_r}");
    for (name, val, raw) in radii {
        let r = val.unwrap_or_else(|| panic!("{name} corner radius did not resolve to f64 (raw: {raw})"));
        assert!((r - fab_r).abs() < 1e-6, "{name} corner radius {r} != fab.radius {fab_r}");
    }
}

#[cfg(test)]
#[test]
fn mode_tabs_use_blue_pill_and_sub_options_use_blue_label_without_pill() {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.with_vm(|vm| {
        makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[makepad_widgets_fab::fab_mod]);
        crate::theme::script_mod(vm);
        crate::ui::script_mod_kit(vm);
        let unwrap_vec4 = |vm: &mut ScriptVm, v: ScriptValue| -> Vec4f {
            let v = if let Some(obj) = v.as_object() {
                let p = vm.bx.heap.proto(obj);
                if p.is_nil() { v } else { p }
            } else {
                v
            };
            Vec4f::script_from_value(vm, v)
        };
        let close = |a: Vec4f, b: Vec4f| {
            (a.x - b.x).abs() < 1e-4
                && (a.y - b.y).abs() < 1e-4
                && (a.z - b.z).abs() < 1e-4
                && (a.w - b.w).abs() < 1e-4
        };
        let blue_v = vm.eval(script! { mod.fab.color_button_active });
        let on_accent_v = vm.eval(script! { mod.fab.color_text_on_accent });
        let blue = unwrap_vec4(vm, blue_v);
        let on_accent = unwrap_vec4(vm, on_accent_v);
        assert!(blue.w > 0.9 && blue.z > blue.x, "accent color should be opaque blue: {blue:?}");

        for (name, bg_v, txt_v) in [
            (
                "FabModeTab",
                vm.eval(script! { mod.widgets.FabModeTab.draw_bg.color_active }),
                vm.eval(script! { mod.widgets.FabModeTab.draw_text.color_active }),
            ),
            (
                "FabBranchTab",
                vm.eval(script! { mod.widgets.FabBranchTab.draw_bg.color_active }),
                vm.eval(script! { mod.widgets.FabBranchTab.draw_text.color_active }),
            ),
        ] {
            let bg = unwrap_vec4(vm, bg_v);
            let txt = unwrap_vec4(vm, txt_v);
            assert!(close(bg, blue), "{name} active bg should be blue pill: {bg:?} vs {blue:?}");
            assert!(close(txt, on_accent), "{name} active text should use on_accent ink: {txt:?}");
        }

        for (name, bg_v, txt_v) in [
            (
                "FabSubSegmentTab",
                vm.eval(script! { mod.widgets.FabSubSegmentTab.draw_bg.color_active }),
                vm.eval(script! { mod.widgets.FabSubSegmentTab.draw_text.color_active }),
            ),
            (
                "FabSubIconTab",
                vm.eval(script! { mod.widgets.FabSubIconTab.draw_bg.color_active }),
                vm.eval(script! { mod.widgets.FabSubIconTab.draw_text.color_active }),
            ),
        ] {
            let bg = unwrap_vec4(vm, bg_v);
            let txt = unwrap_vec4(vm, txt_v);
            assert!(bg.w.abs() < 1e-5, "{name} active bg must be transparent (no pill): {bg:?}");
            assert!(close(txt, blue), "{name} active text should be blue: {txt:?} vs {blue:?}");
        }
        let icon_v = vm.eval(script! { mod.widgets.FabSubIconTab.draw_icon.color_active });
        let icon = unwrap_vec4(vm, icon_v);
        assert!(close(icon, blue), "FabSubIconTab active icon should be blue: {icon:?} vs {blue:?}");
    });
}
