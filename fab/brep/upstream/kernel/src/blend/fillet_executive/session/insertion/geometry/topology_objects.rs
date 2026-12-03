//! Topology-solver geometry access over the retained insertion objects.
//!
//! Cache trees need a body-qualified storage authority, not raw arena IDs. Their
//! existing unsupported default remains until that authority is supplied.
//!
//! Owners (`SmCurve::GetEdge`, `SmSurface::GetFace`, `SmSurface::GetOwner`) are
//! [`ObjectRef`]s resolved against the insertion objects. `GetEdge` walks
//! [`Curve::edge`]: a generated curve's owner is the retained curve with that issued
//! identity (an edge, edge-use or operation-owned curve), an edge use's owner is its
//! edge (`SmEdgeuse::GetEdge`). An edge use is named by its body-qualified identity,
//! or by its body's naming scheme (`SetUVTrimCurve`'s owner) within the body of the
//! curve being walked. A link no insertion object resolves to one object, and an edge
//! or surface owner no insertion body holds, have no upstream counterpart (the owners
//! are the bodies' own topology and curves) and are `InvalidInput`. The surfaces are
//! face-slot surfaces, owned by their own face, so `GetFace` and `GetOwner` stop at a
//! face as upstream does.

use super::{
    insertion_role, invalid, ClassGeometry, Curve, EntityRef, FilletObject, InsertionBody,
    InsertionGeometry, Result, Surface,
};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::object::{ObjectRef, ShapeMember};
use crate::intersect::topology_solver::p1::TopologyObjects;
use crate::math::Point3;
use crate::topology::brep::p3::topology_ref;
use crate::topology::{Brep, FaceId};

const ROLES: [InsertionBody; 3] = [
    InsertionBody::Target,
    InsertionBody::Pseudo,
    InsertionBody::Intermediate,
];

impl InsertionGeometry<'_> {
    /// The body that holds a retained curve handle (`None` for an operation-owned copy).
    fn curve_scope(object: FilletObject) -> Option<InsertionBody> {
        match object {
            FilletObject::Curve(body, _) | FilletObject::UvCurve(body, _) => insertion_role(body),
            FilletObject::IntermediateCurve(_) | FilletObject::IntermediateUvCurve(_) => {
                Some(InsertionBody::Intermediate)
            }
            _ => None,
        }
    }
    /// The owner of one intermediate link of `SmCurve::GetEdge`'s walk: a generated
    /// curve's `GetOwner()` or an edge use's edge. `scope` is the body of the object
    /// last walked and becomes that of the link.
    /// # Errors
    /// `InvalidInput` when no insertion object, or more than one, has the link's
    /// identity.
    fn owner_link(
        &self,
        link: ObjectRef,
        scope: &mut Option<InsertionBody>,
    ) -> Result<Option<ObjectRef>> {
        let unresolved = || invalid("curve owner outside the insertion objects");
        let mut found: Option<(Option<InsertionBody>, Option<ObjectRef>)> = None;
        let mut take = |at: Option<InsertionBody>, owner: Option<ObjectRef>| {
            let ambiguous = found.is_some();
            found = Some((at, owner));
            !ambiguous
        };
        if crate::curve::curve::p2::is_curve_class(link.type_code) {
            let named = |curve: &Curve| {
                curve.notify_key() == Some(link.key) && curve.type_code() == link.type_code
            };
            for role in ROLES {
                let body = self.body(role);
                let edge_curves = body.edges().iter().filter_map(|(_, e)| e.curve.as_ref());
                let uv_curves = body
                    .edgeuses()
                    .iter()
                    .filter_map(|(_, eu)| eu.uv_trim_curve.as_ref());
                for curve in edge_curves.chain(uv_curves).filter(|c| named(c)) {
                    if !take(Some(role), curve.owner()) {
                        return Err(unresolved());
                    }
                }
            }
            for curve in self
                .curves
                .iter()
                .flat_map(|c| c.live())
                .filter(|c| named(c))
            {
                if !take(None, curve.owner()) {
                    return Err(unresolved());
                }
            }
        } else if link.type_code == crate::topology::loopuse::EDGEUSE_TYPE {
            for role in ROLES {
                let body = self.body(role);
                let serial = body.notify_serial().ok_or_else(unresolved)?;
                for (eu, record) in body.edgeuses().iter() {
                    let canonical = topology_ref(serial, EntityRef::Edgeuse(eu)) == link;
                    let named = *scope == Some(role)
                        && crate::topology::edgeuse::p1::owner_ref_in(body, eu) == link;
                    if (canonical || named)
                        && !take(
                            Some(role),
                            record
                                .edge
                                .map(|edge| topology_ref(serial, EntityRef::Edge(edge))),
                        )
                    {
                        return Err(unresolved());
                    }
                }
            }
        }
        let (at, owner) = found.ok_or_else(unresolved)?;
        *scope = at;
        Ok(owner)
    }
}

