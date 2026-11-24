//! The BOM tab. Prepared sheets live on the pool. Each list item binds only its visible cells;
//! the edit box holds the exact member paths of the cell that opened it across regrouping.
use crate::{ElecLive, ViewAction, ViewState};
use fab_elec_bom::{BomSheet, Estimate};
use fab_elec_core::{BoardId, CompRef, Sel};
use fab_elec_design::{Focus, FocusKind, FocusOrigin};
use makepad_widgets_core::*;
use std::sync::Arc;

pub struct UnitShown {
    pub unit: BoardId,
    pub name: String,
    pub sheet: Arc<BomSheet>,
    pub facts: Arc<fab_elec_bom::BoardFacts>,
    pub cost: String,
}
pub struct Shown {
    pub design: Arc<fab_elec_design::Design>,
    pub units: Vec<UnitShown>,
    pub grouped: bool,
    pub quantity: i64,
}

pub fn cost_text(estimate: &Estimate) -> String {
    let run = match &estimate.selected {
        Ok(run) => run,
        Err(why) => return format!("Fabrication unavailable · {why}\n{}", estimate.excludes),
    };
    let boards = |q| if q == 1 { "board" } else { "boards" };
    let amounts = |figures: &[fab_elec_bom::Figure]| figures.iter().map(|f| f.display()).collect::<Vec<_>>().join(" + ");
    let mut lines = vec![
        format!("{} {}  ·  {} per run  ·  {} per board", run.boards, boards(run.boards), amounts(&run.totals), amounts(&run.per_board)),
        format!("{}  ·  {}  ·  Setup {}  ·  Base {} each", run.setup.source, run.setup.date, run.setup.display(), run.each.display()),
    ];
    if !run.surcharges.is_empty() {
        lines.push(run.surcharges.iter().map(|(n, f)| format!("{n} +{}", f.display())).collect::<Vec<_>>().join("  ·  "));
    }
    lines.push(estimate.comparisons.iter().map(|(q, run)| match run {
        Ok(r) => format!("{q} {} {} per run", boards(*q), amounts(&r.totals)),
        Err(_) => format!("{q} {} unavailable", boards(*q)),
    }).collect::<Vec<_>>().join("  ·  "));
    lines.push(estimate.excludes.to_string());
    lines.join("\n")
}

#[derive(Clone, Debug)]
pub enum Request {
    Edit { line: String, key: String, text: Option<String> },
    Reload,
    Group(bool),
    Quantity(i64),
}

#[derive(Clone, Debug)]
pub struct EditResult(pub Result<String, String>);

