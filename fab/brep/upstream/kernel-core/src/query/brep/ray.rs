//! Operation-local face services for shell ray solvers.
//!
//! Upstream: `source/SMLib/src/SmShell.cpp`, `SmFace.cpp`, `SmTrimSrfCache.cpp`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`RayPreparation`] | Lazy `GetOrCreateUVTrimCurve` / `smsurf_GetSurfaceCache` |
//! | `RaySurfaceContext` | Owning-face services during a shell ray solve |
//!
//! Deviations: production shell rays and region-nesting B-rep rays use `live`'s
//! single-pass mutable services. The generic read-only fallback requests missing
//! trims or caches, releases its immutable view and restarts after preparation.
//! Each request is attempted once per edge use or face. That fallback can revisit
//! earlier candidates with raised tolerances and has quadratic worst-case work in
//! the number of requests. Cache handles are mapped explicitly; no B-rep copy is kept.
//! While the body is edited, the tree of a face whose loops close is built with its
//! current trims, or the classification is `SolidError::FaceTrimsUnavailable`
//! (upstream skips the trims then; WR-732); so is one meeting a face whose loops are
//! open mid-edit.

mod live;
pub use live::{
    solve_mutable_brep_point, solve_mutable_brep_point_kept, solve_mutable_ray, KeptFaceCaches,
};
pub use live::{
    BrepFaceServices, CurveFaceObject, CurveFaceServices, FaceCaches, LiveBrepObjects, SideObject,
    SidedFaceServices,
};

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use crate::curve::curve::Curve;
use crate::error::query::QueryFailure;
use crate::error::{EntityRef, Result, SolidError};
use crate::kernel::Kernel;
use crate::math::Point2;
use crate::query::face::p2::BrepCacheFace;
use crate::surface::surface::p1::{get_surface_cache_with_face, SurfaceSolveContext};
use crate::surface::surface::Surface;
use crate::surface::surface_cache::face_context::{
    FaceQueries, MappedCacheFace, PreparedFaceQueries,
};
use crate::surface::surface_cache::SurfaceCache;
use crate::topology::brep_cache::CacheObject;
use crate::topology::edgeuse::{p1 as eu1, p3 as eu3};
use crate::topology::loopuse::{entity_of_notify_key, notify_ref};
use crate::topology::{Brep, EdgeuseId, FaceId};

const OP: &str = "query::brep::ray";

/// Geometry requested by a shell ray solve and prepared by its mutable caller.
/// Keeps operation-local caches, not topology. Each edge-use/face request is attempted once.
#[derive(Debug, Default)]
pub struct RayPreparation {
    pending: Cell<Option<PreparationRequest>>,
    /// The B-rep the pending trim request was made on (compared, never dereferenced).
    trim_brep: Cell<usize>,
    attempted: BTreeSet<PreparationRequest>,
    failed_trims: BTreeSet<EdgeuseId>,
    surface_caches: BTreeMap<FaceId, SurfaceCache<CacheObject>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
/// What a ray query asks to have prepared before it can go on.
pub enum PreparationRequest {
    /// The UV trim of an edge use.
    UvTrim(EdgeuseId),
    /// The surface cache of a face.
    SurfaceCache(FaceId),
}

impl RayPreparation {
    pub(crate) fn request_trim(&self, b: &Brep, edgeuse: EdgeuseId) {
        self.trim_brep.set(core::ptr::from_ref(b) as usize);
        self.pending.set(Some(PreparationRequest::UvTrim(edgeuse)));
    }

    /// Whether the last trim request was made on `b` (identity, not equality).
    pub(crate) fn trim_requested_on(&self, b: &Brep) -> bool {
        self.trim_brep.get() == core::ptr::from_ref(b) as usize
    }

    pub(crate) fn trim_failed(&self, edgeuse: EdgeuseId) -> bool {
        self.failed_trims.contains(&edgeuse)
    }

    fn surface_cache(&self, face: FaceId) -> Result<SurfaceCache<CacheObject>> {
        if let Some(cache) = self.surface_caches.get(&face) {
            return cache.map_handles(Ok);
        }
        self.pending
            .set(Some(PreparationRequest::SurfaceCache(face)));
        Err(SolidError::PreparationRequired { operation: OP })
    }

