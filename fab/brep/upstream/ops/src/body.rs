//! A kernel body and the operations every family shares: primitives, copy and transform, counts
//! and volume, and the result contract ([`finish`]).
//!
//! Operations take a body and change it, as the kernel does; an application that keeps its
//! input calls [`Body::copy`] first.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

use solidcore::kernel::Kernel;

use solidcore::geom::attribute::{AttributeStore, ObjectKey};
use solidcore::geom::certified::Verdict;
use solidcore::geom::extent2d::Extent2d;
use solidcore::geom::object::ObjectRef;
use solidcore::mass::integrator::properties::{brep_volume, no_unsure_region, PropertyAttributes};
use solidcore::nurbs::b_spline_surface_n_lib::p2::OrientType;
use solidcore::primitive::api_primitives as primitives;
use solidcore::query::api_queries::brep_is_closed_touching_solids;
use solidcore::query::brep::KeptFaceCaches;
use solidcore::topology::brep::mirror::transform_matrix;
use solidcore::topology::brep::p2::{create_missing_uv_trim_curves, is_manifold_solid};
use solidcore::topology::brep::p3::{brep_copy, brep_copy_mapped};
use solidcore::topology::brep::primitive_outward::{is_outward_primitive, Template};
use solidcore::topology::brep::sheet::turn_over_sheet;
use solidcore::topology::brep::validation::{check_brep, BrepCheck, CheckLevel};
use solidcore::topology::brep::{is_outward_solid, valid_and_outward_failure, SolidTest};
use solidcore::topology::brep_cache::{make_brep_cache, BrepCache, CacheObject, CacheSource};
use solidcore::topology::edgeuse::p1 as edgeuse_p1;
use solidcore::topology::face::p2 as face_p2;
use solidcore::topology::face::p4::upward_loopuses;
use solidcore::topology::{loopuse, vertexuse};
use solidcore::topology::{FaceId, NamingScheme};
use solidcore::{Brep, EntityRef, SolidError, Vec3};

/// The faces a record's open shells use backward, which a body built from its data turns over
/// ([`Body::turn_over_listed`]).
pub use solidcore_convert::brep::backward_sheet_faces;
use solidcore_convert::brep::{
    to_kernel_unchecked, to_record, turn_to_record_side, Order, Unsupported,
};
use solidcore_record::brep::Brep as Record;

use crate::error::status;
use crate::session::{measure_body, read_body, read_held, run, with_body, with_body_proof};
use crate::split::copies_of;
use crate::{Error, Result};

/// A kernel body, with its own lock: the kernel's operations take `&mut Brep`, even to measure.
/// Beside the B-rep it may hold the proof that the B-rep is valid and faces out ([`Outward`]),
/// made on that very B-rep and dropped by any mutable access to it ([`BodyGuard`]): a proof
/// cannot outlive a change of the body it proves (#14830).
#[derive(Debug)]
pub struct Body(Mutex<Held>);

/// What a [`Body`]'s lock holds: the B-rep, and its proof while nothing has changed it, or the
/// template a kernel constructor built it from while nothing has changed it (#14830: proved
/// from the template's closed form when an operation first takes it, [`Expect::of_held`]).
#[derive(Debug)]
pub(crate) struct Held {
    brep: Brep,
    outward: Option<Outward>,
    primitive: Option<Template>,
    /// The body was built from a record its caller trusts (`Body::from_record(_, true)`), so
    /// its check runs validate-only: the record's tolerances are the ones it states (#19593).
    trusted_record: bool,
    /// The search structure ray fires walk ([`RayCache`]), made by the first ray fire and kept
    /// for the next while nothing but ray fires has had the B-rep (and used only while the
    /// B-rep is in the [`RayState`] it was made from): any other mutable access drops it, as
    /// it drops the proof ([`BodyGuard`]).
    rays: Option<RayCache>,
    /// How many times the B-rep has been open to change: every mutable access counts, whether
    /// or not it changed anything ([`BodyGuard`], [`Body::take_from`]). An operation that
    /// builds its result on a copy reads it with the copy and installs the result only while it
    /// is the same ([`Body::copy_counted`], [`Body::take_from_unchanged`]).
    edits: u64,
}

/// The B-rep cache (`SM_OC_BREP`, the trees a ray's solve walks) of a body's B-rep, with the
/// kernel settings and the [`RayState`] of the B-rep it was made from (#24499). A ray fire's
/// solve may change the B-rep: it prepares missing UV trims, and attaching one may raise edge
/// and vertex tolerances (`SetUVTrimCurve`), which the trees' boxes hold. So the cache is used
/// again only for a B-rep in the state it was made from, as a ray fire that makes its own
/// cache sees it: a ray fire whose solve changed that state makes it again for the next, and
/// once the trims a body's rays need are made, the rays after them share one cache. Any other
/// mutable access drops it with the B-rep's proof, and a call under other settings makes it
/// again.
#[derive(Debug)]
pub(crate) struct RayCache {
    settings: Settings,
    state: RayState,
    cache: BrepCache,
    /// The face surface caches (each face's trimmed cache and its tree) the solves of the
    /// B-rep made, for the next ray's solves. When a solve changes the B-rep's state, the
    /// caches of the faces whose [`FaceInputs`] it left as they were stay, and the others go.
    /// Boxed: its key holds the kernel's settings, and a body is moved by value.
    faces: Box<KeptFaceCaches>,
    /// Each face's [`FaceInputs`] in that state, to tell which face caches a change leaves.
    inputs: BTreeMap<FaceId, FaceInputs>,
}

/// What of a B-rep a face's surface cache build reads that a ray's solve may change: the body's
/// and the face's tolerances and the face's UV domain; for each edge use of its loops, whether
/// it and its mate hold a UV trim and its edge's tolerance; and the tolerance of each vertex of
/// its loops. The build reads the face's surface, its loops' trims, vertex uses, edge and vertex
/// tolerances (`CreateUVTrimCurves`, the implants, the tree's point classifications), and none
/// of another face's; a solve changes only trims and tolerances (the topology, the surfaces and
/// the domains stay). Equal inputs give the same cache, so a face cache kept across a change
/// that leaves them equal answers as a cache built now (#24499's follow-up).
#[derive(Debug, PartialEq)]
struct FaceInputs {
    bits: Vec<u64>,
    domain: Extent2d,
}

impl FaceInputs {
    /// The inputs of face `f` of `b` now.
    fn of(b: &Brep, f: FaceId) -> solidcore::Result<FaceInputs> {
        let face = b.face(f)?;
        let mut bits = vec![b.tolerance().to_bits(), face.tolerance.to_bits()];
        for lu in upward_loopuses(b, f, false, None)? {
            for eu in loopuse::edgeuses(b, lu, None, None)? {
                let record = b.edgeuse(eu)?;
                bits.push(u64::from(record.uv_trim_curve.is_some()));
                let mate_trim = match edgeuse_p1::mate(b, eu)? {
                    Some(mate) => u64::from(b.edgeuse(mate)?.uv_trim_curve.is_some()),
                    None => 2,
                };
                bits.push(mate_trim);
                bits.push(match record.edge {
                    Some(e) => b.edge(e)?.tolerance.to_bits(),
                    None => u64::MAX,
                });
            }
            for vu in loopuse::vertexuses(b, lu, None)? {
                let v = match vu {
                    Some(vu) => vertexuse::vertex(b, vu)?,
                    None => None,
                };
                bits.push(match v {
                    Some(v) => b.vertex(v)?.tolerance.to_bits(),
                    None => u64::MAX,
                });
            }
        }
        Ok(FaceInputs {
            bits,
            domain: face.uv_domain,
        })
    }

    /// The inputs of every face of `b` now (a face whose inputs cannot be read has none, and
    /// keeps no cache across a change).
    fn of_faces(b: &Brep) -> BTreeMap<FaceId, FaceInputs> {
        b.faces()
            .ids()
            .filter_map(|f| FaceInputs::of(b, f).ok().map(|inputs| (f, inputs)))
            .collect()
    }
}

/// What of a B-rep a ray fire's solve may change and its B-rep cache reads: how many edge uses
/// hold a UV trim, the body, edge, vertex and face tolerances, and the faces' UV domains, in
/// arena order (#24499). Two equal states give the same cache; a trim made or a tolerance raised
/// tells them apart.
#[derive(Debug, PartialEq)]
pub(crate) struct RayState {
    trims: usize,
    tolerances: Vec<u64>,
    domains: Vec<Extent2d>,
}

impl RayState {
    /// The state of `b` now: one walk over its edge uses, edges, vertices and faces.
    pub(crate) fn of(b: &Brep) -> RayState {
        let edges = b.edges().iter().map(|(_, e)| e.tolerance);
        let vertices = b.vertices().iter().map(|(_, v)| v.tolerance);
        let faces = b.faces().iter().map(|(_, f)| f.tolerance);
        RayState {
            trims: b
                .edgeuses()
                .iter()
                .filter(|(_, eu)| eu.uv_trim_curve.is_some())
                .count(),
            tolerances: std::iter::once(b.tolerance())
                .chain(edges)
                .chain(vertices)
                .chain(faces)
                .map(f64::to_bits)
                .collect(),
            domains: b.faces().iter().map(|(_, f)| f.uv_domain).collect(),
        }
    }
}

