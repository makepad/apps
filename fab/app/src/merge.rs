//! Merge overlapping 3D objects into a single exact B-rep solid (`// Fab merge:`) with an
//! interactive intersection seam supporting round fillet and chamfer bevels.

use crate::plate_edit;
use fab::api::MergedSeam;
use fab_model::eval::{euler_xyz, Evaluated};
use fab_model::program::{split_id, Compiled, Instance};
use fab_model::{script_file, Change, Edit, PlaceArg};
use makepad_script::syntax::{self, Kind, Node};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Marker header identifying a merged B-rep script with an interactive intersection seam.
pub const MARK: &str = "// Fab merge:";

/// Sketch helper functions hoisted once when any merged operand came from a Fab sketch.
const SKETCH_HELPERS: &str = r#"fn closed(s) { return for i in 0..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } } }
fn outline(s) { return if s.smooth { Path{from: s.points[0] segs: [SplineTo{points: for i in 1..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } }}]} } else { Polygon{points: s.points} } }
fn section(s) { return Section{sketch: outline(s) at: s.z} }
"#;

/// Atomic merge transaction plan: model changes plus the new merged `(instance, object)` to select.
#[derive(Clone, Debug)]
pub struct MergePlan {
    pub changes: Vec<Change>,
    pub instance: String,
    pub object_name: String,
    pub summary: String,
}

fn round_mm(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn fmt_mm(v: f64) -> String {
    let v = round_mm(v);
    if v == 0.0 { "0mm".to_string() } else { format!("{v}mm") }
}

fn fmt_num(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    if v.abs() < 1e-9 { "0".to_string() } else { format!("{v}") }
}

fn fmt_deg(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v.abs() < 1e-9 { "0°".to_string() } else { format!("{v}°") }
}

/// Parse `// Fab merge: <size_mm> <round|chamfer>` from a merged script's source.
pub fn parse_header(source: &str) -> Option<(f64, bool)> {
    for line in source.lines() {
        let Some(rest) = line.trim().strip_prefix(MARK) else { continue };
        let mut parts = rest.split_whitespace();
        let val = parts
            .next()
            .and_then(|s| s.strip_suffix("mm").unwrap_or(s).parse::<f64>().ok())
            .unwrap_or(0.0)
            .abs();
        let chamfer = parts.next().is_some_and(|s| s == "chamfer");
        return Some((val, chamfer));
    }
    None
}

/// Current `(bevel_mm, chamfer)` state of a merged script instance, combining its `// Fab merge:`
/// header with any live `merged_seam` parameter value or instance override.
pub fn seam_state(inst: &Instance) -> Option<(f64, bool)> {
    let (hdr_val, mut chamfer) = parse_header(inst.script.source())?;
    let param_m = inst
        .params
        .iter()
        .find(|(k, _)| k == "merged_seam")
        .map(|(_, v)| *v)
        .or_else(|| {
            inst.script
                .program
                .params
                .iter()
                .find(|q| q.name.as_deref() == Some("merged_seam"))
                .map(|q| q.call.value)
        });
    let value = match param_m {
        Some(m) => {
            let mm = round_mm(m * 1000.0);
            if mm < 0.0 {
                chamfer = true;
            } else if mm > 0.0 {
                chamfer = false;
            }
            mm.abs()
        }
        None => hdr_val,
    };
    Some((value, chamfer))
}

/// Update `// Fab merge: ...` and `let merged_seam = param(...)` in a merged script source.
pub fn set_seam_source(source: &str, value: f64, chamfer: bool) -> Option<String> {
    if !source.contains(MARK) {
        return None;
    }
    let val = round_mm(value.max(0.0));
    let signed = if chamfer && val > 0.0 { -val } else { val };
    let style = if chamfer { "chamfer" } else { "round" };
    let mut out = String::with_capacity(source.len() + 32);
    let mut found_header = false;
    let mut found_param = false;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with(MARK) {
            out.push_str(&format!("{MARK} {val} {style}\n"));
            found_header = true;
        } else if let Some(after) = trimmed.strip_prefix("let merged_seam = param(") {
            if let Some((_, tail)) = after.split_once(',') {
                out.push_str(&format!("let merged_seam = param({},{}", fmt_mm(signed), tail));
                found_param = true;
            } else {
                out.push_str(line);
            }
        } else {
            out.push_str(line);
        }
    }
    (found_header && found_param).then_some(out)
}

/// Atomic changes committing a merged object's intersection seam bevel/chamfer.
pub fn seam_bevel_edits(c: &Compiled, instance: &str, value: f64, chamfer: bool) -> Result<Vec<Change>, String> {
    let inst = c.instance(instance).ok_or_else(|| format!("Merged part '{instance}' is no longer on the plate."))?;
    let next = set_seam_source(inst.script.source(), value, chamfer)
        .ok_or_else(|| format!("'{instance}' is not a merged part."))?;
    Ok(vec![
        Change::Script {
            file: inst.script.file.clone(),
            edit: Edit::Program { source: next },
        },
        Change::Param {
            instance: instance.to_string(),
            name: "merged_seam".to_string(),
            value: None,
        },
    ])
}

/// Live preview `(file, source)` for dragging/scrubbing a merged object's intersection seam.
pub fn seam_bevel_preview(c: &Compiled, instance: &str, value: f64, chamfer: bool) -> Option<(String, String)> {
    let inst = c.instance(instance)?;
    let next = set_seam_source(inst.script.source(), value, chamfer)?;
    Some((inst.script.file.clone(), next))
}

