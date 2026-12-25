//! Rigid motions of the flat, applied exactly to every kind of profile segment, loop, region and
//! pcurve.
//!
//! A [`Rigid2`] is a turn about the origin then a shift. It never reflects: a laid-out face keeps
//! its handedness, and an arc keeps its sense. Every kind of segment maps to its own kind (a line
//! to a line, an arc to an arc of the same radius and sweep, a Bézier or conic to one with its
//! control points moved), so the image is exact rather than sampled. A pcurve moves by its
//! control points: the motion is affine, so it moves a rational pcurve's weighted controls.
//!
//! Upstream: none (not in SMLib). A plane rigid motion, the isometry of the plane.
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`Rigid2`]           | (none)   |
//! | [`Rigid2::IDENTITY`] | (none)   |
//! | [`Rigid2::turn`]     | (none)   |
//! | [`Rigid2::shifted`]  | (none)   |
//! | [`Rigid2::cos`]      | (none)   |
//! | [`Rigid2::sin`]      | (none)   |
//! | [`Rigid2::shift`]    | (none)   |
//! | [`Rigid2::onto`]     | (none)   |
//! | [`Rigid2::angle`]    | (none)   |
//! | [`Rigid2::vector`]   | (none)   |
//! | [`Rigid2::point`]    | (none)   |
//! | [`Rigid2::then`]     | (none)   |
//! | [`Rigid2::inverse`]  | (none)   |
//! | [`Rigid2::seg`]      | (none)   |
//! | [`Rigid2::loop2`]    | (none)   |
//! | [`Rigid2::region`]   | (none)   |
//! | [`Rigid2::curve2`]   | (none)   |
//! | [`Uncertainty`]      | (none)   |
//! | [`Uncertainty::at`]  | (none)   |
//! | [`Uncertainty::laid`] | (none)  |
//!
//! Deviations: no upstream counterpart. No recursion.

use crate::develop::DevelopFailure;
use crate::eval::Curve2;
use crate::math::{det, Point2, Vec2};
use crate::nurbs::math::gamma;
use crate::prism::profile::{Loop2, Region2, Seg2};
use crate::SolidError;

/// A rigid motion of the flat: a turn about the origin (its cosine and sine), then a shift.
///
/// Its parts are private, so no value scales or reflects: it is made only by its constructors.
///
/// ```compile_fail
/// use solidcore_develop::develop::rigid::Rigid2;
/// use solidcore_kernel::math::Vec2;
/// let scaled = Rigid2 { cos: 2.0, sin: 0.0, shift: Vec2::ZERO };
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rigid2 {
    /// The cosine of the turn.
    cos: f64,
    /// The sine of the turn.
    sin: f64,
    /// The shift applied after the turn.
    shift: Vec2,
}

impl Rigid2 {
    /// The motion that moves nothing.
    pub const IDENTITY: Rigid2 = Rigid2 {
        cos: 1.0,
        sin: 0.0,
        shift: Vec2::ZERO,
    };

    /// The turn by `angle` radians about the origin (counter-clockwise for a positive angle).
    #[must_use]
    pub fn turn(angle: f64) -> Rigid2 {
        let (sin, cos) = det::sin_cos(angle);
        Rigid2 {
            cos,
            sin,
            shift: Vec2::ZERO,
        }
    }

    /// The pure shift by `by`, no turn.
    #[must_use]
    pub fn shifted(by: Vec2) -> Rigid2 {
        Rigid2 {
            cos: 1.0,
            sin: 0.0,
            shift: by,
        }
    }

    /// The cosine of the turn.
    #[must_use]
    pub fn cos(&self) -> f64 {
        self.cos
    }

    /// The sine of the turn.
    #[must_use]
    pub fn sin(&self) -> f64 {
        self.sin
    }

    /// The shift applied after the turn.
    #[must_use]
    pub fn shift(&self) -> Vec2 {
        self.shift
    }

