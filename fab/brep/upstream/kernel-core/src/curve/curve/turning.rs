//! Not upstream (#17685): the parameters where one coordinate of a polynomial or rational
//! curve may stop changing (`C'(t) . e = 0` for an axis `e`). Each is isolated by Bezier
//! convex-hull subdivision of the derivative's numerator, for the tight box.
//!
//! Upstream: none. `CalculateTightBoundingBox` (`source/SMLib/src/SmCurve.cpp`) finds
//! these points with the perpendicular property analyses only. Their objective refuses a
//! parameter where `|C'|^2 < SM_EFF_ZERO`, so a coordinate's extreme where the curve
//! (nearly) stops is missed. See [`Curve::add_turning_points`].
//!
//! | Rust                          | Upstream |
//! |-------------------------------|----------|
//! | [`Curve::add_turning_points`] | none     |
//! | `isolate` (private)           | none     |
//! | `bspline_pieces` (private)    | none     |
//! | `bezier_points` (private)     | none     |
//! | `hermite_pieces` (private)    | none     |
//!
//! Deviations: not a port. The subdivision is a loop over an explicit stack. It is
//! bounded by [`MAX_DEPTH`] levels per piece and [`MAX_NODES`] subdivisions per curve
//! and axis; past either it refuses with `InvalidInput`. Cancellation is polled every
//! [`CANCEL_POLL`] subdivisions. The data's rounding (Bezier extraction, the numerator,
//! the halving) and the acceptance tests' own arithmetic are counted with [`gamma`],
//! ignoring underflow. Not counted: the rounding of the map from a sub-interval's `s` to
//! the curve's `t`, which moves a kept range's ends by an ulp or two of `t`.

use crate::blend::fillet_section::interval::Ivl;
use crate::curve::curve::p2::{Curve, CurveKind};
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;
use crate::nurbs::crv_basic::Curve as NlCurve;
use crate::nurbs::knots::Side;
use crate::nurbs::math::{gamma, CPoint, NOW, NOZ};

const OP: &str = "curve::curve::turning::add_turning_points";

/// The deepest a piece is halved. Each level at least halves the bound on the
/// coordinate's change over a sub-interval, so a piece needs about
/// `52 + log2(2 q (wmax / wmin)^2)` levels to bring that bound under the coordinate's
/// rounding (see `isolate`), `q` the numerator's degree. That is under 200 for any
/// degree a curve evaluation holds (below `nurbs_crv::MAX_DEGREE`, 32, so `q <= 61`;
/// the NURB data limit `knots::MAX_DEGREE` is 17) and a weight ratio up to `2^70`.
pub(crate) const MAX_DEPTH: usize = 200;

/// Subdivisions between two polls of the kernel's cancel token.
const CANCEL_POLL: usize = 1024;

/// The most subdivisions for one curve and axis. Outside the flat stretches below, a
/// degree `q` numerator has at most `q` roots in a piece and each root costs at most
/// [`MAX_DEPTH`] subdivisions. A stretch where the numerator is zero to within its
/// rounding (the coordinate is constant or nearly so) is accepted by its hull instead
/// (see `isolate`), after about `log2` of its weight ratio levels.
pub(crate) const MAX_NODES: usize = 1 << 20;

/// Values in Bernstein form on `s` in `[0, 1]`, each with a bound on its absolute error.
#[derive(Clone)]
struct Bern {
    v: Vec<f64>,
    e: Vec<f64>,
}

impl Bern {
    /// One de Casteljau step at `s = 1/2`: the values on `[0, 1/2]` and `[1/2, 1]`.
    ///
    /// Each step computes `v = 0.5 (a + b)`, one rounding (the halving is exact), so
    /// `|v - exact| <= 0.5 (e_a + e_b) + gamma_1 |v|`. The bound is itself three operations,
    /// covered by the factor `1 + gamma_3`.
    fn halve(&self) -> (Self, Self) {
        let mut v = self.v.clone();
        let mut e = self.e.clone();
        let q = v.len().min(e.len());
        let mut left = Self {
            v: Vec::new(),
            e: Vec::new(),
        };
        let mut right = left.clone();
        for r in 0..q {
            if let (Some(&a), Some(&ea)) = (v.first(), e.first()) {
                left.v.push(a);
                left.e.push(ea);
            }
            let live = q - r;
            if let (Some(&b), Some(&eb)) = (v.get(live - 1), e.get(live - 1)) {
                right.v.push(b);
                right.e.push(eb);
            }
            for i in 0..live.saturating_sub(1) {
                if let (Some(&a), Some(&b), Some(&ea), Some(&eb)) =
                    (v.get(i), v.get(i + 1), e.get(i), e.get(i + 1))
                {
                    let m = 0.5 * (a + b);
                    let em = (0.5 * (ea + eb) + gamma(1) * m.abs()) * (1.0 + gamma(3));
                    if let (Some(sv), Some(se)) = (v.get_mut(i), e.get_mut(i)) {
                        *sv = m;
                        *se = em;
                    }
                }
            }
        }
        right.v.reverse();
        right.e.reverse();
        (left, right)
    }

    /// Whether every value is finite and every bound finite and not negative.
    fn is_finite(&self) -> bool {
        self.v.len() == self.e.len()
            && self.v.iter().all(|v| v.is_finite())
            && self.e.iter().all(|e| e.is_finite() && *e >= 0.0)
    }
}

