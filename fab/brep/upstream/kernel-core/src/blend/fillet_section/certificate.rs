//! The G^n section's certificate: a proved bound on how far a Hermite span between two
//! stations is from the section of the true jets, from rounded interval arithmetic (the
//! feet over the span enclosed by Krawczyk's operator, their Taylor coefficients order by
//! order, and the Hermite remainder `h^4 / 384 max |c''''|`).
//!
//! For the rational section the blend's distance from its definition (the section of the
//! true jets `c_ik(s)` at every s) is at most `max_i sum_k |c_ik - C_ik|`, `C_ik` the jets'
//! Hermite curves: f is in `[0, 1]` and `|u - 1| <= 1` in `T_i`. On a span of length h a
//! cubic Hermite interpolant of a function's values and derivatives at both ends is off it
//! by at most `h^4 / 384` times the largest fourth derivative. That bound comes from
//! rounded interval arithmetic: the feet over the span are enclosed by Krawczyk's operator,
//! which proves a unique root of G in its box for every s in the span when it maps the box
//! into its interior and the preconditioned Jacobian's norm is below one; the feet's Taylor
//! coefficients, to order 4 in s and n in tau, are then enclosed order by order through the
//! same preconditioned system.
//!
//! Fork: `source/SMLib/src/SmFilletSection.cpp` (tangency-labs/smlib@11ea2d9), the
//! certificate (lines 825-1430); not in the pinned upstream.
//!
//! | Rust                              | Fork (`SmFilletSection.cpp`)            |
//! |-----------------------------------|-----------------------------------------|
//! | [`NurbsCurve`], [`NurbsCurve::of`] | `sm_NurbsCurve`, `sm_NurbsCurveOf`     |
//! | [`curve_derivs_over`]             | `sm_CurveDerivsOver`                    |
//! | [`nurbs_partials_over_piece`]     | `sm_NurbsPartialsOverPiece`             |
//! | [`leader_series_over`]            | `sm_LeaderSeriesOver`                   |
//! | [`GnLaw`]                         | `sm_GnLaw` (0d43b4c)                    |
//! | [`law_series`]                    | `sm_LawSeries` (0d43b4c)                |
//! | [`law_series_over`]               | `sm_LawSeriesOver` (0d43b4c)            |
//! | [`inverse4`]                      | `sm_Inverse4`                           |
//! | [`Enclosure`], [`gn_enclose`]     | `sm_GnEnclose` (its `rF`, `pX`, `pDS`)  |
//! | [`SpanAt`], [`gn_enclose_over`], [`face_partials_over`] | `sm_GnSpanAt`, `sm_GnEncloseOver`, `sm_FacePartialsOver` (c5b6bb7) |
//! | [`gn_fourth_over`]                | `sm_GnFourthOver`                       |
//! | [`gn_certify_span`]               | `sm_GnCertifySpan`                      |
//! | [`gn_certify_span_reusing`], [`SpanReuse`], [`CertifiedLevel`], [`CertifiedPiece`] | — (not the fork's: a halved span's halves start from its pieces) |
//! | [`arc_row_terms_over`]            | `sm_ArcRowTermsOver` (cc08236; its terms the tighter of two, #14405) |
//! | [`ArcTerms`], [`ArcTermsBoth`], [`arc_terms_over`], [`centred_tm`] | — (not the fork's: the arc's row terms from interval series and from Taylor models, #14405) |
//! | `PieceRows`, `tighten_level` (private) | — (not the fork's: a level's Taylor models taken only where they can change its verdict, #14405) |
//! | [`TightPiece`], [`PieceInputs`], `resolve_pending`, `tighten_feet`, `gate` (private) | — (not the fork's: the feet's Taylor models, [`super::feet_tm`], taken only where they can change a level's verdict, #14405) |
//! | `gn_try!` (private)               | `SM_GN_TRY`                             |
//! | [`EndContinuation`], [`ConeAxis`], [`nurbs_partials_over_box_ending`] | (not the fork's: #14284) |
//! | `enclose_by_cells`, `enclose_over_cells`, `FaceCell` (private) | (not the fork's: the feet cell by cell across a knot line below `C^2`, #14284 follow-up) |
//!
//! Deviations:
//! - **Out-params.** Every function returns its results. `sm_GnEnclose`'s `rbProved` FALSE
//!   is `Ok(None)`; its optional `pX` and `pDS` are always returned (computing them changes
//!   nothing else). `sm_CurveDerivsOver`'s `lPiece = -1` is `None`.
//!   `sm_NurbsPartialsOverPiece` returns fresh partials instead of overwriting the low
//!   orders of the caller's (the orders it leaves are never read).
//! - **`SM_GN_TRY`.** A failed evaluation inside the certificate proves nothing, as in the
//!   fork: `gn_enclose` returns `Ok(None)`, `gn_fourth_over` its unproved (infinite)
//!   bounds, `gn_certify_span` the bound it has so far. Only a truncation past the series'
//!   fixed size (`n > SM_GN_MAXE`, which the fork leaves to its callers) is an `Err`.
//! - **Bounds.** Every loop is the fork's, with its fixed counts (8 Krawczyk steps, 200
//!   contraction steps, levels 0..=`SPAN_MAX_LEVEL` = 6); there is no recursion.
//! - **Cancellation (#2136, #2371).** `gn_certify_span` polls the kernel's cancel token
//!   once per level, per piece's end station and per piece's bound; a cancel passes through
//!   `SM_GN_TRY` and the unsolved-piece fallback as `Cancelled` instead of proving
//!   nothing. A token that never fires changes nothing.
//! - **The uv curves' term (#2690).** Not the fork's: a face's point on a foot's uv curve
//!   is off the true foot by at most `|S_u| |du| + |S_v| |dv|`, each uv error `du`, `dv`
//!   bounded by its own parameter's fourth derivative, where the fork takes
//!   `(|S_u| + |S_v|) max(|du|, |dv|)`. The fork's form is never smaller, and on a face
//!   whose `u` (say) moves little while `|S_u|` is large it pairs that large partial with
//!   the other parameter's error and refines spans the tolerance does not need.
//!   `gn_certify_span` certifies a level by this bound but steers its levels (the least
//!   value it stops on, the halving it goes on with) by the fork's form, so a span takes no
//!   more levels or pieces than the fork's, and is certified at the same level or sooner;
//!   steered by the tighter bound, a round on a round took more spans and solves.
//! - **A halved span's halves (not the fork's).** The fork certifies each half of a span
//!   its caller halved afresh, from level 0. [`gn_certify_span_reusing`] takes the halved
//!   span's finest proved level instead: its pieces over a half cover it, and each piece's
//!   bounds hold over all of it, so they are the half's level one coarser (the half is half
//!   as long), proved without an enclosure; the half's levels go on from the next one.
//!   Only a piece inside the half steers the least-value stop; the row terms are taken again
//!   about the half's first station. The bounds are as sound as afresh; a half skips the
//!   coarser levels (which a long span's halves never prove before the inherited one), and
//!   its bound can differ from the fork's in the last digits (its pieces' ends are the
//!   parent's stations, not its own).
//! - **A span's first level (not the fork's).** Where a span inherits no level, the section
//!   build starts its levels one coarser than the level the span before first proved
//!   ([`SpanReuse::start`]); a level not tried bounds nothing, so the bound returned is as
//!   sound as the fork's, but it can be another level's. A level's end stations that the
//!   level before solved (every other one: the same s from the same seed) are taken from
//!   it, bit for bit what solving them again gives.
//! - **A span no level certifies (not the fork's).** A proved level's least values at its
//!   pieces' middles stop the levels, as the fork's do: over the target, no finer level
//!   certifies the span. The same least values are known from a piece's middle before any
//!   level is proved (`piece_least`, #14405: the middle's point enclosure, taken also where
//!   the piece's own is not proved), and there they only kept the feet's Taylor models from
//!   being taken: the levels went on to the first one the interval enclosures proved (up
//!   to 64 pieces) for a bound over the target, and the span's halves inherited those
//!   pieces and took the feet's Taylor models on every one, where a few pieces of their
//!   own certify them. A caller that reads a bound over its target only as "over"
//!   ([`SpanReuse::over_is_halved`]: the section build, which halves the span) is answered
//!   as soon as those least values are over the target, with the bound so far. The span's
//!   verdict is the same; its halves inherit a level only where it had proved one by
//!   then, and otherwise start from their own first level, so a half's bound, proved
//!   either way, can be another level's.
//! - **The arc's row terms (#14405, not the fork's).** A piece's arc rows (the ball's
//!   circle, n = 1) are bounded from interval series over the piece, as the fork bounds
//!   them, and from Taylor models in `s - m` over it ([`super::taylor_model`],
//!   [`arc_terms_over`]); each term is the tighter of the two, so no bound is looser. The
//!   interval series take the rails and the centre, which move together, as independent
//!   ranges over the piece: on a long piece the circle's radii reach length 0 or the rows'
//!   fourth derivatives come out orders of magnitude over their true values, and a long
//!   variable round proved only on pieces some hundredths of it long. The levels are
//!   steered by the fork's terms (a level they do not prove goes on, a bound not finite by
//!   the fork's uv term skips, the halving compares their bounds), and only the stop at the
//!   target reads the tighter bound: from a given first level, a span the fork's terms
//!   certify these certify at the same level or a coarser one, and a span they leave over
//!   the target these leave with a bound no larger, or certify. A piece takes its Taylor
//!   models at once only where its interval terms do not prove it; elsewhere the level
//!   takes them only when its bound with the interval terms is not at the target
//!   (`tighten_level`), so the verdicts and the bounds over the target are those of the
//!   tighter terms everywhere, and a bound at the target can be the interval terms' (no
//!   larger than the fork's). A span's first level follows the levels these certified
//!   ([`SpanReuse`]), so the spans' sequence can differ from the fork's terms'.
//! - **The feet's Taylor models (#14405, not the fork's).** The same for the feet: a
//!   piece's feet are also enclosed as Taylor models in `s - m` over it
//!   ([`super::feet_tm::gn_enclose_tm`]), whose top coefficient is not the interval
//!   enclosure's overestimate (the faces' rational quotient and the feet's common motion
//!   taken as independent ranges); each fourth term is the tighter of the two
//!   ([`TightPiece`]), and the arc's rows are taken from the tighter series met with the
//!   interval ones'. Only on NURBS faces (not a blend by its definition), and not where
//!   the equal area thumbweight varies: those rows' own interval terms keep its levels
//!   over the target with the tighter feet or without. A piece whose interval enclosure
//!   does not prove it takes them once the level's other pieces are in
//!   (`resolve_pending`), and a level whose bound is still over the target after the
//!   arc's takes them for its other pieces (`tighten_feet`); neither where a lower bound
//!   on the level's bound whatever its pieces take (`gate`: the least values at the
//!   span's pieces' middles so far, `piece_least`, and the pieces' terms without the
//!   remainder over them, `floor_terms`) is over the target, where they could not bring
//!   the level to it. The levels are steered by the fork's terms as above, so the
//!   verdicts go only from reject to accept.
//! - **Supports' ends (not the fork's, tangency-labs/solidcraft#14284).** The fork refuses
//!   every feet's box past a face's knots, so a round ending flush with its support's end
//!   (a foot on the net's domain edge) proves nothing on its last pieces. Here a support whose
//!   kind is a line along one of its NURB directions continues that direction past the net:
//!   a plane in both, a cone (a cylinder among them) or an extrusion along its line
//!   ([`EndContinuation::of`]), where the net is of degree 1 in it; a cone's continuation
//!   may not reach its apex, the cone's one point on its axis ([`ConeAxis`], from the cone's
//!   definition): the part taken back to the end it lies past is proved off the axis, so a
//!   part wholly past the apex, on the other nappe, is refused too.
//!   The part of the box past the end takes the end span's polynomial, which for a degree-1
//!   direction is the face's edge jet continued, `P(u, v_e) + (v - v_e) P_v(u, v_e)`: the
//!   same polynomial on both sides of the end, so the feet's system is smooth to every order
//!   across it, which `FEET_BOX_CONTINUITY = 2` (the face C^2 across a line a box crosses,
//!   the system C^1 for Krawczyk's mean-value form) needs. That this continuation is the
//!   support's definition (the plane's point, the cylinder's or extrusion's line at that
//!   parameter) is the kind's, and the closed-form tests show it. Every other support, a
//!   cone's part reaching its apex, and a direction of degree above 1 are refused past their end by name
//!   ([`crate::error::Reason::FootPastDomainEnd`]), the one refusal `SM_GN_TRY` passes on;
//!   any other failed evaluation still proves nothing.
//! - **Knot lines below `C^2` (not the fork's, tangency-labs/solidcraft#14284 follow-up).**
//!   The fork refuses a feet's box across a face's knot line below `FEET_BOX_CONTINUITY` by
//!   count. A pointwise use of the feet (order 1 in s or less, a piecewise enclosure without
//!   definitions) takes them cell by cell there instead: each piece the box touches,
//!   continued, solved on its own, decided over one common box and hulled; a cell not
//!   decided, or two feet apart, is refused by name ([`gn_enclose_over`]). A rational
//!   circle's doubled quarter knot is such a line (`C^0` by count, `C^1` only to rounding).
//!   Every other box takes the fork's one solve unchanged.
//! - **The contraction's norm (not the fork's, tangency-labs/solidcraft#13692).** The fork
//!   requires the plain row sums of `C = I - Y J` below 1. The four unknowns can be on
//!   scales thousands apart (a torus's parameters a whole turn per unit beside a plane's in
//!   millimetres), and those row sums then add an entry in millimetres per turn to one in
//!   turns per turn: they stay over 1 on every piece, however short, and nothing is proved.
//!   Where they are not below 1, `C` is measured in the maximum norm scaled by the
//!   unknowns' own scales (the columns of the Jacobian `Y` inverts,
//!   [`crate::geom::krawczyk::contraction_in`]) where that is smaller, and the feet's
//!   coefficients are bounded in the same norm ([`crate::geom::krawczyk::radii_in`]).
//!   Krawczyk's theorem holds in any norm, so a piece proved either way is proved; where
//!   the plain row sums are below 1 nothing changes, bit for bit.
//! - **Indices.** Knots and nets are read by checked indices (a knot or a coordinate
//!   outside reads NaN, which shows in the result); the fork's indices stay inside.

use super::definition_box::{definition_partials_over_box, GnDefFace, GnDefs};
use super::form::{binom, gn_form_normalized, GnSectionFormT};
use super::interval::{cmax, cmin, round_down, round_up, Ivl};
use super::series::{GnScalar, Ser, Trunc, VSer, MAX_E, MAX_S, TAYLOR, VZ};
use super::shared_profile::{SharedProfile, StationRule};
use super::station::{
    gn_evaluate_point_ref, gn_evaluate_vn, gn_jacobian_ref, gn_solve_station_with, gn_top_jets,
    knot, smax, solve4, span, GnIncremental, GnStation, GnSystem, Nurbs, Partials, StationOptions,
};
use super::tay::{
    gn_half_angle, gn_invert, gn_target, tay_sqrt, GnAreaCells, Ring, Tay, TayN, TayScalar, TAY,
};
use super::taylor_model::{Tm, TmN};
use crate::error::blend::{BlendFailure, SectionLimit, SectionProof};
use crate::error::{Result, SolidError};
use crate::geom::krawczyk::{contraction_in, k_operator, radii_in};
pub use crate::geom::nurbs_enclosure::{
    at1, below_continuity, knot_cuts, partials_hull, partials_over_piece, pw_at, Shift, IZ,
};
pub use crate::geom::nurbs_enclosure::{
    nurbs_partials_over_box, nurbs_partials_over_box_about, nurbs_partials_over_box_centred,
    nurbs_partials_over_piece, nurbs_partials_over_piece_about,
};
use crate::kernel::Kernel;
use crate::nurbs::b_spline_curve::BSplineCurve;
pub use crate::nurbs::curve_enclosure::{
    curve_derivs_over, curve_derivs_over_about, curve_derivs_over_centred, NurbsCurve,
};
use crate::surface::procedural_blend::chamfer::{HeldAngle, StationSize};
use crate::surface::surface::Surface;

const OP: &str = "blend::fillet_section::certificate";
/// The most Krawczyk steps that tighten a proved feet's box ([`gn_enclose_over`]).
const TIGHTEN_STEPS: usize = 2;
/// The finest level [`gn_certify_span`] cuts a span to: `2^SPAN_MAX_LEVEL` equal pieces
/// (the fork's).
pub const SPAN_MAX_LEVEL: u32 = 6;
const OP_CERTIFY_SPAN: &str = "blend::fillet_section::certificate::gn_certify_span";

/// `SM_GN_TRY(a)`: a failed evaluation proves nothing, the enclosing function returns
/// `Ok($none)` (the fork's `return SM_SUCCESS` with its outputs as they stand).
macro_rules! gn_try {
    ($e:expr, $none:expr) => {
        match $e {
            Ok(v) => v,
            // a cancel (#2136) is never a failed evaluation: it ends the operation
            Err(e @ (SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })) => return Err(e),
            // a foot past its face's domain end is refused by name (#14284)
            Err(e) if is_foot_past_domain_end(&e) => return Err(e),
            Err(_) => return Ok($none),
        }
    };
}

/// The piece's control weights' range where the box lies inside its closed knot span (the
/// weight there is a convex combination of them), else `None`.
#[allow(clippy::too_many_arguments)]
fn span_weights(
    cn: &Nurbs,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
) -> Option<Ivl> {
    let inside = |u: &[f64], k: usize, a: f64, b: f64| {
        knot(u, k as isize) <= a && b <= knot(u, k as isize + 1)
    };
    if !(inside(&cn.u, ku, ua, ub) && inside(&cn.v, kv, va, vb)) {
        return None;
    }
    let mut h: Option<Ivl> = None;
    for i in (ku + 1).saturating_sub(cn.p + 1)..=ku {
        for j in (kv + 1).saturating_sub(cn.q + 1)..=kv {
            let w = Ivl::from(pw_at(&cn.pw, 4 * (i * cn.nv + j) + 3));
            h = Some(h.map_or(w, |x| x.hull(w)));
        }
    }
    h
}

/// [`nurbs_partials_over_piece`] for a box inside the piece's closed knot span (not the
/// fork's): there the weight is a convex combination of the piece's control weights, so it
/// lies between their least and greatest, and its enclosure is cut to that range before
/// the quotient. Where the Taylor enclosure of the weight alone holds 0 (a rational piece of
/// high degree over a large box) this proves it positive. A box past the span is enclosed
/// as [`nurbs_partials_over_piece`] encloses it.
///
/// # Errors
///
/// As [`nurbs_partials_over_piece`].
#[allow(clippy::too_many_arguments)]
pub fn nurbs_partials_within_span(
    cn: &Nurbs,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
) -> Result<Partials<Ivl>> {
    let hull = span_weights(cn, ku, kv, ua, ub, va, vb);
    partials_over_piece(cn, ku, kv, ua, ub, va, vb, lk, hull, Shift::None)
}

/// [`nurbs_partials_within_span`], the quotient taken about the box's middle point: the
/// partials of `S` itself, enclosed as `(S − o) + o` with `o` the surface's point at the
/// box's middle (rounded to doubles).
///
/// The partials of order above 0 of `S − o` and `S` are the same functions, and `P[0][0]`
/// is `S − o` plus the constant `o`, so the result encloses exactly what
/// [`nurbs_partials_within_span`] encloses. It is an enclosure for any finite `o`: the
/// homogeneous net of `S − o` is `(w_i (P_i − o), w_i)`, so its point derivatives are the
/// net's `A − o w`, taken in rounded interval arithmetic ([`Ivl`]'s products and
/// differences round outward) and then put through the same quotient, and the last `+ o`
/// rounds outward too. Only the width depends on `o`: the quotient's `w_ij P[a−i][b−j]`
/// terms are of the size of `S − o` over the box, not of `S`'s distance from the origin,
/// so on a rational face far from the origin every partial is far narrower. A box that is
/// one point, and a box where `o` is not finite (the weight's middle value 0 or not
/// finite), are enclosed as [`nurbs_partials_within_span`] encloses them, bit for bit: at
/// a point every term is of rounding's size whatever `o` is, and the shift would only add
/// its own two roundings.
///
/// # Errors
///
/// As [`nurbs_partials_over_piece`].
#[allow(clippy::too_many_arguments)]
pub fn nurbs_partials_within_span_centred(
    cn: &Nurbs,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
) -> Result<Partials<Ivl>> {
    let hull = span_weights(cn, ku, kv, ua, ub, va, vb);
    // a point has no Taylor terms over the box to narrow: the shift would only add its
    // two roundings to P[0][0]
    let shift = if ua == ub && va == vb {
        Shift::None
    } else {
        Shift::Middle
    };
    partials_over_piece(cn, ku, kv, ua, ub, va, vb, lk, hull, shift)
}

/// `sm_LeaderSeriesOver`: the leader's point and unit tangent over `s` as series in sigma
/// to `tr.s`, enclosed (the span lies in one piece of the leader: the stations hold its
/// knots). `piece`: the leader's piece whose polynomial is taken over `s` (`lPiece`,
/// c5b6bb7; `None`, the fork's -1: the one the middle of `s` lies in).
///
/// # Errors
///
/// Those of [`curve_derivs_over`]; `SM_ERR` where the tangent is not proved non-zero.
pub fn leader_series_over(
    leader: &NurbsCurve,
    s: Ivl,
    tr: Trunc,
    piece: Option<usize>,
) -> Result<(VSer<Ivl>, VSer<Ivl>)> {
    let sigma = Trunc::new(tr.s(), 0)?;
    let piece = piece.unwrap_or_else(|| span(&leader.u, leader.p, leader.n, s.mid()));
    let d = curve_derivs_over(leader, s, tr.s() + 1, Some(piece))?;
    let mut l = VSer::constant(VZ);
    let mut d1 = l.clone();
    let mut fact = 1.0_f64;
    for j in 0..=tr.s() {
        if j > 0 {
            fact *= j as f64;
        }
        let f = Ivl::from(1.0) / Ivl::from(fact);
        let dj = at1(&d, j, VZ);
        let dj1 = at1(&d, j + 1, VZ);
        let cl = [dj.x, dj.y, dj.z];
        let cd = [dj1.x, dj1.y, dj1.z];
        for ((la, da), (&x, &y)) in l.a.iter_mut().zip(d1.a.iter_mut()).zip(cl.iter().zip(&cd)) {
            la.set(j, 0, x * f);
            da.set(j, 0, y * f);
        }
    }
    let inv = d1.dot(&d1, sigma).inv_sqrt(sigma)?;
    let t = d1.times(&inv, sigma);
    Ok((l, t))
}

/// Not upstream (#20432): `s` cut to the leader's knots where it overlaps them. A probe box
/// around a point on the net's end straddles the leader's end (by 2e-12 on `wr698`'s chamfer,
/// 7.1e-15 on the 1 mm shell of #20432's coil), and [`knot_cuts`] refused it as a box past the
/// knots, which left the offset's gap without a bound at the ends. The definition has no point
/// past its leader's ends, so the cut box holds every point of the definition the whole box
/// does. A box wholly past the knots, or with an end that is not finite, is left as it is, for
/// `knot_cuts` to refuse.
pub(crate) fn onto_leader_ends(l: &NurbsCurve, s: Ivl) -> Ivl {
    let (first, last) = (knot(&l.u, l.p as isize), knot(&l.u, l.n as isize));
    if !(s.lo.is_finite() && s.hi.is_finite()) || s.hi < first || s.lo > last {
        return s;
    }
    Ivl::new(s.lo.max(first), s.hi.min(last))
}

/// [`leader_series_over`] over an `s` that may cross the leader's knots (not upstream): `s`
/// cut at the knots strictly inside it, each part's series on its own piece, their hull
/// coefficient by coefficient. Each coefficient encloses its derivative at every point of
/// its part (at a knot, from either side), and the feet's series use them point by point
/// (Krawczyk's test is over the feet, for each s), so the hull is an enclosure whatever
/// the leader's continuity: where it has a corner in its parameter the two sides' values
/// widen the hull, and the bounds with it. Only a leader that is not continuous at a
/// crossed knot, or an `s` past its knots, is refused.
///
/// # Errors
///
/// [`SolidError::Unsupported`] for such a knot or `s`; those of [`leader_series_over`].
pub fn leader_series_piecewise(
    leader: &NurbsCurve,
    s: Ivl,
    tr: Trunc,
) -> Result<(VSer<Ivl>, VSer<Ivl>)> {
    let hull = |a: &mut VSer<Ivl>, b: &VSer<Ivl>| {
        for (sa, sb) in a.a.iter_mut().zip(&b.a) {
            for (ra, rb) in sa.c.iter_mut().zip(sb.c.iter()) {
                for (x, y) in ra.iter_mut().zip(rb) {
                    *x = x.hull(*y);
                }
            }
        }
    };
    let mut out: Option<(VSer<Ivl>, VSer<Ivl>)> = None;
    for (a, b, k) in knot_cuts(&leader.u, leader.p, leader.n, s.lo, s.hi, 0)? {
        let (l, t) = leader_series_over(leader, Ivl::new(a, b), tr, Some(k))?;
        out = Some(match out {
            None => (l, t),
            Some((mut hl, mut ht)) => {
                hull(&mut hl, &l);
                hull(&mut ht, &t);
                (hl, ht)
            }
        });
    }
    out.ok_or_else(|| no_part_of_the_box(OP))
}

/// `sm_GnLaw` (0d43b4c): a ball whose radius varies, its law r(s) over the leader's
/// parameter (the x of a B-spline curve), with the curve's NURBS data.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum GnLaw<'a> {
    /// A radius prescribed along the leader's parameter.
    Curve {
        /// The curve whose x coordinate is the radius.
        curve: &'a BSplineCurve,
        /// The curve's NURBS data.
        n: NurbsCurve,
    },
    /// The setbacks along faces 0 and 1 (equal, or two that differ: T-7073) measured at the
    /// wedge of the two current feet.
    EqualSetback([f64; 2]),
    /// A distance along one face and the angle to it, measured at the wedge of the two current
    /// feet.
    HeldAngle(HeldAngle),
    /// A constant ball on supports of one height profile: the stations close on the
    /// profiles' parameters ([`super::shared_profile`]).
    SharedProfile(SharedProfile),
}

impl From<StationSize> for GnLaw<'_> {
    fn from(size: StationSize) -> Self {
        match size {
            StationSize::Setbacks(d) => Self::EqualSetback(d),
            StationSize::Angle(held) => Self::HeldAngle(held),
        }
    }
}

impl<'a> GnLaw<'a> {
    /// The law of `curve` (`sLaw.pCurve = pLaw; sm_NurbsCurveOf(*pLaw, sLaw.sN)`).
    ///
    /// # Errors
    ///
    /// Those of [`NurbsCurve::of`].
    pub fn of(curve: &'a BSplineCurve) -> Result<Self> {
        Ok(Self::Curve {
            curve,
            n: NurbsCurve::of(curve)?,
        })
    }

    /// How the stations close, where not by the offsets' lengths (a law's are lengths too).
    #[must_use]
    pub const fn rule(&self) -> Option<StationRule> {
        match *self {
            Self::Curve { .. } => None,
            Self::EqualSetback(setbacks) => Some(StationRule::EqualSetback(setbacks)),
            Self::HeldAngle(held) => Some(StationRule::HeldAngle(held)),
            Self::SharedProfile(shared) => Some(StationRule::SharedProfile(shared)),
        }
    }
}

