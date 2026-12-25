//! The closest points between an ellipse, whole or over a range of its parameter, and a point, a
//! segment, a circle or circular arc, an unbounded plane or another whole ellipse, on the ellipse
//! itself rather than on a polyline drawn through it (SolidCraft's Measure used a 97-point
//! polyline, up to about 0.26 mm off on a 500 by 100 ellipse). solidcore-ops' curve queries call
//! it for ellipse records, so every caller gets the one method.
//!
//! The ellipse is `c + u·cos t + v·sin t`, over `t` in `[lo, hi]` (at most one turn).
//!
//! - **A point:** Eberly's robust distance to an ellipse, the bracketed root of the quartic in
//!   the ellipse's own axes (D. Eberly, "Distance from a Point to an Ellipse, an Ellipsoid, or a
//!   Hyperellipsoid", Geometric Tools, 2013). It is global by construction. A point off the
//!   ellipse's plane uses its projection onto it; the height adds in quadrature. Over a range
//!   that leaves out Eberly's foot, the branch-and-bound below.
//! - **A plane:** the signed height of the ellipse over it is `h + R·cos(t − φ)`, so the least
//!   distance is `max(0, |h| − R)`, a closed form. Over a range that leaves out where it is
//!   reached, the branch-and-bound below.
//! - **A segment, a circle or arc, or another ellipse:** a certified branch-and-bound over `t`. The
//!   distance from a moving point to a fixed set is 1-Lipschitz in the point, and on an interval
//!   of `t` the point moves at most `L` per radian, its greatest speed there (see
//!   [`Ellipse::speed_bound`]). So on an interval of width `w`, the distance at its middle minus
//!   `L·w/2` is a lower bound for the whole interval. The search splits the interval with the
//!   least lower bound until the best distance found is within [`TOLERANCE`] times the
//!   ellipse's size of the least lower bound, or until [`SPLIT_CAP`] splits. The point of the
//!   other set nearest a point of the ellipse is a closed form for a segment, a circle and an arc,
//!   and Eberly's for another ellipse. The caller's `cancelled` is asked every [`CANCEL_POLL`]
//!   splits, so a live measurement stays cancellable. Where the bound closes the answer is certified (up to the
//!   rounding of each distance, a few ulps of the coordinates, far below the tolerance); where
//!   the cap stops it, [`Closest::certified`] is false and [`Closest::gap`] says how much lower
//!   the true distance could still be.

use cad_values::Vec3;

use crate::UnitVec3;
use crate::det::{self, DetMath};
use crate::vec_geom::Vec3Geom;

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// An ellipse: its centre and its semi-major and semi-minor axis vectors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    /// The centre.
    pub center: Vec3,
    /// From the centre to the end of the major axis (any axis will do: the two need only be
    /// perpendicular).
    pub u: Vec3,
    /// From the centre to the end of the other axis.
    pub v: Vec3,
}

/// What an ellipse is measured against.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// A point.
    Point(Vec3),
    /// The segment between two points.
    Segment(Vec3, Vec3),
    /// A whole circle.
    Circle {
        /// Its centre.
        center: Vec3,
        /// The normal of its plane.
        axis: UnitVec3,
        /// Its radius.
        radius: f64,
    },
    /// A circular arc: from `center + radius·start`, `angle` radians round `axis` by the right
    /// hand.
    Arc {
        /// Its centre.
        center: Vec3,
        /// The normal of its plane.
        axis: UnitVec3,
        /// The unit direction from the centre to its start, perpendicular to `axis`.
        start: Vec3,
        /// Its radius.
        radius: f64,
        /// How far round it runs, in radians, in `(0, 2π]`.
        angle: f64,
    },
    /// A plane that runs on for ever (a datum plane).
    Plane {
        /// A point on it.
        point: Vec3,
        /// Its normal.
        normal: UnitVec3,
    },
    /// Another whole ellipse.
    Ellipse(Ellipse),
}

