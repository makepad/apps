//! `fab.pull`: a picked face of an exact part moved along its normal by one number, the face's
//! travel. The view's Pull drags it at a handle on the face; the AI gives it. Both write the same
//! edit: the written values that make that face, each moved as far as the face goes:
//!
//! - a box's face: its size on that axis, and its centre (`at`) by half, so the opposite face
//!   stays (`at` written where the box had none);
//! - a cylinder's top or bottom: its height and its centre by half; its wall: its radius (and a
//!   cone's top radius);
//! - a sphere's wall: its radius; an extrude's top: its height (twice the travel when it is
//!   pulled both ways, its bottom then moving as far).
//!
//! A solid cut away from another (a subtract's second operand) has its faces turned inside
//! out: pulling such a face out of the material makes it smaller (a bore's wall pulled out is
//! its radius made smaller).
//!
//! A value written as a number is set where it is, a declared parameter set as that parameter;
//! a value worked out from others is refused, naming what it is made of. A flat face no written
//! value moves on its own (a side of an extrude, a face of a boolean's cut) is pulled by a step
//! of its own: the part's body becomes `m.brep.pull(body, {face: <face> by: d})` right after
//! what it was (`Edit::After`, the part keeping its name), and once that is written, its `by`.
//! A curved face no value moves is refused. The plan is read from the pick, the exact body and
//! the committed program; nothing is built for it.
use crate::picks::{Kind, Named, Pick};
use crate::round::{mm_arg, site_or_param, unit, written, Plan};
use crate::hoist::Own;
use crate::{inspect, Reply, Session};
use fab_model::params::{xf_dir, xf_point, Kind as PKind, Linked, PartParams, Template, Writes, AT_VALUE};
use fab_model::program::Instance;
use makepad_csg_graph::edges::Role;
use makepad_model_script::lang::{edit, Solid};
use makepad_script::syntax::{Kind as SKind, Node};

/// The tool's name, for the AI and for the view's own pulls.
pub const TOOL: &str = "pull";

/// What a pick must be for a pull.
const NOTHING: &str = "pick a face of an exact part to pull first (E)";

/// The smallest a pulled size gets (mm).
const LEAST: f64 = 0.1;

/// The farthest a face pulls out in one go (mm), as far as a part on the bed goes.
const MOST: f64 = 500.0;

/// What moves a builder's face along its normal: the fields that size it, each by its rate per mm
/// of travel, and the axis and side of a centred builder's `at`, which moves by half.
struct Drive {
    sizes: Vec<(&'static str, f64)>,
    centre: Option<(usize, f64)>,
}

/// The drive of face `role` of a builder `proto`; none: no written value moves it on its own.
fn drive(proto: &str, role: &str, written: &dyn Fn(&str) -> Option<String>) -> Option<Drive> {
    const SIZE: [&str; 3] = ["size.0", "size.1", "size.2"];
    let sized = |sizes: Vec<(&'static str, f64)>, centre| Some(Drive { sizes, centre });
    match (proto, role) {
        ("BrepBox", role) => {
            // (the faces by axis and side as the kernel names them)
            let (k, side) = match role {
                "left" => (0, -1.0),
                "right" => (0, 1.0),
                "bottom" => (1, -1.0),
                "top" => (1, 1.0),
                "back" => (2, -1.0),
                "front" => (2, 1.0),
                _ => return None,
            };
            sized(vec![(SIZE[k], 1.0)], Some((k, side)))
        }
        ("BrepCylinder", "top") => sized(vec![("height", 1.0)], Some((1, 1.0))),
        ("BrepCylinder", "bottom") => sized(vec![("height", 1.0)], Some((1, -1.0))),
        ("BrepCylinder", "wall") => {
            let mut sizes = vec![("radius", 1.0)];
            if written("top_radius").is_some() {
                sizes.push(("top_radius", 1.0));
            }
            sized(sizes, None)
        }
        ("BrepSphere", "wall") => sized(vec![("radius", 1.0)], None),
        ("BrepExtrude", "top") => sized(vec![("height", if written("both").as_deref() == Some("true") { 2.0 } else { 1.0 })], None),
        ("BrepText", "top") => sized(vec![("depth", 1.0)], None),
        _ => None,
    }
}

/// The node of value path `path` (`height`, `size.1`) in a call's fields: an element of a written
/// list by its index.
fn path_node<'a>(syn: &'a makepad_script::syntax::Syntax, fields: &[(String, edit::FieldAt)], path: &str) -> Option<&'a Node> {
    let (field, index) = match path.split_once('.') {
        Some((f, i)) => (f, Some(i.parse::<usize>().ok()?)),
        None => (path, None),
    };
    let node = fields.iter().find(|(f, _)| f == field).and_then(|(_, at)| syn.node(at.loc()))?;
    match (index, &node.kind) {
        (None, _) => Some(node),
        (Some(i), SKind::Array { items, .. }) => items.get(i),
        _ => None,
    }
}

fn mat34_mul(a: &[[f64; 4]; 3], b: &[[f64; 4]; 3]) -> [[f64; 4]; 3] {
    std::array::from_fn(|r| [
        a[r][0] * b[0][0] + a[r][1] * b[1][0] + a[r][2] * b[2][0],
        a[r][0] * b[0][1] + a[r][1] * b[1][1] + a[r][2] * b[2][1],
        a[r][0] * b[0][2] + a[r][1] * b[1][2] + a[r][2] * b[2][2],
        a[r][0] * b[0][3] + a[r][1] * b[1][3] + a[r][2] * b[2][3] + a[r][3],
    ])
}

