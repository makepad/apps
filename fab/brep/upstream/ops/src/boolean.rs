//! Booleans: two bodies' union, difference or intersection (`SmApiBoolean`), a list's union
//! level by level, the boolean of planar sheets on one plane (`SmApiBoolean2d`), and imprinting
//! one body's edges on another (`SmApiBooleanWithOptions(SM_BO_IMPRINT)`).
//!
//! Each takes its operands by value, as the kernel does: it edits the first and consumes the
//! second. An application that keeps its operands copies them first ([`Body::copy`]). While a
//! failure callback is installed, the operands are written before the call (`run_taking`), so a
//! failure reports them as they came in.
//!
//! **What a solid's result must be** is the caller's choice ([`Contract`], every family's). By default a
//! boolean tests its operands and its result for closure only ([`Contract::Closed`]): solid
//! operands (closed, manifold) must give a closed result, and nothing is proved, so a boolean
//! costs the boolean. [`Contract::Proved`] (the `_with` calls) also proves each operand and
//! the result valid and facing out, refuses a result it cannot prove, and keeps the proof on
//! the result for the next proved operation that takes it (#14830).

use solidcore::boolean::apart::{union_if_apart, Apart};
use solidcore::boolean::api_brep::{self as sm, Boolean2dOutcome};
use solidcore::boolean::merge::MergeOptions;
use solidcore::boolean::operand_tolerances::{matched_tolerances, sized_tolerances};
use solidcore::error::boolean::BooleanFailure;
use solidcore::error::topology::TopologyFailure;
use solidcore::error::Reason;
use solidcore::geom::a_object::BooleanOperation;
use solidcore::kernel::Kernel;
use solidcore::primitive::primitive_creation::p1::Boolean2d;
use solidcore::topology::api_files::rebuild_native;
use solidcore::topology::brep::p3::brep_copy;
use solidcore::topology::brep::p4::shrink_folded_faces;
use solidcore::topology::brep::validation::update_tolerances_after_boolean;
use solidcore::Result as KernelResult;
use solidcore::{Brep, SolidError};

use crate::body::{finish_under, Body, Contract, Expect, Outward, Proof};
use crate::measure::{locate_points, Located};
use crate::session::{read_locked, run_on, run_taking};
use crate::{Error, Result};

/// Which boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BooleanOp {
    /// Everything in either.
    Union,
    /// The first less the second.
    Subtract,
    /// What is in both.
    Intersect,
}

/// What a call gave before it is a result.
enum Done {
    /// The result, with the proof [`finish_proved`] made on it.
    Body(Box<Brep>, Option<Outward>),
    Empty,
    Refused(Error),
}

impl crate::session::Answer for Done {
    fn refusal(&self) -> Option<Error> {
        match self {
            Done::Refused(e) => Some(e.clone()),
            _ => None,
        }
    }
}

/// The result contract of a boolean under `contract` ([`finish_under`]), solids touching along
/// an edge or at a vertex allowed; under [`Contract::Proved`] the result keeps the proof its
/// solid test made, for the next operation that takes it as an operand.
fn finished(k: &mut Kernel, r: Brep, expect: Expect, contract: Contract) -> KernelResult<Done> {
    Ok(match finish_under(k, r, expect.touching(), contract)? {
        Ok((b, outward)) => Done::Body(Box::new(b), outward),
        Err(Error::Empty) => Done::Empty,
        Err(e) => Done::Refused(e),
    })
}

