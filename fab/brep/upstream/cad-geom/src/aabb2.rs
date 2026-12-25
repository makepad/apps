//! A box in the plane, the 2D [`crate::Aabb3`].

use serde::{Deserialize, Serialize};

use crate::prelude::*;
use cad_values::Vec2;

/// Axis-aligned box in the plane; [`Aabb2::EMPTY`] (low +∞, high −∞) holds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aabb2 {
    /// The least corner.
    pub min: Vec2,
    /// The greatest corner.
    pub max: Vec2,
}

impl Default for Aabb2 {
    fn default() -> Self {
        Aabb2::EMPTY
    }
}

impl Aabb2 {
    /// The box that holds nothing.
    pub const EMPTY: Aabb2 = Aabb2 {
        min: Vec2::new(f64::INFINITY, f64::INFINITY),
        max: Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    };
    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        !(self.min.x <= self.max.x && self.min.y <= self.max.y)
    }
    /// Grow to hold `p`; a point that is not finite is skipped.
    pub fn add(&mut self, p: Vec2) {
        if p.is_finite() {
            self.min = Vec2::new(self.min.x.min(p.x), self.min.y.min(p.y));
            self.max = Vec2::new(self.max.x.max(p.x), self.max.y.max(p.y));
        }
    }
    /// The box that holds both.
    #[must_use]
    pub fn union(&self, o: &Aabb2) -> Aabb2 {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Aabb2 {
            min: Vec2::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: Vec2::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
    /// Its middle; the origin for an empty box.
    pub fn center(&self) -> Vec2 {
        if self.is_empty() {
            Vec2::ZERO
        } else {
            (self.min + self.max) * 0.5
        }
    }
    /// Its sides, nothing for an empty box.
    pub fn size(&self) -> Vec2 {
        if self.is_empty() {
            Vec2::ZERO
        } else {
            self.max - self.min
        }
    }
    /// The length of its diagonal.
    pub fn diagonal(&self) -> f64 {
        self.size().len()
    }
    /// The box grown by `by` on every side; an empty box stays empty.
    #[must_use]
    pub fn inflated(&self, by: f64) -> Aabb2 {
        if self.is_empty() {
            return *self;
        }
        let d = Vec2::new(by, by);
        Aabb2 {
            min: self.min - d,
            max: self.max + d,
        }
    }
    /// Whether `p` lies in the box, its sides included (never in an empty box, never for NaN).
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.x <= self.max.x && p.y <= self.max.y
    }
    /// The box both hold: empty when they do not meet.
    #[must_use]
    pub fn intersection(&self, o: &Aabb2) -> Aabb2 {
        Aabb2 {
            min: Vec2::new(self.min.x.max(o.min.x), self.min.y.max(o.min.y)),
            max: Vec2::new(self.max.x.min(o.max.x), self.max.y.min(o.max.y)),
        }
    }
    /// Whether the two boxes share a point (never when either is empty).
    pub fn meets(&self, o: &Aabb2) -> bool {
        self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
    }
    /// Whether the two boxes share some area, not only an edge or a corner (never when either is
    /// empty).
    pub fn overlaps(&self, o: &Aabb2) -> bool {
        self.min.x < o.max.x && o.min.x < self.max.x && self.min.y < o.max.y && o.min.y < self.max.y
    }
    /// How far `p` is from the box: 0 on or in it; +∞ for an empty box or a point that is not
    /// finite.
    pub fn distance_to(&self, p: Vec2) -> f64 {
        if self.is_empty() || !p.is_finite() {
            return f64::INFINITY;
        }
        let dx = (self.min.x - p.x).max(p.x - self.max.x).max(0.0);
        let dy = (self.min.y - p.y).max(p.y - self.max.y).max(0.0);
        Vec2::new(dx, dy).len()
    }

    /// The square of [`Aabb2::distance_to`], without its root.
    pub fn distance2_to(&self, p: Vec2) -> f64 {
        if self.is_empty() || !p.is_finite() {
            return f64::INFINITY;
        }
        let dx = (self.min.x - p.x).max(p.x - self.max.x).max(0.0);
        let dy = (self.min.y - p.y).max(p.y - self.max.y).max(0.0);
        dx * dx + dy * dy
    }

    /// The box of `size` centred on `centre`, shrunk evenly (never grown) until it fits inside
    /// `limit`, as a picture is placed on a sheet. `None` unless `centre` is finite and `size`,
    /// `limit` and the box are finite and above zero on both axes.
    pub fn centred_within(centre: Vec2, size: Vec2, limit: Vec2) -> Option<Aabb2> {
        let positive = |v: Vec2| v.is_finite() && v.x > 0.0 && v.y > 0.0;
        if !centre.is_finite() || !positive(size) || !positive(limit) {
            return None;
        }
        let fit = (limit.x / size.x).min(limit.y / size.y).min(1.0);
        let half = size * (fit * 0.5);
        positive(half).then(|| Aabb2 {
            min: centre - half,
            max: centre + half,
        })
    }
    /// Where `p` sits in the box: (0, 0) at `min`, (1, 1) at `max`, each side taken as at least
    /// 1e-9 long so a flat box still divides.
    pub fn relative(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            (p.x - self.min.x) / (self.max.x - self.min.x).max(1e-9),
            (p.y - self.min.y) / (self.max.y - self.min.y).max(1e-9),
        )
    }
}

/// The box around the finite points (non-finite ones are skipped, as [`Aabb2::add`] does).
impl FromIterator<Vec2> for Aabb2 {
    fn from_iter<I: IntoIterator<Item = Vec2>>(points: I) -> Aabb2 {
        let mut b = Aabb2::EMPTY;
        b.extend(points);
        b
    }
}

impl Extend<Vec2> for Aabb2 {
    fn extend<I: IntoIterator<Item = Vec2>>(&mut self, points: I) {
        for p in points {
            self.add(p);
        }
    }
}

#[cfg(test)]
#[path = "aabb2_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
