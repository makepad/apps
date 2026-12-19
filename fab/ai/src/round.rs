//! `fab.round`: what is picked, rounded (or bevelled) by one number. The view's Round and Chamfer
//! commands drag that number at a handle on the pick; the AI gives it. Both write the same edit:
//!
//! - an exact part's picked edges and chains (one part): the part's body becomes its fillet,
//!   `let body = m.brep.fillet(body_union, 2mm, {edges: m.edge(body_union.top, ..)})` right after
//!   what it was, now `body_union` (`Edit::After`): the part keeps its name, its placement and
//!   what is set on it; once it is there, its radius;
//! - a crease on a part drawn from its field: the blend radius of the statement joining the two
//!   edits; a hard union or subtract becomes its blended form (`m.blend`, `m.carve`) first;
//! - an edit's own edges on a part drawn from its field: its rounding (a box's `radius`), which
//!   rounds all of its edges alike.
//!
//! A plan is read from the picks and the committed program; nothing is built for it. Its
//! [`Template`] writes the change for any value, so a drag previews the very batch its release
//! commits: one `FabModel::apply`, one undo step.
use crate::out::{arr, n, obj, s};
use crate::picks::{Kind, Pick};
use crate::{inspect, Reply, Session};
use fab_model::params::{Kind as PKind, Template, Writes, AT_VALUE};
pub use makepad_csg_graph::FilletMode;
use makepad_model::json::Value;

/// The tool's name, for the AI and for the view's own rounds.
pub const TOOL: &str = "round";

/// Synthetic pick id prefix for targeting a whole selected object directly (e.g. Offset, Mirror,
/// or whole-part Shell) without requiring a sub-pick first.
pub const OBJECT_TARGET_PREFIX: &str = "object:";

/// Extracts the `instance/solid` target if `ids` carries a synthetic whole-object target.
pub(crate) fn object_target(ids: &[String]) -> Option<&str> {
    if ids.len() == 1 {
        ids[0].strip_prefix(OBJECT_TARGET_PREFIX)
    } else {
        None
    }
}

/// What a pick must be for a round.
const NOTHING: &str = "pick what to round first (E): an edge, chain or corner vertex of an exact part, or a crease or an edit's edges on a part drawn from its field";

/// An existing bevel feature being re-edited (after selecting an already-beveled edge/face).
#[derive(Clone, Debug, PartialEq)]
pub enum ExistingBevel {
    /// A direct `m.brep.fillet` / `m.brep.chamfer` / `m.fillet` / `m.chamfer` statement,
    /// edited in place via [`CommittedBevel`].
    Statement { bevel: CommittedBevel, chamfer: bool },
    /// A signed declared bevel parameter (`+v` = Fillet, `-v` = Chamfer, `0` = sharp),
    /// such as a sketch extrusion's `extrude1_top` / `extrude1_bottom` or `merged_seam`.
    SignedParam { template: Template },
}

/// Bidirectional edge bevel plan for selected edges: drag inward for fillet (`round`),
/// outward for chamfer (`chamfer`, when supported on these edges).
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeBevelPlan {
    pub round: Plan,
    pub chamfer: Option<Plan>,
    /// Present when re-editing an already-beveled edge/face rather than adding a new bevel.
    pub existing: Option<ExistingBevel>,
    /// True when exact B-rep edge fillet profile modes (`Chordal`, `G2`, `G3`) and tension apply.
    pub supports_fillet_modes: bool,
}

