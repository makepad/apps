//! fab.verify and `fab.apply {verify: true}`: one pass over a build at the mesh stage (no slice)
//! that lists what blocks it, and the difference between two such passes, so an edit answers what
//! it fixed, what it broke and what is left in the same turn.
//!
//! Every point is in the model frame (Y up, mm). A point measured on one part's plate mesh goes
//! back through that part's own placement ([`plate_to_model`]); a point between two parts stays
//! in the placed frame [`crate::spatial`] writes.

use crate::out::{arr, flag, int, line, mm3, name, obj, s, S};
use crate::spatial::{PairClearance, PairState};
use crate::summary::{BlockerItem, BlockerSeverity};
use fab_model::eval::{Engine, Evaluated};
use fab_model::program::Compiled;
use makepad_csg_math::dvec3;
use makepad_csg_mesh::{validate_mesh_with, DefectKind, MeshReport, TriMesh, ValidateOptions};
use makepad_model::json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Parts whose surfaces are nearer than this (mm) touch: the pair is neither an overlap nor a gap.
pub const TOUCH_TOL_MM: f64 = 0.05;
/// The pairs one pass reads, deepest overlap first.
const MAX_PAIRS: usize = 64;
/// A blocker's detail is cut to this many characters where it is made, so one never fills a reply.
const DETAIL_CHARS: usize = 160;

/// Stable fingerprint for tracking an issue across consecutive edits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IssueKey {
    pub code: &'static str,
    pub part: String,
    /// Quantized to a 1 mm grid, so a small parametric tweak keeps the same hotspot. None for an
    /// issue its code and part already name (a pair of parts, a sketch, an expect).
    pub cell_mm: Option<[i32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VerifyThresholds {
    pub min_wall_mm: f64,
    pub min_clearance_mm: f64,
    pub max_overhang_deg: f64,
    pub require_watertight: bool,
    /// Off: an under-constrained sketch warns. On: it is an error, and a redundant one warns.
    pub require_well_constrained: bool,
    pub check_self_intersections: bool,
}

impl Default for VerifyThresholds {
    fn default() -> Self {
        Self { min_wall_mm: 0.8, min_clearance_mm: 0.25, max_overhang_deg: 55.0, require_watertight: true, require_well_constrained: false, check_self_intersections: true }
    }
}

impl VerifyThresholds {
    /// The thresholds a call gives, the rest at their defaults.
    pub fn from_args(args: &Value) -> Result<Self, String> {
        let mut t = Self::default();
        for (key, slot, max) in [("min_wall_mm", &mut t.min_wall_mm, 100.0), ("min_clearance_mm", &mut t.min_clearance_mm, 100.0), ("max_overhang_deg", &mut t.max_overhang_deg, 90.0)] {
            if let Some(v) = number_arg(args, key)? {
                if !(0.0..=max).contains(&v) {
                    return Err(format!("'{key}' must be between 0 and {max}"));
                }
                *slot = v;
            }
        }
        for (key, slot) in [("require_watertight", &mut t.require_watertight), ("require_well_constrained", &mut t.require_well_constrained), ("check_self_intersections", &mut t.check_self_intersections)] {
            if let Some(v) = args.get(key).and_then(Value::as_bool) {
                *slot = v;
            }
        }
        Ok(t)
    }
}

/// A number argument: absent or null is None.
pub(crate) fn number_arg(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::F64(f)) if f.is_finite() => Ok(Some(*f)),
        Some(Value::Int(i)) => Ok(Some(*i as f64)),
        Some(_) => Err(format!("'{key}' must be a number")),
    }
}

#[derive(Clone, Debug, Default)]
pub struct VerifyReport {
    pub pass: bool,
    pub error_count: usize,
    pub warning_count: usize,
    /// Errors first, each kind in the order it was found.
    pub issues: Vec<(IssueKey, BlockerItem)>,
}

impl VerifyReport {
    /// Nothing built yet: nothing blocks it.
    pub fn empty() -> Self {
        Self { pass: true, ..Self::default() }
    }
}

#[derive(Clone, Debug)]
pub struct VerifyDelta {
    pub pass: bool,
    pub resolved: Vec<BlockerItem>,
    pub introduced: Vec<BlockerItem>,
    pub remaining_errors: usize,
    pub remaining_warnings: usize,
    pub remaining_top: Vec<BlockerItem>,
}