    pub(crate) fn prepared_cache(&self, face: FaceId) -> Option<&SurfaceCache<CacheObject>> {
        self.surface_caches.get(&face)
    }

    /// The preparation the last query asked for, taken.
    pub fn take_request(&self) -> Option<PreparationRequest> {
        self.pending.take()
    }

    /// Prepares what `request` asks, once: a request already attempted is not repeated.
    pub fn prepare(&mut self, k: &Kernel, b: &mut Brep, request: PreparationRequest) -> Result<()> {
        if !self.attempted.insert(request) {
            return Err(SolidError::invalid_input(
                OP,
                "ray preparation made no progress",
            ));
        }
        match request {
            PreparationRequest::UvTrim(eu) => {
                let fetch = eu3::get_or_create_uv_trim_curve(k, b, eu, false, false, true)?;
                if fetch.status.is_err() || eu1::uv_trim_curve(b, eu)?.0.is_none() {
                    self.failed_trims.insert(eu);
                }
            }
            PreparationRequest::SurfaceCache(face) => {
                self.surface_caches
                    .insert(face, prepare_surface_cache(k, b, face)?);
            }
        }
        Ok(())
    }
}

fn cache_handle(entity: EntityRef) -> Result<CacheObject> {
    Ok(match entity {
        EntityRef::Face(f) => CacheObject::Face(f),
        EntityRef::Edge(e) => CacheObject::Edge(e),
        EntityRef::Vertex(v) => CacheObject::Vertex(v),
        other @ (EntityRef::Loopuse(_) | EntityRef::Edgeuse(_) | EntityRef::Vertexuse(_)) => {
            CacheObject::Other(notify_ref(other))
        }
        _ => {
            return Err(SolidError::invalid_input(
                OP,
                "unsupported trim-cache entity",
            ))
        }
    })
}

/// The entity a cache handle names, the inverse of [`cache_handle`]. A use's handle is
/// its notification reference, decoded directly: it reads nothing of the B-rep, so a
/// face's cache costs the same in a body of any size (a map of every use of the
/// B-rep, built per face, made a check of every face quadratic). Only a reference
/// [`notify_ref`] gives a loop, edge or vertex use is a handle. Every handle a cache
/// passes back was made by [`cache_handle`] from a live use of its face during the
/// same call, and the face adapter's lookups reject an entity that is gone.
fn cache_entity(handle: CacheObject) -> Result<EntityRef> {
    match handle {
        CacheObject::Face(f) => Ok(EntityRef::Face(f)),
        CacheObject::Edge(e) => Ok(EntityRef::Edge(e)),
        CacheObject::Vertex(v) => Ok(EntityRef::Vertex(v)),
        CacheObject::Other(r) => entity_of_notify_key(r.key)
            .filter(|&entity| {
                matches!(
                    entity,
                    EntityRef::Loopuse(_) | EntityRef::Edgeuse(_) | EntityRef::Vertexuse(_)
                ) && notify_ref(entity) == r
            })
            .ok_or_else(|| SolidError::invalid_input(OP, "unknown cache topology handle")),
        _ => Err(SolidError::invalid_input(
            OP,
            "unexpected cache geometry handle",
        )),
    }
}

fn prepare_surface_cache(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
) -> Result<SurfaceCache<CacheObject>> {
    face_surface_cache(k, b, face, true)
}

/// Not upstream (#28544): what a face's trimmed cache was built against, as
/// [`FaceBuildMarks::of`] reads it: the trim each of its edge uses reads (its own or its
/// mate's, by [`Curve::geometry_mark`]) and the tolerances of the face and of its edges
/// and vertices. Another face's UV trim pass can rewrite the trims of this face's
/// edge uses after its cache was built (a trim made on an edge use edits the other
/// uses' trims of its edge); a kept cache whose marks no longer hold answers for trims
/// the B-rep no longer has, and is built again ([`FaceBuildMarks::hold`]).
#[derive(Debug)]
pub(super) struct FaceBuildMarks {
    trims: Vec<(EdgeuseId, Option<crate::curve::curve::p2::GeometryMark>)>,
    tolerances: Vec<u64>,
}

impl FaceBuildMarks {
    /// The marks of `face` as the B-rep holds it now.
    ///
    /// # Errors
    ///
    /// Those of the topology reads.
    pub(super) fn of(b: &Brep, face: FaceId) -> Result<Self> {
        let mut trims = Vec::new();
        let mut tolerances = vec![b.face(face)?.tolerance.to_bits()];
        Self::read(b, face, |eu, trim, tolerance| {
            trims.push((eu, trim.map(Curve::geometry_mark)));
            tolerances.extend(tolerance);
        })?;
        Ok(Self { trims, tolerances })
    }

