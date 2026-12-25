//! The planes a railed loft's stations keep: a side of the loft whose edge lies in one plane in
//! every section (a half body's face on its symmetry plane, a flat bottom) stays in that plane
//! between the sections when a rail lies in it.
//!
//! **Which planes ([`side_planes()`]).** A column of the sections' curves (each section's k-th
//! curve) lies in a plane when all its control points do (within [`FLAT`] of the loft's size,
//! the convention of the loft's other checks) and span it (they are not all on one line). The
//! plain loft between the sections keeps such a column in its plane: every control point of a
//! station is an affine combination of the sections' (`across_curves`, `blend`). The plane is
//! kept when one of the loft's one or two rails lies in it (its control points do): the rail
//! running in the plane says the side belongs to it (a symmetry plane, a flat the design is
//! drawn on). A side in a plane no rail runs in is left to the stations' turn, as before (a rail
//! over the far side of a half disc still sizes it about its middle). Planes whose normals are
//! within [`ANGLE`] of each other are parallel: the same plane when they stay within the
//! tolerance of each other over the whole loft (at every control point of its sections and
//! rails), else two parallel planes, each checked by the move. The kept planes run in one or two directions (parallel
//! planes count once); a loft whose planes run in three or more keeps none, as no one affine
//! move that follows the rails keeps them in general. With three or more rails the stations are
//! warped (`warp`) and keep none.
//!
//! **The move that keeps them ([`kept_map`]).** The turn of the plain station about the loft's
//! direction (`station_map`) tilts every plane through that direction unless the turn is none,
//! so it cannot keep one. Instead the station is sized separately along two ways across a line
//! `d` the kept planes run along (the loft's direction taken into the one plane, or the line
//! two crossing planes meet in), each way lying in a kept plane or along its normal: with one
//! direction of planes along the plane and along its normal, with two along each plane. Such a
//! move keeps every plane of those directions whose points it carries into it.
//! - One rail: the station is sized as the turn sizes it (the rail's distance from the
//!   station's middle over the guided point's, across the loft's direction) and carried so its
//!   guided point lands on the rail: with [`RailFit::Scale`] that size both ways, with
//!   [`RailFit::Stretch`] the sizes the turn's stretch toward the rail gives each way (its
//!   diagonal: `1 + (k - 1) u_i^2` for the stretch's unit way `u`). The guided point and its
//!   rail lie in the kept planes, so they stay; with one kept plane its normal stays its
//!   normal (the move has no shear), so a station meeting the plane square still does.
//! - Two rails: the station is carried with the guided point whose rail lies in a kept plane,
//!   and each way is sized by the rails' chord over the plain station's chord that way, leaning
//!   along `d` as the turn leans; a way neither chord runs (both guided points and both rail
//!   points in that way's plane) takes the other way's size with [`RailFit::Scale`] and is kept
//!   with [`RailFit::Stretch`], as the turn's third way.
//!
//! **What a kept move guarantees.** Write `tol` for the loft's tolerance (`FLAT size`), `k` for
//! the larger of the move's two sizes and `slack` for `2 tol (1 + k)`: a point within `tol` of
//! a plane, sized by `k`, is within `k tol` of it, so no move can promise a plane less than
//! about that. Every station move [`kept_map`] returns
//! - **lands**: it carries each guided point within `slack + 4 tol` of its rail's point (the
//!   guided point the station is carried with, exactly);
//! - **keeps**: it carries every point of a kept plane that is within `size` of the plane's
//!   point to within `3 slack` of that plane.
//!
//! Both bounds grow with `k`: they hold the loft's tolerance over the station as sized, not as
//! it was. Sized 1000 times, a kept plane's points a size from its point may be carried about
//! `6000 tol` off it, which is `6 tol` of the 1000 sizes they are carried to; a guided point
//! `tol` off a kept plane its rail lies in lands about `1000 tol` off its rail's point.
//!
//! Both bound the point the move gives, `to + M (x - from)`. That point is then stored: each
//! coordinate of the sum is rounded to the nearest number a coordinate of its size holds, at
//! most half of `EPSILON` times the coordinate off, so the stored point `x'` is within
//! `EPSILON |x'| / 2` of the point the move gives (`|x'|` its distance from the origin). A
//! stored point is therefore within `slack + 4 tol + EPSILON |x'| / 2` of its rail's point and
//! within `3 slack + EPSILON |x'| / 2` of its kept plane. For a loft about the origin that
//! rounding is nothing (`1.1e-16` of the loft's size against a `tol` of `1e-9` of it). For a
//! loft more than about ten million times its size from the origin it passes `tol`: the
//! coordinates there do not hold a point that near a plane, whichever move made it. The
//! sections' own points are stored as coarsely and a turned station's are rounded alike, so no
//! station is turned for it and nothing is decided on it.
//!
//! Both are certified from the geometry before a move is built (`decide`): from the sizes the
//! rails ask, the planes, and bounds on the rounding of the move those sizes make. No move is
//! built and then tried. A station the certificate does not cover is turned instead (below),
//! so the kept planes are a gain where they hold and never a refusal.
//! - *Why it lands.* The move is `x -> to + M (x - from)` with `from` a guided point and `to`
//!   its rail's point, so that point lands exactly. With two rails the other guided point is
//!   `from` plus the plain chord `a`, and in exact arithmetic `M a` is the rails' chord `r`:
//!   along `d` by the lean, along a way the rails size by that size (`r_i / a_i` times `a_i`),
//!   and along a way neither chord runs within `slack` (the rails' chord has at most `2 tol`
//!   there and the plain chord at most `2 tol` before it is sized by at most `k`: the share of
//!   the tolerance a kept plane gets). The move's rounding (below) is within `tol` for each of
//!   its sources, at most three at once: the ways' frame, the sizes and the lean. (With two
//!   directions of planes and sizes up to 1, `sizes_well` asks what `crosses_well` asks: the
//!   frame's rounding and the sizes' are then one source, and the count is generous.)
//! - *Why it keeps.* A point `x` of a plane with normal `m` is carried to the height
//!   `at + w . (x - o)` above that plane: `o` is the plane's point, `at` the height `o` is
//!   carried to and `w = M^T m`, a closed form in the sizes. `keeps_plane` asks `|at| <= slack`
//!   and `size |w's part along the plane| <= slack`, so within `size` of `o` the height is
//!   within `2 slack`, and the move's rounding adds less than `slack` (the stored point's is
//!   counted apart, above). Planes exactly of the two directions never tilt. Two kept planes
//!   almost parallel (within [`ANGLE`], or crossing at a hair, below) but not one plane are
//!   tilted from each other, so rails that size the station differently across and along them
//!   (a stretch toward a rail along them) turn it.
//!
//! **When the station turns instead.** Each of these is decided from the geometry, before any
//! move is built:
//! - a size is not positive: a rail crosses a kept plane between sections, or a stretch toward
//!   a rail gives a way of two planes not square to each other a share that is not positive;
//! - a way the plain chord runs less than [`SPAN`] of its length is asked to change by the
//!   rails (no size it can trust);
//! - a kept plane's tilt or height is sized otherwise than the plane (`keeps_plane`, above);
//! - the chord between the two guided points has nothing across `d` to size: less than `1e-6`
//!   of the loft's size there (the turn's convention);
//! - the move's rounding would pass the tolerance (below): the loft runs square to its one
//!   direction of planes, one rail leads the other along `d` farther than a chord that short
//!   across `d` can lean, or a size is larger than a plane and its normal can carry (past
//!   about a million). Two planes crossing at an angle too small to carry the sizes along
//!   each are sized along the first and its normal instead (below), and turn only where that
//!   does not keep the second (`keeps_plane`).
//!
//! The turn is SolidCraft's construction. It keeps no plane, and it lands its guided points
//! within the rounding of its own products: it takes its size `k` and its lean over the
//! chord's own measure of its part across the loft's direction (`turn_map`), as the kept move
//! takes its lean (below), so in exact arithmetic the guided points land, and its products
//! with the chord round by at most `4 ROUNDING reach (1 + k + |lean|)` (`ROUNDING` and `reach`
//! below; the lean is the rails' lead over the chord's part across, none with one rail: the
//! move carries the chord once along the direction, `k` times across it and the third way,
//! and `|lean|` times in its lean, each product off by a few `EPSILON` of what it carries),
//! and by the stored point's rounding (above). A station turned because its lean is too long
//! for the kept move's tolerance leans as far turned, so it lands within that rounding, which
//! can pass `tol`. Whichever move its stations get, the loft bounds every guided edge against
//! its rail afterwards (`loft_rails`, the certificate).
//!
//! **The move's rounding.** The move divides by three numbers the geometry can make small and
//! multiplies by sizes it can make large. Each is bounded before the move is built, with
//! `ROUNDING` (`4 EPSILON`, the rounding of a dot or cross of computed unit vectors and what
//! it grows to) over `reach`, the longest length the move carries (the loft's size, the chord
//! between the guided points or the rails' chord):
//! - *Two planes crossing at a hair.* Sized along two crossing planes, the move parts a chord
//!   into the two ways across `d` by their dual ways, dividing by `n = e1 . (e2 x d)`, the sine
//!   `s` between the planes. `n` is off by about `2 EPSILON`, so the two parts (each up to the
//!   chord's length over `s`, cancelling back to the chord) carry about `4 EPSILON` times the
//!   chord over `s^2` of rounding (times the size: *A large size*, below): with normals
//!   (1, 2, 3) and (1.00001, 2, 3), `s` 2.6e-6, a chord of 2.2 landed 2.5e-5 off its rail. So
//!   two directions of planes are moved as two only when `ROUNDING reach <= s^2 FLAT size`
//!   (`crosses_well`: `s` at least about 9.4e-4 for a reach of the loft's size) and the sizes
//!   pass `sizes_well` (`s` at least about `9.4e-4 sqrt(k)`). Otherwise they are moved as one
//!   direction (along the first plane and its normal) and each is checked as a plane tilted
//!   from the first (`keeps_plane`), so a station that planes crossing closer keep is not
//!   turned for planes crossing a little wider.
//! - *The loft square to its planes.* With one direction of planes, `d` is the loft's direction
//!   taken into the plane, over its length `c` there (the sine between the direction and the
//!   plane's normal `n`). Rounding leaves `d` about `2 EPSILON / c` off the plane, and a normal
//!   off unit length by `v` (a caller's, within `1e-9`) another `v |dir . n| / c`; that share of
//!   a chord's height above the plane goes astray along `d`. So the station is sized along the
//!   plane only when `(ROUNDING + v |dir . n|) reach <= c FLAT size` (`runs_well`): `c` at
//!   least about 8.9e-7 for a reach of the loft's size and a unit normal.
//! - *A chord along the planes' line.* The station leans along `d` so that the second guided
//!   point follows its rail: `lean = flat lead / (a . flat)`, with `flat` the chord `a`'s part
//!   across `d` and `lead` how far the rails' chord runs ahead of it along `d`. The divisor is
//!   the chord's own measure of `flat`, the very number the move multiplies the lean by, so
//!   `M a` has the lead along `d` whatever rounding `flat` carries. (`|flat|^2` is the same
//!   number in exact arithmetic and not in rounding: `flat` is what is left of `a` when its
//!   part along `d` cancels, so it keeps about `3 EPSILON |a|` along `d`, `a . flat` and
//!   `|flat|^2` differ by `3 EPSILON |a|^2`, and divided by `|flat|^2` the guided point landed
//!   `|lead|` times that over `|flat|^2` off: 1.1e-4 for a chord of 3 running 1.1e-5 across
//!   with a lead of 5.) What is left is the rounding of the lean's own products: the lean is
//!   `|flat| |lead| / (a . flat)` long, so a dot with it over `reach` is off by about
//!   `ROUNDING |lead| reach |flat| / (a . flat)`, which is kept within the tolerance:
//!   `ROUNDING |lead| reach |flat| <= (a . flat) FLAT size` (`leans_well`). For a chord more
//!   than about `3e-7` rad from `d`, `a . flat` is `|flat|^2` within a percent and this is
//!   `ROUNDING |lead| reach <= |flat| FLAT size`. A chord with no lead leans by nothing, so
//!   however near `d` it runs it is sized like any other; one with a lead whose `a . flat`
//!   rounding has left not positive cannot lean, and the station turns.
//! - *A large size.* A size is a quotient too (`r_i / a_i`), applied to the part it was divided
//!   by. But the move finds that part again from the chord, as a dot over `n`, off by about
//!   `ROUNDING` times the chord over `n^2` (as above; `n` is 1 for a plane and its normal),
//!   and the size multiplies what it is off by. So the sizes are taken only when
//!   `ROUNDING max(1, k) reach <= n^2 FLAT size` (`sizes_well`): sizes up to about 1.1e6 along
//!   a plane and its normal for a reach of the loft's size, and along two planes crossing at
//!   1e-3 only sizes up to about 1.1; larger ones move such planes as one direction (above).
//!
//! What the turn refuses (a rail through the station's middle, rails coming together) is
//! refused first, by the turn, in its words.
//!
//! Upstream: none (SMLib has no loft along rails; SolidCraft's station map turned the station).

