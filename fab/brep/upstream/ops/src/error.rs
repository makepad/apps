//! Why an operation failed, as data. An application words these for its users; the
//! [`std::fmt::Display`] here is a plain statement of the variant for logs and tests.

use solidcore::error::blend::BlendFailure;
pub use solidcore::error::dome::{DomeRefusal, DomeShape};
use solidcore::surface::extend::ExtendRefusal;
use solidcore::SolidError;
use std::borrow::Cow;

pub use solidcore::error::{ErrorClass, FailureCode};
pub use solidcore::topology::brep::SolidTest;
pub use solidcore_failure::{Bound, FitMeasure};

/// What to do about a failure ([`Error::remedy`]), naming an edge by the index the error names
/// it by.
pub type Remedy = solidcore_failure::Remedy<usize>;

/// The size that builds, where a failure names one ([`Remedy::Resize`]), naming an edge by the
/// index the error names it by.
pub type Fit = solidcore_failure::Fit<usize>;

/// The part of the input to change ([`Remedy::ChangeInput`]), naming an edge by the index the
/// error names it by.
pub type InputChange = solidcore_failure::InputChange<usize>;

/// SMLib's `SM_ERR_INVALID_INPUT`, the status of input the kernel refuses.
pub const INVALID_INPUT: i32 = solidcore::error::SM_ERR_INVALID_INPUT;

/// SMLib's `SM_ERR`, the status a kernel failure ops gives no finer type stands for, and the one
/// [`Error::NoSectorForNewEdgeuse`] stands for ([`Error::generic_status`]).
pub const FAILED: i32 = solidcore::error::SM_ERR;