/// What a boolean's result gets before the result contract checks it. First each face whose
/// B-spline surface's net doubles back on itself is shrunk to the part of the surface it uses
/// ([`shrink_folded_faces`]): a sweep round a bend tighter than its profile folds through
/// itself on the side towards the bend, and a cut that keeps only the wall's other side (its
/// fold outside the body it cuts, inside a hole or in open space) then keeps a surface that
/// does not fold. Faces whose surfaces pass are left alone. Then the tolerance update
/// ([`update_tolerances_after_boolean`]): a vertex a grazing cut left wider than the check
/// allows is centred on its edges' ends, then marginal edge/vertex, vertex/face and edge/face
/// gaps are covered by growing tolerances. Only a vertex wider than the check allows moves;
/// elsewhere tolerances only grow. Without it, the validity check of [`finished`] refuses a
/// sound result for a sub-micron gap. Either can itself fail with the kernel's error, which
/// then comes back in place of the [`Error::NotSolidBecause`] the check would have given.
fn after_boolean(k: &mut Kernel, r: &mut Brep) -> KernelResult<()> {
    shrink_folded_faces(k, r)?;
    update_tolerances_after_boolean(k, r).map(|_| ())
}

/// What the operands make a boolean's result: a solid when every operand is one under
/// `contract` ([`Expect::under`]). Each comes with the proof its body held
/// ([`Body::take_held`]), which [`Contract::Proved`] takes where it stands.
fn expect_of(
    k: &mut Kernel,
    operands: &mut [(Brep, Proof)],
    contract: Contract,
) -> KernelResult<Expect> {
    if contract == Contract::Proved && operands.len() >= 2 {
        let taken: Vec<(Brep, Proof)> = operands
            .iter_mut()
            .map(|(b, p)| (std::mem::take(b), std::mem::take(p)))
            .collect();
        let checked = crate::session::run_parallel(k, taken, |wk, (mut b, proof)| {
            let is_solid = Expect::under(wk, &mut b, proof, contract)? != Expect::FACES;
            Ok((b, is_solid))
        })?;
        let mut all = true;
        for ((dst_b, _), (b, is_solid)) in operands.iter_mut().zip(checked) {
            *dst_b = b;
            all &= is_solid;
        }
        return Ok(if all { Expect::SOLID } else { Expect::FACES });
    }
    let mut all = true;
    for (b, proof) in operands.iter_mut() {
        all &= Expect::under(k, b, std::mem::take(proof), contract)? != Expect::FACES;
    }
    Ok(if all { Expect::SOLID } else { Expect::FACES })
}

/// What a failure report calls the first operands.
const OPERANDS: [&str; 4] = ["a", "b", "c", "d"];

fn operands(bodies: &[Body]) -> Vec<(&'static str, &Body)> {
    bodies
        .iter()
        .enumerate()
        .map(|(n, b)| (OPERANDS.get(n).copied().unwrap_or("operand"), b))
        .collect()
}

/// Fails when a panic left an operand half-edited: it is never used again.
fn usable(call: &'static str, bodies: &[Body]) -> Result<()> {
    if bodies.iter().any(Body::is_poisoned) {
        return Err(Error::Internal(format!(
            "{call}: the body was left unfinished by an earlier panic"
        )));
    }
    Ok(())
}

/// The kernel's body taken out of `b`, leaving it empty, with the proof or template it held.
fn take(b: &Body) -> (Brep, Proof) {
    b.take_held()
}

fn operation(op: BooleanOp) -> BooleanOperation {
    match op {
        BooleanOp::Union => BooleanOperation::Union,
        BooleanOp::Subtract => BooleanOperation::Difference,
        BooleanOp::Intersect => BooleanOperation::Intersection,
    }
}

fn result(d: Done, empty: Result<Option<Body>>) -> Result<Option<Body>> {
    match d {
        Done::Body(b, outward) => Ok(Some(Body::held(*b, outward))),
        Done::Empty => empty,
        Done::Refused(e) => Err(e),
    }
}

/// `a` op `b` (`SmApiBoolean`) under [`Contract::Closed`]: `None` when the result is empty,
/// [`Error::NotSolid`] when solid operands give a body that is not closed (solids touching
/// along an edge or at a vertex are closed). An empty difference or intersection of solids is
/// [`Error::EmptyRefuted`] where a vertex of an operand shows the result holds material.
///
/// # Errors
/// [`Error::NotSolid`]; [`Error::EmptyRefuted`]; the kernel's error.
pub fn boolean(a: Body, b: Body, op: BooleanOp) -> Result<Option<Body>> {
    boolean_with(a, b, op, Contract::Closed)
}

