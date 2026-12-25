//! A certified bound of how far apart two B-spline surfaces are at the same parameters.
//!
//! Upstream: none (not upstream; solidcore-native).
//!
//! | Rust                   | Upstream |
//! |------------------------|----------|
//! | [`certified_distance`] | none     |
//! | [`certified_distance_in`] | none  |
//! | [`patch_points`]       | none     |
//! | [`certified_rational_distance`] | none |
//! | [`certified_rational_distance_in`] | none |
//! | [`RATIONAL_DEPTH`]     | none     |
//! | [`RATIONAL_SPLITS`]    | none     |
//!
//! The surface form of [`crate::nurbs::crv_deviation::certified_distance`]. Both surfaces are
//! moved into their own frame (minus the first's corner control point), cut into Bézier
//! patches over the union of their breakpoints in u and in v ([`insert_knots`],
//! [`decompose_to_bez`]) and each patch raised to the higher degrees ([`elevate_degree`], on a
//! patch with no interior knot only the Bézier elevation). On a common patch the difference of
//! two patches of one degree is the patch of the differences of their control points, which
//! lies in their convex hull (Farouki and Rajan 1987; Piegl and Tiller, *The NURBS Book*, 2nd
//! ed., §5.6): at no parameter of the patch are the surfaces farther apart than the largest
//! difference.
//!
//! Rounding (docs/definitions-and-certificates.md §4.4), as for curves: each knot insertion
//! forms each new control point as one convex combination (`γ_12 M` per coordinate, `M` the
//! nets' largest coordinate in their frame), a point carrying at most the insertions of both
//! directions, `I` in all: `γ_(12 (I + 1))` of twice `M`; the elevations `γ_(8 (q_u + q_v))`
//! of `M`; the move into the frame `γ_2` of `M`; each difference's length a scaled norm
//! rounded up by `γ_8`; a coordinate error `e` moves a point by at most `2 e`.
//!
//! The patches are made all at once, so their size is known from the knots before any is made
//! ([`patch_points`]): a caller that takes surfaces it did not make bounds it first. Under a
//! kernel ([`certified_distance_in`]) the work polls the kernel's cancel token before each stage
//! of cutting a surface into patches and at each row of patches.
//!
//! [`certified_rational_distance`] bounds a rational surface `S = A / W` (`A` its homogeneous
//! points, `W` its weights, all positive) against a non-rational one `P`, such as its refit. Both
//! are moved into `S`'s frame (minus `c`, `S`'s first Euclidean control point: `A' = A - c W`,
//! `Q = P - c`) and cut into Bézier patches over the union of their breakpoints as above, `S` on
//! its homogeneous points (the weight a fourth coordinate). On a common patch
//! `S - P = (A' - W Q) / W = N / W_e`, `N = A' - W Q` of degrees `(p_S + p_P, q_S + q_P)` and
//! `W_e` the weights raised to them (products and raising on the Bernstein algebra,
//! [`Bounded`]). Where every coefficient of `W_e` is positive, `N / W_e` is a convex combination
//! of the Euclidean points `N_ij / W_ij` (coefficients `B_ij W_ij / Σ B W`; The NURBS Book, 2nd
//! ed., §4.2), so the surfaces are nowhere on the patch farther apart than the longest of them.
//! Writing `P` with `S`'s own weights is what makes this tight: the weights of the two sides are
//! the same polynomial, so no term in their difference appears (as it would for
//! [`crate::nurbs::crv_deviation::certified_rational_distance_by_span`]'s two rational curves,
//! whose weights here would differ by order one). The hull of a patch converges on the surfaces'
//! distance as the patch shrinks (Farouki and Rajan 1987): a patch whose bound is above the
//! caller's `want` is quartered (de Casteljau, [`Bounded::quarter`]), at most
//! [`RATIONAL_DEPTH`] times and [`RATIONAL_SPLITS`] times a call, and the bound is the largest
//! of the pieces' (never more than the whole patch's). Each piece is a bound of its own; the
//! caps keep the work bounded, not the bound sound.
//!
//! Its rounding: each moved homogeneous coordinate `x - c_x w` is one fused multiply-add and
//! each moved coordinate of `P` one subtraction, each rounded once: `γ_1` of the moved net's
//! largest coordinate, its size in its own frame (not where it is), carried unchanged through
//! the cutting's convex combinations, and the least normal number (`f64::MIN_POSITIVE`) for the
//! absolute error of rounding in the subnormal range; the cutting
//! adds its `γ_(12 (I + 1))` of twice each net's size (the moved net's largest coordinate or
//! weight); the products, raising, differences and quarters carry their errors as [`Bounded`]
//! counts them (`product_rounding`, docs/definitions-and-certificates.md §4.4). A point's
//! length is [`norm_up`], each coordinate's error `e_N` moving it by at most `2 e_N`, and a weight
//! is taken at its least, `W_ij - e_W`, which must be positive (or the piece is quartered, and a
//! piece that cannot be is refused): `(|N_ij| + 2 e_N) / (W_ij - e_W)`, the sum, subtraction
//! and quotient rounded up by `γ_4`.
//!
//! Deviations: none (no upstream counterpart). Non-rational 3D surfaces only (but the first of
//! [`certified_rational_distance`], rational with positive weights), of degrees 1 to
//! [`MAX_DEGREE`], their knot vectors clamped on one domain.

