//! Round, Chamfer, Pull, Hole and Shell each take one number, dragged at a handle on the pick or
//! typed in its box. The worker reads the plan from the picks ([`fab_ai::round::Plan`]); its template
//! writes the changes for any value, so each drag step previews the batch the release commits
//! (one `FabModel::apply`, one undo step), and the AI's `fab.round` and `fab.pull` write the same.
//!
//! The command shows as a parameter of the part it is on (`<instance>/@round`,
//! [`fab::params::CommandView`]): the part's handles give way to its arrow, which drags out of the
//! material from the pick, one millimetre of value per millimetre. A part drawn from its field
//! follows the drag in its field (compiled live, nothing meshed); any other builds a draft of the
//! batch on the model worker, the newest value only. After its first commit a round that wrote a
//! new statement drags that statement's own value; a pull is planned again where its face is now
//! (its value the face's travel from there). Esc ends it.
//! Repeat Last remembers the person's successful commit and sends that value through the same
//! handle commit when the worker has planned the command on the new picks.
//!
//! The kernel's verdict is the drag's stop, as for a part's value ([`fab::params::DragCap`]): past
//! a value whose draft was refused the drag holds at the last that built, and the values between
//! are tried; a value let go before its draft said is committed by the worker, or, refused, the
//! nearest that builds ([`model_host::Job::Command`]), and the view says where it was held.
//!
//! Cost: nothing at rest; per drag step one change written and the existing preview or live
//! compile; the command's handle is one more parameter drawn. The plan is one worker call when the
//! command starts. A refused value costs its draft and up to a dozen more on the worker (the
//! search halves the span to the value's precision); the UI thread does no more.

use super::*;
use fab::params::{BevelStyle, ParamAction, ParamKind, ParamValue};
use fab::tools::picks::Repeat;
use fab_ai::round::{FilletMode, Op};

/// The command's site in its key.
pub(super) const SITE: &str = "@round";

/// How long the arrow is at value 0, mm along the way out: it is there to grab.
const ARROW_MM: f64 = 4.0;

/// The name the strip and palette send for this operation.
fn command_name(op: Op) -> &'static str {
    match op {
        Op::Round => "round",
        Op::Chamfer => "chamfer",
        Op::Pull => "pull",
        Op::Hole => "hole",
        Op::Shell => "shell",
        Op::Offset => "offset",
        Op::Mirror => "mirror",
    }
}

fn op_label(op: Op) -> &'static str {
    match op {
        Op::Round => "Fillet",
        Op::Chamfer => "Chamfer",
        Op::Pull => "Pull",
        Op::Hole => "Hole",
        Op::Shell => "Shell",
        Op::Offset => "Offset",
        Op::Mirror => "Mirror",
    }
}

/// The worker operation for a pick command, including one saved for Repeat Last.
pub(super) fn operation(command: &str) -> Option<Op> {
    if command == "fillet" {
        return Some(Op::Round);
    }
    [Op::Round, Op::Chamfer, Op::Pull, Op::Shell, Op::Offset, Op::Mirror].into_iter().find(|&op| command_name(op) == command)
}

/// Outstanding worker plan request for [`App::round`].
#[derive(Clone, Debug)]
pub(super) struct RoundAsk {
    pub id: u64,
    pub op: Op,
    pub passive: bool,
    pub picks: Vec<String>,
}

/// Below this magnitude (mm), a bidirectional edge bevel clears back to sharp (`0 mm`).
const CLEAR_EPS: f64 = 0.05;

/// Pre-commit snapshot of a `RoundCmd` so post-operation `Tab` can preview and amend against the
/// exact pre-gesture base state without compounding Pull/Offset/Fillet/Chamfer operations.
#[derive(Clone)]
pub(super) struct RoundSnapshot {
    pub plan: fab_ai::round::Plan,
    pub chamfer: Option<fab_ai::round::Plan>,
    pub committed: Option<(fab_ai::round::CommittedBevel, Option<(bool, FilletMode, Option<f64>)>)>,
    pub fillet_mode: FilletMode,
    pub tension: f64,
    pub can_bevel_modes: bool,
    pub signed_param: Option<fab_model::params::Template>,
    pub key: String,
    pub start_v: f64,
    pub value: f64,
    pub decimals: usize,
    pub field: bool,
}

impl RoundSnapshot {
    pub(super) fn bidirectional(&self) -> bool {
        self.chamfer.is_some()
    }

    pub(super) fn effective_tension(&self) -> Option<f64> {
        if self.fillet_mode.supports_tension() && (self.tension - 0.50).abs() >= 1e-4 {
            Some((self.tension * 100.0).round() / 100.0)
        } else {
            None
        }
    }

    pub(super) fn resolve(&self, signed_v: f64) -> Option<(fab_model::params::Template, f64, bool)> {
        if !self.bidirectional() {
            return Some((self.plan.template.clone(), signed_v, false));
        }
        if let Some(tpl) = &self.signed_param {
            let v = if signed_v.abs() < CLEAR_EPS { 0.0 } else { signed_v };
            return Some((tpl.clone(), v, v == 0.0));
        }
        if let Some((bevel, current_style)) = &self.committed {
            if signed_v.abs() < CLEAR_EPS {
                return current_style.map(|_| (bevel.clear_template(), 0.0, true));
            }
            let want_chamfer = signed_v < 0.0;
            let abs_v = signed_v.abs();
            let want_mode = if want_chamfer { FilletMode::Round } else { self.fillet_mode };
            let want_tension = if want_chamfer { None } else { self.effective_tension() };
            let tpl = if *current_style == Some((want_chamfer, want_mode, want_tension)) {
                bevel.set_template(want_chamfer)
            } else {
                bevel.switch_template_with_mode(want_chamfer, want_mode, want_tension)
            };
            Some((tpl, abs_v, false))
        } else if signed_v >= CLEAR_EPS {
            let tpl = if self.can_bevel_modes {
                fab_ai::round::template_with_fillet_mode(&self.plan.template, self.fillet_mode, self.effective_tension())
            } else {
                self.plan.template.clone()
            };
            Some((tpl, signed_v, false))
        } else if signed_v <= -CLEAR_EPS {
            Some((self.chamfer.as_ref()?.template.clone(), -signed_v, false))
        } else {
            None
        }
    }

    pub(super) fn title(&self) -> String {
        if self.bidirectional() {
            if self.value < 0.0 {
                "Chamfer".to_string()
            } else {
                match self.fillet_mode {
                    FilletMode::Round => "Fillet".to_string(),
                    FilletMode::Chordal => "Chordal Fillet".to_string(),
                    FilletMode::G2 => "G2 Fillet".to_string(),
                    FilletMode::G3 => "G3 Fillet".to_string(),
                }
            }
        } else {
            self.plan.label.clone()
        }
    }
}

/// The command while it lasts.
pub(super) struct RoundCmd {
    op: Op,
    plan: fab_ai::round::Plan,
    /// Optional paired chamfer plan for bidirectional edge bevels (`+v` = Fillet, `-v` = Chamfer).
    chamfer: Option<fab_ai::round::Plan>,
    /// True when opened passively on edge selection rather than explicitly triggered by a toolbar.
    passive: bool,
    /// After committing a bidirectional edge bevel, holds `(CommittedBevel, current_style)` where
    /// `current_style` is `Some((is_chamfer, fillet_mode, tension))` or `None` (cleared sharp).
    committed: Option<(fab_ai::round::CommittedBevel, Option<(bool, FilletMode, Option<f64>)>)>,
    /// Active fillet cross-section profile (`Round`, `Chordal`, `G2`, `G3`) for exact edge bevels.
    fillet_mode: FilletMode,
    /// Active bevel profile tension (`0.05..=0.95`, `0.50` = equal-area circular) for `G2`/`G3`.
    tension: f64,
    /// True when exact B-rep edge fillet profile modes (`Chordal`, `G2`, `G3`, `tension`) apply.
    can_bevel_modes: bool,
    /// Present when re-editing a signed declared bevel parameter (`+v` = Fillet, `-v` = Chamfer,
    /// `0` = sharp), such as a sketch extrusion's `extrude*_top` / `extrude*_bottom` or `merged_seam`.
    signed_param: Option<fab_model::params::Template>,
    /// Keep the handle alive after a commit consumed its pick (e.g. a sharp edge becoming a bevel
    /// or a bevel cleared back to sharp) until the user clicks away or picks something else.
    keep_without_picks: bool,
    /// The key its handle's value goes by.
    key: String,
    /// The commit on its way: its call id, signed value (`+` fillet / `-` chamfer), and whether it
    /// is clearing back to `0 mm`.
    commit: Option<(u64, f64, bool)>,
}

