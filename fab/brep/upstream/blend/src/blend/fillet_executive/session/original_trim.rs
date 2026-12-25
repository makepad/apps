//! Original-face selection using the session's actual topology marks.

use super::{invalid, FilletBody, FilletObject, FilletSession, SessionObjects};
use crate::blend::fillet_executive::p3::{
    FilletExecutive, OriginalSurfaceDeletionAccess, OriginalSurfaceTrimAccess,
};
use crate::blend::fillet_geom::p1::FilletErrorType;
use crate::blend::fillet_geom::p6::{
    TrimOriginalBody, TrimOriginalSurfacesEnv, TrimOriginalSurfacesMarks,
};
use crate::blend::fillet_solver::p5::edge_bounds_material;
use crate::error::blend::BlendFailure;
use crate::error::{EntityRef, Result, SolidError};
use crate::geom::context::{MarkLock, MarkType, ALL_MARKS};
use crate::kernel::Kernel;
use crate::topology::{
    brep::{
        p1,
        p3::{seed_records, topology_ref},
    },
    topology_traverser::Entity,
    FaceId,
};

/// `SmFilletGeom::TrimOriginalSurfaces`'s leaking-trim refusal (smlib d657afa).
const OP_TRIM_LEAK: &str = "blend::fillet_geom::trim_original_surfaces";

/// Face selections before the subsequent native deletion and merge operations.
#[derive(Debug, Default)]
pub struct OriginalSurfaceSelection {
    /// Intermediate faces selected for retention, in discovery order.
    pub kept: Vec<FaceId>,
    /// Target faces selected for deletion, in discovery order.
    pub deleted: Vec<FaceId>,
}

/// Body-qualified face lists retained across selection and deletion failures.
#[derive(Debug, Default)]
pub struct OriginalSurfaceDeletion {
    /// Selected intermediate faces; actual handles may be invalidated by later edits.
    pub kept: Vec<FilletObject>,
    /// Target faces first, then unkept intermediate faces in owning traversal order.
    /// Deleted handles remain diagnostic identities and must not be dereferenced.
    pub deleted: Vec<FilletObject>,
}

struct DeleteAccess<'a, 'target>(&'a mut SessionObjects<'target>);
impl OriginalSurfaceDeletionAccess<FilletObject> for DeleteAccess<'_, '_> {
    fn original_managed_faces(&self, body: FilletObject) -> Result<Vec<FilletObject>> {
        if body != FilletObject::IntermediateBrep {
            return Err(invalid(
                "deletion fillet body is not the actual intermediate",
            ));
        }
        let body = self
            .0
            .intermediate
            .as_ref()
            .ok_or_else(|| invalid("intermediate body is not allocated"))?;
        Ok(p1::faces(body, None)?
            .into_iter()
            .map(|face| FilletObject::IntermediateTopology(EntityRef::Face(face)))
            .collect())
    }
    fn original_delete_faces(
        &mut self,
        k: &mut Kernel,
        intersector: &mut crate::boolean::topology_intersector::p1::TopologyIntersector<
            FilletObject,
        >,
        faces: &[FilletObject],
    ) -> Result<()> {
        crate::geom::context::Context::with_notification_context(k, |k, context| {
            let intermediate = self
                .0
                .intermediate
                .as_mut()
                .ok_or_else(|| invalid("intermediate body is not allocated"))?;
            let mut geometry = super::insertion::geometry::InsertionGeometry::new(
                self.0.target,
                &mut self.0.pseudo,
                intermediate,
            )?
            .with_notifications(
                &mut self.0.insertion_curves,
                super::insertion::geometry::InsertionNotifications {
                    records: &mut self.0.notification_records,
                    attributes: &mut self.0.attributes,
                    context,
                },
            )?;
            intersector.delete_faces(k, &mut geometry, faces, None)
        })?
    }
}