use crate::error::query::QueryFailure;
use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::nurbs::crv_deviation::norm_up;
use crate::nurbs::knots::MAX_DEGREE;
use crate::nurbs::math::{gamma, CPoint, NOW, NOZ};
use crate::nurbs::srf_basic::{Direction, Surface};
use crate::nurbs::srf_tool::p1::{decompose_to_bez, insert_knots};
use crate::nurbs::srf_tool::p2::elevate_degree;
use crate::offset::construction::bernstein::{Bernstein2, Binomials, Bounded};

const OP: &str = "nurbs::srf_deviation::certified_distance";
const OP_RATIONAL: &str = "nurbs::srf_deviation::certified_rational_distance";

/// The most times [`certified_rational_distance`] quarters a patch: each piece a sixteenth of
/// the patch's width each way at the deepest.
pub const RATIONAL_DEPTH: usize = 4;

/// The most quarterings one [`certified_rational_distance`] call makes, its patches together:
/// past it, every piece is bounded as it is.
pub const RATIONAL_SPLITS: usize = 4096;

/// A bound `d` with `|a(u, v) - b(u, v)| <= d` at every parameter of the surfaces' common
/// domain, every rounding of computing it included: the largest distance between the control
/// points of their Bézier patches raised to one pair of degrees over common patches (module
/// docs). A surface and itself, with knots inserted or degrees raised, are within rounding.
///
/// # Errors
///
/// `InvalidInput` for a rational or 2D surface, a number not finite, a degree outside
/// `1..=MAX_DEGREE` or knots that do not fit the net, knots not clamped, or two surfaces on
/// different domains; [`QueryFailure::BoundOverflows`] when the bound overflows the floating
/// range; those of the refinement, the extraction and the elevation.
pub fn certified_distance(a: &Surface, b: &Surface) -> Result<f64> {
    distance(a, b, &|| Ok(()))
}

/// [`certified_distance`] under `k`: the same bound, the work polling `k`'s cancel token at each
/// row of patches.
///
/// # Errors
/// As [`certified_distance`]; `Cancelled` when `k` is cancelled.
pub fn certified_distance_in(k: &Kernel, a: &Surface, b: &Surface) -> Result<f64> {
    distance(a, b, &|| k.check_cancelled(OP))
}

/// The control points of the Bézier patches [`certified_distance`] cuts one surface into, for
/// two surfaces whose knot vectors are `u` and `v` (each the pair's, on one domain) at the
/// higher of their degrees `(q_u, q_v)`: the patches over the union of the pair's breakpoints,
/// `(q_u + 1) (q_v + 1)` points each. Both surfaces are cut, so the bound holds twice that, and
/// as many again while raising. `None` past `usize`.
#[must_use]
pub fn patch_points(u: [&[f64]; 2], v: [&[f64]; 2], (qu, qv): (usize, usize)) -> Option<usize> {
    let patches = |[a, b]: [&[f64]; 2]| -> Option<usize> {
        let (&lo, &hi) = (a.first()?, a.last()?);
        let mut inner: Vec<f64> = a
            .iter()
            .chain(b)
            .copied()
            .filter(|&x| x > lo && x < hi)
            .collect();
        inner.sort_by(f64::total_cmp);
        inner.dedup();
        inner.len().checked_add(1)
    };
    patches(u)?
        .checked_mul(qu.checked_add(1)?)?
        .checked_mul(patches(v)?)?
        .checked_mul(qv.checked_add(1)?)
}

