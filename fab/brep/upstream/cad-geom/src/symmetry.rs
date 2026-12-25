//! The symmetries a shape can have: a mirror about a plane, and equal turns about an axis.
use std::f64::consts::TAU;

use cad_values::Vec3;

use crate::det;
use crate::path::rotate_about;
use crate::vec_geom::Vec3Geom;

/// Largest number of sectors of a [`CircularAxis`].
pub const MAX_SECTORS: usize = 64;

/// The plane of the points `p` with `normal · p = offset`, `normal` of unit length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorPlane {
    normal: Vec3,
    offset: f64,
}

impl MirrorPlane {
    /// The plane with the given normal, made unit here, `offset` along it from the origin. `None`
    /// for a normal of no length, as [`Vec3Geom::normalized`] measures it (not finite, or not above
    /// [`crate::vec_geom::EPS`]), or an offset that is not finite.
    #[must_use]
    pub fn new(normal: Vec3, offset: f64) -> Option<Self> {
        let normal = normal.normalized()?;
        offset.is_finite().then_some(Self { normal, offset })
    }
    /// The plane through `point` with the given normal, made unit as in [`Self::new`].
    #[must_use]
    pub fn through(point: Vec3, normal: Vec3) -> Option<Self> {
        let normal = normal.normalized()?;
        Self::new(normal, normal.dot(point))
    }
    /// The unit normal.
    #[must_use]
    pub fn normal(&self) -> Vec3 {
        self.normal
    }
    /// How far the plane lies from the origin along its normal.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.offset
    }
    /// The signed distance of `p` from the plane, positive on the normal's side.
    #[must_use]
    pub fn height(&self, p: Vec3) -> f64 {
        self.normal.dot(p) - self.offset
    }
    /// The mirror image of a point.
    #[must_use]
    pub fn reflect(&self, p: Vec3) -> Vec3 {
        p - self.normal * (2.0 * self.height(p))
    }
    /// The mirror image of a direction or displacement.
    #[must_use]
    pub fn reflect_vector(&self, v: Vec3) -> Vec3 {
        v - self.normal * (2.0 * self.normal.dot(v))
    }
    /// The foot of a point on the plane.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Vec3 {
        p - self.normal * self.height(p)
    }
    /// The part of a displacement along the plane. `None` when nothing is left of it, or it is not
    /// finite.
    #[must_use]
    pub fn along(&self, v: Vec3) -> Option<Vec3> {
        nonzero(v - self.normal * self.normal.dot(v))
    }
    /// The plane carried by a linear `map` of the coordinates; its normal keeps to the side its own
    /// image points to. `None` when the map flattens it: the images of two unit directions along
    /// the plane then span no normal that [`Self::new`] takes.
    #[must_use]
    pub fn mapped(&self, map: impl Fn(Vec3) -> Vec3) -> Option<Self> {
        let along = self.normal.any_perp();
        let normal = map(along).cross(map(self.normal.cross(along)));
        let side = normal.dot(map(self.normal));
        Self::through(
            map(self.normal * self.offset),
            if side < 0.0 { -normal } else { normal },
        )
    }
}

fn nonzero(v: Vec3) -> Option<Vec3> {
    (v.is_finite() && v.len() >= 1e-9).then_some(v)
}

/// An axis divided into `sectors` equal turns, right-handed about its direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircularAxis {
    point: Vec3,
    direction: Vec3,
    sectors: usize,
}