impl RoundCmd {
    pub(super) fn is_committing(&self) -> bool {
        self.commit.is_some()
    }

    pub(super) fn is_passive(&self) -> bool {
        self.passive
    }

    pub(super) fn release_without_picks(&mut self) {
        self.keep_without_picks = false;
    }

    fn bidirectional(&self) -> bool {
        self.chamfer.is_some()
    }

    fn effective_tension(&self) -> Option<f64> {
        if self.fillet_mode.supports_tension() && (self.tension - 0.50).abs() >= 1e-4 {
            Some((self.tension * 100.0).round() / 100.0)
        } else {
            None
        }
    }

    fn active_bevel_style(&self) -> BevelStyle {
        let is_chamfer = if self.bidirectional() {
            self.plan.value < -1e-6 || (self.plan.value.abs() <= 1e-6 && self.op == Op::Chamfer)
        } else {
            self.op == Op::Chamfer
        };
        if is_chamfer {
            BevelStyle::Chamfer
        } else {
            match self.fillet_mode {
                FilletMode::Round => BevelStyle::Round,
                FilletMode::Chordal => BevelStyle::Chordal,
                FilletMode::G2 => BevelStyle::G2,
                FilletMode::G3 => BevelStyle::G3,
            }
        }
    }

    fn style_differs_from_committed(&self, signed_v: f64) -> bool {
        let Some((_, current_style)) = &self.committed else { return false };
        let want_chamfer = signed_v < 0.0;
        let want_mode = if want_chamfer { FilletMode::Round } else { self.fillet_mode };
        let want_tension = if want_chamfer { None } else { self.effective_tension() };
        *current_style != Some((want_chamfer, want_mode, want_tension))
    }

    fn kind(&self) -> ParamKind {
        if self.bidirectional() {
            return if self.plan.value < 0.0 || (self.plan.value == 0.0 && self.op == Op::Chamfer) {
                ParamKind::Length
            } else {
                ParamKind::Radius
            };
        }
        if self.plan.template.kind == fab_model::params::Kind::Radius { ParamKind::Radius } else { ParamKind::Length }
    }

    fn decimals(&self) -> usize {
        fab::params::precision(self.kind(), self.plan.step)
    }

    fn target_solid_id(&self) -> Option<String> {
        fn solid_from_writes(w: &fab_model::params::Writes) -> Option<String> {
            use fab_model::params::Writes;
            match w {
                Writes::After { solid, .. }
                | Writes::Replace { solid, .. }
                | Writes::Field { solid, .. } => Some(solid.clone()),
                Writes::Set { site } => site.split('.').next().map(str::to_string),
                Writes::Hoisted { then, .. } => solid_from_writes(then),
                _ => None,
            }
        }
        self.plan
            .then
            .as_ref()
            .and_then(|t| solid_from_writes(&t.writes))
            .or_else(|| solid_from_writes(&self.plan.template.writes))
    }

    /// Resolve a signed drag/typed value into `(template, template_value, is_clear)`.
    /// Returns `None` when the requested value represents the unchanged sharp (`0 mm`) state.
    fn resolve(&self, signed_v: f64) -> Option<(fab_model::params::Template, f64, bool)> {
        if !self.bidirectional() {
            return Some((self.plan.template.clone(), signed_v, false));
        }
        if let Some(tpl) = &self.signed_param {
            let v = if signed_v.abs() < CLEAR_EPS { 0.0 } else { signed_v };
            return Some((tpl.clone(), v, v == 0.0));
        }
        if let Some((bevel, current_style)) = &self.committed {
            if signed_v.abs() < CLEAR_EPS {
                return current_style.map(|_| (bevel.clear_template(), 0.0, true));
            }
            let want_chamfer = signed_v < 0.0;
            let abs_v = signed_v.abs();
            let want_mode = if want_chamfer { FilletMode::Round } else { self.fillet_mode };
            let want_tension = if want_chamfer { None } else { self.effective_tension() };
            let tpl = if *current_style == Some((want_chamfer, want_mode, want_tension)) {
                bevel.set_template(want_chamfer)
            } else {
                bevel.switch_template_with_mode(want_chamfer, want_mode, want_tension)
            };
            Some((tpl, abs_v, false))
        } else if signed_v >= CLEAR_EPS {
            let tpl = if self.can_bevel_modes {
                fab_ai::round::template_with_fillet_mode(&self.plan.template, self.fillet_mode, self.effective_tension())
            } else {
                self.plan.template.clone()
            };
            Some((tpl, signed_v, false))
        } else if signed_v <= -CLEAR_EPS {
            Some((self.chamfer.as_ref()?.template.clone(), -signed_v, false))
        } else {
            None
        }
    }
}

impl App {
    fn is_exact_object(&self, object: &str) -> bool {
        self.plate.as_ref().is_some_and(|ev| ev.objects.iter().any(|o| o.name == object && o.exact.is_some()))
    }

    fn pick_is_editable_bevel(&self, id: &str) -> bool {
        self.picks.iter().any(|p| p.id == id && p.editable_bevel)
    }

    /// Whether the current picks are compatible with starting `op` immediately.
    pub(super) fn round_picks_ready(&self, op: Op) -> bool {
        let picks = &self.state.picks.list;
        if picks.is_empty() {
            return false;
        }
        let editable_bevel_face = picks.len() == 1
            && picks[0].kind == "face"
            && self.pick_is_editable_bevel(&picks[0].id);
        match op {
            Op::Offset | Op::Mirror => true,
            Op::Pull => picks.iter().any(|p| p.kind == "face"),
            Op::Round => {
                editable_bevel_face
                    || picks.iter().any(|p| {
                        matches!(p.kind.as_str(), "edge" | "chain" | "vertex" | "crease" | "edges")
                            || !self.is_exact_object(&p.object)
                    })
            }
            Op::Chamfer => {
                editable_bevel_face
                    || picks.iter().any(|p| {
                        matches!(p.kind.as_str(), "edge" | "chain" | "vertex")
                            || !self.is_exact_object(&p.object)
                    })
            }
            Op::Hole | Op::Shell => picks.iter().any(|p| {
                p.kind == "face" || !self.is_exact_object(&p.object)
            }),
        }
    }

    /// Returns the picked ids when active picks lie on one part and either are edge/chain/crease/
    /// edges picks or a single editable bevel face, opening the direct Edge Bevel handle.
    pub(super) fn edge_bevel_picks_ready(&self) -> Option<Vec<String>> {
        let picks = &self.state.picks.list;
        let first = picks.first()?;
        if picks.iter().any(|p| p.object != first.object) {
            return None;
        }
        let all_edges = picks
            .iter()
            .all(|p| matches!(p.kind.as_str(), "edge" | "chain" | "vertex" | "crease" | "edges"));
        let existing_bevel = picks.len() == 1
            && first.kind == "face"
            && self.pick_is_editable_bevel(&first.id);
        if !all_edges && !existing_bevel {
            return None;
        }
        Some(picks.iter().map(|p| p.id.clone()).collect())
    }