    /// Whether `face` still has the trims and tolerances these marks were taken of.
    ///
    /// # Errors
    ///
    /// Those of the topology reads.
    pub(super) fn hold(&self, b: &Brep, face: FaceId) -> Result<bool> {
        if self.tolerances.first() != Some(&b.face(face)?.tolerance.to_bits()) {
            return Ok(false);
        }
        let (mut at, mut tol_at, mut same) = (0, 1, true);
        Self::read(b, face, |eu, trim, tolerance| {
            if !same {
                return;
            }
            same = match (self.trims.get(at), trim) {
                (Some((kept, None)), None) => *kept == eu,
                (Some((kept, Some(mark))), Some(trim)) => {
                    *kept == eu && trim.has_geometry_mark(mark)
                }
                _ => false,
            };
            at += 1;
            for t in tolerance {
                same = same && self.tolerances.get(tol_at) == Some(&t);
                tol_at += 1;
            }
        })?;
        Ok(same && at == self.trims.len() && tol_at == self.tolerances.len())
    }

    /// Each edge use of the face's upward loop uses, with the trim it reads and the
    /// tolerances of its edge and start vertex.
    fn read(
        b: &Brep,
        face: FaceId,
        mut each: impl FnMut(EdgeuseId, Option<&Curve>, [u64; 2]),
    ) -> Result<()> {
        for lu in crate::topology::face::p4::upward_loopuses(b, face, false, None)? {
            for eu in crate::topology::loopuse::edgeuses(b, lu, None, None)? {
                let (trim, _) = eu1::uv_trim_curve(b, eu)?;
                let record = b.edgeuse(eu)?;
                let edge = match record.edge {
                    Some(e) => b.edge(e)?.tolerance.to_bits(),
                    None => 0,
                };
                let vertex = match record.vertexuse {
                    Some(vu) => match crate::topology::vertexuse::vertex(b, vu)? {
                        Some(v) => b.vertex(v)?.tolerance.to_bits(),
                        None => 0,
                    },
                    None => 0,
                };
                each(eu, trim, [edge, vertex]);
            }
        }
        Ok(())
    }
}

/// `smsurf_GetSurfaceCache` of `face`'s surface: the trimmed cache its factory makes
/// (`CacheMakeOrValidate`), with its tree then built when `get_tree` (a solve's
/// `GetTree`, which creates the face's UV trim curves and implants its boundary).
/// Without `get_tree`, a cache the factory leaves without tree (made during a Boolean
/// operation) keeps the state bits the `SmTrimSrfCache` constructor set, as upstream's
/// until its first `GetTree`. (Upstream reuses a cache an earlier call built, with the
/// built tree's bits; the port keeps no record of that.)
///
/// Deviation (WR-732, #2503): the tree of a face whose loops close ([`loops_close`])
/// is built against its current trims even while the B-rep is being edited
/// ([`MappedCacheFace::implanting_while_editing`]).
/// Upstream builds it untrimmed then, and answers right only when it reuses a cache
/// it built before the edit. Such a face whose trims then fail to implant is
/// [`SolidError::FaceTrimsUnavailable`]: the untrimmed surface would give a wrong
/// answer. So is a face whose loops are open mid-edit: it has no boundary to implant
/// (#2624).
fn face_surface_cache(
    k: &Kernel,
    b: &mut Brep,
    face: FaceId,
    get_tree: bool,
) -> Result<SurfaceCache<CacheObject>> {
    let surface = b
        .face(face)?
        .surface
        .as_ref()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::FaceWithoutSurface))?
        .clone_for_evaluation()?;
    // WR-732: while editing, classify against the face's current trims; a face whose
    // loops are open has no boundary to implant, and no answer
    let editing = b.editing_enabled();
    let unavailable = SolidError::FaceTrimsUnavailable {
        operation: OP,
        entity: EntityRef::Face(face),
    };
    if editing && !loops_close(b, face)? {
        return Err(unavailable);
    }
    let mut mapped =
        MappedCacheFace::new(BrepCacheFace { b, f: face }, &cache_handle, &cache_entity)?;
    if editing {
        mapped = mapped.implanting_while_editing();
    }
    // while editing, a failed implant is no trimmed answer (outside editing upstream's
    // fallbacks stay: the plain cache, the status)
    let trims_failed = |e: SolidError| match e {
        e @ (SolidError::Unported { .. }
        | SolidError::Cancelled { .. }
        | SolidError::OutOfFuel { .. }
        | SolidError::PreparationRequired { .. }) => e,
        _ if editing => unavailable.clone(),
        e => e,
    };
    let mut cache =
        get_surface_cache_with_face(k, &surface, Some(CacheObject::Surface(face)), &mut mapped)
            .map_err(trims_failed)?;
    if editing && !cache.base().is_trimmed() {
        // the factory fell back to the plain SmSurfaceCache: no face boundary
        return Err(unavailable);
    }
    // A Boolean operation can defer the factory's tree build until GetTree. A plain
    // SmSurfaceCache (the factory's fallback) runs its own GetTree: no face boundary.
    if get_tree {
        cache
            .get_tree_with_face(k, &mut mapped)
            .map_err(trims_failed)?;
    }
    Ok(cache.into_base())
}

