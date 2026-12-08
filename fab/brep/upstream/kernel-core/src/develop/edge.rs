//! A developed edge on a certified-flat surface as cubic Hermite spans, each proved within its bound.
//!
//! The edge is the pcurve's neutral curve at depth along the surface normal. Its flat image has
//! speed `sigma` and turning rate `omega` (do Carmo §4-4): both come from Taylor series of the
//! neutral curve on each smooth span. A span is one cubic Hermite piece of the flat image; its
//! bound is the Hermite remainder `h^4/384 max|f''''|` (Birkhoff and Priver) plus the endpoint
//! enclosures and the rounding floor. A knot corner or a crossing of a knot line turns the flat
//! frame by the angle between the two cells' tangent planes about their common normal.
//!
//! Upstream: none (not in SMLib).
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §1-5 and
//! §4-4 (geodesic curvature and the development of a curve on a developable); J. C. Clements and
//! J. Leon (1987), the development of a curve as its speed and turning rate; G. Birkhoff and
//! A. Priver, the remainder of cubic Hermite interpolation; R. E. Moore, *Interval Analysis*
//! (1966), for the enclosures; N. J. Higham, *Accuracy and Stability of Numerical Algorithms*
//! (2002), §3.5 (the standard model, `γ_n`).
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`Pose`]             | (none)   |
//! | [`FlatSpan`]         | (none)   |
//! | [`DevelopedEdge`]    | (none)   |
//! | [`turn`]             | (none)   |
//! | [`develop_edge`]     | (none)   |
//!
//! Refusals ([`DevelopFailure`]): `NotFinite` and `NotSpline` are `InvalidInput`; `OffSurface` and
//! `PastFocal` are `OutsideDomain`; `Singular` is `Degenerate`; `KnotLine` is `Unsupported`;
//! `NotCertified` (the finest level misses the target) is `NotConverged`. Any other error behind a
//! jet is returned as it is.
//!
//! Deviations: no upstream counterpart. No recursion. Loops are bounded: the Taylor orders by
//! [`series::MAX_S`], each knot cell is cut into `2^level` spans with `level <= MAX_LEVEL`, and a
//! span's ends are enclosed by the jets of at most the cell's polynomial degrees.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::collections::BTreeMap;

use crate::blend::fillet_section::certificate::{
    curve_derivs_over, nurbs_partials_over_piece, NurbsCurve,
};
use crate::blend::fillet_section::interval::{round_down, round_up, sin_cos_certified, Ivl};
use crate::blend::fillet_section::series::{Ser, Trunc, VSer, MAX_S, V3};
use crate::blend::fillet_section::station::Nurbs;
use crate::develop::cells::{self, Part};
use crate::develop::flat::Flat;
use crate::develop::DevelopFailure;
use crate::eval::spline::basis_check;
use crate::eval::Curve2;
use crate::kernel::Kernel;
use crate::math::{det, Point2, Vec2};
use crate::nurbs::math::gamma;
use crate::prism::profile::Seg2;
use crate::{Result, SolidError};

const OP: &str = "develop::edge";

/// The Taylor order the neutral curve is carried to: the series' limit (a normal loses one order, the
/// speed two more, the turning rate three).
const ORDER: usize = MAX_S;
/// The order the speed's coefficients are valid to.
const SIGMA_ORDER: usize = ORDER - 2;
/// The order the turning rate's coefficients are valid to.
const OMEGA_ORDER: usize = ORDER - 3;
/// The finest cut of a smooth span: each knot cell is cut into `2^MAX_LEVEL` spans at most. The
/// bound is of order h⁴, so a level gains at least sixteen-fold; ten levels take a bound of the
/// curve's size to 2⁻⁴⁰ of it, the rounding floor (docs/definitions-and-certificates.md §5).
pub(crate) const MAX_LEVEL: u32 = 10;
/// The roundings of reading a span (docs/definitions-and-certificates.md §4.4, `eval::collapse`).
const SPAN_ROUNDINGS: usize = 43;

/// Why a jet is not enclosed: its speed or normal is not proved non-zero (an apex or a stationary
/// point), or the depth takes the neutral surface past its centres of curvature.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fail {
    Singular,
    Focal,
}

/// A stop of the development: a refusal of the curve over a span, or an error that ends it.
enum Halt {
    Fail(Fail),
    Error(SolidError),
}

type Stop<T> = core::result::Result<T, Halt>;

impl From<SolidError> for Halt {
    fn from(e: SolidError) -> Self {
        Halt::Error(e)
    }
}

impl Halt {
    /// The error this stop reports over `t`.
    fn into_error(self, t: [f64; 2]) -> SolidError {
        match self {
            Halt::Fail(Fail::Singular) => SolidError::develop(OP, DevelopFailure::Singular { t }),
            Halt::Fail(Fail::Focal) => SolidError::develop(OP, DevelopFailure::PastFocal { t }),
            Halt::Error(e) => e,
        }
    }
}

/// A call behind a jet: its error ends the development as it is, of whatever kind.
fn sure<T>(r: Result<T>) -> Stop<T> {
    r.map_err(Halt::Error)
}

/// The inverse square root of a series: it fails only when the series' constant term is not
/// proved positive, a vanishing speed or normal.
fn inverse_root(s: &Ser<Ivl>, tr: Trunc) -> Stop<Ser<Ivl>> {
    s.inv_sqrt(tr).map_err(|_| Halt::Fail(Fail::Singular))
}

