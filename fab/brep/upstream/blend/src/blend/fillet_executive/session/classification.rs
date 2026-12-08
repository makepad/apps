//! Borrowed target/pseudo geometry for the executive's attached rail classifications.

use crate::blend::fillet_classification::{FilletBody, FilletClassObject};
use crate::curve::curve::Curve;
use crate::error::EntityRef;
use crate::geom::object::ObjectRef;
use crate::intersect::point_class::ClassGeometry;
use crate::math::Point3;
use crate::query::face::p2::CurveOnClassifyObjects;
use crate::surface::surface::Surface;
use crate::surface::volume::Volume;
use crate::topology::{Brep, BrepId, EdgeId, EdgeuseId, FaceId, LoopId, VertexId, VertexuseId};

/// Each body is borrowed from the same live session during the classification loan.
/// No indexed/legacy handles are accepted by this production provider.
/// `second` is a surface/surface fillet's second base B-rep when it is not the
/// target; `classified` names the body whose face is being classified (the target
/// outside a second rail's classification).
pub(super) struct Objects<'a> {
    pub target: &'a Brep,
    pub pseudo: &'a Brep,
    pub second: Option<&'a Brep>,
    pub classified: FilletBody,
    /// The curves of [`FilletClassObject::FreeCurve`] handles: a 3D curve and its UV
    /// curve in no body.
    pub free: [Option<&'a Curve>; 2],
}

impl<'a> Objects<'a> {
    /// The target and pseudo bodies, classifying a target face.
    pub(super) fn new(target: &'a Brep, pseudo: &'a Brep) -> Self {
        Self {
            target,
            pseudo,
            second: None,
            classified: FilletBody::Target,
            free: [None, None],
        }
    }

    fn body(&self, body: FilletBody) -> &Brep {
        match body {
            FilletBody::Target => self.target,
            FilletBody::Pseudo => self.pseudo,
            // Second-base handles are only issued with a second base present.
            FilletBody::SecondBase => self.second.unwrap_or(self.target),
        }
    }

    fn body_of(&self, brep: &Brep) -> Option<FilletBody> {
        if std::ptr::eq(brep, self.target) {
            Some(FilletBody::Target)
        } else if std::ptr::eq(brep, self.pseudo) {
            Some(FilletBody::Pseudo)
        } else if self.second.is_some_and(|second| std::ptr::eq(brep, second)) {
            Some(FilletBody::SecondBase)
        } else {
            None
        }
    }
}