impl RayCache {
    /// The cache `slot` keeps when it was made under `k`'s settings from `b` in the state it
    /// is in now, else the one made for `b` keyed by `keys` (as a ray fire without a kept
    /// cache makes it, `BrepQuery::cache`), kept in `slot` from now on; with the face surface
    /// caches kept beside it: those the earlier rays' solves made, less those of the faces
    /// whose [`FaceInputs`] changed since (all of them under other settings).
    ///
    /// # Errors
    /// Those of the cache's build ([`make_brep_cache`]); the slot is then left empty.
    pub(crate) fn kept_with_faces<'c>(
        slot: &'c mut Option<RayCache>,
        k: &Kernel,
        b: &Brep,
        keys: &dyn Fn(CacheObject) -> ObjectRef,
    ) -> solidcore::Result<(&'c BrepCache, &'c KeptFaceCaches)> {
        let settings = Settings::of(k);
        let state = RayState::of(b);
        let kept = match slot.take() {
            Some(kept) if kept.settings == settings && kept.state == state => kept,
            Some(old) if old.settings == settings => {
                // a solve made trims or raised tolerances: keep the caches of the faces
                // whose inputs it left as they were
                let inputs = FaceInputs::of_faces(b);
                old.faces.retain_faces(|f| {
                    old.inputs
                        .get(&f)
                        .is_some_and(|i| inputs.get(&f) == Some(i))
                });
                RayCache {
                    settings,
                    state,
                    cache: make_brep_cache(k, CacheSource::Brep(b), keys)?,
                    faces: old.faces,
                    inputs,
                }
            }
            _ => RayCache {
                settings,
                state,
                cache: make_brep_cache(k, CacheSource::Brep(b), keys)?,
                faces: Box::new(KeptFaceCaches::new()),
                inputs: FaceInputs::of_faces(b),
            },
        };
        let kept = slot.insert(kept);
        Ok((&kept.cache, &kept.faces))
    }
}

/// What a body taken out of its lock brings for its proof ([`Body::take_held`]): the proof it
/// held, the template it was built from, both or neither.
#[derive(Debug, Default)]
pub(crate) struct Proof {
    outward: Option<Outward>,
    primitive: Option<Template>,
}

impl Proof {
    /// The proof `outward` alone (a result's, [`finish_proved`]'s), if any.
    pub(crate) fn proved(outward: Option<Outward>) -> Proof {
        Proof {
            outward,
            primitive: None,
        }
    }
}

/// The proof that a B-rep is valid and faces out ([`valid_and_outward_failure`] answering
/// `None` for it), with
/// the kernel settings it was made under. Made only by [`prove`], on the B-rep it is then kept
/// beside; it stands for that B-rep only while it is unchanged ([`BodyGuard`]) and the
/// kernel's settings are the same ([`Outward::holds`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Outward {
    settings: Box<Settings>,
}

/// The kernel settings a proof depends on: its tolerances and the upstream fixes (which change
/// the validity check and the enclosure), and the context's model size estimate, size ratio and
/// zone tolerance (which tolerance queries read). A session names its fixes per call
/// ([`crate::session::set_fixes`], [`crate::session::set_thread_fixes`]), so they can differ
/// between two operations; a proof made under other settings is not taken.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    tolerances: solidcore::kernel::Tolerances,
    fixes: solidcore::kernel::UpstreamFixes,
    /// The context's stored model size estimate, size ratio and zone tolerance, by their bits.
    context: [u64; 3],
}

impl Settings {
    fn of(k: &Kernel) -> Settings {
        Settings {
            tolerances: k.tolerances,
            fixes: k.fixes,
            context: [
                k.context.stored_model_size_estimate().to_bits(),
                k.context.stored_large_small_size_ratio().to_bits(),
                k.context.this_zone_tol_3d().to_bits(),
            ],
        }
    }
}

impl Outward {
    /// Whether the proof stands under `k`'s settings: the ones it was made under.
    fn holds(&self, k: &Kernel) -> bool {
        *self.settings == Settings::of(k)
    }
}

/// The proof that `b` is valid and faces out, if it is ([`valid_and_outward_failure`], the part
/// of the solid tests after their topology test): the only maker of an [`Outward`].
///
/// # Errors
/// The kernel's, from the validity check and the volume's sign.
fn prove(k: &mut Kernel, b: &mut Brep) -> solidcore::Result<Option<Outward>> {
    Ok(prove_naming(k, b)?.ok())
}

/// As [`prove`], naming the test the body fails where it is not a valid outward solid: the
/// kernel's [`SolidTest`], so a caller can tell a body that is not a solid from one whose
/// volume sign the kernel could not decide ([`SolidTest::VolumeUndecided`]).
///
/// # Errors
/// The kernel's, from the validity check and the volume's sign.
fn prove_naming(
    k: &mut Kernel,
    b: &mut Brep,
) -> solidcore::Result<std::result::Result<Outward, SolidTest>> {
    give_missing_trims(k, b)?;
    match valid_and_outward_failure(k, b)? {
        None => Ok(Ok(Outward {
            settings: Box::new(Settings::of(k)),
        })),
        Some(test) => Ok(Err(test)),
    }
}

/// The step a body takes before its proof (#21105): every use on a face gets its UV trim
/// ([`create_missing_uv_trim_curves`]), once and in that call's order, as an edit of the body,
/// with the tolerance raises attaching a trim makes. The validity check builds a missing trim
/// only on a copy and leaves the body as it was, so without this step every proof of a body
/// that lacks trims (one made by [`Body::from_record`], which makes none, or an operation's
/// result) would build them again; after it the check runs on the body and builds none, nor
/// does a later proof.
///
/// A trim that cannot be built stays missing (the call stops at the first one), and its failure
/// is not this step's answer: the check builds the same trim on its copy and answers for it as
/// it did on the body before, by the rule it applies to that build (the face walk and the
/// pointer pass's face check go on past every failure but a cancellation or an unported step).
/// Those two stop the proof here too.
///
/// # Errors
/// The kernel's cancellation and unported statuses.
fn give_missing_trims(k: &Kernel, b: &mut Brep) -> solidcore::Result<()> {
    match create_missing_uv_trim_curves(k, b) {
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// A [`Body`] locked: the B-rep to read through `Deref`; through `DerefMut` it is handed out
/// only once the proof beside it is dropped, so no change of the B-rep keeps a proof made
/// before it.
#[derive(Debug)]
#[doc(hidden)] // public only for the bridge below ([`Body::kernel`])
pub struct BodyGuard<'a>(MutexGuard<'a, Held>);

impl std::ops::Deref for BodyGuard<'_> {
    type Target = Brep;
    fn deref(&self) -> &Brep {
        &self.0.brep
    }
}

impl std::ops::DerefMut for BodyGuard<'_> {
    fn deref_mut(&mut self) -> &mut Brep {
        self.0.outward = None;
        self.0.primitive = None;
        self.0.rays = None;
        self.0.edits = self.0.edits.wrapping_add(1);
        &mut self.0.brep
    }
}

// Not upstream: a body this thread's next change of it must find as it was, and how
// many times its B-rep had been open to change then (`expecting_unchanged`).
thread_local! {
    static EXPECT_UNCHANGED: std::cell::Cell<Option<(usize, u64)>> =
        const { std::cell::Cell::new(None) };
}

fn body_key(body: &Body) -> usize {
    std::ptr::from_ref(body) as usize
}

/// `f`, during which the first change of `body` this thread keeps ([`with_body`] and its kin
/// committing, [`Body::take_from_unchanged`] installing) is kept only where the body is as it
/// was when it had been open to change `edits` times: a retry of an operation that failed on
/// `body` (whose rollback left that count, [`BodyGuard::reset_edits`]) never installs a result
/// on a body another call changed meanwhile, as its picks, indices into the body's lists, may
/// name other entities there. Where it was changed, that change is not kept and the call
/// answers [`Error::ChangedMeanwhile`].
pub(crate) fn expecting_unchanged<T>(body: &Body, edits: u64, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<(usize, u64)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0;
            EXPECT_UNCHANGED.with(|c| c.set(before));
        }
    }
    let _restore = Restore(EXPECT_UNCHANGED.with(|c| c.replace(Some((body_key(body), edits)))));
    f()
}

/// Whether `body`, its lock held with the count `edits`, is not as [`expecting_unchanged`]
/// expects it on this thread. False where nothing is expected of it.
pub(crate) fn changed_since_expected(body: &Body, edits: u64) -> bool {
    EXPECT_UNCHANGED.with(|c| {
        c.get()
            .is_some_and(|(key, want)| key == body_key(body) && want != edits)
    })
}

/// A change of `body` was kept: what [`expecting_unchanged`] expected of it is answered.
pub(crate) fn expected_change_kept(body: &Body) {
    EXPECT_UNCHANGED.with(|c| {
        if c.get().is_some_and(|(key, _)| key == body_key(body)) {
            c.set(None);
        }
    });
}

impl Body {
    /// How many times this body's B-rep has been open to change ([`Held::edits`]).
    pub(crate) fn edits_now(&self) -> u64 {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).edits
    }
}

