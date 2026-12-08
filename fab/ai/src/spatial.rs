//! Surface clearances and estimated interpenetration of parts as placed on a plate.

use fab_model::eval::Evaluated;
use fab_plate::{Bounds, Part, Plate};
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, mesh_min_distance, TriMesh};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairState {
    Overlap,
    Touch,
    Clear,
}

/// Part A relative to part B in the shared Y-up model frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpatialRelation {
    Inside,
    Encloses,
    Overlaps,
    Above,
    Below,
    LeftOf,
    RightOf,
    InFrontOf,
    Behind,
}

#[derive(Clone, Debug)]
pub struct PairClearance {
    pub part_a: String,
    pub part_b: String,
    pub state: PairState,
    /// Positive separation, zero at contact, or negative estimated penetration (mm).
    pub gap_mm: f64,
    /// Midpoint of the two surface witnesses in model coordinates (mm).
    pub at_model_mm: [f64; 3],
    pub point_a_mm: [f64; 3],
    pub point_b_mm: [f64; 3],
    pub relation: SpatialRelation,
}

fn vector([x, y, z]: [f64; 3]) -> Vec3d { dvec3(x, y, z) }

// Both points are already placed. Rotate the shared frame about X, keeping
// the relative translations and rotations of all the parts.
fn model(p: Vec3d) -> [f64; 3] { [p.x, p.z, -p.y] }

struct Placed<'a> {
    part: &'a Part,
    bounds: Bounds,
    tree: OnceCell<Bvh>,
}

impl Placed<'_> {
    fn tree(&self) -> &Bvh {
        self.tree.get_or_init(|| Bvh::build(&TriMesh {
            vertices: self.part.mesh.positions.iter().copied().map(vector).collect(),
            triangles: self.part.mesh.triangles.clone(),
            ..TriMesh::new()
        }))
    }

    fn surface_vertex(&self) -> Vec3d {
        vector(self.part.mesh.positions[self.part.mesh.triangles[0][0] as usize])
    }
}

fn relation(a: Bounds, b: Bounds, state: PairState) -> SpatialRelation {
    use SpatialRelation::*;
    let inside = |a: Bounds, b: Bounds| (0..3).all(|k| a.min[k] > b.min[k] && a.max[k] < b.max[k]);
    if inside(a, b) { return Inside; }
    if inside(b, a) { return Encloses; }
    if state == PairState::Overlap { return Overlaps; }
    let d = vector(model(vector(a.center()) - vector(b.center())));
    let axis = d.dominant_axis();
    match (axis, d.component(axis) >= 0.0) {
        (0, true) => RightOf,
        (0, false) => LeftOf,
        (1, true) => Above,
        (1, false) => Below,
        (_, true) => InFrontOf,
        (_, false) => Behind,
    }
}

fn penetration(a: &Placed<'_>, b: &Placed<'_>, meet: Bounds) -> f64 {
    if (0..3).any(|k| meet.max[k] <= meet.min[k]) { return 0.0; }
    let mut depth = 0.0f64;
    for (part, other) in [(a, b), (b, a)] {
        let inside_box = |p: &&[f64; 3]| (0..3).all(|k| p[k] >= meet.min[k] && p[k] <= meet.max[k]);
        for &p in part.part.mesh.positions.iter().filter(inside_box).take(128) {
            depth = depth.max(-other.tree().signed_distance(vector(p)));
        }
    }
    // Crossing bars can share volume without either bar having a vertex here.
    // Sample both solids at the same interior points, including the box centre.
    let lo = vector(meet.min);
    let size = vector(meet.size());
    for x in [0.25, 0.5, 0.75] {
        for y in [0.25, 0.5, 0.75] {
            for z in [0.25, 0.5, 0.75] {
                let p = lo + dvec3(size.x * x, size.y * y, size.z * z);
                depth = depth.max((-a.tree().signed_distance(p)).min(-b.tree().signed_distance(p)));
            }
        }
    }
    depth
}