    /// Automatically open a passive direct-manipulation Edge Bevel handle whenever edge(s) or an
    /// already-beveled edge strip on one part are picked in Edit shape mode.
    pub(super) fn edge_bevel_auto_start(&mut self, cx: &mut Cx) {
        if self.pending_modify.is_some() || !fab::tools::picks::active(&self.state) {
            return;
        }
        if self.round.as_ref().is_some_and(|r| r.is_committing() || (!r.passive && !matches!(r.op, Op::Round | Op::Chamfer))) {
            return;
        }
        if self.round_ask.as_ref().is_some_and(|a| !a.passive) {
            return;
        }
        let Some(ids) = self.edge_bevel_picks_ready() else { return };
        if self.round.as_ref().is_some_and(|r| r.plan.picks == ids) {
            return;
        }
        if self.round_ask.as_ref().is_some_and(|a| a.passive && a.picks == ids) {
            return;
        }
        if self.round.is_some() {
            self.round_end(cx);
        }
        let Some(host) = &mut self.host else { return };
        let id = host.edge_bevel_plan(ids.clone());
        self.round_ask = Some(RoundAsk { id, op: Op::Round, passive: true, picks: ids });
    }

    /// Repeat the last committed pick command (`op`, `value`) on the current picks.
    pub(super) fn round_repeat(&mut self, cx: &mut Cx, op: Op, value: f64) {
        if matches!(op, Op::Round | Op::Chamfer) {
            if let Some(r) = &self.round {
                if r.bidirectional() && r.committed.is_none() && self.state.picks.list.iter().map(|p| p.id.as_str()).eq(r.plan.picks.iter().map(String::as_str)) {
                    let max = r.plan.max;
                    let signed = if op == Op::Chamfer { -value.abs() } else { value.abs() }.clamp(-max, max);
                    let commit = ParamAction::Commit {
                        object: r.plan.object.clone(),
                        key: r.key.clone(),
                        value: ParamValue::Num(signed),
                    };
                    self.round_param(cx, &commit);
                    return;
                }
            }
        }
        if self.round_start(cx, op) {
            self.round_again = Some((op, value));
        }
    }

    /// Start a command on the picks (or the active part for whole-part ops like Offset/Mirror and
    /// non-exact Shell). When a required edge or face pick is missing, arms the pick filter so the
    /// user's next click immediately opens the live 3D drag handle.
    /// Returns true when a new plan was requested from the worker.
    pub(super) fn round_start(&mut self, cx: &mut Cx, op: Op) -> bool {
        self.round_again = None;
        self.pending_modify = None;
        // Fast-path: if a bidirectional edge bevel is already open (including right after a commit
        // when the sharp edge was consumed), switch directly between Fillet and Chamfer in place!
        if matches!(op, Op::Round | Op::Chamfer) {
            let swap_active = self.round.as_ref().is_some_and(|r| {
                r.bidirectional()
                    && (r.committed.is_some()
                        || r.signed_param.is_some()
                        || (!self.state.picks.list.is_empty()
                            && self.state.picks.list.iter().all(|p| r.plan.picks.contains(&p.id))))
            });
            if swap_active {
                let (object, key, current_v, committed, mode_changed) = {
                    let r = self.round.as_mut().unwrap();
                    let prev_mode = r.fillet_mode;
                    r.passive = false;
                    r.op = op;
                    if op == Op::Round {
                        r.fillet_mode = FilletMode::Round;
                    }
                    (
                        r.plan.object.clone(),
                        r.key.clone(),
                        r.plan.value,
                        r.committed.is_some() || r.signed_param.is_some(),
                        op == Op::Round && prev_mode != FilletMode::Round,
                    )
                };
                self.forget_drag();
                self.round_view(cx);
                if committed && current_v.abs() >= CLEAR_EPS {
                    let target = if op == Op::Chamfer { -current_v.abs() } else { current_v.abs() };
                    if (target - current_v).abs() > 1e-6 || mode_changed {
                        self.round_param(
                            cx,
                            &ParamAction::Commit { object, key, value: ParamValue::Num(target) },
                        );
                    }
                }
                return false;
            }
        }
        if self.round_picks_ready(op) {
            self.round_end(cx);
            let ids: Vec<String> = self.state.picks.list.iter().map(|p| p.id.clone()).collect();
            let Some(host) = &mut self.host else { return false };
            if matches!(op, Op::Round | Op::Chamfer) {
                let id = host.edge_bevel_plan(ids.clone());
                self.round_ask = Some(RoundAsk { id, op, passive: false, picks: ids });
            } else {
                let id = host.round_plan(ids.clone(), op);
                self.round_ask = Some(RoundAsk { id, op, passive: false, picks: ids });
            }
            return true;
        }
        let active_object = fab::ui::parts::active_part(&self.state).map(|i| self.state.plate.parts[i].object.clone());
        if let Some(obj) = active_object {
            let whole_ok = matches!(op, Op::Offset | Op::Mirror) || (op == Op::Shell && !self.is_exact_object(&obj));
            if whole_ok {
                self.round_end(cx);
                let Some(host) = &mut self.host else { return false };
                let target = format!("{}{obj}", fab_ai::round::OBJECT_TARGET_PREFIX);
                let id = host.round_plan(vec![target.clone()], op);
                self.round_ask = Some(RoundAsk { id, op, passive: false, picks: vec![target] });
                return true;
            }
        } else if matches!(op, Op::Offset | Op::Mirror) {
            let hint = match op {
                Op::Offset => "Select a part first to offset",
                Op::Mirror => "Select a part first to mirror",
                _ => "",
            };
            fab::tools::session::with(|s| s.hint = hint.into());
            fab::ui::redraw(cx, &[ids!(tool_overlay)]);
            return false;
        }
        // Arm pick-then-drag mode: switch to Edit shape with the matching pick filter so one click
        // immediately launches the 3D drag arrow.
        self.round_end(cx);
        self.pending_modify = Some(op);
        let filter = match op {
            Op::Round | Op::Chamfer => fab::tools::picks::PickFilter::EDGE_ONLY,
            Op::Pull | Op::Hole | Op::Shell => fab::tools::picks::PickFilter::FACE_ONLY,
            Op::Offset | Op::Mirror => fab::tools::picks::PickFilter::ANY,
        };
        self.state.picks.filter = filter;
        cx.action(ShellAction::SetTool(Tool::Select));
        cx.action(StageAction::Gizmo(GizmoMode::Shape));
        let hint = match op {
            Op::Round => "Fillet: click an edge or corner vertex to drag its radius (Esc cancels)",
            Op::Chamfer => "Chamfer: click an edge or corner vertex to drag its bevel (Esc cancels)",
            Op::Pull => "Pull: click a flat face to drag it (Esc cancels)",
            Op::Hole => "Hole: click a spot on a face to drill, then drag its diameter (Esc cancels)",
            Op::Shell => "Shell: click a face to leave open, then drag wall thickness (Esc cancels)",
            Op::Offset => "Offset: click a part to offset (Esc cancels)",
            Op::Mirror => "Mirror: click a face to mirror across (Esc cancels)",
        };
        fab::tools::session::with(|s| s.hint = hint.into());
        fab::ui::redraw(cx, &[ids!(tool_overlay), ids!(viewport)]);
        cx.redraw_all();
        false
    }

