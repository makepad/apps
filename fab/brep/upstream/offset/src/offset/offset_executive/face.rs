//! Owned-geometry adapter for offsetting a source face use.
//!
//! Upstream: `source/SMLib/src/SmOffsetExecutive.cpp` (533–567, 1276–1312) and
//! `source/SMLib/src/SmOffsetGeometryCreation.cpp` (`FaceuseOffset`).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | `build` (private) | `DoSolidOffset` / `DoExtendedOffset` calls to `FaceuseOffset` |
//! | `build_local` (private) | the same call of a local operation (`SmLocalOperationGeometryCreation::FaceuseOffset`) |
//! | `FaceBrep` (private) | source lookup and owned geometry from `FaceuseOffset` |
//!
//! Deviations: tagged handles separate source topology/geometry from owned results;
//! geometry transfers once into the caller as values. The shared face algorithm,
//! concrete geometry kinds, SSI optional slots, types and deviations are unchanged.
//! No topology is cloned or edited, and no new recursion is introduced.

use crate::curve::curve::Curve;
use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::offset::offset_geometry_creation::{
    FaceOffsetBrep, LocalOperationGeometryCreation, OffsetGeometryCreation, SsiData,
};
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::{edgeuse::p1 as faceuse_ops, face::p2 as face_ops, Brep, FaceId, FaceuseId};

const OP: &str = "offset::offset_executive::face";

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    SourceFaceuse(FaceuseId),
    SourceFace(FaceId),
    SourceSurface(FaceId),
    NewSurface(usize),
    NewCurve(usize),
}

fn invalid_handle() -> SolidError {
    SolidError::invalid_input(
        OP,
        "face creator handle does not resolve to the requested kind",
    )
}

struct FaceBrep<'a> {
    original: &'a Brep,
    surfaces: Vec<Option<Surface>>,
    curves: Vec<Option<Curve>>,
}

impl FaceBrep<'_> {
    fn take_output(
        mut self,
        made: (Option<Handle>, SsiData<Handle>),
    ) -> Result<(Option<Surface>, SsiData<Curve>)> {
        let surface = match made.0 {
            Some(Handle::NewSurface(i)) => Some(
                self.surfaces
                    .get_mut(i)
                    .and_then(Option::take)
                    .ok_or_else(invalid_handle)?,
            ),
            None => None,
            Some(_) => return Err(invalid_handle()),
        };
        let mut data = SsiData::default();
        for handle in made.1.curves_3d {
            let Handle::NewCurve(i) = handle else {
                return Err(invalid_handle());
            };
            data.curves_3d.push(
                self.curves
                    .get_mut(i)
                    .and_then(Option::take)
                    .ok_or_else(invalid_handle)?,
            );
        }
        for slot in made.1.uv_curves1 {
            data.uv_curves1.push(match slot {
                None => None,
                Some(Handle::NewCurve(i)) => Some(
                    self.curves
                        .get_mut(i)
                        .and_then(Option::take)
                        .ok_or_else(invalid_handle)?,
                ),
                Some(_) => return Err(invalid_handle()),
            });
        }
        for slot in made.1.uv_curves2 {
            data.uv_curves2.push(match slot {
                None => None,
                Some(Handle::NewCurve(i)) => Some(
                    self.curves
                        .get_mut(i)
                        .and_then(Option::take)
                        .ok_or_else(invalid_handle)?,
                ),
                Some(_) => return Err(invalid_handle()),
            });
        }
        data.curve_types = made.1.curve_types;
        data.deviations = made.1.deviations;
        Ok((surface, data))
    }
}