fn pair_clearance(a: &Placed<'_>, b: &Placed<'_>, max_gap: f64, touch: f64) -> Option<PairClearance> {
    let meet = Bounds {
        min: std::array::from_fn(|k| a.bounds.min[k].max(b.bounds.min[k])),
        max: std::array::from_fn(|k| a.bounds.max[k].min(b.bounds.max[k])),
    };
    let lower = (vector(meet.min) - vector(meet.max)).max(Vec3d::ZERO);
    if lower.length_sq() > max_gap * max_gap { return None; }
    let (ba, bb) = (a.tree(), b.tree());
    let mut nearest = mesh_min_distance(ba, bb, max_gap);
    let mut nested = None;
    if !meet.is_empty() && !nearest.is_some_and(|d| d.intersecting) {
        if bb.inside(a.surface_vertex()) {
            nested = Some(SpatialRelation::Inside);
        } else if ba.inside(b.surface_vertex()) {
            nested = Some(SpatialRelation::Encloses);
        }
        if nested.is_some() && nearest.is_none() {
            nearest = mesh_min_distance(ba, bb, f64::INFINITY);
        }
    }
    let d = nearest?;
    let (state, gap_mm) = if nested.is_some() {
        (PairState::Overlap, -d.distance)
    } else if d.intersecting {
        let depth = penetration(a, b, meet);
        if depth > touch { (PairState::Overlap, -depth) } else { (PairState::Touch, 0.0) }
    } else if d.distance <= touch {
        (PairState::Touch, 0.0)
    } else {
        (PairState::Clear, d.distance)
    };
    Some(PairClearance {
        part_a: a.part.object.clone(),
        part_b: b.part.object.clone(),
        state,
        gap_mm,
        at_model_mm: model(d.point_a.lerp(d.point_b, 0.5)),
        point_a_mm: model(d.point_a),
        point_b_mm: model(d.point_b),
        relation: nested.unwrap_or_else(|| relation(a.bounds, b.bounds, state)),
    })
}

/// Nearby printed pairs, deepest overlap first, omitting intentionally joined bodies.
pub fn clearance_matrix(ev: &Evaluated, max_gap_mm: f64, touch_tol_mm: f64, max_pairs: usize) -> Vec<PairClearance> {
    clearance_matrix_plate(&ev.plate, max_gap_mm, touch_tol_mm, max_pairs, false)
}

