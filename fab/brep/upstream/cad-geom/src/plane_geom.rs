//! The geometry of a sketch plane ([`Plane`]): made from directions, and mapping points to and
//! from it.

use cad_values::{Loop2, Plane, Region2, Vec2, Vec3};

use crate::aabb2::Aabb2;
use crate::rigid::{Rigid2, Rigid3};
use crate::vec_geom::{Vec2Geom, Vec3Geom};

/// The geometry of a sketch plane ([`Plane`]): made from directions, and mapping points to and
/// from it.
// `new` makes a plane, or none from degenerate axes.
#[allow(clippy::new_ret_no_self)]
pub trait PlaneGeom {
    /// Plane through `origin` with the given axes, re-orthonormalised. `None` if degenerate.
    fn new(origin: Vec3, x: Vec3, y: Vec3) -> Option<Plane>;
    /// Plane through `origin` with normal `n` (in-plane axes chosen deterministically).
    fn from_normal(origin: Vec3, n: impl Into<Vec3>) -> Option<Plane>;
    /// The same plane seen from its other side: a half turn about the sketch x axis (y
    /// reversed), or about the y axis (x reversed) when `about_y`. Still right-handed.
    fn flipped(&self, about_y: bool) -> Plane;
    /// The unit normal, `x × y`.
    fn normal(&self) -> Vec3;
    /// The point in space at sketch point `p`.
    fn to_world(&self, p: Vec2) -> Vec3;
    /// The direction in space of sketch direction `d`.
    fn dir_to_world(&self, d: Vec2) -> Vec3;
    /// The sketch point under `p`, projected along the normal.
    fn to_local(&self, p: Vec3) -> Vec2;
    /// The sketch direction of space direction `d`, projected along the normal: its parts along
    /// the plane's two axes ([`dir_to_world`](Self::dir_to_world) the other way).
    fn dir_to_local(&self, d: Vec3) -> Vec2;
    /// Signed distance of `p` above the plane (along the normal).
    fn height(&self, p: Vec3) -> f64;
    /// Whether a planar face point and unit normal agree with this oriented plane.
    /// Alignment must exceed `min_alignment`; absolute height may equal `max_height`.
    fn matches_oriented_face(
        &self,
        point: Vec3,
        normal: Vec3,
        min_alignment: f64,
        max_height: f64,
    ) -> bool;
    /// The plane moved along its normal by `d`.
    fn offset(&self, d: f64) -> Plane;
    /// The plane turned about its normal by `angle` (radians, from its x axis towards its y axis):
    /// the same origin and normal.
    fn turned(&self, angle: f64) -> Plane;
    /// Intersection of the ray `o + t·dir` with the plane (t may be negative).
    fn intersect_ray(&self, o: Vec3, dir: Vec3) -> Option<Vec3>;
}

impl PlaneGeom for Plane {
    fn new(origin: Vec3, x: Vec3, y: Vec3) -> Option<Plane> {
        crate::sketch::plane_new(origin, x, y)
    }
    fn from_normal(origin: Vec3, n: impl Into<Vec3>) -> Option<Plane> {
        let n = n.into().normalized()?;
        // Horizontal planes keep world X as sketch x; others use the horizontal direction Z × n.
        let cand = if n.dot(Vec3::Z).abs() > 0.9 {
            Vec3::X
        } else {
            Vec3::Z.cross(n)
        };
        let x = (cand - n * cand.dot(n)).normalized()?;
        Plane::new(origin, x, n.cross(x))
    }
    fn flipped(&self, about_y: bool) -> Plane {
        if about_y {
            Plane {
                x: -self.x,
                ..*self
            }
        } else {
            Plane {
                y: -self.y,
                ..*self
            }
        }
    }
    fn normal(&self) -> Vec3 {
        crate::sketch::plane_normal(self)
    }
    fn to_world(&self, p: Vec2) -> Vec3 {
        crate::sketch::plane_to_world(self, p)
    }
    fn dir_to_world(&self, d: Vec2) -> Vec3 {
        crate::sketch::plane_dir_to_world(self, d)
    }
    fn to_local(&self, p: Vec3) -> Vec2 {
        self.dir_to_local(p - self.origin)
    }
    fn dir_to_local(&self, d: Vec3) -> Vec2 {
        Vec2::new(d.dot(self.x), d.dot(self.y))
    }
    fn height(&self, p: Vec3) -> f64 {
        (p - self.origin).dot(self.normal())
    }
    fn matches_oriented_face(
        &self,
        point: Vec3,
        normal: Vec3,
        min_alignment: f64,
        max_height: f64,
    ) -> bool {
        normal.dot(self.normal()) > min_alignment && self.height(point).abs() <= max_height
    }
    fn offset(&self, d: f64) -> Plane {
        Plane {
            origin: self.origin + self.normal() * d,
            ..*self
        }
    }
    fn turned(&self, angle: f64) -> Plane {
        let (s, c) = crate::det::DetMath::det_sin_cos(angle);
        Plane {
            origin: self.origin,
            x: self.x * c + self.y * s,
            y: self.y * c - self.x * s,
        }
    }
    fn intersect_ray(&self, o: Vec3, dir: Vec3) -> Option<Vec3> {
        let n = self.normal();
        let den = dir.dot(n);
        if den.abs() < 1e-12 {
            return None;
        }
        let t = (self.origin - o).dot(n) / den;
        t.is_finite().then(|| o + dir * t)
    }
}