/// [`certified_distance`], `poll` run at each row of patches.
fn distance(a: &Surface, b: &Surface, poll: &dyn Fn() -> Result<()>) -> Result<f64> {
    check(a)?;
    check(b)?;
    let ends = |k: &[f64]| (k.first().copied(), k.last().copied());
    if ends(a.u_knots()) != ends(b.u_knots()) || ends(a.v_knots()) != ends(b.v_knots()) {
        return Err(SolidError::invalid_input(
            OP,
            "the surfaces are not on one domain",
        ));
    }
    // In the surfaces' own frame, so the rounding counted follows their size.
    let c0 = a.cpt(0, 0)?;
    let local = |s: &Surface| -> Result<Surface> {
        let net = s
            .rows()
            .map(|row| {
                row.iter()
                    .map(|p| CPoint::new(p.x - c0.x, p.y - c0.y, p.z - c0.z, NOW))
                    .collect()
            })
            .collect();
        Surface::new(
            net,
            s.p(),
            s.q(),
            s.u_knots().to_vec(),
            s.v_knots().to_vec(),
        )
    };
    let (a_local, b_local) = (local(a)?, local(b)?);
    let (a, b) = (&a_local, &b_local);
    let degrees = (a.p().max(b.p()), a.q().max(b.q()));
    let size = largest_coordinate(a).max(largest_coordinate(b));
    let moved = gamma(2) * size;
    let (pa, ea) = patches(a, b, degrees, size, poll)?;
    let (pb, eb) = patches(b, a, degrees, size, poll)?;
    let mismatch = || {
        SolidError::query(
            OP,
            QueryFailure::Defect {
                why: "both surfaces are cut into Bézier patches at the union of their knots and raised to the same degrees, so their patches pair up span by span with nets of one size",
            },
        )
    };
    if pa.len() != pb.len() {
        return Err(mismatch());
    }
    let mut largest = 0.0_f64;
    for (ra, rb) in pa.iter().zip(&pb) {
        poll()?;
        if ra.len() != rb.len() {
            return Err(mismatch());
        }
        for (x, y) in ra.iter().zip(rb) {
            if ends(x.u_knots()) != ends(y.u_knots())
                || ends(x.v_knots()) != ends(y.v_knots())
                || x.degrees() != y.degrees()
            {
                return Err(mismatch());
            }
            for (row_x, row_y) in x.rows().zip(y.rows()) {
                if row_x.len() != row_y.len() {
                    return Err(mismatch());
                }
                for (p, r) in row_x.iter().zip(row_y) {
                    let d = norm_up(p.x - r.x, p.y - r.y, p.z - r.z)
                        .ok_or_else(|| SolidError::query(OP, QueryFailure::BoundOverflows))?;
                    largest = largest.max(d);
                }
            }
        }
    }
    let bound = (largest + 2.0 * (ea + eb + 2.0 * moved)) * (1.0 + gamma(2));
    if !bound.is_finite() {
        return Err(SolidError::query(OP, QueryFailure::BoundOverflows));
    }
    Ok(bound)
}

/// A bound `d` with `|r(u, v) - p(u, v)| <= d` at every parameter of the surfaces' common domain,
/// `r` rational and `p` not, every rounding of computing it included: the longest Euclidean point
/// `N_ij / W_ij` of `(r - p)` written over `r`'s weights on each common Bézier patch (module
/// docs). A patch whose bound is above `want` is quartered, at most [`RATIONAL_DEPTH`] times and
/// [`RATIONAL_SPLITS`] times a call: `want` is the bound a caller needs (its tolerance), and the
/// bound returned is the one reached; `f64::INFINITY` quarters nothing.
///
/// # Errors
///
/// `InvalidInput` for an `r` that is not rational, has a weight that is not positive or not
/// finite, or is 2D, a `p` that is rational or 2D, a number not finite, a degree outside
/// `1..=MAX_DEGREE` or knots that do not fit the net, knots not clamped, two surfaces on
/// different domains, or a `want` negative or not a number; [`QueryFailure::BoundOverflows`]
/// when the bound overflows the floating range or a piece's weights cannot be proved positive
/// past its rounding; those of the refinement and the extraction.
pub fn certified_rational_distance(r: &Surface, p: &Surface, want: f64) -> Result<f64> {
    rational_distance(r, p, want, &|| Ok(()))
}

