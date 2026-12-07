//! Borrowed offset context for the actual constant-radius rail solver.

use crate::blend::fillet_custom_solver::{
    ConstantRadiusAssistedFs, InitialValues, JacobianLoad, OffsetSurface,
};
use crate::blend::fillet_geom::p1::{FilletGeom, FilletGeomId};
use crate::blend::fillet_standard_solver::p1::constant_radius_load_jacobian;
use crate::blend::fillet_standard_solver::p2::{
    constant_radius_load_initial_values, ConstantRadiusOps,
};
use crate::error::{Result, SolidError};
use crate::geom::extent1d::ExtentNd;
use crate::geom::extent2d::Extent2d;
use crate::geom::matrix::Matrix;
use crate::intersect::surface_intersector::p1::TsectPnt;
use crate::kernel::Kernel;
use crate::surface::surface::Surface;
use crate::topology::{Brep, EdgeuseId};

use super::p1::{FilletSolver, FilletSolverOps, OffsetSurfaceSlot, RolloverGuesses};
use crate::math::Point2;

struct GeometrySolver<'a> {
    actual: &'a mut ConstantRadiusAssistedFs,
    geometry: &'a mut FilletGeom,
}

impl ConstantRadiusOps for GeometrySolver<'_> {
    fn constant_radius(&self) -> &ConstantRadiusAssistedFs {
        self.actual
    }

    fn constant_radius_mut(&mut self) -> &mut ConstantRadiusAssistedFs {
        self.actual
    }

    fn offset_surface(&self, rail: usize) -> Result<&OffsetSurface> {
        self.geometry
            .offset_surface(rail, Some(&self.actual.solver))?
            .ok_or_else(|| {
                SolidError::blend_null_defect(
                    "blend::fillet_solver::surfaces",
                    "the geometry has no offset surface for the rail: the solver builds both \
                     rails' offset surfaces before it is solved",
                )
            })
    }

    fn offset_surface_mut(&mut self, rail: usize) -> Result<&mut OffsetSurface> {
        let own = self.geometry.off_surfs.get_mut(rail).ok_or_else(|| {
            SolidError::invalid_input("blend::fillet_solver::surfaces", "rail index past 1")
        })?;
        if let Some(surface) = own {
            return Ok(surface);
        }
        self.actual.surface_mut(rail)
    }

    fn set_offset_by_radius(&mut self, rail: usize) -> Result<()> {
        let distance = self.actual.fillet_radius(rail)? * self.actual.solver.orientation(rail)?;
        ConstantRadiusOps::offset_surface_mut(self, rail)?.set_offset_distance(distance);
        Ok(())
    }

    fn setup_offset_extension(
        &self,
        k: &Kernel,
        surface: &Surface,
        domain: &mut Extent2d,
    ) -> Result<()> {
        FilletSolverOps::setup_offset_extension(self.actual, k, surface, domain)
    }
}

impl FilletSolverOps for GeometrySolver<'_> {
    fn solver(&self) -> &FilletSolver {
        &self.actual.solver
    }
    fn solver_mut(&mut self) -> &mut FilletSolver {
        &mut self.actual.solver
    }

    fn constant_radii(&self) -> Option<[f64; 2]> {
        FilletSolverOps::constant_radii(self.actual)
    }

    fn solver_surface(&self, rail: usize) -> Result<Option<&OffsetSurface>> {
        Ok(Some(ConstantRadiusOps::offset_surface(self, rail)?))
    }

    fn solver_surface_mut(&mut self, rail: usize) -> Result<Option<&mut OffsetSurface>> {
        Ok(Some(ConstantRadiusOps::offset_surface_mut(self, rail)?))
    }

    fn jacobian_size(&self) -> Result<usize> {
        FilletSolverOps::jacobian_size(self.actual)
    }

    fn setup_offset_extension(
        &self,
        k: &Kernel,
        surface: &Surface,
        domain: &mut Extent2d,
    ) -> Result<()> {
        FilletSolverOps::setup_offset_extension(self.actual, k, surface, domain)
    }

    fn load_initial_values(
        &mut self,
        k: &Kernel,
        brep: Option<&mut Brep>,
        do_surf2_calcs: bool,
        rail_index: usize,
        surface1: &mut OffsetSurface,
        surface1_index: usize,
        intervals: &mut ExtentNd,
        periodicities: &mut Vec<bool>,
        guess_t: &mut Vec<f64>,
    ) -> Result<Option<InitialValues>> {
        constant_radius_load_initial_values(
            self,
            k,
            brep,
            do_surf2_calcs,
            rail_index,
            surface1,
            surface1_index,
            intervals,
            periodicities,
            guess_t,
        )
    }

    fn load_jacobian(
        &mut self,
        k: &Kernel,
        num_equations: &mut usize,
        num_parameters: &mut usize,
        load: &mut JacobianLoad<'_>,
        f: &mut [f64],
        jacobian: Option<&mut Matrix>,
    ) -> Result<bool> {
        let mut offsets = [load.surf1_offset, load.surf2_offset];
        let result = constant_radius_load_jacobian(
            self,
            k,
            num_equations,
            num_parameters,
            load.rail_index,
            [load.surface1, load.surface2],
            &mut offsets,
            load.x,
            f,
            jacobian,
        );
        [load.surf1_offset, load.surf2_offset] = offsets;
        result
    }
}

