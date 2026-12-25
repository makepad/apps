//! The exact surface of a constant round whose spine is a plane conic (opt-in, not
//! upstream): the spine as rational quadratic segments lying on both offsets, the contacts
//! and the ball's arc between them as Bernstein polynomials in the spine's parameter, and
//! the round as the rational B-spline surface they make.
//!
//! The nodal quartic of two offsets touching at one point is swept the same way, as
//! rational quartic segments.
//!
//! Not in the pinned upstream: the SolidCraft fork's `source/SMLib/src/SmFilletExact.cpp`
//! and `source/SMLib/inc/SmFilletSolver.h` (tangency-labs/smlib@0061c41, with the conic-pair
//! dispatch of tangency-labs/smlib@1b5f1e7 and the nodal quartic and conic span direction
//! of tangency-labs/smlib@dda3b5d), behind
//! [`UpstreamFixes::fillet_exact_round_classes`](crate::kernel::UpstreamFixes::fillet_exact_round_classes)
//! (WR-669).
//!
//! | Rust                                   | Fork                                              |
//! |----------------------------------------|---------------------------------------------------|
//! | `spine_geom::calc_rational_spine_fillet_geom` | `SmFilletSolver::CalcRationalSpineFilletGeom`     |
//! | `Poly`, `VPoly`, `Segment` (private)   | `sm_Poly`, `sm_VPoly`, `sm_Segment`               |
//! | `binom`, `elevate`, `mul`, `add`, `scale`, `eval`, `split` (private) | `sm_Binom`, `sm_Elevate`, `sm_Mul`, `sm_Add`, `sm_Scale`, `sm_Eval`, `sm_Split` |
//! | `v_const`, `v_add`, `v_mul`, `v_scale`, `dot`, `dot_const`, `v_eval` (private) | `sm_VConst`, `sm_VAdd`, `sm_VMul`, `sm_VScale`, `sm_Dot`, `sm_DotConst`, `sm_VEval` |
//! | `Contact`, `contact_of` (private)      | `sm_Contact`, `sm_ContactOf`                      |
//! | `round_rows` (private)                 | `sm_RoundRows`                                    |
//! | `ConicKind`, `Conic`, `plane_section`, `conic_point`, `conic_param`, `conic_segment` (private) | `sm_ConicKind`, `sm_Conic`, `sm_PlaneSection`, `sm_ConicPoint`, `sm_ConicParam`, `sm_ConicSegment` |
//! | `nodal_quartic`, `NodalArc` (private)  | `sm_NodalQuartic` (its out-params)                |
//! | `bil` (private)                       | `sm_NodalQuartic`'s `bil` lambda                  |
//!
//! Failures (#15034): [`BlendFailure::SectionNotConic`],
//! [`BlendFailure::NodalArcUnavailable`], [`BlendFailure::CurveProjectionEmpty`],
//! [`BlendFailure::RationalWeightsUnavailable`] and
//! [`BlendFailure::RationalRoundOutOfTolerance`] carry their measurements;
//! [`BlendFailure::InputMissing`] names caller inputs. Defects explain a zero nodal
//! gradient excluded by classification, the
//! rejection of a pure cross-term tangent cone with two real branches, or a successful
//! order-1 evaluation missing its promised derivative. Impossible checks are deleted:
//! branch choices have two values, builders supply nonempty positive-degree rows,
//! segment spans iterate consecutive knots, and the two rails are built as an array.
//!
//! Deviations:
//! - **A chamfer's two offsets (not the fork, #2950).** `round_rows` takes the spine's offset
//!   from each face: the fork takes one, so an unequal chamfer's rail missed its face.
//! - **Out-params.** `sm_NodalQuartic` returns its construction and branch tangents.
//!   The polynomial helpers return their results; `sm_RoundRows` returns
//!   its rows.
//! - **Storing.** The surface, rails and spine are built first and stored together; the
//!   fork stores the surface and rails before it builds the spine, so a failure of the
//!   spine's `CreateCanonical` leaves them stored before the error propagates (the
//!   fillet operation fails either way).
//! - **Segment count bounded.** A non-finite span, or one needing more than
//!   [`MAX_SPINE_SEGMENTS`] segments, is `SM_ERR` (the fork's `ULONG` conversion of a
//!   non-finite count is undefined and a huge one exhausts memory); geometry never gets
//!   near it (a hyperbola's parameter is an `asinh`).
//! - **Where the edge's middle lies on an ellipse (not the fork's, #18824).** The spine
//!   runs from the trace's first centre to its last the way round an ellipse that passes the
//!   edge's middle. The fork read the middle off the ellipse by its angle about the
//!   ellipse's centre, in the ellipse's plane; here it is read by its angle round the
//!   cylinder's or cone's axis (`ellipse_param_about_axis`), which the edge and the spine
//!   share. A chamfer whose ball nearly fills a 1 mm round has a spine ellipse 0.07 mm
//!   across, its plane 0.97 mm off the edge along a tilted axis: the fork's reading put the
//!   middle outside the short arc, and the round ran the long way round, its rails off
//!   their faces.
//! - No recursion: the weight-positivity halving is the fork's work list (left half
//!   first), at most 6 levels deep, as the fork bounds it.
//! - **Nodal arithmetic.** The nodal quartic is constructed directly in Bernstein form
//!   on each segment, from the cone direction's symmetric bilinear polar form. Its
//!   homogeneous quartic is never expanded in powers and converted back: that lost
//!   precision by cancellation near the last end. This changes its numerics for
//!   correctness; the rational construction and its degree are unchanged.
//! - **Conic arithmetic.** The quadric is restricted in the cutting plane's local
//!   principal frame. Its coefficients and centred constant follow directly from
//!   the rotational quadratic form, avoiding cancellation on shallow cones.

use crate::math::det;
use std::collections::VecDeque;

#[cfg(test)]
use crate::blend::fillet_exact::class::BlendSpine;
use crate::blend::fillet_exact::class::{BlendQuadric, ExactBlend, QuadricKind};
use crate::curve::curve::Curve;
use crate::error::blend::{BlendFailure, NodalArc as NodalArcReason, SectionShape, WeightStep};
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::vector2d::Point2;
use crate::kernel::Kernel;
#[cfg(test)]
use crate::math::PI;
use crate::math::{max2, min2, Point3, Vec3, BIG_DOUBLE, EFF_ZERO};
use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};
use crate::nurbs::b_spline_surface::{
    BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData, SurfParamType,
};
use crate::surface::surface::Surface;

/// The operation this module's failures name.
pub const OP: &str = "blend::fillet_exact::rational";

/// The most spine segments a conic is cut into before the weights are made positive.
pub const MAX_SPINE_SEGMENTS: f64 = 1.0e5;

/// `sm_Poly`: a polynomial by its Bernstein coefficients on `[0, 1]`.
type Poly = Vec<f64>;

/// `sm_VPoly`: three polynomials, a vector's coordinates.
#[derive(Debug, Clone, Default)]
pub(crate) struct VPoly {
    a: [Poly; 3],
}

/// `sm_Segment`: a rational Bezier segment, homogeneous `(M, w)`.
#[derive(Debug, Clone, Default)]
pub struct Segment {
    m: VPoly,
    w: Poly,
}

/// Coefficient `i` (the fork's `[i]`, always in range where it reads).
fn at(p: &[f64], i: usize) -> f64 {
    p.get(i).copied().unwrap_or(0.0)
}

/// Sets coefficient `i` (the fork's `[i] =`).
fn put(p: &mut [f64], i: usize, v: f64) {
    if let Some(x) = p.get_mut(i) {
        *x = v;
    }
}

/// `x > 0.0` (`!positive` is the fork's `!( x > 0.0 )`, true for NaN).
pub fn positive(x: f64) -> bool {
    x.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater)
}

/// The degree of `p` (`size() - 1`, `0` for none).
fn degree(p: &[f64]) -> usize {
    p.len().saturating_sub(1)
}

/// `sm_Binom`.
fn binom(n: usize, k: usize) -> f64 {
    let mut d = 1.0;
    for i in 1..=k {
        // n - k + i as the fork's int arithmetic (k <= n here)
        let f = (n + i).saturating_sub(k) as f64;
        d = d * f / i as f64;
    }
    d
}

/// `sm_Elevate`: `p` degree-elevated to `to`.
fn elevate(p: &[f64], to: usize) -> Poly {
    let mut sp: Poly = p.to_vec();
    while !sp.is_empty() && degree(&sp) < to {
        let n = degree(&sp);
        let mut q = vec![0.0; n + 2];
        put(&mut q, 0, at(&sp, 0));
        put(&mut q, n + 1, at(&sp, n));
        for i in 1..=n {
            let f = i as f64 / (n + 1) as f64;
            put(&mut q, i, f * at(&sp, i - 1) + (1.0 - f) * at(&sp, i));
        }
        sp = q;
    }
    sp
}

