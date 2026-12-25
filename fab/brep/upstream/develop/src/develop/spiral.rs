//! An edge on an exact cone that is no ruling or parallel, developed as certified Hermite spans.
//!
//! The cone's chart maps a pcurve `(u(t), v(t))` to `rho(t) e^{i phi(t)}`, a spiral, which is
//! neither a line nor an arc. Each span is the cubic Hermite interpolant of the image's point and
//! rate at its ends. Its bound is the Hermite remainder `h^4/384 max|F''''|` (Birkhoff and
//! Priver), with the fourth derivative enclosed from the pcurve's derivatives by the Leibniz and
//! Faà di Bruno rules, plus the enclosed ends and the rounding floor.
//!
//! Upstream: none (not in SMLib). The construction follows the references below.
//!
//! References: G. Birkhoff and A. Priver, "Hermite interpolation errors for derivatives", J. Math.
//! Phys. 46 (1967) 440-447; M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976),
//! §4-2 (the cone's development); R. E. Moore, *Interval Analysis* (1966), for the enclosures;
//! N. J. Higham, *Accuracy and Stability of Numerical Algorithms* (2002), §3 (the rounding model).
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`develop_cone_edge`] | (none)  |
//!
//! Deviations: no upstream counterpart. No recursion: the halving runs on an explicit stack of at
//! most `MAX_LEVEL + 1` entries per knot span, and each knot span yields at most `2^MAX_LEVEL` spans.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::blend::fillet_section::certificate::{curve_derivs_over, NurbsCurve};
use crate::blend::fillet_section::interval::{sin_cos_certified, Ivl};
use crate::blend::fillet_section::series::V3;
use crate::develop::chart::Chart;
use crate::develop::edge::{
    bound_sum, cmul, mid_rad, read_pcurve, rounding_floor, scale, FlatSpan, MAX_LEVEL,
};
use crate::develop::DevelopFailure;
use crate::eval::Curve2;
use crate::kernel::Kernel;
use crate::math::Vec2;
use crate::{Result, SolidError};

const OP: &str = "develop::spiral";
/// The derivative order the Hermite remainder takes: the fourth.
const ORDER: usize = 4;
/// The Hermite remainder's denominator: `4!` times the `16` of `max [x (h - x)]^2 = h^4 / 16`.
const HERMITE_DENOMINATOR: f64 = 24.0 * 16.0;

fn fail(failure: DevelopFailure) -> SolidError {
    SolidError::develop(OP, failure)
}

fn not_spline() -> SolidError {
    fail(DevelopFailure::NotSpline)
}

/// The cone's constants, enclosed: `rho(v) = (r0 + v tan a + d cos a) / |sin a|` and the flat
/// angle `phi(u) = -u sin a`.
struct Cone {
    r0: Ivl,
    depth_cos: Ivl,
    tan: Ivl,
    abs_sin: Ivl,
    /// `sin a` (signed), the flat angle's rate per unit u.
    sin: Ivl,
    /// `tan a / |sin a|`, the flat distance's rate per unit v.
    slope: Ivl,
}

impl Cone {
    fn rho(&self, v: Ivl) -> Ivl {
        (self.r0 + v * self.tan + self.depth_cos) / self.abs_sin
    }
}

/// One pcurve knot span's context: the pcurve, its chart and cone, and the v hull of its controls.
struct SpanCtx<'a> {
    pc: &'a NurbsCurve,
    kp: usize,
    vh: Ivl,
    chart: &'a Chart,
    cone: &'a Cone,
    alpha: f64,
    target: f64,
}

/// A piece's verdict: a span proved within the target, or a bound not proved, to halve.
enum Outcome {
    Keep(FlatSpan),
    Halve(f64),
}

/// The enclosure of the control points' v over the pcurve's active controls of knot span `kp`.
fn control_v_hull(pc: &NurbsCurve, kp: usize) -> Result<Ivl> {
    let first = kp.checked_sub(pc.p).ok_or_else(not_spline)?;
    let mut hull: Option<Ivl> = None;
    for i in first..=kp {
        let (Some(&yw), Some(&w)) = (pc.pw.get(4 * i + 1), pc.pw.get(4 * i + 3)) else {
            return Err(not_spline());
        };
        let v = if w == 1.0 {
            Ivl::from(yw)
        } else {
            Ivl::from(yw) / Ivl::from(w)
        };
        hull = Some(match hull {
            None => v,
            Some(h) => h.hull(v),
        });
    }
    hull.ok_or_else(not_spline)
}

