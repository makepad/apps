//! Part 1 of `SmFilletExecutive`: the fillet laws (the radius and its derivatives
//! along a filleted edge, constant, linear or given by a B-spline), the error info and
//! the executive object.
//!
//! Upstream: `source/SMLib/src/SmFilletExecutive.cpp` (lines 30-292, 488-523,
//! 1601-1881, 3979-4120, 4909-4929, 5126-6132), `source/SMLib/inc/SmFilletExecutive.h`.
//!
//! The law type itself ([`FilletLaw`], [`FilletLawKind`]) was CO-PORTED by unit
//! `blend.fillet_standard_solver_p1` into
//! [`crate::blend::fillet_standard_solver::p1`]; it is extended there (edge map, arc
//! length, cached extension) and re-exported here. This module holds its behaviour.
//!
//! | Rust                                   | Upstream                                              |
//! |----------------------------------------|-------------------------------------------------------|
//! | [`FilletLaw::new`] (co-port)           | `SmFilletLaw::SmFilletLaw`, `~SmFilletLaw`, `~SmBSplineFilletLaw` (`Drop`) |
//! | [`FilletLaw::evaluate`]                | `SmFilletLaw::Evaluate`, `SmLinearFilletLaw::Evaluate`, `SmBSplineFilletLaw::Evaluate` |
//! | [`FilletLaw::fillet_radius`]           | `SmVariableRadiusFS::GetFilletRadius`                 |
//! | [`FilletLaw::is_linear_law`] (co-port) | `SmFilletLaw::IsLinearLaw`, `SmLinearFilletLaw::IsLinearLaw`, `SmBSplineFilletLaw::IsLinearLaw` |
//! | [`FilletLaw::law_curve`]               | `SmBSplineFilletLaw::GetLawCurve`                     |
//! | [`FilletLaw::extended_curve`]          | `SmBSplineFilletLaw::GetExtendedCurve`                |
//! | field `FilletLawKind::BSpline::law_curve` / `extended_law` | `SetLawCurve`, `SetExtendedCurve`     |
//! | field `FilletLawKind::Linear::start_radius` / `end_radius` | `Get/SetStartRadius`, `Get/SetEndRadius` |
//! | field `FilletLaw::edge_arc_length`     | `SmFilletLaw::SetEdgeArcLength`                       |
//! | [`FilletLaw::extended_edge_curve`], [`FilletLaw::set_extended_edge_curve`] (co-port) | `GetExtendedEdgeCurve`, `SetExtendedEdgeCurve` |
//! | [`FilletLaw::type_code`], [`FilletLaw::type_string`] | `GetType`, `GetTypeString` of the three classes |
//! | [`FilletLaw::is_kind_of`]              | `IsKindOf` of the three classes                       |
//! | [`FILLET_LAW_TYPE`], [`LINEAR_FILLET_LAW_TYPE`], [`BSPLINE_FILLET_LAW_TYPE`] | `SmFilletLaw_TYPE`, `SmLinearFilletLaw_TYPE`, `SmBSplineFilletLaw_TYPE` |
//!
//! The `SmLinearFilletLaw` and `SmBSplineFilletLaw` constructors are unit
//! `blend.fillet_executive_p2`'s.
//!
//! The executive's member data ([`FilletExecutive`], [`ErrorInfo`]) was CO-PORTED by
//! unit `blend.fillet_executive_p3` and is extended there; this module holds the
//! constructor and the members of this part.
//!
//! | Rust                                   | Upstream                                              |
//! |----------------------------------------|-------------------------------------------------------|
//! | [`ErrorInfo::new`], `ErrorInfo::default` (co-port) | `SmFilletErrorInfo(pFilletExec)`, `SmFilletErrorInfo()`, `set()` |
//! | [`ErrorInfo::note_error`], [`ErrorInfo::note_edge_error`], [`ErrorInfo::note_vertex_error`], [`ErrorInfo::note_merge_error`], [`ErrorInfo::note_corner_error`], [`ErrorInfo::note_fillet_edge_error`], [`ErrorInfo::note_intersection_error`] | the seven `SmFilletErrorInfo::NoteError` overloads (cpp:117, 131, 150, 173, 199, 231, 256) |
//! | `ErrorInfo::assign` (co-port)          | `SmFilletErrorInfo::operator=`                        |
//! | [`FilletExecutive::new`], [`ExecutiveObjects`] | `SmFilletExecutive::SmFilletExecutive`        |
//! | [`FilletExecutive::load_fillet_solver`] | `LoadFilletSolver` |
//! | [`FilletExecutive::create_fillet_corners`] | `CreateFilletCorners` |
//! | [`FilletExecutive::create_smooth_edge_sequence`] | `CreateSmoothEdgeSequence` |
//! | [`remove_topo_edges`]                  | `RemoveTopoEdges`                                     |
//! | [`FilletExecutive::set_bevel_corner`]  | `SetBevelCorner`                                      |
//! | [`FilletExecutive::add_fillet_surface_generator`] | `AddFilletSurfaceGenerator`                |
//! | [`FilletExecutive::remove_from_topo_edges`] | `RemoveFromTopoEdges`                            |
//! | [`FilletExecutive::set_do_global_merge`], [`FilletExecutive::set_do_trimming`], [`FilletExecutive::set_self_intersection_handler`] | `SetDoGlobalMerge`, `SetDoTrimming`, `SetSelfIntersectionHandler` |
//! | [`FilletExecutive::set_mark_corner_patches`] | the fork's `SetMarkCornerPatches` (`60af574`); off by default |
//! | [`is_radius_supported`]                | `SmFilletExecutive::IsRadiusSupported` (static)       |
//! | fields `fillet`, `pseudo_brep`, `corners`, `solvers`, `error` | `GetFilletBrep`, `GetPseudoBrep`, `GetFilletCorners`, `GetFilletSolvers`, `GetFilletErrorInfo` |
//! | [`FilletExecutive::fillet_corner_of_vertex`] | `GetFilletCornerOfVertex`                       |
//! | [`FilletExecutive::fillet_solver_of_edgeuse`], [`FilletExecutive::fillet_solver_of_edge`] | `GetFilletSolverOfEdgeuse`, `GetFilletSolverOfEdge` |
//! | [`FilletExecutive::note_fillet_error`], [`FilletExecutive::note_fillet_merge_error`], [`FilletExecutive::note_fillet_corner_error`], [`FilletExecutive::note_fillet_intersection_error`] | the four `NoteFilletError` overloads |
//!
//! Deviations:
//! - The class hierarchy is the enum [`FilletLawKind`]; the trivial getters and setters
//!   are public fields.
//! - `Evaluate` is `const` upstream and caches the B-spline extension through a cast
//!   away from `const`; here [`FilletLaw::evaluate`] takes `&mut self` and stores it in
//!   `FilletLawKind::BSpline::extended_law`. The context passed to
//!   `CreateExtendedCurve` only allocates, so no `Kernel` is needed. Not upstream: inside
//!   the law curve's domain the evaluation reads the curve, not a cached extension (which
//!   reproduces it there only to rounding: a law that is 0 at its end read 3e-15 through it,
//!   and the corner at that end took the round for one of positive width).
//! - The "unable to extend non-B-spline laws" branch is unreachable (both the law curve
//!   and its extension are B-splines) and not ported.
//! - The law curve is extended as the function of its parameter it is (solidcore's, #2706):
//!   [`BSplineCurve::create_continued_curve`], upstream's `CreateExtendedCurve` (C-infinity,
//!   precise) without its test for G1 closure. Upstream hands a G1-closed law curve back
//!   unextended, so its evaluation clamps at the ends, and fails on a law curve that is one
//!   point (a constant law with all its control points equal), whose end derivatives vanish
//!   so the closure test has no answer. Every other law curve is extended as upstream, to
//!   the bit. The extension returning no curve at all (its `Ok(None)`: the parameter lies
//!   inside the NURB's own bounds, possible only if they disagreed with
//!   `natural_interval`) is a `NULL` dereference upstream and `SM_ERR_NULL_POINTER`
//!   ([`SolidError::null_pointer`]) here. A continued law whose radius or slope is not
//!   finite (it overflowed) is refused ([`RoundRefusal::LawRadiusUnusable`], naming the
//!   station); upstream passes it on.
//! - `GetClassType` / `GetClassTypeString` (the `SM_COMMON` statics) are not ported.
//! - The out-parameter `dValues[3]` is the returned `[f64; 3]`.
//! - Error info: the overloads of `NoteError` and `NoteFilletError` have their own
//!   names. Comments and names are `Option<&str>` (null upstream is `None`); a null one
//!   is printed as glibc's `(null)` (`"%s"` with a null pointer is undefined in C) and
//!   text is cut to 1023 bytes as `snprintf` into the `SM_TBLOCK_SIZE` buffers does, at
//!   a character boundary (upstream may cut inside a UTF-8 sequence; that case is not
//!   compared). The vertex overload of `NoteError` (cpp:131) reads the vertex's number
//!   but stores nothing in the pin; [`ErrorInfo::note_vertex_error`] ports the fork's
//!   recording behaviour, which the executive uses for an unsupported corner (WR-513,
//!   #1469).
//!   The caller supplies the vertex's point (the C++ overload reads it from the vertex).
//!   The codes are typed
//!   ([`FilletErrorType`], [`FilStatus`], [`FilletEdgeType`]) and stored as their
//!   upstream values. `NoteFilletError` on a fillet edge whose type `GetName` writes
//!   no name for is [`SolidError::InvalidInput`]: upstream prints an uninitialised
//!   buffer.
//! - The executive's objects (pseudo B-rep, the fillet-edges attribute, its own
//!   identity) are handles the owner allocates ([`ExecutiveObjects`]). The constructor
//!   leaves `m_bIsInitialized` unset; it is `false` here, the value the first upstream
//!   write (`SetFilletParameters`) gives it. A null surface generator is not
//!   representable (no upstream caller adds one). `GetContext` is
//!   not ported (no context object). The destructor (deleting the owned objects)
//!   waits for the owner's object model. `SetBevelCorner` reaches the corner through
//!   the owner's closure.
//! - `RemoveTopoEdges` is the free function [`remove_topo_edges`] over the target
//!   B-rep and the topo edges (the executive holds handles; its owner resolves them and
//!   calls it from `ExecutiveAccess::remove_topo_edges`). Faces own their surfaces, so
//!   two faces' surfaces differ unless both are null or the faces are the same face; a
//!   face with a surface beside one without is [`SolidError::InvalidInput`] (upstream
//!   dereferences null). The copy replacing a deleted surface keeps the identity that
//!   surface named its face by. An edge or vertex freed by an earlier deletion is
//!   [`SolidError::NotFound`] (upstream reads freed memory). A failed
//!   `DeleteTopologicalVertex` is ignored as upstream does, except
//!   [`SolidError::Unported`] and the port's own [`SolidError::InvalidInput`] /
//!   [`SolidError::NotFound`]. The deletions run with local notification
//!   environments, and the replaced surface is dropped without a destruction
//!   notification: an owner whose attributes (the fillet-edges attribute the topo
//!   edges are users of) must follow the deletions keeps them itself.
//! - No recursion.