/// `sm_Mul`.
fn mul(a: &[f64], b: &[f64]) -> Poly {
    let (m, n) = (degree(a), degree(b));
    let mut c = vec![0.0; m + n + 1];
    for (i, &ai) in a.iter().enumerate() {
        for (j, &bj) in b.iter().enumerate() {
            if let Some(cij) = c.get_mut(i + j) {
                *cij += binom(m, i) * binom(n, j) / binom(m + n, i + j) * ai * bj;
            }
        }
    }
    c
}

/// `sm_Add(crA, crB, dB)`: `a + db b`.
fn add(a: &[f64], b: &[f64], db: f64) -> Poly {
    let n = a.len().max(b.len()).saturating_sub(1);
    let mut sa = elevate(a, n);
    let sb = elevate(b, n);
    for (x, &y) in sa.iter_mut().zip(sb.iter()) {
        *x += db * y;
    }
    sa
}

/// `sm_Scale`.
fn scale(a: &[f64], d: f64) -> Poly {
    a.iter().map(|&x| x * d).collect()
}

/// `sm_Eval`: de Casteljau at `t`.
fn eval(p: &[f64], t: f64) -> f64 {
    let mut s: Poly = p.to_vec();
    let len = s.len();
    for k in 1..len {
        for i in 0..len - k {
            let v = (1.0 - t) * at(&s, i) + t * at(&s, i + 1);
            put(&mut s, i, v);
        }
    }
    at(&s, 0)
}

/// `sm_Split`: the halves of a polynomial (de Casteljau at 1/2).
fn split(p: &[f64]) -> (Poly, Poly) {
    let n = p.len();
    let mut s: Poly = p.to_vec();
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    if n == 0 {
        return (l, r);
    }
    put(&mut l, 0, at(&s, 0));
    put(&mut r, n - 1, at(&s, n - 1));
    for k in 1..n {
        for i in 0..n - k {
            let v = 0.5 * (at(&s, i) + at(&s, i + 1));
            put(&mut s, i, v);
        }
        put(&mut l, k, at(&s, 0));
        put(&mut r, n - 1 - k, at(&s, n - 1 - k));
    }
    (l, r)
}

/// `sm_Const`.
fn konst(d: f64) -> Poly {
    vec![d]
}

/// `sm_VConst`.
fn v_const(v: Vec3) -> VPoly {
    VPoly {
        a: [konst(v.x), konst(v.y), konst(v.z)],
    }
}

/// `sm_VAdd(crA, crB, dB)`.
fn v_add(a: &VPoly, b: &VPoly, db: f64) -> VPoly {
    let [a0, a1, a2] = &a.a;
    let [b0, b1, b2] = &b.a;
    VPoly {
        a: [add(a0, b0, db), add(a1, b1, db), add(a2, b2, db)],
    }
}

/// `sm_VMul`.
fn v_mul(a: &VPoly, b: &[f64]) -> VPoly {
    let [a0, a1, a2] = &a.a;
    VPoly {
        a: [mul(a0, b), mul(a1, b), mul(a2, b)],
    }
}

/// `sm_VScale`.
fn v_scale(a: &VPoly, d: f64) -> VPoly {
    let [a0, a1, a2] = &a.a;
    VPoly {
        a: [scale(a0, d), scale(a1, d), scale(a2, d)],
    }
}

/// `sm_Dot`.
pub(crate) fn dot(a: &VPoly, b: &VPoly) -> Poly {
    let [a0, a1, a2] = &a.a;
    let [b0, b1, b2] = &b.a;
    add(&add(&mul(a0, b0), &mul(a1, b1), 1.0), &mul(a2, b2), 1.0)
}

/// `sm_DotConst`.
fn dot_const(a: &VPoly, v: Vec3) -> Poly {
    let [a0, a1, a2] = &a.a;
    add(
        &add(&scale(a0, v.x), &scale(a1, v.y), 1.0),
        &scale(a2, v.z),
        1.0,
    )
}

/// `sm_VEval`.
fn v_eval(a: &VPoly, t: f64) -> Point3 {
    let [a0, a1, a2] = &a.a;
    Point3::new(eval(a0, t), eval(a1, t), eval(a2, t))
}

/// `sm_Contact`: the contact of the ball with one face along a spine segment, the unit
/// direction from the centre to it `E / D`. `bw`: `D` is the spine's own weight (or 1).
#[derive(Debug, Clone)]
struct Contact {
    e: VPoly,
    d: Poly,
    bw: bool,
    plane: bool,
}

/// `sm_ContactOf(crO, dContact, crS)`.
fn contact_of(o: &BlendQuadric, contact: f64, s: &Segment) -> Contact {
    let ds = contact * o.side;
    // V = M - p w
    let v = v_add(&s.m, &v_mul(&v_const(o.point), &s.w), -1.0);
    match o.kind {
        QuadricKind::Plane => Contact {
            e: v_const(o.dir * contact),
            d: konst(1.0),
            bw: true,
            plane: true,
        },
        QuadricKind::Sphere => Contact {
            e: v_scale(&v, ds / o.radius),
            d: s.w.clone(),
            bw: true,
            plane: false,
        },
        QuadricKind::Cylinder => {
            let h = dot_const(&v, o.dir);
            let r = v_add(&v, &v_mul(&v_const(o.dir), &h), -1.0);
            Contact {
                e: v_scale(&r, ds / o.radius),
                d: s.w.clone(),
                bw: true,
                plane: false,
            }
        }
        // SM_BQ_CONE (the fork's default): n = ((V - H d) cos^2 a - H d sin^2 a) / (H sin a)
        _ => {
            let (c, sn) = (det::cos(o.angle), det::sin(o.angle));
            let h = dot_const(&v, o.dir);
            let r = v_add(&v, &v_mul(&v_const(o.dir), &h), -1.0);
            let n = v_add(&v_scale(&r, c * c), &v_mul(&v_const(o.dir), &h), -sn * sn);
            Contact {
                e: v_scale(&n, ds),
                d: scale(&h, sn),
                bw: false,
                plane: false,
            }
        }
    }
}

/// `sm_RoundRows(crA, crB, crS, dR, bArc, rX, rW)`: the homogeneous rows `(X, W)` of the
/// round over one spine segment from contact `a` to contact `b`: three for the ball's arc
/// (the rational quadratic through the meeting point of its end tangents, weights
/// `2 G L`, `G L`, `Da Db L` with `G = Da Db (1 + cos)`), two for a chamfer's line. Face
/// `a` is a plane, sphere or cylinder when either is. `radii` are the spine's offsets from
/// `a` and `b`: the ball's radius twice for an arc; a chamfer's two (the fork takes one).
fn round_rows(
    a: &Contact,
    b: &Contact,
    s: &Segment,
    radii: [f64; 2],
    arc: bool,
) -> (Vec<VPoly>, Vec<Poly>) {
    let [ra, rb] = radii;
    let mut rx = Vec::new();
    let mut rw = Vec::new();
    // contact numerators: A over w (bW) or w Da
    let num = |c: &Contact, r: f64| {
        if c.plane {
            v_add(&s.m, &v_mul(&c.e, &s.w), r)
        } else if c.bw {
            v_add(&s.m, &c.e, r)
        } else {
            v_add(&v_mul(&s.m, &c.d), &v_mul(&c.e, &s.w), r)
        }
    };
    let na = num(a, ra);
    let nb = num(b, rb);
    if !arc {
        // a chamfer: the line from contact to contact, each row over its own denominator
        rx.push(na);
        rw.push(if a.bw { s.w.clone() } else { mul(&s.w, &a.d) });
        rx.push(nb);
        rw.push(if b.bw { s.w.clone() } else { mul(&s.w, &b.d) });
        return (rx, rw);
    }
    let dadb = mul(&a.d, &b.d);
    let g = add(&dadb, &dot(&a.e, &b.e), 1.0);
    // r w (Ea Db + Eb Da), the middle row's offset from G M
    let mid = v_mul(
        &v_add(&v_mul(&a.e, &b.d), &v_mul(&b.e, &a.d), 1.0),
        &scale(&s.w, ra),
    );
    if a.bw {
        // L = w
        rx.push(v_scale(&v_mul(&na, &g), 2.0));
        rw.push(scale(&mul(&g, &s.w), 2.0));
        rx.push(v_add(&v_mul(&s.m, &g), &mid, 1.0));
        rw.push(mul(&g, &s.w));
        if b.bw {
            rx.push(v_mul(&nb, &dadb));
        } else {
            rx.push(v_mul(&nb, &a.d));
        }
        rw.push(mul(&dadb, &s.w));
    } else {
        // both cones: L = w Da
        rx.push(v_scale(&v_mul(&na, &g), 2.0));
        rw.push(scale(&mul(&mul(&g, &s.w), &a.d), 2.0));
        rx.push(v_mul(&v_add(&v_mul(&s.m, &g), &mid, 1.0), &a.d));
        rw.push(mul(&mul(&g, &s.w), &a.d));
        let da2 = mul(&a.d, &a.d);
        rx.push(v_mul(&nb, &da2));
        rw.push(mul(&mul(&da2, &b.d), &s.w));
    }
    (rx, rw)
}