/// [`boolean`] under `contract`.
///
/// # Errors
/// As [`boolean`]; under [`Contract::Proved`], [`Error::NotSolidBecause`] too for a result of
/// proved solids that is not proved valid and facing out.
pub fn boolean_with(a: Body, b: Body, op: BooleanOp, contract: Contract) -> Result<Option<Body>> {
    let both = [a, b];
    usable("SmApiBoolean", &both)?;
    let d = run_taking("SmApiBoolean", &operands(&both), |k| {
        let [a, b] = &both;
        let mut operands = [take(a), take(b)];
        let expect = expect_of(k, &mut operands, contract)?;
        let [(mut ca, _), (mut cb, _)] = operands;
        sized_tolerances(k, &mut ca, &mut cb)?;
        matched_tolerances(k, &mut ca, &mut cb)?;
        let witnesses = Witnesses::of(k, &ca, &cb, op, expect)?;
        let mut r = if op == BooleanOp::Union {
            sm::boolean_union_constrained(k, ca, cb)?
        } else {
            sm::boolean(k, ca, cb, operation(op))?.result
        };
        after_boolean(k, &mut r)?;
        Ok(match finished(k, r, expect, contract)? {
            Done::Empty => witnesses.refute(k),
            d => d,
        })
    })?;
    result(d, Ok(None))
}

/// Union copies of two bodies under [`Contract::Closed`]. For a failed radial search at a
/// shared edge between solid operands, retry in reverse order and, if needed, with rebuilt native
/// operands. The inputs and the attributes that carry their provenance are kept.
pub fn union_copies(a: &Body, b: &Body) -> Result<Option<Body>> {
    let inputs = [("a", a), ("b", b)];
    if inputs.iter().any(|(_, body)| body.is_poisoned()) {
        return Err(Error::Internal(
            "SmApiBoolean: the body was left unfinished by an earlier panic".into(),
        ));
    }
    let d = run_on("SmApiBoolean", &inputs, |k| {
        let ca = read_locked(a, |a| brep_copy(k, a))?;
        let cb = read_locked(b, |b| brep_copy(k, b))?;
        let mut operands = [(ca, Proof::default()), (cb, Proof::default())];
        let expect = expect_of(k, &mut operands, Contract::Closed)?;
        let [(ca, _), (cb, _)] = operands;
        let first = union_pair(k, ca, cb, expect, Contract::Closed);
        let Err(original) = first else { return first };
        if !expect.solid() || !radial_sector_failure(&original) {
            return Err(original);
        }

        // The merge copies faces into its first operand. Its radial search can succeed in
        // the other direction at the same shared edge.
        let cb = read_locked(b, |b| brep_copy(k, b))?;
        let ca = read_locked(a, |a| brep_copy(k, a))?;
        let reverse = union_pair(k, cb, ca, expect, Contract::Proved);
        if matches!(
            reverse,
            Ok(Done::Body(..)) | Err(SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })
        ) || reverse
            .as_ref()
            .is_err_and(|e| e.root_cause().is_not_certified())
        {
            return reverse;
        }
        let constrained_forward = (|| {
            let ca = read_locked(a, |a| brep_copy(k, a))?;
            let cb = read_locked(b, |b| brep_copy(k, b))?;
            union_pair_constrained(k, ca, cb, expect, Contract::Proved)
        })();
        if matches!(
            constrained_forward,
            Ok(Done::Body(..)) | Err(SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })
        ) || constrained_forward
            .as_ref()
            .is_err_and(|e| e.root_cause().is_not_certified())
        {
            return constrained_forward;
        }
        let rebuilt_reverse = (|| {
            let cb = read_locked(b, |b| rebuild_native(k, b))?;
            let ca = read_locked(a, |a| rebuild_native(k, a))?;
            union_pair_constrained(k, cb, ca, expect, Contract::Proved)
        })();
        if matches!(
            rebuilt_reverse,
            Ok(Done::Body(..)) | Err(SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })
        ) || rebuilt_reverse
            .as_ref()
            .is_err_and(|e| e.root_cause().is_not_certified())
        {
            return rebuilt_reverse;
        }
        let rebuilt_forward = (|| {
            let ca = read_locked(a, |a| rebuild_native(k, a))?;
            let cb = read_locked(b, |b| rebuild_native(k, b))?;
            union_pair_constrained(k, ca, cb, expect, Contract::Proved)
        })();
        match rebuilt_forward {
            done @ (Ok(Done::Body(..))
            | Err(SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })) => done,
            Err(e) if e.root_cause().is_not_certified() => Err(e),
            _ => Err(original),
        }
    })?;
    result(d, Ok(None))
}

