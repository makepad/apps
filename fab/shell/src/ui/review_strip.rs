//! Review the exact proposal revision shown on each row. Text work belongs on the pool.
use super::journal_panel::{bind_diff_editor, JournalDiff, TextDiffError};
use super::widgets::section_rows;
use fab_elec_view::snapshot::ElecLive;
use makepad_code_editor::{CodeDocument, CodeSession};
use makepad_widgets_core::makepad_platform::thread::{checkpoint, Class, TaskHandle};
use makepad_widgets_core::{button::ButtonAction, tip::TipWidgetRefExt};
use makepad_widgets_core::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::{Arc, Weak}};
use fab_elec_core::Severity;
use fab_elec_design::By;
use fab_elec_view::{snapshot::{ProposalAuthor, ProposalDoc, ProposalId, ProposalState, ProposalView}, ViewAction};
use makepad_git::diff::{diff_lines_bounded, DiffOp};

struct Row {
    id: ProposalId,
    shown: u64,
    author: String,
    label: Arc<str>,
    state: String,
    checks: Option<(usize, usize, bool)>,
    check_enabled: Option<bool>,
    accept_tip: Option<&'static str>,
}

impl Row {
    fn of(view: &ProposalView) -> Self {
        let author = match &view.by {
            ProposalAuthor::Local(By::Person) => "You".into(),
            ProposalAuthor::Local(By::Ai { .. }) => "AI".into(),
            ProposalAuthor::Local(By::Agent { .. }) => "Agent".into(),
            ProposalAuthor::Local(By::Disk) => "Disk".into(),
            ProposalAuthor::Peer { label } => format!("{label} (peer)"),
        };
        let checks = view.checks.as_ref().map(|c| {
            let count = |level| c.counts.iter().filter(|((_, s), _)| *s == level).map(|(_, n)| n).sum();
            (count(Severity::Error), count(Severity::Warning), c.pending)
        });
        let (state, accept_tip) = match &view.state {
            ProposalState::Unchecked => ("Text only, not checked".into(), Some("Check it first")),
            ProposalState::Checking => ("Checking…".into(), checks.is_none().then_some("Checking…")),
            ProposalState::Ready => (String::new(), None),
            ProposalState::Stale(why) => (format!("Out of date: {why}"), Some("Out of date")),
        };
        Self { id: view.id, shown: view.shown, author, label: view.label.clone(), checks, state, accept_tip,
            check_enabled: matches!(view.by, ProposalAuthor::Peer { .. }).then_some(view.state == ProposalState::Unchecked) }
    }

    fn check(&self) -> Option<ViewAction> {
        (self.check_enabled == Some(true)).then_some(ViewAction::CheckProposal(self.id))
    }

    fn decide(&self, accept: bool) -> Option<ViewAction> {
        (!accept || self.accept_tip.is_none()).then_some(ViewAction::ProposalDecision { id: self.id, shown: self.shown, accept })
    }
}

fn document_count(n: usize) -> String {
    format!("in {n} document{}", if n == 1 { "" } else { "s" })
}

// Count the same changed lines as the expanded editor, without building editor rows or syntax tokens.
fn document_summary(docs: &[ProposalDoc], current: &dyn Fn() -> bool) -> Option<String> {
    let (mut added, mut removed) = (0, 0);
    for doc in docs {
        if !current() { return None; }
        match (doc.before.as_deref(), doc.after.as_deref()) {
            (None, Some(text)) => added += text.lines().count(),
            (Some(text), None) => removed += text.lines().count(),
            (Some(before), Some(after)) => {
                let diff = diff_lines_bounded(before, after, &Default::default(), &|| !current());
                for op in diff.ops {
                    match op {
                        DiffOp::Insert { len, .. } => added += len,
                        DiffOp::Delete { len, .. } => removed += len,
                        DiffOp::Equal { .. } => {}
                    }
                }
            }
            (None, None) => {}
        }
    }
    current().then(|| format!("+{added} −{removed} {}", document_count(docs.len())))
}

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    let Band = View{
        width: Fill height: Fit flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 8
        padding: Inset{left: 12 right: 8 top: 4 bottom: 4}
        show_bg: true draw_bg +: {color: fab.color_header}
    }
    let Strip = #(ReviewStrip::register_widget(vm))
    mod.widgets.ReviewStrip = set_type_default() do Strip{
        width: Fill height: Fit flow: Down
        row_template: View{
            width: Fill height: Fit flow: Down
            band := Band{
                chip := RoundedView{
                    width: Fit height: Fit padding: Inset{left: 5 right: 5 top: 2 bottom: 2}
                    draw_bg +: {color: fab.color_header border_color: fab.color_border border_size: 1.0 border_radius: fab.radius}
                    author := FabLabel{}
                }
                label := FabLabel{width: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}}
                state := FabLabelDim{width: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}}
                errors := FabLabel{draw_text +: {color: fab.color_error}}
                warnings := FabLabel{draw_text +: {color: fab.color_warning}}
                ok := FabLabel{text: "No problems" draw_text +: {color: fab.color_ok}}
                pending := FabLabelDim{text: "checks still running"}
                summary := FabLabelDim{}
                review := FabButton{text: "Review"}
                check := FabButton{text: "Check it"}
                accept_tip := FabTip{accept := FabButton{text: "Accept"}}
                decline := FabButton{text: "Decline"}
            }
            content := View{width: Fill height: Fit flow: Down}
            SolidView{width: Fill height: 1 draw_bg +: {color: fab.color_border}}
        }
        doc_template: View{
            width: Fill height: Fit flow: Down
            padding: Inset{left: 12 right: 8 top: 4 bottom: 4}
            label := FabLabel{}
            diff := View{visible: false width: Fill height: Fit editor := mod.widgets.FabJournalDiffEditor{}}
        }
        notice := Band{
            visible: false
            note := FabLabel{width: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}}
            dismiss := FabButton{text: "Dismiss"}
        }
        list := View{width: Fill height: Fit flow: Down
            content := View{width: Fill height: Fit flow: Down}
        }
    }
}

