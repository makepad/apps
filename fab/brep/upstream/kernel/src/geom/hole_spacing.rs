//! The spacing of a set of round items that share one axis direction (not upstream, #10170):
//! holes along a row, or round a bolt circle. Each item is the centre and the axis of a circle
//! or a cylinder. The centres are projected onto the plane through the first centre square to
//! its axis, and the pattern is read there: on one line (ordered along it), on one circle
//! (ordered round it), or neither (kept in the given order). The gaps are the centre-to-centre
//! distances of neighbours in that order.
//!
//! The circle through three points is their circumcircle (Euclid, Elements IV.5), taken in the
//! plane's own frame with one point at the origin and one on the x axis.
//!
//! Coordinates are finite within ±1e9; a call takes 2..=[`MAX_ITEMS`] items. Distances are
//! compared to the kernel's zone tolerance for a model of the pattern's size
//! ([`size_estimate_to_zone_tol_3d`]).

use crate::math::det;
use std::f64::consts::TAU;

use crate::error::{Result, SolidError};
use crate::geom::tol::size_estimate_to_zone_tol_3d;
use crate::geom::vector3d::Vec3;

/// The most items one call takes.
pub const MAX_ITEMS: usize = 64;
const LIMIT: f64 = 1.0e9;
/// How far from parallel two unit axes may be: the length of their cross product.
const PARALLEL: f64 = 1.0e-6;

/// What the projected centres lie on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// One straight line.
    Line,
    /// One circle (a bolt circle), and not one line.
    Circle,
    /// Neither.
    None,
}

/// The circle a [`Pattern::Circle`] lies on.
#[derive(Clone, Debug, PartialEq)]
pub struct PitchCircle {
    /// Its diameter (the pitch-circle diameter).
    pub diameter: f64,
    /// Its centre, in the plane of the projected centres.
    pub centre: [f64; 3],
    /// The angle at the centre between neighbours, in degrees, one for each gap.
    pub angles_deg: Vec<f64>,
    /// Where the gaps are even: the angle between neighbours, a whole turn shared among them.
    pub angle_pitch_deg: Option<f64>,
}

/// The spacing of the items, see [`spacing`].
#[derive(Clone, Debug, PartialEq)]
pub struct Spacing {
    /// What the projected centres lie on.
    pub pattern: Pattern,
    /// The items' indices in order along the line or round the circle; the given order where
    /// the pattern is [`Pattern::None`].
    pub order: Vec<usize>,
    /// The centre-to-centre distance of each neighbouring pair in `order`. A circle has one
    /// more, from the last item back to the first.
    pub gaps: Vec<f64>,
    /// The two projected centres each gap lies between.
    pub gap_points: Vec<[[f64; 3]; 2]>,
    /// The distance from the first centre in `order` to the last.
    pub span: f64,
    /// Whether every gap is the same, to within the zone tolerance.
    pub even: bool,
    /// The gaps' mean where they are even; otherwise the gap most of the others equal (the
    /// smallest such where several tie), and none where no two gaps are the same.
    pub pitch: Option<f64>,
    /// The gaps (indices into `gaps`) that differ from `pitch`.
    pub odd_gaps: Vec<usize>,
    /// The circle of a [`Pattern::Circle`].
    pub circle: Option<PitchCircle>,
}

fn refused(reason: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation: "geom::hole_spacing::spacing",
        reason,
    }
}

fn valid(p: [f64; 3]) -> bool {
    p.into_iter().all(|x| x.is_finite() && x.abs() <= LIMIT)
}

/// The two points farthest apart, as indices into `points` (the lower first), and how far.
fn farthest(points: &[Vec3]) -> Option<(usize, usize, f64)> {
    let mut best: Option<(usize, usize, f64)> = None;
    for (i, a) in points.iter().enumerate() {
        for (j, b) in points.iter().enumerate().skip(i + 1) {
            let d = a.distance(*b);
            if best.is_none_or(|(_, _, far)| d > far) {
                best = Some((i, j, d));
            }
        }
    }
    best
}

