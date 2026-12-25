//! `SmBrep::AssertValid`: the whole-body topology check, its walk over every region,
//! shell, face, loop, edge and vertex, and the `check_brep` report SolidCraft reads.
//!
//! Upstream: `source/SMLib/src/SmBrep.cpp`, `SmSAGObject.cpp`, `SmOwningTopology.cpp`,
//! `SmTopology.cpp`, `SmRegion.cpp`, `SmShell.cpp`, `SmFace.cpp`, `SmFaceuse.cpp`,
//! `SmLoop.cpp`, `SmLoopuse.cpp`, `SmEdge.cpp`, `SmEdgeuse.cpp`, `SmVertex.cpp`,
//! `SmVertexuse.cpp`, `SmTopologyTraverser.cpp`, `SmCurve.cpp` (the virtual
//! `AssertValid`), `source/SMLib/inc/SmAssertArray.h` (the report macros).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`assert_valid`] | `SmBrep::AssertValid` |
//! | [`check_brep`], [`check_brep_with_keys`], [`BrepCheck`] | the capi `smlib_brep_check` sequence (`ValidatePointers`, then `AssertValid`) |
//! | [`CheckLevel`] | `SmAssertTestLevel` (`SM_LEVEL_0`..`SM_LEVEL_2`) |
//! | `brep::sub_topology` (private) | `SmBrep::AssertSubTopology`, the `SmBrep` branch of `SmTopologyTraverser::GetSubTopology` |
//! | `brep::tolerances` (private) | `SmBrep::ValidateAndUpdateTolerances(TRUE, ...)` |
//! | [`validate_and_update_tolerances`], [`ToleranceGaps`] | `SmBrep::ValidateAndUpdateTolerances` |
//! | `brep::collect_regions`, `brep::adjacent_regions` (private) | `SmTopologyTraverser::CollectRegions`, `SmRegion::GetAdjacentRegions` |
//! | `base::topology`, `base::owning` (private) | `SmTopology::AssertValid`, `SmOwningTopology::AssertValid`, `SmSAGObject::AssertValid` |
//! | `shell::region`, `shell::shell` (private) | `SmRegion::AssertValid`, `SmShell::AssertValid`, `sm_GetShellVertices`, `sm_GetShellFaceuses`, `SmEdgeuse::GetConnectedEdgeuses` |
//! | `face::face`, `face::faceuse` (private) | `SmFace::AssertValid` (level 0 and the level-2 tests whose callees exist), `SmFaceuse::AssertValid`, `sm_AssertTestFace39` |
//! | `loops::loop_`, `loops::loopuse` (private) | `SmLoop::AssertValid`, `SmLoopuse::AssertValid` |
//! | `edge::edge`, `edge::edgeuse`, `edge::curve` (private) | `SmEdge::AssertValid`, `sm_AssertTestEdge14`, `SmEdgeuse::AssertValid`, the virtual `SmCurve::AssertValid` |
//! | `vertex::vertex`, `vertex::vertexuse` (private) | `SmVertex::AssertValid`, `SmVertexuse::AssertValid` |
//! | [`curve_assert_valid`] | the virtual `SmCurve::AssertValid` of a free-standing curve |
//! | `curves` (private) | `SmOffsetCurve`, `SmProjectedCurve`, `SmHermiteCurve`, `SmCrvOnSurf`, `SmCrvInVolume::AssertValid` |
//! | `seams` (private) | the callees other packages port (see that module) |
//!
//! Deviations: object pointers are arena identities; the report helpers implement the
//! release `SM_ASSERT_*_REPORT` macros (a test runs when the level is at least its
//! own, its predicate and value are evaluated lazily, and a passed test clears
//! `GetLastAdd`). `SM_LEVEL_GIVEN` (4) runs every test and skips the base classes, as
//! upstream; release builds ignore `pTestRequests`. Context identity, mark bounds and
//! the doubly linked list rings are intrinsic to the arenas, so those tests always pass
//! (they still run, in native order); list membership and owner back links are checked
//! against indices built once per call. The walks are bounded loops (no recursion);
//! the radial edge-use walks stop with [`SolidError::InvalidInput`] after visiting more
//! uses than the edge has (upstream loops forever). Calls into checks not yet ported go
//! through `seams` and return [`SolidError::Unported`]. Warning text (`WARN`,
//! `SE_MSG`, `smos_WriteBuffer`) and debug drawing are omitted. `CalculateBoundingBox`
//! in the validate-only tolerance pass is not called (its size is used only when
//! fixing). Statuses upstream ignores are ignored here too. [`BrepCheck`]'s summary
//! (failures, lines, count, validity) leaves out the warnings `AssertValid` reports
//! without failing ([`AssertReport::is_warning`], `SmBrep` test 21), as the capi does,
//! and omits the owner tag of a report without owner type; the report lists keep
//! them. [`check_brep`] refuses a B-rep of [`NamingScheme::Unknown`] (#2013).

mod base;
mod brep;
mod curves;
mod edge;
mod face;
mod loops;
mod seams;
pub(crate) use face::assert_test_face34;
mod shell;
mod tangent_sections;
mod vertex;

pub(crate) use edge::edge_ends;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    object_info, validate_pointers_excluding, validate_pointers_traced, Object, PointerCheck,
    UV_TRIM_SPACE,
};
use crate::error::{EntityRef, Result, SolidError};
use crate::geom::assert_array::{
    obj_type_string, AssertArray, AssertReport, ObjectKey, ReportSpec,
};
use crate::geom::object::ObjectRef;
use crate::kernel::Kernel;
use crate::math::UNDEF_DOUBLE;
use crate::topology::{Brep, BrepId, FaceId, NamingScheme};

/// The existing virtual curve check for owned geometry outside an edge or UV trim.
/// A curve-bounded surface uses it for its contained 3D and UV boundary curves.
pub(crate) fn standalone_curve_assert_valid(
    k: &Kernel,
    curve: &mut crate::curve::curve::Curve,
    list: Option<&mut AssertArray>,
    level: u8,
    key: ObjectKey,
    polar_key: ObjectKey,
) -> Result<bool> {
    edge::curve(k, curve, list, level, key, polar_key, None, None)
}

/// `SM_LEVEL_GIVEN`: every test, no base classes.
const LEVEL_GIVEN: u8 = 4;

/// The test level of a check (`SmAssertTestLevel`): `Level0` runs the fewest tests,
/// `Level2` all of them. SolidCraft's "Basic" check is `Level0`, "Full" is `Level2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckLevel {
    /// `SM_LEVEL_0`.
    Level0 = 0,
    /// `SM_LEVEL_1`: adds the geometry checks.
    Level1 = 1,
    /// `SM_LEVEL_2`: every test.
    Level2 = 2,
}

impl CheckLevel {
    /// The upstream enumerator value (0, 1 or 2).
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }
}