/// Whether every loop use of face `f` closes: each edge use ends where the next one
/// (counter-clockwise) starts. A face edited mid-session can have an open loop, whose
/// trims cannot be implanted. Mid-edit, an edge use can start at a vertex that is
/// being merged into its edge's (a stitch's glue), so two vertices meet when they are
/// one or lie within the sum of their tolerances of each other.
///
/// An edge's ends are read through its edge uses (`SmEdge::GetVertices`): its cached
/// pair ([`crate::topology::Edge::vertices`]) is refreshed only when a public operation
/// returns, and mid-edit can still name a vertex a merge has deleted (#2624).
///
/// A loop that names an entity the edit has deleted is open.
///
/// # Errors
///
/// Those of the topology reads, other than a deleted entity.
fn loops_close(b: &Brep, f: FaceId) -> Result<bool> {
    match loops_close_or_missing(b, f) {
        Err(SolidError::NotFound { .. }) => Ok(false),
        closes => closes,
    }
}

/// [`loops_close`], a deleted entity an error.
fn loops_close_or_missing(b: &Brep, f: FaceId) -> Result<bool> {
    let start = |eu: EdgeuseId| -> Result<Option<crate::topology::VertexId>> {
        match b.edgeuse(eu)?.vertexuse {
            Some(vu) => crate::topology::vertexuse::vertex(b, vu),
            None => Ok(None),
        }
    };
    // an edges ends: where its primary edge use and that uses mate start
    let ends = |edge| -> Result<(Option<_>, Option<_>)> {
        let Some(primary) = eu1::primary_edgeuse(b, edge)? else {
            return Ok((None, None));
        };
        let Some(mate) = eu1::mate(b, primary)? else {
            return Ok((None, None));
        };
        Ok((start(primary)?, start(mate)?))
    };
    let meet = |v: crate::topology::VertexId, w: crate::topology::VertexId| -> Result<bool> {
        if v == w {
            return Ok(true);
        }
        let (v, w) = (b.vertex(v)?, b.vertex(w)?);
        Ok(v.point.distance(w.point) <= v.tolerance + w.tolerance)
    };
    for lu in crate::topology::face::p4::upward_loopuses(b, f, false, None)? {
        for eu in crate::topology::loopuse::edgeuses(b, lu, None, None)? {
            let record = b.edgeuse(eu)?;
            let (Some(edge), Some(next)) = (record.edge, record.ccw) else {
                return Ok(false);
            };
            let (Some(from), Some(to)) = (start(eu)?, start(next)?) else {
                return Ok(false);
            };
            // the edge use ends at its edge's other vertex
            let (Some(v0), Some(v1)) = ends(edge)? else {
                return Ok(false);
            };
            let end = if meet(v0, from)? {
                v1
            } else if meet(v1, from)? {
                v0
            } else {
                return Ok(false);
            };
            if !meet(end, to)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

pub(crate) struct RaySurfaceContext<'a> {
    pub(crate) brep: &'a Brep,
    pub(crate) preparation: &'a RayPreparation,
}

impl core::fmt::Debug for RaySurfaceContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RaySurfaceContext").finish_non_exhaustive()
    }
}