/// Why an operation failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The kernel's own status (1001 `SM_ERR`, 1007 `SM_ERR_INVALID_INPUT`, …).
    ///
    /// Read it through [`Error::is_generic_kernel_failure`] or, where a reader needs more, a
    /// typed cause. The variant goes when no reader of the number is left (RFC 0024 §7.4).
    #[deprecated(
        note = "read `is_generic_kernel_failure()` or a typed cause; the status number goes (RFC 0024 §7.4)"
    )]
    Status(i32),
    /// Input the kernel refuses, in its words (`SolidError::InvalidInput` or a typed
    /// refusal retained here): the routine and what was wrong, as the kernel states them. Displays as
    /// `"{operation}: {reason}"`.
    Refused {
        /// The kernel routine that refused the input.
        operation: &'static str,
        /// What was wrong with it.
        reason: &'static str,
    },
    /// Mesh reduction could not classify a source triangle's orientation.
    MeshReductionTriangleUncertain {
        /// Zero-based input triangle index.
        triangle: usize,
        /// The three input vertex indices.
        vertices: [u32; 3],
    },
    /// A zero-area triangle is needed to avoid creating a boundary edge.
    MeshReductionBoundarySeal {
        /// Zero-based input triangle index.
        triangle: usize,
        /// The three input vertex indices.
        vertices: [u32; 3],
    },
    /// An argument refused before the kernel saw it: not finite, out of range, or an index
    /// past its list.
    Argument,
    /// A mesh reconstruction refused this input or could not certify the fitted solid.
    Mesh(Cow<'static, str>),
    /// The kernel reported success but the result has no faces (for a boolean: it is empty).
    Empty,
    /// An empty boolean of solids refuted by the vertex `at` of an operand, which lies where the
    /// result must hold material: an intersection of the operands was missed.
    EmptyRefuted {
        /// The operand's vertex the result must hold.
        at: [f64; 3],
    },
    /// A union of solids whose result leaves the point `at` of an operand's boundary outside its
    /// material, though a union holds all of both: the result lost material of that operand,
    /// and an intersection of the operands was missed (#35905).
    UnionLostMaterial {
        /// The operand's vertex, or the middle of its closed edge, the result must hold.
        at: [f64; 3],
    },
    /// A difference or intersection of solids that came back as its first operand whole, though
    /// the vertex `at` of the second lies inside that material, where a boundary of the result
    /// must run: an intersection of the operands was missed (tangency-labs/solidcraft#37976).
    ToolMissed {
        /// The second operand's vertex inside the result.
        at: [f64; 3],
    },
    /// The kernel reported success, but a solid input gave a result that is not a closed solid.
    NotSolid,
    /// A body that is not a closed solid facing out, and the test it fails (the kernel's
    /// [`SolidTest`], the first that fails in the order the tests run). [`Error::NotSolid`]
    /// stays for the calls that return it; [`crate::Body::check_solid`], the result check of
    /// an operation under [`crate::Contract::Proved`], and a blend's result that fails the
    /// validity check at level 2 where its solid input passes it return this one.
    #[non_exhaustive]
    NotSolidBecause(SolidTest),
    /// No room for the operation: faces moved in or a closed sheet thickened inward leave none
    /// inside the body, or a blend is larger than the faces it rolls on allow. A shell's wall
    /// that leaves none is [`Error::WallLeavesNoRoom`].
    NoRoom,
    /// A shell's inward wall for which the kernel's room test shows no cavity, with its sizes
    /// (solidcraft#27213): the wall and the required depth from the offset faces. The depth is
    /// the wall plus half the body's zone tolerance for a closed shell, or five times the
    /// tolerance for an open shell. The error also gives the search's deepest point (`None`
    /// if it reached none) and whether a point deep enough was found without a certificate. Its
    /// [`Error::name`] is [`Error::NoRoom`]'s: the same refusal, with sizes.
    WallLeavesNoRoom {
        /// The wall asked for (positive).
        wall: f64,
        /// How far in a point had to be shown to be (more than this).
        needs: f64,
        /// The deepest point the search found.
        deepest: Option<f64>,
        /// A point at least `needs` in was found, but its distance was not proved.
        unproved: bool,
    },
    /// An offset whose walls would meet along a line (a shell's): the offsets of two faces
    /// touch without crossing.
    WallsTouch,
    /// A blend larger than its faces allow, refused with a smaller size: the size, what it
    /// sizes, a point at the middle of the edge it was found for, a point on the limiting face,
    /// and why there is no room, when the refusal names them. `builds` says whether the blend
    /// was built at that size ([`crate::blend`]'s refusals of one size build the kernel's
    /// estimate once, with the blend's own contract, and name it only where it builds; a
    /// round whose refusal has a bound, `below`, is built first at the size next under the
    /// bound that [`crate::largest_that_fits`] takes, which is named where it builds, and before
    /// that at the bound itself, to six decimals, where the rounds take a face whole), or the
    /// size is the kernel's estimate of the largest that fits, not shown to build (building is
    /// not monotone in the size, so the estimate itself can be refused).
    TooLarge {
        /// The size: one the blend built at (`builds`), else the kernel's estimate of the
        /// largest that fits; 0 where a blend of one size was built at that estimate (and,
        /// for a round with a bound, at the size next under it) and refused, so no size is
        /// named.
        size: f64,
        /// What the size sizes.
        kind: FitKind,
        /// A point at the middle of the edge it was found for.
        at: Option<[f64; 3]>,
        /// An exact point on the face that limits the size, when the kernel names it.
        face: Option<[f64; 3]>,
        /// Why there is no room.
        why: Option<RoomReason>,
        /// Whether the blend was built at `size`.
        builds: bool,
        /// The kernel's open bound the size was taken under, where its refusal has one (the
        /// size at which a rail of the blend first reaches a boundary of its face, say): no
        /// size at or past it fits. The kernel's estimate is this less its fit margin.
        below: Option<f64>,
    },
    /// A blend whose surface the kernel could not certify within its tolerance in the work a
    /// certificate is allowed (`BlendFailure::NotCertified`): the round is refused (not built),
    /// no size named. The budget, not the geometry, decides it: the kernel's class is
    /// `NotWithinTolerance`, not one of its refusal classes.
    BlendNotCertified {
        /// The spans its certificate halved.
        halvings: usize,
        /// Its stations.
        stations: usize,
    },
    /// A shell, offset or thicken whose wall is thicker than a face curves (the kernel's
    /// `OffsetFailure::Folds`): the largest wall that works, when the kernel names one.
    WallFolds {
        /// The largest wall that works.
        largest: Option<f64>,
        /// The point of the face where it curves with the radius `largest` (the offset folds
        /// there), when the kernel names one.
        at: Option<[f64; 3]>,
    },
    /// The kernel cannot build this exactly yet (a variable radius that is zero inside its
    /// edge): what it cannot.
    Unsupported(&'static str),
    /// A plate's section by a plane whose curves do not join into closed loops (Tab and Slot's
    /// tab plate read across a slot plate's face, `solidcore::error::OPEN_SECTION`):
    /// the point in model space where the loop stays open, and the joint it was read for, by
    /// index into the joints given, where the call names joints.
    SectionOpen {
        /// Where the section's loop stays open.
        at: [f64; 3],
        /// The joint whose plates were read, when known.
        joint: Option<usize>,
    },
    /// A blend's edges meet at a vertex of a kind no blend corner builds yet: the kernel's
    /// reason and the vertex's point, where its session notes them.
    CornerUnsupported {
        /// The kernel's reason, without the "Fillet Error:" that says only whose it is.
        why: Option<String>,
        /// The vertex's point.
        at: Option<[f64; 3]>,
    },
    /// A face beside a blended edge narrows to a point where the edge touches another
    /// edge of that face tangentially, so no blend of any size fits there.
    FaceClosesToPoint {
        /// The vertex's point, where the kernel's session notes it.
        at: Option<[f64; 3]>,
        /// Where that face lies between two walls that touch along a line through the vertex
        /// (a rib's end face tangent to a boss), the widest the face gets beside the blend: the
        /// walls pinch it to nothing at the line, so no size fits, and the remedy is in the
        /// model (make the walls overlap, or part them).
        walls_gap: Option<f64>,
    },
    /// A dome the kernel refuses, and why (a non-planar face, holes, a non-star outline, a
    /// height not positive and finite, a spherical dome on a face that is not a circle, a
    /// reversed dome not supported yet).
    Dome(DomeRefusal),
    /// A round of the two long edges of a narrow strip that only builds with one of them left out,
    /// though that edge would be left sharp or one ball fits both: that edge.
    StripEdgeLeftSharp {
        /// The middle of the edge that would be left sharp.
        at: Option<[f64; 3]>,
    },
    /// Chamfers of the two long edges of a narrow strip that would take away all the material a
    /// boss stands on.
    ChamferUnderBoss {
        /// A corner of the boss.
        at: Option<[f64; 3]>,
    },
    /// A swept turn ([`crate::Turn::Swept`]) the kernel does not build at the corner `at`:
    /// `room` where no radius of the rounds builds it (a sharp concave side edge between them),
    /// else where the blend corner does not build one yet (unequal or variable rounds, a corner
    /// of four edges, a curved, drafted or tangent side edge); `why` is the kernel's reason.
    /// Where no radius builds it, the kernel names the side edge and the radius it is
    /// rounded at first for the turn to pass (`side_edge`, `least_radius`).
    TurnRefused {
        /// Whether no radius builds it; otherwise the corner is of a kind not built yet.
        room: bool,
        /// The kernel's reason.
        why: String,
        /// The corner's point, where the kernel's session notes it.
        at: Option<[f64; 3]>,
        /// The sharp side edge between the rounds that no radius of theirs passes (its index
        /// in the body's native list), where the kernel names it.
        side_edge: Option<usize>,
        /// The least radius `side_edge` is rounded at first for the turn to pass (the rounds'
        /// one radius), where the kernel names it.
        least_radius: Option<f64>,
    },
    /// The kernel does not set back corner `corner` (an index into the call's corners): it sets
    /// back a corner only where every edge meeting it is blended, all convex or all concave, or
    /// of mixed convexity with curvature-continuous rounds between planes.
    CornerRefused {
        /// The corner's index among the call's corners.
        corner: usize,
    },
    /// The rounds would leave a face whose boundary crosses itself (rounds overlapping where
    /// a wall is thinner than both): the points where it does, and the largest size that
    /// leaves no crossing, when the kernel finds it.
    RoundsCross {
        /// Points where a face's boundary crosses itself.
        at: Vec<[f64; 3]>,
        /// The largest size that leaves no crossing.
        fit: Option<f64>,
    },
    /// A band's room is not known at an end of the edge: a face's side there leans away from
    /// the edge (how far its far end lies past the plane square to the edge), or is not
    /// straight (no lean). The vertex is a record index.
    TaperEndUnsupported {
        /// The edge's vertex at that end.
        vertex: usize,
        /// The side's lean past the square, when the side is straight.
        lean: Option<f64>,
    },
    /// The faces of the edge close to a point at both its ends: no band fits there.
    FacesCloseAtBothEnds,
    /// A variable round's radius is larger than its band's room at a station of the edge:
    /// the station (from the start the call named) and the largest radius proved to fit there.
    /// The kernel's `law_fits_band` refusal; no call of this crate checks a law that way, since
    /// a round wider than its face is built over the face's far edge.
    RoomRunsOut {
        /// The station, a fraction of the way along the edge.
        at: f64,
        /// The largest radius proved to fit there.
        largest: f64,
    },
    /// The kernel reported success but the operation did nothing: a blend that made no face, a
    /// face move or draft that moved no face, an extension shorter than the side can carry.
    NoEffect,
    /// Curves on a face that do not divide it into regions ([`crate::trim`]): an open curve
    /// whose ends reach neither the face's boundary nor another curve leaves a slit, and curves
    /// off the face cut nothing.
    CurveDoesNotCut,
    /// The answer is not exact in the input's geometry.
    NotExact,
    /// A split that cut no face, where a tool ran into a face and ended inside it: its curve on
    /// the face is a crack, which cuts nothing off.
    ToolStopsShort,
    /// Faces moved, but the tangent blends on them cannot follow them (taken off, the faces
    /// moved, put back at their own sizes): `exact` where they would need a continuation that
    /// cannot be made exactly, else where they cannot be put back as they were; `why` in the
    /// kernel's words.
    BlendsNotFollowed {
        /// Whether the blends need a continuation that cannot be made exactly.
        exact: bool,
        /// The kernel's statement of why.
        why: String,
    },
    /// A draft the kernel refused whose drafted face would cut through a face it does not meet
    /// (the kernel's `drafted_through`): a hole's wall within the draft of the side.
    DraftCutsThrough {
        /// A point of the face cut through, between the drafted face's plane and its drafted
        /// plane.
        at: [f64; 3],
        /// How far that point lies past the drafted plane.
        depth: f64,
    },
    /// A planar profile the kernel refuses, and why (`solidcore::prism::profile::check_regions`).
    Profile(solidcore::prism::profile::ProfileRefusal),
    /// Input the caller's own checks declined, inside a guarded call ([`crate::session::run_declining`]):
    /// `kind` names the refusal for failure codes, `words` say why.
    Declined {
        /// What kind of refusal it is, as failure codes name it.
        kind: &'static str,
        /// Why, in the caller's words.
        words: String,
    },
    /// The geometry has no value where one is needed (the kernel's `Degenerate`): a normal
    /// at a pole or an apex, a zero-length vector, a collapsed edge.
    Degenerate,
    /// The kernel is unsure whether a region is material, and the answer depends on it (a
    /// point's class, mass properties): refused, never read as material or void. The
    /// region, by its kernel id's index.
    UnsureRegion {
        /// The kernel region's id index.
        region: u32,
    },
    /// A drafted extrusion's corner its rule cannot close (the kernel's taper refusal): why, and
    /// where when the kernel's point is finite. Not a blend's [`Error::CornerRefused`], which
    /// names a corner of a fillet's call that is not set back.
    DraftCornerRefused {
        /// Why.
        why: crate::sweep::CornerRefusal,
        /// The corner's point.
        at: Option<[f64; 3]>,
    },
    /// A sweep path the kernel leaves undecided for every exact shape it is read as (a
    /// comparison within its rounding bound of the path tolerance): the first such piece of the
    /// path and its comparison.
    PathUndecided {
        /// The piece's index in the path.
        piece: usize,
        /// The comparison.
        check: crate::sweep::PathCheck,
    },
    /// A sweep path whose pieces `join` and `join + 1` are not proved to meet to the path gap; for
    /// the last join (`join + 1` the path's length), its end and its start, neither proved to meet
    /// (closed) nor proved apart (open).
    PathGap {
        /// The join's index: after piece `join`.
        join: usize,
    },
    /// A sweep turning with its path of lines and arcs whose section, square to the path where
    /// it starts, reaches further in than an arc of the path is round: past the arc's centre,
    /// where that part of the section would turn back through the walls either side (no
    /// solid). `piece` is the arc's index in the path, `reach` how
    /// far in from the path the section reaches there, `radius` the arc's radius.
    SectionPastCorner {
        /// The arc's index in the path.
        piece: usize,
        /// How far in from the path the section reaches, toward the arc's centre.
        reach: f64,
        /// The arc's radius.
        radius: f64,
    },
    /// The curves bounding a patch (`crate::surface`) that do not meet end to end: the end of
    /// curve `join` is not proved within the model's zone tolerance of an end of the next one
    /// (for the last join, `join + 1` the number of curves, of the first), `gap` apart (the
    /// kernel's distance between the nearest ends).
    BoundaryGap {
        /// The join's index: after curve `join`.
        join: usize,
        /// How far apart the ends are.
        gap: f64,
    },
    /// A curve network (`crate::network`) whose u-curve `u` and v-curve `v` do not cross
    /// once: the kernel's intersector found `count` crossings.
    NoCrossing {
        /// The u-curve's index.
        u: usize,
        /// The v-curve's index.
        v: usize,
        /// How many crossings were found.
        count: usize,
    },
    /// A curve network whose u-curve `u` and v-curve `v` are not proved within the model's
    /// zone tolerance at the network's common crossing parameters: `gap` bounds how far apart
    /// they are there (the curves do not cross at one parameter of each family).
    NetworkGap {
        /// The u-curve's index.
        u: usize,
        /// The v-curve's index.
        v: usize,
        /// The certified bound of their distance.
        gap: f64,
    },
    /// A boundary surface (`crate::network::boundary_surface`) the kernel refuses, naming its
    /// curves.
    Boundary(solidcore::nurbs::network::NetworkSurfaceRefusal),
    /// A curve of a boundary surface (`crate::network::boundary_surface`) the kernel cannot
    /// make: the curve as the caller gave it, and why.
    BoundarySource {
        /// The curve.
        curve: solidcore::nurbs::network::CurveId,
        /// Why it cannot be made.
        problem: solidcore::nurbs::network::sources::SourceRefusal,
    },
    /// A change to a curve that would move it farther than the tolerance asked (a knot
    /// removed, its degree lowered): the kernel's certified bound of how far it would move.
    PastTolerance {
        /// The certified bound of the move.
        bound: f64,
    },
    /// An extension that cannot run as far as asked (a weight of the extended surface would
    /// vanish, a pole, an apex or a full turn is reached, or its length there cannot be
    /// measured to the kernel's stop; a trimmed face's offset folds or leaves its surface, or
    /// its grown trim runs past the surface's continuation or across its own outline): the
    /// longest distance proved to work, when there is one, and why, as the kernel says it.
    TooFar {
        /// The longest distance that works.
        largest: Option<f64>,
        /// Why the distance is too far.
        why: ExtendRefusal,
    },
    /// An offset whose distance from its curve, measured at stations along it, strays from the
    /// distance asked by more than the tolerance: the tolerance and the worst found.
    OffsetPastTolerance {
        /// The tolerance asked.
        tolerance: f64,
        /// The largest difference found between a station's distance and the distance asked.
        worst: f64,
    },
    /// A loft guided by rails whose guided edges were asked within `asked` of their rails: at
    /// the most wires asked, `wires`, the bound the kernel proved was still `reached`
    /// (`solidcore::sweep::loft_rails`).
    RailPastTolerance {
        /// The tolerance asked.
        asked: f64,
        /// The largest bound proved between a rail and the skin.
        reached: f64,
        /// The wires (sections and stations) at the cap.
        wires: usize,
    },
    /// The kernel found its own state inconsistent part way through a call, or was called
    /// before the preparation it needs.
    Exception,
    /// The kernel found one of its own invariants broken part way through a call (the
    /// kernel's `SolidError::PortInvariant`): its class, that it is a defect, the operation, and
    /// what did not hold. Not [`Error::Exception`], which ops' own consistency checks and a
    /// missing preparation still give.
    #[non_exhaustive]
    Invariant {
        /// The kernel's class of the failure (`SolidError::kind`, today
        /// [`solidcore::error::ErrorKind::PortInvariant`]).
        class: solidcore::error::ErrorKind,
        /// True: the failure is the kernel's fault, not a fact of the input (a consistency check
        /// of its own that did not hold), a bug to report, not a refusal.
        defect: bool,
        /// The kernel operation whose invariant failed.
        operation: &'static str,
        /// What did not hold.
        reason: &'static str,
    },
    /// A contact test the kernel's certified bracket of the boundary distance does not decide
    /// (`solidcore::query::contact`): the tolerance lies inside `[lower, upper]` (or the
    /// boundaries are apart but one body's enclosure of the other is not decided), or a
    /// distance's bracket is still wider than asked. Never read as either answer. `other` is
    /// the index of the body tested among the call's others.
    ContactUndecided {
        /// The other body's index among the call's (0 for one).
        other: usize,
        /// No point of either boundary is nearer the other than this.
        lower: f64,
        /// A pair of points, one on each boundary, is this far apart.
        upper: f64,
    },
    /// A round would lose a hole or a boss standing inside its band (`blend::band_features`):
    /// the kernel does not keep it yet, so the round is refused rather than drop it.
    BandFeatureLost {
        /// A hole or a boss.
        kind: crate::blend::BandFeatureKind,
        /// The middle of its rim on the face the round rolls on.
        at: [f64; 3],
    },
    /// The application cancelled the call.
    Cancelled,
    /// The call spent the fuel it was given ([`crate::fuel`]): a deterministic budget of
    /// work units, never of time. It gave no result; run again with more fuel
    /// ([`crate::fuel::Fuel::Limit`], or [`crate::fuel::Fuel::Unlimited`]) to try harder.
    OutOfFuel {
        /// The ops call that ran out (its session call name).
        op: &'static str,
        /// The work units it spent.
        spent: u64,
        /// The work units it was given.
        limit: u64,
    },
    /// A body built from a record whose blend face's net its definition does not certify (the
    /// kernel's `DefinitionNotCertified`): the face, by its index in the body's face order, and
    /// the bound ε its definition states.
    DefinitionNotCertified {
        /// The face's index in the body's face order.
        face: usize,
        /// The bound the definition states.
        eps: f64,
    },
    /// Ops was called from inside a kernel call or from the failure callback.
    Reentered,
    /// Another call changed the body while this one built its result on a copy of it: the
    /// result is not installed and the body stays as the other call left it. Nothing about the
    /// body is refused; run the operation again on the body as it is now.
    ChangedMeanwhile,
    /// A classification that needs one nearest point on a face's surface found `found` of them,
    /// also within 100 times the zone tolerance (the kernel's `IntersectFailure::NotOneFoot`,
    /// `compute_point_parameters`, `intersect/point_class.rs`): the point's place on the face is
    /// undecided, the operation refuses. Status `SM_ERR`.
    NotOneFoot {
        /// How many nearest points the wider solve found.
        found: usize,
    },
    /// A revolution whose axis is square to the profile's plane (the kernel's
    /// `PrimitiveFailure::AxisNormalToProfile`): the turn keeps the profile in its plane and
    /// encloses no volume, so no solid can be made of it, whatever the angle. Change the axis or
    /// the profile (#31048). Status `SM_ERR`.
    AxisNormalToProfile,
    /// A loft between sections that have different numbers of loops (the kernel's
    /// `PrimitiveFailure::SectionLayersDiffer`): a section with a hole cannot be skinned to one
    /// without (#31048). Status `SM_ERR`.
    SectionLayersDiffer {
        /// The first section's loops.
        first: usize,
        /// The section whose count differs.
        this: usize,
    },
    /// A Boolean whose intersection loop is left open across the cut: the curves where the
    /// operands' boundaries meet do not close, and the faces flooded across the gap cannot take
    /// one class (`docs/booleans.md` §8). The operation refuses rather than return a body
    /// that keeps or drops a face set wholesale. Status `SM_ERR`.
    LoopLeftOpen(OpenLoop),
    /// A Boolean operand self-intersects: two non-adjacent faces of that operand (`face_a`,
    /// `face_b`) cross transversely in their interiors at `at` (the kernel's
    /// `BooleanFailure::OperandSelfIntersects`). The diagnostic explains a Boolean refusal.
    /// The face indices are the operand's face indices in the kernel's B-rep. `in_other`
    /// distinguishes the second operand from the first.
    OperandSelfIntersects {
        /// The first crossing face (lower index).
        face_a: usize,
        /// The second crossing face (higher index).
        face_b: usize,
        /// Whether the self-intersecting operand is the second (`other`) operand.
        in_other: bool,
        /// A point on the crossing in model space.
        at: [f64; 3],
    },
    /// A Boolean of two manifold solids kept faces that bound no material: every region of
    /// the result is void, so its volume is 0 though faces are left (the kernel's
    /// `BooleanFailure::ResultBoundsNoMaterial`, `solid_result_holds`, solidcraft#31708).
    /// Status `SM_ERR`.
    ResultBoundsNoMaterial,
    /// An operation that builds its result's faces (a Boolean's merge) where no radial sector of
    /// an edge takes a new face's edge use (the kernel's `TopologyFailure::NoSectorForNewEdgeuse`
    /// in `topology::brep::p6`, often caused by `TopologyFailure::NoRadialSectorBetween`): the
    /// faces around the edge could not be ordered to take the new face. Status `SM_ERR`.
    ///
    /// A generic kernel failure ([`Error::is_generic_kernel_failure`]): it names where the
    /// kernel stopped, not a way out, so the callers that try another construction after a
    /// bare status (a blend run on past its ends, a face closing to a point, a draft with its
    /// blends taken off) still do.
    NoSectorForNewEdgeuse,
    /// A record the conversion cannot carry to the kernel, and why.
    Record(String),
    /// The kernel panicked; the session caught it: the call, then the panic's message.
    Internal(String),
    /// A step the kernel has not ported yet, refused rather than built another way: what is
    /// missing.
    Unported(&'static str),
    /// An edge that has no blend (the kernel's `BlendRefusal::EdgeNotBlendable`): its index
    /// and why.
    EdgeNotBlendable {
        /// The edge's index.
        edge: usize,
        /// Why it has no blend.
        reason: Unblendable,
    },
    /// A blend that cannot end where its edge runs on tangentially into an edge not blended
    /// with it (the kernel's `BlendRefusal::ContinuesInto`): blending that edge too, its
    /// tangent chain ([`crate::blend::tangent_chain`]), runs the blend on.
    ContinuesInto {
        /// The blended edge's index.
        edge: usize,
        /// The index of the edge it runs on into.
        continues_into: usize,
    },
    /// A variable round of closed edge `edge` (its index) whose radius law has a corner where
    /// the edge closes: its slope along the edge at the start differs from its slope at the end
    /// (the kernel's `BlendRefusal::LawCornerWhereItCloses`, #24765). The round's two ends at
    /// the edge's one vertex are two circles of one ball, which a round closing on itself joins
    /// only where they nearly coincide. Given in place of the round's own failure to build (a
    /// generic kernel failure, [`Error::BlendFailed`], or a result that is not a solid) because
    /// the law has that corner, not as a proof that the corner caused it: the failure is kept as
    /// `cause`. A law with one slope at both ends has no such corner.
    LawCornerWhereItCloses {
        /// The closed edge's index.
        edge: usize,
        /// The round's own failure, which this is given in place of.
        cause: Box<Error>,
    },
    /// A round too small to change the part or to build (the kernel's
    /// `BlendRefusal::RoundTooSmall`): it lies within the edge's tolerance of the edge, or is
    /// narrower across its faces than eight times the body's tolerance.
    RoundTooSmall {
        /// The edge's index.
        edge: usize,
        /// The least turn of its faces' normals across it, radians.
        turn: f64,
        /// The edge's tolerance.
        tolerance: f64,
        /// The least radius that rounds it.
        smallest: f64,
    },
    /// A control-point edit that moves a point on edge `edge` (its record index), whose two
    /// faces' boundary rows along it are not one curve's control polygon (the kernel's
    /// `seam_twins`): moving the point on one face would open the seam, and the faces are not
    /// rebuilt to make the rows match. Why, as the kernel names it.
    SeamMismatch {
        /// The edge's record index.
        edge: usize,
        /// Why its two rows are not one curve's.
        why: crate::surface_cvs::SeamMismatch,
    },
    /// A control-point edit that moves a vertex ending edge `edge` (its record index), which
    /// cannot follow it: it is not a line between planar faces the edit keeps, so moving its end
    /// would leave a gap at the vertex.
    EdgeLeftBehind {
        /// The edge's record index.
        edge: usize,
    },
    /// A corner's setback too short for the corner: it stops short of where the rails of the
    /// rounds beside an edge cross it, or its fill is not certified at it (the kernel's
    /// `BlendRefusal::SetbackTooShort`, whose `why` says which).
    SetbackTooShort {
        /// The corner's vertex index; `None` where the vertex is no longer the body's.
        vertex: Option<usize>,
        /// The least setback.
        least: f64,
        /// The corner's point, where the kernel's session notes it.
        at: Option<[f64; 3]>,
        /// Whether a setback of `least` builds the corner: its fill's test named it (not the
        /// rails', which `least` passes only), and the kernel's fill is the corner (no other
        /// patch replaces it).
        builds: bool,
        /// Where the rails (contact lines) of the rounds beside the corner's edges cross
        /// them, the farthest from the vertex, when that test refused the setback asked (the
        /// kernel's `SetbackTooShortWhy::RailsCross`); `None` where the fill's test refused
        /// it. A setback must reach past it; `least` is this crossing then.
        rails_cross: Option<f64>,
    },
    /// A corner's setback that does not fit on its edges, or on its rounds where a far
    /// corner cuts one (the kernel's `BlendRefusal::SetbackTooLong`): one below `largest`
    /// fits.
    SetbackTooLong {
        /// The corner's vertex index.
        vertex: usize,
        /// The bound below which a setback fits.
        largest: f64,
    },
    /// A chamfer's angle that runs out past the other face instead of meeting it (the
    /// kernel's `BlendRefusal::ChamferAngleTooLarge`): no chamfer of the edge between its
    /// faces has it. Radians.
    ChamferAngleTooLarge {
        /// The edge's index.
        edge: usize,
        /// The angle asked.
        angle: f64,
        /// The bound below which an angle meets the other face.
        largest: f64,
    },
    /// An offset, shell, thicken, sheet offset or draft the kernel refuses with a reason of
    /// its own (its `OffsetFailure`, other than those [`Error::WallsTouch`],
    /// [`Error::WallFolds`] and [`Error::Unsupported`] carry, or a surface extension it
    /// refuses, [`OffsetRefusal::NotExtended`]): why, and the face it names, by
    /// its record index where the call takes the body's [`crate::Order`] (else by its index
    /// among the body's faces), when it names one the body holds.
    OffsetRefused {
        /// The face the refusal names.
        face: Option<usize>,
        /// Why.
        why: OffsetRefusal,
    },
    /// A fillet or chamfer the kernel fails with a reason it states in words (its
    /// `BlendFailure`, which replaced a bare status): the kernel's class of the failure, the
    /// status it stands for, and the kernel's statement of it. Transitional, as
    /// [`OffsetRefusal::Phrase`] is: each reason gets a type of its own once the kernel gives
    /// it a cause of its own.
    BlendFailed {
        /// The kernel's class of the failure.
        class: solidcore::error::ErrorKind,
        /// The status the failure stands for (1001 `SM_ERR`, ...).
        status: i32,
        /// The kernel's statement of it.
        phrase: String,
    },
    /// A datum construction refused, and why: its typed refusal ([`crate::datum::DatumRefusal`]).
    Datum(crate::datum::DatumRefusal),
    /// A development refused, and why: the kernel's reason and the record face it reads ([`crate::develop::DevelopRefusal`]).
    Develop(crate::develop::DevelopRefusal),
}

/// Writes [`Error::name`] as it is given, and for the tests a list of the variants its match has
/// arms for. The match has no wildcard, so a new variant does not compile until it has an arm,
/// and the list is always whole. (The arms keep the indentation of a plain function.)
macro_rules! name_of_every_variant {
    (
        $(#[$meta:meta])*
        pub const fn name(&$this:ident) -> &'static str {
            match self {
                $($(Error::$variant:ident $({ $($fields:tt)* })? $(( $($parts:tt)* ))?)|+ => $name:expr,)*
            }
        }
    ) => {
        $(#[$meta])*
        pub const fn name(&$this) -> &'static str {
            match $this {
                $($(Error::$variant $({ $($fields)* })? $(( $($parts)* ))?)|+ => $name,)*
            }
        }

        /// Every variant, by the identifier it has in the enum: unlike [`Error::name`], no two
        /// share one.
        #[cfg(test)]
        const VARIANTS: &'static [&'static str] = &[$($(stringify!($variant),)+)*];

        /// This error's own entry in [`Error::VARIANTS`].
        #[cfg(test)]
        #[allow(deprecated)] // the status variant is listed too
        const fn variant(&$this) -> &'static str {
            match $this {
                $($(Error::$variant { .. } => stringify!($variant),)+)*
            }
        }
    };
}

