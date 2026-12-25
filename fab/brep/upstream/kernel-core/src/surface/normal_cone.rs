//! (not upstream) How well an intersection curve of two surfaces is known across itself:
//! an enclosed lower bound of the angle between the two surfaces along it, from the
//! surfaces' definitions, rounding included, never samples.
//!
//! Upstream: none. An intersection curve carries its zone tolerance wherever it runs.
//! Where the two surfaces cross at the angle `theta`, a surface moved by the tolerance
//! moves the curve by tolerance / sin `theta` within the other surface: a curve of two
//! nearly tangent walls is known only that far (docs/booleans.md, "Seams and poles"; the
//! surface analogue of [`Curve::crossing_reach`](crate::curve::curve::Curve)).
//!
//! | Rust                               | Kind                                          |
//! |------------------------------------|-----------------------------------------------|
//! | [`Surface::normal_cone_in_ball`]   | plane, cylinder, cone, sphere, ring torus, ball patch, revolution |
//! | `NormalCone::angle_interval` (crate) | the normals' angles to a direction            |
//! | [`intersection_reach`]             | a curve with a hull (`curve/proximity.rs`)    |
//! | [`crossing_line_in_ball`]          | the two surfaces' crossing over a ball        |
//!
//! **A normal cone.** For a ball about `m` of radius `rho`, a cone (an axis and a half
//! angle) that holds the normal line of the surface at every point of it inside the ball,
//! in closed form:
//! - plane: its normal.
//! - sphere about `c`: the normal at `p` runs along `p - c`, and every point of the ball
//!   is seen from `c` within `asin(rho / |m - c|)` of `m - c`.
//! - ball patch: its sphere, its definition (a patch every point of which is on the sphere,
//!   `surface/ball_patch.rs`), only where its net is certified on that sphere
//!   ([`BallPatch::is_on_sphere`] at [`ON_SPHERE_REL_TOL`], read at each call): the sphere's
//!   cone. Its net's own `S_u x S_v` vanishes at a pole; the sphere's normal does not.
//! - cylinder and cone about the axis `(o, a)`: with `q(p)` the part of `p - o` across
//!   `a` (a projection, so `|q(p) - q(m)| <= rho`), the radial direction of `p` lies
//!   within `phi = asin(rho / |q(m)|)` of that of `m`. The normal is the radial direction
//!   less the slope times `a`, normalised: two of them at radial directions `phi` apart
//!   make the angle `acos((cos phi + t^2) / (1 + t^2)) <= phi`. A ball that reaches the
//!   apex's height has none (the slope's sign changes there).
//! - torus about `(c, a)`, major radius `R` above the minor one: the normal at `p` runs
//!   along `p - C(p)`, `C(p) = c + R u(p)` the point of the major circle in `p`'s half
//!   plane, `u` the unit radial direction. `|u(p) - u(m)| <= phi` as above, so
//!   `|(p - C(p)) - (m - C(m))| <= rho + R phi`, seen from the origin within the `asin` of
//!   that over `|m - C(m)|`.
//! - surface of revolution about `(o, a)`: the turn of its generator `G` about the axis,
//!   so its normal at a point `p` lies in `p`'s meridian plane, `n_r rho(p) + n_a a` with
//!   `rho(p)` the unit radial direction of `p` and `(n_r, n_a) = (t_a, -t_r)` the generator's
//!   tangent `t` at the point it turned from, read in that point's own meridian frame
//!   (`t_r = rho . t`, `t_a = a . t`; the part of `t` around the axis drops out). The map
//!   of a point to its distance from the axis and its height moves no two points apart, so
//!   a generator piece (its ball, [`Curve::piece_ball`](crate::curve::curve::Curve)) whose
//!   image lies farther than that from the image of `m` holds no point turned into the
//!   ball and is dropped; the others are halved while larger than the ball. On a piece
//!   whose ball of radius `s` about `c` stays clear of the axis, `rho` lies within
//!   `psi = asin(s / |q(c)|)` of `rho(c)`, and a unit tangent within `beta` of its tangent
//!   cone's axis `t0` ([`Curve::tangent_cone`]) gives a `(t_r, t_a)` within `psi + beta` of
//!   `(rho(c) . t0, a . t0)` (each a chord below its angle), so its direction lies within
//!   `asin((psi + beta) / |(rho(c) . t0, a . t0)|)` of that pair's. The pieces' meridian
//!   normals, as lines, lie within `alpha` of the first's; a point of the ball lies within
//!   `phi = asin(rho / |q(m)|)` of `m` about the axis (as for the cone), and turning about
//!   the axis by at most `phi` moves a direction by at most `phi`, so the normals lie within
//!   `alpha + phi` of the first meridian normal set in `m`'s meridian plane. A ball or a
//!   reaching piece that reaches the axis, a generator without a hull or evaluated beyond
//!   it, a piece whose tangent cone is not known or whose meridian direction is not bounded
//!   and cannot be halved, or more than [`REVOLUTION_PIECES`] pieces, has none.
//! - linear sweep, read only by the seam-strip proof ([`seam_strip_width`], `#19680`;
//!   every other proof leaves a sweep without a cone, as upstream: building it costs a
//!   walk of the generator per ball): `S(u, t) = A(u) + t D(u)`, `t` in `0..=1`, `D = B - A`: an extrusion
//!   (`A` its generator, `D` its vector, `B` none) or a B-spline net of degree one in one
//!   direction with two control rows `A` and `B` (an extrusion stored as a net), each pair
//!   of control points of one weight, so `D(u)` is a convex combination of the pairs'
//!   differences: within `beta` of the unit `e` (the first pair's direction; the largest
//!   angle of another from it, rounded up), at most `sigma` long across `e` (zero for an
//!   extrusion). The normal is `Su x D`, `Su = (1 - t) A' + t B'`. The points inside the
//!   ball have `|P(A(u)) - P(m)| <= rho + sigma` (`P` the projection across `e`, which moves
//!   no two points apart). `A` is cut at its hull breaks: a piece whose ball (its chord and
//!   hull, [`Curve::piece_ball`]) lies farther than that from `m` across `e` holds no point
//!   of the ball and is dropped; the others are halved while larger than the ball (a piece
//!   far longer than the ball would bring the turn of the curve beyond it into the cone)
//!   and then read by the tangent cones of `A` and `B` over it ([`Curve::tangent_cone`]).
//!   `Su` is a combination of their tangents with non-negative weights, so it lies within
//!   `alpha` of the first piece's axis `a`, `alpha` the largest angle of another piece's
//!   axis from it plus that piece's half angle. With `theta` the angle between `a` and `e`
//!   as lines less `alpha` and `beta` (a lower bound of the angle between `Su` and `D`),
//!   the normal's line lies within `asin((alpha + beta) / sin theta)` of `a x e` (the bound
//!   of [`crossing_line_in_ball`]). At most [`EXTRUSION_PIECES`] pieces are read; a curve
//!   without a hull, a piece whose tangent cone is not known and cannot be halved, a ball
//!   no piece reaches, or a bound of one or more, has none.
//!
//! A ball that reaches the axis (the centre), or whose cone would be a quarter turn or
//! more, has none. Rounding: every length read at `m` is taken to
//! `e = gamma_16 (|m| + |o| + |R|)`, added to the ball and taken off the distance it is
//! divided by, and the angle grows by `gamma_8` relative and absolute.
//!
//! **The normals' angles to a direction.** In one sense of the cone's axis `a` (the nappe a
//! normal at a point inside the ball lies in: the cone is a quarter turn or narrower, so a
//! continuous normal field stays in one), every normal is within the half angle `h` of `a`,
//! so its angle to a unit `d` lies within `h` of the angle `theta` between `a` and `d`
//! (the triangle inequality on the sphere): `[theta - h, theta + h]` within `[0, pi]`, with
//! `theta` rounded down and up by `gamma_8` relative and absolute.
//!
//! **The angle.** Over a ball, the two surfaces cross at no less than the angle between
//! the two cones' axes (as lines) less both half angles.
//!
//! **The reach.** The curve is cut into pieces, each in a ball (its chord's middle, half
//! the chord and the piece's hull radius, [`Curve::piece_ball`](crate::curve::curve::Curve)).
//! With the ball widened by `rho`, the angle over it bounds the crossing wherever the
//! exact curve can lie within `rho` of the piece. The reach tolerance / sin `theta`, with
//! `theta` the least angle over all pieces, is proved when it is at most `rho`; `rho`
//! starts at four tolerances and is widened fourfold, [`REACH_WINDOWS`] times at most. A
//! piece is halved while its cones are wide ([`FINE`]) and it is larger than `rho`, at
//! most [`MAX_PIECES`] pieces in all. Where a piece no larger than `rho` proves no angle
//! (the surfaces tangent there, or a kind without a closed form), nothing is proved.
//!
//! **A plane square to a cylinder or cone.** Every normal of a cylinder or cone about the axis
//! `a`, of the slope `t` (zero for a cylinder), makes the angle `atan(1 / t)` with `a` as
//! lines, on both nappes and as near the apex as one likes. So a plane whose normal `n`
//! leans by `lean` from `a` crosses it everywhere at no less than `atan(1 / t) - lean` (the
//! triangle inequality): one bound for the whole of both surfaces, with no pieces. It is taken
//! as the least angle where the plane is square to the axis (a hole drilled square to a face,
//! the common case): within [`FINE`] for a cylinder, where the pieces could prove no more than
//! the exact least angle, and along a curve all round the axis that is this bound. A cone's
//! plane has to be square to rounding ([`SQUARE`]): the section is then a circle about the
//! axis, all of it as far from the apex, so the reach takes the whole of it onto the apex or
//! none of it. Its balls all reach the apex near a cone's tip, so the pieces prove nothing
//! there. A section that leans has points nearer the apex than others, and a reach between the
//! two took part of the loop onto the apex, which lost cuts that build without one (#29866): it
//! is left to the pieces.
//!
//! Deviations: not a port. Surfaces of other kinds (B-spline, extrusion, offset, blend,
//! a torus without a hole, a ball patch whose net is not certified on its sphere) have no
//! cone here, and nothing is proved for their curves, except a linear
//! sweep in the seam-strip proof. No recursion: the pieces wait on a stack bounded by [`MAX_PIECES`].