/// `sm_ConicKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConicKind {
    /// `C + cos t A1 + sin t A2`.
    Ellipse,
    /// `C + s (cosh t A1 + sinh t A2)` on the branch `s`.
    Hyperbola,
    /// `C + t A2 + t^2 A1`.
    Parabola,
}

/// `sm_Conic`: ellipse `C + cos t A1 + sin t A2`, hyperbola `C + s (cosh t A1 + sinh t A2)`
/// on the branch `s = +-1`, parabola `C + t A2 + t^2 A1`.
#[derive(Debug, Clone, Copy)]
pub struct Conic {
    /// Which conic.
    pub kind: ConicKind,
    /// The centre `C` (a parabola's vertex).
    pub c: Point3,
    /// The axis `A1`.
    pub a1: Vec3,
    a2: Vec3,
    /// A hyperbola's branch `s = +-1`.
    pub branch: f64,
}

/// `sm_PlaneSection(crPoint, crNormal, crQ, rConic)`: the conic in which the plane through
/// `point` with unit `normal` meets the quadric `q`.
///
/// In the principal frame, with `p = q.point - point`, the restriction is
/// `R (x-pu)^2 + L (y-pv)^2 - 2 B pn (y-pv) + N pn^2 - k0`.
/// Here `L = R t² + H s²`, `B = (H-R) st`, `N = R s² + H t²`,
/// and `s²+t² = 1`. Thus `L N - B² = R H`: completing the square gives
/// the centred constant `R H pn²/L - k0` directly, without a matrix eigensolve.
///
/// # Errors
///
/// As [`plane_section_near`].
pub fn plane_section(point: Point3, normal: Vec3, q: &BlendQuadric) -> Result<Conic> {
    plane_section_near(point, normal, q, point)
}

/// The frame a plane's section of a rotational quadric is diagonal in, and the section's
/// coefficients in it, shared by [`plane_section_near`] and [`AnchoredSection`].
#[derive(Debug, Clone, Copy)]
struct SectionFrame {
    /// The plane's unit normal.
    normal: Vec3,
    /// The principal direction square to the quadric's axis.
    u: Vec3,
    /// The principal direction in the plane of the axis and the normal.
    v: Vec3,
    /// The radial coefficient R.
    radial: f64,
    /// The axial coefficient H.
    axial: f64,
    /// The quadric's constant.
    k0: f64,
    /// The axis along `v`.
    s: f64,
    /// The axis along the normal.
    t: f64,
    /// The coefficient along `u`, R.
    l0: f64,
    /// The coefficient along `v`, `R t^2 + H s^2`.
    l1: f64,
    /// The cross term `(H - R) s t`.
    coupling: f64,
}

/// The [`SectionFrame`] of the plane with `normal` through `q`.
///
/// # Errors
///
/// [`BlendFailure::SectionNotConic`] for a quadric without a rotational form; unitisation
/// errors on degenerate directions.
#[allow(clippy::many_single_char_names)]
fn section_frame(normal: Vec3, q: &BlendQuadric) -> Result<SectionFrame> {
    // A rotational quadric has radial coefficient R and axial coefficient H.
    // Use the cutting plane's principal directions: u perpendicular to the
    // quadric's axis, v in the plane containing that axis and the plane normal.
    // Its restriction is diagonal in this frame, even on a shallow cone.
    let normal = normal.unitize()?;
    let (axis, radial, axial, k0) = match q.kind {
        QuadricKind::Sphere => (normal, 1.0, 1.0, q.radius * q.radius),
        QuadricKind::Cylinder => (q.dir.unitize()?, 1.0, 0.0, q.radius * q.radius),
        QuadricKind::Cone => {
            let (sin, cos) = det::sin_cos(q.angle);
            (q.dir.unitize()?, cos * cos, -sin * sin, 0.0)
        }
        _ => {
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionNotConic {
                    reason: SectionShape::NoQuadraticForm,
                    quadratic_scale: 0.0,
                    discriminant: None,
                    centered_value: None,
                },
            ))
        }
    };
    // The principal direction u is square to the axis and in the plane. It is built from
    // the axis's in-plane part `axis - (axis . n) n`, not from `n x axis`. Either has an
    // absolute rounding error of about 1e-16, so a part of length l has its direction to
    // 1e-16 / l. But u = -(part / l) x n is square to the part up to 1e-16 whatever l is
    // (the part's own error is along the part's perpendicular, which u is not), and the
    // section's coefficients assume `axis . u = 0`. Reading u from `n x axis` instead left
    // `axis . u` at 1e-16 / l: a plane square to the axis up to rounding gave an arbitrary u
    // and a different conic. Below `EFF_ZERO` the part is rounding noise: the plane is square
    // to the axis, any in-plane direction is principal (a circle), and u is chosen from the
    // plane alone. The section is then the circle of the axis taken square to the plane, off
    // by at most `EFF_ZERO` times the distance to the quadric's point, which the exact checks
    // of the round refuse where it matters.
    let in_plane = axis - normal * axis.dot(normal);
    let u = match in_plane.length_and_unit() {
        Some((length, direction)) if length > EFF_ZERO => (direction * -1.0).cross(normal),
        _ => {
            // A plane square to the axis cuts a circle: either in-plane direction
            // is principal. Choose the coordinate least aligned with its normal.
            let seed = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
                Vec3::new(1.0, 0.0, 0.0)
            } else if normal.y.abs() <= normal.z.abs() {
                Vec3::new(0.0, 1.0, 0.0)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            normal.cross(seed)
        }
    }
    .unitize()?;
    let v = normal.cross(u).unitize()?;
    let (s, t) = (axis.dot(v), axis.dot(normal));
    let (l0, l1) = (radial, radial * t * t + axial * s * s);
    let coupling = (axial - radial) * s * t;
    Ok(SectionFrame {
        normal,
        u,
        v,
        radial,
        axial,
        k0,
        s,
        t,
        l0,
        l1,
        coupling,
    })
}

