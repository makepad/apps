//! The knot lines of a drop surface across which its parameterisation is only
//! position-continuous, which a dropped UV curve turns a corner on (not upstream).
//!
//! Upstream: none. `SmSurface::DropCurve` (`source/SMLib/src/SmSurfaceDropLib.cpp`) does
//! not look at the surface's knots.
//!
//! | Rust          | Upstream |
//! |---------------|----------|
//! | [`KnotLines`] | none     |
//!
//! **Why.** Across a knot of multiplicity at least the degree a B-spline surface is only
//! `C0`: `S_u` (or `S_v`) may jump there, as it does at the sections of a loft and where a
//! surface was extended past its end. The UV curve of a smooth 3D curve solves
//! `S_u u' + S_v v' = C'` on the tangent plane, so where `S_u` jumps `u'` jumps with it:
//! the UV curve has a corner on the line, although its image on the surface is smooth.
//! `DropCurve` builds the UV curve from cubic pieces that share their end tangents. A
//! piece with the line inside it, or with an end a rounding error past it, takes one end
//! tangent from each side of the line and has to turn the corner inside itself: a notch a
//! fraction of the tolerance deep, with a radius of curvature far below the curve's.
//!
//! **The lines.** For a B-spline surface, every interior knot of multiplicity at least
//! the degree in its direction that lies inside the drop domain by more than the
//! parameter zero. A procedural blend has the lines of its net, the B-spline surface it is
//! evaluated as wherever the net's certified bound meets the caller's tolerance
//! ([`crate::surface::procedural_blend::NetScope`]). A round's net can be `C0` there
//! (#25729: a foot round on a lofted part, whose net's `S_u` turns 0.2 degrees across a
//! knot of full multiplicity). Where the blend answers from its definition a line whose
//! two sides agree is no line to [`KnotLines::settle`], which leaves a point where it is. No
//! other kind is given lines by [`KnotLines::of`]: an analytic surface is evaluated from
//! its definition, which has no such line.
//!
//! **In the marcher.** Where the surface/surface trace stalls beside a line across which
//! a first derivative jumps, the curve turns a corner on it ([`KnotLines::of_trace`],
//! `intersect::surface_intersector`, `corner_at_stall`; #18488). There a surface of
//! extrusion has the lines of its B-spline base, whose knots in the profile's direction
//! are the profile's. The marcher takes only the lines where a derivative jumps
//! ([`KnotLines::jumps_at`]); "Smooth lines only" below is the drop's rule.
//!
//! **On a line.** A parameter within the kernel's parameter zero ([`EFF_ZERO_PARAM`]) of
//! a knot, relative to the surface's knot range in that direction, is the knot
//! ([`KnotLines::settle`]): only at the knot itself do the surface's evaluators answer
//! from the side asked for, and a piece shorter than that has no second derivative left
//! in double precision. The point moves by at most that zero times `|S_u|` (or `|S_v|`),
//! which the drop's measured deviation includes.
//!
//! **Smooth lines only.** A point is put on a line only where the surface is smooth
//! across it there: its unit normals on the two sides agree within one degree, the angle
//! within which `SmSurface::CalculateContinuities` reads a knot line as `G1`. Across
//! such a line only the parameterisation changes, and the corner above is the whole of
//! it. Across a crease the drop itself is not continuous (the points of a wedge all drop
//! onto the crease), the UV curve runs along the line for a stretch, and nothing here is
//! derived for it: a drop point on a crease is left where it is, as upstream's.
//!
//! **Where a derivative jumps.** A point is also left where it is where the first
//! derivatives of the two sides agree (to [`JUMP`]): the surface is `C1` there (a
//! rational circle's double knots), the UV curve turns no corner, and the pieces share
//! their tangent as upstream's.
//!
//! Deviations: not upstream. No recursion.

use crate::error::{ignored, Result};
use crate::geom::extent2d::Extent2d;
use crate::geom::vector2d::{Point2, Vec2};
use crate::geom::vector3d::Vec3;
use crate::kernel::Kernel;
use crate::math::{EFF_ZERO_PARAM, EFF_ZERO_SQRT};
use crate::nurbs::b_spline_surface::{BSplineSurface, SurfParamType};
use crate::nurbs::knots::Side;
use crate::surface::surface::p1::evaluate_1st_derivatives;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;

/// The cosine of one degree: the surface is smooth across a knot line where its normals
/// on the two sides agree within that angle (`SmSurface::CalculateContinuities`' limit
/// for a `G1` knot line).
const SMOOTH_COSINE: f64 = 0.999_847_695_156_391_3;

/// A first derivative jumps across a knot line where its two sides differ by more than
/// this fraction of the longer one ([`EFF_ZERO_SQRT`]). Below it the UV curve's corner is
/// under a millionth of a radian, which no piece can turn into a small radius, and the
/// two sides are one: a rational circle's double knots, across which the surface is `C1`.
const JUMP: f64 = EFF_ZERO_SQRT;