/// What a check holds the tolerance pass to ([`check_brep_scoped`], [`assert_valid_scoped`]).
///
/// [`ValidityScope::Body`] is the rule for every body: a vertex's gaps to its edges and faces
/// within half its tolerance, an edge's gap to its faces within its tolerance. A body a stitch
/// produced ([`ValidityScope::Stitched`]) may also carry a gap past those, up to the sum of the
/// two zones it spans (vertex and edge, vertex and face, edge and face), where the tolerance ball
/// that covers it is proven to reach no topology it does not bound
/// ([`pointers::vertex_ball_reaches`], [`pointers::edge_tube_reaches`]: boxes, never samples; a
/// proof that cannot be made leaves the gap reported).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValidityScope {
    /// The rule for every body.
    #[default]
    Body,
    /// A body a stitch produced.
    Stitched,
}

/// The result of [`check_brep`]: the pointer check, then (when it found nothing) the
/// whole-body `AssertValid`, as the capi `smlib_brep_check` runs them.
///
/// The report lists are upstream's, warnings included; the summary
/// ([`BrepCheck::failures`], [`BrepCheck::lines`], [`BrepCheck::failure_count`],
/// [`BrepCheck::is_valid`]) leaves the warnings out ([`AssertReport::is_warning`]:
/// `SmBrep` test 21, which `AssertValid` reports without failing), as the capi does;
/// [`BrepCheck::warnings`] lists them.
#[derive(Debug, Clone)]
pub struct BrepCheck {
    /// What `ValidatePointers` concluded.
    pub pointers: PointerCheck,
    /// The pointer check's reports, in native order.
    pub pointer_reports: AssertArray,
    /// `AssertValid`'s return; `None` when it was skipped because the pointer check
    /// reported failures.
    pub assert_valid: Option<bool>,
    /// `AssertValid`'s reports, in native order.
    pub reports: AssertArray,
}

impl BrepCheck {
    /// The failed reports (`!m_bOK`) that are not warnings
    /// ([`AssertReport::is_warning`]): pointer reports first, then `AssertValid`'s.
    pub fn failures(&self) -> impl Iterator<Item = &AssertReport> {
        self.pointer_reports
            .reports()
            .iter()
            .chain(self.reports.reports())
            .filter(|r| is_failure(r))
    }

    /// The warnings ([`AssertReport::is_warning`]: reported, `!m_bOK`, without failing
    /// the check), in the order of [`BrepCheck::failures`].
    pub fn warnings(&self) -> impl Iterator<Item = &AssertReport> {
        self.pointer_reports
            .reports()
            .iter()
            .chain(self.reports.reports())
            .filter(|r| !r.ok && r.is_warning())
    }

    /// The number of report lines ([`BrepCheck::lines`]), including the synthetic
    /// lines for a failed status without a report; warnings do not count.
    #[must_use]
    pub fn failure_count(&self) -> usize {
        self.lines().len()
    }

    /// `true` when the check produced no failure line: a body whose only reports are
    /// warnings ([`BrepCheck::warnings`]) is valid.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.failure_count() == 0
    }

    /// One line per failure (warnings left out), as the capi formats them:
    /// `<reporting type>::Test #<n> <name>: <message> [owner <owner type>]` (without the
    /// owner tag when the report names no owner type), plus
    /// `SmBrep::ValidatePointers failed without a report` when the pointer check did not
    /// pass and reported no failure, `AssertValid skipped: ValidatePointers failed` when it was
    /// skipped, and `SmBrep::AssertValid failed without a report` when `AssertValid`
    /// returned `false` without reporting a failure.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.classified()
            .into_iter()
            .map(|(class, report)| match (class, report) {
                (_, Some(r)) => report_line(r),
                (FailureClass::Pointers(_), None) => {
                    "SmBrep::ValidatePointers failed without a report".to_string()
                }
                (FailureClass::AssertValidSkipped, None) => {
                    "AssertValid skipped: ValidatePointers failed".to_string()
                }
                (FailureClass::AssertValidWithoutReport | FailureClass::Report { .. }, None) => {
                    "SmBrep::AssertValid failed without a report".to_string()
                }
            })
            .collect()
    }

    /// How many failure lines ([`BrepCheck::lines`]) of each [`FailureClass`] the check
    /// has.
    #[must_use]
    pub fn failure_classes(&self) -> BTreeMap<FailureClass, usize> {
        let mut out = BTreeMap::new();
        for (class, _) in self.classified() {
            let n: &mut usize = out.entry(class).or_default();
            *n = n.saturating_add(1);
        }
        out
    }

    /// The failure classes `self` has more lines of than `before` has, each with how many
    /// more, in [`FailureClass`] order: what a body has failing that `before` (the body it
    /// was made from) did not. A class `before` has as many lines of, or more, is not
    /// listed.
    #[must_use]
    pub fn failures_beyond(&self, before: &BrepCheck) -> Vec<(FailureClass, usize)> {
        let had = before.failure_classes();
        self.failure_classes()
            .into_iter()
            .filter_map(|(class, n)| {
                let more = n.saturating_sub(had.get(&class).copied().unwrap_or(0));
                (more > 0).then_some((class, more))
            })
            .collect()
    }

    /// Name the first check that gained a failure, including a failed check without a report.
    pub fn first_new_failure_name(&self, before: &Self) -> Option<&'static str> {
        let (class, _) = self.failures_beyond(before).into_iter().next()?;
        Some(match class {
            FailureClass::Report { .. } => self
                .failures()
                .find(|r| FailureClass::of(r) == class)
                .map_or("the edited B-rep failed validation", |r| r.name),
            FailureClass::Pointers(_) => "ValidatePointers failed",
            FailureClass::AssertValidSkipped => {
                "AssertValid was skipped after ValidatePointers failed"
            }
            FailureClass::AssertValidWithoutReport => "AssertValid failed without a report",
        })
    }

    /// The failure lines in [`BrepCheck::lines`] order, each with its class and its report
    /// (`None` for a synthetic line).
    fn classified(&self) -> Vec<(FailureClass, Option<&AssertReport>)> {
        let mut out = Vec::new();
        let pointer_failures = self.pointer_reports.reports().iter().any(is_failure);
        if !self.pointers.is_passed() && !pointer_failures {
            out.push((FailureClass::Pointers(self.pointers), None));
        }
        out.extend(
            self.pointer_reports
                .reports()
                .iter()
                .filter(|r| is_failure(r))
                .map(|r| (FailureClass::of(r), Some(r))),
        );
        if pointer_failures {
            out.push((FailureClass::AssertValidSkipped, None));
            return out;
        }
        if self.assert_valid == Some(false) && !self.reports.reports().iter().any(is_failure) {
            out.push((FailureClass::AssertValidWithoutReport, None));
        }
        out.extend(
            self.reports
                .reports()
                .iter()
                .filter(|r| is_failure(r))
                .map(|r| (FailureClass::of(r), Some(r))),
        );
        out
    }
}

