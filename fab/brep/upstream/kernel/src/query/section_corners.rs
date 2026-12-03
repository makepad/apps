//! How a section's outline turns at its corners, and how far a member's end runs on through
//! the box round another's section: the measures a frame member's fit is decided on (an open section such as an
//! angle or a channel, an inside corner's fillet, the far side of the members an end fits
//! against). The caller compares them with its tolerances.
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust                     | Upstream |
//! |--------------------------|----------|
//! | [`measure_corner_turns`] | (none)   |
//! | [`exit_through_box`]     | (none)   |
//! | [`reach_through_box`]    | (none)   |
//! | [`exit_through_round`]   | (none)   |
//! | [`reach_through_rounds`] | (none)   |
//! | [`square_axes`]          | (none)   |
//!
//! Deviations: no upstream counterpart.

use crate::error::{Result, SolidError};
use crate::math::{Point2, Point3, Vec3};
use crate::prism::profile::{Loop2, Seg2};

/// The cross product of two plane vectors (`a.x b.y - a.y b.x`).
fn cross(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// How a closed outline turns at its corners.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerTurns {
    /// Twice the outline's signed area through its segments' ends (the shoelace sum of
    /// `start × end`): above 0 counter-clockwise.
    pub winding: f64,
    /// For each segment, whether it is an arc turning against the winding: an inside corner's
    /// fillet (an angle's or a channel's root). An outside corner's arc turns with it.
    pub inward_arcs: Vec<bool>,
    /// The least of `(b − a) × (d − c) · winding` over each straight side `a → b` followed by a
    /// straight side `c → d`: below 0 where a side turns inward into the next (an inside corner
    /// with no fillet). `+∞` when no two straight sides follow each other.
    pub sharpest_turn: f64,
}