impl ClassGeometry<FilletClassObject> for Objects<'_> {
    fn curve(&self, object: FilletClassObject) -> Option<&Curve> {
        match object {
            FilletClassObject::Curve(body, edge) => self.body(body).edge(edge).ok()?.curve.as_ref(),
            FilletClassObject::TrimCurve(body, eu) => {
                self.body(body).edgeuse(eu).ok()?.uv_trim_curve.as_ref()
            }
            FilletClassObject::FreeCurve(i) => self.free.get(usize::from(i)).copied().flatten(),
            _ => None,
        }
    }
    fn surface(&self, object: FilletClassObject) -> Option<&Surface> {
        let FilletClassObject::Surface(body, face) = object else {
            return None;
        };
        self.body(body).face(face).ok()?.surface.as_ref()
    }
    fn volume(&self, _: FilletClassObject) -> Option<&Volume> {
        None
    }
    fn point(&self, object: FilletClassObject) -> Option<Point3> {
        let FilletClassObject::Topology(body, EntityRef::Vertex(vertex)) = object else {
            return None;
        };
        Some(self.body(body).vertex(vertex).ok()?.point)
    }
    fn classification_vertex_point(&self, object: FilletClassObject) -> Option<Point3> {
        self.point(object)
    }
    fn topology_zone_tol_3d(&self, object: FilletClassObject) -> Option<f64> {
        let FilletClassObject::Topology(body, entity) = object else {
            return None;
        };
        let brep = self.body(body);
        match entity {
            EntityRef::Vertex(id) => Some(brep.vertex(id).ok()?.tolerance),
            EntityRef::Edge(id) => Some(brep.edge(id).ok()?.tolerance),
            EntityRef::Face(id) => Some(brep.face(id).ok()?.tolerance),
            EntityRef::Edgeuse(id) => Some(brep.edge(brep.edgeuse(id).ok()?.edge?).ok()?.tolerance),
            _ => None,
        }
    }
    fn topology_entity(&self, object: FilletClassObject) -> Option<(&Brep, EntityRef)> {
        let FilletClassObject::Topology(body, entity) = object else {
            return None;
        };
        Some((self.body(body), entity))
    }
    fn topology_handle(&self, entity: EntityRef) -> Option<FilletClassObject> {
        Some(FilletClassObject::Topology(self.classified, entity))
    }
    fn topology_handle_in(&self, brep: &Brep, entity: EntityRef) -> Option<FilletClassObject> {
        Some(FilletClassObject::Topology(self.body_of(brep)?, entity))
    }
    fn brep_id(&self, brep: &Brep) -> Option<BrepId> {
        self.body_of(brep)?;
        // These are the actual distinct serials issued by the kernel constructor,
        // not local topology indices or synthesized offsets between body arenas.
        Some(BrepId::from_index(
            u32::try_from(brep.notify_serial()?).ok()?,
        ))
    }
    fn owner_entity(&self, owner: ObjectRef) -> Option<(&Brep, EntityRef)> {
        for brep in [Some(self.target), Some(self.pseudo), self.second]
            .into_iter()
            .flatten()
        {
            let Some(serial) = brep.notify_serial() else {
                continue;
            };
            let Some(entity) = crate::topology::brep::p3::topology_entity(serial, owner.key) else {
                continue;
            };
            if crate::topology::brep::p3::topology_ref(serial, entity) == owner {
                return Some((brep, entity));
            }
        }
        None
    }
}

impl CurveOnClassifyObjects<FilletClassObject> for Objects<'_> {
    fn face(&self, id: FaceId) -> FilletClassObject {
        FilletClassObject::Topology(self.classified, EntityRef::Face(id))
    }
    fn vertex(&self, id: VertexId) -> FilletClassObject {
        FilletClassObject::Topology(self.classified, EntityRef::Vertex(id))
    }
    fn edge(&self, id: EdgeId) -> FilletClassObject {
        FilletClassObject::Topology(self.classified, EntityRef::Edge(id))
    }
    fn vertexuse(&self, id: VertexuseId) -> FilletClassObject {
        FilletClassObject::Topology(self.classified, EntityRef::Vertexuse(id))
    }
    fn edgeuse(&self, id: EdgeuseId) -> FilletClassObject {
        FilletClassObject::Topology(self.classified, EntityRef::Edgeuse(id))
    }
    fn edge_curve(&self, id: EdgeId) -> FilletClassObject {
        FilletClassObject::Curve(self.classified, id)
    }
    fn trim_curve(&self, id: EdgeuseId) -> FilletClassObject {
        FilletClassObject::TrimCurve(self.classified, id)
    }
    fn face_surface(&self, id: FaceId) -> Option<FilletClassObject> {
        self.body(self.classified).face(id).ok()?.surface.as_ref()?;
        Some(FilletClassObject::Surface(self.classified, id))
    }
    fn loop_id(&self, object: FilletClassObject) -> Option<LoopId> {
        match object {
            FilletClassObject::Topology(body, EntityRef::Loop(id)) if body == self.classified => {
                Some(id)
            }
            _ => None,
        }
    }
}

/// Live retained corner resolution; geometry borrows exist only inside `classify`.
pub(super) struct Context<'a> {
    pub corners: &'a [crate::blend::fillet_corner::p3::FilletCorner],
}