/// What one printed part's mesh says, read once for the verify pass and the summary's card.
#[derive(Clone, Debug)]
pub(crate) struct PartFacts {
    pub name: String,
    pub engine: &'static str,
    /// The model box of [`fab_model::eval::ObjectInfo::bounds`].
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// A field part no mesh was built for: its mesh says nothing, its field holds its volume.
    pub unmeshed_field: bool,
    pub volume_mm3: Option<f64>,
    pub surface_area_mm2: f64,
    pub watertight: bool,
    pub euler: i64,
    pub shells: usize,
    pub min_wall_mm: Option<f64>,
    pub min_wall_at_mm: Option<[f64; 3]>,
    /// The area (mm²) leaning past the overhang threshold, bed facets left out.
    pub overhang_steep_mm2: f64,
    pub overhang_max_deg: f64,
    pub overhang_at_mm: Option<[f64; 3]>,
    pub bed_contact_mm2: f64,
    pub fits_bed: bool,
}

/// One verify pass with what it read on the way: the summary shows the same facts and pairs.
pub(crate) struct Analysis {
    pub report: VerifyReport,
    pub parts: Vec<PartFacts>,
    /// The pairs within the pass's gap, deepest overlap first.
    pub pairs: Vec<PairClearance>,
}

/// A point of part `m`'s plate mesh (printer frame, Z up, mm, as laid out) in that part's model
/// frame. None where the placement cannot be inverted.
pub fn plate_to_model(m: &[[f64; 4]; 3], p: [f64; 3]) -> Option<[f64; 3]> {
    let a = |r: usize, c: usize| m[r][c];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let d = [p[0] - m[0][3], p[1] - m[1][3], p[2] - m[2][3]];
    let out: [f64; 3] = std::array::from_fn(|r| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        (0..3).map(|c| {
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            (a(c1, r1) * a(c2, r2) - a(c1, r2) * a(c2, r1)) / det * d[c]
        }).sum()
    });
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn clip(text: &str) -> String {
    if text.chars().count() <= DETAIL_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(DETAIL_CHARS - 1).collect();
    out.push('…');
    out
}

fn cell(p: [f64; 3]) -> [i32; 3] {
    p.map(|v| v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32)
}

fn point_words(p: [f64; 3]) -> String {
    format!("[{:.1}, {:.1}, {:.1}]mm", p[0], p[1], p[2])
}

/// The part's mesh with vertices at one position made one, as the plate's own topology check
/// reads it: a seam's doubled vertices are no open edge.
fn welded(mesh: &fab_plate::PartMesh) -> TriMesh {
    let mut ids: HashMap<[u64; 3], u32> = HashMap::with_capacity(mesh.positions.len());
    let mut tri = TriMesh::new();
    let map: Vec<u32> = mesh.positions.iter().map(|p| {
        let key = p.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        *ids.entry(key).or_insert_with(|| {
            tri.vertices.push(dvec3(p[0], p[1], p[2]));
            (tri.vertices.len() - 1) as u32
        })
    }).collect();
    tri.triangles = mesh.triangles.iter().filter(|t| t.iter().all(|&v| (v as usize) < map.len())).map(|t| t.map(|v| map[v as usize])).collect();
    tri
}

/// One pass over the facets: the steepest overhang (degrees from vertical, 90 a ceiling), where,
/// the area past `limit`, and the area lying on the bed.
fn lean(mesh: &fab_plate::PartMesh, limit: f64) -> (f64, Option<[f64; 3]>, f64, f64) {
    let slack = fab_plate::machine::EDGE_SLACK;
    let (mut max_deg, mut at, mut steep, mut bed) = (0.0f64, None, 0.0, 0.0);
    for t in &mesh.triangles {
        let Some([a, b, c]) = (t.iter().all(|&v| (v as usize) < mesh.positions.len())).then(|| t.map(|v| mesh.positions[v as usize])) else { continue };
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(len > 0.0) || !len.is_finite() {
            continue;
        }
        let nz = n[2] / len;
        if nz >= 0.0 {
            continue;
        }
        let area = len * 0.5;
        if [a, b, c].iter().all(|p| p[2].abs() <= slack) {
            if nz < -0.99 {
                bed += area;
            }
            continue;
        }
        let deg = (-nz).clamp(-1.0, 1.0).asin().to_degrees();
        if deg > limit {
            steep += area;
        }
        if deg > max_deg {
            max_deg = deg;
            at = Some(std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0));
        }
    }
    (max_deg, at, steep, bed)
}