/// `sm_LawSeries` (0d43b4c): r at `s` to order `order` in sigma (its derivatives past a
/// polynomial law's degree zero). Equal setbacks have no series prescribed along the leader.
/// `before`: the law's piece before
/// `s` at one of its knots.
///
/// # Errors
///
/// Those of the law's evaluation; `SM_ERR` where the radius is not positive ("the radius
/// law is not positive").
pub fn law_series(
    law: Option<&GnLaw<'_>>,
    s: f64,
    order: usize,
    before: bool,
) -> Result<Option<Ser<f64>>> {
    let Some(GnLaw::Curve { curve, .. }) = law else {
        return Ok(None);
    };
    let mut r = Ser::constant(0.0_f64);
    let mut derivs = order;
    if !curve.is_rational()? {
        derivs = derivs.min(curve.degree()?);
    }
    if derivs > MAX_S {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionUnsupported(SectionLimit::OrderPastSeries {
                order: derivs,
                most: MAX_S,
            }),
        ));
    }
    let d = curve.evaluate(s, derivs, !before, false)?;
    let mut fact = 1.0_f64;
    for i in 0..=derivs {
        if i > 0 {
            fact *= i as f64;
        }
        let di = d.get(i).ok_or_else(|| {
            SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the radius law's evaluation returned fewer derivatives than asked: \
                          a B-spline curve's evaluation returns every order up to the one asked",
                },
            )
        })?;
        r.set(i, 0, di.x / fact);
    }
    let positive = r.at(0, 0) > 0.0;
    if !positive {
        // "SmGnSectionFSG: the radius law is not positive"
        return Err(SolidError::blend(
            OP,
            BlendFailure::RadiusLawNotPositive {
                s,
                radius: r.at(0, 0),
            },
        ));
    }
    Ok(Some(r))
}

/// `sm_LawSeriesOver` (0d43b4c): r over the span `s` (in one piece of the law: the
/// stations hold its knots) to order `order`, enclosed.
///
/// # Errors
///
/// Those of [`curve_derivs_over`]; `SM_ERR` where r is not proved positive.
pub fn law_series_over(law: &GnLaw<'_>, s: Ivl, order: usize) -> Result<Ser<Ivl>> {
    let GnLaw::Curve { n: law, .. } = law else {
        return Err(SolidError::invalid_input(
            OP,
            "only a radius prescribed along the leader is a series in it",
        ));
    };
    let mut r = Ser::constant(IZ);
    let piece = span(&law.u, law.p, law.n, s.mid());
    let d = curve_derivs_over(law, s, order, Some(piece))?;
    let mut fact = 1.0_f64;
    for i in 0..=order {
        if i > 0 {
            fact *= i as f64;
        }
        r.set(i, 0, at1(&d, i, VZ).x * (Ivl::from(1.0) / Ivl::from(fact)));
    }
    if !r.at(0, 0).is_positive() {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
        ));
    }
    Ok(r)
}

/// `sm_Inverse4`: the inverse of a 4 x 4 matrix (the preconditioner; any approximation
/// will do), column by column with [`solve4`].
///
/// # Errors
///
/// Those of [`solve4`] (a singular matrix).
pub fn inverse4(a: &[[f64; 4]; 4]) -> Result<[[f64; 4]; 4]> {
    let mut y = [[0.0_f64; 4]; 4];
    for j in 0..4 {
        let mut e = [0.0_f64; 4];
        if let Some(ej) = e.get_mut(j) {
            *ej = 1.0;
        }
        let col = solve4(a, &e)?;
        for (row, &c) in y.iter_mut().zip(&col) {
            if let Some(x) = row.get_mut(j) {
                *x = c;
            }
        }
    }
    Ok(y)
}

/// The proved enclosure of a span (`sm_GnEnclose`'s outputs).
#[derive(Clone, Debug, PartialEq)]
pub struct Enclosure {
    /// The feet's series over the span (`rF`).
    pub f: [VSer<Ivl>; 2],
    /// The feet's parameters' series (`pX`).
    pub x: [Ser<Ivl>; 4],
    /// Per face, `[|S_u|, |S_v|]` over the feet's box (the fork's `pDS` is their sum):
    /// `|S_u| |du| + |S_v| |dv|` bounds `|dS|` for a uv step `(du, dv)` in the box (#2690).
    pub ds: [[f64; 2]; 2],
    /// The same, least (the fork's `pDSLo`, their sum): no smaller anywhere in the box.
    pub ds_lo: [[f64; 2]; 2],
    /// The point V's series over the span (`pV`, 7102bc5).
    pub v: VSer<Ivl>,
}

fn ivl_at(x: &[Ivl; 4], i: usize) -> Ivl {
    x.get(i).copied().unwrap_or(IZ)
}

/// The system over the partials `p` (`sSys` with `apP` at `asP`).
fn system<'a>(
    p: &'a [Partials<Ivl>; 2],
    leader: &VSer<Ivl>,
    tangent: &VSer<Ivl>,
    r: [f64; 2],
    side: [f64; 2],
    law: Option<&'a Ser<Ivl>>,
    rule: Option<StationRule>,
) -> GnSystem<'a, Ivl> {
    let [p0, p1] = p;
    GnSystem {
        p: [p0, p1],
        leader: leader.clone(),
        tangent: tangent.clone(),
        r,
        side,
        hold: false,
        law,
        rule,
    }
}

/// A face's partials over `[ua, ub] x [va, vb]`, enclosed (`sm_FacePartialsOver`,
/// c5b6bb7): a NURBS face's piece `(ku, kv)`, continued; a blend by its definition's on
/// the piece of its net along s that `(ku, kv)` is in
/// ([`super::definition_box::definition_partials_over_box`]).
///
/// # Errors
///
/// Those of [`nurbs_partials_over_piece`] and
/// [`super::definition_box::definition_partials_over_box`].
#[allow(clippy::too_many_arguments)]
pub fn face_partials_over(
    k: &Kernel,
    cn: &Nurbs,
    def: Option<&mut GnDefFace<'_>>,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
) -> Result<Partials<Ivl>> {
    if let Some(d) = def {
        return definition_partials_over_box(k, d, cn, ku, kv, ua, ub, va, vb, lk);
    }
    nurbs_partials_over_piece(cn, ku, kv, ua, ub, va, vb, lk)
}

/// The failure of a hull over a box's parts that found none: [`knot_cuts`] returns at least
/// one part for every interval it does not refuse, and a box past a continued end adds its
/// part past the end, so an empty hull is the kernel's fault.
pub(crate) fn no_part_of_the_box(op: &'static str) -> SolidError {
    SolidError::blend(
        op,
        BlendFailure::Defect {
            why: "a box's hull over its pieces found no piece: the knot cuts return at least \
                  one part for every interval they do not refuse",
        },
    )
}

/// Whether `[lo, hi]` lies on more than one piece of `knots` (it crosses an inner knot, or
/// is a point on one), or past their range.
pub(crate) fn crosses_a_knot(knots: &[f64], p: usize, n: usize, lo: f64, hi: f64) -> bool {
    knot_cuts(knots, p, n, lo, hi, 0).map_or(true, |c| c.len() > 1)
}

/// The continuity a face must have at a knot line a feet's box crosses
/// ([`nurbs_partials_over_box`]): Krawczyk's mean-value form needs the feet's system (the
/// faces' points and first partials) continuous, with its Jacobian (their second partials)
/// enclosed wherever it exists; at C^2 the system is C^1 across the line. Continuity is
/// counted (degree minus multiplicity), never measured: a net equal to rounding across a
/// line is not continuous there. A pointwise use (order 1 or less) takes a box across a
/// lower line cell by cell instead, each cell's continued piece smooth ([`gn_enclose_over`]);
/// a use of order 2 or more (a definition's partials in a mean-value form of its own, which
/// needs the definition `C^1`, so the faces `C^2`) needs this.
pub const FEET_BOX_CONTINUITY: usize = 2;

/// The refusal of a feet's box past a face's net in a direction its kind does not continue
/// ([`nurbs_partials_over_box_ending`]), before [`gn_enclose_over`] names the support and the
/// piece in [`crate::error::Reason::FootPastDomainEnd`].
const FOOT_PAST_END: &str =
    "a feet's box past the face's domain end, in a direction its kind does not continue";

/// Which of a support's NURB directions continue past its net's ends for a feet's box
/// (not the fork's, tangency-labs/solidcraft#14284), decided by the support's kind alone: a
/// direction in which the kind is a line, so the net's degree-1 end span continued is the
/// support there. See the module docs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EndContinuation {
    /// The NURB's u continues.
    pub u: bool,
    /// The NURB's v continues.
    pub v: bool,
    /// A cone's axis (not a cylinder's), which a continuation may not meet: its lines meet
    /// on it at the apex and run on onto the other nappe, not the face. `None` for a kind
    /// with no apex.
    pub apex: Option<ConeAxis>,
}

/// A cone's axis from its definition: the point `origin` on it and its unit direction
/// `axis`. The cone meets its axis only at its apex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConeAxis {
    /// A point of the axis (the cone's origin).
    pub origin: [f64; 3],
    /// The axis' unit direction.
    pub axis: [f64; 3],
}

impl EndContinuation {
    /// The directions `surface`'s kind is a line in: a plane both; a cone (a cylinder among
    /// them) its generator direction (the NURB's v, or u where its parameters are swapped),
    /// with its apex where it has one; an extrusion its extrusion direction (likewise); none
    /// for every other kind.
    #[must_use]
    pub fn of(surface: &Surface) -> Self {
        use crate::surface::surface::p2::SurfaceKind;
        let along = |swapped: bool| Self {
            u: swapped,
            v: !swapped,
            apex: None,
        };
        match surface.kind() {
            SurfaceKind::Plane(_) => Self {
                u: true,
                v: true,
                apex: None,
            },
            SurfaceKind::Cone(c) => {
                let canonical = c.canonical();
                let mut e = along(canonical.swap_uv);
                if !c.is_cylinder() {
                    let (o, z) = (canonical.origin.origin(), canonical.origin.z_axis());
                    e.apex = Some(ConeAxis {
                        origin: [o.x, o.y, o.z],
                        axis: [z.x, z.y, z.z],
                    });
                }
                e
            }
            SurfaceKind::SurfOfExtrusion(e) => along(e.swap_uv()),
            _ => Self::default(),
        }
    }
}

/// [`nurbs_partials_over_box`] for a feet's box that may run past the net's domain: in a
/// direction `ends` continues and the net is of degree 1 in, the part past an end takes the
/// end span's polynomial (the face's edge jet continued, the support there by its kind); the
/// rest of the box is cut at the knot lines as [`nurbs_partials_over_box`] cuts it, and the
/// enclosures' hull is taken. A box within the domain is exactly
/// [`nurbs_partials_over_box`]'s.
///
/// # Errors
///
/// [`SolidError::Unsupported`] ([`FOOT_PAST_END`]) for a box past an end `ends` does not
/// continue or of a direction of degree above 1; those of [`nurbs_partials_over_box`].
#[allow(clippy::too_many_arguments)]
pub fn nurbs_partials_over_box_ending(
    cn: &Nurbs,
    ends: EndContinuation,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
    continuity: usize,
) -> Result<Partials<Ivl>> {
    let (u0, u1) = (knot(&cn.u, cn.p as isize), knot(&cn.u, cn.nu as isize));
    let (v0, v1) = (knot(&cn.v, cn.q as isize), knot(&cn.v, cn.nv as isize));
    let past = |lo: f64, hi: f64, d0: f64, d1: f64| lo < d0 || hi > d1;
    let (pu, pv) = (past(ua, ub, u0, u1), past(va, vb, v0, v1));
    if !pu && !pv {
        return nurbs_partials_over_box(cn, ua, ub, va, vb, lk, continuity);
    }
    let refused = || SolidError::Unsupported {
        operation: OP,
        reason: FOOT_PAST_END,
    };
    let ordered = ua <= ub && va <= vb;
    if !ordered || (pu && !(ends.u && cn.p == 1)) || (pv && !(ends.v && cn.q == 1)) {
        return Err(refused());
    }
    // each direction's parts: before its first knot (the first span continued), within (cut
    // at the knot lines), past its last (the last span continued)
    let parts = |knots: &[f64], p: usize, n: usize, lo: f64, hi: f64, d0: f64, d1: f64| {
        let mut out = Vec::new();
        if lo < d0 {
            out.push((lo, hi.min(d0), span(knots, p, n, d0)));
        }
        let (a, b) = (lo.max(d0), hi.min(d1));
        if a <= b {
            out.extend(knot_cuts(knots, p, n, a, b, continuity)?);
        }
        if hi > d1 {
            out.push((lo.max(d1), hi, span(knots, p, n, d1)));
        }
        Ok::<_, SolidError>(out)
    };
    let us = parts(&cn.u, cn.p, cn.nu, ua, ub, u0, u1)?;
    let vs = parts(&cn.v, cn.q, cn.nv, va, vb, v0, v1)?;
    let mut out: Option<Partials<Ivl>> = None;
    for &(a0, a1, ku) in &us {
        for &(b0, b1, kv) in &vs {
            let p = nurbs_partials_over_piece(cn, ku, kv, a0, a1, b0, b1, lk)?;
            // a part past an end of a cone may not reach its apex, the one point of the cone
            // on its axis: the part taken back to the end (its range in each direction
            // hulled with the domain's end it lies past) must be proved off the axis. That
            // set is connected and holds points of the end, which are the face's, so off the
            // axis it lies wholly on the face's nappe, the part with it. A part wholly past
            // the apex (on the other nappe, off the axis itself) is refused so: the way back
            // to the end crosses the axis
            let past = a0 < u0 || a1 > u1 || b0 < v0 || b1 > v1;
            if let (true, Some(cone)) = (past, ends.apex) {
                let domain = [u0, u1, v0, v1];
                if !back_to_the_end_off_the_axis(cn, ku, kv, [a0, a1, b0, b1], domain, cone)? {
                    return Err(refused());
                }
            }
            out = Some(match out {
                None => p,
                Some(h) => partials_hull(h, &p, lk),
            });
        }
    }
    out.ok_or_else(|| no_part_of_the_box(OP))
}

/// Whether the piece `(ku, kv)` of a cone's net over the part `[a0, a1] x [b0, b1]` past its
/// domain `[u0, u1] x [v0, v1]`, taken back to the end it lies past (each range hulled with
/// that end), is proved off the cone's axis: a coordinate of its radial vector
/// `P - O - ((P - O).Z) Z` bounded away from 0 over that set. The set is connected and holds
/// points of the end, which are the face's, so off the axis the part lies on the face's
/// nappe; a part wholly past the apex is not, since the way back crosses the axis
/// ([`nurbs_partials_over_box_ending`], #14986's review).
///
/// # Errors
///
/// Those of [`nurbs_partials_over_piece`].
fn back_to_the_end_off_the_axis(
    cn: &Nurbs,
    ku: usize,
    kv: usize,
    part: [f64; 4],
    domain: [f64; 4],
    cone: ConeAxis,
) -> Result<bool> {
    let [a0, a1, b0, b1] = part;
    let [u0, u1, v0, v1] = domain;
    let back = |lo: f64, hi: f64, d0: f64, d1: f64| (lo.min(d1), hi.max(d0));
    let (c0, c1) = back(a0, a1, u0, u1);
    let (e0, e1) = back(b0, b1, v0, v1);
    let to_end = nurbs_partials_over_piece(cn, ku, kv, c0, c1, e0, e1, 0)?;
    let x = to_end.at(0, 0);
    let [ox, oy, oz] = cone.origin.map(Ivl::from);
    let [zx, zy, zz] = cone.axis.map(Ivl::from);
    let (dx, dy, dz) = (x.x - ox, x.y - oy, x.z - oz);
    let h = dx * zx + dy * zy + dz * zz;
    let radial = [dx - h * zx, dy - h * zy, dz - h * zz];
    Ok(radial.iter().any(|c| c.mig() > 0.0))
}

/// Whether `e` is the refusal of a foot past its face's domain end, which `gn_try!` passes on
/// (the one failed evaluation that is not "nothing proved", #14284).
pub fn is_foot_past_domain_end(e: &SolidError) -> bool {
    matches!(e, SolidError::Failed(f) if matches!(f.reason, crate::error::Reason::FootPastDomainEnd { .. }))
}

/// `e`, the refusal [`FOOT_PAST_END`] of support `support`'s box `uv` over the piece `s`,
/// named ([`crate::error::Reason::FootPastDomainEnd`]); any other error unchanged.
fn name_foot_past_end(
    e: SolidError,
    support: usize,
    s: Ivl,
    uv: [[f64; 2]; 2],
    cn: &Nurbs,
) -> SolidError {
    match e {
        SolidError::Unsupported { reason, .. } if reason == FOOT_PAST_END => {
            let domain = [
                [knot(&cn.u, cn.p as isize), knot(&cn.u, cn.nu as isize)],
                [knot(&cn.v, cn.q as isize), knot(&cn.v, cn.nv as isize)],
            ];
            SolidError::Failed(Box::new(crate::error::Failure::new(
                OP,
                crate::error::Reason::FootPastDomainEnd {
                    support,
                    s: [s.lo, s.hi],
                    uv,
                    domain,
                },
            )))
        }
        e => e,
    }
}

/// A span the feet are enclosed over (`sm_GnSpanAt`, c5b6bb7): S, the feet's guesses at
/// its ends (their hull, widened, is the first box), each face's polynomial piece over it
/// and the leader's (`None`: the one the middle of S lies in).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanAt {
    /// `sS`.
    pub s: Ivl,
    /// `axA`: the feet's guesses at S's start.
    pub xa: [f64; 4],
    /// `axB`: and at its end.
    pub xb: [f64; 4],
    /// `aku`: each face's piece in u.
    pub ku: [usize; 2],
    /// `akv`: and in v.
    pub kv: [usize; 2],
    /// `lLeader`.
    pub leader: Option<usize>,
    /// Not upstream: a NURBS face's partials over a box are enclosed piece by piece
    /// ([`nurbs_partials_over_box`]), so the feet may cross knot lines (`ku`, `kv` unused for
    /// them), and the leader's series over S on the piece `leader` names (the caller cut S
    /// at the leader's knots: a point S on a knot, the side it names) or, `None`, piece by
    /// piece ([`leader_series_piecewise`]); `false`: on the pieces `ku`, `kv` and `leader`,
    /// continued (upstream's, which relies on the station invariant).
    pub piecewise: bool,
}

/// `sm_GnEnclose`: the feet's series over `S = [a.s, b.s]` (a point when they are one
/// station), to order `order_s` in s and `n` in tau, enclosed; `None` where Krawczyk's test
/// fails on S (or an evaluation fails: nothing is proved). `defs`: the faces that are
/// blends by their definitions, enclosed over the boxes (c5b6bb7).
///
/// # Errors
///
/// `InvalidInput` when `order_s` or `n` exceeds the series' size.
#[allow(clippy::too_many_arguments)]
pub fn gn_enclose(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order_s: usize,
    law: Option<&GnLaw<'_>>,
    defs: Option<&mut GnDefs<'_>>,
) -> Result<Option<Enclosure>> {
    let at = span_at(faces_n, a, b);
    gn_enclose_over(
        k,
        faces_n,
        leader_n,
        &at,
        r,
        side,
        n,
        order_s,
        law,
        defs,
        [EndContinuation::default(); 2],
    )
}

/// The span `[a.s, b.s]` as [`gn_enclose`] encloses the feet over it ([`SpanAt`]): the
/// stations' feet as the guesses, each face's polynomial piece the one the guesses' middle
/// lies in, the leader's the one the span's middle lies in, continued.
pub(crate) fn span_at(faces_n: [&Nurbs; 2], a: &GnStation, b: &GnStation) -> SpanAt {
    let ax = |c: usize| a.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
    let bx = |c: usize| b.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
    let mut at = SpanAt {
        s: Ivl::new(a.s, b.s),
        xa: [ax(0), ax(1), ax(2), ax(3)],
        xb: [bx(0), bx(1), bx(2), bx(3)],
        ku: [0; 2],
        kv: [0; 2],
        leader: None,
        piecewise: false,
    };
    // each face's polynomial piece over the span: the one its middle lies in. A station
    // stands where a foot crosses a knot line, so every foot over the span lies in that
    // piece, and the piece's polynomial, continued over the rest of a box, is the face
    // wherever a foot can be: the root Krawczyk's test proves unique in a box is the foot
    // (a definition's piece of its net is one between two of its stations, its polynomial
    // pieces the ones the faces under it have there)
    for (f, face) in faces_n.iter().enumerate() {
        let su = span(&face.u, face.p, face.nu, 0.5 * (ax(2 * f) + bx(2 * f)));
        let sv = span(
            &face.v,
            face.q,
            face.nv,
            0.5 * (ax(2 * f + 1) + bx(2 * f + 1)),
        );
        if let (Some(u), Some(v)) = (at.ku.get_mut(f), at.kv.get_mut(f)) {
            *u = su;
            *v = sv;
        }
    }
    at
}

/// `sm_GnEncloseOver` (c5b6bb7): the feet's series over `at.s`, to order `order_s` in s and
/// `n` in tau, enclosed; `None` where Krawczyk's test fails on S (or an evaluation fails:
/// nothing is proved). The centre's residual is evaluated once: the iterations keep the
/// centre.
///
/// **Across a knot line below `C^2` (not the fork's, tangency-labs/solidcraft#14284).** The
/// piecewise enclosure ([`SpanAt::piecewise`], no definitions) for a use of order 1 or less
/// (`order_s` here; `gn_enclose_over_using`'s `use_order` where the caller asks for more
/// orders than its own use takes, as the definition box's centred form does) whose box (the
/// guesses' hull, or a box the one solve's iterations form, #15183) crosses a face's knot line below
/// [`FEET_BOX_CONTINUITY`] by count (a rational circle's doubled quarter knot is `C^0` by
/// count, `C^1` only to rounding) takes the feet cell by cell instead of refusing them: each
/// polynomial piece of such a face the box touches, continued over the whole box, is the
/// face exactly on its own closed span, and those spans cover the box, so every foot is a
/// root of some cell's continued system, and each continued system is smooth, so Krawczyk's
/// operator is exact on it. A first pass solves each cell from the guesses; `H` is the hull
/// of the first box (the guesses' hull, where every cell starts) and the boxes it proves
/// (none proved: `None`). A second pass decides every cell of `H` over `H` itself: `K(H)`
/// inside `H` (a unique root of that cell's system in `H`, its box `K(H)` tightened) or
/// `K(H)` off `H` in some coordinate (no root in `H`). Every root of a cell's system in `H`
/// is in its `K(H)`, so every foot in `H` is in the box of its cell. The result is the hull
/// of the enclosures of the cells whose root's box meets the cell's own closed span (a root
/// outside it is not on the face): the feet that exist in `H`. `None` there (no cell proved
/// in the first pass, or every cell of `H` excluded or off its own span) is, as everywhere
/// here, "not proved", never "no foot": no caller infers an absence from it (the one caller
/// on this path, the definition box's `partials_on`, refuses the box).
/// Roots of two cells kept whose boxes meet are hulled: one foot seen from both sides of the
/// line, or two feet within one box, each enclosed; uniqueness is not claimed then. It is
/// refused (`Unsupported`, by name) where a cell of `H` is not decided, where two kept
/// roots' boxes are apart (two feet the hull would join across a gap), or where `H` touches more than `CELL_PIECES_PER_DIRECTION` (2) pieces of
/// a face in a direction (it spans a whole piece: the span is to be cut); a box past a face's
/// end its kind does not continue is refused `FootPastDomainEnd` as the one solve refuses it,
/// and past an end it continues each cell there is the end span continued (#14284, a cone's
/// part kept off its apex). So a pass costs
/// at most 16 solves, one per cell, whatever the nets' knot counts, with no recursion. These
/// refusals say why a box is not proved at its width, never that the feet are not there:
/// the definition box passes them on, the tangent-edge margin halves its piece on any
/// failure, and a certificate's levels cut the span on it (`SM_GN_TRY`). A
/// box that crosses no such
/// line, a use of order 2 or more (a mean-value form of a definition over its box, which
/// needs the face `C^2` across it), and an enclosure with definitions take the one solve
/// over the hull of the cells' partials as before. Where the guesses' hull misses such a line
/// and the one solve's contraction forms a box across it (#15183: a root on the line, just
/// outside the guesses), that box is one the one solve can never prove (`knot_cuts` refuses
/// its partials), so the loop stops there before evaluating anything over it, and the cell
/// path starts from the hull of the first box and that one, each face's cells listed from
/// the hull (`from_the_crossing`).
///
/// # Errors
///
/// `InvalidInput` when `order_s` or `n` exceeds the series' size; `Unsupported` where the
/// cells across a knot line are refused (above).
#[allow(clippy::too_many_arguments)]
pub fn gn_enclose_over(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    at: &SpanAt,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order_s: usize,
    law: Option<&GnLaw<'_>>,
    defs: Option<&mut GnDefs<'_>>,
    ends: [EndContinuation; 2],
) -> Result<Option<Enclosure>> {
    gn_enclose_over_using(
        k, faces_n, leader_n, at, r, side, n, order_s, law, defs, ends, order_s,
    )
}

/// [`gn_enclose_over`] for a caller whose use of the result takes partials of order
/// `use_order` (at most `order_s`): the definition box's centred form asks for one order
/// more than its caller uses, to bound the rest, and where the feet's box crosses a knot it
/// returns those partials point by point. A use of order 1 or less takes a box across a
/// knot line below `C^2` cell by cell (see [`gn_enclose_over`]).
///
/// # Errors
///
/// As [`gn_enclose_over`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn gn_enclose_over_using(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    at: &SpanAt,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order_s: usize,
    law: Option<&GnLaw<'_>>,
    defs: Option<&mut GnDefs<'_>>,
    ends: [EndContinuation; 2],
    use_order: usize,
) -> Result<Option<Enclosure>> {
    crate::profile::profile_scope!(k, "blend::certificate::gn_enclose_over");
    let divert = at.piecewise && use_order <= 1 && defs.is_none();
    let enclose = |cells: [FaceCell; 2], over: Option<[Ivl; 4]>| {
        enclose_over_cells(
            k, faces_n, leader_n, at, r, side, n, order_s, law, None, ends, cells, over, false,
        )
    };
    let (_, x0) = guess_box(at);
    if divert {
        let low = low_lines_in(faces_n, &x0);
        if low.iter().any(|&l| l) {
            return enclose_by_cells(faces_n, ends, at.s, &x0, low, enclose);
        }
    }
    let cells = [FaceCell::Hull; 2];
    match enclose_over_cells(
        k, faces_n, leader_n, at, r, side, n, order_s, law, defs, ends, cells, None, divert,
    )? {
        Inner::Proved(e) => {
            let (enc, _) = *e;
            Ok(Some(enc))
        }
        // the one solve formed a box across such a line (#15183): from the hull of its first
        // box and that one, cell by cell, each face's cells listed from the hull
        Inner::Crosses(b) => {
            let (x1, low) = from_the_crossing(faces_n, &x0, &b);
            enclose_by_cells(faces_n, ends, at.s, &x1, low, enclose)
        }
        Inner::Excluded | Inner::Straddles(_) | Inner::Unproved => Ok(None),
    }
}