/// What one failure line of a [`BrepCheck`] is, leaving out where: the test that failed
/// and the type of the object it is about, not which object (an operation that rebuilds a
/// body's entities gives them new identities, so a failure is compared with its input's
/// by class: [`BrepCheck::failures_beyond`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FailureClass {
    /// A failed report: its reporting type, label table, test and owner type.
    Report {
        /// [`AssertReport::reporting_type`].
        reporting_type: i64,
        /// [`AssertReport::list_index`].
        list_index: u64,
        /// [`AssertReport::test_index`].
        test_index: u64,
        /// [`AssertReport::owner_type`].
        owner_type: i64,
    },
    /// `ValidatePointers` did not pass ([`PointerCheck`]) and reported no failure.
    Pointers(PointerCheck),
    /// `AssertValid` was skipped: `ValidatePointers` reported a failure.
    AssertValidSkipped,
    /// `AssertValid` failed without a report.
    AssertValidWithoutReport,
}

impl FailureClass {
    fn of(r: &AssertReport) -> Self {
        Self::Report {
            reporting_type: r.reporting_type,
            list_index: r.list_index,
            test_index: r.test_index,
            owner_type: r.owner_type,
        }
    }
}

/// A report the summary counts: failed (`!m_bOK`) and not a warning.
fn is_failure(r: &AssertReport) -> bool {
    !r.ok && !r.is_warning()
}

/// The capi line of one report; the owner tag only when the report names an owner type.
fn report_line(r: &AssertReport) -> String {
    let head = format!(
        "{}::Test #{} {}: {}",
        obj_type_string(r.reporting_type),
        r.test_index,
        r.name,
        r.format_log_message(),
    );
    match r.owner_type_string {
        Some(owner) => format!("{head} [owner {owner}]"),
        None => head,
    }
}

/// [`check_brep_with_keys`] with the geometry-owner identities of `b`'s naming scheme
/// ([`Brep::owner_identity`]): the Euler operators' notification identities for a
/// [`NamingScheme::Notify`](crate::topology::NamingScheme::Notify) B-rep; for a
/// [`NamingScheme::Caller`](crate::topology::NamingScheme::Caller) B-rep the caller
/// key recorded where the entity was built or its geometry bound (an imported body,
/// [`crate::topology::brep::p3::api_brep_copy`], an operation on either), else the
/// arena identities ([`crate::topology::brep_cache::arena_identity`]), which the
/// binders name an entity with no recorded key by too.
///
/// A B-rep of [`NamingScheme::Unknown`] (a bare [`Brep::new`] or
/// [`Brep::new_with_infinite_region`] built on without recording a scheme) is refused:
/// its builders left geometry unowned or named it by the caller's own identities, not
/// by the arena identities a check would fall back to, so the check reported false
/// failures with no sign of the cause (every edge's curve owner,
/// `SmBrep::ValidatePointers` test 61).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a [`NamingScheme::Unknown`] B-rep (record its
/// scheme with [`Brep::set_naming`] or [`Brep::use_arena_naming`], or pass the
/// builder's identities to [`check_brep_with_keys`]); those of
/// [`check_brep_with_keys`].
pub fn check_brep(k: &mut Kernel, b: &mut Brep, level: CheckLevel) -> Result<BrepCheck> {
    check_brep_scoped(k, b, level, ValidityScope::Body)
}

/// [`check_brep`] holding the tolerance pass to `scope`.
///
/// # Errors
///
/// As [`check_brep`].
pub fn check_brep_scoped(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    scope: ValidityScope,
) -> Result<BrepCheck> {
    Ok(check_brep_counted(k, b, level, scope)?.0)
}

/// (not upstream) [`check_brep_scoped`] in full, the verify mode: with every memo and
/// result-invariant shortcut off ([`Kernel::memoize_curve_caches`] off for the call), so
/// nothing an earlier check or operation worked out about `b`'s geometry
/// ([`crate::geom::check_memo`]) is read back. The memos never change a result, so this
/// reports what [`check_brep_scoped`] does, only slower; it is there to show that.
///
/// # Errors
///
/// As [`check_brep`].
pub fn check_brep_full(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    scope: ValidityScope,
) -> Result<BrepCheck> {
    let memoize = std::mem::replace(&mut k.memoize_curve_caches, false);
    let out = check_brep_scoped(k, b, level, scope);
    k.memoize_curve_caches = memoize;
    out
}

/// (not upstream) The tests [`check_brep`] runs of some of a B-rep's entities, and of no other:
/// the tolerance pass on each of `edges`' uses (its vertex/edge and vertex/face gaps at both ends
/// and its edge/face gap, list 2 tests 0-4, validating only), then each of `faces`' own tests
/// (`SmFace`, its loops' disjointness in UV space among them, test 38) and its loops' (`SmLoop`);
/// each of `edges`' (`SmEdge`) and those of the vertices at their ends (`SmVertex`). Each entity
/// is tested once, at `level` with the walk, and reported as [`check_brep`] reports it. None of
/// the other body-wide passes runs (the pointer check, the tolerance pass on the other edges, the
/// B-rep, region and shell tests), so its time is that of the entities named and not of the body.
///
/// For an edit of a body that passed [`check_brep`], with `faces` the faces it changed (and those
/// beside an edge it changed) and `edges` the edges it changed, it runs every test of the whole
/// check that reads what the edit made, apart from the body-wide ones above: the pointer check
/// (whether a vertex's or an edge's tolerance zone reaches topology it does not bound) and the
/// region and shell tests. It proves nothing of the rest, and a caller that needs the body's
/// verdict runs [`check_brep`]. [`BrepCheck::pointers`] reads passed and
/// [`BrepCheck::pointer_reports`] is empty: the pointer check is not run. As [`check_brep`], where one of `faces` lacks its UV trim
/// curves the tests run on a copy standing for `b`, so the trims they build stay off it.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a face or edge `b` does not have, or a B-rep naming no scheme
/// (as [`check_brep`]); those of the tests.
pub fn check_brep_local(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    faces: &[FaceId],
    edges: &[crate::topology::EdgeId],
) -> Result<BrepCheck> {
    const OP: &str = "topology::brep::validation::check_brep_local";
    let naming = b.naming();
    if naming == NamingScheme::Unknown {
        return Err(SolidError::invalid_input(
            OP,
            "the B-rep records no naming scheme, so its geometry owners cannot be checked; \
             set one (Brep::set_naming, Brep::use_arena_naming)",
        ));
    }
    if faces.iter().any(|f| !b.face_list().contains(f)) {
        return Err(SolidError::invalid_input(
            OP,
            "a face to check is not a face of the B-rep",
        ));
    }
    if edges.iter().any(|e| !b.edge_list().contains(e)) {
        return Err(SolidError::invalid_input(
            OP,
            "an edge to check is not an edge of the B-rep",
        ));
    }
    let recorded = b.geometry_owner_keys().clone();
    let keys =
        |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
    let lacking = faces.iter().any(|&f| {
        !matches!(
            crate::topology::trimming_tools::face_uv_curves_present(b, f),
            Ok(true)
        )
    });
    let mut standing = if lacking {
        Some(b.clone_standing_for_self_keeping_definitions()?)
    } else {
        None
    };
    let b = standing.as_mut().unwrap_or(b);
    // each entity once, in the order given
    let mut face_list = Vec::new();
    let mut loop_list = Vec::new();
    for &f in faces {
        if face_list.contains(&f) {
            continue;
        }
        face_list.push(f);
        for l in crate::topology::face::p2::loops(b, f, false, None)? {
            if !loop_list.contains(&l) {
                loop_list.push(l);
            }
        }
    }
    let mut edge_list = Vec::new();
    let mut vertex_list = Vec::new();
    for &e in edges {
        if edge_list.contains(&e) {
            continue;
        }
        edge_list.push(e);
        for v in crate::topology::edge::vertices(b, e, None)?
            .into_iter()
            .flatten()
        {
            if !vertex_list.contains(&v) {
                vertex_list.push(v);
            }
        }
    }
    let mut reports = AssertArray::new();
    let index = base::Index::for_local(b, &face_list, &edge_list, &vertex_list);
    let mut cx = Cx {
        rep: Rep {
            array: Some(&mut reports),
            level: level.code(),
            stitched: false,
        },
        keys: &keys,
        given: &BTreeSet::new(),
        index,
        edge_sets: edge::EdgeSets::default(),
        net_gaps: NetGapCache::default(),
        face_surfaces: FaceSurfaceCache::default(),
    };
    // the tolerance pass on the edges' uses, where the whole check runs it: before the walk
    let mut ok = brep::edge_tolerances(k, b, &mut cx, &edge_list)?;
    for f in face_list {
        k.check_cancelled(OP)?;
        ok &= face::face(k, b, &mut cx, f)?;
    }
    for l in loop_list {
        k.check_cancelled(OP)?;
        ok &= loops::loop_(k, b, &mut cx, l)?;
    }
    for e in edge_list {
        k.check_cancelled(OP)?;
        ok &= edge::edge(k, b, &mut cx, e)?;
    }
    for v in vertex_list {
        k.check_cancelled(OP)?;
        ok &= vertex::vertex(k, b, &mut cx, v)?;
    }
    Ok(BrepCheck {
        pointers: PointerCheck::Passed,
        pointer_reports: AssertArray::new(),
        assert_valid: Some(ok),
        reports,
    })
}