/// [`plane_section`] anchored near `near`: when `L` is below `EFF_ZERO * dscale` (a
/// near-parabolic section, e.g. a shallow cone cut parallel to a generator), the small-`L`
/// linearization expands `(y - pv)^2` around `near` projected onto the plane instead of
/// around `point`, so the dropped `L y^2` remainder stays local to `near` and does not depend
/// on where `point` lies in the plane (#25714).
///
/// # Errors
///
/// [`BlendFailure::SectionNotConic`] when the plane and quadric do not meet in a conic, or
/// unitisation errors on degenerate directions.
#[allow(clippy::many_single_char_names)]
pub fn plane_section_near(
    point: Point3,
    normal: Vec3,
    q: &BlendQuadric,
    near: Point3,
) -> Result<Conic> {
    let SectionFrame {
        normal,
        u,
        v,
        radial,
        axial,
        k0,
        s,
        t,
        l0,
        l1,
        coupling,
    } = section_frame(normal, q)?;
    let p = q.point - point;
    let (pu, pv, pn) = (p.dot(u), p.dot(v), p.dot(normal));
    let dscale = max2(l0.abs(), l1.abs());
    if dscale <= 0.0 || l0 <= EFF_ZERO * dscale {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionNotConic {
                reason: SectionShape::NoQuadraticForm,
                quadratic_scale: dscale,
                discriminant: None,
                centered_value: None,
            },
        ));
    }
    if l1.abs() <= EFF_ZERO * dscale {
        // Project `near` onto the plane so the small-l1 linearization expands
        // `(y - pv)^2 = y^2 - 2 pv y + pv^2` locally around `near`: this keeps the
        // constant (l1 pv^2) and linear (-2 l1 pv y) terms for a distant cone apex (#25714)
        // while keeping the dropped remainder `l1 y^2` local to `near` and invariant to
        // sliding `point` along the plane.
        let anchor = near - normal * (near - point).dot(normal);
        let p = q.point - anchor;
        let (pu, pv, pn) = (p.dot(u), p.dot(v), p.dot(normal));
        let linear = coupling * pn;
        // `linear` is a length (a dimensionless coefficient times `pn`), `dscale` a
        // dimensionless one. The rounding of `linear` is that of `coupling * pn`, so the
        // bound is relative to `pn` and the quadric's radius, not to where `point` lies
        // within the plane (`pu`, `pv`): sliding it along the plane leaves the section,
        // and so its kind, unchanged.
        let extent = max2(pn.abs(), k0.sqrt());
        if linear.abs() <= EFF_ZERO * dscale * extent {
            // R x^2 + (N pn^2 - k0) = 0: no real roots, or one/two lines.
            let constant = (radial * s * s + axial * t * t) * pn * pn - k0;
            let discriminant = -4.0 * radial * constant;
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionNotConic {
                    reason: if discriminant < 0.0 {
                        SectionShape::Empty
                    } else {
                        SectionShape::Lines
                    },
                    quadratic_scale: dscale,
                    discriminant: Some(discriminant),
                    centered_value: None,
                },
            ));
        }
        let l1_pv = if l1 == 0.0 { 0.0 } else { l1 * pv };
        let (linear_eff, l1_pv_sq) = if (linear + l1_pv).abs() > 0.5 * linear.abs() {
            (linear + l1_pv, l1_pv * pv)
        } else {
            (linear, 0.0)
        };
        let normal_coefficient = radial * s * s + axial * t * t;
        let vertex = pv + (normal_coefficient * pn * pn - k0 - l1_pv_sq) / (2.0 * linear_eff);
        return Ok(Conic {
            kind: ConicKind::Parabola,
            c: anchor + u * pu + v * vertex,
            a1: v * (radial / (2.0 * linear_eff)),
            a2: u,
            branch: 1.0,
        });
    }
    let c = point + u * pu + v * (pv + coupling * pn / l1);
    // The Schur complement of the v coefficient is R H / l1. Read the
    // centred constant from it, without subtracting squared apex coordinates
    // or subtracting the distant centre from the apex in world coordinates.
    let q0 = radial * axial * pn * pn / l1 - k0;
    let (d0, d1) = (-q0 / l0, -q0 / l1);
    let (kind, a1, a2) = if d0 > 0.0 && d1 > 0.0 {
        (ConicKind::Ellipse, u * d0.sqrt(), v * d1.sqrt())
    } else if d0 > 0.0 {
        (ConicKind::Hyperbola, u * d0.sqrt(), v * (-d1).sqrt())
    } else if d1 > 0.0 {
        (ConicKind::Hyperbola, v * d1.sqrt(), u * (-d0).sqrt())
    } else {
        // At q0 = 0 a definite form is a point; an indefinite form is two lines.
        let reason = if q0 == 0.0 {
            if (l0 > 0.0) == (l1 > 0.0) {
                SectionShape::Point
            } else {
                SectionShape::Lines
            }
        } else {
            SectionShape::Empty
        };
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionNotConic {
                reason,
                quadratic_scale: dscale,
                discriminant: None,
                centered_value: Some(q0),
            },
        ));
    };
    Ok(Conic {
        kind,
        c,
        a1,
        a2,
        branch: 1.0,
    })
}

/// `sm_ConicPoint`.
pub fn conic_point(k: &Conic, t: f64) -> Point3 {
    match k.kind {
        ConicKind::Ellipse => k.c + k.a1 * det::cos(t) + k.a2 * det::sin(t),
        ConicKind::Hyperbola => k.c + (k.a1 * det::cosh(t) + k.a2 * det::sinh(t)) * k.branch,
        ConicKind::Parabola => k.c + k.a2 * t + k.a1 * (t * t),
    }
}

/// `sm_ConicParam`: the conic's parameter of a point on it (or near it).
pub fn conic_param(k: &Conic, x: Point3) -> f64 {
    let d = x - k.c;
    let px = d.dot(k.a1) / k.a1.dot(k.a1);
    let py = d.dot(k.a2) / k.a2.dot(k.a2);
    match k.kind {
        ConicKind::Ellipse => det::atan2(py, px),
        ConicKind::Hyperbola => det::asinh(py * k.branch),
        ConicKind::Parabola => py,
    }
}

/// The parameter of an ellipse `k` on the plane through `at` with unit normal `normal`, a
/// section of `q`, the offset of `face`, that `x` stands at round `q`'s axis: `x` moved
/// along a cylinder's or cone's axis onto the plane, and the conic's point on the half-line
/// to it from where the axis crosses the plane (both keep the angle about the axis, which
/// the conic's points, the faces' and their edges' share). A cylinder offset past its axis
/// (a ball larger than a convex face's radius) lies the other way round it, its `side`
/// turned: there the ball's centre is half a turn from its contact, and `x` is read on the
/// half-line the other way. Not the fork's, which read `x` off the conic about
/// its centre: a point of the edge, far from a small conic against its size, reads there at
/// an angle that has nothing to do with where it lies round the axis. Of another quadric,
/// and of an axis along the plane, `x` is read about the conic's centre
/// ([`conic_param`]).
///
/// # Errors
/// [`BlendFailure::ExactBlendAxisCannotPlaceEdge`], a check of the caller's input with status
/// `SM_ERR`, when the half-line has no direction (`x` on the axis) or does not cross the
/// conic ahead of the axis (the axis crosses the plane outside it, which a plane section of
/// the axis's own cylinder or cone never does): the exact blend given is then not the one of
/// the edge, the way round is unknown, and is not read about the conic's centre instead.
pub fn ellipse_param_about_axis(
    k: &Conic,
    at: Point3,
    normal: Vec3,
    q: &BlendQuadric,
    face: &BlendQuadric,
    x: Point3,
) -> Result<f64> {
    let along = q.dir.dot(normal);
    if !matches!(q.kind, QuadricKind::Cylinder | QuadricKind::Cone) || along.abs() <= EFF_ZERO {
        return Ok(conic_param(k, x));
    }
    let axis_at = q.point + q.dir * ((at - q.point).dot(normal) / along);
    let moved = x - q.dir * ((x - at).dot(normal) / along);
    // in the ellipse's own coordinates, where it is the unit circle
    let coords = |p: Point3| {
        let d = p - k.c;
        (d.dot(k.a1) / k.a1.dot(k.a1), d.dot(k.a2) / k.a2.dot(k.a2))
    };
    let (a0, a1) = coords(axis_at);
    let (m0, m1) = coords(moved);
    let turned = q.kind == QuadricKind::Cylinder
        && face.kind == QuadricKind::Cylinder
        && q.side != face.side;
    let way = if turned { -1.0 } else { 1.0 };
    let (w0, w1) = (way * (m0 - a0), way * (m1 - a1));
    let ww = w0 * w0 + w1 * w1;
    let aw = a0 * w0 + a1 * w1;
    let disc = aw * aw - ww * (a0 * a0 + a1 * a1 - 1.0);
    // in the conic's unit-circle coordinates, a half-line shorter than the kernel's zero
    // has no direction
    let length = ww.sqrt();
    if length <= EFF_ZERO || disc < 0.0 {
        return Err(SolidError::blend(
            OP,
            BlendFailure::ExactBlendAxisCannotPlaceEdge {
                length,
                discriminant: disc,
                crossing: None,
            },
        ));
    }
    // the half-line's own crossing, ahead of the axis
    let mu = (disc.sqrt() - aw) / ww;
    if !positive(mu) {
        return Err(SolidError::blend(
            OP,
            BlendFailure::ExactBlendAxisCannotPlaceEdge {
                length,
                discriminant: disc,
                crossing: Some(mu),
            },
        ));
    }
    Ok(det::atan2(a1 + mu * w1, a0 + mu * w0))
}

/// `sm_ConicSegment`: one rational quadratic segment of the conic from `t0` to `t1`.
pub fn conic_segment(k: &Conic, t0: f64, t1: f64) -> Segment {
    let p0 = conic_point(k, t0);
    let p2 = conic_point(k, t1);
    let tm = 0.5 * (t0 + t1);
    let h = 0.5 * (t1 - t0);
    let mut w = 1.0;
    let p1 = match k.kind {
        ConicKind::Ellipse => {
            w = det::cos(h);
            k.c + (k.a1 * det::cos(tm) + k.a2 * det::sin(tm)) * (1.0 / w)
        }
        ConicKind::Hyperbola => {
            w = det::cosh(h);
            k.c + (k.a1 * det::cosh(tm) + k.a2 * det::sinh(tm)) * (k.branch / w)
        }
        // P(t0) + (t1 - t0)/2 P'(t0)
        ConicKind::Parabola => p0 + (k.a2 + k.a1 * (2.0 * t0)) * h,
    };
    let ap = [p0, p1 * w, p2];
    Segment {
        m: VPoly {
            a: [
                ap.iter().map(|p| p.x).collect(),
                ap.iter().map(|p| p.y).collect(),
                ap.iter().map(|p| p.z).collect(),
            ],
        },
        w: vec![1.0, w, 1.0],
    }
}