struct TrimMarks<'a> {
    records: &'a mut crate::topology::topology::NotifyRecords,
    fillet_serial: u64,
    target_serial: u64,
}
impl TrimMarks<'_> {
    fn key(&self, body: TrimOriginalBody, entity: Entity) -> crate::geom::attribute::ObjectKey {
        let entity = match entity {
            Entity::Face(id) => EntityRef::Face(id),
            Entity::Edge(id) => EntityRef::Edge(id),
            Entity::Vertex(id) => EntityRef::Vertex(id),
            Entity::Faceuse(id) => EntityRef::Faceuse(id),
            Entity::Vertexuse(id) => EntityRef::Vertexuse(id),
            Entity::Shell(id) => EntityRef::Shell(id),
        };
        topology_ref(
            match body {
                TrimOriginalBody::Fillet => self.fillet_serial,
                TrimOriginalBody::Target => self.target_serial,
            },
            entity,
        )
        .key
    }
}
impl TrimOriginalSurfacesMarks for TrimMarks<'_> {
    fn is_marked(
        &self,
        k: &Kernel,
        body: TrimOriginalBody,
        entity: Entity,
        mark: MarkType,
    ) -> bool {
        self.records
            .get(&self.key(body, entity))
            .is_some_and(|topology| topology.is_marked(&k.context, mark))
    }
    fn mark(&mut self, k: &Kernel, body: TrimOriginalBody, entity: Entity, mark: MarkType) {
        let key = self.key(body, entity);
        self.records.or_default(key).mark(Some(&k.context), mark);
    }
}

struct TrimAccess<'a, 'target> {
    objects: &'a mut SessionObjects<'target>,
    locks: &'a [MarkLock],
    fillet_serial: u64,
}
impl OriginalSurfaceTrimAccess<FilletObject, FaceId> for TrimAccess<'_, '_> {
    fn original_trim_geometries(&self, solver: FilletObject) -> Result<Vec<FilletObject>> {
        let FilletObject::Solver(id) = solver else {
            return Err(invalid("trim solver is not an actual solver"));
        };
        Ok(self
            .objects
            .solver(id)?
            .base()
            .fillet_geoms()
            .into_iter()
            .map(FilletObject::Geometry)
            .collect())
    }
    fn original_trim_geometry(
        &mut self,
        k: &mut Kernel,
        geom: FilletObject,
        kept: &mut Vec<FaceId>,
        deleted: &mut Vec<FaceId>,
        executive: &mut FilletExecutive<FilletObject>,
    ) -> Result<()> {
        let FilletObject::Geometry(geom) = geom else {
            return Err(invalid("trim geometry is not actual geometry"));
        };
        let id = self
            .objects
            .pseudo
            .geom(geom)?
            .fillet_solver()
            .ok_or_else(|| invalid("trim geometry has no actual solver"))?;
        let solver = self
            .objects
            .solvers
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("trim solver is not live"))?
            .base();
        let fillet = self
            .objects
            .intermediate
            .as_mut()
            .ok_or_else(|| invalid("intermediate body is not allocated"))?;
        let mate =
            |edge| match executive
                .intersector
                .brep_mate(Some(FilletObject::IntermediateTopology(EntityRef::Edge(
                    edge,
                )))) {
                Some(FilletObject::Topology(FilletBody::Target, EntityRef::Edge(edge))) => {
                    Some(edge)
                }
                _ => None,
            };
        let key = |edge| topology_ref(self.fillet_serial, EntityRef::Edge(edge));
        let env = TrimOriginalSurfacesEnv {
            brep_mate: &mate,
            fillet_edge_key: &key,
            target_context: Some(0),
        };
        let mut marks = TrimMarks {
            records: &mut self.objects.notification_records,
            fillet_serial: self.fillet_serial,
            target_serial: self.objects.target_serial,
        };
        let leaked = self.objects.pseudo.trim_original_surfaces_with_solver(
            k,
            geom,
            fillet,
            self.objects.target,
            &mut marks,
            kept,
            deleted,
            self.locks,
            &env,
            id,
            solver,
        )?;
        // SolidCraft change (smlib d657afa): faces that
        // 'leaked' outside the fillet's boundaries are an error. The trim used to be
        // dropped then, and the fillet's faces merged into the body left whole.
        if leaked {
            executive.error.note_error(
                FilletErrorType::BadMerge,
                Some(
                    "Fillet Error: the faces a fillet's rails enclose on the body reach past its rails (the trim leaks)",
                ),
            );
            return Err(SolidError::blend(
                OP_TRIM_LEAK,
                BlendFailure::TrimLoopDoesNotSeparate,
            ));
        }
        Ok(())
    }
}