/// World points comparing a run across a sketch plane at a curve's tip and just in from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeRunProbes {
    /// The end of the curve.
    pub tip: Vec3,
    /// A point a short way along the curve from the tip.
    pub inset: Vec3,
    /// The end of the run from the tip.
    pub tip_end: Vec3,
    /// The end of the same run from the inset point.
    pub inset_end: Vec3,
    /// The first step away from the tip along the run.
    pub first_step: Vec3,
}

impl EdgeRunProbes {
    /// The two parallel runs of length `reach` along the unit direction `across`,
    /// and a first step of length `step` from the tip, all in `plane`.
    #[must_use]
    pub fn new(plane: &Plane, tip: Vec2, inset: Vec2, across: Vec2, reach: f64, step: f64) -> Self {
        Self {
            tip: plane.to_world(tip),
            inset: plane.to_world(inset),
            tip_end: plane.to_world(tip + across * reach),
            inset_end: plane.to_world(inset + across * reach),
            first_step: plane.to_world(tip + across * step),
        }
    }
}

/// A flat face's outline from its exact edges: its outward normal, the points of its outline
/// (corners, middles of straight edges), and its round edges as circles (the centre and a point
/// on the rim). A disc or a ring has no points, only circles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlatOutline {
    /// The face's outward normal.
    pub normal: Vec3,
    /// Its corners and the middles of its straight edges.
    pub points: Vec<Vec3>,
    /// Its round edges: each circle's centre and a point on its rim.
    pub circles: Vec<(Vec3, Vec3)>,
}

impl FlatOutline {
    /// The face's plane, through one of its outline's points or circle centres.
    pub fn plane(&self) -> Option<Plane> {
        Plane::from_normal(self.anchor()?, self.normal)
    }

    /// The box the outline covers in `plane`'s coordinates, seen along its normal: its points, and
    /// each circle as far as its radius reaches along the plane's two axes. Empty with no outline.
    pub fn shadow(&self, plane: &Plane) -> Aabb2 {
        let mut area = Aabb2::EMPTY;
        for p in &self.points {
            area.add(plane.to_local(*p));
        }
        for (centre, rim) in &self.circles {
            let (c, r) = (plane.to_local(*centre), rim.dist(*centre));
            area.add(Vec2::new(c.x - r, c.y - r));
            area.add(Vec2::new(c.x + r, c.y + r));
        }
        area
    }

    /// A point of the outline: its first point, else its first circle's centre.
    pub fn anchor(&self) -> Option<Vec3> {
        self.points
            .first()
            .copied()
            .or_else(|| self.circles.first().map(|c| c.0))
    }

    /// The outline moved by `by`.
    #[must_use]
    pub fn moved(&self, by: Vec3) -> FlatOutline {
        FlatOutline {
            normal: self.normal,
            points: self.points.iter().map(|p| *p + by).collect(),
            circles: self
                .circles
                .iter()
                .map(|(c, rim)| (*c + by, *rim + by))
                .collect(),
        }
    }