fn instance(cx: &mut Cx, template: &ScriptObjectRef) -> WidgetRef {
    cx.with_vm(|vm| WidgetRef::script_from_value(vm, template.as_object().into()))
}

fn same_arc<T: ?Sized>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn same_doc(a: &ProposalDoc, b: &ProposalDoc) -> bool {
    a.name == b.name && same_arc(a.before.as_ref(), b.before.as_ref()) && same_arc(a.after.as_ref(), b.after.as_ref())
}

// A request lives exactly as long as its displayed text key.
struct Job<T>(Option<TaskHandle<T>>);

impl<T: Send + 'static> Job<T> {
    fn start(cx: &mut Cx, f: impl FnOnce() -> T + Send + 'static) -> Self {
        match cx.task_pool().submit(Class::Visible, f) {
            Ok(handle) => Self(Some(handle)),
            Err(error) => { log!("fab.review: {error}"); Self(None) }
        }
    }

    fn take(&mut self) -> Option<Result<T, makepad_widgets_core::makepad_platform::thread::TaskError>> {
        let result = self.0.as_mut()?.try_take()?;
        self.0 = None;
        Some(result)
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        if let Some(handle) = &self.0 { handle.cancel(); }
    }
}

struct Document {
    key: ProposalDoc,
    widget: WidgetRef,
    job: Job<Result<JournalDiff, TextDiffError>>,
}

impl Document {
    fn label(&self, cx: &mut Cx, name: &str, status: &str) {
        let presence = match (&self.key.before, &self.key.after) {
            (None, Some(_)) => " · new",
            (Some(_), None) => " · removed",
            _ => "",
        };
        self.widget.label(cx, ids!(label)).set_text(cx, &format!("{name}{presence}{status}"));
    }

    fn new(cx: &mut Cx, template: &ScriptObjectRef, key: &ProposalDoc) -> Self {
        let doc = key.clone();
        let job = Job::start(cx, move || JournalDiff::text(&doc.name, doc.before.as_deref().unwrap_or(""),
            doc.after.as_deref().unwrap_or(""), &|| checkpoint().is_ok()));
        let document = Self { key: key.clone(), widget: instance(cx, template), job };
        let status = if document.job.0.is_some() { " · Preparing diff…" } else { " · Diff unavailable" };
        document.label(cx, &key.name, status);
        document
    }

    fn poll(&mut self, cx: &mut Cx) {
        let Some(result) = self.job.take() else { return };
        if let Ok(Ok(diff)) = result {
            if let Some((doc, view, first)) = diff.text {
                if let Ok(session) = CodeSession::from_prepared(CodeDocument::from_prepared_diff(doc), view) {
                    let editor = self.widget.widget(cx, ids!(diff.editor));
                    bind_diff_editor(cx, &editor, Rc::new(RefCell::new(session)), first);
                    self.widget.view(cx, ids!(diff)).set_visible(cx, true);
                    self.label(cx, &diff.label, "");
                    return;
                }
            }
        }
        self.label(cx, &self.key.name, " · Diff unavailable");
    }
}