/// How far a central conic's spine segments may be from their own size before they are built
/// from an [`AnchoredSection`] instead (#28718): [`Conic::construction_ratio`] above it.
///
/// Built about the centre, a segment's points carry rounding at the conic's size, `ratio`
/// times the spine's, while the exact check of the spine on the faces' offsets allows rounding
/// at the spine's size. Measured on a cone cut near a generator (the test
/// `a_plane_all_but_parallel_to_a_cones_generator_has_segments_the_exact_check_accepts`), they
/// use 0.10 of the check at ratio 4, 0.30 at 14 and 0.33 at 40, and fail from about 130; the
/// anchored segments use at most 0.05 at every ratio. At 16 the central segments that stay
/// keep two thirds of the check in hand, and every conic round of the fillet suites, ratio
/// 6.4 at most, keeps the segments it had.
pub const ANCHOR_RATIO: f64 = 16.0;

impl Conic {
    /// The size of the conic's construction against `size`, the size of the spine built from
    /// it (the largest coordinate size of its points): `(|C| + |A1| + |A2|) / size`, the
    /// rounding of its points against what the spine's own coordinates carry (see
    /// [`ANCHOR_RATIO`]).
    #[must_use]
    pub fn construction_ratio(&self, size: f64) -> f64 {
        ((self.c - Point3::ZERO).length() + self.a1.length() + self.a2.length()) / size
    }
}

/// A plane's section of a rotational quadric written about an anchor in the plane (#28718),
/// for a central conic whose centre lies far from the spine built from it: in the plane's
/// principal frame `(u, v)` of [`plane_section_near`], its origin at the anchor and the
/// quadric's point at `(pu, pv, pn)` from it,
/// `F(x, y) = R (x - pu)^2 + L (y - pv)^2 - 2 B pn (y - pv) + N pn^2 - k0`.
/// Its coefficients are of the size of the quadric's point from the anchor, not of the conic's
/// centre (`B pn / L` away, unbounded as `L` goes to 0), so points solved on it are rounded at
/// the spine's size. The same conic as [`plane_section_near`]'s, the same equation expanded
/// about another point.
#[derive(Debug, Clone, Copy)]
pub struct AnchoredSection {
    anchor: Point3,
    u: Vec3,
    v: Vec3,
    radial: f64,
    l1: f64,
    /// `B pn`.
    linear: f64,
    pu: f64,
    pv: f64,
    /// `N pn^2 - k0`.
    constant: f64,
}

impl AnchoredSection {
    /// The section of `q` by the plane through `point` with `normal`, anchored at `near`
    /// projected onto the plane.
    ///
    /// # Errors
    ///
    /// As [`plane_section_near`]'s frame: [`BlendFailure::SectionNotConic`] for a quadric
    /// without a rotational form, unitisation errors on degenerate directions.
    pub fn new(point: Point3, normal: Vec3, q: &BlendQuadric, near: Point3) -> Result<Self> {
        let frame = section_frame(normal, q)?;
        let anchor = near - frame.normal * (near - point).dot(frame.normal);
        let p = q.point - anchor;
        let (pu, pv, pn) = (p.dot(frame.u), p.dot(frame.v), p.dot(frame.normal));
        let normal_coefficient = frame.radial * frame.s * frame.s + frame.axial * frame.t * frame.t;
        Ok(Self {
            anchor,
            u: frame.u,
            v: frame.v,
            radial: frame.radial,
            l1: frame.l1,
            linear: frame.coupling * pn,
            pu,
            pv,
            constant: normal_coefficient * pn * pn - frame.k0,
        })
    }

    /// The section's symmetric bilinear form `F(a, b)` of two points of the plane, `F(a, a)`
    /// its equation.
    fn form(&self, a: [f64; 2], b: [f64; 2]) -> f64 {
        let (ay, by) = (a[1] - self.pv, b[1] - self.pv);
        self.radial * (a[0] - self.pu) * (b[0] - self.pu) + self.l1 * ay * by
            - self.linear * (ay + by)
            + self.constant
    }

    /// The point's coordinates in the plane's frame about the anchor.
    fn coords(&self, x: Point3) -> [f64; 2] {
        let d = x - self.anchor;
        [d.dot(self.u), d.dot(self.v)]
    }

    /// The point of the plane at coordinates `c`.
    fn world(&self, c: [f64; 2]) -> Point3 {
        self.anchor + self.u * c[0] + self.v * c[1]
    }

    /// The section's point at `c`'s `x` nearest `c` along `v`: `L Y^2 - 2 B pn Y + C = 0` in
    /// `Y = y - pv`, its roots `C / q` and `q / L` with `q = B pn + sign(B pn) sqrt(disc)`
    /// (neither formed by cancelling terms).
    ///
    /// # Errors
    ///
    /// [`BlendFailure::SectionNotConic`] with [`SectionShape::Empty`] where the line along `v`
    /// misses the section.
    fn onto(&self, c: [f64; 2]) -> Result<[f64; 2]> {
        let dx = c[0] - self.pu;
        let cc = self.radial * dx * dx + self.constant;
        let disc = self.linear * self.linear - self.l1 * cc;
        let empty = || {
            SolidError::blend(
                OP,
                BlendFailure::SectionNotConic {
                    reason: SectionShape::Empty,
                    quadratic_scale: max2(self.radial.abs(), self.l1.abs()),
                    discriminant: Some(disc),
                    centered_value: None,
                },
            )
        };
        if disc.is_nan() || disc < 0.0 {
            return Err(empty());
        }
        let root = disc.sqrt();
        let q = self.linear + if self.linear >= 0.0 { root } else { -root };
        let near = c[1] - self.pv;
        let roots = [cc / q, q / self.l1];
        let best = roots
            .into_iter()
            .filter(|y| y.is_finite())
            .min_by(|a, b| (a - near).abs().total_cmp(&(b - near).abs()))
            .ok_or_else(empty)?;
        Ok([c[0], self.pv + best])
    }

    /// The section's tangent direction at its point `c` (the gradient turned a quarter).
    fn tangent(&self, c: [f64; 2]) -> [f64; 2] {
        let gx = self.radial * (c[0] - self.pu);
        let gy = self.l1 * (c[1] - self.pv) - self.linear;
        [-gy, gx]
    }

    /// The rational quadratic segments of the section between consecutive points of `breaks`
    /// (each moved onto the section along `v`): from `P0` to `P2` through `P1`, the meet of
    /// their tangents, with the middle weight `w` of a conic through them,
    /// `F(C(t)) = (1 - t)^2 t^2 (4 w^2 F(P1, P1) + 2 F(P0, P2))` for points on the section
    /// and tangents through `P1`, so `w^2 = -F(P0, P2) / (2 F(P1, P1))`.
    ///
    /// # Errors
    ///
    /// Those of [`Self::onto`]; [`BlendFailure::RationalWeightsUnavailable`] with
    /// [`WeightStep::EndpointWeights`] where the tangents do not meet or `w^2` is not
    /// positive (no conic arc of the section between the points).
    pub fn segments(&self, breaks: &[Point3]) -> Result<Vec<Segment>> {
        let points = breaks
            .iter()
            .map(|x| self.onto(self.coords(*x)))
            .collect::<Result<Vec<_>>>()?;
        let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let mut segments = Vec::new();
        for pair in points.windows(2) {
            let &[p0, p2] = pair else { continue };
            let (t0, t2) = (self.tangent(p0), self.tangent(p2));
            let den = cross(t0, t2);
            let alpha = cross([p2[0] - p0[0], p2[1] - p0[1]], t2) / den;
            let p1 = [p0[0] + t0[0] * alpha, p0[1] + t0[1] * alpha];
            let w2 = -self.form(p0, p2) / (2.0 * self.form(p1, p1));
            if !(w2 > 0.0 && w2.is_finite() && p1[0].is_finite() && p1[1].is_finite()) {
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::RationalWeightsUnavailable {
                        step: WeightStep::EndpointWeights,
                        observed: w2,
                        limit: 0.0,
                    },
                ));
            }
            let w = w2.sqrt();
            let ap = [self.world(p0), self.world(p1) * w, self.world(p2)];
            segments.push(Segment {
                m: VPoly {
                    a: [
                        ap.iter().map(|p| p.x).collect(),
                        ap.iter().map(|p| p.y).collect(),
                        ap.iter().map(|p| p.z).collect(),
                    ],
                },
                w: vec![1.0, w, 1.0],
            });
        }
        Ok(segments)
    }
}