/// The feet over `at` (piecewise, no definitions, order `order_s` in s and `n` in tau) where
/// their first box crosses a face's knot line below [`FEET_BOX_CONTINUITY`] (T-4812): each
/// face whose part of the box crosses such a line taken on the one polynomial piece the
/// point `held` (its `(u, v)`) lies in, continued over the box; the other face as
/// [`gn_enclose_over_using`] takes it, the hull of its parts. One solve, no cells: the
/// continued piece is smooth, so Krawczyk's operator is exact on its system at any order.
///
/// Only for a caller that knows every foot over `at.s` lies in that piece's closed span,
/// where the continued piece is the face: the definition box's net piece, between two of
/// its stations (`partials_on` in [`super::definition_box`] states why). `None` where no
/// face's first box crosses such a line (not this case), where Krawczyk's test fails, or
/// where the root it proves does not meet the piece's closed span (not on the face). With
/// the enclosure, which faces were taken on their held piece (the others hulled): a hulled
/// face's part of the box may still cross a knot line of `C^2` or more by count, where the
/// part is only as smooth as that line ([`every_crossing_face_held`]).
///
/// # Errors
///
/// As [`gn_enclose_over`]; a box past a face's end its kind does not continue is refused
/// by name (`FootPastDomainEnd`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn gn_enclose_on_held_pieces(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    at: &SpanAt,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order_s: usize,
    law: Option<&GnLaw<'_>>,
    ends: [EndContinuation; 2],
    held: [[f64; 2]; 2],
) -> Result<Option<(Enclosure, [bool; 2])>> {
    let (_, x0) = guess_box(at);
    let low = low_lines_in(faces_n, &x0);
    if !low.iter().any(|&l| l) {
        return Ok(None);
    }
    let [n0, n1] = faces_n;
    let [[u0, v0], [u1, v1]] = held;
    let cell = |n: &Nurbs, low: bool, u: f64, v: f64| {
        if low {
            FaceCell::Piece(span(&n.u, n.p, n.nu, u), span(&n.v, n.q, n.nv, v))
        } else {
            FaceCell::Hull
        }
    };
    let [l0, l1] = low;
    let cells = [cell(n0, l0, u0, v0), cell(n1, l1, u1, v1)];
    match enclose_over_cells(
        k, faces_n, leader_n, at, r, side, n, order_s, law, None, ends, cells, None, false,
    )? {
        Inner::Proved(e) => {
            let (enc, b) = *e;
            let [c0, c1] = cells;
            let on = meets_own_cell(n0, c0, &b, 0) && meets_own_cell(n1, c1, &b, 1);
            Ok(on.then_some((enc, low)))
        }
        Inner::Excluded | Inner::Straddles(_) | Inner::Crosses(_) | Inner::Unproved => Ok(None),
    }
}

/// Per face, whether its part of the enclosed feet's box `e.x` crosses any knot line of
/// its net (strictly inside the part, at any continuity).
pub(crate) fn feet_cross_a_knot(faces_n: [&Nurbs; 2], e: &Enclosure) -> [bool; 2] {
    let [n0, n1] = faces_n;
    let one = |n: &Nurbs, f: usize| {
        let xu = e.x.get(2 * f).map_or_else(Ivl::whole, |x| x.at(0, 0));
        let xv = e.x.get(2 * f + 1).map_or_else(Ivl::whole, |x| x.at(0, 0));
        crosses_a_knot(&n.u, n.p, n.nu, xu.lo, xu.hi)
            || crosses_a_knot(&n.v, n.q, n.nv, xv.lo, xv.hi)
    };
    [one(n0, 0), one(n1, 1)]
}

/// Whether feet enclosed by [`gn_enclose_on_held_pieces`] (`on_piece`: the faces it took on
/// their held piece) are smooth to every order over the box: every face whose part of the
/// box crosses a knot line was taken on its held piece (one polynomial piece continued).
/// A hulled face's part across a line (`C^2` or more by count, as only lines below `C^2`
/// are held) is only as smooth as that line: past it the face's higher partials jump, so
/// a Taylor expansion over the box past the line's continuity has no valid remainder
/// there (T-4812, kernel review of #28338).
pub(crate) fn every_crossing_face_held(
    faces_n: [&Nurbs; 2],
    e: &Enclosure,
    on_piece: [bool; 2],
) -> bool {
    feet_cross_a_knot(faces_n, e)
        .iter()
        .zip(on_piece)
        .all(|(&crossed, held)| !crossed || held)
}

/// Whether each face's part of the box `x` crosses one of its knot lines below
/// [`FEET_BOX_CONTINUITY`].
fn low_lines_in(faces_n: [&Nurbs; 2], x: &[Ivl; 4]) -> [bool; 2] {
    let [f0, f1] = faces_n;
    [crosses_low_line_at(f0, x, 0), crosses_low_line_at(f1, x, 1)]
}

/// The cell path's first box when the one solve forms `b` across a knot line below `C^2`
/// (#15183): the hull of its first box `x0` and `b` (the loop's boxes share their centre, so
/// in each coordinate the wider), and the faces whose part of that hull crosses such a line.
/// The faces are read from the hull, not from `b`: a coordinate where `b` is the narrower can
/// cross a line in the hull alone, and a face listed whole there would be refused on every
/// cell.
fn from_the_crossing(faces_n: [&Nurbs; 2], x0: &[Ivl; 4], b: &[Ivl; 4]) -> ([Ivl; 4], [bool; 2]) {
    let x1 = core::array::from_fn(|i| ivl_at(x0, i).hull(ivl_at(b, i)));
    let low = low_lines_in(faces_n, &x1);
    (x1, low)
}

/// How [`enclose_over_cells`] takes a face's partials over a box in the piecewise
/// enclosure: the hull of its cut parts ([`nurbs_partials_over_box_ending`]), or one
/// polynomial piece `(ku, kv)` continued over the whole box (refused past the face's knots).
#[derive(Clone, Copy, Debug, PartialEq)]
enum FaceCell {
    Hull,
    Piece(usize, usize),
}

/// What [`enclose_over_cells`] decides: the feet enclosed with their box; over a given box
/// only, no root in it (`Excluded`) or `K` meeting the box without lying inside it
/// (`Straddles`, with that `K`, the step's `q < 1`); or nothing proved.
enum Inner {
    Proved(Box<(Enclosure, [Ivl; 4])>),
    Excluded,
    Straddles([Ivl; 4]),
    /// The one solve's next box, across a knot line below `C^2` (only where asked to divert).
    Crosses([Ivl; 4]),
    Unproved,
}

/// The most rounds of the second pass of [`enclose_by_cells`], each taking `H` over the
/// `K`s that straddled it, widened: the fork's count of Krawczyk steps from a box.
const SECOND_PASS_ROUNDS: usize = 8;

/// `x` widened as the Krawczyk loop widens a box it does not prove (its half widths
/// `w` to `1.5 w + 1e-12 (1 + |m|)` about the middles `m`), so the next step's `K` can
/// fall strictly inside a box that holds it.
fn widened(x: &[Ivl; 4]) -> [Ivl; 4] {
    x.map(|xi| {
        let (m, w) = (xi.mid(), 0.5 * (xi.hi - xi.lo));
        let rr = 1.5 * w + 1.0e-12 * (1.0 + m.abs());
        Ivl::new(m - rr, m + rr)
    })
}

/// The guesses' middle and the first feet's box about it ([`gn_enclose_over`]).
fn guess_box(at: &SpanAt) -> ([f64; 4], [Ivl; 4]) {
    let mut xm = [0.0_f64; 4];
    let mut bx_ = [IZ; 4];
    for (c, (m, xc)) in xm.iter_mut().zip(bx_.iter_mut()).enumerate() {
        let lo = at.xa.get(c).copied().unwrap_or(f64::NAN);
        let hi = at.xb.get(c).copied().unwrap_or(f64::NAN);
        *m = 0.5 * (lo + hi);
        let w = 0.5 * (hi - lo).abs() + 1.0e-9 * (1.0 + m.abs());
        *xc = Ivl::new(*m - 2.0 * w, *m + 2.0 * w);
    }
    (xm, bx_)
}

/// Pieces of a parameter range: `(from, to, span)`, as [`knot_cuts`] returns them.
pub(crate) type KnotPieces = Vec<(f64, f64, usize)>;

/// The pieces of `[lo, hi]` when it crosses exactly one knot line `x` below `continuity`
/// ([`below_continuity`]) and its part on one side of the line (the shorter; the upper on
/// a tie) is at most `limit` wide: the other side's pieces ([`knot_cuts`]), then that
/// side's polynomial continued over the short part, the line treated as an end of the
/// net. Returns the pieces, the short part's width and whether it is the lower part (the
/// first piece; else the last). The continued polynomial `S~` at a parameter `W` of the
/// short part lies within the first partials' size times the width of its value at `x`,
/// the limit of the surface from the kept side (a point of the surface's closure), so
/// `|C - S~(W)|` plus that slack bounds `C`'s distance to the surface; a caller that takes
/// point values from the surface's own piece `S` over the short part and bounds the gap
/// to the image point `S(W)` adds `sup |S - S~|` there twice (`NetSurface::partials`). (#18219: a trim along a face's boundary that is a
/// C^0 join of an extended net crosses the join by rounding at every depth.) `None` when
/// the box crosses no such line or more than one, the short part is wider than `limit`,
/// or another knot lies strictly inside the short part (its surface is then more than one
/// span).
pub(crate) fn past_one_low_line(
    knots: &[f64],
    p: usize,
    n: usize,
    lo: f64,
    hi: f64,
    continuity: usize,
    limit: f64,
) -> Option<(KnotPieces, f64, bool)> {
    let mut prev = f64::NAN;
    let mut line: Option<f64> = None;
    for &x in knots {
        if x > lo && x < hi && x != prev && below_continuity(knots, p, x, continuity) {
            if line.is_some() {
                return None;
            }
            line = Some(x);
        }
        prev = x;
    }
    let x = line?;
    let (below, above) = (x - lo, hi - x);
    // (the short part's true surface is one span: no other knot strictly inside it, so
    // `sup |S - S~|` over it is that span's polynomial against the kept side's)
    let (s0, s1) = if below < above { (lo, x) } else { (x, hi) };
    if knots.iter().any(|&k| k > s0 && k < s1) {
        return None;
    }
    if below < above {
        if !matches!(
            below.partial_cmp(&limit),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        ) {
            return None;
        }
        let mut cuts = knot_cuts(knots, p, n, x, hi, continuity).ok()?;
        let kept = cuts.first()?.2;
        cuts.insert(0, (lo, x, kept));
        Some((cuts, below, true))
    } else {
        if !matches!(
            above.partial_cmp(&limit),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        ) {
            return None;
        }
        let mut cuts = knot_cuts(knots, p, n, lo, x, continuity).ok()?;
        let kept = cuts.last()?.2;
        cuts.push((x, hi, kept));
        Some((cuts, above, false))
    }
}

/// Whether `[lo, hi]` crosses a knot line of `knots` (strictly inside it) below
/// `continuity` ([`below_continuity`]), the lines [`knot_cuts`] refuses, visited as it
/// visits them.
fn crosses_low_line(knots: &[f64], p: usize, lo: f64, hi: f64, continuity: usize) -> bool {
    let mut prev = f64::NAN;
    let mut low = false;
    for &x in knots {
        if x > lo && x < hi && x != prev {
            low |= below_continuity(knots, p, x, continuity);
        }
        prev = x;
    }
    low
}

/// Whether face `f`'s part of the feet's box `x` crosses one of its knot lines below
/// [`FEET_BOX_CONTINUITY`].
fn crosses_low_line_at(cn: &Nurbs, x: &[Ivl; 4], f: usize) -> bool {
    let (u, v) = (ivl_at(x, 2 * f), ivl_at(x, 2 * f + 1));
    crosses_low_line(&cn.u, cn.p, u.lo, u.hi, FEET_BOX_CONTINUITY)
        || crosses_low_line(&cn.v, cn.q, v.lo, v.hi, FEET_BOX_CONTINUITY)
}

/// The most pieces of a face, per direction, a feet's box is taken over cell by cell: the
/// two on either side of one knot line. A box across a knot line is the feet's box of one
/// span's piece, and a box that reaches past the next line spans a whole piece of the face
/// within it, where the span is to be cut (the certificate's levels), not enclosed whole;
/// so it is refused by name. A face's cells are then at most 2 x 2, a pass's solves at most
/// 16, whatever the net's knot counts.
const CELL_PIECES_PER_DIRECTION: usize = 2;

/// Why [`face_cells`] gives no cells.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NoCells {
    /// The box runs past the face's knots in a direction its kind does not continue
    /// ([`EndContinuation`]).
    PastKnots,
    /// The box touches more than [`CELL_PIECES_PER_DIRECTION`] pieces in a direction.
    TooMany,
}

/// The cells of face `f` over the feet's box `x`: `Hull` where `piece` is false, else every
/// polynomial piece the box touches. Past the net's end in a direction `ends` continues
/// (degree 1 there, #14284) the box takes the end span, continued: its part within the
/// domain is cut, and the end span is the piece past the end.
fn face_cells(
    cn: &Nurbs,
    x: &[Ivl; 4],
    f: usize,
    piece: bool,
    ends: EndContinuation,
) -> core::result::Result<Vec<FaceCell>, NoCells> {
    if !piece {
        return Ok(vec![FaceCell::Hull]);
    }
    let (u, v) = (ivl_at(x, 2 * f), ivl_at(x, 2 * f + 1));
    // a direction's range within the domain, where the box runs past an end the kind
    // continues; past an end it does not continue, no cells
    let within = |knots: &[f64], p: usize, n: usize, lo: f64, hi: f64, on: bool| {
        let (d0, d1) = (knot(knots, p as isize), knot(knots, n as isize));
        if lo >= d0 && hi <= d1 {
            return Ok((lo, hi));
        }
        if !(on && p == 1 && lo <= hi) {
            return Err(NoCells::PastKnots);
        }
        // wholly past an end: the end itself, whose span is the one continued
        // (cmin/cmax, not f64::clamp: a NaN knot reads as NaN, never a panic)
        Ok((cmin(cmax(lo, d0), d1), cmin(cmax(hi, d0), d1)))
    };
    let (ul, uh) = within(&cn.u, cn.p, cn.nu, u.lo, u.hi, ends.u)?;
    let (vl, vh) = within(&cn.v, cn.q, cn.nv, v.lo, v.hi, ends.v)?;
    let us = knot_cuts(&cn.u, cn.p, cn.nu, ul, uh, 0).map_err(|_| NoCells::PastKnots)?;
    let vs = knot_cuts(&cn.v, cn.q, cn.nv, vl, vh, 0).map_err(|_| NoCells::PastKnots)?;
    if us.len() > CELL_PIECES_PER_DIRECTION || vs.len() > CELL_PIECES_PER_DIRECTION {
        return Err(NoCells::TooMany);
    }
    let mut out = Vec::new();
    for &(_, _, ku) in &us {
        for &(_, _, kv) in &vs {
            let c = FaceCell::Piece(ku, kv);
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    Ok(out)
}

/// Whether face `f`'s part of the box `x` meets the closed span of its cell.
fn meets_own_cell(cn: &Nurbs, cell: FaceCell, x: &[Ivl; 4], f: usize) -> bool {
    let FaceCell::Piece(ku, kv) = cell else {
        return true;
    };
    let (u, v) = (ivl_at(x, 2 * f), ivl_at(x, 2 * f + 1));
    let (u0, u1) = (knot(&cn.u, ku as isize), knot(&cn.u, ku as isize + 1));
    let (v0, v1) = (knot(&cn.v, kv as isize), knot(&cn.v, kv as isize + 1));
    u.lo <= u1 && u.hi >= u0 && v.lo <= v1 && v.hi >= v0
}

/// Krawczyk's `K` against its box `x`, coordinate by coordinate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KVerdict {
    /// Every `K_i` strictly inside `x_i` (with `q < 1`, a unique root in `x`).
    Inside,
    /// Some `K_i` apart from `x_i`: no root in `x`.
    Off,
    /// Neither: nothing decided.
    Straddles,
}

/// [`KVerdict`] of `k` against `x`. Inside is strict: a `K_i` touching `x_i`'s end is not
/// inside, and a NaN end is never inside nor off.
fn classify_k(k: &[Ivl; 4], x: &[Ivl; 4]) -> KVerdict {
    if k.iter()
        .zip(x)
        .all(|(ki, xi)| ki.lo > xi.lo && ki.hi < xi.hi)
    {
        KVerdict::Inside
    } else if k
        .iter()
        .zip(x)
        .any(|(ki, xi)| ki.hi < xi.lo || ki.lo > xi.hi)
    {
        KVerdict::Off
    } else {
        KVerdict::Straddles
    }
}

/// Every interval of `a` meets `b`'s.
fn boxes_meet(a: &[Ivl; 4], b: &[Ivl; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.lo <= y.hi && y.lo <= x.hi)
}

fn ser_hull(a: &mut Ser<Ivl>, b: &Ser<Ivl>) {
    for (ra, rb) in a.c.iter_mut().zip(b.c.iter()) {
        for (ca, cb) in ra.iter_mut().zip(rb) {
            *ca = ca.hull(*cb);
        }
    }
}

fn vser_hull(a: &mut VSer<Ivl>, b: &VSer<Ivl>) {
    for (sa, sb) in a.a.iter_mut().zip(&b.a) {
        ser_hull(sa, sb);
    }
}

/// The hull of two enclosures: each series' coefficients hulled, the greatest `ds` and the
/// least `ds_lo`.
fn enclosure_hull(a: &mut Enclosure, b: &Enclosure) {
    for (fa, fb) in a.f.iter_mut().zip(&b.f) {
        vser_hull(fa, fb);
    }
    for (xa, xb) in a.x.iter_mut().zip(&b.x) {
        ser_hull(xa, xb);
    }
    for (da, db) in a.ds.iter_mut().zip(&b.ds) {
        for (x, &y) in da.iter_mut().zip(db) {
            *x = cmax(*x, y);
        }
    }
    for (da, db) in a.ds_lo.iter_mut().zip(&b.ds_lo) {
        for (x, &y) in da.iter_mut().zip(db) {
            *x = cmin(*x, y);
        }
    }
    vser_hull(&mut a.v, &b.v);
}

/// [`gn_enclose_over`] cell by cell across knot lines below [`FEET_BOX_CONTINUITY`] (see
/// there): `low[f]`, face `f`'s first box crosses one; `enclose(cells, over)` encloses the
/// feet with each face's partials taken by its cell, from the guesses or over `over`.
fn enclose_by_cells(
    faces_n: [&Nurbs; 2],
    ends: [EndContinuation; 2],
    s: Ivl,
    x0: &[Ivl; 4],
    low: [bool; 2],
    mut enclose: impl FnMut([FaceCell; 2], Option<[Ivl; 4]>) -> Result<Inner>,
) -> Result<Option<Enclosure>> {
    let refused = |reason| SolidError::Unsupported {
        operation: OP,
        reason,
    };
    let [n0, n1] = faces_n;
    let [e0, e1] = ends;
    let combos = |x: &[Ivl; 4],
                  piece: [bool; 2]|
     -> core::result::Result<Vec<[FaceCell; 2]>, (NoCells, usize)> {
        let c0 = face_cells(n0, x, 0, piece[0], e0).map_err(|e| (e, 0))?;
        let c1 = face_cells(n1, x, 1, piece[1], e1).map_err(|e| (e, 1))?;
        let mut out = Vec::new();
        for &a in &c0 {
            for &b in &c1 {
                out.push([a, b]);
            }
        }
        Ok(out)
    };
    let too_many =
        || refused("a feet's box across a knot line spans a whole piece of the face: cut the span");
    // a box past a face's end its kind does not continue: refused by name, as the one solve
    // refuses it (FootPastDomainEnd, which SM_GN_TRY passes on)
    let past_end = |x: &[Ivl; 4], f: usize| {
        let (u, v) = (ivl_at(x, 2 * f), ivl_at(x, 2 * f + 1));
        let cn = if f == 0 { n0 } else { n1 };
        let raw = refused(FOOT_PAST_END);
        name_foot_past_end(raw, f, s, [[u.lo, u.hi], [v.lo, v.hi]], cn)
    };
    // the first pass: each cell from the guesses. H: the hull of the first box (the one
    // every cell's iterations start from) and the boxes proved; nothing proved, no H
    let first = match combos(x0, low) {
        Ok(c) => c,
        Err((NoCells::PastKnots, f)) => return Err(past_end(x0, f)),
        Err((NoCells::TooMany, _)) => return Err(too_many()),
    };
    let mut h = *x0;
    let mut any = false;
    for cells in first {
        if let Inner::Proved(e) = enclose(cells, None)? {
            let b = e.1;
            h = core::array::from_fn(|i| ivl_at(&h, i).hull(ivl_at(&b, i)));
            any = true;
        }
    }
    if !any {
        return Ok(None);
    }
    // the second pass: every cell of H decided over H. A cell whose K meets H without lying
    // inside it (a root on H's edge: H is the hull of the boxes it came from) takes H over
    // that K widened, and every cell is decided again over the wider H, at most SECOND_PASS_ROUNDS
    // rounds; a cell still undecided then is refused
    let not_decided =
        || refused("a cell of a feet's box across a knot line is not decided by Krawczyk's test");
    let mut round = 1;
    let kept = loop {
        let piece = [
            low[0] || crosses_low_line_at(n0, &h, 0),
            low[1] || crosses_low_line_at(n1, &h, 1),
        ];
        let second = match combos(&h, piece) {
            Ok(c) => c,
            Err((NoCells::PastKnots, f)) => return Err(past_end(&h, f)),
            Err((NoCells::TooMany, _)) => return Err(too_many()),
        };
        let mut kept: Vec<(Enclosure, [Ivl; 4])> = Vec::new();
        let mut grow: Option<[Ivl; 4]> = None;
        for cells in second {
            match enclose(cells, Some(h))? {
                Inner::Proved(e) => {
                    let (enc, b) = *e;
                    let [c0, c1] = cells;
                    if meets_own_cell(n0, c0, &b, 0) && meets_own_cell(n1, c1, &b, 1) {
                        if kept.iter().any(|(_, kb)| !boxes_meet(kb, &b)) {
                            return Err(refused(
                                "two feet across a knot line: two cells' roots apart, each on its own cell",
                            ));
                        }
                        kept.push((enc, b));
                    }
                }
                Inner::Excluded => {}
                Inner::Straddles(k) => {
                    // H with that K widened (the room its next step needs), never H itself
                    // widened: H's other coordinates keep their width
                    let g = grow.unwrap_or(h);
                    let wk = widened(&k);
                    grow = Some(core::array::from_fn(|i| ivl_at(&g, i).hull(ivl_at(&wk, i))));
                }
                Inner::Crosses(_) | Inner::Unproved => return Err(not_decided()),
            }
        }
        match grow {
            None => break kept,
            Some(g) if round < SECOND_PASS_ROUNDS => {
                h = g;
                round += 1;
            }
            Some(_) => return Err(not_decided()),
        }
    };
    let mut kept = kept.into_iter();
    let Some((mut acc, _)) = kept.next() else {
        return Ok(None);
    };
    for (e, _) in kept {
        enclosure_hull(&mut acc, &e);
    }
    Ok(Some(acc))
}

/// [`gn_enclose_over`]'s one solve: each face's partials by its cell ([`FaceCell`]), the
/// feet's box from the guesses (Krawczyk's iterations, as the fork) or, with `over`, that
/// box decided by one Krawczyk step: its `K` inside it (proved), off it in some coordinate
/// (excluded), else not proved.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn enclose_over_cells(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    at: &SpanAt,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order_s: usize,
    law: Option<&GnLaw<'_>>,
    defs: Option<&mut GnDefs<'_>>,
    ends: [EndContinuation; 2],
    cells: [FaceCell; 2],
    over: Option<[Ivl; 4]>,
    divert: bool,
) -> Result<Inner> {
    let s = at.s;
    let tr = Trunc::new(order_s, n)?;
    // a ball whose radius varies: its law over the span (0d43b4c)
    let rule = law.and_then(GnLaw::rule);
    let law_r = match law {
        Some(law @ GnLaw::Curve { .. }) => {
            Some(gn_try!(law_series_over(law, s, order_s), Inner::Unproved))
        }
        _ => None,
    };
    let law_r = law_r.as_ref();
    let (leader, tangent) = if at.piecewise && at.leader.is_none() {
        gn_try!(leader_series_piecewise(leader_n, s, tr), Inner::Unproved)
    } else {
        gn_try!(
            leader_series_over(leader_n, s, tr, at.leader),
            Inner::Unproved
        )
    };
    let [ku0, ku1] = at.ku;
    let [kv0, kv1] = at.kv;
    let mut defs = defs;
    let mut partials_over = |xl: [f64; 4], xh: [f64; 4], lk: usize| -> Result<[Partials<Ivl>; 2]> {
        let [n0, n1] = faces_n;
        let [l0, l1, l2, l3] = xl;
        let [h0, h1, h2, h3] = xh;
        let (d0, d1) = match defs.as_deref_mut() {
            Some(d) => {
                let [a0, a1] = &mut d.faces;
                (a0.as_mut(), a1.as_mut())
            }
            None => (None, None),
        };
        if at.piecewise && d0.is_none() && d1.is_none() {
            let [e0, e1] = ends;
            let [c0, c1] = cells;
            let one = |n: &Nurbs, e: EndContinuation, f: usize, uv: [f64; 4], cell: FaceCell| {
                let [ua, ub, va, vb] = uv;
                match cell {
                    FaceCell::Hull => nurbs_partials_over_box_ending(
                        n,
                        e,
                        ua,
                        ub,
                        va,
                        vb,
                        lk,
                        FEET_BOX_CONTINUITY,
                    )
                    .map_err(|err| name_foot_past_end(err, f, s, [[ua, ub], [va, vb]], n)),
                    // a cell's piece continued over the box, never past the face's knots
                    // a cell's piece continued over the box: past the net's end only in a
                    // direction the kind continues and only the end span there (#14284's
                    // continuation), a cone's part kept off its apex
                    FaceCell::Piece(ku, kv) => {
                        let (u0, u1) = (knot(&n.u, n.p as isize), knot(&n.u, n.nu as isize));
                        let (v0, v1) = (knot(&n.v, n.q as isize), knot(&n.v, n.nv as isize));
                        let ok = |k: usize,
                                  knots: &[f64],
                                  p: usize,
                                  nn: usize,
                                  lo: f64,
                                  hi: f64,
                                  d0: f64,
                                  d1: f64,
                                  on: bool| {
                            let low_end = lo >= d0 || (on && p == 1 && k == span(knots, p, nn, d0));
                            let high_end =
                                hi <= d1 || (on && p == 1 && k == span(knots, p, nn, d1));
                            low_end && high_end
                        };
                        let named = |err| name_foot_past_end(err, f, s, [[ua, ub], [va, vb]], n);
                        let past_end = || {
                            named(SolidError::Unsupported {
                                operation: OP,
                                reason: FOOT_PAST_END,
                            })
                        };
                        let continued = ua <= ub
                            && va <= vb
                            && ok(ku, &n.u, n.p, n.nu, ua, ub, u0, u1, e.u)
                            && ok(kv, &n.v, n.q, n.nv, va, vb, v0, v1, e.v);
                        if !continued {
                            return Err(past_end());
                        }
                        let past = ua < u0 || ub > u1 || va < v0 || vb > v1;
                        if let (true, Some(cone)) = (past, e.apex) {
                            let domain = [u0, u1, v0, v1];
                            let part = [ua, ub, va, vb];
                            if !back_to_the_end_off_the_axis(n, ku, kv, part, domain, cone)? {
                                return Err(past_end());
                            }
                        }
                        nurbs_partials_over_piece(n, ku, kv, ua, ub, va, vb, lk)
                    }
                }
            };
            return Ok([
                one(n0, e0, 0, [l0, h0, l1, h1], c0)?,
                one(n1, e1, 1, [l2, h2, l3, h3], c1)?,
            ]);
        }
        Ok([
            face_partials_over(k, n0, d0, ku0, kv0, l0, h0, l1, h1, lk)?,
            face_partials_over(k, n1, d1, ku1, kv1, l2, h2, l3, h3, lk)?,
        ])
    };

    // the feet's box: Krawczyk's operator from the guesses' hull, or over the box given
    let (mut xm, mut bx_) = guess_box(at);
    if let Some(h) = over {
        bx_ = h;
        xm = h.map(Ivl::mid);
    }
    let mut y = [[0.0_f64; 4]; 4];
    let mut cm = [[IZ; 4]; 4];
    let mut q = f64::INFINITY;
    // the norm q is taken in: the maximum norm (`None`), or scaled by the unknowns' own
    // scales (#13692, [`contraction_in`])
    let mut scales: Option<[f64; 4]> = None;
    let mut proved = false;
    // G at the box's centre (which the iterations keep) for every s in the span
    let sg = {
        let pc = gn_try!(partials_over(xm, xm, 2), Inner::Unproved);
        let [pc0, pc1] = &pc;
        gn_try!(
            gn_evaluate_point_ref(
                [pc0, pc1],
                &xm.map(Ivl::from),
                &leader,
                &tangent,
                r,
                side,
                law_r,
                rule
            ),
            Inner::Unproved
        )
    };
    let mut it = 0;
    while it < 8 && !proved {
        it += 1;
        // the Jacobian over the box
        let pb = gn_try!(
            partials_over(bx_.map(|x| x.lo), bx_.map(|x| x.hi), 2),
            Inner::Unproved
        );
        let [pb0, pb1] = &pb;
        let jac = gn_try!(
            gn_jacobian_ref([pb0, pb1], &bx_, &leader, &tangent, r, side, law_r, rule),
            Inner::Unproved
        );
        let jm = jac.map(|row| row.map(Ivl::mid));
        y = gn_try!(inverse4(&jm), Inner::Unproved);
        (cm, q, scales) = contraction_in(&y, &jac, &jm);
        let kk = k_operator(&xm, &y, &sg, &cm, &bx_);
        let verdict = classify_k(&kk, &bx_);
        let inside = q < 1.0 && verdict == KVerdict::Inside;
        if inside {
            for (xi, ki) in bx_.iter_mut().zip(&kk) {
                *xi = Ivl::new(cmax(xi.lo, ki.lo), cmin(xi.hi, ki.hi));
            }
            proved = true;
        } else if over.is_some() {
            // over a given box, one step decides: every root in it is in K, so K off the
            // box in some coordinate is no root there
            return Ok(match verdict {
                KVerdict::Off => Inner::Excluded,
                // K meets the box: widened over K, the box may take it inside (the second
                // pass's next round); a step that does not contract decides nothing
                KVerdict::Straddles if q < 1.0 => Inner::Straddles(kk),
                KVerdict::Straddles | KVerdict::Inside => Inner::Unproved,
            });
        } else {
            let contracts = q < 1.0;
            if !contracts {
                return Ok(Inner::Unproved); // the span is too long for its Jacobian to be one preconditioner's
            }
            // the next box from the contraction: K's radii are at most d + |C| w for a box
            // of radii w about the centre, d those of Y G, so the box of radii
            // w = (I - |C|)^-1 d holds its K; a half more, to clear rounding and the change
            // of C with the box
            let mut d = [0.0_f64; 4];
            for (di, yi) in d.iter_mut().zip(&y) {
                let mut v = IZ;
                for (&yij, &gj) in yi.iter().zip(&sg) {
                    v = v + Ivl::from(yij) * gj;
                }
                *di = (v - Ivl::from(v.mid())).mag() + v.mid().abs();
            }
            let mut w = d;
            for _ in 0..200 {
                let mut wn = [0.0_f64; 4];
                for ((wni, &di), ci) in wn.iter_mut().zip(&d).zip(&cm) {
                    *wni = di;
                    for (cij, &wj) in ci.iter().zip(&w) {
                        *wni += cij.mag() * wj;
                    }
                }
                w = wn;
            }
            for ((xi, &wi), &mi) in bx_.iter_mut().zip(&w).zip(&xm) {
                let rr = 1.5 * wi + 1.0e-12 * (1.0 + mi.abs());
                if !rr.is_finite() {
                    return Ok(Inner::Unproved);
                }
                *xi = Ivl::new(mi - rr, mi + rr);
            }
            // a box across a knot line below C^2, for a use of order 1 or less: the one solve
            // can never prove it (`knot_cuts` refuses its partials, so the next step's Jacobian
            // is refused and nothing is proved), so it goes cell by cell (#15183). Decided by
            // where the box lies, before anything is evaluated over it
            if divert && cells == [FaceCell::Hull; 2] && over.is_none() {
                let [f0, f1] = faces_n;
                if crosses_low_line_at(f0, &bx_, 0) || crosses_low_line_at(f1, &bx_, 1) {
                    return Ok(Inner::Crosses(bx_));
                }
            }
        }
    }
    if !proved {
        return Ok(Inner::Unproved);
    }
    // tighten the proved box (not the fork's): Krawczyk's operator again, about the box's
    // own centre and with the Jacobian over the box, intersected with it, while that
    // shrinks the box by a tenth or more. Every root in a box is in its K, so the box
    // keeps the feet; its C (over a box that holds the final one) still bounds the
    // coefficients' solve, and a narrower box is a smaller q, so the coefficients'
    // enclosures (rho / (1 - q) at every order) are tighter
    for _ in 0..TIGHTEN_STEPS {
        let width = |b: &[Ivl; 4]| b.iter().map(|x| x.hi - x.lo).fold(0.0_f64, cmax);
        let w0 = width(&bx_);
        let xc = bx_.map(Ivl::mid);
        let Ok(pc) = partials_over(xc, xc, 2) else {
            break;
        };
        let [pc0, pc1] = &pc;
        let Ok(sgc) = gn_evaluate_point_ref(
            [pc0, pc1],
            &xc.map(Ivl::from),
            &leader,
            &tangent,
            r,
            side,
            law_r,
            rule,
        ) else {
            break;
        };
        let Ok(pb) = partials_over(bx_.map(|x| x.lo), bx_.map(|x| x.hi), 2) else {
            break;
        };
        let [pb0, pb1] = &pb;
        let Ok(jac) = gn_jacobian_ref([pb0, pb1], &bx_, &leader, &tangent, r, side, law_r, rule)
        else {
            break;
        };
        let jmc = jac.map(|row| row.map(Ivl::mid));
        let Ok(yc) = inverse4(&jmc) else {
            break;
        };
        let (cc, qc, sc) = contraction_in(&yc, &jac, &jmc);
        let contracts = qc < 1.0;
        if !contracts {
            break;
        }
        let mut next = bx_;
        let mut empty = false;
        let kc = k_operator(&xc, &yc, &sgc, &cc, &bx_);
        for (xi, kv) in next.iter_mut().zip(kc) {
            let lo = cmax(xi.lo, kv.lo);
            let hi = cmin(xi.hi, kv.hi);
            let holds = lo <= hi;
            if !holds {
                empty = true;
            }
            *xi = Ivl::new(lo, hi);
        }
        if empty {
            break;
        }
        // the C and q over the box just shrunk hold for the narrower one
        y = yc;
        cm = cc;
        q = qc;
        scales = sc;
        bx_ = next;
        let shrank = width(&bx_) < 0.9 * w0;
        if !shrank {
            break;
        }
    }

    // the feet's Taylor coefficients over the span, order by order: x = -Y R + C x,
    // |x| <= rho
    let lk = tr.s() + tr.e() + 1;
    let pk = gn_try!(
        partials_over(bx_.map(|x| x.lo), bx_.map(|x| x.hi), lk),
        Inner::Unproved
    );
    let sysk = system(&pk, &leader, &tangent, r, side, law_r, rule);
    let mut sx = bx_.map(Ser::constant);
    // the highest power of eps solved for (the section's jets of order n are the face
    // curve's)
    let eps_solved = if n >= 1 {
        cmin_usize(tr.e(), n - 1)
    } else {
        tr.e()
    };
    let need_top = n >= 1 && n <= tr.e();
    let (mut f, v, nrm) = if tr.s() + tr.e() >= 1 {
        let mut series = GnIncremental::new(&sysk);
        for tot in 1..=(tr.s() + tr.e()) {
            // this order's coefficients are those with i + k = tot, k <= eps_solved: G's at
            // them depend only on x's at lower or equal powers of sigma and eps, so G is
            // computed only there (bit for bit the whole truncation's, `Trunc::computing`),
            // and incrementally (`GnIncremental`) so lower orders are not recomputed
            let eps = cmin_usize(eps_solved, tot);
            if tot > tr.s() + eps {
                continue;
            }
            let sg = gn_try!(
                series.evaluate_g(&sx, tr.computing(tot, eps)),
                Inner::Unproved
            );
            for i in 0..=cmin_usize(tr.s(), tot) {
                let k = tot - i;
                // the section's jets of order n are the face curve's (gn_top_jets, 3bc54a4)
                if k > tr.e() || (n >= 1 && k >= n) {
                    continue;
                }
                let mut yr = [IZ; 4];
                for (yrr, yrow) in yr.iter_mut().zip(&y) {
                    let mut v = IZ;
                    for (&yrc, gc) in yrow.iter().zip(sg) {
                        v = v - Ivl::from(yrc) * gc.at(i, k);
                    }
                    *yrr = v;
                }
                // 1 - q rounded down: the quotient rounded up is then at least the exact one
                let gap = round_down(1.0 - q);
                if !gap.is_finite() || gap <= 0.0 {
                    return Ok(Inner::Unproved);
                }
                // |x| <= rho per unknown, in the norm q was taken in (#13692)
                let rho = radii_in(&yr.map(Ivl::mag), gap, scales.as_ref());
                if !rho.iter().all(|r| r.is_finite()) {
                    return Ok(Inner::Unproved);
                }
                for ((sxr, &yrr), crow) in sx.iter_mut().zip(&yr).zip(&cm) {
                    let mut v = yrr;
                    for (&crc, &rc) in crow.iter().zip(&rho) {
                        v = v + crc * Ivl::new(-rc, rc);
                    }
                    sxr.set(i, k, v);
                }
            }
        }
        gn_try!(series.evaluate_final(&sx, tr, need_top), Inner::Unproved);
        series.into_fv(tr, need_top)
    } else {
        let (_, f, v, nrm) = gn_try!(gn_evaluate_vn(&sysk, &sx, tr), Inner::Unproved);
        (f, v, need_top.then_some(nrm))
    };
    if let Some(nrm) = nrm {
        gn_top_jets(n, tr, &nrm, &mut f);
    }
    // the faces' first partials over the box: |S_u| |du| + |S_v| |dv| bounds |dS| for a uv
    // step (du, dv) (#2690: kept apart, where the fork sums them)
    let mut ds = [[0.0_f64; 2]; 2];
    let mut ds_lo = [[0.0_f64; 2]; 2];
    for ((dsf, dsl), pf) in ds.iter_mut().zip(ds_lo.iter_mut()).zip(&pk) {
        let su = pf.at(1, 0);
        let sv = pf.at(0, 1);
        let du = crate::geom::vector3d::sqrt(
            su.x.mag() * su.x.mag() + su.y.mag() * su.y.mag() + su.z.mag() * su.z.mag(),
        );
        let dv = crate::geom::vector3d::sqrt(
            sv.x.mag() * sv.x.mag() + sv.y.mag() * sv.y.mag() + sv.z.mag() * sv.z.mag(),
        );
        *dsf = [du, dv];
        let lu = crate::geom::vector3d::sqrt(
            su.x.mig() * su.x.mig() + su.y.mig() * su.y.mig() + su.z.mig() * su.z.mig(),
        );
        let lv = crate::geom::vector3d::sqrt(
            sv.x.mig() * sv.x.mig() + sv.y.mig() * sv.y.mig() + sv.z.mig() * sv.z.mig(),
        );
        *dsl = [lu, lv];
    }
    Ok(Inner::Proved(Box::new((
        Enclosure {
            f,
            x: sx,
            ds,
            ds_lo,
            v,
        },
        bx_,
    ))))
}