/// The sum of `terms`, each partial sum rounded upward, so it is not below the exact sum
/// (docs/definitions-and-certificates.md §7.5). A NaN term gives NaN.
pub(crate) fn bound_sum(terms: &[f64]) -> f64 {
    terms
        .iter()
        .fold(0.0, |s, &t| crate::geom::certified::next_up(s + t))
}

/// An upper bound of the distance between two points.
fn upper_distance(a: Point2, b: Point2) -> f64 {
    let dx = Ivl::from(b.x) - Ivl::from(a.x);
    let dy = Ivl::from(b.y) - Ivl::from(a.y);
    (dx * dx + dy * dy).sqrt().hi
}

/// An upper bound of `gamma(SPAN_ROUNDINGS) (size_a + h size_b)`.
pub(crate) fn rounding_floor(size_a: f64, h: f64, size_b: f64) -> f64 {
    let sum = bound_sum(&[size_a, (Ivl::from(h) * Ivl::from(size_b)).hi]);
    (Ivl::from(gamma(SPAN_ROUNDINGS)) * Ivl::from(sum)).hi
}

fn not_spline() -> SolidError {
    SolidError::develop(OP, DevelopFailure::NotSpline)
}

pub(crate) fn zero() -> Ivl {
    Ivl::from(0.0)
}

pub(crate) fn dot(a: V3<Ivl>, b: V3<Ivl>) -> Ivl {
    a.x * b.x + a.y * b.y + a.z * b.z
}

pub(crate) fn cross(a: V3<Ivl>, b: V3<Ivl>) -> V3<Ivl> {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

pub(crate) fn vdiv(v: V3<Ivl>, s: Ivl) -> V3<Ivl> {
    V3 {
        x: v.x / s,
        y: v.y / s,
        z: v.z / s,
    }
}

fn finite3(v: V3<Ivl>) -> bool {
    [v.x, v.y, v.z].iter().all(|x| x.is_finite())
}

/// The product of two complex numbers given by their parts.
pub(crate) fn cmul(a: [Ivl; 2], b: [Ivl; 2]) -> [Ivl; 2] {
    let [a0, a1] = a;
    let [b0, b1] = b;
    [a0 * b0 - a1 * b1, a0 * b1 + a1 * b0]
}

/// `base` turned by `angle`.
fn rot(base: [Ivl; 2], angle: Ivl) -> [Ivl; 2] {
    let (sin, cos) = sin_cos_certified(angle);
    cmul(base, [cos, sin])
}

pub(crate) fn scale(v: [Ivl; 2], s: Ivl) -> [Ivl; 2] {
    let [x, y] = v;
    [x * s, y * s]
}

/// The midpoint of a box and the radius of a disc holding it.
pub(crate) fn mid_rad(x: [Ivl; 2]) -> (Point2, f64) {
    let [x0, x1] = x;
    let (m0, m1) = (x0.mid(), x1.mid());
    let half = |xi: Ivl, mi: f64| {
        (Ivl::from(mi) - Ivl::from(xi.lo))
            .hull(Ivl::from(xi.hi) - Ivl::from(mi))
            .mag()
    };
    let (e0, e1) = (half(x0, m0), half(x1, m1));
    let r = (Ivl::from(e0) * Ivl::from(e0) + Ivl::from(e1) * Ivl::from(e1))
        .sqrt()
        .hi;
    (Vec2::new(m0, m1), r)
}

fn max_abs(points: &[Point2]) -> f64 {
    points
        .iter()
        .flat_map(|p| [p.x.abs(), p.y.abs()])
        .fold(0.0, f64::max)
}

/// The series of the coefficients `c[k]` (the `k`-th Taylor coefficient), zero past them.
fn ser_from(c: &[Ivl]) -> Ser<Ivl> {
    let mut s = Ser::constant(zero());
    for (k, &v) in c.iter().enumerate() {
        s.set(k, 0, v);
    }
    s
}

/// The derivative of a series: coefficient `k` is `(k+1)` times the `(k+1)`-th.
fn derivative(s: &Ser<Ivl>) -> Ser<Ivl> {
    let c: Vec<Ivl> = (0..ORDER)
        .map(|k| s.at(k + 1, 0) * Ivl::from((k + 1) as f64))
        .collect();
    ser_from(&c)
}

fn vcoef(v: &VSer<Ivl>, k: usize) -> V3<Ivl> {
    let [ax, ay, az] = &v.a;
    V3 {
        x: ax.at(k, 0),
        y: ay.at(k, 0),
        z: az.at(k, 0),
    }
}

fn vset(v: &mut VSer<Ivl>, k: usize, x: V3<Ivl>) {
    let [ax, ay, az] = &mut v.a;
    ax.set(k, 0, x.x);
    ay.set(k, 0, x.y);
    az.set(k, 0, x.z);
}

fn vderivative(v: &VSer<Ivl>) -> VSer<Ivl> {
    let [ax, ay, az] = &v.a;
    VSer {
        a: [derivative(ax), derivative(ay), derivative(az)],
    }
}

fn factorial(k: usize) -> f64 {
    (1..=k).fold(1.0, |acc, i| acc * (i as f64))
}

/// A knot cell `[ku, kv]` of the surface, on the pcurve's knot span `piece`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct On {
    piece: usize,
    cell: [usize; 2],
}

