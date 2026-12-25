//! A display mesh placed again: whether one mesh is another moved by a placement, and the moved
//! coordinates of one that is.
//!
//! Not upstream (SolidCraft's saved display meshes keep a part placed many times once, with each
//! copy's placement). For looking at only: nothing here decides anything about a model.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use cad_mesh::Mesh;
use cad_values::Vec3;

use crate::affine::{self, Matrix};

/// How far a moved vertex may lie from the copy's, as a fraction of the mesh's largest side (of
/// one millimetre for a smaller mesh): far above the rounding of a placement, far below anything
/// a picture shows.
pub const PLACED_COPY_TOLERANCE: f64 = 1e-6;

/// How far a turned shading normal may lie from the copy's, per coordinate: normals have length
/// one, whatever the mesh's size.
pub const PLACED_COPY_NORMAL_TOLERANCE: f64 = 1e-6;

/// Whether `copy` is `of` moved by `placement`: the same triangles over as many vertices, every
/// vertex of `of` under `placement` within [`PLACED_COPY_TOLERANCE`] of the copy's own, per
/// coordinate, and every vertex normal of `of` under the placement's linear part within
/// [`PLACED_COPY_NORMAL_TOLERANCE`] of the copy's, so the copy is shaded as its own mesh is. The
/// vertex tolerance follows the mesh's size, not where it lies. An empty mesh, or one with a
/// coordinate that is not finite, is no copy.
#[must_use]
pub fn mesh_is_placed_copy(of: &Mesh, copy: &Mesh, placement: &Matrix) -> bool {
    if of.positions.is_empty()
        || of.positions.len() != copy.positions.len()
        || of.normals.len() != copy.normals.len()
        || of.triangles != copy.triangles
    {
        return false;
    }
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &of.positions {
        for (axis, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            if let (Some(l), Some(h)) = (low.get_mut(axis), high.get_mut(axis)) {
                *l = l.min(v);
                *h = h.max(v);
            }
        }
    }
    let size = low
        .iter()
        .zip(&high)
        .map(|(l, h)| h - l)
        .fold(0.0, f64::max);
    if !size.is_finite() {
        return false;
    }
    let tolerance = PLACED_COPY_TOLERANCE * size.max(1.0);
    let linear = linear_part(placement);
    let follows = |map: &Matrix, from: &[Vec3], to: &[Vec3], tolerance: f64| {
        from.iter().zip(to).all(|(a, b)| {
            let moved = affine::apply_point(map, [a.x, a.y, a.z]);
            moved
                .iter()
                .zip([b.x, b.y, b.z])
                .all(|(m, c)| (m - c).abs() <= tolerance)
        })
    };
    follows(placement, &of.positions, &copy.positions, tolerance)
        && follows(
            &linear,
            &of.normals,
            &copy.normals,
            PLACED_COPY_NORMAL_TOLERANCE,
        )
}

/// `placement` without its translation: what it does to a direction.
fn linear_part(placement: &Matrix) -> Matrix {
    let mut linear = *placement;
    linear[3] = [0.0, 0.0, 0.0, 1.0];
    linear
}

/// `points`, three coordinates a point, each under `placement`. Coordinates past the last whole
/// point are left out.
#[must_use]
pub fn placed_points(placement: &Matrix, points: &[f64]) -> Vec<f64> {
    points
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| affine::apply_point(placement, *p))
        .collect()
}

/// `directions`, three coordinates a direction, each under the linear part of `placement` (its
/// translation left out): a rigid placement keeps their lengths. Coordinates past the last whole
/// direction are left out.
#[must_use]
pub fn placed_directions(placement: &Matrix, directions: &[f64]) -> Vec<f64> {
    placed_points(&linear_part(placement), directions)
}

#[cfg(test)]
#[path = "placed_copy_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