use super::Affine;
use crate::math::{Point3, Vec3};
use crate::sweep::stations::RailFit;

/// Points lie in a plane within this fraction of the loft's size (the convention of the loft's
/// collinearity check).
pub const FLAT: f64 = 1e-9;

/// Two directions are parallel when the sine of the angle between them is at most this: two
/// kept planes' normals (one direction of planes, else crossing).
pub const ANGLE: f64 = 1e-6;

/// The least fraction of the plain station's chord (two rails) a way has to take for the rails
/// to size the station that way: a chord nearly level along a way gives no size it can trust.
pub const SPAN: f64 = 1e-3;

/// A plane a railed loft's stations keep: a point of it and its unit normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidePlane {
    /// A point of the plane.
    pub origin: Point3,
    /// Its unit normal.
    pub normal: Vec3,
}

impl SidePlane {
    /// How far `p` is above the plane.
    fn height(&self, p: Point3) -> f64 {
        self.normal.dot(p - self.origin)
    }

    /// Whether every point of `pts` lies in the plane within `tol`.
    fn holds(&self, pts: &[Point3], tol: f64) -> bool {
        pts.iter().all(|p| self.height(*p).abs() <= tol)
    }

    /// Whether `other` is the same plane over the loft: parallel ([`ANGLE`]) and within `tol` of
    /// it at every point of `extent` (the loft's control points). The two planes' separation is
    /// affine in the point, so its largest value over the points' hull is at one of the points:
    /// two planes through one line a hair apart in angle are two planes once they part by more
    /// than `tol` anywhere over the loft, not one because they meet at a point.
    fn same(&self, other: &Self, extent: &[Point3], tol: f64) -> bool {
        let s = self.normal.dot(other.normal).signum();
        parallel(self.normal, other.normal)
            && extent
                .iter()
                .all(|x| (self.height(*x) - s * other.height(*x)).abs() <= tol)
    }
}

