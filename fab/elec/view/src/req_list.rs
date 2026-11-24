//! The project's requirements, in document order. Text is prepared once per judged report.
//! Only the visible fixed-height rows have widgets. Evidence is resolved against the current
//! snapshot when the person points at a row.

use crate::{ElecLive, ReqShown, ViewAction};
use fab_elec_circuit::Violation;
use fab_elec_core::Sel;
use fab_elec_design::{Design, Focus, FocusKind, FocusOrigin};
use fab_elec_req::{Focus as Evidence, Report, Row, Status};
use makepad_widgets_core::tip::{TipAction, TipRequest, TipWidgetExt};
use makepad_widgets_core::*;
use std::sync::Arc;

const ROW_HEIGHT: f64 = 32.0;
const EMPTY: &str = "No requirements yet: write the person's targets in a .req.splash document";

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    let Line = Label{
        padding: 0 align: Align{y: 0.5}
        max_lines: 1 text_overflow: Ellipsis
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
    }
    let Item = #(ReqItem::register_widget(vm))
    mod.widgets.ReqListBase = #(ReqList::register_widget(vm))
    mod.widgets.ReqList = set_type_default() do mod.widgets.ReqListBase{
        width: Fill height: Fill flow: Down padding: 6
        a11y: {role: "group" label: "Requirements"}
        // Fab supplies its palette on the panel. Standalone board tools load this module too.
        color_ok: theme.color_success color_error: theme.color_error
        color_warning: theme.color_warning color_text_muted: theme.color_label_inner_inactive
        color_text_dim: theme.color_label_inner_inactive
        header := Line{
            width: Fill height: 22 text: #(EMPTY)
            draw_text +: {text_style: theme.font_bold{font_size: 9}}
        }
        mistakes_tip := Tip{
            wrap_width: 440
            mistakes := Line{width: Fill height: 16 visible: false hover_actions_enabled: true}
        }
        rows := FlatList{
            width: Fill height: Fill flow: Down spacing: 0 drag_scrolling: false
            scroll_bars +: {show_scroll_x: false show_scroll_y: true}
            Row := Item{
                width: Fill height: #(ROW_HEIGHT) flow: Down
                padding: Inset{top: 3 bottom: 3 left: 6 right: 6}
                cursor: MouseCursor.Hand capture_overload: true grab_key_focus: false
                show_bg: true
                draw_bg +: {
                    hover: instance(0.0)
                    get_color: fn() { return mix(theme.color_u_hidden, theme.color_outset_hover, self.hover) }
                }
                animator: Animator{hover: {
                    default: @off
                    off: AnimatorState{from: {all: Snap} apply: {draw_bg: {hover: 0.0}}}
                    on: AnimatorState{from: {all: Snap} apply: {draw_bg: {hover: 1.0}}}
                }}
                first := View{
                    width: Fill height: 14 flow: Right spacing: 5 align: Align{y: 0.5}
                    dot := CircleView{width: 7 height: 7}
                    title := Line{width: Fill height: Fill draw_text +: {text_style: theme.font_bold{font_size: 9}}}
                    value := Line{width: Fit height: Fill align: Align{x: 1.0 y: 0.5}}
                }
                detail := Line{width: Fill height: 12 draw_text +: {text_style: theme.font_regular{font_size: 8}}}
            }
        }
    }
}