/// The numerator `N` of one coordinate's derivative over a parameter range, in Bernstein
/// form on `s` in `[0, 1]`. `t = t0 + s (t1 - t0)`. The coordinate's derivative in `s`
/// is `N / W^2` with `W >= w_min`; `scale` bounds the coordinate's magnitude over the
/// range. `x` and `w` are the range's homogeneous control points (the coordinate times
/// the weight, and the weight; weight 1 for a polynomial), whose quotients bound the
/// coordinate (the convex hull property, for positive weights).
struct Piece {
    t0: f64,
    t1: f64,
    num: Bern,
    w_min: f64,
    scale: f64,
    x: Bern,
    w: Bern,
}

/// One sub-interval `[s0, s1]` of a piece on the search's stack.
struct Node {
    s0: f64,
    s1: f64,
    num: Bern,
    x: Bern,
    w: Bern,
    depth: usize,
}

/// Whether the coordinate over a sub-interval is certified to stay within its rounding:
/// with `y_i = x_i / w_i`, `spread = max y - min y` and `p` the largest bound on
/// `|y_i - exact y_i|`, whether `spread <= 2 p + EPSILON * scale`.
///
/// Then every exact `y_i` is in `[min y - p, max y + p]`, so is the coordinate over the
/// sub-interval (its convex hull, for positive weights), and the coordinate at either end
/// is within `spread + 2 p <= 4 p + EPSILON * scale` of its extreme there.
///
/// `p`: with `|x - X| <= e_x`, `|w - W| <= e_w` and `w > e_w`,
/// `|x / w - X / W| <= (e_x + |x / w| e_w) / (w - e_w)`, plus `gamma_1 |y|` for the
/// division. The factor `1 + gamma_8` covers `|x / w|` against `y` and the bound's own
/// six operations. The factor `1 + gamma_3` on the spread covers its own subtraction,
/// that factor's product and the sum on the right (`2 p` and `EPSILON * scale` are
/// exact). `false` when a weight is not above its error bound, or a value is NaN.
///
/// `p` is local: `x` and `w` carry the bounds of their own segment's extraction
/// ([`bezier_points`]) and halvings, so it is a few tens of ulps of the segment's own
/// `max |x| (w_max / w_min)`, whatever the weights elsewhere on the curve.
fn hull_is_flat(x: &Bern, w: &Bern, scale: f64) -> bool {
    let (mut lo, mut hi, mut perr) = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
    for (((&xi, &exi), &wi), &ewi) in x.v.iter().zip(&x.e).zip(&w.v).zip(&w.e) {
        if wi.is_nan() || ewi.is_nan() || wi <= ewi {
            return false;
        }
        let y = xi / wi;
        let p = ((exi + y.abs() * ewi) / (wi - ewi) + gamma(1) * y.abs()) * (1.0 + gamma(8));
        if !(y.is_finite() && p.is_finite()) {
            return false;
        }
        lo = lo.min(y);
        hi = hi.max(y);
        perr = perr.max(p);
    }
    let spread = (hi - lo) * (1.0 + gamma(3));
    spread.is_finite() && spread <= 2.0 * perr + f64::EPSILON * scale
}