/// Whether the unit vectors `a` and `b` are parallel ([`ANGLE`]).
fn parallel(a: Vec3, b: Vec3) -> bool {
    a.cross(b).length() <= ANGLE
}

/// The plane through `pts` when they span one (not all within `tol` of one line) and all lie in
/// it within `tol`.
fn plane_through(pts: &[Point3], tol: f64) -> Option<SidePlane> {
    let a = *pts.first()?;
    let b = pts
        .iter()
        .copied()
        .max_by(|p, q| a.distance(*p).total_cmp(&a.distance(*q)))?;
    let ab = (b - a).unitize().ok()?;
    let off = |p: Point3| {
        let v = p - a;
        v - ab * v.dot(ab)
    };
    let c = pts
        .iter()
        .copied()
        .max_by(|p, q| off(*p).length().total_cmp(&off(*q).length()))?;
    if off(c).length() <= tol {
        return None;
    }
    let normal = ab.cross(off(c)).unitize().ok()?;
    let plane = SidePlane { origin: a, normal };
    plane.holds(pts, tol).then_some(plane)
}

/// The kept planes' one or two directions: the first plane and the first not parallel to it,
/// when every plane is parallel to one of the two. `None` for no planes or three directions.
pub(super) fn directions(planes: &[SidePlane]) -> Option<(SidePlane, Option<SidePlane>)> {
    let (p, rest) = planes.split_first()?;
    let q = rest.iter().find(|q| !parallel(p.normal, q.normal)).copied();
    let fits = rest
        .iter()
        .all(|r| parallel(p.normal, r.normal) || q.is_some_and(|q| parallel(q.normal, r.normal)));
    fits.then_some((*p, q))
}