fn facts(ev: &Evaluated, i: usize, limit: f64, self_intersections: bool) -> (PartFacts, Option<MeshReport>) {
    let part = &ev.plate.parts[i];
    let to_model = |p: [f64; 3]| ev.model_to_plate.get(i).and_then(|m| plate_to_model(m, p));
    let field = ev.fields.get(i).and_then(Option::as_ref);
    let unmeshed_field = part.mesh.triangles.is_empty() && field.is_some();
    let engine = match ev.engine(i) {
        Engine::Mesh => "mesh",
        Engine::Exact => "exact",
        Engine::Field => "field",
    };
    let stats = ev.printability.objects.iter().find(|o| o.object == part.object);
    let report = (!part.mesh.triangles.is_empty()).then(|| validate_mesh_with(&welded(&part.mesh), ValidateOptions { check_self_intersections: self_intersections, max_witnesses: 4, ..Default::default() }));
    let (overhang_max_deg, overhang_at, overhang_steep_mm2, bed_contact_mm2) = lean(&part.mesh, limit);
    let volume_mm3 = match (&report, field) {
        (None, Some(f)) => f.volume.as_ref().and_then(|v| v.known()),
        (Some(r), _) => Some(r.volume),
        (None, None) => None,
    };
    let facts = PartFacts {
        name: part.object.clone(),
        engine,
        bounds: ev.objects.iter().find(|o| o.name == part.object).and_then(|o| o.bounds),
        unmeshed_field,
        volume_mm3,
        surface_area_mm2: report.as_ref().map_or(0.0, |r| r.surface_area),
        watertight: report.as_ref().map_or(unmeshed_field, |r| r.is_watertight),
        euler: report.as_ref().map_or(2, |r| r.euler),
        shells: report.as_ref().map_or(1, |r| r.pieces),
        min_wall_mm: stats.and_then(|s| s.min_wall_mm),
        min_wall_at_mm: stats.and_then(|s| s.min_wall_at).and_then(to_model),
        overhang_steep_mm2,
        overhang_max_deg,
        overhang_at_mm: overhang_at.and_then(to_model),
        bed_contact_mm2,
        fits_bed: ev.reports.iter().find(|r| r.part == i).is_none_or(|r| !r.blocking()),
    };
    (facts, report)
}

/// The printability kinds another source of this pass already answers, one source per defect.
const ANSWERED_HERE: &[&str] = &["overlap", "thin_feature", "thin_wall", "open_edges", "nonmanifold_edges", "nonmanifold_vertices", "flipped_normals", "overhang"];