/// Measure how `outline` turns at its corners.
#[must_use]
pub fn measure_corner_turns(outline: &Loop2) -> CornerTurns {
    let segs = &outline.segs;
    let winding: f64 = segs.iter().map(|g| cross(g.start(), g.end())).sum();
    let inward_arcs = segs
        .iter()
        .map(|g| matches!(*g, Seg2::Arc { radius, sweep, .. } if sweep * radius.signum() * winding < 0.0))
        .collect();
    let sharpest_turn = segs
        .iter()
        .zip(segs.iter().cycle().skip(1))
        .filter_map(|(g, h)| match (*g, *h) {
            (Seg2::Line { a, b }, Seg2::Line { a: c, b: d }) => {
                let u = Point2::new(b.x - a.x, b.y - a.y);
                let v = Point2::new(d.x - c.x, d.y - c.y);
                Some(cross(u, v) * winding)
            }
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    CornerTurns {
        winding,
        inward_arcs,
        sharpest_turn,
    }
}

/// How far along `toward` from `end` its line leaves the box `rect` bounds: the box's sides
/// run through the rectangle's edges, square to its plane, without end (a member's
/// section swept along the member). The exit of the slab between each pair of opposite
/// sides, `(side − end) · n / (t · n)` for `t` the unit vector along `toward`, at the nearer
/// of the two slabs; a slab the line runs along (`t · n` within `PARALLEL` of 0) never
/// stops it. `None` where the line runs along both, or `rect` is degenerate.
///
/// # Errors
///
/// [`crate::error::SolidError::InvalidInput`] for a zero or non-finite `toward`.
pub fn exit_through_box(end: Point3, toward: Vec3, rect: &[Point3; 4]) -> Result<Option<f64>> {
    let t = toward.unitize()?;
    Ok(slab_exits(end, t, rect).and_then(nearest))
}

/// The exit of the slab between each pair of opposite sides of the box round `rect`
/// ([`exit_through_box`]), for unit `t`: `None` for a degenerate `rect`, and a slab's `None`
/// where the line runs along it. Each is affine in `end`.
fn slab_exits(end: Point3, t: Vec3, rect: &[Point3; 4]) -> Option<[Option<f64>; 2]> {
    const PARALLEL: f64 = 1e-9;
    let [a, b, _, d] = *rect;
    let mut slabs = [None; 2];
    for (slab, (near, far)) in slabs.iter_mut().zip([(a, b), (a, d)]) {
        let n = (far - near).unitize().ok()?;
        let tn = t.dot(n);
        if tn.abs() > PARALLEL {
            *slab = Some(((near - end).dot(n) / tn).max((far - end).dot(n) / tn));
        }
    }
    Some(slabs)
}

/// The nearer of two slab exits, `None` where the line runs along both.
fn nearest([x, y]: [Option<f64>; 2]) -> Option<f64> {
    match (x, y) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (one, None) | (None, one) => one,
    }
}

/// The farthest any point of a member's end leaves the box round `rect` ([`exit_through_box`])
/// along `toward`: over `end` and the rectangles `sections` (each one's corners in order, placed
/// square to the line at `end`). A point's exit is the nearer of two slab exits, each affine in
/// the point, so over a rectangle it is concave and piecewise affine: greatest at a corner or
/// where an edge crosses the line on which the two slab exits are equal, and both are looked at.
/// `None` where every point's line runs along the box, or `rect` is degenerate.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite `end`, section corner or `rect` corner, and a
/// zero or non-finite `toward`.
pub fn reach_through_box(
    end: Point3,
    toward: Vec3,
    sections: &[[Point3; 4]],
    rect: &[Point3; 4],
) -> Result<Option<f64>> {
    let finite = |p: &Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !(finite(&end) && sections.iter().flatten().all(finite) && rect.iter().all(finite)) {
        return Err(SolidError::InvalidInput {
            operation: "reach_through_box",
            reason: "the end and the corners must be finite points",
        });
    }
    let t = toward.unitize()?;
    let exit = |p: Point3| slab_exits(p, t, rect).and_then(nearest);
    let mut reach = exit(end);
    let mut take = |s: Option<f64>| {
        if let Some(s) = s.filter(|s| s.is_finite()) {
            reach = Some(reach.map_or(s, |r: f64| r.max(s)));
        }
    };
    for section in sections {
        for (&p, &q) in section.iter().zip(section.iter().cycle().skip(1)) {
            take(exit(p));
            // Where the two slab exits are equal along the edge `p + u (q − p)`.
            if let (Some([Some(p1), Some(p2)]), Some([Some(q1), Some(q2)])) =
                (slab_exits(p, t, rect), slab_exits(q, t, rect))
            {
                let slope = (q1 - p1) - (q2 - p2);
                let u = (p2 - p1) / slope;
                if u > 0.0 && u < 1.0 {
                    take(exit(p + (q - p) * u));
                }
            }
        }
    }
    Ok(reach)
}

/// How far along `toward` from `start` its line leaves the round bar of `radius` about the line
/// through `a` and `b`, without end: the room a member's section takes about its line, when only
/// its line and its farthest point from it are known. The farther root `s` of
/// `|((start + s t) − a)⊥| = radius`, for `t` the unit vector along `toward` and `⊥` the part
/// square to `b − a`. `None` where the line misses the bar, runs along it (its square part within
/// `PARALLEL` of 0), or `a` and `b` are one point.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a zero or non-finite `toward`, a `radius` not finite and
/// positive, or a non-finite `start`, `a` or `b`.
pub fn exit_through_round(
    start: Point3,
    toward: Vec3,
    (a, b): (Point3, Point3),
    radius: f64,
) -> Result<Option<f64>> {
    const PARALLEL: f64 = 1e-9;
    if !(radius.is_finite() && radius > 0.0) {
        return Err(SolidError::InvalidInput {
            operation: "exit_through_round",
            reason: "the radius must be finite and positive",
        });
    }
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !(finite(start) && finite(a) && finite(b)) {
        return Err(SolidError::InvalidInput {
            operation: "exit_through_round",
            reason: "the start and the axis must be finite points",
        });
    }
    let t = toward.unitize()?;
    let Ok(w) = (b - a).unitize() else {
        return Ok(None);
    };
    let p = start - a;
    let p_sq = p - w * p.dot(w);
    let t_sq = t - w * t.dot(w);
    let aa = t_sq.dot(t_sq);
    if aa <= PARALLEL {
        return Ok(None);
    }
    let bb = 2.0 * p_sq.dot(t_sq);
    let cc = p_sq.dot(p_sq) - radius * radius;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < 0.0 {
        return Ok(None);
    }
    let s = (-bb + disc.sqrt()) / (2.0 * aa);
    if !s.is_finite() {
        return Err(SolidError::InvalidInput {
            operation: "exit_through_round",
            reason: "the exit distance is not finite",
        });
    }
    Ok(Some(s))
}

/// How far past `end` along `toward` a member's end is built to leave the round bars `rounds`
/// (each its axis's ends and radius) that `end` lies in: the farthest any point of its section
/// runs on before it leaves such a bar's far side. The section is bounded by `sections`, each a
/// rectangle's corners in order placed square to the line at `end`, so the end reaches the
/// farthest exit over each rectangle (and over `end` itself). Bars `end` lies outside of are not
/// met. At least 0, at most `most` (the member's own length: a far side that far off is no joint
/// its end makes).
///
/// The exit of a point is the farther root `s` of `|((p + s t) − a)⊥| = radius` ([`exit_through_round`]).
/// Over a rectangle it is greatest on an edge: the points `(p, s)` with `p` in the rectangle's
/// plane that reach the bar's surface form a convex set unbounded only along one direction, so
/// its highest `s` lies on the rectangle's boundary. Along an edge `p(u) = P + u E` the exit is
/// concave in `u`, greatest at an end of the edge, where its derivative is zero, or where the
/// line just touches the bar; each is a root of a quadratic in `u`, so the farthest exit is exact. A
/// double root is taken at the quadratic's vertex, which rounding can't push off the real line.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite `end`, `most` or corner, a negative `most`,
/// a zero or non-finite `toward`, or a radius not finite and positive for a bar `end` lies in.
pub fn reach_through_rounds(
    end: Point3,
    toward: Vec3,
    sections: &[[Point3; 4]],
    rounds: &[(Point3, Point3, f64)],
    most: f64,
) -> Result<f64> {
    const PARALLEL: f64 = 1e-9;
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !(finite(end)
        && most.is_finite()
        && most >= 0.0
        && sections.iter().flatten().all(|p| finite(*p)))
    {
        return Err(SolidError::InvalidInput {
            operation: "reach_through_rounds",
            reason: "the end and the section's corners must be finite points and the length finite and not negative",
        });
    }
    let t = toward.unitize()?;
    let mut reach = 0.0f64;
    for &(a, b, radius) in rounds {
        // The nearest point of the axis's segment to `end`: a bar the end isn't in is not met.
        let axis = b - a;
        let aa = axis.dot(axis);
        let along = if aa > 0.0 {
            ((end - a).dot(axis) / aa).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off = end - (a + axis * along);
        if off.dot(off).sqrt() > radius || off.dot(off).is_nan() {
            continue;
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err(SolidError::InvalidInput {
                operation: "reach_through_rounds",
                reason: "a bar's radius must be finite and positive",
            });
        }
        let Ok(w) = axis.unitize() else { continue };
        let square = |v: Vec3| v - w * v.dot(w);
        let c = square(t);
        let cc = c.dot(c);
        if cc <= PARALLEL {
            continue;
        }
        let rr = cc * radius * radius;
        // The exit of a point whose part square to the axis, from the axis, is `q`.
        let exit = |q: Vec3| {
            let m = c.cross(q);
            let d = rr - m.dot(m);
            (d >= 0.0)
                .then(|| (-c.dot(q) + d.sqrt()) / cc)
                .filter(|s| s.is_finite())
        };
        if let Some(s) = exit(square(end - a)) {
            reach = reach.max(s);
        }
        for rect in sections {
            for (&p, &next) in rect.iter().zip(rect.iter().cycle().skip(1)) {
                let e = square(next - p);
                let q0 = square(p - a);
                let (m0, k, beta) = (c.cross(q0), c.cross(e), c.dot(e));
                let (kk, mk, m0m0) = (k.dot(k), m0.dot(k), m0.dot(m0));
                let mut us = vec![0.0, 1.0];
                // Each quadratic's roots and its vertex `-qb / 2qa`: a double root computes a discriminant just
                // below 0 as often as just above, and the vertex is where it lies. Every candidate is a point of
                // the edge, so an extra one never makes the reach too far.
                let mut roots = |qa: f64, qb: f64, qc: f64| {
                    if qa.abs() > 1e-300 {
                        us.push(-qb / (2.0 * qa));
                        let disc = qb * qb - 4.0 * qa * qc;
                        if disc >= 0.0 {
                            let r = disc.sqrt();
                            us.extend([(-qb - r) / (2.0 * qa), (-qb + r) / (2.0 * qa)]);
                        }
                    }
                };
                // Where the exit's derivative along the edge is zero: (m·k)² = β²(|c|²r² − |m|²).
                roots(
                    kk * (kk + beta * beta),
                    2.0 * mk * (kk + beta * beta),
                    mk * mk - beta * beta * (rr - m0m0),
                );
                // Where the line just touches the bar: |m|² = |c|²r².
                roots(kk, 2.0 * mk, m0m0 - rr);
                for u in us.into_iter().filter(|u| (0.0..=1.0).contains(u)) {
                    if let Some(s) = exit(q0 + e * u) {
                        reach = reach.max(s);
                    }
                }
            }
        }
    }
    // `most` is finite and not negative (checked above).
    Ok(reach.max(0.0).min(most))
}

/// Two unit axes square to `d`, `x × y` along `d`: a plane on them has `d` as its normal.
///
/// # Errors
///
/// The refusal of [`Vec3::make_unit_ortho_vectors`] for a zero or non-finite `d`.
pub fn square_axes(d: Vec3) -> Result<(Vec3, Vec3)> {
    let [_, x, y] = d.make_unit_ortho_vectors(None)?;
    Ok((x, y))
}

#[cfg(test)]
#[path = "section_corners_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