/// The planes a railed loft's stations keep (module docs): `columns[k][s]` holds the control
/// points of section `s`'s k-th curve, `rails` each rail's control points, `size` the loft's
/// size. Empty when it keeps none (also for a value not finite, or not one or two rails).
#[must_use]
pub fn side_planes(
    columns: &[Vec<Vec<Point3>>],
    rails: &[Vec<Point3>],
    size: f64,
) -> Vec<SidePlane> {
    let finite = |p: &Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    let usable = size.is_finite()
        && size > 0.0
        && (1..=2).contains(&rails.len())
        && rails.iter().all(|r| !r.is_empty() && r.iter().all(finite));
    if !usable {
        return Vec::new();
    }
    let tol = FLAT * size;
    let extent: Vec<Point3> = columns
        .iter()
        .flatten()
        .flatten()
        .chain(rails.iter().flatten())
        .copied()
        .collect();
    if !extent.iter().all(finite) {
        return Vec::new();
    }
    let mut planes: Vec<SidePlane> = Vec::new();
    for column in columns {
        let pts: Vec<Point3> = column.iter().flatten().copied().collect();
        let Some(plane) = plane_through(&pts, tol) else {
            continue;
        };
        let kept = rails.iter().any(|r| plane.holds(r, tol));
        if kept && !planes.iter().any(|p| p.same(&plane, &extent, tol)) {
            planes.push(plane);
        }
    }
    if directions(&planes).is_some() {
        planes
    } else {
        Vec::new()
    }
}