fn radial_sector_failure(error: &SolidError) -> bool {
    error.failure().is_some_and(|failure| {
        failure.operation == "boolean::merge::p2::make_faceuse"
            && matches!(
                failure.reason,
                Reason::Boolean(BooleanFailure::NoRadialEdgeUse)
            )
            && error.root_cause().failure().is_some_and(|cause| {
                matches!(
                    cause.reason,
                    Reason::Topology(TopologyFailure::NoRadialCandidate)
                )
            })
    })
}

fn union_pair(
    k: &mut Kernel,
    mut a: Brep,
    mut b: Brep,
    expect: Expect,
    contract: Contract,
) -> KernelResult<Done> {
    sized_tolerances(k, &mut a, &mut b)?;
    matched_tolerances(k, &mut a, &mut b)?;
    let mut r = sm::boolean_union(k, a, b)?;
    after_boolean(k, &mut r)?;
    finished(k, r, expect, contract)
}

fn union_pair_constrained(
    k: &mut Kernel,
    mut a: Brep,
    mut b: Brep,
    expect: Expect,
    contract: Contract,
) -> KernelResult<Done> {
    sized_tolerances(k, &mut a, &mut b)?;
    matched_tolerances(k, &mut a, &mut b)?;
    let mut r = sm::boolean_union_constrained(k, a, b)?;
    after_boolean(k, &mut r)?;
    finished(k, r, expect, contract)
}

/// Intersect copies of two bodies under [`Contract::Closed`]. For a failed radial search at a
/// shared edge between solid operands, retry in reverse order and, if needed, with rebuilt native
/// operands in both orders. The inputs and the attributes that carry their provenance are kept.
pub fn intersect_copies(a: &Body, b: &Body) -> Result<Option<Body>> {
    let inputs = [("a", a), ("b", b)];
    if inputs.iter().any(|(_, body)| body.is_poisoned()) {
        return Err(Error::Internal(
            "SmApiBoolean: the body was left unfinished by an earlier panic".into(),
        ));
    }
    let d = run_on("SmApiBoolean", &inputs, |k| {
        let ca = read_locked(a, |a| brep_copy(k, a))?;
        let cb = read_locked(b, |b| brep_copy(k, b))?;
        let mut operands = [(ca, Proof::default()), (cb, Proof::default())];
        let expect = expect_of(k, &mut operands, Contract::Closed)?;
        let [(ca, _), (cb, _)] = operands;
        let first = intersect_pair(k, ca, cb, expect, Contract::Closed);
        let Err(original) = first else { return first };
        if !expect.solid() || !radial_sector_failure(&original) {
            return Err(original);
        }

        // The merge copies faces into its first operand. Its radial search can succeed in
        // the other direction at the same shared edge, or after rebuilding native radial links.
        let cb = read_locked(b, |b| brep_copy(k, b))?;
        let ca = read_locked(a, |a| brep_copy(k, a))?;
        let reverse = intersect_pair(k, cb, ca, expect, Contract::Proved);
        if is_settled_intersect(&reverse) {
            return reverse;
        }
        let rebuilt_ab = (|| {
            let ca = read_locked(a, |a| rebuild_native(k, a))?;
            let cb = read_locked(b, |b| rebuild_native(k, b))?;
            intersect_pair(k, ca, cb, expect, Contract::Proved)
        })();
        if is_settled_intersect(&rebuilt_ab) {
            return rebuilt_ab;
        }
        let rebuilt_ba = (|| {
            let cb = read_locked(b, |b| rebuild_native(k, b))?;
            let ca = read_locked(a, |a| rebuild_native(k, a))?;
            intersect_pair(k, cb, ca, expect, Contract::Proved)
        })();
        if is_settled_intersect(&rebuilt_ba) {
            return rebuilt_ba;
        }
        Err(original)
    })?;
    result(d, Ok(None))
}