/// The parameter ranges, each clamped to `[lo, hi]` and in increasing order, that may
/// hold a root of `piece`'s numerator.
///
/// A sub-interval is dropped when every coefficient exceeds its error bound in the same
/// sign: the numerator then has that sign over the whole sub-interval (the convex hull
/// property of the Bernstein form). It is kept as a range once
///
/// - the coordinate's change over it is at most
///   `width * max (|c| + e) / w_min^2 <= EPSILON * scale`, under its rounding, or
/// - every coefficient is within its error bound (the numerator is zero to within its
///   rounding, as where the coordinate is constant), and its hull is flat
///   ([`hull_is_flat`]): the coordinate's ends are then within `4 p + EPSILON * scale`
///   of its extreme over it, `p` the rounding of its control points, or
/// - no double lies strictly between its ends `ta` and `tb` (their computed midpoint
///   rounds to one of them), so the ends are every parameter in it that can be evaluated.
///   A width test against ulps of `t` alone would accept a range with a double inside,
///   whose interior extreme the ends miss (knots near `2^52`, spans a few ulps wide).
///
/// Without the second rule a stretch where the numerator is zero to within rounding is
/// never dropped and the first takes a width under `1 / (C p^2 (w_max / w_min)^2)`, so it
/// would be tiled into that many ranges.
///
/// The first rule's `change` is four roundings (`s1 - s0` is exact, both being dyadic),
/// covered by the factor `1 + gamma_6`; `EPSILON * scale` is exact. It divides by `w_min`
/// twice rather than by `w_min^2`, which overflows for weights past about `1e154` and
/// would make `change` zero.
///
/// Every node's coefficients, points and bounds are checked finite (a halving can
/// overflow past about `9e307`), so the `max` folds never see a NaN; a node that is not
/// finite refuses with `InvalidInput`. The kernel's cancel token is polled every
/// [`CANCEL_POLL`] subdivisions.
fn isolate(
    k: &Kernel,
    piece: &Piece,
    lo: f64,
    hi: f64,
    nodes: &mut usize,
    out: &mut Vec<(f64, f64)>,
) -> Result<()> {
    if !(piece.scale.is_finite() && piece.w_min > 0.0 && piece.w_min.is_finite()) {
        return Err(SolidError::invalid_input(
            OP,
            "a coordinate's derivative has a non-finite coefficient or weight bound",
        ));
    }
    let span = piece.t1 - piece.t0;
    let at = |s: f64| {
        if s >= 1.0 {
            piece.t1
        } else {
            piece.t0 + s * span
        }
    };
    let mut stack = vec![Node {
        s0: 0.0,
        s1: 1.0,
        num: piece.num.clone(),
        x: piece.x.clone(),
        w: piece.w.clone(),
        depth: 0,
    }];
    while let Some(node) = stack.pop() {
        let (ta, tb) = (at(node.s0), at(node.s1));
        if tb < lo || ta > hi {
            continue;
        }
        let c = &node.num;
        if !(c.is_finite() && node.x.is_finite() && node.w.is_finite()) {
            return Err(SolidError::invalid_input(
                OP,
                "a coordinate's derivative has a non-finite coefficient or weight bound",
            ));
        }
        let above = c.v.iter().zip(&c.e).all(|(&v, &e)| v > e);
        let below = c.v.iter().zip(&c.e).all(|(&v, &e)| v < -e);
        if above || below {
            continue;
        }
        let big = c.v.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let err = c.e.iter().fold(0.0_f64, |m, e| m.max(*e));
        let change =
            (node.s1 - node.s0) * ((big + err) / piece.w_min) / piece.w_min * (1.0 + gamma(6));
        let mid_t = 0.5 * ta + 0.5 * tb;
        let zero = c.v.iter().zip(&c.e).all(|(&v, &e)| v.abs() <= e);
        if change <= f64::EPSILON * piece.scale
            || (zero && hull_is_flat(&node.x, &node.w, piece.scale))
            || mid_t <= ta
            || mid_t >= tb
        {
            out.push((ta.max(lo).min(hi), tb.max(lo).min(hi)));
            continue;
        }
        if node.depth >= MAX_DEPTH {
            return Err(SolidError::invalid_input(
                OP,
                "a coordinate's turning point was not isolated within the subdivision depth",
            ));
        }
        *nodes += 1;
        if *nodes % CANCEL_POLL == 0 {
            k.check_cancelled(OP)?;
        }
        if *nodes > MAX_NODES {
            return Err(SolidError::invalid_input(
                OP,
                "a coordinate's turning points need more subdivisions than allowed",
            ));
        }
        let (nl, nr) = node.num.halve();
        let (xl, xr) = node.x.halve();
        let (wl, wr) = node.w.halve();
        let mid = 0.5 * (node.s0 + node.s1);
        let depth = node.depth + 1;
        // Right first, so the left half is taken next: ranges come out in order.
        stack.push(Node {
            s0: mid,
            s1: node.s1,
            num: nr,
            x: xr,
            w: wr,
            depth,
        });
        stack.push(Node {
            s0: node.s0,
            s1: mid,
            num: nl,
            x: xl,
            w: wl,
            depth,
        });
    }
    Ok(())
}

/// `n choose k`, exact in `u128` for `n <= 64` and rounded to `f64` (exact to `2^53`).
fn binom(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    let mut c: u128 = 1;
    for i in 0..k {
        // c * (n - i) / (i + 1) stays an integer and below 2^127 for n <= 64.
        c = c.saturating_mul((n - i) as u128) / (i as u128 + 1);
    }
    c as f64
}

/// The coordinate `axis` (0, 1, 2) and weight of a control point, `None` for a 2D point's
/// z. A non-rational point has weight 1 and holds its coordinate unweighted.
fn homogeneous(c: CPoint, axis: usize) -> Option<(f64, f64)> {
    let x = match axis {
        0 => c.x,
        1 => c.y,
        _ => {
            if c.z == NOZ {
                return None;
            }
            c.z
        }
    };
    Some(if c.w == NOW { (x, 1.0) } else { (x, c.w) })
}