/// The station move that keeps `planes`, or `None` where the geometry has the station turned
/// instead: `pairs` each guided point with its rail's point, `middle` the station's middle,
/// `dir` the loft's unit direction there, `size` the loft's size. Which of the two it is, is
/// decided first ([`decide`]); the move is then built from the sizes decided and is not tried.
/// A move returned lands the guided points and keeps the planes within the bounds of the module
/// docs ("What a kept move guarantees"). The caller has made the turn first, so the turn's
/// refusals come before this.
pub(super) fn kept_map(
    pairs: &[(Point3, Point3)],
    planes: &[SidePlane],
    middle: Point3,
    dir: Vec3,
    fit: RailFit,
    size: f64,
) -> Option<Affine> {
    decide(pairs, planes, middle, dir, fit, size).map(|kept| kept.map())
}

/// A station move that keeps the loft's planes, as decided ([`decide`]): `from` is carried to
/// `to` and the station is sized about it by `sizing`.
struct Kept {
    from: Point3,
    to: Point3,
    sizing: Sizing,
}

impl Kept {
    /// The move. Nothing is decided here.
    fn map(&self) -> Affine {
        let s = &self.sizing;
        let map = |v: Vec3| {
            s.d * (v.dot(s.d) + v.dot(s.lean))
                + s.e1 * (s.k1 * v.dot(s.f1) / s.n1)
                + s.e2 * (s.k2 * v.dot(s.f2) / s.n2)
        };
        Affine {
            from: self.from,
            to: self.to,
            m: [map(Vec3::X), map(Vec3::Y), map(Vec3::Z)],
        }
    }
}

/// Whether a station is moved keeping `planes`, and with which sizes: `Some` exactly when the
/// geometry certifies that the move those sizes make lands the guided points and keeps every
/// plane (module docs, "What a kept move guarantees"), `None` when the station is turned
/// (module docs, "When the station turns instead"). Everything is decided here, from the
/// geometry, before a move exists; arguments as [`kept_map`].
fn decide(
    pairs: &[(Point3, Point3)],
    planes: &[SidePlane],
    middle: Point3,
    dir: Vec3,
    fit: RailFit,
    size: f64,
) -> Option<Kept> {
    // a loft of no size has no tolerance to keep a plane within (as `side_planes` keeps none)
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
    if !(size > 0.0 && size.is_finite()) {
        return None;
    }
    let (p, q) = directions(planes)?;
    // the longest a move carries: the station (within the loft's size) and the rails' chord
    let reach = match pairs {
        [(g1, r1), (g2, r2)] => size.max(g1.distance(*g2)).max(r1.distance(*r2)),
        _ => size,
    };
    // Two directions of planes are sized along each plane where they cross well enough
    // ([`crosses_well`]) and the two ways can carry the sizes asked ([`sizes_well`]); else, as
    // for planes crossing at a hair, along the first plane and its normal, each plane checked
    // as tilted from the first ([`keeps_plane`]). Both are decided before any move is built and
    // certify the same guarantee, so a crossing angle just past [`crosses_well`] does not turn
    // a station that a smaller one keeps.
    let decide_with =
        |q: Option<SidePlane>| decide_in(pairs, planes, middle, dir, fit, size, reach, p, q);
    q.filter(|q| crosses_well(p.normal, q.normal, reach, size))
        .and_then(|q| decide_with(Some(q)))
        .or_else(|| decide_with(None))
}