/// `std::min` of the loop bound `i <= tr.s && i <= lTot`.
#[inline]
fn cmin_usize(a: usize, b: usize) -> usize {
    if b < a {
        b
    } else {
        a
    }
}

/// The fourth s-derivatives' bounds of a span: `m4[f][k]` per face and jet, `uv4[f]` per
/// face's uv curves (infinite where not proved), then the same bounds' least values at the
/// span's middle (`pM4Lo`, `pUV4Lo`): no piece holding the middle bounds them lower. Then
/// the uv curves' bound and least value as the fork takes them,
/// `(|S_u| + |S_v|) max(|u''''|, |v''''|)` (#2690: `gn_certify_span` steers its levels by
/// these, and certifies by `uv4`).
pub type Fourth = (
    [[f64; MAX_E + 1]; 2],
    [f64; 2],
    [[f64; MAX_E + 1]; 2],
    [f64; 2],
    [f64; 2],
    [f64; 2],
);

/// The Taylor-form bound `sum_{j<M} (4+j)! |c[4+j](m)| (h/2)^j / j!` plus the remainder
/// `(4+M)! |c[4+M](box)| (h/2)^M / M!`, `M = SM_GN_TAYLOR`, of one coefficient row.
fn taylor_bound(mid: impl Fn(usize) -> f64, rem: f64, h: f64) -> f64 {
    let mut m = 0.0_f64;
    let mut fact = 24.0_f64;
    let mut pow = 1.0_f64;
    let mut jf = 1.0_f64;
    for j in 0..TAYLOR {
        if j > 0 {
            fact *= (4 + j) as f64;
            pow *= 0.5 * h;
            jf *= j as f64;
        }
        m += fact * mid(4 + j) * pow / jf;
    }
    fact *= (4 + TAYLOR) as f64;
    pow *= 0.5 * h;
    jf *= TAYLOR as f64;
    m += fact * rem * pow / jf;
    m
}

/// `sm_GnFourthOver`: the bound on the jets' fourth s-derivatives over `[a.s, b.s]`, per
/// face and jet (`m4[f][k]`, infinite where not proved), and on the feet's uv curves',
/// each parameter's times the face's partial in it over the span's box,
/// `|S_u| |u''''| + |S_v| |v''''|` (`uv4[f]`; the fork's is
/// `(|S_u| + |S_v|) max(|u''''|, |v''''|)`, #2690), in their Taylor form at the
/// interval's middle m: `c''''(s)` is within `sum_{j<M} c^(4+j)(m) (s - m)^j / j!` plus the
/// remainder `c^(4+M)(interval) (h/2)^M / M!`, `M = SM_GN_TAYLOR`, the derivatives at the
/// middle enclosed on that one point and the remainder's over the interval.
///
/// # Errors
///
/// `InvalidInput` when `n` exceeds `SM_GN_MAXE`.
#[allow(clippy::too_many_arguments)]
pub fn gn_fourth_over(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
) -> Result<Fourth> {
    let (fourth, _) = gn_fourth_over_series(
        k, faces_n, leader_n, faces, center, a, b, r, side, n, None, 0, None,
    )?;
    Ok(fourth)
}

/// The series `sm_GnFourthOver` hands a varying thumbweight's row terms (its `pF`, `pV`,
/// `pFm`, `pVm`, `pdMid`, 7102bc5): the feet's and V's over the span to order
/// `4 + SM_GN_TAYLOR` in s, at its middle to one less, and the middle.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceSeries {
    /// `pF`: the feet over the span.
    pub f: [VSer<Ivl>; 2],
    /// `pV`: V over the span.
    pub v: VSer<Ivl>,
    /// `pFm`: the feet at the middle.
    pub fm: [VSer<Ivl>; 2],
    /// `pVm`: V at the middle.
    pub vm: VSer<Ivl>,
    /// `pdMid`: the middle.
    pub mid: f64,
}

/// [`gn_fourth_over`] with the series of [`PieceSeries`] (`None` where they are not all
/// proved, as the fork's out-params are then not all set), and the fork's `pLaw` and
/// `lExtra` (0d43b4c): a ball whose radius varies, and the orders in s the series take
/// past `4 + SM_GN_TAYLOR` (the touch circle's m'); and its `pDefs` (c5b6bb7): the faces
/// that are blends by their definitions, enclosed over the boxes.
///
/// # Errors
///
/// `InvalidInput` when `n` exceeds `SM_GN_MAXE`.
#[allow(clippy::too_many_arguments)]
pub fn gn_fourth_over_series(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    law: Option<&GnLaw<'_>>,
    extra: usize,
    defs: Option<&mut GnDefs<'_>>,
) -> Result<(Fourth, Option<PieceSeries>)> {
    let pe = piece_enclosures(
        k, faces_n, leader_n, faces, center, a, b, r, side, n, law, extra, defs, false,
    )?;
    let h = b.s - a.s;
    Ok(match (pe.e5, pe.mid) {
        (Some(e5), Some((mid, e4))) => fourth_of(&e5, &e4, h, n, mid),
        _ => (UNPROVED_FOURTH, None),
    })
}

/// No fourth derivative proved ([`gn_fourth_over_series`]'s outputs as the fork leaves
/// them where an enclosure fails): infinite bounds, zero least values.
const UNPROVED_FOURTH: Fourth = (
    [[f64::INFINITY; MAX_E + 1]; 2],
    [f64::INFINITY; 2],
    [[0.0; MAX_E + 1]; 2],
    [0.0; 2],
    [f64::INFINITY; 2],
    [0.0; 2],
);

/// A piece's enclosures ([`gn_fourth_over_series`]'s): the feet over it (`e5`, to order
/// `4 + SM_GN_TAYLOR + extra`, `None` where not proved), and its middle with the feet's
/// point enclosure there (`e4`, one order less).
struct PieceEnclosures {
    e5: Option<Enclosure>,
    mid: Option<(f64, Enclosure)>,
}

/// The enclosures of [`gn_fourth_over_series`], in its order: the piece's, then the middle's
/// station and its point enclosure, the latter (`always` false) only where the piece's is
/// proved, as the fork; `always`, also where it is not (the feet's Taylor models start from
/// the middle's).
#[allow(clippy::too_many_arguments)]
fn piece_enclosures(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    law: Option<&GnLaw<'_>>,
    extra: usize,
    defs: Option<&mut GnDefs<'_>>,
    always: bool,
) -> Result<PieceEnclosures> {
    let mut defs = defs;
    let e5 = gn_enclose(
        k,
        faces_n,
        leader_n,
        a,
        b,
        r,
        side,
        n,
        4 + TAYLOR + extra,
        law,
        defs.as_deref_mut(),
    )?;
    piece_middle(
        k, faces_n, leader_n, faces, center, a, b, r, side, n, law, extra, defs, always, e5,
    )
}

/// [`piece_enclosures`] after the piece's own enclosure `e5`: the middle's station and its
/// point enclosure, where `e5` is proved or `always`.
#[allow(clippy::too_many_arguments)]
fn piece_middle(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    law: Option<&GnLaw<'_>>,
    extra: usize,
    defs: Option<&mut GnDefs<'_>>,
    always: bool,
    e5: Option<Enclosure>,
) -> Result<PieceEnclosures> {
    let mut out = PieceEnclosures { e5, mid: None };
    if out.e5.is_none() && !always {
        return Ok(out);
    }
    // the middle's station, and the series there
    let mid = 0.5 * (a.s + b.s);
    let mut seed = [0.0_f64; 4];
    for (c, sc) in seed.iter_mut().enumerate() {
        let ac = a.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
        let bc = b.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
        *sc = 0.5 * (ac + bc);
    }
    let sm = gn_try!(center.evaluate_point(mid), out);
    let point = Trunc::new(0, 0)?;
    let tol = 1.0e-9 * smax(1.0, sm.length());
    let mid_r = gn_try!(law_series(law, mid, 0, false), out);
    let (smid, _) = gn_try!(
        gn_solve_station_with(
            k,
            faces,
            center,
            mid,
            seed,
            r,
            side,
            point,
            tol,
            StationOptions {
                law: mid_r.as_ref(),
                rule: law.and_then(GnLaw::rule),
                ..StationOptions::default()
            }
        )
        .0,
        out
    );
    let e4 = gn_enclose(
        k,
        faces_n,
        leader_n,
        &smid,
        &smid,
        r,
        side,
        n,
        4 + TAYLOR - 1 + extra,
        law,
        defs,
    )?;
    out.mid = e4.map(|e| (mid, e));
    Ok(out)
}

/// A piece's enclosures as [`PiecesAhead`] works them out on a worker: those of
/// [`piece_enclosures`] where the piece's own is proved (the middle's then taken whatever
/// `always` says), else only that it is not (the middle's is left to the level, which takes
/// it where it asks for it).
enum AheadPiece {
    /// The piece's enclosure is not proved; its middle's not taken.
    Unproved,
    /// The piece's enclosure and its middle's, as [`piece_enclosures`] gives them.
    Both(Box<PieceEnclosures>),
}

/// [`piece_enclosures`] of the piece from `a` to `b` without definitions, its middle's taken
/// only where the piece's is proved ([`AheadPiece`]).
#[allow(clippy::too_many_arguments)]
fn piece_ahead(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    law: Option<&GnLaw<'_>>,
    extra: usize,
) -> Result<AheadPiece> {
    let e5 = gn_enclose(
        k,
        faces_n,
        leader_n,
        a,
        b,
        r,
        side,
        n,
        4 + TAYLOR + extra,
        law,
        None,
    )?;
    if e5.is_none() {
        return Ok(AheadPiece::Unproved);
    }
    piece_middle(
        k, faces_n, leader_n, faces, center, a, b, r, side, n, law, extra, None, false, e5,
    )
    .map(|pe| AheadPiece::Both(Box::new(pe)))
}

/// The fewest pieces a level has for [`PiecesAhead`] to work them out beside each other.
const PIECES_AHEAD_FROM: usize = 2;

/// The most pieces [`PiecesAhead`] works out together: one round of the side-by-side
/// workers ([`crate::beside::one_round`]), so a level that stops early (a piece not proved,
/// or its least values over the target) throws away at most one round of pieces it never
/// reaches.
fn pieces_ahead_batch() -> usize {
    crate::beside::one_round()
}

/// A piece's enclosures worked out ahead, with the work it counted.
type AheadMade = (Result<AheadPiece>, crate::kernel::Counted);

/// Not upstream: the enclosures of a level's pieces ([`gn_certify_span_reusing`]) worked out
/// ahead on worker threads beside each other ([`crate::beside::work_beside`]), a batch of up
/// to [`pieces_ahead_batch`] from the piece the level needs next. A piece's enclosures read
/// the faces, the leader, the law and its two end stations alone, so a worker works out
/// the ones the level would, bit for bit: the level takes them in its own order, adds the
/// work each counted as it takes it, and decides every piece as before. The pieces of a
/// batch past the one where the level stops are dropped, their work not counted.
struct PiecesAhead<'a> {
    k: &'a Kernel,
    /// A piece's enclosures on a worker's kernel.
    work: &'a (dyn Fn(&Kernel, usize) -> Result<AheadPiece> + Sync + 'a),
    /// The level's pieces.
    pieces: usize,
    /// Whether pieces are worked out ahead (off once a batch is not).
    on: bool,
    /// The batch held, from piece `from`.
    from: usize,
    held: Vec<Option<AheadMade>>,
}

impl<'a> PiecesAhead<'a> {
    /// The ahead of a level of `pieces` pieces; working nothing out ahead where `allowed` is
    /// not, for fewer than [`PIECES_AHEAD_FROM`] pieces, or where the helper declines
    /// ([`crate::beside::declines_within`]: a span worked out ahead beside others shares its
    /// pieces over the same workers, [`crate::beside::work_beside_within`]).
    fn new(
        k: &'a Kernel,
        pieces: usize,
        allowed: bool,
        work: &'a (dyn Fn(&Kernel, usize) -> Result<AheadPiece> + Sync + 'a),
    ) -> Self {
        let on = allowed && pieces >= PIECES_AHEAD_FROM && !crate::beside::declines_within(k);
        Self {
            k,
            work,
            pieces,
            on,
            from: 0,
            held: Vec::new(),
        }
    }

    /// Piece `i`'s enclosures worked out ahead, its work added to the kernel's counts; `None`
    /// where they were not (the level works them out itself).
    fn take(&mut self, i: usize) -> Option<Result<AheadPiece>> {
        if !self.on {
            return None;
        }
        if i < self.from || i >= self.from + self.held.len() {
            let count = self.pieces.saturating_sub(i).min(pieces_ahead_batch());
            let work = self.work;
            let Some(made) =
                crate::beside::work_beside_within(self.k, count, |wk, j| work(wk, i + j))
            else {
                self.on = false;
                return None;
            };
            self.from = i;
            self.held = made.into_iter().map(Some).collect();
        }
        let (made, counted) = self.held.get_mut(i - self.from)?.take()?;
        self.k.work_counters.add_counted(&counted);
        Some(made)
    }
}

/// [`gn_fourth_over_series`]'s terms from a piece's enclosure `e5` (over it, length h) and
/// its middle's `e4` (at `mid`): its body after the enclosures.
fn fourth_of(
    e5: &Enclosure,
    e4: &Enclosure,
    h: f64,
    n: usize,
    mid: f64,
) -> (Fourth, Option<PieceSeries>) {
    let series = PieceSeries {
        f: e5.f.clone(),
        v: e5.v.clone(),
        fm: e4.f.clone(),
        vm: e4.v.clone(),
        mid,
    };
    let (mut m4, mut uv4, mut m4_lo, mut uv4_lo, mut uv4_fork, mut uv4_lo_fork) = UNPROVED_FOURTH;
    // the uv curves' fourth derivatives, in the same Taylor form, each times the face's
    // partial in its parameter over the span's box (#2690)
    for (f, ((uvf, uvk), dsf)) in uv4
        .iter_mut()
        .zip(uv4_fork.iter_mut())
        .zip(&e5.ds)
        .enumerate()
    {
        let (mut sum, mut dmax) = (0.0_f64, 0.0_f64);
        for (c, &dsc) in ((2 * f)..(2 * f + 2)).zip(dsf) {
            let (Some(x4), Some(x5)) = (e4.x.get(c), e5.x.get(c)) else {
                return (UNPROVED_FOURTH, Some(series));
            };
            let m = taylor_bound(|i| x4.at(i, 0).mag(), x5.at(4 + TAYLOR, 0).mag(), h);
            sum += m * dsc;
            dmax = cmax(dmax, m);
        }
        *uvf = sum;
        // (the fork's: the largest fourth derivative times |S_u| + |S_v|)
        *uvk = dmax * dsf.iter().sum::<f64>();
    }
    // the same, least: the middle's 4! c[4] alone, each times the face's least partial
    for (f, ((uvl, uvk), dsl)) in uv4_lo
        .iter_mut()
        .zip(uv4_lo_fork.iter_mut())
        .zip(&e4.ds_lo)
        .enumerate()
    {
        let (mut sum, mut dlo) = (0.0_f64, 0.0_f64);
        for (c, &dsc) in ((2 * f)..(2 * f + 2)).zip(dsl) {
            let Some(x4) = e4.x.get(c) else {
                return (UNPROVED_FOURTH, Some(series));
            };
            sum += 24.0 * x4.at(4, 0).mig() * dsc;
            dlo = cmax(dlo, 24.0 * x4.at(4, 0).mig());
        }
        *uvl = sum;
        *uvk = dlo * dsl.iter().sum::<f64>();
    }
    for ((m4f, f4), f5) in m4.iter_mut().zip(&e4.f).zip(&e5.f) {
        for (kk, m4fk) in m4f.iter_mut().enumerate().take(n + 1) {
            let mut sq = 0.0_f64;
            for (s4, s5) in f4.a.iter().zip(&f5.a) {
                // c^(4+j)(m) = (4+j)! F[4+j]: the Taylor polynomial's bound over
                // |s - m| <= h/2, and the remainder
                let m = taylor_bound(|i| s4.at(i, kk).mag(), s5.at(4 + TAYLOR, kk).mag(), h);
                sq += m * m;
            }
            *m4fk = crate::geom::vector3d::sqrt(sq);
        }
    }
    for (m4lf, f4) in m4_lo.iter_mut().zip(&e4.f) {
        for (kk, m4lfk) in m4lf.iter_mut().enumerate().take(n + 1) {
            let mut sq = 0.0_f64;
            for s4 in &f4.a {
                let m = 24.0 * s4.at(4, kk).mig();
                sq += m * m;
            }
            *m4lfk = crate::geom::vector3d::sqrt(sq);
        }
    }
    (
        (m4, uv4, m4_lo, uv4_lo, uv4_fork, uv4_lo_fork),
        Some(series),
    )
}