/// Surface clearances on a placed plate. Only printed, meshed parts participate.
/// Apply the result count after ordering so the deepest overlaps always survive.
pub fn clearance_matrix_plate(
    plate: &Plate, max_gap_mm: f64, touch_tol_mm: f64, max_pairs: usize, include_same_object: bool,
) -> Vec<PairClearance> {
    let mut pairs = Vec::new();
    if max_pairs == 0 || max_gap_mm < 0.0 { return pairs; }
    let parts: Vec<_> = plate.parts.iter().filter(|p| !p.mesh.triangles.is_empty())
        .map(|part| Placed { part, bounds: part.bounds(), tree: OnceCell::new() }).collect();
    for (i, a) in parts.iter().enumerate() {
        for b in &parts[i + 1..] {
            if !include_same_object && ((a.part.body_of.is_some() && a.part.body_of == b.part.body_of)
                || a.part.fused.contains(&b.part.object) || b.part.fused.contains(&a.part.object)) {
                continue;
            }
            if let Some(pair) = pair_clearance(a, b, max_gap_mm, touch_tol_mm) { pairs.push(pair); }
        }
    }
    pairs.sort_by(|a, b| a.gap_mm.total_cmp(&b.gap_mm));
    pairs.truncate(max_pairs);
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_plate::PartMesh;

    fn block(id: &str, min: [f64; 3], max: [f64; 3]) -> Part {
        let cube = makepad_csg_mesh::make_unit_cube();
        let positions = cube.vertices.iter().map(|p| std::array::from_fn(|k| {
            if p.component(k) < 0.0 { min[k] } else { max[k] }
        })).collect();
        Part { object: id.into(), mesh: PartMesh { positions, triangles: cube.triangles }, ..Part::default() }
    }

    #[test]
    fn nested_solid_classified_as_inside_overlap() {
        let mut plate = Plate {
            parts: vec![block("insert", [7.5; 3], [12.5; 3]), block("host", [0.0; 3], [20.0; 3])],
            ..Plate::default()
        };
        let query = |plate: &Plate| clearance_matrix_plate(plate, 5.0, 0.05, 1, false).pop().unwrap();
        let p = query(&plate);
        assert_eq!((p.state, p.relation, p.gap_mm), (PairState::Overlap, SpatialRelation::Inside, -7.5));
        assert_eq!(vector(p.point_a_mm).distance(vector(p.point_b_mm)), 7.5);
        plate.parts.reverse();
        assert_eq!(query(&plate).relation, SpatialRelation::Encloses);

        // The same insert in a closed cavity has an enclosing box, but no material overlap.
        let cavity = block("void", [2.0; 3], [18.0; 3]);
        let shell = &mut plate.parts[0].mesh;
        let offset = shell.positions.len() as u32;
        shell.positions.extend(cavity.mesh.positions);
        shell.triangles.extend(cavity.mesh.triangles.into_iter().map(|[a, b, c]| [a + offset, c + offset, b + offset]));
        assert!(clearance_matrix_plate(&plate, 5.0, 0.05, 1, false).is_empty());
        let p = clearance_matrix_plate(&plate, 6.0, 0.05, 1, false).pop().unwrap();
        assert_eq!((p.state, p.gap_mm), (PairState::Clear, 5.5));
    }

    #[test]
    fn clearance_matrix_sorts_overlaps_then_tight_gaps() {
        let mut plate = Plate { parts: vec![
            block("A", [0.0, 1.0, 1.0], [4.0, 3.0, 3.0]),
            block("B", [3.0, -1.0, -1.0], [15.8, 5.0, 5.0]),
            block("C", [16.0, 1.0, 1.0], [20.0, 3.0, 3.0]),
        ], ..Plate::default() };
        let pairs = clearance_matrix_plate(&plate, 5.0, 0.05, usize::MAX, false);
        assert_eq!(pairs.len(), 2, "the 12 mm gap is out of range");
        let (p, q) = (&pairs[0], &pairs[1]);
        assert_eq!((p.part_a.as_str(), p.part_b.as_str(), p.state, p.gap_mm), ("A", "B", PairState::Overlap, -1.0));
        assert_eq!((q.part_a.as_str(), q.part_b.as_str(), q.state, q.relation), ("B", "C", PairState::Clear, SpatialRelation::LeftOf));
        assert!((q.gap_mm - 0.2).abs() < 1e-12);
        plate.parts.reverse();
        assert_eq!(clearance_matrix_plate(&plate, 5.0, 0.05, 1, false)[0].gap_mm, -1.0);
    }

    #[test]
    fn crossing_bars_touch_tolerance_and_placed_witnesses() {
        let mut plate = Plate { parts: vec![
            block("x", [-12.0, -1.0, 4.0], [12.0, 1.0, 6.0]),
            block("y", [-1.0, -12.0, 4.0], [1.0, 12.0, 6.0]),
        ], ..Plate::default() };
        let query = |plate: &Plate, include| clearance_matrix_plate(plate, 5.0, 0.05, 1, include);
        let p = &query(&plate, false)[0];
        assert_eq!((p.state, p.relation), (PairState::Overlap, SpatialRelation::Overlaps));
        assert!(p.gap_mm < -0.05, "both bars cover the centre, with no vertex inside the other");
        plate.parts[1].fused.push("x".into());
        assert!(query(&plate, false).is_empty());
        plate.parts[1].fused.clear();
        for p in &mut plate.parts { p.body_of = Some("bars".into()); }
        assert!(query(&plate, false).is_empty());
        plate.parts[0].mesh.translate([0.0, 0.0, 2.0]);
        assert_eq!(query(&plate, true)[0].state, PairState::Touch, "exact face contact");
        plate.parts[0].mesh.translate([0.0, 0.0, 0.03]);
        let p = &query(&plate, true)[0];
        assert_eq!((p.state, p.gap_mm, p.relation), (PairState::Touch, 0.0, SpatialRelation::Above));
        assert!((p.point_a_mm[1] - 6.03).abs() < 1e-12 && (p.point_b_mm[1] - 6.0).abs() < 1e-12);
        plate.parts[0] = block("in front", [-1.0, -15.0, 4.0], [1.0, -13.0, 6.0]);
        let p = &query(&plate, false)[0];
        assert_eq!((p.relation, p.point_a_mm[2], p.point_b_mm[2], p.at_model_mm[2]), (SpatialRelation::InFrontOf, 13.0, 12.0, 12.5));
    }
}