    /// The face made ready to be met flush: its plane and the box its outline covers in it.
    /// `None` with no outline or a degenerate normal.
    pub fn flush_target(&self) -> Option<FlushTarget> {
        let plane = self.plane()?;
        let shadow = self.shadow(&plane);
        (!shadow.is_empty()).then_some(FlushTarget { plane, shadow })
    }

    /// The centre of the box the outline covers in its own plane: a rectangle's centre, a disc's
    /// or a ring's centre. `None` with no outline or a degenerate normal.
    pub fn centre(&self) -> Option<Vec3> {
        let plane = self.plane()?;
        let area = self.shadow(&plane);
        (!area.is_empty())
            .then(|| plane.to_world(area.center()))
            .filter(|c| c.is_finite())
    }
}

/// A flat face made ready to be met flush (Assemble mode's face snap), worked out once: its plane
/// and the box its outline covers in it ([`FlatOutline::flush_target`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlushTarget {
    /// The face's plane, its normal the face's outward normal.
    pub plane: Plane,
    /// The box the face's outline covers in that plane.
    pub shadow: Aabb2,
}

/// How the flat face `moving`, moved on by `by`, comes flush on `target`, which it faces: its
/// signed height above the target's plane and the target's unit normal, so the move `-gap` along
/// that normal puts the two in one plane, facing.
///
/// `None` when the normals are not opposite to within `facing` (the largest `1 + cos` of the angle
/// between them still taken as facing), when the two outlines (round edges included) do not
/// overlap seen along the target's normal, or when `moving` is degenerate (no outline, a zero or
/// non-finite normal).
pub fn flush_gap(
    moving: &FlatOutline,
    by: Vec3,
    target: &FlushTarget,
    facing: f64,
) -> Option<(f64, Vec3)> {
    let n = target.plane.normal();
    if moving.normal.normalized()?.dot(n) > -1.0 + facing {
        return None;
    }
    let moved = moving.moved(by);
    if !moved.shadow(&target.plane).meets(&target.shadow) {
        return None;
    }
    let gap = target.plane.height(moved.anchor()?);
    gap.is_finite().then_some((gap, n))
}

/// The gap between a plane that runs on for ever (through `point`, facing the unit `normal`) and
/// a shape given as triangles (a segment is `[a, b, b]`, a point `[p, p, p]`): 0 where one of
/// them reaches both sides of the plane or has a corner on it, else the height of the nearest
/// corner. Pieces on opposite sides that never meet the plane are not a crossing. Returns the
/// distance, the point on the plane and the point on the shape (the two are one where a triangle
/// crosses). `None` for no triangles, a corner that isn't finite, or a point on the plane that
/// isn't (corners near the largest double).
pub fn gap_to_plane(
    point: Vec3,
    normal: Vec3,
    triangles: impl IntoIterator<Item = [Vec3; 3]>,
) -> Option<(f64, Vec3, Vec3)> {
    let mut nearest: Option<(f64, Vec3)> = None;
    let mut crossing: Option<Vec3> = None;
    for [a, b, c] in triangles {
        let [ha, hb, hc] = [a, b, c].map(|v| (v - point).dot(normal));
        for (v, h) in [(a, ha), (b, hb), (c, hc)] {
            if !h.is_finite() {
                return None;
            }
            if nearest.is_none_or(|(best, _)| h.abs() < best.abs()) {
                nearest = Some((h, v));
            }
        }
        let sides = [((a, ha), (b, hb)), ((b, hb), (c, hc)), ((c, hc), (a, ha))];
        for ((p, hp), (q, hq)) in sides {
            if crossing.is_none() && ((hp < 0.0 && hq > 0.0) || (hp > 0.0 && hq < 0.0)) {
                // Heights of opposite signs near the largest double can overflow their
                // difference; halved, it can't.
                let span = hp - hq;
                let t = if span.is_finite() {
                    hp / span
                } else {
                    (hp * 0.5) / (hp * 0.5 - hq * 0.5)
                };
                crossing = Some(p + (q - p) * t);
            }
        }
    }
    let (h, v) = nearest?;
    if let Some(x) = crossing {
        return x.is_finite().then_some((0.0, x, x));
    }
    let on_plane = v - normal * h;
    on_plane.is_finite().then_some((h.abs(), on_plane, v))
}