/// What the development carries: the pcurve, the flat's B-spline and the depth.
struct Curve<'a> {
    pc: &'a NurbsCurve,
    cn: &'a Nurbs,
    depth: f64,
}

/// The neutral curve's jets over a span: the speed, the turning rate, the unit tangent and normal.
struct Jets {
    sigma: Ser<Ivl>,
    omega: Ser<Ivl>,
    tangent: V3<Ivl>,
    normal: V3<Ivl>,
}

/// The jets of the neutral curve over `t` on the cell of `on` (C.2): the derivatives of the
/// pcurve through the surface's partials, by the chain rule, to order `ORDER`.
fn jets(c: &Curve, on: On, t: Ivl) -> Stop<Jets> {
    let tr = sure(Trunc::new(ORDER, 0))?;
    let [ku, kv] = on.cell;
    let g = sure(curve_derivs_over(c.pc, t, ORDER, Some(on.piece)))?;
    let uc: Vec<Ivl> = g
        .iter()
        .enumerate()
        .map(|(k, d)| d.x / Ivl::from(factorial(k)))
        .collect();
    let vc: Vec<Ivl> = g
        .iter()
        .enumerate()
        .map(|(k, d)| d.y / Ivl::from(factorial(k)))
        .collect();
    let u = ser_from(&uc);
    let v = ser_from(&vc);
    let (u1, v1) = (derivative(&u), derivative(&v));
    let part = sure(nurbs_partials_over_piece(
        c.cn,
        ku,
        kv,
        u.at(0, 0).lo,
        u.at(0, 0).hi,
        v.at(0, 0).lo,
        v.at(0, 0).hi,
        ORDER,
    ))?;

    // G(a, b) = d^a_u d^b_v S along the curve, by d/dt G(a,b) = G(a+1,b) u' + G(a,b+1) v'.
    let mut gm: BTreeMap<(usize, usize), VSer<Ivl>> = BTreeMap::new();
    for n in (0..=ORDER).rev() {
        for a in 0..=n {
            let b = n - a;
            let mut gab = VSer::constant(part.at(a, b));
            if n < ORDER {
                let (Some(gu), Some(gv)) = (gm.get(&(a + 1, b)), gm.get(&(a, b + 1))) else {
                    return Err(Halt::Fail(Fail::Singular));
                };
                let prod = gu.times(&u1, tr).add(&gv.times(&v1, tr), tr);
                for k in 1..=(ORDER - n) {
                    vset(&mut gab, k, vdiv(vcoef(&prod, k - 1), Ivl::from(k as f64)));
                }
            }
            gm.insert((a, b), gab);
        }
    }
    let at = |a: usize, b: usize| gm.get(&(a, b)).ok_or(Halt::Fail(Fail::Singular));

    // The unit normal N = S_u x S_v / |.|, the focal check, and the neutral curve c = S + depth N.
    let (gu, gv) = (at(1, 0)?, at(0, 1)?);
    let nvec = gu.cross(gv, tr);
    let inv = inverse_root(&nvec.dot(&nvec, tr), tr)?;
    let nhat = nvec.times(&inv, tr);
    let n0 = vcoef(&nhat, 0);
    let su = vcoef(gu, 0);
    let sv = vcoef(gv, 0);
    let suu = vcoef(at(2, 0)?, 0);
    let suv = vcoef(at(1, 1)?, 0);
    let svv = vcoef(at(0, 2)?, 0);
    let (e, f, gg) = (dot(su, su), dot(su, sv), dot(sv, sv));
    let (l, m, n2) = (dot(suu, n0), dot(suv, n0), dot(svv, n0));
    let kappa = (e * n2 - Ivl::from(2.0) * f * m + gg * l) / (e * gg - f * f);
    let focus = Ivl::from(1.0) - Ivl::from(c.depth) * kappa;
    if !(focus.lo > 0.0) {
        return Err(Halt::Fail(Fail::Focal));
    }

    let curve = at(0, 0)?.add(&nhat.times(&Ser::constant(Ivl::from(c.depth)), tr), tr);
    let c1 = vderivative(&curve);
    let c2 = vderivative(&c1);
    let s2 = c1.dot(&c1, tr);
    let isig = inverse_root(&s2, tr)?;
    let sigma = s2.mul(&isig, tr);
    let omega = nhat
        .dot(&c1.cross(&c2, tr), tr)
        .mul(&isig, tr)
        .mul(&isig, tr);
    let tangent = vcoef(&c1, 0);
    let finite = (0..=SIGMA_ORDER).all(|k| sigma.at(k, 0).is_finite())
        && (0..=OMEGA_ORDER).all(|k| omega.at(k, 0).is_finite())
        && finite3(tangent)
        && finite3(n0);
    if !finite {
        return Err(Halt::Fail(Fail::Singular));
    }
    Ok(Jets {
        sigma,
        omega,
        tangent,
        normal: n0,
    })
}