fn format_tension(t: f64) -> String {
    let s = format!("{t:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn fillet_mode_suffix(mode: makepad_csg_graph::FilletMode, tension: Option<f64>) -> Vec<String> {
    let mut extra = Vec::new();
    if mode != makepad_csg_graph::FilletMode::Round {
        extra.push(format!("mode: @{}", mode.splash_name()));
    }
    if mode.supports_tension() {
        if let Some(t) = tension {
            let t = t.clamp(0.05, 0.95);
            if (t - 0.50).abs() >= 1e-4 {
                extra.push(format!("tension: {}", format_tension(t)));
            }
        }
    }
    extra
}

/// Inject `mode: @...` and optional `tension: ...` into an uncommitted exact `m.brep.fillet`
/// template so the user can choose Chordal / G2 / G3 (and tension) before dragging or typing.
pub fn template_with_fillet_mode(
    template: &Template,
    mode: makepad_csg_graph::FilletMode,
    tension: Option<f64>,
) -> Template {
    let extra = fillet_mode_suffix(mode, tension);
    if extra.is_empty() {
        return template.clone();
    }
    let extra_str = extra.join(" ");
    fn rewrite(w: &Writes, extra: &str) -> Writes {
        match w {
            Writes::After { solid, code } if code.starts_with("m.brep.fillet(") => {
                let next = if let Some(prefix) = code.strip_suffix("})") {
                    format!("{prefix} {extra}}})")
                } else if let Some(prefix) = code.strip_suffix(')') {
                    format!("{prefix}, {{{extra}}})")
                } else {
                    code.clone()
                };
                Writes::After { solid: solid.clone(), code: next }
            }
            Writes::Hoisted { hoists, then } => Writes::Hoisted {
                hoists: hoists.clone(),
                then: Box::new(rewrite(then, extra)),
            },
            other => other.clone(),
        }
    }
    Template {
        file: template.file.clone(),
        kind: template.kind,
        writes: rewrite(&template.writes, &extra_str),
    }
}

/// Parts of a committed fillet/chamfer statement (`let <solid> = m.brep.fillet(base, r, {edges: ...})`
/// or `{vertices: ...}` or `m.fillet` / `m.brep.chamfer` / `m.chamfer`), used to switch cleanly
/// between fillet modes, chamfer, and sharp (`0 mm`) after the initial commit without re-picking.
#[derive(Clone, Debug, PartialEq)]
pub struct CommittedBevel {
    pub file: String,
    pub solid: String,
    pub base_expr: String,
    pub edges_expr: Option<String>,
    pub vertices_expr: Option<String>,
    pub is_brep: bool,
    pub mode: makepad_csg_graph::FilletMode,
    pub tension: Option<f64>,
}

impl CommittedBevel {
    pub fn supports_fillet_modes(&self) -> bool {
        self.is_brep && self.vertices_expr.is_none()
    }

    /// Template that switches the committed statement to fillet (`chamfer = false`) or
    /// chamfer (`chamfer = true`), parameterized by `%value%`.
    pub fn switch_template(&self, chamfer: bool) -> Template {
        self.switch_template_with_mode(chamfer, makepad_csg_graph::FilletMode::Round, None)
    }

    /// Template that switches the committed statement to fillet (`chamfer = false`, with `mode`
    /// and optional `tension`) or chamfer (`chamfer = true`), parameterized by `%value%`.
    pub fn switch_template_with_mode(
        &self,
        chamfer: bool,
        mode: makepad_csg_graph::FilletMode,
        tension: Option<f64>,
    ) -> Template {
        let (callee, kind) = match (self.is_brep, chamfer) {
            (true, false) => ("m.brep.fillet", PKind::Radius),
            (true, true) => ("m.brep.chamfer", PKind::Length),
            (false, false) => ("m.fillet", PKind::Radius),
            (false, true) => ("m.chamfer", PKind::Length),
        };
        let code = match (&self.vertices_expr, &self.edges_expr) {
            (Some(verts), _) => format!("{callee}({}, {AT_VALUE}, {{vertices: {verts}}})", self.base_expr),
            (None, edges) => {
                let mut opts = Vec::new();
                if let Some(edges) = edges {
                    opts.push(format!("edges: {edges}"));
                }
                if self.is_brep && !chamfer {
                    opts.extend(fillet_mode_suffix(mode, tension));
                }
                if opts.is_empty() {
                    format!("{callee}({}, {AT_VALUE})", self.base_expr)
                } else {
                    format!("{callee}({}, {AT_VALUE}, {{{}}})", self.base_expr, opts.join(" "))
                }
            }
        };
        Template {
            file: self.file.clone(),
            kind,
            writes: Writes::Replace {
                solid: self.solid.clone(),
                code,
            },
        }
    }

    /// Template that adjusts the committed statement's radius/size in place (same style).
    pub fn set_template(&self, chamfer: bool) -> Template {
        let (field, kind) = if chamfer { ("size", PKind::Length) } else { ("radius", PKind::Radius) };
        Template {
            file: self.file.clone(),
            kind,
            writes: Writes::Set { site: format!("{}.{field}", self.solid) },
        }
    }

    /// Template that removes the bevel back to sharp while keeping `<solid>` a named solid in the
    /// program so further edge picks and post-commit toggles keep addressing `<solid>` directly.
    pub fn clear_template(&self) -> Template {
        let code = if self.is_brep {
            format!("m.brep.place({}, {{}})", self.base_expr)
        } else {
            self.base_expr.clone()
        };
        Template {
            file: self.file.clone(),
            kind: PKind::Length,
            writes: Writes::Replace {
                solid: self.solid.clone(),
                code,
            },
        }
    }
}

/// Inspect the committed `solid_id` in `file` and, if it is a `BrepFillet`, `BrepChamfer`,
/// `Fillet`, or `Chamfer` call with `source` and `edges` fields written in the script, return
/// its [`CommittedBevel`] descriptor and whether it is currently a chamfer.
pub fn committed_bevel(
    compiled: &fab_model::program::Compiled,
    file: &str,
    solid_id: &str,
) -> Option<(CommittedBevel, bool)> {
    let inst = compiled.instances.iter().find(|i| i.script.file == file)?;
    let program = &inst.script.program;
    let solid = program.solid(solid_id)?;
    let (is_brep, is_chamfer) = match solid.proto {
        "BrepFillet" => (true, false),
        "BrepChamfer" => (true, true),
        "Fillet" => (false, false),
        "Chamfer" => (false, true),
        _ => return None,
    };
    let proto = makepad_model_script::lang::protos::proto(solid.proto)?;
    let call = makepad_model_script::lang::edit::part_call(program, solid).ok()?;
    let syn = &program.names.syntax;
    let fields = makepad_model_script::lang::edit::call_fields(syn, &call, proto);
    let src = inst.script.source();
    let field_text = |name: &str| {
        fields
            .iter()
            .find(|(f, _)| f == name)
            .and_then(|(_, at)| syn.node(at.loc()))
            .map(|n| text(src, n).trim().to_string())
    };
    let base_expr = field_text("source")?;
    let edges_expr = field_text("edges");
    let vertices_expr = field_text("vertices");
    let mode = if is_brep && !is_chamfer {
        field_text("mode")
            .as_deref()
            .and_then(makepad_csg_graph::FilletMode::parse)
            .unwrap_or_default()
    } else {
        makepad_csg_graph::FilletMode::Round
    };
    let tension = if is_brep && !is_chamfer && mode.supports_tension() {
        field_text("tension")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|t| t.is_finite() && (0.05..=0.95).contains(t))
    } else {
        None
    };
    Some((
        CommittedBevel {
            file: file.to_string(),
            solid: solid_id.to_string(),
            base_expr,
            edges_expr,
            vertices_expr,
            is_brep,
            mode,
            tension,
        },
        is_chamfer,
    ))
}

/// Return the `(origin_key, solid_id)` of the `BrepFillet`/`BrepChamfer` step that created face
/// `face_id` on `b`, if `face_id` carries a `Role::Blend` or `Role::Corner` name.
pub(crate) fn bevel_origin_solid(
    b: &fab_model::eval::ExactBody,
    face_id: u32,
) -> Option<(makepad_csg_graph::Key, String)> {
    use makepad_csg_graph::edges::Role;
    let face = b.faces.iter().find(|f| f.id == face_id)?;
    for n in &face.names {
        if matches!(n.role, Role::Blend(..) | Role::Corner(..)) {
            if let Some(id) = b.parts.get(&n.origin) {
                return Some((n.origin, id.clone()));
            }
        }
    }
    None
}

/// A round on the picks: what it writes at each value, and where its handle sits.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The printed object it is on (`instance/object`).
    pub object: String,
    /// "Round" or "Chamfer".
    pub label: String,
    /// What the value does, in words for the handle ("rounds all edges of `body`").
    pub says: String,
    pub template: Template,
    /// What writes the value once a commit made it the script's own (the new statement's
    /// radius, the blend a union became); none: `template` stays.
    pub then: Option<Template>,
    /// The value now and the range it drags in (mm).
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// The handle's spot and the way it drags out of the material, in the picked solid's model frame.
    pub at: [f64; 3],
    pub dir: [f64; 3],
    /// The picks it acts on.
    pub picks: Vec<String>,
}

pub(crate) fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    (l > 1e-9).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// A length argument in mm: a number, or text such as `2mm`.
pub(crate) fn mm_arg(v: &Value) -> Option<f64> {
    match v {
        Value::F64(x) if x.is_finite() => Some(*x),
        Value::Int(i) => Some(*i as f64),
        Value::Str(t) => t.trim().trim_end_matches("mm").trim().parse().ok(),
        _ => None,
    }
}

/// What a template writes, as fab.apply takes it, the value written as `v`.
pub(crate) fn written(t: &Template, v: &str) -> String {
    writes(&t.writes, v)
}