/// Whether the two sides `a` and `b` of a first derivative at a knot differ by more than
/// [`JUMP`] of the longer. The drop asks it of the surface's partials across a knot line
/// ([`KnotLines::settle`]) and of the dropped curve's derivative at a knot of its own (`p3`'s
/// span walk).
#[must_use]
pub(crate) fn derivative_jumps(a: Vec3, b: Vec3) -> bool {
    (a - b).length() > JUMP * a.length().max(b.length())
}

/// One knot line: the direction whose parameter is constant along it, and that knot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KnotLine {
    /// [`SurfParamType::U`] for a line `u = knot`, [`SurfParamType::V`] for `v = knot`.
    pub direction: SurfParamType,
    /// The knot.
    pub knot: f64,
}

impl KnotLine {
    /// How far `uv` is past the line in its direction: negative before the knot, zero on
    /// it.
    #[must_use]
    pub fn offset(&self, uv: Point2) -> f64 {
        if self.direction == SurfParamType::U {
            uv.x - self.knot
        } else {
            uv.y - self.knot
        }
    }

    /// `uv` with its parameter in this line's direction put on the knot.
    #[must_use]
    pub fn put_on(&self, uv: Point2) -> Point2 {
        if self.direction == SurfParamType::U {
            Point2::new(self.knot, uv.y)
        } else {
            Point2::new(uv.x, self.knot)
        }
    }

    /// Whether a first derivative of `surface` jumps across this line at `uv` (put on the
    /// line): its two sides differ by more than [`JUMP`] of the longer one, as in
    /// [`KnotLines::settle`] (#18488). Where a side cannot be evaluated, nothing is known to
    /// jump.
    ///
    /// # Errors
    ///
    /// [`crate::error::SolidError::Unported`] and cancellation from the evaluations.
    pub fn jumps_at(&self, k: &Kernel, surface: &Surface, uv: Point2) -> Result<bool> {
        let on = self.put_on(uv);
        let across = if self.direction == SurfParamType::U {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        let ahead = ignored(evaluate_1st_derivatives(
            k,
            surface,
            on,
            Side::Left,
            Side::Left,
        ))?;
        let behind = ignored(evaluate_1st_derivatives(k, surface, on, across.0, across.1))?;
        Ok(ahead.zip(behind).is_some_and(|((_, au, av), (_, bu, bv))| {
            derivative_jumps(au, bu) || derivative_jumps(av, bv)
        }))
    }
}

/// The `C0` knot lines of a drop surface inside its drop domain (module docs), with the
/// parameter zero of each direction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnotLines {
    /// The `u = knot` lines, ascending.
    u: Vec<f64>,
    /// The `v = knot` lines, ascending.
    v: Vec<f64>,
    /// The parameter zero in u and in v.
    zero: [f64; 2],
}