/// The closest points of an ellipse and a target, and whether the search proved them closest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    /// The distance between [`Closest::on_ellipse`] and [`Closest::on_target`].
    pub distance: f64,
    /// The point on the ellipse.
    pub on_ellipse: Vec3,
    /// The point on the target.
    pub on_target: Vec3,
    /// The ellipse's parameter `t` at [`Closest::on_ellipse`], within the range asked.
    pub parameter: f64,
    /// True where a closed form gave the answer or the search's lower bound closed to within
    /// [`TOLERANCE`] of it; false where the search stopped at [`SPLIT_CAP`] first.
    pub certified: bool,
    /// How much lower than [`Closest::distance`] the true closest distance could be: 0 for a
    /// closed form, at most [`TOLERANCE`] times the ellipse's size where certified, and the
    /// bound left open where not.
    pub gap: f64,
}

/// How close the branch-and-bound's best distance must come to its least lower bound, relative
/// to the ellipse's size (its greatest speed in `t`, the semi-major axis for perpendicular axes).
pub const TOLERANCE: f64 = 1e-9;
/// The most intervals the branch-and-bound splits before it gives up on closing the bound. Real
/// cases close in at most about 160 000 (a line nearly along a 500 by 100 ellipse's flat side);
/// what can't close is a distance that is the same all round, such as a round ellipse against a
/// circle about the same centre, where every interval must shrink to the tolerance.
pub const SPLIT_CAP: usize = 400_000;
/// The intervals a whole turn's search starts from (a range, its share, at least one).
const START: usize = 64;
/// Splits between two asks of the caller's `cancelled`.
pub const CANCEL_POLL: usize = 1024;

/// The search was stopped by its caller's `cancelled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;
/// Golden-section steps that polish the best parameter once the bound has closed: each keeps
/// 0.618 of the bracket, so 100 take it far below rounding.
const POLISH_STEPS: usize = 100;
/// The most bisection steps of Eberly's root: one per bit of an `f64`'s range. The bisection
/// stops sooner, once the midpoint equals an end.
const ROOT_STEPS: usize = 1100;

impl Ellipse {
    /// The ellipse in the plane through `center` with normal `normal`, its major axis running to
    /// `major_end` and its other semi-axis `minor_radius` long, as a sketch draws one. `None` for
    /// a major axis of no length or along the normal.
    #[must_use]
    pub fn in_plane(
        center: Vec3,
        major_end: Vec3,
        normal: UnitVec3,
        minor_radius: f64,
    ) -> Option<Ellipse> {
        let u = major_end - center;
        let v = normal.vec().cross(u).normalized()? * minor_radius;
        (u.is_finite() && v.is_finite()).then_some(Ellipse { center, u, v })
    }

    /// The ellipse `origin + a·cos t·x_axis + b·sin t·y_axis`, as an ellipse record has it (the
    /// same parameter).
    #[must_use]
    pub fn from_frame(origin: Vec3, x_axis: Vec3, y_axis: Vec3, a: f64, b: f64) -> Ellipse {
        Ellipse {
            center: origin,
            u: x_axis * a,
            v: y_axis * b,
        }
    }

    /// The point at parameter `t`: `c + u·cos t + v·sin t`.
    #[must_use]
    pub fn at(&self, t: f64) -> Vec3 {
        self.center + self.u * t.det_cos() + self.v * t.det_sin()
    }

    /// The ellipse's own axes: the semi-axis lengths `a ≥ b ≥ 0` and the unit vectors along
    /// them. The major direction is `None` for an ellipse shrunk to its centre, the minor one
    /// for an ellipse flattened to a segment. `u` and `v` need not be perpendicular: turning `t`
    /// by `½·atan2(2u·v, |u|² − |v|²)` makes them so.
    fn axes(&self) -> (f64, f64, Option<Vec3>, Option<Vec3>) {
        let (uu, vv, uv) = (self.u.len2(), self.v.len2(), self.u.dot(self.v));
        let (major, minor) = if uv == 0.0 {
            if vv > uu {
                (self.v, self.u)
            } else {
                (self.u, self.v)
            }
        } else {
            let (s, c) = (0.5 * (2.0 * uv).det_atan2(uu - vv)).det_sin_cos();
            (self.u * c + self.v * s, self.v * c - self.u * s)
        };
        (
            major.len(),
            minor.len(),
            major.normalized(),
            minor.normalized(),
        )
    }