/// (not upstream) Whether the faces round each of `edges` read in order round it: the radial
/// edge-use walk of [`check_brep`]'s edge test (tests 8-11, at level 0), of a manifold or
/// spine edge, and no other test. It reads only the edges' curves, their faces' surfaces and
/// the edge uses round them, so unlike [`check_brep_local`] it needs no naming scheme (the
/// owners of the geometry, which it does not test) and runs neither the tolerance pass nor the
/// tests of the edges' vertices: `false` says only that some edge's faces are out of order.
/// Nothing is reported or written to `b`'s topology.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an edge `b` does not have; those of the walk (an edge
/// use round a manifold edge that is not in a loop, a radial walk that does not close).
pub(crate) fn edges_read_in_radial_order(
    k: &mut Kernel,
    b: &mut Brep,
    edges: &[crate::topology::EdgeId],
) -> Result<bool> {
    const OP: &str = "topology::brep::validation::edges_read_in_radial_order";
    if edges.iter().any(|e| !b.edge_list().contains(e)) {
        return Err(SolidError::invalid_input(
            OP,
            "an edge to check is not an edge of the B-rep",
        ));
    }
    // the walk reads no geometry owner: any identity serves
    let keys = |e: EntityRef| crate::topology::owner_identity_of(NamingScheme::Notify, None, e);
    let index = base::Index::new(b);
    let mut cx = Cx {
        rep: Rep {
            array: None,
            level: CheckLevel::Level0.code(),
            stitched: false,
        },
        keys: &keys,
        given: &BTreeSet::new(),
        index,
        edge_sets: edge::EdgeSets::default(),
        net_gaps: NetGapCache::default(),
        face_surfaces: FaceSurfaceCache::default(),
    };
    let mut ok = true;
    for &e in edges {
        k.check_cancelled(OP)?;
        ok &= edge::radial_order_alone(k, b, &mut cx, e)?;
    }
    Ok(ok)
}

/// [`check_brep_scoped`], also saying how many `ValidatePointers` passes its `AssertValid` ran
/// (0 when [`check_brep_with_keys`] skipped it, or when `AssertValid` did not run).
fn check_brep_counted(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    scope: ValidityScope,
) -> Result<(BrepCheck, usize)> {
    let naming = b.naming();
    if naming == NamingScheme::Unknown {
        return Err(SolidError::invalid_input(
            "topology::brep::validation::check_brep",
            "the B-rep records no naming scheme, so its geometry owners cannot be checked; \
             set one (Brep::set_naming, Brep::use_arena_naming) or use check_brep_with_keys",
        ));
    }
    let recorded = b.geometry_owner_keys().clone();
    let keys =
        |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
    check_with_keys_counted(k, b, level, &keys, scope)
}

/// The capi `smlib_brep_check(brep, level)`: [`validate_pointers`](super::validate_pointers) at `level` (its
/// default `SM_NO_WALK`) into its own report list; when it reports no failure, [`assert_valid`] at `level` with the
/// walk. `keys` gives the identities the geometry owners use (as for
/// [`validate_pointers`](super::validate_pointers)).
///
/// (not upstream) `AssertValid` starts with `ValidatePointers` again, at level 0 with the
/// walk. With [`Kernel::memoize_curve_caches`] that second pass is skipped when the first
/// reported nothing, checked every face whole and left the body unwritten
/// ([`Brep::write_stamps`]): the level changes no pointer test, and the walk only drops
/// `CheckFace`'s loop checks, so on the same body the second pass would report nothing,
/// succeed and write nothing.
///
/// (not upstream, #21105) Where a face of `b` lacks its UV trim curves, the whole check runs
/// on a copy standing for `b` (`standing_where_trims_lack`), so the trims it builds and the
/// tolerances their attaching raises stay off `b`. (not upstream, #21131) The copy gets those
/// trims once, before the passes (`give_face_trims`).
///
/// # Errors
///
/// Those of [`validate_pointers`](super::validate_pointers) and [`assert_valid`], including
/// [`crate::SolidError::Unported`] from a check not yet ported.
pub fn check_brep_with_keys(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
) -> Result<BrepCheck> {
    check_brep_with_keys_scoped(k, b, level, keys, ValidityScope::Body)
}

/// [`check_brep_with_keys`] holding the tolerance pass to `scope`.
///
/// # Errors
///
/// As [`check_brep_with_keys`].
pub fn check_brep_with_keys_scoped(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
    scope: ValidityScope,
) -> Result<BrepCheck> {
    Ok(check_with_keys_counted(k, b, level, keys, scope)?.0)
}

