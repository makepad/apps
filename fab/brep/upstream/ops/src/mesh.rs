//! The mesh reconstruction operation at the record boundary. The kernel fits and certifies
//! the geometry. This call converts positions on the way in and the resulting solid on the way out.

use solidcore::mesh_reconstruction::{reconstruct, MAX_TRIANGLES};
pub use solidcore::mesh_reconstruction::{ReconstructionKind, FACE_ORDER_VERSION};
use solidcore_convert::vec3;
use solidcore_record::{brep::Brep, Vec3};

use crate::body::Body;
use crate::session::run;
use crate::{Error, Result};
use solidcore::SolidError;

/// A converted source mesh at the record boundary.
#[derive(Clone, Debug)]
pub struct MeshReconstruction {
    /// The reconstructed solid as a geometry record.
    pub body: Brep,
    /// The representation certified by the kernel.
    pub kind: ReconstructionKind,
}

/// Convert a source triangle mesh within the length tolerance, retaining its facets when
/// analytic reconstruction is inapplicable. Source normals and display settings are unused.
///
/// # Errors
/// Malformed source meshes, invalid tolerances and failures during construction or record export.
pub fn reconstruct_mesh(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    tolerance: f64,
) -> Result<MeshReconstruction> {
    if triangles.len() > MAX_TRIANGLES {
        return Err(Error::Mesh(
            format!(
                "the mesh has {} triangles, more than the {MAX_TRIANGLES} conversion can take",
                triangles.len()
            )
            .into(),
        ));
    }
    let max_vertices = MAX_TRIANGLES * 3;
    if positions.len() > max_vertices {
        return Err(Error::Mesh(
            format!(
                "the mesh has {} vertices, more than the {max_vertices} conversion can take",
                positions.len()
            )
            .into(),
        ));
    }
    let native = positions.iter().copied().map(vec3).collect::<Vec<_>>();
    let body = run("reconstruct mesh", |k| {
        match reconstruct(k, &native, triangles, tolerance) {
            Err(SolidError::InvalidInput {
                operation: "reconstruct mesh",
                reason,
            }) => Ok(Err(Error::Mesh(reason.into()))),
            answer => answer.map(Ok),
        }
    })??;
    let kind = body.kind;
    let (body, _) = Body::new(body.body).to_record()?;
    Ok(MeshReconstruction { body, kind })
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