/// Run with one actual solver and its selected geometry; no offset object moves.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rail_edgeuse_intersect(
    actual: &mut ConstantRadiusAssistedFs,
    k: &Kernel,
    geometry: &mut FilletGeom,
    target: &mut Brep,
    rail_index: usize,
    edgeuse: EdgeuseId,
    guess: f64,
    tsect: &mut TsectPnt,
) -> Result<Option<f64>> {
    FilletSolver::rail_edgeuse_intersect(
        &mut GeometrySolver { actual, geometry },
        k,
        target,
        rail_index,
        edgeuse,
        guess,
        tsect,
    )
}

/// The transient keys of a lent geometry's offset surfaces while the solver holds
/// them; they never leave a lending scope.
const SELECTED_KEYS: [u64; 2] = [u64::MAX - 1, u64::MAX];

/// What [`FilletSolver::lend_geometry_surfaces`] replaced, for
/// [`FilletSolver::return_geometry_surfaces`].
#[must_use]
pub(crate) struct LentSurfaces {
    /// The geometry for the surfaces before the scope (`pSavedFG` / `pBackupFG`).
    saved_fg: Option<FilletGeomId>,
    /// That geometry's tangent-rollover guesses.
    saved_rollover: Option<(FilletGeomId, RolloverGuesses)>,
    /// The enclosing scope's lent geometry and surfaces, when this scope lent other
    /// surfaces; `None` when the geometry's surfaces were already lent.
    enclosing: Option<(Option<FilletGeomId>, [Option<OffsetSurfaceSlot>; 2])>,
}

impl FilletSolver {
    /// `SetFilletGeomForSurfaces(pFG)` for a scope, with `off_surfs`, the geometry's
    /// offset surfaces (`pFG->m_pOffSurfs`), moved into the solver so that
    /// `GetSurface` / `SetSurface` reach them as upstream's `GetOffsetSurface` /
    /// `SetOffsetSurface` do. Surfaces already lent by an enclosing scope for the same
    /// geometry stay where they are (`off_surfs` is then the emptied geometry's).
    /// `rollover` is the geometry's tangent-rollover guesses
    /// ([`FilletBrep::rollover_guesses`](crate::blend::fillet_geom::p1::FilletBrep::rollover_guesses)),
    /// which `SmConstantRadiusFS::LoadInitialValues` reads in the scope.
    pub(crate) fn lend_geometry_surfaces(
        &mut self,
        geometry: FilletGeomId,
        rollover: RolloverGuesses,
        off_surfs: &mut [Option<OffsetSurface>; 2],
    ) -> LentSurfaces {
        let saved_fg = self.fg_for_surfaces;
        self.fg_for_surfaces = Some(geometry);
        let saved_rollover = self.lent_rollover.replace((geometry, rollover));
        if self.lent_geometry == Some(geometry) {
            return LentSurfaces {
                saved_fg,
                saved_rollover,
                enclosing: None,
            };
        }
        let mut lent: [Option<OffsetSurfaceSlot>; 2] = [None, None];
        for ((slot, surface), key) in lent.iter_mut().zip(off_surfs.iter_mut()).zip(SELECTED_KEYS) {
            *slot = surface
                .take()
                .map(|surface| OffsetSurfaceSlot { key, surface });
        }
        let enclosing = (
            self.lent_geometry.replace(geometry),
            std::mem::replace(&mut self.lent_surfaces, lent),
        );
        LentSurfaces {
            saved_fg,
            saved_rollover,
            enclosing: Some(enclosing),
        }
    }