fn xf_point(m: &[[f64; 4]; 3], p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

/// Transform a unit normal vector by the inverse-transpose (cofactor) of `m`'s linear 3×3 part.
fn xf_normal(m: &[[f64; 4]; 3], n: [f64; 3]) -> [f64; 3] {
    let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    let cof = [
        [
            a[1][1] * a[2][2] - a[1][2] * a[2][1],
            a[1][2] * a[2][0] - a[1][0] * a[2][2],
            a[1][0] * a[2][1] - a[1][1] * a[2][0],
        ],
        [
            a[0][2] * a[2][1] - a[0][1] * a[2][2],
            a[0][0] * a[2][2] - a[0][2] * a[2][0],
            a[0][1] * a[2][0] - a[0][0] * a[2][1],
        ],
        [
            a[0][1] * a[1][2] - a[0][2] * a[1][1],
            a[0][2] * a[1][0] - a[0][0] * a[1][2],
            a[0][0] * a[1][1] - a[0][1] * a[1][0],
        ],
    ];
    let v = [
        cof[0][0] * n[0] + cof[0][1] * n[1] + cof[0][2] * n[2],
        cof[1][0] * n[0] + cof[1][1] * n[1] + cof[1][2] * n[2],
        cof[2][0] * n[0] + cof[2][1] * n[1] + cof[2][2] * n[2],
    ];
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

/// Convert `ev.seams` (model frame) into plate-space [`MergedSeam`] views for `PlateInfo`.
pub fn merged_seams(c: Option<&Compiled>, ev: &Evaluated) -> Vec<MergedSeam> {
    let Some(c) = c else { return Vec::new() };
    let mut out = Vec::new();
    for seam in &ev.seams {
        let Some(idx) = ev.plate.placed_parts().position(|p| p.object == seam.object) else { continue };
        let Some(frame) = ev.placed_frame(idx) else { continue };
        let Some((inst_name, _)) = split_id(&seam.object) else { continue };
        let Some(inst) = c.instance(inst_name) else { continue };
        let Some((value, chamfer)) = seam_state(inst) else { continue };
        let curves: Vec<Vec<[f64; 3]>> = seam
            .curves
            .iter()
            .map(|pts| pts.iter().map(|&p| xf_point(frame, p)).collect())
            .collect();
        let anchor = xf_point(frame, seam.anchor);
        let normal = xf_normal(frame, seam.normal);
        out.push(MergedSeam {
            object: seam.object.clone(),
            instance: inst_name.to_string(),
            param_key: format!("{inst_name}/merged_seam"),
            value,
            chamfer,
            max: seam.max,
            curves,
            anchor,
            normal,
        });
    }
    out
}

/// Decompose a placed part's plate frame `m` relative to `origin_plate` into exact model-space
/// `BrepOp::Place` parameters `(at, rotate_deg, scale)` such that placing the merged solid at
/// `origin_plate` (with `drop: false`, `rotate: [0; 3]`, `scale: [1; 3]`) reproduces `m` identically.
fn decompose_model_place(m: &[[f64; 4]; 3], origin_plate: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3]) {
    // Merged plate transform maps model (x, y, z) -> plate (x + ox, -z + oy, y + oz).
    // Inverse maps plate (px, py, pz) -> model (px - ox, pz - oz, -(py - oy)).
    let local = [
        [m[0][0], m[0][1], m[0][2], m[0][3] - origin_plate[0]],
        [m[2][0], m[2][1], m[2][2], m[2][3] - origin_plate[2]],
        [-m[1][0], -m[1][1], -m[1][2], -(m[1][3] - origin_plate[1])],
    ];
    let col_len = |j: usize| (local[0][j] * local[0][j] + local[1][j] * local[1][j] + local[2][j] * local[2][j]).sqrt();
    let mut scale = [col_len(0).max(1e-6), col_len(1).max(1e-6), col_len(2).max(1e-6)];
    let mut rot = [
        [local[0][0] / scale[0], local[0][1] / scale[1], local[0][2] / scale[2]],
        [local[1][0] / scale[0], local[1][1] / scale[1], local[1][2] / scale[2]],
        [local[2][0] / scale[0], local[2][1] / scale[1], local[2][2] / scale[2]],
    ];
    let det = rot[0][0] * (rot[1][1] * rot[2][2] - rot[1][2] * rot[2][1])
        - rot[0][1] * (rot[1][0] * rot[2][2] - rot[1][2] * rot[2][0])
        + rot[0][2] * (rot[1][0] * rot[2][1] - rot[1][1] * rot[2][0]);
    if det < 0.0 {
        scale[0] = -scale[0];
        rot[0][0] = -rot[0][0];
        rot[1][0] = -rot[1][0];
        rot[2][0] = -rot[2][0];
    }
    let rotate = euler_xyz(&rot);
    let at = [local[0][3], local[1][3], local[2][3]];
    (at, rotate, scale)
}

/// Format an expression wrapped in its exact `at` / `rotate` / `scale` B-rep placement.
fn wrap_place(expr: &str, at: [f64; 3], rotate: [f64; 3], scale: [f64; 3]) -> String {
    let mut opts = Vec::new();
    if at.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("at: [{}, {}, {}]", fmt_mm(at[0]), fmt_mm(at[1]), fmt_mm(at[2])));
    }
    if rotate.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("rotate: [{}, {}, {}]", fmt_deg(rotate[0]), fmt_deg(rotate[1]), fmt_deg(rotate[2])));
    }
    if scale.iter().any(|v| (v - 1.0).abs() > 1e-5) {
        if (scale[0] - scale[1]).abs() < 1e-5 && (scale[1] - scale[2]).abs() < 1e-5 {
            opts.push(format!("scale: {}", fmt_num(scale[0])));
        } else {
            opts.push(format!("scale: [{}, {}, {}]", fmt_num(scale[0]), fmt_num(scale[1]), fmt_num(scale[2])));
        }
    }
    if opts.is_empty() {
        expr.to_string()
    } else {
        format!("m.brep.place({expr}, {{{}}})", opts.join(" "))
    }
}

/// Format an evaluated `param(...)` value cleanly in Splash units.
fn format_param_value(inst: &Instance, name: &str) -> Option<String> {
    let q = inst.script.program.params.iter().find(|q| q.name.as_deref() == Some(name))?;
    let val = inst
        .params
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| *v)
        .unwrap_or(q.call.value);
    let written = q.value_span.as_ref().and_then(|r| inst.script.source().get(r.clone())).unwrap_or("").trim();
    let kind = q.call.kind.as_deref().unwrap_or("");
    if matches!(kind, "length" | "radius" | "diameter") || written.ends_with('m') {
        Some(fmt_mm(val * 1000.0))
    } else if kind == "angle" || written.ends_with('°') || written.ends_with("deg") {
        Some(fmt_deg(val.to_degrees()))
    } else {
        Some(fmt_num(val))
    }
}