fn is_settled_intersect(outcome: &KernelResult<Done>) -> bool {
    matches!(
        outcome,
        Ok(Done::Body(..) | Done::Empty)
            | Err(SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })
    ) || outcome
        .as_ref()
        .is_err_and(|e| e.root_cause().is_not_certified())
}

fn intersect_pair(
    k: &mut Kernel,
    mut a: Brep,
    mut b: Brep,
    expect: Expect,
    contract: Contract,
) -> KernelResult<Done> {
    sized_tolerances(k, &mut a, &mut b)?;
    matched_tolerances(k, &mut a, &mut b)?;
    let witnesses = Witnesses::of(k, &a, &b, BooleanOp::Intersect, expect)?;
    let mut r = sm::boolean_intersection(k, a, b)?;
    after_boolean(k, &mut r)?;
    Ok(match finished(k, r, expect, contract)? {
        Done::Empty => witnesses.refute(k),
        d => d,
    })
}

/// Each operand's vertices with a copy of the other operand, which the boolean consumes, and
/// the side of it (material or void) on which a vertex proves the result is not empty.
struct Witnesses(Vec<(Vec<[f64; 3]>, Brep, bool)>);

impl Witnesses {
    fn of(k: &mut Kernel, a: &Brep, b: &Brep, op: BooleanOp, expect: Expect) -> KernelResult<Self> {
        if !expect.solid() {
            return Ok(Self(Vec::new()));
        }
        let pairs: &[(&Brep, &Brep, bool)] = match op {
            BooleanOp::Union => &[],
            BooleanOp::Subtract => &[(a, b, false)],
            BooleanOp::Intersect => &[(a, b, true), (b, a, true)],
        };
        let mut held = Vec::new();
        for &(from, against, material) in pairs {
            held.push((vertices(from)?, brep_copy(k, against)?, material));
        }
        Ok(Self(held))
    }

    fn refute(self, k: &Kernel) -> Done {
        for (points, against, material) in &self.0 {
            let located = locate_points(k, against, points);
            let on_its_side = |l: &std::result::Result<Located, _>| matches!(l, Ok(Located::InRegion { material: Some(m), .. }) if m == material);
            if let Some((&at, _)) = points.iter().zip(located).find(|(_, l)| on_its_side(l)) {
                return Done::Refused(Error::EmptyRefuted { at });
            }
        }
        Done::Empty
    }
}

fn vertices(b: &Brep) -> KernelResult<Vec<[f64; 3]>> {
    b.vertex_list()
        .iter()
        .map(|&v| b.vertex(v).map(|v| [v.point.x, v.point.y, v.point.z]))
        .collect()
}