/// [`decide`] in one frame: with `q` along each of the planes `p` and `q` (two directions),
/// without it along `p` and its normal; `reach` is the longest length the move carries, the
/// other arguments as [`kept_map`].
#[allow(clippy::too_many_arguments)] // the station, the planes and the frame, all decided here
fn decide_in(
    pairs: &[(Point3, Point3)],
    planes: &[SidePlane],
    middle: Point3,
    dir: Vec3,
    fit: RailFit,
    size: f64,
    reach: f64,
    p: SidePlane,
    q: Option<SidePlane>,
) -> Option<Kept> {
    let tol = FLAT * size;
    let tiny = 1e-6 * size.max(1e-9);
    // the line the planes run along, and the two ways across it the station is sized: along
    // the plane and its normal (one direction), or along each plane (two)
    let (d, e1, e2) = match q {
        None => {
            let n = p.normal;
            let along = dir - n * dir.dot(n);
            if !runs_well(n, dir, along.length(), reach, size) {
                return None;
            }
            let d = along.unitize().ok()?;
            (d, n.cross(d), n)
        }
        Some(q) => {
            let d = p.normal.cross(q.normal).unitize().ok()?;
            (d, p.normal.cross(d), q.normal.cross(d))
        }
    };
    // `v`'s parts along e1 and e2 (`v - d (v . d) = s e1 + t e2`), by the dual ways f1, f2
    let (f1, f2) = (e2.cross(d), d.cross(e1));
    let (n1, n2) = (e1.dot(f1), e2.dot(f2));
    // the two ways span the station across `d`: a normal of no length spans nothing
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
    if !(n1.abs() > ANGLE && n2.abs() > ANGLE) {
        return None;
    }
    let parts = |v: Vec3| (v.dot(f1) / n1, v.dot(f2) / n2);
    let (from, to, k1, k2, lean) = match pairs {
        [(p, q)] => {
            // the turn's size, about the station's middle across the loft's direction
            let flat = |v: Vec3| v - dir * v.dot(dir);
            let (ap, rp) = (flat(*p - middle), flat(*q - middle));
            let (la, lr) = (ap.length(), rp.length());
            #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
            if !(la > tiny && lr > tiny) {
                return None;
            }
            let k = lr / la;
            let (k1, k2) = match fit {
                RailFit::Scale => (k, k),
                RailFit::Stretch => {
                    let u = ap * (1.0 / la);
                    (
                        1.0 + (k - 1.0) * u.dot(f1) * u.dot(e1) / n1,
                        1.0 + (k - 1.0) * u.dot(f2) * u.dot(e2) / n2,
                    )
                }
            };
            (*p, *q, k1, k2, Vec3::ZERO)
        }
        [(p1, q1), (p2, q2)] => {
            // carried with the guided point whose rail point is nearest a kept plane
            let off = |x: Point3| {
                planes
                    .iter()
                    .map(|pl| pl.height(x).abs())
                    .fold(f64::INFINITY, f64::min)
            };
            let (from, to, a, r) = if off(*q2) < off(*q1) {
                (*p2, *q2, *p1 - *p2, *q1 - *q2)
            } else {
                (*p1, *q1, *p2 - *p1, *q2 - *q1)
            };
            // the chord's part across `d`: some length to size (the turn's convention)
            let flat = a - d * a.dot(d);
            let len = flat.length();
            #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
            if !(len > tiny) {
                return None;
            }
            let ((a1, a2), (r1, r2)) = (parts(a), parts(r));
            // a way's size: none asked (both chords in that way's plane), the rails' over the
            // plain chord's where it runs that way, else no kept move
            let way = |ai: f64, ri: f64| -> Option<Option<f64>> {
                if ai.abs() <= 2.0 * tol && ri.abs() <= 2.0 * tol {
                    Some(None)
                } else if ai.abs() >= SPAN * len {
                    Some(Some(ri / ai))
                } else {
                    None
                }
            };
            // a way neither chord runs takes the other way's size (scale) or keeps its own
            // (stretch): both chords' hairs that way are within the tolerance of its plane, and
            // the guided point's lands within `slack` (module docs, "Why it lands")
            let (k1, k2) = match (way(a1, r1)?, way(a2, r2)?) {
                (Some(k1), Some(k2)) => (k1, k2),
                (Some(k), None) => (k, other(k, fit)),
                (None, Some(k)) => (other(k, fit), k),
                // neither way asked: a chord with a part across `d` runs one of them
                (None, None) => return None,
            };
            // the lean that puts the chord's lead along `d`, by the chord's own measure of its
            // part across (module docs, "A chord along the planes' line"); a chord with no lead
            // leans by nothing, whatever that measure
            let lead = (r - a).dot(d);
            let across = a.dot(flat);
            if !leans_well(lead, len, across, reach, size) {
                return None;
            }
            let lean = if lead.abs() > 0.0 {
                flat * (lead / across)
            } else {
                Vec3::ZERO
            };
            (from, to, k1, k2, lean)
        }
        _ => return None,
    };
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // refuses NaN too
    if !(k1 > 0.0 && k2 > 0.0 && k1.is_finite() && k2.is_finite()) {
        return None;
    }
    // sizes no larger than the two ways can carry within the tolerance
    if !sizes_well(k1.max(k2), n1.abs().min(n2.abs()), reach, size) {
        return None;
    }
    // The guided points land by construction (`from` goes to `to`, the other point's chord to
    // its rail's chord; along a way neither chord runs within `slack`) and the move's
    // rounding is bounded above ([`crosses_well`], [`runs_well`], [`leans_well`],
    // [`sizes_well`]), so what is left to decide is whether the sizes keep every plane
    // ([`keeps_plane`]).
    let sizing = Sizing {
        d,
        e1,
        e2,
        f1,
        f2,
        n1,
        n2,
        k1,
        k2,
        lean,
    };
    // a point within `tol` of a plane (the guided point, its rail's point) moves within
    // (1 + k) tol of it: anything past that is a point that was not in the plane
    let slack = 2.0 * tol * (1.0 + k1.max(k2));
    planes
        .iter()
        .all(|pl| keeps_plane(pl, &sizing, from, to, size, slack))
        .then_some(Kept { from, to, sizing })
}

