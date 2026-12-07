//! Source-facet and swept-profile operations for file interchange.

pub use solidcore::faceted_exchange::*;

use solidcore::faceted_exchange::faces::{flat_faces, FaceRefusal, Faces};
pub use solidcore_record::facets::{components, Closure, Component};

/// The shells an edge-connected part of a mesh is written as, its points from `positions`: one
/// shell of the flat faces its facets tile at `precision`, or, for a non-manifold part, a shell
/// of each facet on its own. Shells without a face are left out.
pub fn component_shells(
    positions: &[[f64; 3]],
    component: &Component,
    precision: f64,
) -> Result<Vec<Faces>, FaceRefusal> {
    let groups: Vec<&[[u32; 3]]> = if component.closure == Closure::NonManifold {
        component
            .triangles
            .iter()
            .map(std::slice::from_ref)
            .collect()
    } else {
        vec![component.triangles.as_slice()]
    };
    let mut shells = Vec::new();
    for group in groups {
        let shell = flat_faces(positions, group, precision)?;
        if !shell.polygons.is_empty() {
            shells.push(shell);
        }
    }
    Ok(shells)
}

#[cfg(test)]
#[path = "faceted_exchange_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