/// Rewrite a Splash expression so mesh primitives/ops become their exact `m.brep.*` equivalents
/// and any hoisted helper function calls are renamed with `fn_map`.
fn rewrite_expr_to_brep(src: &str, node: &Node, fn_map: &BTreeMap<String, String>) -> String {
    match &node.kind {
        Kind::Call { callee, args, .. } => {
            let cname = src[callee.span.clone()].trim();
            // Mesh primitive -> exact B-rep promotion.
            match cname {
                "m.box" => {
                    if let Some(Node { kind: Kind::Object { fields, .. }, .. }) = args.first() {
                        let mut box_fields = Vec::new();
                        let mut outer_fields = Vec::new();
                        let mut radius_expr: Option<String> = None;
                        for f in fields {
                            let val = rewrite_expr_to_brep(src, &f.value, fn_map);
                            match f.name.as_deref() {
                                Some("radius") => {
                                    let is_zero = matches!(f.value.kind, Kind::Number(n) if n.abs() < 1e-9)
                                        || val.trim() == "0"
                                        || val.trim() == "0mm";
                                    if !is_zero {
                                        radius_expr = Some(val);
                                    }
                                }
                                Some("at" | "rotate" | "scale") => {
                                    outer_fields.push(format!("{}: {}", f.name.as_deref().unwrap(), val));
                                }
                                Some("segments" | "rings" | "sides") => {}
                                Some(k) => box_fields.push(format!("{k}: {val}")),
                                None => box_fields.push(val),
                            }
                        }
                        if let Some(rad) = radius_expr {
                            let inner = format!("m.brep.box({{{}}})", box_fields.join(" "));
                            if outer_fields.is_empty() {
                                return format!("m.brep.fillet({inner}, {rad})");
                            }
                            return format!("m.brep.fillet({inner}, {rad}, {{{}}})", outer_fields.join(" "));
                        }
                        box_fields.extend(outer_fields);
                        return format!("m.brep.box({{{}}})", box_fields.join(" "));
                    }
                }
                "m.cylinder" | "m.sphere" | "m.torus" => {
                    let brep_name = format!("m.brep.{}", &cname[2..]);
                    if let Some(Node { kind: Kind::Object { fields, .. }, .. }) = args.first() {
                        let mut kept = Vec::new();
                        for f in fields {
                            if matches!(f.name.as_deref(), Some("segments" | "rings" | "sides")) {
                                continue;
                            }
                            let val = rewrite_expr_to_brep(src, &f.value, fn_map);
                            match f.name.as_deref() {
                                Some(k) => kept.push(format!("{k}: {val}")),
                                None => kept.push(val),
                            }
                        }
                        return format!("{brep_name}({{{}}})", kept.join(" "));
                    }
                }
                "m.extrude" | "m.revolve" | "m.sweep" | "m.loft" | "m.union" | "m.subtract"
                | "m.intersect" | "m.fillet" | "m.chamfer" | "m.shell" | "m.mirror" => {
                    let brep_name = format!("m.brep.{}", &cname[2..]);
                    let rargs: Vec<String> = args.iter().map(|a| rewrite_expr_to_brep(src, a, fn_map)).collect();
                    return format!("{brep_name}({})", rargs.join(", "));
                }
                _ => {}
            }
            // Rewrite hoisted helper function calls & recurse into call arguments.
            let mapped_callee = fn_map.get(cname).cloned().unwrap_or_else(|| rewrite_expr_to_brep(src, callee, fn_map));
            if args.is_empty() {
                return format!("{mapped_callee}()");
            }
            let rargs: Vec<String> = args.iter().map(|a| rewrite_expr_to_brep(src, a, fn_map)).collect();
            format!("{mapped_callee}({})", rargs.join(", "))
        }
        _ => {
            // Splice rewritten child spans cleanly without disturbing whitespace/operators.
            let mut edits: Vec<(usize, usize, String)> = Vec::new();
            collect_call_rewrites(src, node, fn_map, &mut edits);
            if edits.is_empty() {
                return src[node.span.clone()].to_string();
            }
            edits.sort_by_key(|e| e.0);
            let base = node.span.start;
            let raw = &src[node.span.clone()];
            let mut out = String::with_capacity(raw.len() + 32);
            let mut cursor = 0usize;
            for (start, end, repl) in edits {
                let s = start.saturating_sub(base);
                let e = end.saturating_sub(base);
                if s >= cursor && e <= raw.len() {
                    out.push_str(&raw[cursor..s]);
                    out.push_str(&repl);
                    cursor = e;
                }
            }
            out.push_str(&raw[cursor..]);
            out
        }
    }
}

fn collect_call_rewrites(
    src: &str,
    node: &Node,
    fn_map: &BTreeMap<String, String>,
    out: &mut Vec<(usize, usize, String)>,
) {
    if matches!(node.kind, Kind::Call { .. }) {
        let rewritten = rewrite_expr_to_brep(src, node, fn_map);
        if rewritten != src[node.span.clone()] {
            out.push((node.span.start, node.span.end, rewritten));
        }
        return;
    }
    for child in node.children() {
        collect_call_rewrites(src, child, fn_map, out);
    }
}

struct InlinedOperand {
    uses_sketch_helpers: bool,
    hoisted_fns: Vec<String>,
    fn_code: String,
    fn_name: String,
}