use std::collections::BTreeMap;

use crate::blend::fillet_executive::p3::{
    ErrorInfo, ExecutionOptions, ExecutiveAccess, FilletExecutive,
};
use crate::blend::fillet_geom::p1::{FilStatus, FilletCornerType, FilletEdgeType, FilletErrorType};
pub use crate::blend::fillet_standard_solver::p1::{FilletLaw, FilletLawKind};
use crate::blend::round_room::{self, RoundRefusal};
use crate::boolean::topology_intersector::p1::TopologyIntersector;
use crate::error::blend::BlendFailure;
use crate::error::EntityRef;
use crate::error::{Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::extent1d::Extent1d;
use crate::geom::object;
use crate::geom::solution_array::SolutionObject;
use crate::intersect::point_class::ClassObject;
use crate::kernel::Kernel;
use crate::math::{Point3, EFF_ZERO, EFF_ZERO_SQ, EFF_ZERO_SQRT, PI};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::surface::surface::Surface;
use crate::topology::brep::{p4 as brep_p4, p5 as brep_p5};
use crate::topology::edge as topo_edge;
use crate::topology::face::{p1 as face_p1, p2 as face_p2};
use crate::topology::{loopuse, vertex, Brep, EdgeId};

const OP_EVAL: &str = "blend::fillet_executive::p1::FilletLaw::evaluate";
const OP_NOTE: &str = "blend::fillet_executive::p1::FilletExecutive::note_fillet_error";

/// Why a filleted vertex without a corner entry is the kernel's fault.
const NO_CORNER_ENTRY: &str = "a filleted vertex has no corner entry: loading a solver pushes \
     each new filleted vertex and inserts its corner entry together, and nothing removes either";

/// A missing thing the executive built: a [`BlendFailure::Defect`] keeping the upstream
/// `NER` status `SM_ERR_NULL_POINTER`.
fn null_defect(op: &'static str, why: &'static str) -> SolidError {
    Failure::new(op, BlendFailure::Defect { why })
        .with_status(SM_ERR_NULL_POINTER)
        .into_error()
}

/// The curve of `edge`, an edge of the caller's body joined into a smooth sequence.
fn edge_curve<'b>(
    op: &'static str,
    target: &'b Brep,
    edge: EdgeId,
) -> Result<&'b crate::curve::curve::Curve> {
    target.edge(edge)?.curve.as_ref().ok_or_else(|| {
        SolidError::blend_at(op, BlendFailure::EdgeWithoutCurve, EntityRef::Edge(edge))
    })
}

/// [`edge_curve`], to edit.
fn edge_curve_mut<'b>(
    op: &'static str,
    target: &'b mut Brep,
    edge: EdgeId,
) -> Result<&'b mut crate::curve::curve::Curve> {
    target.edge_mut(edge)?.curve.as_mut().ok_or_else(|| {
        SolidError::blend_at(op, BlendFailure::EdgeWithoutCurve, EntityRef::Edge(edge))
    })
}

/// `TOPO_BASE_TYPE`.
const TOPO_BASE_TYPE: i64 = 16000;
/// `SmFilletLaw_TYPE` (`TOPO_BASE_TYPE + 39`).
pub const FILLET_LAW_TYPE: i64 = TOPO_BASE_TYPE + 39;
/// `SmLinearFilletLaw_TYPE` (`TOPO_BASE_TYPE + 40`).
pub const LINEAR_FILLET_LAW_TYPE: i64 = TOPO_BASE_TYPE + 40;
/// `SmBSplineFilletLaw_TYPE` (`TOPO_BASE_TYPE + 41`).
pub const BSPLINE_FILLET_LAW_TYPE: i64 = TOPO_BASE_TYPE + 41;

impl FilletLaw {
    /// `GetLawCurve`: the B-spline radius function (`None` for the other kinds).
    #[must_use]
    pub const fn law_curve(&self) -> Option<&BSplineCurve> {
        match &self.kind {
            FilletLawKind::BSpline { law_curve, .. } => Some(law_curve),
            _ => None,
        }
    }

    /// `GetExtendedCurve`: the extension of the law curve the last out-of-domain
    /// evaluation created (`None` before that, and for the other kinds).
    #[must_use]
    pub const fn extended_curve(&self) -> Option<&BSplineCurve> {
        match &self.kind {
            FilletLawKind::BSpline { extended_law, .. } => extended_law.as_ref(),
            _ => None,
        }
    }

    /// `GetType`: the run-time type code of the law's class.
    #[must_use]
    pub const fn type_code(&self) -> i64 {
        match &self.kind {
            FilletLawKind::Base => FILLET_LAW_TYPE,
            FilletLawKind::Linear { .. } => LINEAR_FILLET_LAW_TYPE,
            FilletLawKind::BSpline { .. } => BSPLINE_FILLET_LAW_TYPE,
        }
    }

    /// `GetTypeString`.
    #[must_use]
    pub const fn type_string(&self) -> &'static str {
        match &self.kind {
            FilletLawKind::Base => "SmFilletLaw_TYPE",
            FilletLawKind::Linear { .. } => "SmLinearFilletLaw_TYPE",
            FilletLawKind::BSpline { .. } => "SmBSplineFilletLaw_TYPE",
        }
    }

    /// `IsKindOf`: the law's own type, `SmFilletLaw_TYPE` or `SmObject_TYPE`.
    #[must_use]
    pub const fn is_kind_of(&self, t: i64) -> bool {
        t == self.type_code() || t == FILLET_LAW_TYPE || object::is_kind_of(t)
    }

    /// `Evaluate(dParameter, crCurveInterval, bReverseOrientation, dValues)`: the
    /// fillet radius at `parameter` of the edge interval `interval` and its first two
    /// derivatives with respect to that parameter (`reverse`: the law runs from the
    /// interval's end to its start).
    ///
    /// A linear law evaluates anywhere. A B-spline law maps the parameter through the
    /// edge map onto the law curve; a parameter within `SM_EFF_ZERO * (1 + |min| +
    /// |max|)` outside the curve's domain snaps to the end, a parameter further out
    /// continues the curve as its end span's polynomial (to twice the overshoot and at
    /// least a tenth of the domain) and keeps the extension for later evaluations. Inside the
    /// curve's domain it evaluates the curve itself even once an extension exists (not
    /// upstream, which then evaluates the extension everywhere, reproducing the curve only to
    /// rounding).
    ///
    /// # Errors
    ///
    /// `SM_ERR` for the base law and for a zero-length `interval` of a B-spline law;
    /// [`SolidError::RoundRefused`] ([`RoundRefusal::LawRadiusUnusable`]) where a B-spline
    /// law continued past its curve gives a radius or slope that is not finite; the errors of [`BSplineCurve::create_continued_curve`]
    /// and [`BSplineCurve::evaluate`].
    pub fn evaluate(
        &mut self,
        parameter: f64,
        interval: &Extent1d,
        reverse: bool,
    ) -> Result<[f64; 3]> {
        let edge_map = self.edge_map;
        match &mut self.kind {
            FilletLawKind::Base => Err(SolidError::blend(OP_EVAL, BlendFailure::LawHasNoValue)),
            FilletLawKind::Linear {
                start_radius,
                end_radius,
            } => Ok(linear_evaluate(
                *start_radius,
                *end_radius,
                &edge_map,
                parameter,
                interval,
                reverse,
            )),
            FilletLawKind::BSpline {
                law_curve,
                extended_law,
            } => bspline_evaluate(
                law_curve,
                extended_law,
                &edge_map,
                parameter,
                interval,
                reverse,
            ),
        }
    }

    /// `SmVariableRadiusFS::GetFilletRadius`: the radius [`FilletLaw::evaluate`] gives at
    /// `parameter`. A corner's law interval can be narrowed to its setback
    /// (`FilletCorner::adjust_vertex_law_intervals`), so a station of the edge itself can
    /// be past the law's curve.
    ///
    /// Deviation: upstream's `SER` inside that `double` function returns a failed
    /// evaluation's `SmStatus` (1001, 1007) as the radius; this returns the error instead
    /// (#21908), as the solvers' other law evaluations do.
    ///
    /// # Errors
    /// Those of [`FilletLaw::evaluate`], among them [`RoundRefusal::LawRadiusUnusable`]
    /// for a law continued past its curve to a radius the solver cannot use (#2706).
    pub fn fillet_radius(
        &mut self,
        parameter: f64,
        interval: &Extent1d,
        reverse: bool,
    ) -> Result<f64> {
        let [radius, _, _] = self.evaluate(parameter, interval, reverse)?;
        Ok(radius)
    }
}

/// `SmLinearFilletLaw::Evaluate`.
fn linear_evaluate(
    start_value: f64,
    end_value: f64,
    edge_map: &Extent1d,
    parameter: f64,
    interval: &Extent1d,
    reverse: bool,
) -> [f64; 3] {
    // Map dParameter into domain of Law which is contained in the edge map.
    let d_min = interval.min();
    let d_max = interval.max();
    let t_norm = if reverse {
        (d_max - parameter) / (d_max - d_min)
    } else {
        (parameter - d_min) / (d_max - d_min)
    };
    let t = edge_map.min() + t_norm * (edge_map.max() - edge_map.min());

    // evaluate function, 1st, and 2nd derivatives at param = dParameter
    let value = start_value + t * (end_value - start_value);
    let end_map_value = start_value + edge_map.max() * (end_value - start_value);
    let start_map_value = start_value + edge_map.min() * (end_value - start_value);
    let mut deriv1 = (end_map_value - start_map_value) / interval.length();
    let deriv2 = 0.0;

    // negate 1st derivatives for reversed orientations
    if reverse {
        deriv1 = -deriv1;
    }

    [value, deriv1, deriv2]
}