    /// The point of the ellipse nearest `p`, by Eberly's robust method in the ellipse's own
    /// axes: global, with no sampling. A point off the ellipse's plane is measured by its
    /// projection onto it.
    #[must_use]
    pub fn nearest(&self, p: Vec3) -> Vec3 {
        let (a, b, du, dv) = self.axes();
        let w = p - self.center;
        let Some(du) = du else {
            return self.center;
        };
        let x = w.dot(du);
        let Some(dv) = dv else {
            return self.center + du * x.clamp(-a, a);
        };
        let y = w.dot(dv);
        let (qx, qy) = nearest_in_quadrant(a, b, x.abs(), y.abs());
        self.center + du * qx.copysign(x) + dv * qy.copysign(y)
    }

    /// The parameter `t` of a point `q` on the ellipse: `cos t` and `sin t` solve
    /// `u·cos t + v·sin t = q − c` in the least-squares sense. `None` for an ellipse with no area
    /// (its axes parallel, or one of no length), where `t` is not fixed by the point.
    fn param_of(&self, q: Vec3) -> Option<f64> {
        let w = q - self.center;
        let (uu, vv, uv) = (self.u.len2(), self.v.len2(), self.u.dot(self.v));
        let det = uu * vv - uv * uv;
        if det.is_nan() || det <= 1e-24 * uu * vv {
            return None;
        }
        let (wu, wv) = (w.dot(self.u), w.dot(self.v));
        let (c, s) = ((vv * wu - uv * wv) / det, (uu * wv - uv * wu) / det);
        let t = s.det_atan2(c);
        t.is_finite().then_some(t)
    }

    /// The most the point moves per radian while `t` runs over `[lo, hi]`. Its speed squared is
    /// `|u|²sin²t + |v|²cos²t − 2u·v·sin t·cos t`, at most `|u|²S² + |v|²C² + 2|u·v|·S·C` with
    /// `S` and `C` the greatest `|sin t|` and `|cos t|` on the interval. Over a whole turn this
    /// is at most `max(|u|, |v|)` for perpendicular axes.
    fn speed_bound(&self, lo: f64, hi: f64) -> f64 {
        let (uu, vv, uv) = (self.u.len2(), self.v.len2(), self.u.dot(self.v).abs());
        let s = greatest_abs(f64::det_sin, lo, hi, FRAC_PI_2);
        let c = greatest_abs(f64::det_cos, lo, hi, 0.0);
        det::sqrt(uu * s * s + vv * c * c + 2.0 * uv * s * c)
    }
}

/// The greatest `|g(t)|` for `t` in `[lo, hi]`, where `g` is `sin` or `cos`, whose `|g|` reaches
/// 1 at `peak + kπ` and is monotonic between: 1 if the interval holds such a point, else the
/// larger end.
fn greatest_abs(g: impl Fn(f64) -> f64, lo: f64, hi: f64, peak: f64) -> f64 {
    let k = ((lo - peak) / PI).ceil();
    if peak + k * PI <= hi {
        1.0
    } else {
        g(lo).abs().max(g(hi).abs())
    }
}

/// Eberly's nearest point on the ellipse `x²/e0² + y²/e1² = 1` (`e0 ≥ e1 > 0`) to `(y0, y1)`,
/// both non-negative. The nearest point is `(r0·y0/(s + r0), y1/(s + 1))` with `r0 = (e0/e1)²`,
/// for the one root `s` of `(r0·z0/(s + r0))² + (z1/(s + 1))² = 1` in `[z1 − 1, |(r0·z0, z1)| −
/// 1]` (`z = y/e`), found by bisection; the axes are their own cases.
fn nearest_in_quadrant(e0: f64, e1: f64, y0: f64, y1: f64) -> (f64, f64) {
    if y1 > 0.0 {
        if y0 > 0.0 {
            let (z0, z1) = (y0 / e0, y1 / e1);
            let g = z0 * z0 + z1 * z1 - 1.0;
            if g == 0.0 {
                return (y0, y1);
            }
            let r0 = (e0 / e1) * (e0 / e1);
            let s = quartic_root(r0, z0, z1, g);
            (r0 * y0 / (s + r0), y1 / (s + 1.0))
        } else {
            (0.0, e1)
        }
    } else {
        let (numer, denom) = (e0 * y0, e0 * e0 - e1 * e1);
        if numer < denom {
            let x = numer / denom;
            (e0 * x, e1 * det::sqrt((1.0 - x * x).max(0.0)))
        } else {
            (e0, 0.0)
        }
    }
}