/// [`check_brep_with_keys_scoped`], also saying how many `ValidatePointers` passes its
/// `AssertValid` ran (0 or 1).
fn check_with_keys_counted(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
    scope: ValidityScope,
) -> Result<(BrepCheck, usize)> {
    use crate::geom::check_memo;
    let mut standing = standing_where_trims_lack(b)?;
    // not upstream: the incremental check ([`crate::geom::check_memo`]): the geometric
    // tests of entities whose neighbourhoods passed them before are skipped, and a body
    // found valid with no report at all leaves its neighbourhoods clean
    let salt = check_memo::salt(k, scope == ValidityScope::Stitched);
    let may_lack_trims = standing.is_some();
    // not upstream: with the memo on, a body that has its trims is checked on a copy too. A
    // check run on the body itself leaves there what it measured and linked (the gaps it caches
    // on the uses, its surfaces' owners), and one that skips the neighbourhoods an earlier check
    // found clean leaves none of it, so the body, and every operation after it, would depend on
    // whether, and when, another check had met them: a design's checks run beside its
    // evaluation and share one memo, and the same design gave other last bits from one run to
    // the next. On the copy, `b` keeps nothing of any check, as it keeps nothing of one that
    // builds missing trims (above).
    if standing.is_none() && salt.is_some() {
        standing = Some(b.clone_standing_for_self_keeping_definitions()?);
    }
    let stars = |b: &Brep, salt| {
        check_memo::Stars::of(b, salt, level.code(), |f| {
            !may_lack_trims || trims_present(b, f)
        })
    };
    if let Some(salt) = salt {
        check_memo::begin(k, stars(standing.as_ref().unwrap_or(b), salt));
    }
    let stamps = salt.map(|_| standing.as_ref().unwrap_or(b).write_stamps());
    let ran = match give_face_trims(k, standing.as_mut()) {
        Ok(given) => check_once(
            k,
            standing.as_mut().unwrap_or(b),
            level,
            keys,
            scope,
            &given,
        ),
        Err(e) => Err(e),
    };
    let b = standing.as_mut().unwrap_or(b);
    let (clean, after) = match (&ran, salt) {
        (Ok((c, _, true)), Some(salt))
            if c.pointers.is_passed()
                && c.assert_valid == Some(true)
                && c.pointer_reports.is_empty()
                && c.reports.is_empty() =>
        {
            // a check that wrote nothing left the digests it began with
            let written = stamps.as_ref() != Some(&b.write_stamps());
            (true, written.then(|| stars(b, salt)))
        }
        _ => (false, None),
    };
    check_memo::end(k, clean, after.as_ref());
    ran.map(|(c, passes, _)| (c, passes))
}

/// One run of [`check_with_keys_counted`] on the body it checks, also saying whether the
/// pointer check found every face whole. `given` names the faces [`give_face_trims`] built
/// trims for.
fn check_once(
    k: &mut Kernel,
    b: &mut Brep,
    level: CheckLevel,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
    scope: ValidityScope,
    given: &BTreeSet<FaceId>,
) -> Result<(BrepCheck, usize, bool)> {
    let mut pointer_reports = AssertArray::new();
    let before = b.write_stamps();
    let mut faces_whole = true;
    let (pointers, exclusion_failed) = validate_pointers_traced(
        k,
        b,
        Some(&mut pointer_reports),
        level.code(),
        false,
        keys,
        &mut faces_whole,
        false,
        given,
    )?;
    let pointers_repeat = !(k.memoize_curve_caches
        && pointers.is_passed()
        && !exclusion_failed
        && faces_whole
        && !pointer_reports.reports().iter().any(is_failure)
        && b.write_stamps() == before);
    let mut reports = AssertArray::new();
    let assert_valid = if pointer_reports.reports().iter().any(is_failure) {
        None
    } else {
        Some(assert_valid_with(
            k,
            b,
            Some(&mut reports),
            level.code(),
            true,
            keys,
            scope,
            pointers_repeat,
            given,
        )?)
    };
    // Not upstream (#21105): a warning the first pointer pass reported (a turned-back
    // curve end, test 147) is said once. The second pass (`AssertValid`'s level-0
    // `ValidatePointers`, run when the first could not be skipped) reports it again; it is
    // dropped there, so the check says the same whether that pass ran or was skipped.
    let repeated: Vec<usize> = (0..reports.len())
        .rev()
        .filter(|&i| {
            reports
                .get(i)
                .is_some_and(|r| r.is_warning() && pointer_reports.contains(r))
        })
        .collect();
    for i in repeated {
        reports.remove_at(i);
    }
    let passes = usize::from(assert_valid.is_some() && pointers_repeat);
    Ok((
        BrepCheck {
            pointers,
            pointer_reports,
            assert_valid,
            reports,
        },
        passes,
        faces_whole,
    ))
}

/// `SmBrep::AssertValid(pAList, eTestLevel, eWalkTree)`: the B-rep checks (base
/// classes, `ValidatePointers` at level 0, the validate-only tolerance pass, Brep
/// tests 0-21; not upstream's `ContainsCoincidentTopology`, see `brep`) and, with `walk`,
/// `AssertValid` of every region, shell, face, loop, edge and vertex. Failed checks are appended to `reports`
/// in native order. (not upstream, #21105) Where a face of `b` lacks its UV trim curves, it
/// runs on a copy standing for `b`, as [`check_brep_with_keys`] does. `level` is `SM_LEVEL_0`..`SM_LEVEL_GIVEN` (0..4). `keys` gives the
/// geometry owners' identities (as for [`validate_pointers`](super::validate_pointers)). Returns `false` when a
/// check failed (at once when `ValidatePointers` does not succeed).
///
/// # Errors
///
/// [`crate::SolidError::InvalidInput`] for a level above 4 or broken topology links
/// upstream would dereference; [`crate::SolidError::Unported`] from a check not yet
/// ported; those of the geometric callees.
pub fn assert_valid(
    k: &mut Kernel,
    b: &mut Brep,
    reports: Option<&mut AssertArray>,
    level: u8,
    walk: bool,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
) -> Result<bool> {
    assert_valid_scoped(k, b, reports, level, walk, keys, ValidityScope::Body)
}

/// [`assert_valid`] holding the tolerance pass to `scope`.
///
/// # Errors
///
/// As [`assert_valid`].
pub fn assert_valid_scoped(
    k: &mut Kernel,
    b: &mut Brep,
    reports: Option<&mut AssertArray>,
    level: u8,
    walk: bool,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
    scope: ValidityScope,
) -> Result<bool> {
    if level > LEVEL_GIVEN {
        return Err(super::invalid("invalid assert test level"));
    }
    let mut standing = standing_where_trims_lack(b)?;
    let given = give_face_trims(k, standing.as_mut())?;
    let b = standing.as_mut().unwrap_or(b);
    assert_valid_with(k, b, reports, level, walk, keys, scope, true, &given)
}