/// The Bezier control values, each with a bound on its absolute error, of one
/// component of the B-spline over its non-empty span `[a, b] = [U_j, U_{j+1}]`.
/// `vals` are the component's `p + 1` stored values `V_{j-p} ..= V_j` (exact: the
/// stored curve is the reference), `u` the `2 p` knots `U_{j-p+1} ..= U_{j+p}`.
///
/// Bezier point `i` is the blossom `b(a^{p-i}, b^i)`, by de Boor's triangle: at level
/// `r` (argument `t_r`), `d_l = (1 - al) d_{l-1} + al d_l` for `l = p` down to `r`, with
/// `al = (t_r - U_{j-p+l}) / (U_{j+1+l-r} - U_{j-p+l})`. Since
/// `U_{j-p+l} <= a <= t_r <= b <= U_{j+1+l-r}`, `al` is in `[0, 1]` (and so is its
/// rounding, by monotonicity) and the denominator is at least `b - a > 0`: every step
/// is a convex combination of values of this span's own support.
///
/// Rounding of one step, with operands `P`, `Q` off by at most `e_P`, `e_Q`: the
/// computed `al` is within `gamma_3 al` (two subtractions and a division of exact
/// knots), `1 - al` within `gamma_4`, and the two products and the sum add `gamma_2
/// (|P| + |Q|)`, so the result is within `max(e_P, e_Q) + gamma_7 (|P| + |Q|)`, times
/// `1 + gamma_5` for the bound's own arithmetic. A step whose `al` is exactly 0 or 1
/// (`t_r` equal to a knot) copies its operand, with no rounding: a span whose knots
/// already have full multiplicity is extracted exactly.
///
/// So after the `p` levels each bound is at most about `14 p u A`, `A` the largest
/// `|V|` of the span's support: local to this span, whatever the curve's values and
/// weights elsewhere. `None` when `vals` or `u` is short.
///
/// (#17987) `[a, b]` may also lie past the span, for the span's polynomial extended past
/// the curve's knots (see [`bspline_pieces`]). A step whose `al` is outside `[0, 1]` is
/// then an affine combination, not a convex one: with `s = |1 - al| + |al|` its result is
/// within `s max(e_P, e_Q) + gamma_7 s (|P| + |Q|)`. `s` is taken from the computed `al`,
/// within `gamma_8` of the exact one (the `gamma_3` of `al` and `gamma_4` of `1 - al`), and
/// `1 + gamma_16` covers that and the bound's own arithmetic. The denominator is a knot
/// difference across the span, at least its width, whatever `a` and `b` are. Steps inside
/// `[0, 1]` keep the bound above, so a span's own extraction is unchanged.
fn bezier_points(vals: &[(f64, f64)], u: &[f64], a: f64, b: f64) -> Option<Vec<(f64, f64)>> {
    let p = vals.len().checked_sub(1)?;
    if u.len() != 2 * p {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..=p {
        let mut d = vals.to_vec();
        for r in 1..=p {
            let t = if r <= p - i { a } else { b };
            for l in (r..=p).rev() {
                let (&(pv, pe), &(qv, qe)) = (d.get(l - 1)?, d.get(l)?);
                let (&lo, &hi) = (u.get(l - 1)?, u.get(l + p - r)?);
                let next = if t == lo {
                    (pv, pe)
                } else if t == hi {
                    (qv, qe)
                } else {
                    let al = (t - lo) / (hi - lo);
                    let v = (1.0 - al) * pv + al * qv;
                    let e = if (0.0..=1.0).contains(&al) {
                        (pe.max(qe) + gamma(7) * (pv.abs() + qv.abs())) * (1.0 + gamma(5))
                    } else {
                        let s = (1.0 - al).abs() + al.abs();
                        (s * pe.max(qe) + gamma(7) * s * (pv.abs() + qv.abs())) * (1.0 + gamma(16))
                    };
                    (v, e)
                };
                *d.get_mut(l)? = next;
            }
        }
        out.push(*d.get(p)?);
    }
    Some(out)
}

/// The derivative numerators of coordinate `axis` of the B-spline `nl`, one piece per
/// non-empty knot span of its domain `[U_p, U_{n+1}]` (clamped or not). `None` when the
/// coordinate does not exist (2D), is the same at every control point (the coordinate
/// is then constant, so its ends hold it), or the degree is 0 (`C' = 0` on every span).
///
/// Each span's Bezier points (homogeneous coordinate `X_i` and weight `w_i`) come from
/// its own `p + 1` stored points by [`bezier_points`], each with its own error bound
/// `e_X,i`, `e_w,i` (a non-rational curve's weights are exactly 1).
///
/// A segment with homogeneous points `X_i` and weights `w_i` (degree `p`) has
/// `x = X / W` and `x' = N / W^2` with
/// `N = X' W - X W' = sum_{i,j} (X_i w_j - X_j w_i) B'_i B_j`.
/// With `B'_i = p (B^{p-1}_{i-1} - B^{p-1}_i)` and
/// `B^{p-1}_k B^p_j = C(p-1,k) C(p,j) / C(2p-1,k+j) B^{2p-1}_{k+j}`, its degree `2p - 1`
/// Bernstein coefficients are
/// `c_m = p sum_{k+j=m} C(p-1,k) C(p,j) / C(2p-1,m) (D_{k+1,j} - D_{k,j})`, where
/// `D_{i,j} = X_i w_j - X_j w_i`. For a non-rational segment, `W = 1` and the hodograph
/// `c_k = p (x_{k+1} - x_k)` (degree `p - 1`) is used.
///
/// Rounding: `c_m` is `p + 11` roundings of terms bounded by its magnitude sum (`D`: two
/// products and a difference; the difference of two `D`; the binomial ratio, three
/// roundings and two operations; the product; the sum of at most `p` terms; the factor
/// `p`), plus the effect of the points' error on each `D`,
/// `e_X,i (w_j + e_w,j) + e_w,j |X_i| + e_X,j (w_i + e_w,i) + e_w,i |X_j|`. A
/// non-rational `c_k` has two roundings and `p (e_k + e_{k+1})` from the points. The
/// weight bound `w_min` is `min (w_i - e_w,i)`, two roundings, times `1 - gamma_3`.
///
/// (#17987) `past`, for a curve that evaluates past its knots: where `[lo, hi]` runs
/// below the domain's start or above its end, one more piece covers that part, the
/// polynomial of the span the evaluation takes there extended (`KnotVector::find_span`:
/// the first or last span at least `1e-12` wide), extracted by [`bezier_points`] over
/// the part. A rational extension's Bezier weights may then be zero or negative even
/// where its weight polynomial is positive: while both end weights (the weight at the
/// part's ends) are certified positive, such a part is halved until each half's weights
/// are (`w_min > 0`), at most [`MAX_DEPTH`] levels and [`MAX_NODES`] halvings. A part
/// whose weight is not positive at an end (past a pole, or at one) is not halved; it, or
/// a half that never gets there (a zero of the weight inside, a pole), keeps
/// `w_min <= 0`, and `isolate` refuses it.
///
/// # Errors
///
/// `InvalidInput` for a non-finite or non-positive weight, a non-finite point or knot,
/// decreasing knots, too few knots for the control points, or a degree at or above
/// `nurbs_crv::MAX_DEGREE` (as Bezier extraction refuses), or a rational extension that
/// needs more than [`MAX_NODES`] halvings; those of `find_span`.
fn bspline_pieces(
    nl: &NlCurve,
    past: Option<(f64, f64)>,
    coordinate: impl Fn(CPoint) -> Option<((f64, f64), f64)>,
) -> Result<Option<Vec<Piece>>> {
    let pts = nl.cpts();
    let mut first = None;
    let mut varies = false;
    let mut hs_all = Vec::new();
    for c in pts {
        let Some(h) = coordinate(*c) else {
            return Ok(None);
        };
        let ((value, error), weight) = h;
        if !(value.is_finite() && error.is_finite() && weight.is_finite() && weight > 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "a control point or weight is not finite, or a weight is not positive",
            ));
        }
        let x = value / weight;
        varies |= error > 0.0;
        match first {
            None => first = Some(x),
            Some(f) => varies |= x != f,
        }
        hs_all.push(h);
    }
    let p = nl.degree();
    if !varies || p == 0 {
        return Ok(None);
    }
    if p >= crate::nurbs::nurbs_crv::MAX_DEGREE {
        return Err(SolidError::invalid_input(
            OP,
            "degree at or above the largest degree a curve evaluation holds",
        ));
    }
    let knots = nl.knots();
    if !knots.iter().all(|u| u.is_finite()) {
        return Err(SolidError::invalid_input(OP, "a knot is not finite"));
    }
    let rational = pts.iter().any(|c| c.w != NOW);
    let xs_all: Vec<_> = hs_all.iter().map(|h| h.0).collect();
    let ws_all: Vec<_> = hs_all.iter().map(|h| (h.1, 0.0)).collect();
    let pf = p as f64;
    let short =
        || SolidError::invalid_input(OP, "a B-spline's knots do not cover its control points");
    // (span j, t0, t1, halvings left): the non-empty spans, then the parts of `past` beyond
    // the domain, each on the span the curve's evaluation extends there.
    let mut spans = Vec::new();
    for j in p..hs_all.len() {
        let (&t0, &t1) = (
            knots.get(j).ok_or_else(short)?,
            knots.get(j + 1).ok_or_else(short)?,
        );
        if t1 < t0 {
            return Err(SolidError::invalid_input(OP, "a B-spline's knots decrease"));
        }
        if t1 > t0 {
            spans.push((j, t0, t1, 0));
        }
    }
    if let Some((lo, hi)) = past {
        let (&d0, &d1) = (
            knots.get(p).ok_or_else(short)?,
            knots.get(hs_all.len()).ok_or_else(short)?,
        );
        let kv = nl.knot_vector()?;
        if lo < d0 {
            spans.push((kv.find_span(p, lo, Side::Left)?, lo, d0, MAX_DEPTH));
        }
        if hi > d1 {
            spans.push((kv.find_span(p, hi, Side::Left)?, d1, hi, MAX_DEPTH));
        }
    }
    // Taken from the end: reversed, so the pieces keep the spans' order.
    spans.reverse();
    let mut pieces = Vec::new();
    let mut splits = 0;
    while let Some((j, t0, t1, halvings)) = spans.pop() {
        let u = knots.get(j + 1 - p..=j + p).ok_or_else(short)?;
        let support = j - p..=j;
        let bez = |vals: &[(f64, f64)]| {
            vals.get(support.clone())
                .and_then(|v| bezier_points(v, u, t0, t1))
                .ok_or_else(short)
        };
        let xs = bez(&xs_all)?;
        let ws = if rational {
            bez(&ws_all)?
        } else {
            vec![(1.0, 0.0); p + 1]
        };
        // (X_i, w_i, e_X,i, e_w,i)
        let hs: Vec<(f64, f64, f64, f64)> = xs
            .iter()
            .zip(&ws)
            .map(|(&(x, ex), &(w, ew))| (x, w, ex, ew))
            .collect();
        let scale = hs
            .iter()
            .fold(0.0_f64, |m, &(x, w, _, _)| m.max((x / w).abs()));
        let w_min = hs.iter().fold(f64::INFINITY, |m, &(_, w, _, ew)| {
            m.min((w - ew) * (1.0 - gamma(3)))
        });
        // The end weights are the weight at `t0` and `t1`: where one is not certified
        // positive, halving cannot help.
        let end_positive =
            |h: Option<&(f64, f64, f64, f64)>| h.is_some_and(|&(_, w, _, ew)| w - ew > 0.0);
        let mid = 0.5 * t0 + 0.5 * t1;
        if rational
            && halvings > 0
            && w_min <= 0.0
            && end_positive(hs.first())
            && end_positive(hs.last())
            && t0 < mid
            && mid < t1
        {
            splits += 1;
            if splits > MAX_NODES {
                return Err(SolidError::invalid_input(
                    OP,
                    "a rational extension's weights need more halvings than allowed",
                ));
            }
            spans.push((j, mid, t1, halvings - 1));
            spans.push((j, t0, mid, halvings - 1));
            continue;
        }
        let num = if rational {
            let d = |i: usize, j: usize| -> (f64, f64, f64) {
                match (hs.get(i), hs.get(j)) {
                    (Some(&(xi, wi, exi, ewi)), Some(&(xj, wj, exj, ewj))) => (
                        xi * wj - xj * wi,
                        (xi * wj).abs() + (xj * wi).abs(),
                        exi * (wj + ewj) + ewj * xi.abs() + exj * (wi + ewi) + ewi * xj.abs(),
                    ),
                    _ => (0.0, 0.0, 0.0),
                }
            };
            let q = 2 * p - 1;
            let g = gamma(p + 11);
            let mut num = Bern {
                v: Vec::new(),
                e: Vec::new(),
            };
            for m in 0..=q {
                let (mut sum, mut mag, mut ext) = (0.0_f64, 0.0_f64, 0.0_f64);
                for k in 0..p {
                    let Some(j) = m.checked_sub(k) else { break };
                    if j > p {
                        continue;
                    }
                    let f = binom(p - 1, k) * binom(p, j) / binom(q, m);
                    let (a, ma, ea) = d(k + 1, j);
                    let (b, mb, eb) = d(k, j);
                    sum += f * (a - b);
                    mag += f * (ma + mb);
                    ext += f * (ea + eb);
                }
                num.v.push(pf * sum);
                num.e.push(g * pf * mag + (1.0 + g) * pf * ext);
            }
            num
        } else {
            let mut num = Bern {
                v: Vec::new(),
                e: Vec::new(),
            };
            for (a, b) in hs.iter().skip(1).zip(&hs) {
                let c = pf * (a.0 - b.0);
                num.v.push(c);
                num.e
                    .push(gamma(2) * c.abs() + (1.0 + gamma(2)) * pf * (a.2 + b.2));
            }
            num
        };
        pieces.push(Piece {
            t0,
            t1,
            num,
            w_min: if rational { w_min } else { 1.0 },
            scale,
            x: Bern {
                v: hs.iter().map(|h| h.0).collect(),
                e: hs.iter().map(|h| h.2).collect(),
            },
            w: Bern {
                v: hs.iter().map(|h| h.1).collect(),
                e: hs.iter().map(|h| h.3).collect(),
            },
        });
    }
    Ok(Some(pieces))
}