/// `sm_GnVarying`: a section whose thumbweight varies along s (the equal area one,
/// resolved per station): its order, `r1 r2`, and I's enclosures on their grid.
#[derive(Clone, Debug, PartialEq)]
pub struct GnVarying {
    /// `n`.
    pub n: usize,
    /// `r1`, `r2` (the fork's `dRR` is their product, rounded; the certificate takes it
    /// in intervals from the radii).
    pub r: [f64; 2],
    /// `pCells`: I's enclosures, computed once per cell.
    pub cells: GnAreaCells,
    /// The thumbweight's proved enclosure, `[lo, hi]`, over every span certified with this
    /// ([`gn_certify_span`]: the union of its pieces' [`GnRowTerms::w`] at each level whose
    /// bound it returns); `[inf, -inf]` before any. Not upstream.
    pub w: [f64; 2],
}

impl GnVarying {
    /// Takes in what `other`, a copy of this one that certified other spans, worked out: the
    /// enclosures of I it computed that this one has not ([`GnAreaCells::absorb`]), and its
    /// thumbweight's enclosure (the union). Not upstream.
    pub fn absorb(&mut self, other: &GnVarying) {
        self.cells.absorb(&other.cells);
        let ([lo, hi], [olo, ohi]) = (self.w, other.w);
        self.w = [cmin(lo, olo), cmax(hi, ohi)];
    }
}

/// `sm_GnRowTerms`: the largest `|(sum_ik dg_ikj c'_ik)|` (`x`) and `|W_j|` (`y`),
/// the least `W_j` (`w_lo`) per row, the largest `|S - O|` (`r`), and the equal area
/// thumbweight's proved enclosure over the pieces (`w`).
#[derive(Clone, Debug, PartialEq)]
pub struct GnRowTerms {
    /// `X`.
    pub x: Vec<f64>,
    /// `Y`.
    pub y: Vec<f64>,
    /// `Wlo`.
    pub w_lo: Vec<f64>,
    /// `R`.
    pub r: f64,
    /// The equal area thumbweight over every piece folded in, `[lo, hi]`: the union of the
    /// interval Newton roots `w0` (each holds every piece's root, for every s in it); `[inf,
    /// -inf]` before any. Not upstream: the fork discards `w0` after the inversion.
    pub w: [f64; 2],
}

/// `sm_Centred`: the coefficients `0..=SM_GN_TAY` of a series over a piece in their
/// Taylor form at its middle m: `c_i(s) = sum_{j < K - i} C(i + j, i) c_(i+j)(m) d^j +
/// C(K, i) c_K(xi) d^(K-i)`, `d = s - m`, from the middle's coefficients `mid[0..K-1]` and
/// the piece's `top` at order K.
#[must_use]
pub fn centred(mid: &[Ivl], top: Ivl, kk: usize, d: Ivl) -> Tay<Ivl> {
    let mut r = Tay::<Ivl>::zero();
    for i in 0..=TAY {
        let mut sum = Ivl::from(0.0);
        let mut pow = Ivl::from(1.0);
        let mut j = 0;
        while i + j < kk {
            if j > 0 {
                pow = pow * d;
            }
            let m = mid.get(i + j).copied().unwrap_or(IZ);
            sum = sum + Ivl::from(binom(i + j, i)) * m * pow;
            j += 1;
        }
        pow = pow * d;
        r.set(i, sum + Ivl::from(binom(kk, i)) * top * pow);
    }
    r
}

/// A vector series' coordinate q's coefficient `(i, k)`.
fn vat(v: &VSer<Ivl>, q: usize, i: usize, k: usize) -> Ivl {
    v.a.get(q).map_or(IZ, |c| c.at(i, k))
}

/// The equal area thumbweight over a piece: an interval that holds, for every s of the
/// piece, the root w of `I(w) = Tg(s)` (`tg0`, the target's enclosure over the piece), by
/// interval Newton about the float root `guess` on intervals of w widened from it; `None`
/// where no step proves it (from `sm_GnRowTermsOver`, shared with the volume enclosure,
/// #13644).
pub(crate) fn gn_w_root(k: &Kernel, cells: &mut GnAreaCells, guess: f64, tg0: Ivl) -> Option<Ivl> {
    let phi = cells.at(k, guess) - tg0;
    let mut rho = 1.0e-12 * (1.0 + guess.abs());
    for _ in 0..40 {
        let w = Ivl::new(guess - rho, guess + rho);
        if w.hi >= 1.0 {
            return None;
        }
        // `held`: the interval (holding w, so the guess) over which `d1` holds I'; off the
        // cells' grid the wider one the sum is kept by (#13383), where the root's
        // interval Newton test is taken: `nn` inside it holds the root for every s
        let (series, held) = cells.over_held(k, w);
        let d1 = series.at(1);
        if d1.hi < 0.0 {
            let nn = Ivl::from(guess) - phi / d1;
            if nn.lo > held.lo && nn.hi < held.hi {
                return Some(nn);
            }
        }
        rho *= 4.0;
    }
    None
}

/// `x = (F1 - V).(F2 - V) / (r1 r2)`, the cosine of the angle between the ball's radii to
/// its contacts (offsets `r`), as a series in s over a piece, in its Taylor form at the
/// piece's middle ([`centred`]) over `d`, s less the middle: its coefficients to order
/// `K - 1` at the middle from the feet's and V's series there (`fm`, `cm`), its coefficient
/// of order `K = 4 + SM_GN_TAYLOR` from theirs over the piece (`f`, `centre`). Taken about
/// the middle, the feet and V keep the travel they share along the piece (from
/// `sm_GnRowTermsOver`, shared with the volume enclosure, #13644).
#[must_use]
pub(crate) fn gn_wedge_cos_over(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    r: [f64; 2],
    d: Ivl,
) -> Tay<Ivl> {
    const K: usize = 4 + TAYLOR;
    let [f0, f1] = f;
    let [fm0, fm1] = fm;
    // x = (F1 - V).(F2 - V) / (r1 r2): at the middle to order K - 1, over the piece at
    // order K
    let mut x_mid = [IZ; K];
    let mut x_top = IZ;
    for q in 0..3 {
        for i in 0..=K {
            for l in 0..=i {
                if i < K {
                    let t = (vat(fm0, q, l, 0) - vat(cm, q, l, 0))
                        * (vat(fm1, q, i - l, 0) - vat(cm, q, i - l, 0));
                    if let Some(xi) = x_mid.get_mut(i) {
                        *xi = *xi + t;
                    }
                } else {
                    x_top = x_top
                        + (vat(f0, q, l, 0) - vat(centre, q, l, 0))
                            * (vat(f1, q, i - l, 0) - vat(centre, q, i - l, 0));
                }
            }
        }
    }
    let [r1, r2] = r;
    let inv_rr = Ivl::from(1.0) / (Ivl::from(r1) * Ivl::from(r2));
    for xi in &mut x_mid {
        *xi = *xi * inv_rr;
    }
    x_top = x_top * inv_rr;
    centred(&x_mid, x_top, K, d)
}

/// `sm_GnRowTermsOver`: the row terms over one piece, folded into `rt` (largest X, Y, R;
/// least W); `false` where w's enclosure or a term is not proved. `f`, `centre`: the
/// feet's and V's series over the piece (to order `K = 4 + SM_GN_TAYLOR` in s); `fm`,
/// `cm`: at its middle (to K - 1); `d`: s less the middle over the piece.
#[allow(clippy::too_many_arguments)]
pub fn gn_row_terms_over(
    k: &Kernel,
    vary: &mut GnVarying,
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    d: Ivl,
    guess: f64,
    bar: &GnSectionFormT<Ivl>,
    o: [f64; 3],
    rt: &mut GnRowTerms,
) -> bool {
    const K: usize = 4 + TAYLOR;
    let n = vary.n;
    let u = gn_half_angle(&gn_wedge_cos_over(f, centre, fm, cm, vary.r, d));
    let tg = gn_target(&u);
    let Some(w0) = gn_w_root(k, &mut vary.cells, guess, tg.at(0)) else {
        return false;
    };
    let [w_lo, w_hi] = rt.w;
    rt.w = [cmin(w_lo, w0.lo), cmax(w_hi, w0.hi)];
    let over_w0 = vary.cells.over(k, w0);
    let sw = gn_invert(&tg, &over_w0, w0);
    let form = gn_form_normalized(n, sw);
    // the jets c'_ik as series in s over the piece
    let mut c = [[[Tay::<Ivl>::zero(); 3]; MAX_E + 1]; 2];
    let mut r_max = 0.0_f64;
    for (cf, (ff, ffm)) in c.iter_mut().zip(f.iter().zip(fm)) {
        let mut sum = 0.0_f64;
        for (kk, ck) in cf.iter_mut().enumerate().take(n + 1) {
            let mut sq = 0.0_f64;
            for (q, ckq) in ck.iter_mut().enumerate() {
                let mut ac_mid = [IZ; K];
                for (i, a) in ac_mid.iter_mut().enumerate() {
                    *a = vat(ffm, q, i, kk);
                }
                *ckq = centred(&ac_mid, vat(ff, q, K, kk), K, d);
                if kk == 0 {
                    let oq = o.get(q).copied().unwrap_or(f64::NAN);
                    ckq.set(0, ckq.at(0) - Ivl::from(oq));
                }
                sq += ckq.at(0).mag() * ckq.at(0).mag();
            }
            sum += crate::geom::vector3d::sqrt(sq);
        }
        r_max = cmax(r_max, sum);
    }
    for (j, wj) in form.w.iter().enumerate() {
        let mut sq = 0.0_f64;
        for q in 0..3 {
            // the coefficient of sigma^4 of sum_ik dg_ikj c'_ik
            let mut s4 = IZ;
            for ((gf, bf), cf) in form.g.iter().zip(&bar.g).zip(&c) {
                for ((gk, bk), ck) in gf.iter().zip(bf).zip(cf).take(n + 1) {
                    let (Some(&g), Some(&b), Some(ckq)) = (gk.get(j), bk.get(j), ck.get(q)) else {
                        continue;
                    };
                    let mut dg = g;
                    dg.set(0, dg.at(0) - b);
                    for i in 0..=TAY {
                        s4 = s4 + dg.at(i) * ckq.at(TAY - i);
                    }
                }
            }
            sq += s4.mag() * s4.mag();
        }
        let dx = 24.0 * crate::geom::vector3d::sqrt(sq);
        let dy = 24.0 * wj.at(TAY).mag();
        let dwlo = wj.at(0).lo;
        if !(dx.is_finite() && dy.is_finite() && dwlo > 0.0) {
            return false;
        }
        let (Some(xj), Some(yj), Some(lj)) = (rt.x.get_mut(j), rt.y.get_mut(j), rt.w_lo.get_mut(j))
        else {
            return false;
        };
        *xj = cmax(*xj, dx);
        *yj = cmax(*yj, dy);
        *lj = cmin(*lj, dwlo);
    }
    if !r_max.is_finite() {
        return false;
    }
    rt.r = cmax(rt.r, r_max);
    true
}

/// The arc's homogeneous rows `H[j][q]` and weights `W[j]` ([`arc_rows`]).
pub type ArcRows<S, const N: usize = { TAY + 1 }> = ([[TayN<S, N>; 3]; 3], [TayN<S, N>; 3]);

/// The displacement from the ball centre to the touch circle centre, along the ball's
/// velocity. It is the projection of the first rail's radius onto the tangent.
pub(super) fn touch_offset<S: TayScalar + GnScalar, const N: usize>(
    radius: &[TayN<S, N>; 3],
    tangent: &[TayN<S, N>; 3],
) -> Option<[TayN<S, N>; 3]> {
    let mut dd = TayN::<S, N>::zero();
    let mut bd = TayN::<S, N>::zero();
    for (&dq, &bq) in tangent.iter().zip(radius) {
        dd = dd + dq * dq;
        bd = bd + bq * dq;
    }
    if !dd.at(0).is_positive() {
        return None;
    }
    let along = bd / dd;
    Some(tangent.map(|dq| along * dq))
}

/// `sm_ArcRows` (cc08236): the ball's circle as rows: the rational quadratic arc from the
/// rail `rho1` to `rho2` about the ball's centre `m`, its control points `rho1, P1, rho2`
/// and weights `1, w, 1`, `w = cos(theta / 2)` (theta the angle between the radii
/// `b_i = rho_i - m`), `P1 = m + (mid - m) / w^2` where the rails' tangents meet; as
/// homogeneous rows `H_j = W_j (P_j - O)` about a fixed point `o`. The series are in s,
/// over a ring S (`f64`, or intervals). `None` where a radius is not positive or the arc
/// is a half turn or more (no single arc).
#[must_use]
pub fn arc_rows<S: TayScalar + GnScalar, const N: usize>(
    rho1: &[TayN<S, N>; 3],
    rho2: &[TayN<S, N>; 3],
    m: &[TayN<S, N>; 3],
    o: [f64; 3],
) -> Option<ArcRows<S, N>> {
    let mut b11 = TayN::<S, N>::zero();
    let mut b22 = TayN::<S, N>::zero();
    let mut b12 = TayN::<S, N>::zero();
    for ((&r1, &r2), &mq) in rho1.iter().zip(rho2).zip(m) {
        let b1 = r1 - mq;
        let b2 = r2 - mq;
        b11 = b11 + b1 * b1;
        b22 = b22 + b2 * b2;
        b12 = b12 + b1 * b2;
    }
    if !b11.at(0).is_positive() || !b22.at(0).is_positive() {
        return None;
    }
    // cos^2(theta / 2) = (1 + cos theta) / 2
    let half = (TayN::<S, N>::lift(1.0) + b12 / tay_sqrt(&(b11 * b22))) * TayN::<S, N>::lift(0.5);
    if !half.at(0).is_positive() {
        return None; // a half turn or more: no single arc
    }
    let w = tay_sqrt(&half);
    let inv = TayN::<S, N>::lift(1.0) / half;
    let ws = [TayN::<S, N>::lift(1.0), w, TayN::<S, N>::lift(1.0)];
    let mut h = [[TayN::<S, N>::zero(); 3]; 3];
    for (q, (((&r1, &r2), &mq), &oq)) in rho1.iter().zip(rho2).zip(m).zip(&o).enumerate() {
        let so = TayN::<S, N>::lift(oq);
        let p1 = mq + ((r1 + r2) * TayN::<S, N>::lift(0.5) - mq) * inv;
        let [h0, h1, h2] = &mut h;
        if let (Some(a), Some(b), Some(c)) = (h0.get_mut(q), h1.get_mut(q), h2.get_mut(q)) {
            *a = r1 - so;
            *b = w * (p1 - so);
            *c = r2 - so;
        }
    }
    Some((h, ws))
}

/// A piece's arc row terms ([`arc_terms_over`]): per row the largest `24 |H_j''''|` (`x`)
/// and `24 |W_j''''|` (`y`) and the least `W_j` (`w_lo`), and the largest `|S - O|` (`r`),
/// over the piece. A term not proved is infinite (`w_lo` minus infinity). Not upstream.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcTerms {
    /// `24 |H_j''''|`, per row.
    pub x: [f64; 3],
    /// `24 |W_j''''|`, per row.
    pub y: [f64; 3],
    /// The least `W_j`, per row.
    pub w_lo: [f64; 3],
    /// The largest `|S - O|`.
    pub r: f64,
}

impl ArcTerms {
    /// Nothing proved.
    pub const UNPROVED: Self = Self {
        x: [f64::INFINITY; 3],
        y: [f64::INFINITY; 3],
        w_lo: [f64::NEG_INFINITY; 3],
        r: f64::INFINITY,
    };

    /// Both terms' tighter bound, term by term: each holds over the piece, so the tighter
    /// one does (a NaN is not a bound).
    #[must_use]
    pub fn meet(self, o: Self) -> Self {
        let upper = |a: f64, b: f64| if a.is_nan() || b < a { b } else { a };
        let lower = |a: f64, b: f64| if a.is_nan() || b > a { b } else { a };
        let mut m = self;
        for (j, ((mx, my), mw)) in
            m.x.iter_mut()
                .zip(m.y.iter_mut())
                .zip(m.w_lo.iter_mut())
                .enumerate()
        {
            *mx = upper(*mx, o.x.get(j).copied().unwrap_or(f64::INFINITY));
            *my = upper(*my, o.y.get(j).copied().unwrap_or(f64::INFINITY));
            *mw = lower(*mw, o.w_lo.get(j).copied().unwrap_or(f64::NEG_INFINITY));
        }
        m.r = upper(m.r, o.r);
        m
    }

    /// Whether the terms prove the piece's rows: every row's terms finite and its least
    /// weight positive, and `R` finite ([`Self::fold`]'s test).
    #[must_use]
    pub fn proves(&self) -> bool {
        self.x.iter().chain(&self.y).all(|v| v.is_finite())
            && self.w_lo.iter().all(|&w| w > 0.0)
            && self.r.is_finite()
    }

    /// Folds the terms into `rt` (largest X, Y, R; least W), as `sm_ArcRowTermsOver` does;
    /// `false` where a row's term is not finite or its least weight not positive, or `R` is
    /// not finite.
    pub fn fold(&self, rt: &mut GnRowTerms) -> bool {
        for (j, ((&dx, &dy), &dwlo)) in self.x.iter().zip(&self.y).zip(&self.w_lo).enumerate() {
            if !(dx.is_finite() && dy.is_finite() && dwlo > 0.0) {
                return false;
            }
            let (Some(xj), Some(yj), Some(lj)) =
                (rt.x.get_mut(j), rt.y.get_mut(j), rt.w_lo.get_mut(j))
            else {
                return false;
            };
            *xj = cmax(*xj, dx);
            *yj = cmax(*yj, dy);
            *lj = cmin(*lj, dwlo);
        }
        if !self.r.is_finite() {
            return false;
        }
        rt.r = cmax(rt.r, self.r);
        true
    }
}

/// A piece's arc row terms both ways: `old` from interval series over the piece (the
/// fork's `sm_ArcRowTermsOver`), and `tight`, the tighter of those and the same terms from
/// Taylor models in s over the piece ([`super::taylor_model`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcTermsBoth {
    /// The interval series' terms (the fork's).
    pub old: ArcTerms,
    /// Term by term the tighter of `old` and the Taylor models' terms.
    pub tight: ArcTerms,
}

/// The range a series coefficient's enclosure takes over the piece: an interval's own, a
/// Taylor model's bounded over `[-1, 1]`.
trait OverPiece: TayScalar + GnScalar {
    fn over_piece(&self) -> Ivl;
}

impl OverPiece for Ivl {
    fn over_piece(&self) -> Ivl {
        *self
    }
}

impl OverPiece for Tm {
    fn over_piece(&self) -> Ivl {
        self.range()
    }
}

/// The arc row terms from the rails' and the centre's series over a piece (`rho`, `mc`)
/// and, for a varying ball (`dm`), the centre's s-derivative: the touch circle about
/// `m + ((rho1 - m) . m' / m' . m') m'`, its rows ([`arc_rows`]) and their terms. One
/// formula for both rings, so the interval terms are the fork's operation for operation.
fn arc_terms_of<S: OverPiece>(
    rho: &[[Tay<S>; 3]; 2],
    mut mc: [Tay<S>; 3],
    dm: Option<&[Tay<S>; 3]>,
    o: [f64; 3],
) -> ArcTerms {
    let [rho0, rho1] = rho;
    if let Some(dm) = dm {
        let [a, b, c] = *rho0;
        let [x, y, z] = mc;
        let Some(offset) = touch_offset(&[a - x, b - y, c - z], dm) else {
            return ArcTerms::UNPROVED;
        };
        for (mq, dq) in mc.iter_mut().zip(offset) {
            *mq = *mq + dq;
        }
    }
    let Some((h, w)) = arc_rows(rho0, rho1, &mc, o) else {
        return ArcTerms::UNPROVED;
    };
    // |S - O| <= |m - O| + the ball's radius over the piece
    let mut d_mo = 0.0_f64;
    let mut d_rad = 0.0_f64;
    for ((mq, &oq), r0q) in mc.iter().zip(&o).zip(rho0) {
        let dd = (mq.at(0) - S::lift(oq)).over_piece().mag();
        d_mo += dd * dd;
        let b = (r0q.at(0) - mq.at(0)).over_piece().mag();
        d_rad += b * b;
    }
    let mut t = ArcTerms::UNPROVED;
    t.r = crate::geom::vector3d::sqrt(d_mo) + crate::geom::vector3d::sqrt(d_rad);
    for (((hj, wj), (tx, ty)), tw) in h
        .iter()
        .zip(&w)
        .zip(t.x.iter_mut().zip(t.y.iter_mut()))
        .zip(t.w_lo.iter_mut())
    {
        let mut sq = 0.0_f64;
        for hq in hj {
            let m = hq.at(TAY).over_piece().mag();
            sq += m * m;
        }
        *tx = 24.0 * crate::geom::vector3d::sqrt(sq);
        *ty = 24.0 * wj.at(TAY).over_piece().mag();
        *tw = wj.at(0).over_piece().lo;
    }
    t
}

/// [`centred`] as Taylor models in `t = (s - m) / delta` on `[-1, 1]`, `delta` at least
/// `|s - m|` over the piece (#14405): coefficient i is
/// `sum_{j < K - i} C(i + j, i) c_(i+j)(m) delta^j t^j + C(K, i) c_K(xi) delta^(K - i) t^(K - i)`,
/// the middle's coefficients and the piece's `top` kept as the polynomial's (a power past
/// the model's degree bounded into its remainder). The interval form is this one bounded
/// over `[-1, 1]` term by term.
#[must_use]
pub fn centred_tm(mid: &[Ivl], top: Ivl, kk: usize, delta: f64) -> Tay<Tm> {
    centred_tm_n(mid, top, kk, delta)
}

/// [`centred_tm`] with `N` coefficients, the caller's (those past `kk` are zero), each a
/// Taylor model of `D` coefficients (the powers past them bounded into its remainder).
#[must_use]
pub fn centred_tm_n<const N: usize, const D: usize>(
    mid: &[Ivl],
    top: Ivl,
    kk: usize,
    delta: f64,
) -> TayN<TmN<D>, N> {
    let mut r = TayN::<TmN<D>, N>::zero();
    let dl = Ivl::from(delta);
    let mut coeffs = [IZ; MAX_S + 2];
    for i in 0..N.min(kk.saturating_add(1)) {
        if i == kk {
            r.set(i, TmN::constant(top));
            continue;
        }
        // a term past the scratch (an order above `MAX_S + 1`) goes into the remainder,
        // bounded over `[-1, 1]` (`|t^j| <= 1`), never dropped
        let mut rem = IZ;
        let mut put = |j: usize, x: Ivl| {
            if let Some(c) = coeffs.get_mut(j) {
                *c = x;
            } else {
                let m = x.mag();
                rem = rem + Ivl::checked(-m, m);
            }
        };
        let mut pow = Ivl::from(1.0);
        let mut j = 0;
        while i + j < kk {
            if j > 0 {
                pow = pow * dl;
            }
            let m = mid.get(i + j).copied().unwrap_or(IZ);
            put(j, Ivl::from(binom(i + j, i)) * m * pow);
            j += 1;
        }
        pow = pow * dl;
        put(j, Ivl::from(binom(kk, i)) * top * pow);
        let n = (j + 1).min(coeffs.len());
        r.set(i, TmN::from_poly(coeffs.get(..n).unwrap_or(&[]), rem));
    }
    r
}

/// The order of the rails' and the centre's series over a piece (`K = 4 + SM_GN_TAYLOR`).
const ARC_K: usize = 4 + TAYLOR;

/// A piece's series for the arc: the rails', the centre's, and (a varying ball) the centre's
/// s-derivative.
type ArcSeries<S> = ([[Tay<S>; 3]; 2], [Tay<S>; 3], Option<[Tay<S>; 3]>);

/// The rails' and the centre's coefficient series over a piece, centred at its middle by
/// `centre_of` ([`centred`] for intervals, [`centred_tm`] for Taylor models) from the
/// middle's coefficients and the piece's top one; and, `touch`, the centre's s-derivative.
fn piece_series<S: Copy>(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    touch: bool,
    zero: S,
    centre_of: impl Fn(&[Ivl], Ivl) -> Tay<S>,
) -> ArcSeries<S> {
    let z = Tay { c: [zero; TAY + 1] };
    let mut rho = [[z; 3]; 2];
    let mut mc = [z; 3];
    for q in 0..3 {
        let mut ac_mid = [IZ; ARC_K];
        for (rf, (ff, ffm)) in rho.iter_mut().zip(f.iter().zip(fm)) {
            for (i, a) in ac_mid.iter_mut().enumerate() {
                *a = vat(ffm, q, i, 0);
            }
            if let Some(x) = rf.get_mut(q) {
                *x = centre_of(&ac_mid, vat(ff, q, ARC_K, 0));
            }
        }
        for (i, a) in ac_mid.iter_mut().enumerate() {
            *a = vat(cm, q, i, 0);
        }
        if let Some(x) = mc.get_mut(q) {
            *x = centre_of(&ac_mid, vat(centre, q, ARC_K, 0));
        }
    }
    let dm = touch.then(|| {
        // m' from the centre's coefficients one order up: (i + 1) c_(i+1)
        let mut dm = [z; 3];
        for (q, dq) in dm.iter_mut().enumerate() {
            let mut ac_mid = [IZ; ARC_K];
            for (i, a) in ac_mid.iter_mut().enumerate() {
                *a = vat(cm, q, i + 1, 0) * Ivl::from((i + 1) as f64);
            }
            *dq = centre_of(
                &ac_mid,
                vat(centre, q, ARC_K + 1, 0) * Ivl::from((ARC_K + 1) as f64),
            );
        }
        dm
    });
    (rho, mc, dm)
}

/// The arc's row terms over one piece from interval series (the fork's
/// `sm_ArcRowTermsOver`): every coefficient taken over the whole piece. Arguments as
/// [`arc_terms_over`]'s.
fn arc_terms_interval(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    d: Ivl,
    o: [f64; 3],
    touch: bool,
) -> ArcTerms {
    let (rho, mc, dm) = piece_series(f, centre, fm, cm, touch, IZ, |mid, top| {
        centred(mid, top, ARC_K, d)
    });
    arc_terms_of(&rho, mc, dm.as_ref(), o)
}

/// The arc's row terms over one piece from Taylor models in `s - m` over it
/// ([`centred_tm`]). Arguments as [`arc_terms_over`]'s.
fn arc_terms_taylor(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    d: Ivl,
    o: [f64; 3],
    touch: bool,
) -> ArcTerms {
    let delta = d.mag();
    let zero = Tm::constant(IZ);
    let (rho, mc, dm) = piece_series(f, centre, fm, cm, touch, zero, |mid, top| {
        centred_tm(mid, top, ARC_K, delta)
    });
    arc_terms_of(&rho, mc, dm.as_ref(), o)
}