impl BodyGuard<'_> {
    /// How many times the B-rep has been open to change ([`Held::edits`]).
    pub(crate) fn edits(&self) -> u64 {
        self.0.edits
    }

    /// Not upstream: after an edit that was rolled back, the B-rep exactly as it was
    /// when the lock was taken with the count `edits`: the count as it was, so a copy or an
    /// expectation read before the edit still finds the body unchanged. The proof and the kept
    /// ray structure the edit dropped stay dropped.
    pub(crate) fn reset_edits(&mut self, edits: u64) {
        self.0.edits = edits;
    }

    /// A copy of the proof and template the body holds beside its B-rep, for an operation that
    /// works on a copy of the B-rep (the same content, so the same proof stands for it, as
    /// [`Body::copy_counted`]'s copy keeps it): [`Expect::of_held`] then reads it instead of
    /// proving the copy again.
    pub(crate) fn proof(&self) -> Proof {
        Proof {
            outward: self.0.outward.clone(),
            primitive: self.0.primitive,
        }
    }

    /// The B-rep for a ray fire, with the slot of its kept search structure ([`RayCache`]): the
    /// proof and the template dropped, as any mutable access drops them, the kept structure
    /// kept (#24499).
    pub(crate) fn for_rays(&mut self) -> (&mut Brep, &mut Option<RayCache>) {
        let held = &mut *self.0;
        held.outward = None;
        held.primitive = None;
        held.edits = held.edits.wrapping_add(1);
        (&mut held.brep, &mut held.rays)
    }

    /// The B-rep for an edit that takes the body's proof and template with it
    /// ([`crate::session::with_body_proof`]): both taken out (so neither stays beside a B-rep
    /// the edit changes), the kept ray structure dropped, as any mutable access drops them.
    pub(crate) fn take_proof(&mut self) -> (&mut Brep, Proof) {
        let held = &mut *self.0;
        held.rays = None;
        let proof = Proof {
            outward: held.outward.take(),
            primitive: held.primitive.take(),
        };
        (&mut held.brep, proof)
    }

    /// Keeps `proof`: a proof made on the B-rep this body now holds ([`finish_proved`]'s), or
    /// the proof and template the body held before an edit that left its B-rep as it was.
    pub(crate) fn keep_proof(&mut self, proof: Proof) {
        self.0.outward = proof.outward;
        self.0.primitive = proof.primitive;
    }

    /// Whether this body came from a record its caller trusts.
    pub(crate) fn trusted_record(&self) -> bool {
        self.0.trusted_record
    }

    /// Marks this body as one built from a record its caller trusts.
    pub(crate) fn set_trusted_record(&mut self) {
        self.0.trusted_record = true;
    }

    /// Replaces any attribute with `id` on each target entity with the supplied application
    /// attribute, leaving geometry, topology and tolerances untouched so the body's proof,
    /// primitive template and ray cache stay valid (solidcore#3714). Increments `edits` once
    /// before the first attempted mutation in a non-empty batch so a stale copy taken earlier
    /// (`Body::copy_counted`) cannot overwrite the new attributes via `Body::take_from_unchanged`.
    pub(crate) fn replace_attributes(
        &mut self,
        id: u64,
        entries: impl IntoIterator<Item = (EntityRef, solidcore::geom::attribute::Attribute)>,
    ) -> solidcore::Result<()> {
        let mut entries = entries.into_iter().peekable();
        if entries.peek().is_none() {
            return Ok(());
        }
        let held = &mut *self.0;
        held.edits = held.edits.wrapping_add(1);
        for (e, attr) in entries {
            let old = held
                .brep
                .entity_attributes(e)
                .into_iter()
                .find(|(_, a)| a.attribute_id() == id)
                .map(|(h, _)| h);
            if let Some(h) = old {
                held.brep.remove_attribute(e, h)?;
            }
            held.brep.add_attribute(e, attr)?;
        }
        Ok(())
    }
}

/// What a [`Body`]'s B-rep is now, as a token ([`Body::stamp`]): two stamps are equal only when
/// they are of the same B-rep with nothing written to it between them. For a caller that tells
/// an operation something it found of the body (`crate::BlendOptions::input_checked`) and must
/// tell it only of that body as it found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyStamp(solidcore::topology::WriteStamps);

impl Body {
    /// This body's B-rep as it is now ([`BodyStamp`]).
    #[must_use]
    pub fn stamp(&self) -> BodyStamp {
        BodyStamp(self.lock().write_stamps())
    }
}

/// A temporary bridge for SolidCraft's kernel wrapper (`crates/smlib`), which still calls the
/// kernel crate itself for the operation families not yet moved onto this crate: it makes a
/// body from a kernel B-rep and locks a body for its B-rep. Not part of the API: no other
/// client may use it, and it is deleted with the last family (tangency-labs/solidcore#3304).
#[doc(hidden)]
impl Body {
    /// A body of the kernel B-rep `b`, with no proof ([`Body::new`]).
    #[must_use]
    pub fn from_kernel(b: Brep) -> Body {
        Body::new(b)
    }

    /// The kernel's body, locked ([`Body::lock`]): a body an earlier panic left unfinished is
    /// still handed out, so the caller asks [`Body::kernel_left_unfinished`] first.
    pub fn kernel(&self) -> BodyGuard<'_> {
        self.lock()
    }

    /// Whether a panic interrupted an edit of this body ([`Body::is_poisoned`]).
    #[must_use]
    pub fn kernel_left_unfinished(&self) -> bool {
        self.is_poisoned()
    }
}

impl Body {
    /// A body the kernel made.
    #[must_use]
    pub fn new(b: Brep) -> Body {
        Body::held(b, None)
    }

    /// A body with the proof [`finish_proved`] made on it, if any.
    #[must_use]
    pub fn held(brep: Brep, outward: Option<Outward>) -> Body {
        Body(Mutex::new(Held {
            brep,
            outward,
            primitive: None,
            trusted_record: false,
            rays: None,
            edits: 0,
        }))
    }

    /// A body a kernel constructor has just built from `t`, unproved: an operation that first
    /// takes it proves it from `t`'s closed form ([`Expect::of_held`]), so a body only measured
    /// is never proved.
    #[must_use]
    pub(crate) fn primitive(brep: Brep, t: Template) -> Body {
        Body(Mutex::new(Held {
            brep,
            outward: None,
            primitive: Some(t),
            trusted_record: false,
            rays: None,
            edits: 0,
        }))
    }

    /// The kernel's body, locked. A body an earlier panic left unfinished is still handed out;
    /// [`with_body`] refuses it first.
    pub fn lock(&self) -> BodyGuard<'_> {
        BodyGuard(self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Two different bodies locked at once, returned in the order given. They are locked in one
    /// order whichever is given first (by address, which stays put while both are borrowed), so
    /// two calls holding the same two bodies, on threads of their own, never wait on each other
    /// for good. The only way ops holds two bodies at once.
    pub(crate) fn lock_pair<'a>(a: &'a Body, b: &'a Body) -> (BodyGuard<'a>, BodyGuard<'a>) {
        if std::ptr::from_ref(a) < std::ptr::from_ref(b) {
            let ga = a.lock();
            (ga, b.lock())
        } else {
            let gb = b.lock();
            (a.lock(), gb)
        }
    }

    /// The kernel's body, locked, unless a panic left it unfinished or it is held now (never
    /// waited for): why not, if not.
    pub(crate) fn try_read(&self) -> std::result::Result<BodyGuard<'_>, &'static str> {
        self.0.try_lock().map(BodyGuard).map_err(|e| match e {
            TryLockError::Poisoned(_) => "the body was left unfinished by a panic: not written",
            TryLockError::WouldBlock => "the body was held: not written",
        })
    }