/// The union of `bodies` under [`Contract::Closed`], with solids touching along edges or at
/// vertices allowed. Certified-disjoint components and hub-and-spoke spoke groups are merged side
/// by side in linear time ([`sm::combine_disjoint_breps`]) without intersection work, while
/// overlapping components pair spatially in 3D Morton order ([`sm::union_all_breps`]): a plate and
/// 25 pegs that each stand in it but meet no other peg batch all 25 pegs side by side first and
/// take a single boolean against the plate instead of 5 (#21438). Each union result gets
/// [`after_boolean`]'s tolerance update, as [`boolean`] does, so a later level unions a
/// repaired operand and the result passes the same check a chain of single unions does. A
/// single body makes no union and is untouched.
///
/// # Errors
/// [`Error::Argument`] for no body; [`Error::Empty`] for an empty result; [`Error::NotSolid`];
/// the kernel's error.
pub fn union_all(bodies: Vec<Body>) -> Result<Body> {
    union_all_with(bodies, Contract::Closed)
}

/// [`union_all`] under `contract`. Each pairwise result gets [`after_boolean`]'s update as
/// it is made, so a later level unions repaired operands.
///
/// # Errors
/// As [`union_all`]; under [`Contract::Proved`], [`Error::NotSolidBecause`] too for a result of
/// proved solids that is not proved valid and facing out.
// The operands are consumed: their bodies are taken out under the kernel's lock.
#[allow(clippy::needless_pass_by_value)]
pub fn union_all_with(bodies: Vec<Body>, contract: Contract) -> Result<Body> {
    if bodies.is_empty() {
        return Err(Error::Argument);
    }
    usable("union_all", &bodies)?;
    let d = run_taking("union_all", &operands(&bodies), |k| {
        let mut held: Vec<(Brep, Proof)> = bodies.iter().map(take).collect();
        let expect = expect_of(k, &mut held, contract)?;
        let breps: Vec<Brep> = held.into_iter().map(|(b, _)| b).collect();
        match sm::union_all_breps_with(k, breps, |kernel, pairs| {
            crate::session::run_parallel(kernel, pairs, |wk, (a, b)| union_step(wk, a, b))
        })? {
            Some(r) => finished(k, r, expect, contract),
            None => Ok(Done::Empty),
        }
    })?;
    result(d, Err(Error::Empty))?.ok_or(Error::Empty)
}

/// One pairwise union step for [`union_all_with`]: bodies proved apart unite side by side, while
/// any other pair is `SmApiBoolean`'s union. Either result gets [`after_boolean`]'s update, so
/// both routes leave the same tolerances for the next level.
fn union_step(k: &mut Kernel, mut a: Brep, mut b: Brep) -> KernelResult<Brep> {
    sized_tolerances(k, &mut a, &mut b)?;
    matched_tolerances(k, &mut a, &mut b)?;
    let mut r = match union_if_apart(k, a, b)? {
        Apart::United(r) => *r,
        Apart::NotProved(a, b) => sm::boolean(k, *a, *b, BooleanOperation::Union)?.result,
    };
    after_boolean(k, &mut r)?;
    Ok(r)
}

/// `a` op `b` for sheets of planar faces on one plane (`SmApiBoolean2d`): `None` when either has
/// no face (where the kernel succeeds without a result) or the result is empty.
///
/// # Errors
/// The kernel's error.
pub fn boolean2d(a: Body, b: Body, op: BooleanOp) -> Result<Option<Body>> {
    let both = [a, b];
    usable("SmApiBoolean2d", &both)?;
    let d = run_taking("SmApiBoolean2d", &operands(&both), |k| {
        let [a, b] = &both;
        let ((ca, _), (cb, _)) = (take(a), take(b));
        if ca.face_list().is_empty() || cb.face_list().is_empty() {
            return Ok(Done::Empty);
        }
        let kind = match op {
            BooleanOp::Union => Boolean2d::Union,
            BooleanOp::Subtract => Boolean2d::Difference,
            BooleanOp::Intersect => Boolean2d::Intersection,
        };
        match sm::boolean_2d(k, ca, cb, kind)? {
            Boolean2dOutcome::Result(r) => finished(k, r, Expect::FACES, Contract::Closed),
            Boolean2dOutcome::Unassigned { .. } => Ok(Done::Empty),
        }
    })?;
    result(d, Ok(None))
}