impl Error {
    /// The test a body failed where this is [`Error::NotSolidBecause`], and `None` for every
    /// other error. A caller can then tell a body that is not a solid from one whose volume's
    /// sign the kernel could not prove ([`SolidTest::VolumeUndecided`]), which is undecided
    /// rather than refused. The variant is `#[non_exhaustive]`, so this is how a caller outside
    /// this crate reads its test without naming its field.
    #[must_use]
    pub const fn not_solid_test(&self) -> Option<SolidTest> {
        match self {
            Error::NotSolidBecause(test) => Some(*test),
            _ => None,
        }
    }

    /// True for [`Error::Status`]: a failure that passes on as a bare status, either a kernel
    /// failure ops has no type for yet or one of ops' own checks that still reports a kernel
    /// status (a measure that is not finite, an unclassified locate). A caller that treats every such failure
    /// alike (for example as one a thinner wall may cure) asks this rather than matching the
    /// variant, so it stays correct when the status leaves the error (RFC 0024 §7.2, §7.4).
    /// Also true for [`Error::NoSectorForNewEdgeuse`], a kernel failure that names where the
    /// kernel stopped and was a bare status before it was named: naming it changes no caller's
    /// path.
    #[must_use]
    #[allow(deprecated)] // the status variant this predicate stands in for
    pub const fn is_generic_kernel_failure(&self) -> bool {
        matches!(self, Error::Status(_) | Error::NoSectorForNewEdgeuse)
    }

    /// The kernel status a generic kernel failure ([`Error::is_generic_kernel_failure`])
    /// stands for: a bare status's own number, and `SM_ERR` (1001) for
    /// [`Error::NoSectorForNewEdgeuse`]; `None` for every other error. For a caller that still
    /// reads the number; it goes with the status (RFC 0024 §7.4).
    #[must_use]
    #[allow(deprecated)] // the status variant's number
    pub const fn generic_status(&self) -> Option<i32> {
        match self {
            Error::Status(s) => Some(*s),
            Error::NoSectorForNewEdgeuse => Some(FAILED),
            _ => None,
        }
    }

    /// True where the error stands for status 1025 (`SM_ERR_AXIS_INSIDE_FACE`): the kernel's
    /// `PrimitiveFailure::AxisInsideFace` (a revolution's axis runs inside the face it would
    /// turn, or a capped partial revolution's axis crosses the face's plane inside the face), or
    /// an upstream status 1025; [`status`] passes on both as that status. A caller that acts on a
    /// profile across its axis (for example by saying so in its own words) asks this rather than
    /// matching the number, so it stays correct when the status leaves the error (RFC 0024 §7.2,
    /// §7.3 item 2, §7.4). [`is_axis_inside_face`] answers the same with the kernel error in hand.
    #[must_use]
    #[allow(deprecated)] // the status variant this predicate stands in for
    pub const fn is_axis_inside_face(&self) -> bool {
        matches!(
            self,
            Error::Status(solidcore::error::SM_ERR_AXIS_INSIDE_FACE)
        )
    }

    /// True where the error stands for status 1007 (`SM_ERR_INVALID_INPUT`) and says no more: an
    /// input the kernel, or one of ops' own checks (a measure or a box that is not finite),
    /// rejected without a reason. [`Error::Refused`] is the same answer with its reason. A
    /// caller that words this case itself asks this rather than comparing with
    /// [`INVALID_INPUT`], so it stays correct when the status leaves the error (RFC 0024 §7.3,
    /// §7.4).
    #[must_use]
    #[allow(deprecated)] // the status variant this predicate stands in for
    pub const fn is_input_rejected_without_reason(&self) -> bool {
        matches!(self, Error::Status(INVALID_INPUT))
    }

    /// True where the error stands for status 1001 (`SM_ERR`): the operation failed, as a bare
    /// status, as a kernel failure that names where the kernel stopped
    /// ([`Error::NoSectorForNewEdgeuse`]) or as a blend failure that keeps the kernel's statement
    /// ([`Error::BlendFailed`]), and no size or input to change is named. A caller that then
    /// looks for a size that does build (a chamfer too large for the faces beside its edges can
    /// fail this way) asks this rather than matching the number, so it stays correct when the
    /// status leaves the error (RFC 0024 §7.3, §7.4).
    #[must_use]
    #[allow(deprecated)] // the status variant this predicate stands in for
    pub const fn is_failed_operation(&self) -> bool {
        use solidcore::error::SM_ERR;
        matches!(self.generic_status(), Some(SM_ERR))
            || matches!(self, Error::BlendFailed { status: SM_ERR, .. })
    }

    /// The status a caller whose own error still has a status variant passes on for this error,
    /// or `None` where the error has a type of its own: [`passed_status`] with ops' error in
    /// hand instead of the kernel's. It is for carrying the status on, never for deciding by it
    /// (the predicates above do that), and goes when the status variant goes (RFC 0024 §7.4).
    #[must_use]
    #[allow(deprecated)] // the status variant this reads for a caller
    pub const fn passed_status(&self) -> Option<i32> {
        match self {
            Error::Status(status) => Some(*status),
            _ => None,
        }
    }

    /// The code of the ops call `call` failing with this error, a failure ops decided itself:
    /// kind [`FailureCode::OPS`], the variant's [`Error::name`] as its operation, unclassed.
    #[must_use]
    pub const fn failure_code(&self, call: &'static str) -> FailureCode {
        FailureCode {
            call,
            kind: FailureCode::OPS,
            operation: self.name(),
            class: ErrorClass::Unclassed,
        }
    }

    name_of_every_variant! {
    /// The variant's name (`"TooLarge"`, `"Status"`, ...): a stable static string with nothing
    /// of the failure's values in it. A variant keeps its name once released. Two variants
    /// share one: [`Error::WallLeavesNoRoom`] is named `"NoRoom"`, the name a shell's no-room
    /// refusal had before it carried its sizes, so a reader of a failure code cannot tell a
    /// shell's from a face move's by the name alone (the call in the code does).
    #[must_use]
    #[allow(deprecated)] // every variant has its name, the deprecated one too
    pub const fn name(&self) -> &'static str {
        match self {
            Error::Status(..) => "Status",
            Error::Refused { .. } => "Refused",
            Error::MeshReductionTriangleUncertain { .. } => "MeshReductionTriangleUncertain",
            Error::MeshReductionBoundarySeal { .. } => "MeshReductionBoundarySeal",
            Error::Argument => "Argument",
            Error::Mesh(..) => "Mesh",
            Error::Empty => "Empty",
            Error::EmptyRefuted { .. } => "EmptyRefuted",
            Error::UnionLostMaterial { .. } => "UnionLostMaterial",
            Error::ToolMissed { .. } => "ToolMissed",
            Error::NotSolid => "NotSolid",
            Error::NotSolidBecause(..) => "NotSolidBecause",
            // the same refusal as `NoRoom`, sized: its code stays the one a shell gave before
            Error::NoRoom | Error::WallLeavesNoRoom { .. } => "NoRoom",
            Error::WallsTouch => "WallsTouch",
            Error::TooLarge { .. } => "TooLarge",
            Error::BlendNotCertified { .. } => "BlendNotCertified",
            Error::WallFolds { .. } => "WallFolds",
            Error::Unsupported(..) => "Unsupported",
            Error::SectionOpen { .. } => "SectionOpen",
            Error::CornerUnsupported { .. } => "CornerUnsupported",
            Error::FaceClosesToPoint { .. } => "FaceClosesToPoint",
            Error::StripEdgeLeftSharp { .. } => "StripEdgeLeftSharp",
            Error::ChamferUnderBoss { .. } => "ChamferUnderBoss",
            Error::TurnRefused { .. } => "TurnRefused",
            Error::CornerRefused { .. } => "CornerRefused",
            Error::RoundsCross { .. } => "RoundsCross",
            Error::TaperEndUnsupported { .. } => "TaperEndUnsupported",
            Error::FacesCloseAtBothEnds => "FacesCloseAtBothEnds",
            Error::RoomRunsOut { .. } => "RoomRunsOut",
            Error::NoEffect => "NoEffect",
            Error::CurveDoesNotCut => "CurveDoesNotCut",
            Error::NotExact => "NotExact",
            Error::ToolStopsShort => "ToolStopsShort",
            Error::BlendsNotFollowed { .. } => "BlendsNotFollowed",
            Error::DraftCutsThrough { .. } => "DraftCutsThrough",
            Error::Profile(..) => "Profile",
            Error::Datum(..) => "Datum",
            Error::Declined { kind, .. } => kind,
            Error::Develop(..) => "Develop",
            Error::Degenerate => "Degenerate",
            Error::UnsureRegion { .. } => "UnsureRegion",
            Error::DraftCornerRefused { .. } => "DraftCornerRefused",
            Error::PathUndecided { .. } => "PathUndecided",
            Error::PathGap { .. } => "PathGap",
            Error::SectionPastCorner { .. } => "SectionPastCorner",
            Error::BoundaryGap { .. } => "BoundaryGap",
            Error::NoCrossing { .. } => "NoCrossing",
            Error::NetworkGap { .. } => "NetworkGap",
            Error::Boundary(_) => "Boundary",
            Error::BoundarySource { .. } => "BoundarySource",
            Error::PastTolerance { .. } => "PastTolerance",
            Error::TooFar { .. } => "TooFar",
            Error::OffsetPastTolerance { .. } => "OffsetPastTolerance",
            Error::RailPastTolerance { .. } => "RailPastTolerance",
            Error::Exception => "Exception",
            Error::Invariant { .. } => "Invariant",
            Error::ContactUndecided { .. } => "ContactUndecided",
            Error::BandFeatureLost { .. } => "BandFeatureLost",
            Error::Cancelled => "Cancelled",
            Error::OutOfFuel { .. } => "OutOfFuel",
            Error::DefinitionNotCertified { .. } => "DefinitionNotCertified",
            Error::Reentered => "Reentered",
            Error::ChangedMeanwhile => "ChangedMeanwhile",
            Error::NotOneFoot { .. } => "NotOneFoot",
            Error::AxisNormalToProfile => "AxisNormalToProfile",
            Error::SectionLayersDiffer { .. } => "SectionLayersDiffer",
            Error::LoopLeftOpen(..) => "LoopLeftOpen",
            Error::OperandSelfIntersects { .. } => "OperandSelfIntersects",
            Error::ResultBoundsNoMaterial => "ResultBoundsNoMaterial",
            Error::NoSectorForNewEdgeuse => "NoSectorForNewEdgeuse",
            Error::Record(..) => "Record",
            Error::Internal(..) => "Internal",
            Error::Unported(..) => "Unported",
            Error::EdgeNotBlendable { .. } => "EdgeNotBlendable",
            Error::ContinuesInto { .. } => "ContinuesInto",
            Error::LawCornerWhereItCloses { .. } => "LawCornerWhereItCloses",
            Error::RoundTooSmall { .. } => "RoundTooSmall",
            Error::SeamMismatch { .. } => "SeamMismatch",
            Error::EdgeLeftBehind { .. } => "EdgeLeftBehind",
            Error::SetbackTooShort { .. } => "SetbackTooShort",
            Error::SetbackTooLong { .. } => "SetbackTooLong",
            Error::ChamferAngleTooLarge { .. } => "ChamferAngleTooLarge",
            Error::OffsetRefused { .. } => "OffsetRefused",
            Error::BlendFailed { .. } => "BlendFailed",
            Error::Dome(..) => "Dome",
        }
    }
    }

    /// What a caller can do about this error: ask another size ([`Remedy::Resize`], with the
    /// size where the error names one), change a part of the input it names, nothing (this
    /// kernel does not build it, [`Remedy::Unsupported`]), run again with more fuel, or report a
    /// defect. `None` where the error names no way out: the caller shows the message. Derived
    /// from the variant and its fields, never stored (RFC 0024 §5.4, §6.1).
    ///
    /// One arm per variant and no wildcard, so a new variant does not compile until it states
    /// its remedy. Each follows the variant's doc comment:
    /// - a size the variant names, where the refusing check bounds the sizes at it, is the
    ///   remedy's [`Fit`]: what it sizes, which way a size must move, and whether the size itself
    ///   meets the check. A size that is not finite and positive says no size builds: no remedy.
    ///   A refusal a different size is the way out of that names no size it bounds is a resize
    ///   with no size.
    /// - a variant that carries the kernel's kind ([`Error::BlendFailed`], [`Error::Invariant`],
    ///   [`OffsetRefusal::Phrase`]) has that kind's remedy
    ///   ([`solidcore::error::ErrorKind::remedy`]).
    /// - an offset's reason takes the remedy of the kernel's kind for it, except where ops names
    ///   a size the kind does not ([`OffsetRefusal::PastSide`]) or the doc says no size helps
    ///   ([`OffsetRefusal::NotCertified`]).
    /// - a missed intersection, a caught panic and a failure the kernel marks as a defect are
    ///   the kernel's fault: [`Remedy::Report`].
    /// - every other variant has none: no remedy is invented. [`Error::NoRoom`] is one: a blend
    ///   larger than its faces allow gives it, and so does a weld bead where no leg builds.
    #[must_use]
    #[allow(deprecated)] // every variant has its remedy, the deprecated one too: none
    pub fn remedy(&self) -> Option<Remedy> {
        use FitMeasure::{Distance, Radius, Setback, Wall};
        // a different size, with no size named
        const SOME_SIZE: Option<Remedy> = Some(Remedy::Resize { fit: None });
        // `size` as the fit, where it is finite and positive; otherwise no size builds
        let resize = |size: f64, measure, bound, inclusive: bool, edge| {
            if !(size.is_finite() && size > 0.0) {
                return None;
            }
            let fit = if inclusive {
                Fit::closed(size, measure, bound, edge)
            } else {
                Fit::open(size, measure, bound, edge)
            };
            Some(Remedy::Resize { fit: Some(fit) })
        };
        let at_most = |size: Option<f64>, measure| match size {
            Some(size) => resize(size, measure, Bound::AtMost, true, None),
            None => SOME_SIZE,
        };
        match self {
            // a missed intersection, a caught panic, and a failure the kernel marks as its own
            // fault whatever its kind
            Error::EmptyRefuted { .. }
            | Error::UnionLostMaterial { .. }
            | Error::ToolMissed { .. }
            | Error::ResultBoundsNoMaterial
            | Error::Internal(..)
            | Error::Invariant { defect: true, .. } => Some(Remedy::Report),
            Error::OutOfFuel { .. } => Some(Remedy::MoreFuel),
            Error::BlendFailed { class, .. } | Error::Invariant { class, .. } => class.remedy(None),
            // what this kernel does not build: its own words say so
            Error::WallsTouch
            | Error::Unsupported(..)
            | Error::SectionOpen { .. }
            | Error::CornerUnsupported { .. }
            | Error::Dome(DomeRefusal::ReverseNotSupported)
            | Error::TurnRefused { room: false, .. }
            | Error::CornerRefused { .. }
            | Error::TaperEndUnsupported { .. }
            | Error::BlendsNotFollowed { exact: true, .. }
            | Error::DraftCornerRefused {
                why: crate::sweep::CornerRefusal::Apart | crate::sweep::CornerRefusal::NotExact,
                ..
            }
            | Error::Unported(..) => Some(Remedy::Unsupported),
            // the refusing check meets its own size (`builds` says whether the whole blend
            // did, which a weld bead's closed fit leaves false); 0 where a blend of one size was
            // built at the kernel's estimate and refused, so no size is named
            Error::TooLarge { size, kind, .. } => {
                if *size == 0.0 {
                    SOME_SIZE
                } else {
                    resize(*size, kind.measure(), Bound::AtMost, true, None)
                }
            }
            Error::RoundsCross { fit, .. } => at_most(*fit, Radius),
            Error::RoomRunsOut { largest, .. } => at_most(Some(*largest), Radius),
            Error::TooFar { largest, .. } => at_most(*largest, Distance),
            Error::RoundTooSmall { edge, smallest, .. } => {
                resize(*smallest, Radius, Bound::AtLeast, true, Some(*edge))
            }
            // the fill's test is met at `least`; past the rails' crossing, a setback must reach
            // beyond it
            Error::SetbackTooShort {
                least, rails_cross, ..
            } => resize(*least, Setback, Bound::AtLeast, rails_cross.is_none(), None),
            // one below `largest` fits (on the safe side where a check is met at it)
            Error::SetbackTooLong { largest, .. } => {
                resize(*largest, Setback, Bound::AtMost, false, None)
            }
            // a thinner wall (the largest a fold leaves is a radius the kernel found, not one it
            // proved), a shallower draft, a section within its arc's radius; an angle's bound
            // names no measure yet
            Error::StripEdgeLeftSharp { .. }
            | Error::ChamferUnderBoss { .. }
            | Error::WallLeavesNoRoom { .. }
            | Error::WallFolds { .. }
            | Error::DraftCutsThrough { .. }
            | Error::DraftCornerRefused {
                why: crate::sweep::CornerRefusal::WallCloses,
                ..
            }
            | Error::SectionPastCorner { .. }
            | Error::ChamferAngleTooLarge { .. } => SOME_SIZE,
            Error::ContinuesInto { continues_into, .. } => Some(Remedy::ChangeInput {
                what: InputChange::AlsoBlend {
                    edge: Some(*continues_into),
                },
            }),
            Error::OffsetRefused { why, .. } => match why {
                OffsetRefusal::Phrase { defect: true, .. } => Some(Remedy::Report),
                OffsetRefusal::Phrase { class, .. } => class.remedy(None),
                // a joined offset stopped on the kernel's own fault (its cause's kind a
                // defect, as the kernel's error is through its cause chain): report it
                OffsetRefusal::SheetNotJoined {
                    cause: Some(kind), ..
                } if kind.is_defect() => Some(Remedy::Report),
                // the kernel's kind `Unsupported` (`OffsetWallsTouch`, `OffsetLoopsCross`,
                // `OffsetEdgeVanishes` for three of them)
                OffsetRefusal::LoopsCross { .. }
                | OffsetRefusal::SeamOpened
                | OffsetRefusal::ExactCurveUncut
                | OffsetRefusal::FacesApart
                | OffsetRefusal::FaceCloses { .. }
                | OffsetRefusal::DraftClosesWall { .. }
                | OffsetRefusal::LoopGapUncertified
                | OffsetRefusal::LoopGapOpen { .. }
                | OffsetRefusal::TangentGapUncertified
                | OffsetRefusal::VoidsTouch { .. }
                | OffsetRefusal::Unsound { .. }
                | OffsetRefusal::ReachUncertified
                | OffsetRefusal::SideMissesFace { .. }
                | OffsetRefusal::FeatureOverhangsOpening { .. }
                | OffsetRefusal::SeamIncidence { .. }
                | OffsetRefusal::SheetNonManifold { .. }
                | OffsetRefusal::SheetClosedBesideOpen
                | OffsetRefusal::SheetNotJoined { .. }
                | OffsetRefusal::EdgeVanishes { .. } => Some(Remedy::Unsupported),
                OffsetRefusal::DistanceUnresolved { resolution, .. } => {
                    resize(*resolution, Wall, Bound::AtLeast, true, None)
                }
                OffsetRefusal::PastSide { largest } => {
                    resize(*largest, Distance, Bound::AtMost, true, None)
                }
                // the crossing bosses' insets meet at every wall under `below`, never at it
                OffsetRefusal::BossInsetsPart { below, .. } => {
                    resize(*below, Wall, Bound::AtMost, false, None)
                }
                // a thread land first closes inside `limit`: a magnitude below its lower end keeps
                // every land open (the refusal's own advice)
                OffsetRefusal::SectionOrderLost { limit: [lo, _], .. } => {
                    resize(*lo, Distance, Bound::AtMost, false, None)
                }
                // the kernel's `OffsetCollapses`, whose wall it bounds only within the
                // resolution (a collapse) or only near one width (walls meeting across, which
                // build again past it); a smaller draft angle
                OffsetRefusal::Collapses { .. }
                | OffsetRefusal::NarrowerThanWall { .. }
                | OffsetRefusal::WallsMeetAcross { .. }
                | OffsetRefusal::SheetFaceVanishes { .. }
                | OffsetRefusal::SheetOffsetEmpty { .. }
                | OffsetRefusal::DraftConeCloses => SOME_SIZE,
                // no wall size helps (the face bends nowhere the kernel's sizing looked); the
                // extension is the kernel's, not a size the caller asks
                OffsetRefusal::NotCertified { .. }
                | OffsetRefusal::ToleranceUnresolved { .. }
                | OffsetRefusal::DraftNeutralPlanePastApex
                | OffsetRefusal::NotExtended { .. } => None,
            },
            // no way out the error names
            Error::Status(..)
            | Error::Refused { .. }
            | Error::Argument
            | Error::Mesh(..)
            | Error::Empty
            | Error::NotSolid
            | Error::NotSolidBecause(..)
            | Error::NoRoom
            | Error::BlendNotCertified { .. }
            | Error::FaceClosesToPoint { .. }
            | Error::Dome(..)
            | Error::TurnRefused { room: true, .. }
            | Error::FacesCloseAtBothEnds
            | Error::NoEffect
            | Error::CurveDoesNotCut
            | Error::NotExact
            | Error::ToolStopsShort
            | Error::BlendsNotFollowed { exact: false, .. }
            | Error::Profile(..)
            | Error::Declined { .. }
            | Error::Degenerate
            | Error::MeshReductionTriangleUncertain { .. }
            | Error::MeshReductionBoundarySeal { .. }
            | Error::UnsureRegion { .. }
            | Error::PathUndecided { .. }
            | Error::PathGap { .. }
            | Error::BoundaryGap { .. }
            | Error::NoCrossing { .. }
            | Error::NetworkGap { .. }
            | Error::Boundary(..)
            | Error::BoundarySource { .. }
            | Error::PastTolerance { .. }
            | Error::OffsetPastTolerance { .. }
            | Error::RailPastTolerance { .. }
            | Error::Exception
            | Error::ContactUndecided { .. }
            | Error::BandFeatureLost { .. }
            | Error::Cancelled
            | Error::DefinitionNotCertified { .. }
            | Error::Reentered
            | Error::ChangedMeanwhile
            | Error::NotOneFoot { .. }
            | Error::AxisNormalToProfile
            | Error::SectionLayersDiffer { .. }
            | Error::LoopLeftOpen(..)
            | Error::OperandSelfIntersects { .. }
            | Error::NoSectorForNewEdgeuse
            | Error::LawCornerWhereItCloses { .. }
            | Error::Record(..)
            | Error::EdgeNotBlendable { .. }
            | Error::SeamMismatch { .. }
            | Error::EdgeLeftBehind { .. }
            | Error::Datum(..)
            | Error::Develop(..) => None,
        }
    }
}