/// How deep the two faces of a flat slab lie along the normal of `plane`, each plane a point on it
/// and its unit normal: first the slab's own plane, then the face `thickness` on along its normal.
/// `None` where the slab leans from the plane by more than 1e-9 (the sine of the angle).
#[must_use]
pub fn slab_depths(plane: (Vec3, Vec3), slab: (Vec3, Vec3), thickness: f64) -> Option<[f64; 2]> {
    let (at, normal) = plane;
    let (on, along) = slab;
    if normal.cross(along).len() > 1e-9 {
        return None;
    }
    let near = (on - at).dot(normal);
    Some([near, near + thickness * along.dot(normal)])
}

/// Whether a flat shape on its way from the hull of `from` to the hull of `to` may pass through
/// `plane`, or come to lie on it along a line or an area. `false` only where every point of both
/// is on one side, within `tol`, and the points of `to` on the plane are all one place: the
/// hull of the whole way is then on that side too, and the shape touches the plane at a corner
/// at most where it ends. `true` where either is empty or a height is not finite.
#[must_use]
pub fn swept_through(plane: &Plane, from: &[Vec3], to: &[Vec3], tol: f64) -> bool {
    if from.is_empty() || to.is_empty() {
        return true;
    }
    let on_side = |sign: f64| {
        from.iter()
            .chain(to)
            .all(|&p| plane.height(p).is_finite() && plane.height(p) * sign >= -tol)
    };
    if !on_side(1.0) && !on_side(-1.0) {
        return true;
    }
    let mut touching = to.iter().filter(|&&p| plane.height(p).abs() <= tol);
    let Some(&first) = touching.next() else {
        return false;
    };
    touching.any(|&p| (p - first).len() > tol)
}

/// Whether two cutting planes, each a point on it and its unit normal, are one cut as stored: the
/// points within 1e-9 of each other, relative to how far from the origin they lie, and the
/// normals within 1e-9. Planes copied from one another, or read back from a saved number, are;
/// the same plane through another of its points is not.
#[must_use]
pub fn same_cut(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
    let tol = 1e-9 * (1.0 + a.0.len().max(b.0.len()));
    (a.0 - b.0).len() <= tol && (a.1 - b.1).len() <= 1e-9
}

/// The point of a shape given as points (its corners, or samples along it) farthest from a plane
/// that runs on for ever (through `point`, facing the unit `normal`), on either side. Returns the
/// distance, the point on the plane and the point on the shape. `None` for no points or one that
/// isn't finite, a distance past the largest double, or a point on the plane past it (a finite
/// distance from a point near the largest double can still put its foot there). A point whose
/// coordinates differ from the plane's point by more than the largest double still gives its
/// distance where that is a double ([`height_above`]).
pub fn farthest_from_plane(
    point: Vec3,
    normal: Vec3,
    points: impl IntoIterator<Item = Vec3>,
) -> Option<(f64, Vec3, Vec3)> {
    let mut farthest: Option<(f64, Vec3)> = None;
    for v in points {
        let h = height_above(point, normal, v);
        if !h.is_finite() {
            return None;
        }
        if farthest.is_none_or(|(best, _)| h.abs() > best.abs()) {
            farthest = Some((h, v));
        }
    }
    let (h, v) = farthest?;
    let on_plane = v - normal * h;
    on_plane.is_finite().then_some((h.abs(), on_plane, v))
}

/// The height of `v` above the plane through `point` facing the unit `normal`, `(v - point) .
/// normal`, worked on quarters: each `v / 4 - point / 4` is at most half the largest double `M`
/// for any two finite points (where `v - point` can pass `M`), and with a unit normal
/// (`|n_x| + |n_y| + |n_z| <= sqrt 3`) every partial sum of the products is at most
/// `sqrt 3 / 2 M < M`, so nothing overflows before the last product by 4. Quartering and the
/// product by 4 are exact, so the height is the plain one's bit for bit wherever that is finite
/// and nothing in it is subnormal. Not finite only for a height past `M`, or a point that is not
/// finite.
fn height_above(point: Vec3, normal: Vec3, v: Vec3) -> f64 {
    let quarter = |a: f64, b: f64| a * 0.25 - b * 0.25;
    let h = quarter(v.x, point.x) * normal.x
        + quarter(v.y, point.y) * normal.y
        + quarter(v.z, point.z) * normal.z;
    h * 4.0
}