/// (not upstream, #21105) The B-rep a check runs on in place of `b`: a copy standing for it,
/// its faces' definitions kept ([`Brep::clone_standing_for_self_keeping_definitions`]), where
/// one of its faces lacks UV trim curves
/// ([`face_uv_curves_present`](crate::topology::trimming_tools::face_uv_curves_present)),
/// else `None`, and the check runs on `b`. The walk builds a face's missing trims (`CheckFace`,
/// a vertex use's UV point), and attaching a trim raises the tolerances of its edge and
/// vertices by an amount that depends on the trims the edge already has, so a check run on
/// `b` would leave those trims and raises, in the walk's order, on the body it was asked
/// about. On the copy the check builds and reads the same trims and reports the same, and `b`
/// keeps none of it: no trims, no raised tolerances, and none of the gaps or repairs the check
/// stores. A body that has its trims, the one a caller makes once
/// ([`create_missing_uv_trim_curves`](crate::topology::brep::p2::create_missing_uv_trim_curves)),
/// is checked on itself and builds none. A face whose trims cannot be looked up (a broken
/// loop link) counts as lacking them: the check, on the copy, is what reports the link.
///
/// # Errors
///
/// Those of the copy's geometry copies.
fn standing_where_trims_lack(b: &Brep) -> Result<Option<Brep>> {
    for &f in b.face_list() {
        if !trims_present(b, f) {
            return Ok(Some(b.clone_standing_for_self_keeping_definitions()?));
        }
    }
    Ok(None)
}

/// Whether face `f` of `b` has its UV trim curves; `false` where they cannot be looked up.
fn trims_present(b: &Brep, f: FaceId) -> bool {
    matches!(
        crate::topology::trimming_tools::face_uv_curves_present(b, f),
        Ok(true)
    )
}

/// (not upstream, #21131) Gives `standing`, the copy [`standing_where_trims_lack`] made for
/// `b`, its faces' missing UV trims before the check runs on it, so a check builds each of
/// them once. Each face's are built as `CheckFace` builds them
/// ([`create_uv_trim_curves`](crate::topology::trimming_tools::create_uv_trim_curves)), in
/// the pointer pass's face order, with the raise of their edges' and vertices' tolerances held
/// ([`Kernel::with_held_trim_raise_ref`]), so every test of the check still judges the body's
/// own tolerances. Returns the faces it built trims for or tried to: the pointer pass checks
/// them on a copy of its own made from this one, as it checks a face without trims, so it
/// builds none of the trims built here again and writes nothing for those faces on this copy
/// (so the second pass may still be skipped), and the walk builds none. Without this the
/// pointer pass builds them on a copy of its own, which it drops, and the walk builds them
/// again on this one. A face whose neighbourhood passed the check before
/// ([`face_clean`](crate::geom::check_memo::face_clean)) is left to the check, which skips its
/// tests. A face whose trims cannot all be built (a failed build, a broken link) keeps on the
/// copy those that were, like every other face, and is left to the check: `CheckFace` finds
/// its trims missing and reports its `UVTrimCurve` test
/// ([`check_face`](crate::topology::trimming_tools::check_face)), as on a copy nothing was
/// built for.
///
/// # Errors
///
/// Those of the face lookups; a cancellation.
fn give_face_trims(k: &Kernel, standing: Option<&mut Brep>) -> Result<BTreeSet<FaceId>> {
    let mut given = BTreeSet::new();
    let Some(copy) = standing else {
        return Ok(given);
    };
    for f in crate::topology::brep::faces(copy, None)? {
        if trims_present(copy, f) || crate::geom::check_memo::face_clean(k, f) {
            continue;
        }
        k.check_cancelled("topology::brep::validation::check_brep")?;
        given.insert(f);
        let built = k.with_held_trim_raise_ref(|k| {
            crate::topology::trimming_tools::create_uv_trim_curves(k, copy, f)
        });
        if let Err(e) = built {
            if e.is_cancelled() {
                return Err(e);
            }
        }
    }
    Ok(given)
}

/// [`assert_valid_scoped`]; without `pointers`, its `ValidatePointers` pass is taken as
/// succeeding with no report (for [`check_brep_with_keys`], which has just run one that proves
/// it). `given` names the faces [`give_face_trims`] built trims for.
#[allow(clippy::too_many_arguments)]
fn assert_valid_with(
    k: &mut Kernel,
    b: &mut Brep,
    reports: Option<&mut AssertArray>,
    level: u8,
    walk: bool,
    keys: &dyn Fn(EntityRef) -> ObjectRef,
    scope: ValidityScope,
    pointers: bool,
    given: &BTreeSet<FaceId>,
) -> Result<bool> {
    if level > LEVEL_GIVEN {
        return Err(super::invalid("invalid assert test level"));
    }
    let index = base::Index::new(b);
    let mut cx = Cx {
        rep: Rep {
            array: reports,
            level,
            stitched: scope == ValidityScope::Stitched,
        },
        keys,
        given,
        index,
        edge_sets: edge::EdgeSets::default(),
        net_gaps: NetGapCache::default(),
        face_surfaces: FaceSurfaceCache::default(),
    };
    brep::brep(k, b, &mut cx, walk, pointers)
}

pub use brep::ToleranceGaps;

/// `SmBrep::ValidateAndUpdateTolerances(bValidateOnly, rbTolerancesViolatedOrUpdated,
/// .., pAList, eTestLevel)`: for every face's upward-faceuse edge use (an edge use and
/// its mate once) the vertex/edge and vertex/face gaps at both ends and the edge/face
/// gap. Unless `validate_only`, a vertex with a gap over half its tolerance (not upstream,
/// WR-679: upstream takes the whole tolerance) is grown to twice its larger gap, and an
/// edge with an edge/face gap over its tolerance is grown (with its vertices) to twice the
/// gap when the gap is under the B-rep's box diagonal / 800; tolerances only grow. The
/// gaps still over half the vertex tolerance (tests 0-3) or over the edge tolerance (test
/// 4) are then reported into `reports` (list 2 of `SmBrep`, about the edge use) at
/// `level` (0..4), in native order. Returns whether a gap was over its tolerance and the largest vertex gaps.
///
/// # Errors
///
/// [`crate::error::topology::TopologyFailure::Failed`] (`SM_ERR`) for an edge use end
/// without vertex (upstream's `NER`, after the reports and updates of the earlier edge
/// uses);
/// [`SolidError::InvalidInput`] for a level above 4 or broken topology links upstream
/// would dereference; those of the gap and bounding box computations.
pub fn validate_and_update_tolerances(
    k: &mut Kernel,
    b: &mut Brep,
    validate_only: bool,
    reports: Option<&mut AssertArray>,
    level: u8,
) -> Result<ToleranceGaps> {
    if level > LEVEL_GIVEN {
        return Err(super::invalid("invalid assert test level"));
    }
    let mut rep = Rep {
        array: reports,
        level,
        stitched: false,
    };
    let (ok, gaps) = brep::validate_and_update(k, b, &mut rep, validate_only)?;
    if !ok {
        return Err(SolidError::topology(
            "topology::brep::validation::validate_and_update_tolerances",
            crate::error::topology::TopologyFailure::VertexuseWithoutVertex,
        ));
    }
    Ok(gaps)
}