    /// The kernel's body taken out, leaving it empty, with its proof and its template: the one
    /// way either leaves a body (under one lock, before anything can change the B-rep).
    pub(crate) fn take_held(&self) -> (Brep, Proof) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let proof = Proof {
            outward: held.outward.take(),
            primitive: held.primitive.take(),
        };
        held.rays = None;
        held.edits = held.edits.wrapping_add(1);
        (std::mem::replace(&mut held.brep, Brep::new()), proof)
    }

    /// `other`'s B-rep, proof and template put in this body's place (its own dropped), under
    /// one lock: for an operation whose result was built as another body.
    pub(crate) fn take_from(&self, other: &Body) {
        let (brep, proof) = other.take_held();
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.brep = brep;
        held.outward = proof.outward;
        held.primitive = proof.primitive;
        held.rays = None;
        held.edits = held.edits.wrapping_add(1);
    }

    /// [`Body::take_from`] only while this body is as [`Body::copy_counted`] found it: nothing
    /// has opened its B-rep to change since `seen`. Checked and installed under one lock, so no
    /// edit can come between. False, both bodies untouched, where something did: the newer
    /// body stays and the result built on the older one is not installed.
    pub(crate) fn take_from_unchanged(&self, other: &Body, seen: u64) -> bool {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.edits != seen || changed_since_expected(self, held.edits) {
            return false;
        }
        expected_change_kept(self);
        let (brep, proof) = other.take_held();
        held.brep = brep;
        held.outward = proof.outward;
        held.primitive = proof.primitive;
        held.rays = None;
        held.edits = held.edits.wrapping_add(1);
        true
    }

    /// Whether the body holds the proof that it is valid and faces out (tests only).
    #[cfg(test)]
    pub(crate) fn holds_proof(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .outward
            .is_some()
    }

    /// Whether the body keeps the search structure a ray fire made ([`RayCache`], tests only).
    #[cfg(test)]
    pub(crate) fn keeps_rays(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .rays
            .is_some()
    }

    /// Whether the search structure the body keeps was made from its B-rep as it is now, so
    /// the next ray fire walks it again ([`RayState`], tests only).
    #[cfg(test)]
    pub(crate) fn kept_rays_fit(&self) -> bool {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.rays
            .as_ref()
            .is_some_and(|kept| kept.state == RayState::of(&held.brep))
    }

    /// Whether a panic interrupted an edit of this body.
    #[must_use]
    pub(crate) fn is_poisoned(&self) -> bool {
        self.0.is_poisoned()
    }

    /// The kernel's body, taken out.
    #[must_use]
    #[allow(dead_code)] // the families' operations take their operands out
    pub(crate) fn into_inner(self) -> Brep {
        self.0
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .brep
    }

    /// A deep copy (`SmApiBrepCopy`): the same topology in the same order, with the attributes
    /// its entities carry. The copy holds what the body holds beside its B-rep, read under the
    /// lock the copy is made under: the proof that it is valid and faces out, or the template
    /// it was built from. Both are statements about the B-rep's geometry and topology, which
    /// the copy has unchanged, so an operation that takes the copy does not prove it again.
    ///
    /// # Errors
    /// Those of the kernel's copy; [`Error::Internal`] for a body a panic left unfinished.
    pub fn copy(&self) -> Result<Body> {
        self.copy_counted().map(|(copy, _)| copy)
    }

    /// [`Body::copy`], with how many times this body's B-rep had been open to change when the
    /// copy was made, read under the same lock: what [`Body::take_from_unchanged`] checks
    /// before it installs a result built on the copy.
    ///
    /// # Errors
    /// Those of [`Body::copy`].
    pub(crate) fn copy_counted(&self) -> Result<(Body, u64)> {
        let (brep, outward, primitive, trusted_record, edits) =
            read_held("SmApiBrepCopy", self, |k, held| {
                Ok(Some((
                    brep_copy(k, held)?,
                    held.0.outward.clone(),
                    held.0.primitive,
                    held.0.trusted_record,
                    held.0.edits,
                )))
            })?
            .ok_or(Error::Exception)?;
        let copy = Body(Mutex::new(Held {
            brep,
            outward,
            primitive,
            trusted_record,
            rays: None,
            edits: 0,
        }));
        Ok((copy, edits))
    }

    /// The order of the body's own lists: record face, edge and vertex `i` is the kernel's
    /// `i`th, as the kernel holds them now (no edges split). An operation's result numbers its
    /// entities afresh, so an order is the body's as it is when this is called; picks by point
    /// ([`crate::pick::edges`], [`crate::pick::vertices`]) give indices into these lists.
    #[must_use]
    pub fn own_order(&self) -> Order {
        let g = self.lock();
        Order {
            split_edges: 0,
            faces: g.face_list().to_vec(),
            edges: g.edge_list().to_vec(),
            vertices: g.vertex_list().to_vec(),
        }
    }

    /// A deep copy with `order` mapped to the copy's own entity IDs. The ordering of each
    /// vector is preserved, including an importer's order that differs from the body's lists.
    /// No correspondence by numeric ID or list position is assumed.
    ///
    /// # Errors
    /// Those of [`Self::copy`]; [`Error::Record`] when an entity in `order` has no copy.
    pub fn copy_with_order(&self, order: &Order) -> Result<(Body, Order)> {
        self.copy_counted_with_order(order)
            .map(|(copy, order, _)| (copy, order))
    }

    /// [`Body::copy_with_order`], with how many times this body's B-rep had been open to change
    /// when the copy was made, read under the same lock ([`Body::copy_counted`]).
    ///
    /// # Errors
    /// Those of [`Body::copy_with_order`].
    pub(crate) fn copy_counted_with_order(&self, order: &Order) -> Result<(Body, Order, u64)> {
        let (copy, order, trusted_record, edits) = read_held("SmApiBrepCopy", self, |k, held| {
            let b: &Brep = held;
            let (copy, map) = brep_copy_mapped(k, b)?;
            let Some(faces) = copies_of(&map, &order.faces, EntityRef::Face, |e| match e {
                EntityRef::Face(f) => Some(f),
                _ => None,
            }) else {
                return Ok(Err(Error::Record(
                    "copy record order names a face without a copy".to_owned(),
                )));
            };
            let Some(edges) = copies_of(&map, &order.edges, EntityRef::Edge, |e| match e {
                EntityRef::Edge(x) => Some(x),
                _ => None,
            }) else {
                return Ok(Err(Error::Record(
                    "copy record order names an edge without a copy".to_owned(),
                )));
            };
            let Some(vertices) = copies_of(&map, &order.vertices, EntityRef::Vertex, |e| match e {
                EntityRef::Vertex(v) => Some(v),
                _ => None,
            }) else {
                return Ok(Err(Error::Record(
                    "copy record order names a vertex without a copy".to_owned(),
                )));
            };
            Ok(Ok((
                copy,
                Order {
                    split_edges: 0,
                    faces,
                    edges,
                    vertices,
                },
                held.0.trusted_record,
                held.0.edits,
            )))
        })??;
        let out = Body::new(copy);
        if trusted_record {
            out.lock().set_trusted_record();
        }
        Ok((out, order, edits))
    }

    /// Moves this body by the affine `matrix` (`SmBrep::Transform(matrix, TRUE)`): rows 0-2 the
    /// images of x, y and z, row 3 the translation (`p' = p·A + t`), the fourth column
    /// `(0, 0, 0, 1)`. Reflections mirror it, a non-uniform scale or a shear turns its geometry
    /// into NURBS, tolerances scale with it.
    ///
    /// # Errors
    /// [`Error::Argument`], before the body is touched, for a matrix the kernel does not prove
    /// regular ([`solidcore::Transform::is_regular`] at [`REGULAR_RATIO`]: an entry not finite, a
    /// fourth column that is not `(0, 0, 0, 1)`, a smallest scale not proved above the ratio of
    /// the largest: a flattening, a zero scale; a uniform scale of any size is regular); the
    /// kernel's status, the body put back as it was.
    pub fn transform(&self, matrix: &[[f64; 4]; 4]) -> Result<()> {
        let map = solidcore::Transform { m: *matrix };
        if map.is_regular(REGULAR_RATIO) != Verdict::Yes {
            return Err(Error::Argument);
        }
        // A body built from a trusted record keeps the tolerances it states (#19593). A
        // similarity keeps each edge's distance to its trims, times its scale, as the tolerances
        // are scaled: only the rounding of the moved points is left, and the move proves and
        // raises nothing. Any other map may widen a gap by more than it scales a tolerance, so
        // there a trusted body is covered as every body is (#21780).
        let keeps_stated = self.lock().trusted_record() && map.is_similarity();
        with_body("SmBrep::Transform", self, |k, b| {
            let was = b.validate_only();
            if keeps_stated {
                b.set_validate_only(true);
            }
            let res = transform_matrix(k, b, matrix, true).map_err(status);
            b.set_validate_only(was);
            Ok(res)
        })?
    }

    /// Turns this sheet over ([`turn_over_sheet`], `SmFace::SwapUV` on each face): each face's
    /// side the other way (its surface's u and v swapped, its normal reversed), its edges as they
    /// were, the body valid. Turning a sheet over twice gives it back. `order` is this body's
    /// record order (its record's, from [`Body::from_record`] or [`Body::to_record`]).
    ///
    /// The turned sheet's record, its order and, for each record edge of `order`, the index of
    /// the same edge in the new record: the record numbers edges by its canonical walk, which a
    /// turned face's loops take the other way round (docs/native-brep.md, "Canonical order"), so
    /// picks and history go through this map. The kernel keeps every edge, so the map is a
    /// lookup.
    ///
    /// # Errors
    /// [`Error::Unsupported`] for a body with a closed shell (turned over, a solid would be inside
    /// out), the body as it was; [`Error::Argument`], before the body is touched, for an `order`
    /// that is not this body's (one naming an edge the body does not have); the kernel's status;
    /// those of [`Body::to_record`].
    pub fn turn_over(&self, order: &Order) -> Result<TurnedOver> {
        with_body("turn_over_sheet", self, |k, b| {
            // the kernel keeps every edge, so an order whose edges are all the body's maps
            // through the turned record below; any other is refused before the sheet turns
            let edges: BTreeSet<_> = b.edge_list().iter().collect();
            if !order.edges.iter().all(|e| edges.contains(e)) {
                return Ok(Err(Error::Argument));
            }
            Ok(turn_over_sheet(k, b).map_err(status))
        })??;
        let (record, new_order) = self.to_record()?;
        let now = new_order.record_edges();
        let edges = order
            .edges
            .iter()
            .map(|e| now.get(e).copied().ok_or(Error::Argument))
            .collect::<Result<Vec<u32>>>()?;
        Ok(TurnedOver {
            record,
            order: new_order,
            edges,
        })
    }

    /// Gives the faces at `positions` of this body's face list the side a record gives them by
    /// `forward: false` in an open shell: for a body just built from a record's data (an
    /// application's own import of a record), which lists its faces in the record's order, the
    /// faces [`backward_sheet_faces`] names. The kernel uses every face of an open shell forward
    /// and keeps a sheet face's side in its surface: each face is turned over (`SmFace::SwapUV`)
    /// with its loops started where the record walks them, so the body's record numbers its
    /// faces, edges and vertices as the record does (`solidcore_convert::brep::to_kernel` does
    /// the same for its own import). A position listed twice turns once.
    ///
    /// # Errors
    /// [`Error::Argument`], before the body is touched, for a position past the face list;
    /// [`Error::Unsupported`], before the body is touched, for a face of a closed shell (whose
    /// side its material gives); the kernel's status, the body put back as it was (the call's
    /// rollback).
    pub fn turn_over_listed(&self, positions: &[u32]) -> Result<()> {
        if positions.is_empty() {
            return Ok(());
        }
        with_body("turn_over", self, |k, b| {
            let mut picked = Vec::new();
            for &i in positions {
                let Some(&f) = b.face_list().get(i as usize) else {
                    return Ok(Err(Error::Argument));
                };
                if !picked.contains(&f) {
                    picked.push(f);
                }
            }
            Ok(turn_faces(k, b, &picked))
        })?
    }

    /// Face, edge and vertex counts.
    ///
    /// # Errors
    /// Those of [`with_body`].
    pub fn counts(&self) -> Result<[usize; 3]> {
        read_body("counts", self, |_, b| {
            Ok([
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len(),
            ])
        })
    }

    /// The body's own tolerance, the kernel's: how near two of its points must be to be one
    /// point.
    ///
    /// # Errors
    /// Those of [`with_body`].
    pub fn tolerance(&self) -> Result<f64> {
        read_body("tolerance", self, |_, b| Ok(b.tolerance()))
    }

    /// The enclosed volume (`SmApiBrepComputeVolume`) at `relative_accuracy`, as the kernel's
    /// contract takes it (ops passes it on as given).
    ///
    /// # Errors
    /// [`Error::UnsureRegion`] for a region the kernel is unsure is material (never read as
    /// void, a volume of 0); the kernel's (an accuracy it refuses is its status).
    pub fn volume(&self, relative_accuracy: f64) -> Result<f64> {
        measure_body("brep_volume", self, |k, b| {
            no_unsure_region(b)?;
            let store = AttributeStore::default();
            let attrs = PropertyAttributes {
                store: &store,
                key_of: &|_| ObjectKey(0),
            };
            brep_volume(k, b, relative_accuracy, &attrs)
        })
    }
}