/// What shows a Boolean's intersection loop is left open across the cut ([`Error::LoopLeftOpen`]).
/// Both read the same message; which a cut reaches first can differ by platform.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum OpenLoop {
    /// A face took its class at one common edge, and a point of it stepped off another common
    /// edge lies on the other side of the other operand's boundary (the kernel's
    /// `BooleanFailure::LoopLeftOpenAcrossCut`). The indices are of the operand's own faces
    /// and edges in the kernel's B-rep (not a record's order).
    SectorsDisagree {
        /// The face.
        face: u32,
        /// The common edge whose sector disagrees.
        edge: u32,
        /// Whether they are the second operand's.
        in_other: bool,
        /// Whether the Boolean left out an edge of the intersection it could not place on
        /// its faces before it refused ([`OpenLoop::edge_left_out`]).
        edge_left_out: bool,
    },
    /// Closing the loop along an edge would cover a measured gap past the bound an edge or a
    /// face imprint certifies, or give the edge a tolerance that covers its length (the
    /// kernel's `BooleanFailure::EdgeMergeOverreaches`; validity §8 and invariant 7).
    EdgeOverreaches {
        /// The measured gap, or the tolerance covering it, that is past the bound.
        needed: f64,
        /// The certified bound it is past: the two inputs' tolerances summed, or a
        /// certified upper bound on the edge's covered length (the tolerance that would
        /// cover it, not its measured length).
        limit: f64,
        /// Whether the Boolean left out an edge of the intersection it could not place on
        /// its faces before it refused ([`OpenLoop::edge_left_out`]).
        edge_left_out: bool,
    },
}

impl OpenLoop {
    /// Not upstream (#35699): what [`Error::LoopLeftOpen`] adds to its message when the
    /// Boolean had left out an edge of the intersection it could not place on its faces (the
    /// kernel's `BooleanFailure::IntersectionEdgeLeftOut` in the refusal's causes): where
    /// the loop was left open.
    pub const EDGE_LEFT_OUT: &'static str = "it was left open where an edge of the \
        intersection could not be placed on the faces it lies in, so that edge was left out \
        of the cut";

    /// Whether the Boolean had left out an edge of the intersection it could not place on
    /// its faces when it refused: the gap the loop is left open at is that edge.
    #[must_use]
    pub const fn edge_left_out(&self) -> bool {
        match *self {
            OpenLoop::SectorsDisagree { edge_left_out, .. }
            | OpenLoop::EdgeOverreaches { edge_left_out, .. } => edge_left_out,
        }
    }
}