    /// Ends a [`FilletSolver::lend_geometry_surfaces`] scope: the geometry's surfaces
    /// (with any `SetSurface` made in the scope) go back to `off_surfs`, and the
    /// enclosing lent surfaces and geometry for the surfaces are restored.
    pub(crate) fn return_geometry_surfaces(
        &mut self,
        saved: LentSurfaces,
        off_surfs: &mut [Option<OffsetSurface>; 2],
    ) {
        if let Some((geometry, surfaces)) = saved.enclosing {
            let lent = std::mem::replace(&mut self.lent_surfaces, surfaces);
            self.lent_geometry = geometry;
            for (surface, slot) in off_surfs.iter_mut().zip(lent) {
                *surface = slot.map(|slot| slot.surface);
            }
        }
        self.fg_for_surfaces = saved.saved_fg;
        self.lent_rollover = saved.saved_rollover;
    }

    /// The tangent-rollover guess `SmConstantRadiusFS::LoadInitialValues` reads for rail
    /// `rail` through the geometry for the surfaces (`GetFilletGeomForSurfaces()` of
    /// type `SM_FG_TANGENT_ROLLOVER`): the other surface's UV of the rail's first
    /// `SM_FV_RAIL_X_EDGEUSE` vertex use with a set intersection point. `None` without
    /// a geometry for the surfaces, for another geometry type, or without such a vertex
    /// use.
    ///
    /// # Errors
    /// A defect ([`crate::error::blend::BlendFailure::Defect`], status
    /// `SM_ERR_NULL_POINTER`) when the geometry has no rail `rail` (upstream dereferences
    /// it); [`SolidError::InvalidInput`] when the geometry for the surfaces was set
    /// without a lending scope (the solver cannot reach the pseudo B-rep).
    pub(crate) fn tangent_rollover_guess(&self, rail: usize) -> Result<Option<Point2>> {
        const OP: &str = "blend::fillet_solver::surfaces";
        let Some(fg) = self.fg_for_surfaces else {
            return Ok(None);
        };
        let Some((_, guesses)) = self.lent_rollover.filter(|(g, _)| *g == fg) else {
            return Err(SolidError::invalid_input(
                OP,
                "the geometry for the surfaces has not lent its rollover guesses",
            ));
        };
        if !guesses.tangent_rollover {
            return Ok(None);
        }
        match guesses.rails.get(rail).copied().flatten() {
            Some(guess) => Ok(guess),
            // pFG->GetRail(lRailIndex) is NULL: upstream dereferences it
            None => Err(SolidError::blend_null_defect(
                OP,
                "the tangent-rollover geometry for the surfaces has no rail at this index: \
                 the kernel builds a tangent rollover with both of its rails",
            )),
        }
    }
}

/// Run `f` with `geometry` of `pseudo` as `ops`'s geometry for the surfaces
/// (`SetFilletGeomForSurfaces(pFG)` around a call, the previous one restored after it,
/// also on error): every `GetSurface(rail)` / `SetSurface(rail, ..)` of the call then
/// reads or writes the geometry's offset surface, lent to the solver for the call
/// (`FilletSolver::lend_geometry_surfaces`).
///
/// # Errors
/// [`SolidError::NotFound`] for a geometry not in `pseudo`; those of `f`.
pub fn with_geometry_surfaces<T>(
    ops: &mut dyn FilletSolverOps,
    pseudo: &mut crate::blend::fillet_geom::p1::FilletBrep,
    geometry: FilletGeomId,
    f: impl FnOnce(
        &mut dyn FilletSolverOps,
        &mut crate::blend::fillet_geom::p1::FilletBrep,
    ) -> Result<T>,
) -> Result<T> {
    let rollover = pseudo.rollover_guesses(geometry)?;
    let saved = ops.solver_mut().lend_geometry_surfaces(
        geometry,
        rollover,
        &mut pseudo.geom_mut(geometry)?.off_surfs,
    );
    let result = f(&mut *ops, &mut *pseudo);
    let back = pseudo.geom_mut(geometry).map(|g| {
        ops.solver_mut()
            .return_geometry_surfaces(saved, &mut g.off_surfs);
    });
    let value = result?;
    back?;
    Ok(value)
}

#[cfg(test)]
#[path = "surfaces_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