/// Each face of `faces` turned to the side its record gives it
/// ([`turn_to_record_side`]), after checking that every one is a sheet's (both its uses in one
/// shell), so a refusal leaves the body as it was.
fn turn_faces(k: &Kernel, b: &mut Brep, faces: &[FaceId]) -> Result<()> {
    for &f in faces {
        if !sheet_face(b, f).map_err(status)? {
            return Err(Error::Unsupported(
                "turning over a face of a closed shell: its material gives its side",
            ));
        }
    }
    for &f in faces {
        turn_to_record_side(k, b, f).map_err(status)?;
    }
    b.refresh_cached_topology();
    Ok(())
}

/// Whether both uses of face `f` lie in one shell (a sheet's face).
fn sheet_face(b: &Brep, f: FaceId) -> solidcore::Result<bool> {
    let face = b.face(f)?;
    let Some(top) = face.faceuse else {
        return Ok(false);
    };
    let fu = b.faceuse(top)?;
    let Some(mate) = fu.mate else {
        return Ok(false);
    };
    Ok(fu.shell == b.faceuse(mate)?.shell)
}

/// A sheet turned over ([`Body::turn_over`]): its record and order, and where each record edge
/// of the order it was turned with went.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnedOver {
    /// The turned sheet's record.
    pub record: Record,
    /// Its record order.
    pub order: Order,
    /// For each record edge before the turn, its index in `record`.
    pub edges: Vec<u32>,
}

/// The conditioning a body's motion must be proved above, its smallest scale against its
/// largest (a choice of ops: SolidCraft's station maps take the same): a map flattening a body
/// more than this is refused as singular.
pub const REGULAR_RATIO: f64 = 1e-9;

/// A conversion's refusal as the operation's: the kernel's error by its type ([`status`]), the
/// record's by what it is.
pub(crate) fn refused(e: Unsupported) -> Error {
    match e {
        Unsupported::Kernel(e) => status(e),
        Unsupported::Invalid(w) => Error::Record(w.to_owned()),
        Unsupported::NotYet(w) => Error::Unsupported(w),
    }
}

impl Body {
    /// The record as a kernel body ([`to_kernel`]), and the kernel entity each record face,
    /// edge and vertex is: picks and history name entities in record order, and [`Order`] takes
    /// them to the kernel's. `trusted`: the record comes from a modeller that keeps the kernel's
    /// rules, so the kernel's healer is skipped.
    ///
    /// # Errors
    /// [`Error::Record`] for a record that fails its validation or the kernel's limits;
    /// [`Error::Unsupported`] for what the conversion does not carry yet; the kernel's error by
    /// its type.
    pub fn from_record(record: &Record, trusted: bool) -> Result<(Body, Order)> {
        Body::from_record_unchecked(record, trusted, &[])
    }

    /// [`Body::from_record`] of a record whose blend faces `unchecked` (record face indices,
    /// sorted) were built with "Certify geometry" off: they are taken with their stated bounds
    /// and marked, never refused for want of a proof ([`Body::unchecked_faces`],
    /// [`Body::prove_unchecked`]).
    ///
    /// # Errors
    /// As [`Body::from_record`]; [`Error::Record`] for `unchecked` not sorted.
    pub fn from_record_unchecked(
        record: &Record,
        trusted: bool,
        unchecked: &[usize],
    ) -> Result<(Body, Order)> {
        let mut out = None;
        let mut refusal = None;
        let made = run("brep::to_kernel", |k| {
            match to_kernel_unchecked(k, record, trusted, unchecked) {
                Ok((b, order)) => {
                    out = Some(order);
                    Ok(Some(b))
                }
                Err(Unsupported::Kernel(e)) => Err(e),
                Err(e) => {
                    refusal = Some(refused(e));
                    Ok(None)
                }
            }
        });
        if let Some(e) = refusal {
            return Err(e);
        }
        match (made?, out) {
            (Some(b), Some(order)) => {
                let body = Body::new(b);
                if trusted {
                    body.lock().set_trusted_record();
                }
                Ok((body, order))
            }
            _ => Err(Error::Exception),
        }
    }

    /// [`Body::from_record`] of a record whose uses `bare` (each `(face, loop, position)`,
    /// sorted) carry no pcurve of their own: the kernel makes their trims, as it makes every trim
    /// it needs (`to_kernel_with_bare_uses`).
    ///
    /// # Errors
    /// As [`Body::from_record`]; [`Error::Record`] for `bare` not sorted.
    pub fn from_record_bare(
        record: &Record,
        trusted: bool,
        bare: &[(u32, u32, u32)],
    ) -> Result<(Body, Order)> {
        let mut out = None;
        let mut refusal = None;
        let made =
            run(
                "brep::to_kernel",
                |k| match solidcore_convert::brep::to_kernel_with_bare_uses(
                    k, record, trusted, bare,
                ) {
                    Ok((b, order)) => {
                        out = Some(order);
                        Ok(Some(b))
                    }
                    Err(Unsupported::Kernel(e)) => Err(e),
                    Err(e) => {
                        refusal = Some(refused(e));
                        Ok(None)
                    }
                },
            );
        if let Some(e) = refusal {
            return Err(e);
        }
        match (made?, out) {
            (Some(b), Some(order)) => {
                let body = Body::new(b);
                if trusted {
                    body.lock().set_trusted_record();
                }
                Ok((body, order))
            }
            _ => Err(Error::Exception),
        }
    }

    /// This body as the record in canonical order ([`to_record`]), and the kernel entity each
    /// record face, edge and vertex is. The kernel gives every use on a face its UV trim first,
    /// which is why the body is edited.
    ///
    /// # Errors
    /// [`Error::Unsupported`] for what the record cannot carry (yet); [`Error::Record`] for
    /// kernel data that does not make a valid record; the kernel's error by its type.
    pub fn to_record(&self) -> Result<(Record, Order)> {
        self.with_record("brep::to_record", |_, record, order| Ok((record, order)))
    }

    /// [`Body::to_record`] of a sheet made only to read a file's trims from
    /// ([`crate::pcurve::KernelTrims`]): the trims it builds raise their edges' tolerances by a
    /// sampled distance, not a proved one ([`Kernel::with_sampled_trim_raise`]).
    ///
    /// # Errors
    /// Those of [`Body::to_record`].
    pub(crate) fn to_record_sampled(&self) -> Result<(Record, Order)> {
        with_body("brep::to_record", self, |k, b| {
            match k.with_sampled_trim_raise(|k| to_record(k, b)) {
                Ok(made) => Ok(Ok(made)),
                Err(Unsupported::Kernel(e)) => Err(e),
                Err(e) => Ok(Err(refused(e))),
            }
        })?
    }

    /// `f` on this body's kernel B-rep with its record and [`Order`] ([`Body::to_record`]), in
    /// one call under the body's lock, so the order is the one of the B-rep `f` reads. The body
    /// is edited as [`Body::to_record`] edits it.
    ///
    /// # Errors
    /// Those of [`Body::to_record`]; `f`'s, by its type.
    pub(crate) fn with_record<T>(
        &self,
        call: &'static str,
        f: impl FnOnce(&Brep, Record, Order) -> solidcore::Result<T>,
    ) -> Result<T> {
        let mut out = None;
        let mut refusal = None;
        with_body_proof(call, self, |k, b, proof, kept| {
            // the record's only edit is the UV trims a face's uses lack, with the tolerance
            // raises attaching one makes (`create_missing_uv_trim_curves`, as a proof's first
            // step): where it made none, the B-rep is the one the proof and template stood for,
            // so the body keeps them and the next operation on it is not made to prove it again
            let before = RayState::of(b);
            match to_record(k, b) {
                Ok((record, order)) => out = Some(f(b, record, order)?),
                Err(Unsupported::Kernel(e)) => return Err(e),
                Err(e) => refusal = Some(refused(e)),
            }
            if RayState::of(b) == before {
                *kept = proof;
            }
            Ok(())
        })?;
        if let Some(e) = refusal {
            return Err(e);
        }
        out.ok_or(Error::Exception)
    }
}