fn writes(w: &Writes, v: &str) -> String {
    match w {
        Writes::Set { site } => format!("set({site}, {v})"),
        Writes::Param { name, .. } => format!("set({name}, {v})"),
        Writes::Field { solid, field, code } => format!("field({solid}, {field}, {})", code.replace(AT_VALUE, v)),
        Writes::Replace { solid, code } => format!("replace({solid}, {})", code.replace(AT_VALUE, v)),
        Writes::After { solid, code } => format!("after({solid})\nlet {solid} = {}", code.replace(AT_VALUE, v)),
        // each site at its own value: `base + rate * v`
        Writes::Many(sites) => sites.iter().map(|l| writes(&l.writes, &linked(l, v))).collect::<Vec<_>>().join("\n"),
        Writes::Hoisted { hoists, then } => hoists.iter().map(|(solid, to)| format!("rename({solid}, {to})")).chain(std::iter::once(writes(then, v))).collect::<Vec<_>>().join("\n"),
    }
}

/// A linked site's value in words for the value `v`: `20mm + v`, `-v / 2`.
fn linked(l: &fab_model::params::Linked, v: &str) -> String {
    let by = match l.rate {
        r if (r - 1.0).abs() < 1e-9 => v.to_string(),
        r if (r + 1.0).abs() < 1e-9 => format!("-{v}"),
        r if (r - 0.5).abs() < 1e-9 => format!("{v} / 2"),
        r if (r + 0.5).abs() < 1e-9 => format!("-{v} / 2"),
        r => format!("{r} * {v}"),
    };
    if l.base.abs() < 1e-9 { by } else { format!("{}mm + {by}", fmt_mm(l.base)) }
}

fn fmt_mm(v: f64) -> String {
    let t = format!("{v:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The number value site `sid.path` holds as fab.params lists it: set where it is, a declared
/// parameter's name set as that parameter, anything worked out refused (none: not written).
pub(crate) fn site_or_param(params: &[fab_model::params::PartParams], inst: &fab_model::program::Instance, sid: &str, path: &str, node: Option<&makepad_script::syntax::Node>) -> Result<Option<(Writes, f64)>, String> {
    let param = |key: &str| params.iter().flat_map(|pp| pp.params.iter()).find(|q| q.key == key);
    let key = fab_model::program::part_id(&inst.name, &format!("{sid}.{path}"));
    if let Some(q) = param(&key).filter(|q| !q.derived) {
        return Ok(Some((Writes::Set { site: format!("{sid}.{path}") }, q.value.num().unwrap_or(0.0))));
    }
    let Some(node) = node else { return Ok(None) };
    // a number written as it is (`1mm`, `0`)
    let written = text(inst.script.source(), node).trim();
    if let Ok(v) = written.strip_suffix("mm").unwrap_or(written).trim().parse::<f64>() {
        return Ok(Some((Writes::Set { site: format!("{sid}.{path}") }, v)));
    }
    if let Some(name) = node.ident().filter(|n| inst.script.param(n).is_some()) {
        let key = fab_model::program::part_id(&inst.name, name);
        let value = param(&key).and_then(|q| q.value.num()).unwrap_or(0.0);
        return Ok(Some((Writes::Param { instance: inst.name.clone(), name: name.to_string() }, value)));
    }
    Err(format!("`{sid}`'s {path} is worked out (`{}`): change the values it is made of", text(inst.script.source(), node).trim()))
}

/// The text of node `n` of `src`.
pub(crate) fn text<'a>(src: &'a str, n: &makepad_script::syntax::Node) -> &'a str {
    &src[n.span.clone()]
}

/// A command at the picks, by the one number it drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Round,
    Chamfer,
    Pull,
    Hole,
    Shell,
    Offset,
    Mirror,
}

/// What a command that wrote its step goes on setting, in words (`` sets `r`'s by ``).
pub fn step_words(t: &Template) -> Option<String> {
    match &t.writes {
        Writes::Set { site } => {
            let (sid, field) = site.split_once('.')?;
            Some(format!("sets `{sid}`'s {field}"))
        }
        _ => None,
    }
}

/// The picks a tool call names (`picks`: an id or a list; none: all of them).
pub(crate) fn pick_ids(args: &Value) -> Vec<String> {
    match args.get("picks") {
        None => Vec::new(),
        Some(Value::Str(id)) => vec![id.clone()],
        Some(v) => v.as_arr().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
    }
}

impl Session {
    /// The plan of command `op` on picks `ids` (none: all of them).
    pub fn command_plan(&mut self, ids: &[String], op: Op) -> Result<Plan, String> {
        match op {
            Op::Round | Op::Chamfer => self.round_plan(ids, op == Op::Chamfer),
            Op::Pull => self.pull_plan(ids),
            Op::Hole => self.hole_plan(ids, None),
            Op::Shell => self.shell_plan(ids),
            Op::Offset => self.offset_plan(ids),
            Op::Mirror => self.mirror_plan(ids),
        }
    }

    /// Picks `ids` as the build now has them (none: all of them).
    pub(crate) fn chosen_picks(&mut self, ids: &[String]) -> Result<Vec<Pick>, String> {
        self.picks_follow_build();
        if ids.is_empty() {
            return Ok(self.picks.list.clone());
        }
        ids.iter().map(|id| self.picks.list.iter().find(|p| &p.id == id).cloned().ok_or_else(|| format!("no pick '{id}'"))).collect()
    }