/// The verify pass, reading pairs out to `gap_mm` (at least the clearance threshold).
pub(crate) fn analyse(compiled: &Compiled, ev: &Evaluated, t: &VerifyThresholds, gap_mm: f64) -> Analysis {
    use BlockerSeverity::{Error, Warning};
    let mut issues: Vec<(IssueKey, BlockerItem)> = Vec::new();
    let mut push = |severity, code: &'static str, key_part: String, cell_mm: Option<[i32; 3]>, part: Option<String>, detail: String, at_mm: Option<[f64; 3]>, fix: String| {
        issues.push((IssueKey { code, part: key_part, cell_mm }, BlockerItem { severity, code, part, detail: clip(&detail), at_mm, fix_hint: clip(&fix) }));
    };

    // the person's numbers
    for j in &ev.expects {
        let key = format!("{}/{}", j.instance, j.expect.name);
        match j.verdict() {
            fab_model::expect::Verdict::Pass => {}
            fab_model::expect::Verdict::Fail => push(Error, "expect_failed", key, None, Some(j.instance.clone()), j.says(), None, "change the model until it holds; change the m.expect only when the person asks".into()),
            fab_model::expect::Verdict::NotChecked(why) => push(Warning, "expect_not_checked", key, None, Some(j.instance.clone()), format!("m.expect \"{}\" was not checked: {why}", j.expect.name), None, "name a solid the build has, so the check can read it".into()),
        }
    }

    // constrained sketches, each script once
    let mut seen = BTreeSet::new();
    for inst in compiled.instances.iter().filter(|i| seen.insert(i.script.file.clone())) {
        use makepad_csg_cad::constrain::ConstraintStatus::*;
        for d in &inst.script.program.sketches {
            let key = format!("{}/{}", inst.script.file, d.name);
            let free = || d.under_constrained_points.iter().take(4).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
            match d.status {
                WellConstrained => {}
                OverConstrainedConflicting { conflicting_groups } => push(Error, "sketch_conflict", key, None, Some(inst.script.file.clone()),
                    format!("sketch {}: {conflicting_groups} group{} of constraints contradict each other", d.name, if conflicting_groups == 1 { "" } else { "s" }), None,
                    format!("fab.sketch_check {{name: \"{}\"}} lists each group's labels: drop or change one constraint of each", d.name)),
                UnderConstrained { dof } => push(if t.require_well_constrained { Error } else { Warning }, "sketch_under_constrained", key, None, Some(inst.script.file.clone()),
                    format!("sketch {}: {dof} degree{} of freedom left (free: {})", d.name, if dof == 1 { "" } else { "s" }, free()), None,
                    "fix a point or add a dimension for each free point (fab.sketch_check lists them with their axes)".into()),
                OverConstrainedRedundant { redundant, .. } if t.require_well_constrained => push(Warning, "sketch_redundant", key, None, Some(inst.script.file.clone()),
                    format!("sketch {}: {redundant} redundant constraint{}", d.name, if redundant == 1 { "" } else { "s" }), None,
                    "remove the redundant constraints (fab.sketch_check lists them)".into()),
                OverConstrainedRedundant { .. } => {}
            }
        }
    }

    // each printed part's own mesh
    let mut parts = Vec::with_capacity(ev.plate.parts.len());
    for i in 0..ev.plate.parts.len() {
        let (f, report) = facts(ev, i, t.max_overhang_deg, t.check_self_intersections);
        let to_model = |p: [f64; 3]| ev.model_to_plate.get(i).and_then(|m| plate_to_model(m, p));
        if let Some(r) = &report {
            let witness = |kinds: &[DefectKind]| r.witnesses.iter().find(|w| kinds.contains(&w.kind)).and_then(|w| to_model([w.at.x, w.at.y, w.at.z]));
            let mut topology = |severity, code: &'static str, at: Option<[f64; 3]>, detail: String, fix: &str| {
                push(severity, code, f.name.clone(), None, Some(f.name.clone()), detail, at, fix.into());
            };
            if t.require_watertight && r.boundary_edges > 0 {
                topology(Error, "open_mesh", witness(&[DefectKind::BoundaryEdge]), format!("{}: {} open edge{}, the mesh is not closed", f.name, r.boundary_edges, if r.boundary_edges == 1 { "" } else { "s" }), "close the surface: union the open pieces into a solid, or fab.make_printable");
            }
            let pinched = r.non_manifold_edges + r.non_manifold_vertices;
            if pinched > 0 {
                topology(Error, "non_manifold", witness(&[DefectKind::NonManifoldEdge, DefectKind::NonManifoldVertex]), format!("{}: {} edge{} shared by more than two faces, {} pinched vert{}", f.name, r.non_manifold_edges, if r.non_manifold_edges == 1 { "" } else { "s" }, r.non_manifold_vertices, if r.non_manifold_vertices == 1 { "ex" } else { "ices" }), "overlap the bodies that meet in an edge or a point by 0.1mm before the union");
            }
            let inverted = r.shells.iter().any(|s| s.is_closed && !s.outward_oriented);
            if t.require_watertight && (r.flipped_edges > 0 || inverted) {
                topology(Error, "flipped_normals", witness(&[DefectKind::FlippedEdge, DefectKind::InvertedShell]), if r.flipped_edges > 0 { format!("{}: {} edges where the faces are wound against each other", f.name, r.flipped_edges) } else { format!("{}: a shell faces inside out", f.name) }, "rebuild the body from solids, or fab.make_printable");
            }
            if r.self_intersections > 0 {
                topology(Error, "self_intersection", witness(&[DefectKind::SelfIntersection]), format!("{}: {} pair{} of faces cut through each other", f.name, r.self_intersections, if r.self_intersections == 1 { "" } else { "s" }), "union the crossing bodies into one solid");
            }
        }
        if let Some(wall) = f.min_wall_mm.filter(|w| *w < t.min_wall_mm) {
            let critical = ev.printability.thickness_config.critical_mm.min(t.min_wall_mm);
            let at_words = f.min_wall_at_mm.map(|p| format!(" at {}", point_words(p))).unwrap_or_default();
            push(if wall < critical { Error } else { Warning }, "thin_wall", f.name.clone(), f.min_wall_at_mm.map(cell), Some(f.name.clone()),
                format!("{}: wall {wall:.2}mm thick, under {:.2}mm", f.name, t.min_wall_mm), f.min_wall_at_mm,
                format!("widen wall from {wall:.2}mm to >={:.2}mm{at_words}", t.min_wall_mm));
        }
        if f.overhang_max_deg > t.max_overhang_deg {
            push(Warning, "steep_overhang", f.name.clone(), None, Some(f.name.clone()),
                format!("{}: overhang {:.0}° from vertical, over {:.0}° ({:.1}mm² past it)", f.name, f.overhang_max_deg, t.max_overhang_deg, f.overhang_steep_mm2), f.overhang_at_mm,
                "chamfer or slope the underside, turn the part (fab.lay_flat), or plan supports".into());
        }
        parts.push(f);
    }

    // pairs of parts
    let gap = gap_mm.max(t.min_clearance_mm).max(0.0);
    let pairs = crate::spatial::clearance_matrix(ev, gap, TOUCH_TOL_MM, MAX_PAIRS);
    for p in &pairs {
        let key = format!("{}|{}", p.part_a, p.part_b);
        match p.state {
            PairState::Overlap => push(Error, "overlap", key, None, Some(p.part_a.clone()),
                format!("{} and {} overlap by {:.2}mm", p.part_a, p.part_b, -p.gap_mm), Some(p.at_model_mm),
                format!("move them {:.2}mm apart or more, or union them if they are one body", -p.gap_mm + t.min_clearance_mm)),
            PairState::Clear if p.gap_mm < t.min_clearance_mm => push(Warning, "tight_clearance", key, None, Some(p.part_a.clone()),
                format!("{} and {} are {:.2}mm apart, under {:.2}mm", p.part_a, p.part_b, p.gap_mm, t.min_clearance_mm), Some(p.at_model_mm),
                format!("widen the gap from {:.2}mm to >={:.2}mm at {}", p.gap_mm, t.min_clearance_mm, point_words(p.at_model_mm))),
            _ => {}
        }
    }

    // the plate's own checks no source above answers: the bed, the reach, floating islands; and
    // the overlaps of field parts no mesh was built for, which the pair search cannot read
    let unmeshed: HashSet<&str> = parts.iter().filter(|f| f.unmeshed_field).map(|f| f.name.as_str()).collect();
    for i in &ev.printability.issues {
        let severity = match i.severity {
            fab_printability::Severity::Error => Error,
            fab_printability::Severity::Warning => Warning,
            fab_printability::Severity::Info => continue,
        };
        let of_field = i.kind == "overlap" && unmeshed.iter().any(|n| i.object.as_deref() == Some(*n) || i.message.contains(*n));
        if ANSWERED_HERE.contains(&i.kind) && !of_field {
            continue;
        }
        let index = i.object.as_deref().and_then(|o| ev.plate.parts.iter().position(|p| p.object == o));
        let at = index.and_then(|k| ev.model_to_plate.get(k)).and_then(|m| plate_to_model(m, i.at_mm));
        push(severity, i.kind, i.object.clone().unwrap_or_default(), at.map(cell), i.object.clone(), i.message.clone(), at, i.hint.clone());
    }

    issues.sort_by_key(|(_, b)| b.severity);
    let error_count = issues.iter().filter(|(_, b)| b.severity == Error).count();
    let report = VerifyReport { pass: error_count == 0, error_count, warning_count: issues.len() - error_count, issues };
    Analysis { report, parts, pairs }
}

