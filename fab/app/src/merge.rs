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
pub(crate) const SKETCH_HELPERS: &str = r#"fn closed(s) { return for i in 0..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } } }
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

/// Parse a Splash length literal (mm/cm/in/m or bare metres) into millimetres.
fn parse_mm_literal(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("mm") {
        v.trim().parse::<f64>().ok().filter(|x| x.is_finite())
    } else if let Some(v) = s.strip_suffix("cm") {
        v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| x * 10.0)
    } else if let Some(v) = s.strip_suffix("in") {
        v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| x * 25.4)
    } else if let Some(v) = s.strip_suffix('m') {
        v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| x * 1000.0)
    } else {
        s.parse::<f64>().ok().filter(|x| x.is_finite()).map(|x| x * 1000.0)
    }
}

/// If `node` is a literal un-filleted `Polygon{points: [[x, y] ...]}` with >= 12 vertices,
/// return its 2D coordinates in millimetres.
fn parse_literal_polygon_mm(src: &str, node: &Node) -> Option<Vec<[f64; 2]>> {
    let Kind::Object { ty: Some(ty), fields, .. } = &node.kind else { return None };
    if ty != "Polygon" || fields.len() != 1 {
        return None;
    }
    let f = &fields[0];
    if f.name.as_deref() != Some("points") {
        return None;
    }
    let Kind::Array { items, .. } = &f.value.kind else { return None };
    if items.len() < 12 {
        return None;
    }
    let mut pts = Vec::with_capacity(items.len());
    for item in items {
        let Kind::Array { items: pair, .. } = &item.kind else { return None };
        if pair.len() != 2 {
            return None;
        }
        let x = parse_mm_literal(&src[pair[0].span.clone()])?;
        let y = parse_mm_literal(&src[pair[1].span.clone()])?;
        pts.push([x, y]);
    }
    Some(pts)
}

fn collect_loft_polygons<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    if matches!(&node.kind, Kind::Object { ty: Some(ty), .. } if ty == "Polygon") {
        out.push(node);
        return;
    }
    for child in node.children() {
        collect_loft_polygons(child, out);
    }
}

/// Collect span replacements upgrading faceted smooth-curve `Polygon{points: [...]}` literals
/// inside `node` to exact analytical `Circle` / `Path{ArcTo|SplineTo}` outlines.
/// Inside `loft(...)`, all polygon sections must upgrade to matching segment counts or stay untouched.
fn collect_polygon_upgrades(src: &str, node: &Node, out: &mut Vec<(usize, usize, String)>) {
    if let Kind::Call { callee, .. } = &node.kind {
        let cname = src[callee.span.clone()].trim();
        if cname == "m.brep.loft" || cname == "m.loft" {
            let mut polys = Vec::new();
            collect_loft_polygons(node, &mut polys);
            if polys.len() >= 2 {
                let mut upgraded = Vec::with_capacity(polys.len());
                let mut first_count = None;
                let mut all_match = true;
                for p in &polys {
                    if let Some((text, count)) = parse_literal_polygon_mm(src, p)
                        .and_then(|pts| fab_model::sketch::upgrade_faceted_polygon(&pts))
                    {
                        if first_count.is_none_or(|c| c == count) {
                            first_count = Some(count);
                            upgraded.push((p.span.start, p.span.end, text));
                        } else {
                            all_match = false;
                            break;
                        }
                    } else {
                        all_match = false;
                        break;
                    }
                }
                if all_match && !upgraded.is_empty() {
                    out.extend(upgraded);
                }
            }
            return;
        }
    }
    if let Some((text, _)) = parse_literal_polygon_mm(src, node)
        .and_then(|pts| fab_model::sketch::upgrade_faceted_polygon(&pts))
    {
        out.push((node.span.start, node.span.end, text));
        return;
    }
    for child in node.children() {
        collect_polygon_upgrades(src, child, out);
    }
}

fn apply_span_edits(src: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|e| e.0);
    let mut out = String::with_capacity(src.len() + 64);
    let mut cursor = 0usize;
    for (start, end, repl) in edits {
        if start >= cursor && end <= src.len() {
            out.push_str(&src[cursor..start]);
            out.push_str(&repl);
            cursor = end;
        }
    }
    out.push_str(&src[cursor..]);
    out
}

fn collect_referenced_idents(node: &Node, out: &mut HashSet<String>) {
    match &node.kind {
        Kind::Ident(s) => {
            out.insert(s.clone());
            if let Some((root, _)) = s.split_once('.') {
                out.insert(root.to_string());
            }
        }
        Kind::Let { value: Some(v), .. } => {
            collect_referenced_idents(v, out);
        }
        _ => {
            for child in node.children() {
                collect_referenced_idents(child, out);
            }
        }
    }
}

fn node_has_mutation(node: &Node) -> bool {
    if matches!(node.kind, Kind::Assign { .. }) {
        return true;
    }
    if matches!(&node.kind, Kind::Let { keyword, .. } if keyword == "var") {
        return true;
    }
    node.children().into_iter().any(node_has_mutation)
}

/// Given an ordered list of top-level statements inside an operand script or `merge_op_*()` body,
/// return a boolean mask indicating which statements are live (transitively referenced by `seed`
/// names or any non-`let` side-effect/return statement). Leaves all statements live if any mutable
/// `var`/assignment exists.
fn live_statement_mask(stmts: &[&Node], seed_names: &[&str]) -> Vec<bool> {
    if stmts.iter().any(|s| node_has_mutation(s)) {
        return vec![true; stmts.len()];
    }
    let mut keep = vec![false; stmts.len()];
    let mut needed: HashSet<String> = seed_names.iter().map(|s| (*s).to_string()).collect();
    for (i, stmt) in stmts.iter().enumerate().rev() {
        match &stmt.kind {
            Kind::Let { names, value, .. } => {
                if names.iter().any(|n| needed.contains(n)) {
                    keep[i] = true;
                    for n in names {
                        needed.remove(n);
                    }
                    if let Some(v) = value {
                        collect_referenced_idents(v, &mut needed);
                    }
                }
            }
            _ => {
                keep[i] = true;
                collect_referenced_idents(stmt, &mut needed);
            }
        }
    }
    keep
}

/// Parse the positive `max:` (mm) from a `let merged_seam = param(..., max: Xmm, ...)` line.
fn parse_seam_param_max_mm(source: &str) -> Option<f64> {
    for line in source.lines() {
        let trimmed = line.trim_start();
        let Some(after) = trimmed.strip_prefix("let merged_seam = param(") else { continue };
        let rest = after.split("max:").nth(1)?;
        let tok = rest.split([',', ')']).next()?.trim();
        return parse_mm_literal(tok);
    }
    None
}