/// The local curve `sigma e^{i phi}` about its start, with `phi' = omega` and `phi(0) = phi0`, as
/// its two components' series (C.2).
fn local(j: &Jets, phi0: Ivl, tr: Trunc) -> [Ser<Ivl>; 2] {
    let mut phi = Ser::constant(zero());
    for k in 1..=SIGMA_ORDER {
        phi.set(k, 0, j.omega.at(k - 1, 0) / Ivl::from(k as f64));
    }
    let (s0, c0) = sin_cos_certified(phi0);
    let mut cos = Ser::constant(c0);
    let mut sin = Ser::constant(s0);
    for k in 1..=SIGMA_ORDER {
        let (mut ck, mut sk) = (zero(), zero());
        for jj in 1..=k {
            let w = Ivl::from(jj as f64) * phi.at(jj, 0);
            ck = ck + w * sin.at(k - jj, 0);
            sk = sk + w * cos.at(k - jj, 0);
        }
        let kf = Ivl::from(k as f64);
        cos.set(k, 0, zero() - ck / kf);
        sin.set(k, 0, sk / kf);
    }
    [j.sigma.mul(&cos, tr), j.sigma.mul(&sin, tr)]
}

impl Pose {
    /// The pose at `point` heading at `angle` from the flat's x axis.
    #[must_use]
    pub fn at(point: Point2, angle: f64) -> Pose {
        let (sin, cos) = sin_cos_certified(Ivl::from(angle));
        Pose {
            point: [Ivl::from(point.x), Ivl::from(point.y)],
            direction: [cos, sin],
        }
    }

    /// This pose turned by `turn` = (cos, sin).
    #[must_use]
    pub fn turned(&self, turn: [Ivl; 2]) -> Pose {
        Pose {
            point: self.point,
            direction: cmul(self.direction, turn),
        }
    }
}

/// The turn (cos, sin) of the flat tangent where the curve's space tangent goes from `a` to `b` on
/// the surface of normal direction `n`: the development keeps the angle between them about `n`.
#[must_use]
pub fn turn(a: V3<Ivl>, b: V3<Ivl>, n: V3<Ivl>) -> [Ivl; 2] {
    let la = dot(a, a).sqrt();
    let lb = dot(b, b).sqrt();
    let ln = dot(n, n).sqrt();
    let cos = dot(a, b) / (la * lb);
    let sin = dot(n, cross(a, b)) / (la * lb * ln);
    [cos, sin]
}

/// The developed frame so far: the flat point and the tangent `rot(base, th)`, both enclosed.
#[derive(Clone, Copy)]
struct Walker {
    f: [Ivl; 2],
    base: [Ivl; 2],
    th: Ivl,
}

/// The span `[a, b]` of one knot cell (C.3): its cubic Hermite piece and the frame after it.
fn cell_span(c: &Curve, st: Walker, a: f64, b: f64, on: On) -> Stop<(FlatSpan, Walker)> {
    let tr = sure(Trunc::new(SIGMA_ORDER, 0))?;
    let m = 0.5 * (a + b);
    let ea = Ivl::from(m) - Ivl::from(a);
    let eb = Ivl::from(b) - Ivl::from(m);
    let h = Ivl::from(b) - Ivl::from(a);
    let jt = jets(c, on, Ivl::new(a, b))?;
    let jm = jets(c, on, Ivl::from(m))?;
    let ja = jets(c, on, Ivl::from(a))?;
    let jb = jets(c, on, Ivl::from(b))?;
    let (w0, w1, w2, w3) = (
        jm.omega.at(0, 0),
        jm.omega.at(1, 0),
        jm.omega.at(2, 0),
        jm.omega.at(3, 0),
    );
    let w4 = jt.omega.at(4, 0);
    let q = local(&jm, zero(), tr);
    let big = local(&jt, jt.omega.at(0, 0) * Ivl::new(-ea.hi, eb.hi), tr);

    let two = Ivl::from(2.0);
    let three = Ivl::from(3.0);
    let four = Ivl::from(4.0);
    let five = Ivl::from(5.0);
    let (ea2, eb2) = (ea * ea, eb * eb);
    let (ea3, eb3) = (ea2 * ea, eb2 * eb);
    let (ea4, eb4) = (ea3 * ea, eb3 * eb);
    let (ea5, eb5) = (ea4 * ea, eb4 * eb);
    let th_m =
        st.th + w0 * ea - w1 * ea2 / two + w2 * ea3 / three - w3 * ea4 / four + w4 * ea5 / five;
    let th_b =
        th_m + w0 * eb + w1 * eb2 / two + w2 * eb3 / three + w3 * eb4 / four + w4 * eb5 / five;

    let component = |qc: &Ser<Ivl>, bc: &Ser<Ivl>| {
        qc.at(0, 0) * (ea + eb)
            + qc.at(1, 0) * (eb2 - ea2) / two
            + qc.at(2, 0) * (eb3 + ea3) / three
            + qc.at(3, 0) * (eb4 - ea4) / four
            + bc.at(4, 0) * (ea5 + eb5) / five
    };
    let [qx, qy] = &q;
    let [bx, by] = &big;
    let [dx, dy] = cmul(rot(st.base, th_m), [component(qx, bx), component(qy, by)]);
    let [f0, f1] = st.f;
    let fb = [f0 + dx, f1 + dy];

    let m4 = 6.0 * det::hypot(bx.at(3, 0).mag(), by.at(3, 0).mag());
    let herm = (h * h * h * h * Ivl::from(m4) / Ivl::from(384.0)).hi;
    let (pa, ra) = mid_rad(st.f);
    let (pb, rb) = mid_rad(fb);
    let (da, dra) = mid_rad(scale(rot(st.base, st.th), ja.sigma.at(0, 0)));
    let (db, drb) = mid_rad(scale(rot(st.base, th_b), jb.sigma.at(0, 0)));
    let floor = rounding_floor(max_abs(&[pa, pb]), h.hi, max_abs(&[da, db]));
    let bound = bound_sum(&[
        herm,
        ra.max(rb),
        (h * Ivl::from(0.25 * dra.max(drb))).hi,
        floor,
    ]);
    if !(bound.is_finite() && fb.iter().all(|x| x.is_finite()) && th_b.is_finite()) {
        return Err(Halt::Fail(Fail::Singular));
    }
    Ok((
        FlatSpan {
            t: [a, b],
            p: [pa, pb],
            d: [da, db],
            bound,
        },
        Walker {
            f: fb,
            base: st.base,
            th: th_b,
        },
    ))
}