impl CircularAxis {
    /// The axis through `point` along `direction`, made unit here, with 2 to [`MAX_SECTORS`]
    /// sectors. It keeps its point nearest the origin, so one axis has one description. `None` for
    /// another count, a direction of no length, as [`Vec3Geom::normalized`] measures it (not finite,
    /// or not above [`crate::vec_geom::EPS`]), or a point that is not finite.
    #[must_use]
    pub fn new(point: Vec3, direction: Vec3, sectors: usize) -> Option<Self> {
        let direction = direction.normalized()?;
        let point = point - direction * direction.dot(point);
        ((2..=MAX_SECTORS).contains(&sectors) && point.is_finite()).then_some(Self {
            point,
            direction,
            sectors,
        })
    }
    /// The parallel axis through `point`, with as many sectors.
    #[must_use]
    pub fn at(&self, point: Vec3) -> Self {
        Self {
            point: point - self.direction * self.direction.dot(point),
            ..*self
        }
    }
    /// The axis point nearest the origin.
    #[must_use]
    pub fn point(&self) -> Vec3 {
        self.point
    }
    /// The unit direction.
    #[must_use]
    pub fn direction(&self) -> Vec3 {
        self.direction
    }
    /// The number of sectors.
    #[must_use]
    pub fn sectors(&self) -> usize {
        self.sectors
    }
    /// The angle of `p` about the axis, from a direction that is the same for every point.
    #[must_use]
    pub fn angle(&self, p: Vec3) -> f64 {
        let (x, r) = (self.direction.any_perp(), p - self.point);
        det::atan2(r.dot(self.direction.cross(x)), r.dot(x))
    }
    /// `p` turned by `steps` sectors about the line through `about` along the direction.
    fn turned(&self, about: Vec3, p: Vec3, steps: usize) -> Vec3 {
        let angle = TAU * steps as f64 / self.sectors as f64;
        rotate_about(p, about, self.direction, angle)
    }
    /// The foot of a point on the axis.
    fn project(&self, p: Vec3) -> Vec3 {
        self.point + self.direction * self.direction.dot(p - self.point)
    }
}

/// A symmetry as the map that carries each part of a shape onto the next: `order` steps of it bring
/// everything back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SymmetryMap {
    /// The mirror about a plane, of order 2. It reverses the sense of turning.
    Mirror(MirrorPlane),
    /// The turn by one sector about an axis, of order `sectors`.
    Circular(CircularAxis),
}

impl SymmetryMap {
    /// How many steps bring everything back.
    #[must_use]
    pub fn order(&self) -> usize {
        match self {
            Self::Mirror(_) => 2,
            Self::Circular(axis) => axis.sectors,
        }
    }
    /// A point after `steps` steps; `order` steps return `p` itself.
    #[must_use]
    pub fn point(&self, p: Vec3, steps: usize) -> Vec3 {
        match (self, steps % self.order()) {
            (_, 0) => p,
            (Self::Mirror(plane), _) => plane.reflect(p),
            (Self::Circular(axis), k) => axis.turned(axis.point, p, k),
        }
    }
    /// A direction or displacement after `steps` steps.
    #[must_use]
    pub fn vector(&self, v: Vec3, steps: usize) -> Vec3 {
        match (self, steps % self.order()) {
            (_, 0) => v,
            (Self::Mirror(plane), _) => plane.reflect_vector(v),
            (Self::Circular(axis), k) => axis.turned(Vec3::ZERO, v, k),
        }
    }
    /// The point nearest `p` that the symmetry leaves where it is: its foot on the plane or the axis.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Vec3 {
        match self {
            Self::Mirror(plane) => plane.project(p),
            Self::Circular(axis) => axis.project(p),
        }
    }
    /// The part of a displacement the symmetry leaves as it is: along the plane or the axis. `None`
    /// when nothing is left of it, or it is not finite.
    #[must_use]
    pub fn along(&self, v: Vec3) -> Option<Vec3> {
        match self {
            Self::Mirror(plane) => plane.along(v),
            Self::Circular(axis) => nonzero(axis.direction * axis.direction.dot(v)),
        }
    }
    /// The distance of `p` from the plane or the axis.
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f64 {
        match self {
            Self::Mirror(plane) => plane.height(p).abs(),
            Self::Circular(axis) => p.dist(axis.project(p)),
        }
    }
    /// The mean of copies of one point, each given with the steps that lead to it. `None` without
    /// copies.
    #[must_use]
    pub fn mean(&self, copies: impl IntoIterator<Item = (usize, Vec3)>) -> Option<Vec3> {
        let (mut sum, mut count) = (Vec3::ZERO, 0_usize);
        for (steps, p) in copies {
            sum += self.point(p, self.order() - steps % self.order());
            count += 1;
        }
        (count > 0).then(|| sum / count as f64)
    }
    /// The plane or the axis carried by a linear `map` of the coordinates. `None` when the map
    /// flattens it: a plane as in [`MirrorPlane::mapped`], an axis when the image of its direction
    /// is none that [`CircularAxis::new`] takes.
    #[must_use]
    pub fn mapped(&self, map: impl Fn(Vec3) -> Vec3) -> Option<Self> {
        match self {
            Self::Mirror(plane) => plane.mapped(map).map(Self::Mirror),
            Self::Circular(axis) => {
                CircularAxis::new(map(axis.point), map(axis.direction), axis.sectors)
                    .map(Self::Circular)
            }
        }
    }
}

#[cfg(test)]
#[path = "symmetry_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