fn header(report: &Report) -> String {
    let (met, total) = report.met_count();
    let mut text = format!("{met} of {total} met");
    for (n, status) in [(report.fail, "failing"), (report.unknown, "unknown"), (report.waived, "waived")] {
        if n > 0 {
            use std::fmt::Write;
            write!(text, ", {n} {status}").unwrap();
        }
    }
    text
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Ink { Ok, Error, Warning, Muted, Dim }

struct RowText {
    title: String,
    value: String,
    detail: String,
    accessible: String,
    dot: Ink,
    value_ink: Ink,
}

impl RowText {
    fn new(row: &Row, at: Option<&(Arc<str>, usize)>) -> Self {
        let mut detail = row.source.to_string();
        let dot = match &row.status {
            Status::Pass => Ink::Ok,
            Status::Fail => Ink::Error,
            Status::Unknown(why) => {
                detail.push_str(&format!(" · {why}"));
                Ink::Warning
            }
            Status::Waived { reason, .. } => {
                detail.push_str(&format!(" · waived: {reason}"));
                Ink::Muted
            }
        };
        if row.stale && !matches!(&row.status, Status::Unknown(why) if why.starts_with("stale:")) {
            detail.push_str(" · stale");
        }
        if let Some((doc, line)) = at {
            detail.push_str(&format!(" · {doc}:{line}"));
        }
        Self {
            title: row.name.clone(),
            value: row.value.as_ref().map_or_else(|| row.bound.clone(), |v| format!("{v}, {}", row.bound)),
            detail,
            accessible: format!("{}: {}", row.name, row.status.word()),
            dot,
            value_ink: if row.stale { Ink::Dim } else { dot },
        }
    }
}

fn evidence(row: &Row, violations: &[Violation], design: &Design) -> Option<Sel> {
    match &row.focus {
        Evidence::Findings => {
            // DesignSnapshot orders violations by id. Preserve the requirement's evidence order.
            let index = row.findings.iter().find_map(|id| violations.binary_search_by_key(id, |v| v.id).ok())?;
            violations[index].items.first().cloned()
        }
        Evidence::Unit(name) => design.unit_by_name(name).filter(|u| u.board.is_some()).map(|u| Sel::Unit(u.id)),
        Evidence::Case(_) | Evidence::Bench(_) | Evidence::Print => None,
    }
}

fn focus(row: &Row, double: bool, violations: &[Violation], design: &Design) -> Option<Focus> {
    let (kind, sel) = if double {
        (FocusKind::SourceRange, Sel::Source { doc: row.doc, start: row.span.start, end: row.span.end })
    } else {
        let sel = evidence(row, violations, design)?;
        let kind = match sel {
            Sel::Comp(_) => FocusKind::Part,
            Sel::Net(_) => FocusKind::Net,
            Sel::Pin(_) => FocusKind::Pin,
            _ => FocusKind::Board,
        };
        (kind, sel)
    };
    Some(Focus { kind, sel, origin: FocusOrigin::Checks })
}

#[derive(Script, ScriptHook, Widget)]
struct ReqItem {
    #[deref] view: View,
    #[rust] accessible: String,
}

impl Widget for ReqItem {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::ListItem;
        makepad_platform::a11y::set_string(&mut node.name, &self.accessible);
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

#[derive(Script, Widget)]
pub struct ReqList {
    #[deref] view: View,
    #[live] color_ok: Vec4f,
    #[live] color_error: Vec4f,
    #[live] color_warning: Vec4f,
    #[live] color_text_muted: Vec4f,
    #[live] color_text_dim: Vec4f,
    #[rust] shown: Option<Arc<ReqShown>>,
    #[rust] rows: Vec<RowText>,
    #[rust] refresh_header: bool,
    /// The row whose detail tip is up, and whether it also highlights evidence in another view.
    #[rust] hovered: Option<(LiveId, bool)>,
}

impl ScriptHook for ReqList {
    fn on_after_apply(&mut self, _vm: &mut ScriptVm, _apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        self.refresh_header = true;
    }
}

impl ReqList {
    fn ink(&self, ink: Ink) -> Vec4f {
        match ink {
            Ink::Ok => self.color_ok,
            Ink::Error => self.color_error,
            Ink::Warning => self.color_warning,
            Ink::Muted => self.color_text_muted,
            Ink::Dim => self.color_text_dim,
        }
    }

    fn clear_hover(&mut self, cx: &mut Cx) {
        if let Some((_, highlighted)) = self.hovered.take() {
            cx.widget_action(self.widget_uid(), TipAction::HoverOut);
            if highlighted {
                cx.widget_action(self.widget_uid(), ViewAction::Hover(None));
            }
        }
    }

    fn sync(&mut self, cx: &mut Cx) {
        let report = cx.get_global_ref::<ElecLive>().and_then(|live| live.requirements.as_ref());
        if self.shown.as_ref().map(Arc::as_ptr) != report.map(Arc::as_ptr) {
            self.shown = report.cloned();
            self.rows = self.shown.as_ref().map_or_else(Vec::new, |shown| {
                shown.report.rows.iter().enumerate().map(|(i, row)| RowText::new(row, shown.at.get(i))).collect()
            });
            self.clear_hover(cx);
        } else if !self.refresh_header {
            return;
        }
        self.refresh_header = false;
        let heading = self.shown.as_ref().map_or_else(|| EMPTY.to_owned(), |shown| header(&shown.report));
        self.view.label(cx, ids!(header)).set_text(cx, &heading);
        let mistakes = self.view.label(cx, ids!(mistakes));
        let notes = self.shown.as_ref().map_or(&[][..], |shown| shown.mistakes.as_slice());
        let count = notes.len();
        mistakes.set_visible(cx, count != 0);
        if count > 0 {
            mistakes.set_text(cx, &format!("{count} document mistake{}", if count == 1 { "" } else { "s" }));
            mistakes.set_text_color(cx, self.color_text_muted);
            self.view.tip(cx, ids!(mistakes_tip)).set_text(&notes.join("\n"));
        }
        self.view.redraw(cx);
    }
}

impl Widget for ReqList {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::Signal) {
            self.sync(cx);
        }
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        let list = self.view.flat_list(cx, ids!(rows));
        for action in actions.iter().filter_map(|a| a.as_widget_action()) {
            let Some(group) = &action.group else { continue };
            if group.group_uid != list.widget_uid() || group.item_uid != action.widget_uid {
                continue;
            }
            let Some(id) = cx.widget_tree().name_of(group.item_uid) else { continue };
            use makepad_widgets_core::view::ViewAction as Input;
            let Some(input) = action.action.downcast_ref::<Input>() else { continue };
            if matches!(input, Input::FingerHoverOut(_)) && self.hovered.is_some_and(|(old, _)| old == id) {
                self.clear_hover(cx);
            }
            let Some(row) = self.shown.as_ref().and_then(|s| s.report.rows.get(id.0 as usize)) else { continue };
            let Some(live) = cx.get_global_ref::<ElecLive>() else { continue };
            let violations = &live.snap.violations.value;
            let design = &live.snap.design;
            match input {
                Input::FingerHoverIn(e) => {
                    let sel = if row.focus == Evidence::Findings { evidence(row, violations, design) } else { None };
                    self.clear_hover(cx);
                    self.hovered = Some((id, sel.is_some()));
                    let tip = TipRequest { wrap_width: 360.0, ..TipRequest::plain(self.rows[id.0 as usize].detail.clone(), e.rect) };
                    cx.widget_action(self.widget_uid(), TipAction::HoverInWith(tip));
                    if sel.is_some() {
                        cx.widget_action(self.widget_uid(), ViewAction::Hover(sel));
                    }
                }
                Input::FingerDown(e) => {
                    if let Some(focus) = focus(row, e.tap_count == 2, violations, design) {
                        cx.widget_action(self.widget_uid(), ViewAction::Focus(focus));
                    }
                }
                _ => {}
            }
        }
        cx.extend_actions(actions);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        // A newly opened tab may have missed the signal while its panel was off screen.
        self.sync(cx);
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let Some(mut list) = step.borrow_mut::<FlatList>() else { continue };
            let origin = cx.turtle().pos().y;
            let (top, bottom) = cx.turtle_visible_y_range();
            let start = (((top - origin) / ROW_HEIGHT).floor().max(0.0) as usize).min(self.rows.len());
            let end = (((bottom - origin) / ROW_HEIGHT).ceil().max(0.0) as usize).clamp(start, self.rows.len());
            let spacer = |cx: &mut Cx2d, count: usize| {
                if count > 0 {
                    cx.walk_turtle(Walk {width: Size::fill(), height: Size::Fixed(count as f64 * ROW_HEIGHT), ..Walk::default()});
                }
            };
            spacer(cx, start);
            for i in start..end {
                let text = &self.rows[i];
                let Some(item) = list.item(cx, LiveId(i as u64), id!(Row)) else { continue };
                if let Some(mut row) = item.borrow_mut::<ReqItem>() {
                    if row.accessible != text.accessible {
                        row.accessible.clone_from(&text.accessible);
                    }
                }
                item.label(cx, ids!(first.title)).set_text(cx, &text.title);
                let value = item.label(cx, ids!(first.value));
                value.set_text(cx, &text.value);
                value.set_text_color(cx, self.ink(text.value_ink));
                if let Some(mut dot) = item.view(cx, ids!(first.dot)).borrow_mut() {
                    let c = self.ink(text.dot);
                    dot.draw_bg.set_dyn_instance(cx, id!(color), &[c.x, c.y, c.z, c.w]);
                }
                let detail = item.label(cx, ids!(detail));
                detail.set_text(cx, &text.detail);
                detail.set_text_color(cx, self.color_text_dim);
                item.draw_all(cx, scope);
            }
            spacer(cx, self.rows.len() - end);
            if self.hovered.is_some_and(|(id, _)| !list.items.is_visible(&id)) {
                self.clear_hover(cx);
            }
            list.items.retain_visible();
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_elec_core::{BoardId, DocId, NetId, NetRef, Severity};
    use fab_elec_req::{judge, read, BoardMeasures, CheckFacts, Facts, Family, FindingFact, PrintFacts, Producers, UnitFacts};

    #[test]
    fn judged_rows_show_their_status_and_focus_their_evidence() {
        let text = r#"require("fits the case", board("ledctl").size, {max: [60mm 40mm]})
require("DRC clean", checks(@drc).errors, {max: 0})
require("case clears", case("ledctl").fits)
require("two layers", board("ledctl").layers, {max: 2})
require("under 40 g", print.filament, {max: 40g})
waive("two layers", "prototype stackup")"#;
        let doc = DocId(3);
        let (req, mistakes) = read(doc, text);
        assert!(mistakes.is_empty(), "the example requirements must parse: {mistakes:?}");
        let id = BoardId(4);
        let net = Sel::Net(NetRef { board: id, net: NetId(9) });
        let violation = Violation::new(fab_elec_circuit::CheckKind::Clearance, Severity::Error, Some(id),
            vec![net.clone()], "clearance", "Copper is too close".into());
        let finding = FindingFact { id: violation.id, unit: None, family: Family::Drc, severity: Severity::Error, unconnected: false };
        let facts = Facts {
            units: vec![UnitFacts { unit: "ledctl".into(), board: Some(BoardMeasures {
                size: Some([0.05, 0.03]), layers: 4, parts: 0, unplaced: 0,
            }) }],
            checks: Some(CheckFacts { current: true, findings: vec![FindingFact { id: !violation.id, ..finding.clone() }, finding], ..Default::default() }),
            print: Some(PrintFacts { current: false, at: 0.0, seconds: 0.0, grams: 35.0 }),
            producers: Producers { cases: true, print: true, ..Default::default() },
            ..Default::default()
        };
        let shown = ReqShown {
            report: judge(&[req], &facts),
            at: (1..=5).map(|line| (Arc::from("ledctl.req.splash"), line)).collect(),
            mistakes: Vec::new(),
        };
        assert_eq!(header(&shown.report), "2 of 5 met, 1 failing, 2 unknown, 1 waived", "only pass and waived count as met");
        assert_eq!(header(&Report::default()), "0 of 0 met", "the header omits zero status counts");
        let expected = [
            ("fits the case", "50 x 30 mm, max 60 x 40 mm", "board outline · ledctl.req.splash:1", Ink::Ok, Ink::Ok),
            ("DRC clean", "2, max 0", "checks · ledctl.req.splash:2", Ink::Error, Ink::Error),
            ("case clears", "holds", "case checks · ledctl has no case on this plate · ledctl.req.splash:3", Ink::Warning, Ink::Warning),
            ("two layers", "4, max 2", "board · waived: prototype stackup · ledctl.req.splash:4", Ink::Muted, Ink::Muted),
            ("under 40 g", "35 g, max 40 g", "slice · stale: the plate changed since the slice · ledctl.req.splash:5", Ink::Warning, Ink::Dim),
        ];
        for (i, (title, value, detail, dot, value_ink)) in expected.into_iter().enumerate() {
            let row = &shown.report.rows[i];
            let display = RowText::new(row, shown.at.get(i));
            assert_eq!(display.title, title, "row {i} carries the person's words");
            assert_eq!(display.value, value, "{title} shows its measured value and bound");
            assert_eq!(display.detail, detail, "{title} explains its evidence and location");
            assert_eq!(display.dot, dot, "{title} uses the status colour");
            assert_eq!(display.value_ink, value_ink, "{title} uses the value's freshness colour");
            assert_eq!(display.accessible, format!("{title}: {}", row.status.word()), "{title} names its status for accessibility");
        }

        let unit = fab_elec_design::Unit { id, name: "ledctl".into(), kind: fab_elec_design::UnitKind::Board,
            board: Some(Arc::new(fab_elec_board::Board::new(id, "ledctl"))), circuit: Arc::default(), supplied: vec![], factory: None };
        let design = Design { units: vec![unit], ..Default::default() };
        let click = |i, double| focus(&shown.report.rows[i], double, std::slice::from_ref(&violation), &design);
        let checks = |kind, sel| Some(Focus { kind, sel, origin: FocusOrigin::Checks });
        assert_eq!(click(0, false), checks(FocusKind::Board, Sel::Unit(id)), "a unit row focuses its board");
        assert_eq!(click(1, false), checks(FocusKind::Net, net), "a findings row skips missing ids and focuses the first surviving finding's selection");
        assert_eq!(click(2, false), None, "case evidence awaits the case editor");
        let start = text.find("require(\"case clears\"").unwrap();
        let end = start + text[start..].lines().next().unwrap().len();
        assert_eq!(click(2, true), checks(FocusKind::SourceRange, Sel::Source { doc, start: start as u32, end: end as u32 }),
            "a double click focuses the statement even without a single-click target");
    }
}