/// What an operation tests of a solid operand and requires of its result: every family's
/// (booleans, blends, sweeps, offsets, splits). An operation's plain call runs under
/// [`Contract::Closed`]; its `_with` call takes the contract.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Contract {
    /// An operand that is a closed manifold solid must give a closed result: a manifold solid
    /// (for a boolean, solids touching along edges or at vertices too). Topology tests only:
    /// no validity check runs and no volume is computed, on the operand or on the result, so
    /// a volume whose sign the kernel cannot decide never refuses a result, and the result
    /// holds no proof. An application that wants a result checked asks for it
    /// ([`Body::check_solid`]) when it chooses. A blend is the exception: where its operand is a
    /// solid that passes the validity check at level 2, its result must pass it too
    /// (`Expect::with_valid`).
    #[default]
    Closed,
    /// An operand counts as a solid only when it is closed and proved valid and facing out
    /// (its held proof, its template, or a new proof), and a solid's result must be proved so
    /// too: [`Error::NotSolidBecause`] naming the test it fails where it is not. The result
    /// keeps its proof, so the next proved operation that takes it does not prove it again
    /// (#14830).
    Proved,
}

/// What an operation's result must be ([`finish`]), as its input says: a solid input must give
/// a solid. Made from the input ([`Expect::of`]), never chosen by a caller; the two exceptions
/// are an operation's own contract, stated by the operation: [`Expect::FACES`] for one with no
/// solid input, [`Expect::SOLID`] for one that makes a solid from a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expect {
    solid: bool,
    /// A solid result may be solids touching along edges or at vertices (a boolean's).
    touching: bool,
    /// The input is a solid that passes the validity check at level 2, so the result must
    /// too ([`Expect::with_valid`]).
    valid: bool,
    /// Who judges that the result passes the check `valid` asks for: the caller's
    /// [`FinishJudge`] where it gave one ([`Expect::judged_by`]), else the level-2 check of
    /// the result.
    judge: Option<FinishJudge>,
}

impl Expect {
    /// What a result of an operation on `input` must be.
    ///
    /// # Errors
    /// The kernel's, from the solid test.
    pub(crate) fn of(k: &mut Kernel, input: &mut Brep) -> solidcore::Result<Expect> {
        Self::of_unless_held(k, input, None)
    }

    /// [`Expect::of`], read from `proof` instead where it holds under `k`'s settings (a proof
    /// the input's body holds beside the B-rep `input` copies: [`BodyGuard::proof`]); a
    /// template or no proof proves as [`Expect::of`] does. Only a held proof stands for a new
    /// one: the solid test's result is the same, and nothing is proved again (check-once). A
    /// solid input still gets its missing trims, as [`Expect::of`] gives them, so the B-rep an
    /// edit then works on is the one it would be.
    ///
    /// # Errors
    /// As [`Expect::of`].
    pub(crate) fn of_unless_held(
        k: &mut Kernel,
        input: &mut Brep,
        proof: Option<&Proof>,
    ) -> solidcore::Result<Expect> {
        if proof
            .and_then(|p| p.outward.as_ref())
            .is_some_and(|o| o.holds(k))
        {
            let solid = is_manifold_solid(input)?;
            if solid {
                give_missing_trims(k, input)?;
            }
            return Ok(Expect {
                solid,
                touching: false,
                valid: false,
                judge: None,
            });
        }
        // (the trims only for a body the solid test will check: past its topology test)
        let solid = is_manifold_solid(input)? && {
            give_missing_trims(k, input)?;
            is_outward_solid(k, input)?
        };
        Ok(Expect {
            solid,
            touching: false,
            valid: false,
            judge: None,
        })
    }

    /// As [`Expect::of`], for an operand taken out of its body with what it held
    /// ([`Body::take_held`]): the manifold test always, then the proof where it stands under
    /// `k`'s settings; else, for a body a constructor built and nothing changed since, the
    /// validity check and its template's closed form in place of the enclosure
    /// ([`is_outward_primitive`], #14830); else a new proof (`is_outward_solid`'s, step by
    /// step), which is also what a template whose certificate refuses gets. A proof or a
    /// template is only ever taken in place of the same test on the same B-rep: none, or a
    /// proof made under other settings, proves as [`Expect::of`] does.
    ///
    /// # Errors
    /// As [`Expect::of`]; those of [`is_outward_primitive`].
    pub(crate) fn of_held(
        k: &mut Kernel,
        input: &mut Brep,
        proof: Proof,
    ) -> solidcore::Result<Expect> {
        let solid = is_manifold_solid(input)?
            && (proof.outward.is_some_and(|o| o.holds(k))
                || match proof.primitive {
                    Some(t) => {
                        give_missing_trims(k, input)?;
                        is_outward_primitive(k, input, &t)?
                    }
                    None => false,
                }
                || prove(k, input)?.is_some());
        Ok(Expect {
            solid,
            touching: false,
            valid: false,
            judge: None,
        })
    }

    /// What a result of an operation on `input` must be under `contract`. [`Contract::Closed`]:
    /// a solid's when `input` is a closed manifold solid, by the topology test alone (the
    /// proof is not looked at). [`Contract::Proved`]: [`Expect::of_held`]'s.
    ///
    /// # Errors
    /// As [`Expect::of_held`].
    pub(crate) fn under(
        k: &mut Kernel,
        input: &mut Brep,
        proof: Proof,
        contract: Contract,
    ) -> solidcore::Result<Expect> {
        match contract {
            Contract::Closed => Ok(Expect {
                solid: is_manifold_solid(input)?,
                touching: false,
                valid: false,
                judge: None,
            }),
            Contract::Proved => Expect::of_held(k, input, proof),
        }
    }

    /// As [`Expect::of`], a solid's result allowed to be solids touching along edges or at
    /// vertices (closed, `brep_is_closed_touching_solids`), as a boolean's may be.
    pub(crate) fn touching(self) -> Expect {
        Expect {
            touching: true,
            ..self
        }
    }

    /// `self`, and a blend's result held to `input`'s validity: where `input` is a solid that
    /// passes the validity check at level 2, the result must pass it too ([`finish_under`]).
    /// The fillet sessions' own guards are what decide a blend's construction; without this,
    /// under [`Contract::Closed`], a result one of them let through wrongly (an edge or a
    /// vertex off its faces past its tolerance) would be returned as made. An input that
    /// already fails the check (an imported body with gaps), or that the check cannot be run
    /// on ([`level2`]), holds its result to nothing more than before. The check runs on
    /// `input` in place, so that input and result are checked under the same naming (a
    /// [`brep_copy`] is named afresh); it builds missing UV trims on a copy of its own and
    /// leaves only its evaluation caches on `input`. It skips the faces, edges and vertices
    /// the last clean check of the same geometry passed (the kernel's check memo).
    ///
    /// # Errors
    /// The kernel's, from the check.
    pub(crate) fn with_valid(self, k: &mut Kernel, input: &mut Brep) -> solidcore::Result<Expect> {
        #[cfg(test)]
        INPUT_CHECKS.with(|c| c.set(c.get() + 1));
        let valid = self.solid && level2(k, input)?.is_some_and(|c| c.is_valid());
        Ok(Expect { valid, ..self })
    }

    /// [`Expect::with_valid`] of an input whose level-2 check its caller already passed
    /// (`crate::BlendOptions::input_checked`): what `with_valid` gives a passing input.
    pub(crate) fn checked_valid(self) -> Expect {
        Expect {
            valid: self.solid,
            ..self
        }
    }

    /// `self`, holding the result to its input's validity as `held` does
    /// ([`Expect::with_valid`]): for an expectation made again from the same input. It holds
    /// even where `self` asks no solid: a Roll-over's expectation under [`Contract::Closed`]
    /// asks the proof only where the input is proved ([`Expect::of`]), and an input whose
    /// volume sign is negative or undecided passes the check without it ([`finish_proved`]).
    pub(crate) fn valid_as(self, held: Expect) -> Expect {
        Expect {
            valid: held.valid,
            judge: held.judge,
            ..self
        }
    }

    /// `self`, its result judged by `judge` where `self` holds it to its input's validity
    /// ([`Expect::with_valid`]); `None` keeps the level-2 check of the result.
    pub(crate) fn judged_by(self, judge: Option<FinishJudge>) -> Expect {
        Expect { judge, ..self }
    }

    /// A result that must be a solid (an operation whose every input is one).
    pub const SOLID: Expect = Expect {
        solid: true,
        touching: false,
        valid: false,
        judge: None,
    };

    /// A result of an operation with no solid input (a primitive, a sheet's).
    pub(crate) const FACES: Expect = Expect {
        solid: false,
        touching: false,
        valid: false,
        judge: None,
    };

    /// Whether a result must be a solid: closed, manifold, valid and facing out.
    #[must_use]
    pub(crate) const fn solid(self) -> bool {
        self.solid
    }
}

/// The result contract: a result has faces ([`Error::Empty`] if not), and a solid input gives a
/// solid ([`Error::NotSolidBecause`] naming the test it fails if not): closed, manifold, valid
/// and oriented out.
///
/// # Errors
/// The kernel's error from the solid test.
pub(crate) fn finish(k: &mut Kernel, b: Brep, expect: Expect) -> solidcore::Result<Result<Brep>> {
    Ok(finish_proved(k, b, expect)?.map(|(b, _)| b))
}