/// `SmBSplineFilletLaw::Evaluate`.
fn bspline_evaluate(
    law_curve: &BSplineCurve,
    extended_law: &mut Option<BSplineCurve>,
    edge_map: &Extent1d,
    parameter: f64,
    interval: &Extent1d,
    reverse: bool,
) -> Result<[f64; 3]> {
    if interval.length() == 0.0 {
        return Err(SolidError::blend(OP_EVAL, BlendFailure::LawIntervalEmpty));
    }

    // select function to evaluate
    let law = extended_law.as_ref().unwrap_or(law_curve);

    // Compute the scale difference between the parameters of the map and the curve.
    let ivl = law.natural_interval();
    let crv_ivl_size = interval.length();
    let map_ivl_size = edge_map.length();
    let param_scale = crv_ivl_size / map_ivl_size;

    // Map parameter to unitized range accounting for bReverseOrientation
    let d_min = interval.min();
    let d_max = interval.max();

    let t = if reverse {
        (d_max - parameter) / (d_max - d_min)
    } else {
        (parameter - d_min) / (d_max - d_min)
    };

    // Map parameter back to interval of the curve.
    let mut law_t = edge_map.evaluate(t);

    // Not upstream: within the law curve's own domain (its ends snapped within the parameter
    // tolerance, as below) the law is its curve. An extension an earlier evaluation past the
    // domain cached continues the curve there, but evaluated inside the domain it only
    // reproduces the curve to rounding (3e-15 where the curve is 0), which upstream reads
    // once the extension exists.
    let curve_ivl = law_curve.natural_interval();
    if extended_law.is_some() {
        let curve_tol = EFF_ZERO * (1.0 + curve_ivl.min().abs() + curve_ivl.max().abs());
        let mut on_curve = None;
        if curve_ivl.contains_value(law_t, 0.0) {
            on_curve = Some(law_t);
        } else if law_t < curve_ivl.min() && law_t + curve_tol > curve_ivl.min() {
            on_curve = Some(curve_ivl.min());
        } else if law_t > curve_ivl.max() && law_t - curve_tol < curve_ivl.max() {
            on_curve = Some(curve_ivl.max());
        }
        if let Some(at) = on_curve {
            return law_values(law_curve, at, param_scale, reverse);
        }
    }

    // when parameter is beyond current range
    let mut new_extension = None;
    if !ivl.contains_value(law_t, 0.0) {
        // select param space tolerance
        let scaled_tol = EFF_ZERO * (1.0 + ivl.min().abs() + ivl.max().abs());

        // Try to snap to begin point.
        if law_t < ivl.min() && law_t + scaled_tol > ivl.min() {
            law_t = ivl.min();
        }

        // Try to snap to end point.
        if law_t > ivl.max() && law_t - scaled_tol < ivl.max() {
            law_t = ivl.max();
        }

        // when parameter is still beyond current range
        if !ivl.contains_value(law_t, 0.0) {
            // create an extension of the curve to the requested param point
            // But extend farther than requested, so that we won't have to do this too often.
            // This doubles the extension distance:
            let mut ext_param = if law_t < ivl.min() {
                law_t - (ivl.min() - law_t)
            } else {
                law_t + (law_t - ivl.max())
            };
            // But never do a really tiny extension: it might get snapped to the end,
            // and therefor not extended at all.  [Fillet 308]
            let len = ivl.length();
            if ext_param < ivl.min() {
                if ext_param > ivl.min() - len / 10.0 {
                    ext_param = ivl.min() - len / 10.0;
                }
            } else if ext_param < ivl.max() + len / 10.0 {
                ext_param = ivl.max() + len / 10.0;
            }

            // precise extension (otherwise it adds another length of sIvl);
            // C-infinity works better than G1_G2.  [B551]
            // The law is the function x(t) of its parameter, so it is continued as one and
            // never wrapped round as a closed curve (#2706: upstream's CreateExtendedCurve
            // tests the curve for G1 closure, which fails on a law that is one point).
            new_extension = Some(law.create_continued_curve(ext_param)?);
        } // end need to extend fillet-radius function check after snapping to endPoints
    } // end need to extend fillet-radius function check

    if let Some(extension) = new_extension {
        // save and use the extended curve (the previous one is dropped)
        *extended_law = extension;
        if extended_law.is_none() {
            // create_extended_curve found the parameter inside the NURB's own bounds
            // (Ok(None)), which needs natural_interval and those bounds to disagree;
            // upstream would dereference the NULL curve here
            return Err(null_defect(
                OP_EVAL,
                "continuing the radius law past its curve gave no curve: the continuation is \
                 asked only for a parameter outside the law curve's natural interval, which \
                 lies inside its NURB bounds, so it always builds one",
            ));
        }
    }
    let law = extended_law.as_ref().unwrap_or(law_curve);
    let values = law_values(law, law_t, param_scale, reverse)?;

    // A law continued past its curve's ends is its end span's polynomial (#2706). Where
    // that overflows, the radius is one the solver cannot use: it is refused, naming the
    // station, rather than passed on. A continued radius that is finite is passed on even
    // when it is zero or below: past the edge's ends the solver only traces the round's
    // run-on, which the end faces trim away, and the round of a law positive along its
    // edge builds whatever its continuation does out there.
    let continued = !curve_ivl.contains_value(law_t, 0.0);
    if continued && !values.iter().all(|v| v.is_finite()) {
        let [radius, _, _] = values;
        return Err(round_room::refused(
            OP_EVAL,
            RoundRefusal::LawRadiusUnusable {
                at: (parameter - d_min) / (d_max - d_min),
                radius,
            },
        ));
    }
    Ok(values)
}

/// The radius and its first two derivatives by the edge parameter, from `law` at `law_t`
/// (`param_scale`: the edge interval's length over the edge map's; `reverse`: the law runs
/// from the interval's end).
fn law_values(law: &BSplineCurve, law_t: f64, param_scale: f64, reverse: bool) -> Result<[f64; 3]> {
    let pv = law.evaluate(law_t, 2, true, true)?;
    let x = |i: usize| {
        pv.get(i).map(|v| v.x).ok_or_else(|| {
            SolidError::blend(
                OP_EVAL,
                BlendFailure::Defect {
                    why: "the radius law's evaluation returned fewer than the value and two \
                          derivatives it was asked for, which a B-spline evaluation always \
                          returns",
                },
            )
        })
    };

    let value = x(0)?;
    let mut deriv1 = x(1)? / param_scale;
    if reverse {
        deriv1 = -deriv1;
    }
    let deriv2 = x(2)? / (param_scale * param_scale);

    Ok([value, deriv1, deriv2])
}

// ---- SmFilletErrorInfo ---------------------------------------------------------------------

/// `SM_TBLOCK_SIZE`: the size of the error-info text buffers.
const TBLOCK_SIZE: usize = 1024;

/// `smos_sprintf(buffer, "%s", text)`: `snprintf` into an `SM_TBLOCK_SIZE` buffer keeps
/// at most 1023 bytes (cut back to a character boundary here); a null `text` prints
/// glibc's `(null)`.
fn tblock_text(text: Option<&str>) -> String {
    let text = text.unwrap_or("(null)");
    let mut end = text.len().min(TBLOCK_SIZE - 1);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_owned()
}

/// `SmTArray::AddUnique`.
fn add_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

impl<O: Copy + PartialEq> ErrorInfo<O> {
    /// `SmFilletErrorInfo(pFilletExec)`: the `set()` defaults with the executive.
    #[must_use]
    pub fn new(executive: Option<O>) -> Self {
        Self {
            executive,
            ..Self::default()
        }
    }

    /// `NoteError(eErrorCode, cComment)`: a generic error; a null comment keeps the old
    /// one.
    pub fn note_error(&mut self, code: FilletErrorType, comment: Option<&str>) {
        self.code = code as i32;
        // (not upstream: this overload names no site)
        self.no_room_without_site = true;
        self.corner_cause = None;
        if comment.is_some() {
            self.comment = tblock_text(comment);
        }
    }

    /// `NoteError(pBadEdge, eStatus, eErrorCode, cComment)`: an error at a filleted edge;
    /// nothing for a null edge.
    pub fn note_edge_error(
        &mut self,
        edge: Option<O>,
        status: FilStatus,
        code: FilletErrorType,
        comment: Option<&str>,
    ) {
        if edge.is_none() {
            return;
        }
        self.edge = edge;
        self.code = code as i32;
        self.no_room_without_site = false;
        self.corner_cause = None;
        self.status = status as i32;
        self.comment = tblock_text(comment);
    }

    /// `NoteError(pBadVert, eVertexStatus, eErrorCode, cComment)`: an error at a filleted
    /// vertex; nothing for a null vertex.
    ///
    /// The pinned overload reads the vertex number and records nothing (the issue #1469
    /// defect). This stores the vertex, its point, the status, the code and the comment;
    /// the executive calls it for a corner no corner type handles (WR-513, #1469).
    /// `location` is the vertex point the caller resolved (the fork's corrected overload
    /// reads it from `pBadVert->GetPoint()`); a null comment keeps the old one, as its
    /// `if (cComment != NULL)` guard does.
    pub fn note_vertex_error(
        &mut self,
        vertex: Option<O>,
        location: Option<Point3>,
        status: FilStatus,
        code: FilletErrorType,
        comment: Option<&str>,
    ) {
        if vertex.is_none() {
            return;
        }
        self.vertex = vertex;
        self.location = location;
        self.code = code as i32;
        self.no_room_without_site = false;
        // (not upstream: an earlier vertex's cause is not this one's)
        self.corner_cause = None;
        self.status = status as i32;
        if comment.is_some() {
            self.comment = tblock_text(comment);
        }
    }