/// The pitch of `gaps` and the gaps that differ from it, see [`Spacing::pitch`].
fn pitch_of(gaps: &[f64], tol: f64) -> (bool, Option<f64>, Vec<usize>) {
    let (lo, hi) = gaps
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), g| {
            (lo.min(*g), hi.max(*g))
        });
    if hi - lo <= tol {
        let mean = gaps.iter().sum::<f64>() / gaps.len().max(1) as f64;
        return (true, Some(mean), Vec::new());
    }
    // The gap with the most others like it; among equals the smallest.
    let mut best: Option<(usize, f64)> = None;
    for g in gaps {
        let like = gaps.iter().filter(|o| (*o - g).abs() <= tol).count();
        let better = match best {
            None => true,
            Some((n, v)) => like > n || (like == n && *g < v),
        };
        if better {
            best = Some((like, *g));
        }
    }
    match best {
        Some((like, pitch)) if like >= 2 => {
            let odd = gaps
                .iter()
                .enumerate()
                .filter(|(_, g)| (*g - pitch).abs() > tol)
                .map(|(i, _)| i)
                .collect();
            (false, Some(pitch), odd)
        }
        _ => (false, None, Vec::new()),
    }
}

/// The gaps of `points` taken in `order`, with the closing gap of a circle when `closed`.
fn gaps_of(points: &[Vec3], order: &[usize], closed: bool) -> (Vec<f64>, Vec<[[f64; 3]; 2]>) {
    let ordered: Vec<Vec3> = order
        .iter()
        .filter_map(|i| points.get(*i).copied())
        .collect();
    let mut pairs: Vec<(Vec3, Vec3)> = ordered
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some((*a, *b)),
            _ => None,
        })
        .collect();
    if let (true, Some(first), Some(last)) = (closed, ordered.first(), ordered.last()) {
        pairs.push((*last, *first));
    }
    (
        pairs.iter().map(|(a, b)| a.distance(*b)).collect(),
        pairs
            .iter()
            .map(|(a, b)| [a.to_array(), b.to_array()])
            .collect(),
    )
}

