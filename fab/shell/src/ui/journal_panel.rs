//! The plate's journal. The app supplies a page and the selected detail from its reader worker.
use crate::api::AppState;
use makepad_widgets_core::*;
use makepad_code_editor::{CodeDocument, CodeEditor, CodeSession, diff::PreparedDiffDocument, session::PreparedView};
pub use makepad_code_editor::diff::{DiffRowKind, DiffRowSpec};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Prepared on the journal reader, including syntax tokens and the unwrapped editor layout.
pub struct JournalDiff {
    pub label: String,
    pub text: Option<(PreparedDiffDocument, PreparedView, usize)>,
}

impl JournalDiff {
    pub fn note(label: String) -> Self { Self { label, text: None } }
    pub fn prepare(name: &str, rows: &[DiffRowSpec], old: &str, new: &str) -> Result<Self, makepad_code_editor::diff::PrepareDiffError> {
        let document = CodeDocument::prepare_diff_for_path(name, rows, old, new)?;
        let first = document.metadata().rows.iter().position(|r| matches!(r.kind, Some(DiffRowKind::Added | DiffRowKind::Removed))).unwrap_or(0);
        let view = CodeSession::prepare_view(document.document(), None);
        Ok(Self { label: name.into(), text: Some((document, view, first)) })
    }
}

pub enum JournalDiffUpdate {
    Keep(usize),
    Prepared(JournalDiff),
}

#[derive(Clone)]
struct ShownDiff {
    item: LiveId,
    label: String,
    text: Option<(Rc<RefCell<CodeSession>>, usize)>,
}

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
    pub replay_status: String,
    pub replay_waiting: bool,
    pub through: Option<RecordKey>,
    pub count: usize,
    diffs: Rc<[ShownDiff]>,
    pub health: String,
    pub message: String,
    pub actor: usize,
    pub kind: usize,
    pub older: bool,
    pub newer: bool,
    pub revision: u64,
    pub navigation: u64,
}

impl JournalPage {
    pub fn reset(&mut self) {
        *self = Self { revision: self.revision + 1, navigation: self.navigation + 1, ..Self::default() };
    }

    pub fn diff_session(&self, index: usize) -> Option<makepad_code_editor::session::SessionId> {
        self.diffs.get(index)?.text.as_ref().map(|(session, _)| session.borrow().id())
    }

    pub fn set_diffs(&mut self, diffs: Vec<JournalDiffUpdate>) {
        // A new file can sort before an open diff. Keep that editor's widget as
        // well as its session, and recycle free widget slots for the new files.
        let retained: std::collections::HashSet<_> = diffs.iter().filter_map(|update| match update {
            JournalDiffUpdate::Keep(index) => self.diffs.get(*index).map(|d| d.item.0),
            JournalDiffUpdate::Prepared(_) => None,
        }).collect();
        let mut free = (1..).filter(|id| !retained.contains(id));
        self.diffs = diffs.into_iter().filter_map(|update| {
            let d = match update {
                JournalDiffUpdate::Keep(index) => return self.diffs.get(index).cloned(),
                JournalDiffUpdate::Prepared(d) => d,
            };
            let mut label = d.label;
            let text = d.text.and_then(|(document, view, first)| {
                match CodeSession::from_prepared(CodeDocument::from_prepared_diff(document), view) {
                    Ok(session) => Some((Rc::new(RefCell::new(session)), first)),
                    Err(_) => { label.push_str(" · Diff unavailable"); None }
                }
            });
            Some(ShownDiff { item: LiveId(free.next()?), label, text })
        }).collect();
    }
}

impl RecordKey {
    fn between(&self, anchor: Option<&RecordKey>, through: Option<&RecordKey>) -> bool {
        let Some(a) = anchor else { return false };
        let b = through.unwrap_or(a);
        let position = |k: &RecordKey| (k.damaged, k.number);
        self.folder == a.folder && (position(a).min(position(b))..=position(a).max(position(b))).contains(&position(self))
    }
}