/// [`validate_and_update_tolerances`] growing tolerances, with no report list, skipping the
/// faces it found clean on a body before where the kernel's memo is on (not upstream;
/// `brep::validate_and_update_remembering`): the same tolerances and the same outputs where it
/// skips, since a skipped face is one whose tests would grow and report nothing.
///
/// # Errors
/// As [`validate_and_update_tolerances`].
pub(crate) fn update_tolerances_remembering(
    k: &mut Kernel,
    b: &mut Brep,
    level: u8,
) -> Result<ToleranceGaps> {
    let Some(salt) = crate::geom::check_memo::update_salt(k, b, level) else {
        return validate_and_update_tolerances(k, b, false, None, level);
    };
    if level > LEVEL_GIVEN {
        return Err(super::invalid("invalid assert test level"));
    }
    let mut rep = Rep {
        array: None,
        level,
        stitched: false,
    };
    let (ok, gaps) = brep::validate_and_update_remembering(k, b, &mut rep, salt)?;
    if !ok {
        return Err(SolidError::topology(
            "topology::brep::validation::validate_and_update_tolerances",
            crate::error::topology::TopologyFailure::VertexuseWithoutVertex,
        ));
    }
    Ok(gaps)
}

/// The virtual `AssertValid(pAList, eTestLevel, SM_NO_WALK)` of a curve outside any
/// B-rep (as the edge and edge-use checks run it on their curves): the checks of
/// `curve`'s class and, unless `level` is `SM_LEVEL_GIVEN` (4), of its base classes,
/// with the contained objects of a compound curve checked as upstream. The curve
/// reports as `key`; an ellipse's polar converter and contained objects report under
/// `key ^ (n << 48)` (`n = 1, 2, ..` in walk order), so keep bits 48.. of `key`
/// clear. Failed checks are appended to `reports` in native order. Returns `true`
/// when every check passed.
///
/// # Errors
///
/// [`crate::SolidError::InvalidInput`] for a level above 4 or where upstream's
/// behaviour is undefined (an offset curve without a base curve; a report past the
/// end of its label table); [`crate::SolidError::Unported`] from a check not yet
/// ported; those of the geometric callees.
pub fn curve_assert_valid(
    k: &Kernel,
    curve: &mut crate::curve::curve::Curve,
    reports: Option<&mut AssertArray>,
    level: u8,
    key: ObjectKey,
) -> Result<bool> {
    if level > LEVEL_GIVEN {
        return Err(super::invalid("invalid assert test level"));
    }
    let mut walk = curves::Walk::new(key);
    let polar_key = walk.next_key()?;
    edge::curve_in_walk(
        k, curve, reports, level, key, polar_key, None, None, &mut walk,
    )
}

/// Per-run upper bounds computed via certified B-spline nets during a validate-only
/// `AssertValid` run, reused across `brep::tolerances`, Edge test 13, and Vertex test 1 so
/// exact procedural definitions `S` need not be solved when the net triangle inequality
/// already bounds the check.
///
/// `certified_vertex_face` holds exact single-point proofs (`|V - N(uv)| + bound`) keyed per
/// vertex use so one use's certificate never masks another use's cached or uncached gap on
/// the same `(vertex, face)`.
/// `sampled_edge_face` holds sampled measurements over the same 20 sample parameters as
/// `GapFunction::crv_srf_gap`, bounded per sample via `N` + `bound` — it is NOT a full-span
/// curve-to-surface certificate (`docs/validity-and-tolerances.md` §10).
#[derive(Default)]
pub(super) struct NetGapCache {
    pub(super) sampled_edge_face: BTreeMap<crate::topology::EdgeuseId, f64>,
    pub(super) certified_vertex_face: BTreeMap<crate::topology::VertexuseId, f64>,
    pub(super) certified_vertex_edge:
        BTreeMap<(crate::topology::VertexId, crate::topology::EdgeId), f64>,
}

/// Per-face `(natural_uv_domain, closed_u, closed_v)` cached for one `AssertValid` run
/// while the B-rep's face arena is untouched (`Brep::faces_write_stamp`).
#[derive(Default)]
pub(super) struct FaceSurfaceCache {
    origin: Option<crate::topology::stamped::Origin>,
    faces_writes: u64,
    entries: BTreeMap<FaceId, (crate::geom::extent2d::Extent2d, bool, bool)>,
}

impl FaceSurfaceCache {
    pub(super) fn get_or_compute(
        &mut self,
        k: &Kernel,
        b: &Brep,
        f: FaceId,
    ) -> Result<Option<(crate::geom::extent2d::Extent2d, bool, bool)>> {
        let (cur_origin, cur_writes) = b.faces_write_stamp();
        if self.origin.as_ref() != Some(cur_origin) || self.faces_writes != cur_writes {
            self.entries.clear();
            self.origin = Some(cur_origin.clone());
            self.faces_writes = cur_writes;
        }
        if let Some(&cached) = self.entries.get(&f) {
            return Ok(Some(cached));
        }
        let Some(s) = b.face(f)?.surface.as_ref() else {
            return Ok(None);
        };
        let domain = s.natural_uv_domain_with_nurb(k)?;
        let closed_u = s
            .is_closed(
                k,
                &domain,
                crate::nurbs::b_spline_surface::SurfParamType::U,
                None,
                false,
            )?
            .0;
        let closed_v = s
            .is_closed(
                k,
                &domain,
                crate::nurbs::b_spline_surface::SurfParamType::V,
                None,
                false,
            )?
            .0;
        let val = (domain, closed_u, closed_v);
        self.entries.insert(f, val);
        Ok(Some(val))
    }
}

/// The state of one `AssertValid` run: the reports, the requested level, the geometry
/// owner identities and the list membership index.
struct Cx<'a> {
    rep: Rep<'a>,
    keys: &'a dyn Fn(EntityRef) -> ObjectRef,
    /// The faces whose trims the check built, or tried to, before its passes
    /// ([`give_face_trims`]), which its `ValidatePointers` checks on a copy.
    given: &'a BTreeSet<FaceId>,
    index: base::Index,
    edge_sets: edge::EdgeSets,
    net_gaps: NetGapCache,
    face_surfaces: FaceSurfaceCache,
}

impl Cx<'_> {
    /// Whether the base-class checks run (`eTestLevel != SM_LEVEL_GIVEN`).
    const fn bases(&self) -> bool {
        self.rep.level != LEVEL_GIVEN
    }
}