fn coordinate(c: CPoint, axis: usize) -> Option<((f64, f64), f64)> {
    homogeneous(c, axis).map(|(value, weight)| ((value, 0.0), weight))
}

/// A projected homogeneous coordinate and its rounding bound. Recenter before taking the dot
/// product, so a large common position does not swamp the variation along the curve.
fn projected(c: CPoint, origin: Point3, axis: Vec3) -> ((f64, f64), f64) {
    let z = if c.z == NOZ { 0.0 } else { c.z };
    let weight = if c.w == NOW { 1.0 } else { c.w };
    let relative = |coordinate, origin| {
        let offset = if weight == 1.0 {
            Ivl::from(origin)
        } else {
            Ivl::from(origin).mul_ulp(Ivl::from(weight))
        };
        Ivl::from(coordinate).sub_ulp(offset)
    };
    let coordinates = [
        relative(c.x, origin.x),
        relative(c.y, origin.y),
        relative(z, origin.z),
    ];
    let value = crate::geom::interval_vector::dot(
        coordinates,
        [axis.x.into(), axis.y.into(), axis.z.into()],
    );
    (mid_and_error(value), weight)
}

fn mid_and_error(value: Ivl) -> (f64, f64) {
    let mid = value.mid();
    let error =
        crate::blend::fillet_section::interval::round_up((value.hi - mid).max(mid - value.lo));
    (mid, error)
}

