//! Actual target/intermediate topology and pseudo-curve bindings for insertion.

mod edits;
mod intersector;
mod proto;
mod query;
mod topology_objects;

use super::super::{FilletBody, FilletObject};
use super::curves::InsertionCurves;
use crate::blend::fillet_geom::p1::FilletBrep;
use crate::curve::curve::Curve;
use crate::error::blend::BlendFailure;
use crate::error::{Failure, SM_ERR_NULL_POINTER};
use crate::geom::attribute::AttributeStore;
use crate::geom::attribute::ObjectKey;
use crate::geom::context::Context;
use crate::geom::object::ObjectRef;
use crate::intersect::curve_class::p5::ClassGeometryMut;
use crate::intersect::point_class::ClassGeometry;
use crate::math::Point3;
use crate::surface::surface::Surface;
use crate::surface::volume::Volume;
use crate::topology::brep::p3::topology_ref;
use crate::topology::proto_topology::p1::{ProtoGeometry, ProtoTopology};
use crate::topology::{Brep, BrepId, FaceId};
use crate::{EntityRef, Result, SolidError};

const OP: &str = "blend::fillet_executive::insertion_geometry";

/// A face without a surface in one of the insertion's bodies (upstream `NER` of
/// `GetSurface()`, status `SM_ERR_NULL_POINTER`): [`BlendFailure::FaceHasNoSurface`] at the
/// face. [`InsertionGeometry::new`] takes all three bodies (target, pseudo and intermediate)
/// from its caller, so a face of any of them is the caller's input.
fn face_without_surface(face: FaceId) -> SolidError {
    Failure::new(OP, BlendFailure::FaceHasNoSurface)
        .with_status(SM_ERR_NULL_POINTER)
        .at(EntityRef::Face(face))
        .into_error()
}
fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

/// One actual body in the insertion operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum InsertionBody {
    /// Original target.
    Target,
    /// Retained pseudo topology and curves.
    Pseudo,
    /// Constructed intermediate fillet body.
    Intermediate,
}

/// An actual Surface instance within this Session, distinct from its owning Face slot.
/// Bindings from different Sessions or identity domains must not be mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SurfaceBinding {
    role: InsertionBody,
    body: ObjectRef,
    face: FaceId,
    geometry: ObjectRef,
}
impl SurfaceBinding {
    /// The face-surface handle the intersector's face loops name this surface by
    /// ([`InsertionGeometry::face_surface`] of its face).
    pub(super) const fn face_surface(&self) -> FilletObject {
        FilletObject::FaceSurface(self.role, self.face)
    }
    pub(super) fn capture_in_body(
        context: &mut Context,
        body: &mut Brep,
        role: InsertionBody,
        face: FaceId,
    ) -> Result<Self> {
        let serial = context
            .issued_brep_serial(body.notify_identity_slot())
            .ok_or_else(|| invalid("Surface body is outside the actual Context domain"))?;
        let body_identity = topology_ref(serial, EntityRef::Brep(BrepId::from_index(0)));
        let surface = body
            .face_mut(face)?
            .surface
            .as_mut()
            .ok_or_else(|| face_without_surface(face))?;
        let type_code = surface.type_code();
        let key = context.geometry_key(surface.notify_identity_slot())?;
        Ok(Self {
            role,
            body: body_identity,
            face,
            geometry: ObjectRef { type_code, key },
        })
    }
    pub(super) fn resolve_in_body(self, body: &Brep) -> Result<&Surface> {
        let serial = body
            .notify_serial()
            .ok_or_else(|| invalid("Surface body has no issued identity"))?;
        if self.body != topology_ref(serial, EntityRef::Brep(BrepId::from_index(0))) {
            return Err(invalid("Surface binding belongs to a foreign body"));
        }
        // the binding is `Copy` and outlives the view it came from, so the caller can remove
        // the face's surface before resolving it: a stale binding
        let surface = body.face(self.face)?.surface.as_ref().ok_or_else(|| {
            SolidError::blend_at(
                OP,
                BlendFailure::BoundSurfaceRemoved,
                EntityRef::Face(self.face),
            )
        })?;
        if surface.notify_key() != Some(self.geometry.key)
            || surface.type_code() != self.geometry.type_code
        {
            return Err(invalid("original insertion Surface was replaced"));
        }
        Ok(surface)
    }
    /// Actual body role.
    #[must_use]
    pub const fn body_role(self) -> InsertionBody {
        self.role
    }
    /// Original actual Face slot.
    #[must_use]
    pub const fn face(self) -> FaceId {
        self.face
    }
    /// Issued identity of the actual geometry, not its Face.
    #[must_use]
    pub const fn identity(self) -> ObjectRef {
        self.geometry
    }
}