    /// The motion that lays the edge `from` (its two ends) onto the edge `to`: `from[0]` onto
    /// `to[0]`, the direction `from[0] → from[1]` onto `to[0] → to[1]`. `slack` is the most the
    /// two images' own constructions may put their lengths apart (their bounds summed; 0 for
    /// exact images).
    ///
    /// The lengths may differ by `slack` plus the rounding of the comparison, from the ends taken
    /// as rounded once at their size and the lengths' own operations (Higham's standard model,
    /// docs/definitions-and-certificates.md §4.4):
    /// `γ4 (lf + lt) + γ1 Σ (|x| + |y|)` over the four ends.
    ///
    /// # Errors
    ///
    /// `NotFinite` for an end that is not finite, an edge whose length overflows, or a `slack`
    /// that is negative or not finite;
    /// `EdgeNoLength` for an edge whose ends coincide; `EdgesDiffer` when the lengths differ by
    /// more than the allowance.
    pub fn onto(from: [Point2; 2], to: [Point2; 2], slack: f64) -> crate::Result<Rigid2> {
        let fail = |f| SolidError::develop("develop::rigid", f);
        let [f0, f1] = from;
        let [t0, t1] = to;
        let ends = [f0, f1, t0, t1];
        if !(ends.iter().all(|p| p.x.is_finite() && p.y.is_finite())
            && slack >= 0.0
            && slack.is_finite())
        {
            return Err(fail(DevelopFailure::NotFinite));
        }
        let df = f1 - f0;
        let dt = t1 - t0;
        let lf = df.length();
        let lt = dt.length();
        // Finite ends can still span a length past the largest double.
        if !(lf.is_finite() && lt.is_finite()) {
            return Err(fail(DevelopFailure::NotFinite));
        }
        if !(lf > 0.0 && lt > 0.0) {
            return Err(fail(DevelopFailure::EdgeNoLength));
        }
        let magnitude: f64 = ends.iter().map(|p| p.x.abs() + p.y.abs()).sum();
        let allowed = slack + gamma(4) * (lf + lt) + gamma(1) * magnitude;
        let agree = (lf - lt).abs() <= allowed;
        if !agree {
            return Err(fail(DevelopFailure::EdgesDiffer {
                from: lf,
                to: lt,
                allowed,
            }));
        }
        let f = df * (1.0 / lf);
        let t = dt * (1.0 / lt);
        let cos = f.dot(t);
        let sin = f.x * t.y - f.y * t.x;
        let turned = Rigid2 {
            cos,
            sin,
            shift: Vec2::ZERO,
        }
        .vector(f0);
        Ok(Rigid2 {
            cos,
            sin,
            shift: t0 - turned,
        })
    }

    /// The angle of the turn, in `(-pi, pi]`.
    #[must_use]
    pub fn angle(&self) -> f64 {
        det::atan2(self.sin, self.cos)
    }

    /// The turn applied to a vector (the shift does not act on directions).
    #[must_use]
    pub fn vector(&self, v: Vec2) -> Vec2 {
        Vec2::new(
            self.cos * v.x - self.sin * v.y,
            self.sin * v.x + self.cos * v.y,
        )
    }

    /// The motion applied to a point: the turn, then the shift.
    #[must_use]
    pub fn point(&self, p: Point2) -> Point2 {
        self.vector(p) + self.shift
    }

    /// This motion, then `next`.
    #[must_use]
    pub fn then(&self, next: &Rigid2) -> Rigid2 {
        Rigid2 {
            cos: next.cos * self.cos - next.sin * self.sin,
            sin: next.sin * self.cos + next.cos * self.sin,
            shift: next.vector(self.shift) + next.shift,
        }
    }

    /// The motion that undoes this one.
    #[must_use]
    pub fn inverse(&self) -> Rigid2 {
        let back = Rigid2 {
            cos: self.cos,
            sin: -self.sin,
            shift: Vec2::ZERO,
        };
        Rigid2 {
            cos: back.cos,
            sin: back.sin,
            shift: -back.vector(self.shift),
        }
    }

    /// The segment moved: each kind to its own kind, its points moved, an arc's radius and sweep
    /// kept.
    #[must_use]
    pub fn seg(&self, s: &Seg2) -> Seg2 {
        match s {
            Seg2::Line { a, b } => Seg2::Line {
                a: self.point(*a),
                b: self.point(*b),
            },
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => Seg2::Arc {
                center: self.point(*center),
                radius: *radius,
                start: *start + self.angle(),
                sweep: *sweep,
            },
            Seg2::Cubic { p0, p1, p2, p3 } => Seg2::Cubic {
                p0: self.point(*p0),
                p1: self.point(*p1),
                p2: self.point(*p2),
                p3: self.point(*p3),
            },
            Seg2::Conic { a, apex, b, w } => Seg2::Conic {
                a: self.point(*a),
                apex: self.point(*apex),
                b: self.point(*b),
                w: *w,
            },
            Seg2::Bezier { n, p } => {
                let mut moved = *p;
                for q in moved.iter_mut().take(usize::from(*n) + 1) {
                    *q = self.point(*q);
                }
                Seg2::Bezier { n: *n, p: moved }
            }
        }
    }

    /// The loop moved, segment by segment.
    #[must_use]
    pub fn loop2(&self, l: &Loop2) -> Loop2 {
        Loop2 {
            segs: l.segs.iter().map(|s| self.seg(s)).collect(),
        }
    }

    /// The region moved, loop by loop.
    #[must_use]
    pub fn region(&self, r: &Region2) -> Region2 {
        Region2 {
            outer: self.loop2(&r.outer),
            holes: r.holes.iter().map(|h| self.loop2(h)).collect(),
        }
    }