    /// `NoteError(eErrorCode, eEdgeStatus, pFilletedEdge, pSideFace, pFilletEdge,
    /// pFilletSurface, cComment)`: merging a fillet edge into a target face failed.
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_merge_error(
        &mut self,
        code: FilletErrorType,
        status: FilStatus,
        filleted_edge: Option<O>,
        side_face: Option<O>,
        fillet_edge: Option<O>,
        surface: Option<O>,
        comment: Option<&str>,
    ) {
        self.code = code as i32;
        self.no_room_without_site = false;
        self.corner_cause = None;
        self.status = status as i32;
        self.edge = filleted_edge;
        self.side_face = side_face;
        add_unique(&mut self.edges, fillet_edge);
        add_unique(&mut self.surfaces, surface);
        self.comment = tblock_text(comment);
    }

    /// `NoteError(eErrorCode, eCornerType, eFilletStatus, cCornerName, pFilletedVertex,
    /// pFilletSurface1, pFilletSurface2, pStartFV, pEndFV, cComment)`: an error at a
    /// fillet corner (two fillet surfaces failed to intersect, for one).
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_corner_error(
        &mut self,
        code: FilletErrorType,
        corner_type: FilletCornerType,
        status: FilStatus,
        corner_name: Option<&str>,
        vertex: Option<O>,
        surfaces: [Option<O>; 2],
        fillet_vertices: [Option<O>; 2],
        comment: Option<&str>,
    ) {
        self.code = code as i32;
        self.no_room_without_site = false;
        self.corner_cause = None;
        self.status = status as i32;
        self.corner_type = corner_type;
        self.vertex = vertex;
        let [surface1, surface2] = surfaces;
        add_unique(&mut self.surfaces, surface1);
        add_unique(&mut self.surfaces, surface2);
        self.fillet_vertices = fillet_vertices;
        self.comment = tblock_text(comment);
        self.entity_name = tblock_text(corner_name);
    }

    /// `NoteError(eErrorCode, eFilletStat, eFEType, pFilletEdge, cEdgeName, cComment)`:
    /// an error at a fillet edge (of the fillet B-rep, not the target).
    pub fn note_fillet_edge_error(
        &mut self,
        code: FilletErrorType,
        status: FilStatus,
        edge_type: FilletEdgeType,
        fillet_edge: Option<O>,
        edge_name: Option<&str>,
        comment: Option<&str>,
    ) {
        self.code = code as i32;
        self.no_room_without_site = false;
        self.corner_cause = None;
        self.status = status as i32;
        self.edge_type = edge_type as i32;
        add_unique(&mut self.edges, fillet_edge);
        self.comment = tblock_text(comment);
        self.entity_name = tblock_text(edge_name);
    }

    /// `NoteError(eErrorCode, eFilletStatus, pFilletedEdge, rapFilSurfs, rapFilCurvs,
    /// rapFilEdges, rTsectPos, cComment)`: an error along a filleted edge (the base
    /// surfaces failed to intersect, for one).
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_intersection_error(
        &mut self,
        code: FilletErrorType,
        status: FilStatus,
        filleted_edge: Option<O>,
        surfaces: &[Option<O>],
        curves: &[Option<O>],
        fillet_edges: &[Option<O>],
        location: Point3,
        comment: Option<&str>,
    ) {
        self.code = code as i32;
        self.no_room_without_site = false;
        self.corner_cause = None;
        self.status = status as i32;
        self.edge_type = FilletEdgeType::Unknown as i32; // (it's not a fillet edge)
        self.edge = filleted_edge;
        for &surface in surfaces {
            add_unique(&mut self.surfaces, surface);
        }
        for &curve in curves {
            add_unique(&mut self.curves, curve);
        }
        for &edge in fillet_edges {
            add_unique(&mut self.edges, edge);
        }
        self.location = Some(location);
        self.comment = tblock_text(comment);
    }
}

// ---- SmFilletExecutive: the object ---------------------------------------------------------

/// The live objects read or written by `LoadFilletSolver`.
///
/// A production session can load its concrete solvers without implementing unrelated
/// executive operations. Full adapters retain their behavior through delegation.
pub trait SolverLoadingAccess<O: ClassObject + SolutionObject + Ord> {
    /// The retained concrete solver's mutable base.
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_solver_base_mut(
        &mut self,
        solver: O,
    ) -> Result<&mut crate::blend::fillet_solver::p1::FilletSolver>;
    /// Actual `GetSurface(rail)`, including geometry-backed surfaces.
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_solver_has_surface(&self, solver: O, rail: usize) -> Result<bool>;
    /// Actual edge knots whose curve-cache continuity is G1, in order.
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_edge_g1_knots(&mut self, k: &Kernel, edge: O) -> Result<Vec<f64>>;
    /// Actual `GetEdgeuse(rail)` of the retained solver.
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_solver_edgeuse(&self, solver: O, rail: usize) -> Result<Option<O>>;
    /// The edge use's owning edge.
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_edgeuse_edge(&self, edgeuse: O) -> Result<Option<O>>;
    /// The edge use's start vertex (a null vertex stays null).
    ///
    /// # Errors
    /// Caller object resolution or the delegated native query failure.
    fn load_edgeuse_vertex(&self, edgeuse: O) -> Result<Option<O>>;
}

impl<O, A> SolverLoadingAccess<O> for A
where
    O: ClassObject + SolutionObject + Ord,
    A: ExecutiveAccess<O> + ?Sized,
{
    fn load_solver_base_mut(
        &mut self,
        solver: O,
    ) -> Result<&mut crate::blend::fillet_solver::p1::FilletSolver> {
        ExecutiveAccess::solver_base_mut(self, solver)
    }
    fn load_solver_has_surface(&self, solver: O, rail: usize) -> Result<bool> {
        ExecutiveAccess::solver_has_surface(self, solver, rail)
    }
    fn load_edge_g1_knots(&mut self, k: &Kernel, edge: O) -> Result<Vec<f64>> {
        ExecutiveAccess::edge_g1_knots(self, k, edge)
    }
    fn load_solver_edgeuse(&self, solver: O, rail: usize) -> Result<Option<O>> {
        ExecutiveAccess::solver_edgeuse(self, solver, rail)
    }
    fn load_edgeuse_edge(&self, edgeuse: O) -> Result<Option<O>> {
        ExecutiveAccess::edgeuse_edge(self, edgeuse)
    }
    fn load_edgeuse_vertex(&self, edgeuse: O) -> Result<Option<O>> {
        ExecutiveAccess::edgeuse_vertex(self, edgeuse)
    }
}

/// The objects `SmFilletExecutive(crContext, pTargetBrep)` allocates, made by the owner of
/// the handles ([`ExecutiveAccess::new_executive_objects`]).
#[derive(Debug, Clone, Copy)]
pub struct ExecutiveObjects<O> {
    /// `this`, as `m_sErrorInfo.m_pFilExec` records it.
    pub executive: O,
    /// `m_pPseudoBrep`: a new `SmFilletBrep` with editing enabled.
    pub pseudo_brep: O,
    /// `m_pAttributeE`: a new `SmAttribute(SM_AI_ALL_FILLET_EDGES,
    /// SM_AB_STANDALONE_REFERENCE)`.
    pub edge_attribute: O,
}

/// The least radius or chamfer width [`is_radius_supported`] takes, in B-rep tolerances.
pub(crate) const SUPPORTED_TOLERANCES: f64 = 8.0;

/// `SmFilletExecutive::IsRadiusSupported`: `false` for a radius or chamfer width below
/// [`SUPPORTED_TOLERANCES`] (8) times the B-rep tolerance `brep_tol` (below that, some
/// fillets come out non-manifold, crash or hang), and for NaN.
#[must_use]
pub fn is_radius_supported(radius: f64, brep_tol: f64) -> bool {
    radius >= SUPPORTED_TOLERANCES * brep_tol * (1.0 - EFF_ZERO_SQRT)
}

impl<O: ClassObject + SolutionObject + Ord> FilletExecutive<O> {
    /// `SmFilletExecutive(crContext, pTargetBrep)`: no fillet B-rep, empty lists and
    /// maps, the upstream switch defaults, the `SmMerge(crContext)` intersector
    /// (`SM_EFF_ZERO_SQ`, 30 degrees) ignoring tangency, and the error info pointing
    /// back at the executive.
    #[must_use]
    pub fn new(target: Option<O>, objects: ExecutiveObjects<O>) -> Self {
        let mut intersector =
            TopologyIntersector::new(None, None, EFF_ZERO_SQ, 30.0 * (PI / 180.0));
        intersector.ignore_tangency = true;
        Self {
            target,
            fillet: None,
            corners: Vec::new(),
            solvers: Vec::new(),
            topo_edges: Vec::new(),
            edge_attribute: Some(objects.edge_attribute),
            initialized: false,
            options: ExecutionOptions::default(),
            error: ErrorInfo::new(Some(objects.executive)),
            intersector,
            intersection_edges: Vec::new(),
            intersection_vertices: Vec::new(),
            law_sequence_edges: Vec::new(),
            pseudo_brep: Some(objects.pseudo_brep),
            surface_generators: Vec::new(),
            filleted_vertices: Vec::new(),
            vertex_corner_map: BTreeMap::new(),
            edgeuse_solver_map: BTreeMap::new(),
            self_intersection_handler: None,
            mark_corner_patches: false,
            cliff_overflow: false,
            continued_cliffs: BTreeMap::new(),
            open_ends: Vec::new(),
            overflow_first: false,
            classify_only: false,
            roll_over_pass: false,
            overflow_edges: Vec::new(),
            mitred_edges: Vec::new(),
            fan_split_points: Vec::new(),
            earlier_pass_faces: Vec::new(),
            fit_radius: -1.0,
            fit_edge: None,
            fit_kind: super::p3::FitKind::Radius,
            fit_setback: -1.0,
            rollover_adjusting: false,
        }
    }