    /// Look up whether solid `solid_id` on `on` (`instance/solid`) is an editable bevel step
    /// (direct `m.brep.fillet` / `m.brep.chamfer` statement, or sketch/merge signed bevel param).
    /// Returns `(ExistingBevel, signed_mm)` where `+` = Fillet and `-` = Chamfer.
    pub(crate) fn existing_bevel_for_solid(&self, on: &str, solid_id: &str) -> Option<(ExistingBevel, f64)> {
        let compiled = self.shown_compiled()?;
        let (inst_name, _) = fab_model::program::split_id(on)?;
        let inst = compiled.instance(inst_name)?;
        let program = &inst.script.program;
        let solid = program.solid(solid_id)?;
        let file = inst.script.file.clone();

        // 1. Direct top-level `m.brep.fillet` / `m.brep.chamfer` / `m.fillet` / `m.chamfer` call.
        if let Some((bevel, is_chamfer)) = committed_bevel(&compiled, &file, solid_id) {
            let field = if is_chamfer { "size" } else { "radius" };
            let proto = makepad_model_script::lang::protos::proto(solid.proto)?;
            let call = makepad_model_script::lang::edit::part_call(program, solid).ok()?;
            let syn = &program.names.syntax;
            let fields = makepad_model_script::lang::edit::call_fields(syn, &call, proto);
            let node = fields.iter().find(|(f, _)| f == field).and_then(|(_, at)| syn.node(at.loc()))?;
            let written = text(inst.script.source(), node).trim();
            if let Ok(v) = written.strip_suffix("mm").unwrap_or(written).trim().parse::<f64>() {
                if v.is_finite() {
                    let signed = if is_chamfer { -v.abs() } else { v.abs() };
                    return Some((ExistingBevel::Statement { bevel, chamfer: is_chamfer }, signed));
                }
            }
            if let Some(name) = node.ident() {
                if let Some(q) = program.params.iter().find(|p| p.name.as_deref() == Some(name)) {
                    let v = q.call.value * 1000.0;
                    if q.call.min.is_some_and(|m| m < 0.0) {
                        let template = Template {
                            file,
                            kind: PKind::Radius,
                            writes: Writes::Param { instance: inst.name.clone(), name: name.to_string() },
                        };
                        return Some((ExistingBevel::SignedParam { template }, v));
                    }
                }
            }
        }

        // 2. Conditional bevel statements driven by a signed declared parameter (sketch extrusion
        //    `{name}_up` / `{name}_bot` / `{name}_done*`, or `merged_seam` on merged solids).
        if matches!(solid.proto, "BrepFillet" | "BrepChamfer") {
            let candidate_param = if let Some(stem) = solid_id.strip_suffix("_up") {
                Some(format!("{stem}_top"))
            } else if let Some(stem) = solid_id.strip_suffix("_bot") {
                Some(format!("{stem}_bottom"))
            } else if let Some((stem, _)) = solid_id.split_once("_done") {
                let p = format!("{stem}_bottom");
                if program.params.iter().any(|q| q.name.as_deref() == Some(p.as_str())) {
                    Some(p)
                } else if inst.script.source().contains("// Fab merge:") {
                    Some("merged_seam".to_string())
                } else {
                    None
                }
            } else if inst.script.source().contains("// Fab merge:") {
                Some("merged_seam".to_string())
            } else {
                None
            };
            if let Some(param_name) = candidate_param {
                if let Some(q) = program.params.iter().find(|p| p.name.as_deref() == Some(param_name.as_str())) {
                    let template = Template {
                        file,
                        kind: PKind::Radius,
                        writes: Writes::Param { instance: inst.name.clone(), name: param_name },
                    };
                    return Some((ExistingBevel::SignedParam { template }, q.call.value * 1000.0));
                }
            }
        }

        None
    }

    /// Build a re-editable bidirectional [`EdgeBevelPlan`] for a selected bevel face (`Kind::Face`).
    fn round_existing_bevel(&mut self, pick: &Pick) -> Result<EdgeBevelPlan, String> {
        let Some(b) = self.exact_topology(&pick.on)? else { return Err(NOTHING.into()) };
        let Some(crate::picks::Named::Face(face_name)) = &pick.named else { return Err(NOTHING.into()) };
        let face = b
            .faces
            .iter()
            .find(|f| inspect::face_holds(&b, f.id, face_name))
            .ok_or_else(|| format!("face `{face_name}` is no longer present"))?;
        let (_, solid_id) = bevel_origin_solid(&b, face.id).ok_or_else(|| NOTHING.to_string())?;
        let (existing, signed_val) = self
            .existing_bevel_for_solid(&pick.on, &solid_id)
            .ok_or_else(|| NOTHING.to_string())?;

        // Anchor the drag handle cleanly 4 mm outside the clicked bevel surface at `signed_val`:
        // `round_view` places `grip = at + dir * (ARROW_MM - v)`, so setting
        // `at = surface_at + dir * signed_val` puts the initial grip at `surface_at + dir * ARROW_MM`.
        let (surface_at, normal) = pick
            .at
            .or_else(|| face.normal.map(|n| (face.at, n)))
            .or_else(|| self.surface_query(&pick.on).ok().and_then(|sq| sq.nearest_model(face.at)))
            .unwrap_or((face.at, [0.0, 1.0, 0.0]));
        let dir = unit(normal).unwrap_or([0.0, 1.0, 0.0]);
        let at = [
            surface_at[0] + dir[0] * signed_val,
            surface_at[1] + dir[1] * signed_val,
            surface_at[2] + dir[2] * signed_val,
        ];

        let (round_tpl, chamfer_tpl, label, says, supports_fillet_modes) = match &existing {
            ExistingBevel::Statement { bevel, chamfer } => {
                let r_tpl = if *chamfer {
                    bevel.switch_template_with_mode(false, bevel.mode, bevel.tension)
                } else {
                    bevel.set_template(false)
                };
                let c_tpl = if *chamfer {
                    bevel.set_template(true)
                } else {
                    bevel.switch_template(true)
                };
                let field = if *chamfer { "size" } else { "radius" };
                let label = if *chamfer { "Chamfer" } else { "Round" };
                (r_tpl, c_tpl, label.to_string(), format!("sets `{}`'s {field}", bevel.solid), bevel.supports_fillet_modes())
            }
            ExistingBevel::SignedParam { template } => {
                let label = if signed_val < 0.0 { "Chamfer" } else { "Round" };
                (template.clone(), template.clone(), label.to_string(), format!("sets `{solid_id}`'s bevel"), false)
            }
        };

        let round = Plan {
            object: pick.object.clone(),
            label,
            says,
            template: round_tpl,
            then: None,
            value: signed_val,
            min: 0.1,
            max: 50.0,
            step: 0.1,
            at,
            dir,
            picks: vec![pick.id.clone()],
        };
        let chamfer = Plan {
            template: chamfer_tpl,
            label: "Chamfer".into(),
            ..round.clone()
        };
        Ok(EdgeBevelPlan {
            round,
            chamfer: Some(chamfer),
            existing: Some(existing),
            supports_fillet_modes,
        })
    }