/// The reports of a run and its level (`pAList`, `eTestLevel`).
struct Rep<'a> {
    array: Option<&'a mut AssertArray>,
    level: u8,
    /// The tolerance pass runs under [`ValidityScope::Stitched`].
    stitched: bool,
}

/// The key of a curve or surface object (see the `seams` key note): the shim's
/// identity space and index.
fn geometry_key(space: u64, index: u32) -> ObjectKey {
    ObjectKey((space << 32) | u64::from(index))
}

/// Identity given to the UV spline while the validator checks an edge use.
fn uv_trim_reporter(edge_use: crate::topology::EdgeuseId) -> ObjectKey {
    geometry_key(UV_TRIM_SPACE, edge_use.index())
}

impl BrepCheck {
    /// Locate a tight-but-nonzero UV spline radius refusal in the same B-rep this
    /// check inspected. Return the edge of that trim, not an arena index from the
    /// diagnostic text. An edge's trims on its two faces draw one curve, so both may
    /// be refused: they name their one edge. Other findings are left unnamed.
    #[must_use]
    pub fn tight_uv_trim_edge(&self, brep: &Brep) -> Option<crate::topology::EdgeId> {
        // (a count past the reports: a check that failed without one)
        if !self.pointers.is_passed()
            || self.assert_valid.is_none()
            || self.failure_count() != self.failures().count()
        {
            return None;
        }
        let mut edges = self
            .failures()
            .map(|failure| Self::tight_uv_trim_edge_of(failure, brep));
        let edge = edges.next()??;
        edges.all(|other| other == Some(edge)).then_some(edge)
    }

    /// The edge of the UV trim whose tight radius `failure` reports.
    fn tight_uv_trim_edge_of(
        failure: &AssertReport,
        brep: &Brep,
    ) -> Option<crate::topology::EdgeId> {
        if failure.test_index != 13
            || obj_type_string(failure.reporting_type) != "SmBSplineCurve"
            || failure.name != "Bad CurveCusp"
            || !failure.value.is_finite()
            || !failure.tol3d.is_finite()
            || failure.value <= 0.0
            || failure.value >= failure.tol3d
        {
            return None;
        }
        let key = failure.owner?;
        let mut edges = crate::topology::brep::p2::edgeuses(brep, None)
            .ok()?
            .into_iter()
            .filter(|id| uv_trim_reporter(*id) == key)
            .filter_map(|id| {
                let use_ = brep.edgeuse(id).ok()?;
                use_.uv_trim_curve.as_ref()?;
                use_.edge
            });
        let edge = edges.next()?;
        edges.next().is_none().then_some(edge)
    }
}

/// One report of the release macros: who runs it, about which object, and its
/// tolerance, value and optional message.
struct Test<'m> {
    class: i64,
    list: u64,
    index: u64,
    reporter: Object,
    owner: Object,
    owner_type: i64,
    tol: f64,
    message: Option<Cow<'m, str>>,
}

impl Rep<'_> {
    /// `SM_ASSERT_TEST_NEED`: the test of level `test_level` runs
    /// (`!(eTestLevel < TestLevel)`).
    const fn need(&self, test_level: u8) -> bool {
        self.level >= test_level
    }

    /// `SM_ASSERT_TEST_NEED(.., test_level)` (no test requests): the level is
    /// `SM_LEVEL_0`..`SM_LEVEL_2` and at least `test_level`.
    const fn test_need(&self, test_level: u8) -> bool {
        self.level <= 2 && self.level >= test_level
    }

    /// `SM_ASSERT_BOOLEAN_REPORT(index, ..)` in a method of class `class` run by
    /// `this`: `ok` is the already level-gated predicate.
    fn this_bool(
        &mut self,
        b: &Brep,
        class: i64,
        this: impl Into<Object>,
        index: u64,
        ok: bool,
    ) -> Result<bool> {
        let this = this.into();
        self.add(
            b,
            ok,
            Test {
                class,
                list: 0,
                index,
                reporter: this,
                owner: this,
                owner_type: class,
                tol: UNDEF_DOUBLE,
                message: None,
            },
            || UNDEF_DOUBLE,
        )
    }

    /// `SM_ASSERT_VALUE_REPORT(index, .., tol, value, ..)` in a method of class
    /// `class` run by `this`; `value` is evaluated only when the test fails.
    fn this_value(
        &mut self,
        b: &Brep,
        class: i64,
        this: impl Into<Object>,
        index: u64,
        ok: bool,
        tol: f64,
        value: impl FnOnce() -> f64,
    ) -> Result<bool> {
        let this = this.into();
        self.add(
            b,
            ok,
            Test {
                class,
                list: 0,
                index,
                reporter: this,
                owner: this,
                owner_type: class,
                tol,
                message: None,
            },
            value,
        )
    }

    /// The release `SM_ASSERT_OBJ_*_REPORT` body: on a pass clears `GetLastAdd`, on a
    /// failure adds the report (when there is a list) and returns `false`.
    fn add(
        &mut self,
        b: &Brep,
        ok: bool,
        test: Test<'_>,
        value: impl FnOnce() -> f64,
    ) -> Result<bool> {
        let Some(array) = self.array.as_deref_mut() else {
            return Ok(ok);
        };
        if ok {
            array.set_last_add(false);
            return Ok(true);
        }
        let (reporter, _, _) = object_info(b, test.reporter)?;
        let (owner, _, owner_name) = object_info(b, test.owner)?;
        array.add_unique_delete_duplicate(AssertReport::new(ReportSpec {
            reporter: Some(reporter),
            test_index: test.index,
            test_class: test.class,
            owner: Some(owner),
            owner_type: test.owner_type,
            owner_type_string: Some(owner_name),
            other: None,
            other_type: 0,
            other_type_string: Some("NULL"),
            tol3d: crate::geom::tol::tol3d(test.tol),
            value: value(),
            list_index: test.list,
            message: test.message.map(|m| Cow::Owned(m.into_owned())),
        })?);
        Ok(false)
    }
}

/// The B-rep object (`this` of `SmBrep::AssertValid`).
const fn brep_object() -> Object {
    Object::Topology(EntityRef::Brep(BrepId::from_index(0)))
}

/// The class codes of the methods running the tests (`GetClassType()`).
mod class {
    pub(super) use crate::geom::assert_array::labels::{
        BREP_TYPE as BREP, EDGEUSE_TYPE as EDGEUSE, EDGE_TYPE as EDGE, FACEUSE_TYPE as FACEUSE,
        FACE_TYPE as FACE, LOOPUSE_TYPE as LOOPUSE, LOOP_TYPE as LOOP,
        OWNING_TOPOLOGY_TYPE as OWNING_TOPOLOGY, SHELL_TYPE as SHELL, TOPOLOGY_TYPE as TOPOLOGY,
        VERTEXUSE_TYPE as VERTEXUSE, VERTEX_TYPE as VERTEX,
    };
}

#[cfg(test)]
#[path = "assert_valid_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