use crate::curve::curve::Curve;
use crate::error::Result;
use crate::geom::certified::above;
use crate::geom::extent1d::Extent1d;
use crate::geom::vector3d::Vec3;
use crate::kernel::Kernel;
use crate::math::det;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::crv_basic::Curve as NlCurve;
use crate::nurbs::math::gamma;
use crate::nurbs::math::{CPoint, NOW, NOZ};
use crate::nurbs::srf_basic::Surface as NlSurface;
use crate::surface::ball_patch::{BallPatch, ON_SPHERE_REL_TOL};
use crate::surface::surf_of_extrusion::p1::SurfOfExtrusion;
use crate::surface::surf_of_revolution::p1::SurfOfRevolution;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;

const OP: &str = "surface::normal_cone::intersection_reach";

/// How many radii, each four times the last, [`intersection_reach`] tries.
pub const REACH_WINDOWS: usize = 8;

/// The most pieces [`intersection_reach`] reads for one radius.
pub const MAX_PIECES: usize = 4096;

/// The two cones' half angles together (radians) below which a piece is not halved
/// further: the angle read is then within this of the least angle over the piece.
pub const FINE: f64 = 0.02;

/// The lean (radians) of a plane's normal from a cone's axis up to which the plane is square to
/// it: far above the rounding of a turned cone's axis, and far below a lean that moves the
/// section (by the lean times its radius) by a tolerance.
const SQUARE: f64 = 1e-9;

/// The most curve pieces the normal cone of a linear sweep reads (module docs).
pub const EXTRUSION_PIECES: usize = 256;

/// The most generator pieces the normal cone of a surface of revolution reads (module
/// docs).
pub const REVOLUTION_PIECES: usize = 256;

/// How many times a surface in its STEP parameterisation is unwrapped.
const STEP_DEPTH: usize = 8;

/// A cone that holds the normal line of a surface at every point of it inside a ball.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NormalCone {
    /// The cone's unit axis (either sense: the normals are lines).
    pub(crate) axis: Vec3,
    /// Its half angle in radians, rounding included; below a quarter turn.
    pub(crate) half_angle: f64,
}

impl NormalCone {
    /// A proved interval `[lo, hi]` (radians, within `0..=pi`) of the angle between the unit
    /// `d` and every normal in the nappe of the cone that holds `toward`, a normal of the same
    /// field at a point inside the ball (module docs); `None` where `toward` decides no nappe
    /// (square to the axis, or not finite).
    pub(crate) fn angle_interval(&self, toward: Vec3, d: Vec3) -> Option<[f64; 2]> {
        let sense = self.axis.dot(toward);
        if !above(sense.abs(), 0.0) {
            return None;
        }
        let a = if sense < 0.0 {
            self.axis * -1.0
        } else {
            self.axis
        };
        let theta = det::atan2(a.cross(d).length(), a.dot(d));
        if !theta.is_finite() {
            return None;
        }
        let pi = std::f64::consts::PI;
        let lo = theta * (1.0 - gamma(8)) - gamma(8) - self.half_angle;
        let hi = theta * (1.0 + gamma(8)) + gamma(8) + self.half_angle;
        Some([lo.max(0.0), hi.min(pi)])
    }
}