/// Inline an object's script into a self-contained zero-argument Splash function `merge_op_{idx}()`
/// returning its exact B-rep solid, baking active parameter values and hoisting any helper fns.
fn inline_brep_operand(
    inst: &Instance,
    solid_id: &str,
    idx: usize,
) -> Result<InlinedOperand, String> {
    let src = inst.script.source();
    let tree = syntax::parse(src).map_err(|e| format!("Could not parse '{}': {e:?}", inst.script.file))?;
    let fn_name = format!("merge_op_{idx}");
    let mut uses_sketch_helpers = false;
    let mut fn_map: BTreeMap<String, String> = BTreeMap::new();
    let mut raw_fns: Vec<(String, &Node)> = Vec::new();

    // First pass: collect custom top-level helper fns so calls inside them and the body remap cleanly.
    for stmt in tree.statements() {
        if let Kind::Fn { name: Some(name), .. } = &stmt.kind {
            if matches!(name.as_str(), "closed" | "outline" | "section") {
                uses_sketch_helpers = true;
            } else {
                let renamed = format!("{fn_name}_{name}");
                fn_map.insert(name.clone(), renamed.clone());
                raw_fns.push((renamed, stmt));
            }
        }
    }

    let mut hoisted_fns = Vec::new();
    for (renamed, stmt) in raw_fns {
        if let Kind::Fn { params, body, .. } = &stmt.kind {
            let plist: Vec<&str> = params.iter().map(|p| src[p.span.clone()].trim()).collect();
            let rewritten_body = rewrite_expr_to_brep(src, body, &fn_map);
            hoisted_fns.push(format!("fn {renamed}({}) {rewritten_body}\n", plist.join(", ")));
        }
    }

    // Second pass: collect statements into `fn merge_op_{idx}() { ... return <solid_id> }`.
    let mut body_lines = Vec::new();
    for stmt in tree.statements() {
        match &stmt.kind {
            Kind::Use { .. } | Kind::Fn { .. } => continue,
            Kind::Call { callee, .. } => {
                let cname = src[callee.span.clone()].trim();
                if matches!(
                    cname,
                    "object" | "place" | "handle" | "insert" | "m.no_trees" | "m.settings" | "m.fixed" | "m.force" | "m.expect"
                ) {
                    continue;
                }
                body_lines.push(format!("    {}", rewrite_expr_to_brep(src, stmt, &fn_map)));
            }
            Kind::Let { names, value: Some(val), .. } => {
                // Skip `let m = mod.model` (declared once at top of the merged script).
                if names.len() == 1 && names[0] == "m" && src[val.span.clone()].trim() == "mod.model" {
                    continue;
                }
                // Bake declared `param(...)` calls to their current evaluated/overridden values.
                let is_param_call = matches!(
                    &val.kind,
                    Kind::Call { callee, .. } if src[callee.span.clone()].trim() == "param"
                );
                if is_param_call && names.len() == 1 {
                    let pname = &names[0];
                    if let Some(baked) = format_param_value(inst, pname) {
                        body_lines.push(format!("    let {pname} = {baked}"));
                        continue;
                    }
                }
                let pat = src[stmt.span.start..val.span.start].trim_end();
                let rhs = rewrite_expr_to_brep(src, val, &fn_map);
                body_lines.push(format!("    {pat} {rhs}"));
            }
            _ => {
                body_lines.push(format!("    {}", rewrite_expr_to_brep(src, stmt, &fn_map)));
            }
        }
    }
    body_lines.push(format!("    return {solid_id}"));
    let fn_code = format!("fn {fn_name}() {{\n{}\n}}\n", body_lines.join("\n"));

    Ok(InlinedOperand {
        uses_sketch_helpers,
        hoisted_fns,
        fn_code,
        fn_name,
    })
}

fn bounds_overlap(a: &fab_plate::Bounds, b: &fab_plate::Bounds, eps: f64) -> bool {
    a.min[0] <= b.max[0] + eps
        && a.max[0] + eps >= b.min[0]
        && a.min[1] <= b.max[1] + eps
        && a.max[1] + eps >= b.min[1]
        && a.min[2] <= b.max[2] + eps
        && a.max[2] + eps >= b.min[2]
}