impl RaySurfaceContext<'_> {
    fn classify(
        &self,
        k: &Kernel,
        face: CacheObject,
        uv: Point2,
        src_tol: f64,
        fast_drop: bool,
    ) -> Result<(i32, Option<CacheObject>)> {
        let CacheObject::Face(face) = face else {
            return Err(SolidError::invalid_input(OP, "expected face"));
        };
        let mut pc = crate::intersect::point_class::PointClassification::new(src_tol);
        crate::query::face::p2::point_classify_requested(
            k,
            self.brep,
            face,
            uv,
            &mut pc,
            crate::query::face::p2::PointClassifyOptions {
                src_zone_tol_3d: src_tol,
                do_boundary_intersections: fast_drop,
                use_uv_classification: !fast_drop,
                ..Default::default()
            },
            self.preparation,
        )?;
        Ok((
            pc.point_class().code(),
            pc.object().map(cache_handle).transpose()?,
        ))
    }
}

impl SurfaceSolveContext<CacheObject> for RaySurfaceContext<'_> {
    fn build_surface_cache(
        &mut self,
        _: &Kernel,
        surface: &Surface,
        handle: Option<CacheObject>,
    ) -> Result<SurfaceCache<CacheObject>> {
        let Some(CacheObject::Surface(face)) = handle else {
            return Err(SolidError::invalid_input(OP, "expected face surface"));
        };
        let owner = self
            .brep
            .face(face)?
            .surface
            .as_ref()
            .ok_or_else(|| SolidError::query(OP, QueryFailure::FaceWithoutSurface))?
            .face()?;
        if surface.face()? != owner {
            return Err(SolidError::invalid_input(OP, "surface owner mismatch"));
        }
        self.preparation.surface_cache(face)
    }

    fn face_queries(&self) -> Option<&dyn FaceQueries<CacheObject>> {
        Some(self)
    }
}

impl FaceQueries<CacheObject> for RaySurfaceContext<'_> {
    fn face_zone_tol_3d(&self, face: CacheObject) -> Result<f64> {
        let CacheObject::Face(id) = face else {
            return Err(SolidError::invalid_input(OP, "expected face"));
        };
        PreparedFaceQueries::new(self.brep, id, &cache_handle)?.face_zone_tol_3d(face)
    }

    fn face_has_loopuses(&self, face: CacheObject) -> Result<bool> {
        let CacheObject::Face(id) = face else {
            return Err(SolidError::invalid_input(OP, "expected face"));
        };
        crate::topology::face::p4::has_loopuses(self.brep, id)
    }

    fn face_point_classify(
        &self,
        k: &Kernel,
        face: CacheObject,
        uv: Point2,
        src_tol: f64,
    ) -> Result<(i32, Option<CacheObject>)> {
        self.classify(k, face, uv, src_tol, false)
    }

    fn face_point_classify_fast_drop(
        &self,
        k: &Kernel,
        face: CacheObject,
        uv: Point2,
        src_tol: f64,
    ) -> Result<(i32, Option<CacheObject>)> {
        self.classify(k, face, uv, src_tol, true)
    }

    fn curve_edge_tolerance(&self, curve: CacheObject) -> Option<Result<f64>> {
        let (CacheObject::Curve(edge) | CacheObject::Edge(edge)) = curve else {
            return None;
        };
        Some(crate::topology::edge::tolerance(self.brep, edge))
    }
}

#[cfg(test)]
#[path = "ray_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