/// The angle within which every point of a ball of radius `rho` is seen from a point at
/// the distance `len` (read to `e`) of its centre, rounding included; `None` where the
/// ball reaches that point or a number is not finite.
fn seen_within(rho: f64, len: f64, e: f64) -> Option<f64> {
    let (num, den) = (rho + 2.0 * e, len - e);
    if !(num.is_finite() && den.is_finite() && num >= 0.0 && den > 0.0 && num < den) {
        return None;
    }
    let half = det::asin(num / den) * (1.0 + gamma(8)) + gamma(8);
    (half.is_finite() && half < 0.5 * std::f64::consts::PI).then_some(half)
}

/// The cone about `axis` (not yet unit) of the half angle `half_angle`; `None` for an
/// axis of no length.
fn cone_about(axis: Vec3, half_angle: f64) -> Option<NormalCone> {
    let len = axis.length();
    (len.is_finite() && len > 0.0).then(|| NormalCone {
        axis: axis / len,
        half_angle,
    })
}

/// A linear sweep: the surface `A(u) + t D(u)`, `t` in `0..=1`, of the curve `A` swept by
/// `D(u) = B(u) - A(u)`, whose directions all lie within `beta` of the unit `e` and whose
/// parts across `e` are at most `sigma` long (module docs, "linear sweep"). An extrusion
/// is one with `B` none (`A` moved along `e`, `beta` and `sigma` zero, `t` any).
struct Sweep {
    a: Curve,
    b: Option<Curve>,
    e: Vec3,
    beta: f64,
    sigma: f64,
}

impl Sweep {
    /// The extrusion `x` as a sweep; `None` without a generator or a direction.
    fn of_extrusion(x: &SurfOfExtrusion) -> Option<Self> {
        let a = x.gen_curve.as_ref()?.clone();
        let len = x.extrusion_vec.length();
        (len.is_finite() && len > 0.0).then(|| Self {
            a,
            b: None,
            e: x.extrusion_vec / len,
            beta: 0.0,
            sigma: 0.0,
        })
    }

    /// The B-spline net `net` as a sweep, where it is linear in one direction (degree one,
    /// two control rows: `A` and `B` the two, as curves of the other direction) and each
    /// pair of control points has the same weight, so `D(u)` is a convex combination of
    /// the pairs' differences: their directions give `e` (the first) and `beta` (the
    /// largest angle from it, rounded up), their lengths across `e` give `sigma`. `None`
    /// for any other net, a 2D net, or a difference of no length.
    fn of_net(net: &NlSurface) -> Option<Self> {
        let (p, q) = net.degrees();
        let (pairs, degree, knots): (Vec<(CPoint, CPoint)>, usize, Vec<f64>) =
            if q == 1 && net.m() == 1 {
                let pairs = net
                    .rows()
                    .map(|row| Some((*row.first()?, *row.get(1)?)))
                    .collect::<Option<Vec<_>>>()?;
                (pairs, p, net.u_knots().to_vec())
            } else if p == 1 && net.n() == 1 {
                let (r0, r1) = (net.row(0).ok()?, net.row(1).ok()?);
                (
                    r0.iter().copied().zip(r1.iter().copied()).collect(),
                    q,
                    net.v_knots().to_vec(),
                )
            } else {
                return None;
            };
        let cart = |c: CPoint| {
            let w = if c.w == NOW { 1.0 } else { c.w };
            Vec3::new(c.x / w, c.y / w, c.z / w)
        };
        let mut diffs = Vec::new();
        for (s, t) in &pairs {
            if s.z == NOZ || t.z == NOZ || s.w != t.w || !(s.w == NOW || s.w > 0.0) {
                return None;
            }
            let (ps, pt) = (cart(*s), cart(*t));
            let e = gamma(8) * (ps.length() + pt.length());
            diffs.push((pt - ps, e));
        }
        let &(first, e0) = diffs.first()?;
        let len = first.length();
        if !(len.is_finite() && len > 2.0 * e0) {
            return None;
        }
        let e = first / len;
        let (mut beta, mut sigma) = (0.0_f64, 0.0_f64);
        for &(d, err) in &diffs {
            let dl = d.length();
            if !(dl.is_finite() && dl > 2.0 * err) {
                return None;
            }
            let off = det::atan2(e.cross(d).length(), e.dot(d))
                + det::asin((2.0 * (err + e0) / dl).min(1.0))
                + det::asin((2.0 * e0 / len).min(1.0));
            beta = beta.max(off * (1.0 + gamma(8)) + gamma(8));
            sigma = sigma.max((d - e * d.dot(e)).length() + 2.0 * err);
        }
        let curve = |pts: Vec<CPoint>| -> Option<Curve> {
            let nurb = NlCurve::new(pts, degree, knots.clone()).ok()?;
            Some(Curve::from(BSplineCurve::from_nurb(nurb, 3, false)))
        };
        let a = curve(pairs.iter().map(|x| x.0).collect())?;
        let b = curve(pairs.iter().map(|x| x.1).collect())?;
        (beta.is_finite() && sigma.is_finite()).then_some(Self {
            a,
            b: Some(b),
            e,
            beta,
            sigma,
        })
    }