/// The sizes a kept move gives a station, in its ways: `d` the line the planes run along (kept
/// as it is, leaning by `lean`), `e1` and `e2` the ways across it sized `k1` and `k2`, `f1` and
/// `f2` their dual ways with `n1 = e1 . f1` and `n2 = e2 . f2` (`v`'s part along `e1` is
/// `v . f1 / n1`). The move is
/// `M v = d (v . d + v . lean) + e1 k1 (v . f1) / n1 + e2 k2 (v . f2) / n2`.
struct Sizing {
    d: Vec3,
    e1: Vec3,
    e2: Vec3,
    f1: Vec3,
    f2: Vec3,
    n1: f64,
    n2: f64,
    k1: f64,
    k2: f64,
    lean: Vec3,
}

impl Sizing {
    /// `M^T m` for the move `M`: a point `x` carried to `to + M (x - from)` is then
    /// `m . (to - o) + (M^T m) . (x - from)` above the plane through `o` with normal `m`.
    fn back(&self, m: Vec3) -> Vec3 {
        (self.d + self.lean) * m.dot(self.d)
            + self.f1 * (self.k1 * m.dot(self.e1) / self.n1)
            + self.f2 * (self.k2 * m.dot(self.e2) / self.n2)
    }
}

/// Whether the sizes `s` keep the plane `pl` when the station is carried from `from` to `to`,
/// decided from the plane and the sizes before any move is built. A point `x` of the plane is
/// carried to the height `at + w . (x - o)` above it, with `o` the plane's point, `w = M^T m`
/// for its normal `m` ([`Sizing::back`]) and `at` the height `o` is carried to. So the sizes
/// keep the plane when
/// - `at` is nothing: the plane's height above `to` is the height the sizes give its height
///   above `from` (a plane through the carried point and its rail's point has neither);
/// - `w` has no part along the plane: the move sizes the plane's tilt as it sizes its
///   heights. Every plane exactly of the two directions is so; two kept planes almost
///   parallel but tilted from each other are only when the rails size both ways alike.
///
/// Each is asked within `slack`, the part along the plane over `size`: every point of the plane
/// within `size` of `o` is then carried within `2 slack` of the plane. That bounds the point
/// the move gives. The rounding of the point as stored (`EPSILON |x'| / 2`; module docs, "What
/// a kept move guarantees") comes on top and is not asked here: a turned station's points are
/// rounded alike, so turning the station for it would gain nothing.
fn keeps_plane(
    pl: &SidePlane,
    s: &Sizing,
    from: Point3,
    to: Point3,
    size: f64,
    slack: f64,
) -> bool {
    let m = pl.normal;
    let w = s.back(m);
    let at = pl.height(to) + w.dot(pl.origin - from);
    let along = w - m * (w.dot(m) / m.dot(m));
    // refuses NaN too
    at.abs() <= slack && along.length() * size <= slack
}