/// Why the kernel refuses an offset or a draft ([`Error::OffsetRefused`]), as its
/// `OffsetFailure` names it, or its refusal to extend a face's surface
/// ([`OffsetRefusal::NotExtended`]). More reasons get names of their own, so match it with a
/// wildcard.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum OffsetRefusal {
    /// The face's offset by `distance` is not proved regular, and no wall size would help:
    /// the face bends towards that side nowhere the kernel's sizing looked, so no radius of
    /// curvature limits the wall, and the proof ran out (not a wall thicker than the face
    /// curves, [`Error::WallFolds`]).
    NotCertified {
        /// The offset distance asked for (signed).
        distance: f64,
    },
    /// The face's offset by `distance` collapses onto a line or point: the face has a radius
    /// of curvature `radius` on the displaced side that the distance reaches.
    Collapses {
        /// The offset distance asked for (signed).
        distance: f64,
        /// The radius of curvature the face attains on the displaced side.
        radius: f64,
    },
    /// (solidcore#3772) The face is a plane narrower than the wall: its offset by `distance`
    /// closes up before it is built, and the faces beside it could not be mated across it.
    NarrowerThanWall {
        /// The offset distance asked for (signed).
        distance: f64,
    },
    /// The wall reaches half the width between two opposite planar faces (a square boss inset
    /// by half its width): the material between them has no offset left. `largest` is half
    /// the narrowest such width, the largest wall that fits.
    WallsMeetAcross {
        /// The offset distance asked for (signed).
        distance: f64,
        /// The largest wall that fits.
        largest: f64,
    },
    /// An inward shell's wall at which the insets of two bosses whose sides cross miss each
    /// other (solidcraft#18284): where the sides cross there is no edge of the offset left.
    /// Every wall thinner than `below` keeps the insets crossing; `below` itself does not.
    BossInsetsPart {
        /// The wall asked for.
        distance: f64,
        /// The wall must be thinner than this.
        below: f64,
    },
    /// Loops of the face's offset cross in a way the offset does not resolve: how.
    LoopsCross {
        /// How they cross.
        crossing: solidcore::error::offset::LoopCrossing,
    },
    /// The offset distance is not a finite length at least the body's tolerance, the
    /// smallest distance it resolves.
    DistanceUnresolved {
        /// The distance asked for.
        distance: f64,
        /// The smallest distance the body resolves.
        resolution: f64,
    },
    /// The offset body's tolerance would be nonzero but no more than the effective zero: one
    /// no body can hold.
    ToleranceUnresolved {
        /// The tolerance asked for.
        tolerance: f64,
    },
    /// The face meets itself across a seam, and the surface the operation gives it is not
    /// closed there.
    SeamOpened,
    /// The faces beside an edge meet on an exact curve that could not be cut into its pieces.
    ExactCurveUncut,
    /// In a local operation, the new surfaces of the face and of its neighbour across an
    /// edge meet nowhere near the edge, so the edge cannot be found again.
    FacesApart,
    /// In a local operation, the face moves past where the curved face beside it ends (a
    /// sphere's cap moved past the sphere's top): no extension of that face meets it there.
    /// `largest` is how far the face could move and still meet it. Also a flat face moved past
    /// where two curved faces beside it no longer cross in it (a cone's top raised past the end of
    /// a notch in its rim).
    PastSide {
        /// How far the face could move and still meet the face beside it.
        largest: f64,
    },
    /// In a local operation, the face (a band bounded by two faces, such as a narrow ring
    /// between a countersink's cone and the well below it) closes to nothing as the faces
    /// move: its two sides would pass over each other and turn it inside out. `largest` is
    /// how far the faces could move before it closes. Also names a shell opening
    /// whose opposing tube rails meet: the wall must be less than half their separation.
    FaceCloses {
        /// How far the faces could move before the face closes.
        largest: f64,
    },
    /// The offset would close a thread land and change its topology.
    SectionOrderLost {
        /// The requested offset magnitude.
        distance: f64,
        /// The enclosing bounds for the offset magnitude at first land closure.
        limit: [f64; 2],
    },
    /// A draft that would carry the drafted face (a cone or cylinder about the pull) into
    /// another shell of the body, a cavity's wall or another lump, closing the wall between
    /// them. `largest` is the largest draft angle that keeps a wall, radians.
    DraftClosesWall {
        /// The largest draft angle that keeps a wall, radians.
        largest: f64,
    },
    /// A drafted cone or cylinder whose radius would drop to zero or below within the face's
    /// span: the draft angle closes the cone before the end of the face.
    DraftConeCloses,
    /// A drafted cone whose neutral plane is at or past its apex, so its radius on the neutral
    /// plane is not positive and there is no hinge circle.
    DraftNeutralPlanePastApex,
    /// How far the surfaces beside an edge or at a vertex of the face must be extended to
    /// meet has no certified bound (a pair or corner of kinds it does not bound yet): refused
    /// before anything changed.
    ReachUncertified,
    /// An offset face has a gap in its loops, and the segment that would bridge it is not
    /// established within tolerance.
    LoopGapUncertified,
    /// Two faces that meet at a corner have offsets that do not: the segment across the gap
    /// between them lies `off` from the refused face's offset, more than `tolerance`
    /// (solidcraft#37063).
    LoopGapOpen {
        /// The face across the edge that stops at the gap, by its record index, `None` where
        /// the call's order does not hold it.
        beside: Option<usize>,
        /// How far the segment lies from the refused face's offset.
        off: f64,
        /// How far it may lie.
        tolerance: f64,
    },
    /// The moved face's new surface and a face beside it that stays (`side`) have no common
    /// point within `clear` of `vertex`, where their edge ends: their meeting turns back short
    /// of it (a notch's wall passed by a drafted side), so no extension of that face reaches
    /// the moved one there, and it would have to be cut back, a change of topology the
    /// operation does not make (solidcraft#18252). `side` and `vertex` by their record
    /// indices, `None` where the call's order does not hold them.
    SideMissesFace {
        /// The face beside it.
        side: Option<usize>,
        /// The end of their edge.
        vertex: Option<usize>,
        /// How far from the vertex they are proved to have no common point.
        clear: f64,
    },
    /// Where a face the shell opens is tangent to a closed face (a round's tangent edge on the
    /// open face), the offset edges on the two sides of the step between them do not both end
    /// on their curves within tolerance: a feature that crosses the tangent edge (a hole or a
    /// boss) moves an end there, and that end, found where the open face and the round's offset
    /// meet tangentially, lies off the edge's curve.
    TangentGapUncertified,
    /// A shell opens a face that a feature stands on, and the feature overhangs a face tangent
    /// to the open face (a boss on a top whose edge is rounded, crossing the round's tangent edge
    /// onto the round). The shell takes the cavity up to the open face under the feature, which
    /// would then touch the walls only along the curve where its underside meets the tangent
    /// face: this shell does not build that. `at` is where the underside, the open face and the
    /// tangent face meet.
    FeatureOverhangsOpening {
        /// Where the feature's underside, the open face and the tangent face meet.
        at: [f64; 3],
    },
    /// A closed inset shell at a wall of exactly half a dome's radius (a sphere's cap standing
    /// on a plane): the dome's inset ball, kept as a void of its own above that wall
    /// (solidcraft#22788), touches the main cavity at one point, `at`, so the two voids would
    /// meet there and the body would be no manifold solid. `face` is the dome's index in the
    /// body's record, where known.
    VoidsTouch {
        /// The dome's face.
        face: Option<usize>,
        /// Where the two voids would touch.
        at: [f64; 3],
    },
    /// The offset of a face loses its surface's periodic seam, and the seam meets the face's
    /// boundary at `ends` ends on `rims` rims: the boundary is rebuilt only where the seam
    /// meets one closed rim (an edge or a closed chain of edges) at two ends (solidcraft#22792).
    /// `face` is the face's index in the
    /// body's record, where known.
    SeamIncidence {
        /// The face whose offset loses its seam.
        face: Option<usize>,
        /// The boundary ends the seam meets.
        ends: usize,
        /// The rims those ends lie on.
        rims: usize,
    },
    /// The offset moves a vertex onto or past its edge's other end, so the edge closes to
    /// nothing: as where a wall is as thick as the part is there. `closes` says which edge of
    /// the input closes and how much of the move it takes, where the call could find it (a
    /// planar face move, DM-1.1 of tangency-labs/solidcraft#16449); `None` otherwise.
    EdgeVanishes {
        /// The edge that closes first, where known.
        closes: Option<Box<EdgeCloses>>,
    },
    /// A sheet's faces offset as one sheet (tangency-labs/solidcraft#32027): the face's offset
    /// by `distance` is trimmed away by its neighbours' offsets across their sharp edges, or
    /// turned inside out between them, so nothing of it would be left (the face is the error's).
    SheetFaceVanishes {
        /// The offset distance asked for (signed).
        distance: f64,
    },
    /// A sheet's faces offset as one sheet: every face's offset by `distance` is trimmed away by
    /// its neighbours', so nothing is left.
    SheetOffsetEmpty {
        /// The offset distance asked for (signed).
        distance: f64,
    },
    /// A sheet's faces offset as one sheet: three or more faces share an edge, so which offsets
    /// meet across it is not decided. `edge` is its record index, where the call's order holds
    /// it.
    SheetNonManifold {
        /// The edge, by its record index.
        edge: Option<usize>,
    },
    /// A sheet's faces offset as one sheet: the face is in a closed set of the faces while others
    /// form an open sheet apart from it, so they are offset one set at a time (the face is the
    /// error's).
    SheetClosedBesideOpen,
    /// A sheet's faces offset as one sheet: the construction could not close the boundary the
    /// joined offset is cut from, so the faces are not joined (a caller moves them apart
    /// instead, saying so). `defect` is what it found there (a gap's kind, a failed step's
    /// words, or the operation a kernel error came from), `stage` the step, `cause` the kernel
    /// error's kind; `edge` the edge at the gap by its record index, where the call's order
    /// holds it (the face beside it is the error's); `unextended` a failure found beside a gap.
    SheetNotJoined {
        /// What the construction found: a gap's kind (`CurveOffSheet`, `EndpointMismatch`,
        /// ...), a failed step's words, or the operation a kernel error came from.
        defect: &'static str,
        /// The step of the construction ("the arrangement (S3)", ...).
        stage: &'static str,
        /// The kind of the kernel error the step stopped on, where it stopped on one.
        cause: Option<solidcore::error::ErrorKind>,
        /// The edge at the gap, by its record index.
        edge: Option<usize>,
        /// Beside a gap the closedness check found: the kind of the failure that left a
        /// thicken's unmoved copy at the gap unextended. Context, not the gap's proved cause.
        unextended: Option<solidcore::error::ErrorKind>,
        /// The operation that failure came from, beside `unextended` (two failed extensions
        /// of one kind told apart). Context, as `unextended` is.
        unextended_operation: Option<&'static str>,
    },
    /// A face's surface cannot be extended past its edges as far as the faces beside it need
    /// to meet it: the kernel's `SolidError::ExtendRefused`, not an `OffsetFailure` (a
    /// B-spline's weight would not stay positive within the distance, a sphere would run past
    /// its pole, a cone past its apex, a length was not measured). `largest` is an extension
    /// the kernel found to work, where it names one; not proved the largest.
    NotExtended {
        /// Why the kernel refuses the extension.
        refusal: ExtendRefusal,
        /// An extension that works, where the kernel names one.
        largest: Option<f64>,
    },
    /// The body built fails what the input did not: what.
    Unsound {
        /// What the built body fails.
        what: Unsoundness,
    },
    /// A failure the kernel states only in words so far: a routine's own failure (its phrase
    /// causes `Failed`, `Missing`, `InvalidValue` and `Inconsistent`), or a reason this version
    /// of ops does not name yet. Transitional: each gets a variant of its own here once the
    /// kernel gives it a cause of its own.
    Phrase {
        /// The kernel's class of the failure.
        class: solidcore::error::ErrorKind,
        /// True when the failure is the kernel's fault, not a fact of the input (a consistency
        /// check of its own that did not hold): a bug to report, not a refusal.
        defect: bool,
        /// The kernel's statement of it.
        phrase: String,
    },
}

/// Which edge of a moved face's body closes to nothing first, and how much of the move it
/// takes ([`OffsetRefusal::EdgeVanishes`]), as `local_events` finds it on the input. The
/// lengths and turns are the kernel's (`FaceMotion::reach`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeCloses {
    /// The edge's index in the input body's record.
    pub edge: usize,
    /// The two faces the edge lies between, record indices.
    pub faces: [usize; 2],
    /// A point on the edge (its middle), mm.
    pub middle: [f64; 3],
    /// The fraction of the move at which it closes, as an enclosure `[lo, hi]` in `(0, 1]`.
    pub at: [f64; 2],
    /// How far the move has gone at `at[0]` and at `at[1]`, mm: a move shorter than the first
    /// keeps the edge.
    pub moved: [f64; 2],
    /// The length of the whole move's translation, mm.
    pub distance: f64,
    /// How far the move has turned at `at[0]` and at `at[1]`, radians (not signed).
    pub turned: [f64; 2],
    /// The whole move's turn, radians (not signed).
    pub angle: f64,
}

impl std::fmt::Display for EdgeCloses {
    /// "the edge through (x, y, z), between faces a and b, closes when the move reaches 15 mm of
    /// its 20 mm (a move below 14.999999 mm keeps it)", with the turn in degrees beside it for a
    /// move that turns: where it closes rounded to nearest, from the enclosure's high end, and
    /// the bound rounded down, from its low end, so the bound never reads past itself.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [x, y, z] = self.middle;
        let [a, b] = self.faces;
        let mut reaches = Vec::new();
        let mut below = Vec::new();
        if self.distance > 0.0 {
            reaches.push(format!(
                "{} mm of its {} mm",
                Length(self.moved[1]),
                Length(self.distance)
            ));
            below.push(format!("{} mm", length_down(self.moved[0])));
        }
        if self.angle > 0.0 {
            reaches.push(format!(
                "{} of its {} turn",
                degrees(self.turned[1]),
                degrees(self.angle)
            ));
            below.push(degrees_down(self.turned[0]));
        }
        write!(
            f,
            "the edge through ({}, {}, {}), between faces {a} and {b}, closes when the move \
             reaches {} (a move below {} keeps it)",
            Length(x),
            Length(y),
            Length(z),
            reaches.join(" and "),
            below.join(" and ")
        )
    }
}

impl std::fmt::Display for OffsetRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OffsetRefusal::NotCertified { distance } => {
                write!(
                    f,
                    "its offset by {distance} is neither proved regular nor proved to fold; no largest wall is certified"
                )
            }
            OffsetRefusal::Collapses { distance, radius } => write!(
                f,
                "its offset by {} collapses (a radius of curvature {})",
                Length(*distance),
                Length(*radius)
            ),
            OffsetRefusal::NarrowerThanWall { distance } => write!(
                f,
                "the face is narrower than the wall: its offset by {} closes up, and the \
                 faces beside it could not be made to meet across it",
                Length(*distance)
            ),
            OffsetRefusal::WallsMeetAcross { largest, .. } => write!(
                f,
                "the wall reaches half the width between two opposite faces of a boss; the \
                 largest wall that fits is {}",
                Length(*largest)
            ),
            OffsetRefusal::BossInsetsPart { below, .. } => write!(
                f,
                "the wall parts the insets of two bosses whose sides cross, so there is no \
                 offset where the sides meet; a wall must be thinner than {}",
                Length(*below)
            ),
            OffsetRefusal::LoopsCross { crossing } => write!(
                f,
                "its offset's loops cross in a way the offset cannot resolve: {crossing}"
            ),
            OffsetRefusal::DistanceUnresolved {
                distance,
                resolution,
            } => write!(
                f,
                "the distance {distance} is below the body's resolution {resolution}"
            ),
            OffsetRefusal::ToleranceUnresolved { tolerance } => {
                write!(f, "the tolerance {tolerance} is one no body can hold")
            }
            OffsetRefusal::SeamOpened => write!(f, "its surface opens across its seam"),
            OffsetRefusal::ExactCurveUncut => {
                write!(f, "an exact curve between extended faces could not be cut")
            }
            OffsetRefusal::FacesApart => {
                write!(
                    f,
                    "its new surface and a neighbour's meet nowhere near their edge"
                )
            }
            OffsetRefusal::PastSide { largest } => write!(
                f,
                "it would move past where the curved face beside it ends; it meets that face \
                 only while it moves less than {largest}"
            ),
            OffsetRefusal::FaceCloses { largest } => write!(
                f,
                "it closes to nothing between the faces beside it as they move; it stays open \
                 only while they move less than {largest}"
            ),
            OffsetRefusal::SectionOrderLost {
                distance,
                limit: [lo, hi],
            } => write!(
                f,
                "the requested offset magnitude of {distance} mm would close a thread land. The land \
                 first closes between {lo} mm and {hi} mm. Use a magnitude below {lo} mm \
                 in the requested direction"
            ),
            OffsetRefusal::DraftClosesWall { largest } => write!(
                f,
                "the drafted face would reach another shell of the body, closing the wall \
                 between them; the largest draft angle that keeps a wall is {largest} rad"
            ),
            OffsetRefusal::DraftConeCloses => {
                write!(f, "a drafted cone would close within the face")
            }
            OffsetRefusal::DraftNeutralPlanePastApex => {
                write!(f, "the neutral plane is at or past a drafted cone's apex")
            }
            OffsetRefusal::ReachUncertified => {
                write!(
                    f,
                    "how far its neighbours extend to meet it has no certified bound"
                )
            }
            OffsetRefusal::LoopGapOpen {
                beside,
                off,
                tolerance,
            } => {
                write!(f, "its offset no longer meets the offset of ")?;
                match beside {
                    Some(beside) => write!(f, "face {beside}")?,
                    None => write!(f, "the face beside it")?,
                }
                write!(
                    f,
                    " at their corner: a bridge across the gap is {off} off, past the \
                     tolerance {tolerance}"
                )
            }
            OffsetRefusal::LoopGapUncertified => {
                write!(
                    f,
                    "a bridge across a gap in its offset's loops is not certified within tolerance; no largest wall is certified"
                )
            }
            OffsetRefusal::SideMissesFace {
                side,
                vertex,
                clear,
            } => write!(
                f,
                "{} beside it never meets its new surface within {} of {}, where their \
                 edge ends: no extension of that face reaches it there, and the offset does \
                 not cut the face back",
                named("face", *side, "a face"),
                down_to_4_places(*clear),
                named("vertex", *vertex, "a vertex")
            ),
            OffsetRefusal::TangentGapUncertified => write!(
                f,
                "where it is tangent to an open face, an end of its offset edge lies off the edge's \
                 curve by more than tolerance"
            ),
            OffsetRefusal::FeatureOverhangsOpening { at: [x, y, z] } => write!(
                f,
                "a feature standing on the open face overhangs a round tangent to it (at ({}, {}, \
                 {})): this shell takes the hollow up to the open face under the feature, so the \
                 feature would be held only along the curve where its underside meets the round, \
                 and that is not built",
                down_to_4_places(*x),
                down_to_4_places(*y),
                down_to_4_places(*z)
            ),
            OffsetRefusal::VoidsTouch { face, at: [x, y, z] } => {
                match face {
                    Some(i) => write!(f, "the wall is exactly half the radius of the dome of face {i}")?,
                    None => write!(f, "the wall is exactly half the radius of a dome")?,
                }
                write!(
                    f,
                    ": its inset ball, kept as a void of its own above that wall, would touch the \
                     main cavity at one point ({}, {}, {}), where the two voids meet and the body \
                     is no manifold solid, so it is not built",
                    down_to_4_places(*x),
                    down_to_4_places(*y),
                    down_to_4_places(*z)
                )
            }
            OffsetRefusal::SeamIncidence { face, ends, rims } => {
                let plural = |n: usize, one: &'static str, many: &'static str| {
                    if n == 1 {
                        one
                    } else {
                        many
                    }
                };
                match face {
                    Some(i) => write!(f, "the offset of face {i}")?,
                    None => write!(f, "a face's offset")?,
                }
                write!(
                    f,
                    " loses its surface's seam, which meets the face's boundary at {ends} {} on \
                     {rims} {}: the boundary is rebuilt only where the seam meets one closed rim, \
                     an edge or a closed chain of edges, at two ends",
                    plural(*ends, "end", "ends"),
                    plural(*rims, "rim", "rims")
                )
            }
            OffsetRefusal::EdgeVanishes { closes: None } => write!(
                f,
                "an edge of its offset closes to nothing: a vertex moves onto or past the edge's other end"
            ),
            OffsetRefusal::EdgeVanishes { closes: Some(c) } => {
                write!(f, "an edge closes to nothing: {c}")
            }
            OffsetRefusal::SheetFaceVanishes { distance } => write!(
                f,
                "its offset by {} is trimmed away by its neighbours' offsets across their sharp \
                 edges, so nothing of it is left; use a smaller distance, or offset each face on \
                 its own",
                Length(*distance)
            ),
            OffsetRefusal::SheetOffsetEmpty { distance } => write!(
                f,
                "every face's offset by {} is trimmed away by its neighbours', so nothing is \
                 left; use a smaller distance",
                Length(*distance)
            ),
            OffsetRefusal::SheetNonManifold { edge } => write!(
                f,
                "{} bounds three or more of the faces, so the offsets meeting across it are \
                 not decided; pick faces that meet two to an edge, or offset each face on its own",
                named("edge", *edge, "an edge")
            ),
            OffsetRefusal::SheetClosedBesideOpen => write!(
                f,
                "it is in a closed set of the faces, offset with an open sheet apart from it; \
                 offset the closed set and the open sheet one at a time"
            ),
            OffsetRefusal::SheetNotJoined {
                defect,
                stage,
                cause,
                edge,
                unextended,
                unextended_operation,
            } => write!(
                f,
                "the joined offset could not be closed beside it{} in {stage} ({defect}{}{}), so \
                 the faces are not joined; offset each face on its own instead",
                edge.map_or_else(String::new, |e| format!(" at edge {e}")),
                cause.map_or_else(String::new, |k| format!(", {}", k.name())),
                unextended.map_or_else(String::new, |k| format!(
                    "; beside it a face's unmoved copy was not extended: {}{}",
                    k.name(),
                    unextended_operation.map_or_else(String::new, |o| format!(" in {o}"))
                ))
            ),
            OffsetRefusal::NotExtended { refusal, largest } => {
                let why = match refusal {
                    ExtendRefusal::WeightVanishes => "a weight of its B-spline would not stay positive",
                    ExtendRefusal::PastPole => "it would run past a sphere's pole",
                    ExtendRefusal::PastApex => "it would run past a cone's apex",
                    ExtendRefusal::OverATurn => "it would run over a full turn",
                    ExtendRefusal::NotExact => {
                        "its length across the side could not be measured to the kernel's stop"
                    }
                    ExtendRefusal::LengthNotMet => "the extended length is not certified",
                    _ => "the kernel refuses the extension",
                };
                write!(
                    f,
                    "a face's surface cannot be extended past its edges as far as the faces \
                     beside it need to meet it: {why}"
                )?;
                match largest {
                    Some(l) => write!(f, "; an extension of {} works", down_to_4_places(*l)),
                    None => Ok(()),
                }
            }
            OffsetRefusal::Unsound { what } => write!(f, "{what}"),
            OffsetRefusal::Phrase { phrase, .. } => f.write_str(phrase),
        }
    }
}