/// What blocks this build, at the mesh stage: the person's `m.expect`s, the constrained sketches,
/// each part's mesh and thinnest wall and steepest overhang, the gaps between parts, and the
/// plate's own checks, each defect from one source.
pub fn run_verify(compiled: &Compiled, ev: &Evaluated, thresholds: &VerifyThresholds) -> VerifyReport {
    analyse(compiled, ev, thresholds, thresholds.min_clearance_mm).report
}

/// What changed between two passes: the issues gone, the issues new, and what is left with its
/// first `max_items`.
pub fn diff_verify(before: &VerifyReport, after: &VerifyReport, max_items: usize) -> VerifyDelta {
    let was: HashSet<&IssueKey> = before.issues.iter().map(|(k, _)| k).collect();
    let is: HashSet<&IssueKey> = after.issues.iter().map(|(k, _)| k).collect();
    VerifyDelta {
        pass: after.pass,
        resolved: before.issues.iter().filter(|(k, _)| !is.contains(k)).map(|(_, b)| b.clone()).collect(),
        introduced: after.issues.iter().filter(|(k, _)| !was.contains(k)).map(|(_, b)| b.clone()).collect(),
        remaining_errors: after.error_count,
        remaining_warnings: after.warning_count,
        remaining_top: after.issues.iter().take(max_items).map(|(_, b)| b.clone()).collect(),
    }
}