/// [`farthest_from_plane`] of a surface inside the box `min`..`max` that reaches from level `low`
/// to level `high` along `normal`, searched on the surface itself (`closest`, as in
/// [`lowest_point`]). `None` where the search finds no point at the farther level.
pub fn farthest_from_plane_in_box(
    point: Vec3,
    normal: Vec3,
    bounds: (Vec3, Vec3),
    (low, high): (f64, f64),
    closest: impl Fn(Vec3) -> Option<Vec3>,
) -> Option<(f64, Vec3, Vec3)> {
    let far = if high.abs() >= low.abs() { high } else { low };
    // The farthest point is the one nearest a plane through that level, facing back.
    let toward = if far < 0.0 { normal } else { -normal };
    let x = lowest_point_in_box(point + normal * far, toward, bounds, 0.0, closest)?;
    farthest_from_plane(point, normal, [x])
}

/// The gap to a plane of a connected shape that reaches from level `low` to level `high` along
/// the plane's normal, and the side it stands on (1 above, -1 below). `(0, 0)` where the reach
/// spans the plane.
pub fn gap_of_levels(low: f64, high: f64) -> (f64, f64) {
    if low > 0.0 {
        (low, 1.0)
    } else if high < 0.0 {
        (-high, -1.0)
    } else {
        (0.0, 0.0)
    }
}

/// The point of a surface nearest a plane, where the surface is known to come down to `level`
/// above it (`normal` faces the surface's side). `closest` gives the surface's nearest point to
/// a point in space: asked from far behind the plane, under the best point so far, it steps down
/// to the surface's lowest point. Starts at `start`, a point of the surface, and returns the
/// lowest point reached.
pub fn lowest_point(
    point: Vec3,
    normal: Vec3,
    start: Vec3,
    level: f64,
    closest: impl Fn(Vec3) -> Option<Vec3>,
) -> Vec3 {
    let height = |v: Vec3| (v - point).dot(normal);
    let mut x = start;
    for _ in 0..32 {
        if height(x) - level <= 1e-9 {
            break;
        }
        match closest(x - normal * (height(x) + BEHIND)) {
            Some(next) if height(next) < height(x) => x = next,
            _ => break,
        }
    }
    x
}

/// Far enough behind a plane (mm) that the step across a surface is small beside the step down.
const BEHIND: f64 = 1e4;

/// Points to search a surface from: the middle and the corners of the box `min`..`max` round it.
fn seeds(min: Vec3, max: Vec3) -> [Vec3; 9] {
    let corner = |x: Vec3, y: Vec3, z: Vec3| Vec3::new(x.x, y.y, z.z);
    [
        (min + max) * 0.5,
        min,
        max,
        corner(max, min, min),
        corner(min, max, min),
        corner(min, min, max),
        corner(max, max, min),
        corner(max, min, max),
        corner(min, max, max),
    ]
}

/// [`lowest_point`] of a surface inside the box `min`..`max`, started from below the box's middle
/// and then its corners until one search comes down to `level`. `None` where none does.
pub fn lowest_point_in_box(
    point: Vec3,
    normal: Vec3,
    (min, max): (Vec3, Vec3),
    level: f64,
    closest: impl Fn(Vec3) -> Option<Vec3>,
) -> Option<Vec3> {
    let height = |v: Vec3| (v - point).dot(normal);
    seeds(min, max).into_iter().find_map(|seed| {
        let start = closest(seed - normal * (height(seed) + BEHIND))?;
        let x = lowest_point(point, normal, start, level, &closest);
        ((height(x) - level).abs() <= 1e-6).then_some(x)
    })
}

/// [`point_on_both`] for a surface inside the box `min`..`max`, started under the box's middle and
/// then its corners until one search meets. `None` where none does.
pub fn point_on_both_in_box(
    point: Vec3,
    normal: Vec3,
    (min, max): (Vec3, Vec3),
    closest: impl Fn(Vec3) -> Option<Vec3>,
) -> Option<Vec3> {
    let height = |v: Vec3| (v - point).dot(normal);
    seeds(min, max)
        .into_iter()
        .find_map(|seed| point_on_both(point, normal, seed - normal * height(seed), &closest))
}