/// The arc's row terms over one piece, both ways ([`ArcTermsBoth`]). `f`, `centre`: the
/// rails' and the centre's series over the piece (to order `K = 4 + SM_GN_TAYLOR`); `fm`,
/// `cm`: at its middle (to K - 1); `d`: s less the middle over the piece. `touch`
/// (0d43b4c): the ball's radius varies, and the circle is the one it touches the envelope
/// along (`centre` and `cm` one order more, for m').
///
/// The interval terms (`old`) take every coefficient over the whole piece, so the rails
/// and the centre, which move together, enter the circle's radii, their lengths and the
/// rational rows as independent ranges: on a long piece the radii's squared lengths reach
/// 0 or the rows' fourth derivatives are orders of magnitude over their true values. The
/// Taylor models keep each coefficient a polynomial in `s - m` (plus a remainder), so the
/// common motion cancels; the tighter of the two is taken term by term (#14405).
#[must_use]
pub fn arc_terms_over(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    d: Ivl,
    o: [f64; 3],
    touch: bool,
) -> ArcTermsBoth {
    let old = arc_terms_interval(f, centre, fm, cm, d, o, touch);
    let tm = arc_terms_taylor(f, centre, fm, cm, d, o, touch);
    ArcTermsBoth {
        old,
        tight: old.meet(tm),
    }
}

/// The arc's rows' least terms at a piece's middle, from the series there (`fm`, `vm`, a
/// point enclosure): per row the least `24 |H_j''''|` and `24 |W_j''''|` and the greatest
/// `W_j` at the middle; `None` where the arc is not proved there. Every piece holding the
/// middle bounds the rows there, so no level's terms are below these (#14405).
fn arc_least_at(ps: &PieceSeries, o: [f64; 3], touch: bool) -> Option<[[f64; 3]; 3]> {
    let (rho, mut mc, dm) = piece_series(&ps.f, &ps.v, &ps.fm, &ps.vm, touch, IZ, |mid, _| {
        centred(mid, IZ, ARC_K, IZ)
    });
    let [rho0, rho1] = &rho;
    if let Some(dm) = &dm {
        let mut dd = Tay::<Ivl>::zero();
        let mut bd = Tay::<Ivl>::zero();
        for ((&dq, &mq), &r0q) in dm.iter().zip(&mc).zip(rho0) {
            dd = dd + dq * dq;
            bd = bd + (r0q - mq) * dq;
        }
        if !dd.at(0).is_positive() {
            return None;
        }
        let kk = bd / dd;
        for (mq, &dq) in mc.iter_mut().zip(dm) {
            *mq = *mq + kk * dq;
        }
    }
    let (h, w) = arc_rows(rho0, rho1, &mc, o)?;
    let mut out = [[0.0_f64; 3]; 3];
    let [xl, yl, wh] = &mut out;
    for (j, (hj, wj)) in h.iter().zip(&w).enumerate() {
        let mut sq = 0.0_f64;
        for hq in hj {
            let m = hq.at(TAY).mig();
            sq += m * m;
        }
        if let (Some(x), Some(y), Some(ww)) = (xl.get_mut(j), yl.get_mut(j), wh.get_mut(j)) {
            *x = 24.0 * crate::geom::vector3d::sqrt(sq);
            *y = 24.0 * wj.at(TAY).mig();
            *ww = wj.at(0).hi;
        }
    }
    Some(out)
}

/// `sm_ArcRowTermsOver` (cc08236): the arc's row terms over one piece
/// ([`gn_row_terms_over`]'s, every row varying), folded into `rt`; `false` where they are
/// not proved. Not the fork's: the terms are the tighter of the fork's interval ones and
/// the Taylor models' ([`arc_terms_over`], #14405).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn arc_row_terms_over(
    f: &[VSer<Ivl>; 2],
    centre: &VSer<Ivl>,
    fm: &[VSer<Ivl>; 2],
    cm: &VSer<Ivl>,
    d: Ivl,
    o: [f64; 3],
    rt: &mut GnRowTerms,
    touch: bool,
) -> bool {
    arc_terms_over(f, centre, fm, cm, d, o, touch)
        .tight
        .fold(rt)
}

/// One piece of a level [`gn_certify_span`] proved: its parameter range, its
/// [`gn_fourth_over_series`] terms, and its series where the span's rows vary (the ball's
/// circle, or a varying thumbweight: their row terms are taken from them); and, where
/// taken, the tighter terms of the feet's Taylor models (#14405). Not upstream.
#[derive(Clone, Debug, PartialEq)]
pub struct CertifiedPiece {
    /// The piece's first and last parameter.
    pub s: [f64; 2],
    /// The piece's fourth s-derivative terms ([`Fourth`]) from the interval enclosure (the
    /// fork's): they steer the levels.
    pub fourth: Fourth,
    /// The piece's series from the interval enclosure, kept only where the span's rows vary.
    pub series: Option<Box<PieceSeries>>,
    /// The feet's Taylor models' terms met with the interval enclosure's, where taken.
    pub tight: Option<Box<TightPiece>>,
    /// What taking them needs, until they are taken (`None`: taken, or none to take).
    pub inputs: Option<Box<PieceInputs>>,
}

/// A piece's terms from the feet's Taylor models over it
/// ([`super::feet_tm::gn_enclose_tm`]) met with the interval enclosure's, term by term
/// (#14405): each holds over the piece, so the tighter one does.
#[derive(Clone, Debug, PartialEq)]
pub struct TightPiece {
    /// The fourth s-derivative terms, each no larger than the interval enclosure's.
    pub fourth: Fourth,
    /// The series, kept only where the span's rows vary: each coefficient's enclosure
    /// within the interval enclosure's.
    pub series: Option<PieceSeries>,
}

/// What the feet's Taylor models over a piece start from: the piece as the interval
/// enclosure takes it ([`SpanAt`]), its middle and the feet's point enclosure there.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceInputs {
    /// The piece.
    pub at: SpanAt,
    /// Its middle.
    pub mid: f64,
    /// The feet's point enclosure at the middle.
    pub e4: Enclosure,
}

/// What a piece's feet Taylor models take from its span: the faces, the leader, the
/// offsets and sides, the jets graded and the series' order, the radius law, whether the
/// span's rows vary, and whether they are taken at all (#14405).
struct FeetCtx<'a, 'l> {
    k: &'a Kernel,
    faces_n: [&'a Nurbs; 2],
    leader_n: &'a NurbsCurve,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order: usize,
    law: Option<&'a GnLaw<'l>>,
    rows_vary: bool,
    /// Whether the feet's Taylor models are taken at all (a thumbweight that does not
    /// vary).
    on: bool,
    /// The blends by their definition among the faces, for their partials' models (their
    /// own copy: the pieces' stations they solve are cached there).
    defs: Option<core::cell::RefCell<GnDefs<'a>>>,
}

/// The lesser of two upper bounds (a NaN is no bound).
fn upper_meet(a: f64, b: f64) -> f64 {
    if a.is_nan() || b < a {
        b
    } else {
        a
    }
}

/// Two enclosures' [`Fourth`] terms of the same piece met: the lesser bound of each, the
/// least values `tm`'s (both are the middle's).
fn meet_fourth(old: &Fourth, tm: &Fourth) -> Fourth {
    let (m4o, uv4o, _, _, uvfo, _) = old;
    let (m4t, uv4t, m4_lo, uv4_lo, uvft, uv4_lo_fork) = tm;
    let mut m4 = *m4t;
    for (mf, of) in m4.iter_mut().zip(m4o) {
        for (m, &o) in mf.iter_mut().zip(of) {
            *m = upper_meet(o, *m);
        }
    }
    let mut uv4 = *uv4t;
    for (u, &o) in uv4.iter_mut().zip(uv4o) {
        *u = upper_meet(o, *u);
    }
    let mut uvf = *uvft;
    for (u, &o) in uvf.iter_mut().zip(uvfo) {
        *u = upper_meet(o, *u);
    }
    (m4, uv4, *m4_lo, *uv4_lo, uvf, *uv4_lo_fork)
}

/// Two enclosures of the same series met coefficient by coefficient into `a`; `false`
/// where one is empty (they do not both hold the same function).
fn meet_vser(a: &mut VSer<Ivl>, b: &VSer<Ivl>) -> bool {
    for (sa, sb) in a.a.iter_mut().zip(&b.a) {
        for (ra, rb) in sa.c.iter_mut().zip(sb.c.iter()) {
            for (x, y) in ra.iter_mut().zip(rb) {
                let (lo, hi) = (cmax(x.lo, y.lo), cmin(x.hi, y.hi));
                let common = lo <= hi;
                if !common {
                    return false;
                }
                *x = Ivl::new(lo, hi);
            }
        }
    }
    true
}

/// Two enclosures' varying-row terms of the same piece met: the lesser `X`, `Y`, `R`, the
/// greater least `W`, and the thumbweights' enclosures' common part.
fn meet_rows(a: &GnRowTerms, b: &GnRowTerms) -> GnRowTerms {
    let mut m = a.clone();
    for (x, &y) in m.x.iter_mut().zip(&b.x) {
        *x = upper_meet(*x, y);
    }
    for (x, &y) in m.y.iter_mut().zip(&b.y) {
        *x = upper_meet(*x, y);
    }
    for (x, &y) in m.w_lo.iter_mut().zip(&b.w_lo) {
        if x.is_nan() || y > *x {
            *x = y;
        }
    }
    m.r = upper_meet(m.r, b.r);
    let ([alo, ahi], [blo, bhi]) = (a.w, b.w);
    let (lo, hi) = (cmax(alo, blo), cmin(ahi, bhi));
    if lo <= hi {
        m.w = [lo, hi];
    }
    m
}

/// Takes piece `p`'s feet Taylor models ([`super::feet_tm::gn_enclose_tm`]) where they are
/// still to take: its terms from them met with the interval enclosure's ([`TightPiece`]).
/// Where they are not proved, or a series' enclosure misses the interval one's (which
/// cannot be for the same feet), the piece keeps its interval terms; either way there is
/// nothing more to take.
fn take_tight(p: &mut CertifiedPiece, fc: &FeetCtx<'_, '_>) -> Result<()> {
    take_tight_with(p, fc, |inp| {
        let mut held = fc.defs.as_ref().map(core::cell::RefCell::borrow_mut);
        let defs = match held.as_deref_mut() {
            Some(d) => {
                let [a, b] = &mut d.faces;
                [a.as_mut(), b.as_mut()]
            }
            None => [None, None],
        };
        feet_tm(fc.k, &FeetTm::of(fc), inp, defs)
    })
}

/// What [`feet_tm`] reads of a span's [`FeetCtx`] (all of it but the kernel).
#[derive(Clone, Copy)]
struct FeetTm<'a, 'l> {
    faces_n: [&'a Nurbs; 2],
    leader_n: &'a NurbsCurve,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    order: usize,
    law: Option<&'a GnLaw<'l>>,
}

impl<'a, 'l> FeetTm<'a, 'l> {
    fn of(fc: &FeetCtx<'a, 'l>) -> Self {
        Self {
            faces_n: fc.faces_n,
            leader_n: fc.leader_n,
            r: fc.r,
            side: fc.side,
            n: fc.n,
            order: fc.order,
            law: fc.law,
        }
    }
}

/// A piece's feet Taylor models over its inputs ([`super::feet_tm::gn_enclose_tm`]), on `k`;
/// `defs`: the faces that are blends by their definition, their partials' models from it.
fn feet_tm(
    k: &Kernel,
    ft: &FeetTm<'_, '_>,
    inp: &PieceInputs,
    defs: [Option<&mut GnDefFace<'_>>; 2],
) -> Result<Option<Enclosure>> {
    super::feet_tm::gn_enclose_tm(
        k,
        ft.faces_n,
        ft.leader_n,
        &inp.at,
        ft.r,
        ft.side,
        ft.n,
        ft.order,
        ft.law,
        inp.mid,
        &inp.e4.x,
        defs,
    )
}

/// [`take_tight`] with the feet Taylor models of the piece's inputs from `tm`.
fn take_tight_with(
    p: &mut CertifiedPiece,
    fc: &FeetCtx<'_, '_>,
    tm: impl FnOnce(&PieceInputs) -> Result<Option<Enclosure>>,
) -> Result<()> {
    let Some(inp) = p.inputs.take() else {
        return Ok(());
    };
    let Some(e5) = tm(&inp)? else {
        return Ok(());
    };
    let [s0, s1] = p.s;
    let (fourth_tm, series_tm) = fourth_of(&e5, &inp.e4, s1 - s0, fc.n, inp.mid);
    let series = if fc.rows_vary {
        let Some(mut t) = series_tm else {
            return Ok(());
        };
        if let Some(o) = p.series.as_deref() {
            if !(meet_vser(&mut t.f[0], &o.f[0])
                && meet_vser(&mut t.f[1], &o.f[1])
                && meet_vser(&mut t.v, &o.v))
            {
                return Ok(());
            }
        }
        Some(t)
    } else {
        None
    };
    p.tight = Some(Box::new(TightPiece {
        fourth: meet_fourth(&p.fourth, &fourth_tm),
        series,
    }));
    Ok(())
}

/// The feet's Taylor models of a piece worked out ahead, with the work they counted.
type FeetMade = (Result<Option<Enclosure>>, crate::kernel::Counted);

/// Not upstream: the feet's Taylor models of a level's pieces ([`take_tight`], each from the
/// piece's inputs alone) worked out ahead on worker threads beside each other
/// ([`crate::beside::work_beside`]), a batch of up to [`pieces_ahead_batch`] of the pieces
/// `which` lists from the one the level needs next. A worker's are the ones the level would
/// take, bit for bit: the level takes them in its own order, adds the work each counted as
/// it takes it, and decides every piece as before; those past a piece where it stops are
/// dropped, their work not counted. Nothing is worked out ahead for fewer than
/// [`PIECES_AHEAD_FROM`] pieces or where the helper declines
/// ([`crate::beside::declines_within`], as for [`PiecesAhead`]).
struct FeetAhead<'a, 'l> {
    k: &'a Kernel,
    ft: FeetTm<'a, 'l>,
    which: Vec<usize>,
    on: bool,
    /// The batch held, by piece.
    held: Vec<(usize, Option<FeetMade>)>,
}

impl<'a, 'l> FeetAhead<'a, 'l> {
    fn new<'c: 'a>(k: &'a Kernel, fc: &FeetCtx<'c, 'l>, which: Vec<usize>) -> Self {
        // a blend by its definition caches the stations it solves in its own copy, one
        // for the span: its models are taken in the level's order, not ahead
        let on = which.len() >= PIECES_AHEAD_FROM
            && fc.defs.is_none()
            && !crate::beside::declines_within(k);
        Self {
            k,
            ft: FeetTm::of(fc),
            which,
            on,
            held: Vec::new(),
        }
    }

    /// Works out the batch from piece `i` where `i` is listed and not held.
    fn ready(&mut self, i: usize, pieces: &[CertifiedPiece]) {
        if !self.on || self.held.iter().any(|&(j, _)| j == i) {
            return;
        }
        let Some(from) = self.which.iter().position(|&j| j == i) else {
            return;
        };
        let batch: Vec<usize> = self
            .which
            .iter()
            .skip(from)
            .take(pieces_ahead_batch())
            .copied()
            .collect();
        let ft = self.ft;
        let made = crate::beside::work_beside_within(self.k, batch.len(), |wk, b| {
            let inp = pieces.get(*batch.get(b)?)?.inputs.as_deref()?;
            Some(feet_tm(wk, &ft, inp, [None, None]))
        });
        let Some(made) = made else {
            self.on = false;
            self.held.clear();
            return;
        };
        self.held = batch
            .iter()
            .zip(made)
            .map(|(&j, (tm, counted))| (j, tm.map(|tm| (tm, counted))))
            .collect();
    }

    /// [`take_tight`] of piece `i`, its feet's Taylor models taken from the batch where they
    /// were worked out ahead (their work added to the kernel's counts).
    fn take_tight(&mut self, i: usize, p: &mut CertifiedPiece, fc: &FeetCtx<'_, '_>) -> Result<()> {
        let made = self
            .held
            .iter_mut()
            .find(|(j, _)| *j == i)
            .and_then(|(_, made)| made.take());
        match made {
            Some((tm, counted)) => {
                self.k.work_counters.add_counted(&counted);
                take_tight_with(p, fc, |_| tm)
            }
            None => take_tight(p, fc),
        }
    }
}

/// A span's finest level [`gn_certify_span_reusing`] proved: its pieces, in order, cover
/// the span. Not upstream: the fork certifies each half of a halved span afresh.
#[derive(Clone, Debug, PartialEq)]
pub struct CertifiedLevel {
    /// The level: the span in `2^level` pieces.
    pub level: u32,
    /// The pieces, in order of s.
    pub pieces: Vec<CertifiedPiece>,
}

/// The pieces of `level` that meet `[a, b]`, when they cover it without a gap (each one
/// starts where the one before ends, the first at or before `a`, the last at or after
/// `b`); `None` otherwise.
fn covering(level: &CertifiedLevel, a: f64, b: f64) -> Option<Vec<&CertifiedPiece>> {
    let meet: Vec<&CertifiedPiece> = level
        .pieces
        .iter()
        .filter(|p| p.s[1] > a && p.s[0] < b)
        .collect();
    let (first, last) = (meet.first()?, meet.last()?);
    let joined = meet.windows(2).all(|w| match w {
        [p, q] => p.s[1] == q.s[0],
        _ => false,
    });
    let covers = joined && first.s[0] <= a && last.s[1] >= b;
    covers.then_some(meet)
}

impl SpanReuse<'_> {
    /// Whether [`gn_certify_span_reusing`] reads `start` for the span from `a` to `b`: not
    /// where `inherit`'s pieces cover the span, whose levels then go on from that level
    /// whatever `start` is (the same test it makes).
    #[must_use]
    pub fn reads_start(&self, a: f64, b: f64) -> bool {
        self.inherit.and_then(|l| covering(l, a, b)).is_none()
    }
}

/// What [`gn_certify_span_reusing`] knows of a span for every level: its length, the jets
/// graded on their own, whether it is the ball's circle, whether its rows vary, whether
/// the ball's radius varies (the touch circle's), and the target.
struct LevelCtx {
    h: f64,
    l_jets: usize,
    arc: bool,
    rows_vary: bool,
    touch: bool,
    target: f64,
    halving: Halving,
}

/// Whether a proved level over the target goes on to a finer one only where it halved the
/// last level's bound ([`SpanReuse::to_target`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Halving {
    /// Only where it halved the bound.
    Steers,
    /// While over the target.
    Ignored,
}

/// One piece's row terms as a level holds them ([`absorb_piece`]): its varying rows' terms
/// and the arc's, from the series the level holds for the piece (the feet's Taylor models'
/// where taken, else the interval enclosure's). The arc's are the interval series' alone
/// (`tight` false) where those prove the piece, until the level needs the tighter ones
/// ([`tighten_level`]). A piece whose feet's Taylor models are still to take before it is
/// proved at all (`pending`) holds its interval rows' terms until they are taken.
struct PieceRows {
    vary: Option<GnRowTerms>,
    arc: Option<ArcTerms>,
    tight: bool,
    pending: bool,
}

/// A level's terms, folded in piece by piece ([`absorb_piece`]): the jets' and the uv
/// curves' largest fourth derivatives (per parameter and the fork's), their least values
/// at the pieces' middles, the varying rows' terms, and whether every piece so far is
/// proved. The certifying terms (`m4`, `uv4`, `uv4_fork`, `rows`, `proved`) are each
/// piece's as the level holds it; the interval enclosure's and the fork's interval row
/// terms (`m4_old`, `uv4_old`, `uv4_fork_old`, `rows_old`, `proved_old`, and the least
/// values) steer the levels (#14405). A piece holds its tighter terms (the arc's Taylor
/// models, the feet's) where the interval ones do not prove it, and the interval ones
/// otherwise until the level is tightened ([`Lazy`]). The floor terms (`m4_floor`,
/// `uv4_floor`) are below every piece's certifying terms, whichever it takes
/// ([`piece_floor`]).
struct LevelAcc {
    m4: [[f64; MAX_E + 1]; 2],
    uv4: [f64; 2],
    uv4_fork: [f64; 2],
    m4_old: [[f64; MAX_E + 1]; 2],
    uv4_old: [f64; 2],
    uv4_fork_old: [f64; 2],
    m4_lo: [[f64; MAX_E + 1]; 2],
    uv4_lo: [f64; 2],
    uv4_lo_fork: [f64; 2],
    m4_floor: [[f64; MAX_E + 1]; 2],
    uv4_floor: [f64; 2],
    proved: bool,
    rows: GnRowTerms,
    proved_old: bool,
    rows_old: GnRowTerms,
    pieces: Vec<PieceRows>,
    lazy: Lazy,
}

/// What a level's pieces have still to take (#14405): an arc's Taylor models for a piece
/// that holds its interval arc terms alone (`arc`, [`tighten_level`]), the feet's for a
/// piece the interval enclosure proves (`feet`, [`tighten_feet`]), and the feet's for a
/// piece it does not, before the level is proved at all (`pending`, [`resolve_pending`]).
#[derive(Clone, Copy, Default)]
struct Lazy {
    arc: bool,
    feet: bool,
    pending: bool,
}

/// No row terms folded in, for `ld` rows.
fn no_rows(ld: usize) -> GnRowTerms {
    GnRowTerms {
        x: vec![0.0; ld],
        y: vec![0.0; ld],
        w_lo: vec![f64::INFINITY; ld],
        r: 0.0,
        w: [f64::INFINITY, f64::NEG_INFINITY],
    }
}

impl LevelAcc {
    /// No piece folded in, for `ld` rows.
    fn new(ld: usize) -> Self {
        let rows = no_rows(ld);
        Self {
            m4: [[0.0_f64; MAX_E + 1]; 2],
            uv4: [0.0_f64; 2],
            uv4_fork: [0.0_f64; 2],
            m4_old: [[0.0_f64; MAX_E + 1]; 2],
            uv4_old: [0.0_f64; 2],
            uv4_fork_old: [0.0_f64; 2],
            m4_lo: [[0.0_f64; MAX_E + 1]; 2],
            uv4_lo: [0.0_f64; 2],
            uv4_lo_fork: [0.0_f64; 2],
            m4_floor: [[0.0_f64; MAX_E + 1]; 2],
            uv4_floor: [0.0_f64; 2],
            proved: true,
            proved_old: true,
            rows_old: rows.clone(),
            rows,
            pieces: Vec::new(),
            lazy: Lazy::default(),
        }
    }
}

/// Folds one piece's varying-row terms `p` (folded into fresh terms) into `rt`: largest
/// X, Y and R, least W, and the union of the thumbweights.
fn fold_rows(rt: &mut GnRowTerms, p: &GnRowTerms) {
    for (a, &b) in rt.x.iter_mut().zip(&p.x) {
        *a = cmax(*a, b);
    }
    for (a, &b) in rt.y.iter_mut().zip(&p.y) {
        *a = cmax(*a, b);
    }
    for (a, &b) in rt.w_lo.iter_mut().zip(&p.w_lo) {
        *a = cmin(*a, b);
    }
    rt.r = cmax(rt.r, p.r);
    let ([lo, hi], [plo, phi]) = (rt.w, p.w);
    rt.w = [cmin(lo, plo), cmax(hi, phi)];
}

/// Folds a piece's feet terms `f` into the largest `m4` (its first `l_jets + 1` jets),
/// `uv4` and `uv4_fork`; `false` where one is not finite (not proved).
fn fold_feet(
    m4: &mut [[f64; MAX_E + 1]; 2],
    uv4: &mut [f64; 2],
    uv4_fork: &mut [f64; 2],
    f: &Fourth,
    l_jets: usize,
) -> bool {
    let (pm, puv, _, _, puv_fork, _) = f;
    let mut finite = true;
    for (((m4f, pmf), uvf), &puvf) in m4.iter_mut().zip(pm).zip(uv4.iter_mut()).zip(puv) {
        for (m4fk, &pmfk) in m4f.iter_mut().zip(pmf).take(l_jets + 1) {
            finite &= pmfk < f64::INFINITY;
            *m4fk = cmax(*m4fk, pmfk);
        }
        finite &= puvf < f64::INFINITY;
        *uvf = cmax(*uvf, puvf);
    }
    for (u, &pu) in uv4_fork.iter_mut().zip(puv_fork) {
        *u = cmax(*u, pu);
    }
    finite
}

/// What a span's levels share: its stations, the varying thumbweight's fixed form and the
/// point O the rows are taken about, what it knows for every level, and what its pieces'
/// feet Taylor models take.
struct SpanCtx<'s, 'a, 'l> {
    a: &'s GnStation,
    b: &'s GnStation,
    bar: &'s GnSectionFormT<Ivl>,
    o: [f64; 3],
    level: &'s LevelCtx,
    feet: &'s FeetCtx<'a, 'l>,
}

/// The varying rows' terms of the piece `[s0, s1]` from its series `ps` (`None` where not
/// proved), about the span's first station.
fn vary_terms(
    k: &Kernel,
    v: &mut GnVarying,
    sc: &SpanCtx<'_, '_, '_>,
    s01: [f64; 2],
    ps: &PieceSeries,
    ld: usize,
) -> Option<GnRowTerms> {
    // the root's guess at the piece's middle: the stations' thumbweights, linearly
    let t = (ps.mid - sc.a.s) / sc.level.h;
    let d = Ivl::new(s01[0], s01[1]) - Ivl::from(ps.mid);
    let guess = (1.0 - t) * sc.a.w + t * sc.b.w;
    let mut terms = no_rows(ld);
    let proved = gn_row_terms_over(
        k, v, &ps.f, &ps.v, &ps.fm, &ps.vm, d, guess, sc.bar, sc.o, &mut terms,
    );
    proved.then_some(terms)
}

/// The rows a piece holds from its feet Taylor models' series `ps` (the piece's tighter
/// terms, met with those it held: `held`): the varying rows' and the arc's, both ways.
#[allow(clippy::too_many_arguments)]
fn tight_rows(
    k: &Kernel,
    vary: Option<&mut GnVarying>,
    sc: &SpanCtx<'_, '_, '_>,
    s01: [f64; 2],
    ps: &PieceSeries,
    ld: usize,
    held: Option<&PieceRows>,
) -> Option<PieceRows> {
    let mut pr = PieceRows {
        vary: None,
        arc: None,
        tight: true,
        pending: false,
    };
    if let Some(v) = vary {
        let t = vary_terms(k, v, sc, s01, ps, ld);
        let h = held.and_then(|h| h.vary.as_ref());
        pr.vary = match (t, h) {
            (Some(t), Some(h)) => Some(meet_rows(&t, h)),
            (Some(t), None) => Some(t),
            (None, Some(h)) => Some(h.clone()),
            (None, None) => return None,
        };
    }
    if sc.level.arc {
        let d = Ivl::new(s01[0], s01[1]) - Ivl::from(ps.mid);
        let t = arc_terms_over(&ps.f, &ps.v, &ps.fm, &ps.vm, d, sc.o, sc.level.touch).tight;
        let t = match held.and_then(|h| h.arc) {
            Some(h) => h.meet(t),
            None => t,
        };
        if !t.proves() {
            return None;
        }
        pr.arc = Some(t);
    }
    Some(pr)
}

/// The jets' and the uv curves' part of a level's bound (as [`close_level`] takes it) from
/// the terms `m4` and `uv`: the varying rows' and the arc's terms only raise the bound.
fn jets_uv_bound(ctx: &LevelCtx, m4: &[[f64; MAX_E + 1]; 2], uv: &[f64; 2]) -> f64 {
    let h = ctx.h;
    let k4 = h * h * h * h / 384.0;
    let mut bound = 0.0_f64;
    for (m4f, &uvf) in m4.iter().zip(uv) {
        let mut sum = 0.0_f64;
        for &m in m4f.iter().take(ctx.l_jets + 1) {
            sum += k4 * m;
        }
        bound = cmax(bound, cmax(if ctx.rows_vary { 0.0 } else { sum }, k4 * uvf));
    }
    bound
}