/// The sliver `[a, b]` between a part on cell `before` and one on `after` (C.4): the frame turns
/// by the normals' angle, and the sliver is a span when it has width. Its speed is hulled over
/// every cell of `cells` (the spans the sliver may lie on, in u and in v).
///
/// The span's bound needs no endpoint radius `r_b`: the net's point `L(t)` lies on the segment
/// from `P_a` to `P_b`, so `|L(t) - P_a| <= |P_b - P_a|`; `|P_a - f(a)| <= r_a` (`P_a` is the
/// middle of the box `F`); `|f(a) - f(t)| <= reach`. The triangle inequality gives
/// `|L(t) - f(t)| <= |P_b - P_a| + r_a + reach` for every `t` in the sliver, `t = b` included.
fn sliver(
    c: &Curve,
    st: Walker,
    t: [f64; 2],
    sites: (On, On),
    cells: [[usize; 2]; 2],
) -> Result<(Option<FlatSpan>, Walker)> {
    let (before, after) = sites;
    let [a, b] = t;
    let ja = jets(c, before, Ivl::new(a, b)).map_err(|h| h.into_error(t))?;
    let jb = jets(c, after, Ivl::new(a, b)).map_err(|h| h.into_error(t))?;
    let h = Ivl::from(b) - Ivl::from(a);
    let dl = Ivl::new(0.0, h.hi);
    let base = cmul(
        rot(st.base, st.th + dl * ja.omega.at(0, 0)),
        turn(ja.tangent, jb.tangent, jb.normal),
    );
    let th = dl * jb.omega.at(0, 0);
    if !(b > a) {
        return Ok((None, Walker { f: st.f, base, th }));
    }
    let mut speed = ja.sigma.at(0, 0).hull(jb.sigma.at(0, 0));
    for ku in real_spans(&c.cn.u, c.cn.p, c.cn.nu, cells[0]) {
        for kv in real_spans(&c.cn.v, c.cn.q, c.cn.nv, cells[1]) {
            let on = On {
                piece: after.piece,
                cell: [ku, kv],
            };
            let jc = jets(c, on, Ivl::new(a, b)).map_err(|h| h.into_error(t))?;
            speed = speed.hull(jc.sigma.at(0, 0));
        }
    }
    let reach = (speed * h).mag();
    let r = Ivl::new(-reach, reach);
    let [f0, f1] = st.f;
    let fb = [f0 + r, f1 + r];
    let (pa, ra) = mid_rad(st.f);
    let (pb, _) = mid_rad(fb);
    let chord = (pb - pa) / (b - a);
    let floor = rounding_floor(max_abs(&[pa, pb]), h.hi, max_abs(&[chord, chord]));
    let bound = bound_sum(&[upper_distance(pa, pb), ra, reach, floor]);
    if !(bound.is_finite() && fb.iter().all(|x| x.is_finite()) && th.is_finite()) {
        return Err(SolidError::develop(OP, DevelopFailure::Singular { t }));
    }
    Ok((
        Some(FlatSpan {
            t,
            p: [pa, pb],
            d: [chord, chord],
            bound,
        }),
        Walker { f: fb, base, th },
    ))
}

/// The spans `lo..=hi` of a coordinate with `knots` of degree `p` over `n` controls that are real
/// (their knots strictly increase).
fn real_spans(knots: &[f64], p: usize, n: usize, [lo, hi]: [usize; 2]) -> Vec<usize> {
    (lo.max(p)..=hi.min(n.saturating_sub(1)))
        .filter(|&k| matches!((knots.get(k), knots.get(k + 1)), (Some(a), Some(b)) if a < b))
        .collect()
}

/// The corner at knot `tau` between cells `before` and `after` (C.5 step 3): the frame turns by
/// the normals' angle and the turning rate restarts at zero.
fn corner(c: &Curve, st: Walker, tau: f64, before: On, after: On) -> Result<Walker> {
    let t = [tau, tau];
    let jl = jets(c, before, Ivl::from(tau)).map_err(|h| h.into_error(t))?;
    let jr = jets(c, after, Ivl::from(tau)).map_err(|h| h.into_error(t))?;
    let base = cmul(rot(st.base, st.th), turn(jl.tangent, jr.tangent, jr.normal));
    Ok(Walker {
        f: st.f,
        base,
        th: zero(),
    })
}

/// One step of the developed edge's parameter, in order: a span on a cell, a sliver between two
/// cells, or a corner where the cells on either side meet at a knot.
#[derive(Clone, Copy, Debug)]
enum Step {
    Cell {
        t: [f64; 2],
        on: On,
    },
    Sliver {
        t: [f64; 2],
        before: On,
        after: On,
        reach: [[usize; 2]; 2],
    },
    Corner {
        tau: f64,
        before: On,
        after: On,
    },
}

