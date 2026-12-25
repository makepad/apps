//! Borrowed and owned topology access for sweeps, primitive creation and the offset
//! executive's merge.
//!
//! Upstream: `source/SMLib/src/SmTopologySweep.cpp`,
//! `source/SMLib/src/SmPrimitiveCreation.cpp` (caller-owned modeling services),
//! `source/SMLib/src/SmOffsetExecutive.cpp` (`PiecewiseMerge`'s `SmMerge`).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`SweepStore`] | B-rep/context ownership used by the modeling callers |
//! | [`SweepStore::piecewise_merge_skipping`] | `SmMerge::PiecewiseMerge` with its skip relation |
//!
//! Deviations: checked, never-reused handles replace pointers. Contexts are shared
//! by id, not copied. Notification identities reuse the Boolean adapter's encoding.
//! Face traversal and notifications use the same persistent Topology records.
//! HCR entries own their actual scene; no scene copy is kept. Native dependency
//! errors and partial geometry are preserved. No numerical algorithm or recursion
//! is introduced. Destruction releases the Rust-owned registry/attribute state;
//! the unported native B-rep destructor is not emulated. `RemoveFaces`,
//! `RemoveAllTopology` and the sweep stitch edit through the context the store has
//! already lent to the edit (the trait defaults lend it again and fail).
//! A body's own attributes ([`Brep::add_attribute`]) move into the shared store
//! when it is inserted or adopted, and a taken body gets a copy of its live objects'
//! lists back.

pub(crate) mod classification;
mod merge;

use std::ops::{Deref, DerefMut};
use std::sync::{atomic::AtomicU64, Arc};

use super::access::{EdgeRef, FaceRef, SweepAccess, SweepMergeId};
use super::SweepEntity;
use crate::blend::hcr::{Hcr, HcrOptions};
use crate::boolean::merge::p4::{notification_key, KernelManifoldIntersector};
use crate::curve::curve::Curve;
use crate::error::sweep::SweepFailure;
use crate::error::{EntityRef, Result, SolidError};
use crate::geom::attribute::{
    ids, Attribute, AttributeStore, AttributeValue, Behavior, ObjectKey, TagData,
};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::context::{Context, MarkLock, MarkType};
use crate::geom::object::ObjectRef;
use crate::geom::tol::Relation;
use crate::kernel::Kernel;
use crate::primitive::primitive_creation::p3::PrimitiveAccess;
use crate::topology::brep::p3 as brep_p3;
use crate::topology::edge::NotifyEnv;
use crate::topology::topology::Topology;
use crate::topology::topology_traverser::{self as traverser, Entity, FaceTraversalMarks};
use crate::topology::{Brep, BrepId, EdgeId, FaceId};
use std::collections::BTreeMap;

const OP: &str = "sweep::topology_sweep::store";

/// A kernel context owned by one [`SweepStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContextId(u32);

#[derive(Debug)]
struct KernelEntry<'a> {
    kernel: Storage<'a, Kernel>,
    locks: Vec<MarkLock>,
}

#[derive(Debug)]
enum Body<'a> {
    Borrowed(&'a mut Brep),
    Owned(Box<Brep>),
    Hcr(Box<Hcr>),
}

impl Body<'_> {
    fn brep(&self) -> &Brep {
        match self {
            Self::Owned(b) => b,
            Self::Borrowed(b) => b,
            Self::Hcr(h) => h.scene_brep(),
        }
    }
    fn brep_mut(&mut self) -> &mut Brep {
        match self {
            Self::Owned(b) => b,
            Self::Borrowed(b) => b,
            Self::Hcr(h) => h.scene_brep_mut(),
        }
    }
}

#[derive(Debug)]
struct BodyEntry<'a> {
    context: ContextId,
    namespace: u32,
    body: Body<'a>,
}

/// Storage supplied by the caller or owned by this adapter. Both modes execute
/// the same access and merge implementations.
#[derive(Debug)]
enum Storage<'a, T> {
    Owned(Box<T>),
    Borrowed(&'a mut T),
}
impl<T> Deref for Storage<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Owned(v) => v,
            Self::Borrowed(v) => v,
        }
    }
}
impl<T> DerefMut for Storage<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        match self {
            Self::Owned(v) => v,
            Self::Borrowed(v) => v,
        }
    }
}

/// Caller identity provider. It must assign stable distinct identities across
/// B-reps and cover future entities. Curve identities must refer to the original
/// geometry object rather than its owning edge.
pub trait SweepIdentities {
    /// Resolve a topology identity in its B-rep namespace.
    fn topology(&self, brep: BrepId, entity: EntityRef) -> ObjectRef;
    /// Enumerate exclusively owned auxiliary keys for temporary deletion. Include
    /// geometry and removed topology retained by the model; exclude shared/borrowed originals.
    /// The caller owns the geometry registry and must apply its actual ownership.
    fn owned_auxiliary_objects(&self, brep: BrepId, model: &Brep) -> Vec<ObjectKey>;
    /// Resolve the original curve object of an edge.
    fn curve(&self, brep: BrepId, edge: EdgeId, curve: &Curve) -> ObjectRef;
    /// Resolve a newly allocated split curve before it is attached to its edge.
    /// Existing borrowed callers may refuse this extra merge continuation.
    fn new_curve(&self, _brep: BrepId, _edge: EdgeId, _type_code: i64) -> Result<ObjectRef> {
        Err(invalid("new split curve needs its caller identity"))
    }
    /// Whether a curve the merge allocates at an edge split takes its actual Curve
    /// identity from the edit's notification context when it is constructed
    /// (`p9::CurveIdentity::Actual`), instead of [`Self::new_curve`].
    fn actual_curve_identities(&self) -> bool {
        false
    }
    /// Reserve two distinct non-object handles for each primary region's merge
    /// source lists. They must not collide with topology, geometry or other lists.
    fn source_lists(
        &self,
        _brep: BrepId,
        _region: crate::topology::RegionId,
    ) -> Result<[ObjectRef; 2]> {
        Err(invalid("merge source lists need caller-reserved handles"))
    }
}