/// Mutable borrows of the three actual bodies; no topology or geometry is copied.
pub struct InsertionGeometry<'a> {
    target: &'a mut Brep,
    pseudo: &'a mut FilletBrep,
    intermediate: &'a mut Brep,
    curves: Option<&'a mut InsertionCurves>,
    notifications: Option<InsertionNotifications<'a>>,
    topology_keys: Option<BodyKeys<'a>>,
}

type TopologyKey<'a> = Box<dyn Fn(EntityRef) -> ObjectRef + 'a>;
struct BodyKeys<'a> {
    target: TopologyKey<'a>,
    pseudo: TopologyKey<'a>,
    intermediate: TopologyKey<'a>,
}
impl BodyKeys<'_> {
    fn key_of(&self, role: InsertionBody) -> &dyn Fn(EntityRef) -> ObjectRef {
        match role {
            InsertionBody::Target => &*self.target,
            InsertionBody::Pseudo => &*self.pseudo,
            InsertionBody::Intermediate => &*self.intermediate,
        }
    }
}

/// Actual retained edit stores and the already lent notification context.
pub struct InsertionNotifications<'a> {
    /// Actual topology notification records.
    pub records: &'a mut crate::topology::topology::NotifyRecords,
    /// Actual attributes, including executive E and active face markers.
    pub attributes: &'a mut AttributeStore,
    /// Actual context lease, supplied by `with_lent_context`.
    pub context: &'a mut Context,
}
impl<'a> InsertionGeometry<'a> {
    /// Borrow the actual Session bodies in their established identity domains.
    /// # Errors
    /// Missing or colliding issued body identities.
    pub fn new(
        target: &'a mut Brep,
        pseudo: &'a mut FilletBrep,
        intermediate: &'a mut Brep,
    ) -> Result<Self> {
        let mut view = Self {
            target,
            pseudo,
            intermediate,
            curves: None,
            notifications: None,
            topology_keys: None,
        };
        let mut identities = Vec::new();
        for role in [
            InsertionBody::Target,
            InsertionBody::Pseudo,
            InsertionBody::Intermediate,
        ] {
            let identity = view.body_identity(role)?;
            if identities.contains(&identity) {
                return Err(invalid("insertion bodies have colliding identity domains"));
            }
            identities.push(identity);
        }
        let key = |role| -> Result<TopologyKey<'a>> {
            let serial = view
                .body(role)
                .notify_serial()
                .ok_or_else(|| invalid("missing actual body identity"))?;
            Ok(Box::new(move |entity| topology_ref(serial, entity)))
        };
        let keys = BodyKeys {
            target: key(InsertionBody::Target)?,
            pseudo: key(InsertionBody::Pseudo)?,
            intermediate: key(InsertionBody::Intermediate)?,
        };
        view.topology_keys = Some(keys);
        Ok(view)
    }
    /// Supply actual operation-owned curves and retained notification stores.
    /// The context must be the real lease used by this Session's edits.
    /// # Errors
    /// A body's existing identity belongs to another context domain. No identity is reissued.
    pub fn with_notifications(
        mut self,
        curves: &'a mut InsertionCurves,
        notifications: InsertionNotifications<'a>,
    ) -> Result<Self> {
        for role in [
            InsertionBody::Target,
            InsertionBody::Pseudo,
            InsertionBody::Intermediate,
        ] {
            if notifications
                .context
                .issued_brep_serial(self.body_mut(role).notify_identity_slot())
                .is_none()
            {
                return Err(invalid(
                    "insertion body is outside the actual notification domain",
                ));
            }
        }
        self.curves = Some(curves);
        self.notifications = Some(notifications);
        Ok(self)
    }
    /// Retain a real curve copy and return its actual issued operation handle.
    /// # Errors
    /// Missing actual edit stores or identity issuance failure.
    pub fn insert_curve_copy(&mut self, curve: Curve) -> Result<FilletObject> {
        let notifications = self
            .notifications
            .as_mut()
            .ok_or_else(|| invalid("missing insertion notification context"))?;
        let curves = self
            .curves
            .as_mut()
            .ok_or_else(|| invalid("missing insertion curve ownership"))?;
        Ok(FilletObject::InsertionCurve(
            curves.insert(notifications.context, curve)?,
        ))
    }
    /// Free a temporary curve copy an intersector call reported for deletion
    /// ([`InsertionCurves::destroy`] in the operation's notification domain).
    /// # Errors
    /// Not an operation-owned curve handle, missing edit stores, or those of
    /// [`InsertionCurves::destroy`].
    pub fn destroy_curve_copy(&mut self, curve: FilletObject) -> Result<()> {
        let FilletObject::InsertionCurve(binding) = curve else {
            return Err(invalid("deleted curve is not an operation-owned copy"));
        };
        let notifications = self
            .notifications
            .as_mut()
            .ok_or_else(|| invalid("missing insertion notification context"))?;
        let curves = self
            .curves
            .as_mut()
            .ok_or_else(|| invalid("missing insertion curve ownership"))?;
        curves.destroy(notifications.context, notifications.attributes, binding)
    }
    /// Run one edit against the actual body and retained notification stores.
    /// # Errors
    /// Missing actual context or the original edit failure, with partial writes retained.
    pub fn with_edit<T>(
        &mut self,
        role: InsertionBody,
        edit: impl FnOnce(&mut Brep, &mut crate::topology::edge::NotifyEnv<'_>) -> Result<T>,
    ) -> Result<T> {
        let serial = self
            .body(role)
            .notify_serial()
            .ok_or_else(|| invalid("missing issued body identity"))?;
        let key_of = |entity| topology_ref(serial, entity);
        let body = match role {
            InsertionBody::Target => &mut *self.target,
            InsertionBody::Pseudo => self.pseudo.brep_mut(),
            InsertionBody::Intermediate => &mut *self.intermediate,
        };
        let notifications = self
            .notifications
            .as_mut()
            .ok_or_else(|| invalid("missing insertion notification context"))?;
        crate::topology::brep::p3::seed_records_since(notifications.records, body, &key_of);
        let mut env = crate::topology::edge::NotifyEnv {
            records: notifications.records,
            attributes: notifications.attributes,
            context: Some(notifications.context),
            key_of: &key_of,
        };
        edit(body, &mut env)
    }
    /// Native edge interval, including actual curve-domain fallback.
    #[must_use]
    pub fn edge_interval(&self, edge: FilletObject) -> Option<crate::geom::extent1d::Extent1d> {
        let (role, EntityRef::Edge(edge)) = Self::topology(edge)? else {
            return None;
        };
        crate::topology::edge::interval(self.body(role), edge).ok()
    }
    /// Current edge Curve getter; distinct from the Edge topology object.
    #[must_use]
    pub fn edge_curve(&self, edge: FilletObject) -> Option<Option<FilletObject>> {
        let (role, EntityRef::Edge(edge)) = Self::topology(edge)? else {
            return None;
        };
        Some(
            self.body(role)
                .edge(edge)
                .ok()?
                .curve
                .as_ref()
                .map(|_| match role {
                    InsertionBody::Target => FilletObject::Curve(FilletBody::Target, edge),
                    InsertionBody::Pseudo => FilletObject::Curve(FilletBody::Pseudo, edge),
                    InsertionBody::Intermediate => FilletObject::IntermediateCurve(edge),
                }),
        )
    }
    /// Current Face UV domain.
    #[must_use]
    pub fn face_uv_domain(&self, face: FilletObject) -> Option<crate::geom::extent2d::Extent2d> {
        let (role, EntityRef::Face(face)) = Self::topology(face)? else {
            return None;
        };
        crate::topology::face::p2::uv_domain(self.body(role), face).ok()
    }
    /// Write the actual Face UV domain through its existing setter.
    pub fn set_face_uv_domain(
        &mut self,
        face: FilletObject,
        domain: crate::geom::extent2d::Extent2d,
    ) -> Option<()> {
        let (role, EntityRef::Face(face)) = Self::topology(face)? else {
            return None;
        };
        crate::topology::face::p2::set_uv_domain(self.body_mut(role), face, &domain).ok()
    }
    /// Current Face Surface getter, distinct from a captured original binding.
    #[must_use]
    pub fn face_surface(&self, face: FilletObject) -> Option<Option<FilletObject>> {
        let (role, EntityRef::Face(face)) = Self::topology(face)? else {
            return None;
        };
        Some(
            self.body(role)
                .face(face)
                .ok()?
                .surface
                .as_ref()
                .map(|_| FilletObject::FaceSurface(role, face)),
        )
    }
    /// Find the actual edge use belonging to a Face in the same body.
    /// # Errors
    /// Invalid Edge/Face handles or topology walk failures.
    pub fn edge_edgeuse_of_face(
        &self,
        edge: FilletObject,
        face: FilletObject,
    ) -> Result<Option<FilletObject>> {
        let (role, EntityRef::Edge(edge)) =
            Self::topology(edge).ok_or_else(|| invalid("unknown Edge role"))?
        else {
            return Err(invalid("handle is not an Edge"));
        };
        let (face_role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        if role != face_role {
            return Ok(None);
        }
        Ok(
            crate::topology::edge::edgeuse_of_face(self.body(role), edge, Some(face))?
                .map(|eu| Self::handle(role, EntityRef::Edgeuse(eu))),
        )
    }
    /// Test connectivity through the actual Edge topology.
    /// # Errors
    /// Invalid handles or topology walk failures.
    pub fn edge_is_connected_to_face(
        &self,
        edge: FilletObject,
        face: FilletObject,
    ) -> Result<bool> {
        let (role, EntityRef::Edge(edge)) =
            Self::topology(edge).ok_or_else(|| invalid("unknown Edge role"))?
        else {
            return Err(invalid("handle is not an Edge"));
        };
        let (face_role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        if role != face_role {
            return Ok(false);
        }
        crate::topology::edge::is_connected_to_face(self.body(role), edge, Some(face))
    }
    /// Common edges of actual same-body vertices.
    /// # Errors
    /// Invalid/cross-body operands or topology walk failures.
    pub fn vertex_common_edges(
        &self,
        first: FilletObject,
        second: FilletObject,
    ) -> Result<Vec<FilletObject>> {
        let (role, EntityRef::Vertex(first)) =
            Self::topology(first).ok_or_else(|| invalid("unknown Vertex role"))?
        else {
            return Err(invalid("handle is not a Vertex"));
        };
        let (other, EntityRef::Vertex(second)) =
            Self::topology(second).ok_or_else(|| invalid("unknown Vertex role"))?
        else {
            return Err(invalid("handle is not a Vertex"));
        };
        if role != other {
            return Err(invalid("vertices belong to different bodies"));
        }
        Ok(
            crate::topology::vertex::common_edges(self.body(role), first, Some(second), None)?
                .into_iter()
                .map(|edge| Self::handle(role, EntityRef::Edge(edge)))
                .collect(),
        )
    }
    /// The edge of an actual face between the same-body vertices `start` and `end` that
    /// is proved to be `curve` over `interval` within `tolerance` plus its own
    /// ([`crate::geom::tools::find_edge_proved_along`]); `crossing` is the face whose
    /// surface cuts `face` in the curve, if any.
    /// # Errors
    /// Invalid/cross-body operands, topology walks and the proof's cancellation.
    #[allow(clippy::too_many_arguments)] // the search's in-params
    pub fn face_edge_proved_along(
        &self,
        k: &crate::Kernel,
        face: FilletObject,
        start: FilletObject,
        end: FilletObject,
        curve: &Curve,
        interval: crate::geom::extent1d::Extent1d,
        tolerance: f64,
        crossing: Option<FilletObject>,
    ) -> Result<Option<FilletObject>> {
        let (role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        let vertex = |object| match Self::topology(object) {
            Some((r, EntityRef::Vertex(v))) if r == role => Ok(v),
            _ => Err(invalid("handle is not a Vertex of the face's body")),
        };
        let (start, end) = (vertex(start)?, vertex(end)?);
        let body = self.body(role);
        let crossing = match crossing.and_then(Self::topology) {
            Some((other, EntityRef::Face(f))) => {
                crate::topology::face::p2::surface(self.body(other), f)?
            }
            _ => None,
        };
        let edges = crate::topology::face::p4::edges(body, face, None, false, None)?;
        let query = crate::geom::tools::CoincidentEdgeQuery {
            start_vertex: start,
            end_vertex: end,
            curve,
            curve_owner: None,
            interval,
            tolerance,
        };
        Ok(
            crate::geom::tools::find_edge_proved_along(k, body, face, &query, &edges, crossing)?
                .and_then(|found| edges.get(found))
                .map(|&edge| Self::handle(role, EntityRef::Edge(edge))),
        )
    }
    /// `SmTools::FindCoincidentEdge` over an actual face's edges (`SmFace::GetEdges`):
    /// its first edge between the same-body vertices `start` and `end` along `curve`
    /// within `tolerance`, with the sampled maximum deviation (#16937).
    /// # Errors
    /// Invalid/cross-body operands, topology walks and the search's evaluations.
    #[allow(clippy::too_many_arguments)] // FindCoincidentEdge's in-params
    pub fn face_coincident_edge(
        &self,
        k: &crate::Kernel,
        face: FilletObject,
        start: FilletObject,
        end: FilletObject,
        curve: &Curve,
        interval: crate::geom::extent1d::Extent1d,
        tolerance: f64,
    ) -> Result<Option<(FilletObject, f64)>> {
        let (role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        let vertex = |object| match Self::topology(object) {
            Some((r, EntityRef::Vertex(v))) if r == role => Ok(v),
            _ => Err(invalid("handle is not a Vertex of the face's body")),
        };
        let (start, end) = (vertex(start)?, vertex(end)?);
        let body = self.body(role);
        let edges = crate::topology::face::p4::edges(body, face, None, false, None)?;
        let query = crate::geom::tools::CoincidentEdgeQuery {
            start_vertex: start,
            end_vertex: end,
            curve,
            curve_owner: None,
            interval,
            tolerance,
        };
        Ok(
            crate::geom::tools::find_coincident_edge(k, body, &query, &edges, 0)?.and_then(
                |found| {
                    let edge = *edges.get(found.index)?;
                    Some((
                        Self::handle(role, EntityRef::Edge(edge)),
                        found.max_deviation,
                    ))
                },
            ),
        )
    }
    /// Classify against the actual B-rep with its existing proven-owner query provider.
    /// # Errors
    /// Invalid body handle or the original point-query failure.
    pub fn brep_point_3d_classify(
        &mut self,
        k: &crate::Kernel,
        body: FilletObject,
        point: Point3,
        tolerance: f64,
        boundary_intersections: bool,
    ) -> Result<crate::intersect::point_class::PointClassification<FilletObject>> {
        let (role, EntityRef::Brep(_)) =
            Self::topology(body).ok_or_else(|| invalid("unknown B-rep role"))?
        else {
            return Err(invalid("handle is not a B-rep"));
        };
        let body = self.body_mut(role);
        let serial = u32::try_from(
            body.notify_serial()
                .ok_or_else(|| invalid("missing issued B-rep identity"))?,
        )
        .map_err(|_| invalid("B-rep identity is outside query ID range"))?;
        let query =
            crate::query::brep::BrepQuery::of_brep_with_id(BrepId::from_index(serial), body);
        query
            .point_3d_classify(k, body, point, tolerance, boundary_intersections)?
            .map_objects(&mut |entity| Ok(Self::handle(role, entity)))
    }
    /// Evaluate the actual edge-use binormal with native FALSE/default options.
    /// # Errors
    /// Invalid edge-use handle or the original evaluator failure.
    pub fn edgeuse_evaluate_binormal(
        &mut self,
        k: &crate::Kernel,
        edgeuse: FilletObject,
        parameter: f64,
    ) -> Result<crate::math::Vec3> {
        let (role, EntityRef::Edgeuse(edgeuse)) =
            Self::topology(edgeuse).ok_or_else(|| invalid("unknown Edgeuse role"))?
        else {
            return Err(invalid("handle is not an Edgeuse"));
        };
        Ok(crate::topology::edgeuse::p3::evaluate_binormal(
            k,
            self.body_mut(role),
            edgeuse,
            parameter,
            false,
            &crate::topology::edgeuse::p3::BinormalOptions::default(),
        )?
        .binormal)
    }
    /// Classify against an actual Face and retain lazy UV/gap edits on every result.
    /// # Errors
    /// Invalid owning Face, query failure or query-state synchronization failure.
    pub fn face_curve_on_classify_mut(
        &mut self,
        k: &crate::Kernel,
        face: FilletObject,
        do_point_classify: bool,
        cc: &mut crate::intersect::curve_class::CurveClassification<FilletObject>,
    ) -> Result<bool> {
        query::classify(self, k, face, do_point_classify, cc)
    }
    /// Calculate the actual (including partial) trim-derived UV domain.
    /// # Errors
    /// Invalid owning Face or a genuine missing lower capability.
    pub fn face_trim_uv_domain(
        &mut self,
        k: &crate::Kernel,
        face: FilletObject,
    ) -> Result<crate::geom::extent2d::Extent2d> {
        let (role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        let body = self.body_mut(role);
        body.face(face)?;
        let mut output = crate::topology::face::p1::UvDomainFromTrim {
            domain: crate::geom::extent2d::Extent2d::new(),
            max_uv_loop_gap: 0.0,
            second_max_uv_loop_gap: 0.0,
        };
        let result = crate::topology::face::p1::calculate_uv_domain_from_uv_trim_curves_into(
            k,
            body,
            face,
            true,
            false,
            false,
            &mut output,
        );
        if let Err(error) = result {
            if error.is_unported_or_cancelled() {
                return Err(error);
            }
        }
        Ok(output.domain)
    }
    /// Classify UV on the actual Face using native ignored ordinary-status semantics.
    /// # Errors
    /// Invalid owning Face or a genuine missing lower capability.
    pub fn face_point_classify_uv(
        &mut self,
        k: &crate::Kernel,
        face: FilletObject,
        uv: crate::math::Point2,
        tolerance: f64,
    ) -> Result<crate::intersect::point_class::PointClassType> {
        let (role, EntityRef::Face(face)) =
            Self::topology(face).ok_or_else(|| invalid("unknown Face role"))?
        else {
            return Err(invalid("handle is not a Face"));
        };
        let body = self.body_mut(role);
        body.face(face)?;
        let mut output = crate::intersect::point_class::PointClassification::new(tolerance);
        let result = crate::query::face::p2::point_classify(
            k,
            body,
            face,
            uv,
            &mut output,
            crate::query::face::p2::PointClassifyOptions {
                src_zone_tol_3d: tolerance,
                do_boundary_intersections: true,
                use_uv_classification: true,
                ..crate::query::face::p2::PointClassifyOptions::default()
            },
        );
        if let Err(error) = result {
            if error.is_unported_or_cancelled() {
                return Err(error);
            }
        }
        Ok(output.point_class())
    }
    fn body(&self, role: InsertionBody) -> &Brep {
        match role {
            InsertionBody::Target => self.target,
            InsertionBody::Pseudo => self.pseudo.brep(),
            InsertionBody::Intermediate => self.intermediate,
        }
    }
    fn body_mut(&mut self, role: InsertionBody) -> &mut Brep {
        match role {
            InsertionBody::Target => self.target,
            InsertionBody::Pseudo => self.pseudo.brep_mut(),
            InsertionBody::Intermediate => self.intermediate,
        }
    }
    fn body_identity(&self, role: InsertionBody) -> Result<ObjectRef> {
        let serial = self
            .body(role)
            .notify_serial()
            .ok_or_else(|| invalid("insertion body has no issued identity"))?;
        Ok(topology_ref(serial, EntityRef::Brep(BrepId::from_index(0))))
    }
    fn topology(object: FilletObject) -> Option<(InsertionBody, EntityRef)> {
        match object {
            FilletObject::Body(FilletBody::Target) => Some((
                InsertionBody::Target,
                EntityRef::Brep(BrepId::from_index(0)),
            )),
            FilletObject::Body(FilletBody::Pseudo) => Some((
                InsertionBody::Pseudo,
                EntityRef::Brep(BrepId::from_index(0)),
            )),
            FilletObject::IntermediateBrep => Some((
                InsertionBody::Intermediate,
                EntityRef::Brep(BrepId::from_index(0)),
            )),
            FilletObject::Topology(FilletBody::Target, e) => Some((InsertionBody::Target, e)),
            FilletObject::Topology(FilletBody::Pseudo, e) => Some((InsertionBody::Pseudo, e)),
            FilletObject::IntermediateTopology(e) => Some((InsertionBody::Intermediate, e)),
            _ => None,
        }
    }
    fn handle(role: InsertionBody, entity: EntityRef) -> FilletObject {
        if matches!(entity, EntityRef::Brep(_)) {
            return match role {
                InsertionBody::Target => FilletObject::Body(FilletBody::Target),
                InsertionBody::Pseudo => FilletObject::Body(FilletBody::Pseudo),
                InsertionBody::Intermediate => FilletObject::IntermediateBrep,
            };
        }
        match role {
            InsertionBody::Target => FilletObject::Topology(FilletBody::Target, entity),
            InsertionBody::Pseudo => FilletObject::Topology(FilletBody::Pseudo, entity),
            InsertionBody::Intermediate => FilletObject::IntermediateTopology(entity),
        }
    }
    fn role_of(&self, brep: &Brep) -> Option<InsertionBody> {
        [
            InsertionBody::Target,
            InsertionBody::Pseudo,
            InsertionBody::Intermediate,
        ]
        .into_iter()
        .find(|&role| std::ptr::eq(self.body(role), brep))
    }
    /// Capture the original Surface through its real Context identity slot.
    /// # Errors
    /// Missing actual Surface or unavailable identity issuance.
    pub fn capture_surface(
        &mut self,
        context: &mut Context,
        role: InsertionBody,
        face: FaceId,
    ) -> Result<SurfaceBinding> {
        SurfaceBinding::capture_in_body(context, self.body_mut(role), role, face)
    }
    /// Resolve that same Surface instance; a replacement in the Face slot fails.
    /// # Errors
    /// Foreign body, deleted Face/Surface or replaced geometry identity.
    pub fn bound_surface(&self, binding: SurfaceBinding) -> Result<&Surface> {
        binding.resolve_in_body(self.body(binding.role))
    }
    /// `SmSurface::GetFace()` of a bound face-slot surface: its owner when that is a
    /// Face, `None` for no owner or an owner of another kind.
    /// # Errors
    /// Missing original Surface, or an owner no insertion body resolves to one
    /// entity.
    pub fn surface_face(&self, binding: SurfaceBinding) -> Result<Option<FilletObject>> {
        self.face_slot_surface_face(self.bound_surface(binding)?)
    }
    /// `SmSurface::GetFace()` of a surface held in an insertion body's face slot (a
    /// bound original or a face's current surface).
    /// # Errors
    /// An owner no insertion body resolves to one entity.
    fn face_slot_surface_face(&self, surface: &Surface) -> Result<Option<FilletObject>> {
        let Some(owner) = surface.owner() else {
            return Ok(None);
        };
        match self.owner_binding(owner) {
            Some((role, entity @ EntityRef::Face(_))) => Ok(Some(Self::handle(role, entity))),
            // Not `IsKindOf(SmFace_TYPE)` and not a surface: the owner walk stops.
            Some(_) => Ok(None),
            // A face-slot surface is owned by its own face (`SetSurface` sets the
            // owner, and the face's B-rep is one of the insertion bodies): an owner no
            // insertion body resolves (another B-rep's, a geometry's or an ambiguous
            // key) has no upstream counterpart.
            None => Err(invalid(
                "face-slot Surface owner outside the insertion bodies",
            )),
        }
    }
    fn owner_binding(&self, owner: ObjectRef) -> Option<(InsertionBody, EntityRef)> {
        let mut found = None;
        for role in [
            InsertionBody::Target,
            InsertionBody::Pseudo,
            InsertionBody::Intermediate,
        ] {
            let body = self.body(role);
            let serial = body.notify_serial()?;
            let canonical = body
                .faces()
                .ids()
                .map(EntityRef::Face)
                .chain(body.edges().ids().map(EntityRef::Edge))
                .chain(body.vertices().ids().map(EntityRef::Vertex));
            let mut matches = Vec::new();
            for entity in canonical {
                if topology_ref(serial, entity) == owner {
                    matches.push(entity);
                }
            }
            for (&entity, &producer) in body.geometry_owner_keys() {
                let live = match entity {
                    EntityRef::Face(id) => body.face(id).is_ok(),
                    EntityRef::Edge(id) => body.edge(id).is_ok(),
                    _ => false,
                };
                if live && producer == owner && !matches.contains(&entity) {
                    matches.push(entity);
                }
            }
            for entity in matches {
                if found.is_some_and(|actual| actual != (role, entity)) {
                    return None;
                }
                found = Some((role, entity));
            }
        }
        found
    }
}

/// The insertion role of a body-qualified geometry handle. A second base B-rep is
/// never one of an insertion view's bodies (its rails merge with it as the target).
fn insertion_role(body: FilletBody) -> Option<InsertionBody> {
    match body {
        FilletBody::Target => Some(InsertionBody::Target),
        FilletBody::Pseudo => Some(InsertionBody::Pseudo),
        FilletBody::SecondBase => None,
    }
}

impl ClassGeometry<FilletObject> for InsertionGeometry<'_> {
    fn curve(&self, object: FilletObject) -> Option<&Curve> {
        match object {
            FilletObject::InsertionCurve(binding) => self.curves.as_ref()?.get(binding),
            FilletObject::Curve(body, edge) => self
                .body(insertion_role(body)?)
                .edge(edge)
                .ok()?
                .curve
                .as_ref(),
            FilletObject::IntermediateCurve(edge) => {
                self.intermediate.edge(edge).ok()?.curve.as_ref()
            }
            FilletObject::UvCurve(body, eu) => self
                .body(insertion_role(body)?)
                .edgeuse(eu)
                .ok()?
                .uv_trim_curve
                .as_ref(),
            FilletObject::IntermediateUvCurve(eu) => {
                self.intermediate.edgeuse(eu).ok()?.uv_trim_curve.as_ref()
            }
            _ => None,
        }
    }
    fn surface(&self, object: FilletObject) -> Option<&Surface> {
        match object {
            FilletObject::Surface(binding) => self.bound_surface(binding).ok(),
            FilletObject::FaceSurface(role, face) => {
                self.body(role).face(face).ok()?.surface.as_ref()
            }
            _ => None,
        }
    }
    fn volume(&self, _: FilletObject) -> Option<&Volume> {
        None
    }
    fn point(&self, object: FilletObject) -> Option<Point3> {
        let (role, EntityRef::Vertex(vertex)) = Self::topology(object)? else {
            return None;
        };
        Some(self.body(role).vertex(vertex).ok()?.point)
    }
    fn classification_vertex_point(&self, object: FilletObject) -> Option<Point3> {
        self.point(object)
    }
    fn topology_zone_tol_3d(&self, object: FilletObject) -> Option<f64> {
        let (role, entity) = Self::topology(object)?;
        let body = self.body(role);
        match entity {
            EntityRef::Vertex(id) => Some(body.vertex(id).ok()?.tolerance),
            EntityRef::Edge(id) => Some(body.edge(id).ok()?.tolerance),
            EntityRef::Face(id) => Some(body.face(id).ok()?.tolerance),
            EntityRef::Edgeuse(id) => Some(body.edge(body.edgeuse(id).ok()?.edge?).ok()?.tolerance),
            _ => None,
        }
    }
    fn topology_entity(&self, object: FilletObject) -> Option<(&Brep, EntityRef)> {
        let (role, entity) = Self::topology(object)?;
        Some((self.body(role), entity))
    }
    fn topology_handle_in(&self, brep: &Brep, entity: EntityRef) -> Option<FilletObject> {
        Some(Self::handle(self.role_of(brep)?, entity))
    }
    fn owner_entity(&self, owner: ObjectRef) -> Option<(&Brep, EntityRef)> {
        let (role, entity) = self.owner_binding(owner)?;
        Some((self.body(role), entity))
    }
    fn brep_id(&self, brep: &Brep) -> Option<BrepId> {
        self.role_of(brep)?;
        Some(BrepId::from_index(
            u32::try_from(brep.notify_serial()?).ok()?,
        ))
    }
}
impl ClassGeometryMut<FilletObject> for InsertionGeometry<'_> {
    fn set_filleting_edge_curve(&mut self, object: FilletObject, curve: Curve) -> Result<()> {
        self.replace_filleting_curve(object, curve)
    }
    fn curve_mut(&mut self, object: FilletObject) -> Option<&mut Curve> {
        match object {
            FilletObject::InsertionCurve(binding) => self.curves.as_mut()?.get_mut(binding),
            FilletObject::Curve(body, edge) => self
                .body_mut(insertion_role(body)?)
                .edge_mut(edge)
                .ok()?
                .curve
                .as_mut(),
            FilletObject::IntermediateCurve(edge) => {
                self.intermediate.edge_mut(edge).ok()?.curve.as_mut()
            }
            FilletObject::UvCurve(body, eu) => self
                .body_mut(insertion_role(body)?)
                .edgeuse_mut(eu)
                .ok()?
                .uv_trim_curve
                .as_mut(),
            FilletObject::IntermediateUvCurve(eu) => self
                .intermediate
                .edgeuse_mut(eu)
                .ok()?
                .uv_trim_curve
                .as_mut(),
            _ => None,
        }
    }
    fn topology_entity_mut(&mut self, object: FilletObject) -> Option<(&mut Brep, EntityRef)> {
        let (role, entity) = Self::topology(object)?;
        Some((self.body_mut(role), entity))
    }
}

impl ProtoGeometry<FilletObject> for InsertionGeometry<'_> {
    fn curve_mut(&mut self, object: FilletObject) -> Option<&mut Curve> {
        ClassGeometryMut::curve_mut(self, object)
    }
}

impl ProtoTopology<FilletObject> for InsertionGeometry<'_> {
    fn vertex_use_faces(&self, vertex: FilletObject) -> Result<Vec<Option<FilletObject>>> {
        let (role, entity) =
            Self::topology(vertex).ok_or_else(|| invalid("unknown topology role"))?;
        Ok(ProtoTopology::vertex_use_faces(self.body(role), entity)?
            .into_iter()
            .map(|value| value.map(|entity| Self::handle(role, entity)))
            .collect())
    }
    fn edge_use_faces(&self, edge: FilletObject) -> Result<Vec<Option<FilletObject>>> {
        let (role, entity) =
            Self::topology(edge).ok_or_else(|| invalid("unknown topology role"))?;
        Ok(ProtoTopology::edge_use_faces(self.body(role), entity)?
            .into_iter()
            .map(|value| value.map(|entity| Self::handle(role, entity)))
            .collect())
    }
    fn edge_start_vertex(&self, edge: FilletObject) -> Result<Option<FilletObject>> {
        let (role, entity) =
            Self::topology(edge).ok_or_else(|| invalid("unknown topology role"))?;
        Ok(ProtoTopology::edge_start_vertex(self.body(role), entity)?
            .map(|entity| Self::handle(role, entity)))
    }
    fn edge_other_vertex(
        &self,
        edge: FilletObject,
        vertex: Option<FilletObject>,
    ) -> Result<Option<FilletObject>> {
        let (role, entity) =
            Self::topology(edge).ok_or_else(|| invalid("unknown topology role"))?;
        let vertex = vertex
            .map(|vertex| {
                let (other_role, vertex) =
                    Self::topology(vertex).ok_or_else(|| invalid("unknown vertex role"))?;
                if role != other_role {
                    return Err(invalid("edge and vertex belong to different bodies"));
                }
                Ok(vertex)
            })
            .transpose()?;
        Ok(
            ProtoTopology::edge_other_vertex(self.body(role), entity, vertex)?
                .map(|entity| Self::handle(role, entity)),
        )
    }
    fn vertex_point(&self, vertex: FilletObject) -> Result<Point3> {
        let (role, entity) =
            Self::topology(vertex).ok_or_else(|| invalid("unknown topology role"))?;
        ProtoTopology::vertex_point(self.body(role), entity)
    }
    fn edge_brep(&self, edge: FilletObject) -> Result<Option<ObjectKey>> {
        let (role, entity) =
            Self::topology(edge).ok_or_else(|| invalid("unknown topology role"))?;
        let actual_body = ProtoTopology::edge_brep(self.body(role), entity)?;
        actual_body
            .map(|_| self.body_identity(role).map(|identity| identity.key))
            .transpose()
    }
    fn edge_faces(&self, edge: FilletObject) -> Result<Vec<FilletObject>> {
        let (role, entity) =
            Self::topology(edge).ok_or_else(|| invalid("unknown topology role"))?;
        Ok(ProtoTopology::edge_faces(self.body(role), entity)?
            .into_iter()
            .map(|entity| Self::handle(role, entity))
            .collect())
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