/// The bracketed root of Eberly's equation (see [`nearest_in_quadrant`]).
fn quartic_root(r0: f64, z0: f64, z1: f64, g: f64) -> f64 {
    let n0 = r0 * z0;
    let mut s0 = z1 - 1.0;
    let mut s1 = if g < 0.0 {
        0.0
    } else {
        det::hypot(n0, z1) - 1.0
    };
    let mut s = 0.0;
    for _ in 0..ROOT_STEPS {
        s = 0.5 * (s0 + s1);
        if s == s0 || s == s1 {
            break;
        }
        let (q0, q1) = (n0 / (s + r0), z1 / (s + 1.0));
        let g = q0 * q0 + q1 * q1 - 1.0;
        if g > 0.0 {
            s0 = s;
        } else if g < 0.0 {
            s1 = s;
        } else {
            break;
        }
    }
    s
}

impl Target {
    /// The arc from `center + radius·start` running `angle` radians round `axis`, `start` taken
    /// across `axis` (its part along it dropped) and to length 1. `None` for a `start` along
    /// `axis`, a radius not finite or below 0, or an angle outside `(0, 2π]`.
    #[must_use]
    pub fn arc(
        center: Vec3,
        axis: UnitVec3,
        start: Vec3,
        radius: f64,
        angle: f64,
    ) -> Option<Target> {
        let n = axis.vec();
        let start = (start - n * start.dot(n)).normalized()?;
        let ok = center.is_finite()
            && radius.is_finite()
            && radius >= 0.0
            && angle > 0.0
            && angle <= TAU;
        ok.then_some(Target::Arc {
            center,
            axis,
            start,
            radius,
            angle,
        })
    }

    /// The point of the target nearest `p`, in closed form or by Eberly's method: always the
    /// global nearest.
    fn nearest(&self, p: Vec3) -> Vec3 {
        match *self {
            Target::Point(q) => q,
            Target::Segment(a, b) => {
                let d = b - a;
                let len2 = d.len2();
                if len2.is_nan() || len2 <= 0.0 {
                    return a;
                }
                a + d * ((p - a).dot(d) / len2).clamp(0.0, 1.0)
            }
            Target::Circle {
                center,
                axis,
                radius,
            } => {
                let w = p - center;
                let radial = w - axis.vec() * w.dot(axis.vec());
                // A point on the axis is as near every point of the circle: any one will do.
                center + radial.normalized().unwrap_or_else(|| axis.vec().any_perp()) * radius
            }
            Target::Arc {
                center,
                axis,
                start,
                radius,
                angle,
            } => {
                // The distance to the point of the circle at angle θ grows with how far θ is round
                // from the point's own angle φ (`h² + ρ² + r² − 2ρr·cos(θ − φ)`), so the arc's
                // nearest point is the circle's where φ is on the arc, and else the end nearer
                // round. A point on the axis is as near every point: the start will do.
                let n = axis.vec();
                let y = n.cross(start);
                let w = p - center;
                let radial = w - n * w.dot(n);
                let at = |a: f64| center + (start * a.det_cos() + y * a.det_sin()) * radius;
                if radial.normalized().is_none() {
                    return at(0.0);
                }
                let mut phi = radial.dot(y).det_atan2(radial.dot(start));
                if phi < 0.0 {
                    phi += TAU;
                }
                if phi <= angle {
                    at(phi)
                } else if phi - angle <= TAU - phi {
                    at(angle)
                } else {
                    at(0.0)
                }
            }
            Target::Plane { point, normal } => p - normal.vec() * (p - point).dot(normal.vec()),
            Target::Ellipse(e) => e.nearest(p),
        }
    }
}

/// The closest points of the whole ellipse `e` and target `x`, certified where
/// [`Closest::certified`] says so. `None` for numbers that are not finite.
#[must_use]
pub fn closest(e: &Ellipse, x: &Target) -> Option<Closest> {
    closest_over(e, [0.0, TAU], x, &|| false).unwrap_or(None)
}