/// "face 3" for a record index, else `none` ("a face").
fn named(kind: &str, index: Option<usize>, none: &str) -> String {
    index.map_or_else(|| none.to_owned(), |i| format!("{kind} {i}"))
}

/// A proved distance bound for a message, cut to 4 decimal places: written to 12 places, then
/// truncated, which rounds a non-negative bound down, so the shorter claim still holds. The text
/// is the same on every platform, where the full value's last digit is not.
fn down_to_4_places(bound: f64) -> String {
    let full = format!("{bound:.12}");
    match full.find('.') {
        Some(dot) => full.get(..dot + 5).unwrap_or(&full).to_owned(),
        None => full,
    }
}

/// What a body built by an offset, a shell or a local operation fails that its input did not
/// ([`OffsetRefusal::Unsound`]), as the kernel's check names it (`Unsoundness`), an entity by
/// its record index. More reasons get names of their own, so match it with a wildcard.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Unsoundness {
    /// The check reports `failures` failure lines more than the input's; the first is test
    /// `test_index` of the reporting type `reporting_type` (`None` for a failed status).
    Check {
        /// The number of failure lines beyond the input's.
        failures: usize,
        /// The first failed report's reporting type and test index.
        first: Option<(i64, u64)>,
    },
    /// The body's pointer check failed, so its geometry was not checked.
    GeometryUnchecked,
    /// A loop's certified area leaves its orientation undecided.
    LoopOrientationUndecided,
    /// A gap in a loop cannot be closed within the tolerances its certificates allow.
    LoopGapNotClosable,
    /// The input was a manifold solid and the body is not.
    NotManifoldSolid,
    /// The body is a manifold solid whose volume is proved below 0.
    VolumeNotPositive,
    /// The body is a manifold solid whose volume's sign is not proved.
    VolumeUndecided,
    /// The tolerance of an edge or vertex grew to `tolerance`, past the `bound` its certificate
    /// allows.
    ToleranceBeyondBound {
        /// The entity of the input it comes from, by its record index: `None` where the kernel
        /// names none, where the call's order does not hold it, or for an edge or vertex of a
        /// call without an order.
        entity: Option<RecordEntity>,
        /// Its tolerance.
        tolerance: f64,
        /// The largest tolerance its certificate allows.
        bound: f64,
    },
    /// A face of the body has a parameter domain of no area (a point, or no width in u or v),
    /// on a surface of the kind `surface` names ("cylinder", "plane", ...): no record of the
    /// body is valid (solidcraft#35746).
    FaceWithoutArea {
        /// The face's surface kind, in words.
        surface: &'static str,
    },
    /// An edge of the body has an empty parameter interval: no record of the body is valid.
    EdgeWithoutInterval,
}

impl std::fmt::Display for Unsoundness {
    /// The kernel's statement of the reason, an entity by its record index.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use solidcore::error::offset::Unsoundness as K;
        let kernel = match *self {
            Unsoundness::Check { failures, first } => K::Check { failures, first },
            Unsoundness::GeometryUnchecked => K::GeometryUnchecked,
            Unsoundness::LoopOrientationUndecided => K::LoopOrientationUndecided,
            Unsoundness::LoopGapNotClosable => K::LoopGapNotClosable,
            Unsoundness::NotManifoldSolid => K::NotManifoldSolid,
            Unsoundness::VolumeNotPositive => K::VolumeNotPositive,
            Unsoundness::VolumeUndecided => K::VolumeUndecided,
            Unsoundness::FaceWithoutArea { surface } => K::FaceWithoutArea { surface },
            Unsoundness::EdgeWithoutInterval => K::EdgeWithoutInterval,
            Unsoundness::ToleranceBeyondBound {
                entity,
                tolerance,
                bound,
            } => {
                match entity {
                    Some(e) => write!(f, "the tolerance at {e} of the input")?,
                    None => f.write_str("the tolerance of an edge or vertex")?,
                }
                return write!(
                    f,
                    " grew to {tolerance:e}, past the {bound:e} its certificate allows"
                );
            }
        };
        write!(f, "{kernel}")
    }
}

/// A face, edge or vertex by its index in the caller's record [`crate::Order`] (a face of a call
/// without one: by its index among the body's faces).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordEntity {
    /// Record face `i`.
    Face(usize),
    /// Record edge `i`.
    Edge(usize),
    /// Record vertex `i`.
    Vertex(usize),
}

impl std::fmt::Display for RecordEntity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecordEntity::Face(i) => write!(f, "face {i}"),
            RecordEntity::Edge(i) => write!(f, "edge {i}"),
            RecordEntity::Vertex(i) => write!(f, "vertex {i}"),
        }
    }
}

/// Why an edge has no blend ([`Error::EdgeNotBlendable`]), as the kernel names it
/// (`NotBlendable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unblendable {
    /// Its faces meet tangentially all along it: nothing to round.
    Smooth,
    /// It is not between two faces.
    NotTwoFaces,
    /// Its faces are tangent, or folded back on each other, where the blend is set up.
    Tangent,
    /// The side to blend cannot be told.
    Ambiguous,
}

/// Why a blend has no room, as the kernel names its refusal (`NoRoomReason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomReason {
    /// The rolling ball does not fit a face it rolls on.
    BallDoesNotFit,
    /// A contact line leaves the face it rolls on.
    RailLeavesFace,
    /// The blends take the whole of a face they roll on.
    FaceConsumed,
    /// One blend's contact line runs inside the band another takes off a face they share.
    BandsOverlap,
    /// The balls fold over one another along the edge.
    BallsFold,
    /// A face curves tighter than a chamfer's offset along it.
    OffsetFolds,
    /// The blend would take all of the part between its contact lines and cut it in pieces.
    CutsThePart,
    /// The blend's section would break through a wall into the hollow behind it.
    BreaksThrough,
    /// The ball is as wide as a face it rolls on, so its centre stays put.
    OffsetCollapses,
    /// The blend's corners take the whole of its edge.
    CornersTakeWholeEdge,
    /// A blend past its faces runs off a face into the material.
    RunsIntoMaterial,
    /// A blend past its faces keeps none of its edge, no corner taking any of it: a knife
    /// edge's chamfer wider than the part takes all of it.
    OverflowKeepsNothing,
    /// A round passes over the face it ends on: that face falls away under it, so nothing
    /// ends the round there.
    EndPassesOverEndFace,
    /// No geometry was found for a corner where the rounds meet at this size (the fillet
    /// executive's "Unable to Compute Geometry"); a smaller size may build.
    CornerNotBuilt,
    /// The round's end misses the edge it should end on: a contact line runs past where its
    /// face meets the face the round ends on (an opening cut beside the round's end).
    EndOverflowsSideEdge,
}

/// What the largest size that builds a refused blend ([`Error::TooLarge`]) sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitKind {
    /// A round's radius.
    Radius,
    /// A chamfer's first distance, for equal distances or a fixed angle.
    Distance,
    /// A factor on a chamfer's two distances.
    Scale,
    /// A chord round's width.
    Chord,
    /// A bead's leg: from its joint to its toe (`solidcore_ops::bead`).
    Leg,
    /// A bead's sagitta: how far the middle of its arc stands off the chord (`solidcore_ops::bead`).
    Sagitta,
    /// The sagitta of the first half of a bead's face of two halves, at the first leg's toe
    /// (`solidcore_ops::bead::BeadFace`).
    SagittaFirstHalf,
    /// The sagitta of the second half of a bead's face of two halves, at the second leg's toe.
    SagittaSecondHalf,
}

impl RoomReason {
    /// The reason in words, as a fillet's message gives it.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            RoomReason::BallDoesNotFit => "the rolling ball does not fit a face it rolls on",
            RoomReason::RailLeavesFace => "a contact line leaves the face it rolls on",
            RoomReason::FaceConsumed => "the blends take the whole of a face they roll on",
            RoomReason::BandsOverlap => {
                "one blend runs inside the band another takes off a face they share"
            }
            RoomReason::BallsFold => "the rolling ball folds over itself along the edge",
            RoomReason::OffsetFolds => "a face curves tighter than the offset along it",
            RoomReason::CutsThePart => "the blend would cut the part in pieces",
            RoomReason::BreaksThrough => {
                "the blend would break through a wall into the hollow behind it"
            }
            RoomReason::OffsetCollapses => {
                "the ball is as wide as a face it rolls on, so its centre stays put and the round cannot end at the edge's end"
            }
            RoomReason::CornersTakeWholeEdge => "its corners take the whole of the edge",
            RoomReason::RunsIntoMaterial => "the blend runs off a face into the material",
            RoomReason::OverflowKeepsNothing => {
                "the round or chamfer runs past its faces and keeps none of its edge"
            }
            RoomReason::EndPassesOverEndFace => {
                "the round passes over the face it ends on, which falls away under it, so nothing ends the round there"
            }
            RoomReason::CornerNotBuilt => {
                "no corner where its rounds meet could be built at this size"
            }
            RoomReason::EndOverflowsSideEdge => {
                "the round runs past the edge where it should end, into an opening beside its end"
            }
        }
    }

    /// The reason in words for a blend whose size is `kind`: a chamfer (a distance or a scale)
    /// has no rolling ball, so its reasons speak of its offset instead (#12128); a round's are
    /// [`RoomReason::words`].
    #[must_use]
    pub const fn words_for(self, kind: FitKind) -> &'static str {
        if !matches!(kind, FitKind::Distance | FitKind::Scale) {
            return self.words();
        }
        match self {
            RoomReason::BallDoesNotFit => "the chamfer's offset does not fit a face it runs along",
            RoomReason::RailLeavesFace => "the chamfer's contact line leaves the face it runs along",
            RoomReason::FaceConsumed => "the chamfers take the whole of a face they run along",
            RoomReason::BallsFold => "the chamfer's offsets fold over each other along the edge",
            RoomReason::OffsetCollapses => {
                "the offset is as wide as a face it runs along, so the chamfer cannot end at the edge's end"
            }
            other => other.words(),
        }
    }
}

impl FitKind {
    /// The size's name, as a fillet's message names it ("the largest radius that fits").
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            FitKind::Radius => "radius",
            FitKind::Distance => "distance",
            FitKind::Scale => "scale",
            FitKind::Chord => "chord width",
            FitKind::Leg => "leg",
            FitKind::Sagitta => "sagitta",
            FitKind::SagittaFirstHalf => "first half's sagitta",
            FitKind::SagittaSecondHalf => "second half's sagitta",
        }
    }

    /// What the size measures, as a remedy's [`Fit`] names it.
    #[must_use]
    pub const fn measure(self) -> FitMeasure {
        match self {
            FitKind::Radius => FitMeasure::Radius,
            FitKind::Distance => FitMeasure::Distance,
            FitKind::Scale => FitMeasure::Scale,
            FitKind::Chord => FitMeasure::Chord,
            FitKind::Leg => FitMeasure::Leg,
            FitKind::Sagitta => FitMeasure::Sagitta,
            FitKind::SagittaFirstHalf => FitMeasure::SagittaFirstHalf,
            FitKind::SagittaSecondHalf => FitMeasure::SagittaSecondHalf,
        }
    }
}

