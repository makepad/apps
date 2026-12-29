//! Fab's AI chat, floating over the 3D view ([`FabAiFloat`]): folded it is a pill at the view's
//! bottom centre with the composer's own buttons round what the chat is at; with the focus it unfolds smoothly into a card
//! with the conversation ([`FabAiPanel`]: `AiChatPanel`'s transcript and composer under Fab's own
//! toolbar), and a press anywhere else folds it back. The panel stays resident while folded, so
//! the conversation and a running turn go on. Its edges and corners drag it larger or smaller and
//! its bar moves it anywhere in the window; a double click on the bar puts it back ([`AiCard`]).
//!
//! [`crate::api::UiState::ai_open`] is the one truth of whether it is unfolded.

use crate::api::{AppState, ShellAction};
use crate::ui::ai_mentions::Mentions;
use crate::ui::popover::{dropdown_clicked, menu_picked, open_menu, MenuItem, MenuPlace};
use makepad_app_aichat::AiChatPanel;
use makepad_widgets_core::*;

/// Owner id for the AI model / provider selector popover menu.
const MODEL_MENU: LiveId = live_id!(fab_ai_model);
const MODEL_ROW_TAG: u64 = 0x6169_6d64_0000_0000;

fn model_row_id(index: usize) -> LiveId {
    LiveId(MODEL_ROW_TAG | index as u64)
}