/// The closest points of ellipse `e` over `range` of its parameter (`lo ≤ hi`, at most one turn
/// counted) and target `x`, certified where [`Closest::certified`] says so. `cancelled` is asked
/// every [`CANCEL_POLL`] splits of the search. `None` for a range or numbers that are not
/// finite.
///
/// # Errors
/// [`Cancelled`] once `cancelled` says so.
pub fn closest_over(
    e: &Ellipse,
    range: [f64; 2],
    x: &Target,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Closest>, Cancelled> {
    capped(e, range, x, SPLIT_CAP, cancelled)
}

/// `t` as a parameter in `[lo, hi]` (by whole turns), if it is one: within rounding of an end
/// counts.
fn within(t: f64, lo: f64, hi: f64) -> Option<f64> {
    let t = lo + (t - lo).rem_euclid(TAU);
    let slack = 1e-12 * (1.0 + lo.abs().max(hi.abs()));
    if t <= hi + slack {
        Some(t.min(hi))
    } else if t >= lo + TAU - slack {
        Some(lo)
    } else {
        None
    }
}

/// [`closest_over`] with the branch-and-bound stopped after `cap` splits.
fn capped(
    e: &Ellipse,
    range: [f64; 2],
    x: &Target,
    cap: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Closest>, Cancelled> {
    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
        return Ok(None);
    }
    let hi = hi.min(lo + TAU);
    // A closed form where the range holds where it comes nearest; else the search.
    let quick = match *x {
        Target::Point(p) => {
            let q = e.nearest(p);
            e.param_of(q)
                .and_then(|t| within(t, lo, hi))
                .map(|t| Closest {
                    distance: q.dist(p),
                    on_ellipse: q,
                    on_target: p,
                    parameter: t,
                    certified: true,
                    gap: 0.0,
                })
        }
        Target::Plane { point, normal } => {
            let c = to_plane(e, point, normal, lo);
            within(c.parameter, lo, hi).map(|t| Closest { parameter: t, ..c })
        }
        _ => None,
    };
    let found = match quick {
        Some(c) => c,
        None => search(e, lo, hi, x, cap, cancelled)?,
    };
    let finite = found.distance.is_finite()
        && found.on_ellipse.is_finite()
        && found.on_target.is_finite()
        && found.parameter.is_finite()
        && found.gap.is_finite();
    Ok(finite.then_some(found))
}

/// The closest points of ellipse `e` and an unbounded plane. The ellipse's signed height over
/// the plane is `h + (n·u)·cos t + (n·v)·sin t = h + R·cos(t − φ)`. It crosses the plane where
/// `|h| ≤ R`, at `cos(t − φ) = −h/R`, and otherwise comes nearest at `t = φ` or `φ + π`, at
/// `|h| − R`. An ellipse parallel to the plane (`R = 0`) is as near everywhere: at `t = lo`.
fn to_plane(e: &Ellipse, point: Vec3, normal: UnitVec3, lo: f64) -> Closest {
    let n = normal.vec();
    let h = (e.center - point).dot(n);
    let (nu, nv) = (e.u.dot(n), e.v.dot(n));
    let r = det::hypot(nu, nv);
    let (cos_t, sin_t) = if r == 0.0 {
        (lo.det_cos(), lo.det_sin())
    } else {
        let (cp, sp) = (nu / r, nv / r);
        if h.abs() >= r {
            // Nearest at the low point (h > 0) or the high point (h < 0): t = φ + π or φ.
            let sign = if h > 0.0 { -1.0 } else { 1.0 };
            (sign * cp, sign * sp)
        } else {
            // Crossing at t = φ + acos(−h/R): cos(t − φ) = κ, sin(t − φ) = √(1 − κ²).
            let k = -h / r;
            let sk = det::sqrt((1.0 - k * k).max(0.0));
            (cp * k - sp * sk, sp * k + cp * sk)
        }
    };
    let on_ellipse = e.center + e.u * cos_t + e.v * sin_t;
    let on_target = on_ellipse - n * (on_ellipse - point).dot(n);
    Closest {
        distance: on_ellipse.dist(on_target),
        on_ellipse,
        on_target,
        parameter: sin_t.det_atan2(cos_t),
        certified: true,
        gap: 0.0,
    }
}

/// An interval of `t` waiting to be split, ordered so the heap pops the least lower bound first.
#[derive(Clone, Copy, Debug)]
struct Interval {
    lower: f64,
    lo: f64,
    hi: f64,
}

impl PartialEq for Interval {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Interval {}
impl PartialOrd for Interval {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Interval {
    fn cmp(&self, other: &Self) -> Ordering {
        other.lower.total_cmp(&self.lower)
    }
}

/// The certified branch-and-bound over `t` in `[lo, hi]` (see the module notes).
fn search(
    e: &Ellipse,
    lo: f64,
    hi: f64,
    x: &Target,
    cap: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Closest, Cancelled> {
    if cancelled() {
        return Err(Cancelled);
    }
    let f = |t: f64| {
        let p = e.at(t);
        p.dist(x.nearest(p))
    };
    let tol = TOLERANCE * e.speed_bound(0.0, TAU);
    let start = ((START as f64 * (hi - lo) / TAU).ceil() as usize).clamp(1, START);
    let step = (hi - lo) / start as f64;
    // The best parameter, its distance and the width of the interval it was the middle of. The
    // range's ends are looked at too, where an end is nearest.
    let mut best = (lo, f(lo), step);
    let at_hi = f(hi);
    if at_hi < best.1 {
        best = (hi, at_hi, step);
    }
    let mut open = BinaryHeap::new();
    let visit = |a: f64, b: f64, best: &mut (f64, f64, f64), open: &mut BinaryHeap<Interval>| {
        let mid = 0.5 * (a + b);
        let d = f(mid);
        if d < best.1 {
            *best = (mid, d, b - a);
        }
        let lower = (d - e.speed_bound(a, b) * 0.5 * (b - a)).max(0.0);
        if lower < best.1 - tol {
            open.push(Interval {
                lower,
                lo: a,
                hi: b,
            });
        }
    };
    for i in 0..start {
        let a = lo + step * i as f64;
        let b = if i + 1 == start {
            hi
        } else {
            lo + step * (i + 1) as f64
        };
        visit(a, b, &mut best, &mut open);
    }
    let mut splits = 0;
    let certified = loop {
        let Some(&top) = open.peek() else {
            break true;
        };
        if best.1 - top.lower <= tol {
            break true;
        }
        if splits >= cap {
            break false;
        }
        if splits % CANCEL_POLL == CANCEL_POLL - 1 && cancelled() {
            return Err(Cancelled);
        }
        open.pop();
        let mid = 0.5 * (top.lo + top.hi);
        visit(top.lo, mid, &mut best, &mut open);
        visit(mid, top.hi, &mut best, &mut open);
        splits += 1;
    };
    // The least lower bound still open: everything closed off lies above `best − tol`.
    let floor = open.peek().map_or(best.1, |i| i.lower);
    // Polish the best parameter within the interval it came from (kept in the range): this only
    // lowers the best distance, so the bound still holds and the gap only shrinks.
    let (t, _) = polish(
        &f,
        (best.0 - best.2).max(lo),
        (best.0 + best.2).min(hi),
        (best.0, best.1),
    );
    let on_ellipse = e.at(t);
    let on_target = x.nearest(on_ellipse);
    let distance = on_ellipse.dist(on_target);
    Ok(Closest {
        distance,
        on_ellipse,
        on_target,
        parameter: t,
        certified,
        gap: (distance - floor).max(0.0),
    })
}

/// Golden-section search of `f` over `[lo, hi]`, returning `start` unless it finds lower.
fn polish(f: &impl Fn(f64) -> f64, lo: f64, hi: f64, start: (f64, f64)) -> (f64, f64) {
    let g = 0.5 * (5f64.sqrt() - 1.0);
    let (mut lo, mut hi) = (lo, hi);
    let (mut x1, mut x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
    let (mut f1, mut f2) = (f(x1), f(x2));
    let mut best = start;
    for _ in 0..POLISH_STEPS {
        if f1 <= f2 {
            hi = x2;
            (x2, f2) = (x1, f1);
            x1 = hi - g * (hi - lo);
            f1 = f(x1);
        } else {
            lo = x1;
            (x1, f1) = (x2, f2);
            x2 = lo + g * (hi - lo);
            f2 = f(x2);
        }
    }
    for (t, d) in [(x1, f1), (x2, f2)] {
        if d < best.1 {
            best = (t, d);
        }
    }
    best
}

#[cfg(test)]
#[path = "ellipse_distance_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