struct ShownRow {
    bound: Weak<ProposalView>,
    model: Row,
    widget: WidgetRef,
    docs: Arc<Vec<ProposalDoc>>,
    summary: String,
    count: Job<Option<String>>,
    expanded: bool,
    editors: HashMap<String, Document>,
    // A check summary may change between pointer-down and click. Keep the press's drawn revision.
    pressed: HashMap<WidgetUid, ViewAction>,
}

impl ShownRow {
    fn new(cx: &mut Cx, template: &ScriptObjectRef, proposal: &Arc<ProposalView>) -> Self {
        let mut row = Self { bound: Arc::downgrade(proposal), model: Row::of(proposal), widget: instance(cx, template),
            docs: proposal.docs.clone(), summary: String::new(), count: Job(None),
            expanded: false, editors: HashMap::new(), pressed: HashMap::new() };
        row.count_lines(cx);
        row.header(cx);
        row
    }

    fn count_lines(&mut self, cx: &mut Cx) {
        let docs = self.docs.clone();
        self.count = Job::start(cx, move || document_summary(&docs, &|| checkpoint().is_ok()));
        self.summary = document_count(self.docs.len());
    }

    fn header(&self, cx: &mut Cx) {
        let band = self.widget.widget(cx, ids!(band));
        band.label(cx, ids!(chip.author)).set_text(cx, &self.model.author);
        band.label(cx, ids!(label)).set_text(cx, &self.model.label);
        band.label(cx, ids!(state)).set_text(cx, &self.model.state);
        band.widget(cx, ids!(state)).set_visible(cx, !self.model.state.is_empty());
        let (errors, warnings, pending) = self.model.checks.unwrap_or_default();
        let has_problems = errors > 0 || warnings > 0;
        for (id, count, word) in [(ids!(errors), errors, "error"), (ids!(warnings), warnings, "warning")] {
            let field = band.label(cx, id);
            if has_problems {
                field.set_text(cx, &format!("{count} {word}{}", if count == 1 { "" } else { "s" }));
            }
            field.set_visible(cx, has_problems);
        }
        band.widget(cx, ids!(ok)).set_visible(cx, self.model.checks.is_some() && !has_problems);
        band.widget(cx, ids!(pending)).set_visible(cx, pending);
        band.label(cx, ids!(summary)).set_text(cx, &self.summary);
        let check = band.button(cx, ids!(check));
        check.set_visible(cx, self.model.check_enabled.is_some());
        check.set_enabled(cx, self.model.check_enabled == Some(true));
        band.button(cx, ids!(accept_tip.accept)).set_enabled(cx, self.model.accept_tip.is_none());
        band.tip(cx, ids!(accept_tip)).set_text(self.model.accept_tip.unwrap_or(""));
        for (path, action) in [(ids!(accept_tip.accept).as_slice(), self.model.decide(true)),
            (ids!(decline), self.model.decide(false)), (ids!(check), self.model.check())] {
            band.widget(cx, path).set_action_data(action);
        }
    }

    fn documents(&mut self, cx: &mut Cx, template: &ScriptObjectRef) {
        let mut old = std::mem::take(&mut self.editors);
        let mut children = Vec::new();
        if self.expanded {
            for (i, key) in self.docs.iter().enumerate() {
                let doc = old.remove(&key.name).filter(|d| same_doc(&d.key, key))
                    .unwrap_or_else(|| Document::new(cx, template, key));
                children.push((LiveId(i as u64 + 1), doc.widget.clone()));
                self.editors.insert(key.name.clone(), doc);
            }
        }
        section_rows(cx, &self.widget, children);
        self.widget.button(cx, ids!(band.review)).set_text(cx, if self.expanded { "Hide review" } else { "Review" });
    }

    fn update(&mut self, cx: &mut Cx, doc_template: &ScriptObjectRef, view: &Arc<ProposalView>) {
        if self.bound.as_ptr() == Arc::as_ptr(view) { return }
        let changed = !Arc::ptr_eq(&self.docs, &view.docs) && (self.docs.len() != view.docs.len()
            || !self.docs.iter().zip(view.docs.iter()).all(|(a, b)| same_doc(a, b)));
        self.docs = view.docs.clone();
        if changed { self.count_lines(cx); }
        if self.expanded && changed { self.documents(cx, doc_template); }
        self.model = Row::of(view);
        self.header(cx);
        self.bound = Arc::downgrade(view);
    }

