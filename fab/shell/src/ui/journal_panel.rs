//! The plate's journal. The app supplies a page and the selected detail from its reader worker.
use crate::api::AppState;
use makepad_widgets_core::*;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordKey {
    pub folder: Arc<str>,
    pub number: u64,
    /// A damaged line has a byte offset instead of an order.
    pub damaged: bool,
}

pub struct JournalRow {
    pub key: RecordKey,
    pub title: String,
    pub context: String,
}

#[derive(Default)]
pub struct JournalPage {
    /// The dock's visibility mask starts with every bit set. A draw confirms this tab is on screen.
    pub drawn: bool,
    pub rows: Arc<[JournalRow]>,
    pub selected: Option<RecordKey>,
    pub detail: String,
    pub health: String,
    pub message: String,
    pub actor: usize,
    pub kind: usize,
    pub older: bool,
    pub newer: bool,
    pub revision: u64,
    pub navigation: u64,
}

#[derive(Clone, Debug)]
pub enum JournalAction {
    Filter { actor: usize, kind: usize },
    Select(RecordKey),
    Older,
    Newer,
}

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    let Entry = #(JournalItem::register_widget(vm))
    mod.widgets.FabJournalPanelBase = #(FabJournalPanel::register_widget(vm))
    mod.widgets.FabJournalPanel = set_type_default() do mod.widgets.FabJournalPanelBase{
        width: Fill height: Fill flow: Down
        padding: Inset{left: 8 right: 8 top: 6 bottom: 6} spacing: 5
        show_bg: true draw_bg +: {color: fab.color_editor}
        health := FabLabel{width: Fill height: Fit visible: false draw_text +: {color: fab.color_warning}}
        filters := View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6
            actor := PropDropDown{width: 104 labels: ["All actors" "Person" "AI" "Agent"] a11y: {label: "Journal actor"}}
            kind := PropDropDown{width: 110 labels: ["All records" "Call" "Result" "Edit" "History" "Reload" "Checkpoint" "Lost" "Damaged" "Other"] a11y: {label: "Record kind"}}
        }
        message := FabLabelDim{width: Fill height: Fit text: "No journal records."}
        list := PortalList{
            width: Fill height: Fill flow: Down auto_tail: false reuse_items: true
            Row := Entry{
                width: Fill height: Fit flow: Right spacing: 6
                padding: Inset{left: 5 right: 5 top: 4 bottom: 4}
                cursor: MouseCursor.Hand show_bg: true
                draw_bg +: { selected: instance(0.0)
                    pixel: fn() { return fab.color_editor.mix(fab.color_selection_bg, self.selected) }
                }
                title := FabLabel{width: Fill height: Fit}
                context := FabLabelDim{width: Fit height: Fit}
            }
        }
        pages := View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 5
            newer := FabButton{text: "Newer"}
            older := FabButton{text: "Older"}
        }
        detail := ScrollYView{
            visible: false width: Fill height: Fill flow: Down spacing: 5
            FabHr{}
            text := FabLabel{width: Fill height: Fit}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
struct JournalItem {
    #[deref] view: View,
    #[rust] bound: Option<(Arc<[JournalRow]>, usize)>,
    #[rust] selected: bool,
}

impl JournalItem {
    fn row(&self) -> Option<&JournalRow> {
        let (rows, index) = self.bound.as_ref()?;
        rows.get(*index)
    }
}

impl Widget for JournalItem {
    fn semantics(&self, _: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::ListItem;
        node.actions = a11y_tree::Actions::PRESS;
        node.states.set(a11y_tree::States::SELECTED, self.selected);
        if let Some(row) = self.row() {
            makepad_platform::a11y::set_string(&mut node.name, &row.title);
            makepad_platform::a11y::set_string(&mut node.description, &row.context);
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, _: &mut Scope) -> a11y_tree::ActionResult {
        if request.action == a11y_tree::Actions::PRESS {
            if let Some(row) = self.row() {
                cx.action(JournalAction::Select(row.key.clone()));
                return a11y_tree::ActionResult::Handled
            }
        }
        a11y_tree::ActionResult::Unhandled
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        if let Some(ViewAction::FingerUp(up)) = actions.find_widget_action(self.view.widget_uid()).map(|a| a.cast()) {
            if !up.cancelled && up.is_over && !up.is_sweep && up.device.is_primary_hit() {
                if let Some(row) = self.row() { cx.action(JournalAction::Select(row.key.clone())); }
            }
        }
        cx.extend_actions(actions);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabJournalPanel {
    #[deref] view: View,
    #[rust] revision: Option<u64>,
    #[rust] navigation: Option<u64>,
}

impl Widget for FabJournalPanel {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !scope.data.get::<AppState>().is_some_and(|s| s.ui.on_screen(super::editors::Editor::Journal)) { return }
        self.view.handle_event(cx, event, scope);
        let Event::Actions(actions) = event else { return };
        let page = &scope.data.get::<AppState>().unwrap().journal;
        let actor = self.view.drop_down(cx, ids!(filters.actor)).selected(actions);
        let kind = self.view.drop_down(cx, ids!(filters.kind)).selected(actions);
        if actor.is_some() || kind.is_some() {
            cx.action(JournalAction::Filter { actor: actor.unwrap_or(page.actor), kind: kind.unwrap_or(page.kind) });
        }
        if self.view.button(cx, ids!(pages.older)).clicked(actions) { cx.action(JournalAction::Older); }
        if self.view.button(cx, ids!(pages.newer)).clicked(actions) { cx.action(JournalAction::Newer); }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get_mut::<AppState>() else { return DrawStep::done() };
        state.journal.drawn = true;
        let page = &state.journal;
        let compact = cx.peek_walk_turtle(walk).size.x < 350.0;
        if self.revision != Some(page.revision) {
            self.revision = Some(page.revision);
            self.view.drop_down(cx, ids!(filters.actor)).set_selected_item(cx, page.actor);
            self.view.drop_down(cx, ids!(filters.kind)).set_selected_item(cx, page.kind);
            for (path, text) in [(ids!(health).as_slice(), page.health.as_str()), (ids!(message).as_slice(), page.message.as_str())] {
                self.view.label(cx, path).set_text(cx, text);
                self.view.widget(cx, path).set_visible(cx, !text.is_empty());
            }
            self.view.widget(cx, ids!(detail)).set_visible(cx, page.selected.is_some());
            self.view.label(cx, ids!(detail.text)).set_text(cx, &page.detail);
            self.view.widget(cx, ids!(pages)).set_visible(cx, page.newer || page.older);
            self.view.widget(cx, ids!(pages.newer)).set_visible(cx, page.newer);
            self.view.widget(cx, ids!(pages.older)).set_visible(cx, page.older);
        }
        if self.navigation != Some(page.navigation) {
            self.view.portal_list(cx, ids!(list)).set_first_id_and_scroll(0, 0.0);
            self.navigation = Some(page.navigation);
        }
        let rows = page.rows.clone();
        let selected = page.selected.clone();
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let Some(mut list) = step.borrow_mut::<PortalList>() else { continue };
            list.set_item_range(cx, 0, rows.len());
            while let Some(i) = list.next_visible_item(cx) {
                let Some(row) = rows.get(i) else { continue };
                let item = list.item(cx, i, live_id!(Row));
                if let Some(mut widget) = item.borrow_mut::<JournalItem>() {
                    widget.view.layout.flow = if compact { Flow::Down } else { Flow::right() };
                    if !widget.bound.as_ref().is_some_and(|(bound, index)| Arc::ptr_eq(bound, &rows) && *index == i) {
                        widget.view.label(cx, ids!(title)).set_text(cx, &row.title);
                        widget.view.label(cx, ids!(context)).set_text(cx, &row.context);
                        widget.bound = Some((rows.clone(), i));
                    }
                    widget.selected = selected.as_ref() == Some(&row.key);
                    let selected = widget.selected as u8 as f32;
                    widget.view.draw_bg.set_dyn_instance(cx, live_id!(selected), &[selected]);
                }
                item.draw_all(cx, &mut Scope::empty());
            }
        }
        DrawStep::done()
    }
}