fn model_row_index(id: LiveId) -> Option<usize> {
    if id.0 & !0xffff_ffff == MODEL_ROW_TAG {
        Some((id.0 & 0xffff_ffff) as usize)
    } else {
        None
    }
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabAiPanelBase = #(FabAiPanel::register_widget(vm))
    mod.widgets.FabAiPanel = set_type_default() do mod.widgets.FabAiPanelBase{
        width: Fill
        height: Fill
        flow: Down
        a11y: {role: "group" label: "AI chat"}

        editor_bar := View{
            width: Fill
            height: 36
            flow: Right
            align: Align{y: 0.5}
            spacing: 6
            padding: Inset{left: 14 right: 8 top: 4}
            status_dot := StatusDot{
                width: 9
                height: 9
                status: StatusKind.Success
            }
            model_tip := FabTip{ text: "AI model or provider"
                model_btn := mod.widgets.FabDropdownButton{
                    height: 24
                    tag: @fab_ai_model
                    owner: @fab_ai_model
                    a11y: {label: "AI model"}
                    label +: { text: "Model" }
                }
            }
            Filler{}
            FabTip{ text: "Follow AI: bring up what the assistant edits"
                follow_ai := mod.widgets.FabSegmentTab{
                    height: 22
                    independent: true
                    padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                    text: "Follow"
                    a11y: {label: "Follow AI"}
                    draw_bg +: { color_active: fab.color_button_active }
                    draw_text +: {
                        color_active: fab.color_text_on_accent
                        text_style: theme.font_regular{font_size: fab.font_size_small}
                    }
                }
            }
            FabTip{ text: "New conversation (clears this one)"
                new_chat := mod.widgets.FabActionButton{
                    icon_walk: Walk{ width: 13 height: 13 }
                    a11y: {label: "New conversation"}
                    draw_icon +: {
                        svg: crate_resource("self://resources/icons/plus.svg")
                    }
                }
            }
            FabTip{ text: "Fold the chat (Esc, or a press outside it)"
                fold := mod.widgets.FabActionButton{
                    icon_walk: Walk{ width: 13 height: 13 }
                    a11y: {label: "Fold the AI chat"}
                    draw_icon +: {
                        svg: crate_resource("self://resources/icons/chevron_down.svg")
                    }
                }
            }
        }

        // Embed only the transcript + composer body of AiChatPanel; its own non-Fab header and
        // rule stay hidden because the bar above has their controls. The card is the ground.
        chat := AiChatPanel{
            width: Fill
            height: Fill
            draw_bg +: { color: vec4(0.0, 0.0, 0.0, 0.0) }
            header +: { visible: false }
            header_rule +: { visible: false }
            // (the list under it takes no room before the first line)
            empty_state +: { height: Fill{weight: 1000.0} padding: Inset{left: 12 right: 12 top: 8} }
            // (an answer is quieter than the person's own lines)
            transcript +: { AssistantRow +: { assistant_md +: {
                font_color: fab.color_text_dim
                draw_text +: { color: fab.color_text_dim }
            } } }
            // on the card itself, a rule between it and the conversation, in line with the words
            composer +: {
                margin: 0
                padding: Inset{left: 10 right: 8 top: 9 bottom: 8}
                draw_bg +: {
                    pixel: fn() {
                        let x = self.pos.x * self.rect_size.x
                        let line = (1.0 - step(1.0, self.pos.y * self.rect_size.y)) * step(14.0, x) * step(x, self.rect_size.x - 14.0)
                        return vec4(fab.color_border.xyz * fab.color_border.w, fab.color_border.w) * line
                    }
                }
                // The glyphs' cells touch, so the same room stands between any two of them and
                // before the words after them.
                composer_bar +: {
                    spacing: 0
                    margin: Inset{left: -3}
                    target_row +: {
                        spacing: 4
                        padding: Inset{left: 7 right: 7}
                        target_kind +: { padding: 0 }
                        target_label +: { padding: 0 }
                    }
                    annotate_on_tip +: { annotate_on_button +: { draw_bg +: {
                        accent: #(crate::tools::annotate::COLOR)
                        ink_on: #x000000
                    } } }
                    send_tip +: { send_button +: { draw_bg +: {
                        // a paper plane, drawn as the other glyphs are
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(1., 1., self.rect_size.x - 2., self.rect_size.y - 2., self.border_radius)
                            sdf.fill(vec4(self.face_hover.xyz, self.face_hover.w * max(self.hover, self.down) * (1.0 - self.disabled)))
                            let mid = self.rect_size * 0.5
                            let ink = mix(mix(self.accent, mix(self.accent, #xFFFFFFFF, 0.2), self.hover), self.ink, self.disabled)
                            sdf.move_to(mid.x - 5.5, mid.y - 5.5)
                            sdf.line_to(mid.x + 6.5, mid.y)
                            sdf.line_to(mid.x - 5.5, mid.y + 5.5)
                            sdf.line_to(mid.x - 3.5, mid.y)
                            sdf.close_path()
                            sdf.stroke(ink, 1.2)
                            sdf.move_to(mid.x - 3.5, mid.y)
                            sdf.line_to(mid.x + 1.0, mid.y)
                            sdf.stroke(ink, 1.2)
                            return sdf.result
                        }
                    } } }
                    stop_tip +: { stop_button +: { draw_bg +: {
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(1., 1., self.rect_size.x - 2., self.rect_size.y - 2., self.border_radius)
                            sdf.fill(vec4(self.face_hover.xyz, self.face_hover.w * max(self.hover, self.down)))
                            let mid = self.rect_size * 0.5
                            sdf.box(mid.x - 4.5, mid.y - 4.5, 9., 9., 1.)
                            sdf.fill(mix(self.ink, self.ink_hover, self.hover))
                            return sdf.result
                        }
                    } } }
                }
                input +: {
                    // a mark's mention (`ai_mentions`): a pill in the marker's own colour
                    draw_match +: {
                        color: #(crate::tools::annotate::COLOR)
                        wash: 1.0
                        // (a little wider than its words)
                        vertex: fn() {
                            return self.clip_and_transform_vertex(self.rect_pos - vec2(1.5, 0.0), self.rect_size + vec2(3.0, 0.0))
                        }
                        pixel: fn() {
                            let size = self.rect_size + vec2(3.0, 0.0)
                            let sdf = Sdf2d.viewport(self.pos * size)
                            sdf.box(0.0, 0.5, size.x, size.y - 1.0, 4.0)
                            sdf.fill(vec4(self.color.xyz, self.color.w * self.wash))
                            return sdf.result
                        }
                    }
                    draw_text +: {
                        color_empty: fab.color_text_input_placeholder
                        color_empty_hover: fab.color_text_input_placeholder
                        color_empty_focus: fab.color_text_input_placeholder
                    }
                }
            }
        }
    }

    mod.widgets.FabAiFloatBase = #(FabAiFloat::register_widget(vm))
    mod.widgets.FabAiFloat = set_type_default() do mod.widgets.FabAiFloatBase{
        width: Fill
        height: Fill
        draw_card: mod.draw.FabFloatBg{}
        // over the conversation while the card unfolds: it fades in rather than pops
        draw_cover: mod.draw.DrawQuad{
            fade: instance(1.0)
            radius: uniform(fab.radius_lg)
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, self.radius)
                sdf.fill(vec4(fab.color_float.xyz, fab.color_float.w * self.fade))
                return sdf.result
            }
        }
        // over the unfolded card and GRIP_OUT past it: its bar's grip, and the edges under the
        // pointer (left, top, right, bottom) lit
        draw_grip: mod.draw.DrawQuad{
            lit: instance(vec4(0.0, 0.0, 0.0, 0.0))
            hold: instance(0.0)
            show: instance(1.0)
            out: uniform(#(GRIP_OUT))
            radius: uniform(fab.radius_lg)
            pixel: fn() {
                let p = self.pos * self.rect_size
                let near = self.out + self.radius + 2.0
                let edge = max(
                    max(self.lit.x * step(p.x, near), self.lit.z * step(self.rect_size.x - near, p.x)),
                    max(self.lit.y * step(p.y, near), self.lit.w * step(self.rect_size.y - near, p.y))
                )
                let sdf = Sdf2d.viewport(p)
                sdf.box(self.out + 0.5, self.out + 0.5, self.rect_size.x - 2.0 * self.out - 1.0, self.rect_size.y - 2.0 * self.out - 1.0, self.radius)
                sdf.stroke(vec4(fab.color_accent.xyz, edge), 1.0)
                sdf.box(self.rect_size.x * 0.5 - 14.0, self.out + 5.0, 28.0, 3.0, 1.5)
                sdf.fill(vec4(fab.color_text_dim.xyz, fab.color_text_dim.w * mix(0.5, 1.0, self.hold)))
                return sdf.result * self.show
            }
        }
        // Folded: what the chat is at, or the invitation to write. The composer's own buttons
        // are drawn at its ends (`FabAiFloat::draw_pill`).
        pill := View{
            width: Fill
            height: Fill
            flow: Overlay
            ask := mod.widgets.FabFlatButton{
                width: Fill
                height: Fill
                text: ""
                a11y: {label: "Ask the AI"}
                draw_bg +: { border_radius: fab.radius_lg }
            }
            row := View{
                width: Fill
                height: Fill
                flow: Right
                align: Align{y: 0.5}
                spacing: 8
                line := mod.widgets.FabLabelDim{ width: Fill text: "" max_lines: 1 text_overflow: TextOverflow.Ellipsis }
                dot := StatusDot{
                    visible: false
                    width: 9
                    height: 9
                    status: StatusKind.InProgress
                }
            }
        }
        panel := mod.widgets.FabAiPanel{}
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabAiPanel {
    #[deref]
    view: View,
    #[rust]
    model_shown: Option<String>,
    #[rust]
    status_shown: Option<StatusKind>,
    #[rust]
    follow_shown: Option<bool>,
}

impl FabAiPanel {
    /// The underlying `AiChatPanel` widget.
    pub fn chat(&self, cx: &Cx) -> WidgetRef {
        self.view.widget(cx, ids!(chat))
    }

    fn sync_toolbar(&mut self, cx: &mut Cx, follow_ai: bool) {
        let chat = self.view.widget(cx, ids!(chat));
        let (dot, active_label) = if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
            let dot = panel.status_kind();
            let (rows, active) = panel.provider_menu();
            let label = rows
                .get(active)
                .map(|(_, label, _)| label.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Model".to_string());
            (dot, label)
        } else {
            (StatusKind::Success, "Model".to_string())
        };
        if self.status_shown != Some(dot) {
            self.status_shown = Some(dot);
            self.view.widget(cx, ids!(editor_bar.status_dot)).set_text(cx, dot.name());
        }
        if self.model_shown.as_deref() != Some(active_label.as_str()) {
            self.model_shown = Some(active_label.clone());
            self.view.label(cx, ids!(editor_bar.model_btn.label)).set_text(cx, &active_label);
            if let Some(mut tip) = self.view.widget(cx, ids!(editor_bar.model_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                tip.text = format!("AI model: {active_label}");
            }
        }
        if self.follow_shown != Some(follow_ai) {
            self.follow_shown = Some(follow_ai);
            self.view.radio_button(cx, ids!(editor_bar.follow_ai)).set_active(cx, follow_ai, Animate::No);
        }
    }
}

impl Widget for FabAiPanel {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            if let Some(anchor) = dropdown_clicked(actions, MODEL_MENU) {
                let chat = self.view.widget(cx, ids!(chat));
                if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                    let (rows, active) = panel.provider_menu();
                    let items: Vec<MenuItem> = rows
                        .into_iter()
                        .enumerate()
                        .map(|(i, (_, label, unavailable))| {
                            MenuItem::new(model_row_id(i), &label)
                                .radio(i == active)
                                .enabled_if(unavailable.is_none())
                        })
                        .collect();
                    open_menu(cx, MODEL_MENU, items, anchor, MenuPlace::Below);
                };
            }
            if let Some(pick) = menu_picked(actions, MODEL_MENU) {
                if let Some(at) = model_row_index(pick) {
                    let chat = self.view.widget(cx, ids!(chat));
                    if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                        panel.select_provider_row(cx, at);
                    }
                    self.model_shown = None;
                    self.view.redraw(cx);
                }
            }
            if self.view.radio_button(cx, ids!(editor_bar.follow_ai)).clicked(actions) {
                let next = scope.data.get::<AppState>().is_none_or(|s| !s.ui.follow_ai);
                cx.action(ShellAction::FollowAi(next));
            }
            if self.view.button(cx, ids!(editor_bar.new_chat)).clicked(actions) {
                let chat = self.view.widget(cx, ids!(chat));
                if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                    panel.new_chat(cx);
                };
            }
            if self.view.button(cx, ids!(editor_bar.fold)).clicked(actions) {
                cx.action(ShellAction::ShowAi(false));
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let follow = scope.data.get::<AppState>().is_some_and(|s| s.ui.follow_ai);
        self.sync_toolbar(cx.cx, follow);
        self.view.draw_walk(cx, scope, walk)
    }
}