/// The spacing of round items, each its centre and its axis direction (any length but zero).
/// The axes must be parallel (either way round) and no two centres may project to one point.
///
/// # Errors
/// [`SolidError::InvalidInput`] for fewer than two or more than [`MAX_ITEMS`] items, a value
/// that is not finite or out of range, a zero axis, axes that are not parallel, and two items
/// that share one centre.
pub fn spacing(items: &[([f64; 3], [f64; 3])]) -> Result<Spacing> {
    if items.len() < 2 || items.len() > MAX_ITEMS {
        return Err(refused("the spacing takes 2 to 64 round items"));
    }
    if items.iter().any(|(c, a)| !valid(*c) || !valid(*a)) {
        return Err(refused(
            "a centre or an axis is not finite or is out of range",
        ));
    }
    let mut axes = Vec::new();
    for (_, a) in items {
        // Any length but zero has a direction, however short.
        let (_, unit) = Vec3::from_array(*a)
            .length_and_unit()
            .ok_or_else(|| refused("an axis has no direction"))?;
        axes.push(unit);
    }
    let (Some(normal), Some((origin, _))) = (axes.first().copied(), items.first()) else {
        return Err(refused("the spacing takes 2 to 64 round items"));
    };
    if axes.iter().any(|a| a.cross(normal).length() > PARALLEL) {
        return Err(refused(
            "the round items must share one axis direction to measure their spacing",
        ));
    }
    let origin = Vec3::from_array(*origin);
    let points: Vec<Vec3> = items
        .iter()
        .map(|(c, _)| Vec3::from_array(*c).project_point_to_plane(origin, normal))
        .collect();
    let Some((i, j, size)) = farthest(&points) else {
        return Err(refused("the spacing takes 2 to 64 round items"));
    };
    // Two places are one where the kernel takes them for one in a model of the pattern's size:
    // its zone tolerance (1e-5 for sizes from 0.5 to 500, growing with the square root of the
    // size, not with the size). Centres that close share one centre, and a centre that far from
    // a line or a circle is off it.
    let tol = size_estimate_to_zone_tol_3d(size);
    let shared = points
        .iter()
        .enumerate()
        .any(|(k, a)| points.iter().skip(k + 1).any(|b| a.distance(*b) <= tol));
    if shared {
        return Err(refused("two of the round items share one centre"));
    }
    let (Some(a), Some(b)) = (points.get(i).copied(), points.get(j).copied()) else {
        return Err(refused("the spacing takes 2 to 64 round items"));
    };
    // The plane's frame: `u` along the farthest pair, from the one given first; `v` square to it.
    let u = (b - a) / size;
    let v = normal.cross(u);
    let planar: Vec<(f64, f64)> = points
        .iter()
        .map(|p| ((*p - a).dot(u), (*p - a).dot(v)))
        .collect();
    let off_line = planar
        .iter()
        .enumerate()
        .fold((0usize, 0.0f64), |(at, far), (k, (_, y))| {
            if y.abs() > far.abs() {
                (k, *y)
            } else {
                (at, far)
            }
        });

    let mut order: Vec<usize> = (0..points.len()).collect();
    let mut pattern = Pattern::None;
    let mut centre = None;
    if off_line.1.abs() <= tol {
        pattern = Pattern::Line;
        order.sort_by(|p, q| {
            let along = |k: &usize| planar.get(*k).map_or(0.0, |(x, _)| *x);
            along(p).total_cmp(&along(q))
        });
    } else if let Some((cx, cy)) = planar.get(off_line.0).copied() {
        // The circumcircle of (0, 0), (size, 0) and the point farthest off their line.
        let x0 = 0.5 * size;
        let y0 = (cx * cx + cy * cy - size * cx) / (2.0 * cy);
        let radius = det::hypot(x0, y0);
        // The circle of centres within the limit can be larger than the limit.
        let on_circle = radius.is_finite()
            && planar
                .iter()
                .all(|(x, y)| (det::hypot(x - x0, y - y0) - radius).abs() <= tol);
        if on_circle {
            pattern = Pattern::Circle;
            // Round the axis from the item given first.
            let angle = |k: &usize| {
                planar
                    .get(*k)
                    .map_or(0.0, |(x, y)| det::atan2(y - y0, x - x0))
            };
            let start = angle(&0);
            let turn = |k: &usize| (angle(k) - start).rem_euclid(TAU);
            order.sort_by(|p, q| turn(p).total_cmp(&turn(q)));
            let angles: Vec<f64> = order.iter().map(turn).collect();
            let mut angles_deg: Vec<f64> = angles
                .windows(2)
                .filter_map(|w| match w {
                    [from, to] => Some((to - from).to_degrees()),
                    _ => None,
                })
                .collect();
            if let Some(last) = angles.last() {
                angles_deg.push((TAU - last).to_degrees());
            }
            centre = Some(PitchCircle {
                diameter: 2.0 * radius,
                centre: (a + u * x0 + v * y0).to_array(),
                angles_deg,
                angle_pitch_deg: None,
            });
        }
    }

    let (gaps, gap_points) = gaps_of(&points, &order, pattern == Pattern::Circle);
    let span = match (
        order.first().and_then(|k| points.get(*k)),
        order.last().and_then(|k| points.get(*k)),
    ) {
        (Some(first), Some(last)) => first.distance(*last),
        _ => 0.0,
    };
    let (even, pitch, odd_gaps) = pitch_of(&gaps, tol);
    if let (true, Some(circle)) = (even, centre.as_mut()) {
        circle.angle_pitch_deg = Some(360.0 / circle.angles_deg.len().max(1) as f64);
    }
    Ok(Spacing {
        pattern,
        order,
        gaps,
        gap_points,
        span,
        even,
        pitch,
        odd_gaps,
        circle: centre,
    })
}

#[cfg(test)]
#[path = "hole_spacing_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
