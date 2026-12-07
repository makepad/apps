//! Source faces cut into triangles over their own corners: a flat polygon with holes, as an
//! interchange file gives a face, by ear clipping.
//!
//! Unlike mesh reconstruction's cap triangulation, which refuses crossing constraints, this one
//! is tolerant: damaged files have faces whose rings touch or cross themselves, and those are
//! still cut into triangles that hang together along every edge. It adds no corners, and a
//! corner on a straight run may be left out (see [`triangulate`]).

use super::geometry::signed_area;
use crate::math::det;
use crate::Vec3;

type P2 = [f64; 2];

/// Twice the signed area of the triangle `a`, `b`, `c`: positive when it turns left.
fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// The squared distance between two points.
fn far2(a: P2, b: P2) -> f64 {
    (b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])
}

/// Each side of a closed ring of point indices, as the indices of its ends.
fn sides(ids: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    ids.iter().copied().zip(ids.iter().copied().cycle().skip(1))
}

/// Triangulate a polygon with holes by ear clipping. Returns the points (the outer ring, then
/// each hole of three points or more, as given) and triangles over them, counter-clockwise.
///
/// What is left when three corners are in a line is no triangle: the one that lies between the
/// other two meets its neighbours part way along their edge, as any vertex on a straight run
/// that was clipped away does, and is joined to them where meshes are joined.
pub fn triangulate(outer: &[P2], holes: &[Vec<P2>]) -> (Vec<P2>, Vec<[u32; 3]>) {
    let mut points: Vec<P2> = outer.to_vec();
    let mut ring: Vec<usize> = (0..outer.len()).collect();
    if signed_area(outer) < 0.0 {
        ring.reverse();
    }
    // Holes run clockwise and join the outer ring through a bridge each.
    let mut loops: Vec<Vec<usize>> = Vec::new();
    for hole in holes.iter().filter(|h| h.len() >= 3) {
        let base = points.len();
        points.extend_from_slice(hole);
        let mut ids: Vec<usize> = (base..base + hole.len()).collect();
        if signed_area(hole) > 0.0 {
            ids.reverse();
        }
        loops.push(ids);
    }
    let at = |i: usize| points.get(i).copied().unwrap_or([f64::NAN; 2]);
    let corner = |ids: &[usize], k: usize| ids.get(k).map_or([f64::NAN; 2], |&i| at(i));
    let reach = |ids: &Vec<usize>| ids.iter().map(|&i| at(i)[0]).fold(f64::MIN, f64::max);
    loops.sort_by(|a, b| reach(b).total_cmp(&reach(a)));
    for next in 0..loops.len() {
        let Some(hole) = loops.get(next) else {
            break;
        };
        let lead = (0..hole.len())
            .max_by(|&a, &b| corner(hole, a)[0].total_cmp(&corner(hole, b)[0]))
            .unwrap_or(0);
        let from = corner(hole, lead);
        // The nearest ring vertex the bridge reaches without crossing an edge.
        let mut order: Vec<usize> = (0..ring.len()).collect();
        let far = |i: usize| far2(from, corner(&ring, i));
        order.sort_by(|&a, &b| far(a).total_cmp(&far(b)));
        let blocked = |to: P2| {
            let crosses =
                |ids: &[usize]| sides(ids).any(|(p, q)| segments_cross(from, to, at(p), at(q)));
            // A bridge through a vertex runs along the ring there.
            let length2 = far2(from, to);
            let through = |ids: &[usize]| {
                ids.iter().any(|&k| {
                    let p = at(k);
                    let along =
                        (p[0] - from[0]) * (to[0] - from[0]) + (p[1] - from[1]) * (to[1] - from[1]);
                    p != from
                        && p != to
                        && along > 0.0
                        && along < length2
                        && turn(from, to, p).abs() <= 1e-9 * length2
                })
            };
            crosses(&ring)
                || through(&ring)
                || loops
                    .get(next..)
                    .unwrap_or(&[])
                    .iter()
                    .any(|other| crosses(other) || through(other))
        };
        // A vertex the ring passes twice (where an earlier bridge left it) is reached from the
        // side the hole lies on: within the corner the ring turns there.
        let faces = |i: usize| {
            let n = ring.len();
            let before = corner(&ring, if i == 0 { n - 1 } else { i - 1 });
            let here = corner(&ring, i);
            let after = corner(&ring, if i + 1 == n { 0 } else { i + 1 });
            if turn(before, here, after) > 0.0 {
                turn(here, from, after) <= 0.0 && turn(here, before, from) <= 0.0
            } else {
                turn(here, from, before) > 0.0 || turn(here, after, from) > 0.0
            }
        };
        let gate = order
            .iter()
            .copied()
            .find(|&i| faces(i) && !blocked(corner(&ring, i)))
            .or_else(|| order.iter().copied().find(|&i| !blocked(corner(&ring, i))))
            .unwrap_or(0);
        let mut joined = ring.get(..=gate).unwrap_or(&[]).to_vec();
        joined.extend(
            hole.get(lead..)
                .unwrap_or(&[])
                .iter()
                .chain(hole.get(..=lead).unwrap_or(&[])),
        );
        joined.extend(ring.get(gate..).unwrap_or(&[]));
        ring = joined;
    }

    // Corners are told from straight runs in numbers near the polygon's own size: a polygon far
    // from the origin would lose them in the noise of large coordinates.
    let low = points
        .iter()
        .fold([f64::MAX; 2], |low, p| [low[0].min(p[0]), low[1].min(p[1])]);
    let high = points.iter().fold([f64::MIN; 2], |high, p| {
        [high[0].max(p[0]), high[1].max(p[1])]
    });
    let near: Vec<P2> = points
        .iter()
        .map(|p| [p[0] - low[0], p[1] - low[1]])
        .collect();
    let spot = |i: usize| near.get(i).copied().unwrap_or([f64::NAN; 2]);
    let size = (high[0] - low[0]).max(high[1] - low[1]).max(0.0);
    // How far a vertex stands off the line through its neighbours before it is a corner (a
    // tenth of a micrometre, a tenth of what points are told apart by: files have faces that are
    // slivers of no width, all their points in a line but for the last digits), and how much of
    // a triangle's doubled area is noise.
    let (off, noise) = ((1e-9 * size).max(1e-4), (1e-12 * size * size).max(1e-14));
    let mut triangles = Vec::new();
    while ring.len() > 3 {
        let n = ring.len();
        let id = |i: usize| ring.get(i).copied().unwrap_or(usize::MAX);
        let before = |i: usize| if i == 0 { n - 1 } else { i - 1 };
        let after = |i: usize| if i + 1 == n { 0 } else { i + 1 };
        let corner = |i: usize| (spot(id(before(i))), spot(id(i)), spot(id(after(i))));
        // How far the vertex stands to the left of the line through its neighbours.
        let lean = |i: usize| {
            let (a, b, c) = corner(i);
            let chord = far2(a, c).sqrt();
            if chord > 0.0 {
                turn(a, b, c) / chord
            } else {
                0.0
            }
        };
        // An ear: a corner that turns left, with no other vertex in its triangle (`within` says
        // how far in: on its edges counts, or only inside). Corners met again at a bridge do not
        // count.
        let ear = |i: usize, within: f64| {
            let (a, b, c) = corner(i);
            lean(i) > off
                && !ring.iter().any(|&k| {
                    let p = spot(k);
                    p != a
                        && p != b
                        && p != c
                        && turn(a, b, p) >= within
                        && turn(b, c, p) >= within
                        && turn(c, a, p) >= within
                })
        };
        // A ring that touches itself may have no ear with nothing on its edges: then a vertex on
        // a straight run goes, then an ear with something on its edge, and of a ring that crosses
        // itself whatever corner turns left, or else any: the triangles still hang together
        // along every edge.
        let (cut, is_ear) = match (0..n).find(|&i| ear(i, 0.0)) {
            Some(i) => (i, true),
            None => match (0..n).find(|&i| lean(i).abs() <= off) {
                Some(i) => (i, false),
                None => (
                    (0..n)
                        .find(|&i| ear(i, noise))
                        .or_else(|| (0..n).find(|&i| lean(i) > off))
                        .unwrap_or(0),
                    true,
                ),
            },
        };
        if is_ear {
            triangles.push([
                id(before(cut)) as u32,
                id(cut) as u32,
                id(after(cut)) as u32,
            ]);
        }
        let mut k = 0;
        ring.retain(|_| {
            let keep = k != cut;
            k += 1;
            keep
        });
    }
    if let &[a, b, c] = ring.as_slice() {
        let longest = [(a, b), (b, c), (c, a)]
            .map(|(p, q)| {
                let (p, q) = (spot(p), spot(q));
                det::hypot(q[0] - p[0], q[1] - p[1])
            })
            .into_iter()
            .fold(0.0, f64::max);
        if longest > 0.0 && turn(spot(a), spot(b), spot(c)).abs() / longest > off {
            triangles.push([a as u32, b as u32, c as u32]);
        }
    }
    (points, triangles)
}