#[derive(Clone, Copy)]
struct Identities<'a>(Option<&'a dyn SweepIdentities>);
impl core::fmt::Debug for Identities<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Identities")
            .field("caller_supplied", &self.0.is_some())
            .finish()
    }
}
impl Identities<'_> {
    fn actual_curve_identities(self) -> bool {
        self.0.is_some_and(SweepIdentities::actual_curve_identities)
    }

    fn source_lists(
        self,
        namespace: u32,
        region: crate::topology::RegionId,
    ) -> Result<[ObjectRef; 2]> {
        if let Some(provider) = self.0 {
            provider.source_lists(BrepId::from_index(namespace - 1), region)
        } else {
            Ok([13_u64, 14].map(|kind| ObjectRef {
                type_code: 0,
                key: ObjectKey(
                    (u64::from(namespace) << 37) | (kind << 32) | u64::from(region.index()),
                ),
            }))
        }
    }

    fn object(self, namespace: u32, entity: EntityRef) -> ObjectRef {
        if let Some(provider) = self.0 {
            provider.topology(BrepId::from_index(namespace - 1), entity)
        } else {
            object(namespace, entity)
        }
    }
}

#[derive(Debug)]
struct BodySlots<'a> {
    base: u32,
    next: Storage<'a, u32>,
    slots: Vec<Option<BodyEntry<'a>>>,
}
impl<'a> BodySlots<'a> {
    fn get(&self, index: usize) -> Option<&Option<BodyEntry<'a>>> {
        self.slots.get(index.checked_sub(self.base as usize)?)
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut Option<BodyEntry<'a>>> {
        self.slots.get_mut(index.checked_sub(self.base as usize)?)
    }
    fn len(&self) -> usize {
        *self.next as usize
    }
    fn push(&mut self, body: Option<BodyEntry<'a>>) {
        // Every insertion reserves a successor before constructing its body.
        *self.next += 1;
        self.slots.push(body);
    }
}

/// Production [`SweepAccess`] and [`PrimitiveAccess`] over one registry.
///
/// [`Self::new`] borrows caller resources and identities;
/// [`Self::owned`] owns the same resources for standalone modeling callers.
/// Borrowed originals are never deleted or re-keyed. Both modes retain merge
/// sessions, canonical mate maps and monotonic handles in this single store.
#[derive(Debug)]
pub struct SweepStore<'a> {
    kernels: Vec<KernelEntry<'a>>,
    bodies: BodySlots<'a>,
    identities: Identities<'a>,
    records: Storage<'a, crate::topology::topology::NotifyRecords>,
    attributes: Storage<'a, AttributeStore>,
    geometry_sequence: Arc<AtomicU64>,
    cleanup_errors: Vec<SolidError>,
    merges: Vec<Option<merge::Session>>,
}

fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

fn entry<'s, 'a>(bodies: &'s BodySlots<'a>, id: BrepId) -> Result<&'s BodyEntry<'a>> {
    bodies
        .get(id.index() as usize)
        .and_then(Option::as_ref)
        .ok_or_else(|| invalid("unknown or released B-rep"))
}
fn entry_mut<'s, 'a>(bodies: &'s mut BodySlots<'a>, id: BrepId) -> Result<&'s mut BodyEntry<'a>> {
    bodies
        .get_mut(id.index() as usize)
        .and_then(Option::as_mut)
        .ok_or_else(|| invalid("unknown or released B-rep"))
}
fn body_pair_mut<'s, 'a>(
    bodies: &'s mut BodySlots<'a>,
    source: BrepId,
    destination: BrepId,
) -> Result<(&'s mut BodyEntry<'a>, &'s mut BodyEntry<'a>)> {
    if source == destination {
        return Err(invalid("aliased source and destination"));
    }
    entry(bodies, source)?;
    entry(bodies, destination)?;
    let si = source
        .index()
        .checked_sub(bodies.base)
        .ok_or_else(|| invalid("unknown source"))? as usize;
    let di = destination
        .index()
        .checked_sub(bodies.base)
        .ok_or_else(|| invalid("unknown destination"))? as usize;
    let (left, right) = bodies.slots.split_at_mut(si.max(di));
    let (src, dst) = if si < di {
        (left.get_mut(si), right.first_mut())
    } else {
        (right.first_mut(), left.get_mut(di))
    };
    Ok((
        src.and_then(Option::as_mut)
            .ok_or_else(|| invalid("unknown source"))?,
        dst.and_then(Option::as_mut)
            .ok_or_else(|| invalid("unknown destination"))?,
    ))
}

fn object(namespace: u32, entity: EntityRef) -> ObjectRef {
    // The intersector addresses its single B-rep as operand zero. Its namespace
    // supplies the global body identity, including for the B-rep's own key.
    let entity = if matches!(entity, EntityRef::Brep(_)) {
        EntityRef::Brep(BrepId::from_index(0))
    } else {
        entity
    };
    notification_key(namespace, false, entity)
}

fn entity(value: SweepEntity) -> (BrepId, EntityRef) {
    match value {
        SweepEntity::Vertex(b, v) => (b, EntityRef::Vertex(v)),
        SweepEntity::Edge(b, e) => (b, EntityRef::Edge(e)),
        SweepEntity::Face(b, f) => (b, EntityRef::Face(f)),
        SweepEntity::Region(b, r) => (b, EntityRef::Region(r)),
    }
}

/// Every live topology object of `b` that can carry attributes, in arena order.
fn live_entities(b: &Brep) -> Vec<EntityRef> {
    let mut out: Vec<EntityRef> = Vec::new();
    out.extend(b.regions().ids().map(EntityRef::Region));
    out.extend(b.shells().ids().map(EntityRef::Shell));
    out.extend(b.faces().ids().map(EntityRef::Face));
    out.extend(b.faceuses().ids().map(EntityRef::Faceuse));
    out.extend(b.loops().ids().map(EntityRef::Loop));
    out.extend(b.loopuses().ids().map(EntityRef::Loopuse));
    out.extend(b.edges().ids().map(EntityRef::Edge));
    out.extend(b.edgeuses().ids().map(EntityRef::Edgeuse));
    out.extend(b.vertices().ids().map(EntityRef::Vertex));
    out.extend(b.vertexuses().ids().map(EntityRef::Vertexuse));
    out
}

fn validate(b: &Brep, value: EntityRef) -> Result<()> {
    match value {
        EntityRef::Brep(_) => {}
        EntityRef::Region(i) => {
            b.region(i)?;
        }
        EntityRef::Shell(i) => {
            b.shell(i)?;
        }
        EntityRef::Face(i) => {
            b.face(i)?;
        }
        EntityRef::Loop(i) => {
            b.loop_(i)?;
        }
        EntityRef::Edge(i) => {
            b.edge(i)?;
        }
        EntityRef::Vertex(i) => {
            b.vertex(i)?;
        }
        EntityRef::Faceuse(i) => {
            b.faceuse(i)?;
        }
        EntityRef::Loopuse(i) => {
            b.loopuse(i)?;
        }
        EntityRef::Edgeuse(i) => {
            b.edgeuse(i)?;
        }
        EntityRef::Vertexuse(i) => {
            b.vertexuse(i)?;
        }
    }
    Ok(())
}