    /// `LoadFilletSolver`: retain the solver, its actual executive binding and the
    /// incident edge uses of its vertices, preserving native insertion order.
    ///
    /// # Errors
    /// Missing offset surfaces, unresolved caller objects, or a native undefined
    /// vertex-array read when an absent rail reaches an existing vertex entry.
    /// Earlier native mutations remain visible on a later error.
    pub fn load_fillet_solver<A: SolverLoadingAccess<O> + ?Sized>(
        &mut self,
        k: &Kernel,
        access: &mut A,
        solver: O,
    ) -> Result<()> {
        const OP: &str = "blend::fillet_executive::p1::load_fillet_solver";
        for rail in 0..2 {
            if !access.load_solver_has_surface(solver, rail)? {
                return Err(null_defect(
                    OP,
                    "a solver to load has no surface for a rail: the solver set-up gives each \
                     rail the offset of its face's surface before the solver is loaded",
                ));
            }
        }
        if let Some(edgeuse) = access.load_solver_edgeuse(solver, 0)? {
            let edge = access
                .load_edgeuse_edge(edgeuse)?
                .ok_or_else(|| SolidError::invalid_input(OP, "edge use without edge"))?;
            for knot in access.load_edge_g1_knots(k, edge)? {
                access.load_solver_base_mut(solver)?.g1_knots.push(knot);
            }
        }
        self.solvers.push(solver);
        access
            .load_solver_base_mut(solver)?
            .set_fillet_executive(Some(crate::blend::fillet_solver::p1::FilletExecutiveRef));
        let mut edgeuses = [None; 2];
        // Outer None is an unwritten native pVerts entry; inner None is a null vertex.
        let mut vertices = [None; 2];
        for (rail, (edgeuse_slot, vertex_slot)) in
            edgeuses.iter_mut().zip(vertices.iter_mut()).enumerate()
        {
            let edgeuse = access.load_solver_edgeuse(solver, rail)?;
            if let Some(edgeuse) = edgeuse {
                self.edgeuse_solver_map.insert(edgeuse, solver);
                *vertex_slot = Some(access.load_edgeuse_vertex(edgeuse)?);
            }
            *edgeuse_slot = edgeuse;
        }
        let first_edgeuse_present = edgeuses.first().is_some_and(Option::is_some);
        for (edgeuse, vertex_entry) in edgeuses.into_iter().zip(vertices) {
            let mut found = false;
            for &vertex in &self.filleted_vertices {
                let current = vertex_entry.ok_or_else(|| {
                    SolidError::invalid_input(
                        OP,
                        "native pVerts entry is uninitialized (absent solver rail)",
                    )
                })?;
                if current == vertex {
                    found = true;
                    let entry = self
                        .vertex_corner_map
                        .get_mut(&vertex)
                        .ok_or_else(|| null_defect(OP, NO_CORNER_ENTRY))?;
                    let super::p3::VertexEntry::SolverEdgeuses(pending) = entry else {
                        return Err(SolidError::invalid_input(
                            OP,
                            "native pending list has already been replaced by a corner",
                        ));
                    };
                    let edgeuse = edgeuse.ok_or_else(|| {
                        SolidError::invalid_input(
                            OP,
                            "native pending array would read an absent edge use",
                        )
                    })?;
                    let edge = access.load_edgeuse_edge(edgeuse)?;
                    let mut coincident = false;
                    for &pending_edgeuse in pending.iter() {
                        if edge == access.load_edgeuse_edge(pending_edgeuse)? {
                            coincident = true;
                            break;
                        }
                    }
                    if !coincident {
                        pending.push(edgeuse);
                    }
                    break;
                }
            }
            if !found && first_edgeuse_present {
                let vertex = vertex_entry.ok_or_else(|| {
                    SolidError::invalid_input(
                        OP,
                        "native pVerts entry is uninitialized (absent solver rail)",
                    )
                })?;
                let edgeuse = edgeuse.ok_or_else(|| {
                    SolidError::invalid_input(
                        OP,
                        "native pending array would store an absent edge use",
                    )
                })?;
                self.filleted_vertices.push(vertex);
                self.vertex_corner_map.insert(
                    vertex,
                    super::p3::VertexEntry::SolverEdgeuses(vec![edgeuse]),
                );
            }
        }
        Ok(())
    }

    /// `AddFilletSurfaceGenerator(pFSG)`: the executive owns the generator from now on.
    pub fn add_fillet_surface_generator(&mut self, generator: O) {
        self.surface_generators.push(generator);
    }

    /// `RemoveFromTopoEdges(pTopoEdge)`: drop the first entry equal to `topo_edge`.
    pub fn remove_from_topo_edges(&mut self, topo_edge: Option<O>) {
        if let Some(index) = self.topo_edges.iter().position(|&e| e == topo_edge) {
            self.topo_edges.remove(index);
        }
    }

    /// `SetDoGlobalMerge`.
    pub fn set_do_global_merge(&mut self, value: bool) {
        self.options.global_merge = value;
    }

    /// `SetDoTrimming`.
    pub fn set_do_trimming(&mut self, value: bool) {
        self.options.trimming = value;
    }

    /// `SetMarkCornerPatches` (the fork's, tangency-labs/smlib `60af574`): before
    /// `DoFilleting`.
    pub fn set_mark_corner_patches(&mut self, value: bool) {
        self.mark_corner_patches = value;
    }

    /// `SetOverflowFirst` (the fork's, WR-634, tangency-labs/smlib@241f7ba): before
    /// `CreateFilletBrep`.
    pub fn set_overflow_first(&mut self, value: bool) {
        self.overflow_first = value;
    }

    /// `AddEarlierPassFace` (the fork's, tangency-labs/smlib@9822462, smlib#130): a face
    /// an earlier pass of the same blend made (the rounds that overflow go first).
    pub fn add_earlier_pass_face(&mut self, face: O) {
        self.earlier_pass_faces.push(face);
    }

    /// `IsEarlierPassFace` (the fork's, tangency-labs/smlib@9822462): whether `face` is
    /// one an earlier pass of the same blend made ([`Self::add_earlier_pass_face`]).
    pub fn is_earlier_pass_face(&self, face: &O) -> bool {
        self.earlier_pass_faces.contains(face)
    }

    /// `SetClassifyOnly` (the fork's, WR-634, tangency-labs/smlib@241f7ba): before
    /// `CreateFilletBrep`.
    pub fn set_classify_only(&mut self, value: bool) {
        self.classify_only = value;
    }

    /// Not upstream (#10876): the session is the blend corner's Roll-over's second pass
    /// ([`Self::roll_over_pass`]); before `CreateFilletBrep`.
    pub fn set_roll_over_pass(&mut self, value: bool) {
        self.roll_over_pass = value;
    }

    /// `GetOverflowEdges` (the fork's, WR-634, tangency-labs/smlib@241f7ba): the edges of
    /// the blends that overflow, when `CreateFilletBrep` stopped with
    /// `FilletErrorType::OverflowFirst`; empty otherwise.
    #[must_use]
    pub fn overflow_edges(&self) -> &[O] {
        &self.overflow_edges
    }

    /// `GetMitredEdges` (the fork's, WR-634, tangency-labs/smlib@9ba2b12): when
    /// `CreateFilletBrep` stopped with `FilletErrorType::OverflowFirst`, the edges of each
    /// two blends mitred at a face's concave corner, two by two; empty otherwise.
    #[must_use]
    pub fn mitred_edges(&self) -> &[O] {
        &self.mitred_edges
    }

    /// `SetSelfIntersectionHandler`.
    pub fn set_self_intersection_handler(&mut self, handler: Option<O>) {
        self.self_intersection_handler = handler;
    }

    /// `GetFilletCornerOfVertex(pVertex)`: the corner at `vertex`, `None` when there is
    /// none.
    ///
    /// # Errors
    /// A pending solver list is not a completed corner (native UB-209).
    pub fn fillet_corner_of_vertex(&self, vertex: O) -> Result<Option<O>> {
        match self.vertex_corner_map.get(&Some(vertex)) {
            None => Ok(None),
            Some(super::p3::VertexEntry::Corner(corner)) => Ok(Some(*corner)),
            Some(super::p3::VertexEntry::SolverEdgeuses(_)) => Err(SolidError::invalid_input(
                "blend::fillet_executive::p1::fillet_corner_of_vertex",
                "vertex still contains a pending solver list",
            )),
        }
    }

    /// `GetFilletSolverOfEdgeuse(pEdgeuse)`: the solver of `edgeuse`, `None` when there
    /// is none.
    #[must_use]
    pub fn fillet_solver_of_edgeuse(&self, edgeuse: O) -> Option<O> {
        self.edgeuse_solver_map.get(&edgeuse).copied()
    }

    /// `GetFilletSolverOfEdge(pEdge)`: the solver of the first edge use of `edge` that
    /// has one.
    ///
    /// # Errors
    ///
    /// Those of [`ExecutiveAccess::edge_edgeuses`].
    pub fn fillet_solver_of_edge<A>(&self, access: &A, edge: O) -> Result<Option<O>>
    where
        A: ExecutiveAccess<O> + ?Sized,
    {
        self.fillet_solver_of_edge_with(edge, |e| access.edge_edgeuses(e))
    }

    /// Closure-backed form of [`FilletExecutive::fillet_solver_of_edge`].
    ///
    /// # Errors
    ///
    /// Those of `edgeuses_of`.
    pub fn fillet_solver_of_edge_with(
        &self,
        edge: O,
        mut edgeuses_of: impl FnMut(O) -> Result<Vec<O>>,
    ) -> Result<Option<O>> {
        Ok(edgeuses_of(edge)?
            .into_iter()
            .find_map(|eu| self.fillet_solver_of_edgeuse(eu)))
    }

    /// `NoteFilletError(eErrorType, pFilletEdge, cComment)`: an error at a fillet edge,
    /// with the edge's name, type and status from the adapter.
    ///
    /// # Errors
    ///
    /// Those of [`ExecutiveAccess::fillet_edge_note`] and
    /// [`FilletExecutive::note_fillet_edge`].
    pub fn note_fillet_error<A>(
        &mut self,
        access: &A,
        code: FilletErrorType,
        fillet_edge: O,
        comment: Option<&str>,
    ) -> Result<()>
    where
        A: ExecutiveAccess<O> + ?Sized,
    {
        let note = access.fillet_edge_note(fillet_edge)?;
        self.note_fillet_edge(code, fillet_edge, note, comment)
    }