/// [`certified_rational_distance`] under `k`: the same bound, the work polling `k`'s cancel
/// token before each stage of cutting a surface into patches, at each patch and before each
/// quartering.
///
/// # Errors
/// As [`certified_rational_distance`]; `Cancelled` when `k` is cancelled.
pub fn certified_rational_distance_in(
    k: &Kernel,
    r: &Surface,
    p: &Surface,
    want: f64,
) -> Result<f64> {
    rational_distance(r, p, want, &|| k.check_cancelled(OP_RATIONAL))
}

/// [`certified_rational_distance`], `poll` run before each stage of the cutting, at each patch
/// and before each quartering.
fn rational_distance(
    r: &Surface,
    p: &Surface,
    want: f64,
    poll: &dyn Fn() -> Result<()>,
) -> Result<f64> {
    const OP: &str = OP_RATIONAL;
    if want.is_nan() || want < 0.0 {
        return Err(SolidError::invalid_input(
            OP,
            "a want negative or not a number",
        ));
    }
    check_as(r, OP, true)?;
    check_as(p, OP, false)?;
    let ends = |k: &[f64]| (k.first().copied(), k.last().copied());
    if ends(r.u_knots()) != ends(p.u_knots()) || ends(r.v_knots()) != ends(p.v_knots()) {
        return Err(SolidError::invalid_input(
            OP,
            "the surfaces are not on one domain",
        ));
    }
    let overflow = || SolidError::query(OP, QueryFailure::BoundOverflows);
    // `r`'s first Euclidean point: any point serves, so its own rounding counts nothing
    let c0 = r.cpt(0, 0)?;
    let c = [c0.x / c0.w, c0.y / c0.w, c0.z / c0.w];
    if !c.iter().all(|x| x.is_finite()) {
        return Err(overflow());
    }
    let [cx, cy, cz] = c;
    // `A - c W` with `r`'s weights, each coordinate `x - c_x w` one fused multiply-add: rounded
    // once, so within `γ_1` of itself, the moved size, wherever the surfaces are
    let moved_r: Vec<Vec<CPoint>> = r
        .rows()
        .map(|row| {
            row.iter()
                .map(|q| {
                    CPoint::new(
                        (-cx).mul_add(q.w, q.x),
                        (-cy).mul_add(q.w, q.y),
                        (-cz).mul_add(q.w, q.z),
                        q.w,
                    )
                })
                .collect()
        })
        .collect();
    // `P - c`, each coordinate one subtraction: within `γ_1` of itself
    let moved_p: Vec<Vec<CPoint>> = p
        .rows()
        .map(|row| {
            row.iter()
                .map(|q| CPoint::new(q.x - cx, q.y - cy, q.z - cz, NOW))
                .collect()
        })
        .collect();
    let rm = Surface::new(
        moved_r,
        r.p(),
        r.q(),
        r.u_knots().to_vec(),
        r.v_knots().to_vec(),
    )?;
    let pm = Surface::new(
        moved_p,
        p.p(),
        p.q(),
        p.u_knots().to_vec(),
        p.v_knots().to_vec(),
    )?;
    let reach = largest_coordinate(&rm);
    let span = largest_coordinate(&pm);
    if !(reach.is_finite() && span.is_finite()) {
        return Err(overflow());
    }
    let largest_weight = rm.rows().flatten().fold(0.0_f64, |m, q| m.max(q.w));
    let r_size = reach.max(largest_weight);
    let (r_patches, r_cut) = cut(&rm, [p.u_knots(), p.v_knots()], rm.degrees(), r_size, poll)?;
    let (p_patches, p_cut) = cut(&pm, [r.u_knots(), r.v_knots()], pm.degrees(), span, poll)?;
    // each rounding also errs by up to half the least subnormal absolutely, which the relative
    // terms miss for a net in the subnormal range: far fewer than 2^52 roundings reach a
    // coordinate, so the least normal number covers them all
    let e_a = gamma(1) * reach + r_cut + f64::MIN_POSITIVE;
    let e_w = r_cut + f64::MIN_POSITIVE;
    let e_q = gamma(1) * span + p_cut + f64::MIN_POSITIVE;
    let mismatch = || {
        SolidError::query(
            OP,
            QueryFailure::Defect {
                why: "both surfaces are cut into Bézier patches at the union of their knots, so their patches pair up span by span",
            },
        )
    };
    if r_patches.len() != p_patches.len() {
        return Err(mismatch());
    }
    let bi = Binomials::new();
    let (pu, pv) = p.degrees();
    let ones = Bernstein2::new(pu, pv, vec![1.0; (pu + 1) * (pv + 1)])?;
    let mut splits = RATIONAL_SPLITS;
    let mut largest = 0.0_f64;
    for (ra, pa) in r_patches.iter().zip(&p_patches) {
        if ra.len() != pa.len() {
            return Err(mismatch());
        }
        for (x, y) in ra.iter().zip(pa) {
            poll()?;
            if ends(x.u_knots()) != ends(y.u_knots()) || ends(x.v_knots()) != ends(y.v_knots()) {
                return Err(mismatch());
            }
            let coords = |s: &Surface, at: fn(&CPoint) -> f64| -> Result<Bernstein2> {
                let (du, dv) = s.degrees();
                Bernstein2::new(du, dv, s.rows().flatten().map(at).collect())
            };
            let w = Bounded {
                f: coords(x, |q| q.w)?,
                err: e_w,
            };
            let a_part = |at: fn(&CPoint) -> f64| -> Result<Bounded> {
                Ok(Bounded {
                    f: coords(x, at)?,
                    err: e_a,
                })
            };
            let q_part = |at: fn(&CPoint) -> f64| -> Result<Bounded> {
                Ok(Bounded {
                    f: coords(y, at)?,
                    err: e_q,
                })
            };
            let n = [
                a_part(|q| q.x)?.sub(&q_part(|q| q.x)?.mul(&w, &bi)?, &bi)?,
                a_part(|q| q.y)?.sub(&q_part(|q| q.y)?.mul(&w, &bi)?, &bi)?,
                a_part(|q| q.z)?.sub(&q_part(|q| q.z)?.mul(&w, &bi)?, &bi)?,
            ];
            let we = w.mul(&Bounded::exact(ones.clone()), &bi)?;
            largest = largest.max(piece_bound(&n, &we, want, 0, &mut splits, poll)?);
        }
    }
    if !largest.is_finite() {
        return Err(overflow());
    }
    Ok(largest)
}