/// `x^T M y`, summed row by row as the fork's `bil`.
fn bil(m: &[[f64; 3]; 3], x: &[f64; 3], y: &[f64; 3]) -> f64 {
    let mut s = 0.0;
    for (xi, row) in x.iter().zip(m) {
        for (mij, yj) in row.iter().zip(y) {
            s += xi * mij * yj;
        }
    }
    s
}

/// A nodal quartic's rational cone construction and both branch tangents at its node.
pub struct NodalArc {
    quadric: [[f64; 3]; 3],
    cone: [[f64; 3]; 3],
    node: Point3,
    gradient: Vec3,
    ray: Vec3,
    from: Vec3,
    to: Vec3,
    /// The two branch directions through the node.
    pub branch: [Vec3; 2],
}

impl NodalArc {
    /// The line through the base ray in the cone's projective plane.
    fn direction(&self, t: f64) -> Vec3 {
        self.from * (1.0 - t) + self.to * t
    }

    /// The symmetric bilinear polar form of
    /// `V(w) = (w.C.w) ray - 2 (ray.C.w) w`, so `V(w)` lies on the cone.
    fn polar(&self, u: Vec3, v: Vec3) -> Vec3 {
        let r = [self.ray.x, self.ray.y, self.ray.z];
        let ua = [u.x, u.y, u.z];
        let va = [v.x, v.y, v.z];
        self.ray * bil(&self.cone, &ua, &va)
            - v * bil(&self.cone, &r, &ua)
            - u * bil(&self.cone, &r, &va)
    }

    /// `G = gradient.V` and `W = V.A.V`, evaluated without power coefficients.
    pub fn gw(&self, t: f64) -> (f64, f64) {
        let w = self.direction(t);
        let v = self.polar(w, w);
        let a = [v.x, v.y, v.z];
        (self.gradient.dot(v), bil(&self.quadric, &a, &a))
    }

    /// The exact rational quartic on `[a, b]`, constructed in its own Bernstein basis.
    /// The quadratic direction has controls `polar(u,u), polar(u,v), polar(v,v)`;
    /// Bernstein products give `W = V.A.V` and `M = node W - 2 (gradient.V) V`.
    fn segment(&self, a: f64, b: f64) -> Segment {
        let (u, v) = (self.direction(a), self.direction(b));
        let controls = [self.polar(u, u), self.polar(u, v), self.polar(v, v)];
        let direction = VPoly {
            a: [
                controls.iter().map(|p| p.x).collect(),
                controls.iter().map(|p| p.y).collect(),
                controls.iter().map(|p| p.z).collect(),
            ],
        };
        let g = dot_const(&direction, self.gradient);
        let mut w = konst(0.0);
        for (vi, row) in direction.a.iter().zip(&self.quadric) {
            for (vj, &aij) in direction.a.iter().zip(row) {
                w = add(&w, &mul(vi, vj), aij);
            }
        }
        Segment {
            m: v_add(
                &v_mul(&v_const(self.node), &w),
                &v_mul(&direction, &g),
                -2.0,
            ),
            w,
        }
    }
    /// The builder's 16 nodal segments, with their homogeneous sign chosen at the midpoint.
    pub fn segments(&self, s0: f64, s1: f64) -> Vec<Segment> {
        let mut segs = Vec::new();
        let wsign = if self.gw(0.5).1 > 0.0 { 1.0 } else { -1.0 };
        let n = 16;
        for i in 0..n {
            let a = s0 + (s1 - s0) * f64::from(i) / f64::from(n);
            let bb = s0 + (s1 - s0) * f64::from(i + 1) / f64::from(n);
            let mut sg = self.segment(a, bb);
            sg.m = v_scale(&sg.m, wsign);
            sg.w = scale(&sg.w, wsign);
            segs.push(sg);
        }
        segs
    }
}

/// `sm_NodalQuartic(crO1, crO2, crNode, crFrom, crTo, iBase, aBranch, aX, rW, rG)`: the
/// nodal quartic two offsets meet in, through `node` where they touch, from the direction
/// `from` (from the node) to `to`: the second point of the line from the node along each
/// direction of the cone of directions the two quadrics share there. `second_base` picks
/// the second branch as the sweep's base ray instead of the first.
///
/// `Q1(q + s v) = 2 s g1.v + s^2 v.A1.v` and `Q2` likewise with `g2 = k g1` at the node:
/// they meet again where `v.(A2 - k A1).v = 0`, a cone, swept rationally by the second
/// point on it of the lines through one of its rays `v0` (a branch's tangent there) in
/// the directions `w(s) = (1 - s) from + s to`; the point of the quartic along `v` is
/// `q - 2 (g1.v) / (v.A1.v) v`.
pub fn nodal_quartic(
    o1: &BlendQuadric,
    o2: &BlendQuadric,
    node: Point3,
    from: Vec3,
    to: Vec3,
    second_base: bool,
) -> Result<NodalArc> {
    let (a1, b1, _c1) = o1.implicit();
    let (a2, b2, _c2) = o2.implicit();
    let q = [node.x, node.y, node.z];
    let mut g1 = [0.0; 3];
    let mut g2 = [0.0; 3];
    for (((g1i, g2i), (r1, r2)), (bi1, bi2)) in g1
        .iter_mut()
        .zip(g2.iter_mut())
        .zip(a1.iter().zip(a2.iter()))
        .zip(b1.iter().zip(b2.iter()))
    {
        *g1i = *bi1;
        *g2i = *bi2;
        for ((m1, m2), qj) in r1.iter().zip(r2.iter()).zip(q.iter()) {
            *g1i += m1 * qj;
            *g2i += m2 * qj;
        }
    }
    let [g1x, g1y, g1z] = g1;
    let [g2x, g2y, g2z] = g2;
    let g11 = g1x * g1x + g1y * g1y + g1z * g1z;
    if g11 <= 0.0 {
        return Err(SolidError::blend(
            OP,
            BlendFailure::Defect {
                why: "forming the nodal quartic's tangent cone found a zero gradient on its first \
                      offset, though the nodal classification excludes collapsed sphere and \
                      cylinder offsets and a cone's apex",
            },
        ));
    }
    let kk = (g1x * g2x + g1y * g2y + g1z * g2z) / g11;
    let mut c = [[0.0; 3]; 3];
    for ((ci, r1), r2) in c.iter_mut().zip(a1.iter()).zip(a2.iter()) {
        for ((cij, m1), m2) in ci.iter_mut().zip(r1.iter()).zip(r2.iter()) {
            *cij = m2 - kk * m1;
        }
    }
    // a ray of the cone square to g1: a branch's tangent
    let sn = Vec3::new(g1x, g1y, g1z).unitize()?;
    let mut st1 = if sn.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    st1 = st1 - sn * st1.dot(sn);
    st1 = st1.unitize()?;
    let st2 = sn.cross(st1);
    let t1 = [st1.x, st1.y, st1.z];
    let t2 = [st2.x, st2.y, st2.z];
    let c11 = bil(&c, &t1, &t1);
    let c12 = bil(&c, &t1, &t2);
    let c22 = bil(&c, &t2, &t2);
    // c11 cos^2 + 2 c12 cos sin + c22 sin^2 = 0: the two branches' tangents
    let d = c12 * c12 - c11 * c22;
    if d < 0.0 {
        return Err(SolidError::blend(
            OP,
            BlendFailure::NodalArcUnavailable {
                reason: NodalArcReason::IsolatedNode,
                discriminant: Some(d),
                candidates: 0,
            },
        ));
    }
    if c11 == 0.0 && c22 == 0.0 {
        if c12 == 0.0 {
            return Err(SolidError::blend(
                OP,
                BlendFailure::NodalArcUnavailable {
                    reason: NodalArcReason::HigherOrderContact,
                    discriminant: Some(d),
                    candidates: 0,
                },
            ));
        }
        return Err(SolidError::blend(
            OP,
            BlendFailure::Defect {
                why: "forming the nodal branch tangents rejected a pure cross-term form, whose \
                      positive discriminant gives two real branch tangents",
            },
        ));
    }
    let mut branch = [Vec3::ZERO; 2];
    for (kb, bk) in branch.iter_mut().enumerate() {
        let root = if kb == 0 { 1.0 } else { -1.0 } * d.sqrt();
        // (cos, sin) along (c22, -c12 + root) or (-c12 - root, c11), the better conditioned
        let sb = if c22.abs() >= c11.abs() {
            st1 * c22 + st2 * (-c12 + root)
        } else {
            st1 * (-c12 - root) + st2 * c11
        };
        *bk = sb.unitize()?;
    }
    let [branch0, branch1] = branch;
    Ok(NodalArc {
        quadric: a1,
        cone: c,
        node,
        gradient: Vec3::new(g1x, g1y, g1z),
        ray: if second_base { branch1 } else { branch0 },
        from,
        to,
        branch,
    })
}