fn det3(m: &[[f64; 4]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// When `origin_idx` feeds into `step_idx` on a subtracted (`BrepDifference` / `Difference`)
/// branch (`material_side < 0`), return `(target_idx, m_above)` where `target_idx` is the
/// outermost top-level named solid on that subtracted branch (e.g. `op2` in
/// `m.brep.subtract(op1, op2)`) and `m_above` is the accumulated placement transform strictly
/// above `target_idx` up to `step_idx` (maps `target_idx` local coords -> `step_idx` coords).
fn subtracted_operand_target(
    program: &makepad_model_script::lang::Program,
    step_idx: usize,
    origin_idx: usize,
) -> Option<(usize, [[f64; 4]; 3])> {
    let solids = &program.solids;
    let mut seen = vec![false; solids.len()];
    let mut path: Vec<(usize, bool)> = Vec::new();
    fn dfs(
        solids: &[Solid],
        cur: usize,
        origin: usize,
        sign: f64,
        cut_edge: bool,
        seen: &mut [bool],
        path: &mut Vec<(usize, bool)>,
    ) -> Option<f64> {
        path.push((cur, cut_edge));
        if cur == origin {
            return Some(sign);
        }
        if !seen[cur] {
            seen[cur] = true;
            let cut = matches!(solids[cur].proto, "BrepDifference" | "Difference");
            for (n, &input) in solids[cur].inputs.iter().enumerate() {
                let is_cut = cut && n > 0;
                if let Some(s) = dfs(solids, input, origin, if is_cut { -sign } else { sign }, is_cut, seen, path) {
                    return Some(s);
                }
            }
        }
        path.pop();
        None
    }
    let sign = dfs(solids, step_idx, origin_idx, 1.0, false, &mut seen, &mut path)?;
    if sign >= 0.0 {
        return None;
    }
    let sub_pos = path.iter().position(|(_, cut)| *cut)?;
    let target_pos = (sub_pos..path.len()).find(|&idx| {
        let s = &solids[path[idx].0];
        s.named && s.call.is_none()
    })?;
    let target_idx = path[target_pos].0;
    let mut m_above = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    for &(node_idx, _) in &path[..target_pos] {
        if let Some((at, rotate, scale)) = fab_model::eval::own_placement(program, node_idx) {
            let step_m = makepad_csg_graph::eval::transform_matrix(at, rotate, scale);
            m_above = mat34_mul(&m_above, &step_m);
        }
    }
    Some((target_idx, m_above))
}

fn fmt_mm(val: f64) -> String {
    let r = (val * 1000.0).round() / 1000.0;
    if r.abs() < 1e-6 {
        "0".to_string()
    } else {
        format!("{}mm", trim_dec(r))
    }
}

fn fmt_num(val: f64) -> String {
    let r = (val * 1_000_000.0).round() / 1_000_000.0;
    if r.abs() < 1e-9 {
        "0".to_string()
    } else {
        trim_dec(r)
    }
}

fn fmt_pt(pt: [f64; 3]) -> String {
    format!("[{}, {}, {}]", fmt_mm(pt[0]), fmt_mm(pt[1]), fmt_mm(pt[2]))
}

fn fmt_dir(d: [f64; 3]) -> String {
    format!("[{}, {}, {}]", fmt_num(d[0]), fmt_num(d[1]), fmt_num(d[2]))
}

/// A cutter's faces point into its material. Count reversals only between the picked
/// step and the builder that supplied the face, including when another step shares it.
fn material_side(solids: &[Solid], step: usize, origin: usize) -> Option<f64> {
    let mut pending = vec![(step, 1.0)];
    let mut seen = vec![false; solids.len()];
    while let Some((i, sign)) = pending.pop() {
        if i == origin {
            return Some(sign);
        }
        if !seen[i] {
            seen[i] = true;
            let cut = matches!(solids[i].proto, "BrepDifference" | "Difference");
            for (n, &input) in solids[i].inputs.iter().enumerate().rev() {
                pending.push((input, if cut && n > 0 { -sign } else { sign }));
            }
        }
    }
    None
}

impl Session {
    /// The pull of the face picked last among picks `ids` (none: all of them).
    pub fn pull_plan(&mut self, ids: &[String]) -> Result<Plan, String> {
        let picks = self.chosen_picks(ids)?;
        let faces: Vec<_> = picks.iter().filter(|p| p.kind == Kind::Face).collect();
        let p = *faces.last().ok_or(NOTHING)?;
        let Some(Named::Face(name)) = &p.named else { return Err(NOTHING.into()) };
        let b = self.exact_topology(&p.on)?.ok_or_else(|| format!("`{}` is not an exact part: pull takes an exact part's face", p.on))?;
        let params = self.params()?;
        let (inst, k) = self.build_on(&faces)?;
        let program = &inst.script.program;
        let step = &program.solids[k];
        if !step.named || step.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to pull `{name}`", step.id));
        }
        // (by its copy's own name, where the body holds the part twice)
        let mut own = Own::new(program, b);
        let (face, name) = own.face(name, p.at.map(|(q, _)| q))?;
        let b = &own.body;
        let face = b.faces.iter().find(|f| f.id == face).expect("own.face found it");
        let pull_step = || Self::pull_step(p, &name, face, inst, step, &params);
        if !own.hoists.is_empty() {
            // an inline copy named on the way: its builder is every copy's, so a pull step of its
            // own, once the copy has its `let`
            let hoists = own.hoists.clone();
            let mut plan = pull_step()?;
            plan.template.writes = Writes::Hoisted { hoists, then: Box::new(plan.template.writes) };
            return Ok(plan);
        }
        let named = inspect::face_named(b, face.id, &name).ok_or_else(|| format!("the part has no face `{name}` any more"))?;
        let sid = b.parts.get(&named.origin).cloned().ok_or_else(|| format!("`{name}` comes from no solid of the script"))?;
        let Role::Named(role) = &named.role else {
            return pull_step();
        };
        let role = role.name();
        let i = program.solids.iter().position(|s| s.id == sid).ok_or_else(|| format!("no solid '{sid}'"))?;
        let solid = &program.solids[i];
        let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
        let call = edit::part_call(program, solid)?;
        let syn = &program.names.syntax;
        let fields = edit::call_fields(syn, &call, proto);
        let src = inst.script.source();
        let node_text = |path: &str| path_node(syn, &fields, path).map(|n| crate::round::text(src, n).trim().to_string());
        let Some(d) = drive(solid.proto, role, &node_text) else {
            // On a subtracted boolean operand (e.g. `op2` in `m.brep.subtract(op1, op2)`), move the
            // cutter's own plane via `m.brep.transform_face` before the subtraction instead of
            // appending a post-boolean `m.brep.pull`, so the cut grows/shrinks cleanly with no seam.
            if let (Some(normal), Some((target_idx, m_above))) = (face.normal.and_then(unit), subtracted_operand_target(program, k, i)) {
                let m_inv = fab_model::weave::invert(&m_above);
                let n_local = xf_dir(&m_inv, normal);
                let origin_local = xf_point(&m_inv, face.at);
                let target_id = program.solids[target_idx].id.clone();
                let comp = |c: f64| -> String {
                    if c.abs() < 1e-6 {
                        "0".to_string()
                    } else if (c - 1.0).abs() < 1e-6 {
                        AT_VALUE.to_string()
                    } else if (c + 1.0).abs() < 1e-6 {
                        format!("0 - {AT_VALUE}")
                    } else {
                        format!("({}) * {AT_VALUE}", fmt_num(c))
                    }
                };
                let tr = format!("[{}, {}, {}]", comp(n_local[0]), comp(n_local[1]), comp(n_local[2]));
                let code = format!(
                    "m.brep.transform_face({target_id}, {{face: {name} translate: {tr} origin: {}}})",
                    fmt_pt(origin_local),
                );
                let at = p.at.map_or(face.at, |(q, _)| q);
                return Ok(Plan {
                    object: p.object.clone(),
                    label: "Pull".into(),
                    says: format!("moves subtracted face `{name}` on `{target_id}` cleanly before subtraction"),
                    template: Template {
                        file: inst.script.file.clone(),
                        kind: PKind::Length,
                        writes: Writes::After { solid: target_id, code },
                    },
                    then: None,
                    value: 0.0,
                    min: -MOST,
                    max: MOST,
                    step: 0.1,
                    at,
                    dir: normal,
                    picks: vec![p.id.clone()],
                });
            }
            return pull_step();
        };
        if d.centre.is_some() && node_text("rotate").is_some() {
            return Err(format!("`{sid}` is turned (`rotate:`): its size and `at` move along different axes, so pulling `{name}` would move the faces beside it"));
        }
        let Some(flip) = material_side(&program.solids, k, i) else { return pull_step() };
        let mut links = Vec::new();
        let (mut least, mut most) = (f64::MIN, MOST);
        let mut sized: Option<Writes> = None;
        for (path, rate) in &d.sizes {
            let Some((writes, base)) = site_or_param(&params, inst, &sid, path, path_node(syn, &fields, path))? else {
                return Err(format!("`{sid}`'s {path} is not written in its call: write it to pull `{name}`"));
            };
            // (no size below the least)
            let rate = rate * flip;
            if rate > 0.0 {
                least = least.max(-(base - LEAST) / rate);
            } else {
                most = most.min((base - LEAST) / -rate);
            }
            sized.get_or_insert(writes.clone());
            links.push(Linked { writes, base, rate });
        }
        if let Some((k, side)) = d.centre.map(|(k, side)| (k, side * flip)) {
            let path = format!("at.{k}");
            match fields.iter().find(|(f, _)| f == "at").and_then(|(_, at)| syn.node(at.loc())) {
                // centred on the origin: `at` written, the face's axis moving
                None => {
                    let mut point = ["0"; 3];
                    point[k] = AT_VALUE;
                    links.push(Linked { writes: Writes::Field { solid: sid.clone(), field: "at".into(), code: format!("[{}]", point.join(", ")) }, base: 0.0, rate: side * 0.5 });
                }
                Some(at) => {
                    let at_k = path_node(syn, &fields, &path).ok_or_else(|| format!("`{sid}`'s at is not written as [x y z] (`{}`): pull its size instead", crate::round::text(src, at).trim()))?;
                    match site_or_param(&params, inst, &sid, &path, Some(at_k)) {
                        Ok(Some((writes, base))) if Some(&writes) != sized.as_ref() => links.push(Linked { writes, base, rate: side * 0.5 }),
                        Ok(_) => return Err(format!("`{sid}`'s size and at are one parameter: pulling `{name}` would move both faces")),
                        // worked out from the parameter that sizes it: the script keeps the face
                        // across from it where it is already
                        Err(_) if matches!(&sized, Some(Writes::Param { name: n, .. }) if crate::round::text(src, at_k).split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).any(|w| w == n)) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        // the handle: where the face was pointed at (on its plane where it is flat), out along
        // its normal
        let (q, pointed) = p.at.unwrap_or((face.at, face.normal.unwrap_or([0.0, 1.0, 0.0])));
        let (at, dir) = match face.normal.and_then(unit) {
            Some(n) => {
                let off = (0..3).map(|k| (face.at[k] - q[k]) * n[k]).sum::<f64>();
                ([q[0] + n[0] * off, q[1] + n[1] * off, q[2] + n[2] * off], n)
            }
            None => (q, unit(pointed).unwrap_or([0.0, 1.0, 0.0])),
        };
        let what = d.sizes.iter().map(|(path, _)| *path).chain(d.centre.map(|_| "at")).collect::<Vec<_>>().join(" and ");
        Ok(Plan {
            object: p.object.clone(),
            label: "Pull".into(),
            says: format!("pulls `{name}` out (in, below 0): `{sid}`'s {what}"),
            template: Template { file: inst.script.file.clone(), kind: PKind::Length, writes: Writes::Many(links) },
            then: None,
            value: 0.0,
            min: least.min(0.0),
            max: most.max(0.0),
            step: 0.1,
            at,
            dir,
            picks: vec![p.id.clone()],
        })
    }

    /// A face no written value moves: a pull step of its own on the picked step (`by` the
    /// face's travel), the step keeping its name; once written, its `by`.
    /// Supports both flat faces (linear normal sweep) and cylindrical/conical band faces
    /// (concentric radial extrude).
    fn pull_step(p: &Pick, name: &str, face: &makepad_csg_graph::BrepEntity, inst: &Instance, solid: &Solid, params: &[PartParams]) -> Result<Plan, String> {
        let normal = match face.normal {
            Some(n) => n,
            None if matches!(face.kind, "cone" | "cylinder" | "extrusion" | "revolution" | "offset" | "nurbs") => {
                p.at.and_then(|(_, n)| unit(n)).unwrap_or([0.0, 1.0, 0.0])
            }
            None => {
                return Err(format!("no written value moves `{name}` on its own, and only a flat or cylindrical face pulls by a step of its own: `{name}` is curved"));
            }
        };
        let sid = solid.id.clone();
        // the face the part's own pull step moves: that step's `by`, not a second pull
        let mut again = None;
        if solid.proto == "BrepPull" {
            let program = &inst.script.program;
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let src = inst.script.source();
            if path_node(syn, &fields, "face").is_some_and(|n| crate::round::text(src, n).trim() == name) {
                again = site_or_param(params, inst, &sid, "by", path_node(syn, &fields, "by"))?;
            }
        }
        let at = p.at.map_or(face.at, |(q, _)| q);
        let dir = unit(normal).unwrap_or([0.0, 1.0, 0.0]);
        let file = inst.script.file.clone();
        if let Some((writes, base)) = again {
            return Ok(Plan {
                object: p.object.clone(),
                label: "Pull".into(),
                says: format!("pulls `{name}` out (in, below 0): `{sid}`'s by"),
                template: Template { file, kind: PKind::Length, writes: Writes::Many(vec![Linked { writes, base, rate: 1.0 }]) },
                then: None,
                value: 0.0,
                min: -MOST,
                max: MOST,
                step: 0.1,
                at,
                dir,
                picks: vec![p.id.clone()],
            });
        }
        Ok(Plan {
            object: p.object.clone(),
            label: "Pull".into(),
            says: format!("pulls `{name}` out (in, below 0): `{sid}` becomes its pull"),
            template: Template { file: file.clone(), kind: PKind::Length, writes: Writes::After { solid: sid.clone(), code: format!("m.brep.pull({sid}, {{face: {name} by: {AT_VALUE}}})") } },
            then: Some(Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.by") } }),
            value: 0.0,
            min: -MOST,
            max: MOST,
            step: 0.1,
            at,
            dir,
            picks: vec![p.id.clone()],
        })
    }

    /// The AI's pull: the face picked last among `picks` (default all) moved `by` mm along its
    /// normal (out; in below 0), committed as one undo step; without `by`, what it would write.
    pub(crate) fn pull_tool(&mut self, args: &makepad_model::json::Value) -> Reply {
        use crate::out::{arr, n, obj, s};
        let ids = crate::round::pick_ids(args);
        let plan = match self.pull_plan(&ids) {
            Ok(plan) => plan,
            Err(e) => return Reply::err(e),
        };
        let Some(by) = args.get("by").and_then(mm_arg) else {
            let writes = written(&plan.template, "<by>");
            return Reply::ok(obj(vec![("label", s(&plan.label)), ("says", s(&plan.says)), ("object", s(&plan.object)), ("min", n(plan.min)), ("max", n(plan.max)), ("writes", s(writes)), ("picks", arr(plan.picks.iter().map(s)))]));
        };
        if !(plan.min..=plan.max).contains(&by) {
            return Reply::err(format!("pull takes {:.1} to {} mm here", plan.min, plan.max));
        }
        self.commit(TOOL, plan.template.changes(by))
    }

    /// Face extrude plan for the direct-manipulation Face Gizmo: on flat faces always adds a
    /// crisp `m.brep.pull(sid, {face: <name>, by: ...})` boss/pocket step from the exact trimmed
    /// face outline (even on beveled/filleted sketch extrusions), falling back to `pull_plan`
    /// for curved faces (such as a cylinder wall or sphere).
    pub fn extrude_face_plan(&mut self, ids: &[String]) -> Result<Plan, String> {
        let picks = self.chosen_picks(ids)?;
        let faces: Vec<_> = picks.iter().filter(|p| p.kind == Kind::Face).collect();
        let p = *faces.last().ok_or(NOTHING)?;
        let Some(Named::Face(name)) = &p.named else { return Err(NOTHING.into()) };
        let b = self.exact_topology(&p.on)?.ok_or_else(|| format!("`{}` is not an exact part: extrude takes an exact part's face", p.on))?;
        let params = self.params()?;
        let (inst, k) = self.build_on(&faces)?;
        let program = &inst.script.program;
        let step = &program.solids[k];
        if !step.named || step.call.is_some() {
            return self.pull_plan(ids);
        }
        let mut own = Own::new(program, b);
        let (face_id, name) = own.face(name, p.at.map(|(q, _)| q))?;
        let b = &own.body;
        let face = b.faces.iter().find(|f| f.id == face_id).expect("own.face found it");
        if face.normal.is_none() {
            return self.pull_plan(ids);
        }
        let mut plan = Self::pull_step(p, &name, face, inst, step, &params)?;
        if !own.hoists.is_empty() {
            plan.template.writes = Writes::Hoisted {
                hoists: own.hoists.clone(),
                then: Box::new(plan.template.writes),
            };
        }
        Ok(plan)
    }

    /// When the picked face belongs to a subtracted boolean operand (e.g. `op2.right` in
    /// `m.brep.subtract(op1, op2)`), move that subtracted operand's plane directly via
    /// `m.brep.transform_face` so it grows/shrinks in the dragged direction and cleanly subtracts
    /// more/less volume with no coplanar seam edge. Returns `Ok(None)` for non-subtracted faces.
    pub fn extrude_subtracted_face_changes(&mut self, ids: &[String], by: f64) -> Result<Option<Vec<fab_model::Change>>, String> {
        let picks = self.chosen_picks(ids)?;
        let faces: Vec<_> = picks.iter().filter(|p| p.kind == Kind::Face).collect();
        let p = *faces.last().ok_or(NOTHING)?;
        let Some(Named::Face(name)) = &p.named else { return Ok(None) };
        let Some(b) = self.exact_topology(&p.on)? else { return Ok(None) };
        let (inst, k) = self.build_on(&faces)?;
        let program = &inst.script.program;
        let step = &program.solids[k];
        if !step.named || step.call.is_some() {
            return Ok(None);
        }
        let mut own = Own::new(program, b);
        let (face_id, resolved_name) = own.face(name, p.at.map(|(q, _)| q))?;
        if !own.hoists.is_empty() {
            return Ok(None);
        }
        let b = &own.body;
        let face = b.faces.iter().find(|f| f.id == face_id).expect("own.face found it");
        let Some(n) = face.normal.and_then(unit) else {
            return Ok(None);
        };
        let Some(named) = inspect::face_named(b, face.id, &resolved_name) else {
            return Ok(None);
        };
        let Some(sid) = b.parts.get(&named.origin) else {
            return Ok(None);
        };
        let Some(origin_idx) = program.solids.iter().position(|s| s.id == *sid) else {
            return Ok(None);
        };
        if subtracted_operand_target(program, k, origin_idx).is_none() {
            return Ok(None);
        }
        let translate = [n[0] * by, n[1] * by, n[2] * by];
        let origin = face.at;
        drop(own);
        let changes = self.transform_face_changes(ids, translate, origin, [0.0, 1.0, 0.0], 0.0, [1.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0])?;
        Ok(Some(changes))
    }

    /// Build model changes applying `m.brep.transform_face` (direct B-rep move, tilt, or scale
    /// with tangent blend following) on the picked face of an exact body, in the part's model frame.
    /// When the picked face originates from a subtracted boolean operand (`op2` in
    /// `m.brep.subtract(op1, op2)`), applies `transform_face` directly to that subtracted operand
    /// before the boolean so the cut grows/shrinks cleanly without leaving a coplanar seam edge.
    #[allow(clippy::too_many_arguments)]
    pub fn transform_face_changes(
        &mut self,
        ids: &[String],
        translate: [f64; 3],
        origin: [f64; 3],
        axis: [f64; 3],
        angle_deg: f64,
        scale: [f64; 2],
        u: [f64; 3],
        v: [f64; 3],
    ) -> Result<Vec<fab_model::Change>, String> {
        let picks = self.chosen_picks(ids)?;
        let faces: Vec<_> = picks.iter().filter(|p| p.kind == Kind::Face).collect();
        let p = *faces.last().ok_or(NOTHING)?;
        let Some(Named::Face(name)) = &p.named else { return Err(NOTHING.into()) };
        let b = self.exact_topology(&p.on)?.ok_or_else(|| format!("`{}` is not an exact part", p.on))?;
        let (inst, k) = self.build_on(&faces)?;
        let program = &inst.script.program;
        let step = &program.solids[k];
        if !step.named || step.call.is_some() {
            return Err(format!("`{}` has no top-level `let` binding to transform `{name}`", step.id));
        }
        let mut own = Own::new(program, b);
        let (face_id, resolved_name) = own.face(name, p.at.map(|(q, _)| q))?;
        let file = inst.script.file.clone();

        // Check if this face comes from a subtracted boolean operand so we edit the subtracted
        // cutter solid itself (before `m.brep.subtract`) instead of post-boolean geometry.
        let sub_target = if own.hoists.is_empty() {
            inspect::face_named(&own.body, face_id, &resolved_name)
                .and_then(|n| own.body.parts.get(&n.origin))
                .and_then(|orig_sid| program.solids.iter().position(|s| s.id == *orig_sid))
                .and_then(|orig_idx| subtracted_operand_target(program, k, orig_idx))
        } else {
            None
        };

        let (sid, tr, org, ax, ang, uu, vv) = if let Some((target_idx, m_above)) = sub_target {
            let m_inv = fab_model::weave::invert(&m_above);
            let det_sign = if det3(&m_inv) < 0.0 { -1.0 } else { 1.0 };
            (
                program.solids[target_idx].id.clone(),
                xf_dir(&m_inv, translate),
                xf_point(&m_inv, origin),
                unit(xf_dir(&m_inv, axis)).unwrap_or(axis),
                angle_deg * det_sign,
                unit(xf_dir(&m_inv, u)).unwrap_or(u),
                unit(xf_dir(&m_inv, v)).unwrap_or(v),
            )
        } else {
            (step.id.clone(), translate, origin, axis, angle_deg, u, v)
        };

        let mut fields = vec![format!("face: {resolved_name}")];
        if tr.iter().any(|c| c.abs() > 1e-4) {
            fields.push(format!("translate: {}", fmt_pt(tr)));
        }
        fields.push(format!("origin: {}", fmt_pt(org)));
        if ang.abs() > 1e-4 {
            fields.push(format!("axis: {}", fmt_dir(ax)));
            fields.push(format!("angle: {}deg", fmt_num((ang * 1000.0).round() / 1000.0)));
        }
        if (scale[0] - 1.0).abs() > 1e-4 || (scale[1] - 1.0).abs() > 1e-4 {
            fields.push(format!("scale: [{}, {}]", fmt_num(scale[0]), fmt_num(scale[1])));
            fields.push(format!("u: {}", fmt_dir(uu)));
            fields.push(format!("v: {}", fmt_dir(vv)));
        }
        let code = format!("m.brep.transform_face({sid}, {{{}}})", fields.join(" "));
        let writes = own.writes(Writes::After { solid: sid, code });
        let template = Template { file, kind: PKind::Length, writes };
        Ok(template.changes(0.0))
    }
}

fn trim_dec(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".to_string() } else { s.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_model::{Change, FabModel};
    use fab_plate::machine::Machine;

    #[test]
    fn pushing_subtracted_boolean_face_grows_cutter_cleanly_without_seam() {
        let mut s = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        s.model = FabModel::load("t", "use mod.fab.*\n", Default::default()).unwrap();
        let src = format!(
            "{empty}// Fab merge: 0 round\n\
             fn merge_op_1() {{\n    let box1 = m.brep.box({{size: [30mm 30mm 60mm]}})\n    return box1\n}}\n\
             fn merge_op_2() {{\n    let box2 = m.brep.box({{size: [20mm 16mm 30mm]}})\n    return box2\n}}\n\
             let op1 = m.brep.place(merge_op_1(), {{at: [0mm, 0mm, 0mm]}})\n\
             let op2 = m.brep.place(merge_op_2(), {{at: [10mm, 0mm, 0mm]}})\n\
             let merged_seam = param(0mm, min: -15mm, max: 15mm, label: \"Intersection bevel\", group: \"merged\")\n\
             let merged_body = m.brep.subtract(op1, op2)\n\
             let merged_done = if merged_seam > 0 {{ m.brep.fillet(merged_body, merged_seam, {{edges: {{seam: true}}}}) }} else {{ if merged_seam < 0 {{ m.brep.chamfer(merged_body, 0mm - merged_seam, {{edges: {{seam: true}}}}) }} else {{ m.brep.place(merged_body, {{}}) }} }}\n\
             object(merged_done, name: \"merged\")\n",
            empty = fab_model::program::EMPTY,
        );
        let r = s.commit("add merged subtract", vec![Change::AddInstance {
            file: "merge1.cad.splash".into(),
            source: Some(src),
            name: Some("merge1".into()),
            at: Some([175.0, 160.0]),
        }]);
        assert!(r.ok, "initial subtract build failed: {}", r.text);
        let vol0 = s.exact_body("merge1/merged_done").unwrap().unwrap().measure.volume;
        let sel_args = makepad_model::json::parse(br#"{"set":[{"solid":"merge1/merged_done","select":"op2.left"}]}"#).unwrap();
        let r = s.call("select", &sel_args, None);
        assert!(r.ok, "select op2.left failed: {}", r.text);

        // 1st push: push op2.left deeper into op1 by 6 mm (by = -6.0 along outward face normal +X -> -X).
        let changes1 = s.extrude_subtracted_face_changes(&[], -6.0)
            .expect("extrude_subtracted_face_changes ok")
            .expect("recognized as subtracted operand face");
        let r = s.commit("extrude face", changes1);
        assert!(r.ok, "1st subtracted push failed: {}", r.text);
        let text1 = s.compiled.as_ref().unwrap().instance("merge1").unwrap().script.source().to_string();
        assert!(!text1.contains("m.brep.pull("), "must not append post-boolean m.brep.pull seam: {text1}");
        assert!(text1.contains("let op2 = m.brep.transform_face(op2_place"), "must transform op2 directly before subtract: {text1}");
        let vol1 = s.exact_body("merge1/merged_done").unwrap().unwrap().measure.volume;
        // Pocket cross-section is 16mm (Y) * 30mm (Z) = 480 mm^2; pushing 6mm deeper removes 2880 mm^3.
        assert!(((vol0 - vol1) - 2880.0).abs() < 20.0, "expected ~2880 mm^3 removed, got vol0={vol0} vol1={vol1} diff={}", vol0 - vol1);
        assert!(!s.last.as_ref().unwrap().seams.is_empty(), "merged seam outline updates cleanly");

        // 2nd consecutive push on the same face (now named op2_place.left) by another 4 mm deeper!
        let sel_args2 = makepad_model::json::parse(br#"{"set":[{"solid":"merge1/merged_done","select":"op2_place.left"}]}"#).unwrap();
        let r = s.call("select", &sel_args2, None);
        assert!(r.ok, "select op2_place.left failed: {}", r.text);
        let changes2 = s.extrude_subtracted_face_changes(&[], -4.0)
            .expect("2nd extrude_subtracted_face_changes ok")
            .expect("2nd push recognized as subtracted operand face");
        let r = s.commit("extrude face 2", changes2);
        assert!(r.ok, "2nd subtracted push failed: {}", r.text);
        let vol2 = s.exact_body("merge1/merged_done").unwrap().unwrap().measure.volume;
        assert!(((vol1 - vol2) - 1920.0).abs() < 20.0, "expected ~1920 mm^3 removed on 2nd push, got vol1={vol1} vol2={vol2} diff={}", vol1 - vol2);
    }

    #[test]
    fn extrude_cylindrical_extrude_wall_grows_and_shrinks_concentrically() {
        let mut s = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        s.model = FabModel::load("t", "use mod.fab.*\n", Default::default()).unwrap();
        // Extruded hollow ring (outer R=50, inner R=30, height H=40) — matches the user's `extrude1` & ring workflows.
        let src = format!(
            "{empty}\
             let outer = m.brep.extrude({{sketch: Circle{{radius: 50mm}} plane: @xz height: 40mm}})\n\
             let bore = m.brep.extrude({{sketch: Circle{{radius: 30mm}} plane: @xz height: 50mm at: [0, -5mm, 0]}})\n\
             let ring = m.brep.subtract(outer, bore)\n\
             object(ring, name: \"ring\")\n",
            empty = fab_model::program::EMPTY,
        );
        let r = s.commit("add ring", vec![Change::AddInstance {
            file: "ring1.cad.splash".into(),
            source: Some(src),
            name: Some("ring1".into()),
            at: Some([175.0, 160.0]),
        }]);
        assert!(r.ok, "initial ring build failed: {}", r.text);
        let pi = std::f64::consts::PI;
        let expected_vol = |r_in: f64, r_out: f64, h: f64| pi * (r_out * r_out - r_in * r_in) * h;
        let vol0 = s.exact_body("ring1/ring").unwrap().unwrap().measure.volume;
        assert!((vol0 - expected_vol(30.0, 50.0, 40.0)).abs() < 500.0, "vol0={vol0}");

        // Find the outer cylindrical face name (radius ~50).
        let outer_name = {
            let b = s.exact_body("ring1/ring").unwrap().unwrap();
            let f = b.faces.iter().find(|f| f.normal.is_none() && (f.size - 2.0 * pi * 50.0 * 40.0).abs() < 1500.0)
                .expect("outer cylindrical face found");
            inspect::face_names(&b, f.id).first().map(|n| inspect::written(n, &b.parts, &b.sides)).expect("outer face has name")
        };
        let sel_args = makepad_model::json::parse(format!(r#"{{"set":[{{"solid":"ring1/ring","select":"{outer_name}"}}]}}"#).as_bytes()).unwrap();
        let r = s.call("select", &sel_args, None);
        assert!(r.ok, "select outer wall failed: {}", r.text);

        // 1. Concentrically expand outer wall outward by +10 mm (R=50 -> R=60, bore R=30 untouched).
        let plan = s.extrude_face_plan(&[]).expect("extrude_face_plan on cylindrical wall");
        let r = s.commit("extrude ring outward", plan.template.changes(10.0));
        assert!(r.ok, "outward concentric extrude failed: {}", r.text);
        let vol1 = s.exact_body("ring1/ring").unwrap().unwrap().measure.volume;
        let want1 = expected_vol(30.0, 60.0, 40.0);
        assert!((vol1 - want1).abs() < 1500.0, "expected outward vol ~{want1}, got {vol1}");

        // 2. Re-select outer wall and concentrically shrink inward by -15 mm (R=60 -> R=45, bore R=30 untouched).
        let outer_name2 = {
            let b = s.exact_body("ring1/ring").unwrap().unwrap();
            let f = b.faces.iter().find(|f| f.normal.is_none() && (f.size - 2.0 * pi * 60.0 * 40.0).abs() < 2000.0)
                .expect("expanded outer cylindrical face found");
            inspect::face_names(&b, f.id).first().map(|n| inspect::written(n, &b.parts, &b.sides)).expect("expanded outer face still named")
        };
        let sel_args2 = makepad_model::json::parse(format!(r#"{{"set":[{{"solid":"ring1/ring","select":"{outer_name2}"}}]}}"#).as_bytes()).unwrap();
        let r = s.call("select", &sel_args2, None);
        assert!(r.ok, "re-select outer wall failed: {}", r.text);
        let plan2 = s.extrude_face_plan(&[]).expect("2nd extrude_face_plan");
        let r = s.commit("extrude ring inward", plan2.template.changes(-15.0));
        assert!(r.ok, "inward concentric extrude failed: {}", r.text);
        let vol2 = s.exact_body("ring1/ring").unwrap().unwrap().measure.volume;
        let want2 = expected_vol(30.0, 45.0, 40.0);
        assert!((vol2 - want2).abs() < 1500.0, "expected inward vol ~{want2}, got {vol2}");
    }

    #[test]
    fn expanded_cylinder_cap_keeps_inner_disc_and_outer_ring_separately_selectable() {
        let mut s = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        s.model = FabModel::load("t", "use mod.fab.*\n", Default::default()).unwrap();
        let src = format!(
            "{empty}\
             let cyl = m.brep.extrude({{sketch: Circle{{radius: 50mm}} plane: @xz height: 40mm}})\n\
             object(cyl, name: \"cyl\")\n",
            empty = fab_model::program::EMPTY,
        );
        let r = s.commit("add cyl", vec![Change::AddInstance {
            file: "cyl1.cad.splash".into(),
            source: Some(src),
            name: Some("cyl1".into()),
            at: Some([175.0, 160.0]),
        }]);
        assert!(r.ok, "initial cyl build failed: {}", r.text);
        let pi = std::f64::consts::PI;
        let wall_name = {
            let b = s.exact_body("cyl1/cyl").unwrap().unwrap();
            let f = b.faces.iter().find(|f| f.normal.is_none()).expect("outer wall");
            inspect::face_names(&b, f.id).first().map(|n| inspect::written(n, &b.parts, &b.sides)).expect("wall name")
        };
        let sel = makepad_model::json::parse(format!(r#"{{"set":[{{"solid":"cyl1/cyl","select":"{wall_name}"}}]}}"#).as_bytes()).unwrap();
        assert!(s.call("select", &sel, None).ok);
        let plan = s.extrude_face_plan(&[]).expect("extrude_face_plan");
        let r = s.commit("expand cyl outward", plan.template.changes(10.0));
        assert!(r.ok, "expand failed: {}", r.text);

        let b = s.exact_body("cyl1/cyl").unwrap().unwrap();
        let want_vol = pi * 60.0 * 60.0 * 40.0;
        assert!((b.measure.volume - want_vol).abs() < 1500.0, "volume mismatch: got {}, want {want_vol}", b.measure.volume);

        // Front cap (normal ≈ +Y) should be split into inner disc (π*50^2) and outer ring (π*(60^2 - 50^2)).
        let top_faces: Vec<_> = b.faces.iter().filter(|f| f.normal.is_some_and(|n| n[1] > 0.9)).collect();
        let areas: Vec<f64> = top_faces.iter().map(|f| f.size).collect();
        let names: Vec<Vec<String>> = top_faces
            .iter()
            .map(|f| inspect::face_names(&b, f.id).iter().map(|n| inspect::written(n, &b.parts, &b.sides)).collect())
            .collect();
        eprintln!("top_faces count={}, areas={areas:?}, names={names:?}", top_faces.len());
        assert_eq!(top_faces.len(), 2, "expected inner disc + outer ring on front cap, got {areas:?} {names:?}");
        let inner_want = pi * 50.0 * 50.0;
        let ring_want = pi * (60.0 * 60.0 - 50.0 * 50.0);
        assert!(areas.iter().any(|&a| (a - inner_want).abs() < 200.0), "missing inner disc (~{inner_want}) in {areas:?}");
        assert!(areas.iter().any(|&a| (a - ring_want).abs() < 200.0), "missing outer ring (~{ring_want}) in {areas:?}");

        // Picking on the inner disc vs outer ring via view_pick must yield distinct single-face picks!
        use crate::picks::{Gesture, ViewHit, ViewPick};
        let hit_at = |at: [f64; 3]| ViewHit {
            object: "cyl1/cyl".into(),
            on: "cyl1/cyl".into(),
            at,
            normal: [0.0, 1.0, 0.0],
            dir: [0.0, -1.0, 0.0],
            depth: 100.0,
            pixel: 0.2,
        };
        let r_in = s.view_pick(ViewPick::Point {
            hit: Some(hit_at([10.0, 40.0, 0.0])),
            kind: "face".into(),
            gesture: Gesture::Click { add: false },
            edge_loop: false,
        });
        assert!(r_in.ok && s.picks.list.len() == 1, "inner pick failed: {}", r_in.text);
        let p_in = s.picks.list[0].clone();
        assert!(p_in.what.contains("785"), "expected inner disc (~7854 mm²) pick, got: {}", p_in.what);

        let r_out = s.view_pick(ViewPick::Point {
            hit: Some(hit_at([55.0, 40.0, 0.0])),
            kind: "face".into(),
            gesture: Gesture::Click { add: false },
            edge_loop: false,
        });
        assert!(r_out.ok && s.picks.list.len() == 1, "outer ring pick failed: {}", r_out.text);
        let p_out = s.picks.list[0].clone();
        assert!(p_out.what.contains("345"), "expected outer ring (~3456 mm²) pick, got: {}", p_out.what);
    }
}
