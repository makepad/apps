//! Snapping nearly planar closed loops onto their planes, for measured outlines.
//!
//! Scanner and survey corners are measured, never exactly coplanar, and a loop is only a planar
//! profile when its points lie on one plane to a tight tolerance. [`flatten_closed_loops`] moves
//! the corners of each loop that is flat within a tolerance onto the loop's best-fit plane and
//! leaves every other loop as measured.

use std::collections::{HashMap, HashSet};

use cad_values::Vec3;

/// How far, in mm, a flattened loop's corners may lie from its plane after the joint solve. A
/// planar 3D profile needs them within 1e-5, so the solve must reach well inside that.
const PLANAR_RESIDUAL: f64 = 1e-6;

/// Iterations of the joint projection before its residual is checked.
const ITERATIONS: usize = 500;

type Key = [u64; 3];

/// Two points no further apart than `tol`.
#[must_use]
pub fn within(a: Vec3, b: Vec3, tol: f64) -> bool {
    let (dx, dy, dz) = (a.x - b.x, a.y - b.y, a.z - b.z);
    (dx * dx + dy * dy + dz * dz).sqrt() <= tol
}

/// A loop's plane: its centroid and the unit normal of Newell's method, taken about the
/// centroid. `ring` has no repeated closing point. `None` when the loop has fewer than three
/// points or no area.
#[must_use]
pub fn newell_plane(ring: &[Vec3]) -> Option<(Vec3, Vec3)> {
    if ring.len() < 3 {
        return None;
    }
    let n = ring.len() as f64;
    let sum = ring.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, p| {
        Vec3::new(a.x + p.x, a.y + p.y, a.z + p.z)
    });
    let c = Vec3::new(sum.x / n, sum.y / n, sum.z / n);
    let mut nrm = Vec3::new(0.0, 0.0, 0.0);
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (a, b) = (
            Vec3::new(a.x - c.x, a.y - c.y, a.z - c.z),
            Vec3::new(b.x - c.x, b.y - c.y, b.z - c.z),
        );
        nrm = Vec3::new(
            nrm.x + a.y * b.z - a.z * b.y,
            nrm.y + a.z * b.x - a.x * b.z,
            nrm.z + a.x * b.y - a.y * b.x,
        );
    }
    let len = (nrm.x * nrm.x + nrm.y * nrm.y + nrm.z * nrm.z).sqrt();
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    Some((c, Vec3::new(nrm.x / len, nrm.y / len, nrm.z / len)))
}

fn signed_distance(p: Vec3, c: Vec3, n: Vec3) -> f64 {
    (p.x - c.x) * n.x + (p.y - c.y) * n.y + (p.z - c.z) * n.z
}

fn key(p: Vec3) -> Key {
    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
}

/// A loop that is flat within the tolerance: its corners (by the key of their measured place),
/// and its plane.
struct Flat {
    ring: Vec<Key>,
    c: Vec3,
    n: Vec3,
}

/// The farthest any corner of `l` lies from its plane, at the corners' current places.
fn residual(l: &Flat, pos: &HashMap<Key, Vec3>) -> f64 {
    l.ring
        .iter()
        .filter_map(|k| pos.get(k))
        .map(|p| signed_distance(*p, l.c, l.n).abs())
        .fold(0.0, f64::max)
}

/// Project every corner onto each plane it lies on and average, until nothing moves.
fn settle(loops: &[Flat], start: &HashMap<Key, Vec3>) -> HashMap<Key, Vec3> {
    let mut pos = start.clone();
    for _ in 0..ITERATIONS {
        let mut acc: HashMap<Key, (Vec3, u32)> = HashMap::new();
        for l in loops {
            for k in &l.ring {
                let Some(p) = pos.get(k).copied() else {
                    continue;
                };
                let d = signed_distance(p, l.c, l.n);
                let on = Vec3::new(p.x - d * l.n.x, p.y - d * l.n.y, p.z - d * l.n.z);
                let e = acc.entry(*k).or_insert((Vec3::new(0.0, 0.0, 0.0), 0));
                e.0 = Vec3::new(e.0.x + on.x, e.0.y + on.y, e.0.z + on.z);
                e.1 += 1;
            }
        }
        let mut moved = 0.0f64;
        for (k, (sum, count)) in &acc {
            let c = f64::from(*count);
            let new = Vec3::new(sum.x / c, sum.y / c, sum.z / c);
            if let Some(p) = pos.get_mut(k) {
                moved = moved
                    .max((new.x - p.x).abs())
                    .max((new.y - p.y).abs())
                    .max((new.z - p.z).abs());
                *p = new;
            }
        }
        if moved < 1e-12 {
            break;
        }
    }
    pos
}

/// Snap each closed polyline (first point equals last, at least four points) that is flat within
/// `tol` onto its best-fit plane, and return how many were flattened and how many were left as
/// measured (deviating more than `tol`, without area, or not settling onto a plane together with
/// the loops they share corners with). `tol <= 0` changes nothing.
///
/// The loops are flattened together: a corner that two loops share (identical coordinates) stays
/// one point and settles where its loops' planes meet, by repeatedly projecting every corner onto
/// each of its loops' planes and averaging. When the planes cannot all be met, the loop that stays
/// farthest from its plane is left as measured and the rest are solved again, until every loop
/// kept lies on its plane to 1e-6 mm. The settled corner is written to every polyline that has
/// it, flattened or not, so shared corners stay joined.
pub fn flatten_closed_loops(polys: &mut [&mut Vec<Vec3>], tol: f64) -> (usize, usize) {
    if tol.is_nan() || tol <= 0.0 {
        return (0, 0);
    }
    let mut start: HashMap<Key, Vec3> = HashMap::new();
    let mut loops: Vec<Flat> = Vec::new();
    let mut left = 0usize;
    for v in polys.iter() {
        if v.len() < 4 || v.first() != v.last() {
            continue;
        }
        let ring = v.get(..v.len() - 1).unwrap_or_default();
        let Some((c, n)) = newell_plane(ring) else {
            left += 1;
            continue;
        };
        if ring.iter().any(|p| signed_distance(*p, c, n).abs() > tol) {
            left += 1;
            continue;
        }
        let keys = ring
            .iter()
            .map(|p| {
                start.entry(key(*p)).or_insert(*p);
                key(*p)
            })
            .collect();
        loops.push(Flat { ring: keys, c, n });
    }
    let pos = loop {
        let pos = settle(&loops, &start);
        let worst = loops
            .iter()
            .enumerate()
            .map(|(i, l)| (i, residual(l, &pos)))
            .filter(|(_, r)| r.is_nan() || *r > PLANAR_RESIDUAL)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        let Some(worst) = worst else { break pos };
        let mut i = 0;
        loops.retain(|_| {
            i += 1;
            i - 1 != worst
        });
        left += 1;
    };
    // Write the settled corners back into every polyline that has them, shared ones to the same
    // place. Corners of loops that were left stay as measured unless a kept loop shares them.
    let kept: HashSet<Key> = loops.iter().flat_map(|l| l.ring.iter().copied()).collect();
    for v in polys.iter_mut() {
        for p in v.iter_mut() {
            let k = key(*p);
            if kept.contains(&k)
                && let Some(new) = pos.get(&k)
            {
                *p = *new;
            }
        }
    }
    (loops.len(), left)
}

#[cfg(test)]
#[path = "loop_flatten_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