impl KnotLines {
    /// No lines: the drop of a surface without `C0` knot lines.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            u: Vec::new(),
            v: Vec::new(),
            zero: [0.0; 2],
        }
    }

    /// The lines of `surface` inside `uv_domain` (module docs).
    ///
    /// # Errors
    ///
    /// Those of the surface's knots (a B-spline surface without its NURB).
    pub fn of(surface: &Surface, uv_domain: &Extent2d) -> Result<Self> {
        match surface.kind() {
            SurfaceKind::BSpline(b) => Self::of_net(b, uv_domain),
            SurfaceKind::ProceduralBlend(p) => Self::of_net(p.net(), uv_domain),
            _ => Ok(Self::none()),
        }
    }

    /// The lines of `surface` inside `uv_domain` where a surface/surface trace may turn a
    /// corner (module docs): those of [`KnotLines::of`], and for a surface of extrusion
    /// those of its B-spline base, from which it is evaluated (#18488).
    ///
    /// # Errors
    ///
    /// As [`KnotLines::of`].
    pub fn of_trace(surface: &Surface, uv_domain: &Extent2d) -> Result<Self> {
        match surface.kind() {
            SurfaceKind::SurfOfExtrusion(e) => Self::of_net(e.base(), uv_domain),
            _ => Self::of(surface, uv_domain),
        }
    }

    /// The lines of the B-spline surface `b` inside `uv_domain`.
    fn of_net(b: &BSplineSurface, uv_domain: &Extent2d) -> Result<Self> {
        let mut lines = Self::none();
        for (direction, inside) in [
            (SurfParamType::U, uv_domain.u_interval()),
            (SurfParamType::V, uv_domain.v_interval()),
        ] {
            let (knots, multiplicities) = b.knots(direction, None)?;
            let degree = b.degree(direction);
            let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
                continue;
            };
            let zero = EFF_ZERO_PARAM * (last - first);
            let found = knots
                .iter()
                .zip(&multiplicities)
                .filter(|&(&knot, &multiplicity)| {
                    multiplicity >= degree
                        && knot > first
                        && knot < last
                        && knot > inside.min() + zero
                        && knot < inside.max() - zero
                })
                .map(|(&knot, _)| knot)
                .collect();
            if direction == SurfParamType::U {
                lines.u = found;
                lines.zero[0] = zero;
            } else {
                lines.v = found;
                lines.zero[1] = zero;
            }
        }
        Ok(lines)
    }

    /// `uv` put on each line within the parameter zero of it across which `surface` is
    /// smooth there and a first derivative jumps (module docs), and whether it is then on
    /// a `u = knot` line and on a `v = knot` line. Across a crease, where the two sides'
    /// derivatives agree, or where the surface cannot be evaluated, `uv` keeps its
    /// parameter and is on no line.
    ///
    /// # Errors
    ///
    /// [`crate::error::SolidError::Unported`] and cancellation from the normals.
    pub fn settle(&self, k: &Kernel, surface: &Surface, uv: Point2) -> Result<(Point2, [bool; 2])> {
        let near = self.on_lines(uv);
        let [mut on_u_line, mut on_v_line] = self.lines_through(near);
        if !(on_u_line || on_v_line) {
            return Ok((uv, [false; 2]));
        }
        // the unit normal and the first derivatives from the sides given
        let side = |u_side, v_side| -> Result<Option<(Vec3, Vec3, Vec3)>> {
            let normal = ignored(surface.evaluate_normal(k, near, u_side, v_side))?;
            let derivatives = ignored(evaluate_1st_derivatives(k, surface, near, u_side, v_side))?;
            Ok(normal
                .zip(derivatives)
                .map(|(normal, (_, du, dv))| (normal, du, dv)))
        };
        let ahead = side(Side::Left, Side::Left)?;
        // smooth across the line, and a first derivative that jumps there
        let turns_a_corner = |behind: Option<(Vec3, Vec3, Vec3)>| {
            ahead.zip(behind).is_some_and(|(a, b)| {
                a.0.dot(b.0) >= SMOOTH_COSINE
                    && (derivative_jumps(a.1, b.1) || derivative_jumps(a.2, b.2))
            })
        };
        on_u_line = on_u_line && turns_a_corner(side(Side::Right, Side::Left)?);
        on_v_line = on_v_line && turns_a_corner(side(Side::Left, Side::Right)?);
        let settled = Point2::new(
            if on_u_line { near.x } else { uv.x },
            if on_v_line { near.y } else { uv.y },
        );
        Ok((settled, [on_u_line, on_v_line]))
    }

    /// Whether `uv` is within the parameter zero of `line`.
    #[must_use]
    pub fn is_within_zero(&self, line: KnotLine, uv: Point2) -> bool {
        let zero = if line.direction == SurfParamType::U {
            self.zero[0]
        } else {
            self.zero[1]
        };
        line.offset(uv).abs() <= zero
    }

    /// `uv` with each parameter within the parameter zero of a line put on that line.
    #[must_use]
    fn on_lines(&self, uv: Point2) -> Point2 {
        let put = |x: f64, knots: &[f64], zero: f64| {
            knots
                .iter()
                .copied()
                .find(|&knot| (x - knot).abs() <= zero)
                .unwrap_or(x)
        };
        Point2::new(
            put(uv.x, &self.u, self.zero[0]),
            put(uv.y, &self.v, self.zero[1]),
        )
    }

    /// Whether `uv` is exactly on a `u = knot` line and on a `v = knot` line.
    fn lines_through(&self, uv: Point2) -> [bool; 2] {
        [self.u.contains(&uv.x), self.v.contains(&uv.y)]
    }

    /// The line with `a` and `b` strictly on its two sides that the straight step from
    /// `a` to `b` reaches first; `None` when no line separates them (a point on a line is
    /// on neither side of it).
    #[must_use]
    pub fn crossed(&self, a: Point2, b: Point2) -> Option<KnotLine> {
        let mut first: Option<(f64, KnotLine)> = None;
        for (direction, knots, from, to) in [
            (SurfParamType::U, &self.u, a.x, b.x),
            (SurfParamType::V, &self.v, a.y, b.y),
        ] {
            for &knot in knots {
                let separates = (from < knot && knot < to) || (to < knot && knot < from);
                if !separates {
                    continue;
                }
                let fraction = (knot - from) / (to - from);
                if first.is_none_or(|(least, _)| fraction < least) {
                    first = Some((fraction, KnotLine { direction, knot }));
                }
            }
        }
        first.map(|(_, line)| line)
    }

    /// The line within the parameter zero of `from` ([`KnotLines::is_within_zero`]) that a
    /// trace at `from` with the UV tangent `along` heads for: `from` strictly before it
    /// and `along` pointing at it. The line a trace that stalls at `from` stalls beside
    /// (#18488); the nearest when two are that close.
    #[must_use]
    pub fn ahead_within_zero(&self, from: Point2, along: Vec2) -> Option<KnotLine> {
        let mut nearest: Option<KnotLine> = None;
        for (direction, knots, x, dx) in [
            (SurfParamType::U, &self.u, from.x, along.x),
            (SurfParamType::V, &self.v, from.y, along.y),
        ] {
            for &knot in knots {
                let line = KnotLine { direction, knot };
                let ahead = (x < knot && dx > 0.0) || (x > knot && dx < 0.0);
                if ahead
                    && self.is_within_zero(line, from)
                    && nearest.is_none_or(|n| line.offset(from).abs() < n.offset(from).abs())
                {
                    nearest = Some(line);
                }
            }
        }
        nearest
    }
}

#[cfg(test)]
#[path = "knot_lines_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