    /// The cone of the sweep over the ball of `radius` about `centre` (module docs,
    /// "linear sweep"); `None` where `A` has no hull, a piece reaching the ball has no known
    /// tangent cone and cannot be halved, no piece reaches the ball, the pieces run out, or
    /// the cone is a quarter turn or more.
    fn cone(&self, centre: Vec3, radius: f64) -> Option<NormalCone> {
        let e = self.e;
        let across = |v: Vec3| v - e * v.dot(e);
        let domain = self.a.natural_interval();
        let cuts = self
            .a
            .hull_breaks(domain.min(), domain.max())
            .ok()
            .flatten()?;
        let mut stack: Vec<(f64, f64)> = cuts
            .windows(2)
            .filter_map(|w| match *w {
                [a, b] if a < b => Some((a, b)),
                _ => None,
            })
            .collect();
        // each piece reaching the ball: the unit axis of its tangents `Su`, and the angle
        // within which they lie of it
        let mut seen: Vec<(Vec3, f64)> = Vec::new();
        let mut tried = 0_usize;
        while let Some((a, b)) = stack.pop() {
            tried += 1;
            if tried > EXTRUSION_PIECES {
                return None;
            }
            let (c, r) = self.a.piece_ball(a, b).ok().flatten()?;
            let err = gamma(16) * (c.length() + centre.length() + r + radius);
            let gap = across(c - centre).length() - r - radius - self.sigma - 2.0 * err;
            if gap.is_nan() {
                return None;
            }
            if gap > 0.0 {
                continue;
            }
            let mid = 0.5 * (a + b);
            let halves = a < mid && mid < b;
            if r > radius && halves {
                stack.push((mid, b));
                stack.push((a, mid));
                continue;
            }
            let cones = [Some(&self.a), self.b.as_ref()]
                .into_iter()
                .flatten()
                .map(|curve| curve.tangent_cone(a, b).ok().flatten())
                .collect::<Option<Vec<_>>>();
            match cones {
                Some(cones) => seen.extend(cones.iter().map(|tc| (tc.axis, tc.half_angle))),
                None if halves => {
                    stack.push((mid, b));
                    stack.push((a, mid));
                }
                None => return None,
            }
        }
        // `Su = (1 - t) A' + t B'` lies in the cone holding every piece's tangents (a convex
        // cone below a quarter turn)
        let &(axis, _) = seen.first()?;
        let mut alpha = 0.0_f64;
        for &(other, half) in &seen {
            let between = det::atan2(axis.cross(other).length(), axis.dot(other));
            alpha = alpha.max(between + half);
        }
        let alpha = alpha * (1.0 + gamma(8)) + gamma(8);
        if !(alpha.is_finite() && alpha < 0.5 * std::f64::consts::PI) {
            return None;
        }
        // the normal `Su x D`: `Su` within `alpha` of `axis`, `D` within `beta` of `e`
        let gamma_ae = line_angle(axis, e) * (1.0 - gamma(8)) - gamma(8);
        let theta = gamma_ae - alpha - self.beta;
        let sine = det::sin(theta) * (1.0 - gamma(4));
        if !(theta > 0.0 && sine > 0.0) {
            return None;
        }
        let spread = (alpha + self.beta + gamma(8)) / sine * (1.0 + gamma(4));
        if !(spread.is_finite() && spread < 1.0) {
            return None;
        }
        let half = det::asin(spread) * (1.0 + gamma(8)) + gamma(8);
        (half < 0.5 * std::f64::consts::PI)
            .then(|| cone_about(axis.cross(e), half))
            .flatten()
    }
}

/// The cone of a sphere about `c` over the ball of `radius` about `centre` (module docs).
fn sphere_cone(c: Vec3, centre: Vec3, radius: f64) -> Option<NormalCone> {
    let v = centre - c;
    let e = gamma(16) * (centre.length() + c.length());
    cone_about(v, seen_within(radius, v.length(), e)?)
}

/// The cone of the surface of revolution `r` over the ball of `radius` about `centre`
/// (module docs, "surface of revolution"): its generator's pieces whose meridian images
/// reach the ball's are read by their tangent cones, combined as lines, and turned by the
/// angle the ball is seen within about the axis. `None` where the ball reaches the axis,
/// the generator has no hull or is evaluated beyond it, a reaching piece reaches the axis
/// or has no bounded meridian direction and cannot be halved, no piece reaches the ball,
/// the pieces run out, or the cone is a quarter turn or more.
fn revolution_cone(r: &SurfOfRevolution, centre: Vec3, radius: f64) -> Option<NormalCone> {
    if r.is_out_of_bounds_enabled() {
        return None;
    }
    let generator = r.gen_curve()?;
    let (o, a) = (r.position.origin(), r.position.z_axis());
    // the part of `w - o` across the axis, and its height along it
    let split = |w: Vec3| {
        let v = w - o;
        let h = v.dot(a);
        (v - a * h, h)
    };
    let (q, height) = split(centre);
    let reach = q.length();
    let e = gamma(16) * (centre.length() + o.length() + reach + radius);
    // the angle about the axis between the ball's points and its centre
    let phi = seen_within(radius, reach, e)?;
    let radial = q / reach;
    let domain = generator.natural_interval();
    let cuts = generator
        .hull_breaks(domain.min(), domain.max())
        .ok()
        .flatten()?;
    let mut stack: Vec<(f64, f64)> = cuts
        .windows(2)
        .filter_map(|w| match *w {
            [lo, hi] if lo < hi => Some((lo, hi)),
            _ => None,
        })
        .collect();
    // each reaching piece's meridian normal, as a unit (radial, axial) pair, and the angle
    // within which every normal of the piece lies of it
    let mut seen: Vec<([f64; 2], f64)> = Vec::new();
    let mut tried = 0_usize;
    while let Some((lo, hi)) = stack.pop() {
        tried += 1;
        if tried > REVOLUTION_PIECES {
            return None;
        }
        let (c, s) = generator.piece_ball(lo, hi).ok().flatten()?;
        let (qc, hc) = split(c);
        let rc = qc.length();
        let err = gamma(16) * (c.length() + o.length() + rc + s + e);
        // the meridian image (distance from the axis, height) moves no two points apart
        let gap = det::hypot(rc - reach, hc - height) - s - radius - 2.0 * err;
        if gap.is_nan() {
            return None;
        }
        if gap > 0.0 {
            continue;
        }
        let mid = 0.5 * (lo + hi);
        let halves = lo < mid && mid < hi;
        if s > radius && halves {
            stack.push((mid, hi));
            stack.push((lo, mid));
            continue;
        }
        match piece_meridian_normal(generator, lo, hi, a, qc, rc, s, err) {
            Some(n) => seen.push(n),
            None if halves => {
                stack.push((mid, hi));
                stack.push((lo, mid));
            }
            None => return None,
        }
    }
    // every meridian normal line lies within `alpha` of the first piece's
    let &(first, _) = seen.first()?;
    let mut alpha = 0.0_f64;
    for &(other, half) in &seen {
        let between = first[0] * other[1] - first[1] * other[0];
        let along = first[0] * other[0] + first[1] * other[1];
        let angle = det::atan2(between.abs(), along.abs());
        alpha = alpha.max(angle + half);
    }
    // the normal at a point of the ball is its meridian normal in that point's meridian
    // plane, turned from the centre's about the axis by at most `phi`
    let half = (alpha + phi) * (1.0 + gamma(8)) + gamma(8);
    if !(half.is_finite() && half < 0.5 * std::f64::consts::PI) {
        return None;
    }
    cone_about(radial * first[0] + a * first[1], half)
}

