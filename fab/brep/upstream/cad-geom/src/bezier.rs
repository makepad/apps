//! Rational Bézier curves in space on plain numbers: the homogeneous control point ([`HPoint`]),
//! de Casteljau evaluation and splitting ([`bezier_point`], [`split`]), and the span a sweep path
//! follows ([`SpaceBezier`]: its point, derivative, length by Gauss–Legendre, the point a share
//! of the way along it by length, and its polyline within a tolerance).
//!
//! One implementation for every kernel and application: the kernel interface's path span holds a
//! [`SpaceBezier`], and the code moved here unchanged, operation for operation, so its results are
//! bit-identical (pinned in the tests below).
//!
//! Reference: Piegl & Tiller, *The NURBS Book* (2nd ed.), §1.4 (de Casteljau).

use std::ops::{Add, AddAssign, Mul, Sub};

use cad_values::{MAX_BEZIER_CTRL, MAX_BEZIER_DEGREE, Vec3};

/// A homogeneous control point `(x·w, y·w, z·w, w)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HPoint {
    /// x·w.
    pub x: f64,
    /// y·w.
    pub y: f64,
    /// z·w.
    pub z: f64,
    /// The weight.
    pub w: f64,
}

impl HPoint {
    /// All zero, weight included (no point).
    pub const ZERO: HPoint = HPoint {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 0.0,
    };