/// The folded pill, and the unfolded card at its largest.
const PILL: DVec2 = DVec2 { x: 320.0, y: 36.0 };
const CARD: DVec2 = DVec2 { x: 440.0, y: 420.0 };
/// The card keeps to this part of the view's height: the part it works on stays in sight.
const CARD_SHARE: f64 = 0.5;
const CARD_MIN_H: f64 = 220.0;
/// The unfolded card's height before the first line.
const CARD_EMPTY_H: f64 = 250.0;
/// Its gap from the view's bottom, where the person has not moved it.
const FOOT: f64 = 32.0;
/// Its gap from what sits at the view's sides, and the least from the view's top and bottom.
const GAP: f64 = 12.0;
/// The least gap from the window's edges, where the person put it.
const RIM: f64 = 4.0;
/// The smallest card its edges drag it to.
const CARD_LEAST: DVec2 = DVec2 { x: 320.0, y: 200.0 };
/// The bar at the card's top, which moves it.
const BAR_H: f64 = 36.0;
/// An edge is taken this far outside the card and this far inside it.
const GRIP_OUT: f64 = 4.0;
const GRIP_IN: f64 = 4.0;
/// A corner takes both its edges within this of it.
const GRIP_CORNER: f64 = 14.0;
/// The navigation gizmo's column at the view's left.
const NAV_W: f64 = 104.0;
/// The composer's glyph cells, and their gap from the pill's ends and its words.
const TOOL: f64 = 26.0;
const TOOL_GAP: f64 = 7.0;
/// Below this much unfolding the pill's own row shows; above, the conversation.
const PILL_UNTIL: f64 = 0.10;

/// An underdamped spring (~0.4% overshoot, settled in ~0.35 s), frame-rate independent by exact
/// closed-form steps. It turns round mid-flight without a jump.
#[derive(Default)]
struct FoldSpring {
    pos: f64,
    vel: f64,
    target: f64,
    active: bool,
    last_time: Option<f64>,
}

impl FoldSpring {
    const OMEGA: f64 = 21.0;
    const ZETA: f64 = 0.87;
    const POS_EPS: f64 = 1e-3;
    const VEL_EPS: f64 = 5e-3;

    fn set_target(&mut self, target: f64) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.last_time = None;
        self.active = true;
    }

    /// Advances by the time since the last step (at most 50 ms); true while it moves.
    fn step(&mut self, time: f64) -> bool {
        if !self.active {
            return false;
        }
        let dt = self.last_time.map_or(1.0 / 60.0, |t| (time - t).clamp(0.0, 0.05));
        self.last_time = Some(time);
        if dt <= 0.0 {
            return true;
        }
        let damp = Self::ZETA * Self::OMEGA;
        let wd = Self::OMEGA * (1.0 - Self::ZETA * Self::ZETA).sqrt();
        let a = self.pos - self.target;
        let b = (self.vel + damp * a) / wd;
        let decay = (-damp * dt).exp();
        let (s, c) = (wd * dt).sin_cos();
        let x = decay * (a * c + b * s);
        self.vel = decay * ((b * wd - a * damp) * c - (a * wd + b * damp) * s);
        self.pos = self.target + x;
        if x.abs() <= Self::POS_EPS && self.vel.abs() <= Self::VEL_EPS {
            *self = FoldSpring { pos: self.target, target: self.target, ..Default::default() };
        }
        self.active
    }
}

/// How the person sized and moved the chat: what they left alone follows the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AiCard {
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// How far from the view's bottom centre the person put it: anywhere in the window.
    pub shift: Option<DVec2>,
}

/// Where the chat may stand.
#[derive(Clone, Copy, Debug)]
struct Laid {
    /// The 3D view it sits over (the window where none shows).
    view: Rect,
    /// What stands at the view's sides: the chat keeps clear of it until the person moves it.
    left: f64,
    right: f64,
    /// The window under its caption, all of which a moved chat may use.
    window: Rect,
}

impl Laid {
    /// The room of a chat the person moved.
    fn free(&self) -> Rect {
        let size = self.window.size - dvec2(2.0 * RIM, 2.0 * RIM);
        Rect { pos: self.window.pos + dvec2(RIM, RIM), size: dvec2(size.x.max(1.0), size.y.max(1.0)) }
    }

    /// The bottom centre of the view, which a moved chat's place counts from.
    fn home(&self) -> DVec2 {
        self.view.pos + dvec2(self.view.size.x * 0.5, self.view.size.y - FOOT)
    }
}

/// The card's edges a drag holds; none of them: the bar, which moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Edges {
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
}

impl Edges {
    /// The edges at `abs` on or just round `card`.
    fn at(abs: DVec2, card: Rect) -> Option<Edges> {
        let (lo, hi) = (card.pos, card.pos + card.size);
        if abs.x < lo.x - GRIP_OUT || abs.x > hi.x + GRIP_OUT || abs.y < lo.y - GRIP_OUT || abs.y > hi.y + GRIP_OUT {
            return None;
        }
        let on = |reach: f64| Edges {
            left: abs.x < lo.x + reach,
            top: abs.y < lo.y + reach,
            right: abs.x > hi.x - reach,
            bottom: abs.y > hi.y - reach,
        };
        let edge = on(GRIP_IN);
        (edge != Edges::default()).then(|| {
            let corner = on(GRIP_CORNER);
            if (corner.left || corner.right) && (corner.top || corner.bottom) { corner } else { edge }
        })
    }

    fn cursor(self) -> MouseCursor {
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if (self.left && self.top) || (self.right && self.bottom) => MouseCursor::NwseResize,
            (true, true) => MouseCursor::NeswResize,
            (true, false) => MouseCursor::EwResize,
            (false, true) => MouseCursor::NsResize,
            (false, false) => MouseCursor::Grabbing,
        }
    }

    /// `card` dragged by `by` at these edges, inside `room` and no smaller than [`CARD_LEAST`].
    fn drag(self, card: Rect, by: DVec2, room: Rect) -> Rect {
        let (mut lo, mut hi) = (card.pos, card.pos + card.size);
        let end = room.pos + room.size;
        if self == Edges::default() {
            let to = lo + by;
            return Rect {
                pos: dvec2(to.x.min(end.x - card.size.x).max(room.pos.x), to.y.min(end.y - card.size.y).max(room.pos.y)),
                size: card.size,
            };
        }
        if self.left { lo.x = (lo.x + by.x).max(room.pos.x).min(hi.x - CARD_LEAST.x); }
        if self.right { hi.x = (hi.x + by.x).min(end.x).max(lo.x + CARD_LEAST.x); }
        if self.top { lo.y = (lo.y + by.y).max(room.pos.y).min(hi.y - CARD_LEAST.y); }
        if self.bottom { hi.y = (hi.y + by.y).min(end.y).max(lo.y + CARD_LEAST.y); }
        Rect { pos: lo, size: hi - lo }
    }
}