/// Build the surface, rails and leader from the rational spine's segments.
///
/// Both the solver and the mixed-quadric regressions use this construction, including
/// endpoint-weight normalization, bounded positive-weight subdivision and knot placement.
/// All arithmetic and traversal orders are preserved from the original builder.
///
/// # Errors
///
/// Those of the original construction: nonpositive or excessive weight ranges, invalid
/// canonical data, a surface off its ball or supports, and curve/surface evaluations.
pub fn rational_spine_parts(
    k: &Kernel,
    blend: &ExactBlend,
    mut segs: Vec<Segment>,
    arc: bool,
    tol: f64,
) -> Result<FilletGeomParts> {
    let r = blend.radius;
    let [o0, o1] = blend.offsets;
    // each segment reparametrised (its weights times c^i) so that its end weights agree,
    // and scaled to meet the one before: the same curve, its weights 1 at every joint
    {
        let mut prev = 1.0;
        for sg in &mut segs {
            let d = degree(&sg.w);
            let (w0, wd) = (at(&sg.w, 0), at(&sg.w, d));
            if !positive(w0) || !positive(wd) {
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::RationalWeightsUnavailable {
                        step: WeightStep::EndpointWeights,
                        observed: if w0.is_nan() { w0 } else { min2(w0, wd) },
                        limit: 0.0,
                    },
                ));
            }
            let c = det::powf(w0 / wd, 1.0 / d as f64);
            let mut ci = prev / w0;
            for i in 0..=d {
                let wi = at(&sg.w, i) * ci;
                put(&mut sg.w, i, wi);
                for row in &mut sg.m.a {
                    let x = at(row, i) * ci;
                    put(row, i, x);
                }
                ci *= c;
            }
            prev = at(&sg.w, d);
        }
    }

    // the rows over each segment, segments halved until every weight is positive
    let ia = usize::from(o0.kind == QuadricKind::Cone && o1.kind != QuadricKind::Cone);
    let (oa, ca, ob, cb) = if ia == 0 {
        (o0, blend.contact[0], o1, blend.contact[1])
    } else {
        (o1, blend.contact[1], o0, blend.contact[0])
    };
    // a chamfer's two offsets; a ball's one radius
    let radii = {
        let [r0, r1] = match blend.inputs {
            Some(inputs) if !arc => inputs.offsets.map(f64::abs),
            _ => [r, r],
        };
        if ia == 0 {
            [r0, r1]
        } else {
            [r1, r0]
        }
    };
    let mut rows_x: Vec<Vec<VPoly>> = Vec::new();
    let mut rows_w: Vec<Vec<Poly>> = Vec::new();
    let mut done: Vec<Segment> = Vec::new();
    for sg in &segs {
        let mut todo: VecDeque<(Segment, u32)> = VecDeque::new();
        todo.push_back((sg.clone(), 0));
        while let Some((ss, depth)) = todo.pop_front() {
            let (mut sx, mut swr) = round_rows(
                &contact_of(&oa, ca, &ss),
                &contact_of(&ob, cb, &ss),
                &ss,
                radii,
                arc,
            );
            let mut all_positive = true;
            for w in &swr {
                for &c in w {
                    if !positive(c) {
                        all_positive = false;
                    }
                }
            }
            for &c in &ss.w {
                if !positive(c) {
                    all_positive = false;
                }
            }
            if !all_positive {
                if depth >= 6 {
                    let least = swr.iter().flatten().chain(ss.w.iter()).fold(
                        f64::INFINITY,
                        |least, &coefficient| {
                            if least.is_nan() {
                                least
                            } else {
                                min2(least, coefficient)
                            }
                        },
                    );
                    return Err(SolidError::blend(
                        OP,
                        BlendFailure::RationalWeightsUnavailable {
                            step: WeightStep::PositiveWeights,
                            observed: least,
                            limit: f64::from(depth),
                        },
                    ));
                }
                let mut l = Segment::default();
                let mut rr = Segment::default();
                for ((src, dl), dr) in ss.m.a.iter().zip(l.m.a.iter_mut()).zip(rr.m.a.iter_mut()) {
                    let (a, bb) = split(src);
                    *dl = a;
                    *dr = bb;
                }
                let (lw, rw) = split(&ss.w);
                l.w = lw;
                rr.w = rw;
                // in order: the left half first
                todo.push_front((rr, depth + 1));
                todo.push_front((l, depth + 1));
                continue;
            }
            if ia == 1 {
                sx.reverse();
                swr.reverse();
            }
            rows_x.push(sx);
            rows_w.push(swr);
            done.push(ss);
        }
    }

    // the surface: u along the spine, its knots at the segments' ends spaced by their
    // chords
    let mut deg = 0usize;
    for (rx, rw) in rows_x.iter().zip(rows_w.iter()) {
        for (x, w) in rx.iter().zip(rw.iter()) {
            deg = deg.max(degree(w));
            for c in &x.a {
                deg = deg.max(degree(c));
            }
        }
    }
    // Conics supply at least two quadratic segments, nodal arcs sixteen quartics;
    // subdivision preserves positive degree and round_rows makes exactly 2 or 3 rows.
    let nv = if arc { 3 } else { 2 };
    let nseg = rows_w.len();
    let nu = nseg * deg + 1;
    let mut cps = vec![Point3::ZERO; nu * nv];
    let mut wts = vec![1.0; nu * nv];
    let mut u_knots: Vec<f64> = Vec::new();
    let mut u_mult: Vec<usize> = Vec::new();
    let mut du = 0.0;
    u_knots.push(du);
    u_mult.push(deg + 1);
    for (kk, ((rx, rw), sd)) in rows_x
        .iter()
        .zip(rows_w.iter())
        .zip(done.iter())
        .enumerate()
    {
        for (j, (x, w)) in rx.iter().zip(rw.iter()).enumerate() {
            let sw = elevate(w, deg);
            let [x0, x1, x2] = &x.a;
            let sx = [elevate(x0, deg), elevate(x1, deg), elevate(x2, deg)];
            for i in 0..=deg {
                let lu = kk * deg + i;
                let wi = at(&sw, i);
                if let (Some(p), Some(wt)) = (cps.get_mut(lu * nv + j), wts.get_mut(lu * nv + j)) {
                    *p = Point3::new(at(&sx[0], i) / wi, at(&sx[1], i) / wi, at(&sx[2], i) / wi);
                    *wt = wi;
                }
            }
        }
        let w0 = eval(&sd.w, 0.0);
        let w1 = eval(&sd.w, 1.0);
        let chord = (v_eval(&sd.m, 1.0) * (1.0 / w1)).distance(v_eval(&sd.m, 0.0) * (1.0 / w0));
        du += max2(chord, tol);
        u_knots.push(du);
        u_mult.push(if kk + 1 < nseg { deg } else { deg + 1 });
    }
    // v: from contact 0 to contact 1, about as long as the section
    let vlen = max2(r, tol);
    let v_knots = [0.0, vlen];
    let v_mult = [nv, nv];
    // the weights scaled about 1 (the surface is the same); they must stay within the
    // range a NURBS takes
    // each segment's reparametrisation, t -> c t / ((1 - t) + c t) (none: c = 1)
    let mut mobius = vec![1.0; nseg];
    {
        let range = |wts: &[f64]| {
            wts.iter()
                .fold((BIG_DOUBLE, 0.0), |(lo, hi), &w| (min2(lo, w), max2(hi, w)))
        };
        let (mut wmin, mut wmax) = range(&wts);
        if positive(wmin) && wmax > 1e4 * wmin {
            // Not upstream (#23831): weights that swing from one end of a segment to the
            // other are balanced by reparametrising each segment (the same surface)
            mobius = balance_segment_weights(&mut wts, nseg, deg, nv);
            (wmin, wmax) = range(&wts);
        }
        if !positive(wmin) || wmax > 1e4 * wmin {
            return Err(SolidError::blend(
                OP,
                BlendFailure::RationalWeightsUnavailable {
                    step: WeightStep::WeightRange,
                    observed: if positive(wmin) { wmax / wmin } else { wmin },
                    limit: 1e4,
                },
            ));
        }
        let sc = 1.0 / (wmin * wmax).sqrt();
        for w in &mut wts {
            *w *= sc;
        }
    }
    let round = BSplineSurface::create_canonical(&CanonicalSurfaceData {
        u_degree: deg,
        v_degree: nv - 1,
        control_points: &cps,
        form: BSplineSurfaceForm::Unspecified,
        u_multiplicities: &u_mult,
        v_multiplicities: &v_mult,
        u_knots: &u_knots,
        v_knots: &v_knots,
        knot_type: KnotType::PiecewiseBezierKnots,
        weights: Some(&wts),
        uv_domain: None,
    })?;
    let round = Surface::from(round);

    // the round is the ball's: its rails on their faces, every point at r from the spine
    // One first knot and one per done segment give each segment exactly one span.
    for ((sd, &c), (&ua, &ub)) in done
        .iter()
        .zip(mobius.iter())
        .zip(u_knots.iter().zip(u_knots.iter().skip(1)))
    {
        for a in 0..=4 {
            let t = f64::from(a) / 4.0;
            // the segment's parameter where the (reparametrised) round is at t
            let s = c * t / ((1.0 - t) + c * t);
            let w = eval(&sd.w, s);
            let m = v_eval(&sd.m, s) * (1.0 / w);
            let u = ua + (ub - ua) * t;
            for bb in 0..=4 {
                let x = round.evaluate_point(k, Point2::new(u, vlen * f64::from(bb) / 4.0))?;
                let off = if arc { (x.distance(m) - r).abs() } else { 0.0 };
                let on_face = if bb == 0 {
                    blend.faces[0].distance(x)
                } else if bb == 4 {
                    blend.faces[1].distance(x)
                } else {
                    0.0
                };
                if off > tol || on_face > tol {
                    return Err(SolidError::blend(
                        OP,
                        BlendFailure::RationalRoundOutOfTolerance {
                            radius_error: off,
                            support_error: on_face,
                            tolerance: tol,
                        },
                    ));
                }
            }
        }
    }

    // its rails the v = min and v = max isoparameter curves, and the spine
    let uv = round.natural_uv_domain_with_nurb(k)?;
    let rail = |v| -> Result<Curve> {
        Ok(round
            .create_iso_parametric_curve(k, SurfParamType::V, v, 0.0, None, false)?
            .curve)
    };
    let rails = [rail(uv.min().y)?, rail(uv.max().y)?];
    let rail_ivls = rails.each_ref().map(|c| Some(c.natural_interval()));
    let spine = {
        let sdeg = done.first().map_or(0, |d| degree(&d.w));
        let mut sp: Vec<Point3> = Vec::new();
        let mut sw: Vec<f64> = Vec::new();
        let mut sm: Vec<usize> = Vec::new();
        // the round's reparametrisation carried to the spine: weight i of a segment
        // times c^i, each segment scaled to meet the one before at their joint
        let mut joint = 1.0;
        for (kk, (d, &c)) in done.iter().zip(mobius.iter()).enumerate() {
            let mut ci = 1.0;
            for i in 0..=sdeg {
                if i >= usize::from(kk != 0) {
                    let w = at(&d.w, i);
                    let [m0, m1, m2] = &d.m.a;
                    sp.push(Point3::new(at(m0, i) / w, at(m1, i) / w, at(m2, i) / w));
                    sw.push(w * joint * ci);
                }
                if i < sdeg {
                    ci *= c;
                }
            }
            joint *= ci;
            sm.push(if kk == 0 { sdeg + 1 } else { sdeg });
        }
        sm.push(sdeg + 1);
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: sdeg,
            control_points: &sp,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &sm,
            knots: &u_knots,
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: Some(&sw),
            trim: None,
        })?
    };
    Ok(FilletGeomParts {
        surface: round,
        rails,
        rail_intervals: rail_ivls,
        center_line: Some(Curve::from(spine)),
    })
}