/// The topology counts an imprint can change: faces, edges, vertices.
fn counts(b: &Brep) -> [usize; 3] {
    [
        b.face_list().len(),
        b.edge_list().len(),
        b.vertex_list().len(),
    ]
}

/// `tool`'s edges imprinted on `body` (`SmApiBooleanWithOptions(SM_BO_IMPRINT)`: cookie cutter
/// off, imprinting on, post-process off, imprint-and-classify off, keep other on) under
/// [`Contract::Closed`]: the result needs only faces left, and the imprint changed `body` when
/// its face count moved (a face cut). When it changed nothing the body comes back as the
/// kernel left it, never dropped.
///
/// # Errors
/// [`Error::Empty`] for an empty result; the kernel's error.
pub fn imprint(body: Body, tool: Body) -> Result<(Body, bool)> {
    imprint_with(body, tool, Contract::Closed)
}

/// [`imprint`] under `contract`. Under [`Contract::Proved`] the result has the result contract
/// ([`finish_proved`]: a proved solid in gives a proved solid out), and the imprint changed
/// `body` when its face, edge or vertex count moved (a face cut, an edge split).
///
/// # Errors
/// As [`imprint`]; under [`Contract::Proved`], [`Error::NotSolidBecause`] when a solid body
/// comes out not proved a solid.
pub fn imprint_with(body: Body, tool: Body, contract: Contract) -> Result<(Body, bool)> {
    let (b, before, after) = imprinted(body, tool, contract)?;
    let changed = match contract {
        Contract::Closed => after[0] != before[0],
        Contract::Proved => after != before,
    };
    Ok((b, changed))
}

/// [`imprint`], the flag saying whether the imprint placed anything on `body`: its face, edge
/// or vertex count moved. Besides a face cut, that is an edge placed inside a face without
/// cutting it (an intersection curve that ends inside the face, as where a wall swept from a
/// spline meets a face wider than it) or an edge split where the tool touches it, which
/// [`imprint`]'s flag (a face cut) leaves out (solidcore#3563). For callers that want where the
/// tool meets `body`, not only whether it cut a face.
///
/// # Errors
/// As [`imprint`].
pub fn imprint_edges(body: Body, tool: Body) -> Result<(Body, bool)> {
    let (b, before, after) = imprinted(body, tool, Contract::Closed)?;
    Ok((b, after != before))
}

/// The imprint of [`imprint_with`] and `body`'s face, edge and vertex counts before and after it.
fn imprinted(body: Body, tool: Body, contract: Contract) -> Result<(Body, [usize; 3], [usize; 3])> {
    let both = [body, tool];
    usable("SmApiBooleanWithOptions", &both)?;
    let mut before = [0; 3];
    let d = run_taking("SmApiBooleanWithOptions", &operands(&both), |k| {
        let [body, tool] = &both;
        let ((mut a, proof), (mut t, _)) = (take(body), take(tool));
        before = counts(&a);
        // an imprint under the default contract needs only faces left of its result
        let expect = match contract {
            Contract::Closed => Expect::FACES,
            Contract::Proved => Expect::under(k, &mut a, proof, contract)?,
        };
        sized_tolerances(k, &mut a, &mut t)?;
        matched_tolerances(k, &mut a, &mut t)?;
        let options = MergeOptions::new(false, true, false, false, true);
        let r = sm::boolean_with_options(k, a, t, BooleanOperation::Imprint, options)?.result;
        finished(k, r, expect, contract)
    })?;
    match d {
        Done::Body(b, outward) => {
            let after = counts(&b);
            Ok((Body::held(*b, outward), before, after))
        }
        Done::Empty => Err(Error::Empty),
        Done::Refused(e) => Err(e),
    }
}

#[cfg(test)]
#[path = "boolean_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, T1.