/// The result contract of an operation's plain call: [`finish_under`] under
/// [`Contract::Closed`]. A result has faces ([`Error::Empty`] if not), and a solid input gives
/// a closed manifold solid ([`Error::NotSolid`] if not), by the topology test alone. No proof is
/// made, so the result holds none; a caller that wants one asks for it ([`Body::check_solid`]).
///
/// # Errors
/// The kernel's error from the topology test.
pub(crate) fn finish_closed(
    k: &mut Kernel,
    b: Brep,
    expect: Expect,
) -> solidcore::Result<Result<Brep>> {
    Ok(finish_under(k, b, expect, Contract::Closed)?.map(|(b, _)| b))
}

/// As [`finish`], with the proof its solid test made on the result, if it made one (a solid
/// result: the topology test, then [`prove_naming`]), for the result's [`Body`] to keep
/// ([`Body::held`]).
///
/// # Errors
/// The kernel's error from the solid test.
pub(crate) fn finish_proved(
    k: &mut Kernel,
    b: Brep,
    expect: Expect,
) -> solidcore::Result<Result<(Brep, Option<Outward>)>> {
    finish_proved_or_keep(k, b, expect).map(|r| r.map_err(|(e, _)| e))
}

/// Result of finishing a body while keeping the refused `Brep` beside its error so a caller on
/// the refusal path can inspect it without copying on the success path.
pub(crate) type FinishOutcome = std::result::Result<(Brep, Option<Outward>), (Error, Brep)>;

/// As [`finish_proved`], handing the refused `Brep` back beside its error so a caller on the
/// refusal path can run diagnostics on it without copying on the success path.
fn finish_proved_or_keep(
    k: &mut Kernel,
    mut b: Brep,
    expect: Expect,
) -> solidcore::Result<FinishOutcome> {
    if b.face_list().is_empty() {
        return Ok(Err((Error::Empty, b)));
    }
    if !expect.solid {
        // a Roll-over's result on an input not proved outward (`Expect::valid_as`)
        if let Some(test) = invalid_as_held(k, &mut b, expect)? {
            return Ok(Err((Error::NotSolidBecause(test), b)));
        }
        return Ok(Ok((b, None)));
    }
    // is_outward_touching_solids / is_outward_solid, step by step, keeping the proof
    let closed = if expect.touching {
        is_manifold_solid(&b)? || brep_is_closed_touching_solids(&b)?
    } else {
        is_manifold_solid(&b)?
    };
    let outward = if closed {
        match prove_naming(k, &mut b)? {
            Ok(outward) => outward,
            Err(test) => return Ok(Err((Error::NotSolidBecause(test), b))),
        }
    } else {
        // the topology test failed first, so it is the one named
        return Ok(Err((
            Error::NotSolidBecause(if expect.touching {
                SolidTest::NotClosedSolids
            } else {
                SolidTest::NotManifold
            }),
            b,
        )));
    };
    if let Some(test) = invalid_as_held(k, &mut b, expect)? {
        return Ok(Err((Error::NotSolidBecause(test), b)));
    }
    Ok(Ok((b, Some(outward))))
}