/// Balances the weights of a round's `nseg` Bézier segments of degree `deg` in u (`nv`
/// rows in v; `wts[(kk * deg + i) * nv + j]`, all positive) without changing the surface.
/// Each segment is reparametrised in u by t -> c t / ((1 - t) + c t), which multiplies its
/// weight i by c^i and leaves the control points, then scaled by a constant to meet the
/// segment before it at their shared joint; the whole surface is reparametrised in v the
/// same way, row j times d^j, which keeps its rails (v at its ends) and every u
/// section. In logarithms every weight is then its own plus a linear function of the
/// factors, so the spread (the largest minus the smallest) is convex in them: it is
/// brought down coordinate by coordinate, from the factors that make each segment's end
/// weights equal. Returns each segment's c (the u reparametrisation the spine and the
/// round's checks must follow); a non-positive weight leaves everything as it was.
fn balance_segment_weights(wts: &mut [f64], nseg: usize, deg: usize, nv: usize) -> Vec<f64> {
    let identity = vec![1.0; nseg];
    if deg == 0
        || nv == 0
        || wts.len() != (nseg * deg + 1) * nv
        || !wts.iter().all(|&w| positive(w))
    {
        return identity;
    }
    let logs: Vec<f64> = wts.iter().map(|&w| det::ln(w)).collect();
    let lw = |lu: usize, j: usize| logs.get(lu * nv + j).copied().unwrap_or(0.0);
    let (fdeg, fnv) = (deg as f64, nv as f64);
    // the log weight at (segment kk, i, row j) for u factors x (logs of c) and v factor y
    let log_weight = |x: &[f64], y: f64, kk: usize, i: usize, j: usize, joint: f64| {
        lw(kk * deg + i, j) + joint + i as f64 * x.get(kk).copied().unwrap_or(0.0) + j as f64 * y
    };
    let spread = |x: &[f64], y: f64| {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut joint = 0.0;
        for kk in 0..nseg {
            for i in 0..=deg {
                for j in 0..nv {
                    let l = log_weight(x, y, kk, i, j, joint);
                    lo = lo.min(l);
                    hi = hi.max(l);
                }
            }
            joint += fdeg * x.get(kk).copied().unwrap_or(0.0);
        }
        hi - lo
    };
    // the start: each segment's end weights equal (the mean over its rows), v as it is
    let mut x: Vec<f64> = (0..nseg)
        .map(|kk| {
            (0..nv)
                .map(|j| lw(kk * deg, j) - lw(kk * deg + deg, j))
                .sum::<f64>()
                / (fnv * fdeg)
        })
        .collect();
    let mut y = 0.0;
    // one coordinate at a time, a golden-section search of the convex spread along it
    let search = |f: &dyn Fn(f64) -> f64, centre: f64| {
        let (mut a, mut b) = (centre - 25.0, centre + 25.0);
        let g = 0.5 * (5.0_f64.sqrt() - 1.0);
        for _ in 0..80 {
            let (m1, m2) = (b - g * (b - a), a + g * (b - a));
            if f(m1) <= f(m2) {
                b = m2;
            } else {
                a = m1;
            }
        }
        let best = 0.5 * (a + b);
        if f(best) <= f(centre) {
            best
        } else {
            centre
        }
    };
    for _ in 0..40 {
        let before = spread(&x, y);
        y = search(&|v| spread(&x, v), y);
        for kk in 0..nseg {
            let centre = x.get(kk).copied().unwrap_or(0.0);
            let best = search(
                &|v| {
                    let mut trial = x.clone();
                    if let Some(slot) = trial.get_mut(kk) {
                        *slot = v;
                    }
                    spread(&trial, y)
                },
                centre,
            );
            if let Some(slot) = x.get_mut(kk) {
                *slot = best;
            }
        }
        if before - spread(&x, y) < 1e-9 {
            break;
        }
    }
    if !x.iter().all(|v| v.is_finite()) || !y.is_finite() {
        return identity;
    }
    let mut joint = 0.0;
    for kk in 0..nseg {
        for i in 0..=deg {
            for j in 0..nv {
                if let Some(slot) = wts.get_mut((kk * deg + i) * nv + j) {
                    *slot = det::exp(log_weight(&x, y, kk, i, j, joint));
                }
            }
        }
        joint += fdeg * x.get(kk).copied().unwrap_or(0.0);
    }
    x.iter().map(|&v| det::exp(v)).collect()
}

/// The analytic fillet geometry a `Calc*FilletGeom` method builds before storing it into
/// the fillet geometry: the fillet surface (`m_pFilletSurface`), the rail curves
/// (`GetRail(i)->SetCurve`) with the interval each rail edge gets (`SetInterval`, `None`
/// where upstream sets none) and the centre line (`m_pCenterLineCurve`, `None` where
/// upstream sets none).
#[derive(Debug, Clone)]
pub struct FilletGeomParts {
    /// The fillet surface.
    pub surface: Surface,
    /// The rail curves.
    pub rails: [Curve; 2],
    /// The rail edge intervals.
    pub rail_intervals: [Option<Extent1d>; 2],
    /// The centre line.
    pub center_line: Option<Curve>,
}

#[cfg(test)]
#[path = "rational_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, T1.