impl std::fmt::Display for Error {
    #[allow(deprecated)] // the status variant displays as before
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Status(INVALID_INPUT) => {
                write!(f, "solidcore rejected the input (SM_ERR_INVALID_INPUT)")
            }
            Error::Status(s) => write!(f, "solidcore failed (status {s})"),
            Error::Dome(refusal) => write!(f, "{refusal}"),
            Error::Datum(refusal) => write!(f, "{refusal}"),
            Error::Develop(refusal) => write!(f, "{refusal}"),
            Error::Refused { operation, reason } => write!(f, "{operation}: {reason}"),
            Error::MeshReductionTriangleUncertain { triangle, vertices } => write!(
                f,
                "mesh.reduce: numerically uncertain triangle at input index {triangle} (zero-based), vertices {vertices:?}"
            ),
            Error::MeshReductionBoundarySeal { triangle, vertices } => write!(
                f,
                "mesh.reduce: removing zero-area triangles would expose a boundary edge at input index {triangle} (zero-based), vertices {vertices:?}"
            ),
            Error::Argument => write!(f, "invalid argument"),
            Error::Empty => write!(f, "the result is empty"),
            Error::EmptyRefuted { at: [x, y, z] } => write!(
                f,
                "the result is empty, but the operand's vertex ({x}, {y}, {z}) lies where it must have material: an intersection was missed"
            ),
            Error::UnionLostMaterial { at: [x, y, z] } => write!(
                f,
                "the union lost material: the operand's point ({x}, {y}, {z}) lies outside the result, though a union holds all of both operands: an intersection was missed"
            ),
            Error::ToolMissed { at: [x, y, z] } => write!(
                f,
                "the result is the first body unchanged, but the second body's vertex ({x}, {y}, {z}) lies inside it: an intersection was missed"
            ),
            Error::NotSolid => write!(f, "the result is not a closed solid"),
            Error::NotSolidBecause(test) => {
                write!(f, "the body is not a closed solid facing out: {test}")
            }
            Error::NoRoom => write!(f, "no room"),
            &Error::WallLeavesNoRoom {
                wall,
                needs,
                deepest,
                unproved,
            } => {
                write!(
                    f,
                    "the room test could not certify a cavity: a wall of {} needs a point more than {} in from the faces it is offset from",
                    Length(wall),
                    Length(needs)
                )?;
                match deepest {
                    Some(d) if unproved => write!(
                        f,
                        "; a point {} in was found, but its distance was not proved",
                        Length(d)
                    ),
                    Some(d) => write!(f, "; the deepest point the search found is {} in", Length(d)),
                    None => write!(f, "; the search reached no point inside"),
                }
            }
            Error::RailPastTolerance {
                asked,
                reached,
                wires,
            } => write!(
                f,
                "the loft's guided edges were asked within {asked} of their rails; at {wires} wires the bound proved is {reached}"
            ),
            Error::OffsetPastTolerance { tolerance, worst } => write!(
                f,
                "the offset strays up to {worst} from the distance asked, past the tolerance {tolerance}"
            ),
            Error::WallsTouch => write!(f, "the offset's walls meet"),
            Error::DefinitionNotCertified { face, eps } => {
                write!(f, "the definition of face {face} does not certify its net within {eps}")
            }
            Error::TooLarge {
                size,
                kind,
                builds: true,
                ..
            } => match kind {
                FitKind::SagittaFirstHalf | FitKind::SagittaSecondHalf => {
                    write!(f, "too large: it builds at a {} of {size}", kind.word())
                }
                _ => write!(f, "too large: it builds at a {kind:?} of {size}"),
            },
            // a half's sagitta in words, naming the half; the other kinds as they always read
            Error::TooLarge { size, kind, .. } if *size > 0.0 => match kind {
                FitKind::SagittaFirstHalf | FitKind::SagittaSecondHalf => {
                    write!(f, "too large: the largest {} that fits is {size}", kind.word())
                }
                _ => write!(f, "too large: the largest {kind:?} that fits is {size}"),
            },
            // a half with no size named still names the half
            Error::TooLarge {
                kind: kind @ (FitKind::SagittaFirstHalf | FitKind::SagittaSecondHalf),
                ..
            } => write!(f, "too large: the {}", kind.word()),
            Error::TooLarge { .. } => write!(f, "too large"),
            Error::BlendNotCertified { halvings, stations } => write!(
                f,
                "the blend could not be certified within its tolerance in the work allowed ({halvings} spans halved, {stations} stations)"
            ),
            Error::WallFolds { largest, .. } => write!(f, "the wall folds (largest {largest:?})"),
            Error::CornerUnsupported { why, at } => {
                write!(f, "a blend corner of this kind is not supported yet")?;
                if let Some([x, y, z]) = at {
                    write!(f, " at ({x:.3}, {y:.3}, {z:.3})")?;
                }
                if let Some(why) = why {
                    write!(f, ": {why}")?;
                }
                Ok(())
            }
            Error::FaceClosesToPoint { at, walls_gap } => {
                if let Some(gap) = walls_gap {
                    write!(f, "the walls on either side of a face beside the blend's edge touch only along a line")?;
                    if let Some([x, y, z]) = at {
                        write!(f, " through ({x:.3}, {y:.3}, {z:.3})")?;
                    }
                    return write!(
                        f,
                        ", so that face narrows to a point there (it is at most {} wide beside the edge) and no blend of any size fits there; \
                         make the walls overlap there, or move them apart by more than twice the blend's size",
                        Length(*gap)
                    );
                }
                write!(f, "a face beside the blend's edge narrows to a point")?;
                if let Some([x, y, z]) = at {
                    write!(f, " at ({x:.3}, {y:.3}, {z:.3})")?;
                }
                write!(f, ", where the edge touches another edge of that face tangentially, so no blend of any size fits there")
            }
            Error::StripEdgeLeftSharp { at } => {
                write!(f, "the edge")?;
                if let Some([x, y, z]) = at {
                    write!(f, " at ({x:.3}, {y:.3}, {z:.3})")?;
                }
                write!(f, " cannot be rounded together with the edge across the narrow face beside it: the other round would leave it sharp; leave this edge out, or use a smaller radius")
            }
            Error::ChamferUnderBoss { at } => {
                write!(f, "the chamfer would take away all the material under the boss")?;
                if let Some([x, y, z]) = at {
                    write!(f, " at ({x:.3}, {y:.3}, {z:.3})")?;
                }
                write!(f, "; use a smaller distance, or add the boss after the chamfer")
            }
            Error::TurnRefused { why, at, .. } => {
                write!(f, "the swept corner is not built")?;
                if let Some([x, y, z]) = at {
                    write!(f, " at ({x:.3}, {y:.3}, {z:.3})")?;
                }
                write!(f, ": {why}")
            }
            Error::CornerRefused { corner } => write!(f, "corner {corner} is not set back"),
            Error::RoundsCross { at, fit } => write!(
                f,
                "the rounds leave a face whose boundary crosses itself at {at:?} (largest {fit:?})"
            ),
            Error::TaperEndUnsupported { vertex, lean } => write!(
                f,
                "the band's room is not known at vertex {vertex} (its side leans {lean:?})"
            ),
            Error::FacesCloseAtBothEnds => {
                write!(f, "the faces close to a point at both ends of the edge")
            }
            Error::RoomRunsOut { at, largest } => write!(
                f,
                "the room runs out at {at} along the edge (largest radius there {largest})"
            ),
            Error::NoEffect => write!(f, "the operation did nothing"),
            Error::CurveDoesNotCut => write!(f, "the curves do not divide the face into regions"),
            Error::NotExact => write!(f, "not exact in the input's geometry"),
            Error::ToolStopsShort => write!(
                f,
                "the tool ends inside the face it runs into, so it cuts nothing off"
            ),
            Error::BlendsNotFollowed { exact: true, why } => write!(
                f,
                "the blends on the moved faces need a continuation that cannot be made exactly: {why}"
            ),
            Error::BlendsNotFollowed { exact: false, why } => write!(
                f,
                "the blends on the moved faces cannot be taken off and put back: {why}"
            ),
            Error::DraftCutsThrough {
                at: [x, y, z],
                depth,
            } => write!(
                f,
                "a drafted face would cut through the face at ({x:.3}, {y:.3}, {z:.3}), which reaches {depth:.3} past it and meets no edge of it"
            ),
            Error::Profile(r) => write!(f, "planar profile refused: {r}"),
            Error::Declined { words, .. } => f.write_str(words),
            Error::Degenerate => write!(f, "degenerate geometry where a value is needed"),
            Error::UnsureRegion { region } => {
                write!(f, "unsure whether region {region} is material")
            }
            Error::DraftCornerRefused { why, at } => {
                write!(f, "the draft corner at {at:?} is refused: {why:?}")
            }
            Error::PathUndecided { piece, check } => write!(
                f,
                "the sweep path is undecided at piece {piece} ({check:?})"
            ),
            Error::PathGap { join } => write!(
                f,
                "the sweep path's pieces {join} and {} do not meet",
                join.saturating_add(1)
            ),
            Error::SectionPastCorner {
                piece,
                reach,
                radius,
            } => write!(
                f,
                "the sweep's section reaches {reach} in from the path, past the centre of its arc {piece} of radius {radius}"
            ),
            Error::BoundaryGap { join, gap } => write!(
                f,
                "the boundary curves {join} and {} do not meet: {gap} apart",
                join.saturating_add(1)
            ),
            Error::NoCrossing { u, v, count } => write!(
                f,
                "the network's u-curve {u} and v-curve {v} cross {count} times, not once"
            ),
            Error::NetworkGap { u, v, gap } => write!(
                f,
                "the network's u-curve {u} and v-curve {v} are up to {gap} apart where they cross"
            ),
            Error::Boundary(r) => write!(f, "the boundary surface is refused: {r:?}"),
            Error::BoundarySource { curve, problem } => write!(
                f,
                "a curve of the boundary surface cannot be made: {curve:?}: {problem:?}"
            ),
            Error::PastTolerance { bound } => {
                write!(f, "the change would move the curve by up to {bound}")
            }
            Error::TooFar { largest, why } => {
                write!(f, "too far to extend ({why:?}, largest {largest:?})")
            }
            Error::Exception => write!(f, "solidcore raised an internal exception"),
            Error::Invariant {
                class,
                defect,
                operation,
                reason,
            } => {
                let defect = if *defect { ", a defect to report" } else { "" };
                write!(
                    f,
                    "solidcore broke its own invariant in {operation} ({class}{defect}): {reason}"
                )
            }
            Error::ContactUndecided {
                other,
                lower,
                upper,
            } => write!(
                f,
                "contact with body {other} is undecided: the boundary distance is in [{lower}, {upper}]"
            ),
            Error::BandFeatureLost { kind, at: [x, y, z] } => {
                let what = match kind {
                    crate::blend::BandFeatureKind::Hole => "hole",
                    crate::blend::BandFeatureKind::Boss => "boss",
                };
                write!(
                    f,
                    "the round would remove the {what} inside its band at ({x}, {y}, {z}), which it cannot keep yet: round it smaller, or make the {what} after the round"
                )
            }
            Error::Cancelled => write!(f, "cancelled"),
            Error::OutOfFuel { op, spent, limit } => write!(
                f,
                "{op}: gave up: spent {spent} of the {limit} work units it was given"
            ),
            Error::Reentered => write!(
                f,
                "solidcore-ops was called from inside a call or the failure callback"
            ),
            Error::ChangedMeanwhile => write!(
                f,
                "the body was changed by another call while this one was built: nothing was changed"
            ),
            Error::Mesh(why) => write!(f, "mesh conversion: {why}"),
            // one message for both: which a cut reaches first can differ by platform
            Error::LoopLeftOpen(open) => {
                f.write_str(solidcore::error::boolean::BooleanFailure::LOOP_LEFT_OPEN)?;
                if open.edge_left_out() {
                    write!(f, "; {}", OpenLoop::EDGE_LEFT_OUT)?;
                }
                Ok(())
            }
            Error::OperandSelfIntersects {
                face_a,
                face_b,
                in_other,
                at: [x, y, z],
            } => write!(
                f,
                "an operand self-intersects: faces {face_a} and {face_b} of {} cross at ({x:.4}, {y:.4}, {z:.4})",
                if *in_other {
                    "the second operand"
                } else {
                    "the first operand"
                },
            ),
            Error::ResultBoundsNoMaterial => f.write_str(
                solidcore::error::boolean::BooleanFailure::RESULT_BOUNDS_NO_MATERIAL,
            ),
            // the status stays in the words: it is what the bare status said before
            Error::NoSectorForNewEdgeuse => write!(
                f,
                "solidcore failed (status {FAILED}): building the result's faces, no radial \
                 sector of an edge takes a new face's edge use"
            ),
            Error::NotOneFoot { found } => write!(
                f,
                "a classification found {found} nearest points on the face's surface, where one is needed"
            ),
            Error::AxisNormalToProfile => f.write_str(
                "the revolution axis is square to the profile's plane, so the turn keeps \
                 the profile in that plane and encloses no volume",
            ),
            Error::SectionLayersDiffer { first, this } => write!(
                f,
                "the sections have different numbers of loops: {first} in the first, {this} in this one"
            ),
            Error::Record(w) => write!(f, "record: {w}"),
            Error::Internal(e) => write!(f, "solidcore failed internally in {e}"),
            Error::Unsupported(what) | Error::Unported(what) => {
                write!(f, "not supported yet: {what}")
            }
            Error::SectionOpen { at: [x, y, z], .. } => write!(
                f,
                "not supported yet: {} near ({x:.2}, {y:.2}, {z:.2})",
                solidcore::error::OPEN_SECTION
            ),
            Error::EdgeNotBlendable { edge, reason } => {
                write!(f, "edge {edge} has no blend ({reason:?})")
            }
            Error::ContinuesInto {
                edge,
                continues_into,
            } => write!(
                f,
                "the blend of edge {edge} cannot end where it runs on into edge {continues_into}"
            ),
            Error::LawCornerWhereItCloses { edge, cause } => write!(
                f,
                "the variable round of closed edge {edge} did not build; its radius law changes \
                 slope where the closed edge meets itself, which this blend cannot build except \
                 when the two ends nearly coincide; give the law the same slope at both ends \
                 (the round's failure: {cause})"
            ),
            Error::RoundTooSmall { edge, smallest, .. } => write!(
                f,
                "the round of edge {edge} is too small to change the part: the smallest is {smallest}"
            ),
            Error::SeamMismatch { edge, why } => write!(
                f,
                "edge {edge} is not one curve on its two faces, so its points cannot move together: {why}"
            ),
            Error::EdgeLeftBehind { edge } => write!(
                f,
                "edge {edge} cannot follow its moved end: it is not a line between planar faces"
            ),
            Error::SetbackTooShort {
                vertex: Some(vertex),
                least,
                ..
            } => {
                write!(f, "the setback at vertex {vertex} is shorter than {least}")
            }
            Error::SetbackTooShort {
                vertex: None,
                least,
                ..
            } => write!(f, "the setback at a corner is shorter than {least}"),
            Error::SetbackTooLong { vertex, largest } => {
                write!(f, "the setback at vertex {vertex} does not fit: below {largest} fits")
            }
            Error::ChamferAngleTooLarge {
                angle, largest, ..
            } => write!(
                f,
                "the chamfer angle {} runs past the other face: below {} fits",
                degrees(*angle),
                degrees_down(*largest)
            ),
            Error::OffsetRefused { face, why } => match face {
                Some(face) => write!(f, "the offset is refused at face {face}: {why}"),
                None => write!(f, "the offset is refused: {why}"),
            },
            Error::BlendFailed { status, phrase, .. } => {
                write!(f, "the blend failed (status {status}): {phrase}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// A length in an error's words: six decimals (a tenth of the kernel's tolerance), trailing
/// zeros dropped, so `12.5 - 4e-5` reads `12.49996`, not `12.499960000000001`.
struct Length(f64);

impl std::fmt::Display for Length {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = format!("{:.6}", self.0);
        let s = if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.')
        } else {
            &s
        };
        f.write_str(s)
    }
}

/// A limit in mm (not negative) as [`Length`] words it, but rounded down to six decimals, so it
/// never reads past the value it stands for. The cut is made on the value's exact decimal
/// expansion (1074 places hold every `f64` exactly), so no rounding can carry into the last
/// place kept, and no arithmetic is done on the value. A negative or non-finite value is worded
/// as [`Length`] words it.
fn length_down(mm: f64) -> String {
    if !(mm.is_finite() && mm >= 0.0) {
        return Length(mm).to_string();
    }
    let exact = format!("{mm:.1074}");
    let (whole, places) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let kept: String = places.chars().take(6).collect();
    let kept = kept.trim_end_matches('0');
    if kept.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{kept}")
    }
}

/// Whether two lengths read alike to six decimals ([`Length`]): 4.9999999 and 5 do ("5").
pub(crate) fn reads_alike(a: f64, b: f64) -> bool {
    Length(a).to_string() == Length(b).to_string()
}

/// An operation's result.
pub type Result<T> = std::result::Result<T, Error>;

/// A kernel error as the operation's, by its type: input it refuses in its words
/// ([`Error::Refused`]), a kernel status where it stands for one (not converged, the kernel's
/// other failures), a refusal of what the kernel does
/// not support or has not ported, a cancellation, a broken invariant of the kernel's
/// ([`Error::Invariant`]), or a call made before the preparation it needs.
///
/// Noted for the call running on this thread ([`crate::session::noted`]), so a refusal of it
/// keeps the kernel's [`FailureCode`].
#[must_use]
pub fn status(e: SolidError) -> Error {
    let (kind, operation, class) = (e.kind(), e.operation(), e.class());
    crate::session::noted_as(kind.code(), operation, class, typed(e))
}

/// Where the section `e` refuses stays open: `Some` only for
/// the kernel's `IntersectFailure::SectionNotClosed` sited at a point.
fn open_section_at(e: &SolidError) -> Option<[f64; 3]> {
    let f = e.failure()?;
    match f.reason {
        solidcore::error::Reason::Intersect(
            solidcore::error::intersect::IntersectFailure::SectionNotClosed,
        ) => f.site.at.map(|p| [p.x, p.y, p.z]),
        _ => None,
    }
}

