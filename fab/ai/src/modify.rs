//! Direct-manipulation plans for whole-solid modifiers (`Offset` and `Mirror`).
//!
//! Both work on exact (`m.brep.*`) and field/mesh (`m.*`) parts, and from either sub-picks
//! (e.g. a picked face whose plane Mirror snaps to) or a selected part (`object:<instance/solid>`),
//! producing a live 3D drag [`Plan`] that previews and commits as one undo step.

use crate::picks::Named;
use crate::round::{object_target, site_or_param, unit, Plan};
use crate::Session;
use fab_model::params::{Kind as PKind, Template, Writes, AT_VALUE};
use makepad_csg_graph::{BrepOp, MirrorPlane, Op};
use makepad_model_script::lang::edit;
use std::sync::Arc;

const AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

struct Target {
    object: String,
    on: String,
    picks: Vec<String>,
    at: Option<([f64; 3], [f64; 3])>,
    face_normal: Option<[f64; 3]>,
    exact: Option<Arc<fab_model::eval::ExactBody>>,
    bounds: ([f64; 3], [f64; 3]),
}

fn round2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn plane_axis(plane: MirrorPlane) -> (&'static str, usize) {
    match plane {
        MirrorPlane::Yz => ("yz", 0),
        MirrorPlane::Xz => ("xz", 1),
        MirrorPlane::Xy => ("xy", 2),
    }
}

fn center_list_template(axis: usize) -> String {
    match axis {
        0 => format!("[{AT_VALUE}, 0mm, 0mm]"),
        1 => format!("[0mm, {AT_VALUE}, 0mm]"),
        _ => format!("[0mm, 0mm, {AT_VALUE}]"),
    }
}