/// Build one atomic undoable [`MergePlan`] uniting `objects` into a single exact B-rep solid
/// (`mergeN.cad.splash`) with an interactive intersection seam (`merged_seam`).
pub fn merge_plan(c: &Compiled, ev: &Evaluated, objects: &[String]) -> Result<MergePlan, String> {
    // Deduplicate while preserving selection order.
    let mut unique: Vec<String> = Vec::new();
    for obj in objects {
        if !unique.contains(obj) {
            unique.push(obj.clone());
        }
    }
    if unique.len() < 2 {
        return Err("Select two or more overlapping objects to merge.".into());
    }

    struct SourceObj<'a> {
        object: String,
        inst: &'a Instance,
        emitted_name: String,
        solid_id: String,
        frame: [[f64; 4]; 3],
        bounds: fab_plate::Bounds,
        color: Option<String>,
    }

    let mut sources = Vec::with_capacity(unique.len());
    for obj in &unique {
        let Some((inst, emitted)) = c.object(obj) else {
            return Err(format!("Selected object '{obj}' is no longer in the model."));
        };
        let Some(solid) = inst.script.program.solids.get(emitted.solid) else {
            return Err(format!("Selected object '{obj}' has no buildable solid."));
        };
        let Some(idx) = ev.plate.placed_parts().position(|p| p.object == *obj) else {
            return Err(format!("Selected object '{obj}' is not placed on the plate."));
        };
        let Some(frame) = ev.placed_frame(idx).copied() else {
            return Err(format!("Selected object '{obj}' has no transform frame."));
        };
        let Some(part) = ev.plate.placed_part(idx) else {
            return Err(format!("Selected object '{obj}' has no geometry."));
        };
        let color = inst
            .placed
            .iter()
            .find(|p| p.object == emitted.name)
            .and_then(|p| p.color.clone());
        sources.push(SourceObj {
            object: obj.clone(),
            inst,
            emitted_name: emitted.name.clone(),
            solid_id: solid.id.clone(),
            frame,
            bounds: part.bounds(),
            color,
        });
    }

    // Confirm at least one pair of selected objects overlaps in 3D.
    let mut any_overlap = false;
    for i in 0..sources.len() {
        for j in (i + 1)..sources.len() {
            if bounds_overlap(&sources[i].bounds, &sources[j].bounds, 0.05) {
                any_overlap = true;
                break;
            }
        }
        if any_overlap {
            break;
        }
    }
    if !any_overlap {
        return Err("Selected objects do not overlap — move them together before merging.".into());
    }

    // Combined bounding box -> merged local origin at the group's 3D center.
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for s in &sources {
        for k in 0..3 {
            lo[k] = lo[k].min(s.bounds.min[k]);
            hi[k] = hi[k].max(s.bounds.max[k]);
        }
    }
    let origin_plate = [
        round_mm((lo[0] + hi[0]) * 0.5),
        round_mm((lo[1] + hi[1]) * 0.5),
        round_mm((lo[2] + hi[2]) * 0.5),
    ];
    let min_span = (hi[0] - lo[0]).min(hi[1] - lo[1]).min(hi[2] - lo[2]).max(2.0);
    let max_bevel = round_mm((min_span * 0.35).clamp(2.0, 40.0));

    // Inline every source operand into a scoped Splash helper function.
    let mut uses_sketch_helpers = false;
    let mut hoisted_fns = Vec::new();
    let mut op_fns = Vec::new();
    let mut op_lets = Vec::new();
    for (idx, s) in sources.iter().enumerate() {
        let inlined = inline_brep_operand(s.inst, &s.solid_id, idx + 1)?;
        uses_sketch_helpers |= inlined.uses_sketch_helpers;
        hoisted_fns.extend(inlined.hoisted_fns);
        op_fns.push(inlined.fn_code);
        let (at, rotate, scale) = decompose_model_place(&s.frame, origin_plate);
        let call = format!("{}()", inlined.fn_name);
        let placed = wrap_place(&call, at, rotate, scale);
        op_lets.push(format!("let op{} = {placed}\n", idx + 1));
    }

    let union_expr = if sources.len() == 2 {
        "m.brep.union(op1, op2)".to_string()
    } else {
        let rest: Vec<String> = (2..=sources.len()).map(|i| format!("op{i}")).collect();
        format!("m.brep.union(op1, [{}])", rest.join(", "))
    };

    let mut script = String::from(fab_model::program::EMPTY);
    script.push_str(&format!("{MARK} 0 round\n"));
    if uses_sketch_helpers {
        script.push_str(SKETCH_HELPERS);
    }
    for f in hoisted_fns {
        script.push_str(&f);
    }
    for f in op_fns {
        script.push_str(&f);
    }
    for l in op_lets {
        script.push_str(&l);
    }
    let max_s = fmt_mm(max_bevel);
    script.push_str(&format!(
        "let merged_seam = param(0mm, min: -{max_s}, max: {max_s}, label: \"Intersection bevel\", group: \"merged\")\n"
    ));
    script.push_str(&format!("let merged_body = {union_expr}\n"));
    script.push_str(
        "let merged_done = if merged_seam > 0 { m.brep.fillet(merged_body, merged_seam, {edges: {seam: true}}) } else { if merged_seam < 0 { m.brep.chamfer(merged_body, 0mm - merged_seam, {edges: {seam: true}}) } else { m.brep.place(merged_body, {}) } }\n",
    );
    script.push_str("object(merged_done, name: \"merged\")\n");

    // Pick a free instance & script file name (`merge1`, `merge2`, ...).
    let taken = |n: &str| c.instance(n).is_some() || c.instances.iter().any(|i| i.script.file == script_file(n));
    let merge_name = (1..).map(|i| format!("merge{i}")).find(|n| !taken(n)).unwrap();
    let merge_file = script_file(&merge_name);

    // Build atomic removal of source objects (handling sketch solids & regular instances cleanly).
    let mut sketch_solids_to_drop: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut regular_to_drop: Vec<String> = Vec::new();
    for s in &sources {
        if plate_edit::sketch_of(c, &s.inst.name).is_some() {
            sketch_solids_to_drop
                .entry(s.inst.name.clone())
                .or_default()
                .insert(s.emitted_name.clone());
        } else {
            regular_to_drop.push(s.object.clone());
        }
    }

    let mut changes = Vec::new();
    if !regular_to_drop.is_empty() {
        changes.extend(plate_edit::delete_edits(c, &regular_to_drop, false)?);
    }
    for (inst_name, drop_solids) in sketch_solids_to_drop {
        if let Some((file, mut sk, renew)) = plate_edit::sketch_of(c, &inst_name) {
            let mut dropped_splines: HashSet<String> = HashSet::new();
            for solid in &sk.solids {
                if drop_solids.contains(&solid.name) {
                    for sp in solid.make.splines() {
                        dropped_splines.insert(sp.to_string());
                    }
                }
            }
            sk.solids.retain(|s| !drop_solids.contains(&s.name));
            sk.tail = sk.filtered_tail(&sk.solids);
            let kept_splines: HashSet<String> = sk
                .solids
                .iter()
                .flat_map(|s| s.make.splines().into_iter().map(str::to_string))
                .collect();
            sk.splines.retain(|sp| !dropped_splines.contains(&sp.name) || kept_splines.contains(&sp.name));
            if sk.splines.is_empty() && sk.solids.is_empty() {
                changes.push(Change::RemoveInstance { instance: inst_name });
            } else {
                changes.extend(fab_model::sketch::changes(&inst_name, &file, false, renew, &sk));
            }
        }
    }

    // Add the new merged solid placed at its exact combined center (preserving negative Z!).
    changes.push(Change::AddInstance {
        file: merge_file,
        source: Some(script),
        name: Some(merge_name.clone()),
        at: Some([origin_plate[0], origin_plate[1]]),
    });
    let place = |arg| Change::Place {
        instance: merge_name.clone(),
        object: "merged".to_string(),
        arg,
    };
    changes.extend([
        place(PlaceArg::Drop(false)),
        place(PlaceArg::At(Some([origin_plate[0], origin_plate[1]]))),
        place(PlaceArg::Z(origin_plate[2])),
        place(PlaceArg::Rotate([0.0; 3])),
        place(PlaceArg::Scale([1.0; 3])),
    ]);
    if let Some(color) = sources.iter().find_map(|s| s.color.clone()) {
        changes.push(place(PlaceArg::Color(Some(color))));
    }

    let summary = format!("Merged {} objects into {merge_name}", sources.len());
    Ok(MergePlan {
        changes,
        instance: merge_name,
        object_name: "merged".to_string(),
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard;
    use fab::api::{ShapeKind, SketchShape};
    use fab_model::sketch::{self, Make, Sketch, Solid, Spline};
    use fab_model::{eval::Evaluator, FabModel, HistoryAction};
    use fab_plate::machine::Machine;

    fn empty_model() -> (FabModel, Evaluator) {
        let model = FabModel::new("plate");
        let evaluator = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        (model, evaluator)
    }

    fn apply(
        model: &mut FabModel,
        eval: &mut Evaluator,
        label: &str,
        changes: &[Change],
    ) -> (Compiled, Evaluated) {
        let (_, update) = model
            .apply(eval, label, model.head(), changes, None)
            .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        update.expect("apply publishes update")
    }

    fn preset_script(name: &str, shape: &str) -> String {
        format!(
            "{}let {name} = {}\nobject({name})\n",
            fab_model::program::EMPTY,
            fab_model::program::add_preset(shape),
        )
    }

    fn placed_volume(ev: &Evaluated, obj: &str) -> f64 {
        let part = ev.plate.placed_parts().find(|p| p.object == obj).expect("part present");
        let m = &part.mesh;
        let mut vol6 = 0.0_f64;
        for &[i0, i1, i2] in &m.triangles {
            let a = m.positions[i0 as usize];
            let b = m.positions[i1 as usize];
            let c = m.positions[i2 as usize];
            vol6 += a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
        (vol6 / 6.0).abs()
    }

    fn circle_spline(name: &str, cx: f64, cy: f64, r: f64, z: f64) -> Spline {
        let shape = SketchShape {
            kind: ShapeKind::Circle,
            center: [cx, cy],
            size: [r, r],
            corner: 0.0,
            sides: 6,
            turn: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, shape: Some(shape.to_text()) }
    }

    fn rect_spline(name: &str, cx: f64, cy: f64, w: f64, h: f64, corner: f64, z: f64) -> Spline {
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [cx, cy],
            size: [w, h],
            corner,
            sides: 4,
            turn: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, shape: Some(shape.to_text()) }
    }

    #[test]
    fn merge_overlapping_primitives_with_pose_negative_z_seam_fillet_chamfer_and_undo() {
        let (mut model, mut eval) = empty_model();
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add box and cylinder",
            &[
                Change::AddInstance {
                    file: "box1.cad.splash".into(),
                    source: Some(preset_script("box1", "box")),
                    name: Some("box1".into()),
                    at: Some([80.0, 90.0]),
                },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::At(Some([80.0, 90.0])) },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Z(-12.0) },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Rotate([0.0, 0.0, 20.0]) },
                Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Scale([1.15, 1.15, 1.15]) },
                Change::AddInstance {
                    file: "cyl1.cad.splash".into(),
                    source: Some(preset_script("cyl1", "cylinder")),
                    name: Some("cyl1".into()),
                    at: Some([82.0, 91.0]),
                },
                Change::Place { instance: "cyl1".into(), object: "cyl1".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "cyl1".into(), object: "cyl1".into(), arg: PlaceArg::At(Some([82.0, 91.0])) },
                Change::Place { instance: "cyl1".into(), object: "cyl1".into(), arg: PlaceArg::Z(-2.0) },
                Change::Place { instance: "cyl1".into(), object: "cyl1".into(), arg: PlaceArg::Scale([0.7, 0.7, 1.0]) },
            ],
        );

        let objs: Vec<String> = ev.plate.placed_parts().map(|p| p.object.clone()).collect();
        assert_eq!(objs.len(), 2);
        let mut expect_lo = [f64::MAX; 3];
        let mut expect_hi = [f64::MIN; 3];
        for p in ev.plate.placed_parts() {
            let b = p.bounds();
            for k in 0..3 {
                expect_lo[k] = expect_lo[k].min(b.min[k]);
                expect_hi[k] = expect_hi[k].max(b.max[k]);
            }
        }
        assert!(expect_lo[2] < -10.0, "source sits below z=0: {expect_lo:?}");

        let plan = merge_plan(&c, &ev, &objs).expect("merge plan succeeds");
        let (c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty(), "merged solid has zero eval errors: {:?}", ev.warnings);
        assert_eq!(ev.plate.placed_parts().count(), 1, "two sources replaced by one merged solid");
        let merged_part = ev.plate.placed_parts().next().unwrap();
        let merged_obj = merged_part.object.clone();
        let mb = merged_part.bounds();
        for k in 0..3 {
            assert!(
                (mb.min[k] - expect_lo[k]).abs() < 0.6 && (mb.max[k] - expect_hi[k]).abs() < 0.6,
                "merged bounds axis {k} preserved without jump: merged {:?}..{:?} vs expected {:?}..{:?}",
                mb.min, mb.max, expect_lo, expect_hi
            );
        }

        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1, "merged solid exposes exact intersection seam");
        let s0 = &seams[0];
        assert!(!s0.curves.is_empty(), "intersection seam has 3D curves");
        assert!(s0.curves.iter().all(|c| c.len() >= 2));
        assert_eq!(s0.value, 0.0);
        assert!(!s0.chamfer);
        let nlen = (s0.normal[0].powi(2) + s0.normal[1].powi(2) + s0.normal[2].powi(2)).sqrt();
        assert!((nlen - 1.0).abs() < 1e-4, "seam outward normal is unit: {:?}", s0.normal);
        let vol_sharp = placed_volume(&ev, &merged_obj);

        // Apply Round fillet on the intersection seam.
        let fillet_edits = seam_bevel_edits(&c, &plan.instance, 1.5, false).expect("fillet edits");
        let (c, ev) = apply(&mut model, &mut eval, "seam fillet", &fillet_edits);
        assert!(ev.warnings.is_empty(), "seam fillet has zero errors: {:?}", ev.warnings);
        let seams_fillet = merged_seams(Some(&c), &ev);
        assert_eq!(seams_fillet.len(), 1, "seam curve stays available after fillet");
        assert!((seams_fillet[0].value - 1.5).abs() < 1e-3 && !seams_fillet[0].chamfer);
        let vol_fillet = placed_volume(&ev, &merged_obj);
        assert!(
            (vol_fillet - vol_sharp).abs() > 1.0,
            "concave seam fillet measurably changes geometry: sharp={vol_sharp} fillet={vol_fillet}"
        );

        // Switch to Chamfer on the intersection seam.
        let chamfer_edits = seam_bevel_edits(&c, &plan.instance, 1.5, true).expect("chamfer edits");
        let (c, ev) = apply(&mut model, &mut eval, "seam chamfer", &chamfer_edits);
        assert!(ev.warnings.is_empty(), "seam chamfer has zero errors: {:?}", ev.warnings);
        let seams_chamfer = merged_seams(Some(&c), &ev);
        assert_eq!(seams_chamfer.len(), 1, "seam curve stays available after chamfer");
        assert!((seams_chamfer[0].value - 1.5).abs() < 1e-3 && seams_chamfer[0].chamfer);
        let vol_chamfer = placed_volume(&ev, &merged_obj);
        assert!(
            (vol_chamfer - vol_sharp).abs() > 1.0,
            "seam chamfer measurably changes geometry: sharp={vol_sharp} chamfer={vol_chamfer}"
        );

        // Reset to 0 while preserving chamfer style.
        let zero_edits = seam_bevel_edits(&c, &plan.instance, 0.0, true).expect("reset edits");
        let (c, ev) = apply(&mut model, &mut eval, "seam reset", &zero_edits);
        assert!(ev.warnings.is_empty(), "seam reset has zero errors: {:?}", ev.warnings);
        let seams_zero = merged_seams(Some(&c), &ev);
        assert_eq!(seams_zero[0].value, 0.0);
        assert!(seams_zero[0].chamfer, "chamfer style remembered at 0");

        // Undo through reset, chamfer, fillet, and merge -> restores both original objects cleanly.
        for _ in 0..4 {
            let head = model.head();
            model.history(&mut eval, head, HistoryAction::Undo, None).expect("undo succeeds");
        }
        let c = model.compile().expect("compile after undo");
        assert!(c.instance("box1").is_some() && c.instance("cyl1").is_some(), "single merge undo restores both sources");
        assert!(c.instance(&plan.instance).is_none());
    }

    #[test]
    fn merge_overlapping_sketch_extrusions_recursive_merge_and_clipboard() {
        let (mut model, mut eval) = empty_model();
        let rect = rect_spline("spline1", 80.0, 90.0, 28.0, 20.0, 3.0, 0.0);
        let circ = circle_spline("spline2", 92.0, 92.0, 12.0, 0.0);
        let keep = circle_spline("spline3", 180.0, 90.0, 10.0, 0.0);
        let sk = Sketch {
            splines: vec![rect, circ, keep],
            solids: vec![
                Solid {
                    name: "extrude1".into(),
                    make: Make::Extrude {
                        of: "spline1".into(),
                        height: 16.0,
                        top: 1.5,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: 1.0,
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude2".into(),
                    make: Make::Extrude {
                        of: "spline2".into(),
                        height: 22.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: 1.0,
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude3".into(),
                    make: Make::Extrude {
                        of: "spline3".into(),
                        height: 10.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: 1.0,
                        twist: 0.0,
                    },
                },
            ],
            tail: Vec::new(),
        };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add sketch solids",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );
        let to_merge = clipboard::resolve_part_ids(
            &c,
            &[
                ("sketch1".into(), "extrude1".into()),
                ("sketch1".into(), "extrude2".into()),
            ],
        );
        assert_eq!(to_merge.len(), 2);

        let plan = merge_plan(&c, &ev, &to_merge).expect("merge sketch solids");
        let (c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty(), "merged sketch solids have zero errors: {:?}", ev.warnings);

        // Untouched sibling solid in sketch1 must survive!
        let (_, sk_after, _) = plate_edit::sketch_of(&c, "sketch1").expect("sketch1 survives for extrude3");
        assert_eq!(sk_after.solids.len(), 1);
        assert_eq!(sk_after.solids[0].name, "extrude3");

        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1);
        assert!(!seams[0].curves.is_empty());

        let fillet = seam_bevel_edits(&c, &plan.instance, 1.2, false).expect("sketch seam fillet");
        let (c, ev) = apply(&mut model, &mut eval, "sketch seam fillet", &fillet);
        assert!(ev.warnings.is_empty(), "sketch seam fillet succeeds: {:?}", ev.warnings);

        // Recursive merge: add an overlapping sphere and merge merge1 + sphere1 -> merge2.
        let m1_obj = clipboard::resolve_part_ids(&c, &[(plan.instance.clone(), plan.object_name.clone())])[0].clone();
        let m1_bounds = ev.plate.placed_parts().find(|p| p.object == m1_obj).unwrap().bounds();
        let sp_at = [m1_bounds.max[0] - 4.0, (m1_bounds.min[1] + m1_bounds.max[1]) * 0.5];
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add sphere",
            &[
                Change::AddInstance {
                    file: "sphere1.cad.splash".into(),
                    source: Some(preset_script("sphere1", "sphere")),
                    name: Some("sphere1".into()),
                    at: Some(sp_at),
                },
                Change::Place { instance: "sphere1".into(), object: "sphere1".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "sphere1".into(), object: "sphere1".into(), arg: PlaceArg::At(Some(sp_at)) },
                Change::Place { instance: "sphere1".into(), object: "sphere1".into(), arg: PlaceArg::Z(12.0) },
            ],
        );
        let sp_obj = clipboard::resolve_part_ids(&c, &[("sphere1".into(), "sphere1".into())])[0].clone();
        let plan2 = merge_plan(&c, &ev, &[m1_obj, sp_obj]).expect("recursive merge plan");
        let (c, ev) = apply(&mut model, &mut eval, &plan2.summary, &plan2.changes);
        assert!(ev.warnings.is_empty(), "recursive merge succeeds: {:?}", ev.warnings);
        let seams2 = merged_seams(Some(&c), &ev);
        assert_eq!(seams2.len(), 1);
        assert!(!seams2[0].curves.is_empty(), "recursive merge produces intersection curves");

        // Chamfer recursive seam.
        let ch2 = seam_bevel_edits(&c, &plan2.instance, 1.0, true).expect("recursive seam chamfer");
        let (c, ev) = apply(&mut model, &mut eval, "recursive seam chamfer", &ch2);
        assert!(ev.warnings.is_empty(), "recursive seam chamfer succeeds: {:?}", ev.warnings);

        // Copy & paste the merged object -> pasted copy also evaluates cleanly and has its own seam.
        let m2_ids = clipboard::resolve_part_ids(&c, &[(plan2.instance.clone(), plan2.object_name.clone())]);
        let (mut clip, _, _) = clipboard::capture(&c, &ev, &[], &m2_ids, false).expect("copy merged");
        let paste = clip.paste(&c, &ev, true).expect("paste merged");
        let (c, ev) = apply(&mut model, &mut eval, "paste merged", &paste.changes);
        assert!(ev.warnings.is_empty(), "pasted merged solid succeeds: {:?}", ev.warnings);
        assert_eq!(merged_seams(Some(&c), &ev).len(), 2, "original + pasted merged solid both have interactive seams");
    }

    #[test]
    fn merge_three_overlapping_objects_and_reject_disjoint() {
        let (mut model, mut eval) = empty_model();
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add disjoint boxes",
            &[
                Change::AddInstance {
                    file: "b1.cad.splash".into(),
                    source: Some(preset_script("b1", "box")),
                    name: Some("b1".into()),
                    at: Some([40.0, 80.0]),
                },
                Change::AddInstance {
                    file: "b2.cad.splash".into(),
                    source: Some(preset_script("b2", "box")),
                    name: Some("b2".into()),
                    at: Some([140.0, 80.0]),
                },
            ],
        );
        let disjoint: Vec<String> = ev.plate.placed_parts().map(|p| p.object.clone()).collect();
        assert!(merge_plan(&c, &ev, &disjoint).is_err(), "disjoint objects cannot be merged");

        // Move b2 to overlap b1 and add overlapping b3 -> 3-way merge.
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "overlap three",
            &[
                Change::Place { instance: "b2".into(), object: "b2".into(), arg: PlaceArg::At(Some([52.0, 86.0])) },
                Change::AddInstance {
                    file: "b3.cad.splash".into(),
                    source: Some(preset_script("b3", "cylinder")),
                    name: Some("b3".into()),
                    at: Some([46.0, 74.0]),
                },
            ],
        );
        let three: Vec<String> = ev.plate.placed_parts().map(|p| p.object.clone()).collect();
        assert_eq!(three.len(), 3);
        let plan = merge_plan(&c, &ev, &three).expect("3-way merge plan");
        let (c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty(), "3-way merge succeeds: {:?}", ev.warnings);
        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1);
        assert!(!seams[0].curves.is_empty());
        let fillet = seam_bevel_edits(&c, &plan.instance, 1.0, false).expect("3-way seam fillet");
        let (_, ev) = apply(&mut model, &mut eval, "3-way seam fillet", &fillet);
        assert!(ev.warnings.is_empty(), "3-way seam fillet succeeds: {:?}", ev.warnings);
    }

    #[test]
    fn merge_sharp_boxes_large_fillet_and_chamfer() {
        let (mut model, mut eval) = empty_model();
        let b1 = format!("{}let b1 = m.brep.box({{size: [24mm 20mm 24mm]}})\nobject(b1)\n", fab_model::program::EMPTY);
        let b2 = format!("{}let b2 = m.brep.box({{size: [20mm 30mm 20mm]}})\nobject(b2)\n", fab_model::program::EMPTY);
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add sharp boxes",
            &[
                Change::AddInstance { file: "b1.cad.splash".into(), source: Some(b1), name: Some("b1".into()), at: Some([80.0, 80.0]) },
                Change::Place { instance: "b1".into(), object: "b1".into(), arg: PlaceArg::Scale([1.25, 1.0, 0.9]) },
                Change::Place { instance: "b1".into(), object: "b1".into(), arg: PlaceArg::Rotate([0.0, 0.0, 15.0]) },
                Change::AddInstance { file: "b2.cad.splash".into(), source: Some(b2), name: Some("b2".into()), at: Some([92.0, 86.0]) },
            ],
        );
        let objs: Vec<String> = ev.plate.placed_parts().map(|p| p.object.clone()).collect();
        let plan = merge_plan(&c, &ev, &objs).expect("sharp merge plan");
        let (c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty());
        let merged_obj = ev.plate.placed_parts().next().unwrap().object.clone();
        let vol_sharp = placed_volume(&ev, &merged_obj);
        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1);
        assert!(!seams[0].curves.is_empty());

        let f_edits = seam_bevel_edits(&c, &plan.instance, 2.5, false).expect("2.5mm fillet");
        let (c, ev) = apply(&mut model, &mut eval, "2.5mm fillet", &f_edits);
        assert!(ev.warnings.is_empty());
        assert!(placed_volume(&ev, &merged_obj) > vol_sharp + 10.0, "concave 2.5mm fillet adds material along intersection");

        let c_edits = seam_bevel_edits(&c, &plan.instance, 2.5, true).expect("2.5mm chamfer");
        let (_, ev) = apply(&mut model, &mut eval, "2.5mm chamfer", &c_edits);
        assert!(ev.warnings.is_empty());
        assert!(placed_volume(&ev, &merged_obj) > vol_sharp + 10.0, "concave 2.5mm chamfer adds material along intersection");
    }
}