/// The meridian normal of the generator's piece over `[lo, hi]`, whose ball holds no point
/// nearer the axis `a` than `rc - s` (`qc` its centre's part across the axis, `rc` its
/// length, `err` the rounding of both): a unit (radial, axial) pair and the angle within
/// which every normal of the piece lies of it (module docs, "surface of revolution").
/// `None` where the piece reaches the axis, has no tangent cone, or its meridian direction
/// is not bounded.
#[allow(clippy::too_many_arguments)]
fn piece_meridian_normal(
    generator: &Curve,
    lo: f64,
    hi: f64,
    a: Vec3,
    qc: Vec3,
    rc: f64,
    s: f64,
    err: f64,
) -> Option<([f64; 2], f64)> {
    // the radial directions of the piece's points lie within `psi` of the centre's
    let psi = seen_within(s, rc, err)?;
    let tc = generator.tangent_cone(lo, hi).ok().flatten()?;
    let radial = qc / rc;
    let (tr, ta) = (tc.axis.dot(radial), tc.axis.dot(a));
    let len = det::hypot(tr, ta);
    // a unit tangent `t` within `beta` of the axis: `(rho . t, a . t)` lies within `psi +
    // beta` (chords below the angles) of `(radial . axis, a . axis)`
    let off = (psi + tc.half_angle) * (1.0 + gamma(8)) + gamma(8) + err;
    let room = len - err;
    if !(off.is_finite() && room.is_finite() && room > 0.0 && off < room) {
        return None;
    }
    let half = det::asin(off / room) * (1.0 + gamma(8)) + gamma(8);
    if !(half.is_finite() && half < 0.5 * std::f64::consts::PI) {
        return None;
    }
    // the tangent turned a quarter turn in the meridian plane
    Some(([ta / len, -tr / len], half))
}

impl Surface {
    /// A cone holding the normal line of this surface at every point of it within
    /// `radius` of `centre` (module docs): a plane, cylinder, cone, sphere, ring torus,
    /// ball patch (its sphere, where its net is certified on it) or surface of revolution
    /// (from its generator's tangent cones), in closed form with its rounding. `None` for
    /// another kind, a ball patch whose net is not certified on its sphere, a ball that
    /// reaches the surface's axis, centre or apex height, a generator whose pieces near the
    /// ball are not bounded, or a cone of a quarter turn or more.
    #[must_use]
    pub(crate) fn normal_cone_in_ball(&self, centre: Vec3, radius: f64) -> Option<NormalCone> {
        if !(radius.is_finite() && radius >= 0.0 && centre.length().is_finite()) {
            return None;
        }
        let mut surface = self;
        for _ in 0..STEP_DEPTH {
            match surface.kind() {
                SurfaceKind::Step(s) => surface = s.surface()?,
                _ => break,
            }
        }
        match surface.kind() {
            SurfaceKind::Plane(p) => cone_about(p.position().z_axis(), gamma(8)),
            SurfaceKind::Sphere(s) => sphere_cone(s.base.position.origin(), centre, radius),
            SurfaceKind::BallPatch(bp) => {
                let on =
                    BallPatch::is_on_sphere(bp.net(), bp.centre(), bp.radius(), ON_SPHERE_REL_TOL);
                if !matches!(on, Ok(true)) {
                    return None;
                }
                sphere_cone(bp.centre(), centre, radius)
            }
            SurfaceKind::Cone(c) => {
                let (o, a) = (c.rev.position.origin(), c.rev.position.z_axis());
                let (r0, slope) = (c.base_radius(), c.tan_semi_angle());
                let v = centre - o;
                let height = v.dot(a);
                let q = v - a * height;
                let e = gamma(16) * (centre.length() + o.length() + r0.abs());
                let phi = seen_within(radius, q.length(), e)?;
                // one nappe over the whole ball: the radius keeps its sign
                let r = r0 + slope * height;
                if r.is_nan() || r.abs() <= slope.abs() * (radius + 2.0 * e) + e {
                    return None;
                }
                let radial = q / q.length();
                cone_about(radial - a * (slope * r.signum()), phi)
            }
            SurfaceKind::Torus(t) => {
                let (o, a) = (t.base.position.origin(), t.base.position.z_axis());
                let (major, minor) = (t.major_radius.abs(), t.minor_radius.abs());
                if major.is_nan() || minor.is_nan() || major <= minor {
                    return None;
                }
                let v = centre - o;
                let q = v - a * v.dot(a);
                let e = gamma(16) * (centre.length() + o.length() + major);
                let phi = seen_within(radius, q.length(), e)?;
                let from_circle = v - q * (major / q.length());
                let spread = radius + major * phi * (1.0 + gamma(4));
                cone_about(from_circle, seen_within(spread, from_circle.length(), e)?)
            }
            SurfaceKind::SurfOfRevolution(r) => revolution_cone(r, centre, radius),
            _ => None,
        }
    }
}

/// A surface as [`Surface::normal_cone_in_ball`] reads it, made once for the many balls of
/// one proof: a linear sweep's curves are made once ([`Sweep`]) where the proof reads
/// sweeps (the seam-strip proof only, module docs), any other kind is read in closed form
/// at each ball.
enum ConeSource<'s> {
    Constant(NormalCone),
    Closed(&'s Surface),
    Sweep(Box<Sweep>),
    Nothing,
}

impl<'s> ConeSource<'s> {
    /// The source of `surface` (unwrapped from its STEP parameterisation); a linear sweep
    /// has one only with `sweeps`, any other extrusion or net none.
    fn of(surface: &'s Surface, sweeps: bool) -> Self {
        let mut s = surface;
        for _ in 0..STEP_DEPTH {
            match s.kind() {
                SurfaceKind::Step(step) => match step.surface() {
                    Some(inner) => s = inner,
                    None => return Self::Nothing,
                },
                _ => break,
            }
        }
        match s.kind() {
            SurfaceKind::Plane(p) => {
                cone_about(p.position().z_axis(), gamma(8)).map_or(Self::Nothing, Self::Constant)
            }
            SurfaceKind::SurfOfExtrusion(_) | SurfaceKind::BSpline(_) if !sweeps => Self::Nothing,
            SurfaceKind::SurfOfExtrusion(x) => {
                Sweep::of_extrusion(x).map_or(Self::Nothing, |s| Self::Sweep(Box::new(s)))
            }
            SurfaceKind::BSpline(net) => net
                .gw_nurb()
                .and_then(Sweep::of_net)
                .map_or(Self::Nothing, |s| Self::Sweep(Box::new(s))),
            _ => Self::Closed(s),
        }
    }

    /// [`Surface::normal_cone_in_ball`] of the source.
    fn cone(&self, centre: Vec3, radius: f64) -> Option<NormalCone> {
        match self {
            Self::Constant(cone) => {
                (radius.is_finite() && radius >= 0.0 && centre.length().is_finite())
                    .then_some(*cone)
            }
            Self::Closed(s) => s.normal_cone_in_ball(centre, radius),
            Self::Sweep(sweep) => {
                if !(radius.is_finite() && radius >= 0.0 && centre.length().is_finite()) {
                    return None;
                }
                sweep.cone(centre, radius)
            }
            Self::Nothing => None,
        }
    }
}

/// Not upstream (#19680): whether a normal cone may be read for each of `s1` and `s2` (a kind
/// [`Surface::normal_cone_in_ball`] reads, or a linear sweep): a cheap test before a proof.
#[must_use]
pub(crate) fn may_have_normal_cones(s1: &Surface, s2: &Surface) -> bool {
    !matches!(ConeSource::of(s1, true), ConeSource::Nothing)
        && !matches!(ConeSource::of(s2, true), ConeSource::Nothing)
}