impl<'a> SweepStore<'a> {
    /// Bind the caller's persistent identity, notification and attribute stores.
    /// Keep `next_handle` across sessions; registrations never reuse a handle.
    pub fn new(
        identities: &'a dyn SweepIdentities,
        records: &'a mut crate::topology::topology::NotifyRecords,
        attributes: &'a mut AttributeStore,
        next_handle: &'a mut u32,
    ) -> Self {
        Self {
            kernels: Vec::new(),
            bodies: BodySlots {
                base: *next_handle,
                next: Storage::Borrowed(next_handle),
                slots: Vec::new(),
            },
            identities: Identities(Some(identities)),
            records: Storage::Borrowed(records),
            attributes: Storage::Borrowed(attributes),
            geometry_sequence: Arc::new(AtomicU64::new(0)),
            cleanup_errors: Vec::new(),
            merges: Vec::new(),
        }
    }

    /// Create a standalone store owning its kernels, bodies, records and attributes.
    pub fn owned() -> Self {
        Self {
            kernels: Vec::new(),
            bodies: BodySlots {
                base: 0,
                next: Storage::Owned(Box::new(0)),
                slots: Vec::new(),
            },
            identities: Identities(None),
            records: Storage::Owned(Box::default()),
            attributes: Storage::Owned(Box::default()),
            geometry_sequence: Arc::new(AtomicU64::new(0)),
            cleanup_errors: Vec::new(),
            merges: Vec::new(),
        }
    }

    /// Register one actual kernel and share allocation of future geometry keys.
    /// Reuse its returned context for B-reps sharing the same kernel.
    ///
    /// # Errors
    /// A lent context or exhausted context handles; no registration is made.
    pub fn register_kernel(&mut self, kernel: &'a mut Kernel) -> Result<ContextId> {
        let index = u32::try_from(self.kernels.len()).map_err(|_| invalid("too many contexts"))?;
        kernel
            .context
            .share_geometry_sequence(Arc::clone(&self.geometry_sequence))?;
        self.kernels.push(KernelEntry {
            kernel: Storage::Borrowed(kernel),
            locks: Vec::new(),
        });
        Ok(ContextId(index))
    }