/// The steps of the pcurve over `range`: each piece's parts in order, a corner at each knot whose
/// multiplicity is the degree, and a sliver only between two parts on cells.
fn steps_of(k: &Kernel, flat: &Flat, pc: &NurbsCurve, range: [f64; 2]) -> Result<Vec<Step>> {
    let [r0, r1] = range;
    let mut parts: Vec<(usize, Part)> = Vec::new();
    for kp in pc.p..pc.n {
        let (Some(&a), Some(&b)) = (pc.u.get(kp), pc.u.get(kp + 1)) else {
            continue;
        };
        let (lo, hi) = (a.max(r0), b.min(r1));
        if a < b && lo < hi {
            for part in cells::parts(k, pc, kp, lo, hi, flat.nurbs(), flat.cells())? {
                parts.push((kp, part));
            }
        }
    }
    let on_of = |kp: usize, part: Part| part.cell.map(|cell| On { piece: kp, cell });
    let mut steps = Vec::new();
    for (i, &(kp, part)) in parts.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|j| parts.get(j)).copied();
        if let Some((pkp, ppart)) = prev {
            let m = kp - pkp;
            if pkp != kp && m > pc.p {
                return Err(not_spline());
            }
            if pkp != kp && m == pc.p {
                let [_, tau] = ppart.t;
                let (Some(before), Some(after)) = (on_of(pkp, ppart), on_of(kp, part)) else {
                    return Err(SolidError::develop(
                        OP,
                        DevelopFailure::KnotLine { t: [tau, tau] },
                    ));
                };
                steps.push(Step::Corner { tau, before, after });
            }
        }
        if let Some(on) = on_of(kp, part) {
            if !flat.covers(on.cell) {
                return Err(SolidError::develop(
                    OP,
                    DevelopFailure::OffSurface { t: part.t },
                ));
            }
            steps.push(Step::Cell { t: part.t, on });
        } else {
            let before = prev.and_then(|(pk, pp)| on_of(pk, pp));
            let after = parts.get(i + 1).and_then(|&(nk, np)| on_of(nk, np));
            let (Some(before), Some(after)) = (before, after) else {
                return Err(SolidError::develop(
                    OP,
                    DevelopFailure::KnotLine { t: part.t },
                ));
            };
            steps.push(Step::Sliver {
                t: part.t,
                before,
                after,
                reach: part.reach,
            });
        }
    }
    Ok(steps)
}

/// The pcurve as the B-spline the development reads: each control `(x w, y w, 0, w)`.
pub(crate) fn read_pcurve(pcurve: &Curve2) -> Result<NurbsCurve> {
    let (knots, controls): (&[f64], Vec<[f64; 4]>) = match pcurve {
        Curve2::Spline { knots, points } => (
            knots.as_slice(),
            points.iter().map(|&[x, y]| [x, y, 0.0, 1.0]).collect(),
        ),
        Curve2::RationalSpline { knots, homogeneous } => (
            knots.as_slice(),
            homogeneous
                .iter()
                .map(|&[x, y, w]| [x, y, 0.0, w])
                .collect(),
        ),
    };
    let n = controls.len();
    let p = knots.len().checked_sub(n + 1).ok_or_else(not_spline)?;
    let controls_ok = controls
        .iter()
        .all(|&[x, y, _, w]| x.is_finite() && y.is_finite() && w > 0.0);
    if !controls_ok || !basis_check(p, n, knots) {
        return Err(not_spline());
    }
    Ok(NurbsCurve {
        p,
        n,
        u: knots.to_vec(),
        pw: controls.iter().flatten().copied().collect(),
    })
}

/// The `i`-th of `cuts` equal parts of `[a, b]`; the last one ends at `b` itself.
fn cut(a: f64, b: f64, i: usize, cuts: usize) -> (f64, f64) {
    let at = |j: usize| {
        if j == cuts {
            b
        } else {
            a + (b - a) * (j as f64) / (cuts as f64)
        }
    };
    (at(i), at(i + 1))
}

fn keep(spans: &mut Vec<FlatSpan>, worst: &mut (f64, [f64; 2]), span: FlatSpan) {
    if span.bound > worst.0 {
        *worst = (span.bound, span.t);
    }
    spans.push(span);
}

/// How one level of cuts ended: every span proved, or the span that was not enclosed.
enum Walk {
    Stopped {
        fail: Fail,
        t: [f64; 2],
    },
    Complete {
        spans: Vec<FlatSpan>,
        bound: f64,
        at: [f64; 2],
        end: Pose,
    },
}

