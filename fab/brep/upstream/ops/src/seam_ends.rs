//! Where the faces beside a seam run on past its ends: a floor's cut edge going on beyond the
//! foot of a wall that stands inside it. Read from a record, on its own edge and face order.

use std::collections::BTreeSet;

use cad_geom::plane_geom::PlaneGeom;
use cad_geom::vec_geom::Vec3Geom;
use solidcore_record::brep::Brep;
use solidcore_record::{Plane, Vec3};

use crate::eval_curve::ExactCurve;

/// How far back past the square plane an edge must leave a seam's end to run on along the seam:
/// the cosine of its angle to the seam, below which the two are square to each other.
const RUNS_BACK: f64 = -1e-6;

/// A face that runs on past an end of a seam.
#[derive(Clone, Debug)]
pub struct RunsOn {
    /// The face's index in the record.
    pub face: usize,
    /// The plane through the seam's end, square to the seam there.
    pub square: Plane,
}

/// The unit direction of the seam of two surfaces at a point where their normals are `a` and
/// `b`, either way along it; `None` where they touch (or a normal has no length).
pub fn seam_direction(a: Vec3, b: Vec3) -> Option<Vec3> {
    a.cross(b).normalized()
}

/// Whether the seam of a surface with normal `across` runs straight on from a face with normal
/// `from` into one with normal `into`, at a point of the edge between them: its directions in the
/// two ([`seam_direction`]) are within `angle` (radians) of each other. False where it has none.
pub fn seam_runs_straight_on(across: Vec3, from: Vec3, into: Vec3, angle: f64) -> bool {
    match (seam_direction(across, from), seam_direction(across, into)) {
        (Some(a), Some(b)) => {
            cad_geom::vector::angle_between(a.into(), b.into(), 0.0).is_some_and(|x| x <= angle)
        }
        _ => false,
    }
}

/// Whether `point` lies behind the plane through `foot` square to `normal`: on the inner side of
/// a face whose outward normal at `foot` that is. A point of the plane does not.
pub fn lies_behind(point: Vec3, foot: Vec3, normal: Vec3) -> bool {
    (point - foot).dot(normal) < 0.0
}

/// The unit direction in which edge `e` leaves its vertex `v`; `None` where the edge has no
/// curve to read or no length there.
fn leaving(r: &Brep, e: usize, v: u32) -> Option<Vec3> {
    let edge = r.edges.get(e)?;
    let c = ExactCurve::read(edge.parameters()).ok()?;
    let [t0, t1] = edge.interval;
    let (t, sign) = if edge.vertices[0] == v {
        (t0, 1.0)
    } else {
        (t1, -1.0)
    };
    let d = c.derivative(t)?;
    (Vec3::new(d[0], d[1], d[2]) * sign).normalized()
}

/// Every place where a face beside one of the edges `seams` runs on past the seam's end. A
/// seam's end is a vertex only one seam edge has; the face runs on past it where its other edge
/// at that vertex is free (no face across it) and leaves the vertex back past the plane square
/// to the seam. A closed seam edge has no end.
pub fn faces_running_on(r: &Brep, seams: &BTreeSet<usize>) -> Vec<RunsOn> {
    let mut found = Vec::new();
    for &e in seams {
        let Some(edge) = r.edges.get(e) else { continue };
        if edge.vertices[0] == edge.vertices[1] {
            continue;
        }
        for v in edge.vertices {
            let at_v = seams
                .iter()
                .filter(|&&s| r.edges.get(s).is_some_and(|x| x.vertices.contains(&v)))
                .count();
            if at_v != 1 {
                continue;
            }
            let (Some(along), Some(p)) = (leaving(r, e, v), r.vertices.get(v as usize)) else {
                continue;
            };
            let end = Vec3::new(p.point[0], p.point[1], p.point[2]);
            for f in edge.uses.iter().map(|u| u.face) {
                let runs_on = r.edges.iter().enumerate().any(|(g, x)| {
                    g != e
                        && x.vertices.contains(&v)
                        && matches!(x.uses.as_slice(), [u] if u.face == f)
                        && leaving(r, g, v).is_some_and(|d| d.dot(along) < RUNS_BACK)
                });
                if !runs_on {
                    continue;
                }
                if let Some(square) = Plane::from_normal(end, along) {
                    found.push(RunsOn {
                        face: f as usize,
                        square,
                    });
                }
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "seam_ends_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