    /// The pcurve moved by its control points: the knots kept, and a rational pcurve's weights
    /// kept (the motion is affine, so the weighted controls move by the same map).
    #[must_use]
    pub fn curve2(&self, c: &Curve2) -> Curve2 {
        match c {
            Curve2::Spline { knots, points } => Curve2::Spline {
                knots: knots.clone(),
                points: points
                    .iter()
                    .map(|p| self.point(Vec2::from_array(*p)).to_array())
                    .collect(),
            },
            Curve2::RationalSpline { knots, homogeneous } => Curve2::RationalSpline {
                knots: knots.clone(),
                homogeneous: homogeneous
                    .iter()
                    .map(|h| {
                        [
                            self.cos * h[0] - self.sin * h[1] + self.shift.x * h[2],
                            self.sin * h[0] + self.cos * h[1] + self.shift.y * h[2],
                            h[2],
                        ]
                    })
                    .collect(),
            },
        }
    }
}

/// The sum of the magnitudes of a point's coordinates.
pub(crate) fn l1(p: Point2) -> f64 {
    p.x.abs() + p.y.abs()
}

/// How far a laid face may lie from where it truly lies, relative to the first face laid: at a
/// flat point `q`, at most `offset + lever·|q − anchor|`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Uncertainty {
    /// The point the lever acts from.
    pub anchor: Point2,
    /// The bound at the anchor.
    pub offset: f64,
    /// The bound's growth per unit of distance from the anchor.
    pub lever: f64,
}

impl Uncertainty {
    /// The first face's: exact.
    pub const NONE: Uncertainty = Uncertainty {
        anchor: Vec2::ZERO,
        offset: 0.0,
        lever: 0.0,
    };

    /// The bound at `q`, its own rounding included.
    #[must_use]
    pub fn at(&self, q: Point2) -> f64 {
        // The difference, the length's three, the product and the sum.
        (self.offset + self.lever * (q - self.anchor).length()) * (1.0 + gamma(6))
    }

    /// The uncertainty of a face laid by `Rigid2::onto(from, to, _)` against a face of
    /// uncertainty `self`: `to` are the laid-against image's ends (placed) with their bounds
    /// `to_bounds`, `from` the laid face's own ends with `from_bounds`.
    ///
    /// The laid motion and the true one differ at `q` by `|a0 − T0| + |b0 − S0| + ‖R − R*‖·|q − A|`
    /// (true ends `T`, `S`). A chord of length `l` whose ends move by `e0`, `e1` turns its unit
    /// direction by at most `2(e0 + e1)/l` (`‖x/‖x‖ − y/‖y‖‖ ≤ 2‖x − y‖/‖x‖`), and turns compose
    /// by the triangle inequality, so the laid-against face's own lever adds. The rounding is
    /// the unit vectors, the cosine and sine, the differences (as a chord perturbation) and the
    /// shift.
    ///
    /// # Errors
    ///
    /// `EdgeNoLength` for an edge whose ends coincide; `NotFinite` for an end or bound that is
    /// not finite, or an edge whose length overflows.
    pub fn laid(
        &self,
        from: [Point2; 2],
        from_bounds: [f64; 2],
        to: [Point2; 2],
        to_bounds: [f64; 2],
    ) -> crate::Result<Uncertainty> {
        let fail = |f| SolidError::develop("develop::rigid", f);
        let ends = [from[0], from[1], to[0], to[1]];
        let bounds = [from_bounds[0], from_bounds[1], to_bounds[0], to_bounds[1]];
        if !(ends.iter().all(|p| p.x.is_finite() && p.y.is_finite())
            && bounds.iter().all(|b| *b >= 0.0 && b.is_finite())
            && self.at(to[0]).is_finite())
        {
            return Err(fail(DevelopFailure::NotFinite));
        }
        let lf = (from[1] - from[0]).length();
        let lt = (to[1] - to[0]).length();
        if !(lf.is_finite() && lt.is_finite()) {
            return Err(fail(DevelopFailure::NotFinite));
        }
        if !(lf > 0.0 && lt > 0.0) {
            return Err(fail(DevelopFailure::EdgeNoLength));
        }
        let [a, _] = to;
        let lever = self.lever
            + 2.0 * (to_bounds[0] + to_bounds[1]) / lt
            + 2.0 * (from_bounds[0] + from_bounds[1]) / lf
            + 2.0 * gamma(9)
            + 2.0 * gamma(1) * ((l1(from[0]) + l1(from[1])) / lf + (l1(to[0]) + l1(to[1])) / lt);
        let offset = self.at(a) + to_bounds[0] + from_bounds[0] + gamma(3) * (l1(a) + l1(from[0]));
        Ok(Uncertainty {
            anchor: a,
            offset,
            lever,
        })
    }
}

#[cfg(test)]
#[path = "rigid_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