/// A point of a surface that lies on a plane, near `start`: the surface's nearest point
/// (`closest`) and the plane's are taken in turn until they are one. `None` where they don't
/// come together.
pub fn point_on_both(
    point: Vec3,
    normal: Vec3,
    start: Vec3,
    closest: impl Fn(Vec3) -> Option<Vec3>,
) -> Option<Vec3> {
    let height = |v: Vec3| (v - point).dot(normal);
    let mut from = start;
    for _ in 0..32 {
        let on_surface = closest(from)?;
        let h = height(on_surface);
        if h.abs() <= 1e-7 {
            return Some(on_surface);
        }
        from = on_surface - normal * h;
    }
    None
}

/// How a flat face is carried onto a target plane (Replace Face with a plane target).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FaceOntoPlane {
    /// The target is parallel to the face: move the face this far along its normal.
    Offset(f64),
    /// The target is at an angle: turn the face by `angle` radians about `axis` through
    /// `origin` (right-handed), then move it by `translate`.
    Turn {
        /// A point on the turn's axis: the point of the face that was given.
        origin: Vec3,
        /// The turn's unit axis.
        axis: Vec3,
        /// The turn, in radians, under a quarter turn.
        angle: f64,
        /// The move after the turn, along the face's new normal.
        translate: Vec3,
    },
}

/// The motion that puts the flat face through `at`, with unit normal `normal`, onto `target`.
///
/// A target within 1e-9 of parallel (either way round) gives [`FaceOntoPlane::Offset`], with
/// the arithmetic Replace Face has always used for it. Any other target gives
/// [`FaceOntoPlane::Turn`]: the face turns about `at` by the smaller angle that makes it
/// parallel to the target, so it keeps facing out of its body, then moves along its new normal
/// onto the target. `None` for a zero normal.
pub fn face_onto_plane(at: Vec3, normal: Vec3, target: &Plane) -> Option<FaceOntoPlane> {
    let tn = target.normal();
    if normal.dot(tn).abs() >= 1.0 - 1e-9 {
        return Some(FaceOntoPlane::Offset((target.origin - at).dot(normal)));
    }
    let n = normal.normalized()?;
    let along = n.dot(tn);
    // The target's side that the face already faces: a turn under a quarter turn.
    let to = if along < 0.0 { -tn } else { tn };
    let across = n.cross(to);
    let axis = across.normalized()?;
    let angle = crate::det::atan2(across.length(), n.dot(to));
    Some(FaceOntoPlane::Turn {
        origin: at,
        axis,
        angle,
        translate: to * (target.origin - at).dot(to),
    })
}

/// Where the line through `origin` along the unit `direction` meets a plane,
/// measured along the line. Negative distances are behind the origin.
fn cut_station(plane: &Plane, origin: Vec3, direction: Vec3) -> Option<f64> {
    let point = plane.intersect_ray(origin, direction)?;
    Some(crate::affine::distance_along(
        origin.into(),
        direction.into(),
        point.into(),
    ))
}

/// Two rectangular masks in the local xy plane of a slab from z = 0 to
/// `depth` in `frame`, and the width between the masks. Intersect a footprint
/// with each mask to keep just the columns that lie wholly on that side of
/// `plane`, positive side first. The signed height is affine along a column,
/// so the intercepts on the two skins give the exact limits.
///
/// `extent` supplies the footprint's minimum and maximum along a local unit
/// direction. Returns None for a plane parallel to the slab, missing extents
/// or a cut leaving no full depth on either side.
#[must_use]
pub fn slab_clip_masks(
    frame: &Rigid3,
    depth: f64,
    plane: &Plane,
    extent: impl Fn(Vec2) -> Option<(f64, f64)>,
) -> Option<([Region2; 2], f64)> {
    let local = frame.inverse().vector(plane.normal());
    let u = crate::sketch::line_direction(Vec2::ZERO, Vec2::new(local.x, local.y))?;
    let (left, right) = extent(u)?;
    let (bottom, top) = extent(u.perp())?;
    let direction = frame.vector(u.extend(0.0));
    let intercept = |z| cut_station(plane, frame.point(Vec3::new(0.0, 0.0, z)), direction);
    let (a, b) = (intercept(0.0)?, intercept(depth)?);
    if !(left < a.min(b) && a.max(b) < right) {
        return None;
    }
    // Place the other three sides strictly beyond the footprint's bounds.
    let axes = Rigid2::along_unit(u, Vec2::ZERO);
    let point = |x, y| axes.point(Vec2::new(x, y));
    let strip = |lo, hi| Region2 {
        outer: Loop2::polygon(&[
            point(lo, bottom - 1.0),
            point(hi, bottom - 1.0),
            point(hi, top + 1.0),
            point(lo, top + 1.0),
        ]),
        holes: Vec::new(),
    };
    Some((
        [strip(a.max(b), right + 1.0), strip(left - 1.0, a.min(b))],
        (a - b).abs(),
    ))
}