/// The derivative of a coordinate of a cubic Hermite curve
/// `x(u) = a + b u + c u^2 + d u^3` over `[lo, hi]`, as one piece: with `u = lo + s h`,
/// `dx/ds = h (b + 2 c u + 3 d u^2)`, whose degree 2 Bernstein coefficients follow from
/// its power coefficients `e0 + e1 s + e2 s^2` as `e0`, `e0 + e1 / 2` and `e0 + e1 + e2`.
///
/// Rounding: each coefficient is a chain of at most 10 operations (`h` and `e0` 8,
/// the sums 2 more) of terms bounded by `big`; `gamma_12` also covers the bound's own
/// rounding. The cubic's control points follow from the hodograph,
/// `P_0 = x(lo)` (Horner, six operations of terms bounded by `scale`) and
/// `P_{k+1} = P_k + c_k / 3` (two roundings each).
/// `errors` bounds any projection error in the three nonconstant power coefficients.
fn hermite_pieces(coef: [f64; 4], errors: [f64; 3], lo: f64, hi: f64) -> Option<Vec<Piece>> {
    let [a, b, c, d] = coef;
    if b == 0.0 && c == 0.0 && d == 0.0 && errors == [0.0; 3] {
        return None;
    }
    let h = hi - lo;
    let e0 = h * (b + lo * (2.0 * c + 3.0 * d * lo));
    let e1 = h * h * (2.0 * c + 6.0 * d * lo);
    let e2 = h * h * h * (3.0 * d);
    let coefs = vec![e0, e0 + 0.5 * e1, e0 + e1 + e2];
    let u = lo.abs().max(hi.abs());
    let derivative_bound = |[b, c, d]: [f64; 3]| {
        let h = h.abs();
        h * (b + u * (2.0 * c + 3.0 * d * u))
            + h * h * (2.0 * c + 6.0 * d * u)
            + det::powi(h, 3) * 3.0 * d
    };
    let big = derivative_bound([b.abs(), c.abs(), d.abs()]);
    let scale = a.abs() + u * (b.abs() + u * (c.abs() + u * d.abs()));
    let [eb, ec, ed] = errors;
    let start_error = u * (eb + u * (ec + u * ed));
    let err = gamma(12) * big + derivative_bound(errors) * (1.0 + gamma(16));
    let mut x = Bern {
        v: vec![a + lo * (b + lo * (c + lo * d))],
        e: vec![gamma(8) * scale + start_error * (1.0 + gamma(8))],
    };
    for &ck in &coefs {
        let (Some(&pk), Some(&ek)) = (x.v.last(), x.e.last()) else {
            return None;
        };
        let next = pk + ck / 3.0;
        x.v.push(next);
        x.e.push((ek + err / 3.0 + gamma(2) * (pk.abs() + ck.abs() / 3.0)) * (1.0 + gamma(4)));
    }
    Some(vec![Piece {
        t0: lo,
        t1: hi,
        num: Bern {
            e: vec![err; coefs.len()],
            v: coefs,
        },
        w_min: 1.0,
        scale,
        x,
        w: Bern {
            v: vec![1.0; 4],
            e: vec![0.0; 4],
        },
    }])
}