impl FilletSession<'_> {
    /// Select original faces using actual common-mate marks and retained solvers.
    /// This component ends its mark scope before returning; it does not delete faces
    /// or complete native trimming and merging.
    ///
    /// # Errors
    /// Missing actual body/context authority or the first selection failure.
    /// Both bodies must have identities issued by this same kernel context;
    /// a distinct target context needs the native second-lock capability.
    /// Previously written topology marks remain; locks and editing are restored.
    pub fn select_original_fillet_surfaces(
        &mut self,
        k: &mut Kernel,
        selection: &mut OriginalSurfaceSelection,
    ) -> Result<()> {
        let editing = self.objects.target.editing_enabled();
        self.objects.target.set_editing_enabled(true);
        let result = self.with_original_trim_marks(k, |session, k, locks, serial| {
            session.executive.select_original_surfaces(
                k,
                &mut TrimAccess {
                    objects: &mut session.objects,
                    locks,
                    fillet_serial: serial,
                },
                &mut selection.kept,
                &mut selection.deleted,
            )
        });
        self.objects.target.set_editing_enabled(editing);
        result
    }

    /// Select and delete original faces under the same actual mark lock.
    /// The output is replaced by this attempt's body-qualified partial lists.
    /// Stops before native attribute tagging and merging.
    ///
    /// # Errors
    /// Original selection/deletion errors, retaining completed list and store mutations.
    /// Locks and target editing are restored on every returned result.
    pub fn trim_and_delete_original_fillet_faces(
        &mut self,
        k: &mut Kernel,
        output: &mut OriginalSurfaceDeletion,
    ) -> Result<()> {
        *output = OriginalSurfaceDeletion::default();
        let editing = self.objects.target.editing_enabled();
        self.objects.target.set_editing_enabled(true);
        let result = self.with_original_trim_marks(k, |session, k, locks, serial| {
            session.select_and_delete_with_marks(k, locks, serial, output)
        });
        self.objects.target.set_editing_enabled(editing);
        result
    }

    pub(super) fn select_and_delete_with_marks(
        &mut self,
        k: &mut Kernel,
        locks: &[MarkLock],
        serial: u64,
        output: &mut OriginalSurfaceDeletion,
    ) -> Result<()> {
        self.mark_multi_face_trim_edges(k, locks, serial)?;
        self.mark_foot_trim_edges(k, locks, serial)?;
        let mut selection = OriginalSurfaceSelection::default();
        let selected = self.executive.select_original_surfaces(
            k,
            &mut TrimAccess {
                objects: &mut self.objects,
                locks,
                fillet_serial: serial,
            },
            &mut selection.kept,
            &mut selection.deleted,
        );
        output.kept = selection
            .kept
            .into_iter()
            .map(|face| FilletObject::IntermediateTopology(EntityRef::Face(face)))
            .collect();
        output.deleted = selection
            .deleted
            .into_iter()
            .map(|face| FilletObject::Topology(FilletBody::Target, EntityRef::Face(face)))
            .collect();
        selected?;
        // An End whose sides do not lie on the same extended face builds a free cap
        // bounded by its end rib and side edges. Its own trimmed face is part of the
        // blend even when the strip and the cap still have separate uses of the rib.
        // In that case walking from the strip's rails cannot reach the cap before
        // the final stitch. Faces on extended supports still need the usual trim.
        let fillet = self
            .objects
            .intermediate
            .as_ref()
            .ok_or_else(|| invalid("intermediate body is not allocated"))?;
        for corner in &self.objects.corners {
            if corner.extended_surface_patch
                || !corner
                    .blend
                    .is_some_and(crate::blend::blend_corner::BlendCorner::is_end)
            {
                continue;
            }
            for &face in &corner.surface_faces {
                let patch = FilletObject::IntermediateTopology(EntityRef::Face(face));
                if fillet.face(face).is_ok() && !output.kept.contains(&patch) {
                    output.kept.push(patch);
                }
            }
        }
        if self.takes_the_whole_body(&output.deleted)? {
            self.executive.error.note_error(
                FilletErrorType::BadMerge,
                Some(
                    "Fillet Error: the faces a fillet's rails enclose on the body are every face of it (the trim leaks)",
                ),
            );
            return Err(SolidError::blend(
                OP_TRIM_LEAK,
                BlendFailure::TrimLoopDoesNotSeparate,
            ));
        }
        self.executive.delete_original_surface_faces(
            k,
            &mut DeleteAccess(&mut self.objects),
            FilletObject::IntermediateBrep,
            &output.kept,
            &mut output.deleted,
        )
    }

    /// Whether `deleted` holds every face of a surface body, faces no rail rolls on among
    /// them. A blend takes off only what lies past its rails, so such a selection has walked
    /// round the end of a rail: on a sheet's round that cuts into a hole, through the hole's
    /// wall and out by its far rim (#37602). Blends wide enough to use up every face they
    /// roll on, with no other face in the body, are not caught.
    ///
    /// A solid is not asked: a round can rightly use up all of it, with a small blind hole
    /// that lies wholly in what comes off (a bar's two rims rounded to a ball).
    fn takes_the_whole_body(&self, deleted: &[FilletObject]) -> Result<bool> {
        let faces = p1::faces(self.objects.target, None)?;
        let all_go = faces.iter().all(|&face| {
            deleted.contains(&FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Face(face),
            ))
        });
        if !all_go {
            return Ok(false);
        }
        for edge in p1::edges(self.objects.target, None)? {
            if edge_bounds_material(self.objects.target, edge)? {
                return Ok(false);
            }
        }
        let mut rolled_on = Vec::new();
        for &solver in &self.executive.solvers {
            let FilletObject::Solver(id) = solver else {
                return Err(invalid("trim solver is not an actual solver"));
            };
            for geom in self.objects.solver(id)?.base().fillet_geoms() {
                let geom = self.objects.pseudo.geom(geom)?;
                let rails = (0..2)
                    .filter_map(|side| geom.rail(side))
                    .chain(geom.other_rails1.iter().copied())
                    .chain(geom.other_rails2.iter().copied());
                for rail in rails {
                    let rail = self.objects.pseudo.fillet_edge(rail)?;
                    rolled_on.extend(rail.original_face());
                    rolled_on.extend_from_slice(rail.split_faces());
                }
            }
        }
        Ok(faces.iter().any(|face| !rolled_on.contains(face)))
    }

    /// `DoSurfaceFilleting`'s trimming (`SmFilletExecutive.cpp` 3875-3960): under the
    /// same common-mate marks, each geometry's `TrimOriginalSurfaces`, then
    /// `GetTopologyIntersector().DeleteFaces(sDelFaces)` of the selected original faces
    /// only (unlike `DoFilleting`, unkept fillet faces are not added).
    ///
    /// # Errors
    /// The first selection or deletion error; locks are released on every result.
    pub(super) fn trim_original_surfaces_for_surface_filleting(
        &mut self,
        k: &mut Kernel,
    ) -> Result<()> {
        self.with_original_trim_marks(k, |session, k, locks, serial| {
            let mut kept = Vec::new();
            let mut deleted = Vec::new();
            session.executive.select_original_surfaces(
                k,
                &mut TrimAccess {
                    objects: &mut session.objects,
                    locks,
                    fillet_serial: serial,
                },
                &mut kept,
                &mut deleted,
            )?;
            let deleted: Vec<_> = deleted
                .into_iter()
                .map(|face| FilletObject::Topology(FilletBody::Target, EntityRef::Face(face)))
                .collect();
            DeleteAccess(&mut session.objects).original_delete_faces(
                k,
                &mut session.executive.intersector,
                &deleted,
            )
        })
    }

    // The lock scope can also enclose later native trim continuation without
    // advancing marks or copying the authoritative record map between components.
    pub(super) fn with_original_trim_marks<T>(
        &mut self,
        k: &mut Kernel,
        body: impl FnOnce(&mut Self, &mut Kernel, &[MarkLock], u64) -> Result<T>,
    ) -> Result<T> {
        let fillet = self
            .objects
            .intermediate
            .as_mut()
            .ok_or_else(|| invalid("intermediate body is not allocated"))?;
        let serial = k
            .context
            .issued_brep_serial(fillet.notify_identity_slot())
            .ok_or_else(|| invalid("intermediate body belongs to another context"))?;
        let target_serial = k
            .context
            .issued_brep_serial(self.objects.target.notify_identity_slot())
            .ok_or_else(|| invalid("target body belongs to another context"))?;
        if target_serial != self.objects.target_serial || serial == target_serial {
            return Err(invalid("trim body identity is not authoritative"));
        }
        seed_records(&mut self.objects.notification_records, fillet, &|entity| {
            topology_ref(serial, entity)
        });
        seed_records(
            &mut self.objects.notification_records,
            self.objects.target,
            &|entity| topology_ref(target_serial, entity),
        );
        let mut lock = MarkLock::new(std::slice::from_mut(&mut k.context), 0, ALL_MARKS)?;
        let result = (|| {
            self.mark_common_trim_topology(k, serial, lock.mark_type())?;
            body(self, k, std::slice::from_ref(&lock), serial)
        })();
        let released = lock.release(std::slice::from_mut(&mut k.context));
        match result {
            Err(error) => Err(error),
            Ok(value) => released.map(|()| value),
        }
    }

    /// SolidCraft change (smlib d657afa, `DoFilletingSteps`): an edge of the body with more than two faces
    /// (where two lumps of the body touch along a line, as a bore's wall touching the
    /// bottom face) bounds the material a blend takes off on one side of it, so it is
    /// marked with the common edges before the trims: the faces beyond it are not the
    /// blend's. Unmarked, `TrimOriginalSurfaces` collected across it into the whole
    /// body (tangency-labs/solidcore#453).
    fn mark_multi_face_trim_edges(
        &mut self,
        k: &Kernel,
        locks: &[MarkLock],
        serial: u64,
    ) -> Result<()> {
        let mark = locks
            .first()
            .ok_or_else(|| invalid("no mark lock for the trim"))?
            .mark_type();
        let mut marks = TrimMarks {
            records: &mut self.objects.notification_records,
            fillet_serial: serial,
            target_serial: self.objects.target_serial,
        };
        for edge in p1::edges(self.objects.target, None)? {
            if crate::topology::edge::faces(self.objects.target, edge, None)?.len() > 2 {
                marks.mark(k, TrimOriginalBody::Target, Entity::Edge(edge), mark);
            }
        }
        Ok(())
    }

    /// Not upstream (#33644): where an end face stops at a vertex W of the body and the round
    /// meets the face beyond the rail's from there to the rail's end R
    /// ([`FilletCorner::foot_ends`]), the body's edge from W to R bounds what the blend takes
    /// off, so it is marked with the common edges. The blend's edge there bounds the round alone
    /// and is joined to this one only by the last stitch, so the two are no mates yet: unmarked,
    /// the trim went across it into the face beyond and from there round the whole body.
    ///
    /// It is the edge at W whose other end lies at R within the tolerances of that vertex and
    /// the edge. Where the body has none, nothing is marked, and the trim says so as before.
    ///
    /// [`FilletCorner::foot_ends`]: crate::blend::fillet_corner::p3::FilletCorner
    fn mark_foot_trim_edges(&mut self, k: &Kernel, locks: &[MarkLock], serial: u64) -> Result<()> {
        let mark = locks
            .first()
            .ok_or_else(|| invalid("no mark lock for the trim"))?
            .mark_type();
        let mut marks = TrimMarks {
            records: &mut self.objects.notification_records,
            fillet_serial: serial,
            target_serial: self.objects.target_serial,
        };
        let target: &crate::topology::Brep = self.objects.target;
        for &(far, rail_end) in self.objects.corners.iter().flat_map(|c| &c.foot_ends) {
            if target.vertex(far).is_err() {
                continue;
            }
            for edge in crate::topology::vertex::edges(target, far, None)? {
                let Some(other) = crate::topology::edge::other_vertex(target, edge, Some(far))?
                else {
                    continue;
                };
                let reach = target.vertex(other)?.tolerance + target.edge(edge)?.tolerance;
                let point = crate::topology::vertex::point(target, other)?;
                if other != far && point.distance(rail_end) <= reach {
                    marks.mark(k, TrimOriginalBody::Target, Entity::Edge(edge), mark);
                }
            }
        }
        Ok(())
    }

    fn mark_common_trim_topology(&mut self, k: &Kernel, serial: u64, mark: MarkType) -> Result<()> {
        let fillet = self
            .objects
            .intermediate
            .as_ref()
            .ok_or_else(|| invalid("intermediate body is not allocated"))?;
        let mut marks = TrimMarks {
            records: &mut self.objects.notification_records,
            fillet_serial: serial,
            target_serial: self.objects.target_serial,
        };
        for vertex in p1::vertices(self.objects.target, None)? {
            if let Some(mate) = self
                .executive
                .intersector
                .other_mate(Some(FilletObject::Topology(
                    FilletBody::Target,
                    EntityRef::Vertex(vertex),
                )))
            {
                let FilletObject::IntermediateTopology(EntityRef::Vertex(other)) = mate else {
                    return Err(invalid(
                        "common vertex mate is not actual intermediate topology",
                    ));
                };
                fillet.vertex(other)?;
                marks.mark(k, TrimOriginalBody::Fillet, Entity::Vertex(other), mark);
                marks.mark(k, TrimOriginalBody::Target, Entity::Vertex(vertex), mark);
            }
        }
        for edge in p1::edges(self.objects.target, None)? {
            if let Some(mate) = self
                .executive
                .intersector
                .other_mate(Some(FilletObject::Topology(
                    FilletBody::Target,
                    EntityRef::Edge(edge),
                )))
            {
                let FilletObject::IntermediateTopology(EntityRef::Edge(other)) = mate else {
                    return Err(invalid(
                        "common edge mate is not actual intermediate topology",
                    ));
                };
                fillet.edge(other)?;
                marks.mark(k, TrimOriginalBody::Target, Entity::Edge(edge), mark);
                marks.mark(k, TrimOriginalBody::Fillet, Entity::Edge(other), mark);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "original_trim_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