/// The (u, v) enclosures of the `k`-th derivative.
fn uv(d: &[V3<Ivl>], k: usize) -> Result<[Ivl; 2]> {
    d.get(k).map(|c| [c.x, c.y]).ok_or_else(not_spline)
}

/// The flat point and rate of the cone at parameter `t`, enclosed, with the radii of the discs
/// holding them.
struct Node {
    p: Vec2,
    p_rad: f64,
    d: Vec2,
    d_rad: f64,
}

fn node(cx: &SpanCtx, t: f64) -> Result<Node> {
    let n = curve_derivs_over(cx.pc, Ivl::from(t), 1, Some(cx.kp))?;
    let [u, v] = uv(&n, 0)?;
    let [u1, v1] = uv(&n, 1)?;
    let cone = cx.cone;
    let rho = cone.rho(v);
    let phi = Ivl::from(0.0) - u * cone.sin;
    let (sn, cs) = sin_cos_certified(phi);
    let p = scale([cs, sn], rho);
    let r = cmul(
        [v1 * cone.slope, rho * (Ivl::from(0.0) - u1 * cone.sin)],
        [cs, sn],
    );
    let (p, p_rad) = mid_rad(p);
    let (d, d_rad) = mid_rad(r);
    Ok(Node { p, p_rad, d, d_rad })
}

/// The Hermite bound of the piece over `[a, b]`: the remainder `h^4 max|F''''| / 384` with the
/// fourth derivative `G e^{i phi}` enclosed from the pcurve's derivatives `d`
/// (`G = rho B4 + 4 rho1 B3 + 6 rho2 B2 + 4 rho3 B1 + rho4`, `B_m` the complete Bell
/// polynomials of `i phi', i phi'', ...`).
fn hermite_bound(cx: &SpanCtx, a: f64, b: f64, d: &[V3<Ivl>]) -> Result<f64> {
    let cone = cx.cone;
    let zero = Ivl::from(0.0);
    let [_, v0] = uv(d, 0)?;
    let rho = cone.rho(v0);
    let [u1, v1] = uv(d, 1)?;
    let [u2, v2] = uv(d, 2)?;
    let [u3, v3] = uv(d, 3)?;
    let [u4, v4] = uv(d, 4)?;
    let (r1, r2, r3, r4) = (
        v1 * cone.slope,
        v2 * cone.slope,
        v3 * cone.slope,
        v4 * cone.slope,
    );
    let p1 = zero - u1 * cone.sin;
    let p2 = zero - u2 * cone.sin;
    let p3 = zero - u3 * cone.sin;
    let p4 = zero - u4 * cone.sin;
    let b1 = [zero, p1];
    let b2 = [zero - p1 * p1, p2];
    let b3 = [zero - Ivl::from(3.0) * p1 * p2, p3 - p1 * p1 * p1];
    let b4 = [
        p1 * p1 * p1 * p1 - Ivl::from(4.0) * p1 * p3 - Ivl::from(3.0) * p2 * p2,
        p4 - Ivl::from(6.0) * p1 * p1 * p2,
    ];
    let g4 = scale(b4, rho);
    let g3 = scale(b3, Ivl::from(4.0) * r1);
    let g2 = scale(b2, Ivl::from(6.0) * r2);
    let g1 = scale(b1, Ivl::from(4.0) * r3);
    let re = g4[0] + g3[0] + g2[0] + g1[0] + r4;
    let im = g4[1] + g3[1] + g2[1] + g1[1];
    let (mre, mim) = (Ivl::from(re.mag()), Ivl::from(im.mag()));
    let m4 = (mre * mre + mim * mim).sqrt().hi;
    let h = Ivl::from(b) - Ivl::from(a);
    Ok((h * h * h * h * Ivl::from(m4) / Ivl::from(HERMITE_DENOMINATOR)).hi)
}