fn unwrap_op<'a>(program: &'a makepad_model_script::lang::Program, idx: usize) -> &'a Op {
    let mut node = program.graph.node(program.solids[idx].node);
    loop {
        match &node.op {
            Op::Transform { source, .. } => node = program.graph.node(*source),
            Op::Brep { op: BrepOp::Place { .. }, inputs } => {
                if let Some(&src) = inputs.first() {
                    node = program.graph.node(src);
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    &node.op
}

impl Session {
    fn resolve_modify_target(&mut self, ids: &[String], empty_hint: &str) -> Result<Target, String> {
        if let Some(target) = object_target(ids) {
            let located = self.locate(target)?;
            let exact = self.exact_topology(&located.name)?;
            let bounds = exact
                .as_ref()
                .map(|b| (b.measure.min, b.measure.max))
                .or(located.bounds)
                .unwrap_or(([-10.0; 3], [10.0; 3]));
            return Ok(Target {
                object: located.name.clone(),
                on: located.name,
                picks: Vec::new(),
                at: None,
                face_normal: None,
                exact,
                bounds,
            });
        }
        let picks = self.chosen_picks(ids)?;
        let last = picks.last().ok_or_else(|| empty_hint.to_string())?;
        if picks.iter().any(|p| p.object != last.object) {
            return Err("the picks are on different parts: modify one part at a time".into());
        }
        if let Some(other) = picks.iter().find(|p| p.on != last.on) {
            return Err(format!("the picks are on different steps: `{}` and `{}`", last.on, other.on));
        }
        let exact = self.exact_topology(&last.on)?;
        let bounds = exact
            .as_ref()
            .map(|b| (b.measure.min, b.measure.max))
            .or_else(|| self.locate(&last.on).ok().and_then(|l| l.bounds))
            .or(last.bounds)
            .unwrap_or(([-10.0; 3], [10.0; 3]));
        let face_normal = match (&exact, &last.named) {
            (Some(b), Some(Named::Face(name))) => b
                .faces
                .iter()
                .find(|f| crate::inspect::face_holds(b, f.id, name))
                .and_then(|f| f.normal)
                .and_then(unit),
            _ => last.at.and_then(|(_, n)| unit(n)),
        };
        Ok(Target {
            object: last.object.clone(),
            on: last.on.clone(),
            picks: picks.iter().map(|p| p.id.clone()).collect(),
            at: last.at,
            face_normal,
            exact,
            bounds,
        })
    }

    /// Direct-manipulation plan for Offset (`m.brep.offset` or `m.offset`): grows or shrinks a
    /// part along its normals. Works on picks or directly on a selected part (`object:<id>`).
    pub fn offset_plan(&mut self, ids: &[String]) -> Result<Plan, String> {
        let target = self.resolve_modify_target(ids, "select a part first to offset its surface")?;
        let params = self.params()?;
        let c = self.compiled.clone().ok_or("nothing is built yet")?;
        let (inst, k) = c.part(&target.on).ok_or_else(|| format!("no solid '{}'", target.on))?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to offset it", solid.id));
        }
        let sid = solid.id.clone();
        let file = inst.script.file.clone();
        let (lo, hi) = target.bounds;
        let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
        let (at, dir) = match target.at {
            Some((q, n)) => (q, unit(n).unwrap_or([1.0, 0.0, 0.0])),
            None => ([hi[0], mid[1], mid[2]], [1.0, 0.0, 0.0]),
        };
        let thinnest = (0..3).map(|i| hi[i] - lo[i]).fold(f64::INFINITY, f64::min).max(1.0);
        let min = -((thinnest * 0.5 - 0.2).clamp(0.5, 50.0));
        let max = 50.0;

        if matches!(solid.proto, "BrepOffset" | "Offset") {
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let node = fields.iter().find(|(f, _)| f == "distance").and_then(|(_, n)| syn.node(n.loc()));
            let (writes, base) = site_or_param(&params, inst, &sid, "distance", node)?
                .ok_or_else(|| format!("`{sid}`'s distance is not written in its call"))?;
            return Ok(Plan {
                object: target.object,
                label: "Offset".into(),
                says: format!("`{sid}` is an offset already: its distance"),
                template: Template { file, kind: PKind::Length, writes },
                then: None,
                value: base,
                min: (base + min).min(-50.0).max(-50.0),
                max,
                step: 0.1,
                at,
                dir,
                picks: target.picks,
            });
        }

        let call = if target.exact.is_some() { "m.brep.offset" } else { "m.offset" };
        let code = format!("{call}({sid}, {AT_VALUE})");
        Ok(Plan {
            object: target.object,
            label: "Offset".into(),
            says: format!("grows or shrinks `{sid}` along its normals: `{sid}` becomes its offset"),
            template: Template { file: file.clone(), kind: PKind::Length, writes: Writes::After { solid: sid.clone(), code } },
            then: Some(Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.distance") } }),
            value: 0.0,
            min,
            max,
            step: 0.1,
            at,
            dir,
            picks: target.picks,
        })
    }

    /// Direct-manipulation plan for Mirror (`m.brep.mirror` or `m.mirror`): slides the mirror
    /// plane along its normal. If a face is picked, mirrors across that face's plane; otherwise
    /// defaults to `@yz` flush with the part's +X side.
    pub fn mirror_plan(&mut self, ids: &[String]) -> Result<Plan, String> {
        let target = self.resolve_modify_target(ids, "select a part or pick a face first to mirror")?;
        let params = self.params()?;
        let c = self.compiled.clone().ok_or("nothing is built yet")?;
        let (inst, k) = c.part(&target.on).ok_or_else(|| format!("no solid '{}'", target.on))?;
        let program = &inst.script.program;
        let solid = &program.solids[k];
        if !solid.named || solid.call.is_some() {
            return Err(format!("`{}` has no `let` of its own at the top level: name its body to mirror it", solid.id));
        }
        let sid = solid.id.clone();
        let file = inst.script.file.clone();
        let (lo, hi) = target.bounds;
        let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];

        if matches!(solid.proto, "BrepMirror" | "Mirror") {
            let (plane, center) = match unwrap_op(program, k) {
                Op::Mirror { plane, center, .. } | Op::Brep { op: BrepOp::Mirror { plane, center, .. }, .. } => (*plane, *center),
                _ => (MirrorPlane::Yz, [0.0; 3]),
            };
            let (plane_name, axis) = plane_axis(plane);
            let proto = makepad_model_script::lang::protos::proto(solid.proto).ok_or_else(|| format!("`{sid}` has no builder"))?;
            let call = edit::part_call(program, solid)?;
            let syn = &program.names.syntax;
            let fields = edit::call_fields(syn, &call, proto);
            let center_node = fields.iter().find(|(f, _)| f == "center").and_then(|(_, n)| syn.node(n.loc()));
            let item_node = center_node.and_then(|n| n.items()).and_then(|items| items.get(axis));
            let path = format!("center.{axis}");
            let (writes, then, base) = match site_or_param(&params, inst, &sid, &path, item_node)? {
                Some((writes, value)) => (writes, None, value),
                None => (
                    Writes::Field { solid: sid.clone(), field: "center".into(), code: center_list_template(axis) },
                    Some(Template { file: file.clone(), kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.{path}") } }),
                    round2(center[axis]),
                ),
            };
            let mut at = mid;
            at[axis] = base;
            return Ok(Plan {
                object: target.object,
                label: "Mirror".into(),
                says: format!("slides `{sid}`'s @{plane_name} mirror plane"),
                template: Template { file, kind: PKind::Length, writes },
                then,
                value: base,
                min: base - 200.0,
                max: base + 200.0,
                step: 0.5,
                at,
                dir: AXES[axis],
                picks: target.picks,
            });
        }

        let (plane_name, axis, start) = if let Some(n) = target.face_normal {
            let ax = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
                0
            } else if n[1].abs() >= n[2].abs() {
                1
            } else {
                2
            };
            let plane_name = ["yz", "xz", "xy"][ax];
            let coord = target.at.map_or_else(|| if n[ax] < 0.0 { lo[ax] } else { hi[ax] }, |(q, _)| q[ax]);
            (plane_name, ax, round2(coord))
        } else {
            ("yz", 0, round2(hi[0]))
        };
        let mut at = target.at.map_or(mid, |(q, _)| q);
        at[axis] = start;
        let call = if target.exact.is_some() { "m.brep.mirror" } else { "m.mirror" };
        let center_code = center_list_template(axis);
        let code = format!("{call}({sid}, {{plane: @{plane_name} center: {center_code} keep: true}})");
        Ok(Plan {
            object: target.object,
            label: "Mirror".into(),
            says: format!("mirrors `{sid}` across @{plane_name}: drag to slide the mirror plane"),
            template: Template { file: file.clone(), kind: PKind::Length, writes: Writes::After { solid: sid.clone(), code } },
            then: Some(Template { file, kind: PKind::Length, writes: Writes::Set { site: format!("{sid}.center.{axis}") } }),
            value: start,
            min: start - 200.0,
            max: start + 200.0,
            step: 0.5,
            at,
            dir: AXES[axis],
            picks: target.picks,
        })
    }
}