impl crate::blend::fillet_solver::p5::RailClassificationContext for Context<'_> {
    fn rail_curve(&self, edge: EdgeId) -> FilletClassObject {
        FilletClassObject::Curve(FilletBody::Pseudo, edge)
    }
    fn rail_mate_uv_curve(&self, pseudo: &Brep, edgeuse: EdgeuseId) -> Option<FilletClassObject> {
        pseudo.edgeuse(edgeuse).ok()?.uv_trim_curve.as_ref()?;
        Some(FilletClassObject::TrimCurve(FilletBody::Pseudo, edgeuse))
    }
    fn classify(
        &mut self,
        k: &crate::kernel::Kernel,
        target: &mut Brep,
        pseudo: &Brep,
        face: FaceId,
        cc: &mut crate::intersect::curve_class::p1::CurveClassification<FilletClassObject>,
    ) -> crate::error::Result<()> {
        let mut cache = crate::query::face::p2::CurveOnClassifyCache::default();
        let result = {
            let objects = Objects::new(target, pseudo);
            crate::query::face::p2::curve_on_classify_cached(
                k, target, face, &objects, true, cc, true, false, true, &mut cache,
            )
        };
        // Native const queries retain their lazy gap/UV edits, including mutations
        // made before a failed classification. Use the shared query synchronization.
        cache.apply_uv_trim_updates(target)?;
        result.map(|_| ())
    }
    fn classify_free_curve(
        &mut self,
        k: &crate::kernel::Kernel,
        target: &mut Brep,
        pseudo: &Brep,
        face: FaceId,
        curve: &Curve,
        interval: crate::geom::extent1d::Extent1d,
        uv_curve: Option<&Curve>,
        zone_tol_3d: f64,
    ) -> crate::error::Result<
        Vec<crate::intersect::curve_class::p1::CurveInterval<FilletClassObject>>,
    > {
        let mut cc = crate::intersect::curve_class::p1::CurveClassification::new(k);
        cc.reset(
            k,
            &crate::intersect::curve_class::p2::ResetOptions {
                curve: Some(FilletClassObject::FreeCurve(0)),
                interval: Some(interval),
                uv_curve: uv_curve.map(|_| FilletClassObject::FreeCurve(1)),
                zone_tol_3d,
                ..crate::intersect::curve_class::p2::ResetOptions::default()
            },
        )?;
        let mut cache = crate::query::face::p2::CurveOnClassifyCache::default();
        let result = {
            let mut objects = Objects::new(target, pseudo);
            objects.free = [Some(curve), uv_curve];
            crate::query::face::p2::curve_on_classify_cached(
                k, target, face, &objects, true, &mut cc, true, false, true, &mut cache,
            )
        };
        cache.apply_uv_trim_updates(target)?;
        result?;
        Ok(cc.intervals().to_vec())
    }
    fn corner_type(
        &self,
        id: crate::blend::fillet_geom::p1::FilletCornerId,
    ) -> crate::error::Result<crate::blend::fillet_geom::p1::FilletCornerType> {
        self.corners
            .get(id.0 as usize)
            .map(crate::blend::fillet_corner::p3::FilletCorner::corner_type)
            .ok_or_else(|| super::invalid("rollover corner is not live in this session"))
    }
    fn corner_blend_tests(
        &self,
        id: crate::blend::fillet_geom::p1::FilletCornerId,
    ) -> crate::error::Result<(bool, bool)> {
        self.corners
            .get(id.0 as usize)
            .map(|c| (c.meets_itself(), c.is_end_on_end_face()))
            .ok_or_else(|| super::invalid("rollover corner is not live in this session"))
    }
    fn corners(&self) -> crate::blend::fillet_geom::p1::CornerLookup<'_> {
        crate::blend::fillet_geom::p1::CornerLookup::table(self.corners)
    }
}

#[cfg(test)]
#[path = "classification_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