/// The bound of one piece of a common patch ([`certified_rational_distance`]): the longest
/// Euclidean point of `n` over `w` (one degree), its rounding counted, or, where that is above
/// `want` (or the weights are not proved positive) and the caps allow, the smaller of it and the
/// largest of its quarters' bounds, each found the same way; `poll` run before each quartering.
/// Where the piece has a bound of its own and a quarter has none (its weights not proved positive
/// past the quartering's rounding, or a bound past the floating range), the piece's own stands: a
/// quartering never loses a bound the piece had. A cancel is passed on.
fn piece_bound(
    n: &[Bounded; 3],
    w: &Bounded,
    want: f64,
    depth: usize,
    splits: &mut usize,
    poll: &dyn Fn() -> Result<()>,
) -> Result<f64> {
    let here = hull_bound(n, w)?;
    let may_split = depth < RATIONAL_DEPTH && *splits > 0;
    match here {
        Some(b) if b <= want || !may_split => return Ok(b),
        None if !may_split => {
            return Err(SolidError::query(OP_RATIONAL, QueryFailure::BoundOverflows));
        }
        _ => {}
    }
    poll()?;
    *splits = splits.saturating_sub(1);
    let mut worst = 0.0_f64;
    for (upper_u, upper_v) in [(false, false), (false, true), (true, false), (true, true)] {
        let [x, y, z] = n;
        let quarter = [
            x.quarter(upper_u, upper_v),
            y.quarter(upper_u, upper_v),
            z.quarter(upper_u, upper_v),
        ];
        let wq = w.quarter(upper_u, upper_v);
        match piece_bound(&quarter, &wq, want, depth + 1, splits, poll) {
            Ok(b) => worst = worst.max(b),
            Err(e @ (SolidError::Cancelled { .. } | SolidError::OutOfFuel { .. })) => {
                return Err(e);
            }
            Err(e) => return here.ok_or(e),
        }
    }
    // the whole and its quarters each bound the piece: the smaller holds
    Ok(here.map_or(worst, |b| b.min(worst)))
}