    /// The worker's bidirectional edge bevel plan asked as `id`.
    pub(super) fn edge_bevel_planned(&mut self, cx: &mut Cx, id: u64, plan: &Result<fab_ai::round::EdgeBevelPlan, String>) {
        let Some(ask) = self.round_ask.as_ref().filter(|a| a.id == id).cloned() else { return };
        self.round_ask = None;
        let eb = match plan {
            Ok(eb) => eb.clone(),
            Err(e) => {
                self.round_again = None;
                if !ask.passive {
                    let label = op_label(ask.op);
                    self.state.ui.notices.error(
                        NoticeView::Plate,
                        format!("{label} failed: {}", crate::modeling_failure_why(e)),
                    );
                    fab::tools::session::with(|s| s.hint.clear());
                    cx.redraw_all();
                }
                return;
            }
        };
        if ask.passive {
            if !fab::tools::picks::active(&self.state) {
                return;
            }
            let current: Vec<&str> = self.state.picks.list.iter().map(|p| p.id.as_str()).collect();
            let asked: Vec<&str> = ask.picks.iter().map(String::as_str).collect();
            if current != asked {
                return;
            }
        }
        // If chamfer was explicitly requested on a pick that does not support chamfer, surface why.
        if !ask.passive && ask.op == Op::Chamfer && eb.chamfer.is_none() {
            self.round_again = None;
            self.state.ui.notices.error(
                NoticeView::Plate,
                "Chamfer failed: chamfer is only supported on exact edges".into(),
            );
            fab::tools::session::with(|s| s.hint.clear());
            cx.redraw_all();
            return;
        }
        let instance = eb.round.object.split('/').next().unwrap_or(&eb.round.object).to_string();
        let key = format!("{instance}/{SITE}");
        if let Some(e) = self.state.plate.parts.iter().find(|p| p.object == eb.round.object).and_then(|p| p.element) {
            self.state.scene_state.select_only(e);
        }
        if !ask.passive {
            cx.action(ShellAction::SetTool(Tool::Select));
            cx.action(StageAction::Gizmo(GizmoMode::Shape));
            fab::tools::session::with(|s| s.hint = String::new());
        }
        let (committed, signed_param, initial_op, initial_mode, initial_tension) = match eb.existing {
            Some(fab_ai::round::ExistingBevel::Statement { bevel, chamfer }) => {
                let mode = bevel.mode;
                let tension = bevel.tension.unwrap_or(0.50);
                let style = (chamfer, mode, bevel.tension);
                (
                    Some((bevel, Some(style))),
                    None,
                    if ask.passive { if chamfer { Op::Chamfer } else { Op::Round } } else { ask.op },
                    mode,
                    tension,
                )
            }
            Some(fab_ai::round::ExistingBevel::SignedParam { template }) => (
                None,
                Some(template),
                if ask.passive { if eb.round.value < 0.0 { Op::Chamfer } else { Op::Round } } else { ask.op },
                FilletMode::Round,
                0.50,
            ),
            None => (None, None, ask.op, FilletMode::Round, 0.50),
        };
        if !self.round.as_ref().is_some_and(|r| r.op == initial_op && r.plan.picks == eb.round.picks) {
            self.round_rev += 1;
        }
        let r = self.round.insert(RoundCmd {
            op: initial_op,
            plan: eb.round,
            chamfer: eb.chamfer,
            passive: ask.passive,
            committed,
            fillet_mode: initial_mode,
            tension: initial_tension,
            can_bevel_modes: eb.supports_fillet_modes,
            signed_param,
            keep_without_picks: false,
            key,
            commit: None,
        });
        let again = self.round_again.take_if(|(again, _)| *again == ask.op).map(|(_, value)| {
            let v = if r.bidirectional() {
                let signed = if ask.op == Op::Chamfer { -value.abs() } else { value.abs() };
                signed.clamp(-r.plan.max, r.plan.max)
            } else {
                value.clamp(r.plan.min, r.plan.max)
            };
            ParamAction::Commit {
                object: r.plan.object.clone(),
                key: r.key.clone(),
                value: ParamValue::Num(v),
            }
        });
        self.round_view(cx);
        if let Some(commit) = again {
            self.round_param(cx, &commit);
        }
    }

    /// The worker's plan for the round asked as `id`.
    pub(super) fn round_planned(&mut self, cx: &mut Cx, id: u64, plan: &Result<fab_ai::round::Plan, String>) {
        let Some(ask) = self.round_ask.as_ref().filter(|a| a.id == id).cloned() else { return };
        let op = ask.op;
        self.round_ask = None;
        let plan = match plan {
            Ok(plan) => plan.clone(),
            Err(e) => {
                self.round_again = None;
                let label = op_label(op);
                self.state.ui.notices.error(
                    NoticeView::Plate,
                    format!("{label} failed: {}", crate::modeling_failure_why(e)),
                );
                fab::tools::session::with(|s| s.hint.clear());
                cx.redraw_all();
                return;
            }
        };
        let instance = plan.object.split('/').next().unwrap_or(&plan.object).to_string();
        let key = format!("{instance}/{SITE}");
        // its part selected, in Edit shape mode: where its handle shows
        if let Some(e) = self.state.plate.parts.iter().find(|p| p.object == plan.object).and_then(|p| p.element) {
            self.state.scene_state.select_only(e);
        }
        cx.action(ShellAction::SetTool(Tool::Select));
        cx.action(StageAction::Gizmo(GizmoMode::Shape));
        fab::tools::session::with(|s| s.hint = String::new());
        // planned again after a commit (a pull, where its face is now): its box stays as it was
        if !self.round.as_ref().is_some_and(|r| r.op == op && r.plan.picks == plan.picks) {
            self.round_rev += 1;
        }
        let r = self.round.insert(RoundCmd {
            op,
            plan,
            chamfer: None,
            passive: ask.passive,
            committed: None,
            fillet_mode: FilletMode::Round,
            tension: 0.50,
            can_bevel_modes: false,
            signed_param: None,
            keep_without_picks: false,
            key,
            commit: None,
        });
        let again = self.round_again.take_if(|(again, _)| *again == op).map(|(_, value)| ParamAction::Commit {
            object: r.plan.object.clone(),
            key: r.key.clone(),
            value: ParamValue::Num(value.clamp(r.plan.min, r.plan.max)),
        });
        let mirror_preview = (op == Op::Mirror && r.plan.then.is_some() && again.is_none()).then(|| ParamAction::Preview {
            object: r.plan.object.clone(),
            key: r.key.clone(),
            value: ParamValue::Num(r.plan.value),
        });
        self.round_view(cx);
        if let Some(commit) = again {
            self.round_param(cx, &commit);
        } else if let Some(preview) = mirror_preview {
            self.round_param(cx, &preview);
        }
    }

    /// The command's parameter and handle as the view draws them, from its plan.
    fn round_view(&mut self, cx: &mut Cx) {
        let Some(r) = &self.round else {
            self.state.params.command = None;
            cx.redraw_all();
            return;
        };
        let p = &r.plan;
        let on = |q: [f64; 3]| fab::tools::picks::on_plate(&self.state, &p.object, q);
        let along = |k: f64| [p.at[0] + p.dir[0] * k, p.at[1] + p.dir[1] * k, p.at[2] + p.dir[2] * k];
        let (handle, label, min, max) = if r.bidirectional() {
            // Positive values (+v) drag INWARD along `-p.dir` for Fillet; negative values (-v) drag
            // OUTWARD along `+p.dir` for Chamfer. Placing `to` at `ARROW_MM - v` and `from` 4 mm
            // further outward keeps `to - from = -p.dir * ARROW_MM` strictly inward at every value
            // while keeping the grip cleanly off the click spot at `v == 0`.
            let v = p.value;
            let grip = along(ARROW_MM - v);
            let tail = along(ARROW_MM - v + ARROW_MM);
            let one = along(ARROW_MM - v - 1.0);
            let handle = match (on(tail), on(grip), on(one)) {
                (Some(from), Some(to), Some(next)) => {
                    let rate = ((next[0] - to[0]).powi(2) + (next[1] - to[1]).powi(2) + (next[2] - to[2]).powi(2)).sqrt();
                    Some(fab::params::ParamHandle::Linear { from, to, rate })
                }
                _ => None,
            };
            (handle, "Edge bevel".to_string(), -p.max, p.max)
        } else {
            // Keep the handle arrow strictly along +p.dir even for signed values (Offset, Mirror, negative Pull).
            let arrow_len = if matches!(r.op, Op::Mirror) { ARROW_MM } else { (ARROW_MM + p.value).max(ARROW_MM) };
            let handle = match (on(p.at), on(along(1.0)), on(along(arrow_len))) {
                (Some(from), Some(one), Some(to)) => {
                    let rate = ((one[0] - from[0]).powi(2) + (one[1] - from[1]).powi(2) + (one[2] - from[2]).powi(2)).sqrt();
                    Some(fab::params::ParamHandle::Linear { from, to, rate })
                }
                _ => None,
            };
            (handle, p.label.clone(), p.min, p.max)
        };
        let param = fab::params::ParamView {
            key: r.key.clone(),
            label,
            group: String::new(),
            kind: r.kind(),
            unit: "mm".into(),
            value: fab::params::ParamValue::Num(p.value),
            formula: None,
            links: false,
            min,
            max,
            // a command's range is its kernel's: values past it do not build
            limits: [Some(min), Some(max)],
            step: p.step,
            choices: Vec::new(),
            declared: false,
            derived: false,
            detail: false,
            hint: p.says.replace('`', ""),
            objects: vec![p.object.clone()],
            handle,
            site: None,
            setting: None,
        };
        self.state.params.command = Some(fab::params::CommandView {
            object: p.object.clone(),
            param,
            says: p.says.replace('`', ""),
            rev: self.round_rev,
            passive: r.passive || r.bidirectional(),
            prefer_chamfer: r.op == Op::Chamfer,
            bevel_style: r.active_bevel_style(),
            can_bevel_modes: r.can_bevel_modes,
            bevel_tension: r.tension,
        });
        cx.redraw_all();
    }