/// The angle between `a` and `b` as lines, by `atan2` of the cross and the dot products.
fn line_angle(a: Vec3, b: Vec3) -> f64 {
    let between = det::atan2(a.cross(b).length(), a.dot(b));
    between.min(std::f64::consts::PI - between)
}

/// How two surfaces cross over a ball: their normal cones there, proved apart.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    /// A lower bound of the angle between the two surfaces at every point of both in the
    /// ball (radians, above zero).
    theta: f64,
    /// The two cones' half angles together.
    wide: f64,
    /// The two cones' unit axes.
    axes: [Vec3; 2],
}

/// How `s1` and `s2` cross at every point of both within `ball` of `centre`: the angle
/// between the two cones' axes (as lines) less both half angles, rounding included (module
/// docs, "The angle"); `None` where either has no cone there or the angle is not proved
/// above zero.
fn crossing_over_ball(
    s1: &ConeSource<'_>,
    s2: &ConeSource<'_>,
    centre: Vec3,
    ball: f64,
) -> Option<Crossing> {
    let (c1, c2) = s1.cone(centre, ball).zip(s2.cone(centre, ball))?;
    let wide = c1.half_angle + c2.half_angle;
    let theta = line_angle(c1.axis, c2.axis) * (1.0 - gamma(8)) - wide;
    (theta > 0.0).then_some(Crossing {
        theta,
        wide,
        axes: [c1.axis, c2.axis],
    })
}

/// Where the intersection of two surfaces runs over a ball ([`crossing_line_in_ball`]).
#[derive(Clone, Copy, Debug)]
pub struct CrossingLine {
    /// A unit direction: the cross product of the two cones' axes.
    pub line: Vec3,
    /// An upper bound, below one, of the sine of the angle between `line` and the tangent
    /// line of the intersection at every point of it in the ball, rounding included.
    pub spread: f64,
}

/// Not upstream: where `s1` and `s2` are proved to cross, never tangent, at every point of
/// both within `radius` of `centre`, the line their intersection runs along there. The
/// intersection is then regular in the ball: no branch point, touch point or tangent curve,
/// one smooth curve through each of its points (docs/ssi.md §4.4), whose tangent is
/// `n1 x n2`, `n1` and `n2` the normals there.
///
/// The bound: with `a1`, `a2` the cones' axes, `L` their unit cross product and `n_i` within
/// the half angle `alpha_i` of `a_i`, the height of `n_i` over the plane of the axes is
/// `|n_i . L| <= sin alpha_i`. Write `n_i = p_i + h_i L`, `p_i` in that plane: then
/// `n1 x n2 = p1 x p2 + h2 p1 x L + h1 L x p2`, whose first term runs along `L` and whose
/// others, across `L`, are no longer than `|h1| + |h2| <= alpha1 + alpha2`. The normals'
/// angle as lines lies between `theta` and a quarter turn, so `|n1 x n2| >= sin theta`, and
/// the sine of the angle between `n1 x n2` and `L` is at most `(alpha1 + alpha2) / sin
/// theta`. `L` itself is read to `gamma_8 / sin theta` of the exact cross product's line.
///
/// `None` where a surface is of a kind without a cone here, the ball reaches its axis,
/// centre or apex height, or the crossing is not proved with a bound below one (the surfaces
/// tangent or nearly so in the ball).
#[must_use]
pub fn crossing_line_in_ball(
    s1: &Surface,
    s2: &Surface,
    centre: Vec3,
    radius: f64,
) -> Option<CrossingLine> {
    let crossing = crossing_over_ball(
        &ConeSource::of(s1, false),
        &ConeSource::of(s2, false),
        centre,
        radius,
    )?;
    let [a1, a2] = crossing.axes;
    let line = a1.cross(a2);
    let len = line.length();
    let sine = det::sin(crossing.theta) * (1.0 - gamma(4));
    if !(len.is_finite() && len > 0.0 && sine > 0.0) {
        return None;
    }
    let spread = (crossing.wide + gamma(8)) / sine * (1.0 + gamma(4));
    (spread.is_finite() && spread < 1.0).then(|| CrossingLine {
        line: line / len,
        spread,
    })
}

/// The angles between a plane and a cylinder or cone, over the whole of both surfaces
/// (module docs, "A plane square to a cylinder or cone").
#[derive(Clone, Copy, Debug)]
struct AcrossAxis {
    /// A lower bound of the angle at every point of both (radians, rounding included);
    /// zero or less where none is proved.
    theta: f64,
    /// An upper bound of the angle between the plane's normal and the axis, as lines.
    lean: f64,
    /// The lean up to which the plane is square to the axis: [`FINE`] for a cylinder,
    /// [`SQUARE`] for a cone.
    square: f64,
}

