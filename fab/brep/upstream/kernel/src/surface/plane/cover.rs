//! How far a bounded plane reaches over a box: whether its section with a face in the box is
//! the infinite plane's (every corner's foot on the plane inside its parameter rectangle).
//!
//! Not upstream: SolidCraft's composition (`plane_covers`), moved into the kernel so the
//! modelling layer computes no geometry (docs/layers.md §1). A query with a certified value
//! (owner rule 13564): it returns the margin and its enclosure, and the caller compares it
//! with its tolerance. Unlike SolidCraft's, it runs on the plane's own placement and scales,
//! not on three evaluated points and a 2x2 solve.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::geom::extent3d::Extent3d;
use crate::geom::vector3d::{Point3, Vec3};
use crate::nurbs::math::gamma;
use crate::surface::plane::Plane;
use crate::surface::side::Bracket;

impl Plane {
    /// The least margin, in model units along the plane, by which the feet on the plane of
    /// the eight corners of `bx` lie inside the plane's parameter rectangle (its STEP domain):
    /// for each corner `q` and each side of the rectangle, `X.(q - O) - u0 su`,
    /// `u1 su - X.(q - O)`, and the same in `v`, the plane being `O + u su X + v sv Y` with
    /// unit, square `X`, `Y`. Negative where a foot lies outside. The plane reaches over the
    /// box within `tol` when the margin is at least `-tol`.
    ///
    /// The enclosure is the margin's rounding and the axes' defect:
    /// - each term is the difference of a three-term dot product of a rounded difference and
    ///   a rounded product, at most 7 rounded operations, so it is within `gamma_8` of the sum
    ///   of its terms' magnitudes (`|X|.(|q| + |O|) + |u0 su|`);
    /// - the stored axes are unit and square only to rounding: with `e` the largest of
    ///   `|X.X - 1|`, `|Y.Y - 1|`, `|X.Y|` (plus their own rounding), the foot's coordinates
    ///   `G^-1 (X.r, Y.r)` (`G` the axes' Gram matrix) differ from `(X.r, Y.r)` by at most
    ///   `2e / (1 - 2e)` of their largest, and a parameter's length along `X` from the model
    ///   length by `e` of it: `3e / (1 - 2e)` of the terms' largest magnitude is added. Axes
    ///   with `e >= 1/4` bound nothing (an infinite enclosure).
    #[must_use]
    pub fn box_margin(&self, bx: &Extent3d) -> Bracket {
        let (o, x, y) = (
            self.position().origin(),
            self.position().x_axis(),
            self.position().y_axis(),
        );
        let s = self.uv_scale();
        let d = self.step_uv_domain();
        let (lo, hi) = (d.min(), d.max());
        let (m, mm) = (bx.min(), bx.max());
        let abs = |v: Vec3| Vec3::new(v.x.abs(), v.y.abs(), v.z.abs());
        let defect = (x.dot(x) - 1.0)
            .abs()
            .max((y.dot(y) - 1.0).abs())
            .max(x.dot(y).abs())
            + gamma(4) * (abs(x).dot(abs(x)) + abs(y).dot(abs(y)));
        let skew = if defect < 0.25 {
            3.0 * defect / (1.0 - 2.0 * defect) * (1.0 + gamma(4))
        } else {
            f64::INFINITY
        };
        let (mut margin, mut bound) = (f64::INFINITY, 0.0_f64);
        for c in 0..8 {
            let q = Point3::new(
                if c & 1 == 0 { m.x } else { mm.x },
                if c & 2 == 0 { m.y } else { mm.y },
                if c & 4 == 0 { m.z } else { mm.z },
            );
            let r = q - o;
            let size = abs(q) + abs(o);
            for (axis, scale, a, b) in [(x, s.x, lo.x, hi.x), (y, s.y, lo.y, hi.y)] {
                let e = axis.dot(r);
                let mag = abs(axis).dot(size);
                for (term, end) in [(e - a * scale, a * scale), (b * scale - e, b * scale)] {
                    if term < margin {
                        margin = term;
                    }
                    bound = bound.max(gamma(8) * (mag + end.abs()) + skew * (mag + end.abs()));
                }
            }
        }
        Bracket::about(margin, bound)
    }
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