/// A plane perpendicular to a directed segment cuts it into two lengths.
#[derive(Clone, Copy, Debug)]
pub struct TransverseCut {
    /// Distance from the segment's start to the plane.
    pub before: f64,
    /// Distance from the plane to the segment's end.
    pub after: f64,
    /// Whether the plane's positive side contains the start.
    pub start_positive: bool,
}

impl TransverseCut {
    /// Split an interval measured along the segment, measuring the second
    /// part from the cut. None if the plane does not cross its interior.
    #[must_use]
    pub fn split_span(self, (lo, hi): (f64, f64)) -> Option<[(f64, f64); 2]> {
        (lo < self.before && self.before < hi)
            .then_some([(lo, self.before), (0.0, hi - self.before)])
    }

    /// The cut point in another chart of the same segment, starting at
    /// `origin` along unit `direction`.
    #[must_use]
    pub fn point_on(self, origin: Vec2, direction: Vec2) -> Vec2 {
        Rigid2::along_unit(direction, origin).point(Vec2::new(self.before, 0.0))
    }
}

/// Cut a segment drawn in the local xy plane of `frame`, from `origin` along
/// unit `direction`. None unless `plane` is perpendicular to the segment and
/// crosses its interior. Parallel offsets of the segment have the same cut.
#[must_use]
pub fn transverse_cut(
    frame: &Rigid3,
    origin: Vec2,
    direction: Vec2,
    length: f64,
    plane: &Plane,
) -> Option<TransverseCut> {
    let axis = frame.vector(direction.extend(0.0));
    // For unit directions this distance is the sine of the angular error.
    if crate::vec_geom::line_point_distance(Vec3::ZERO, axis, plane.normal()) > 1e-12 {
        return None;
    }
    let start = frame.point(origin.extend(0.0));
    let before = cut_station(plane, start, axis)?;
    (0.0 < before && before < length).then_some(TransverseCut {
        before,
        after: length - before,
        start_positive: plane.height(start) >= 0.0,
    })
}

#[cfg(test)]
#[path = "plane_geom__plane_cut_tests.rs"]
mod plane_cut_tests;

#[cfg(test)]
#[path = "plane_geom__face_onto_plane_tests.rs"]
mod face_onto_plane_tests;

#[cfg(test)]
#[path = "plane_geom__flush_tests.rs"]
mod flush_tests;

#[cfg(test)]
#[path = "plane_geom__outline_tests.rs"]
mod outline_tests;

#[cfg(test)]
#[path = "plane_geom__turned_tests.rs"]
mod turned_tests;

#[cfg(test)]
#[path = "plane_geom__gap_to_plane_tests.rs"]
mod gap_to_plane_tests;

#[cfg(test)]
#[path = "plane_geom__dir_to_local_tests.rs"]
mod dir_to_local_tests;

#[cfg(test)]
#[path = "plane_geom__same_cut_tests.rs"]
mod same_cut_tests;

/// Whether two unit normals point in the same direction within a cosine deficit.
pub fn normals_aligned(a: Vec3, b: Vec3, cosine_deficit: f64) -> bool {
    a.dot(b) >= 1.0 - cosine_deficit
}

#[cfg(test)]
#[path = "plane_geom__normal_alignment_tests.rs"]
mod normal_alignment_tests;

#[cfg(test)]
#[path = "plane_geom_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "plane_geom__swept_through_tests.rs"]
mod swept_through_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