/// The span of knot span `kp` over `[a, b]` if it is proved within the target, else the bound
/// proved there. The bound is the Hermite remainder, the nodes' radii, the rounding floor, and
/// the cubic's rate term `h/4 max|d|` (the Hermite basis's `|h10| + |h11| <= h/4`).
fn piece(cx: &SpanCtx, a: f64, b: f64, level: u32) -> Result<Outcome> {
    let d = curve_derivs_over(cx.pc, Ivl::new(a, b), ORDER, Some(cx.kp))?;
    let [u0, v0] = uv(&d, 0)?;
    let lo = v0.lo.max(cx.vh.lo);
    let hi = v0.hi.min(cx.vh.hi);
    let (worse_v, better_v) = if cx.alpha > 0.0 { (lo, hi) } else { (hi, lo) };
    let um = u0.mid();
    // The radius grows with v for a positive half angle, so the other end is the worse one.
    cx.chart.point([um, better_v])?;
    let worse = cx.chart.point([um, worse_v]);

    let h = Ivl::from(b) - Ivl::from(a);
    let herm = hermite_bound(cx, a, b, &d)?;
    let left = node(cx, a)?;
    let right = node(cx, b)?;
    let size_p = [left.p.x, left.p.y, right.p.x, right.p.y]
        .iter()
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    let size_d = [left.d.x, left.d.y, right.d.x, right.d.y]
        .iter()
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    let floor = rounding_floor(size_p, h.hi, size_d);
    let rate = (h * Ivl::from(0.25 * left.d_rad.max(right.d_rad))).hi;
    let bound = bound_sum(&[herm, left.p_rad.max(right.p_rad), rate, floor]);

    match worse {
        Err(e) if level >= MAX_LEVEL => Err(e),
        Ok(_) if bound.is_finite() && bound <= cx.target => Ok(Outcome::Keep(FlatSpan {
            t: [a, b],
            p: [left.p, right.p],
            d: [left.d, right.d],
            bound,
        })),
        _ => Ok(Outcome::Halve(bound)),
    }
}

/// The image of `pcurve` on the cone of `chart`, over its whole knot range, as cubic Hermite spans
/// each within its `bound` of the developed curve, every bound within `target`. Returns the spans
/// in parameter order and the largest bound.
///
/// # Errors
///
/// `NotFinite` for a `target` that is not above 0; `NotExactClass` for a chart that is not a
/// cone; `NotSpline` for a pcurve the certified class does not read; `BehindApex` and `PastApex`
/// for a point off the cone; `NotCertified` when a span misses `target` at the finest level.
pub fn develop_cone_edge(
    k: &Kernel,
    chart: &Chart,
    pcurve: &Curve2,
    target: f64,
) -> Result<(Vec<FlatSpan>, f64)> {
    if !(target > 0.0) {
        return Err(fail(DevelopFailure::NotFinite));
    }
    let Some((r0, alpha)) = chart.cone() else {
        return Err(fail(DevelopFailure::NotExactClass));
    };
    let pc = read_pcurve(pcurve)?;
    let (sin, cos) = sin_cos_certified(Ivl::from(alpha));
    let tan = sin / cos;
    let abs_sin = if alpha > 0.0 {
        sin
    } else {
        Ivl::from(0.0) - sin
    };
    if !(abs_sin.lo > 0.0 && cos.lo > 0.0) {
        return Err(fail(DevelopFailure::HalfAngle { half_angle: alpha }));
    }
    let cone = Cone {
        r0: Ivl::from(r0),
        depth_cos: Ivl::from(chart.depth()) * cos,
        tan,
        abs_sin,
        sin,
        slope: tan / abs_sin,
    };

    let mut spans = Vec::new();
    let mut largest = 0.0_f64;
    for kp in pc.p..pc.n {
        let (Some(&a0), Some(&b0)) = (pc.u.get(kp), pc.u.get(kp + 1)) else {
            return Err(not_spline());
        };
        if !(a0 < b0) {
            continue;
        }
        let cx = SpanCtx {
            pc: &pc,
            kp,
            vh: control_v_hull(&pc, kp)?,
            chart,
            cone: &cone,
            alpha,
            target,
        };
        let mut stack = vec![(a0, b0, 0_u32)];
        while let Some((a, b, level)) = stack.pop() {
            k.check_cancelled(OP)?;
            match piece(&cx, a, b, level)? {
                Outcome::Keep(span) => {
                    largest = largest.max(span.bound);
                    spans.push(span);
                }
                Outcome::Halve(bound) => {
                    let m = 0.5 * (a + b);
                    if level >= MAX_LEVEL || !(a < m && m < b) {
                        return Err(fail(DevelopFailure::NotCertified {
                            t: [a, b],
                            bound,
                            target,
                        }));
                    }
                    stack.push((m, b, level + 1));
                    stack.push((a, m, level + 1));
                }
            }
        }
    }
    if spans.is_empty() {
        return Err(not_spline());
    }
    Ok((spans, largest))
}

#[cfg(test)]
#[path = "spiral_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
