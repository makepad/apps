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
    pub grouped_sheet: Arc<BomSheet>,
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
    Run(&'static str, Vec<(String, String)>),
    Reload,
    Group(bool),
    Quantity(i64),
}

#[derive(Clone, Debug)]
pub struct EditResult(pub Result<String, String>);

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
    let Detail = Label{
        width: Fill height: Fit padding: 0 flow: Right{wrap: true}
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
    }
    let Heading = Detail{draw_text +: {text_style: theme.font_bold{font_size: 9}}}
    let DataColumns = View{width: Fill height: 26 flow: Right spacing: 4}
    let RowBand = View{width: Fill height: Fit flow: Right spacing: 4 align: Align{y: 0.5}}
    let ActionColumn = View{width: 110 height: 26 flow: Right align: Align{y: 0.5}}
    let EditCell = ButtonFlatter{
        width: Fill height: Fill margin: 0 padding: 0 align: Align{x: 0 y: 0.5}
        label_walk: Walk{width: Fill height: Fill} label_align: Align{x: 0 y: 0.5}
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
    }
    let DnpBox = CheckBoxFlat{
        width: 32 height: Fill margin: 0 padding: 0 text: "" a11y: {label: "Do not populate"}
        draw_bg +: {
            size: 17.0
            border_color: theme.color_label_outer
            border_color_disabled: theme.color_bevel_inset_2
            // A disabled box still reports its fitted state: dim both the face and the tick.
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                let top = (self.rect_size.y - self.size) * 0.5 + self.mark_box_offset_y
                let outline = self.border_color.mix(self.mark_color_focus, self.focus)
                    .mix(self.mark_color_active_hover, self.hover).mix(self.border_color_disabled, self.disabled)
                let ink = self.mark_color_active.mix(self.mark_color_focus, self.focus)
                    .mix(self.mark_color_active_hover, self.hover).mix(self.border_color_disabled, self.disabled)
                let paper = self.color.mix(self.color_down, self.down)
                sdf.box(1.0, top + 1.0, self.size - 2.0, self.size - 2.0, self.border_radius * 0.5)
                sdf.fill_keep(paper.mix(ink, self.active))
                sdf.stroke(outline, 1.5)
                sdf.move_to(self.size * 0.20, top + self.size * 0.50)
                sdf.line_to(self.size * 0.44, top + self.size * 0.73)
                sdf.line_to(self.size * 0.80, top + self.size * 0.26)
                sdf.stroke(vec4(paper.rgb, paper.a * self.active), 2.0)
                return sdf.result
            }
        }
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
            visible: false width: Fill height: Fit flow: Down spacing: 3
            target := Detail{draw_text +: {text_style: theme.font_bold{font_size: 9}}}
            inputs := View{width: Fill height: 27 flow: Right spacing: 4
                value := TextInput{width: Fill height: Fill empty_text: "MPN or field value"}
                supplier := TextInput{visible: false width: Fill height: Fill empty_text: "Supplier"}
                supplier_part := TextInput{visible: false width: Fill height: Fill empty_text: "Supplier part"}
                alt_note := TextInput{visible: false width: Fill height: Fill empty_text: "Note"}
            }
            buttons := View{width: Fill height: Fit flow: Right{wrap: true} spacing: 4
                save := ButtonFlatter{text: "Apply"}
                cancel := ButtonFlatter{text: "Cancel"}
            }
        }
        note := Cell{width: Fill height: Fit visible: false max_lines: 3}
        header := RowBand{
            padding: Inset{left: 5 right: 17}
            DataColumns{height: Fit min_height: 26 align: Align{y: 0.5}
                Heading{text: "Refs"} Heading{width: 27 text: "Qty"} Heading{text: "Value"} Heading{text: "Footprint"}
                Heading{text: "MPN"} Heading{text: "Supplier"} Heading{text: "Supplier part"} Heading{text: "Description"} Heading{width: 32 text: "DNP"}
            }
            actions := ActionColumn{Title{text: "Actions"}}
        }
        rows := PortalList{
            width: Fill height: Fill flow: Down padding: Inset{right: 12}
            drag_scrolling: false grab_key_focus: false selectable: false
            Row := Item{
                width: Fill height: Fit flow: Down padding: Inset{bottom: 5}
                cursor: MouseCursor.Hand capture_overload: true grab_key_focus: false
                body := View{
                    width: Fill height: Fit flow: Down padding: Inset{left: 5 right: 5 bottom: 4}
                    show_bg: true draw_bg +: {color: theme.color_inset}
                    fitted := RowBand{
                        cells := DataColumns{
                            refs := Cell{} qty := Cell{width: 27} value := Cell{} footprint := Cell{}
                            mpn := EditCell{} supplier := EditCell{} supplier_part := EditCell{} description := EditCell{}
                            dnp := DnpBox{}
                        }
                        actions := ActionColumn{add := ButtonFlatter{height: Fill text: "Add alternate"}}
                    }
                    alternate := RowBand{
                        option := Detail{width: Fill padding: Inset{left: 8} draw_text +: {text_style: theme.font_bold{font_size: 9}}}
                        decision := View{
                            width: Fit height: Fit flow: Right spacing: 4 align: Align{y: 0.5}
                            use_alt := ButtonFlatter{text: "Use"}
                            note := Detail{width: Fit text: "Electrical equivalence is your call."}
                        }
                    }
                    detail := Detail{draw_text +: {color: theme.color_label_inner_inactive}}
                }
                View{width: Fill height: 1 show_bg: true draw_bg +: {color: theme.color_bevel_inset_2}}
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
    #[rust] compact: Option<bool>,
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
    #[rust] compact: Option<bool>,
    #[rust] edit: Option<(Arc<fab_elec_design::Design>, String, Option<String>)>,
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
    fn current(cx: &Cx, design: &Arc<fab_elec_design::Design>) -> bool {
        cx.get_global_ref::<ElecLive>().is_some_and(|live| Arc::ptr_eq(&live.snap.design, design) && live.snap.preview.is_none())
    }

    fn open_edit(&mut self, cx: &mut Cx, line: &str, key: Option<&str>, title: String, value: &str) {
        let design = self.shown.as_ref().unwrap().design.clone();
        self.edit = Some((design, line.into(), key.map(str::to_owned)));
        let panel = self.view.view(cx, ids!(edit));
        panel.set_visible(cx, true);
        panel.label(cx, ids!(target)).set_text(cx, &title);
        for name in [id!(supplier), id!(supplier_part), id!(alt_note)] {
            let field = panel.text_input(cx, &[id!(inputs), name]);
            field.set_text(cx, "");
            field.set_visible(cx, key.is_none());
        }
        let input = panel.text_input(cx, ids!(inputs.value));
        input.set_text(cx, value);
        input.set_key_focus(cx);
        self.note(cx, "");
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
                self.note(cx, result.0.as_ref().err().map_or("", String::as_str));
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
        let input = self.view.text_input(cx, ids!(edit.inputs.value));
        if self.view.button(cx, ids!(edit.buttons.cancel)).clicked(&actions) || input.escaped(&actions) {
            self.close_edit(cx);
        } else if self.view.button(cx, ids!(edit.buttons.save)).clicked(&actions) || input.returned(&actions).is_some() {
            if let Some((design, line, key)) = &self.edit {
                if !Self::current(cx, design) {
                    self.close_edit(cx);
                    self.note(cx, "The board changed. Select the cell again.");
                    cx.extend_actions(actions);
                    return;
                }
                let text = input.text();
                let mut args = vec![("parts".into(), line.clone())];
                let action = if let Some(key) = key {
                    args.push(("key".into(), key.clone()));
                    if !text.is_empty() { args.push(("text".into(), text)); }
                    "elec.bom.field.set"
                } else {
                    if text.trim().is_empty() {
                        self.note(cx, "Enter an MPN for the alternate.");
                        cx.extend_actions(actions);
                        return;
                    }
                    args.push(("mpn".into(), text));
                    for (name, id) in [("supplier", id!(supplier)), ("supplier_part", id!(supplier_part)), ("note", id!(alt_note))] {
                        let value = self.view.text_input(cx, &[id!(edit), id!(inputs), id]).text();
                        if !value.is_empty() { args.push((name.into(), value)); }
                    }
                    "elec.bom.alt.add"
                };
                cx.action(Request::Run(action, args));
                self.close_edit(cx);
            }
        }
        let list = self.view.portal_list(cx, ids!(rows));
        let mut handled = std::collections::HashSet::new();
        for (id, item) in list.items_with_actions(&actions) {
            if !handled.insert(id) { continue; }
            let Some((sheet, i)) = item.borrow::<BomItem>().and_then(|r| r.bound.clone()) else { continue };
            let Some(unit) = self.active().filter(|u| Arc::ptr_eq(&u.sheet, &sheet)).map(|u| u.unit) else { continue };
            let (row_index, option) = sheet.lines[i];
            let row = &sheet.rows[row_index];
            let alternate = option.map(|a| &row.alternates[a]);
            let clicked = EDITABLE.iter().find(|(key, _)| item.button(cx, &[id!(body), id!(fitted), id!(cells), LiveId::from_str(key)]).clicked(&actions));
            let pressed = actions.iter().filter_map(|a| a.as_widget_action()).any(|a| a.widget_uid == item.widget_uid()
                && matches!(a.action.downcast_ref::<makepad_widgets_core::view::ViewAction>(), Some(makepad_widgets_core::view::ViewAction::FingerDown(_))));
            let add = item.button(cx, ids!(body.fitted.actions.add)).clicked(&actions);
            let use_alt = item.button(cx, ids!(body.alternate.decision.use_alt)).clicked(&actions);
            let dnp = item.check_box(cx, ids!(body.fitted.cells.dnp)).changed(&actions);
            if dnp.is_some() {
                item.check_box(cx, ids!(body.fitted.cells.dnp)).set_active(cx, row.dnp, Animate::No);
            }
            if !self.shown.as_ref().is_some_and(|s| Self::current(cx, &s.design)) { continue; }
            if pressed || clicked.is_some() || add || use_alt || dnp.is_some() {
                let selected: Vec<_> = alternate.map_or(&row.comps, |alt| &alt.comps).iter().map(|&comp| Sel::Comp(CompRef { board: unit, comp })).collect();
                if let Some(first) = selected.first() {
                    cx.widget_action(self.widget_uid(), ViewAction::Focus(Focus { kind: FocusKind::Part, origin: FocusOrigin::Checks, sel: first.clone() }));
                    cx.widget_action(self.widget_uid(), ViewState { selected, emphasis: vec![] });
                }
            }
            if let Some(alt) = alternate {
                if use_alt && alt.read_only.is_none() {
                    cx.action(Request::Run("elec.bom.alt.use", vec![("parts".into(), alt.key.clone()), ("alt".into(), alt.number.to_string())]));
                }
            } else if row.read_only.is_none() {
                if let Some(value) = dnp {
                    cx.action(Request::Run("elec.bom.dnp.set", vec![("parts".into(), row.key.clone()), ("dnp".into(), value.to_string())]));
                } else if add {
                    self.open_edit(cx, &row.key, None, format!("{} · Alternate MPN", row.cells[0]), "");
                } else if let Some(&(key, col)) = clicked {
                    self.open_edit(cx, &row.key, Some(key), format!("{} · {}", row.cells[0], sheet.header[col]), &row.cells[col]);
                }
            }
        }
        cx.extend_actions(actions);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.sync(cx);
        // Keep space for the seven text columns, quantity, DNP and the action button.
        let compact = cx.peek_walk_turtle(walk).size.x < 820.0;
        if self.compact != Some(compact) {
            self.view.view(cx, ids!(header.actions)).set_visible(cx, !compact);
            self.compact = Some(compact);
        }
        let sheet = self.active().map(|u| u.sheet.clone());
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let Some(mut list) = step.borrow_mut::<PortalList>() else { continue };
            list.set_item_range(cx, 0, sheet.as_ref().map_or(0, |s| s.lines.len()));
            while let Some(i) = list.next_visible_item(cx) {
                let Some(sheet) = sheet.as_ref().filter(|s| i < s.lines.len()) else { continue };
                let item = list.item(cx, i, id!(Row));
                if let Some(mut widget) = item.borrow_mut::<BomItem>() {
                    if widget.compact != Some(compact) {
                        for name in [id!(fitted), id!(alternate)] {
                            if let Some(mut band) = widget.view.view(cx, &[id!(body), name]).borrow_mut() {
                                band.layout.flow = if compact { Flow::Down } else { Flow::right() };
                            }
                        }
                        if let Some(mut actions) = widget.view.view(cx, ids!(body.alternate.decision)).borrow_mut() {
                            actions.walk.width = if compact { Size::fill() } else { Size::fit() };
                        }
                        if let Some(mut note) = widget.view.label(cx, ids!(body.alternate.decision.note)).borrow_mut() {
                            note.walk.width = if compact { Size::fill() } else { Size::fit() };
                        }
                        widget.compact = Some(compact);
                    }
                    if !widget.bound.as_ref().is_some_and(|(s, j)| Arc::ptr_eq(s, sheet) && *j == i) {
                        let (ri, ai) = sheet.lines[i];
                        let row = &sheet.rows[ri];
                        let body = widget.view.view(cx, ids!(body));
                        let cells = body.view(cx, ids!(fitted.cells));
                        body.view(cx, ids!(fitted)).set_visible(cx, ai.is_none());
                        body.view(cx, ids!(alternate)).set_visible(cx, ai.is_some());
                        let detail = if let Some(index) = ai {
                            let alt = &row.alternates[index];
                            let mut title = format!("{} · Alternate {} · {}", alt.refs.join(", "), alt.number,
                                if alt.mpn.is_empty() { "No MPN" } else { &alt.mpn });
                            for value in [&alt.supplier, &alt.supplier_part] {
                                if !value.is_empty() { title.push_str(" · "); title.push_str(value); }
                            }
                            if alt.ai { title.push_str(" · Added by AI"); }
                            body.label(cx, ids!(alternate.option)).set_text(cx, &title);
                            body.button(cx, ids!(alternate.decision.use_alt)).set_enabled(cx, alt.read_only.is_none());
                            widget.accessible = title;
                            alt.read_only.as_deref().unwrap_or(&alt.note).to_string()
                        } else {
                            for (j, name) in ["refs", "qty", "value", "footprint", "mpn", "supplier", "supplier_part", "description"].iter().enumerate() {
                                let cell = cells.widget(cx, &[LiveId::from_str(name)]);
                                let editable = EDITABLE.iter().any(|(k, _)| k == name);
                                cell.set_text(cx, if editable && row.cells[j].is_empty() { "—" } else { &row.cells[j] });
                                if editable { cell.set_disabled(cx, row.read_only.is_some()); }
                            }
                            let checkbox = cells.check_box(cx, ids!(dnp));
                            checkbox.set_active(cx, row.dnp, Animate::No);
                            cells.widget(cx, ids!(dnp)).set_disabled(cx, row.read_only.is_some());
                            body.button(cx, ids!(fitted.actions.add)).set_enabled(cx, row.read_only.is_none());
                            let mut info = Vec::new();
                            if let Some(why) = &row.read_only { info.push(why.clone()); }
                            info.extend(row.checks.iter().map(|c| (*c).to_string()));
                            let inherited = row.inherited.iter().filter(|k| EDITABLE.iter().any(|(key, _)| k.eq_ignore_ascii_case(key))).cloned().collect::<Vec<_>>();
                            if !inherited.is_empty() { info.push(format!("Library: {}", inherited.join(", "))); }
                            let detail = info.join(" · ");
                            widget.accessible = format!("{} · {} · quantity {} · {detail}", row.cells[0], row.cells[2], row.qty);
                            detail
                        };
                        body.label(cx, ids!(detail)).set_text(cx, &detail);
                        widget.bound = Some((sheet.clone(), i));
                    }
                }
                item.draw_all(cx, scope);
            }
        }
        DrawStep::done()
    }
}