/// The longest Euclidean point `N_ij / W_ij` of a piece, each coordinate of `n` within its error
/// and each weight of `w` taken at its least (module docs); `None` where a weight is not proved
/// positive, so the hull is not the piece's.
fn hull_bound(n: &[Bounded; 3], w: &Bounded) -> Result<Option<f64>> {
    let [x, y, z] = n;
    // an overflowed coefficient (a product past the floating range) would pass as a weight or
    // divide a point to nothing: refused, never read
    if !(x.is_finite() && y.is_finite() && z.is_finite() && w.is_finite()) {
        return Err(SolidError::query(OP_RATIONAL, QueryFailure::BoundOverflows));
    }
    let e_n = x.err.max(y.err).max(z.err);
    let mut largest = 0.0_f64;
    let points =
        x.f.coefficients()
            .iter()
            .zip(y.f.coefficients())
            .zip(z.f.coefficients())
            .zip(w.f.coefficients());
    for (((&px, &py), &pz), &pw) in points {
        let least = pw - w.err;
        if least.is_nan() || least <= 0.0 {
            return Ok(None);
        }
        let length = norm_up(px, py, pz)
            .ok_or_else(|| SolidError::query(OP_RATIONAL, QueryFailure::BoundOverflows))?;
        largest = largest.max((length + 2.0 * e_n) / least);
    }
    let bound = largest * (1.0 + gamma(4));
    if !bound.is_finite() {
        return Err(SolidError::query(OP_RATIONAL, QueryFailure::BoundOverflows));
    }
    Ok(Some(bound))
}

/// Refuses a surface the bound does not take (see [`certified_distance`]'s errors).
fn check(s: &Surface) -> Result<()> {
    check_as(s, OP, false)
}

/// Refuses a surface a bound does not take, by that bound's `op`: a non-rational one (see
/// [`certified_distance`]'s errors), or for `rational` a rational one, every weight positive and
/// finite (the first surface of [`certified_rational_distance`]).
fn check_as(s: &Surface, op: &'static str, rational: bool) -> Result<()> {
    let (p, q) = s.degrees();
    let rows = s.n().saturating_add(1);
    let cols = s.m().saturating_add(1);
    if !((1..=MAX_DEGREE).contains(&p)
        && (1..=MAX_DEGREE).contains(&q)
        && s.u_knots().len() == rows + p + 1
        && s.v_knots().len() == cols + q + 1)
    {
        return Err(SolidError::invalid_input(
            op,
            "a degree of 0 or past the most, or knots that do not fit the net",
        ));
    }
    let points_ok = s.rows().all(|row| {
        row.iter()
            .all(|c| c.x.is_finite() && c.y.is_finite() && c.z.is_finite())
    });
    let knots_ok = s.u_knots().iter().chain(s.v_knots()).all(|k| k.is_finite());
    if !(points_ok && knots_ok) {
        return Err(SolidError::invalid_input(op, "numbers not finite"));
    }
    if rational {
        if s.rows().flatten().any(|c| c.w == NOW) {
            return Err(SolidError::invalid_input(
                op,
                "a surface that is not rational",
            ));
        }
        if !s.rows().flatten().all(|c| c.w.is_finite() && c.w > 0.0) {
            return Err(SolidError::invalid_input(
                op,
                "a weight that is not positive or not finite",
            ));
        }
    } else if s.rows().flatten().any(|c| c.w != NOW) {
        return Err(SolidError::invalid_input(op, "a rational surface"));
    }
    if s.rows().flatten().any(|c| c.z == NOZ) {
        return Err(SolidError::invalid_input(op, "a 2D surface"));
    }
    if !clamped(s.u_knots(), p) || !clamped(s.v_knots(), q) {
        return Err(SolidError::invalid_input(op, "knots not clamped"));
    }
    Ok(())
}

/// Whether the first and last `degree + 1` of `knots` are each one value.
fn clamped(knots: &[f64], degree: usize) -> bool {
    let flat =
        |run: Option<&[f64]>| run.is_some_and(|r| r.windows(2).all(|w| w.first() == w.get(1)));
    let last = knots.len().checked_sub(degree + 1);
    flat(knots.get(..=degree)) && flat(last.and_then(|s| knots.get(s..)))
}