impl FaceOffsetBrep<Handle> for FaceBrep<'_> {
    fn faceuse_orientation(&self, handle: Handle) -> Result<OrientType> {
        let Handle::SourceFaceuse(id) = handle else {
            return Err(invalid_handle());
        };
        faceuse_ops::faceuse_orientation(self.original, id)
    }
    fn faceuse_face(&self, handle: Handle) -> Result<Option<Handle>> {
        let Handle::SourceFaceuse(id) = handle else {
            return Err(invalid_handle());
        };
        Ok(faceuse_ops::faceuse_face(self.original, id)?.map(Handle::SourceFace))
    }
    fn face_surface(&self, handle: Handle) -> Result<Option<Handle>> {
        let Handle::SourceFace(id) = handle else {
            return Err(invalid_handle());
        };
        Ok(face_ops::surface(self.original, id)?.map(|_| Handle::SourceSurface(id)))
    }
    fn surface(&self, handle: Handle) -> Result<&Surface> {
        match handle {
            Handle::SourceSurface(face) => {
                face_ops::surface(self.original, face)?.ok_or_else(invalid_handle)
            }
            Handle::NewSurface(i) => self
                .surfaces
                .get(i)
                .and_then(Option::as_ref)
                .ok_or_else(invalid_handle),
            _ => Err(invalid_handle()),
        }
    }
    fn insert_surface(&mut self, surface: Surface) -> Result<Handle> {
        let i = self.surfaces.len();
        self.surfaces.push(Some(surface));
        Ok(Handle::NewSurface(i))
    }
    fn insert_curve(&mut self, curve: Curve) -> Result<Handle> {
        let i = self.curves.len();
        self.curves.push(Some(curve));
        Ok(Handle::NewCurve(i))
    }
}

/// Builds the offset surface and optional self-intersection curves for a source face use.
pub(super) fn build(
    kernel: &Kernel,
    creator: &OffsetGeometryCreation,
    original: &Brep,
    faceuse: FaceuseId,
    skip_self_intersection: bool,
) -> Result<(Option<Surface>, SsiData<Curve>)> {
    let mut backend = FaceBrep {
        original,
        surfaces: Vec::new(),
        curves: Vec::new(),
    };
    let made = creator.faceuse_offset_with_backend(
        kernel,
        &mut backend,
        Handle::SourceFaceuse(faceuse),
        skip_self_intersection,
    )?;
    backend.take_output(made)
}

/// The surface `SmLocalOperationGeometryCreation::FaceuseOffset` lists for a source face
/// use's face: `surfaces[i]` replaces the surface of `faces[i]`. No self-intersections.
pub(super) fn build_local(
    original: &Brep,
    faces: &[FaceId],
    surfaces: &[Surface],
    faceuse: FaceuseId,
) -> Result<(Option<Surface>, SsiData<Curve>)> {
    let mut backend = FaceBrep {
        original,
        surfaces: Vec::new(),
        curves: Vec::new(),
    };
    let creator = LocalOperationGeometryCreation::from_handles(
        0.0,
        0.0,
        faces.iter().map(|&f| Handle::SourceFace(f)).collect(),
        (0..surfaces.len()).map(Handle::NewSurface).collect(),
    );
    let (selected, _) =
        creator.faceuse_offset_with_backend(&mut backend, Handle::SourceFaceuse(faceuse))?;
    let copied = selected
        .map(|handle| {
            let Handle::NewSurface(index) = handle else {
                return Err(invalid_handle());
            };
            let surface = surfaces.get(index).ok_or_else(invalid_handle)?;
            // This call transfers only the chosen face's surface. A bare net or a
            // saved sweep label has no live definition for evaluation. Copy its
            // knots exactly and retain any label on that same net.
            let copied = match surface.kind() {
                SurfaceKind::BSpline(net) if surface.procedural_definition().is_none() => {
                    let mut copied = Surface::from(net.clone_exact());
                    if let Some(sweep) = surface.kept_sweep() {
                        copied.set_sweep_definition(sweep.clone());
                    }
                    copied
                }
                _ => surface.clone(),
            };
            Ok(copied)
        })
        .transpose()?;
    Ok((copied, SsiData::default()))
}

#[cfg(test)]
#[path = "face_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