    /// The point `p` with weight `w`.
    pub fn weighted(p: Vec3, w: f64) -> HPoint {
        HPoint {
            x: p.x * w,
            y: p.y * w,
            z: p.z * w,
            w,
        }
    }
    /// The Cartesian point, if the weight is usable.
    pub fn project(self) -> Option<Vec3> {
        let p = Vec3::new(self.x / self.w, self.y / self.w, self.z / self.w);
        (self.w.abs() > f64::MIN_POSITIVE && p.is_finite()).then_some(p)
    }
    /// The weighted coordinates `(x·w, y·w, z·w)`.
    pub fn xyz(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
    /// Whether every coordinate and the weight are finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }
}

impl Add for HPoint {
    type Output = HPoint;
    fn add(self, o: HPoint) -> HPoint {
        HPoint {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
            w: self.w + o.w,
        }
    }
}
impl Sub for HPoint {
    type Output = HPoint;
    fn sub(self, o: HPoint) -> HPoint {
        HPoint {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
            w: self.w - o.w,
        }
    }
}
impl Mul<f64> for HPoint {
    type Output = HPoint;
    fn mul(self, k: f64) -> HPoint {
        HPoint {
            x: self.x * k,
            y: self.y * k,
            z: self.z * k,
            w: self.w * k,
        }
    }
}
impl AddAssign for HPoint {
    fn add_assign(&mut self, o: HPoint) {
        *self = *self + o;
    }
}

/// A Bézier curve's point at `x ∈ [0, 1]` (de Casteljau, NURBS Book §1.4).
pub fn bezier_point(ctrl: &[HPoint], x: f64) -> HPoint {
    split(ctrl, x).0.last().copied().unwrap_or(HPoint::ZERO)
}

/// Split a Bézier curve at `x` (de Casteljau): control points of `[0, x]` and `[x, 1]`.
pub fn split(ctrl: &[HPoint], x: f64) -> (Vec<HPoint>, Vec<HPoint>) {
    let mut left = Vec::with_capacity(ctrl.len());
    let mut right = Vec::with_capacity(ctrl.len());
    let mut pts = ctrl.to_vec();
    while let (Some(&f), Some(&l)) = (pts.first(), pts.last()) {
        left.push(f);
        right.push(l);
        pts = pts
            .windows(2)
            .map(|w| {
                if let [a, b] = w {
                    *a * (1.0 - x) + *b * x
                } else {
                    HPoint::ZERO
                }
            })
            .collect();
    }
    right.reverse();
    (left, right)
}

/// Rounds of halving [`chain_meets_itself`] tries before it answers that the chain may meet
/// itself.
const MEET_ROUNDS: usize = 16;

/// The most pieces [`chain_meets_itself`] halves a chain into.
const MEET_PIECES: usize = 2048;

/// Whether the curve made of the rational Bézier pieces `chain`, end to end, in the x-y plane,
/// crosses or touches itself (`closed`: the last piece also runs into the first). `false` says it
/// does neither; `true` also where that cannot be shown: a cusp, a weight that is not positive,
/// stretches nearer than a millionth of the curve's size, or too many pieces.
///
/// A stretch whose control polygon legs all lie within a right angle of one direction only goes
/// forward along it, so it cannot meet itself; two other pieces cannot meet where the boxes round
/// their control points are apart. Pieces neither settles are halved and asked again.
pub fn chain_meets_itself(chain: &[Vec<HPoint>], closed: bool) -> bool {
    let usable = |p: &HPoint| p.is_finite() && p.w > 0.0;
    if !chain.iter().all(|c| !c.is_empty() && c.iter().all(usable)) {
        return true;
    }
    let extent = chain.iter().flatten().fold(0.0, |m: f64, p| {
        m.max((p.x / p.w).abs()).max((p.y / p.w).abs())
    });
    let near = 1e-6 * (1.0 + extent);
    let mut pieces = chain.to_vec();
    for _ in 0..MEET_ROUNDS {
        if pieces.len() > MEET_PIECES {
            return true;
        }
        let shapes: Vec<PlaneShape> = pieces.iter().map(|c| PlaneShape::of(c)).collect();
        let mut open = vec![false; shapes.len()];
        // The directions every piece up to one goes forward along, and every piece from one on:
        // a closed chain's other way round from one piece to another.
        let up_to: Vec<u8> = shapes
            .iter()
            .scan(u8::MAX, |m, s| {
                *m &= s.forward;
                Some(*m)
            })
            .collect();
        let mut from: Vec<u8> = shapes
            .iter()
            .rev()
            .scan(u8::MAX, |m, s| {
                *m &= s.forward;
                Some(*m)
            })
            .collect();
        from.reverse();
        let mut unsettled = Vec::new();
        for (i, (a, before)) in shapes.iter().zip(&up_to).enumerate() {
            let mut run = a.forward;
            if run == 0 {
                unsettled.push(i);
            }
            for (j, (b, after)) in shapes.iter().zip(&from).enumerate().skip(i + 1) {
                run &= b.forward;
                if run == 0 && !(closed && before & after != 0) && a.may_meet(b, near) {
                    unsettled.extend([i, j]);
                }
            }
        }
        if unsettled.is_empty() {
            return false;
        }
        for i in unsettled {
            if let Some(o) = open.get_mut(i) {
                *o = true;
            }
        }
        pieces = pieces
            .into_iter()
            .zip(open)
            .flat_map(|(c, halve)| {
                if halve {
                    let (a, b) = split(&c, 0.5);
                    vec![a, b]
                } else {
                    vec![c]
                }
            })
            .collect();
    }
    true
}

/// What [`chain_meets_itself`] asks of one piece.
struct PlaneShape {
    /// The low and high corners of the box round its control points.
    low: (f64, f64),
    high: (f64, f64),
    /// A bit for each of eight directions that every leg of its control polygon goes forward
    /// along.
    forward: u8,
}

impl PlaneShape {
    fn of(ctrl: &[HPoint]) -> PlaneShape {
        const WAYS: [(f64, f64); 8] = [
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (-1.0, 1.0),
            (-1.0, 0.0),
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
        ];
        let points: Vec<(f64, f64)> = ctrl.iter().map(|p| (p.x / p.w, p.y / p.w)).collect();
        let mut low = (f64::INFINITY, f64::INFINITY);
        let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &(x, y) in &points {
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        let mut forward = u8::MAX;
        for (a, b) in points.iter().zip(points.iter().skip(1)) {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            if dx == 0.0 && dy == 0.0 {
                continue;
            }
            for (bit, way) in WAYS.iter().enumerate() {
                if dx * way.0 + dy * way.1 <= 0.0 {
                    forward &= !(1 << bit);
                }
            }
        }
        PlaneShape { low, high, forward }
    }

    fn may_meet(&self, o: &PlaneShape, near: f64) -> bool {
        self.low.0 <= o.high.0 + near
            && o.low.0 <= self.high.0 + near
            && self.low.1 <= o.high.1 + near
            && o.low.1 <= self.high.1 + near
    }
}

use crate::sketch::{len3 as len, unit3 as normalized};

/// A rational Bézier span in space (a sweep path's free-form segment): degree
/// 1…[`MAX_BEZIER_DEGREE`], homogeneous control points `(x·w, y·w, z·w, w)` with positive weights,
/// on 0…1. A drawn 3D spline's spans are cubics of weight one; an edge's NURBS curve and an
/// ellipse are spans of their degree, exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceBezier {
    n: u8,
    p: [HPoint; MAX_BEZIER_CTRL],
}

/// Pieces a span's length is integrated over (8-point Gauss–Legendre on each).
const LENGTH_PIECES: usize = 16;

/// Nodes and weights of the 8-point Gauss–Legendre rule on [-1, 1].
const GAUSS_8: [(f64, f64); 8] = [
    (-0.960_289_856_497_536_2, 0.101_228_536_290_376_26),
    (-0.796_666_477_413_626_7, 0.222_381_034_453_374_47),
    (-0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (-0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_47),
    (0.960_289_856_497_536_2, 0.101_228_536_290_376_26),
];

impl SpaceBezier {
    /// The span over `ctrl` (2…[`MAX_BEZIER_CTRL`] finite homogeneous points, positive weights).
    pub fn new(ctrl: &[HPoint]) -> Option<SpaceBezier> {
        let n = u8::try_from(ctrl.len().checked_sub(1)?).ok()?;
        if !(1..=MAX_BEZIER_DEGREE as u8).contains(&n)
            || ctrl
                .iter()
                .any(|q| !q.is_finite() || q.w.is_nan() || q.w <= 0.0)
        {
            return None;
        }
        let mut p = [HPoint::ZERO; MAX_BEZIER_CTRL];
        p.get_mut(..ctrl.len())?.copy_from_slice(ctrl);
        Some(SpaceBezier { n, p })
    }

    /// The cubic over `p` (weights one).
    pub fn cubic(p: [Vec3; 4]) -> Option<SpaceBezier> {
        SpaceBezier::new(&p.map(|q| HPoint::weighted(q, 1.0)))
    }

    /// Its degree (1…[`MAX_BEZIER_DEGREE`]).
    pub fn degree(&self) -> usize {
        usize::from(self.n)
    }

    /// The homogeneous control points.
    pub fn ctrl(&self) -> &[HPoint] {
        self.p.get(..=self.degree()).unwrap_or(&[])
    }

    /// The point at `x` (0…1).
    pub fn point(&self, x: f64) -> Option<Vec3> {
        bezier_point(self.ctrl(), x).project()
    }

    /// Its first control point (the origin if that has no point).
    pub fn start(&self) -> Vec3 {
        self.ctrl()
            .first()
            .and_then(|q| q.project())
            .unwrap_or_default()
    }

    /// Its last control point (the origin if that has no point).
    pub fn end(&self) -> Vec3 {
        self.ctrl()
            .last()
            .and_then(|q| q.project())
            .unwrap_or_default()
    }

    /// Its vector area ½∫ (r − `about`) × r′, by 8-point Gauss–Legendre on each of
    /// [`LENGTH_PIECES`] pieces: exact to rounding for a polynomial span of degree up to 8 (the
    /// integrand's degree is at most twice the span's less one), and for a span in a plane
    /// square to that plane however it is weighted, since every sample is. The vector areas of a
    /// closed chain of spans, about one point, add up to the area it encloses along its normal.
    pub fn vector_area(&self, about: Vec3) -> Option<Vec3> {
        let mut sum = Vec3::new(0.0, 0.0, 0.0);
        for i in 0..LENGTH_PIECES {
            let (a, b) = (
                i as f64 / LENGTH_PIECES as f64,
                (i + 1) as f64 / LENGTH_PIECES as f64,
            );
            let (mid, half) = (0.5 * (a + b), 0.5 * (b - a));
            for (x, w) in GAUSS_8 {
                let t = mid + half * x;
                let (p, d) = (self.point(t)?, self.derivative(t)?);
                let r = Vec3::new(p.x - about.x, p.y - about.y, p.z - about.z);
                let k = 0.5 * w * half;
                sum = Vec3::new(
                    sum.x + k * (r.y * d.z - r.z * d.y),
                    sum.y + k * (r.z * d.x - r.x * d.z),
                    sum.z + k * (r.x * d.y - r.y * d.x),
                );
            }
        }
        Some(sum)
    }

    /// The derivative at `x`: the quotient rule on the homogeneous curve and its hodograph.
    pub fn derivative(&self, x: f64) -> Option<Vec3> {
        let c = self.ctrl();
        let n = self.degree() as f64;
        let hodograph: Vec<HPoint> = c
            .windows(2)
            .map(|w| {
                if let [a, b] = w {
                    (*b - *a) * n
                } else {
                    HPoint::ZERO
                }
            })
            .collect();
        let (h, d) = (bezier_point(c, x), bezier_point(&hodograph, x));
        (h.w.abs() > f64::MIN_POSITIVE)
            .then(|| (d.xyz() * h.w - h.xyz() * d.w) * (1.0 / (h.w * h.w)))
            .filter(|v| v.is_finite())
    }

    /// The span the other way round.
    #[must_use]
    pub fn reversed(&self) -> SpaceBezier {
        let mut r = *self;
        if let Some(c) = r.p.get_mut(..=self.degree()) {
            c.reverse();
        }
        r
    }

    /// The span carried by the affine map `f` of points (weights kept: an affine image of a
    /// rational Bézier is the Bézier of the images of its control points).
    pub fn mapped(&self, f: impl Fn(Vec3) -> Vec3) -> Option<SpaceBezier> {
        let ctrl: Vec<HPoint> = self
            .ctrl()
            .iter()
            .map(|q| q.project().map(|p| HPoint::weighted(f(p), q.w)))
            .collect::<Option<_>>()?;
        SpaceBezier::new(&ctrl)
    }

    /// The control points as `(x, y, z, weight)`: Cartesian points with their weights.
    pub fn weighted_points(&self) -> Option<Vec<[f64; 4]>> {
        self.ctrl()
            .iter()
            .map(|q| q.project().map(|p| [p.x, p.y, p.z, q.w]))
            .collect()
    }

    fn speed(&self, x: f64) -> Option<f64> {
        self.derivative(x).map(len)
    }

    /// The length from `a` to `b` (8-point Gauss–Legendre).
    fn length_between(&self, a: f64, b: f64) -> Option<f64> {
        let (mid, half) = (0.5 * (a + b), 0.5 * (b - a));
        GAUSS_8.iter().try_fold(0.0, |sum, (x, w)| {
            Some(sum + w * half * self.speed(mid + half * x)?)
        })
    }

    /// The length before each of the [`LENGTH_PIECES`] pieces, and the whole length last.
    fn lengths(&self) -> Option<Vec<f64>> {
        let mut out = vec![0.0];
        for i in 0..LENGTH_PIECES {
            let (a, b) = (
                i as f64 / LENGTH_PIECES as f64,
                (i + 1) as f64 / LENGTH_PIECES as f64,
            );
            out.push(out.last().copied().unwrap_or(0.0) + self.length_between(a, b)?);
        }
        out.last().is_some_and(|t| t.is_finite()).then_some(out)
    }

    /// Its length (`None` for a span that does not evaluate).
    pub fn length(&self) -> Option<f64> {
        self.lengths()?.last().copied()
    }

    /// The point `f` (0…1) of the way along the span by length, and the unit direction there.
    pub fn along(&self, f: f64) -> Option<(Vec3, Vec3)> {
        let table = self.lengths()?;
        let want = table.last()? * f.clamp(0.0, 1.0);
        let k = table
            .partition_point(|l| *l <= want)
            .saturating_sub(1)
            .min(LENGTH_PIECES - 1);
        let (a, before) = (k as f64 / LENGTH_PIECES as f64, *table.get(k)?);
        let (mut lo, mut hi) = (a, (k + 1) as f64 / LENGTH_PIECES as f64);
        for _ in 0..60 {
            let x = 0.5 * (lo + hi);
            if before + self.length_between(a, x)? < want {
                lo = x;
            } else {
                hi = x;
            }
        }
        let x = 0.5 * (lo + hi);
        Some((self.point(x)?, normalized(self.derivative(x)?)?))
    }

    /// Points along the span, without its start, every chord within `tol` of it (by the bound
    /// on the homogeneous second differences, as for a polynomial span of weight one; a rational
    /// span's homogeneous bound over its smallest weight).
    pub fn polyline(&self, tol: f64) -> Vec<Vec3> {
        let c = self.ctrl();
        let n = self.degree() as f64;
        let wmin = c
            .iter()
            .map(|q| q.w)
            .fold(f64::INFINITY, f64::min)
            .max(1e-12);
        let bend = c
            .windows(3)
            .map(|w| {
                if let [a, b, c] = w {
                    len((*a - *b * 2.0 + *c).xyz())
                } else {
                    0.0
                }
            })
            .fold(0.0, f64::max)
            * n
            * (n - 1.0).max(1.0)
            / wmin;
        let k = ((bend / (8.0 * tol.max(1e-9))).sqrt().ceil() as usize).clamp(1, 512);
        (1..=k)
            .filter_map(|i| self.point(i as f64 / k as f64))
            .collect()
    }
}

#[cfg(test)]
#[path = "bezier_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