/// The floor of a piece's jets' and uv curves' fourth terms from its middle's point
/// enclosure `e4` (the piece of length `h`, `n` jets): [`fourth_of`]'s bounds without the
/// remainder over the piece, which is the only part an enclosure over the piece adds (the
/// interval one's and the Taylor models' alike, each with the same `e4`), and the faces'
/// least partials at the middle for their partials over the piece. Every piece's terms are
/// at least these, whichever enclosure it takes.
fn floor_terms(e4: &Enclosure, h: f64, n: usize) -> ([[f64; MAX_E + 1]; 2], [f64; 2]) {
    let mut m4 = [[0.0_f64; MAX_E + 1]; 2];
    let mut uv = [0.0_f64; 2];
    for (f, (uvf, dsl)) in uv.iter_mut().zip(&e4.ds_lo).enumerate() {
        let mut sum = 0.0_f64;
        for (c, &dsc) in ((2 * f)..(2 * f + 2)).zip(dsl) {
            let Some(x4) = e4.x.get(c) else {
                return ([[0.0_f64; MAX_E + 1]; 2], [0.0_f64; 2]);
            };
            sum += taylor_bound(|i| x4.at(i, 0).mag(), 0.0, h) * dsc;
        }
        *uvf = sum;
    }
    for (m4f, f4) in m4.iter_mut().zip(&e4.f) {
        for (kk, m4fk) in m4f.iter_mut().enumerate().take(n + 1) {
            let mut sq = 0.0_f64;
            for s4 in &f4.a {
                let m = taylor_bound(|i| s4.at(i, kk).mag(), 0.0, h);
                sq += m * m;
            }
            *m4fk = crate::geom::vector3d::sqrt(sq);
        }
    }
    (m4, uv)
}

/// Piece `p`'s floor terms (#14405): its terms as held where they are final (its feet's
/// Taylor models taken, or none to take), else [`floor_terms`] from its middle's point
/// enclosure.
fn floor_of(p: &CertifiedPiece, l_jets: usize) -> ([[f64; MAX_E + 1]; 2], [f64; 2]) {
    if let Some(inp) = p.inputs.as_deref() {
        let [s0, s1] = p.s;
        floor_terms(&inp.e4, s1 - s0, l_jets)
    } else {
        let (m4, uv, _, _, _, _) = p.tight.as_deref().map_or(&p.fourth, |t| &t.fourth);
        (*m4, *uv)
    }
}

/// Folds piece `p`'s floor terms ([`floor_of`]) into the level's.
fn piece_floor(acc: &mut LevelAcc, p: &CertifiedPiece, l_jets: usize) {
    let (m4, uv) = floor_of(p, l_jets);
    for (af, pf) in acc.m4_floor.iter_mut().zip(&m4) {
        for (a, &v) in af.iter_mut().zip(pf).take(l_jets + 1) {
            *a = cmax(*a, v);
        }
    }
    for (a, &v) in acc.uv4_floor.iter_mut().zip(&uv) {
        *a = cmax(*a, v);
    }
}

/// A lower bound on the level's certified bound whatever its pieces take (#14405): the
/// span's least values (`lb`, [`piece_least`]) and the level's floor terms'. Over the
/// target, the feet's Taylor models cannot bring the level to it, and are not taken.
fn gate(acc: &LevelAcc, ctx: &LevelCtx, lb: f64) -> f64 {
    let floor = jets_uv_bound(ctx, &acc.m4_floor, &acc.uv4_floor);
    cmax(lb, round_down(floor * (1.0 - 1.0e-12)))
}

/// A lower bound on every level's certified bound for the span, from piece `p`'s middle
/// (#14405): every piece holding the middle bounds the jets', the feet's and the arc rows'
/// fourth derivatives there from above, so each level's bound is at least the bound of
/// their least values there (the varying thumbweight's rows are not counted). It decides
/// only whether the feet's Taylor models are taken: over the target, no terms certify the
/// span, and taking them could not change its verdict.
fn piece_least(p: &CertifiedPiece, sc: &SpanCtx<'_, '_, '_>) -> f64 {
    let ctx = sc.level;
    let h = ctx.h;
    let k4 = h * h * h * h / 384.0;
    // the least values from the middle's point enclosure (the fourth terms' least parts)
    let from_e4 = p.inputs.as_deref().map(|inp| {
        let [s0, s1] = p.s;
        fourth_of(&inp.e4, &inp.e4, s1 - s0, ctx.l_jets, inp.mid)
    });
    let (fourth, series) = match (&from_e4, p.tight.as_deref()) {
        (Some((f, s)), _) => (f, s.as_ref()),
        (None, Some(t)) => (&t.fourth, t.series.as_ref()),
        (None, None) => (&p.fourth, p.series.as_deref()),
    };
    let (_, _, m4_lo, uv4_lo, _, _) = fourth;
    let mut lb = jets_uv_bound(ctx, m4_lo, uv4_lo);
    if ctx.arc {
        if let Some([xl, yl, wh]) = series.and_then(|ps| arc_least_at(ps, sc.o, ctx.touch)) {
            for ((&x, &y), &w) in xl.iter().zip(&yl).zip(&wh) {
                // den = w_lo - kh y is at most w_hi - kh y_lo, num at least kh x_lo
                let den = round_up(w - k4 * y);
                if den > 0.0 {
                    lb = cmax(lb, round_down(k4 * x / den));
                }
            }
        }
    }
    round_down(lb * (1.0 - 1.0e-12))
}

/// Folds piece `p` of the span into `acc`: its interval terms into the steering ones
/// (their least values at its middle only where `steer`: the middle lies in the span), and
/// the terms it holds into the certifying ones. It holds the interval terms where they
/// prove it (the arc's Taylor models at once where only those prove its rows, #14405), or
/// its feet's Taylor models' where already taken; otherwise it is pending (its feet's
/// Taylor models taken once the level's pieces are in, [`resolve_pending`]) where those can
/// still bring the level to the target ([`gate`]), and not proved where not. Its floor
/// terms go into the level's ([`piece_floor`]).
fn absorb_piece(
    k: &Kernel,
    acc: &mut LevelAcc,
    p: &mut CertifiedPiece,
    steer: bool,
    sc: &SpanCtx<'_, '_, '_>,
    vary: Option<&mut GnVarying>,
    lb: &mut f64,
) {
    let mut vary = vary;
    if steer && sc.feet.on {
        *lb = cmax(*lb, piece_least(p, sc));
    }
    let ctx = sc.level;
    let ld = acc.rows.x.len();
    // the interval enclosure's terms: they steer
    let old_feet = fold_feet(
        &mut acc.m4_old,
        &mut acc.uv4_old,
        &mut acc.uv4_fork_old,
        &p.fourth,
        ctx.l_jets,
    );
    let (_, _, pm_lo, puv_lo, _, puv_lo_fork) = &p.fourth;
    if steer {
        for (lf, plf) in acc.m4_lo.iter_mut().zip(pm_lo) {
            for (l, &pl) in lf.iter_mut().zip(plf) {
                *l = cmax(*l, pl);
            }
        }
        for (l, &pl) in acc.uv4_lo.iter_mut().zip(puv_lo) {
            *l = cmax(*l, pl);
        }
        for (l, &pl) in acc.uv4_lo_fork.iter_mut().zip(puv_lo_fork) {
            *l = cmax(*l, pl);
        }
    }
    let ps_old = p.series.as_deref().filter(|_| old_feet);
    let vary_old: Option<GnRowTerms> = match (vary.as_deref_mut(), ps_old) {
        (Some(v), Some(ps)) => vary_terms(k, v, sc, p.s, ps, ld),
        _ => None,
    };
    let arc_old = match ps_old {
        Some(ps) if ctx.arc => {
            let d = Ivl::new(p.s[0], p.s[1]) - Ivl::from(ps.mid);
            Some(arc_terms_interval(
                &ps.f, &ps.v, &ps.fm, &ps.vm, d, sc.o, ctx.touch,
            ))
        }
        _ => None,
    };
    let mut old_ok = old_feet;
    if vary.is_some() {
        match &vary_old {
            Some(t) => fold_rows(&mut acc.rows_old, t),
            None => old_ok = false,
        }
    }
    if ctx.arc {
        old_ok = old_ok && arc_old.is_some_and(|t| t.fold(&mut acc.rows_old));
    }
    if !old_ok {
        acc.proved_old = false;
    }
    // the terms it holds: the interval ones where they prove it, else the tighter ones
    let mut held: Option<PieceRows> = None;
    let prev = old_feet.then(|| PieceRows {
        vary: vary_old.clone(),
        arc: arc_old,
        tight: false,
        pending: false,
    });
    if p.tight.is_none() && old_feet {
        let mut pr = PieceRows {
            vary: None,
            arc: None,
            tight: false,
            pending: false,
        };
        let mut ok = vary.is_none() || vary_old.is_some();
        pr.vary = vary_old;
        if ok && ctx.arc {
            match (arc_old, ps_old) {
                (Some(t), _) if t.proves() => pr.arc = Some(t),
                (Some(t), Some(ps)) => {
                    // the arc's Taylor models where only they prove its rows
                    let d = Ivl::new(p.s[0], p.s[1]) - Ivl::from(ps.mid);
                    let tt = t.meet(arc_terms_taylor(
                        &ps.f, &ps.v, &ps.fm, &ps.vm, d, sc.o, ctx.touch,
                    ));
                    pr.tight = true;
                    ok = tt.proves();
                    pr.arc = Some(tt);
                }
                _ => ok = false,
            }
        }
        if ok {
            held = Some(pr);
        }
    }
    piece_floor(acc, p, ctx.l_jets);
    if held.is_none() && p.tight.is_some() {
        // its feet's Taylor models already taken (a halved span's piece): their rows
        held = held_tight(k, vary, sc, p, ld, prev.as_ref());
    }
    if held.is_none()
        && p.tight.is_none()
        && p.inputs.is_some()
        && gate(acc, ctx, *lb) <= ctx.target
    {
        // the interval terms do not prove it: its feet's Taylor models, once the level's
        // other pieces are in, where they can still bring it to the target
        let (vary, arc) = prev.map_or((None, None), |pr| (pr.vary, pr.arc));
        acc.pieces.push(PieceRows {
            vary,
            arc,
            tight: true,
            pending: true,
        });
        acc.lazy.pending = true;
        return;
    }
    let Some(pr) = held else {
        acc.proved = false;
        acc.proved_old = false;
        acc.pieces.push(PieceRows {
            vary: None,
            arc: None,
            tight: true,
            pending: false,
        });
        return;
    };
    let fourth = p.tight.as_deref().map_or(&p.fourth, |t| &t.fourth);
    acc.proved &= fold_feet(
        &mut acc.m4,
        &mut acc.uv4,
        &mut acc.uv4_fork,
        fourth,
        ctx.l_jets,
    );
    if let Some(t) = &pr.vary {
        fold_rows(&mut acc.rows, t);
    }
    if let Some(t) = &pr.arc {
        acc.proved = acc.proved && t.fold(&mut acc.rows);
        if !pr.tight {
            acc.lazy.arc = true;
        }
    }
    if p.tight.is_none() && p.inputs.is_some() {
        acc.lazy.feet = true;
    }
    if !acc.proved {
        acc.proved_old = false;
    }
    acc.pieces.push(pr);
    if acc.lazy.pending && gate(acc, ctx, *lb) > ctx.target {
        // over the target whatever the pending pieces take: not proved, as the interval
        // terms leave it
        acc.proved = false;
    }
}

/// The rows piece `p` holds from its feet's Taylor models where taken ([`tight_rows`], met
/// with `held`); with rows that do not vary, none to take. `None` where not proved.
fn held_tight(
    k: &Kernel,
    vary: Option<&mut GnVarying>,
    sc: &SpanCtx<'_, '_, '_>,
    p: &CertifiedPiece,
    ld: usize,
    held: Option<&PieceRows>,
) -> Option<PieceRows> {
    let t = p.tight.as_deref()?;
    match &t.series {
        Some(ps) => tight_rows(k, vary, sc, p.s, ps, ld, held),
        None if !sc.level.rows_vary => Some(PieceRows {
            vary: None,
            arc: None,
            tight: true,
            pending: false,
        }),
        None => None,
    }
}

/// Takes the feet's Taylor models of the level's pending pieces ([`absorb_piece`]) where
/// the level's floor ([`gate`]) is at most the target, their rows from them met with the
/// interval ones they held, and folds the level's certifying terms again. A pending piece
/// they do not prove leaves the level unproved, as does a floor over the target (as the
/// interval terms leave it). `pieces`: the level's, in the order they were folded in.
///
/// # Errors
///
/// A cancel.
fn resolve_pending(
    k: &Kernel,
    acc: &mut LevelAcc,
    pieces: &mut [CertifiedPiece],
    sc: &SpanCtx<'_, '_, '_>,
    vary: Option<&mut GnVarying>,
    lb: f64,
) -> Result<()> {
    acc.lazy.pending = false;
    if gate(acc, sc.level, lb) > sc.level.target {
        acc.proved = false;
        acc.proved_old = false;
        return Ok(());
    }
    let mut vary = vary;
    let ld = acc.rows.x.len();
    let which: Vec<usize> = (0..pieces.len())
        .filter(|&i| acc.pieces.get(i).is_some_and(|h| h.pending))
        .collect();
    let mut ahead = FeetAhead::new(k, sc.feet, which);
    for i in 0..pieces.len() {
        if !acc.pieces.get(i).is_some_and(|h| h.pending) {
            continue;
        }
        k.check_cancelled(OP_CERTIFY_SPAN)?;
        ahead.ready(i, pieces);
        let (Some(held), Some(p)) = (acc.pieces.get_mut(i), pieces.get_mut(i)) else {
            break;
        };
        ahead.take_tight(i, p, sc.feet)?;
        let Some(pr) = held_tight(k, vary.as_deref_mut(), sc, p, ld, Some(held)) else {
            acc.proved = false;
            acc.proved_old = false;
            return Ok(());
        };
        *held = pr;
    }
    refold(acc, pieces, sc.level.l_jets);
    Ok(())
}

/// Folds the level's certifying terms again from what its pieces hold (`pieces`: the
/// level's, in the order they were folded in).
fn refold(acc: &mut LevelAcc, pieces: &[CertifiedPiece], l_jets: usize) {
    let mut m4 = [[0.0_f64; MAX_E + 1]; 2];
    let (mut uv4, mut uv4_fork) = ([0.0_f64; 2], [0.0_f64; 2]);
    let mut rows = no_rows(acc.rows.x.len());
    let mut proved = true;
    for (held, p) in acc.pieces.iter().zip(pieces) {
        let fourth = p.tight.as_deref().map_or(&p.fourth, |t| &t.fourth);
        proved &= fold_feet(&mut m4, &mut uv4, &mut uv4_fork, fourth, l_jets);
        if let Some(v) = &held.vary {
            fold_rows(&mut rows, v);
        }
        if let Some(arc) = &held.arc {
            proved = proved && arc.fold(&mut rows);
        }
    }
    acc.m4 = m4;
    acc.uv4 = uv4;
    acc.uv4_fork = uv4_fork;
    acc.rows = rows;
    if !proved {
        // not reached (the tighter terms prove what the held ones did); a level whose
        // terms do not hold certifies nothing
        acc.proved = false;
        acc.proved_old = false;
    }
}

/// Takes the arc's tighter terms ([`arc_terms_over`]'s, #14405) for every piece of the
/// level whose interval terms were held alone, and folds the level's certifying terms
/// again from its pieces': as though each piece had taken its tighter terms at once. A
/// piece proved stays proved (the tighter terms are never looser). `pieces`: the level's,
/// in the order they were folded in.
fn tighten_level(acc: &mut LevelAcc, pieces: &[CertifiedPiece], ctx: &LevelCtx, o: [f64; 3]) {
    for (held, p) in acc.pieces.iter_mut().zip(pieces) {
        if let Some(arc) = held.arc.as_mut() {
            if !held.tight {
                let ps = match p.tight.as_deref() {
                    Some(t) => t.series.as_ref(),
                    None => p.series.as_deref(),
                };
                if let Some(ps) = ps {
                    let d = Ivl::new(p.s[0], p.s[1]) - Ivl::from(ps.mid);
                    *arc = arc.meet(arc_terms_taylor(
                        &ps.f, &ps.v, &ps.fm, &ps.vm, d, o, ctx.touch,
                    ));
                }
                held.tight = true;
            }
        }
    }
    refold(acc, pieces, ctx.l_jets);
    acc.lazy.arc = false;
}

/// Takes the feet's Taylor models ([`take_tight`], #14405) for every piece of the level
/// that holds the interval enclosure's terms, its rows' terms from their series met with
/// those it held, and folds the level's certifying terms again: as though each piece had
/// taken them at once. A piece proved stays proved (its terms are never looser).
///
/// # Errors
///
/// A cancel.
fn tighten_feet(
    k: &Kernel,
    acc: &mut LevelAcc,
    pieces: &mut [CertifiedPiece],
    sc: &SpanCtx<'_, '_, '_>,
    vary: Option<&mut GnVarying>,
) -> Result<()> {
    let mut vary = vary;
    let ld = acc.rows.x.len();
    let which: Vec<usize> = (0..pieces.len())
        .filter(|&i| {
            pieces
                .get(i)
                .is_some_and(|p| p.tight.is_none() && p.inputs.is_some())
        })
        .collect();
    let mut ahead = FeetAhead::new(k, sc.feet, which);
    for i in 0..pieces.len().min(acc.pieces.len()) {
        if pieces
            .get(i)
            .is_none_or(|p| p.tight.is_some() || p.inputs.is_none())
        {
            continue;
        }
        k.check_cancelled(OP_CERTIFY_SPAN)?;
        ahead.ready(i, pieces);
        let (Some(held), Some(p)) = (acc.pieces.get_mut(i), pieces.get_mut(i)) else {
            break;
        };
        ahead.take_tight(i, p, sc.feet)?;
        if let Some(ps) = p.tight.as_deref().and_then(|t| t.series.as_ref()) {
            if let Some(pr) = tight_rows(k, vary.as_deref_mut(), sc, p.s, ps, ld, Some(held)) {
                *held = pr;
            }
        }
    }
    refold(acc, pieces, sc.level.l_jets);
    acc.lazy.feet = false;
    Ok(())
}

/// A floor under every level's certified bound on a span whose equal-area thumbweight
/// varies (#13383): no level of the span goes under it, so over the target no level
/// certifies the span. `n` the section's order, `bar` the fixed form the rows are taken
/// against (the span's first station's), `rows` a proved level's row terms: their `w` the
/// thumbweight's proved enclosure over the level's pieces (their union,
/// [`GnRowTerms::w`]), and their rows the ones a level's bound counts; `da_lo` the jets'
/// least term (`h^4 / 384` times the least fourth s-derivatives at the pieces' middles, as
/// the non-varying floor takes it); 0 where `w` holds no thumbweight.
///
/// A level's bound ([`close_level`]'s `level_bound`) counts the rows j of `bar` that its
/// row terms have (every level's [`LevelAcc`] has one per row of `bar`, so all of them)
/// up to the first with `den_j <= 0`, where it is infinite and over any floor. On the rows
/// it counts it is at least `num_j / den_j` with `num_j = wbar_j da + kh (X_j + Y_j R)` and
/// `0 < den_j = lj - kh Y_j <= lj`, `wbar_j` the high end of `bar`'s weight, `da` the
/// level's jets' term, `lj` its least weight `W_j` and `X_j, Y_j, R >= 0`. Where
/// `wbar_j >= 0` (`da >= 0`), the bound is then at least `wbar_j da / lj`; a row with
/// `wbar_j <= 0` gives no floor and is skipped (with it the term is not under the bound).
/// And:
/// - `da >= da_lo` at every level: a level's piece that holds a piece middle bounds the
///   jets' fourth derivatives there from above, and those are at least the least values
///   `da_lo` is taken from (the non-varying floor's argument);
/// - `lj <= W_j(s)` for every s of the span at every level: `lj` is the least of the low
///   ends of the pieces' enclosures of `W_j`, and each holds `W_j` over its piece. Take any
///   s: `w(s)` lies in `rows.w`, which holds every piece's thumbweight, so `W_j(s)`, the
///   form's normalized weight at `w(s)`, is at most the high end of that weight enclosed
///   over all of `rows.w`, `wup_j` (interval arithmetic is inclusion monotone).
///
/// Every level's bound is then at least `wbar_j da_lo / wup_j` for each j. Outward
/// rounding is left to the caller's `1 - 1e-12` (a product and a quotient, each within a
/// few units in the last place).
fn varying_rows_floor(n: usize, bar: &GnSectionFormT<Ivl>, rows: &GnRowTerms, da_lo: f64) -> f64 {
    let [lo, hi] = rows.w;
    let held = lo <= hi && lo.is_finite() && hi.is_finite() && da_lo >= 0.0;
    if !held {
        return 0.0;
    }
    let up = gn_form_normalized(n, Ivl::new(lo, hi));
    let mut floor = 0.0_f64;
    for (wb, wu) in bar.w.iter().zip(&up.w).take(rows.w_lo.len()) {
        let positive = wu.hi > 0.0 && wu.hi.is_finite() && wb.hi > 0.0 && wb.hi.is_finite();
        if positive {
            floor = cmax(floor, wb.hi * da_lo / wu.hi);
        }
    }
    floor
}

/// What a level tells [`gn_certify_span_reusing`]: go on to the next level, stop there, or
/// skip this level (its bound by the fork's term is not finite).
enum Flow {
    Next,
    Stop,
    Skip,
}

/// Closes a level whose pieces are all proved by the certificate's terms (`acc.proved`):
/// its bound folded into `bound_out` (and the thumbweight over the span into `vary` where
/// it lowers that), and whether a finer level goes on ([`gn_certify_span`]); with the
/// level certified (its bound finite). `pieces`: the level's, as folded into `acc`.
///
/// The bound is first the one of the pieces' terms as held (the interval ones where they
/// prove a piece); where that is not at the target, the level is tightened, the arc's
/// rows first ([`tighten_level`]: their Taylor models), then the feet ([`tighten_feet`]:
/// the feet's Taylor models, and the rows from their series), each followed by the bound
/// again. A level the held terms certify the tighter ones certify (their bound is no
/// larger), so the level's verdict, and `bound_out` wherever it is over the target, are
/// those of every piece's tightest terms; the Taylor models are only taken where they can
/// change it.
///
/// The levels are steered as before #14405, by the interval enclosure's terms and the
/// fork's interval row terms (`acc.m4_old`, `acc.uv4_old`, `acc.uv4_fork_old`,
/// `acc.rows_old`): a level they do not prove goes on to the next one, the fork's term's
/// bound not finite skips it, and the halving that decides whether a finer level is worth
/// its cost compares their bounds. Only the stop at the target reads the certificate's
/// bound, which is never over theirs (each term is the tighter of the two, or theirs): so
/// a span the interval terms certify from a given level, these certify at the same level
/// or a coarser one, and a span takes no more levels than it did.
///
/// Not the fork's (#13383), on an equal area section: the interval row terms are the
/// fork's form, but their area sums off the cells' grid are taken over the interval
/// widened by `tay::snap_out` (a superset, so the terms may be a little wider
/// than the fork's), and a span with varying rows also stops at [`varying_rows_floor`]
/// over the target, which the fork does not port. Neither changes what certifies a level.
///
/// # Errors
///
/// A cancel while taking the feet's Taylor models.
#[allow(clippy::too_many_arguments)]
fn close_level(
    k: &Kernel,
    acc: &mut LevelAcc,
    pieces: &mut [CertifiedPiece],
    sc: &SpanCtx<'_, '_, '_>,
    bound_out: &mut f64,
    last: &mut f64,
    mut vary: Option<&mut GnVarying>,
    lb: f64,
) -> Result<(Flow, bool)> {
    let (ctx, bar, o) = (sc.level, sc.bar, sc.o);
    let (h, l_jets, arc, rows_vary) = (ctx.h, ctx.l_jets, ctx.arc, ctx.rows_vary);
    // the level's bound with the varying rows' terms `rows` and the uv curves' term `uv`
    // (#2690: taken with each parameter's own term, `uv4`, to certify, and with the
    // fork's, `uv4_fork`, to steer the levels as the fork does, so that no span takes more
    // levels or pieces than there)
    let level_bound = |m4: &[[f64; MAX_E + 1]; 2], rows: &GnRowTerms, uv: &[f64; 2]| -> f64 {
        let mut bound = 0.0_f64;
        let mut da = 0.0_f64;
        for (m4f, &uvf) in m4.iter().zip(uv) {
            let mut sum = 0.0_f64;
            for &m4fk in m4f.iter().take(l_jets + 1) {
                sum += h * h * h * h / 384.0 * m4fk;
            }
            da = cmax(da, sum);
            bound = cmax(
                bound,
                cmax(
                    if rows_vary { 0.0 } else { sum },
                    h * h * h * h / 384.0 * uvf,
                ),
            );
        }
        // the arc: no fixed section, every row's remainder (the varying rows' bound with
        // A = 0)
        if arc {
            da = 0.0;
        }
        if rows_vary {
            let kh = h * h * h * h / 384.0;
            for (j, wj) in bar.w.iter().enumerate() {
                let (Some(&lj), Some(&yj), Some(&xj)) =
                    (rows.w_lo.get(j), rows.y.get(j), rows.x.get(j))
                else {
                    break;
                };
                let den = lj - kh * yj;
                let num = wj.hi * da + kh * xj + kh * yj * rows.r;
                let positive = den > 0.0;
                bound = if positive {
                    cmax(bound, num / den)
                } else {
                    f64::INFINITY
                };
                if !positive {
                    break;
                }
            }
        }
        bound
    };
    // the certificate's bound (#14405): with the pieces' terms as held, and where that is
    // not at the target, with every piece's tighter terms (the bound and the level's
    // verdict then as though every piece had taken them at once)
    let mut certified = false;
    loop {
        if level_bound(&acc.m4, &acc.rows, &acc.uv4_fork).is_finite() {
            certified = true;
            // certified by each parameter's own term, never larger than the fork's
            let bound = round_up(level_bound(&acc.m4, &acc.rows, &acc.uv4) * (1.0 + 1.0e-12));
            if bound < *bound_out {
                // the thumbweight over the span, proved at the level whose bound is returned
                if let Some(v) = vary.as_deref_mut() {
                    let ([lo, hi], [rlo, rhi]) = (v.w, acc.rows.w);
                    v.w = [cmin(lo, rlo), cmax(hi, rhi)];
                }
            }
            *bound_out = cmin(*bound_out, bound);
            if *bound_out <= ctx.target {
                return Ok((Flow::Stop, true));
            }
        }
        // the tighter terms where the held ones are not at the target: the arc's first,
        // then the feet's (#14405)
        if acc.lazy.arc {
            tighten_level(acc, pieces, ctx, o);
        } else if acc.lazy.feet && gate(acc, ctx, lb) <= ctx.target {
            tighten_feet(k, acc, pieces, sc, vary.as_deref_mut())?;
        } else {
            break;
        }
        if !acc.proved {
            return Ok((Flow::Next, certified));
        }
    }
    // steered by the fork's interval terms: a level they do not prove goes on
    if !acc.proved_old {
        return Ok((Flow::Next, certified));
    }
    if !level_bound(&acc.m4_old, &acc.rows_old, &acc.uv4_fork_old).is_finite() {
        return Ok((Flow::Skip, certified));
    }
    let bound = round_up(level_bound(&acc.m4_old, &acc.rows_old, &acc.uv4_old) * (1.0 + 1.0e-12));
    // the bound no finer level goes under: over the target, no level certifies the span
    // (the jets' least terms where the bound takes the jets' sum; with a varying
    // thumbweight, through its rows, `varying_rows_floor`; the fork's f916a8d ports no
    // least terms for varying rows). Steering, the uv curves' least term is the fork's
    // form, as the levels are the fork's; to the target, it is each parameter's own
    // (#2690), the form the certified bound takes: the fork's is not under that bound, and
    // stopped a re-certificate a level short of the bound its construction proved on the
    // span's halves (#15010)
    let k4 = h * h * h * h / 384.0;
    let uv_lo = match ctx.halving {
        Halving::Steers => &acc.uv4_lo_fork,
        Halving::Ignored => &acc.uv4_lo,
    };
    let mut lower = 0.0_f64;
    let mut da_lo = 0.0_f64;
    for (m4lf, &uvl) in acc.m4_lo.iter().zip(uv_lo) {
        let mut sum = 0.0_f64;
        for &m in m4lf.iter().take(l_jets + 1) {
            sum += k4 * m;
        }
        da_lo = cmax(da_lo, sum);
        lower = cmax(lower, cmax(if rows_vary { 0.0 } else { sum }, k4 * uvl));
    }
    if let (true, false, Some(v)) = (rows_vary, arc, vary.as_deref()) {
        lower = cmax(lower, varying_rows_floor(v.n, bar, &acc.rows_old, da_lo));
    }
    if round_down(lower * (1.0 - 1.0e-12)) > ctx.target {
        return Ok((Flow::Stop, certified));
    }
    // once proved, one finer level more only where the last one halved the bound (or, to
    // the target, while over it)
    if ctx.halving == Halving::Steers && bound > 0.5 * *last {
        return Ok((Flow::Stop, certified));
    }
    *last = bound;
    Ok((Flow::Next, certified))
}