const HEIGHT: f64 = 40.0;
const EDITABLE: [(&str, usize); 4] = [("mpn", 4), ("supplier", 5), ("supplier_part", 6), ("description", 7)];

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*
    let Cell = Label{
        width: Fill height: Fill padding: 0 align: Align{y: 0.5}
        max_lines: 1 text_overflow: Ellipsis
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
    }
    let Title = Cell{draw_text +: {text_style: theme.font_bold{font_size: 9}}}
    let EditCell = ButtonFlatter{
        width: Fill height: Fill margin: 0 padding: 2
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
    }
    let Item = #(BomItem::register_widget(vm))
    mod.widgets.BomPaneBase = #(BomPane::register_widget(vm))
    mod.widgets.BomPane = set_type_default() do mod.widgets.BomPaneBase{
        width: Fill height: Fill flow: Down padding: 8 spacing: 4
        a11y: {role: "group" label: "Bill of materials"}
        tools := View{
            width: Fill height: Fit flow: Right{wrap: true} spacing: 5 align: Align{y: 0.5}
            title := Title{width: Fit height: 22 text: "Bill of materials"}
            unit := ButtonFlatter{text: "Next board" visible: false}
            group := ButtonFlatter{text: "Show individual parts"}
        }
        edit := View{
            visible: false width: Fill height: 27 flow: Right spacing: 4
            target := Title{width: Fit}
            value := TextInput{width: Fill height: Fill empty_text: "Use library value"}
            save := ButtonFlatter{text: "Apply"}
            cancel := ButtonFlatter{text: "Cancel"}
        }
        note := Cell{width: Fill height: Fit visible: false max_lines: 3}
        header := View{
            width: Fill height: 20 flow: Right spacing: 4
            Title{text: "Refs"} Title{width: 27 text: "Qty"} Title{text: "Value"} Title{text: "Footprint"}
            Title{text: "MPN"} Title{text: "Supplier"} Title{text: "Supplier part"} Title{text: "Description"} Title{width: 26 text: "DNP"}
        }
        rows := FlatList{
            width: Fill height: Fill flow: Down spacing: 0 drag_scrolling: false
            scroll_bars +: {show_scroll_x: false show_scroll_y: true}
            Row := Item{
                width: Fill height: #(HEIGHT) flow: Down
                cursor: MouseCursor.Hand capture_overload: true grab_key_focus: false
                cells := View{
                    width: Fill height: 24 flow: Right spacing: 4
                    refs := Cell{} qty := Cell{width: 27} value := Cell{} footprint := Cell{}
                    mpn := EditCell{} supplier := EditCell{} supplier_part := EditCell{} description := EditCell{}
                    dnp := Cell{width: 26}
                }
                detail := Cell{width: Fill height: 14 draw_text +: {color: theme.color_label_inner_inactive}}
            }
        }
        cost := View{
            width: Fill height: Fit flow: Down padding: 6 spacing: 4
            show_bg: true draw_bg +: {color: theme.color_inset}
            bar := View{
                width: Fill height: Fit flow: Right{wrap: true} spacing: 5 align: Align{y: 0.5}
                Title{width: Fit height: 22 text: "Estimate, not a quote"}
                Cell{width: Fit height: 22 text: "Boards"}
                qty := TextInput{width: 55 height: 23 text: "10"}
                reload := ButtonFlatter{text: "Reload rates"}
            }
            figures := Label{width: Fill height: Fit text: "Open a board to estimate fabrication."
                draw_text +: {text_style: theme.font_regular{font_size: 9}}}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
struct BomItem {
    #[deref] view: View,
    #[rust] accessible: String,
    #[rust] bound: Option<(Arc<BomSheet>, usize)>,
}

impl Widget for BomItem {
    fn semantics(&self, _: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::ListItem;
        makepad_platform::a11y::set_string(&mut node.name, &self.accessible);
    }
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) { self.view.handle_event(cx, event, scope); }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep { self.view.draw_walk(cx, scope, walk) }
}

#[derive(Script, ScriptHook, Widget)]
pub struct BomPane {
    #[deref] view: View,
    #[rust] shown: Option<Arc<Shown>>,
    #[rust] unit: Option<BoardId>,
    #[rust] edit: Option<(Arc<fab_elec_design::Design>, String, String)>,
}
impl BomPane {
    fn active(&self) -> Option<&UnitShown> {
        self.shown.as_ref()?.units.iter().find(|u| Some(u.unit) == self.unit)
    }
    fn note(&self, cx: &mut Cx, text: &str) {
        let label = self.view.label(cx, ids!(note));
        label.set_text(cx, text);
        label.set_visible(cx, !text.is_empty());
    }
    fn sync(&mut self, cx: &mut Cx) {
        let live = cx.get_global_ref::<ElecLive>();
        let shown = live.and_then(|l| l.bom.clone());
        if self.shown.as_ref().map(Arc::as_ptr) == shown.as_ref().map(Arc::as_ptr) { return; }
        let preferred = self.unit.or_else(|| live.and_then(|l| l.shown_unit));
        self.shown = shown;
        self.unit = self.shown.as_ref().and_then(|s| s.units.iter().find(|u| preferred == Some(u.unit)).or(s.units.first())).map(|u| u.unit);
        self.update(cx);
    }
    fn update(&mut self, cx: &mut Cx) {
        let unit = self.active();
        let title = unit.map_or_else(|| "No board on this plate".into(), |u| format!("{} · {} BOM lines", u.name, u.sheet.rows.len()));
        self.view.label(cx, ids!(tools.title)).set_text(cx, &title);
        self.view.button(cx, ids!(tools.unit)).set_visible(cx, self.shown.as_ref().is_some_and(|s| s.units.len() > 1));
        if let Some(s) = &self.shown {
            self.view.button(cx, ids!(tools.group)).set_text(cx, if s.grouped { "Show individual parts" } else { "Group parts" });
            self.view.text_input(cx, ids!(cost.bar.qty)).set_text(cx, &s.quantity.to_string());
        }
        self.view.label(cx, ids!(cost.figures)).set_text(cx, unit.map_or("Open a board to estimate fabrication.", |u| &u.cost));
        self.view.redraw(cx);
    }
    fn close_edit(&mut self, cx: &mut Cx) {
        self.edit = None;
        self.view.view(cx, ids!(edit)).set_visible(cx, false);
    }
}

impl Widget for BomPane {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if matches!(event, Event::Signal) { self.sync(cx); }
        if let Event::Actions(actions) = event {
            for result in actions.iter().filter_map(|a| a.downcast_ref::<EditResult>()) {
                self.note(cx, match &result.0 { Ok(label) | Err(label) => label });
            }
        }
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        if self.view.button(cx, ids!(cost.bar.reload)).clicked(&actions) { cx.action(Request::Reload); }
        if let Some((qty, _)) = self.view.text_input(cx, ids!(cost.bar.qty)).returned(&actions) {
            match qty.trim().parse::<i64>() {
                Ok(n) if n > 0 => { self.note(cx, ""); cx.action(Request::Quantity(n)); }
                _ => self.note(cx, "Enter a positive whole number of boards."),
            }
        }
        if self.view.button(cx, ids!(tools.group)).clicked(&actions) {
            if let Some(s) = &self.shown { cx.action(Request::Group(!s.grouped)); }
            self.close_edit(cx);
        }
        if self.view.button(cx, ids!(tools.unit)).clicked(&actions) {
            if let Some(s) = &self.shown {
                if let Some(i) = s.units.iter().position(|u| Some(u.unit) == self.unit) {
                    self.unit = Some(s.units[(i + 1) % s.units.len()].unit);
                }
            }
            self.close_edit(cx);
            self.update(cx);
        }
        let input = self.view.text_input(cx, ids!(edit.value));
        if self.view.button(cx, ids!(edit.cancel)).clicked(&actions) || input.escaped(&actions) {
            self.close_edit(cx);
        } else if self.view.button(cx, ids!(edit.save)).clicked(&actions) || input.returned(&actions).is_some() {
            if let Some((design, line, key)) = self.edit.take() {
                if !cx.get_global_ref::<ElecLive>().is_some_and(|live| Arc::ptr_eq(&live.snap.design, &design) && live.snap.preview.is_none()) {
                    self.close_edit(cx);
                    self.note(cx, "The board changed. Select the cell again.");
                    cx.extend_actions(actions);
                    return;
                }
                let text = input.text();
                cx.action(Request::Edit { line, key, text: (!text.is_empty()).then_some(text) });
                self.close_edit(cx);
            }
        }
        let list = self.view.flat_list(cx, ids!(rows));
        let mut handled = std::collections::HashSet::new();
        for (id, item) in list.items_with_actions(&actions) {
            if !handled.insert(id) { continue; }
            let Some((sheet, i)) = item.borrow::<BomItem>().and_then(|r| r.bound.clone()) else { continue };
            let Some(unit) = self.active().filter(|u| Arc::ptr_eq(&u.sheet, &sheet)).map(|u| u.unit) else { continue };
            let row = &sheet.rows[i];
            let clicked = EDITABLE.iter().find(|(key, _)| item.button(cx, &[id!(cells), LiveId::from_str(key)]).clicked(&actions));
            let pressed = actions.iter().filter_map(|a| a.as_widget_action()).any(|a| a.widget_uid == item.widget_uid()
                && matches!(a.action.downcast_ref::<makepad_widgets_core::view::ViewAction>(), Some(makepad_widgets_core::view::ViewAction::FingerDown(_))));
            if pressed || clicked.is_some() {
                let selected: Vec<_> = row.comps.iter().map(|&comp| Sel::Comp(CompRef { board: unit, comp })).collect();
                if let Some(first) = selected.first() {
                    cx.widget_action(self.widget_uid(), ViewAction::Focus(Focus { kind: FocusKind::Part, origin: FocusOrigin::Checks, sel: first.clone() }));
                    cx.widget_action(self.widget_uid(), ViewState { selected, emphasis: vec![] });
                }
            }
            if let Some(&(key, col)) = clicked {
                let design = self.shown.as_ref().expect("the visible cell belongs to this sheet").design.clone();
                self.edit = Some((design, row.key.clone(), key.into()));
                self.view.view(cx, ids!(edit)).set_visible(cx, true);
                self.view.label(cx, ids!(edit.target)).set_text(cx, &format!("{} · {}", row.cells[0], sheet.header[col]));
                input.set_text(cx, &row.cells[col]);
                input.set_key_focus(cx);
                self.note(cx, "");
            }
        }
        cx.extend_actions(actions);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.sync(cx);
        let sheet = self.active().map(|u| u.sheet.clone());
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let Some(mut list) = step.borrow_mut::<FlatList>() else { continue };
            let Some(sheet) = &sheet else { list.items.retain_visible(); continue };
            let origin = cx.turtle().pos().y;
            let (top, bottom) = cx.turtle_visible_y_range();
            let len = sheet.rows.len();
            let start = (((top - origin) / HEIGHT).floor().max(0.0) as usize).min(len);
            let end = (((bottom - origin) / HEIGHT).ceil().max(0.0) as usize).clamp(start, len);
            let spacer = |cx: &mut Cx2d, n: usize| {
                if n > 0 { cx.walk_turtle(Walk { width: Size::fill(), height: Size::Fixed(n as f64 * HEIGHT), ..Default::default() }); }
            };
            spacer(cx, start);
            for i in start..end {
                let Some(item) = list.item(cx, LiveId(i as u64), id!(Row)) else { continue };
                if let Some(mut widget) = item.borrow_mut::<BomItem>() {
                    if !widget.bound.as_ref().is_some_and(|(s, j)| Arc::ptr_eq(s, sheet) && *j == i) {
                        let row = &sheet.rows[i];
                        for (j, name) in ["refs", "qty", "value", "footprint", "mpn", "supplier", "supplier_part", "description", "dnp"].iter().enumerate() {
                            let value = &row.cells[j];
                            let editable = EDITABLE.iter().any(|(k, _)| k == name);
                            let display = if editable && value.is_empty() { "—" } else { value };
                            widget.view.widget(cx, &[id!(cells), LiveId::from_str(name)]).set_text(cx, display);
                        }
                        let mut detail = row.checks.iter().copied().collect::<Vec<_>>().join(" · ");
                        let inherited: Vec<_> = row.inherited.iter().filter(|k| EDITABLE.iter().any(|(key, _)| k.eq_ignore_ascii_case(key))).cloned().collect();
                        if !inherited.is_empty() {
                            if !detail.is_empty() { detail.push_str(" · "); }
                            detail.push_str(&format!("Library: {}", inherited.join(", ")));
                        }
                        widget.view.label(cx, ids!(detail)).set_text(cx, &detail);
                        widget.accessible = format!("{} · {} · quantity {} · {detail}", row.cells[0], row.cells[2], row.qty);
                        widget.bound = Some((sheet.clone(), i));
                    }
                }
                item.draw_all(cx, scope);
            }
            spacer(cx, len - end);
            list.items.retain_visible();
        }
        DrawStep::done()
    }
}