/// One level: every step in order, each cell cut into `2^level` spans (C.5 step 5).
fn walk(k: &Kernel, c: &Curve, steps: &[Step], start: &Pose, level: u32) -> Result<Walk> {
    let mut st = Walker {
        f: start.point,
        base: start.direction,
        th: zero(),
    };
    let mut spans: Vec<FlatSpan> = Vec::new();
    let mut worst: (f64, [f64; 2]) = (0.0, [0.0, 0.0]);
    for step in steps {
        match *step {
            Step::Corner { tau, before, after } => {
                st = corner(c, st, tau, before, after)?;
            }
            Step::Sliver {
                t,
                before,
                after,
                reach,
            } => {
                let (span, next) = sliver(c, st, t, (before, after), reach)?;
                st = next;
                if let Some(span) = span {
                    keep(&mut spans, &mut worst, span);
                }
            }
            Step::Cell { t: [a, b], on } => {
                let cuts = 1usize << level;
                for i in 0..cuts {
                    k.check_cancelled(OP)?;
                    let (ai, bi) = cut(a, b, i, cuts);
                    match cell_span(c, st, ai, bi, on) {
                        Ok((span, next)) => {
                            st = next;
                            keep(&mut spans, &mut worst, span);
                        }
                        Err(Halt::Fail(fail)) => {
                            return Ok(Walk::Stopped { fail, t: [ai, bi] });
                        }
                        Err(Halt::Error(e)) => return Err(e),
                    }
                }
            }
        }
    }
    let end = Pose {
        point: st.f,
        direction: rot(st.base, st.th),
    };
    Ok(Walk::Complete {
        spans,
        bound: worst.0,
        at: worst.1,
        end,
    })
}

/// The neutral curve's rate (not unit) and the surface's unit normal at one end of an edge, enclosed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndFrame {
    /// The rate of the neutral curve at the end.
    pub tangent: V3<Ivl>,
    /// The unit normal of the surface at the end.
    pub normal: V3<Ivl>,
}

/// An edge's pcurve read on a certified-flat surface over a range, ready to develop from any pose.
pub struct EdgeOn<'a> {
    flat: &'a Flat,
    pc: NurbsCurve,
    depth: f64,
    range: [f64; 2],
    steps: Vec<Step>,
}

/// Reads `pcurve` over `range` on `flat` at `depth`, its steps split at the knots and cells.
///
/// # Errors
///
/// `NotFinite` for a non-finite depth or range; the reading errors of `develop_edge`.
pub fn read_edge<'a>(
    k: &Kernel,
    flat: &'a Flat,
    depth: f64,
    pcurve: &Curve2,
    range: [f64; 2],
) -> Result<EdgeOn<'a>> {
    if !(depth.is_finite() && range.iter().all(|x| x.is_finite())) {
        return Err(SolidError::develop(OP, DevelopFailure::NotFinite));
    }
    let pc = read_pcurve(pcurve)?;
    let [r0, r1] = range;
    let (Some(&lo), Some(&hi)) = (pc.u.get(pc.p), pc.u.get(pc.n)) else {
        return Err(not_spline());
    };
    if !(lo <= r0 && r1 <= hi && r0 < r1) {
        return Err(SolidError::develop(
            OP,
            DevelopFailure::OffSurface { t: range },
        ));
    }
    let steps = steps_of(k, flat, &pc, range)?;
    Ok(EdgeOn {
        flat,
        pc,
        depth,
        range,
        steps,
    })
}

impl EdgeOn<'_> {
    /// The frames at the range's start and end. A range whose first or last step is not a cell
    /// (a sliver or a corner at the end) is a `KnotLine`.
    ///
    /// # Errors
    ///
    /// `KnotLine` as above; `Singular` and `PastFocal` where the jets at an end fail.
    pub fn frames(&self) -> Result<[EndFrame; 2]> {
        let [r0, r1] = self.range;
        let (
            Some(&Step::Cell {
                t: [a, _],
                on: first,
            }),
            Some(&Step::Cell {
                t: [_, b],
                on: last,
            }),
        ) = (self.steps.first(), self.steps.last())
        else {
            return Err(SolidError::develop(
                OP,
                DevelopFailure::KnotLine { t: [r0, r1] },
            ));
        };
        let c = Curve {
            pc: &self.pc,
            cn: self.flat.nurbs(),
            depth: self.depth,
        };
        let at = |on: On, t: f64| -> Result<EndFrame> {
            let j = jets(&c, on, Ivl::from(t)).map_err(|h| h.into_error([t, t]))?;
            Ok(EndFrame {
                tangent: j.tangent,
                normal: j.normal,
            })
        };
        Ok([at(first, a)?, at(last, b)?])
    }

    /// As `develop_edge` from `start`, the edge read once: the same value for the same input.
    ///
    /// # Errors
    ///
    /// As `develop_edge`.
    pub fn develop(&self, k: &Kernel, start: &Pose, target: f64) -> Result<DevelopedEdge> {
        self.develop_to(k, start, target, MAX_LEVEL)
    }

    /// The edge developed at exactly `level` (every cell cut into `2^level` spans) from `start`,
    /// whatever its bound is; the walk's refusal of a span is `AtLevel::Unproved`.
    ///
    /// # Errors
    ///
    /// `NotFinite` for a non-finite pose; `NoUnitDirection` for a direction box holding no unit
    /// vector; the errors of the jets.
    pub(crate) fn develop_at(&self, k: &Kernel, start: &Pose, level: u32) -> Result<AtLevel> {
        if !start
            .point
            .iter()
            .chain(start.direction.iter())
            .all(|x| x.is_finite())
        {
            return Err(SolidError::develop(OP, DevelopFailure::NotFinite));
        }
        if !holds_unit_vector(start.direction) {
            return Err(SolidError::develop(OP, DevelopFailure::NoUnitDirection));
        }
        let c = Curve {
            pc: &self.pc,
            cn: self.flat.nurbs(),
            depth: self.depth,
        };
        match walk(k, &c, &self.steps, start, level)? {
            Walk::Complete {
                spans,
                bound,
                at,
                end,
            } => Ok(AtLevel::Proved {
                edge: DevelopedEdge { spans, bound, end },
                at,
            }),
            Walk::Stopped { fail, t } => Ok(AtLevel::Unproved(Halt::Fail(fail).into_error(t))),
        }
    }

    /// The development of the read edge (C.5): the levels of cuts from coarse to `max_level`, the
    /// first whose largest span bound is within `target` is returned.
    fn develop_to(
        &self,
        k: &Kernel,
        start: &Pose,
        target: f64,
        max_level: u32,
    ) -> Result<DevelopedEdge> {
        if !(target > 0.0) {
            return Err(SolidError::develop(OP, DevelopFailure::NotFinite));
        }
        for level in 0..max_level {
            if let AtLevel::Proved { edge, .. } = self.develop_at(k, start, level)? {
                if edge.bound <= target {
                    return Ok(edge);
                }
            }
        }
        match self.develop_at(k, start, max_level)? {
            AtLevel::Proved { edge, .. } if edge.bound <= target => Ok(edge),
            AtLevel::Proved { edge, at } => Err(SolidError::develop(
                OP,
                DevelopFailure::NotCertified {
                    t: at,
                    bound: edge.bound,
                    target,
                },
            )),
            AtLevel::Unproved(e) => Err(e),
        }
    }
}