/// `sm_GnCertifySpan`: the certified bound on the Hermite span between two stations, or
/// infinity where the span is not proved. The Hermite remainder is `h^4 / 384` times the
/// jets' largest fourth s-derivative over the span, bounded on its pieces
/// ([`gn_fourth_over`] on each): the span cut in `2^L` equal pieces, L raised (to 6 at
/// most) until every piece is proved and, over the target, while that halves the bound, so
/// that a long span's bound follows its derivatives, not the width of one enclosure over
/// it. The feet's uv curves are Hermite interpolants of the same stations, and the face at
/// a uv curve's point is off the face's true foot by at most `|S_u| |du| + |S_v| |dv|`,
/// each uv error `h^4 / 384 |x''''|` of its own parameter: that bound counts too (an
/// edge's curve against its face).
///
/// Every level's bound is at least the same sum with each term's least value at the
/// pieces' middles (every piece's enclosure holds its middle's value): once that is over
/// the target no finer level certifies the span, and the bound so far is returned for the
/// caller to halve the span.
///
/// Not the fork's (#2690): a level is certified by the uv curves' term taken per parameter
/// (`|S_u| |du| + |S_v| |dv|`), never larger than the fork's; the levels are steered (that
/// least value, and going on only where a level halved the bound) by the fork's term, so
/// a span takes at most the fork's levels and is certified at the same level or sooner.
/// With an equal area thumbweight (#13383) the fork's row terms take their area sums off
/// the cells' grid over a widened interval, which can make them a little wider than the
/// fork's (see [`close_level`]): there the comparison with the fork's levels holds where
/// the widening changes no level's verdict, as on the cases measured in #13383.
///
/// # Errors
///
/// `InvalidInput` when `n` exceeds `SM_GN_MAXE`.
#[allow(clippy::too_many_arguments)]
pub fn gn_certify_span(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    target: f64,
    vary: Option<&mut GnVarying>,
    law: Option<&GnLaw<'_>>,
    defs: Option<&mut GnDefs<'_>>,
) -> Result<f64> {
    let mut reuse = SpanReuse::default();
    gn_certify_span_reusing(
        k, faces_n, leader_n, faces, center, a, b, r, side, n, target, vary, law, defs, &mut reuse,
    )
}

/// What [`gn_certify_span_reusing`] takes from a span's neighbours and gives back (not the
/// fork's, which certifies every span from level 0). The default takes nothing: the span's
/// certificate is then [`gn_certify_span`]'s.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpanReuse<'a> {
    /// In: the finest proved level of the span this one is a half of.
    pub inherit: Option<&'a CertifiedLevel>,
    /// In: the first level tried where nothing is inherited (the coarser ones are not).
    pub start: u32,
    /// Out: this span's finest proved level, for its own halves.
    pub kept: Option<CertifiedLevel>,
    /// Out: the first level this span proved (an inherited one as its level here).
    pub first: Option<u32>,
    /// In: go on to a finer level while the bound is over the target, not only where the
    /// last level halved it (a target proved before, which a re-certificate must reach: the
    /// halving is a guess at the cost of the next level, and on bounds that differ in
    /// their rounding it stops one run a level before the other). The least value of the
    /// certified bound (its uv curves' term in each parameter's own form, not the fork's
    /// that steers the levels) still stops them: past it no level certifies the span.
    pub to_target: bool,
    /// In: the caller reads a bound over the target only as "over" (the section build: it
    /// halves the span and certifies the halves). The levels then stop as soon as the
    /// span's least values at its pieces' middles (`piece_least`: every level's bound is
    /// at least these) are over the target: no level certifies the span, and the bound so
    /// far is returned (infinite where no level is proved yet) without the finer levels,
    /// whose pieces would only prove a bound over the target. A caller that takes a proved
    /// bound over the target as the span's bound leaves this off.
    pub over_is_halved: bool,
    /// In: how many levels past [`SPAN_MAX_LEVEL`] may be tried. They stop where the span's
    /// least values are over the target: no level certifies it. Not used with [`Self::finest`].
    pub deeper: u32,
    /// In: the finest level tried, whatever [`Self::deeper`] says; `None`: [`SPAN_MAX_LEVEL`] and
    /// the levels `deeper` adds.
    pub finest: Option<u32>,
    /// Out: the pieces enclosed, those taken from an inherited level not counted: the
    /// certificate's work, the same on every machine.
    pub pieces: usize,
    /// In: where this same span, to this same target ([`SpanReuse::to_target`]), ran out of
    /// levels before ([`SpanReuse::ran_out`]). The levels go on from the one after
    /// [`SPAN_MAX_LEVEL`]; the ones up to it would only give that bound again.
    pub resume: Option<SpanRanOut>,
    /// Out: the span's bound is over the target and nothing but the last level allowed stopped
    /// it. `None` where it is certified, and where no finer level can certify it.
    pub ran_out: Option<SpanRanOut>,
    /// Out: how many levels two of their pieces ruled out ([`level_over_at`]): no other piece of
    /// them was enclosed.
    pub ruled_out: u32,
}

/// Where a span's levels ended with its bound over the target ([`SpanReuse::ran_out`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanRanOut {
    /// The least bound its levels proved, infinite where they proved none.
    pub bound: f64,
    /// The span's least values so far: no level's bound is under them.
    pub least: f64,
    /// The middle of the piece that kept the last level over the target, where one is known: the
    /// levels that go on look there first ([`level_over_at`]).
    pub worst: Option<f64>,
}

/// The first level [`gn_certify_span_reusing`] looks at where the level before it failed before
/// it takes the level whole ([`level_over_at`]): of 16 pieces, the two looked at are an eighth.
const LOOK_FIRST_FROM: u32 = 4;

/// How far over the target, of it, a level's bound on two of its pieces has to be to rule the
/// level out ([`level_over_at`]). The caller adds the target's own terms to a span's bound again,
/// so a bound this close is left to the whole level.
const LOOK_FIRST_ROOM: f64 = 1.0e-6;

/// The piece `[ea.s, eb.s]` of a level with its enclosures `pe`: what [`absorb_piece`] folds in.
fn certified_piece(
    pe: PieceEnclosures,
    (ea, eb): (&GnStation, &GnStation),
    faces_n: [&Nurbs; 2],
    ctx: &LevelCtx,
    tm_faces: bool,
) -> CertifiedPiece {
    let (fourth, series) = match (&pe.e5, &pe.mid) {
        (Some(e5), Some((mid, e4))) => fourth_of(e5, e4, eb.s - ea.s, ctx.l_jets, *mid),
        _ => (UNPROVED_FOURTH, None),
    };
    let inputs = match pe.mid {
        Some((mid, e4)) if tm_faces => Some(Box::new(PieceInputs {
            at: span_at(faces_n, ea, eb),
            mid,
            e4,
        })),
        _ => None,
    };
    CertifiedPiece {
        s: [ea.s, eb.s],
        fourth,
        series: if ctx.rows_vary {
            series.map(Box::new)
        } else {
            None
        },
        tight: None,
        inputs,
    }
}

/// The middle of the piece that keeps a level over its target. Where the level's floor is over
/// it ([`piece_floor`]), that is the piece with the largest floor: the pieces before it may be
/// pending still, but nothing they take is what stops the level, and the interval terms of a
/// piece not tightened say more of its enclosure's width than of its derivatives. Else it is the
/// piece that is not proved, or, where all are, the one with the largest bound of its own
/// ([`jets_uv_bound`], and the arc's rows as [`close_level`] takes them). A guess of where the
/// next level fails, which decides nothing but where it is looked at first ([`level_over_at`]).
fn worst_middle(acc: &LevelAcc, pieces: &[CertifiedPiece], ctx: &LevelCtx) -> Option<f64> {
    let k4 = ctx.h * ctx.h * ctx.h * ctx.h / 384.0;
    let floor_over = jets_uv_bound(ctx, &acc.m4_floor, &acc.uv4_floor) > ctx.target;
    let worst = if floor_over || acc.proved {
        let mut most: Option<(f64, &CertifiedPiece)> = None;
        for (p, held) in pieces.iter().zip(&acc.pieces) {
            let size = if floor_over {
                let (m4, uv4) = floor_of(p, ctx.l_jets);
                jets_uv_bound(ctx, &m4, &uv4)
            } else {
                let (m4, uv4, ..) = p.tight.as_deref().map_or(&p.fourth, |t| &t.fourth);
                let mut size = jets_uv_bound(ctx, m4, uv4);
                if let Some(arc) = &held.arc {
                    for ((&x, &y), &w) in arc.x.iter().zip(&arc.y).zip(&arc.w_lo) {
                        size = cmax(size, k4 * (x + y * arc.r) / (w - k4 * y));
                    }
                }
                size
            };
            if most.is_none_or(|(m, _)| size > m) {
                most = Some((size, p));
            }
        }
        most.map(|(_, p)| p)
    } else {
        // the pieces are folded in until one is not proved
        let pending = acc.pieces.iter().position(|held| held.pending);
        pending
            .and_then(|i| pieces.get(i))
            .or_else(|| pieces.last())
    };
    worst.map(|p| 0.5 * (p.s[0] + p.s[1]))
}

/// What [`level_over_at`] says of a level from two of its pieces.
enum Look {
    /// Nothing: the level is taken whole.
    Open,
    /// It does not certify the span. With a guess of where the next one fails.
    Over(f64),
    /// No level certifies the span.
    Never,
}

/// Whether level `level` of a span is over its target already on the two pieces about `at`, where
/// the level before it failed (not the fork's, solidcraft#38239).
///
/// A level's bound is taken from its pieces' largest terms (and least weights), and it is proved
/// only where every piece is, so its bound on two of them is never over its bound on all, and two
/// of which one is not proved leave it unproved. The two are enclosed as the whole level encloses
/// them and closed as it is ([`close_level`]), so a level ruled out here is one the whole of it
/// would not have certified either, without its other `2^level - 2` pieces. Where an evaluation
/// fails, the whole level says what comes of it.
///
/// # Errors
///
/// A cancel.
#[allow(clippy::too_many_arguments)]
fn level_over_at(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    r: [f64; 2],
    side: [f64; 2],
    law: Option<&GnLaw<'_>>,
    extra: usize,
    end_at: &dyn Fn(f64) -> Result<Option<GnStation>>,
    level: u32,
    at: f64,
    sc: &SpanCtx<'_, '_, '_>,
    lb: &mut f64,
) -> Result<Look> {
    let ctx = sc.level;
    let pieces = 1_usize << level;
    let pairs = pieces / 2;
    let along = (at - sc.a.s) / ctx.h * pairs as f64;
    if along.is_nan() || along < 0.0 || pairs == 0 {
        return Ok(Look::Open);
    }
    let first = 2 * (along as usize).min(pairs - 1);
    let mut ends = Vec::new();
    for i in first..=first + 2 {
        k.check_cancelled(OP_CERTIFY_SPAN)?;
        let end = if i == 0 {
            Ok(Some(*sc.a))
        } else if i == pieces {
            Ok(Some(*sc.b))
        } else {
            end_at(i as f64 / pieces as f64)
        };
        match end {
            Ok(Some(st)) => ends.push(st),
            // the whole level needs this station too
            Ok(None) => return Ok(Look::Over(at)),
            Err(e) if e.is_cancelled() || e.is_out_of_fuel() => return Err(e),
            Err(_) => return Ok(Look::Open),
        }
    }
    let mut acc = LevelAcc::new(sc.bar.w.len());
    let mut own = Vec::new();
    for (ea, eb) in ends.iter().zip(ends.iter().skip(1)) {
        if !acc.proved {
            break;
        }
        k.check_cancelled(OP_CERTIFY_SPAN)?;
        let always = sc.feet.on && gate(&acc, ctx, *lb) <= ctx.target;
        let pe = match piece_enclosures(
            k, faces_n, leader_n, faces, center, ea, eb, r, side, ctx.l_jets, law, extra, None,
            always,
        ) {
            Ok(pe) => pe,
            Err(e) if e.is_cancelled() || e.is_out_of_fuel() => return Err(e),
            Err(_) => return Ok(Look::Open),
        };
        let mut piece = certified_piece(pe, (ea, eb), faces_n, ctx, sc.feet.on);
        absorb_piece(k, &mut acc, &mut piece, true, sc, None, lb);
        own.push(piece);
    }
    if acc.proved && acc.lazy.pending {
        resolve_pending(k, &mut acc, &mut own, sc, None, *lb)?;
    }
    if acc.proved {
        let (mut bound, mut last) = (f64::INFINITY, f64::INFINITY);
        let (flow, _) = close_level(k, &mut acc, &mut own, sc, &mut bound, &mut last, None, *lb)?;
        if bound <= ctx.target * (1.0 + LOOK_FIRST_ROOM) {
            return Ok(Look::Open);
        }
        // its least values are over the target, as at the end of a whole level
        if matches!(flow, Flow::Stop) {
            return Ok(Look::Never);
        }
    }
    Ok(Look::Over(worst_middle(&acc, &own, ctx).unwrap_or(at)))
}

/// [`gn_certify_span`] taking from and giving to its neighbours ([`SpanReuse`]), not the
/// fork's. `reuse.inherit`: the span is a half of one the caller halved, and that span's
/// finest proved level ([`CertifiedLevel`]) has pieces that meet this span and cover it.
/// Their bounds hold over every point of them, so over this span; they are its level one
/// coarser than theirs was (the span is half as long), taken without an enclosure, and the
/// levels go on from the next one as [`gn_certify_span`]'s do. The pieces' row terms are
/// taken again about this span's first station. Otherwise the levels start at
/// `reuse.start` (the caller's guess from the span before; a level not tried bounds
/// nothing, so the bound returned holds as [`gn_certify_span`]'s). A level's end stations
/// that the level before solved (every other one, at the same parameter from the same
/// seed) are taken from it.
///
/// # Errors
///
/// As [`gn_certify_span`].
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn gn_certify_span_reusing(
    k: &Kernel,
    faces_n: [&Nurbs; 2],
    leader_n: &NurbsCurve,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    a: &GnStation,
    b: &GnStation,
    r: [f64; 2],
    side: [f64; 2],
    n: usize,
    target: f64,
    mut vary: Option<&mut GnVarying>,
    law: Option<&GnLaw<'_>>,
    mut defs: Option<&mut GnDefs<'_>>,
    reuse: &mut SpanReuse<'_>,
) -> Result<f64> {
    crate::profile::profile_scope!(k, "blend::certificate::gn_certify_span");
    // the series' orders are checked once (the fork leaves them to its callers)
    Trunc::new(4 + TAYLOR, n)?;
    let mut bound_out = f64::INFINITY;
    let h = b.s - a.s;
    let mut last = f64::INFINITY;
    // the varying thumbweight's fixed one wb and point O: the first station's
    let mut bar = GnSectionFormT::<Ivl> {
        w: Vec::new(),
        g: [Vec::new(), Vec::new()],
    };
    let mut o = [0.0_f64; 3];
    // the ball's circle (n = 1, cc08236): its arc's rows all vary along s, about the first
    // station's centre
    let arc = n == 1;
    let rows_vary = vary.is_some() || arc;
    let l_jets = if arc { 0 } else { n }; // the jets graded on their own: the arc's rails only
    if let Some(v) = vary.as_deref() {
        if !(a.w.is_finite() && b.w.is_finite()) {
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionNotProved(SectionProof::BoundFinite),
            ));
        }
        bar = gn_form_normalized(v.n, Ivl::from(a.w));
        for (q, oq) in o.iter_mut().enumerate() {
            *oq = a.f[0].a.get(q).map_or(f64::NAN, |c| c.at(0, 0));
        }
    }
    if arc {
        bar.w = vec![Ivl::from(0.0); 3];
        for (q, oq) in o.iter_mut().enumerate() {
            *oq = a.v.a.get(q).map_or(f64::NAN, |c| c.at(0, 0));
        }
    }
    let touch = matches!(law, Some(GnLaw::Curve { .. }));
    let ctx = LevelCtx {
        h,
        l_jets,
        arc,
        rows_vary,
        touch,
        target,
        halving: if reuse.to_target {
            Halving::Ignored
        } else {
            Halving::Steers
        },
    };
    // the touch circle of a varying ball takes the centre's s-derivative: one order more
    let extra = usize::from(arc && touch);
    // the feet's Taylor models (#14405), on a blend by its definition from its partials'
    // Taylor expansion (`definition_partials_tm`); not where the thumbweight varies, whose
    // rows' interval terms, not the feet's, keep its levels over the target (the tilted
    // pipe's round of wr698_gn_round_is_its_definition took 2.7 times as long with them)
    let tm_faces = vary.is_none();
    let feet = FeetCtx {
        k,
        faces_n,
        leader_n,
        r,
        side,
        n: l_jets,
        order: 4 + TAYLOR + extra,
        law,
        rows_vary,
        on: tm_faces,
        defs: defs
            .as_deref()
            .filter(|d| d.faces.iter().any(Option::is_some))
            .map(|d| core::cell::RefCell::new(d.clone())),
    };
    let sc = SpanCtx {
        a,
        b,
        bar: &bar,
        o,
        level: &ctx,
        feet: &feet,
    };
    // a lower bound on every level's certified bound, from the pieces' middles so far: the
    // feet's Taylor models are taken only while it is at most the target (#14405)
    let mut lb = 0.0_f64;
    // a halved span's pieces over this half: its level one coarser than theirs
    let finest = match reuse.finest {
        Some(f) => f.min(SPAN_MAX_LEVEL),
        None => SPAN_MAX_LEVEL.saturating_add(reuse.deeper),
    };
    let mut start = reuse.start.min(finest).min(SPAN_MAX_LEVEL);
    // to a target, a level is looked at first where the one before it failed
    // ([`level_over_at`]); not where the thumbweight varies, whose range is met over every level
    // proved, nor on a blend by its definition, whose faces keep what the levels solve
    let look_first = reuse.to_target && vary.is_none() && defs.is_none();
    let mut worst = reuse.resume.and_then(|at| at.worst);
    reuse.ran_out = None;
    reuse.ruled_out = 0;
    if let Some(at) = reuse.resume {
        bound_out = at.bound;
        lb = at.least;
        start = SPAN_MAX_LEVEL.saturating_add(1);
    }
    let inherit = reuse.inherit;
    // (`SpanReuse::reads_start` makes the same test: the section build takes a span worked
    // out ahead from another start where this one does not read it)
    if let Some(pieces) = inherit.and_then(|l| covering(l, a.s, b.s)) {
        start = inherit.map_or(1, |l| l.level.max(1));
        let mut acc = LevelAcc::new(bar.w.len());
        let mut own_pieces: Vec<CertifiedPiece> = pieces.into_iter().cloned().collect();
        for p in &mut own_pieces {
            // a piece's least terms are at its middle: only a piece inside the span steers
            let steer = p.s[0] >= a.s && p.s[1] <= b.s;
            absorb_piece(k, &mut acc, p, steer, &sc, vary.as_deref_mut(), &mut lb);
            if !acc.proved {
                break;
            }
        }
        if acc.proved && acc.lazy.pending {
            resolve_pending(k, &mut acc, &mut own_pieces, &sc, vary.as_deref_mut(), lb)?;
        }
        if acc.proved {
            let mut own = CertifiedLevel {
                level: start - 1,
                pieces: own_pieces,
            };
            let (flow, certified) = close_level(
                k,
                &mut acc,
                &mut own.pieces,
                &sc,
                &mut bound_out,
                &mut last,
                vary.as_deref_mut(),
                lb,
            )?;
            if certified {
                reuse.first = reuse.first.or(Some(own.level));
                reuse.kept = Some(own);
            }
            if matches!(flow, Flow::Stop) {
                return Ok(bound_out);
            }
        }
    }
    // no level certifies a span whose least values are over the target: a caller that only
    // halves it is answered at once
    let stop_over = reuse.over_is_halved;
    if stop_over && lb > target {
        return Ok(bound_out);
    }
    // the station a level's piece ends at, `t` of the way along the span: `None` where it is not
    // solved
    let end_at = |t: f64| -> Result<Option<GnStation>> {
        let s = a.s + t * h;
        let mut seed = [0.0_f64; 4];
        for (c, sc) in seed.iter_mut().enumerate() {
            let ac = a.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
            let bc = b.x.get(c).map_or(f64::NAN, |x| x.at(0, 0));
            *sc = (1.0 - t) * ac + t * bc;
        }
        let sm = center.evaluate_point(s)?;
        let point = Trunc::new(0, 0)?;
        let tol = 1.0e-9 * smax(1.0, sm.length());
        let end_r = law_series(law, s, 0, false)?;
        match gn_solve_station_with(
            k,
            faces,
            center,
            s,
            seed,
            r,
            side,
            point,
            tol,
            StationOptions {
                law: end_r.as_ref(),
                rule: law.and_then(GnLaw::rule),
                ..StationOptions::default()
            },
        )
        .0
        {
            Ok((st, _)) => Ok(Some(st)),
            // a cancel (#2136) is not an unsolved piece: it ends the operation
            Err(e @ (SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })) => Err(e),
            Err(_) => Ok(None),
        }
    };
    // whether a finer level could still certify the span once the levels end
    let mut open = true;
    // the last level whose end stations were all solved, and those stations
    let mut solved_ends: Option<(u32, Vec<GnStation>)> = None;
    for level in start..=finest {
        k.check_cancelled(OP_CERTIFY_SPAN)?;
        if level > SPAN_MAX_LEVEL && lb > target {
            open = false;
            break;
        }
        if let Some(at) = worst.filter(|_| look_first && level >= LOOK_FIRST_FROM) {
            let look = level_over_at(
                k, faces_n, leader_n, faces, center, r, side, law, extra, &end_at, level, at, &sc,
                &mut lb,
            )?;
            match look {
                Look::Open => {}
                Look::Over(at) => {
                    reuse.ruled_out += 1;
                    worst = Some(at);
                    continue;
                }
                Look::Never => {
                    open = false;
                    break;
                }
            }
        }
        let pieces = 1_usize << level;
        let coarser = match &solved_ends {
            Some((l, e)) if l + 1 == level => Some(e),
            _ => None,
        };
        // the pieces' end stations
        let mut ends = Vec::new();
        ends.push(*a);
        let mut solved = true;
        let mut i = 1;
        while i < pieces && solved {
            k.check_cancelled(OP_CERTIFY_SPAN)?;
            // every other end is the coarser level's, at the same s from the same seed
            let known = coarser.filter(|_| i % 2 == 0).and_then(|e| e.get(i / 2));
            if let Some(st) = known {
                ends.push(*st);
                i += 1;
                continue;
            }
            let t = i as f64 / pieces as f64;
            if let Some(st) = gn_try!(end_at(t), bound_out) {
                ends.push(st);
            } else {
                solved = false;
                worst = Some(a.s + t * h);
            }
            i += 1;
        }
        if !solved {
            continue;
        }
        ends.push(*b);
        solved_ends = Some((level, ends.clone()));
        let mut acc = LevelAcc::new(bar.w.len());
        let mut level_pieces = Vec::new();
        // (the pieces' enclosures worked out ahead, beside each other, a batch at a time:
        // only without definitions to enclose, whose faces keep what they solved)
        let ahead_piece = |wk: &Kernel, i: usize| {
            let (Some(ea), Some(eb)) = (ends.get(i), ends.get(i + 1)) else {
                return Err(SolidError::invalid_input(
                    OP_CERTIFY_SPAN,
                    "a piece past the level's ends",
                ));
            };
            piece_ahead(
                wk, faces_n, leader_n, faces, center, ea, eb, r, side, l_jets, law, extra,
            )
        };
        let mut ahead = PiecesAhead::new(k, pieces, defs.is_none(), &ahead_piece);
        for (i, (ea, eb)) in ends.iter().zip(ends.iter().skip(1)).enumerate() {
            if !acc.proved {
                break;
            }
            k.check_cancelled(OP_CERTIFY_SPAN)?;
            reuse.pieces += 1;
            // the piece's enclosures ([`gn_fourth_over_series`]'s); the middle's also where
            // the piece's is not proved, for its feet's Taylor models (#14405)
            let always = tm_faces && gate(&acc, &ctx, lb) <= target;
            let pe = match ahead.take(i) {
                Some(Ok(AheadPiece::Both(pe))) => Ok(*pe),
                Some(Ok(AheadPiece::Unproved)) => piece_middle(
                    k, faces_n, leader_n, faces, center, ea, eb, r, side, l_jets, law, extra, None,
                    always, None,
                ),
                Some(Err(e)) => Err(e),
                None => piece_enclosures(
                    k,
                    faces_n,
                    leader_n,
                    faces,
                    center,
                    ea,
                    eb,
                    r,
                    side,
                    l_jets,
                    law,
                    extra,
                    defs.as_deref_mut(),
                    always,
                ),
            };
            let pe = gn_try!(pe, bound_out);
            let mut piece = certified_piece(pe, (ea, eb), faces_n, &ctx, tm_faces);
            absorb_piece(
                k,
                &mut acc,
                &mut piece,
                true,
                &sc,
                vary.as_deref_mut(),
                &mut lb,
            );
            level_pieces.push(piece);
            if stop_over && lb > target {
                return Ok(bound_out);
            }
        }
        if acc.proved && acc.lazy.pending {
            resolve_pending(k, &mut acc, &mut level_pieces, &sc, vary.as_deref_mut(), lb)?;
        }
        if !acc.proved {
            if look_first {
                worst = worst_middle(&acc, &level_pieces, &ctx);
            }
            continue;
        }
        let mut own = CertifiedLevel {
            level,
            pieces: level_pieces,
        };
        let (flow, certified) = close_level(
            k,
            &mut acc,
            &mut own.pieces,
            &sc,
            &mut bound_out,
            &mut last,
            vary.as_deref_mut(),
            lb,
        )?;
        if look_first {
            worst = worst_middle(&acc, &own.pieces, &ctx);
        }
        if certified {
            reuse.first = reuse.first.or(Some(own.level));
            reuse.kept = Some(own);
        }
        if matches!(flow, Flow::Stop) {
            open = false;
            break;
        }
    }
    if open && lb <= target {
        reuse.ran_out = Some(SpanRanOut {
            bound: bound_out,
            least: lb,
            worst,
        });
    }
    Ok(bound_out)
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
#[path = "certificate_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
