//! Queries on the authored triangles of a mesh body's facet group.
//! These are model queries only for mesh bodies, never substitutes for B-rep queries.

use crate::simplify::nearest::closest_on_triangle;
use crate::vec_geom::Vec3Geom as _;
use cad_mesh::Mesh;
use cad_values::Vec3;

/// An authored vertex of the group; malformed triangles are skipped.
pub fn point(mesh: &Mesh, face: usize) -> Option<Vec3> {
    triangles(mesh, face).map(|[a, _, _]| a).next()
}

/// Distance to the group's triangles, or infinity when none are readable.
pub fn distance(mesh: &Mesh, face: usize, at: Vec3) -> f64 {
    triangles(mesh, face)
        .map(|[a, b, c]| closest_on_triangle(at, a, b, c).dist(at))
        .fold(f64::INFINITY, f64::min)
}

fn triangles(mesh: &Mesh, face: usize) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    mesh.triangles
        .iter()
        .zip(&mesh.tri_face)
        .filter(move |(_, group)| **group as usize == face)
        .filter_map(|(triangle, _)| mesh.tri(triangle))
}

#[cfg(test)]
#[path = "mesh_facet_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