    /// Bidirectional edge bevel plan on `ids` (none: all picks). Plans `round` (fillet) and,
    /// whenever chamfering is supported on the same edges, `chamfer` alongside it so one direct
    /// handle can drag inward to fillet or outward to chamfer.
    pub fn edge_bevel_plan(&mut self, ids: &[String]) -> Result<EdgeBevelPlan, String> {
        let picks = self.chosen_picks(ids)?;
        let vertices: Vec<&Pick> = picks.iter().filter(|p| p.kind == Kind::Vertex).collect();
        if !vertices.is_empty() {
            let round = self.round_exact_vertices(&vertices, false)?;
            let chamfer = self.round_exact_vertices(&vertices, true).ok();
            return Ok(EdgeBevelPlan { round, chamfer, existing: None, supports_fillet_modes: false });
        }
        let edges: Vec<&Pick> = picks.iter().filter(|p| matches!(p.kind, Kind::Edge | Kind::Chain)).collect();
        if !edges.is_empty() {
            let round = self.round_exact(&edges, false)?;
            let chamfer = self.round_exact(&edges, true).ok();
            return Ok(EdgeBevelPlan { round, chamfer, existing: None, supports_fillet_modes: true });
        }
        if picks.len() == 1 && picks[0].kind == Kind::Face {
            if let Ok(eb) = self.round_existing_bevel(&picks[0]) {
                return Ok(eb);
            }
        }
        if let Some(p) = picks.iter().rev().find(|p| matches!(p.kind, Kind::Crease | Kind::Edges)) {
            if let Ok(round) = self.round_field(p) {
                return Ok(EdgeBevelPlan { round, chamfer: None, existing: None, supports_fillet_modes: false });
            }
        }
        if let Some(p) = picks.last() {
            if self.exact_topology(&p.on)?.is_none() {
                if matches!(p.kind, Kind::Edit | Kind::Body) {
                    if let Ok(round) = self.round_box_if_applicable(p) {
                        return Ok(EdgeBevelPlan { round, chamfer: None, existing: None, supports_fillet_modes: false });
                    }
                }
                let round = self.round_mesh(p, false)?;
                let chamfer = self.round_mesh(p, true).ok();
                return Ok(EdgeBevelPlan { round, chamfer, existing: None, supports_fillet_modes: false });
            }
        }
        Err(NOTHING.into())
    }

    /// The round of picks `ids` (none: all of them); `chamfer` bevels exact edges instead.
    pub fn round_plan(&mut self, ids: &[String], chamfer: bool) -> Result<Plan, String> {
        let picks = self.chosen_picks(ids)?;
        let vertices: Vec<&Pick> = picks.iter().filter(|p| p.kind == Kind::Vertex).collect();
        if !vertices.is_empty() {
            return self.round_exact_vertices(&vertices, chamfer);
        }
        let edges: Vec<&Pick> = picks.iter().filter(|p| matches!(p.kind, Kind::Edge | Kind::Chain)).collect();
        if !edges.is_empty() {
            return self.round_exact(&edges, chamfer);
        }
        if picks.len() == 1 && picks[0].kind == Kind::Face {
            if let Ok(eb) = self.round_existing_bevel(&picks[0]) {
                let mut plan = if chamfer { eb.chamfer.unwrap_or(eb.round) } else { eb.round };
                if matches!(eb.existing, Some(ExistingBevel::Statement { .. })) {
                    plan.value = plan.value.abs();
                }
                return Ok(plan);
            }
        }
        if !chamfer {
            if let Some(p) = picks.iter().rev().find(|p| matches!(p.kind, Kind::Crease | Kind::Edges)) {
                if let Ok(plan) = self.round_field(p) {
                    return Ok(plan);
                }
            }
        }
        // Fallback for non-exact (mesh/field) solids: box rounding (for Fillet) or m.fillet / m.chamfer
        // on the edge chain nearest the picked spot.
        if let Some(p) = picks.last() {
            if self.exact_topology(&p.on)?.is_none() {
                if !chamfer && matches!(p.kind, Kind::Edit | Kind::Body) {
                    if let Ok(plan) = self.round_box_if_applicable(p) {
                        return Ok(plan);
                    }
                }
                return self.round_mesh(p, chamfer);
            }
        }
        if chamfer {
            Err("pick an edge or corner vertex to chamfer first (E)".into())
        } else {
            Err(NOTHING.into())
        }
    }

    /// Rounds a Box solid's `radius` directly even when picked as an Edit or Body.
    fn round_box_if_applicable(&mut self, p: &Pick) -> Result<Plan, String> {
        let mut as_edges = p.clone();
        as_edges.kind = Kind::Edges;
        self.round_field(&as_edges)
    }