impl Curve {
    /// (Not upstream, #17685) Adds to `add` the points of this curve over `interval`
    /// where a coordinate may stop changing, for [`Curve::calculate_tight_bounding_box`].
    ///
    /// A coordinate of the curve is greatest or least at an end, at a tangent
    /// discontinuous knot, or where `C' . e = 0`. The perpendicular analyses find the
    /// third kind only where `|C'|^2 >= SM_EFF_ZERO`; where the curve stops or nearly
    /// stops (the u = 0 side of a patch whose first row of control points all lie on one
    /// axis rises and turns back), they refuse to evaluate. So for each axis `e`, the
    /// roots of `C'_e` are isolated directly, with no normalisation by `|C'|` and no
    /// speed minimisation. The numerator of `C'_e` (that of the rational derivative for
    /// a rational curve) is taken in Bernstein form per Bezier segment, and sub-intervals
    /// are dropped where the convex hull of its coefficients, widened by their rounding
    /// bounds (which count each segment's own extraction), excludes zero. This misses no
    /// root of the stored curve's numerator. The curve's points at both ends of each kept
    /// range are added. On a kept range the coordinate's exact value at either end is
    /// within the following of its extreme over the range (before the map from `s` to
    /// `t`, and the evaluation, round):
    ///
    /// - `EPSILON * scale` where its change is bounded by that;
    /// - `4 p + EPSILON * scale` where the numerator is zero to within its rounding and
    ///   the hull is that narrow (a constant or nearly constant stretch). `p` bounds the
    ///   rounding of the range's control points. Their homogeneous values are off by at
    ///   most `14 deg u A` from their segment's extraction ([`bezier_points`]; `A` the
    ///   largest `|X|`, or weight, of the segment's `deg + 1` stored points) plus
    ///   `d u A` from `d` halvings, to first order. With `M` the largest `|x|` of those
    ///   stored points and `rho` the ratio of their largest to smallest weight (every
    ///   value is a convex combination of theirs, so `|X| <= M w_max` and
    ///   `w >= w_min`), `p <= 2 (14 deg + d) u M rho + u M` to first order, so this bound is at
    ///   most `8 (14 deg + d) u M rho + 3 EPSILON M`, `d <=` [`MAX_DEPTH`]. Both factors
    ///   are the segment's own: weights and values elsewhere on the curve do not enter;
    /// - `|C'|` times one ulp of `t`, where no double lies strictly inside the range.
    ///
    /// Kinds: the B-spline kinds ([`Curve::b_spline_base`], a curve with its NURB) and
    /// the cubic Hermite curve, over any `interval` (a Hermite curve's cubic is
    /// extrapolated past its natural domain, as it evaluates). The other kinds
    /// (procedural, offset, on-surface, composite, iso, projected) add nothing; their box
    /// is upstream's. A B-spline with out-of-bounds evaluation enabled is also searched
    /// over the part of `interval` past its knots, where its evaluation extends its first
    /// or last span's polynomial (#17987); without it, evaluation clamps past `[U_0, U_m]`.
    /// The ends of an unclamped curve's `[U_0, U_m]` outside its domain `[U_p, U_{n+1}]`
    /// are not searched.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a non-finite interval, a non-finite control point or weight, a
    /// weight that is not positive (also a weight of a rational B-spline's extension past
    /// its knots that is not certified positive: it may run through a pole), or when
    /// isolation needs more than [`MAX_DEPTH`] levels or [`MAX_NODES`] subdivisions;
    /// those of `find_span`, clamping, extraction and evaluation. An inverted (empty)
    /// interval adds nothing.
    pub(crate) fn add_turning_points(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        pt: &mut Point3,
        add: &mut dyn FnMut(Point3),
    ) -> Result<()> {
        let (lo, hi) = (interval.min(), interval.max());
        if !(lo.is_finite() && hi.is_finite()) {
            return Err(SolidError::invalid_input(OP, "the interval is not finite"));
        }
        if lo > hi {
            return Ok(());
        }
        let mut ranges = Vec::new();
        for axis in 0..3 {
            let pieces = match self.kind() {
                CurveKind::Hermite(h) => {
                    let (c, d) = h.power_basis();
                    let (a, b) = (h.start_point(), h.start_derivative());
                    let pick = |v: Vec3| match axis {
                        0 => v.x,
                        1 => v.y,
                        _ => v.z,
                    };
                    hermite_pieces([pick(a), pick(b), pick(c), pick(d)], [0.0; 3], lo, hi)
                }
                _ => match self.b_spline_base() {
                    Some(b) => match b.nurb.as_ref() {
                        Some(nl) => {
                            let past = b.is_out_of_bounds_enabled().then_some((lo, hi));
                            bspline_pieces(nl, past, |p| coordinate(p, axis))?
                        }
                        None => None,
                    },
                    None => None,
                },
            };
            let mut nodes = 0;
            for piece in pieces.iter().flatten() {
                isolate(k, piece, lo, hi, &mut nodes, &mut ranges)?;
            }
        }
        for (a, b) in ranges {
            for t in [a, b] {
                *pt = self.evaluate_point(k, t)?;
                add(*pt);
            }
        }
        Ok(())
    }