    fn poll(&mut self, cx: &mut Cx) -> bool {
        if let Some(Ok(Some(summary))) = self.count.take() {
            self.summary = summary;
            self.widget.label(cx, ids!(band.summary)).set_text(cx, &self.summary);
        }
        let mut pending = self.count.0.is_some();
        for editor in self.editors.values_mut() {
            editor.poll(cx);
            pending |= editor.job.0.is_some();
        }
        pending
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct ReviewStrip {
    #[deref] view: View,
    #[live] row_template: ScriptObjectRef,
    #[live] doc_template: ScriptObjectRef,
    #[rust] rows: HashMap<u64, ShownRow>,
    #[rust] notice: Option<Arc<str>>,
    #[rust] busy: bool,
}

impl ReviewStrip {
    pub(super) fn sync(&mut self, cx: &mut Cx, proposals: &[Arc<ProposalView>], notice: Option<Arc<str>>) {
        if !same_arc(self.notice.as_ref(), notice.as_ref()) {
            self.view.view(cx, ids!(notice)).set_visible(cx, notice.is_some());
            if let Some(text) = &notice { self.view.label(cx, ids!(notice.note)).set_text(cx, text); }
            self.notice = notice;
        }
        let mut old = std::mem::take(&mut self.rows);
        let mut children = Vec::with_capacity(proposals.len());
        for proposal in proposals {
            let mut row = old.remove(&proposal.id.0).unwrap_or_else(|| ShownRow::new(cx, &self.row_template, proposal));
            row.update(cx, &self.doc_template, proposal);
            self.busy |= row.count.0.is_some() || row.expanded;
            children.push((LiveId(proposal.id.0), row.widget.clone()));
            self.rows.insert(proposal.id.0, row);
        }
        let list = self.view.widget(cx, ids!(list));
        section_rows(cx, &list, children);
    }
}

impl Widget for ReviewStrip {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if self.busy && matches!(event, Event::Signal) {
            self.busy = false;
            for row in self.rows.values_mut() { self.busy |= row.poll(cx); }
        }
        let Event::Actions(actions) = event else { return };
        if self.view.button(cx, ids!(notice.dismiss)).clicked(actions) {
            if let Some(live) = cx.get_global_ref::<ElecLive>() {
                if same_arc(self.notice.as_ref(), live.ended_proposals.as_ref()) {
                    cx.get_global::<ElecLive>().ended_proposals = None;
                    self.view.redraw(cx);
                }
            }
        }
        let uid = self.widget_uid();
        for row in self.rows.values_mut() {
            let band = row.widget.widget(cx, ids!(band));
            if band.button(cx, ids!(review)).clicked(actions) {
                row.expanded = !row.expanded;
                row.documents(cx, &self.doc_template);
                self.busy |= row.expanded;
            }
            for path in [ids!(accept_tip.accept).as_slice(), ids!(decline), ids!(check)] {
                let button = band.widget(cx, path).widget_uid();
                for event in actions.filter_widget_actions(button) {
                    let Some(Some(command)) = event.data.as_deref().and_then(|d| d.downcast_ref::<Option<ViewAction>>()) else { continue };
                    match event.cast::<ButtonAction>() {
                        ButtonAction::Pressed(_) => { row.pressed.insert(button, command.clone()); }
                        ButtonAction::Released(_) => { row.pressed.remove(&button); }
                        ButtonAction::Clicked(_) => {
                            // Accessibility can activate a control with a click alone.
                            cx.widget_action(uid, row.pressed.remove(&button).unwrap_or_else(|| command.clone()));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_elec_view::snapshot::ProposalChecks;
    use makepad_widgets_core::widget::WidgetActionData;

    #[test]
    fn review_rows_bind_the_shown_revision_and_report_the_proposed_edits() {
        let doc = |name: &str, before: Option<&str>, after: Option<&str>| ProposalDoc {
            name: name.into(), before: before.map(Arc::from), after: after.map(Arc::from),
        };
        let mut view = ProposalView {
            id: ProposalId(17), shown: 3, slot: "schematic".into(), label: "Sense input".into(),
            by: ProposalAuthor::Peer { label: "Partner".into() }, state: ProposalState::Unchecked,
            docs: Arc::new(vec![doc("brief.req.splash", None, Some("one\ntwo\n")),
                doc("board.ckt.splash", Some("keep\nold\n"), Some("keep\nnew\n")),
                doc("old.req.splash", Some("remove\n"), None)]),
            design: None, created: Arc::default(), checks: None,
        };
        let unchecked = Row::of(&view);
        assert_eq!((&*unchecked.author, &*unchecked.state), ("Partner (peer)", "Text only, not checked"), "peer text names its origin and verification state");
        assert_eq!(unchecked.check(), Some(ViewAction::CheckProposal(view.id)), "the unchecked peer offers a local check of its own id");
        assert!(unchecked.decide(true).is_none() && unchecked.accept_tip == Some("Check it first"), "unchecked text explains its disabled Accept");
        view.state = ProposalState::Checking;
        let first = Row::of(&view);
        assert!(first.check_enabled == Some(false) && first.check().is_none(), "the peer check stays present and disabled during checking");
        assert!(first.decide(true).is_none() && first.accept_tip == Some("Checking…"), "first verification disables Accept");
        view.checks = Some(Arc::new(ProposalChecks { counts: Default::default(), pending: true }));
        assert!(Row::of(&view).checks == Some((0, 0, true)) && Row::of(&view).decide(true).is_some(),
            "a recheck with shown checks permits a parked accept and reports pending work");
        view.by = ProposalAuthor::Local(By::Ai { turn: 1, call: 1 });
        view.state = ProposalState::Ready;
        let ready = Row::of(&view);
        assert!(ready.author == "AI" && ready.state.is_empty() && ready.check_enabled.is_none(), "ready local work has no peer check or extra state label");
        view.id = ProposalId(18);
        view.shown += 1;
        for accept in [true, false] {
            assert_eq!(ready.decide(accept), Some(ViewAction::ProposalDecision { id: ProposalId(17), shown: 3, accept }),
                "both decisions retain the row's drawn id and revision");
        }
        view.state = ProposalState::Stale("circuit changed".into());
        let stale = Row::of(&view);
        assert!(stale.state == "Out of date: circuit changed" && stale.accept_tip == Some("Out of date")
            && stale.decide(true).is_none() && stale.decide(false).is_some(), "stale work shows the reason and can still be declined");
        assert_eq!(document_summary(&view.docs, &|| true).as_deref(), Some("+3 −2 in 3 documents"),
            "created, replaced and removed lines count across documents, excluding equal lines");
        assert_eq!(document_summary(&view.docs[..1], &|| true).as_deref(), Some("+2 −0 in 1 document"), "a single document uses the singular");

        // Keep the same texts through a check update between press and release.
        view.state = ProposalState::Ready;
        let mut proposal = Arc::new(view);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut strip = cx.with_vm(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[makepad_widgets_fab::fab_mod]);
            crate::theme::script_mod(vm);
            makepad_code_editor::script_mod(vm);
            crate::ui::script_mod_kit(vm);
            super::super::journal_panel::script_mod(vm);
            super::script_mod(vm);
            ReviewStrip::script_new_with_default(vm)
        });
        strip.sync(&mut cx, std::slice::from_ref(&proposal), None);
        let id = proposal.id.0;
        let row = &strip.rows[&id];
        assert!(row.editors.is_empty(), "a collapsed row owns no prepared editor or diff job");
        let review = row.widget.widget(&cx, ids!(band.review));
        let click = cx.capture_actions(|cx| cx.widget_action(review.widget_uid(), ButtonAction::Clicked(Default::default())));
        strip.handle_event(&mut cx, &Event::Actions(click), &mut Scope::empty());
        let row = &strip.rows[&id];
        let doc = proposal.docs[0].name.clone();
        let editor = row.editors[&doc].widget.widget_uid();
        let accept = row.widget.widget(&cx, ids!(band.accept_tip.accept));
        let press = |cx: &mut Cx, button: ButtonAction| {
            let mut data = WidgetActionData::default();
            data.set_box(accept.action_data().expect("drawn Accept has a proposal binding"));
            cx.capture_actions(|cx| cx.widget_action_with_data(&data, accept.widget_uid(), button))
        };
        let start = press(&mut cx, ButtonAction::Pressed(Default::default()));
        strip.handle_event(&mut cx, &Event::Actions(start), &mut Scope::empty());
        let expected = ViewAction::ProposalDecision { id: proposal.id, shown: proposal.shown, accept: true };
        Arc::make_mut(&mut proposal).shown += 1;
        strip.sync(&mut cx, std::slice::from_ref(&proposal), None);
        assert_eq!(strip.rows[&id].editors[&doc].widget.widget_uid(), editor, "a revision with the same texts keeps its diff editor");
        let end = press(&mut cx, ButtonAction::Clicked(Default::default()));
        let emitted = cx.capture_actions(|cx| strip.handle_event(cx, &Event::Actions(end), &mut Scope::empty()));
        let decisions: Vec<_> = emitted.iter().filter_map(|a| a.as_widget_action()?.action.downcast_ref::<ViewAction>()).collect();
        assert_eq!(decisions, [&expected], "a check update during the press sends exactly the revision the person pressed");
    }
}