    /// The command ends (Esc, another command, the plate switched): its handle goes.
    pub(super) fn round_end(&mut self, cx: &mut Cx) {
        self.round_again = None;
        self.pending_modify = None;
        if self.round.is_none() && self.round_ask.is_none() && self.state.params.command.is_none() {
            return;
        }
        self.round_ask = None;
        let committing = self.round.as_ref().is_some_and(RoundCmd::is_committing);
        if !committing && (self.step_view.command_draft || self.previewing || self.taper_shown) {
            if let Some(host) = &mut self.host {
                self.preview_floor = host.cancel_preview();
            }
            self.restore_committed(cx);
        }
        if let Some(r) = self.round.take() {
            if self.drag_cap.as_ref().is_some_and(|c| c.key() == r.key) {
                self.forget_drag();
            }
            self.state.params.pending.retain(|(k, _)| *k != r.key);
            if self.state.params.dragging.as_ref().is_some_and(|(k, _)| *k == r.key) {
                self.state.params.dragging = None;
                live_slice::set_drag_live(false);
            }
        }
        self.round_view(cx);
    }

    /// The picks changed: end any command whose picks were replaced or cleared while uncommitted,
    /// and automatically open a direct bidirectional Edge Bevel handle when edges on one part
    /// are selected.
    pub(super) fn round_picks(&mut self, cx: &mut Cx) {
        let should_end = self.round.as_ref().is_some_and(|r| {
            if r.is_committing() {
                return false;
            }
            let has_new_pick = self.state.picks.list.iter().any(|p| !r.plan.picks.contains(&p.id));
            let uncommitted_changed = r.committed.is_none()
                && r.signed_param.is_none()
                && r.plan.then.is_some()
                && self.state.picks.list.len() != r.plan.picks.len();
            let passive_cleared = !r.keep_without_picks && r.passive && self.state.picks.list.is_empty();
            has_new_pick || uncommitted_changed || passive_cleared
        });
        if should_end {
            self.round_end(cx);
        }
        if self.pending_modify.is_none() {
            self.edge_bevel_auto_start(cx);
        }
    }

    fn suspend_step_picking(&mut self) {
        if self.state.steps.marker.is_some() && !self.step_view.command_draft {
            self.step_view.command_draft = true;
            self.step_view.gen += 1;
            self.step_view.committed_gen = None;
            self.state.steps.installed = None;
            self.forget_view_points();
            self.filter_view_picks();
        }
    }