/// [`status`]'s typing of the kernel error `e`.
#[allow(deprecated)] // a kernel failure ops has no type for passes on as its status
fn typed(e: SolidError) -> Error {
    use solidcore::error::boolean::BooleanFailure;
    use solidcore::error::intersect::IntersectFailure;
    use solidcore::error::mass::MassFailure;
    use solidcore::error::nurbs::{BSplineFailure, NurbsFailure};
    use solidcore::error::primitive::PrimitiveFailure;
    use solidcore::error::topology::TopologyFailure;
    use solidcore::error::{SM_ERR, SM_ERR_NOT_CONVERGING};
    if let Some(d) = e.datum_failure() {
        use crate::datum::DatumRefusalExt as _;
        return Error::Datum(crate::datum::DatumRefusal::of_kernel(d));
    }
    // a plate section left open, with the point where it stays open (#25109)
    if let Some(at) = open_section_at(&e) {
        return Error::SectionOpen { at, joint: None };
    }
    if let Some(d) = e.develop_failure() {
        return Error::Develop(crate::develop::DevelopRefusal {
            face: None,
            why: *d,
        });
    }
    match e {
        SolidError::InvalidInput { operation, reason } => Error::Refused { operation, reason },
        SolidError::MeshReductionTriangleUncertain { triangle, vertices } => {
            Error::MeshReductionTriangleUncertain { triangle, vertices }
        }
        SolidError::MeshReductionBoundarySeal { triangle, vertices } => {
            Error::MeshReductionBoundarySeal { triangle, vertices }
        }
        e @ SolidError::MeshTopology { .. } => Error::Mesh(e.to_string().into()),
        SolidError::NotConverged { .. } => Error::Status(SM_ERR_NOT_CONVERGING),
        SolidError::NotFound { .. } => Error::Status(SM_ERR),
        SolidError::Degenerate { .. } => Error::Degenerate,
        SolidError::UnsureRegion { region, .. } => Error::UnsureRegion {
            region: region.index(),
        },
        SolidError::Unsupported { reason, .. } => Error::Unsupported(reason),
        SolidError::Unported { upstream, .. } => Error::Unported(upstream),
        SolidError::Cancelled { .. } => Error::Cancelled,
        SolidError::OutOfFuel {
            operation,
            spent,
            limit,
        } => Error::OutOfFuel {
            op: operation,
            spent,
            limit,
        },
        e @ SolidError::PortInvariant { operation, reason } => Error::Invariant {
            class: e.kind(),
            defect: true,
            operation,
            reason,
        },
        SolidError::PreparationRequired { .. } => Error::Exception,
        // Duplicate cleanup's uncertified orientation must retain its actual reason.
        // Other mass-property failures keep their existing mapping below.
        e if matches!(e.mass_failure(), Some(MassFailure::MeshVolumeSignUncertain)) => {
            Error::Refused {
                operation: e.operation(),
                reason: MassFailure::MESH_VOLUME_SIGN_UNCERTAIN_REASON,
            }
        }
        // a Boolean of two solids that kept faces bounding no material (#31708)
        e if matches!(
            e.boolean_failure(),
            Some(BooleanFailure::ResultBoundsNoMaterial)
        ) =>
        {
            Error::ResultBoundsNoMaterial
        }
        // face building that finds no radial sector of an edge for a new face's edge use, by its
        // name: a generic failure still, which the callers that retry a bare status retry
        e if matches!(
            e.topology_failure(),
            Some(TopologyFailure::NoSectorForNewEdgeuse)
        ) =>
        {
            Error::NoSectorForNewEdgeuse
        }
        // a Boolean whose result face's loops touch within the tolerance (#33627)
        e if matches!(e.boolean_failure(), Some(BooleanFailure::FaceLoopsTouch)) => {
            Error::Refused {
                operation: e.operation(),
                reason: BooleanFailure::FACE_LOOPS_TOUCH,
            }
        }
        // a Boolean along an edge of a screw-swept wall longer than half a turn, which the merge
        // was measured to classify wrong (`screw_edge_run`)
        e if matches!(
            e.boolean_failure(),
            Some(BooleanFailure::ScrewWallEdgeRun { .. })
        ) =>
        {
            Error::Refused {
                operation: e.operation(),
                reason: BooleanFailure::SCREW_WALL_EDGE_RUN,
            }
        }
        // an operand self-intersects: two non-adjacent faces cross transversely
        e if matches!(
            e.boolean_failure(),
            Some(BooleanFailure::OperandSelfIntersects { .. })
        ) =>
        {
            match e.boolean_failure() {
                Some(&BooleanFailure::OperandSelfIntersects {
                    face_a,
                    face_b,
                    in_other,
                    at,
                }) => Error::OperandSelfIntersects {
                    face_a: face_a.index() as usize,
                    face_b: face_b.index() as usize,
                    in_other,
                    at: [at.x, at.y, at.z],
                },
                _ => Error::Status(e.sm_status().unwrap_or(SM_ERR)),
            }
        }
        // a Boolean whose intersection loop is left open across the cut, by its type
        e if matches!(
            e.boolean_failure(),
            Some(
                BooleanFailure::EdgeMergeOverreaches { .. }
                    | BooleanFailure::LoopLeftOpenAcrossCut { .. }
            )
        ) =>
        {
            // an edge of the intersection left out before the refusal (#35699)
            let edge_left_out = std::iter::successors(Some(&e), |e| e.cause()).any(|c| {
                matches!(
                    c.boolean_failure(),
                    Some(BooleanFailure::IntersectionEdgeLeftOut)
                )
            });
            match e.boolean_failure() {
                Some(&BooleanFailure::EdgeMergeOverreaches { needed, limit }) => {
                    Error::LoopLeftOpen(OpenLoop::EdgeOverreaches {
                        needed,
                        limit,
                        edge_left_out,
                    })
                }
                Some(&BooleanFailure::LoopLeftOpenAcrossCut {
                    face,
                    edge,
                    in_other,
                    ..
                }) => Error::LoopLeftOpen(OpenLoop::SectorsDisagree {
                    face: face.index(),
                    edge: edge.index(),
                    in_other,
                    edge_left_out,
                }),
                _ => Error::Status(e.sm_status().unwrap_or(SM_ERR)),
            }
        }
        // compute_point_parameters' ambiguous point solve, by its type: the status stays `SM_ERR`
        // (the table in `error/intersect.rs`), the count travels with it
        e if matches!(
            e.intersect_failure(),
            Some(IntersectFailure::NotOneFoot { .. })
        ) =>
        {
            let Some(IntersectFailure::NotOneFoot { found }) = e.intersect_failure() else {
                unreachable!("matched above")
            };
            Error::NotOneFoot { found: *found }
        }
        // The surface builder wraps the sweep routine's refusal. Only this cause
        // identifies a degree-one path the routine cannot follow (#31048).
        e if matches!(
            e.nurbs_failure(),
            Some(NurbsFailure::BSpline(BSplineFailure::RoutineFailed))
        ) && matches!(
            e.cause().and_then(SolidError::nurbs_failure),
            Some(NurbsFailure::BentLinearTrajectory)
        ) =>
        {
            Error::Refused {
                operation: e.operation(),
                reason: NurbsFailure::BENT_LINEAR_TRAJECTORY_REASON,
            }
        }
        // a turn about an axis square to the profile, and a loft between sections with different
        // numbers of loops: the kernel names them, so they are not a bare status (#31048)
        e if matches!(
            e.primitive_failure(),
            Some(
                PrimitiveFailure::AxisNormalToProfile
                    | PrimitiveFailure::SectionLayersDiffer { .. }
            )
        ) =>
        {
            match e.primitive_failure() {
                Some(&PrimitiveFailure::SectionLayersDiffer { first, this }) => {
                    Error::SectionLayersDiffer { first, this }
                }
                _ => Error::AxisNormalToProfile,
            }
        }
        e if matches!(
            e.primitive_failure(),
            Some(
                PrimitiveFailure::PointNotFinite
                    | PrimitiveFailure::WireCurveEndpointNotFinite
                    | PrimitiveFailure::WireCurveLengthNotProved
                    | PrimitiveFailure::WireCurveTooShort
                    | PrimitiveFailure::WireHasNoCurves
                    | PrimitiveFailure::WireNotConnected
            )
        ) =>
        {
            let reason = match e.primitive_failure() {
                Some(PrimitiveFailure::PointNotFinite) => "point coordinate is not finite",
                Some(PrimitiveFailure::WireCurveEndpointNotFinite) => {
                    "wire curve endpoint is not finite"
                }
                Some(PrimitiveFailure::WireCurveLengthNotProved) => {
                    "wire curve length could not be proved greater than tolerance"
                }
                Some(PrimitiveFailure::WireCurveTooShort) => "wire curve is shorter than tolerance",
                Some(PrimitiveFailure::WireHasNoCurves) => "a wire requires at least one curve",
                _ => "wire curves do not form a connected chain",
            };
            Error::Refused {
                operation: e.operation(),
                reason,
            }
        }
        // the kernel's statuses (Upstream, Failed, the refusals the families map further), and any
        // kind the kernel adds by the status it stands for
        e => match e.blend_failure() {
            // a blend certificate that ran out of its work budget: a refusal of its own
            Some(&BlendFailure::NotCertified { halvings, stations }) => {
                Error::BlendNotCertified { halvings, stations }
            }
            _ => Error::Status(e.sm_status().unwrap_or(SM_ERR)),
        },
    }
}

/// True when the kernel error `e` means the call gave no answer on its input, so a caller
/// that skips an entity when a call fails may skip it (`session::answer`, and a client's calls
/// that skip an entity when the call fails): `e` is an operation failure
/// ([`SolidError::is_operation_failure`]: a typed failure, a status not typed yet or a
/// refused blend), and nothing in its cause chain ([`SolidError::cause`]) is a solidcore-side
/// failure ([`SolidError::is_port_failure`]), a stop the caller asked for
/// ([`SolidError::is_cancelled`]: cancelled or out of fuel) or a blend certificate that spent
/// its work budget ([`SolidError::is_not_certified`]). Those say a call was unported, the
/// caller stopped it or the work was given up, not what the operation answers on its input, so
/// the caller's call fails with them.
///
/// It decides on the error's variants and kinds, not on its status number (RFC 0024 §7.3,
/// step A; an `Upstream`'s kind comes from its code, but no status maps to a port-failure
/// kind), and answers as `is_status_answer()` with no certificate past its budget in the chain
/// did.
#[must_use]
pub fn is_no_answer(e: &SolidError) -> bool {
    e.is_operation_failure()
        && !e.is_port_failure()
        && !std::iter::successors(Some(e), |e| e.cause())
            .any(|c| c.is_cancelled() || c.is_not_certified())
}

/// The status a caller whose own error still has a status variant passes on for the kernel
/// error `e`, or `None` when it types `e` itself. This is the mapping SolidCraft's
/// `smlib::core::blend::status` does with the kernel error in hand, so the caller reads it here
/// instead of naming `SolidError::Upstream`, `sm_status` and `is_status_answer` (RFC 0024 §7.2
/// item 3, §7.3 item 4):
///
/// - an [`SolidError::Upstream`]: its code;
/// - a failure of a family that replaced a status its routine returned (a B-spline method's;
///   an intersection, primitive, mass-property, healing, geometry-utility, query, topology or
///   surface routine's; a sweep, curve or offset routine's that replaced one): its status;
/// - a failure of the Boolean engine (a `boolean::` stage) that is a status answer
///   ([`SolidError::is_status_answer`]): its status. A stage that failed because a call is not
///   ported, or because it was cancelled, is not one.
///
/// A blend failure that [`crate::blend::failure`] types gives `None`, because the caller takes
/// that first. This function goes when the status variant goes (RFC 0024 §7.4).
#[must_use]
pub fn passed_status(e: &SolidError) -> Option<i32> {
    use solidcore::error::{
        curve::CurveFailure, nurbs::NurbsFailure, offset::OffsetFailure, sweep::SweepFailure,
        SM_ERR,
    };
    if crate::blend::failure(e).is_some() {
        return None;
    }
    if let SolidError::Upstream { code, .. } = e {
        return Some(*code);
    }
    let stands_for_status = matches!(e.nurbs_failure(), Some(NurbsFailure::BSpline(_)))
        || e.intersect_failure().is_some()
        || e.primitive_failure().is_some()
        || e.mass_failure().is_some()
        || e.heal_failure().is_some()
        || e.geom_failure().is_some()
        || e.sweep_failure()
            .is_some_and(SweepFailure::replaces_upstream_status)
        || e.query_failure().is_some()
        || e.topology_failure().is_some()
        || e.curve_failure()
            .is_some_and(CurveFailure::replaces_upstream_status)
        || e.surface_failure().is_some()
        || e.offset_failure()
            .is_some_and(OffsetFailure::replaces_upstream_status);
    if stands_for_status {
        return Some(e.sm_status().unwrap_or(SM_ERR));
    }
    let boolean = matches!(e, SolidError::Failed(f) if f.operation.starts_with("boolean::"));
    if boolean && e.is_status_answer() {
        return e.sm_status();
    }
    None
}

/// True where the kernel error `e` is a profile across its axis: the kernel's
/// `PrimitiveFailure::AxisInsideFace`, or an upstream status 1025 (`SM_ERR_AXIS_INSIDE_FACE`).
/// It answers as [`Error::is_axis_inside_face`] does on [`status`]`(e)`, for a caller that maps
/// the kernel error itself (SolidCraft's `smlib::core::blend::status`), so it can tell the case
/// without naming `SolidError::Upstream` or the status (RFC 0024 §7.2 item 2, §7.3 items 2
/// and 4).
#[must_use]
pub fn is_axis_inside_face(e: &SolidError) -> bool {
    use solidcore::error::{primitive::PrimitiveFailure, SM_ERR_AXIS_INSIDE_FACE};
    matches!(
        e.primitive_failure(),
        Some(PrimitiveFailure::AxisInsideFace)
    ) || matches!(
        e,
        SolidError::Upstream {
            code: SM_ERR_AXIS_INSIDE_FACE,
            ..
        }
    )
}

/// The kernel-to-ops typing of the two primitive refusals ops names (#31048).
#[cfg(test)]
#[path = "error__named_primitive_refusal_tests.rs"]
mod named_primitive_refusal_tests;

/// The kernel-to-ops typing of `compute_point_parameters`' ambiguous point solve: the typed
/// refusal carries its count and keeps its status; the `union_all` retry in SolidCraft fires on
/// it and on nothing else.
#[cfg(test)]
#[path = "error__not_one_foot_tests.rs"]
mod not_one_foot_tests;

/// tangency-labs/solidcraft#31451: which lengths read alike once written to six decimals.
#[cfg(test)]
#[path = "error__length_tests.rs"]
mod length_tests;

/// solidcraft#27213: a shell's no-room refusal reads its lengths to six decimals, once, and
/// says which of its three answers the search gave; its name stays `NoRoom`.
#[cfg(test)]
#[path = "error__wall_room_tests.rs"]
mod wall_room_tests;

#[cfg(test)]
#[path = "error__datum_tests.rs"]
mod datum_tests;

/// [`is_no_answer`] and [`Error::is_generic_kernel_failure`] name variants, never a status
/// number (RFC 0024 §7.2, §7.3 step A). [`Error::is_axis_inside_face`] stands in for one
/// status number, 1025, until the status leaves the error (§7.4).
#[cfg(test)]
#[path = "error__no_answer_tests.rs"]
mod no_answer_tests;

/// [`Error::remedy`]: every variant's remedy, as its doc comment says what a caller can do about
/// it (RFC 0024 §13).
#[cfg(test)]
#[path = "error__remedy_tests.rs"]
mod remedy_tests;

/// An angle given in radians, as degrees to two decimals: `90°`, not `1.5707963267948966 rad`.
#[allow(
    clippy::float_arithmetic,
    reason = "message text: a unit conversion, not geometry (as `sweep::degrees`, ruled in #3145)"
)]
fn degrees(radians: f64) -> String {
    format!(
        "{}°",
        (radians * 180.0 / std::f64::consts::PI * 100.0).round() / 100.0
    )
}

/// A limit in radians, as degrees rounded down to two decimals: the limit says what fits, so a
/// value just under it (89.996°) must not read as one that does not (90°). A sliver of float
/// noise is allowed, so an exact 90° still reads `90°`.
#[allow(
    clippy::float_arithmetic,
    reason = "message text: a unit conversion, not geometry (as `sweep::degrees`, ruled in #3145)"
)]
fn degrees_down(radians: f64) -> String {
    format!(
        "{}°",
        ((radians * 180.0 / std::f64::consts::PI + 1e-9) * 100.0).floor() / 100.0
    )
}

#[cfg(test)]
#[path = "error__chamfer_angle_message_tests.rs"]
mod chamfer_angle_message_tests;

/// #35699: a Boolean refusal whose chain ends in an edge of the intersection the Boolean left
/// out keeps ops' type and status (so the retries that read them run as before), and an open
/// loop says where it was left open.
#[cfg(test)]
#[path = "error__left_out_edge_tests.rs"]
mod left_out_edge_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