/// A drag under way: what it holds, where it began, and the card then.
#[derive(Clone, Copy, Debug)]
struct CardDrag {
    edges: Edges,
    from: DVec2,
    card: Rect,
}

/// What the folded pill says, and its dot (none at rest).
#[derive(Clone, Debug, PartialEq)]
struct PillLine {
    text: String,
    dot: Option<StatusKind>,
}

impl PillLine {
    /// From what the chat is at: a question to the person first, then a running turn, a reply
    /// they have not seen, their draft, and what the next line would be about (what they
    /// picked).
    fn of(waiting: bool, busy: bool, unseen: bool, draft: &str, about: &[String]) -> PillLine {
        let draft = draft.split_whitespace().collect::<Vec<_>>().join(" ");
        let (text, dot) = if waiting {
            ("The AI needs your answer".to_string(), Some(StatusKind::Pending))
        } else if busy {
            ("Working…".to_string(), Some(StatusKind::InProgress))
        } else if unseen {
            ("The AI has answered".to_string(), Some(StatusKind::Success))
        } else if !draft.is_empty() {
            (draft, None)
        } else {
            (match about {
                [] => "Ask the AI for a change…".to_string(),
                [one] => format!("Ask about {one}…"),
                [one, rest @ ..] => format!("Ask about {one} and {} more…", rest.len()),
            }, None)
        };
        PillLine { text, dot }
    }
}

/// The AI chat over the 3D view: a pill that unfolds into a card.
#[derive(Script, ScriptHook, Widget)]
pub struct FabAiFloat {
    #[deref]
    view: View,
    #[live]
    draw_card: DrawQuad,
    #[live]
    draw_cover: DrawQuad,
    #[live]
    draw_grip: DrawQuad,
    /// Its own list: what it draws stays in its order, over the dock.
    #[rust]
    list: Option<DrawList2d>,
    /// The whole room it may show in (the shell's), drawn or not.
    #[rust]
    room: Area,
    /// The dock, and the tab of the 3D view it sits over (none on screen: it shows unfolded
    /// alone, over the dock).
    #[rust]
    dock: Option<crate::ui::DockRef>,
    #[rust]
    over: Option<LiveId>,
    #[rust]
    spring: FoldSpring,
    /// 1 while there is a conversation to show, 0 before the first line: the card's height.
    #[rust]
    tall: FoldSpring,
    #[rust]
    next_frame: NextFrame,
    /// The card as last drawn, and whether the conversation was drawn in it.
    #[rust]
    card: Option<Rect>,
    #[rust]
    panel_drawn: bool,
    /// The room the card was last laid out in.
    #[rust]
    laid: Option<Laid>,
    #[rust]
    drag: Option<CardDrag>,
    /// The edges under the pointer, and whether it is on the bar.
    #[rust]
    lit: Edges,
    #[rust]
    on_bar: bool,
    /// The marks on the view, as the line being written says them.
    #[rust]
    mentions: Mentions,
    /// The composer takes the keyboard once it is drawn.
    #[rust]
    want_focus: bool,
    #[rust]
    pill_shown: Option<PillLine>,
    /// The composer's buttons as the pill last drew them (none while the card shows them).
    #[rust]
    tools: Vec<WidgetRef>,
    /// Whether the pill's buttons show a running turn, and a line that can go.
    #[rust]
    tools_say: Option<(bool, bool)>,
    /// Transcript entries when it was last unfolded.
    #[rust]
    seen: usize,
}

impl FabAiFloat {
    /// The `AiChatPanel` inside, resident whether it shows or not.
    pub fn chat(&self, cx: &Cx) -> WidgetRef {
        self.view.widget(cx, ids!(panel.chat))
    }

    /// The composer takes the keyboard, now or with the first draw that shows it.
    pub fn focus_input(&mut self, cx: &mut Cx) {
        self.want_focus = true;
        self.room.redraw(cx);
    }

    /// The dock, and the 3D view's tab on screen it sits over.
    pub(crate) fn set_over(&mut self, cx: &mut Cx, dock: crate::ui::DockRef, over: Option<LiveId>) {
        self.dock = Some(dock);
        if self.over != over {
            self.over = over;
            self.room.redraw(cx);
        }
    }

    /// The card as last drawn (the pill while folded).
    #[cfg(test)]
    pub(crate) fn card_rect(&self) -> Option<Rect> {
        self.card
    }

    /// The 3D view's rect on screen.
    fn over_rect(&self, cx: &Cx) -> Option<Rect> {
        let body = self.dock.as_ref()?.item(self.over?);
        let rect = body.area().rect(cx);
        (rect.size.x >= 1.0 && rect.size.y >= 1.0).then_some(rect)
    }

    /// The right edge of the slice playback card at the 3D view's lower left, while it shows.
    fn slice_card_right(&self, cx: &Cx) -> Option<f64> {
        let body = self.dock.as_ref()?.item(self.over?);
        if !body.view(cx, ids!(slice_ui)).visible() {
            return None;
        }
        let rect = body.view(cx, ids!(slice_ui.bottom.bar_row.bar)).area().rect(cx);
        (rect.size.x >= 1.0).then_some(rect.pos.x + rect.size.x)
    }

    fn sync_open(&mut self, cx: &mut Cx, open: bool) {
        let target = if open { 1.0 } else { 0.0 };
        if self.spring.target == target {
            return;
        }
        self.spring.set_target(target);
        self.next_frame = cx.new_next_frame();
        if !open {
            self.want_focus = false;
            // the keys go back to the view: a folded chat takes none
            if cx.has_key_focus(self.view.widget(cx, ids!(panel.chat.input)).area()) {
                cx.set_key_focus(Area::Empty);
            }
        }
        self.room.redraw(cx);
    }

    /// The card grows for the conversation's first line, and shrinks for a new one.
    fn sync_tall(&mut self, cx: &mut Cx) {
        let talked = self.chat(cx).borrow::<AiChatPanel>().is_some_and(|chat| chat.state().is_some_and(|s| !s.entries.is_empty()));
        let target = if talked { 1.0 } else { 0.0 };
        if self.tall.target == target {
            return;
        }
        if self.spring.pos > 0.0 {
            self.tall.set_target(target);
            self.next_frame = cx.new_next_frame();
        } else {
            self.tall = FoldSpring { pos: target, target, ..Default::default() };
        }
        self.room.redraw(cx);
    }