    /// Instant procedural bevel/chamfer mesh preview while dragging the bidirectional Edge Bevel
    /// handle on a sketch extrusion's top or bottom rim — covering:
    /// 1. Re-editing `SignedParam` (`extrude1_top` / `extrude1_bottom`),
    /// 2. Fresh sharp full-cap rim picks on smooth/closed extrusions, and
    /// 3. Re-editing an already-committed sole top/bottom cap bevel post-op on `extrude1_done`
    ///    (both right after commit and after clicking the existing bevel face).
    /// Returns `true` when the preview was rendered locally without invoking the B-rep worker.
    fn round_bevel_preview(&mut self, cx: &mut Cx, object: &str, value: &ParamValue, signed_v: f64) -> bool {
        use fab::api::{ShapeKind, SketchMake};
        let Some(r) = self.round.as_ref() else { return false };
        if !r.bidirectional()
            || r.fillet_mode != FilletMode::Round
            || self.step_view.scene.is_some()
            || self.test_view.scene.is_some()
            || self.state.steps.marker.is_some()
        {
            return false;
        }
        // 1. Existing sketch extrusion top/bottom bevel parameter (`extrude1_top` / `extrude1_bottom`).
        if let Some(fab_model::params::Template { writes: fab_model::params::Writes::Param { instance, name }, .. }) = &r.signed_param {
            let param_key = format!("{instance}/{name}");
            if let Some(PartAction::SketchRemake { instance, name, make }) = self.sketch_param(object, &param_key, value) {
                let live = fab::api::SketchLive { instance, splines: Vec::new(), remake: Some((name, make)) };
                if self.taper_preview(cx, &live) {
                    return true;
                }
            }
            return false;
        }
        let Some((inst, obj_solid)) = object.split_once('/') else { return false };
        let Some(solid_name) = obj_solid.strip_suffix("_done") else { return false };
        let Some((_, _, now_make)) = self
            .state
            .plate
            .sketch_solids
            .iter()
            .find(|(i, n, _)| i == inst && n == solid_name)
            .cloned()
        else {
            return false;
        };
        let (spline_ref, synth_spline);
        let (height, cur_top, cur_bot, cur_top_ch, cur_bot_ch, taper, twist) = match &now_make {
            SketchMake::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist, .. }
                if *height > 1e-4 =>
            {
                let Some(sp) = self.state.plate.sketches.iter().find(|s| s.instance == inst && s.name == *of) else {
                    return false;
                };
                spline_ref = sp.clone();
                (*height, *top, *bottom, *top_chamfer, *bottom_chamfer, *taper, *twist)
            }
            SketchMake::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist, .. }
                if holes.is_empty() && *height > 1e-4 =>
            {
                synth_spline = fab::tools::sketch::region_spline(inst, *z, outer);
                spline_ref = synth_spline;
                (*height, *top, *bottom, *top_chamfer, *bottom_chamfer, *taper, *twist)
            }
            _ => return false,
        };
        if spline_ref.plane.is_some() || !spline_ref.closed || spline_ref.points.len() < 3 {
            return false;
        }
        let sketch_opt = self
            .program
            .as_ref()
            .and_then(|(c, _)| plate_edit::sketch_of(c, inst))
            .map(|(_, sk, _)| sk);
        let (has_post_ops, sole_cap) = sketch_opt
            .as_ref()
            .map(|sk| (sk.has_post_ops(solid_name), sk.sole_cap_bevel_post_op(solid_name)))
            .unwrap_or((false, None));

        // Determine whether this drag targets the full top cap or full bottom cap rim.
        let all_top = if let Some((bevel, current_style)) = &r.committed {
            // 3. Re-editing an already-committed sole cap bevel post-op on `extrude1_done`
            //    (including immediately after clearing back to 0 mm sharp).
            if bevel.solid != obj_solid {
                return false;
            }
            let cap_is_top = if let Some(cap) = sole_cap {
                cap.is_top
            } else if current_style.is_none() && !has_post_ops {
                let Some(edges) = bevel.edges_expr.as_deref() else { return false };
                let Some(sk) = sketch_opt.as_ref() else { return false };
                let Some(is_top) = sk.cap_side_of_edges_expr(solid_name, edges) else { return false };
                is_top
            } else {
                return false;
            };
            if (cap_is_top && cur_top > 1e-4) || (!cap_is_top && cur_bot > 1e-4) {
                return false;
            }
            cap_is_top
        } else {
            // 2. Fresh sharp full-cap rim pick on an un-post-opped sketch extrusion.
            if has_post_ops || r.plan.picks.len() != 1 {
                return false;
            }
            let pick_id = r.plan.picks[0].as_str();
            let Some(pick) = self.state.picks.list.iter().find(|p| p.id == pick_id && p.object == object) else {
                return false;
            };
            if !matches!(pick.kind.as_str(), "edge" | "chain") || pick.outline.is_empty() {
                return false;
            }
            // Confirm every outline point lies on the top cap (y = z1) or bottom cap (y = z0) in model space.
            let z0 = spline_ref.z;
            let z1 = z0 + height;
            let is_top = pick.outline.iter().flatten().all(|p| (p[1] - z1).abs() <= 0.15);
            let is_bot = !is_top && pick.outline.iter().flatten().all(|p| (p[1] - z0).abs() <= 0.15);
            if (!is_top && !is_bot) || (is_top && cur_top > 1e-4) || (is_bot && cur_bot > 1e-4) {
                return false;
            }
            // Confirm the outline forms a closed loop covering the full cap bounding box (never a single
            // straight edge of a rectangle/polygon).
            let (mut olo, mut ohi) = ([f64::MAX; 2], [f64::MIN; 2]);
            let mut endpoints: Vec<[f64; 3]> = Vec::new();
            for poly in pick.outline.iter() {
                if poly.len() < 2 {
                    return false;
                }
                for p in poly {
                    let xy = [p[0], -p[2]];
                    olo[0] = olo[0].min(xy[0]);
                    olo[1] = olo[1].min(xy[1]);
                    ohi[0] = ohi[0].max(xy[0]);
                    ohi[1] = ohi[1].max(xy[1]);
                }
                endpoints.push(poly[0]);
                endpoints.push(poly[poly.len() - 1]);
            }
            let closed_loop = endpoints.iter().enumerate().all(|(i, a)| {
                endpoints.iter().enumerate().any(|(j, b)| {
                    i != j && ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)) <= 0.04
                })
            });
            if !closed_loop {
                return false;
            }
            let c = fab::tools::sketch::centre(&spline_ref.points);
            let (sn, cs) = if is_top { twist.to_radians().sin_cos() } else { (0.0, 1.0) };
            let (tx, ty) = if is_top { (taper[0], taper[1]) } else { (1.0, 1.0) };
            let (mut clo, mut chi) = ([f64::MAX; 2], [f64::MIN; 2]);
            for p in &spline_ref.points {
                let dx = (p[0] - c[0]) * tx;
                let dy = (p[1] - c[1]) * ty;
                let q = [c[0] + dx * cs - dy * sn, c[1] + dx * sn + dy * cs];
                clo[0] = clo[0].min(q[0]);
                clo[1] = clo[1].min(q[1]);
                chi[0] = chi[0].max(q[0]);
                chi[1] = chi[1].max(q[1]);
            }
            let cap_w = (chi[0] - clo[0]).max(0.0);
            let cap_h = (chi[1] - clo[1]).max(0.0);
            let out_w = (ohi[0] - olo[0]).max(0.0);
            let out_h = (ohi[1] - olo[1]).max(0.0);
            if cap_w <= 1e-3 || cap_h <= 1e-3 || (out_w - cap_w).abs() > cap_w * 0.1 + 1.0 || (out_h - cap_h).abs() > cap_h * 0.1 + 1.0 {
                return false;
            }
            is_top
        };

        // Stay within the geometric fit bound (including the 12-point spline ellipse curvature cap)
        // so overflowing drags fall through to the instant B-rep pre-check and engage `DragCap`
        // right at the kernel's exact limit.
        let scale = if all_top { taper } else { [1.0, 1.0] };
        let cap_limit = if let Some(ref text) = spline_ref.text {
            (text.size.abs() * 0.12).max(0.2)
        } else {
            match spline_ref.shape {
                Some(sh) if sh.kind == ShapeKind::Circle => {
                    let (rx, ry) = sh.radii();
                    fab_model::sketch::ellipse_bevel_limit(rx * scale[0], ry * scale[1])
                }
                Some(sh) if sh.kind == ShapeKind::Rect => {
                    (sh.size[0].abs() * scale[0]).min(sh.size[1].abs() * scale[1]) * 0.4
                }
                _ => {
                    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
                    for p in &spline_ref.points {
                        lo[0] = lo[0].min(p[0]);
                        lo[1] = lo[1].min(p[1]);
                        hi[0] = hi[0].max(p[0]);
                        hi[1] = hi[1].max(p[1]);
                    }
                    (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale[0].min(scale[1]) * 0.4
                }
            }
        };
        let most = (height * 0.4).min(cap_limit);
        if signed_v.abs() > most {
            return false;
        }
        let (next_top, next_top_ch, next_bot, next_bot_ch) = if all_top {
            (signed_v.abs(), signed_v < 0.0, cur_bot, cur_bot_ch)
        } else {
            (cur_top, cur_top_ch, signed_v.abs(), signed_v < 0.0)
        };
        let Some(plate) = self.plate.clone() else { return false };
        let prefix = format!("{inst}/");
        let mut ev = (*plate).clone();
        let (to_plate, rm) = if let Some(i) = plate.plate.parts.iter().position(|p| p.name == solid_name && p.object.starts_with(&prefix)) {
            let to_plate = plate.model_to_plate.get(i).copied();
            let Some(rm) = ev.render.get_mut(i) else { return false };
            (to_plate, rm)
        } else if let Some(i) = plate.plate.excluded.iter().position(|e| e.part.name == solid_name && e.part.object.starts_with(&prefix)) {
            let to_plate = Some(plate.plate.excluded[i].model_to_plate);
            let Some(rm) = ev.plate.excluded.get_mut(i).map(|e| &mut e.render) else { return false };
            (to_plate, rm)
        } else {
            return false;
        };
        let Some(mut mesh) = bevel_preview::extrude_mesh(
            &spline_ref,
            height,
            next_top,
            next_bot,
            next_top_ch,
            next_bot_ch,
            taper,
            twist,
        ) else {
            return false;
        };
        if let Some(m) = to_plate {
            bevel_preview::place_mesh(&mut mesh, &m);
        }
        *rm = mesh;
        let scene = plate_scene::build_preview(&ev, &self.status.name, self.model_scene.as_deref());
        self.taper_shown = true;
        cx.action(ShellAction::SceneUpdated { scene, frame: false });
        true
    }

    /// A value action of the command's handle or box: previewed or committed here. False: it is
    /// not the command's.
    pub(super) fn round_param(&mut self, cx: &mut Cx, a: &fab::params::ParamAction) -> bool {
        use fab::params::ParamAction as P;
        let Some(r) = &self.round else { return false };
        match a {
            P::SetBevelStyle(style) => {
                if !r.bidirectional() {
                    return false;
                }
                let (next_op, next_mode) = match style {
                    BevelStyle::Round => (Op::Round, FilletMode::Round),
                    BevelStyle::Chordal => (Op::Round, FilletMode::Chordal),
                    BevelStyle::G2 => (Op::Round, FilletMode::G2),
                    BevelStyle::G3 => (Op::Round, FilletMode::G3),
                    BevelStyle::Chamfer => (Op::Chamfer, FilletMode::Round),
                };
                if next_mode != FilletMode::Round && !r.can_bevel_modes {
                    return true;
                }
                let (object, key, current_v, committed) = {
                    let r = self.round.as_mut().unwrap();
                    r.passive = false;
                    r.op = next_op;
                    r.fillet_mode = next_mode;
                    (
                        r.plan.object.clone(),
                        r.key.clone(),
                        r.plan.value,
                        r.committed.is_some() || r.signed_param.is_some(),
                    )
                };
                self.forget_drag();
                self.round_view(cx);
                if committed && current_v.abs() >= CLEAR_EPS {
                    let target = if next_op == Op::Chamfer { -current_v.abs() } else { current_v.abs() };
                    self.round_param(
                        cx,
                        &P::Commit { object, key, value: ParamValue::Num(target) },
                    );
                }
                true
            }
            P::SetBevelTension { tension, commit } => {
                if !r.can_bevel_modes || !r.fillet_mode.supports_tension() {
                    return true;
                }
                let clamped = tension.clamp(0.05, 0.95);
                let (object, key, current_v, committed) = {
                    let r = self.round.as_mut().unwrap();
                    r.passive = false;
                    r.tension = clamped;
                    (r.plan.object.clone(), r.key.clone(), r.plan.value, r.committed.is_some())
                };
                self.forget_drag();
                self.round_view(cx);
                if committed && current_v >= CLEAR_EPS {
                    let action = if *commit {
                        P::Commit { object, key, value: ParamValue::Num(current_v) }
                    } else {
                        P::Preview { object, key, value: ParamValue::Num(current_v) }
                    };
                    self.round_param(cx, &action);
                }
                true
            }
            P::Preview { object, key, value } if *key == r.key => {
                let Some(v) = value.num() else { return true };
                let resolved = r.resolve(v);
                let start = fab::params::ParamValue::Num(r.plan.value);
                let key = key.clone();
                // The drag learns how far the command builds, as a part's value's drag does: past a
                // value the kernel refused it holds at the last that built, and the values between
                // are tried (`cap_step`), so it stops where the kernel says, on any part.
                if self.drag_cap.as_ref().is_none_or(|c| c.key() != key.as_str()) {
                    self.forget_drag();
                    self.shown_ok = Some((key.clone(), start.clone()));
                    self.drag_cap = Some(fab::params::DragCap::new(&key, &start));
                }
                if let Some(hold) = self.drag_cap.as_ref().and_then(|c| c.blocked(value)) {
                    self.state.params.cap(&key, hold, Cx::time_now(), true);
                    cx.redraw_all();
                    return true;
                }
                self.state.params.dragging = Some((key.clone(), value.clone()));
                live_slice::set_drag_live(true);
                self.state.params.set_pending(&key, value.clone());
                let Some((tpl, abs_v, _)) = resolved else {
                    // Back at sharp 0 mm while uncommitted: restore committed sharp geometry cleanly.
                    if let Some(host) = &mut self.host {
                        self.preview_floor = host.cancel_preview();
                    }
                    self.preview_asks.clear();
                    self.restore_committed(cx);
                    if let Some(cap) = &mut self.drag_cap {
                        cap.built(value);
                    }
                    self.shown_ok = Some((key, value.clone()));
                    cx.redraw_all();
                    return true;
                };
                if self.round_bevel_preview(cx, object, value, v) {
                    if let Some(host) = &mut self.host {
                        self.preview_floor = host.cancel_preview();
                    }
                    self.preview_asks.clear();
                    if let Some(cap) = &mut self.drag_cap {
                        cap.built(value);
                    }
                    self.shown_ok = Some((key, value.clone()));
                    cx.redraw_all();
                    return true;
                }
                let mut changes = tpl.changes(abs_v);
                // (a field part follows one change live; a batch of several builds a draft)
                self.suspend_step_picking();
                if self.state.steps.marker.is_none() && self.field_drawn(object) && changes.len() == 1 {
                    self.request_live_with(&key, value, changes.pop());
                } else if let Some(host) = &mut self.host {
                    let gen = host.preview_changes(key.clone(), param_view::model_value(value), changes, self.state.steps.marker.is_some());
                    self.preview_asks.insert(gen, (key, value.clone()));
                    self.preview_latest = gen;
                }
                cx.redraw_all();
                true
            }
            P::Commit { object, key, value } if *key == r.key => {
                let Some(mut v) = value.num() else { return true };
                // let go past where the drag found the kernel's stop: the last value that built
                let cap = self.drag_cap.take().filter(|c| c.key() == key.as_str());
                if let Some(hold) = cap.as_ref().and_then(|c| c.blocked(value)).and_then(|h| h.num()) {
                    v = hold;
                }
                let good_signed = cap.as_ref().and_then(|c| c.hold_for(value).num()).unwrap_or(r.plan.value);
                let bidirectional = r.bidirectional();
                let is_signed_param = r.signed_param.is_some();
                let start_v = r.plan.value;
                let decimals = r.decimals();
                let resolved = r.resolve(v);
                let style_changed = r.style_differs_from_committed(v);
                let unchanged = if bidirectional {
                    resolved.is_none() || ((v - start_v).abs() < 1e-9 && !style_changed)
                } else {
                    match r.op {
                        Op::Mirror if r.plan.then.is_some() => false,
                        Op::Pull | Op::Offset | Op::Mirror => (v - start_v).abs() < 1e-9,
                        _ => (v - start_v).abs() < 1e-9 || (v <= 0.0 && r.plan.then.is_some()),
                    }
                };
                let held_msg = self.held.take().filter(|h| h.key == *key).map(|h| h.message);
                self.shown_ok = None;
                let key = key.clone();
                self.state.params.dragging = None;
                live_slice::set_drag_live(false);
                if unchanged {
                    self.state.params.pending.retain(|(k, _)| *k != key);
                    self.param_action(cx, &P::Cancel { object: object.clone() });
                    if let Some(msg) = held_msg {
                        self.state.ui.notices.error(NoticeView::Plate, msg);
                        cx.redraw_all();
                    }
                    return true;
                }
                let (template, abs_v, is_clear) = resolved.unwrap();
                let changes = template.changes(abs_v);
                let value = &fab::params::ParamValue::Num(if is_clear { 0.0 } else { v });
                self.state.params.set_pending(&key, value.clone());
                self.suspend_step_picking();
                let field = self.state.steps.marker.is_none() && self.field_drawn(object) && changes.len() == 1;
                if field {
                    self.request_live_with(&key, value, changes.first().cloned());
                } else {
                    // the view waits for a mesh part's rebuild; a field part's view is current
                    self.state.params.rebuilding = Some(fab::params::Rebuilding { object: object.clone(), since: Cx::time_now() });
                }
                self.preview_asks.clear();
                let round_snap = self.round.as_ref().map(|r| RoundSnapshot {
                    plan: r.plan.clone(),
                    chamfer: r.chamfer.clone(),
                    committed: r.committed.clone(),
                    fillet_mode: r.fillet_mode,
                    tension: r.tension,
                    can_bevel_modes: r.can_bevel_modes,
                    signed_param: r.signed_param.clone(),
                    key: r.key.clone(),
                    start_v,
                    value: if is_clear { 0.0 } else { v },
                    decimals,
                    field,
                });
                let round_anchor = self
                    .round
                    .as_ref()
                    .and_then(|r| fab::tools::picks::on_plate(&self.state, &r.plan.object, r.plan.at))
                    .unwrap_or([0.0; 3]);
                let base_snap = self.capture_post_op_base();
                let Some(host) = &mut self.host else { return true };
                self.preview_floor = host.cancel_preview();
                let id = if field || is_clear {
                    host.edit(changes)
                } else if bidirectional && !is_signed_param {
                    let want_chamfer = v < 0.0;
                    let same_side = !style_changed && ((start_v > 0.0 && !want_chamfer) || (start_v < 0.0 && want_chamfer));
                    let from_abs = if same_side { start_v.abs() } else { 0.0 };
                    let good_same = !style_changed && ((good_signed > 0.0 && !want_chamfer) || (good_signed < 0.0 && want_chamfer));
                    let good_abs = if good_same { good_signed.abs() } else { 0.0 };
                    host.command(template, abs_v, from_abs, good_abs, decimals)
                } else {
                    host.command(template, abs_v, start_v, good_signed, decimals)
                };
                if let Some(snap) = round_snap {
                    self.post_op.stage_pending(
                        id,
                        crate::post_op::LastOpKind::RoundCommand(snap),
                        round_anchor,
                        self.state.view.active_plate(),
                        base_snap,
                    );
                }
                if let Some(r) = &mut self.round {
                    r.commit = Some((id, if is_clear { 0.0 } else { v }, is_clear));
                }
                cx.redraw_all();
                true
            }
            _ => false,
        }
    }

    /// The changes the command's value `v` writes, when `key` is its handle's: a drag's probe of
    /// the values between one that built and one that did not builds them as its draft.
    pub(super) fn round_changes(&self, key: &str, v: f64) -> Option<Vec<fab_model::Change>> {
        let r = self.round.as_ref().filter(|r| r.key == key)?;
        let (tpl, abs_v, _) = r.resolve(v)?;
        Some(tpl.changes(abs_v))
    }

    /// The command's parameter as its handle shows it, when `key` is its handle's.
    pub(super) fn round_param_view(&self, key: &str) -> Option<&fab::params::ParamView> {
        self.state.params.command.as_ref().map(|c| &c.param).filter(|p| p.key == key)
    }

    /// A worker job ended: the command's commit, when it is that. Committed, the value is the
    /// script's own (a new statement's radius drags from here); refused, the view says why.
    pub(super) fn round_done(&mut self, cx: &mut Cx, done: &model_host::Done) {
        let Some(r) = &mut self.round else { return };
        let Some((_, committed_v, was_clear)) = r.commit.filter(|(id, _, _)| *id == done.id) else { return };
        r.commit = None;
        // refused where it was let go, committed where the kernel stops: that value, and why
        let held = done.capped.as_ref().and_then(|(c, why)| Some((c.num()?, why.clone())));
        let bidirectional = r.bidirectional();
        let is_signed_param = r.signed_param.is_some();
        let v = if was_clear {
            0.0
        } else if bidirectional && !is_signed_param {
            let abs_v = held.as_ref().map_or(committed_v.abs(), |(c, _)| c.abs());
            if committed_v < 0.0 { -abs_v } else { abs_v }
        } else {
            held.as_ref().map_or(committed_v, |(c, _)| *c)
        };
        let key = r.key.clone();
        self.state.params.pending.retain(|(k, _)| *k != key);
        if done.ok {
            let decimals = r.decimals();
            if was_clear {
                r.plan.value = 0.0;
                r.keep_without_picks = true;
                if let Some((_, style)) = &mut r.committed {
                    *style = None;
                }
                self.round_said = None;
                self.state.ui.notices.clear(NoticeView::Plate);
            } else {
                let shown_abs = if bidirectional { v.abs() } else { v };
                let number = format!("{shown_abs:.decimals$}");
                // trailing zeros only after a decimal point: 20 stays 20, 2.50 reads 2.5
                let number = if number.contains('.') { number.trim_end_matches('0').trim_end_matches('.') } else { number.as_str() };
                let (active_op, label) = if bidirectional {
                    if v < 0.0 {
                        (Op::Chamfer, "Chamfer")
                    } else {
                        let lbl = match r.fillet_mode {
                            FilletMode::Round => "Round",
                            FilletMode::Chordal => "Chordal",
                            FilletMode::G2 => "G2 Fillet",
                            FilletMode::G3 => "G3 Fillet",
                        };
                        (Op::Round, lbl)
                    }
                } else {
                    (r.op, r.plan.label.as_str())
                };
                r.op = active_op;
                let words = format!("{label} {number} mm");
                self.state.picks.repeat = Some(Repeat { command: command_name(active_op).into(), value: shown_abs, words });
                if r.op == Op::Mirror {
                    let delta = v - r.plan.value;
                    for k in 0..3 {
                        r.plan.at[k] += r.plan.dir[k] * delta;
                    }
                }
                r.plan.value = v;
                if bidirectional && !is_signed_param {
                    let was_uncommitted = r.committed.is_none();
                    let solid_id = r.target_solid_id();
                    let file = r.plan.template.file.clone();
                    let compiled = done.update.as_ref().and_then(|u| u.4.as_ref()).or(self.program.as_ref()).map(|(c, _)| c.as_ref());
                    if let (Some(c), Some(sid)) = (compiled, solid_id.as_deref()) {
                        if let Some((bevel, is_chamfer)) = fab_ai::round::committed_bevel(c, &file, sid) {
                            let style = (is_chamfer, bevel.mode, bevel.tension);
                            if !is_chamfer {
                                r.fillet_mode = bevel.mode;
                                if let Some(t) = bevel.tension {
                                    r.tension = t;
                                }
                            }
                            r.committed = Some((bevel, Some(style)));
                        }
                    } else if r.committed.is_some() {
                        let is_chamfer = v < 0.0;
                        let mode = if is_chamfer { FilletMode::Round } else { r.fillet_mode };
                        let tension = if is_chamfer { None } else { r.effective_tension() };
                        if let Some((_, style)) = &mut r.committed {
                            *style = Some((is_chamfer, mode, tension));
                        }
                    }
                    if was_uncommitted {
                        r.keep_without_picks = true;
                    }
                    r.plan.then = None;
                    if let Some((bevel, Some((is_chamfer, _, _)))) = &r.committed {
                        let field = if *is_chamfer { "size" } else { "radius" };
                        r.plan.says = format!("sets `{}`'s {field}", bevel.solid);
                    }
                } else if !bidirectional {
                    if let Some(then) = r.plan.then.take() {
                        // its words now say the step it wrote (the face's old name is gone with it)
                        if let Some(words) = fab_ai::round::step_words(&then) {
                            r.plan.says = words;
                        }
                        r.plan.template = then;
                    }
                }
                // a pull's face moved by its values: its handle and values are read again where it is
                // now (a pull step's own `by`, set as it is, drags on from here)
                if r.op == Op::Pull && !matches!(r.plan.template.writes, fab_model::params::Writes::Set { .. }) {
                    let picks = r.plan.picks.clone();
                    if let Some(host) = &mut self.host {
                        let id = host.round_plan(picks.clone(), Op::Pull);
                        self.round_ask = Some(RoundAsk { id, op: Op::Pull, passive: false, picks });
                    }
                }
                // (said with the plate it built, which stands its own notice first)
                self.round_said = held.map(|(c, why)| format!("{label} capped at {} mm: {}", c.abs(), fab::params::round_numbers(&fab::params::failure_reason(&model_host::reason(&why)), 1)));
                self.state.ui.notices.clear(NoticeView::Plate);
            }
        } else {
            let label = if bidirectional {
                if committed_v < 0.0 { "Chamfer".to_string() } else { "Fillet".to_string() }
            } else {
                r.plan.label.clone()
            };
            self.state.params.rebuilding = None;
            self.restore_committed(cx);
            if model_host::reason(&done.text) != "cancelled" {
                let msg = format!("{label} failed: {}", crate::modeling_failure_why(&done.text));
                self.round_fail = Some(msg.clone());
                self.state.ui.notices.error(NoticeView::Plate, msg);
            }
        }
        self.round_view(cx);
    }

    /// Keep an active `RoundCmd` handle synced when its committed operation was amended via post-op `Tab`.
    pub(super) fn sync_round_after_post_op(&mut self, cx: &mut Cx, key: &str, value: f64) {
        let Some(r) = &mut self.round else { return };
        if r.key != key {
            return;
        }
        r.plan.value = value;
        if r.bidirectional() && value.abs() >= CLEAR_EPS {
            r.op = if value < 0.0 { Op::Chamfer } else { Op::Round };
        }
        self.round_view(cx);
    }
}