#[derive(Clone, Debug)]
pub enum JournalAction {
    Filter { actor: usize, kind: usize },
    Select(RecordKey),
    Extend(RecordKey),
    Copy,
    Replay,
    CancelReplay,
    Older,
    Newer,
}

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    let DiffEditor = #(JournalDiffEditor::register_widget(vm))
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
        message := FabLabelDim{width: Fill height: Fit visible: false}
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
        copy_bar := View{visible: false width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}
            count := FabLabelDim{}
            copy := FabButton{text: "Copy as script"}
        }
        detail := ScrollYView{
            visible: false width: Fill height: Fill flow: Down spacing: 5
            FabHr{}
            replay_bar := View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 5
                replay := FabButton{text: "Replay from here"}
                cancel := FabButton{text: "Cancel" visible: false}
            }
            replay_status := FabLabelDim{width: Fill height: Fit visible: false}
            diffs := FlatList{width: Fill height: Fit flow: Down
                Document := View{width: Fill height: Fit flow: Down spacing: 3
                    name := FabLabel{width: Fill height: Fit}
                    editor := DiffEditor{width: Fill height: 172
                        editor +: {read_only: true show_gutter: true word_wrap: false empty_page_at_end: false
                            draw_bg +: {color: fab.color_editor}
                            draw_text +: {text_style: theme.font_code{font_size: 9.0}}
                        }
                    }
                }
            }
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
                if let Some(row) = self.row() {
                    cx.action(if up.modifiers.shift { JournalAction::Extend(row.key.clone()) } else { JournalAction::Select(row.key.clone()) });
                }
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
        if self.view.button(cx, ids!(detail.replay_bar.replay)).clicked(actions) { cx.action(JournalAction::Replay); }
        if self.view.button(cx, ids!(detail.replay_bar.cancel)).clicked(actions) { cx.action(JournalAction::CancelReplay); }
        if self.view.button(cx, ids!(copy_bar.copy)).clicked(actions) { cx.action(JournalAction::Copy); }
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
            self.view.widget(cx, ids!(detail)).set_visible(cx, !page.detail.is_empty() || !page.diffs.is_empty() || !page.replay_status.is_empty());
            self.view.widget(cx, ids!(detail.replay_bar.replay)).set_visible(cx, page.count == 1 && !page.replay_waiting);
            self.view.widget(cx, ids!(detail.replay_bar.cancel)).set_visible(cx, page.replay_waiting);
            self.view.label(cx, ids!(detail.replay_status)).set_text(cx, &page.replay_status);
            self.view.widget(cx, ids!(detail.replay_status)).set_visible(cx, !page.replay_status.is_empty());
            self.view.widget(cx, ids!(copy_bar)).set_visible(cx, page.count > 0);
            self.view.label(cx, ids!(copy_bar.count)).set_text(cx, &format!("{} {} selected", page.count, if page.count == 1 { "record" } else { "records" }));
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
        let diffs = page.diffs.clone();
        let anchor = page.selected.clone();
        let through = page.through.clone();

        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = step.borrow_mut::<FlatList>() {
                for diff in diffs.iter() {
                    let Some(item) = list.item(cx, diff.item, live_id!(Document)) else { continue };
                    item.label(cx, ids!(name)).set_text(cx, &diff.label);
                    let editor = item.widget(cx, ids!(editor));
                    editor.set_visible(cx, diff.text.is_some());
                    if let Some(mut editor) = editor.borrow_mut::<JournalDiffEditor>() { editor.bind(cx, &diff.text); }
                    item.draw_all(cx, &mut Scope::empty());
                }
                continue
            }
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
                    widget.selected = row.key.between(anchor.as_ref(), through.as_ref());
                    let selected = widget.selected as u8 as f32;
                    widget.view.draw_bg.set_dyn_instance(cx, live_id!(selected), &[selected]);
                }
                item.draw_all(cx, &mut Scope::empty());
            }
        }
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
struct JournalDiffEditor {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] editor: CodeEditor,
    #[rust] session: Option<Rc<RefCell<CodeSession>>>,
}

impl JournalDiffEditor {
    fn bind(&mut self, cx: &mut Cx, text: &Option<(Rc<RefCell<CodeSession>>, usize)>) {
        if let Some((session, first)) = text {
            if self.session.as_ref().is_none_or(|old| !Rc::ptr_eq(old, session)) {
                self.session = Some(session.clone());
                self.editor.center_line(cx, *first);
            }
        } else { self.session = None; }
    }
}

impl Widget for JournalDiffEditor {
    fn semantics(&self, cx: &Cx, node: &mut a11y_tree::Node) {
        if let Some(session) = &self.session { self.editor.semantics(cx, &session.borrow(), node); }
    }
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Some(session) = &self.session { self.editor.handle_event(cx, event, scope, &mut session.borrow_mut()); }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        if let Some(session) = &self.session {
            self.editor.draw_walk_editor(cx, &mut session.borrow_mut(), walk);
            self.area = self.editor.area();
        }
        DrawStep::done()
    }
}