/// Upgrade a legacy `// Fab merge:` script by pruning dead solids inside `merge_op_*()` helpers
/// and reconstructing smooth analytical curves (`Circle`/`ArcTo`/`SplineTo`) from legacy faceted
/// `Polygon{points: [...]}` loops. Returns `Some(upgraded)` only when the source actually changes.
pub fn upgrade_merge_source(source: &str) -> Option<String> {
    if !source.contains(MARK) {
        return None;
    }
    let tree = syntax::parse(source).ok()?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut kept_ops_text = String::new();
    for stmt in tree.statements() {
        let Kind::Fn { name: Some(name), body, .. } = &stmt.kind else { continue };
        if !name.starts_with("merge_op_") {
            continue;
        }
        let Kind::Block(block) = &body.kind else { continue };
        let refs: Vec<&Node> = block.stmts.iter().collect();
        let keep = live_statement_mask(&refs, &[]);
        let any_pruned = keep.iter().any(|&k| !k);
        let mut poly_edits = Vec::new();
        for (s, &is_live) in refs.iter().zip(&keep) {
            if is_live {
                collect_polygon_upgrades(source, s, &mut poly_edits);
            }
        }
        if !any_pruned && poly_edits.is_empty() {
            kept_ops_text.push_str(&source[body.span.clone()]);
            continue;
        }
        if !any_pruned {
            let base = body.span.start;
            let shifted: Vec<(usize, usize, String)> = poly_edits
                .iter()
                .map(|(a, b, r)| (a - base, b - base, r.clone()))
                .collect();
            kept_ops_text.push_str(&apply_span_edits(&source[body.span.clone()], shifted));
            edits.extend(poly_edits);
        } else {
            let mut lines = Vec::new();
            for (s, &is_live) in refs.iter().zip(&keep) {
                if !is_live {
                    continue;
                }
                let mut local = Vec::new();
                collect_polygon_upgrades(source, s, &mut local);
                let base = s.span.start;
                let shifted: Vec<(usize, usize, String)> = local
                    .into_iter()
                    .map(|(a, b, r)| (a - base, b - base, r))
                    .collect();
                let text = apply_span_edits(&source[s.span.clone()], shifted);
                lines.push(format!("    {text}"));
            }
            let next_body = format!("{{\n{}\n}}", lines.join("\n"));
            kept_ops_text.push_str(&next_body);
            edits.push((body.span.start, body.span.end, next_body));
        }
    }
    // Prune unused legacy SKETCH_HELPERS (`closed`, `outline`, `section`) once no live op uses them.
    let uses_sketch_helpers = kept_ops_text.contains("outline(")
        || kept_ops_text.contains("section(")
        || kept_ops_text.contains("closed(");
    if !uses_sketch_helpers {
        for stmt in tree.statements() {
            if let Kind::Fn { name: Some(name), .. } = &stmt.kind {
                if matches!(name.as_str(), "closed" | "outline" | "section") {
                    let mut end = stmt.span.end;
                    if source.as_bytes().get(end) == Some(&b'\r') {
                        end += 1;
                    }
                    if source.as_bytes().get(end) == Some(&b'\n') {
                        end += 1;
                    }
                    edits.push((stmt.span.start, end, String::new()));
                }
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    let next = apply_span_edits(source, edits);
    (next != source).then_some(next)
}

/// True when a `// Fab merge:` script benefits from smooth-polygon / dead-op / headroom upgrade.
pub fn needs_upgrade(source: &str, seam_max: f64) -> bool {
    if !source.contains(MARK) {
        return false;
    }
    if parse_seam_param_max_mm(source).is_some_and(|m| m + 0.5 < seam_max) {
        return true;
    }
    upgrade_merge_source(source).is_some()
}

/// Rewrite `min: -X, max: X` in `tail` (everything after the first comma of `param(val, ...)`)
/// to at least `new_max` mm.
fn expand_param_bounds(tail: &str, new_max: f64) -> String {
    let max_s = fmt_mm(new_max);
    if let (Some(min_pos), Some(max_pos)) = (tail.find("min:"), tail.find("max:")) {
        if min_pos < max_pos {
            let after_max = &tail[max_pos..];
            if let Some(comma) = after_max.find(',') {
                let mut s = String::with_capacity(tail.len() + 16);
                s.push_str(&tail[..min_pos]);
                s.push_str(&format!("min: -{max_s}, max: {max_s}"));
                s.push_str(&after_max[comma..]);
                return s;
            }
        }
    }
    tail.to_string()
}

/// Update `// Fab merge: ...` and `let merged_seam = param(...)` in a merged script source,
/// automatically upgrading legacy faceted polygon curves / dead ops and expanding cramped
/// `min`/`max` headroom when `min_max` (or `value`) exceeds the existing limit.
pub fn set_seam_source_with_max(
    source: &str,
    value: f64,
    chamfer: bool,
    min_max: Option<f64>,
) -> Option<String> {
    if !source.contains(MARK) {
        return None;
    }
    let upgraded_buf = upgrade_merge_source(source);
    let base = upgraded_buf.as_deref().unwrap_or(source);
    let val = round_mm(value.max(0.0));
    let signed = if chamfer && val > 0.0 { -val } else { val };
    let style = if chamfer { "chamfer" } else { "round" };
    let cur_max = parse_seam_param_max_mm(base).unwrap_or(0.0);
    let want_max = round_mm(cur_max.max(min_max.unwrap_or(0.0)).max(val));
    let expand = want_max > cur_max + 0.05;
    let mut out = String::with_capacity(base.len() + 32);
    let mut found_header = false;
    let mut found_param = false;
    for line in base.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with(MARK) {
            out.push_str(&format!("{MARK} {val} {style}\n"));
            found_header = true;
        } else if let Some(after) = trimmed.strip_prefix("let merged_seam = param(") {
            if let Some((_, tail)) = after.split_once(',') {
                let tail = if expand { expand_param_bounds(tail, want_max) } else { tail.to_string() };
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

/// Update `// Fab merge: ...` and `let merged_seam = param(...)` in a merged script source.
#[cfg(test)]
pub fn set_seam_source(source: &str, value: f64, chamfer: bool) -> Option<String> {
    set_seam_source_with_max(source, value, chamfer, None)
}

/// Atomic changes committing a merged object's intersection seam bevel/chamfer, optionally
/// expanding the script's `merged_seam` param bounds to at least `min_max` mm.
pub fn seam_bevel_edits_with_max(
    c: &Compiled,
    instance: &str,
    value: f64,
    chamfer: bool,
    min_max: Option<f64>,
) -> Result<Vec<Change>, String> {
    let inst = c.instance(instance).ok_or_else(|| format!("Merged part '{instance}' is no longer on the plate."))?;
    let next = set_seam_source_with_max(inst.script.source(), value, chamfer, min_max)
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

/// Atomic changes committing a merged object's intersection seam bevel/chamfer.
pub fn seam_bevel_edits(c: &Compiled, instance: &str, value: f64, chamfer: bool) -> Result<Vec<Change>, String> {
    seam_bevel_edits_with_max(c, instance, value, chamfer, None)
}

/// Parse a kernel blend room hint (`"(fits up to X.X mm)"`) from a B-rep error message.
pub fn parse_fit_hint_mm(msg: &str) -> Option<f64> {
    let rest = msg.split("fits up to ").nth(1)?;
    let num = rest.split(" mm)").next()?.trim();
    num.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// Format a clear user-facing cap notice for a signed `merged_seam` bevel value (`+` = fillet,
/// `-` = chamfer, `0` = sharp).
pub fn seam_cap_message(hold_signed: f64, why: &str) -> String {
    let kind = if hold_signed < -1e-6 {
        "Intersection chamfer"
    } else if hold_signed > 1e-6 {
        "Intersection fillet"
    } else {
        "Intersection bevel"
    };
    let mag = hold_signed.abs();
    let cleaned = fab::params::failure_reason(why);
    let raw_line = if cleaned.is_empty() { why } else { cleaned.as_str() };
    let first = raw_line.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let short_why = fab::params::round_numbers(first, 1);
    if mag <= 1e-6 {
        if short_why.is_empty() {
            format!("{kind} failed")
        } else {
            format!("{kind} failed: {short_why}")
        }
    } else if short_why.is_empty() {
        format!("{kind} held at {mag:.1} mm")
    } else {
        format!("{kind} held at {mag:.1} mm: {short_why}")
    }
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
        let curve_normals: Vec<Vec<[f64; 3]>> = seam
            .curve_normals
            .iter()
            .map(|nrms| nrms.iter().map(|&n| xf_normal(frame, n)).collect())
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
            curve_normals,
            anchor,
            normal,
        });
    }
    out
}

/// Decompose a placed part's plate frame `m` relative to `origin_plate` into exact model-space
/// `BrepOp::Place` parameters `(at, rotate_deg, scale)` such that placing the merged solid at
/// `origin_plate` (with `drop: false`, `rotate: [0; 3]`, `scale: [1; 3]`) reproduces `m` identically.
pub(crate) fn decompose_model_place(m: &[[f64; 4]; 3], origin_plate: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3]) {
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
pub(crate) fn wrap_place(expr: &str, at: [f64; 3], rotate: [f64; 3], scale: [f64; 3]) -> String {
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

/// Rewrite a Splash expression, optionally promoting mesh primitives/ops to exact `m.brep.*`
/// equivalents, and renaming any hoisted helper function calls via `fn_map`.
fn rewrite_expr(src: &str, node: &Node, fn_map: &BTreeMap<String, String>, to_brep: bool) -> String {
    match &node.kind {
        Kind::Call { callee, args, .. } => {
            let cname = src[callee.span.clone()].trim();
            if to_brep {
                // Mesh primitive -> exact B-rep promotion.
                match cname {
                    "m.box" => {
                        if let Some(Node { kind: Kind::Object { fields, .. }, .. }) = args.first() {
                            let mut box_fields = Vec::new();
                            let mut outer_fields = Vec::new();
                            let mut radius_expr: Option<String> = None;
                            for f in fields {
                                let val = rewrite_expr(src, &f.value, fn_map, to_brep);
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
                                let val = rewrite_expr(src, &f.value, fn_map, to_brep);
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
                        let rargs: Vec<String> = args.iter().map(|a| rewrite_expr(src, a, fn_map, to_brep)).collect();
                        return format!("{brep_name}({})", rargs.join(", "));
                    }
                    _ => {}
                }
            }
            // Rewrite hoisted helper function calls & recurse into call arguments.
            let mapped_callee = fn_map.get(cname).cloned().unwrap_or_else(|| rewrite_expr(src, callee, fn_map, to_brep));
            if args.is_empty() {
                return format!("{mapped_callee}()");
            }
            let rargs: Vec<String> = args.iter().map(|a| rewrite_expr(src, a, fn_map, to_brep)).collect();
            format!("{mapped_callee}({})", rargs.join(", "))
        }
        _ => {
            // Splice rewritten child spans cleanly without disturbing whitespace/operators.
            let mut edits: Vec<(usize, usize, String)> = Vec::new();
            collect_call_rewrites(src, node, fn_map, to_brep, &mut edits);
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
    to_brep: bool,
    out: &mut Vec<(usize, usize, String)>,
) {
    if matches!(node.kind, Kind::Call { .. }) {
        let rewritten = rewrite_expr(src, node, fn_map, to_brep);
        if rewritten != src[node.span.clone()] {
            out.push((node.span.start, node.span.end, rewritten));
        }
        return;
    }
    for child in node.children() {
        collect_call_rewrites(src, child, fn_map, to_brep, out);
    }
}

pub(crate) struct InlinedOperand {
    pub(crate) uses_sketch_helpers: bool,
    pub(crate) hoisted_fns: Vec<String>,
    pub(crate) fn_code: String,
    pub(crate) fn_name: String,
}

/// Upgrade any faceted smooth-curve `Polygon{points: [...]}` expressions inside a Splash snippet.
fn upgrade_polygons_in_snippet(snippet: &str) -> String {
    let Ok(tree) = syntax::parse(snippet) else {
        return snippet.to_string();
    };
    let mut edits = Vec::new();
    for stmt in tree.statements() {
        collect_polygon_upgrades(snippet, stmt, &mut edits);
    }
    apply_span_edits(snippet, edits)
}

/// Inline an object's script into a self-contained zero-argument Splash function `merge_op_{idx}()`
/// returning its exact B-rep solid, baking active parameter values, hoisting any helper fns,
/// pruning unused sibling solids, and upgrading any legacy faceted polygon curves.
pub(crate) fn inline_brep_operand(
    inst: &Instance,
    solid_id: &str,
    idx: usize,
) -> Result<InlinedOperand, String> {
    inline_operand(inst, solid_id, idx, true)
}

/// Inline an object's script into a self-contained zero-argument Splash function keeping non-B-rep
/// field/mesh/import calls intact while baking active params and pruning dead sibling solids.
pub(crate) fn inline_raw_operand(
    inst: &Instance,
    solid_id: &str,
    idx: usize,
) -> Result<InlinedOperand, String> {
    inline_operand(inst, solid_id, idx, false)
}

fn inline_operand(
    inst: &Instance,
    solid_id: &str,
    idx: usize,
    to_brep: bool,
) -> Result<InlinedOperand, String> {
    let src = inst.script.source();
    let tree = syntax::parse(src).map_err(|e| format!("Could not parse '{}': {e:?}", inst.script.file))?;
    let fn_name = format!("merge_op_{idx}");
    let mut has_sketch_helpers = false;
    let mut fn_map: BTreeMap<String, String> = BTreeMap::new();
    let mut raw_fns: Vec<(String, &Node)> = Vec::new();

    // First pass: collect custom top-level helper fns so calls inside them and the body remap cleanly.
    for stmt in tree.statements() {
        if let Kind::Fn { name: Some(name), .. } = &stmt.kind {
            if matches!(name.as_str(), "closed" | "outline" | "section") {
                has_sketch_helpers = true;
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
            let rewritten_body = rewrite_expr(src, body, &fn_map, to_brep);
            let fn_text = format!("fn {renamed}({}) {rewritten_body}\n", plist.join(", "));
            hoisted_fns.push(if to_brep { upgrade_polygons_in_snippet(&fn_text) } else { fn_text });
        }
    }

    // Second pass: filter executable statements, prune unused sibling solids, and inline.
    let mut candidates: Vec<&Node> = Vec::new();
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
                candidates.push(stmt);
            }
            Kind::Let { names, value: Some(val), .. } => {
                // Skip `let m = mod.model` (declared once at top of the merged script).
                if names.len() == 1 && names[0] == "m" && src[val.span.clone()].trim() == "mod.model" {
                    continue;
                }
                candidates.push(stmt);
            }
            _ => candidates.push(stmt),
        }
    }
    let keep = live_statement_mask(&candidates, &[solid_id]);

    let mut body_lines = Vec::new();
    for (stmt, &is_live) in candidates.iter().zip(&keep) {
        if !is_live {
            continue;
        }
        match &stmt.kind {
            Kind::Let { names, value: Some(val), .. } => {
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
                let rhs = rewrite_expr(src, val, &fn_map, to_brep);
                body_lines.push(format!("    {pat} {rhs}"));
            }
            _ => {
                body_lines.push(format!("    {}", rewrite_expr(src, stmt, &fn_map, to_brep)));
            }
        }
    }
    body_lines.push(format!("    return {solid_id}"));
    let raw_fn = format!("fn {fn_name}() {{\n{}\n}}\n", body_lines.join("\n"));
    let fn_code = if to_brep { upgrade_polygons_in_snippet(&raw_fn) } else { raw_fn };
    let uses_sketch_helpers = has_sketch_helpers
        && (std::iter::once(fn_code.as_str())
            .chain(hoisted_fns.iter().map(String::as_str))
            .any(|s| s.contains("closed(") || s.contains("outline(") || s.contains("section(")));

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
#[cfg(test)]
pub fn merge_plan(c: &Compiled, ev: &Evaluated, objects: &[String]) -> Result<MergePlan, String> {
    compose_plan(c, ev, fab::api::ComposeOp::Combine, objects)
}

/// Build one atomic undoable [`MergePlan`] composing `objects` (`objects[0]` as target base `op1`,
/// `objects[1..]` as `op2..`) with `op` (`Combine` = union, `Subtract` = difference, `Intersect` =
/// intersection) into a single exact B-rep solid (`mergeN.cad.splash`) with an editable
/// intersection seam (`merged_seam`) and selectable subobjects.
pub fn compose_plan(
    c: &Compiled,
    ev: &Evaluated,
    op: fab::api::ComposeOp,
    objects: &[String],
) -> Result<MergePlan, String> {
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
    let mut spans = [(hi[0] - lo[0]).abs(), (hi[1] - lo[1]).abs(), (hi[2] - lo[2]).abs()];
    spans.sort_by(|a, b| a.total_cmp(b));
    let max_bevel = round_mm((spans[1] * 0.5).max(spans[0] * 0.95).clamp(4.0, 200.0));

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
        let placed = if placed.starts_with("m.brep.place(") { placed } else { format!("m.brep.place({placed}, {{}})") };
        op_lets.push(format!("let op{} = {placed}\n", idx + 1));
    }

    let bool_call = match op {
        fab::api::ComposeOp::Combine => "union",
        fab::api::ComposeOp::Subtract => "subtract",
        fab::api::ComposeOp::Intersect => "intersect",
    };
    let union_expr = if sources.len() == 2 {
        format!("m.brep.{bool_call}(op1, op2)")
    } else {
        let rest: Vec<String> = (2..=sources.len()).map(|i| format!("op{i}")).collect();
        format!("m.brep.{bool_call}(op1, [{}])", rest.join(", "))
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

    let summary = match op {
        fab::api::ComposeOp::Combine => format!("Merged {} objects into {merge_name}", sources.len()),
        fab::api::ComposeOp::Subtract => format!("Subtracted {} into {merge_name}", sources.len() - 1),
        fab::api::ComposeOp::Intersect => format!("Intersected {} objects into {merge_name}", sources.len()),
    };
    Ok(MergePlan {
        changes,
        instance: merge_name,
        object_name: "merged".to_string(),
        summary,
    })
}

/// Build one atomic undoable [`MergePlan`] extruding closed spline `instance`/`spline_name` off
/// (positive `height` -> default **Union**) or into (negative `height` -> default **Subtract**)
/// the 3D surface of `target_obj`, producing an exact B-rep composed solid (`// Fab merge:`) with
/// an editable intersection seam and switchable Combine/Subtract/Intersect subobjects.
pub fn surface_extrude_plan(
    c: &Compiled,
    ev: &Evaluated,
    instance: &str,
    spline_name: &str,
    target_obj: &str,
    height: f64,
) -> Result<MergePlan, String> {
    surface_extrude_many_plan(c, ev, &[(instance.to_string(), spline_name.to_string())], target_obj, height)
}

/// Build one atomic undoable [`MergePlan`] batch-extruding one or more closed splines `(instance,
/// spline_name)` off (positive `height` -> default **Union**) or into (negative `height` ->
/// default **Subtract**) the 3D surface of `target_obj`, producing ONE exact B-rep composed solid
/// (`// Fab merge:`) with an editable intersection seam and switchable subobjects.
pub fn surface_extrude_many_plan(
    c: &Compiled,
    ev: &Evaluated,
    splines: &[(String, String)],
    target_obj: &str,
    height: f64,
) -> Result<MergePlan, String> {
    if !height.is_finite() || height.abs() < 0.1 {
        return Err("Surface extrusion height must be at least 0.1 mm.".into());
    }
    let mut unique: Vec<(String, String)> = Vec::with_capacity(splines.len());
    for pair in splines {
        if !unique.contains(pair) {
            unique.push(pair.clone());
        }
    }
    if unique.is_empty() {
        return Err("Surface auto-boolean extrusion requires at least one closed shape or spline.".into());
    }

    let Some((target_inst, emitted)) = c.object(target_obj) else {
        return Err(format!("Target object '{target_obj}' is no longer in the model."));
    };
    let Some(solid) = target_inst.script.program.solids.get(emitted.solid) else {
        return Err(format!("Target object '{target_obj}' has no buildable solid."));
    };
    let Some(idx) = ev.plate.placed_parts().position(|p| p.object == target_obj) else {
        return Err(format!("Target object '{target_obj}' is not placed on the plate."));
    };
    let Some(frame) = ev.placed_frame(idx).copied() else {
        return Err(format!("Target object '{target_obj}' has no transform frame."));
    };
    let Some(part) = ev.plate.placed_part(idx) else {
        return Err(format!("Target object '{target_obj}' has no geometry."));
    };
    let color = target_inst
        .placed
        .iter()
        .find(|p| p.object == emitted.name)
        .and_then(|p| p.color.clone());

    let is_subtract = height < 0.0;
    let depth = height.abs();
    // Embed 0.2 mm into the surface on union (or start 0.2 mm outside on subtract) so B-rep
    // booleans never hit degenerate coplanar skin faces.
    let margin = 0.2;

    let tb = part.bounds();
    let mut lo = tb.min;
    let mut hi = tb.max;

    let mut sketch_cache: BTreeMap<String, (String, fab_model::sketch::Sketch, bool)> = BTreeMap::new();
    let mut loaded_splines: Vec<(String, fab_model::sketch::Spline)> = Vec::with_capacity(unique.len());
    for (inst, sp_name) in &unique {
        if !sketch_cache.contains_key(inst) {
            let Some((sk_file, sk, sk_renew)) = plate_edit::sketch_of(c, inst) else {
                return Err(format!("Sketch '{inst}' is no longer in the model."));
            };
            sketch_cache.insert(inst.clone(), (sk_file, sk, sk_renew));
        }
        let sp = sketch_cache[inst]
            .1
            .spline(sp_name)
            .cloned()
            .ok_or_else(|| format!("Spline '{sp_name}' is no longer in sketch '{inst}'."))?;
        if !sp.closed || sp.points.len() < 3 {
            return Err("Surface auto-boolean extrusion requires closed shapes or splines.".into());
        }
        loaded_splines.push((sp_name.clone(), sp));
    }
    let raw_splines: Vec<fab_model::sketch::Spline> = loaded_splines.iter().map(|(_, s)| s.clone()).collect();
    let grouped = fab_model::sketch::group_coplanar_regions(&raw_splines);
    let mut ext_exprs: Vec<String> = Vec::with_capacity(grouped.len());
    for (outer_idx, hole_indices) in &grouped {
        let (sp_name, sp) = &loaded_splines[*outer_idx];
        let hole_refs: Vec<&fab_model::sketch::Spline> = hole_indices.iter().map(|&hi| &loaded_splines[hi].1).collect();
        let (z_start, h_total) = if is_subtract {
            (sp.z + height, depth + margin)
        } else {
            (sp.z - margin, depth + margin)
        };
        let ext_expr = fab_model::sketch::extrude_region_brep_expr(sp, &hole_refs, z_start, h_total)
            .ok_or_else(|| format!("Could not build B-rep extrusion for spline '{sp_name}'."))?;
        ext_exprs.push(ext_expr);
        if !is_subtract {
            for &p in &sp.points {
                for dz in [0.0, height] {
                    let q = sp.point_3d(p, dz);
                    for k in 0..3 {
                        lo[k] = lo[k].min(q[k]);
                        hi[k] = hi[k].max(q[k]);
                    }
                }
            }
        }
    }

    let origin_plate = [
        round_mm((lo[0] + hi[0]) * 0.5),
        round_mm((lo[1] + hi[1]) * 0.5),
        round_mm((lo[2] + hi[2]) * 0.5),
    ];
    let mut spans = [(hi[0] - lo[0]).abs(), (hi[1] - lo[1]).abs(), (hi[2] - lo[2]).abs()];
    spans.sort_by(|a, b| a.total_cmp(b));
    let max_bevel = round_mm((spans[1] * 0.5).max(spans[0] * 0.95).clamp(4.0, 200.0));

    let inlined = inline_brep_operand(target_inst, &solid.id, 1)?;
    let (at1, rot1, scale1) = decompose_model_place(&frame, origin_plate);
    let op1_call = format!("{}()", inlined.fn_name);
    let op1_placed = wrap_place(&op1_call, at1, rot1, scale1);
    let op1_placed = if op1_placed.starts_with("m.brep.place(") { op1_placed } else { format!("m.brep.place({op1_placed}, {{}})") };

    let mut op_fns = Vec::with_capacity(ext_exprs.len());
    let mut op_lets = Vec::with_capacity(ext_exprs.len());
    for (k, ext_expr) in ext_exprs.iter().enumerate() {
        let op_idx = k + 2;
        let fn_name = format!("merge_op_{op_idx}");
        op_fns.push(format!("fn {fn_name}() {{\n    return {ext_expr}\n}}\n"));
        let placed = wrap_place(
            &format!("{fn_name}()"),
            [-origin_plate[0], -origin_plate[2], origin_plate[1]],
            [0.0; 3],
            [1.0; 3],
        );
        let placed = if placed.starts_with("m.brep.place(") { placed } else { format!("m.brep.place({placed}, {{}})") };
        op_lets.push(format!("let op{op_idx} = {placed}\n"));
    }

    let bool_call = if is_subtract { "subtract" } else { "union" };
    let bool_expr = if ext_exprs.len() == 1 {
        format!("m.brep.{bool_call}(op1, op2)")
    } else {
        let rest: Vec<String> = (2..=(ext_exprs.len() + 1)).map(|i| format!("op{i}")).collect();
        format!("m.brep.{bool_call}(op1, [{}])", rest.join(", "))
    };

    let mut script = String::from(fab_model::program::EMPTY);
    script.push_str(&format!("{MARK} 0 round\n"));
    if inlined.uses_sketch_helpers {
        script.push_str(SKETCH_HELPERS);
    }
    for f in inlined.hoisted_fns {
        script.push_str(&f);
    }
    script.push_str(&inlined.fn_code);
    for f in op_fns {
        script.push_str(&f);
    }
    script.push_str(&format!("let op1 = {op1_placed}\n"));
    for l in op_lets {
        script.push_str(&l);
    }
    let max_s = fmt_mm(max_bevel);
    script.push_str(&format!(
        "let merged_seam = param(0mm, min: -{max_s}, max: {max_s}, label: \"Intersection bevel\", group: \"merged\")\n"
    ));
    script.push_str(&format!("let merged_body = {bool_expr}\n"));
    script.push_str(
        "let merged_done = if merged_seam > 0 { m.brep.fillet(merged_body, merged_seam, {edges: {seam: true}}) } else { if merged_seam < 0 { m.brep.chamfer(merged_body, 0mm - merged_seam, {edges: {seam: true}}) } else { m.brep.place(merged_body, {}) } }\n",
    );
    script.push_str("object(merged_done, name: \"merged\")\n");

    let taken = |n: &str| c.instance(n).is_some() || c.instances.iter().any(|i| i.script.file == script_file(n));
    let merge_name = (1..).map(|i| format!("merge{i}")).find(|n| !taken(n)).unwrap();
    let merge_file = script_file(&merge_name);

    let mut changes = Vec::new();
    let target_is_sketch = plate_edit::sketch_of(c, &target_inst.name).is_some();
    if !target_is_sketch {
        changes.extend(plate_edit::delete_edits(c, &[target_obj.to_string()], false)?);
    } else if !sketch_cache.contains_key(&target_inst.name) {
        if let Some((t_file, t_sk, t_renew)) = plate_edit::sketch_of(c, &target_inst.name) {
            sketch_cache.insert(target_inst.name.clone(), (t_file, t_sk, t_renew));
        }
    }

    let mut consumed_by_sketch: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    for (inst, sp_name) in &unique {
        consumed_by_sketch.entry(inst.clone()).or_default().insert(sp_name.clone());
    }

    for (sk_inst, (sk_file, mut sk, sk_renew)) in sketch_cache {
        let mut drop_splines = consumed_by_sketch.remove(&sk_inst).unwrap_or_default();
        let mut modified = false;
        if target_is_sketch && sk_inst == target_inst.name {
            for s in &sk.solids {
                if s.name == emitted.name {
                    for sn in s.make.splines() {
                        drop_splines.insert(sn.to_string());
                    }
                }
            }
            let prev_solids = sk.solids.len();
            sk.solids.retain(|s| s.name != emitted.name);
            if sk.solids.len() != prev_solids {
                modified = true;
            }
            sk.tail = sk.filtered_tail(&sk.solids);
        }
        let kept_splines: HashSet<String> = sk
            .solids
            .iter()
            .flat_map(|s| s.make.splines().into_iter().map(str::to_string))
            .collect();
        let prev_splines = sk.splines.len();
        sk.splines.retain(|sp| !drop_splines.contains(&sp.name) || kept_splines.contains(&sp.name));
        if sk.splines.len() != prev_splines {
            modified = true;
        }
        if modified {
            if sk.splines.is_empty() && sk.solids.is_empty() {
                changes.push(Change::RemoveInstance { instance: sk_inst });
            } else {
                changes.extend(fab_model::sketch::changes(&sk_inst, &sk_file, false, sk_renew, &sk));
            }
        }
    }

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
    if let Some(col) = color {
        changes.push(place(PlaceArg::Color(Some(col))));
    }

    let what = if unique.len() == 1 {
        unique[0].1.clone()
    } else {
        format!("{} shapes", unique.len())
    };
    let summary = if is_subtract {
        format!("Subtracted {what} ({depth:.1} mm) from {}", part.name)
    } else {
        format!("Unioned {what} (+{depth:.1} mm) onto {}", part.name)
    };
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
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(shape.to_text()), plane: None, project: None }
    }

    fn rect_spline(name: &str, cx: f64, cy: f64, w: f64, h: f64, corner: f64, z: f64) -> Spline {
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [cx, cy],
            size: [w, h],
            corner,
            sides: 4,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        Spline { name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(shape.to_text()), plane: None, project: None }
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
                        taper: [1.0, 1.0],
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
                        taper: [1.0, 1.0],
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
                        taper: [1.0, 1.0],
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

    #[test]
    fn parse_fit_hint_and_cap_messages_format_cleanly() {
        assert_eq!(
            parse_fit_hint_mm("fillet: the 3.5 mm fillet does not fit (fits up to 2.9 mm): a face it runs onto is narrower than that"),
            Some(2.9)
        );
        assert_eq!(parse_fit_hint_mm("chamfer: the 0.4 mm chamfer does not fit (fits up to 0.15 mm): narrow"), Some(0.15));
        assert_eq!(parse_fit_hint_mm("no hint here"), None);
        assert!(seam_cap_message(2.3, "too wide").starts_with("Intersection fillet held at 2.3 mm"));
        assert!(seam_cap_message(-1.8, "too wide").starts_with("Intersection chamfer held at 1.8 mm"));
        assert!(seam_cap_message(0.0, "too wide").starts_with("Intersection bevel held at 0.0 mm"));
    }

    #[test]
    fn seam_bevel_stitches_curves_with_normals_supports_equal_chamfer_and_preserves_paint() {
        let mut model = FabModel::new("plate");
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Fast);
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add default box and cylinder on bed",
            &[
                Change::AddInstance { file: "a.cad.splash".into(), source: Some(preset_script("a", "box")), name: Some("a".into()), at: Some([80.0, 80.0]) },
                Change::AddInstance { file: "b.cad.splash".into(), source: Some(preset_script("b", "cylinder")), name: Some("b".into()), at: Some([92.0, 84.0]) },
            ],
        );
        let objs: Vec<String> = ev.plate.placed_parts().map(|p| p.object.clone()).collect();
        let plan = merge_plan(&c, &ev, &objs).expect("merge plan");
        let (c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty());

        // Stitched intersection curves and parallel per-vertex outward normals are extracted.
        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1);
        assert!(!seams[0].curves.is_empty());
        assert_eq!(seams[0].curves.len(), seams[0].curve_normals.len());
        for (pts, nrms) in seams[0].curves.iter().zip(&seams[0].curve_normals) {
            assert_eq!(pts.len(), nrms.len());
            assert!(pts.len() >= 2);
            for n in nrms {
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!((len - 1.0).abs() < 1e-4, "curve normal must be unit length: {n:?}");
            }
        }

        // Equal-distance chamfer on rounded-box + cylinder succeeds up to 3.5 mm.
        let c35 = seam_bevel_edits(&c, &plan.instance, 3.5, true).expect("3.5mm chamfer");
        let (c, ev) = apply(&mut model, &mut eval, "3.5mm chamfer", &c35);
        assert!(ev.warnings.is_empty());

        // Add a paint statement onto the merged script and verify changing the seam bevel preserves it.
        let inst = c.instance(&plan.instance).unwrap();
        let painted_src = format!(
            "{}let merged_painted = m.paint(merged_done, [{{color: \"#ff3300\" region: Flood{{seed: [0mm 5mm 0mm] angle: 40°}}}}])\n",
            inst.script.source()
        );
        let updated = set_seam_source(&painted_src, 1.0, false).expect("update seam on painted source");
        assert!(updated.contains("Flood{seed: [0mm 5mm 0mm] angle: 40°}"), "paint statement preserved across seam bevel edit");
        assert!(updated.contains("// Fab merge: 1 round"));
        assert!(updated.contains("let merged_seam = param(1mm,"));

        // Verify live param preview & fit_size hint on overflowing fillet (`rbox+cyl_top`).
        let mut model2 = FabModel::new("plate");
        let mut eval2 = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Fast);
        let (c2, ev2) = apply(
            &mut model2,
            &mut eval2,
            "add box and top cylinder",
            &[
                Change::AddInstance { file: "a.cad.splash".into(), source: Some(preset_script("a", "box")), name: Some("a".into()), at: Some([80.0, 80.0]) },
                Change::AddInstance { file: "b.cad.splash".into(), source: Some(preset_script("b", "cylinder")), name: Some("b".into()), at: Some([80.0, 80.0]) },
                Change::Place { instance: "b".into(), object: "b".into(), arg: PlaceArg::Drop(false) },
                Change::Place { instance: "b".into(), object: "b".into(), arg: PlaceArg::Z(14.0) },
                Change::Place { instance: "b".into(), object: "b".into(), arg: PlaceArg::Scale([0.6, 0.6, 1.0]) },
            ],
        );
        let objs2: Vec<String> = ev2.plate.placed_parts().map(|p| p.object.clone()).collect();
        let plan2 = merge_plan(&c2, &ev2, &objs2).expect("merge plan 2");
        let (c2, _) = apply(&mut model2, &mut eval2, &plan2.summary, &plan2.changes);
        let over = seam_bevel_edits(&c2, &plan2.instance, 4.0, false).unwrap();
        let err = model2.apply(&mut eval2, "overflow", model2.head(), &over, None).unwrap_err().to_string();
        let hint = parse_fit_hint_mm(&err).expect("overflow error carries kernel fit_size hint");
        assert!((hint - 2.9).abs() < 0.2, "expected ~2.9 mm fit hint, got {hint} ({err})");
        let clamped = seam_bevel_edits(&c2, &plan2.instance, hint, false).unwrap();
        let (_, ev_ok) = apply(&mut model2, &mut eval2, "clamped fillet", &clamped);
        assert!(ev_ok.warnings.is_empty());
    }

    #[test]
    fn merge_overlapping_circle_regions_lens_and_crescent_supports_fillet_and_chamfer() {
        let (mut model, mut eval) = empty_model();
        let c1 = circle_spline("spline1", 80.0, 90.0, 25.0, 0.0);
        let c2 = circle_spline("spline2", 112.0, 90.0, 25.0, 0.0);
        let api_splines = vec![
            fab::api::SketchSpline {
                instance: "sketch1".into(),
                name: c1.name.clone(),
                points: c1.points.clone(),
                z: c1.z,
                smooth: c1.smooth,
                closed: c1.closed,
                handles: c1.handles.clone(),
                shape: c1.shape.as_deref().and_then(fab::api::SketchShape::from_text),
                text: None,
                plane: None,
                project: None,
            },
            fab::api::SketchSpline {
                instance: "sketch1".into(),
                name: c2.name.clone(),
                points: c2.points.clone(),
                z: c2.z,
                smooth: c2.smooth,
                closed: c2.closed,
                handles: c2.handles.clone(),
                shape: c2.shape.as_deref().and_then(fab::api::SketchShape::from_text),
                text: None,
                plane: None,
                project: None,
            },
        ];
        let arr = fab::tools::sketch_regions::compute_arrangement(&api_splines);
        assert_eq!(arr.clusters.len(), 1);
        let mut sorted = arr.clusters[0].regions.clone();
        assert_eq!(sorted.len(), 3, "two overlapping circles form 3 regions");
        // Sort regions left-to-right by anchor X: [0] left crescent, [1] middle lens, [2] right crescent.
        sorted.sort_by(|a, b| a.anchor[0].total_cmp(&b.anchor[0]));
        let left_crescent = &sorted[0];
        let middle_lens = &sorted[1];

        let sk = Sketch {
            splines: vec![c1, c2],
            solids: vec![
                Solid {
                    name: "extrude1".into(),
                    make: Make::ExtrudeRegion {
                        z: 0.0,
                        outer: middle_lens.outer.clone(),
                        holes: middle_lens.holes.clone(),
                        height: 35.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
                Solid {
                    name: "extrude2".into(),
                    make: Make::ExtrudeRegion {
                        z: 0.0,
                        outer: left_crescent.outer.clone(),
                        holes: left_crescent.holes.clone(),
                        height: 12.0,
                        top: 0.0,
                        bottom: 0.0,
                        top_chamfer: false,
                        bottom_chamfer: false,
                        taper: [1.0, 1.0],
                        twist: 0.0,
                    },
                },
            ],
            tail: Vec::new(),
        };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "extrude lens and crescent",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );
        assert!(ev.warnings.is_empty(), "sketch extrusions warnings: {:?}", ev.warnings);
        let to_merge = clipboard::resolve_part_ids(
            &c,
            &[
                ("sketch1".into(), "extrude1".into()),
                ("sketch1".into(), "extrude2".into()),
            ],
        );
        assert_eq!(to_merge.len(), 2);

        let plan = merge_plan(&c, &ev, &to_merge).expect("merge plan succeeds");
        let (mut c, ev) = apply(&mut model, &mut eval, &plan.summary, &plan.changes);
        assert!(ev.warnings.is_empty(), "merge warnings: {:?}", ev.warnings);
        let merged_obj = ev.plate.placed_parts().next().unwrap().object.clone();
        let vol_sharp = placed_volume(&ev, &merged_obj);
        let seams = merged_seams(Some(&c), &ev);
        assert_eq!(seams.len(), 1, "merged lens+crescent produces an interactive seam");
        assert!(!seams[0].curves.is_empty(), "seam has curves");

        // Verify both Round fillet and Chamfer stay watertight (zero warnings) and add concave
        // volume across small AND large transitions (up to ~78% of the 23 mm step height) in both
        // Exact and Fast (default app) modelling modes.
        let mut fast_eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Fast);
        for (is_chamfer, kind) in [(false, "fillet"), (true, "chamfer")] {
            let mut prev_vol = vol_sharp;
            for size in [1.0_f64, 4.0, 18.0] {
                let edits = seam_bevel_edits(&c, &plan.instance, size, is_chamfer).expect("seam edits");
                let (c_next, ev_exact) = apply(&mut model, &mut eval, &format!("{kind} {size}mm"), &edits);
                assert!(ev_exact.warnings.is_empty(), "Exact {kind} {size}mm warnings: {:?}", ev_exact.warnings);
                let vol_exact = placed_volume(&ev_exact, &merged_obj);
                assert!(
                    vol_exact > prev_vol + 5.0,
                    "Exact concave {kind} {size}mm must add material: prev={prev_vol:.2} now={vol_exact:.2}"
                );
                let ev_fast = fast_eval.evaluate(&c_next, None).expect("Fast evaluate succeeds");
                assert!(
                    ev_fast.warnings.iter().all(|w| !w.contains("is not closed")),
                    "Fast {kind} {size}mm must be watertight: {:?}",
                    ev_fast.warnings
                );
                let vol_fast = placed_volume(&ev_fast, &merged_obj);
                assert!(
                    vol_fast > prev_vol + 5.0,
                    "Fast concave {kind} {size}mm must add material: prev={prev_vol:.2} now={vol_fast:.2}"
                );
                prev_vol = vol_exact;
                c = c_next;
            }
        }
    }

    #[test]
    fn legacy_faceted_merge_upgrades_to_smooth_arcs_prunes_dead_ops_and_supports_large_transitions() {
        let legacy_src = r#"use mod.model.*
use mod.fab.*
let m = mod.model

// Fab merge: 4.2 chamfer
fn closed(s) { return for i in 0..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } } }
fn outline(s) { return if s.smooth { Path{from: s.points[0] segs: [SplineTo{points: for i in 1..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } }}]} } else { Polygon{points: s.points} } }
fn section(s) { return Section{sketch: outline(s) at: s.z} }
fn merge_op_1() {
    let unused_height = 50mm
    let unused_body = m.brep.box({size: [10mm, 10mm, 10mm]})
    let extrude3_height = 94.6mm
    let extrude3_body = m.brep.extrude({sketch: Polygon{points: [[700.409mm, 76.27mm] [696.022mm, 70.355mm] [689.996mm, 60.302mm] [684.985mm, 49.706mm] [681.036mm, 38.67mm] [678.188mm, 27.301mm] [676.468mm, 15.707mm] [675.893mm, 4mm] [676.468mm, -7.707mm] [678.188mm, -19.301mm] [681.036mm, -30.67mm] [684.985mm, -41.706mm] [689.996mm, -52.302mm] [696.022mm, -62.355mm] [700.409mm, -68.27mm] [701.099mm, -67.509mm] [707.688mm, -58.624mm] [713.375mm, -49.136mm] [718.105mm, -39.136mm] [721.831mm, -28.721mm] [724.519mm, -17.991mm] [726.142mm, -7.049mm] [726.685mm, 4mm] [726.142mm, 15.049mm] [724.519mm, 25.991mm] [721.831mm, 36.721mm] [718.105mm, 47.136mm] [713.375mm, 57.136mm] [707.688mm, 66.624mm] [701.099mm, 75.509mm]]} plane: @xz height: extrude3_height at: [0, 0mm, 0]})
    return extrude3_body
}
fn merge_op_2() {
    let dead_box = m.brep.box({size: [20mm, 20mm, 20mm]})
    let extrude4_height = 44.6mm
    let extrude4_body = m.brep.extrude({sketch: Polygon{points: [[914.765mm, 4mm] [914.19mm, 15.707mm] [912.47mm, 27.301mm] [909.622mm, 38.67mm] [905.673mm, 49.706mm] [900.662mm, 60.302mm] [894.636mm, 70.355mm] [887.654mm, 79.769mm] [879.783mm, 88.454mm] [871.098mm, 96.325mm] [861.684mm, 103.307mm] [851.631mm, 109.333mm] [841.035mm, 114.344mm] [829.999mm, 118.293mm] [818.63mm, 121.141mm] [807.036mm, 122.861mm] [795.329mm, 123.436mm] [783.622mm, 122.861mm] [772.028mm, 121.141mm] [760.659mm, 118.293mm] [749.623mm, 114.344mm] [739.027mm, 109.333mm] [728.974mm, 103.307mm] [719.56mm, 96.325mm] [710.875mm, 88.454mm] [703.004mm, 79.769mm] [700.409mm, 76.27mm] [701.099mm, 75.509mm] [707.688mm, 66.624mm] [713.375mm, 57.136mm] [718.105mm, 47.136mm] [721.831mm, 36.721mm] [724.519mm, 25.991mm] [726.142mm, 15.049mm] [726.685mm, 4mm] [726.142mm, -7.049mm] [724.519mm, -17.991mm] [721.831mm, -28.721mm] [718.105mm, -39.136mm] [713.375mm, -49.136mm] [707.688mm, -58.624mm] [701.099mm, -67.509mm] [700.409mm, -68.27mm] [703.004mm, -71.769mm] [710.875mm, -80.454mm] [719.56mm, -88.325mm] [728.974mm, -95.307mm] [739.027mm, -101.333mm] [749.623mm, -106.344mm] [760.659mm, -110.293mm] [772.028mm, -113.141mm] [783.622mm, -114.861mm] [795.329mm, -115.436mm] [807.036mm, -114.861mm] [818.63mm, -113.141mm] [829.999mm, -110.293mm] [841.035mm, -106.344mm] [851.631mm, -101.333mm] [861.684mm, -95.307mm] [871.098mm, -88.325mm] [879.783mm, -80.454mm] [887.654mm, -71.769mm] [894.636mm, -62.355mm] [900.662mm, -52.302mm] [905.673mm, -41.706mm] [909.622mm, -30.67mm] [912.47mm, -19.301mm] [914.19mm, -7.707mm]]} plane: @xz height: extrude4_height at: [0, 0mm, 0]})
    return extrude4_body
}
let op1 = m.brep.place(merge_op_1(), {at: [-795.329mm, -47.3mm, 4mm]})
let op2 = m.brep.place(merge_op_2(), {at: [-795.329mm, -47.3mm, 4mm]})
let merged_seam = param(-4.2mm, min: -47.3mm, max: 47.3mm, label: "Intersection bevel", group: "merged")
let merged_body = m.brep.union(op1, op2)
let merged_done = if merged_seam > 0 { m.brep.fillet(merged_body, merged_seam, {edges: {seam: true}}) } else { if merged_seam < 0 { m.brep.chamfer(merged_body, 0mm - merged_seam, {edges: {seam: true}}) } else { m.brep.place(merged_body, {}) } }
object(merged_done, name: "merged")
"#;
        assert!(needs_upgrade(legacy_src, 119.0), "legacy faceted merge script must be flagged for upgrade");
        let upgraded = set_seam_source_with_max(legacy_src, 35.0, false, Some(119.0)).expect("upgrade succeeds");
        assert!(!upgraded.contains("unused_body") && !upgraded.contains("dead_box"), "dead sibling solids pruned");
        assert!(upgraded.contains("ArcTo{"), "faceted circular arcs upgraded to ArcTo:\n{upgraded}");
        assert!(!upgraded.contains("Polygon{"), "no legacy Polygon or unused outline() helper left:\n{upgraded}");
        assert!(upgraded.contains("min: -119mm, max: 119mm"), "cramped param bounds expanded to match seam headroom");
        assert!(!needs_upgrade(&upgraded, 119.0), "upgraded merge script no longer needs upgrade");

        // Genuine sharp polygons must stay Polygon (never falsely turned into arcs).
        let sharp_poly_merge = r#"use mod.model.*
use mod.fab.*
let m = mod.model
// Fab merge: 0 round
fn merge_op_1() {
    let b = m.brep.extrude({sketch: Polygon{points: [[0mm, 0mm] [40mm, 0mm] [40mm, 40mm] [0mm, 40mm]]} plane: @xz height: 30mm})
    return b
}
let merged_seam = param(0mm, min: -30mm, max: 30mm, label: "Intersection bevel", group: "merged")
"#;
        assert!(upgrade_merge_source(sharp_poly_merge).is_none(), "sharp rectangle stays Polygon untouched");

        // End-to-end evaluation of the upgraded legacy merge2 at 0 mm, 35 mm fillet, and 45 mm chamfer!
        let (mut model, mut eval) = empty_model();
        let (c, ev0) = apply(
            &mut model,
            &mut eval,
            "add legacy merge2",
            &[Change::AddInstance {
                file: "merge2.cad.splash".into(),
                source: Some(legacy_src.to_string()),
                name: Some("merge2".into()),
                at: Some([175.0, 175.0]),
            }],
        );
        let seams0 = merged_seams(Some(&c), &ev0);
        assert_eq!(seams0.len(), 1);
        assert!(seams0[0].max > 100.0, "generous seam.max headroom for 240x240x95 solid: {}", seams0[0].max);
        let obj = ev0.plate.placed_parts().next().unwrap().object.clone();
        let v_small = placed_volume(&ev0, &obj);

        let fillet35 = seam_bevel_edits_with_max(&c, "merge2", 35.0, false, Some(seams0[0].max)).unwrap();
        let (c, ev_f35) = apply(&mut model, &mut eval, "seam fillet 35mm", &fillet35);
        assert!(ev_f35.warnings.is_empty(), "upgraded 35mm fillet warnings: {:?}", ev_f35.warnings);
        let v_f35 = placed_volume(&ev_f35, &obj);
        assert!(v_f35 > v_small + 25_000.0, "35mm fillet adds substantial material: v0={v_small:.0} v35={v_f35:.0}");

        let chamfer45 = seam_bevel_edits_with_max(&c, "merge2", 45.0, true, Some(seams0[0].max)).unwrap();
        let (_, ev_c45) = apply(&mut model, &mut eval, "seam chamfer 45mm", &chamfer45);
        assert!(ev_c45.warnings.is_empty(), "upgraded 45mm chamfer warnings: {:?}", ev_c45.warnings);
        let v_c45 = placed_volume(&ev_c45, &obj);
        assert!(v_c45 > v_f35 + 50_000.0, "45mm chamfer adds substantial material: vf35={v_f35:.0} vc45={v_c45:.0}");
    }

    #[test]
    fn compose_plan_supports_subtract_and_intersect_between_overlapping_objects() {
        let (mut model, mut eval) = empty_model();
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add overlapping box and cylinder",
            &[
                Change::AddInstance {
                    file: "box1.cad.splash".into(),
                    source: Some(preset_script("box1", "box")),
                    name: Some("box1".into()),
                    at: Some([175.0, 175.0]),
                },
                Change::AddInstance {
                    file: "cyl1.cad.splash".into(),
                    source: Some(preset_script("cyl1", "cylinder")),
                    name: Some("cyl1".into()),
                    at: Some([185.0, 175.0]),
                },
            ],
        );
        let v_box = placed_volume(&ev, "box1/box1");
        let v_cyl = placed_volume(&ev, "cyl1/cyl1");

        // 1. Subtract cyl1 from box1 (target = box1, tool = cyl1).
        let sub_plan = compose_plan(
            &c,
            &ev,
            fab::api::ComposeOp::Subtract,
            &["box1/box1".into(), "cyl1/cyl1".into()],
        )
        .expect("subtract compose_plan");
        let (_, ev_sub) = apply(&mut model, &mut eval, "compose subtract", &sub_plan.changes);
        assert!(ev_sub.warnings.is_empty(), "subtract warnings: {:?}", ev_sub.warnings);
        let merged_obj = format!("{}/merged_done", sub_plan.instance);
        let v_sub = placed_volume(&ev_sub, &merged_obj);
        assert!(
            v_sub > 0.0 && v_sub < v_box * 0.95,
            "subtracting overlapping cylinder removes volume from box: v_box={v_box:.0} v_sub={v_sub:.0}"
        );

        // Undo restores both separate objects cleanly.
        let (_, c_back, ev_back) = model
            .history(&mut eval, model.head(), HistoryAction::Undo, None)
            .expect("undo subtract");
        assert_eq!(ev_back.plate.placed_parts().count(), 2);

        // 2. Intersect box1 and cyl1.
        let int_plan = compose_plan(
            &c_back,
            &ev_back,
            fab::api::ComposeOp::Intersect,
            &["box1/box1".into(), "cyl1/cyl1".into()],
        )
        .expect("intersect compose_plan");
        let (_, ev_int) = apply(&mut model, &mut eval, "compose intersect", &int_plan.changes);
        assert!(ev_int.warnings.is_empty(), "intersect warnings: {:?}", ev_int.warnings);
        let int_obj = format!("{}/merged_done", int_plan.instance);
        let v_int = placed_volume(&ev_int, &int_obj);
        assert!(
            v_int > 0.0 && v_int < v_box.min(v_cyl),
            "intersection volume is positive and strictly smaller than either operand: v_int={v_int:.0} v_box={v_box:.0} v_cyl={v_cyl:.0}"
        );
    }

    #[test]
    fn surface_extrude_plan_subtracts_down_and_unions_up_on_box_face() {
        let (mut model, mut eval) = empty_model();
        // 40×40×20 mm box placed at (150, 150) sitting on Z = 0..20.
        let box_src = format!(
            "{}let box1 = m.brep.box({{size: [40mm 20mm 40mm] at: [0mm 10mm 0mm]}})\nobject(box1)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add box",
            &[Change::AddInstance {
                file: "box1.cad.splash".into(),
                source: Some(box_src),
                name: Some("box1".into()),
                at: Some([150.0, 150.0]),
            }],
        );
        // Circle of radius 8 mm drawn directly onto the box's top face (Z = 20 mm).
        let circle = SketchShape {
            kind: ShapeKind::Circle,
            center: [150.0, 150.0],
            size: [8.0, 8.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        let (pts, smooth) = circle.outline();
        let sk = Sketch {
            splines: vec![Spline {
                name: "spline1".into(),
                points: pts,
                z: 20.0,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(circle.to_text()),
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add surface circle",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );
        let v_box = placed_volume(&ev, "box1/box1");
        assert!((v_box - 32_000.0).abs() < 100.0, "box volume ≈ 32000, got {v_box:.1}");

        // 1. Extruding DOWNWARD (-10 mm) subtracts a cylindrical pocket (~2010 mm³) from the box.
        let sub_plan = surface_extrude_plan(&c, &ev, "sketch1", "spline1", "box1/box1", -10.0)
            .expect("downward surface_extrude_plan");
        let (_, ev_sub) = apply(&mut model, &mut eval, "surface subtract", &sub_plan.changes);
        assert!(ev_sub.warnings.is_empty(), "surface subtract warnings: {:?}", ev_sub.warnings);
        let sub_obj = format!("{}/merged_done", sub_plan.instance);
        let sub_part = ev_sub.plate.placed_parts().find(|p| p.object == sub_obj).unwrap();
        assert_eq!(sub_part.mesh.open_edges(), 0, "subtracted surface pocket is watertight");
        let v_sub = placed_volume(&ev_sub, &sub_obj);
        let expected_cut = std::f64::consts::PI * 64.0 * 10.0;
        assert!(
            ((v_box - v_sub) - expected_cut).abs() < 120.0,
            "downward extrude subtracted cylinder pocket: removed={:.1} expected≈{expected_cut:.1}",
            v_box - v_sub
        );

        // Undo restores original box + 2D surface circle in one step.
        let (_, c_back, ev_back) = model
            .history(&mut eval, model.head(), HistoryAction::Undo, None)
            .expect("undo surface subtract");
        assert!(c_back.instance("box1").is_some() && c_back.instance("sketch1").is_some());

        // 2. Extruding UPWARD (+10 mm) unions a cylindrical boss (+2010 mm³) onto the box.
        let uni_plan = surface_extrude_plan(&c_back, &ev_back, "sketch1", "spline1", "box1/box1", 10.0)
            .expect("upward surface_extrude_plan");
        let (_, ev_uni) = apply(&mut model, &mut eval, "surface union", &uni_plan.changes);
        assert!(ev_uni.warnings.is_empty(), "surface union warnings: {:?}", ev_uni.warnings);
        let uni_obj = format!("{}/merged_done", uni_plan.instance);
        let uni_part = ev_uni.plate.placed_parts().find(|p| p.object == uni_obj).unwrap();
        assert_eq!(uni_part.mesh.open_edges(), 0, "unioned surface boss is watertight");
        assert!((uni_part.bounds().max[2] - 30.0).abs() < 0.25, "boss reaches Z=30mm: {:?}", uni_part.bounds());
        let v_uni = placed_volume(&ev_uni, &uni_obj);
        assert!(
            ((v_uni - v_box) - expected_cut).abs() < 120.0,
            "upward extrude unioned cylinder boss: added={:.1} expected≈{expected_cut:.1}",
            v_uni - v_box
        );
    }

    #[test]
    fn surface_extrude_subtracted_hole_on_filleted_loft_picks_and_bevels_inner_bottom_edge_while_preserving_upper_seam() {
        let mut session = fab_ai::Session::new(
            Machine::dual_nozzle_350(),
            std::env::temp_dir(),
            fab_model::Modelling::Exact,
        );
        session.rebuild().expect("empty plate builds");

        // 1. Build a saucer-like tapered circular Loft with top and bottom fillets (matching the
        //    user's model: `extrude1_body` Loft -> `extrude1_up` Round -> `extrude1_done` Round).
        let base_circle = circle_spline("spline1", 175.0, 160.0, 50.0, 0.0);
        let sk_loft = Sketch {
            splines: vec![base_circle],
            solids: vec![Solid {
                name: "extrude1".into(),
                make: Make::Extrude {
                    of: "spline1".into(),
                    height: 30.0,
                    top: 3.0,
                    bottom: 3.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [0.72, 0.72],
                    twist: 0.0,
                },
            }],
            tail: Vec::new(),
        };
        let reply = session.commit(
            "add filleted loft saucer",
            sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk_loft),
        );
        assert!(reply.ok, "filleted loft build failed: {}", reply.text);

        // 2. Draw a Circle on top of the saucer (Z = 30 mm) and extrude it downward (-15 mm) to
        //    subtract a cylindrical pocket via `surface_extrude_plan`.
        let hole_circle = circle_spline("spline2", 185.0, 160.0, 12.0, 30.0);
        let sk_hole = Sketch {
            splines: vec![hole_circle],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let reply = session.commit(
            "add surface circle",
            sketch::changes("sketch2", "sketch2.cad.splash", true, false, &sk_hole),
        );
        assert!(reply.ok, "surface circle failed: {}", reply.text);

        let c0 = session.compiled.clone().expect("compiled");
        let ev0 = session.last.clone().expect("evaluated");
        let target_obj = ev0
            .plate
            .placed_parts()
            .find(|p| p.object.starts_with("sketch1/"))
            .expect("loft part present")
            .object
            .clone();
        let plan = surface_extrude_plan(&c0, &ev0, "sketch2", "spline2", &target_obj, -15.0)
            .expect("downward surface_extrude_plan succeeds");
        let reply = session.commit(&plan.summary, plan.changes);
        assert!(reply.ok, "surface subtract commit failed: {}", reply.text);
        let merged_obj = format!("{}/merged_done", plan.instance);

        // 3. Bevel the upper intersection seam (3.5 mm Round) just like the user did.
        let c1 = session.compiled.clone().expect("compiled");
        let ev1 = session.last.clone().expect("evaluated");
        assert!(ev1.warnings.is_empty(), "subtracted loft warnings: {:?}", ev1.warnings);
        let seams1 = merged_seams(Some(&c1), &ev1);
        assert_eq!(seams1.len(), 1, "upper intersection seam exposed");
        let seam_edits = seam_bevel_edits(&c1, &plan.instance, 3.5, false).expect("seam bevel edits");
        let reply = session.commit("bevel upper seam", seam_edits);
        assert!(reply.ok, "upper seam bevel failed: {}", reply.text);

        let ev_upper = session.last.clone().expect("evaluated after upper bevel");
        assert!(ev_upper.warnings.is_empty(), "upper bevel warnings: {:?}", ev_upper.warnings);
        let vol_upper = placed_volume(&ev_upper, &merged_obj);

        // 4. Inspect exact faces & edges: BOTH `op1` (filleted Loft saucer) AND `op2` (inner hole)
        //    must have writable face names and selectable sharp edges!
        let exact = session
            .eval
            .object_exact(&merged_obj)
            .expect("object_exact ok")
            .expect("merged solid is exact");
        let writable_faces: Vec<String> = exact
            .faces
            .iter()
            .filter_map(|f| {
                let mut names: Vec<_> = f.names.iter().filter(|n| {
                    exact.parts.get(&n.origin).is_some_and(|id| !id.contains('.'))
                }).collect();
                names.sort_by_key(|n| exact.order.iter().position(|k| *k == n.origin));
                names
                    .into_iter()
                    .map(|n| fab_ai::inspect::written(n, &exact.parts, &exact.sides))
                    .find(|w| !w.contains(".operand("))
            })
            .collect();
        assert!(
            writable_faces.iter().any(|n| n.starts_with("op1.")),
            "filleted Loft operand `op1` must expose writable face names: {writable_faces:?}"
        );
        assert!(
            writable_faces.iter().any(|n| n == "op2.bottom")
                && writable_faces.iter().any(|n| n == "op2.side(0)"),
            "subtracted cylinder operand `op2` must expose `op2.bottom` and `op2.side(0)`: {writable_faces:?}"
        );

        // 5. Pick the LOWER circular edge inside the subtracted hole via a real viewport ray
        //    (aimed down into the hole right at the inner floor-to-wall rim, Z = 15 mm, R = 12 mm).
        let ray_pick = |session: &mut fab_ai::Session, kind: &str, from: [f64; 3], target: [f64; 3]| {
            let d = [target[0] - from[0], target[1] - from[1], target[2] - from[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let dir = [d[0] / len, d[1] / len, d[2] / len];
            let args = makepad_model::json::obj(vec![
                (
                    "ray",
                    makepad_model::json::obj(vec![
                        ("from", makepad_model::json::Value::Arr(from.iter().map(|&x| makepad_model::json::Value::F64(x)).collect())),
                        ("dir", makepad_model::json::Value::Arr(dir.iter().map(|&x| makepad_model::json::Value::F64(x)).collect())),
                    ]),
                ),
                ("pixel", makepad_model::json::Value::Arr(vec![makepad_model::json::Value::F64(0.0), makepad_model::json::Value::F64(0.002)])),
                ("kind", makepad_model::json::s(kind)),
            ]);
            session.view_pick(fab_ai::picks::ViewPick::Select(args))
        };
        // Inner hole center is at plate (185, 160), floor at Z = 15 mm, radius = 12 mm -> rim point at (197, 160, 15).
        let reply = ray_pick(&mut session, "edge", [185.0, 160.0, 120.0], [196.6, 160.0, 15.0]);
        assert!(reply.ok, "picking inner bottom circular edge in Edge mode failed: {}", reply.text);
        assert_eq!(session.picks.list.len(), 1);
        let picked = &session.picks.list[0];
        assert_eq!(picked.kind, fab_ai::picks::Kind::Edge);
        assert_eq!(
            picked.selector.as_deref(),
            Some("m.edge(op2.bottom, op2.side(0))"),
            "inner hole rim resolves to op2.bottom × op2.side(0)"
        );
        assert!(!picked.outline.is_empty(), "picked inner hole edge has 3D outline curves");

        // Also check Feature and Body selection modes on this exact part produce non-empty 3D outlines!
        let feat_reply = ray_pick(&mut session, "feature", [185.0, 160.0, 120.0], [185.0, 160.0, 15.0]);
        assert!(feat_reply.ok, "Feature pick inside hole failed: {}", feat_reply.text);
        assert!(!session.picks.list[0].outline.is_empty(), "Feature pick has 3D edge outline");
        let body_reply = ray_pick(&mut session, "body", [185.0, 160.0, 120.0], [185.0, 160.0, 15.0]);
        assert!(body_reply.ok, "Body pick failed: {}", body_reply.text);
        assert!(!session.picks.list[0].outline.is_empty(), "Body pick has 3D edge outline");

        // Re-pick the lower circular edge inside the hole, then ROUND (fillet) it by 2.0 mm!
        let reply = ray_pick(&mut session, "edge", [185.0, 160.0, 120.0], [196.6, 160.0, 15.0]);
        assert!(reply.ok, "re-picking inner edge failed: {}", reply.text);
        let round_plan = session.round_plan(&[], false).expect("round_plan for inner bottom edge succeeds");
        let reply = session.commit("round inner hole bottom edge", round_plan.template.changes(2.0));
        assert!(reply.ok, "rounding inner bottom edge failed: {}", reply.text);

        let c_round = session.compiled.clone().expect("compiled after inner round");
        let ev_round = session.last.clone().expect("evaluated after inner round");
        assert!(ev_round.warnings.is_empty(), "inner round warnings: {:?}", ev_round.warnings);
        let part_round = ev_round.plate.placed_parts().find(|p| p.object == merged_obj).unwrap();
        assert_eq!(part_round.mesh.open_edges(), 0, "inner-filleted pocket is watertight");
        let vol_round = placed_volume(&ev_round, &merged_obj);
        assert!(
            vol_round > vol_upper + 20.0,
            "concave fillet on inner bottom edge adds material: before={vol_upper:.1} after={vol_round:.1}"
        );

        // 6. Verify upper Intersection seam STILL exists and STILL updates cleanly on top of the inner bevel!
        let seams_after = merged_seams(Some(&c_round), &ev_round);
        assert_eq!(seams_after.len(), 1, "upper intersection seam preserved after inner edge fillet");
        let upper_chamfer = seam_bevel_edits(&c_round, &plan.instance, 3.0, true).expect("seam chamfer edits");
        let reply = session.commit("switch upper seam to chamfer", upper_chamfer);
        assert!(reply.ok, "updating upper seam after inner edge fillet failed: {}", reply.text);
        assert!(
            session.last.as_ref().unwrap().warnings.is_empty(),
            "warnings after updating upper seam: {:?}",
            session.last.as_ref().unwrap().warnings
        );

        // 7. Undo back before inner round, and verify CHAMFER on the inner bottom edge also succeeds watertight!
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        let reply = ray_pick(&mut session, "edge", [185.0, 160.0, 120.0], [196.6, 160.0, 15.0]);
        assert!(reply.ok, "picking inner edge for chamfer failed: {}", reply.text);
        let chamfer_plan = session.round_plan(&[], true).expect("chamfer_plan for inner bottom edge succeeds");
        let reply = session.commit("chamfer inner hole bottom edge", chamfer_plan.template.changes(2.0));
        assert!(reply.ok, "chamfering inner bottom edge failed: {}", reply.text);
        let ev_chamfer = session.last.clone().expect("evaluated after inner chamfer");
        assert!(ev_chamfer.warnings.is_empty(), "inner chamfer warnings: {:?}", ev_chamfer.warnings);
        let part_chamfer = ev_chamfer.plate.placed_parts().find(|p| p.object == merged_obj).unwrap();
        assert_eq!(part_chamfer.mesh.open_edges(), 0, "inner-chamfered pocket is watertight");
        let vol_chamfer = placed_volume(&ev_chamfer, &merged_obj);
        assert!(
            vol_chamfer > vol_upper + 20.0,
            "concave chamfer on inner bottom edge adds material: before={vol_upper:.1} after={vol_chamfer:.1}"
        );
    }

    #[test]
    fn batch_surface_extrude_subtracts_and_unions_four_circles_atomically() {
        let mut session = fab_ai::Session::new(
            Machine::dual_nozzle_350(),
            std::env::temp_dir(),
            fab_model::Modelling::Exact,
        );
        session.rebuild().expect("empty plate builds");
        // Build a filleted tapered Loft saucer (matching the user's saucer model), top face at z = 22 mm.
        let base_circle = circle_spline("spline1", 170.0, 160.0, 48.0, 0.0);
        let sk_loft = Sketch {
            splines: vec![base_circle],
            solids: vec![Solid {
                name: "extrude1".into(),
                make: Make::Extrude {
                    of: "spline1".into(),
                    height: 22.0,
                    top: 2.5,
                    bottom: 2.5,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [0.80, 0.80],
                    twist: 0.0,
                },
            }],
            tail: Vec::new(),
        };
        let reply = session.commit(
            "add saucer",
            sketch::changes("saucer", "saucer.cad.splash", true, false, &sk_loft),
        );
        assert!(reply.ok, "saucer commit failed: {}", reply.text);
        let ev0 = session.last.clone().expect("evaluated saucer");
        let saucer_obj = ev0
            .plate
            .placed_parts()
            .find(|p| p.object.starts_with("saucer/"))
            .expect("saucer placed")
            .object
            .clone();
        let vol0 = placed_volume(&ev0, &saucer_obj);

        // Four arrayed circles on the top face (z = 22 mm) of the saucer.
        let r = 5.0_f64;
        let mut sk = fab_model::sketch::Sketch::default();
        let centers = [149.0, 163.0, 177.0, 191.0];
        for (i, &cx_mm) in centers.iter().enumerate() {
            sk.splines.push(circle_spline(&format!("hole{}", i + 1), cx_mm, 160.0, r, 22.0));
        }
        let sk_changes = fab_model::sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk);
        let reply = session.commit("draw 4 arrayed circles", sk_changes);
        assert!(reply.ok, "sketch commit failed: {}", reply.text);

        let batch: Vec<(String, String)> = (1..=4).map(|i| ("sketch1".into(), format!("hole{i}"))).collect();

        // 1. Batch-SUBTRACT all 4 circles by 10 mm down in ONE atomic merge.
        let c0 = session.compiled.clone().expect("compiled");
        let ev_sk = session.last.clone().expect("evaluated");
        let sub_plan = surface_extrude_many_plan(&c0, &ev_sk, &batch, &saucer_obj, -10.0)
            .expect("batch downward surface_extrude_many_plan succeeds");
        assert!(sub_plan.summary.contains("4 shapes"), "summary: {}", sub_plan.summary);
        let reply = session.commit(&sub_plan.summary, sub_plan.changes);
        assert!(reply.ok, "batch subtract commit failed: {}", reply.text);

        let c_sub = session.compiled.clone().expect("compiled after subtract");
        let ev_sub = session.last.clone().expect("evaluated after subtract");
        assert!(ev_sub.warnings.is_empty(), "batch subtract warnings: {:?}", ev_sub.warnings);
        assert!(c_sub.instance("sketch1").is_none(), "consumed sketch1 removed cleanly");
        let merged_obj = format!("{}/merged_done", sub_plan.instance);
        let part_sub = ev_sub.plate.placed_parts().find(|p| p.object == merged_obj).expect("merged part exists");
        assert_eq!(part_sub.mesh.open_edges(), 0, "4-hole batch subtract is watertight");
        let vol_sub = placed_volume(&ev_sub, &merged_obj);
        let expected_cut = 4.0 * std::f64::consts::PI * r * r * 10.0;
        assert!(
            ((vol0 - vol_sub) - expected_cut).abs() < 120.0,
            "volume drop matches 4 holes: dropped={:.1}, expected={expected_cut:.1}",
            vol0 - vol_sub
        );

        // Seam bevel (2.0 mm Round) bevels ALL 4 holes simultaneously!
        let seam_edits = seam_bevel_edits(&c_sub, &sub_plan.instance, 2.0, false).expect("seam bevel edits");
        let reply = session.commit("bevel 4 hole seams", seam_edits);
        assert!(reply.ok, "batch hole seam fillet failed: {}", reply.text);
        let ev_fil = session.last.clone().expect("evaluated after fillet");
        assert!(ev_fil.warnings.is_empty(), "batch seam fillet warnings: {:?}", ev_fil.warnings);
        let part_fil = ev_fil.plate.placed_parts().find(|p| p.object == merged_obj).unwrap();
        assert_eq!(part_fil.mesh.open_edges(), 0, "filleted 4-hole merge is watertight");
        let vol_fil = placed_volume(&ev_fil, &merged_obj);
        assert!(vol_fil < vol_sub - 30.0, "convex upper seam fillets remove material around all 4 holes");

        // 2. Undo back to the 4 circles (2 undos: fillet + batch subtract) and verify batch-UNION (+12 mm)!
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        let c_back = session.compiled.clone().expect("compiled after undo");
        let ev_back = session.last.clone().expect("evaluated after undo");
        let union_plan = surface_extrude_many_plan(&c_back, &ev_back, &batch, &saucer_obj, 12.0)
            .expect("batch upward surface_extrude_many_plan succeeds");
        assert!(union_plan.summary.contains("4 shapes"), "summary: {}", union_plan.summary);
        let reply = session.commit(&union_plan.summary, union_plan.changes);
        assert!(reply.ok, "batch union commit failed: {}", reply.text);

        let ev_un = session.last.clone().expect("evaluated after union");
        assert!(ev_un.warnings.is_empty(), "batch union warnings: {:?}", ev_un.warnings);
        let merged_un = format!("{}/merged_done", union_plan.instance);
        let part_un = ev_un.plate.placed_parts().find(|p| p.object == merged_un).unwrap();
        assert_eq!(part_un.mesh.open_edges(), 0, "4-boss batch union is watertight");
        let vol_un = placed_volume(&ev_un, &merged_un);
        let expected_add = 4.0 * std::f64::consts::PI * r * r * 12.0;
        assert!(
            ((vol_un - vol0) - expected_add).abs() < 140.0,
            "volume gain matches 4 bosses: gained={:.1}, expected={expected_add:.1}",
            vol_un - vol0
        );
    }

    #[test]
    fn inset_extrude_selects_cap_face_for_boss_pocket_annular_and_skips_through_hole() {
        use makepad_model::json::{self, Value};

        let mut session = fab_ai::Session::new(
            Machine::dual_nozzle_350(),
            std::env::temp_dir(),
            fab_model::Modelling::Exact,
        );
        session.rebuild().expect("empty plate builds");

        // 40×40×20 mm box placed at (150, 150) sitting on Z = 0..20.
        let box_src = format!(
            "{}let box1 = m.brep.box({{size: [40mm 20mm 40mm] at: [0mm 10mm 0mm]}})\nobject(box1)\n",
            fab_model::program::EMPTY
        );
        let reply = session.commit(
            "add box",
            vec![Change::AddInstance {
                file: "box1.cad.splash".into(),
                source: Some(box_src),
                name: Some("box1".into()),
                at: Some([150.0, 150.0]),
            }],
        );
        assert!(reply.ok, "add box failed: {}", reply.text);

        let sk_one = Sketch {
            splines: vec![circle_spline("spline1", 150.0, 150.0, 8.0, 20.0)],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        let reply = session.commit(
            "add top circle",
            sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk_one),
        );
        assert!(reply.ok, "add circle failed: {}", reply.text);

        let pick_caps = |session: &mut fab_ai::Session, caps: &[crate::CapSelectTarget]| -> (bool, Vec<fab_ai::picks::Pick>) {
            let c = session.compiled.clone().expect("compiled");
            let ev = session.last.clone().expect("evaluated");
            let mut items = Vec::new();
            for cap in caps {
                for obj_id in clipboard::resolve_part_ids(&c, std::slice::from_ref(&cap.object)) {
                    let idx = ev.plate.placed_parts().position(|p| p.object == obj_id).expect("placed part");
                    let m_from_p = crate::paint_edit::inverse(ev.placed_frame(idx).expect("frame")).expect("invert");
                    let (at_m, norm_m) = if cap.in_model_space {
                        (cap.point, cap.normal)
                    } else {
                        let p = fab_model::params::xf_point(&m_from_p, cap.point);
                        let n = fab_model::params::xf_dir(&m_from_p, cap.normal);
                        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        (p, [n[0] / l, n[1] / l, n[2] / l])
                    };
                    items.push(json::obj(vec![
                        ("solid", json::s(&obj_id)),
                        ("kind", json::s("face")),
                        ("at", Value::Arr(vec![Value::F64(at_m[0]), Value::F64(at_m[1]), Value::F64(at_m[2])])),
                        ("normal", Value::Arr(vec![Value::F64(norm_m[0]), Value::F64(norm_m[1]), Value::F64(norm_m[2])])),
                        ("max_off", Value::F64(1.0)),
                    ]));
                }
            }
            let r = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![
                ("set", Value::Arr(items)),
                ("best_effort", Value::Bool(true)),
            ])));
            (r.ok, session.picks.list.clone())
        };

        // 1. Upward union boss (+10 mm) -> cap face at plate Z = 30 mm selected.
        let c0 = session.compiled.clone().unwrap();
        let ev0 = session.last.clone().unwrap();
        let v_box = placed_volume(&ev0, "box1/box1");
        let boss_plan = surface_extrude_plan(&c0, &ev0, "sketch1", "spline1", "box1/box1", 10.0).unwrap();
        let boss_caps = crate::surface_extrude_cap_targets(
            &c0,
            &[("sketch1".into(), "spline1".into())],
            10.0,
            (boss_plan.instance.clone(), boss_plan.object_name.clone()),
        );
        assert!(session.commit("union boss", boss_plan.changes).ok);
        let (ok, picks) = pick_caps(&mut session, &boss_caps);
        assert!(ok && picks.len() == 1, "union boss selects 1 cap face: ok={ok} picks={picks:?}");
        assert_eq!(picks[0].kind, fab_ai::picks::Kind::Face);
        let ev_b = session.last.clone().unwrap();
        let b_idx = ev_b.plate.placed_parts().position(|p| p.object == picks[0].object).unwrap();
        let b_cap_plate = fab_model::params::xf_point(ev_b.placed_frame(b_idx).unwrap(), picks[0].at.unwrap().0);
        assert!((b_cap_plate[2] - 30.0).abs() < 0.2, "boss cap sits at Z=30mm, got {b_cap_plate:?}");

        // 2. Undo and extrude downward (-8 mm blind pocket) -> pocket floor cap at Z = 12 mm selected.
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        let _ = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![("clear", Value::Bool(true))])));
        let c1 = session.compiled.clone().unwrap();
        let ev1 = session.last.clone().unwrap();
        let pocket_plan = surface_extrude_plan(&c1, &ev1, "sketch1", "spline1", "box1/box1", -8.0).unwrap();
        let pocket_caps = crate::surface_extrude_cap_targets(
            &c1,
            &[("sketch1".into(), "spline1".into())],
            -8.0,
            (pocket_plan.instance.clone(), pocket_plan.object_name.clone()),
        );
        assert!(session.commit("blind pocket", pocket_plan.changes).ok);
        let (ok, picks) = pick_caps(&mut session, &pocket_caps);
        assert!(ok && picks.len() == 1, "blind pocket selects 1 floor cap face: ok={ok} picks={picks:?}");
        assert_eq!(picks[0].kind, fab_ai::picks::Kind::Face);
        let ev_p = session.last.clone().unwrap();
        let p_idx = ev_p.plate.placed_parts().position(|p| p.object == picks[0].object).unwrap();
        let p_cap_plate = fab_model::params::xf_point(ev_p.placed_frame(p_idx).unwrap(), picks[0].at.unwrap().0);
        assert!((p_cap_plate[2] - 12.0).abs() < 0.2, "pocket floor sits at Z=12mm, got {p_cap_plate:?}");

        // 3. Undo and extrude downward (-25 mm through-hole) -> NO cap exists, best_effort picks 0 cleanly.
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        let _ = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![("clear", Value::Bool(true))])));
        let c2 = session.compiled.clone().unwrap();
        let ev2 = session.last.clone().unwrap();
        let thru_plan = surface_extrude_plan(&c2, &ev2, "sketch1", "spline1", "box1/box1", -25.0).unwrap();
        let thru_caps = crate::surface_extrude_cap_targets(
            &c2,
            &[("sketch1".into(), "spline1".into())],
            -25.0,
            (thru_plan.instance.clone(), thru_plan.object_name.clone()),
        );
        assert!(session.commit("through hole", thru_plan.changes).ok);
        let (ok, picks) = pick_caps(&mut session, &thru_caps);
        assert!(ok && picks.is_empty(), "through-hole has no cap face so picks stay empty cleanly: ok={ok} picks={picks:?}");

        // 4. Undo to original box + add 2 concentric annular inset rings (r_out=16, r_in=10),
        //    extrude UP (+10 mm) -> hollow annular boss (preserving central bore) + ring cap face selected!
        assert!(session.undo_redo(HistoryAction::Undo).ok);
        let sk_ring = Sketch {
            splines: vec![
                circle_spline("spline1", 150.0, 150.0, 16.0, 20.0),
                circle_spline("spline2", 150.0, 150.0, 10.0, 20.0),
            ],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        assert!(session.commit("add annular ring", sketch::changes("sketch1", "sketch1.cad.splash", false, false, &sk_ring)).ok);
        let c3 = session.compiled.clone().unwrap();
        let ev3 = session.last.clone().unwrap();
        let ring_pair = vec![("sketch1".into(), "spline1".into()), ("sketch1".into(), "spline2".into())];
        let ring_plan = surface_extrude_many_plan(&c3, &ev3, &ring_pair, "box1/box1", 10.0)
            .expect("annular ring surface_extrude_many_plan succeeds");
        let ring_caps = crate::surface_extrude_cap_targets(
            &c3,
            &ring_pair,
            10.0,
            (ring_plan.instance.clone(), ring_plan.object_name.clone()),
        );
        assert_eq!(ring_caps.len(), 1, "annular ring produces one combined region cap target");
        assert!(session.commit("union annular ring", ring_plan.changes).ok);
        let ev_r = session.last.clone().unwrap();
        let r_obj = format!("{}/merged_done", ring_plan.instance);
        let v_ring = placed_volume(&ev_r, &r_obj);
        let expected_ring = std::f64::consts::PI * (16.0_f64 * 16.0 - 10.0 * 10.0) * 10.0;
        assert!(
            ((v_ring - v_box) - expected_ring).abs() < 150.0,
            "annular ring boss must stay hollow: added={:.1}, expected={expected_ring:.1}",
            v_ring - v_box
        );
        let (ok, picks) = pick_caps(&mut session, &ring_caps);
        assert!(ok && picks.len() == 1, "annular ring boss selects its top ring cap face: ok={ok} picks={picks:?}");
        let r_idx = ev_r.plate.placed_parts().position(|p| p.object == picks[0].object).unwrap();
        let r_cap_plate = fab_model::params::xf_point(ev_r.placed_frame(r_idx).unwrap(), picks[0].at.unwrap().0);
        assert!((r_cap_plate[2] - 30.0).abs() < 0.2, "annular cap sits at Z=30mm, got {r_cap_plate:?}");
    }

    #[test]
    fn bevel_on_filleted_boss_pocket_stays_fast() {
        let mut session = fab_ai::Session::new(
            Machine::dual_nozzle_350(),
            std::env::temp_dir(),
            fab_model::Modelling::Fast,
        );
        session.rebuild().expect("empty plate");

        // 1. Stepped filleted boss (`box1` + rounded `box2` unioned with concave base seam fillet).
        let box1 = format!(
            "{}let box1 = m.brep.box({{size: [120mm 40mm 120mm] at: [0mm 20mm 0mm]}})\nobject(box1)\n",
            fab_model::program::EMPTY
        );
        let box2 = format!(
            "{}let b2 = m.brep.box({{size: [80mm 32mm 80mm] at: [0mm 16mm 0mm]}})\nlet b2v = m.brep.fillet(b2, 6mm, {{edges: [m.edge(b2.front, b2.right) m.edge(b2.right, b2.back) m.edge(b2.back, b2.left) m.edge(b2.left, b2.front)]}})\nlet box2 = m.brep.fillet(b2v, 6mm, {{edges: {{top: true}}}})\nobject(box2)\n",
            fab_model::program::EMPTY
        );
        assert!(session.commit("box1", vec![
            Change::AddInstance { file: "box1.cad.splash".into(), source: Some(box1), name: Some("box1".into()), at: Some([150.0, 150.0]) },
            Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::At(Some([150.0, 150.0])) },
            Change::Place { instance: "box1".into(), object: "box1".into(), arg: PlaceArg::Z(0.0) },
        ]).ok);
        assert!(session.commit("box2", vec![
            Change::AddInstance { file: "box2.cad.splash".into(), source: Some(box2), name: Some("box2".into()), at: Some([150.0, 150.0]) },
            Change::Place { instance: "box2".into(), object: "box2".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "box2".into(), object: "box2".into(), arg: PlaceArg::At(Some([150.0, 150.0])) },
            Change::Place { instance: "box2".into(), object: "box2".into(), arg: PlaceArg::Z(38.0) },
        ]).ok);

        let c = session.compiled.clone().unwrap();
        let ev = session.last.clone().unwrap();
        let m1 = compose_plan(&c, &ev, fab::api::ComposeOp::Combine, &["box1/box1".into(), "box2/box2".into()]).unwrap();
        assert!(session.commit("merge1", m1.changes).ok);
        let c = session.compiled.clone().unwrap();
        let f1 = seam_bevel_edits(&c, &m1.instance, 8.0, false).unwrap();
        let r1 = session.commit("merge1 seam fillet 8mm", f1);
        assert!(r1.ok, "merge1 seam fillet failed: {}", r1.text);

        // 2. Subtract rectangular pocket into top flat face (Z = 70 mm) and apply 0.6 mm seam chamfer.
        let rect_pts = vec![[132.0, 136.0], [168.0, 136.0], [168.0, 164.0], [132.0, 164.0]];
        let sk_rect = Sketch {
            splines: vec![Spline {
                name: "spline1".into(),
                points: rect_pts,
                z: 70.0,
                smooth: false,
                closed: true,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            }],
            solids: Vec::new(),
            tail: Vec::new(),
        };
        assert!(session.commit("add rect", sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk_rect)).ok);
        let c = session.compiled.clone().unwrap();
        let ev = session.last.clone().unwrap();
        let m1_obj = ev.plate.placed_parts().find(|p| p.object.starts_with(&format!("{}/", m1.instance))).unwrap().object.clone();
        let m2 = surface_extrude_plan(&c, &ev, "sketch1", "spline1", &m1_obj, -18.0).unwrap();
        assert!(session.commit("merge2 pocket", m2.changes).ok);

        let c = session.compiled.clone().unwrap();
        let ch06 = seam_bevel_edits(&c, &m2.instance, 0.6, true).unwrap();
        assert!(session.commit("merge2 seam chamfer 0.6", ch06).ok);

        // 3. Stack 4 individual vertical pocket corner fillets and verify edge picking, planning,
        //    previewing, committing, and downstream seam-chamfer probes all succeed cleanly.
        use makepad_model::json::{self, Value};
        let corners = [
            [168.0, 164.0, 61.0],
            [132.0, 164.0, 61.0],
            [132.0, 136.0, 61.0],
            [168.0, 136.0, 61.0],
        ];
        for (idx, c_pt) in corners.into_iter().enumerate() {
            let ev_cur = session.last.clone().unwrap();
            let cur_obj = ev_cur.plate.placed_parts().find(|p| p.object.starts_with(&format!("{}/", m2.instance))).unwrap().object.clone();
            let cur_idx = ev_cur.plate.placed_parts().position(|p| p.object == cur_obj).unwrap();
            let cur_inv = crate::paint_edit::inverse(ev_cur.placed_frame(cur_idx).unwrap()).unwrap();
            let edge_pt_m = fab_model::params::xf_point(&cur_inv, c_pt);
            let pick_r = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![(
                "set",
                Value::Arr(vec![json::obj(vec![
                    ("solid", json::s(&cur_obj)),
                    ("kind", json::s("edge")),
                    ("at", Value::Arr(vec![Value::F64(edge_pt_m[0]), Value::F64(edge_pt_m[1]), Value::F64(edge_pt_m[2])])),
                ])]),
            )])));
            assert!(pick_r.ok && !session.picks.list.is_empty(), "corner {idx} pick failed: {}", pick_r.text);
            let pid = session.picks.list[0].id.clone();
            let plan = session.round_plan(&[pid], false).expect("corner round_plan");
            let pv = session.preview_changes(&plan.template.changes(3.0), None);
            assert!(pv.is_ok(), "corner {idx} preview failed: {:?}", pv.err());
            let cr = session.commit(&format!("corner {idx}"), plan.template.changes(3.0));
            assert!(cr.ok, "corner {idx} commit failed: {}", cr.text);
        }

        // 4. Seam chamfer re-probe with all 4 downstream corner fillets stacked must rebuild cleanly.
        let c = session.compiled.clone().unwrap();
        let edits_2 = seam_bevel_edits(&c, &m2.instance, 2.0, true).unwrap();
        assert!(
            session.model.probe_instance_brep(&edits_2, &m2.instance, fab_model::Modelling::Fast, None).is_ok(),
            "2mm seam chamfer probe must succeed with 4 stacked corner fillets"
        );
        let edits_15 = seam_bevel_edits(&c, &m2.instance, 15.0, true).unwrap();
        assert!(
            session.model.probe_instance_brep(&edits_15, &m2.instance, fab_model::Modelling::Fast, None).is_err(),
            "oversized 15mm seam chamfer probe must refuse cleanly"
        );
    }

    #[test]
    fn merged_boss_with_base_seam_and_top_fillet_allows_vertical_corner_fillets() {
        let mut session = fab_ai::Session::new(
            Machine::dual_nozzle_350(),
            std::env::temp_dir(),
            fab_model::Modelling::Fast,
        );
        session.rebuild().expect("empty plate");
        let base_src = format!(
            "{}let base = m.brep.box({{size: [200mm 30mm 140mm] at: [0mm 15mm 0mm]}})\nobject(base)\n",
            fab_model::program::EMPTY
        );
        let boss_src = format!(
            "{}let boss = m.brep.box({{size: [80mm 35mm 50mm] at: [0mm 47.5mm 0mm]}})\nobject(boss)\n",
            fab_model::program::EMPTY
        );
        assert!(session.commit("add base", vec![
            Change::AddInstance { file: "base.cad.splash".into(), source: Some(base_src), name: Some("base".into()), at: Some([150.0, 150.0]) },
            Change::Place { instance: "base".into(), object: "base".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "base".into(), object: "base".into(), arg: PlaceArg::At(Some([150.0, 150.0])) },
            Change::Place { instance: "base".into(), object: "base".into(), arg: PlaceArg::Z(0.0) },
        ]).ok);
        assert!(session.commit("add boss", vec![
            Change::AddInstance { file: "boss.cad.splash".into(), source: Some(boss_src), name: Some("boss".into()), at: Some([150.0, 150.0]) },
            Change::Place { instance: "boss".into(), object: "boss".into(), arg: PlaceArg::Drop(false) },
            Change::Place { instance: "boss".into(), object: "boss".into(), arg: PlaceArg::At(Some([150.0, 150.0])) },
            Change::Place { instance: "boss".into(), object: "boss".into(), arg: PlaceArg::Z(0.0) },
        ]).ok);

        // 1. Merge base + boss and apply 8 mm concave base seam fillet.
        let c = session.compiled.clone().unwrap();
        let ev = session.last.clone().unwrap();
        let m = compose_plan(&c, &ev, fab::api::ComposeOp::Combine, &["base/base".into(), "boss/boss".into()]).expect("compose_plan");
        assert!(session.commit("merge boss", m.changes).ok);
        let c = session.compiled.clone().unwrap();
        let seam8 = seam_bevel_edits(&c, &m.instance, 8.0, false).expect("8mm seam fillet");
        assert!(session.commit("seam 8mm", seam8).ok);

        // 2. Fillet all 4 top edges of the boss with 5 mm.
        use makepad_model::json::{self, Value};
        let pick_edge = |session: &mut fab_ai::Session, pt_plate: [f64; 3]| -> String {
            let ev_cur = session.last.clone().unwrap();
            let obj = ev_cur.plate.placed_parts().find(|p| p.object.starts_with(&format!("{}/", m.instance))).unwrap().object.clone();
            let idx = ev_cur.plate.placed_parts().position(|p| p.object == obj).unwrap();
            let inv = crate::paint_edit::inverse(ev_cur.placed_frame(idx).unwrap()).unwrap();
            let pt_m = fab_model::params::xf_point(&inv, pt_plate);
            let r = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![(
                "set",
                Value::Arr(vec![json::obj(vec![
                    ("solid", json::s(&obj)),
                    ("kind", json::s("edge")),
                    ("at", Value::Arr(vec![Value::F64(pt_m[0]), Value::F64(pt_m[1]), Value::F64(pt_m[2])])),
                ])]),
            )])));
            assert!(r.ok && !session.picks.list.is_empty(), "pick failed at {pt_plate:?}: {}", r.text);
            session.picks.list[0].id.clone()
        };
        let top_pts = [
            [150.0, 125.0, 65.0],
            [150.0, 175.0, 65.0],
            [110.0, 150.0, 65.0],
            [190.0, 150.0, 65.0],
        ];
        let mut top_ids = Vec::new();
        {
            let ev_cur = session.last.clone().unwrap();
            let obj = ev_cur.plate.placed_parts().find(|p| p.object.starts_with(&format!("{}/", m.instance))).unwrap().object.clone();
            let idx = ev_cur.plate.placed_parts().position(|p| p.object == obj).unwrap();
            let inv = crate::paint_edit::inverse(ev_cur.placed_frame(idx).unwrap()).unwrap();
            let items: Vec<Value> = top_pts.into_iter().map(|pt_plate| {
                let pt_m = fab_model::params::xf_point(&inv, pt_plate);
                json::obj(vec![
                    ("solid", json::s(&obj)),
                    ("kind", json::s("edge")),
                    ("at", Value::Arr(vec![Value::F64(pt_m[0]), Value::F64(pt_m[1]), Value::F64(pt_m[2])])),
                ])
            }).collect();
            let r = session.view_pick(fab_ai::picks::ViewPick::Select(json::obj(vec![("set", Value::Arr(items))])));
            assert!(r.ok && session.picks.list.len() == 4, "pick top 4 edges failed: {}", r.text);
            top_ids.extend(session.picks.list.iter().map(|p| p.id.clone()));
        }
        let top_plan = session.round_plan(&top_ids, false).expect("top round_plan");
        let r_top = session.commit("top fillet 5mm", top_plan.template.changes(5.0));
        assert!(r_top.ok, "top fillet 5mm failed: {}", r_top.text);

        // 3. Pick and fillet two vertical boss corner edge chains (vertical edge + top mitre arc).
        for (idx, corner_pt) in [[110.0, 125.0, 49.0], [190.0, 125.0, 49.0]].into_iter().enumerate() {
            let pid = pick_edge(&mut session, corner_pt);
            let plan = session.round_plan(&[pid], false).expect("vertical corner round_plan");
            let pv = session.preview_changes(&plan.template.changes(3.0), None);
            assert!(pv.is_ok(), "vertical corner {idx} preview failed: {:?}", pv.err());
            let cr = session.commit(&format!("vertical corner {idx}"), plan.template.changes(3.0));
            assert!(cr.ok, "vertical corner {idx} commit failed: {}", cr.text);
        }

        // 4. Re-adjusting the base seam fillet radius (8 mm -> 5 mm) still rebuilds cleanly.
        let c = session.compiled.clone().unwrap();
        let seam5 = seam_bevel_edits(&c, &m.instance, 5.0, false).expect("5mm seam fillet");
        let r5 = session.commit("seam 5mm", seam5);
        assert!(r5.ok, "resizing base seam with stacked vertical corner fillets failed: {}", r5.text);
    }
}