/// Not upstream: [`AcrossAxis`] of a plane and a cylinder or cone; `None` for any other
/// pair of surfaces.
fn plane_across_axis([s1, s2]: [&ConeSource<'_>; 2]) -> Option<AcrossAxis> {
    let (n, c) = match (s1, s2) {
        (ConeSource::Constant(cone), ConeSource::Closed(s))
        | (ConeSource::Closed(s), ConeSource::Constant(cone)) => match s.kind() {
            SurfaceKind::Cone(c) => (cone.axis, c),
            _ => return None,
        },
        (ConeSource::Closed(s1), ConeSource::Closed(s2)) => match (s1.kind(), s2.kind()) {
            (SurfaceKind::Plane(p), SurfaceKind::Cone(c))
            | (SurfaceKind::Cone(c), SurfaceKind::Plane(p)) => (p.position().z_axis(), c),
            _ => return None,
        },
        _ => return None,
    };
    let lean = line_angle(n, c.rev.position.z_axis()) * (1.0 + gamma(8)) + gamma(8);
    // a cone's normal is its radial direction less the slope times the axis
    let of_normals = det::atan2(1.0, c.tan_semi_angle().abs()) * (1.0 - gamma(8));
    let theta = of_normals - lean;
    let square = if c.tan_semi_angle() == 0.0 {
        FINE
    } else {
        SQUARE
    };
    theta.is_finite().then_some(AcrossAxis {
        theta,
        lean,
        square,
    })
}

/// A lower bound of the sine of the angle between `s1` and `s2` wherever both have a
/// point within `rho` of `curve` over `interval` (module docs); `None` where a piece no
/// larger than `rho` proves no angle, or the pieces run out.
fn least_crossing_sine(
    k: &Kernel,
    prep: &mut crate::curve::proximity::PieceBallPrep<'_>,
    surfaces: [&ConeSource<'_>; 2],
    rho: f64,
) -> Result<Option<f64>> {
    let square = plane_across_axis(surfaces).filter(|a| a.theta > 0.0 && a.lean <= a.square);
    if let Some(across) = square {
        return Ok(Some(det::sin(across.theta) * (1.0 - gamma(4))));
    }
    pieces_least_crossing_sine_prep(k, prep, surfaces, rho)
}

/// [`least_crossing_sine`] read from the curve's pieces alone.
#[cfg(test)]
fn pieces_least_crossing_sine(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    surfaces: [&ConeSource<'_>; 2],
    rho: f64,
) -> Result<Option<f64>> {
    let Some(mut prep) =
        crate::curve::proximity::PieceBallPrep::of(curve, interval.min(), interval.max())?
    else {
        return Ok(None);
    };
    pieces_least_crossing_sine_prep(k, &mut prep, surfaces, rho)
}

/// [`least_crossing_sine`] read from precomputed [`crate::curve::proximity::PieceBallPrep`].
fn pieces_least_crossing_sine_prep(
    k: &Kernel,
    prep: &mut crate::curve::proximity::PieceBallPrep<'_>,
    surfaces: [&ConeSource<'_>; 2],
    rho: f64,
) -> Result<Option<f64>> {
    let mut stack = prep.initial_pieces();
    if stack.is_empty() {
        return Ok(None);
    }
    let [s1, s2] = surfaces;
    let mut least = f64::INFINITY;
    let mut tried = 0_usize;
    while let Some((x, y, span_idx)) = stack.pop() {
        k.check_cancelled(OP)?;
        tried += 1;
        if tried > MAX_PIECES {
            return Ok(None);
        }
        let Some((centre, piece)) = prep.piece_ball(span_idx, x, y)? else {
            return Ok(None);
        };
        let ball = (piece + rho) * (1.0 + gamma(2));
        let theta = crossing_over_ball(s1, s2, centre, ball).map(|c| (c.theta, c.wide));
        let mid = 0.5 * (x + y);
        let halves = piece > rho && x < mid && mid < y;
        match theta {
            Some((theta, wide)) if wide <= FINE || !halves => {
                least = least.min(det::sin(theta) * (1.0 - gamma(4)));
            }
            _ if halves => {
                stack.push((mid, y, span_idx));
                stack.push((x, mid, span_idx));
            }
            _ => return Ok(None),
        }
    }
    Ok((least.is_finite() && least > 0.0).then_some(least))
}

/// How far across itself the intersection of `s1` and `s2` is known at a point `centre`,
/// each surface known to `tolerance`: `tolerance / sin theta`, `theta` an enclosed lower
/// bound of the angle between the two surfaces across a ball of radius `rho` about `centre`
/// widened until the proved reach lies inside the ball. `None` where either surface has no
/// analytic cone here, the surfaces are tangent or nearly so at `centre`, or an input is
/// not finite.
#[must_use]
pub(crate) fn intersection_reach_at_point(
    s1: &Surface,
    s2: &Surface,
    centre: Vec3,
    tolerance: f64,
) -> Option<f64> {
    if !(tolerance > 0.0
        && tolerance.is_finite()
        && centre.x.is_finite()
        && centre.y.is_finite()
        && centre.z.is_finite())
    {
        return None;
    }
    let sources = [ConeSource::of(s1, false), ConeSource::of(s2, false)];
    if sources.iter().any(|s| matches!(s, ConeSource::Nothing)) {
        return None;
    }
    let mut rho = 4.0 * tolerance;
    for _ in 0..REACH_WINDOWS {
        let crossing = crossing_over_ball(&sources[0], &sources[1], centre, rho)?;
        let sine = det::sin(crossing.theta) * (1.0 - gamma(4));
        if !(sine.is_finite() && sine > 0.0) {
            return None;
        }
        let reach = tolerance / sine * (1.0 + gamma(4));
        if reach <= rho {
            return Some(reach);
        }
        rho *= 4.0;
    }
    None
}

/// How far across itself the intersection curve `curve` of `s1` and `s2` is known over
/// `interval`, each surface known to `tolerance`: tolerance / sin `theta`, `theta` an
/// enclosed lower bound of the angle between the two surfaces wherever the exact curve
/// can lie (module docs). `None` where no reach is proved: the surfaces are tangent or
/// nearly so somewhere along the curve, or of a kind without a closed form, or the curve
/// has no hull.
///
/// # Errors
///
/// The kernel's cancellation.
pub(crate) fn intersection_reach(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    s1: &Surface,
    s2: &Surface,
    tolerance: f64,
) -> Result<Option<f64>> {
    reach_of(k, curve, interval, [s1, s2], tolerance, false)
}

/// Not upstream (#19680): [`intersection_reach`] where a linear sweep has its cone too
/// (module docs, "linear sweep"), for the seam-strip proof only.
///
/// # Errors
///
/// The kernel's cancellation.
pub(crate) fn sweep_intersection_reach(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    s1: &Surface,
    s2: &Surface,
    tolerance: f64,
) -> Result<Option<f64>> {
    reach_of(k, curve, interval, [s1, s2], tolerance, true)
}

/// [`intersection_reach`], reading sweeps or not.
fn reach_of(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    [s1, s2]: [&Surface; 2],
    tolerance: f64,
    sweeps: bool,
) -> Result<Option<f64>> {
    // (not upstream, makepad patch 0011) Fast modelling: nothing is proved here
    if crate::makepad_fast::skips(k, crate::makepad_fast::Gate::SeamReach) {
        return Ok(None);
    }
    let (a, b) = (interval.min(), interval.max());
    if !(tolerance > 0.0 && tolerance.is_finite() && a.is_finite() && b.is_finite() && a < b) {
        return Ok(None);
    }
    let mut rho = 4.0 * tolerance;
    let sources = [ConeSource::of(s1, sweeps), ConeSource::of(s2, sweeps)];
    if sources.iter().any(|s| matches!(s, ConeSource::Nothing)) {
        return Ok(None);
    }
    let Some(mut prep) = crate::curve::proximity::PieceBallPrep::of(curve, a, b)? else {
        return Ok(None);
    };
    for _ in 0..REACH_WINDOWS {
        let Some(sine) = least_crossing_sine(k, &mut prep, [&sources[0], &sources[1]], rho)? else {
            return Ok(None);
        };
        let reach = tolerance / sine * (1.0 + gamma(4));
        if reach <= rho {
            return Ok(Some(reach));
        }
        rho *= 4.0;
    }
    Ok(None)
}

/// The distance from `p` to the segment from `a` to `b`.
fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t - p).length()
}

/// Not upstream (#19680): whether every point within `rho` of the segment `ends` lies
/// within `band` of `surface`, proved with its rounding: a plane by the signed distance
/// (affine, so read at the two ends); a cylinder by the distance from its axis and a
/// sphere by the distance from its centre, each convex along the segment, so at most that
/// at an end and at least the distance from the axis's (the centre's) foot to the segment;
/// a linear sweep (an extrusion, or a B-spline net linear in one direction: module docs) by
/// its ruling `A(u) + t D(u)` at a parameter `u` found by dropping the end `a` (moved along
/// `e` to `A`'s start) onto `A`: each end of the segment is read against the point of the
/// ruling its own `t` gives (within `0..=1` for a net), and the distance of a point of the
/// segment from the point of the ruling at the interpolated `t` is convex along it, so at
/// most that at an end. The drop only says where to look; the distances are read at the
/// points it gives. `false` for any other kind.
///
/// # Errors
///
/// The kernel's cancellation and the generator's evaluation.
fn tube_within_band(
    k: &Kernel,
    surface: &Surface,
    ends: [Vec3; 2],
    rho: f64,
    band: f64,
) -> Result<bool> {
    let mut surface = surface;
    for _ in 0..STEP_DEPTH {
        match surface.kind() {
            SurfaceKind::Step(s) => match s.surface() {
                Some(inner) => surface = inner,
                None => return Ok(false),
            },
            _ => break,
        }
    }
    let [a, b] = ends;
    // the band about a radius `r` held by distances `lo..=hi`, each read to `e`
    let between = |lo: f64, hi: f64, r: f64, e: f64| {
        let (lo, hi) = (lo - rho - e, hi + rho + e);
        lo.is_finite() && hi.is_finite() && r - band <= lo && hi <= r + band
    };
    Ok(match surface.kind() {
        SurfaceKind::Plane(p) => {
            let (o, n) = (p.position().origin(), p.position().z_axis());
            let e = gamma(16) * (a.length() + b.length() + o.length());
            let far = (a - o).dot(n).abs().max((b - o).dot(n).abs());
            between(0.0, far, 0.0, e)
        }
        SurfaceKind::Cone(c) if c.tan_semi_angle() == 0.0 => {
            let (o, ax) = (c.rev.position.origin(), c.rev.position.z_axis());
            let q = |p: Vec3| {
                let v = p - o;
                v - ax * v.dot(ax)
            };
            let (qa, qb) = (q(a), q(b));
            let r = c.base_radius().abs();
            let e = gamma(16) * (a.length() + b.length() + o.length() + r);
            let lo = to_segment(Vec3::new(0.0, 0.0, 0.0), qa, qb);
            between(lo, qa.length().max(qb.length()), r, e)
        }
        SurfaceKind::Sphere(sp) => {
            let c = sp.base.position.origin();
            let r = sp.radius().abs();
            let e = gamma(16) * (a.length() + b.length() + c.length() + r);
            let lo = to_segment(c, a, b);
            between(lo, (a - c).length().max((b - c).length()), r, e)
        }
        SurfaceKind::SurfOfExtrusion(_) | SurfaceKind::BSpline(_) => {
            let sweep = match surface.kind() {
                SurfaceKind::SurfOfExtrusion(x) => Sweep::of_extrusion(x),
                SurfaceKind::BSpline(s) => s.gw_nurb().and_then(Sweep::of_net),
                _ => None,
            };
            let Some(sweep) = sweep else {
                return Ok(false);
            };
            let domain = sweep.a.natural_interval();
            let first = sweep.a.evaluate_point(k, domain.min())?;
            let start = a - sweep.e * (a - first).dot(sweep.e);
            let Some((u, _)) = crate::curve::proximity::foot_on(k, &sweep.a, &domain, start)?
            else {
                return Ok(false);
            };
            let on = sweep.a.evaluate_point(k, u)?;
            let d = match &sweep.b {
                Some(curve) => curve.evaluate_point(k, u)? - on,
                None => sweep.e,
            };
            let dd = d.dot(d);
            if !(dd.is_finite() && dd > 0.0) {
                return Ok(false);
            }
            // the ruling through `on` along `d`, within the sweep's `t` range
            let t_of = |x: Vec3| {
                let t = (x - on).dot(d) / dd;
                if sweep.b.is_some() {
                    t.clamp(0.0, 1.0)
                } else {
                    t
                }
            };
            let far = [a, b]
                .iter()
                .map(|&x| (x - on - d * t_of(x)).length())
                .fold(0.0_f64, f64::max);
            let e = gamma(16) * (a.length() + b.length() + on.length() + d.length());
            between(0.0, far, 0.0, e)
        }
        _ => false,
    })
}

/// Not upstream (#19680): the width of a proved strip between the intersection curve
/// `curve` of `own` and `crossing` (over `interval`) and the piece of `seam` over
/// `seam_interval`, a seam of a face on `own` (docs/booleans.md, "Seams and poles").
/// The strip is proved when the whole seam piece lies within `band`, the band of both
/// tolerances, of `crossing` (enclosed by its tube, [`Curve::piece_tube`], and the closed
/// form of [`tube_within_band`]: a plane, cylinder, sphere or extrusion), and the two surfaces are
/// proved to cross along the curve, never tangent, by their normal cones: a point of `own`
/// within `band` of `crossing` there lies within `band / sin theta` of the curve
/// ([`intersection_reach`] at `band`), and that reach is the width returned. Between the
/// curve and the seam the gap between the surfaces grows with the distance across the
/// curve, so the whole strip lies within the band of both surfaces, and the seam, an edge
/// within that band of both, is the curve's edge there, once the two are proved within the
/// width of each other (`find_edge_proved_along`). `None` where any of it is not proved.
///
/// # Errors
///
/// The kernel's cancellation.
#[allow(clippy::too_many_arguments)] // the curve, its two surfaces, the seam piece, the band
pub(crate) fn seam_strip_width(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    own: &Surface,
    crossing: &Surface,
    seam: &Curve,
    seam_interval: &Extent1d,
    band: f64,
) -> Result<Option<f64>> {
    if !(band.is_finite() && band > 0.0) {
        return Ok(None);
    }
    let Some((ends, rho)) = seam.piece_tube(seam_interval.min(), seam_interval.max())? else {
        return Ok(None);
    };
    point_strip_width(k, curve, interval, own, crossing, ends, rho, band)
}

/// Not upstream (#19680): [`seam_strip_width`] for the segment `ends` widened by `rho` (a
/// point on a seam: both ends that point, `rho` zero).
///
/// # Errors
///
/// The kernel's cancellation.
#[allow(clippy::too_many_arguments)] // the curve, its two surfaces, the seam piece, the band
pub(crate) fn point_strip_width(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    own: &Surface,
    crossing: &Surface,
    ends: [Vec3; 2],
    rho: f64,
    band: f64,
) -> Result<Option<f64>> {
    if !(band.is_finite() && band > 0.0 && tube_within_band(k, crossing, ends, rho, band)?) {
        return Ok(None);
    }
    sweep_intersection_reach(k, curve, interval, own, crossing, band)
}

#[cfg(test)]
#[path = "normal_cone_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0011, T1.