    /// Borrow an original body without modifying its geometry or existing key.
    ///
    /// # Errors
    /// An unknown context, exhausted handle, or inconsistent caller identity.
    pub fn register_brep(&mut self, context: ContextId, brep: &'a mut Brep) -> Result<BrepId> {
        self.kernels
            .get(context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?;
        let index = u32::try_from(self.bodies.len()).map_err(|_| invalid("too many bodies"))?;
        let namespace = index
            .checked_add(1)
            .ok_or_else(|| invalid("body identity exhausted"))?;
        let id = BrepId::from_index(index);
        if brep.key() != self.identities.object(namespace, EntityRef::Brep(id)).key {
            return Err(invalid(
                "borrowed B-rep identity disagrees with caller resolver",
            ));
        }
        self.bodies.push(Some(BodyEntry {
            context,
            namespace,
            body: Body::Borrowed(brep),
        }));
        Ok(id)
    }

    /// Move a caller kernel into the store, preserving its caches, callbacks and RNG.
    pub fn insert_kernel(&mut self, mut kernel: Kernel) -> Result<ContextId> {
        let id = u32::try_from(self.kernels.len()).map_err(|_| invalid("too many contexts"))?;
        kernel
            .context
            .share_geometry_sequence(Arc::clone(&self.geometry_sequence))?;
        self.kernels.push(KernelEntry {
            kernel: Storage::Owned(Box::new(kernel)),
            locks: Vec::new(),
        });
        let context = ContextId(id);
        Ok(context)
    }

    /// The context assigned to a live body.
    pub fn context_of(&self, id: BrepId) -> Result<ContextId> {
        Ok(entry(&self.bodies, id)?.context)
    }

    /// Construct an empty B-rep with its native infinite-region record.
    pub fn create_brep(&mut self, context: ContextId) -> Result<BrepId> {
        let index = u32::try_from(self.bodies.len()).map_err(|_| invalid("too many bodies"))?;
        let namespace = index
            .checked_add(1)
            .filter(|n| *n <= 0x03ff_ffff)
            .ok_or_else(|| invalid("body identity namespace exhausted"))?;
        let key = self
            .identities
            .object(namespace, EntityRef::Brep(BrepId::from_index(index)))
            .key;
        let kernel = &mut self
            .kernels
            .get_mut(context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        let body = brep_p3::new_brep_for_caller(
            kernel,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
            key,
        )?;
        self.insert_body(context, Body::Owned(Box::new(body)))
    }

    /// Adopt an unregistered body. Existing external identities are rejected before
    /// mutation; owned curves/surfaces receive their actual enclosing topology owner.
    /// The body's own attributes ([`Brep::add_attribute`], `SmAObject` attributes)
    /// join the shared store under its identities, where the store's edits carry them.
    pub fn insert_brep(&mut self, context: ContextId, brep: Brep) -> Result<BrepId> {
        if brep.key() != ObjectKey(0)
            || brep.edges().iter().any(|(_, e)| {
                e.curve
                    .as_ref()
                    .is_some_and(|c| c.owner().is_some() || c.notify_key().is_some())
            })
            || brep
                .faces()
                .iter()
                .any(|(_, f)| f.surface.as_ref().is_some_and(|s| s.owner().is_some()))
        {
            return Err(invalid("body already has external object identities"));
        }
        let mut brep = brep;
        let own = brep.take_attributes();
        let id = self.insert_body(context, Body::Owned(Box::new(brep)))?;
        self.seed_attributes(id, own)?;
        Ok(id)
    }

    /// (not upstream) Moves a body's own attributes (`SmAObject` attributes, keyed by
    /// [`crate::topology::loopuse::notify_ref`]) into the shared store under the
    /// body's identities, where the store's edits carry them.
    fn seed_attributes(&mut self, id: BrepId, own: AttributeStore) -> Result<()> {
        let namespace = entry(&self.bodies, id)?.namespace;
        let identities = self.identities;
        self.attributes.absorb(own, &|key| {
            crate::topology::loopuse::entity_of_notify_key(key)
                .map(|e| identities.object(namespace, e).key)
                .ok_or_else(|| invalid("attribute list names no object"))
        })
    }

    /// Move in a caller body whose objects already carry the caller's identities for
    /// the handle it receives (its key and records, as the caller notified them
    /// before). Unlike [`Self::insert_brep`] nothing is re-keyed: the store edits the
    /// body under those same identities, and a Boolean may consume it.
    /// The body's own attributes ([`Brep::add_attribute`]) join the shared store under
    /// those identities, as [`Self::insert_brep`]'s do.
    ///
    /// # Errors
    /// An unknown context, exhausted handles, no caller identities, or a B-rep key
    /// that disagrees with the caller resolver; no registration is made.
    pub fn adopt_brep(&mut self, context: ContextId, brep: Brep) -> Result<BrepId> {
        self.kernels
            .get(context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?;
        if self.identities.0.is_none() {
            return Err(invalid("adopting a body needs caller identities"));
        }
        let index = u32::try_from(self.bodies.len()).map_err(|_| invalid("too many bodies"))?;
        let namespace = index
            .checked_add(1)
            .filter(|n| *n <= 0x03ff_ffff)
            .ok_or_else(|| invalid("body identity namespace exhausted"))?;
        let id = BrepId::from_index(index);
        if brep.key() != self.identities.object(namespace, EntityRef::Brep(id)).key {
            return Err(invalid(
                "adopted B-rep identity disagrees with caller resolver",
            ));
        }
        let mut brep = brep;
        let own = brep.take_attributes();
        self.bodies.push(Some(BodyEntry {
            context,
            namespace,
            body: Body::Owned(Box::new(brep)),
        }));
        self.seed_attributes(id, own)?;
        Ok(id)
    }

    /// Move an owned body out to the caller, with its records and attributes left in
    /// the caller's stores under its identities (the counterpart of
    /// [`Self::adopt_brep`]). The id is not reused. The body also takes a copy of the lists of its
    /// live objects as its own attributes ([`Brep::entity_attributes`]), `SM_AI_TAG`
    /// tags of a tagging sweep among them, as upstream's objects keep theirs.
    ///
    /// # Errors
    /// An unknown or released id, or a borrowed or retained HCR body.
    pub fn take_brep(&mut self, id: BrepId) -> Result<Brep> {
        if !matches!(entry(&self.bodies, id)?.body, Body::Owned(_)) {
            return Err(invalid("only an owned body can be taken"));
        }
        // (not upstream) the body's objects take their attribute lists with them, as
        // `SmAObject` attributes travel with their objects; the shared store keeps its
        // own (the caller's stores, under the body's identities)
        let own = self.body_attributes(id)?;
        let slot = self
            .bodies
            .get_mut(id.index() as usize)
            .ok_or_else(|| invalid("unknown body"))?;
        match slot.take().map(|e| e.body) {
            Some(Body::Owned(mut b)) => {
                b.set_attributes(own);
                Ok(*b)
            }
            _ => Err(invalid("only an owned body can be taken")),
        }
    }

    /// (not upstream) A copy of the shared store's lists for the live objects of body
    /// `id`, keyed by [`crate::topology::loopuse::notify_ref`] (the body's own
    /// attributes once it leaves the store).
    fn body_attributes(&self, id: BrepId) -> Result<AttributeStore> {
        let e = entry(&self.bodies, id)?;
        let names: BTreeMap<ObjectKey, ObjectKey> = live_entities(e.body.brep())
            .into_iter()
            .map(|x| {
                (
                    self.identities.object(e.namespace, x).key,
                    crate::topology::loopuse::notify_ref(x).key,
                )
            })
            .collect();
        let mut own = (*self.attributes).clone();
        own.retain_rekeyed(&|key| names.get(&key).copied())?;
        Ok(own)
    }

    /// `SmMerge::PiecewiseMerge(pOptSkipPairs, bUseExistingTopology,
    /// bCreateNewBrepsForFaces, rpResult)` with the surface pairs whose SSI is skipped
    /// (`SmTArrayRelation` of surfaces, as the driver's surface identities; `None` is
    /// a `NULL` relation, as [`SweepAccess::piecewise_merge`] passes), the surfaces `first`
    /// merged before the others.
    ///
    /// # Errors
    /// Those of [`crate::boolean::merge::p3::piecewise_merge`]; `SM_ERR_NULL_POINTER`
    /// for a null result.
    pub fn piecewise_merge_skipping(
        &mut self,
        id: SweepMergeId,
        skip_pairs: Option<&Relation<ObjectRef, ObjectRef>>,
        first: &[ObjectRef],
        use_existing_topology: bool,
        create_new_breps_for_faces: bool,
    ) -> Result<BrepId> {
        self.run_merge(id, |k, driver| {
            crate::boolean::merge::p3::piecewise_merge_starting_with(
                k,
                driver,
                skip_pairs,
                first,
                use_existing_topology,
                create_new_breps_for_faces,
            )?
            .ok_or_else(|| {
                SolidError::sweep_null_defect(
                    OP,
                    "the piecewise merge keeps its result operand; only an extraction into separate bodies clears it, and this merge does none",
                )
            })
        })
    }

    /// [`Self::piecewise_merge_skipping`] after its leading `IntersectInsertRelate`
    /// ([`crate::boolean::merge::p3::piecewise_merge_related`]): the caller has
    /// already related the operands on its own intersector.
    ///
    /// # Errors
    /// As [`Self::piecewise_merge_skipping`].
    pub fn piecewise_merge_related_skipping(
        &mut self,
        id: SweepMergeId,
        skip_pairs: Option<&Relation<ObjectRef, ObjectRef>>,
        use_existing_topology: bool,
        create_new_breps_for_faces: bool,
    ) -> Result<BrepId> {
        self.run_merge(id, |k, driver| {
            crate::boolean::merge::p3::piecewise_merge_related(
                k,
                driver,
                skip_pairs,
                use_existing_topology,
                create_new_breps_for_faces,
            )?
            .ok_or_else(|| {
                SolidError::sweep_null_defect(
                    OP,
                    "the piecewise merge keeps its result operand; only an extraction into separate bodies clears it, and this merge does none",
                )
            })
        })
    }

    /// The `m_vTI` of a live merge session, for a caller that configures it as its
    /// own `SmMerge` base does (`SmFilletExecutive` sets `m_bIgnoreTangency` and
    /// `m_bDoingFillets`).
    ///
    /// # Errors
    /// An unknown or released merge.
    pub fn merge_intersector_mut(
        &mut self,
        id: SweepMergeId,
    ) -> Result<&mut KernelManifoldIntersector> {
        Ok(&mut self
            .merges
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
            .ok_or_else(|| invalid("unknown or released merge"))?
            .intersector)
    }

    fn insert_body(&mut self, context: ContextId, mut body: Body<'a>) -> Result<BrepId> {
        self.kernels
            .get(context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?;
        let index = u32::try_from(self.bodies.len()).map_err(|_| invalid("too many bodies"))?;
        let namespace = index
            .checked_add(1)
            .filter(|n| *n <= 0x03ff_ffff)
            .ok_or_else(|| invalid("body identity namespace exhausted"))?;
        let id = BrepId::from_index(index);
        let b = body.brep_mut();
        let bk = self.identities.object(namespace, EntityRef::Brep(id));
        b.set_key(bk.key);
        let edges: Vec<_> = b.edges().ids().collect();
        for e in edges {
            let owner = self.identities.object(namespace, EntityRef::Edge(e));
            let has_curve = if let Some(c) = &mut b.edge_mut(e)?.curve {
                let _ = c.set_owner(Some(owner), Some(bk));
                let kernel = &mut self
                    .kernels
                    .get_mut(context.0 as usize)
                    .ok_or_else(|| invalid("unknown context"))?
                    .kernel;
                brep_p3::edge_curve_identity(&mut kernel.context, b, e)?;
                true
            } else {
                false
            };
            if has_curve {
                b.set_geometry_owner_key(EntityRef::Edge(e), Some(owner));
            }
        }
        let faces: Vec<_> = b.faces().ids().collect();
        for f in faces {
            let owner = self.identities.object(namespace, EntityRef::Face(f));
            let has_surface = if let Some(s) = &mut b.face_mut(f)?.surface {
                s.set_owner(Some(owner));
                true
            } else {
                false
            };
            if has_surface {
                b.set_geometry_owner_key(EntityRef::Face(f), Some(owner));
            }
            // the owned surface carries its face's tolerance, as wherever a face gets its
            // surface (`SmFace::GetTolerance` through `SmSurface::GetFace`)
            b.sync_face_surface_tolerance(f)?;
        }
        let entities = std::iter::once(EntityRef::Brep(id))
            .chain(b.regions().ids().map(EntityRef::Region))
            .chain(b.shells().ids().map(EntityRef::Shell))
            .chain(b.faces().ids().map(EntityRef::Face))
            .chain(b.loops().ids().map(EntityRef::Loop))
            .chain(b.edges().ids().map(EntityRef::Edge))
            .chain(b.vertices().ids().map(EntityRef::Vertex))
            .chain(b.faceuses().ids().map(EntityRef::Faceuse))
            .chain(b.loopuses().ids().map(EntityRef::Loopuse))
            .chain(b.edgeuses().ids().map(EntityRef::Edgeuse))
            .chain(b.vertexuses().ids().map(EntityRef::Vertexuse));
        for e in entities {
            self.records
                .insert(self.identities.object(namespace, e).key, Topology::new());
        }
        self.bodies.push(Some(BodyEntry {
            context,
            namespace,
            body,
        }));
        Ok(id)
    }

    /// Resolve a validated topology identity in the body's persistent namespace.
    pub fn object_ref(&self, id: BrepId, value: EntityRef) -> Result<ObjectRef> {
        let e = entry(&self.bodies, id)?;
        if let EntityRef::Brep(b) = value {
            if b != id {
                return Err(invalid("foreign B-rep identity"));
            }
        }
        validate(e.body.brep(), value)?;
        Ok(self.identities.object(e.namespace, value))
    }

    /// Attributes shared by the store's bodies. Topology keys and newly issued
    /// geometry keys remain unique across all owned contexts.
    pub fn attributes(&self, body: BrepId) -> Result<&AttributeStore> {
        self.context_of(body)?;
        Ok(&self.attributes)
    }

    /// Mutable attributes, retaining reference-attribute sharing between contexts.
    pub fn attributes_mut(&mut self, body: BrepId) -> Result<&mut AttributeStore> {
        self.context_of(body)?;
        Ok(&mut self.attributes)
    }

    /// The curve object's actual native notification identity, issued by its
    /// owning context. The returned key addresses the store's shared attributes.
    pub fn curve_object(&self, edge: EdgeRef) -> Result<ObjectRef> {
        let curve = self
            .brep(edge.0)?
            .edge(edge.1)?
            .curve
            .as_ref()
            .ok_or_else(|| {
                SolidError::sweep(OP, SweepFailure::EdgeWithoutCurve { edge: edge.1 })
            })?;
        if let Some(provider) = self.identities.0 {
            return Ok(provider.curve(edge.0, edge.1, curve));
        }
        Ok(ObjectRef {
            key: curve
                .notify_key()
                .ok_or_else(|| invalid("curve has no issued notification identity"))?,
            type_code: curve.type_code(),
        })
    }

    /// Whether a body handle still resolves, including retained HCR scene handles.
    pub fn contains_brep(&self, id: BrepId) -> bool {
        entry(&self.bodies, id).is_ok()
    }

    /// Release an owned registry entry and its attributes. The id is not reused.
    /// A failed attribute cleanup leaves the body registered and reports the error.
    pub fn remove_brep(&mut self, id: BrepId) -> Result<()> {
        let e = entry(&self.bodies, id)?;
        if matches!(e.body, Body::Borrowed(_)) {
            return Ok(());
        }
        let keys = body_keys(self.identities, id, e.body.brep(), &self.records);
        for key in &keys {
            self.attributes.clear_attributes(*key)?;
        }
        for key in keys {
            self.records.remove(&key);
        }
        let slot = self
            .bodies
            .get_mut(id.index() as usize)
            .ok_or_else(|| invalid("unknown body"))?;
        *slot = None;
        Ok(())
    }

    /// Retrieve errors from the trait's infallible cleanup hook. No error is silently
    /// converted to successful deletion; failed entries remain live.
    pub fn take_cleanup_errors(&mut self) -> Vec<SolidError> {
        std::mem::take(&mut self.cleanup_errors)
    }

    fn tag_at(&self, key: ObjectKey) -> Option<TagData> {
        let attributes = &self.attributes;
        attributes
            .find_attribute(key, ids::TAG)
            .and_then(|h| attributes.get(h))
            .and_then(|a| match a.value() {
                AttributeValue::Tag(t) => Some(*t),
                _ => None,
            })
    }
}

fn body_keys(
    identities: Identities<'_>,
    id: BrepId,
    body: &Brep,
    records: &crate::topology::topology::NotifyRecords,
) -> Vec<ObjectKey> {
    let mut keys = if let Some(provider) = identities.0 {
        provider.owned_auxiliary_objects(id, body)
    } else {
        records
            .keys()
            .copied()
            .filter(|key| key.0 >> 37 == u64::from(id.index()) + 1)
            .collect()
    };
    let namespace = id.index() + 1;
    keys.push(identities.object(namespace, EntityRef::Brep(id)).key);
    macro_rules! collect_keys {
        ($arena:ident, $kind:ident) => {
            keys.extend(
                body.$arena()
                    .ids()
                    .map(|i| identities.object(namespace, EntityRef::$kind(i)).key),
            );
        };
    }
    collect_keys!(regions, Region);
    collect_keys!(shells, Shell);
    collect_keys!(faces, Face);
    collect_keys!(loops, Loop);
    collect_keys!(edges, Edge);
    collect_keys!(vertices, Vertex);
    collect_keys!(faceuses, Faceuse);
    collect_keys!(loopuses, Loopuse);
    collect_keys!(edgeuses, Edgeuse);
    collect_keys!(vertexuses, Vertexuse);
    keys.extend(
        body.edges()
            .iter()
            .filter_map(|(_, e)| e.curve.as_ref().and_then(Curve::notify_key)),
    );
    keys.sort_unstable();
    keys.dedup();
    keys
}

struct RecordMarks<'a> {
    records: &'a mut crate::topology::topology::NotifyRecords,
    namespace: u32,
    identities: Identities<'a>,
}

fn traversal_entity(e: Entity) -> EntityRef {
    match e {
        Entity::Face(i) => EntityRef::Face(i),
        Entity::Edge(i) => EntityRef::Edge(i),
        Entity::Vertex(i) => EntityRef::Vertex(i),
        Entity::Shell(i) => EntityRef::Shell(i),
        Entity::Faceuse(i) => EntityRef::Faceuse(i),
        Entity::Vertexuse(i) => EntityRef::Vertexuse(i),
    }
}

impl FaceTraversalMarks for RecordMarks<'_> {
    fn is_marked(&self, k: &Kernel, e: Entity, mark: MarkType) -> bool {
        self.records
            .get(
                &self
                    .identities
                    .object(self.namespace, traversal_entity(e))
                    .key,
            )
            .is_some_and(|t| t.is_marked(&k.context, mark))
    }
    fn mark(&mut self, k: &Kernel, e: Entity, mark: MarkType) {
        self.records
            .or_default(
                self.identities
                    .object(self.namespace, traversal_entity(e))
                    .key,
            )
            .mark(Some(&k.context), mark);
    }
}

impl SweepAccess for SweepStore<'_> {
    fn brep(&self, id: BrepId) -> Result<&Brep> {
        Ok(entry(&self.bodies, id)?.body.brep())
    }
    fn brep_mut(&mut self, id: BrepId) -> Result<&mut Brep> {
        Ok(entry_mut(&mut self.bodies, id)?.body.brep_mut())
    }
    fn kernel(&self, id: BrepId) -> Result<&Kernel> {
        let context = self.context_of(id)?;
        self.kernels
            .get(context.0 as usize)
            .map(|e| &*e.kernel)
            .ok_or_else(|| invalid("unknown context"))
    }
    fn kernel_mut(&mut self, id: BrepId) -> Result<&mut Kernel> {
        let context = self.context_of(id)?;
        self.kernels
            .get_mut(context.0 as usize)
            .map(|e| &mut *e.kernel)
            .ok_or_else(|| invalid("unknown context"))
    }
    fn with_brep_mut<T>(
        &mut self,
        id: BrepId,
        action: impl FnOnce(
            &mut Kernel,
            &mut Brep,
            &dyn Fn(FaceId) -> ObjectRef,
            &mut NotifyEnv<'_>,
        ) -> Result<T>,
    ) -> Result<T> {
        let e = entry_mut(&mut self.bodies, id)?;
        let k = &mut self
            .kernels
            .get_mut(e.context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        let ns = e.namespace;
        let identities = self.identities;
        let face_objects = |f| identities.object(ns, EntityRef::Face(f));
        let key_of = |v| identities.object(ns, v);
        let attributes = &mut self.attributes;
        Context::with_notification_context(k, |k, context| {
            let mut env = NotifyEnv {
                records: &mut self.records,
                attributes,
                context: Some(context),
                key_of: &key_of,
            };
            action(k, e.body.brep_mut(), &face_objects, &mut env)
        })?
    }
    fn with_breps_mut<T>(
        &mut self,
        source: BrepId,
        destination: BrepId,
        action: impl FnOnce(
            &mut Kernel,
            &mut Brep,
            &mut Brep,
            &dyn Fn(EntityRef) -> ObjectRef,
            &dyn Fn(FaceId) -> ObjectRef,
            Option<&mut Context>,
            &mut NotifyEnv<'_>,
        ) -> Result<T>,
    ) -> Result<T> {
        let (src, dst) = body_pair_mut(&mut self.bodies, source, destination)?;
        let (k, source_kernel) = merge::kernels_mut(&mut self.kernels, dst.context, src.context)?;
        let identities = self.identities;
        let source_key = |e| identities.object(src.namespace, e);
        let ns = dst.namespace;
        let face_objects = |f| identities.object(ns, EntityRef::Face(f));
        let key_of = |v| identities.object(ns, v);
        let attributes = &mut self.attributes;
        Context::with_notification_context(k, |k, context| {
            let mut env = NotifyEnv {
                records: &mut self.records,
                attributes,
                context: Some(context),
                key_of: &key_of,
            };
            action(
                k,
                src.body.brep_mut(),
                dst.body.brep_mut(),
                &source_key,
                &face_objects,
                source_kernel.map(|k| &mut k.context),
                &mut env,
            )
        })?
    }
    fn with_brep_notifications<T>(
        &mut self,
        id: BrepId,
        action: impl FnOnce(&mut Brep, &mut NotifyEnv<'_>) -> Result<T>,
    ) -> Result<T> {
        let e = entry_mut(&mut self.bodies, id)?;
        let k = &mut self
            .kernels
            .get_mut(e.context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        let identities = self.identities;
        let key_of = |v| identities.object(e.namespace, v);
        let attributes = &mut self.attributes;
        let mut env = NotifyEnv {
            records: &mut self.records,
            attributes,
            context: Some(&mut k.context),
            key_of: &key_of,
        };
        action(e.body.brep_mut(), &mut env)
    }
    fn retain_hcr(&mut self, context_of: BrepId, hcr: Hcr) -> Result<BrepId> {
        let context = self.context_of(context_of)?;
        // Register the session's actual owned scene. No second B-rep is cloned
        // or detached from the session's silhouette/edge-id tables.
        self.insert_body(context, Body::Hcr(Box::new(hcr)))
    }
    fn hcr(
        &mut self,
        original: BrepId,
        inverse: Axis2Placement,
        tolerance: f64,
        angle: f64,
        seams: bool,
        smooth: bool,
        silhouettes: bool,
    ) -> Result<super::access::SweepScene> {
        let source_namespace = entry(&self.bodies, original)?.namespace;
        let scene = self.new_brep(original)?;
        let identities = self.identities;
        let source_key = |e| identities.object(source_namespace, e);
        let result = (|| {
            let mut hcr = self.with_breps_mut(original, scene, |k, source, _, _, _, _, env| {
                Hcr::with_transform(
                    k,
                    env,
                    source,
                    &source_key,
                    &inverse,
                    HcrOptions {
                        approx_tol_3d: tolerance,
                        ang_tol_rad: angle,
                        display_seams: seams,
                        display_smooth_edges: smooth,
                    },
                )
            })?;
            hcr.set_hcr_for_silhouettes(silhouettes);
            entry_mut(&mut self.bodies, scene)?.body = Body::Hcr(Box::new(hcr));
            let e = entry_mut(&mut self.bodies, scene)?;
            let k = &mut self
                .kernels
                .get_mut(e.context.0 as usize)
                .ok_or_else(|| invalid("unknown context"))?
                .kernel;
            if let Body::Hcr(hcr) = &mut e.body {
                hcr.compute_global_visibility(k)?;
            }
            Ok(super::access::SweepScene { brep: scene })
        })();
        if result.is_err() {
            self.delete_brep(scene);
        }
        result
    }
    fn hcr_session(&self, scene: BrepId) -> Result<&Hcr> {
        match &entry(&self.bodies, scene)?.body {
            Body::Hcr(h) => Ok(h),
            Body::Owned(_) | Body::Borrowed(_) => Err(invalid("body is not an HCR session")),
        }
    }
    fn new_brep(&mut self, context_of: BrepId) -> Result<BrepId> {
        self.create_brep(self.context_of(context_of)?)
    }
    fn delete_brep(&mut self, id: BrepId) {
        if self.contains_brep(id) {
            if let Err(e) = self.remove_brep(id) {
                self.cleanup_errors.push(e);
            }
        }
    }
    fn tag(&self, value: SweepEntity) -> Result<Option<TagData>> {
        let (b, e) = entity(value);
        Ok(self.tag_at(self.object_ref(b, e)?.key))
    }
    fn add_tag(&mut self, value: SweepEntity, tag: TagData) -> Result<()> {
        let (b, e) = entity(value);
        let key = self.object_ref(b, e)?.key;
        let attributes = self.attributes_mut(b)?;
        let h = attributes.insert(Attribute::tag(ids::TAG, tag, Behavior::Copy))?;
        attributes.add_attribute(key, h)
    }
    fn curve_tag(&self, edge: EdgeRef) -> Result<Option<TagData>> {
        Ok(self.tag_at(self.curve_object(edge)?.key))
    }
    fn set_editing(&mut self, id: BrepId, editing: bool) -> Result<bool> {
        let b = self.brep_mut(id)?;
        let old = b.editing_enabled();
        b.set_editing_enabled(editing);
        Ok(old)
    }
    fn delete_merge(&mut self, id: SweepMergeId) {
        if let Some(session) = self.merges.get_mut(id.0 as usize).and_then(Option::take) {
            for body in session.temporaries {
                if self.contains_brep(body) {
                    if let Err(error) = self.remove_brep(body) {
                        self.cleanup_errors.push(error);
                    }
                }
            }
        }
    }
    fn new_merge(
        &mut self,
        context_of: BrepId,
        destination: BrepId,
        source: BrepId,
        tolerance: f64,
        angle: f64,
    ) -> Result<SweepMergeId> {
        let session = merge::Session::new(self, context_of, destination, source, tolerance, angle)?;
        let id =
            SweepMergeId(u32::try_from(self.merges.len()).map_err(|_| invalid("too many merges"))?);
        self.merges.push(Some(session));
        Ok(id)
    }
    fn copy_faces(
        &mut self,
        source: BrepId,
        faces: &[FaceId],
        destination: BrepId,
        merge: SweepMergeId,
        edge_mates: &mut super::access::BTreeEdgeMap,
    ) -> Result<()> {
        self.run_merge(merge, |k, driver| {
            driver.copy_faces(k, source, faces, destination, edge_mates)
        })
    }
    fn merge_operands(&self, id: SweepMergeId) -> Result<(BrepId, BrepId)> {
        self.merges
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("unknown or released merge"))?
            .operands()
    }
    fn merge_relations(
        &mut self,
        id: SweepMergeId,
    ) -> Result<&mut crate::boolean::topology_intersector::p1::Relations> {
        Ok(&mut self
            .merges
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
            .ok_or_else(|| invalid("unknown or released merge"))?
            .intersector
            .merge
            .intersector)
    }
    fn piecewise_merge(
        &mut self,
        id: SweepMergeId,
        use_existing_topology: bool,
        create_new_breps_for_faces: bool,
    ) -> Result<BrepId> {
        self.piecewise_merge_skipping(
            id,
            None,
            &[],
            use_existing_topology,
            create_new_breps_for_faces,
        )
    }
    fn union(&mut self, id: SweepMergeId) -> Result<BrepId> {
        self.run_merge(id, |k, driver| driver.union(k))
    }
    fn lock_mark(&mut self, id: BrepId, mask: i32) -> Result<MarkType> {
        let c = self.context_of(id)?;
        let e = self
            .kernels
            .get_mut(c.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?;
        if ![
            MarkType::Mark,
            MarkType::Mark2,
            MarkType::Mark3,
            MarkType::MarkIo,
            MarkType::MarkAssert,
        ]
        .into_iter()
        .any(|m| mask & m.code() != 0 && !e.kernel.context.is_mark_locked(m))
        {
            return Err(invalid("no permitted unlocked mark"));
        }
        let lock = MarkLock::new(std::slice::from_mut(&mut e.kernel.context), 0, mask)?;
        let mark = lock.mark_type();
        e.locks.push(lock);
        Ok(mark)
    }
    fn unlock_mark(&mut self, id: BrepId, mark: MarkType) -> Result<()> {
        let c = self.context_of(id)?;
        let e = self
            .kernels
            .get_mut(c.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?;
        let index = e
            .locks
            .iter()
            .rposition(|l| l.mark_type() == mark)
            .ok_or_else(|| invalid("mark lock not owned by context"))?;
        let mut lock = e.locks.remove(index);
        lock.release(std::slice::from_mut(&mut e.kernel.context))
    }
    fn is_marked(&self, value: SweepEntity, mark: MarkType) -> Result<bool> {
        let (b, e) = entity(value);
        let key = self.object_ref(b, e)?.key;
        let context = &self.kernel(b)?.context;
        Ok(self
            .records
            .get(&key)
            .is_some_and(|t| t.is_marked(context, mark)))
    }
    fn mark(&mut self, value: SweepEntity, mark: MarkType) -> Result<()> {
        let (b, e) = entity(value);
        let key = self.object_ref(b, e)?.key;
        let c = self.context_of(b)?;
        let k = &self
            .kernels
            .get(c.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        self.records.or_default(key).mark(Some(&k.context), mark);
        Ok(())
    }
    fn collect_faces(
        &mut self,
        face: FaceRef,
        mark: MarkType,
        faces: &mut Vec<FaceId>,
    ) -> Result<()> {
        let e = entry(&self.bodies, face.0)?;
        let k = &self
            .kernels
            .get(e.context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        traverser::collect_faces(
            k,
            e.body.brep(),
            &mut RecordMarks {
                records: &mut self.records,
                namespace: e.namespace,
                identities: self.identities,
            },
            Some(face.1),
            mark,
            faces,
            None,
            None,
        )
    }
    /// `SmBrep::RemoveFaces`, notifying the store's lent context. The default's
    /// kernel-callback variant would lend that context a second time.
    fn remove_faces(&mut self, brep: BrepId, faces: &[FaceId]) -> Result<()> {
        self.with_brep_mut(brep, |kernel, brep, _, env| {
            let editing = brep.editing_enabled();
            crate::topology::brep::p5::remove_faces_notified(kernel, brep, editing, faces, env)
        })
    }
    /// `SmBrep::RemoveAllTopology`, notifying the store's lent context (as
    /// [`Self::remove_faces`]).
    fn remove_all_topology(&mut self, brep: BrepId) -> Result<()> {
        self.with_brep_mut(brep, |kernel, brep, _, env| {
            crate::topology::brep::p10::remove_all_topology_notified(kernel, brep, env)
        })
    }
    /// `SmStitch(SmSweepStitchCallback, tol, TRUE, TRUE).DoStitching()`, editing
    /// through the store's lent context (as [`Self::remove_faces`]). Split curves
    /// take the caller's identities.
    fn stitch(
        &mut self,
        brep: BrepId,
        sweep: &mut super::TopologySweep,
        tolerance: f64,
        making_manifold_solid: bool,
    ) -> Result<()> {
        let identities = self.identities;
        let new_curve = |edge: EdgeId, type_code: i64| {
            identities
                .0
                .ok_or_else(|| invalid("new split curve needs its caller identity"))?
                .new_curve(brep, edge, type_code)
        };
        self.with_brep_mut(brep, |kernel, model, _, env| {
            let curve_identity = if identities.actual_curve_identities() {
                crate::topology::brep::p9::CurveIdentity::Actual(
                    &crate::topology::brep::p9::issue_curve_identity,
                )
            } else {
                crate::topology::brep::p9::CurveIdentity::Checked(&new_curve)
            };
            let mut edits = crate::heal::stitch::p1::BorrowedStitchEdits {
                env,
                curve_identity,
            };
            let mut callback = super::access::SweepStitchCallback { brep, sweep };
            let mut stitch =
                crate::heal::stitch::p1::Stitch::new(&mut callback, tolerance, true, true);
            stitch.making_manifold_solid = making_manifold_solid;
            stitch.edits = Some(&mut edits);
            stitch
                .do_stitching(
                    kernel,
                    model,
                    None,
                    None,
                    crate::heal::stitch::p2::MinGapRequest::default(),
                )
                .map(|_| ())
        })
    }
}

impl PrimitiveAccess for SweepStore<'_> {
    fn with_primitive_brep<T>(
        &mut self,
        b: BrepId,
        action: impl FnOnce(&mut Kernel, &mut Brep) -> Result<T>,
    ) -> Result<T> {
        // This callback receives no NotifyEnv. Keep callbacks on the live Kernel
        // rather than moving them into an environment the caller cannot access.
        let e = entry_mut(&mut self.bodies, b)?;
        let k = &mut self
            .kernels
            .get_mut(e.context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        action(k, e.body.brep_mut())
    }
    fn delete_primitive_faces(&mut self, id: BrepId, faces: &[FaceId]) -> Result<()> {
        let e = entry_mut(&mut self.bodies, id)?;
        let k = &mut self
            .kernels
            .get_mut(e.context.0 as usize)
            .ok_or_else(|| invalid("unknown context"))?
            .kernel;
        let identities = self.identities;
        let key_of = |entity| identities.object(e.namespace, entity);
        KernelManifoldIntersector::delete_faces_with_keys(
            k,
            e.body.brep_mut(),
            faces,
            &mut self.records,
            &mut self.attributes,
            &key_of,
        )
    }
}

impl Drop for SweepStore<'_> {
    fn drop(&mut self) {
        for entry in &mut self.kernels {
            for mut lock in entry.locks.drain(..) {
                let _ = lock.release(std::slice::from_mut(&mut entry.kernel.context));
            }
        }
        for index in self.bodies.base as usize..self.bodies.len() {
            if let Ok(index) = u32::try_from(index) {
                if let Err(error) = self.remove_brep(BrepId::from_index(index)) {
                    if self.contains_brep(BrepId::from_index(index)) {
                        self.cleanup_errors.push(error);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "store__borrowed_tests.rs"]
mod borrowed_tests;

#[cfg(test)]
#[path = "store__bounding_box_tests.rs"]
mod bounding_box_tests;

#[cfg(test)]
#[path = "store__production_path_tests.rs"]
mod production_path_tests;

#[cfg(test)]
#[path = "store__persistence_tests.rs"]
mod persistence_tests;

#[cfg(test)]
#[path = "store__borrowed_wire_tests.rs"]
mod borrowed_wire_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
