//! Volume, centre of mass and inertia of a closed triangle mesh, on `[x, y, z]`.
//!
//! Moved from solidcore's `faceted_exchange::mesh`, which re-exports it, so the kernel and an
//! application that measures a mesh without a kernel run one implementation. The arithmetic is
//! the kernel's, operation for operation; solidcore's mesh tests still cover it.

use crate::vec_geom::Vec3Geom as _;
use crate::vector::{add, cross, dot, scaled, sub};
use cad_values::Vec3;
use std::collections::{HashMap, HashSet};

/// Area, area centroid and a shared facet direction for a mesh body measured as one face.
/// The direction uses the legacy angular test on facet normals. Returns `None` if stopped,
/// a triangle names a missing corner, or the area or centroid is not finite.
pub fn faceted_area_properties(
    points: &[Vec3],
    triangles: &[[u32; 3]],
    stopped: impl Fn() -> bool,
) -> Option<(f64, Vec3, Option<Vec3>)> {
    let mut area = 0.0;
    let mut first_moment = Vec3::ZERO;
    let mut normal = Vec3::ZERO;
    let mut one_direction = true;
    for &triangle in triangles {
        if stopped() {
            return None;
        }
        let [Some(a), Some(b), Some(c)] = triangle.map(|i| points.get(i as usize).copied()) else {
            return None;
        };
        let cross = (b - a).cross(c - a);
        let triangle_area = cross.len() * 0.5;
        area += triangle_area;
        first_moment += (a + b + c) * (triangle_area / 3.0);
        if let Some(n) = cross.normalized() {
            if normal == Vec3::ZERO {
                normal = n;
            } else if normal.dot(n) < 1.0 - 1e-6 {
                one_direction = false;
            }
        }
    }
    let centroid = if area > 0.0 {
        first_moment / area
    } else {
        Vec3::ZERO
    };
    (area.is_finite() && centroid.is_finite()).then_some((
        area,
        centroid,
        (one_direction && normal != Vec3::ZERO).then_some(normal),
    ))
}

/// Volume and centroidal inertia of a uniformly filled triangle mesh at unit density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshMassProperties {
    /// Enclosed volume, independent of winding.
    pub volume: f64,
    /// Center of mass in the input coordinates.
    pub centroid: [f64; 3],
    /// Inertia about the center of mass, in the input axes.
    pub inertia: [[f64; 3]; 3],
}

/// Integrate over an indexed mesh whose edges each occur once in both directions.
/// Returns `None` for missing vertices, non-finite results or volume at most 1e-12.
pub fn closed_mesh_mass_properties<P: Copy + Into<[f64; 3]>>(
    points: &[P],
    triangles: &[[u32; 3]],
) -> Option<MeshMassProperties> {
    let point = |i: u32| points.get(i as usize).map(|p| -> [f64; 3] { (*p).into() });
    // Using a corner keeps both the tetrahedra and the parallel-axis correction
    // on the scale of the part, however far it lies from the coordinate origin.
    let origin = point(triangles.first()?[0])?;
    let mut edges = HashSet::new();
    let mut six = 0.0;
    let mut first = [0.0; 3];
    let mut second = [[0.0; 3]; 3];
    for &[i, j, k] in triangles {
        for edge in [(i, j), (j, k), (k, i)] {
            if !edges.insert(edge) {
                return None;
            }
        }
        let [a, b, c] = [point(i)?, point(j)?, point(k)?].map(|p| sub(p, origin));
        let det = dot(a, cross(b, c));
        let sum = add(add(a, b), c);
        six += det;
        first = add(first, scaled(sum, det));
        // Integral of x xᵀ over (0,a,b,c) = det/120 · (Σ p pᵀ + sum sumᵀ).
        let axes = [
            [a[0], b[0], c[0], sum[0]],
            [a[1], b[1], c[1], sum[1]],
            [a[2], b[2], c[2], sum[2]],
        ];
        for (row, v) in second.iter_mut().zip(axes) {
            for (entry, w) in row.iter_mut().zip(axes) {
                *entry += det / 120.0 * v.iter().zip(w).map(|(x, y)| x * y).sum::<f64>();
            }
        }
    }
    let volume = six.abs() / 6.0;
    if !volume.is_finite()
        || volume <= 1e-12
        || edges.iter().any(|&(i, j)| !edges.contains(&(j, i)))
    {
        return None;
    }
    let quarter = 4.0 * six;
    let local_center = first.map(|f| f / quarter);
    let c = local_center;
    for (row, ci) in second.iter_mut().zip(c) {
        for (entry, cj) in row.iter_mut().zip(c) {
            *entry = six.signum() * *entry - volume * ci * cj;
        }
    }
    let [[xx, xy, xz], [_, yy, yz], [_, _, zz]] = second;
    let inertia = [
        [yy + zz, -xy, -xz],
        [-xy, xx + zz, -yz],
        [-xz, -yz, xx + yy],
    ];
    let centroid = add(origin, local_center);
    centroid
        .iter()
        .chain(inertia.iter().flatten())
        .all(|v| v.is_finite())
        .then_some(MeshMassProperties {
            volume,
            centroid,
            inertia,
        })
}

/// Signed volume and volume centroid of a surface that is closed once its corners are matched
/// by position (so a mesh welded or not): every edge is met as often the other way round. Such a
/// surface bounds the same volume measured from any point, so it is measured from a corner of
/// one of its triangles, on the scale of the part. The volume is negative when the surface faces
/// inwards. The centroid is `None` where the volume is too small to place one. A triangle with a
/// missing vertex is left out. `None` for an open surface, one with no triangles, or a
/// non-finite result.
pub fn closed_surface_volume<P: Copy + Into<[f64; 3]>>(
    points: &[P],
    triangles: &[[u32; 3]],
) -> Option<(f64, Option<[f64; 3]>)> {
    let corners = || {
        triangles.iter().filter_map(|t| {
            let [a, b, c] = t.map(|i| points.get(i as usize).map(|&p| -> [f64; 3] { p.into() }));
            Some([a?, b?, c?])
        })
    };
    let origin = corners().next()?[0];
    let key = |p: [f64; 3]| p.map(f64::to_bits);
    let mut edges: HashMap<([u64; 3], [u64; 3]), i64> = HashMap::new();
    let mut six = 0.0;
    let mut first = [0.0; 3];
    for [a, b, c] in corners() {
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *edges.entry((key(p), key(q))).or_default() += 1;
            *edges.entry((key(q), key(p))).or_default() -= 1;
        }
        let [a, b, c] = [a, b, c].map(|p| sub(p, origin));
        let det = dot(a, cross(b, c));
        six += det;
        first = add(first, scaled(add(add(a, b), c), det));
    }
    let volume = six / 6.0;
    if !volume.is_finite() || edges.values().any(|&n| n != 0) {
        return None;
    }
    let centroid = (six.abs() > 1e-12).then(|| add(origin, first.map(|f| f / (4.0 * six))));
    Some((volume, centroid))
}

#[cfg(test)]
#[path = "mass_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