    /// The composer's buttons that show now: those before its words, and those after them.
    fn composer_tools(&self, cx: &Cx) -> [Vec<WidgetRef>; 2] {
        let (mut sides, mut after) = ([Vec::new(), Vec::new()], 0);
        self.view.widget(cx, ids!(panel.chat.composer.composer_bar)).children(&mut |id, child| {
            if id == live_id!(target_row) || id == live_id!(bar_gap) {
                after = 1;
            } else if child.visible() {
                sides[after].push(child);
            }
        });
        sides
    }

    /// Folded, the chat does not draw: Send and Stop follow the turn and the draft from here.
    fn sync_tools(&mut self, cx: &mut Cx) {
        if self.spring.pos > PILL_UNTIL {
            self.tools_say = None;
            return;
        }
        let busy = self.chat(cx).borrow::<AiChatPanel>().is_some_and(|chat| chat.state().is_some_and(|s| s.status.is_busy()));
        let some = self.view.view(cx, ids!(panel.chat.composer.attach_row)).visible()
            || !self.view.widget(cx, ids!(panel.chat.input)).text().trim().is_empty();
        if self.tools_say != Some((busy, some)) {
            self.tools_say = Some((busy, some));
            let send = self.view.widget(cx, ids!(panel.chat.send_button));
            send.set_visible(cx, !busy);
            send.set_disabled(cx, !some);
            self.view.widget(cx, ids!(panel.chat.stop_button)).set_visible(cx, busy);
            self.room.redraw(cx);
        }
        let shown = self.composer_tools(cx);
        if !shown.iter().flatten().map(|w| w.widget_uid()).eq(self.tools.iter().map(|w| w.widget_uid())) {
            self.room.redraw(cx);
        }
    }

    /// The pill in `card`: its words between the composer's buttons, which stand as in the card.
    fn draw_pill(&mut self, cx: &mut Cx2d, scope: &mut Scope, card: Rect) {
        let [before, after] = self.composer_tools(cx);
        let room = |tools: &[WidgetRef]| TOOL_GAP * 2.0 + TOOL * tools.len() as f64;
        if let Some(mut row) = self.view.view(cx, ids!(pill.row)).borrow_mut() {
            row.layout.padding.left = room(&before) as _;
            row.layout.padding.right = room(&after) as _;
        }
        let pill = self.view.widget(cx, ids!(pill));
        pill.draw_walk_all(cx, scope, Walk::abs_rect(card));
        let y = card.pos.y + (card.size.y - TOOL) * 0.5;
        let ends = [card.pos.x + TOOL_GAP, card.pos.x + card.size.x - TOOL_GAP - TOOL * after.len() as f64];
        for (tools, x) in [&before, &after].into_iter().zip(ends) {
            for (i, tool) in tools.iter().enumerate() {
                let at = Rect { pos: dvec2(x + TOOL * i as f64, y), size: dvec2(TOOL, TOOL) };
                tool.draw_walk_all(cx, scope, Walk::abs_rect(at));
            }
        }
        self.tools = before.into_iter().chain(after).collect();
    }

    fn pill_line(&mut self, cx: &Cx, waiting: bool) -> PillLine {
        let chat = self.chat(cx);
        let Some(chat) = chat.borrow::<AiChatPanel>() else { return PillLine::of(waiting, false, false, "", &[]) };
        let draft = self.view.widget(cx, ids!(panel.chat.input)).text();
        let Some(state) = chat.state() else { return PillLine::of(waiting, false, false, &draft, &[]) };
        // (a transcript cleared or restored since is not news)
        let entries = state.entries.len();
        if self.spring.target > 0.5 || entries < self.seen || self.pill_shown.is_none() {
            self.seen = entries;
        }
        let about: Vec<String> = state.target.iter().flat_map(|t| &t.attachments).map(|a| a.label.clone()).collect();
        PillLine::of(waiting, state.status.is_busy(), entries > self.seen, &draft, &about)
    }

    fn sync_pill(&mut self, cx: &mut Cx, waiting: bool) {
        let line = self.pill_line(cx, waiting);
        if self.pill_shown.as_ref() == Some(&line) {
            return;
        }
        self.view.label(cx, ids!(pill.row.line)).set_text(cx, &line.text);
        let dot = self.view.widget(cx, ids!(pill.row.dot));
        dot.set_visible(cx, line.dot.is_some());
        if let Some(kind) = line.dot {
            dot.set_text(cx, kind.name());
        }
        self.pill_shown = Some(line);
        self.room.redraw(cx);
    }

    fn light(&mut self, cx: &mut Cx, lit: Edges, on_bar: bool) {
        if (self.lit, self.on_bar) != (lit, on_bar) {
            (self.lit, self.on_bar) = (lit, on_bar);
            self.room.redraw(cx);
        }
    }