    /// The body of [`FilletExecutive::note_fillet_error`] given the fillet edge's
    /// `GetName`, `GetFilletEdgeType()` and `GetStatus()`.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for a fillet edge type `GetName` writes no name for
    /// (upstream then prints an uninitialised buffer).
    pub fn note_fillet_edge(
        &mut self,
        code: FilletErrorType,
        fillet_edge: O,
        (name, edge_type, status): (Option<&'static str>, FilletEdgeType, FilStatus),
        comment: Option<&str>,
    ) -> Result<()> {
        let name = name.ok_or(SolidError::InvalidInput {
            operation: OP_NOTE,
            reason: "fillet edge type without a name (uninitialised name upstream)",
        })?;
        self.error.note_fillet_edge_error(
            code,
            status,
            edge_type,
            Some(fillet_edge),
            Some(name),
            comment,
        );
        Ok(())
    }

    /// `NoteFilletError(eErrorCode, eFilletStatus, pFilletedEdge, pTargetFace,
    /// pFilletEdge, pFilletSurface, cComment)`: [`ErrorInfo::note_merge_error`].
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_fillet_merge_error(
        &mut self,
        code: FilletErrorType,
        status: FilStatus,
        filleted_edge: Option<O>,
        target_face: Option<O>,
        fillet_edge: Option<O>,
        surface: Option<O>,
        comment: Option<&str>,
    ) {
        self.error.note_merge_error(
            code,
            status,
            filleted_edge,
            target_face,
            fillet_edge,
            surface,
            comment,
        );
    }

    /// `NoteFilletError(eErrorType, eCornerType, eFilletStat, sCornerName, ...)`:
    /// [`ErrorInfo::note_corner_error`].
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_fillet_corner_error(
        &mut self,
        code: FilletErrorType,
        corner_type: FilletCornerType,
        status: FilStatus,
        corner_name: Option<&str>,
        vertex: Option<O>,
        surfaces: [Option<O>; 2],
        fillet_vertices: [Option<O>; 2],
        comment: Option<&str>,
    ) {
        self.error.note_corner_error(
            code,
            corner_type,
            status,
            corner_name,
            vertex,
            surfaces,
            fillet_vertices,
            comment,
        );
    }

    /// `NoteFilletError(eErrorType, eFilletStat, pFilletedEdge, rapFilSurfs, ...)`:
    /// [`ErrorInfo::note_intersection_error`].
    #[allow(clippy::too_many_arguments)] // upstream's overload
    pub fn note_fillet_intersection_error(
        &mut self,
        code: FilletErrorType,
        status: FilStatus,
        filleted_edge: Option<O>,
        surfaces: &[Option<O>],
        curves: &[Option<O>],
        fillet_edges: &[Option<O>],
        location: Point3,
        comment: Option<&str>,
    ) {
        self.error.note_intersection_error(
            code,
            status,
            filleted_edge,
            surfaces,
            curves,
            fillet_edges,
            location,
            comment,
        );
    }
}

/// What the owner's `SmFilletCorner::Create` factory did for one vertex.
///
/// `SmFilletCorner::Create` returns a corner pointer or null; the null case is split
/// here so an owner that can resolve the vertex's point can feed the opt-in vertex
/// error note without changing the existing factory signature.
#[derive(Debug, Clone)]
pub enum CornerCreation<O> {
    /// The factory created a corner of this identity.
    Created(O),
    /// No corner type handles the vertex. `location` is its point when the owner could
    /// resolve it; the fork's corrected overload reads it from the vertex.
    Unsupported {
        /// The vertex's point when the owner resolved it.
        location: Option<Point3>,
        /// The error of the blend corner's classification that failed at the vertex, where
        /// one did (not the fork's): the executive keeps it with its note of the vertex
        /// ([`ErrorInfo::unsupported_corner_cause`]).
        cause: Option<SolidError>,
    },
    /// The fork's (WR-697, tangency-labs/smlib e647dac): a corner the blend corner
    /// refuses with its reason (`SmBlendCorner::Classify`: a Swept turn the ball cannot
    /// pass, or one not built yet). The executive notes it at the vertex, keeps it over
    /// any later "Corner case not implemented", and fails once every corner is made.
    Refused {
        /// The vertex's point when the owner resolved it.
        location: Option<Point3>,
        /// The refusal's `SmFilletErrorType`.
        error: FilletErrorType,
        /// Its reason.
        comment: String,
        /// The blended edge no size builds (the fork's `NoteFitRadius(0.0, edge)`), noted
        /// before the refusal.
        fit_edge: Option<O>,
        /// The size of `fit_edge`'s blend that builds and what it sizes, where one does
        /// (the chamfer event's, WR-716); `None` notes 0, no size.
        fit: Option<(f64, crate::blend::fillet_executive::FitKind)>,
        /// Not the fork's: the refusal as data where the corner names one (a Swept turn's
        /// side edge the ball cannot pass,
        /// [`crate::blend::blend_refusal::BlendRefusal::SweptTurnPastSharpEdge`]), which the
        /// operation's failure carries.
        refusal: Option<crate::blend::blend_refusal::BlendRefusal>,
    },
}

impl<O: ClassObject + SolutionObject + Ord> FilletExecutive<O> {
    /// `SmFilletExecutive::CreateFilletCorners`: create corners in the native
    /// filleted-vertex order using the owner's actual corner factory and store.
    ///
    /// `create` borrows the live executive and pending edge-use list. It returns
    /// the identity of the corner it allocated, or `None` for an unsupported
    /// corner. Successful corners replace pending entries; unsupported corners
    /// remain pending. The optional error info is assigned only after the loop.
    ///
    /// This keeps the original factory shape. An owner that can resolve a missing
    /// vertex's point uses [`Self::create_fillet_corners_recording_vertex_errors`].
    ///
    /// # Errors
    ///
    /// A missing pending entry is `SM_ERR_NULL_POINTER`, matching native `NER`.
    /// An already completed entry is `InvalidInput`: native would cast a corner
    /// to the pending edge-use array. Factory errors preserve completed prefixes
    /// and leave the optional error info untouched. Null vertices are passed to
    /// the owner, whose actual factory must reject the invalid topology.
    pub fn create_fillet_corners(
        &mut self,
        k: &Kernel,
        mut create: impl FnMut(&Kernel, &Self, Option<O>, &[O]) -> Result<Option<O>>,
        error_info: Option<&mut ErrorInfo<O>>,
    ) -> Result<()> {
        self.create_fillet_corners_recording_vertex_errors(
            k,
            |k, executive, vertex, pending| {
                Ok(match create(k, executive, vertex, pending)? {
                    Some(corner) => CornerCreation::Created(corner),
                    None => CornerCreation::Unsupported {
                        location: None,
                        cause: None,
                    },
                })
            },
            error_info,
        )
    }

    /// [`Self::create_fillet_corners`] with the vertex's point supplied on an
    /// unsupported corner, so the executive can retain the fields written by the fork's
    /// corrected vertex `NoteError` overload (WR-513, #1469).
    ///
    /// The pinned `CreateFilletCorners` records nothing for an unsupported corner. Here
    /// the executive records the vertex, its location, `SM_FIL_FAILURE`,
    /// `FilletErrorType::CornerUnsupported` and `"Corner case not implemented"` (the
    /// fork's note) and still keeps the pending entry: retaining the note does not change
    /// the operation's result or topology. A corner whose classification failed keeps that
    /// error with the note ([`ErrorInfo::unsupported_corner_cause`]; not the fork's).
    ///
    /// A [`CornerCreation::Refused`] corner (the fork's) is noted at its vertex with its own error and
    /// reason, no later unsupported corner's note replaces it, and the operation fails
    /// (`SM_ERR`) after the loop, once the error info is assigned (the fork's
    /// `bRefused` and `bMissingCorner`).
    ///
    /// # Errors
    ///
    /// Those of [`Self::create_fillet_corners`]; `SM_ERR` after a refused corner: the refusal
    /// of the corner last noted as data ([`SolidError::BlendRefused`]) where it has one, else
    /// [`BlendFailure::CornerRefused`].
    pub fn create_fillet_corners_recording_vertex_errors(
        &mut self,
        k: &Kernel,
        mut create: impl FnMut(&Kernel, &Self, Option<O>, &[O]) -> Result<CornerCreation<O>>,
        error_info: Option<&mut ErrorInfo<O>>,
    ) -> Result<()> {
        use crate::blend::fillet_executive::p3::VertexEntry;

        const OP: &str = "blend::fillet_executive::p1::FilletExecutive::create_fillet_corners";
        let mut refused = false;
        // the typed refusal of the corner last noted, whose note the error info keeps
        let mut typed = None;
        for &vertex in &self.filleted_vertices {
            let pending = match self.vertex_corner_map.get(&vertex) {
                Some(VertexEntry::SolverEdgeuses(edgeuses)) => edgeuses,
                Some(VertexEntry::Corner(_)) => {
                    return Err(SolidError::invalid_input(OP, "corner already created"));
                }
                None => return Err(null_defect(OP, NO_CORNER_ENTRY)),
            };
            match create(k, self, vertex, pending)? {
                CornerCreation::Created(corner) => {
                    self.corners.push(corner);
                    self.vertex_corner_map
                        .insert(vertex, VertexEntry::Corner(corner));
                }
                CornerCreation::Refused {
                    location,
                    error,
                    comment,
                    fit_edge,
                    fit,
                    refusal,
                } => {
                    // `note_vertex_error` notes nothing for a null vertex
                    if vertex.is_some() {
                        typed = refusal;
                    }
                    // NoteFitRadius(0.0, edge), or the size that builds where one does
                    if let Some(edge) = fit_edge {
                        let (size, kind) =
                            fit.unwrap_or((0.0, crate::blend::fillet_executive::FitKind::Radius));
                        self.fit_radius = size;
                        self.fit_edge = Some(edge);
                        self.fit_kind = kind;
                    }
                    self.error.note_vertex_error(
                        vertex,
                        location,
                        FilStatus::Failure,
                        error,
                        Some(&comment),
                    );
                    refused = true;
                }
                CornerCreation::Unsupported { location, cause } => {
                    // `note_vertex_error` notes nothing for a null vertex, so the note is
                    // made exactly when it was before; the null-vertex test only keeps the
                    // cause off an earlier vertex's note, which it does not explain
                    if !refused && vertex.is_some() {
                        self.error.note_vertex_error(
                            vertex,
                            location,
                            FilStatus::Failure,
                            FilletErrorType::CornerUnsupported,
                            Some("Corner case not implemented"),
                        );
                        self.error.corner_cause = cause;
                    }
                }
            }
        }
        if let Some(info) = error_info {
            info.assign(&self.error);
        }
        if refused {
            return Err(match typed {
                Some(refusal) => refusal.error(OP, crate::error::SM_ERR),
                None => SolidError::blend(OP, BlendFailure::CornerRefused),
            });
        }
        Ok(())
    }