fn blocker_value(b: &BlockerItem) -> S {
    let mut fields = vec![("severity", name(b.severity.name())), ("code", name(b.code))];
    if let Some(part) = &b.part {
        fields.push(("part", s(part)));
    }
    fields.push(("detail", s(&b.detail)));
    if let Some(at) = b.at_mm {
        fields.push(("at", mm3(at)));
    }
    fields.push(("fix", s(&b.fix_hint)));
    line(obj(fields))
}

/// The lists a delta answers with are short: the counts say the rest.
const DELTA_ITEMS: usize = 8;

fn listed(items: &[BlockerItem], max: usize, fields: &mut Vec<(&'static str, S)>, key: &'static str, more: &'static str) {
    fields.push((key, arr(items.iter().take(max).map(blocker_value))));
    if items.len() > max {
        fields.push((more, int(items.len() - max)));
    }
}

/// fab.verify's answer: its check, the counts and the first `max_items` issues, errors first.
pub fn verify_value(report: &VerifyReport, max_items: usize) -> S {
    let mut fields = crate::checks::Check::of(report.pass).fields();
    fields.extend([("pass", flag(report.pass)), ("errors", int(report.error_count)), ("warnings", int(report.warning_count))]);
    fields.push(("issues", arr(report.issues.iter().take(max_items).map(|(_, b)| blocker_value(b)))));
    if report.issues.len() > max_items {
        fields.push(("more", int(report.issues.len() - max_items)));
    }
    obj(fields)
}

/// The `verify` field of an edit's answer.
pub fn delta_value(delta: &VerifyDelta) -> S {
    let mut fields = vec![("pass", flag(delta.pass))];
    listed(&delta.resolved, DELTA_ITEMS, &mut fields, "resolved", "resolved_more");
    listed(&delta.introduced, DELTA_ITEMS, &mut fields, "introduced", "introduced_more");
    fields.extend([("remaining_errors", int(delta.remaining_errors)), ("remaining_warnings", int(delta.remaining_warnings))]);
    listed(&delta.remaining_top, usize::MAX, &mut fields, "remaining_top", "remaining_more");
    obj(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FabModel, Machine, Session};

    const PRELUDE: &str = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n";

    fn args(text: &str) -> Value {
        makepad_model::json::parse(text.as_bytes()).unwrap()
    }

    fn session(project: &str, scripts: &[(&str, String)]) -> Session {
        let mut s = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        s.model = FabModel::load("Verify", project, scripts.iter().map(|(f, t)| (f.to_string(), t.clone())).collect()).unwrap();
        s.rebuild().unwrap();
        s
    }

    fn report(s: &Session, t: &VerifyThresholds) -> VerifyReport {
        run_verify(s.compiled.as_ref().unwrap(), s.last.as_ref().unwrap(), t)
    }

    fn codes(items: &[BlockerItem]) -> Vec<&'static str> {
        items.iter().map(|b| b.code).collect()
    }

    /// The `verify` field of an apply's answer, as text.
    fn apply(s: &mut Session, id: &str, script: &str, edits: &str, more: &str) -> String {
        let quoted = |t: &str| Value::Str(t.into()).to_json();
        let body = format!("{{\"request_id\":{},\"expected\":{},\"script\":{},\"edits\":{},\"verify\":true{more}}}", quoted(id), quoted(&s.model.head().text()), quoted(script), quoted(edits));
        let r = s.call("apply", &args(&body), None);
        assert!(r.ok, "{}", r.text);
        let at = r.text.find("\n    verify:").unwrap_or_else(|| panic!("the edit answers its verify: {}", r.text));
        assert!(r.text.find("\n    built:").is_some_and(|b| b < at) || more.contains("dry_run"), "built still leads: {}", r.text);
        r.text[at..].to_string()
    }

    #[test]
    fn verify_delta_tracks_resolved_and_introduced_blockers() {
        // a block with a 0.35 mm fin on it, and a second block 3 mm into the first
        let fin = format!("{PRELUDE}let base = m.box({{size: [10mm 10mm 10mm] at: [0, 5mm, 0]}})\nlet fin = m.box({{size: [0.35mm 8mm 6mm] at: [0, 13.9mm, 0]}})\nlet body = m.union(base, fin)\nobject(body)\n");
        let block = format!("{PRELUDE}let block = m.box({{size: [10mm 10mm 10mm] at: [7mm, 5mm, 0]}})\nobject(block)\n");
        let project = "use mod.fab.*\nscript(\"fin.cad.splash\", name: \"one\")\nscript(\"block.cad.splash\", name: \"two\")\nplace(\"one\", at: [100mm 100mm])\nplace(\"two\", at: [100mm 100mm])\n";
        let mut s = session(project, &[("fin.cad.splash", fin), ("block.cad.splash", block)]);
        let t = VerifyThresholds::default();
        let first = report(&s, &t);
        let errors: Vec<_> = first.issues.iter().filter(|(_, b)| b.severity == BlockerSeverity::Error).map(|(_, b)| b.code).collect();
        assert!(!first.pass && first.error_count == 2, "the thin fin and the overlap: {:?}", first.issues);
        assert!(errors.contains(&"thin_wall") && errors.contains(&"overlap"), "{errors:?}");

        // the same pass through the tool, kept for the edit that follows
        let r = s.call("verify", &args("{}"), None);
        let flat = r.text.replace(char::is_whitespace, "");
        assert!(r.ok && flat.starts_with("{check:@fail") && flat.contains("errors:2") && flat.contains("code:@thin_wall") && flat.contains("code:@overlap"), "{}", r.text);
        assert!(s.last_verify.as_ref().is_some_and(|(head, kept, _)| *head == s.model.head().text() && *kept == t), "fab.verify keeps its report for the next edit");

        // a dry run answers the delta and keeps nothing
        let head = s.model.head().text();
        let dry = apply(&mut s, "dry", "fin.cad.splash", "set(fin.size, [1.2mm 8mm 6mm])", ",\"dry_run\":true");
        assert!(dry.contains("remaining_errors: 1") && dry.contains("@thin_wall"), "{dry}");
        assert!(s.model.head().text() == head && s.last_verify.as_ref().is_some_and(|(h, _, r)| *h == head && r.error_count == 2), "a dry run leaves the kept report alone");

        // widen the fin: the thin wall is resolved, nothing is introduced, the overlap is left
        let before = first;
        let text = apply(&mut s, "widen", "fin.cad.splash", "set(fin.size, [1.2mm 8mm 6mm])", "");
        let after = report(&s, &t);
        let delta = diff_verify(&before, &after, 5);
        assert!(codes(&delta.resolved).contains(&"thin_wall") && delta.introduced.is_empty(), "{delta:?}");
        assert!(!delta.pass && delta.remaining_errors == 1 && codes(&delta.remaining_top).contains(&"overlap"), "{delta:?}");
        let flat = text.replace(char::is_whitespace, "");
        assert!(flat.contains("pass:false") && flat.contains("introduced:[]") && flat.contains("remaining_errors:1"), "{text}");
        let resolved = &flat[flat.find("resolved:").unwrap()..flat.find("introduced:").unwrap()];
        assert!(resolved.contains("code:@thin_wall") && !resolved.contains("@overlap"), "{text}");
        assert!(s.last_verify.as_ref().is_some_and(|(h, _, r)| *h == s.model.head().text() && r.error_count == 1), "the edit keeps its own report");

        // move the second block 0.5 mm clear: the overlap is resolved and the plate passes
        let before = after;
        let text = apply(&mut s, "apart", "block.cad.splash", "set(block.at, [10.5mm, 5mm, 0])", "");
        let after = report(&s, &t);
        let delta = diff_verify(&before, &after, 5);
        assert!(delta.pass && codes(&delta.resolved).contains(&"overlap") && delta.remaining_errors == 0 && delta.introduced.is_empty(), "{delta:?}");
        let flat = text.replace(char::is_whitespace, "");
        assert!(flat.contains("pass:true") && flat.contains("remaining_errors:0") && flat.contains("code:@overlap"), "{text}");
    }

    #[test]
    fn verify_detects_tight_clearance_below_threshold() {
        // two blocks 0.10 mm apart along model X: faces at x = 5 and x = 5.1
        let block = |x: &str| format!("{PRELUDE}let block = m.box({{size: [10mm 10mm 10mm] at: [{x}, 5mm, 0]}})\nobject(block)\n");
        let project = "use mod.fab.*\nscript(\"a.cad.splash\", name: \"a\")\nscript(\"b.cad.splash\", name: \"b\")\nplace(\"a\", at: [100mm 100mm])\nplace(\"b\", at: [100mm 100mm])\n";
        let s = session(project, &[("a.cad.splash", block("0")), ("b.cad.splash", block("10.1mm"))]);
        let t = VerifyThresholds { min_clearance_mm: 0.25, ..VerifyThresholds::default() };
        let r = report(&s, &t);
        assert!(r.pass && r.error_count == 0, "a tight gap warns, it does not fail: {:?}", r.issues);
        let tight: Vec<_> = r.issues.iter().filter(|(_, b)| b.code == "tight_clearance").collect();
        assert_eq!(tight.len(), 1, "{:?}", r.issues);
        let (key, b) = tight[0];
        assert!(b.severity == BlockerSeverity::Warning && key.part == "a/block|b/block" && b.detail.contains("0.10mm"), "{b:?}");
        // the midpoint of the two nearest surface points, exactly as the pair search places it
        let pair = &crate::spatial::clearance_matrix(s.last.as_ref().unwrap(), 0.25, TOUCH_TOL_MM, 8)[0];
        assert!((pair.gap_mm - 0.1).abs() < 1e-9, "{pair:?}");
        let mid: [f64; 3] = std::array::from_fn(|k| (pair.point_a_mm[k] + pair.point_b_mm[k]) * 0.5);
        let at = b.at_mm.unwrap();
        assert!((0..3).all(|k| (at[k] - mid[k]).abs() < 1e-9), "{at:?} is the midpoint {mid:?}");
        let gap_axis = (0..3).max_by(|&i, &j| (pair.point_a_mm[i] - pair.point_b_mm[i]).abs().total_cmp(&(pair.point_a_mm[j] - pair.point_b_mm[j]).abs())).unwrap();
        assert!(gap_axis == 0 && ((pair.point_a_mm[0] - at[0]).abs() - 0.05).abs() < 1e-9, "the gap lies along model X, the point halfway: {pair:?}");
        // a wider threshold's gap is no issue, and a custom wall threshold is its own report
        assert!(report(&s, &VerifyThresholds { min_clearance_mm: 0.05, ..t.clone() }).issues.iter().all(|(_, b)| b.code != "tight_clearance"));
        let mut s = s;
        let r = s.call("verify", &args(r#"{"min_clearance_mm":0.25,"max_items":1}"#), None);
        assert!(r.ok && r.text.contains("@pass") && r.text.contains("@tight_clearance"), "{}", r.text);
        assert!(s.call("verify", &args(r#"{"min_wall_mm":-1}"#), None).text.contains("'min_wall_mm'"));
    }

    #[test]
    fn verify_plate_points_invert_the_placement() {
        let m = [[0.0, 0.0, 2.0, 175.0], [-2.0, 0.0, 0.0, 160.0], [0.0, 2.0, 0.0, -3.0]];
        let p = [10.0, 20.0, 30.0];
        let placed: [f64; 3] = std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]);
        let back = plate_to_model(&m, placed).unwrap();
        assert!((0..3).all(|k| (back[k] - p[k]).abs() < 1e-9), "{back:?}");
        assert!(plate_to_model(&[[1.0, 0.0, 0.0, 0.0], [2.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], p).is_none(), "a flat map has no inverse");
    }
}