    /// A press, drag or hover at the unfolded card's edges or on its bar.
    fn drag_hit(&mut self, cx: &mut Cx, hit: Hit, state: &mut AppState) {
        let Some(card) = self.card else { return };
        let on_bar = |abs: DVec2| card.contains(abs) && abs.y < card.pos.y + BAR_H;
        match hit {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) if self.drag.is_none() => {
                let edges = Edges::at(e.abs, card);
                let bar = edges.is_none() && on_bar(e.abs);
                cx.set_cursor(match edges {
                    Some(edges) => edges.cursor(),
                    None if bar => MouseCursor::Grab,
                    None => MouseCursor::Default,
                });
                self.light(cx, edges.unwrap_or_default(), bar);
            }
            Hit::FingerHoverOut(_) if self.drag.is_none() => self.light(cx, Edges::default(), false),
            Hit::FingerDown(e) if e.device.is_primary_hit() => {
                let edges = Edges::at(e.abs, card);
                if edges.is_none() && !on_bar(e.abs) {
                    return;
                }
                let edges = edges.unwrap_or_default();
                if e.tap_count == 2 && edges == Edges::default() {
                    state.ui.ai_card = AiCard::default();
                    crate::view_prefs::save_ai_card(state.ui.ai_card);
                    self.room.redraw(cx);
                    return;
                }
                cx.set_cursor(edges.cursor());
                self.drag = Some(CardDrag { edges, from: e.abs, card });
                self.light(cx, edges, edges == Edges::default());
            }
            Hit::FingerMove(e) => {
                let (Some(drag), Some(laid)) = (self.drag, self.laid) else { return };
                cx.set_cursor(drag.edges.cursor());
                if e.abs != drag.from {
                    state.ui.ai_card = Self::dragged(state.ui.ai_card, drag, e.abs - drag.from, laid);
                    self.room.redraw(cx);
                }
            }
            Hit::FingerUp(_) => {
                if self.drag.take().is_some() {
                    crate::view_prefs::save_ai_card(state.ui.ai_card);
                }
                self.light(cx, Edges::default(), false);
            }
            _ => {}
        }
    }

    /// `was` with the card where `drag` by `by` puts it.
    fn dragged(was: AiCard, drag: CardDrag, by: DVec2, laid: Laid) -> AiCard {
        let Edges { left: l, right: r, top: t, bottom: b } = drag.edges;
        let to = drag.edges.drag(drag.card, by, laid.free());
        AiCard {
            width: if l || r { Some(to.size.x) } else { was.width },
            height: if t || b { Some(to.size.y) } else { was.height },
            shift: Some(to.pos + dvec2(to.size.x * 0.5, to.size.y) - laid.home()),
        }
    }

    /// The card at `pos` of its unfolding: where the person put it, or at the bottom centre of the
    /// view, clear of what sits at the view's sides where it has the room.
    fn card_at(pos: f64, tall: f64, laid: Laid, own: AiCard) -> Rect {
        let Laid { view, left, right, .. } = laid;
        let full = Self::full_size(tall, laid, own);
        let pill = dvec2(PILL.x.min(full.x), PILL.y);
        let size = pill + (full - pill) * pos.max(0.0);
        // (one foot folded and unfolded: where the whole card has its room)
        if let Some(shift) = own.shift {
            let free = laid.free();
            let (lo, hi) = (free.pos + dvec2(full.x * 0.5, full.y), free.pos + free.size - dvec2(full.x * 0.5, 0.0));
            let foot = laid.home() + shift;
            let foot = dvec2(foot.x.min(hi.x).max(lo.x), foot.y.min(hi.y).max(lo.y));
            return Rect { pos: foot - dvec2(size.x * 0.5, size.y), size };
        }
        let (lo, hi) = (view.pos.x + left, view.pos.x + view.size.x - right);
        // (short of room, what stands at the left keeps clear: a side bar ends above the card's foot)
        let last = view.pos.x + view.size.x - size.x - 4.0;
        let x = (view.pos.x + (view.size.x - size.x) * 0.5).min(hi - size.x).max(lo).min(last).max(view.pos.x + 4.0);
        let end = view.pos.y + view.size.y;
        let foot = (end - FOOT).max(view.pos.y + GAP + full.y).min(end - GAP);
        Rect { pos: dvec2(x, foot - size.y), size }
    }

    /// The unfolded card's size: the person's, or `tall` (0 to 1) of the way to a conversation's.
    fn full_size(tall: f64, laid: Laid, own: AiCard) -> DVec2 {
        let Laid { view, left, right, .. } = laid;
        let most = CARD.y.min((view.size.y * CARD_SHARE).max(CARD_MIN_H));
        let least = CARD_EMPTY_H.min(most);
        let room = if own.shift.is_some() {
            laid.free().size
        } else {
            dvec2((view.size.x - left - right).max(PILL.x).min((view.size.x - 8.0).max(1.0)), (view.size.y - 2.0 * GAP).max(PILL.y))
        };
        dvec2(
            own.width.unwrap_or(CARD.x).max(CARD_LEAST.x).min(room.x),
            own.height.map_or(least + (most - least) * tall.max(0.0), |h| h.max(CARD_LEAST.y)).min(room.y),
        )
    }
}