/// One level's development of an edge: the edge with its worst span's parameter, or the refusal
/// of a span at that level.
pub(crate) enum AtLevel {
    /// The level completed: the developed edge, and the parameter of its worst span.
    Proved {
        /// The developed edge; its `bound` is the largest span bound.
        edge: DevelopedEdge,
        /// The parameter range of the span of the largest bound.
        at: [f64; 2],
    },
    /// The level refused a span: its error.
    Unproved(SolidError),
}

/// The edge of `pcurve` over `range` on the certified-flat `flat`, at `depth` along its normal,
/// developed from `start` into Hermite spans each within `target` of the developed curve.
///
/// # Errors
///
/// `NotFinite` for a non-finite input; `NotSpline` for a pcurve the development does not read;
/// `OffSurface` where the pcurve leaves the certified cells; `Singular`, `PastFocal` and
/// `KnotLine` for the refusals of the jets and the knot lines; `NotCertified` when the finest level
/// does not reach `target`.
pub fn develop_edge(
    k: &Kernel,
    flat: &Flat,
    depth: f64,
    pcurve: &Curve2,
    range: [f64; 2],
    start: &Pose,
    target: f64,
) -> Result<DevelopedEdge> {
    read_edge(k, flat, depth, pcurve, range)?.develop(k, start, target)
}

/// Where a developed curve is in the flat and which way it heads: enclosures of the point and of
/// the unit tangent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The point's enclosure in the flat.
    pub point: [Ivl; 2],
    /// The unit tangent's enclosure, `(cos, sin)` of the heading.
    pub direction: [Ivl; 2],
}

/// Whether the direction box holds a unit vector: its least squared length is at most 1 and its
/// greatest at least 1, each rounded outward.
fn holds_unit_vector([dx, dy]: [Ivl; 2]) -> bool {
    round_down(dx.mig() * dx.mig() + dy.mig() * dy.mig()) <= 1.0
        && round_up(dx.mag() * dx.mag() + dy.mag() * dy.mag()) >= 1.0
}

/// One cubic Hermite piece of the net: over `t`, from `p[0]` with rate `d[0]` to `p[1]` with rate `d[1]`;
/// every point of it within `bound` of the developed curve at the same parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatSpan {
    /// The parameter range `[start, end]` of the span.
    pub t: [f64; 2],
    /// The flat points at its ends.
    pub p: [Vec2; 2],
    /// The flat rates at its ends.
    pub d: [Vec2; 2],
    /// The largest distance of the span from the developed curve over `t`.
    pub bound: f64,
}

/// A developed edge: its spans in order, the largest span bound, and the pose at its end.
#[derive(Clone, Debug, PartialEq)]
pub struct DevelopedEdge {
    /// The spans, end to end, in parameter order.
    pub spans: Vec<FlatSpan>,
    /// The largest of the spans' bounds.
    pub bound: f64,
    /// The pose at the edge's end.
    pub end: Pose,
}

impl FlatSpan {
    /// The net's point at `t`, the Hermite cubic of the span's ends and rates.
    #[must_use]
    pub fn point(&self, t: f64) -> Vec2 {
        let [t0, t1] = self.t;
        let [p0, p1] = self.p;
        let [d0, d1] = self.d;
        let h = t1 - t0;
        let s = (t - t0) / h;
        let h00 = (1.0 + 2.0 * s) * (1.0 - s) * (1.0 - s);
        let h10 = s * (1.0 - s) * (1.0 - s) * h;
        let h01 = s * s * (3.0 - 2.0 * s);
        let h11 = -(s * s * (1.0 - s)) * h;
        p0 * h00 + d0 * h10 + p1 * h01 + d1 * h11
    }

    /// The span as a cubic Bézier.
    #[must_use]
    pub fn seg(&self) -> Seg2 {
        let [t0, t1] = self.t;
        let [p0, p3] = self.p;
        let [d0, d1] = self.d;
        let third = (t1 - t0) / 3.0;
        Seg2::Cubic {
            p0,
            p1: p0 + d0 * third,
            p2: p3 - d1 * third,
            p3,
        }
    }
}

#[cfg(test)]
#[path = "edge_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