    /// `SmFilletExecutive::SetBevelCorner`: makes the corner of `vertex` a bevel
    /// (`SetBevel(TRUE)`) through `set_bevel`, the owner's access to its corner
    /// objects.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` ([`SolidError::null_pointer`]) when `vertex` has no entry
    /// (`NER`); [`SolidError::InvalidInput`] when its entry is still the pending
    /// edge-use list (upstream casts the list to a corner); those of `set_bevel`.
    pub fn set_bevel_corner(
        &self,
        vertex: Option<O>,
        set_bevel: impl FnOnce(O) -> Result<()>,
    ) -> Result<()> {
        use crate::blend::fillet_executive::p3::VertexEntry;

        const OP: &str = "blend::fillet_executive::p1::FilletExecutive::set_bevel_corner";
        match self.vertex_corner_map.get(&vertex) {
            Some(VertexEntry::Corner(corner)) => set_bevel(*corner),
            Some(VertexEntry::SolverEdgeuses(_)) => Err(SolidError::invalid_input(
                OP,
                "no corner created for the vertex",
            )),
            None => Err(SolidError::blend(OP, BlendFailure::BevelVertexNotFilleted)),
        }
    }

    /// `SmFilletExecutive::CreateSmoothEdgeSequence(rSmoothSequence)` (`SmFilletExecutive.cpp:4704`):
    /// orients the edges of `sequence` into sequence order, trims each edge curve to its
    /// edge interval, rescales and translates intervals after the first so consecutive
    /// segments meet with C1 derivative continuity, joins all segments into one
    /// [`BSplineCurve`], updates any `CurveBasedFs` original curve / `VariableRadiusFs`
    /// law interval, and installs copies of the joined curve on every edge.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` when a solver has no primary edge use, an edge has no curve
    /// derived from `SmBSplineCurve`, or `CreateByJoining` fails (`NER(pCompCurve)`);
    /// those of the adapter and B-rep operations.
    pub fn create_smooth_edge_sequence<A>(
        &mut self,
        k: &mut Kernel,
        access: &mut A,
        sequence: &[O],
    ) -> Result<()>
    where
        A: SmoothSequenceAccess<O> + ?Sized,
    {
        const OP: &str =
            "blend::fillet_executive::p1::FilletExecutive::create_smooth_edge_sequence";
        if sequence.len() < 2 {
            return Ok(());
        }

        let mut edges = Vec::new();
        let mut shares_edge_curve = Vec::new();
        for &fs in sequence {
            let edge_id = access.smooth_solver_edge0_id(fs)?;
            let shares = match (
                access.smooth_solver_original_curve(fs)?,
                access.smooth_target_brep()?.edge(edge_id)?.curve.as_ref(),
            ) {
                (Some(orig), Some(edge_crv)) => orig.approx_eq(k, edge_crv)?,
                _ => false,
            };
            edges.push(edge_id);
            shares_edge_curve.push(shares);
        }
        let (mut bs_curves, turned) = access.smooth_with_target_mut(&edges, |target| {
            let mut starts = Vec::new();
            for &edge_id in &edges {
                starts.push(topo_edge::start_vertex(target, edge_id)?);
            }
            // fork 873c7c9 passes this on (SER)
            topo_edge::orient_edge_sequence(k, target, &edges)?;
            // Not upstream: the edges the orientation reversed, whose solvers' laws must run
            // back along their reversed curves to keep their radius where it was.
            let mut turned = Vec::new();
            for (&edge_id, start) in edges.iter().zip(&starts) {
                turned.push(topo_edge::start_vertex(target, edge_id)? != *start);
            }

            let mut prev_ivl = Extent1d::new();
            let mut curves = Vec::new();
            // `if (ii > 0)`: the edge before this one, read as `aEdges[ii-1]`
            let mut prev_edge: Option<EdgeId> = None;
            for &edge_id in &edges {
                let mut edge_ivl = topo_edge::interval(target, edge_id)?;
                let edge_tol = topo_edge::tolerance(target, edge_id)?;
                let mut tk = Kernel::new(&crate::kernel::KernelOptions {
                    tolerances: crate::kernel::Tolerances {
                        zone_tol_3d: edge_tol,
                        ..k.tolerances
                    },
                    ..crate::kernel::KernelOptions::default()
                });
                tk.seed = k.seed;
                tk.cancel.clone_from(&k.cancel);
                let mut trim_ivl = edge_ivl;
                let crv = edge_curve_mut(OP, target, edge_id)?;
                // fork 873c7c9 passes this on (SER)
                crv.trim(
                    &tk,
                    &mut trim_ivl,
                    crate::nurbs::b_spline_curve_n_lib::TrimMode::Notify,
                )?;

                if let Some(prev_edge_id) = prev_edge {
                    let prev_param1 = prev_ivl.max();
                    let curr_param0 = edge_ivl.min();
                    let prev_crv = edge_curve(OP, target, prev_edge_id)?;
                    let curr_crv = edge_curve(OP, target, edge_id)?;
                    // fork 873c7c9 passes these on (SER)
                    let prev_deriv = eval_first_deriv(k, prev_crv, prev_param1)?;
                    let curr_deriv = eval_first_deriv(k, curr_crv, curr_param0)?;
                    let prev_len = prev_deriv.length();
                    let curr_len = curr_deriv.length();

                    // Keep the Min of the current interval the same, scale its Max by the deriv length ratio.
                    let scale = curr_len / prev_len;
                    let scaled_end = edge_ivl.min() + scale * edge_ivl.length();
                    // fork 873c7c9 passes this on (SER)
                    edge_ivl.set_min_max(edge_ivl.min(), scaled_end)?;

                    // Domains are the right lengths, make sure they're consecutive.
                    if !crate::geom::tol::are_same(edge_ivl.min(), prev_ivl.max()) {
                        edge_ivl.translate(prev_ivl.max() - edge_ivl.min());
                    }

                    let crv = edge_curve_mut(OP, target, edge_id)?;
                    // fork 873c7c9 passes this on (SER)
                    crv.edit_parameterization(k, &edge_ivl)?;
                    topo_edge::set_interval(target, edge_id, &edge_ivl)?;
                }

                let curr_crv = edge_curve(OP, target, edge_id)?;
                curves.push(curve_as_bspline(curr_crv, OP, edge_id)?);
                prev_ivl = edge_ivl;
                prev_edge = Some(edge_id);
            }
            Ok((curves, turned))
        })?;

        for (&fs, &reversed) in sequence.iter().zip(&turned) {
            if reversed {
                access.smooth_reverse_solver_law(fs)?;
            }
        }

        for ((&fs, &edge_id), &shares) in sequence.iter().zip(&edges).zip(&shares_edge_curve) {
            if shares {
                if let Some(edited) = access.smooth_target_brep()?.edge(edge_id)?.curve.clone() {
                    access.smooth_set_solver_original_curve(fs, edited)?;
                }
            }
        }

        // fork 873c7c9 passes this on (SER) before the NER (WR-661)
        let comp_curve = BSplineCurve::create_by_joining(&mut bs_curves, None)?;

        for (ii, ((&fs, &edge_id), &shares)) in sequence
            .iter()
            .zip(&edges)
            .zip(&shares_edge_curve)
            .enumerate()
        {
            let new_curve = if ii == 0 {
                crate::curve::curve::Curve::from(comp_curve.clone())
            } else {
                crate::curve::curve::Curve::from(comp_curve.copy())
            };
            if shares {
                access.smooth_set_solver_original_curve(fs, new_curve.clone())?;
            }
            let ivl = topo_edge::interval(access.smooth_target_brep()?, edge_id)?;
            access.smooth_set_solver_law_interval(fs, ivl)?;
            access.smooth_set_edge_curve(k, edge_id, new_curve)?;
        }

        Ok(())
    }
}

/// The first derivative of `crv` at `param`; a failed evaluation is returned (upstream
/// ignores it and reads `SM_UNDEF_DOUBLE`; fork 873c7c9 passes it on, WR-661).
fn eval_first_deriv(
    k: &Kernel,
    crv: &crate::curve::curve::Curve,
    param: f64,
) -> Result<crate::math::Vec3> {
    let vals = crv.evaluate(k, param, 1, false, true)?;
    Ok(vals.get(1).copied().unwrap_or(crate::math::Vec3::UNDEF))
}

/// The B-spline form of `crv`, the curve of `edge` (upstream's `SmBSplineCurve` cast,
/// `NER` when the curve is not one).
fn curve_as_bspline(
    crv: &crate::curve::curve::Curve,
    op: &'static str,
    edge: EdgeId,
) -> Result<BSplineCurve> {
    use crate::curve::curve::CurveKind;
    let kind = match crv.kind() {
        CurveKind::BSpline(b) => return Ok(b.clone()),
        CurveKind::Line(l) => return Ok(l.base_with_nurb()?.into_owned()),
        CurveKind::Ellipse(e) => return Ok(e.base().clone()),
        CurveKind::Parabola(p) => return Ok(p.base().clone()),
        CurveKind::Hyperbola(h) => return Ok(h.base.clone()),
        other => other.name(),
    };
    Err(SolidError::blend_at(
        op,
        BlendFailure::SequenceCurveNotBSpline { kind },
        EntityRef::Edge(edge),
    ))
}

/// Live adapter operations used by `CollectTangentEdgeSequence` and
/// `CreateSmoothEdgeSequence`.
pub trait SmoothSequenceAccess<O: ClassObject + SolutionObject + Ord> {
    /// `pEdge->GetEdgeuses(sEdgeuses)` (used by `GetFilletSolverOfEdge`).
    ///
    /// # Errors
    /// Object resolution or topology query failures.
    fn smooth_edge_edgeuses(&self, edge: O) -> Result<Vec<O>>;
    /// `pFS->GetEdge()`: the target edge handle of `solver`.
    ///
    /// # Errors
    /// Object resolution or missing solver edge (`SM_ERR_NULL_POINTER`).
    fn smooth_solver_edge(&self, solver: O) -> Result<O>;
    /// `pFS->GetFilletCorner(index)`: corner of `solver`'s start (`0`) or end (`1`) vertex.
    ///
    /// # Errors
    /// Object resolution or pending corner-map failures.
    fn smooth_solver_corner(
        &self,
        executive: &FilletExecutive<O>,
        solver: O,
        index: usize,
    ) -> Result<Option<O>>;
    /// `pFS->GetOtherFilletCorner(corner)`: the corner at the opposite end of `solver`.
    ///
    /// # Errors
    /// Those of [`SmoothSequenceAccess::smooth_solver_corner`].
    fn smooth_solver_other_corner(
        &self,
        executive: &FilletExecutive<O>,
        solver: O,
        corner: O,
    ) -> Result<Option<O>> {
        let c0 = self.smooth_solver_corner(executive, solver, 0)?;
        let c1 = self.smooth_solver_corner(executive, solver, 1)?;
        if c0 == Some(corner) {
            Ok(c1)
        } else if c1 == Some(corner) {
            Ok(c0)
        } else {
            Ok(None)
        }
    }
    /// `pCorner->GetTangentFilletSolver(solver)`.
    ///
    /// # Errors
    /// Object resolution or continuity evaluation failures.
    fn smooth_corner_tangent_solver(
        &self,
        k: &Kernel,
        executive: &FilletExecutive<O>,
        corner: O,
        solver: O,
    ) -> Result<Option<O>>;
    /// Target `EdgeId` of `pFS->GetEdgeuse(0)->GetEdge()` for `CreateSmoothEdgeSequence`.
    ///
    /// # Errors
    /// Object resolution or missing edge use / edge (`SM_ERR_NULL_POINTER`).
    fn smooth_solver_edge0_id(&self, solver: O) -> Result<EdgeId>;
    /// Borrow the target `Brep` (`CreateSmoothEdgeSequence`).
    ///
    /// # Errors
    /// Missing target B-rep.
    fn smooth_target_brep(&self) -> Result<&Brep>;
    /// Mutate the target `Brep` during `OrientEdgeSequence`, `Trim`, `EditParameterization`,
    /// and `SetInterval`, invalidating any cached `CurveCache` for `edges`.
    ///
    /// # Errors
    /// Missing target B-rep or callback errors.
    fn smooth_with_target_mut<T>(
        &mut self,
        edges: &[EdgeId],
        f: impl FnOnce(&mut Brep) -> Result<T>,
    ) -> Result<T>;
    /// Set a joined curve on `edge` (`pE->SetCurve(pNewCurve, TRUE)`) and invalidate caches.
    ///
    /// # Errors
    /// Topology notification or B-rep mutation failures.
    fn smooth_set_edge_curve(
        &mut self,
        k: &mut Kernel,
        edge: EdgeId,
        curve: crate::curve::curve::Curve,
    ) -> Result<()>;
    /// `SM_CAST_PTR(SmCurveBasedFS, solver)->GetOriginalCurve()`.
    ///
    /// # Errors
    /// Solver lookup failure.
    fn smooth_solver_original_curve(
        &self,
        solver: O,
    ) -> Result<Option<&crate::curve::curve::Curve>>;
    /// `SM_CAST_PTR(SmCurveBasedFS, solver)->SetOriginalCurve(curve)`.
    ///
    /// # Errors
    /// Solver lookup failure.
    fn smooth_set_solver_original_curve(
        &mut self,
        solver: O,
        curve: crate::curve::curve::Curve,
    ) -> Result<()>;
    /// `SM_CAST_PTR(SmVariableRadiusFS, solver)->SetFilletLawInterval(interval)`.
    ///
    /// # Errors
    /// Solver lookup failure.
    fn smooth_set_solver_law_interval(&mut self, solver: O, interval: Extent1d) -> Result<()>;
    /// Not upstream: flip a variable-radius solver's law orientation (`m_bLawOrientation`)
    /// after `OrientEdgeSequence` reversed its edge, so the law keeps running along the edge
    /// as it did: a law that varies along a chain (`FilletLaw::chain_of_radii`) then agrees
    /// with its neighbours where the edges meet. Other solvers have no law: nothing to do.
    ///
    /// # Errors
    /// Solver lookup failure.
    fn smooth_reverse_solver_law(&mut self, _solver: O) -> Result<()> {
        Ok(())
    }
}

// ---- RemoveTopoEdges -----------------------------------------------------------------------

/// `SmFilletExecutive::RemoveTopoEdges`: deletes the target B-rep's `m_vTopoEdges`
/// (`edges`, in order), edges that can go without changing the modelled shape, such
/// as struts.
///
/// Where an edge joins two faces with different surfaces, the face whose surface's
/// natural domain lies inside the other's (to `SM_EFF_ZERO`; otherwise the second
/// face) takes a `CopyAndAddAnalytics` copy of the other surface and its own is
/// deleted. Then the edge is deleted, its vertices left without edges are deleted,
/// and a vertex left between two different manifold edges (four vertex uses) is
/// removed by `DeleteTopologicalVertex`, merging the edges; when that fails the
/// vertex stays, as upstream ignores the status. The faces of `b` own their surfaces
/// (as every face here does); the edits notify through local environments
/// (`remove_topo_edges_with_notifications` takes the caller's).
///
/// # Errors
///
/// The statuses of `DeleteEdge`, `DeleteVertex` and `CopyAndAddAnalytics`; the port's
/// own errors from `DeleteTopologicalVertex`;
/// [`SolidError::InvalidInput`] for a null edge or vertex, or for one face with a
/// surface and one without, where upstream dereferences null;
/// [`SolidError::NotFound`] for an edge or vertex an earlier deletion removed
/// (upstream reads freed memory).
pub fn remove_topo_edges(k: &mut Kernel, b: &mut Brep, edges: &[Option<EdgeId>]) -> Result<()> {
    remove_topo_edges_with_notifications(k, b, edges, None)
}

/// [`remove_topo_edges`] with the caller's notification state: the face merges of
/// `DeleteEdge` and the edge merges of `DeleteVertex` / `DeleteTopologicalVertex`
/// notify through `notifications` (its records, attributes and identities), so the
/// surviving faces and edges keep the attributes of those merged into them
/// (`SM_NO_MERGE_IN_BREP`). Without it each deletion notifies through a store of its
/// own.
///
/// # Errors
/// As [`remove_topo_edges`].
pub(crate) fn remove_topo_edges_with_notifications(
    k: &mut Kernel,
    b: &mut Brep,
    edges: &[Option<EdgeId>],
    mut notifications: Option<&mut topo_edge::NotifyEnv<'_>>,
) -> Result<()> {
    const OP: &str = "blend::fillet_executive::p1::remove_topo_edges";

    // for every Edge in the m_vTopoEdges list
    for &edge in edges {
        let edge = edge.ok_or_else(|| SolidError::invalid_input(OP, "null topo edge"))?;
        let verts = topo_edge::vertices(b, edge, None)?;
        let faces = topo_edge::faces(b, edge, None)?;

        // for manifold edges, when faces are defined by different surfaces:
        // copy one surface, delete the other, and map its face to the copy
        if let [f0, f1] = faces[..] {
            let domains = match (face_p2::surface(b, f0)?, face_p2::surface(b, f1)?) {
                (None, None) => None,
                (Some(s0), Some(s1)) => Some((
                    s0.natural_uv_domain_with_nurb(k)?,
                    s1.natural_uv_domain_with_nurb(k)?,
                )),
                _ => return Err(SolidError::invalid_input(OP, "face without surface")),
            };
            if let Some((domain0, domain1)) = domains {
                // pick a surface to delete
                let (kept_face, delete_face) = if domain0.is_contained_by(&domain1, EFF_ZERO) {
                    (f1, f0)
                } else {
                    (f0, f1)
                };

                // Copy the KeptSurface, when possible as an analytic surface
                let new_surface = face_p2::surface(b, kept_face)?
                    .ok_or_else(|| SolidError::invalid_input(OP, "face without surface"))?
                    .copy_and_add_analytics(k)?;
                let face_domain = new_surface.natural_uv_domain_with_nurb(k)?;
                face_p2::set_uv_domain(b, delete_face, &face_domain)?;
                // the face owns the copy (under the identity the DeleteSurface names it
                // by); the DeleteSurface is deleted
                let this = face_p2::surface(b, delete_face)?
                    .and_then(Surface::owner)
                    .unwrap_or_else(|| loopuse::notify_ref(EntityRef::Face(delete_face)));
                face_p1::set_surface(k, b, delete_face, this, new_surface, true)?;
            }
        }

        // Now delete the edge
        match notifications.as_deref_mut() {
            Some(env) => {
                brep_p4::delete_edge(k, b, &mut brep_p4::DeleteEnv::from_notify(env), edge, None)?;
            }
            None => brep_p4::with_local_env(|d| brep_p4::delete_edge(k, b, d, edge, None))?,
        }

        // Delete topological vertex and combine two adjacent edges
        for vertex in verts {
            let vertex = vertex.ok_or_else(|| SolidError::invalid_input(OP, "null vertex"))?;
            match vertex::edges(b, vertex, None)?[..] {
                [] => match notifications.as_deref_mut() {
                    Some(env) => {
                        brep_p4::delete_vertex(
                            k,
                            b,
                            &mut brep_p4::DeleteEnv::from_notify(env),
                            vertex,
                        )?;
                    }
                    None => {
                        brep_p4::with_local_env(|d| brep_p4::delete_vertex(k, b, d, vertex))?;
                    }
                },
                // when vertex is connected to just two different manifold edges
                [e1, e2]
                    if vertex::vertexuses(b, vertex)?.len() == 4
                        && topo_edge::is_manifold(b, e1)?
                        && topo_edge::is_manifold(b, e2)?
                        && e1 != e2 =>
                {
                    // Not passing in an edge to delete will remove the shorter edge;
                    // when unable to really combine edges, go on
                    let editing = b.editing_enabled();
                    if let Err(
                        e @ (SolidError::Unported { .. }
                        | SolidError::Cancelled { .. }
                        | SolidError::OutOfFuel { .. }
                        | SolidError::InvalidInput { .. }
                        | SolidError::PortInvariant { .. }
                        | SolidError::NotFound { .. }),
                    ) = brep_p5::delete_topological_vertex_with_notifications(
                        k,
                        b,
                        editing,
                        Some(vertex),
                        None,
                        notifications.as_deref_mut(),
                    ) {
                        // the port's own failures (a dangling id, a modelled null
                        // dereference) are not upstream statuses
                        return Err(e);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "p1_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