    /// Points at the minimum and maximum of the trimmed curve's projection onto `direction`.
    ///
    /// # Errors
    /// A direction with no length, or a refusal of the curve's evaluation or extrema solve.
    pub fn directional_ends(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        direction: Vec3,
    ) -> Result<[Point3; 2]> {
        k.check_cancelled(OP)?;
        let (_, axis) = direction
            .length_and_unit()
            .ok_or_else(|| SolidError::invalid_input(OP, "the direction is zero or not finite"))?;
        let first = self.evaluate_point(k, interval.min())?;
        let mut low = first;
        let mut high = first;
        let mut include = |p: Point3| {
            if axis.dot(p - low) < 0.0 {
                low = p;
            }
            if axis.dot(p - high) > 0.0 {
                high = p;
            }
        };
        include(self.evaluate_point(k, interval.max())?);
        let (lo, hi) = (interval.min(), interval.max());
        let pieces = match self.kind() {
            CurveKind::BSpline(spline) => {
                let nl = spline.nurb.as_ref().ok_or_else(|| {
                    SolidError::invalid_input(OP, "the spline has no control points")
                })?;
                let past = spline.is_out_of_bounds_enabled().then_some((lo, hi));
                for &t in nl.knots().iter().filter(|&&t| t > lo && t < hi) {
                    k.check_cancelled(OP)?;
                    include(self.evaluate_point(k, t)?);
                }
                bspline_pieces(nl, past, |p| Some(projected(p, first, axis)))?
            }
            CurveKind::Hermite(h) => {
                // Translate the start to zero. The constant term cannot affect
                // the turning parameters and a large offset would mask small changes.
                let (c, d) = h.power_basis();
                let axis = axis.to_array().map(Ivl::from);
                let [(b, eb), (c, ec), (d, ed)] = [h.start_derivative(), c, d].map(|v| {
                    mid_and_error(crate::geom::interval_vector::dot(
                        v.to_array().map(Ivl::from),
                        axis,
                    ))
                });
                hermite_pieces([0.0, b, c, d], [eb, ec, ed], lo, hi)
            }
            CurveKind::Line(_) => None,
            _ => {
                let mut point = first;
                self.add_perpendicular_points(k, interval, axis, &mut point, &mut include)?;
                None
            }
        };
        let mut ranges = Vec::new();
        let mut nodes = 0;
        for piece in pieces.iter().flatten() {
            k.check_cancelled(OP)?;
            isolate(k, piece, lo, hi, &mut nodes, &mut ranges)?;
        }
        for (a, b) in ranges {
            for t in [a, b] {
                include(self.evaluate_point(k, t)?);
            }
        }
        Ok([low, high])
    }
}

impl crate::eval::Curve2 {
    /// Knot boundaries and the ends of the isolated U and V turning ranges, in parameter order.
    /// Between these stations each coordinate is monotone up to the rounding of its extrema.
    /// The isolator is the same one that supplies spline extrema to the tight bounding box.
    ///
    /// # Errors
    /// Invalid spline data or a turning range that exceeds the isolation budget.
    pub fn monotone_breaks(&self, k: &Kernel) -> Result<Vec<f64>> {
        let invalid = || SolidError::invalid_input(OP, "invalid trim curve");
        let nl = crate::eval::spline::nl_curve2(self).ok_or_else(invalid)?;
        let [lo, hi] = self.interval().ok_or_else(invalid)?;
        let mut breaks: Vec<_> = nl
            .knots()
            .iter()
            .copied()
            .filter(|t| *t >= lo && *t <= hi)
            .collect();
        if nl.degree() > 1 {
            let mut ranges = Vec::new();
            for axis in 0..2 {
                let mut nodes = 0;
                for piece in bspline_pieces(&nl, None, |p| coordinate(p, axis))?
                    .iter()
                    .flatten()
                {
                    isolate(k, piece, lo, hi, &mut nodes, &mut ranges)?;
                }
            }
            breaks.extend(ranges.into_iter().flat_map(|(a, b)| [a, b]));
        }
        breaks.sort_by(f64::total_cmp);
        breaks.dedup();
        Ok(breaks)
    }
}

#[cfg(test)]
#[path = "turning_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