impl TopologyObjects<FilletObject> for InsertionGeometry<'_> {
    fn curve(&self, object: FilletObject) -> Result<&Curve> {
        ClassGeometry::curve(self, object).ok_or_else(|| invalid("not an actual Curve handle"))
    }
    fn analytic_curve_handle(&self, _curve: FilletObject) -> Option<FilletObject> {
        // No independent replacement Curve is installed in the operation's store.
        None
    }
    fn vertex_point(&self, vertex: FilletObject) -> Result<Point3> {
        ClassGeometry::point(self, vertex).ok_or_else(|| invalid("not an actual Vertex handle"))
    }
    fn vertex_tolerance(&self, vertex: FilletObject) -> Result<f64> {
        let (role, EntityRef::Vertex(vertex)) =
            Self::topology(vertex).ok_or_else(|| invalid("unknown Vertex role"))?
        else {
            return Err(invalid("handle is not a Vertex"));
        };
        crate::topology::vertex::tolerance(self.body(role), vertex)
    }
    fn curve_edge(&self, object: FilletObject) -> Result<Option<FilletObject>> {
        let curve = TopologyObjects::curve(self, object)?;
        let Some(owner) = curve.owner() else {
            return Ok(None);
        };
        if let Some((role, entity @ EntityRef::Edge(_))) = self.owner_binding(owner) {
            return Ok(Some(Self::handle(role, entity)));
        }
        // SmCurve::GetEdge: iter nested owned curves (GenCurves) and edge uses (UV
        // trim curves) until a curve owned by an Edge is found
        let mut scope = Self::curve_scope(object);
        let mut failure = None;
        let edge = curve.edge(|link| match self.owner_link(link, &mut scope) {
            Ok(next) => next,
            Err(error) => {
                failure = Some(error);
                None
            }
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        let Some(edge) = edge else {
            return Ok(None);
        };
        match self.owner_binding(edge) {
            Some((role, entity @ EntityRef::Edge(_))) => Ok(Some(Self::handle(role, entity))),
            _ => Err(invalid("curve owner Edge outside the insertion bodies")),
        }
    }
    fn edge_curve(&self, edge: FilletObject) -> Result<Option<FilletObject>> {
        InsertionGeometry::edge_curve(self, edge)
            .ok_or_else(|| invalid("not an actual Edge handle"))
    }
    fn edge_interval(&self, edge: FilletObject) -> Result<Extent1d> {
        InsertionGeometry::edge_interval(self, edge)
            .ok_or_else(|| invalid("not an actual Edge interval"))
    }
    fn edge_tolerance(&self, edge: FilletObject) -> Result<f64> {
        let (role, EntityRef::Edge(edge)) =
            Self::topology(edge).ok_or_else(|| invalid("unknown Edge role"))?
        else {
            return Err(invalid("handle is not an Edge"));
        };
        crate::topology::edge::tolerance(self.body(role), edge)
    }
    fn surface_face(&self, surface: FilletObject) -> Result<Option<FilletObject>> {
        if let FilletObject::Surface(binding) = surface {
            return InsertionGeometry::surface_face(self, binding);
        }
        let surface = TopologyObjects::surface(self, surface)?;
        self.face_slot_surface_face(surface)
    }
    fn face_surface(&self, face: FilletObject) -> Result<FilletObject> {
        InsertionGeometry::face_surface(self, face)
            .ok_or_else(|| invalid("not an actual Face handle"))?
            .ok_or_else(|| match InsertionGeometry::topology(face) {
                Some((_, EntityRef::Face(id))) => super::face_without_surface(id),
                _ => invalid("not an actual Face handle"),
            })
    }
    fn surface(&self, object: FilletObject) -> Result<&Surface> {
        if let FilletObject::Surface(binding) = object {
            return self.bound_surface(binding);
        }
        ClassGeometry::surface(self, object).ok_or_else(|| invalid("not an actual Surface handle"))
    }
    fn face_uv_domain(&self, face: FilletObject) -> Result<Extent2d> {
        InsertionGeometry::face_uv_domain(self, face)
            .ok_or_else(|| invalid("not an actual Face domain"))
    }
    fn face_tolerance(&self, face: FilletObject) -> Result<f64> {
        let (body, face) = TopologyObjects::face_entity(self, face)
            .ok_or_else(|| invalid("not an actual Face handle"))?;
        crate::topology::face::p2::tolerance(body, face)
    }
    fn face_entity(&self, face: FilletObject) -> Option<(&Brep, FaceId)> {
        let (role, EntityRef::Face(face)) = Self::topology(face)? else {
            return None;
        };
        let body = self.body(role);
        body.face(face).ok()?;
        Some((body, face))
    }
    fn surface_owner(&self, object: FilletObject) -> Result<Option<FilletObject>> {
        let surface = TopologyObjects::surface(self, object)?;
        let Some(owner) = surface.owner() else {
            return Ok(None);
        };
        self.owner_binding(owner)
            .map(|(role, entity)| Some(Self::handle(role, entity)))
            .ok_or_else(|| invalid("face-slot Surface owner outside the insertion bodies"))
    }
    fn object_zone_tol_3d(&self, k: &crate::Kernel, object: FilletObject) -> Result<f64> {
        if let Some((role, EntityRef::Brep(_))) = Self::topology(object) {
            return Ok(self.body(role).tolerance());
        }
        crate::intersect::point_class::object_zone_tol_3d(k, self, Some(object))
    }
    fn shape_member(&self, _object: FilletObject) -> ShapeMember {
        // ShapeMember has no body role. No body-qualified tree is installed yet.
        ShapeMember::Other
    }
}

#[cfg(test)]
#[path = "topology_objects_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