/// The rounding a dot or a cross of computed unit vectors carries, and what a move's quotients
/// make of it, per unit length the move carries (module docs, "The move's rounding"): such a
/// dot is off by at most about `2 EPSILON`, and each bound below counts it twice.
const ROUNDING: f64 = 4.0 * f64::EPSILON;

/// Whether the planes with unit normals `a` and `b` cross well enough for the move to size the
/// station along each: the move's rounding over the longest length it carries, `ROUNDING reach
/// / s^2` for the sine `s` between them, is within the loft's tolerance (`FLAT size`; module
/// docs, "Two planes crossing at a hair").
fn crosses_well(a: Vec3, b: Vec3, reach: f64, size: f64) -> bool {
    let s = a.cross(b).length();
    // refuses NaN too
    ROUNDING * reach <= s * s * FLAT * size
}

/// Whether a loft of unit direction `dir` runs along the planes of normal `n` well enough for
/// the move to size the station along and across them: `along` is the length of `dir` taken
/// into the plane, and what the line `d` made of it is off the plane (rounding, and a normal
/// off unit length), over the longest length the move carries, is within the loft's tolerance
/// (module docs, "The loft square to its planes").
fn runs_well(n: Vec3, dir: Vec3, along: f64, reach: f64, size: f64) -> bool {
    let skew = (n.dot(n) - 1.0).abs() * dir.dot(n).abs();
    // refuses NaN too
    (ROUNDING + skew) * reach <= along * FLAT * size
}

/// Whether a chord running `len` across the line `d` can lean by `lead` along it: the lean is
/// `len |lead| / across` long (`across` is the chord's own measure of `len^2`, `a . flat`), and
/// the rounding of its products over the longest length the move carries, `ROUNDING |lead|
/// reach len / across`, is within the loft's tolerance (module docs, "A chord along the planes'
/// line"). A chord with no lead leans by nothing; one with a lead whose measure rounding has
/// left not positive cannot lean.
fn leans_well(lead: f64, len: f64, across: f64, reach: f64, size: f64) -> bool {
    // refuses NaN too
    lead.abs() <= 0.0 || ROUNDING * lead.abs() * reach * len <= across * FLAT * size
}

/// Whether the two ways across `d` can carry sizes up to `k`: `n` is the smaller of the ways'
/// `e . f` (the sine between two crossing planes, 1 for a plane and its normal), and the
/// rounding of a chord's part along a way, sized, over the longest length the move carries,
/// `ROUNDING max(1, k) reach / n^2`, is within the loft's tolerance (module docs, "A large
/// size").
fn sizes_well(k: f64, n: f64, reach: f64, size: f64) -> bool {
    // refuses NaN too
    ROUNDING * k.max(1.0) * reach <= n * n * FLAT * size
}

/// The size of a way the plain chord does not span: the other way's with [`RailFit::Scale`],
/// kept with [`RailFit::Stretch`].
fn other(k: f64, fit: RailFit) -> f64 {
    match fit {
        RailFit::Scale => k,
        RailFit::Stretch => 1.0,
    }
}

#[cfg(test)]
#[path = "side_planes_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