/// The largest absolute coordinate of `s`'s control points.
fn largest_coordinate(s: &Surface) -> f64 {
    s.rows().flatten().fold(0.0_f64, |m, p| {
        m.max(p.x.abs()).max(p.y.abs()).max(p.z.abs())
    })
}

/// The interior knots of `other` that `knots` lacks, once each, in order: one pass over both
/// (each rising), so the work is the two lengths together, not their product.
fn missing(knots: &[f64], other: &[f64]) -> Vec<f64> {
    let (Some(&lo), Some(&hi)) = (knots.first(), knots.last()) else {
        return Vec::new();
    };
    let mut out: Vec<f64> = Vec::new();
    let mut own = knots.iter().peekable();
    for &u in other {
        if !(u > lo && u < hi) || out.last() == Some(&u) {
            continue;
        }
        while own.next_if(|&&k| k < u).is_some() {}
        if own.peek() != Some(&&u) {
            out.push(u);
        }
    }
    out
}

/// The Bézier patches of `s` over the union of its breakpoints and `other`'s, each raised to
/// `degrees`, and the error each of their coordinates may carry (module docs), `size` the
/// largest coordinate of both nets; `poll` run before each stage of the cutting and at each row
/// raised.
fn patches(
    s: &Surface,
    other: &Surface,
    degrees: (usize, usize),
    size: f64,
    poll: &dyn Fn() -> Result<()>,
) -> Result<(Vec<Vec<Surface>>, f64)> {
    cut(s, [other.u_knots(), other.v_knots()], degrees, size, poll)
}

/// [`patches`] over the union of `s`'s breakpoints and those of the knot vectors `other` (u, v):
/// the same patches and error, for a caller holding knots rather than a surface. A rational `s`
/// is cut on its homogeneous points, the weight a fourth coordinate that each convex combination
/// carries as it does the others, so `size` is then the largest coordinate or weight.
fn cut(
    s: &Surface,
    [other_u, other_v]: [&[f64]; 2],
    (qu, qv): (usize, usize),
    size: f64,
    poll: &dyn Fn() -> Result<()>,
) -> Result<(Vec<Vec<Surface>>, f64)> {
    // polled before each stage of the cutting, as at each row raised: a caller's budget on the
    // patch points bounds each stage's work
    poll()?;
    let mut refined = s.clone();
    let in_u = missing(s.u_knots(), other_u);
    if !in_u.is_empty() {
        poll()?;
        refined = insert_knots(&refined, &in_u, Direction::U)?;
    }
    let in_v = missing(s.v_knots(), other_v);
    if !in_v.is_empty() {
        poll()?;
        refined = insert_knots(&refined, &in_v, Direction::V)?;
    }
    let (p, q) = s.degrees();
    poll()?;
    let pieces = decompose_to_bez(&refined)?;
    // knots inserted: those of the patches' joined knot vectors, 2 (p + 1) + (k - 1) p for k
    // patches along a direction, past s's own
    let joined = |count: usize, degree: usize| {
        count
            .saturating_sub(1)
            .saturating_mul(degree)
            .saturating_add(2 * (degree + 1))
    };
    let along_v = pieces.first().map_or(0, Vec::len);
    let inserted = joined(pieces.len(), p)
        .saturating_sub(s.u_knots().len())
        .saturating_add(joined(along_v, q).saturating_sub(s.v_knots().len()));
    let mut err = gamma(inserted.saturating_add(1).saturating_mul(12)) * 2.0 * size;
    let (ru, rv) = (qu.saturating_sub(p), qv.saturating_sub(q));
    if ru == 0 && rv == 0 {
        return Ok((pieces, err));
    }
    err += gamma(qu.saturating_add(qv).saturating_mul(8)) * (size + err);
    let mut raised = Vec::new();
    for row in &pieces {
        poll()?;
        let mut out = Vec::new();
        for patch in row {
            let mut x = patch.clone();
            if ru > 0 {
                x = elevate_degree(&x, ru, Direction::U)?;
            }
            if rv > 0 {
                x = elevate_degree(&x, rv, Direction::V)?;
            }
            out.push(x);
        }
        raised.push(out);
    }
    Ok((raised, err))
}

#[cfg(test)]
#[path = "srf_deviation_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