/// The validity check of `b` at level 2, or `None` where it cannot be run: `b` records no
/// naming scheme, or a test it reaches is not ported (as [`Body::check`] refuses those,
/// ops' check of a body).
///
/// # Errors
/// The kernel's other errors from the check, a cancellation among them.
fn level2(k: &mut Kernel, b: &mut Brep) -> solidcore::Result<Option<BrepCheck>> {
    if b.naming() == NamingScheme::Unknown {
        return Ok(None);
    }
    match check_brep(k, b, CheckLevel::Level2) {
        Ok(c) => Ok(Some(c)),
        Err(SolidError::Unported { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
thread_local! {
    /// For tests: the level-2 checks of an input this thread made ([`Expect::with_valid`]).
    pub(crate) static INPUT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A caller's judge of a blend's result as the caller keeps it, in place of the level-2 check
/// of the result ([`crate::BlendOptions::judge`]). An application that keeps every result as a
/// record and checks the body it builds from that record (SolidCraft) checks the same result
/// twice otherwise: once here, on the B-rep the blend made, and once on the body it keeps,
/// whose trims and curves the round trip through the record rebuilds. Judged on the kept body
/// instead, its check is the one the application makes next, and the kernel's check memo
/// answers that one.
///
/// The function gets a copy of the result, which it may take apart, and answers `Some(true)`
/// where the body it keeps from it passes its check, `Some(false)` where it fails, and `None`
/// where it cannot say (the level-2 check of the result decides then). It runs on a thread of
/// its own, outside the blend's kernel call (a kernel call cannot be made from inside one),
/// its calls run as the blend's call runs: under its stop token and fuel ([`crate::cancel`],
/// [`crate::fuel`]), with its fixes and its "Certify geometry"
/// ([`crate::session::certifying`]). Stopping the blend stops it, and the fuel it spends is
/// the blend's.
///
/// Only `Some(true)` is taken as it is. A result it does not pass goes to the level-2 check
/// as before, which names the test the result fails (or keeps it), so a judge can only spare
/// a check, never refuse a result the check passes.
#[derive(Clone, Copy)]
pub struct FinishJudge(pub fn(Body) -> Option<bool>);

impl PartialEq for FinishJudge {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

impl Eq for FinishJudge {}

impl std::fmt::Debug for FinishJudge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FinishJudge")
    }
}

/// `judge`'s verdict on a copy of `b` ([`FinishJudge`]), on a thread of its own whose calls
/// run as `k`'s call runs: its stop token and fuel, its fixes and its "Certify geometry"
/// ([`judged_apart`]). `None` where it cannot say or its thread panicked.
///
/// # Errors
/// The kernel's, from the copy; the blend's stop or its fuel running out
/// ([`Kernel::check_cancelled`]) when either stopped the judge.
fn judged(k: &mut Kernel, b: &Brep, judge: FinishJudge) -> solidcore::Result<Option<bool>> {
    let copy = Body::from_kernel(brep_copy(k, b)?);
    let stop = k.cancel.clone();
    let verdict = judged_apart(copy, judge, stop, k.fixes, k.certify_geometry);
    k.check_cancelled("blend finish judge")?;
    Ok(verdict)
}

/// `judge`'s verdict on `body`, taken apart, asked between a blend's kernel calls: on a thread
/// of its own whose calls run as this thread's do ([`judged_apart`]), so what this thread keeps
/// of the blend's last failure (its code and words, [`crate::session::take_failure_code`]) stays
/// the blend's. `None` where it cannot say or its thread panicked.
///
/// # Errors
/// [`Error::Cancelled`] where this thread's calls were stopped meanwhile.
pub(crate) fn judged_between_calls(body: Body, judge: FinishJudge) -> Result<Option<bool>> {
    let verdict = judged_apart(
        body,
        judge,
        crate::cancel::current(),
        crate::session::current_fixes(),
        crate::session::certifies(),
    );
    if crate::cancel::is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(verdict)
}

/// `judge` on `copy` on a thread of its own, its calls under `stop`, this thread's fuel, the
/// `fixes` and "Certify geometry" `certify`. `None` where it cannot say or its thread panicked.
fn judged_apart(
    copy: Body,
    judge: FinishJudge,
    stop: Option<solidcore::kernel::CancelToken>,
    fixes: solidcore::kernel::UpstreamFixes,
    certify: bool,
) -> Option<bool> {
    let fuel = crate::fuel::current();
    std::thread::scope(|s| {
        // A thread the system refuses (the browser build has none) is a judge that cannot say:
        // the result goes to the level-2 check, as before there was a judge.
        std::thread::Builder::new()
            .spawn_scoped(s, move || {
                let run = || {
                    crate::session::with_thread_fixes(fixes, || {
                        crate::session::certifying(certify, || {
                            crate::fuel::within(fuel, || (judge.0)(copy))
                        })
                    })
                };
                match &stop {
                    Some(token) => crate::cancel::within(token, run),
                    None => run(),
                }
            })
            .ok()?
            .join()
            .ok()
            .flatten()
    })
}

/// Where `expect` holds the result to its input's validity ([`Expect::with_valid`]), the test
/// of the level-2 check that `b` fails: [`SolidTest::PointersInvalid`] where the pointer check
/// fails (and `AssertValid` does not run), else [`SolidTest::Invalid`]. `None` where `b`
/// passes, where the check cannot be run on it ([`level2`]), or where nothing is asked. With
/// a judge ([`Expect::judged_by`]), a result it passes passes without the check.
///
/// # Errors
/// The kernel's, from the check and the judge's copy.
fn invalid_as_held(
    k: &mut Kernel,
    b: &mut Brep,
    expect: Expect,
) -> solidcore::Result<Option<SolidTest>> {
    if !expect.valid {
        return Ok(None);
    }
    // (only where the check runs on `b`: a body that records no naming scheme passes as before)
    if let Some(judge) = expect.judge.filter(|_| b.naming() != NamingScheme::Unknown) {
        if judged(k, b, judge)? == Some(true) {
            return Ok(None);
        }
    }
    let Some(c) = level2(k, b)? else {
        return Ok(None);
    };
    if !c.is_valid() {
        crate::session::keep_findings(&c.lines());
    }
    Ok(if c.is_valid() {
        None
    } else if !c.pointers.is_passed() || c.assert_valid.is_none() {
        Some(SolidTest::PointersInvalid)
    } else {
        Some(SolidTest::Invalid)
    })
}

/// [`Contract::Closed`]: a result has faces ([`Error::Empty`] if not), and a solid input gives
/// a closed result ([`Error::NotSolid`] if not: a manifold solid, or where `expect` allows
/// them solids touching along edges or at vertices), by the topology tests alone; no proof is
/// made, so the result brings none. Under either, a blend's result whose input is a solid that
/// passed the validity check at level 2 must pass it too (`Expect::with_valid`;
/// [`Error::NotSolidBecause`] naming [`SolidTest::PointersInvalid`] or [`SolidTest::Invalid`]
/// if not).
///
/// # Errors
/// The kernel's error from the solid test and the validity check.
pub fn finish_under(
    k: &mut Kernel,
    b: Brep,
    expect: Expect,
    contract: Contract,
) -> solidcore::Result<Result<(Brep, Option<Outward>)>> {
    finish_under_or_keep(k, b, expect, contract).map(|r| r.map_err(|(e, _)| e))
}

/// As [`finish_under`], returning the refused `Brep` beside its error so a caller on the
/// refusal path can inspect it without copying on the success path.
pub(crate) fn finish_under_or_keep(
    k: &mut Kernel,
    mut b: Brep,
    expect: Expect,
    contract: Contract,
) -> solidcore::Result<FinishOutcome> {
    if contract == Contract::Proved {
        return finish_proved_or_keep(k, b, expect);
    }
    if b.face_list().is_empty() {
        return Ok(Err((Error::Empty, b)));
    }
    if expect.solid
        && !is_manifold_solid(&b)?
        && !(expect.touching && brep_is_closed_touching_solids(&b)?)
    {
        return Ok(Err((Error::NotSolid, b)));
    }
    if let Some(test) = invalid_as_held(k, &mut b, expect)? {
        return Ok(Err((Error::NotSolidBecause(test), b)));
    }
    Ok(Ok((b, None)))
}

/// Copies of each attribute `from` carries in `src`.
pub(crate) fn attribute_copies(
    src: &Brep,
    from: EntityRef,
) -> Vec<solidcore::geom::attribute::Attribute> {
    src.entity_attributes(from)
        .into_iter()
        .map(|(_, a)| a.make_copy())
        .collect()
}

/// `to` (in `into`) takes a copy of each attribute of `from` (in `src`): a rebuilt entity
/// stands for the one it replaces.
///
/// # Errors
/// The kernel's, from adding an attribute.
pub(crate) fn copy_attributes(
    src: &Brep,
    from: EntityRef,
    into: &mut Brep,
    to: EntityRef,
) -> solidcore::Result<()> {
    for a in attribute_copies(src, from) {
        into.add_attribute(to, a)?;
    }
    Ok(())
}

/// [`copy_attributes`] within one body.
///
/// # Errors
/// The kernel's, from adding an attribute.
pub(crate) fn copy_attributes_within(
    b: &mut Brep,
    from: EntityRef,
    to: EntityRef,
) -> solidcore::Result<()> {
    for a in attribute_copies(b, from) {
        b.add_attribute(to, a)?;
    }
    Ok(())
}

/// The orientation of `f`'s upward faceuse.
///
/// # Errors
/// The kernel's, for a face not in `b`.
pub(crate) fn upward(b: &Brep, f: FaceId) -> solidcore::Result<Option<OrientType>> {
    Ok(match face_p2::upward_faceuse(b, f)? {
        Some(fu) => Some(b.faceuse(fu)?.orientation),
        None => None,
    })
}

fn point(p: [f64; 3]) -> Result<Vec3> {
    if !p.iter().all(|x| x.is_finite()) {
        return Err(Error::Argument);
    }
    Ok(Vec3::new(p[0], p[1], p[2]))
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// An axis-aligned box from its lower corner, every edge length positive (`SmApiCreateBox`).
///
/// # Errors
/// [`Error::Argument`] for a number that is not finite or a length that is not positive.
pub fn make_box(origin: [f64; 3], size: [f64; 3]) -> Result<Body> {
    let o = point(origin)?;
    if !size.iter().all(|&s| positive(s)) {
        return Err(Error::Argument);
    }
    let [x, y, z] = size;
    run("create_box", |k| primitives::create_box(k, o, x, y, z))
        .map(|b| Body::primitive(b, Template::Block { origin: o, size }))
}

/// The wedge of the box `size` = (dx, dy, dz) from `origin`: its face at y = dy spans x in
/// `top_x` and z in `top_z` (`[low, high]` each, measured from `origin`); a span past the box
/// flares that face outward, and a collapsed span makes it an edge.
///
/// # Errors
/// [`Error::Refused`] for a size not above zero, a span not ordered, or both spans collapsed (an
/// apex, which is a pyramid); [`Error::Argument`] for an origin that is not finite.
pub fn make_wedge(
    origin: [f64; 3],
    size: [f64; 3],
    top_x: [f64; 2],
    top_z: [f64; 2],
) -> Result<Body> {
    let o = point(origin)?;
    run("create_wedge", |k| {
        primitives::create_wedge(k, o, size, top_x, top_z)
    })
    .map(Body::new)
}

/// The tetrahedron with its corners at `corners`, in either order round.
///
/// # Errors
/// [`Error::Argument`] for a corner that is not finite; [`Error::Refused`] for corners in one
/// plane.
pub fn make_tetrahedron(corners: [[f64; 3]; 4]) -> Result<Body> {
    let [p, q, r, s] = corners;
    let corners = [point(p)?, point(q)?, point(r)?, point(s)?];
    run("create_tetrahedron", |k| {
        primitives::create_tetrahedron(k, corners)
    })
    .map(Body::new)
}

/// A cylinder about +Z from its base centre, radius and height positive (`SmApiCreateCylinder`).
///
/// # Errors
/// [`Error::Argument`] for a number out of range.
pub fn make_cylinder(origin: [f64; 3], radius: f64, height: f64) -> Result<Body> {
    let o = point(origin)?;
    if !(positive(radius) && positive(height)) {
        return Err(Error::Argument);
    }
    run("create_cylinder", |k| {
        primitives::create_cylinder(k, o, radius, height)
    })
    .map(|b| {
        Body::primitive(
            b,
            Template::Cylinder {
                origin: o,
                radius,
                height,
            },
        )
    })
}

/// A sphere, radius positive (`SmApiCreateSphere`).
///
/// # Errors
/// [`Error::Argument`] for a number out of range.
pub fn make_sphere(center: [f64; 3], radius: f64) -> Result<Body> {
    let o = point(center)?;
    if !positive(radius) {
        return Err(Error::Argument);
    }
    run("create_sphere", |k| primitives::create_sphere(k, o, radius))
        .map(|b| Body::primitive(b, Template::Sphere { center: o, radius }))
}

/// A cone or frustum about +Z (`SmApiCreateCone`): base radius and height positive, top radius
/// at least 0 and not the base radius.
///
/// # Errors
/// [`Error::Argument`] for a number out of range.
pub fn make_cone(origin: [f64; 3], base_radius: f64, top_radius: f64, height: f64) -> Result<Body> {
    let o = point(origin)?;
    let ok = positive(base_radius)
        && positive(height)
        && top_radius.is_finite()
        && top_radius >= 0.0
        && top_radius != base_radius;
    if !ok {
        return Err(Error::Argument);
    }
    run("create_cone", |k| {
        primitives::create_cone(k, o, base_radius, top_radius, height)
    })
    .map(Body::new)
}

/// A ring torus about +Z, major radius > minor radius > 0 (`SmApiCreateTorus`).
///
/// # Errors
/// [`Error::Argument`] for a number out of range.
pub fn make_torus(center: [f64; 3], major_radius: f64, minor_radius: f64) -> Result<Body> {
    let o = point(center)?;
    if !(positive(minor_radius) && minor_radius < major_radius && major_radius.is_finite()) {
        return Err(Error::Argument);
    }
    run("create_torus", |k| {
        primitives::create_torus(k, o, major_radius, minor_radius)
    })
    .map(|b| {
        Body::primitive(
            b,
            Template::Torus {
                center: o,
                major: major_radius,
                minor: minor_radius,
            },
        )
    })
}

/// A standalone point body holding one vertex shell at `at` (#30918).
///
/// # Errors
/// [`Error::Argument`] for a coordinate that is not finite.
pub fn make_point(at: [f64; 3]) -> Result<Body> {
    let p = point(at)?;
    run("create_point", |k| primitives::create_point(k, p)).map(Body::new)
}

/// A standalone wire body built from one connected chain of `curves`, open or closed (#30918).
///
/// Consecutive curves must meet end-to-start within the B-rep tolerance; if the last curve's
/// end meets the first curve's start within that tolerance (including a single closed curve),
/// the wire closes on its starting vertex.
///
/// # Errors
/// [`Error::Argument`] for an empty or invalid curve list; [`Error::Refused`] when a curve is
/// shorter than the B-rep tolerance or the curves do not form a connected chain.
pub fn make_wire(curves: &[crate::sweep::Curve]) -> Result<Body> {
    if curves.is_empty() {
        return Err(Error::Argument);
    }
    run("create_wire", |k| {
        let parsed = match crate::sweep::kernel_curves(k, curves) {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        Ok(primitives::create_wire(k, &parsed)
            .map(Body::new)
            .map_err(status))
    })?
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): D3, T1.