/// Whether two segments cross at a point inside both.
fn segments_cross(a: P2, b: P2, c: P2, d: P2) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let (d1, d2) = (turn(a, b, c), turn(a, b, d));
    let (d3, d4) = (turn(c, d, a), turn(c, d, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Triangulate a flat polygon with holes given in space, by projecting it onto its own plane.
/// Returns the points (outer ring, then each hole of three points or more) and triangles over
/// them.
pub fn triangulate_face(
    outer: &[[f64; 3]],
    holes: &[Vec<[f64; 3]>],
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    // Newell's normal copes with rings that are only nearly flat.
    let mut normal = [0.0f64; 3];
    for (p, q) in outer.iter().zip(outer.iter().cycle().skip(1)) {
        normal[0] += (p[1] - q[1]) * (p[2] + q[2]);
        normal[1] += (p[2] - q[2]) * (p[0] + q[0]);
        normal[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let all: Vec<[f64; 3]> = outer
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    if len < 1e-12 {
        return (all, Vec::new());
    }
    let n = normal.map(|c| c / len);
    let seed = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = Vec3::from(seed).cross(n.into()).to_array();
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
    let u = u.map(|c| c / ul);
    let v = Vec3::from(n).cross(u.into()).to_array();
    let flat = |p: &[f64; 3]| {
        [
            p[0] * u[0] + p[1] * u[1] + p[2] * u[2],
            p[0] * v[0] + p[1] * v[1] + p[2] * v[2],
        ]
    };
    let outer2: Vec<P2> = outer.iter().map(flat).collect();
    let holes2: Vec<Vec<P2>> = holes.iter().map(|h| h.iter().map(flat).collect()).collect();
    // Holes of fewer than three points are dropped by `triangulate`; keep the point list in step
    // with it.
    let kept: Vec<[f64; 3]> = outer
        .iter()
        .chain(holes.iter().filter(|h| h.len() >= 3).flatten())
        .copied()
        .collect();
    let (_, triangles) = triangulate(&outer2, &holes2);
    (kept, triangles)
}

#[cfg(test)]
#[path = "triangulate_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