    /// Fillet or chamfer on a non-exact (mesh/SDF/primitive) solid: `m.fillet` / `m.chamfer`
    /// targeting the feature edge chain nearest the picked spot, or re-dragging an existing one.
    fn round_mesh(&mut self, p: &Pick, chamfer: bool) -> Result<Plan, String> {
        let params = self.params()?;
        let (at, normal) = self.handle_spot(p);
        let dir = unit(normal).unwrap_or([0.0, 1.0, 0.0]);
        let (inst, k) = self.build_on(&[p])?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body first", solid.id));
        }
        let sid = solid.id.clone();
        let file = inst.script.file.clone();
        let (op_fn, proto_name, field, label, kind) = if chamfer {
            ("chamfer", "Chamfer", "size", "Chamfer", PKind::Length)
        } else {
            ("fillet", "Fillet", "radius", "Round", PKind::Radius)
        };
        if solid.proto == proto_name {
            if let (Some(proto), Ok(call)) = (makepad_model_script::lang::protos::proto(solid.proto), makepad_model_script::lang::edit::part_call(program, solid)) {
                let syn = &program.names.syntax;
                let fields = makepad_model_script::lang::edit::call_fields(syn, &call, proto);
                let node = fields.iter().find(|(f, _)| f == field).and_then(|(_, n)| syn.node(n.loc()));
                if let Some((writes, value)) = site_or_param(&params, inst, &sid, field, node)? {
                    return Ok(Plan {
                        object: p.object.clone(),
                        label: label.into(),
                        says: format!("sets `{sid}`'s {field}"),
                        template: Template { file, kind, writes },
                        then: None,
                        value,
                        min: 0.1,
                        max: 50.0,
                        step: 0.1,
                        at,
                        dir,
                        picks: vec![p.id.clone()],
                    });
                }
            }
        }
        let edge_sel = if let Some((q, _)) = p.at {
            format!("{{near: [{}mm, {}mm, {}mm]}}", fmt_mm(q[0]), fmt_mm(q[1]), fmt_mm(q[2]))
        } else {
            "{top: true}".to_string()
        };
        let code = format!("m.{op_fn}({sid}, {AT_VALUE}, {{edges: {edge_sel}}})");
        let says = format!("{} `{sid}` near the picked edge: `{sid}` becomes its {op_fn}", if chamfer { "bevels" } else { "rounds" });
        Ok(Plan {
            object: p.object.clone(),
            label: label.into(),
            says,
            template: Template { file: file.clone(), kind, writes: Writes::After { solid: sid.clone(), code } },
            then: Some(Template { file, kind, writes: Writes::Set { site: format!("{sid}.{field}") } }),
            value: 0.0,
            min: 0.1,
            max: 50.0,
            step: 0.1,
            at,
            dir,
            picks: vec![p.id.clone()],
        })
    }

    /// Exact edges and chains on one step: a fillet (or chamfer) statement after it.
    fn round_exact(&mut self, edges: &[&Pick], chamfer: bool) -> Result<Plan, String> {
        let object = edges[0].object.clone();
        if edges.iter().any(|p| p.object != object) {
            return Err("the picked edges are on different parts: round one part's edges at a time".into());
        }
        let body = self.exact_topology(&edges[0].on)?;
        let (inst, k) = self.build_on(edges)?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to round its edges", solid.id));
        }
        // (each edge by its faces' copies' own names, where the body holds the part twice: by a
        // name the copies share it would round every copy's)
        let mut own = body.clone().map(|b| crate::hoist::Own::new(program, b));
        let selectors: Vec<String> = edges
            .iter()
            .map(|p| {
                let selector = p.selector.clone().ok_or_else(|| format!("pick {} has no name a script can write", p.id))?;
                match (&mut own, &p.named) {
                    (Some(own), Some(crate::picks::Named::Edge(pair))) => Ok(own.edge(pair, p.at.map(|(q, _)| q), p.kind == Kind::Chain)?.unwrap_or(selector)),
                    _ => Ok(selector),
                }
            })
            .collect::<Result<_, String>>()?;
        let (op, field, label) = if chamfer { ("chamfer", "size", "Chamfer") } else { ("fillet", "radius", "Round") };
        let picked = if selectors.len() == 1 { selectors[0].clone() } else { format!("[{}]", selectors.join(" ")) };
        let code = format!("m.brep.{op}({}, {AT_VALUE}, {{edges: {picked}}})", solid.id);
        let after = Writes::After { solid: solid.id.clone(), code };
        let file = inst.script.file.clone();
        let kind = if chamfer { PKind::Length } else { PKind::Radius };
        let last = edges[edges.len() - 1];
        // the edge it names (by the point pointed at, when there is one): the handle on it, out of
        // the material between its two faces' normals where they are flat
        let (mut at, normal) = last.at.unwrap_or(([0.0; 3], [0.0, 1.0, 0.0]));
        let pointed = last.at.is_some();
        let dir = body.and_then(|b| {
            let edge = match last.named.as_ref()? {
                crate::picks::Named::Edge(pair) => {
                    let near = |e: &&makepad_csg_graph::BrepEntity| crate::picks::polyline_distance(&e.points, at);
                    inspect::edges_between(&b, &pair[0], &pair[1]).into_iter().min_by(|x, y| near(x).total_cmp(&near(y)))?
                }
                crate::picks::Named::EdgeNear(q) => {
                    inspect::edge_near_point(&b, if pointed { at } else { *q })?
                }
                _ => return None,
            };
            if !pointed {
                at = edge.at;
            }
            let normals: Vec<[f64; 3]> = edge.faces.iter().filter_map(|f| b.faces.iter().find(|x| x.id == *f)?.normal).collect();
            match normals.as_slice() {
                [a, c] => unit([a[0] + c[0], a[1] + c[1], a[2] + c[2]]),
                _ => None,
            }
        });
        let count = edges.len();
        let says = format!("{} {count} edge{} of `{id}`: `{id}` becomes its {op}", if chamfer { "bevels" } else { "rounds" }, if count == 1 { "" } else { "s" }, id = solid.id);
        Ok(Plan {
            object,
            label: label.into(),
            says,
            template: Template { file: file.clone(), kind, writes: own.as_ref().map_or_else(|| after.clone(), |own| own.writes(after.clone())) },
            then: Some(Template { file, kind, writes: Writes::Set { site: format!("{}.{field}", solid.id) } }),
            value: 0.0,
            min: 0.1,
            max: 50.0,
            step: 0.1,
            at,
            dir: dir.or_else(|| unit(normal)).unwrap_or([0.0, 1.0, 0.0]),
            picks: edges.iter().map(|p| p.id.clone()).collect(),
        })
    }

    /// Exact corner vertices on one step: a fillet or chamfer statement with `{vertices: ...}` after it.
    fn round_exact_vertices(&mut self, vertices: &[&Pick], chamfer: bool) -> Result<Plan, String> {
        let object = vertices[0].object.clone();
        if vertices.iter().any(|p| p.object != object) {
            return Err("the picked corners are on different parts: bevel one part's corners at a time".into());
        }
        let body = self.exact_topology(&vertices[0].on)?;
        let (inst, k) = self.build_on(vertices)?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to bevel its corners", solid.id));
        }
        let find_vertex = |b: &fab_model::eval::ExactBody, faces: &[String], at_pt: Option<[f64; 3]>| {
            if faces.is_empty() {
                at_pt.and_then(|q| inspect::vertex_near_point(b, q))
            } else {
                let d = |v: &inspect::ExactVertex| at_pt.map_or(0.0, |q| (0..3).map(|i| (v.at[i] - q[i]).powi(2)).sum::<f64>());
                inspect::vertices_at_faces(b, faces).into_iter().min_by(|a, c| d(a).total_cmp(&d(c)))
            }
        };
        let mut own = body.clone().map(|b| crate::hoist::Own::new(program, b));
        let mut max_mm = 50.0_f64;
        let selectors: Vec<String> = vertices
            .iter()
            .map(|p| {
                if let (Some(b), Some(crate::picks::Named::Vertex(faces))) = (&body, &p.named) {
                    if let Some(v) = find_vertex(b, faces, p.at.map(|(q, _)| q)) {
                        if !v.all_convex {
                            return Err("this corner is concave: only convex corners can be beveled".into());
                        }
                        max_mm = max_mm.min((v.min_edge_len * 0.95).max(0.2));
                    }
                }
                let selector = p.selector.clone().ok_or_else(|| format!("pick {} has no name a script can write", p.id))?;
                match (&mut own, &p.named) {
                    (Some(own), Some(crate::picks::Named::Vertex(faces))) if !faces.is_empty() => {
                        Ok(own.vertex(faces, p.at.map(|(q, _)| q))?.unwrap_or(selector))
                    }
                    _ => Ok(selector),
                }
            })
            .collect::<Result<_, String>>()?;
        let (op, field, label) = if chamfer { ("chamfer", "size", "Chamfer") } else { ("fillet", "radius", "Round") };
        let picked = if selectors.len() == 1 { selectors[0].clone() } else { format!("[{}]", selectors.join(" ")) };
        let code = format!("m.brep.{op}({}, {AT_VALUE}, {{vertices: {picked}}})", solid.id);
        let after = Writes::After { solid: solid.id.clone(), code };
        let file = inst.script.file.clone();
        let kind = if chamfer { PKind::Length } else { PKind::Radius };
        let last = vertices[vertices.len() - 1];
        let (mut at, normal) = last.at.unwrap_or(([0.0; 3], [0.0, 1.0, 0.0]));
        let dir = body.and_then(|b| {
            let crate::picks::Named::Vertex(faces) = last.named.as_ref()? else { return None };
            let v = find_vertex(&b, faces, Some(at))?;
            at = v.at;
            unit(v.dir)
        });
        let count = vertices.len();
        let says = format!(
            "{} {count} corner{} of `{id}`: `{id}` becomes its {op}",
            if chamfer { "chamfers" } else { "rounds" },
            if count == 1 { "" } else { "s" },
            id = solid.id
        );
        Ok(Plan {
            object,
            label: label.into(),
            says,
            template: Template { file: file.clone(), kind, writes: own.as_ref().map_or_else(|| after.clone(), |own| own.writes(after.clone())) },
            then: Some(Template { file, kind, writes: Writes::Set { site: format!("{}.{field}", solid.id) } }),
            value: 0.0,
            min: 0.1,
            max: max_mm.clamp(0.5, 50.0),
            step: 0.1,
            at,
            dir: dir.or_else(|| unit(normal)).unwrap_or([0.0, 1.0, 0.0]),
            picks: vertices.iter().map(|p| p.id.clone()).collect(),
        })
    }

    /// A crease or an edit's own edges on a part drawn from its field.
    fn round_field(&mut self, p: &Pick) -> Result<Plan, String> {
        let c = self.compiled.clone().ok_or("nothing is built yet")?;
        let params = self.params()?;
        let (at, normal) = self.handle_spot(p);
        let plan = |template: Template, then: Option<Template>, value: f64, says: String| Plan {
            object: p.object.clone(),
            label: "Round".into(),
            says,
            template,
            then,
            value,
            min: 0.0,
            max: 50.0,
            step: 0.1,
            at,
            dir: unit(normal).unwrap_or([0.0, 1.0, 0.0]),
            picks: vec![p.id.clone()],
        };
        let site_or_param = |inst: &fab_model::program::Instance, sid: &str, field: &str, node: Option<&makepad_script::syntax::Node>| site_or_param(&params, inst, sid, field, node);
        match p.kind {
            Kind::Crease => {
                let [a, b] = [&p.solids[0], p.solids.get(1).ok_or("a crease names two solids")?];
                let (fa, fb) = (self.facts(a)?, self.facts(b)?);
                let joint = fa.parents.iter().find(|x| fb.parents.contains(x)).cloned().ok_or_else(|| format!("`{}` and `{}` meet in the object's own statement: join them with m.blend to round where they meet", fa.short, fb.short))?;
                let (inst, i) = c.part(&joint).ok_or_else(|| format!("no solid '{joint}'"))?;
                let program = &inst.script.program;
                let solid = &program.solids[i];
                let sid = solid.id.clone();
                let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
                let call = makepad_model_script::lang::edit::part_call(program, solid)?;
                let syn = &program.names.syntax;
                let fields = makepad_model_script::lang::edit::call_fields(syn, &call, proto);
                let node = |name: &str| fields.iter().find(|(f, _)| f == name).and_then(|(_, at)| syn.node(at.loc()));
                let src = inst.script.source();
                let file = inst.script.file.clone();
                let template = |writes: Writes| Template { file: file.clone(), kind: PKind::Radius, writes };
                match solid.proto {
                    "Blend" | "Carve" => {
                        let (writes, value) = site_or_param(inst, &sid, "radius", node("radius"))?.ok_or_else(|| format!("`{sid}` has no radius written"))?;
                        let what = if solid.proto == "Blend" { "blend" } else { "carve's edge" };
                        Ok(plan(template(writes), None, value, format!("rounds the crease: `{sid}`'s {what}, every crease it makes")))
                    }
                    "Union" | "Difference" => {
                        let (Some(na), Some(nb)) = (node("a"), node("b")) else { return Err(format!("`{sid}`'s operands are not written in its call")) };
                        let a_text = text(src, na).trim().to_string();
                        let b_text = match &nb.kind {
                            makepad_script::syntax::Kind::Array { items, .. } => items.iter().map(|x| text(src, x).trim()).collect::<Vec<_>>().join(" "),
                            _ => text(src, nb).trim().to_string(),
                        };
                        let (code, was, now) = if solid.proto == "Union" { (format!("m.blend([{a_text} {b_text}], {AT_VALUE})"), "union", "blend") } else { (format!("m.carve({a_text}, {}, {AT_VALUE})", text(src, nb).trim()), "subtract", "carve") };
                        let then = template(Writes::Set { site: format!("{sid}.radius") });
                        Ok(plan(template(Writes::Replace { solid: sid.clone(), code }), Some(then), 0.0, format!("rounds the crease: `{sid}` becomes a {now} (was a {was})")))
                    }
                    other => Err(format!("`{}` and `{}` are joined by `{sid}` ({}): only unions, subtracts, blends and carves round where they meet", fa.short, fb.short, other.to_lowercase())),
                }
            }
            Kind::Edges => {
                let f = self.facts(&p.solids[0])?;
                let (inst, i) = c.part(&f.id).ok_or_else(|| format!("no solid '{}'", f.id))?;
                let solid = &inst.script.program.solids[i];
                if solid.proto != "Box" {
                    return Err(format!("`{}` ({}) has no rounding of its own: round a crease where it meets another edit", f.short, f.builder));
                }
                let sid = solid.id.clone();
                let program = &inst.script.program;
                let node = makepad_model_script::lang::edit::part_call(program, solid).ok().and_then(|call| {
                    let syn = &program.names.syntax;
                    let fields = makepad_model_script::lang::edit::call_fields(syn, &call, makepad_model_script::lang::protos::proto("Box")?);
                    fields.iter().find(|(name, _)| name == "radius").and_then(|(_, at)| syn.node(at.loc()))
                });
                let template = |writes: Writes| Template { file: inst.script.file.clone(), kind: PKind::Radius, writes };
                let says = format!("rounds all edges of `{sid}`");
                match site_or_param(inst, &sid, "radius", node)? {
                    Some((writes, value)) => Ok(plan(template(writes), None, value, says)),
                    None => {
                        let then = template(Writes::Set { site: format!("{sid}.radius") });
                        Ok(plan(template(Writes::Field { solid: sid.clone(), field: "radius".into(), code: AT_VALUE.into() }), Some(then), 0.0, says))
                    }
                }
            }
            _ => Err(NOTHING.into()),
        }
    }

    /// Where a field pick's handle goes: where it was pointed at; for a pick named without a point
    /// (the AI's), on the part's surface by the crease (the nearest points of its two solids'
    /// surfaces, taken in turn, meet on it) or by the edit's corner. A few surface queries, once
    /// per plan.
    fn handle_spot(&mut self, p: &Pick) -> ([f64; 3], [f64; 3]) {
        if let Some(at) = p.at {
            return at;
        }
        let mut q = p.bounds.map_or([0.0; 3], |(lo, hi)| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]);
        match (p.kind, p.solids.as_slice()) {
            (Kind::Crease, [a, b]) => {
                if let (Ok(a), Ok(b)) = (self.surface_query(a), self.surface_query(b)) {
                    for _ in 0..12 {
                        let Some((x, _)) = b.nearest_model(q) else { break };
                        let Some((y, _)) = a.nearest_model(x) else { break };
                        q = y;
                    }
                }
            }
            _ => {
                if let Some((_, hi)) = p.bounds {
                    q = hi;
                }
            }
        }
        let on = self.build_on(&[p]).ok().map(|(inst, k)| fab_model::program::part_id(&inst.name, &inst.script.program.solids[k].id));
        on.and_then(|id| self.surface_query(&id).ok()).and_then(|s| s.nearest_model(q)).unwrap_or((q, [0.0, 1.0, 0.0]))
    }

    /// The plate with a command's batch made (a round at a dragged value), evaluated, not
    /// committed: only the instances it edits rebuild, their fields meshed in draft. `cancelled`
    /// stops the build at its next check.
    pub fn preview_changes(&mut self, changes: &[fab_model::Change], cancelled: Option<&dyn Fn() -> bool>) -> Result<(std::sync::Arc<fab_model::program::Compiled>, std::sync::Arc<fab_model::eval::Evaluated>, std::sync::Arc<Vec<fab_model::params::PartParams>>), String> {
        let compiled = self.compiled.clone().ok_or("nothing is built yet")?;
        let parts = self.params().ok();
        let prev_part_count = self.last.as_ref().map(|ev| ev.plate.parts.len());
        // the instance the first change edits builds in draft
        let instance = changes.iter().find_map(|c| match c {
            fab_model::Change::Script { file, .. } => compiled.instances.iter().find(|i| &i.script.file == file).map(|i| i.name.clone()),
            fab_model::Change::Param { instance, .. } => Some(instance.clone()),
            _ => None,
        });
        self.eval.draft = instance.clone().map(|i| (i, crate::PREVIEW_DRAFT));
        let built = self.model.preview(&mut self.eval, changes, cancelled);
        self.eval.draft = None;
        let (_, c, ev) = built.map_err(|e| e.to_string())?;
        // Reuse unchanged instances' parameter models and measured handle rates when only one
        // unshared instance changed and the placed part list stayed intact (even when the single
        // edited instance temporarily appends a new emitted solid name such as `merged_done_fillet`).
        let fast_model = instance.as_deref().zip(parts.as_deref()).and_then(|(inst_name, old)| {
            let inst = c.instance(inst_name)?;
            let unshared = c.instances.iter().filter(|i| i.script.file == inst.script.file).count() == 1;
            let same_parts = c.instances.len() == compiled.instances.len()
                && prev_part_count == Some(ev.plate.parts.len())
                && old.len() == ev.plate.parts.len()
                && old.iter().zip(ev.plate.placed_parts()).all(|(pp, pt)| {
                    pp.object == pt.object
                        || (fab_model::program::split_id(&pp.object).is_some_and(|(i, _)| i == inst_name)
                            && fab_model::program::split_id(&pt.object).is_some_and(|(i, _)| i == inst_name))
                });
            (unshared && same_parts).then(|| fab_model::params::model_with(&c, &ev, old, inst_name, &inst.script))
        });
        let model = std::sync::Arc::new(fast_model.unwrap_or_else(|| fab_model::params::model(&c, &ev)));
        let (c, ev) = self.previewed(c, ev);
        Ok((c, ev, model))
    }

    /// Evaluate `changes` against the pre-edit snapshot of undo step `expected_seq` without
    /// committing: used for live post-operation Tab previews so relative or additive edits never
    /// compound on top of the just-committed gesture.
    pub fn preview_changes_on_base(
        &mut self,
        expected_seq: u64,
        changes: &[fab_model::Change],
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<(std::sync::Arc<fab_model::program::Compiled>, std::sync::Arc<fab_model::eval::Evaluated>, std::sync::Arc<Vec<fab_model::params::PartParams>>), String> {
        let compiled = self.compiled.clone();
        let instance = changes.iter().find_map(|c| match c {
            fab_model::Change::Script { file, .. } => compiled.as_ref().and_then(|comp| comp.instances.iter().find(|i| &i.script.file == file).map(|i| i.name.clone())),
            fab_model::Change::Param { instance, .. } => Some(instance.clone()),
            _ => None,
        });
        self.eval.draft = instance.map(|i| (i, crate::PREVIEW_DRAFT));
        let built = self.model.preview_on_undo_base(&mut self.eval, expected_seq, changes, cancelled);
        self.eval.draft = None;
        let (_, c, ev) = built.map_err(|e| e.to_string())?;
        let model = std::sync::Arc::new(fab_model::params::model(&c, &ev));
        let (c, ev) = self.previewed(c, ev);
        Ok((c, ev, model))
    }

    /// The AI's round: the picks (`picks`, default all), `radius` (mm; a chamfer's size with
    /// `chamfer: true`) committed as one undo step; without `radius`, what it would write.
    pub(crate) fn round_tool(&mut self, args: &Value) -> Reply {
        let ids = pick_ids(args);
        let chamfer = matches!(args.get("chamfer"), Some(Value::Bool(true)));
        let plan = match self.round_plan(&ids, chamfer) {
            Ok(plan) => plan,
            Err(e) => return Reply::err(e),
        };
        let Some(radius) = args.get("radius").and_then(mm_arg) else {
            let writes = written(&plan.template, "<value>");
            return Reply::ok(obj(vec![("label", s(&plan.label)), ("says", s(&plan.says)), ("object", s(&plan.object)), ("value", n(plan.value)), ("min", n(plan.min)), ("max", n(plan.max)), ("writes", s(writes)), ("picks", arr(plan.picks.iter().map(s)))]));
        };
        // (a round that writes something new is no round at 0)
        let low = if plan.then.is_some() { plan.min.max(0.1) } else { plan.min };
        if !(low..=plan.max).contains(&radius) {
            return Reply::err(format!("{} takes {low} to {} mm", plan.label.to_lowercase(), plan.max));
        }
        self.commit(TOOL, plan.template.changes(radius))
    }
}
