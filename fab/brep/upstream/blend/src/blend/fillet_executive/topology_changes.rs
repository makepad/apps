//! `SmFilletExecutive::UpdateTopologyChanges` (SmFilletExecutive.cpp4481–4535).
//! The executive lists and attribute users remain in their actual traversal order.

use super::p3::FilletExecutive;
use crate::geom::solution_array::SolutionObject;
use crate::intersect::point_class::ClassObject;
use crate::kernel::Kernel;
use crate::Result;

/// Actual attribute users and retained geometry/corner update operations.
pub trait TopologyChangesAccess<O> {
    /// An actual user in the attribute store's identity domain.
    type User: Copy;
    /// Read actual marker users, without filtering them or changing their order.
    /// # Errors
    /// Missing attribute or invalid store context.
    fn change_users(&self, attribute: O) -> Result<Vec<Self::User>>;
    /// Native `SM_CAST_PTR(SmFace, user)` in the actual body domain.
    /// # Errors
    /// Unknown identity or unavailable owning-body context.
    fn change_face(&self, user: Self::User) -> Result<Option<O>>;
    /// Actual geometries of this retained solver.
    /// # Errors
    /// Missing solver or actual geometry storage.
    fn change_geometries(&self, solver: O) -> Result<Vec<O>>;
    /// Update the actual geometry's split-face references.
    /// # Errors
    /// Actual classification or topology update errors.
    fn change_geometry(&mut self, k: &Kernel, geometry: O, old: O, new: O) -> Result<()>;
    /// Update the actual corner's split-face references.
    /// # Errors
    /// Actual classification or topology update errors.
    fn change_corner(&mut self, k: &Kernel, corner: O, old: O, new: O) -> Result<()>;
}

/// The shared native loop, using the actual executive's retained lists.
/// Per-object statuses are ignored upstream; genuine missing capabilities propagate.
/// # Errors
/// Invalid actual users/objects or a genuine missing update capability.
pub fn update_topology_changes<O: Copy + PartialEq>(
    k: &Kernel,
    solvers: &[O],
    corners: &[O],
    access: &mut impl TopologyChangesAccess<O>,
    attribute: O,
    original: O,
) -> Result<()> {
    let users = access.change_users(attribute)?;
    if users.len() < 2 {
        return Ok(());
    }
    let mut faces = Vec::new();
    for user in users {
        if let Some(face) = access.change_face(user)? {
            if face != original {
                faces.push(face);
            }
        }
    }
    if faces.is_empty() {
        return Ok(());
    }
    for &solver in solvers {
        for geometry in access.change_geometries(solver)? {
            for &face in &faces {
                // fork 873c7c9 passes this on (SER)
                access.change_geometry(k, geometry, original, face)?;
            }
        }
    }
    for &corner in corners {
        for &face in &faces {
            // fork 873c7c9 passes this on (SER)
            access.change_corner(k, corner, original, face)?;
        }
    }
    Ok(())
}

impl<O: ClassObject + SolutionObject + Ord> FilletExecutive<O> {
    /// Reconcile actual retained fillet objects with faces copied from a marker.
    /// # Errors
    /// Actual lookup errors or a genuine missing split-face update capability.
    pub fn update_topology_changes_with(
        &self,
        k: &Kernel,
        access: &mut impl TopologyChangesAccess<O>,
        attribute: O,
        original: O,
    ) -> Result<()> {
        update_topology_changes(k, &self.solvers, &self.corners, access, attribute, original)
    }
}

#[cfg(test)]
#[path = "topology_changes_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