impl Widget for FabAiFloat {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let (open, marking, waiting) = scope.data.get::<AppState>().map_or((false, false, false), |s| (s.ui.ai_open, s.ui.marker, s.ui.ai_waiting));
        self.sync_open(cx, open);
        if let Event::NextFrame(ne) = event {
            if ne.set.contains(&self.next_frame) {
                self.next_frame = NextFrame::default();
                let folding = self.spring.step(ne.time);
                if self.tall.step(ne.time) || folding {
                    self.next_frame = cx.new_next_frame();
                }
                self.room.redraw(cx);
            }
        }
        // A press on the work around it folds it: not one another layer took (a menu, a dialog),
        // not the window's caption, and not the marker's strokes on the view, which are for the chat.
        if open && !marking {
            let press = match event {
                Event::MouseDown(e) if e.handled.get().is_empty() => Some(e.abs),
                Event::TouchUpdate(e) => e.touches.iter()
                    .find(|t| t.state == makepad_widgets_core::event::TouchState::Start && t.handled.get().is_empty())
                    .map(|t| t.abs),
                _ => None,
            };
            if press.is_some_and(|abs| self.room.rect(cx).contains(abs)
                && !self.card.is_some_and(|c| c.contains(abs) || Edges::at(abs, c).is_some())) {
                cx.action(ShellAction::ShowAi(false));
            }
        }
        // Its edges come before what it holds: a scroll bar ends right at one.
        let grips = open && self.panel_drawn;
        if grips || self.drag.is_some() {
            if let (Some(card), Some(state)) = (self.card, scope.data.get_mut::<AppState>()) {
                let hit = event.hits_with_test(cx, self.draw_grip.area(), |abs, _, _| Edges::at(abs, card).is_some());
                self.drag_hit(cx, hit, state);
            }
        }
        // Folded, the conversation is off screen: its engine still runs on the background events.
        if self.panel_drawn || matches!(event, Event::Signal | Event::NextFrame(_) | Event::Timer(_) | Event::Actions(_)) {
            self.view.widget(cx, ids!(panel)).handle_event(cx, event, scope);
        }
        if self.card.is_some() && !self.panel_drawn {
            // (the background events came to its buttons with the panel just now)
            if !matches!(event, Event::Signal | Event::NextFrame(_) | Event::Timer(_) | Event::Actions(_)) {
                for tool in self.tools.clone() {
                    tool.handle_event(cx, event, scope);
                }
            }
            self.view.widget(cx, ids!(pill)).handle_event(cx, event, scope);
        }
        if let Event::Actions(actions) = event {
            if self.view.button(cx, ids!(pill.ask)).clicked(actions) {
                cx.action(ShellAction::ShowAi(true));
            }
            // the pictures picked show in the card
            if !open && self.view.button(cx, ids!(panel.chat.attach_button)).clicked(actions) {
                cx.action(ShellAction::ShowAi(true));
            }
            // (Send hands the keys to the composer: folded it takes none)
            let input = self.view.widget(cx, ids!(panel.chat.input)).area();
            if !open && !self.want_focus && !input.is_empty() && cx.has_key_focus(input) {
                cx.set_key_focus(Area::Empty);
            }
        }
        let input = self.view.text_input(cx, ids!(panel.chat.input));
        let sent = |actions: &Actions| input.returned(actions).is_some() || self.view.button(cx, ids!(panel.chat.send_button)).clicked(actions);
        let edited = matches!(event, Event::Actions(actions) if input.changed(actions).is_some() && !sent(actions));
        if self.mentions.handle_event(cx, event, &input, edited) && open {
            // a mark just drawn: the person goes on with the line
            self.want_focus = true;
            self.room.redraw(cx);
        }
        if matches!(event, Event::Signal | Event::NextFrame(_) | Event::Actions(_)) {
            self.sync_pill(cx, waiting);
            self.sync_tools(cx);
            self.sync_tall(cx);
        }
        // Over the card the wheel is the chat's: never what it covers scrolls or zooms.
        if let Event::Scroll(e) = event {
            if self.card.is_some_and(|card| card.contains(e.abs)) {
                e.handled_x.set(true);
                e.handled_y.set(true);
            }
        }
        // What is left on the card is the card's: never the view's under it.
        if self.card.is_some() {
            let hit = event.hits(cx, self.draw_card.area());
            if grips || self.drag.is_some() {
                if let Some(state) = scope.data.get_mut::<AppState>() {
                    self.drag_hit(cx, hit, state);
                }
            } else if let Hit::FingerHoverIn(_) | Hit::FingerHoverOver(_) = hit {
                cx.set_cursor(MouseCursor::Default);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        let (open, waiting, own) = (state.ui.ai_open, state.ui.ai_waiting, state.ui.ai_card);
        let side = if state.ui.part_side_shown || state.ui.parts_side_shown { state.ui.part_side_w.max(240.0) + GAP } else { 0.0 };
        self.sync_open(cx, open);
        self.sync_pill(cx, waiting);
        self.sync_tools(cx);
        self.sync_tall(cx);
        let input = self.view.text_input(cx, ids!(panel.chat.input));
        self.mentions.light(cx, &input);
        self.card = None;
        self.panel_drawn = false;
        self.tools.clear();
        let mut list = self.list.take().unwrap_or_else(|| DrawList2d::new(cx));
        list.begin_always(cx);
        cx.begin_turtle(walk, Layout::flow_overlay());
        let room = cx.turtle().rect();
        let over = self.over_rect(cx);
        let pos = self.spring.pos;
        // with no 3D view on screen only the unfolded chat shows, over the dock
        if over.is_some() || pos > 0.0 {
            let (view, left, right) = match over {
                Some(view) => (view, self.slice_card_right(cx).map_or(NAV_W, |x| x - view.pos.x) + GAP, side + GAP),
                None => (room, GAP, GAP),
            };
            let laid = Laid { view, left, right, window: room };
            let card = Self::card_at(pos, self.tall.pos, laid, own);
            self.laid = Some(laid);
            self.draw_card.draw_abs(cx, card);
            if pos > PILL_UNTIL {
                // the conversation at its full size, its foot on the card's: nothing in it is
                // laid out again as the card grows round it
                let full = Self::full_size(self.tall.pos, laid, own);
                let at = dvec2(card.pos.x + (card.size.x - full.x) * 0.5, card.pos.y + card.size.y - full.y);
                cx.begin_turtle(Walk::abs_rect(card), Layout::flow_overlay());
                let panel = self.view.widget(cx, ids!(panel));
                panel.draw_walk_all(cx, scope, Walk::abs_rect(Rect { pos: at, size: full }));
                cx.end_turtle();
                self.panel_drawn = true;
                let fade = (1.0 - (pos - PILL_UNTIL) / 0.6).clamp(0.0, 1.0) as f32;
                if fade > 0.0 {
                    self.draw_cover.new_draw_call(cx);
                    self.draw_cover.set_dyn_instance(cx, live_id!(fade), &[fade]);
                    self.draw_cover.draw_abs(cx, card);
                }
                let on = |edge: bool| if edge { 1.0 } else { 0.0 };
                let Edges { left, top, right, bottom } = self.lit;
                self.draw_grip.new_draw_call(cx);
                self.draw_grip.set_dyn_instance(cx, live_id!(lit), &[on(left), on(top), on(right), on(bottom)]);
                self.draw_grip.set_dyn_instance(cx, live_id!(hold), &[on(self.on_bar)]);
                self.draw_grip.set_dyn_instance(cx, live_id!(show), &[1.0 - fade]);
                let out = dvec2(GRIP_OUT, GRIP_OUT);
                self.draw_grip.draw_abs(cx, Rect { pos: card.pos - out, size: card.size + out * 2.0 });
            } else {
                self.draw_pill(cx, scope, card);
            }
            self.card = Some(card);
        }
        cx.end_turtle_with_area(&mut self.room);
        list.end(cx);
        self.list = Some(list);
        if self.want_focus && self.panel_drawn {
            self.want_focus = false;
            let chat = self.chat(cx);
            if let Some(chat) = chat.borrow::<AiChatPanel>() {
                chat.focus_input(cx);
            };
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_unfolds_and_folds_smoothly_and_turns_round_without_a_jump() {
        let mut s = FoldSpring::default();
        let mut t = 1.0;
        let mut run = |s: &mut FoldSpring, frames: usize| {
            let mut at = Vec::new();
            for _ in 0..frames {
                let moving = s.step(t);
                at.push(s.pos);
                t += 1.0 / 60.0;
                if !moving { break; }
            }
            at
        };
        s.set_target(1.0);
        let up = run(&mut s, 60);
        assert!(!s.active && s.pos == 1.0, "settled: {up:?}");
        assert!(up.len() >= 12, "over many frames: {up:?}");
        assert!(up.iter().all(|p| (0.0..1.02).contains(p)), "no bounce to speak of: {up:?}");
        assert!(up.windows(2).all(|w| (w[1] - w[0]).abs() < 0.25), "no jump: {up:?}");
        s.set_target(0.0);
        run(&mut s, 5);
        let (pos, vel) = (s.pos, s.vel);
        assert!(pos > 0.1 && pos < 0.95);
        s.set_target(1.0);
        assert_eq!((s.pos, s.vel), (pos, vel));
        run(&mut s, 60);
        assert_eq!(s.pos, 1.0);
    }

    /// A view alone in its window.
    fn laid(view: Rect, left: f64, right: f64) -> Laid {
        Laid { view, left, right, window: view }
    }

    #[test]
    fn the_card_keeps_to_the_view_and_clear_of_its_sides() {
        let own = AiCard::default();
        let view = Rect { pos: dvec2(100.0, 60.0), size: dvec2(1200.0, 800.0) };
        for pos in [0.0, 0.4, 1.0] {
            let card = FabAiFloat::card_at(pos, 1.0, laid(view, NAV_W, 300.0), own);
            assert!((card.pos.y + card.size.y - (860.0 - FOOT)).abs() < 1e-6, "stands off the view's foot: {card:?}");
            assert!((card.pos.x + card.size.x * 0.5 - 700.0).abs() < 1e-6, "centred: {card:?}");
        }
        assert_eq!(FabAiFloat::card_at(0.0, 1.0, laid(view, NAV_W, 0.0), own).size, PILL);
        let tall = laid(Rect { size: dvec2(1200.0, 900.0), ..view }, NAV_W, 0.0);
        assert_eq!(FabAiFloat::card_at(1.0, 1.0, tall, own).size, CARD);
        assert_eq!(FabAiFloat::card_at(1.0, 0.0, tall, own).size, dvec2(CARD.x, CARD_EMPTY_H), "low before the first line");
        // the slice's card at the left and a side bar at the right push it, not under them
        let narrow = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 500.0) };
        let card = FabAiFloat::card_at(1.0, 1.0, laid(narrow, 320.0, 240.0), own);
        assert!(card.pos.x >= 320.0 - 1e-6 && card.pos.x + card.size.x <= 760.0 + 1e-6, "{card:?}");
        assert!(card.size.y <= 500.0 * CARD_SHARE + 1e-6);
        // a view with no such room still holds it whole
        let small = Rect { pos: dvec2(0.0, 0.0), size: dvec2(300.0, 200.0) };
        for pos in [0.0, 1.0] {
            let card = FabAiFloat::card_at(pos, 1.0, laid(small, NAV_W, 240.0), own);
            assert!(card.pos.x >= 0.0 && card.pos.x + card.size.x <= 300.0 && card.pos.y >= 0.0, "{card:?}");
        }
    }

    #[test]
    fn a_drag_sizes_and_moves_the_card_anywhere_in_the_window_and_it_stays_where_it_was_put() {
        // a view with a slice card and a side bar over it, and other editors round it
        let window = Rect { pos: dvec2(0.0, 40.0), size: dvec2(1600.0, 960.0) };
        let laid = Laid { view: Rect { pos: dvec2(300.0, 60.0), size: dvec2(1100.0, 800.0) }, left: 320.0, right: 312.0, window };
        let at = |own| FabAiFloat::card_at(1.0, 1.0, laid, own);
        let drag = |own: AiCard, edges: Edges, by: DVec2| {
            FabAiFloat::dragged(own, CardDrag { edges, from: dvec2(0.0, 0.0), card: at(own) }, by, laid)
        };
        let near = |a: Rect, b: Rect| (a.pos - b.pos).length() < 1e-6 && (a.size - b.size).length() < 1e-6;
        let start = at(AiCard::default());

        // the bar moves it, whole and at once: over the side bar, the slice card, and past the view
        for by in [dvec2(-150.0, -200.0), dvec2(300.0, -100.0), dvec2(-560.0, 60.0), dvec2(1.0, 0.0)] {
            let moved = drag(AiCard::default(), Edges::default(), by);
            assert!(near(at(moved), Rect { pos: start.pos + by, size: start.size }), "{by:?}: {moved:?}");
        }
        let moved = drag(AiCard::default(), Edges::default(), dvec2(-150.0, -200.0));
        let from = at(moved);
        // an edge moves alone
        let wide = drag(moved, Edges { left: true, ..Default::default() }, dvec2(-60.0, 40.0));
        assert!(near(at(wide), Rect { pos: from.pos - dvec2(60.0, 0.0), size: from.size + dvec2(60.0, 0.0) }), "{wide:?}");
        assert_eq!(wide.height, None, "its height still follows the conversation");
        let corner = drag(moved, Edges { right: true, bottom: true, ..Default::default() }, dvec2(30.0, 50.0));
        assert!(near(at(corner), Rect { pos: from.pos, size: from.size + dvec2(30.0, 50.0) }), "{corner:?}");
        // it reaches every corner of the window, never past it, nor smaller than it can be
        let (lo, hi) = (window.pos + dvec2(RIM, RIM), window.pos + window.size - dvec2(RIM, RIM));
        for (x, y) in [(5000.0, 5000.0), (-5000.0, -5000.0), (5000.0, -5000.0), (-5000.0, 5000.0)] {
            let card = at(drag(moved, Edges::default(), dvec2(x, y)));
            let want = dvec2(if x < 0.0 { lo.x } else { hi.x - from.size.x }, if y < 0.0 { lo.y } else { hi.y - from.size.y });
            assert!(near(card, Rect { pos: want, size: from.size }), "{card:?}");
            for edges in [Edges { left: true, top: true, ..Default::default() }, Edges { right: true, bottom: true, ..Default::default() }] {
                let card = at(drag(moved, edges, dvec2(x, y)));
                assert!(card.pos.x >= lo.x - 1e-6 && card.pos.x + card.size.x <= hi.x + 1e-6, "{card:?}");
                assert!(card.pos.y >= lo.y - 1e-6 && card.pos.y + card.size.y <= hi.y + 1e-6, "{card:?}");
                assert!(card.size.x >= CARD_LEAST.x - 1e-6 && card.size.y >= CARD_LEAST.y - 1e-6, "{card:?}");
            }
        }
        // folded, the pill stands on the same foot, centred on the card
        let pill = FabAiFloat::card_at(0.0, 1.0, laid, moved);
        assert!((pill.pos.y + pill.size.y - (from.pos.y + from.size.y)).abs() < 1e-6);
        assert!((pill.center().x - from.center().x).abs() < 1e-6);
        // a smaller window keeps it whole
        let small = Laid { view: Rect { pos: dvec2(0.0, 0.0), size: dvec2(300.0, 180.0) }, left: 0.0, right: 0.0, window: Rect { pos: dvec2(0.0, 0.0), size: dvec2(300.0, 180.0) } };
        let card = FabAiFloat::card_at(1.0, 1.0, small, moved);
        assert!(card.pos.x >= 0.0 && card.pos.y >= 0.0 && card.pos.x + card.size.x <= 300.0 && card.pos.y + card.size.y <= 180.0, "{card:?}");
    }

    #[test]
    fn the_edges_and_corners_are_taken_and_the_inside_is_not() {
        let card = Rect { pos: dvec2(100.0, 100.0), size: dvec2(440.0, 400.0) };
        let at = |x, y| Edges::at(dvec2(x, y), card).map(|e| (e.left, e.top, e.right, e.bottom));
        assert_eq!(at(98.0, 300.0), Some((true, false, false, false)));
        assert_eq!(at(320.0, 102.0), Some((false, true, false, false)));
        assert_eq!(at(539.0, 490.0), Some((false, false, true, true)), "near a corner both");
        assert_eq!(at(300.0, 300.0), None);
        assert_eq!(at(110.0, 110.0), None, "a corner is taken at its edges alone");
        assert_eq!(at(90.0, 300.0), None);
    }

    #[test]
    fn the_pill_says_what_the_chat_is_at() {
        let say = |waiting, busy, unseen, draft: &str, about: &[&str]| {
            PillLine::of(waiting, busy, unseen, draft, &about.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(say(false, false, false, "", &[]).text, "Ask the AI for a change…");
        assert_eq!(say(false, false, false, "", &["Box 1"]).text, "Ask about Box 1…");
        assert_eq!(say(false, false, false, "", &["Box 1", "Lid"]).text, "Ask about Box 1 and 1 more…");
        assert_eq!(say(false, false, false, " two\n lines ", &["Box 1"]), PillLine { text: "two lines".into(), dot: None });
        assert_eq!(say(false, true, false, "draft", &[]).dot, Some(StatusKind::InProgress));
        assert_eq!(say(true, true, false, "", &[]).dot, Some(StatusKind::Pending));
        assert_eq!(say(false, false, true, "", &[]).text, "The AI has answered");
    }
}
