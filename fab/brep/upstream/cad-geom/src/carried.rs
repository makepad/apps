//! A planar section carried along a smooth path of lines and arcs, turning only with it (never
//! twisted about it), as rails: the curve each point of the section draws, a C1 cubic B-spline on
//! the path's length ([`rail`], [`rail_knots`]), all of them through the same few stations
//! ([`stations`]). The surface across the rails of a section's side is that side swept along the
//! whole path, one smooth patch where a sweep arc by arc makes a patch an arc.
//!
//! Along an arc the section turns rigidly about the arc's axis, so its frame anywhere on the path
//! is exact. A point `d` from the path moves along the path's direction `t` at `1 - k . d` times the
//! path's own speed, `k` the path's bend there (toward the arc's centre, one over its radius long):
//! each rail is the cubic Hermite interpolant of its points and those speeds at the stations.
//! Stations are laid as far apart as keeps every rail within a tolerance of where the section
//! really goes, measured at samples along each arc.
//!
//! At either end the section may shrink toward the path ([`PathEnd`]): straight down to it, or
//! rounded. It keeps its shape and stops at a small part of its size ([`TIP`]), so the rails never
//! meet in a point.

use cad_values::{Vec2, Vec3};

use crate::path::{PathSpan, rotate_about};
use crate::vec_geom::Vec3Geom;

/// The most an arc turns between two samples, radians. The samples of a whole path are no further
/// apart than its tightest arc's, its lines' too: a rail strays between a line's samples as far as
/// its stretch into an arc makes it, unseen where they are wide apart.
const SAMPLE_TURN: f64 = 0.02;
/// The part of the tolerance the samples are held to, for what the rails stray between them.
const HELD: f64 = 0.9;
/// How far a rail strays at most in one step between two samples, as a part of its distance from
/// the path: where the bend jumps from a line's to an arc's, half the jump at one end of a step of
/// `SAMPLE_TURN` (the interpolant of a speed that is off by `e` strays `e h / 8` at its middle, and
/// the part of that across the path is the step's turn times a quarter of it).
const STEP_STRAY: f64 = SAMPLE_TURN * SAMPLE_TURN / 32.0;
/// The fewest samples a span of the path gives.
const SAMPLES: usize = 4;
/// The samples along a shaped end.
const END_SAMPLES: usize = 64;
/// The most samples of one path.
const MAX_SAMPLES: usize = 200_000;
/// How far apart (mm) two spans' ends, or the path's two ends, still meet.
const MEETS: f64 = 1e-6;
/// How close (mm) two places along the path are one.
const SAME: f64 = 1e-7;
/// The section's size at the tip of a shaped end, as a part of its whole size.
pub const TIP: f64 = 0.03;

/// How the section ends at one end of the path, over a length of it (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathEnd {
    /// Cut square.
    Square,
    /// Shrunk toward the path at a steady rate.
    Taper(f64),
    /// Shrunk toward the path as a quarter of an ellipse rounds off.
    Round(f64),
}

impl PathEnd {
    fn length(self) -> f64 {
        match self {
            PathEnd::Square => 0.0,
            PathEnd::Taper(l) | PathEnd::Round(l) => l,
        }
    }

    /// The section's size `d` mm from the tip, and how it grows a mm further on.
    fn size(self, d: f64) -> (f64, f64) {
        match self {
            PathEnd::Taper(l) if d < l => (TIP + (1.0 - TIP) * d / l, (1.0 - TIP) / l),
            PathEnd::Round(l) if d < l => {
                // how far from the tip's side of the ellipse, its own tip cut off where it is
                // `TIP` high
                let wide = crate::det::sqrt(1.0 - TIP * TIP);
                let u = wide * (1.0 - d / l);
                let size = crate::det::sqrt(1.0 - u * u);
                (size, u * wide / (l * size))
            }
            _ => (1.0, 0.0),
        }
    }

    /// Places along the end, from its tip, close enough to follow it: closer where it is rounder.
    fn places(self) -> impl Iterator<Item = f64> {
        let even = |i: usize| i as f64 / END_SAMPLES as f64;
        (0..=END_SAMPLES).filter_map(move |i| match self {
            PathEnd::Square => None,
            PathEnd::Taper(l) => Some(l * even(i)),
            PathEnd::Round(l) => {
                // even steps in the logarithm of the angle round the ellipse
                let tip = crate::det::asin(TIP);
                let angle = tip * crate::det::powf(std::f64::consts::FRAC_PI_2 / tip, even(i));
                Some((l * (1.0 - crate::det::cos(angle) / crate::det::cos(tip))).clamp(0.0, l))
            }
        })
    }
}

/// The section's frame at a place along the path.
#[derive(Clone, Copy, Debug)]
pub struct Station {
    /// How far along the path it is, mm.
    pub s: f64,
    /// The path's point there.
    pub origin: Vec3,
    /// The section's axes there.
    pub x: Vec3,
    /// The section's axes there.
    pub y: Vec3,
    /// The section's size there, as a part of its whole size.
    pub size: f64,
    /// The path's direction there.
    along: Vec3,
    /// The path's bend there: toward its centre, one over its radius.
    bend: Vec3,
    /// The turn about the path a mm of it, radians (only where a closed path takes its section's
    /// turn back evenly).
    twist: f64,
    /// How `size` grows a mm of the path.
    growth: f64,
}

impl Station {
    /// Where the section's point `q` is.
    #[must_use]
    pub fn point(&self, q: Vec2) -> Vec3 {
        self.origin + self.arm(q) * self.size
    }

    /// From the path to the section's point `q` at its whole size.
    fn arm(&self, q: Vec2) -> Vec3 {
        self.x * q.x + self.y * q.y
    }

    /// How the section's point `q` moves a mm of the path.
    fn speed(&self, q: Vec2) -> Vec3 {
        let arm = self.arm(q);
        let d = arm * self.size;
        self.along * (1.0 - self.bend.dot(d)) + self.along.cross(d) * self.twist + arm * self.growth
    }
}

/// The stations of a section along a path.
#[derive(Clone, Debug)]
pub struct Stations {
    /// The path's stretches from its start to its end, each its stations, two at least: the rails
    /// are smooth along one, and one starts where the one before ends. One stretch, with another
    /// for each straight shrinking end; two round a closed path.
    pub stretches: Vec<Vec<Station>>,
    /// The path closes on itself smoothly: the last station is the first one again.
    pub closed: bool,
}

/// The stations that carry a section along `path` (lines and arcs end to end, each leaving in the
/// direction the one before arrives in), its axes `x` and `y` at the path's start (unit, square to
/// it, `x` cross `y` along it), so that the rails of its `points` keep within `tol` of where the
/// section goes, its two ends shaped as `ends`. Round a closed path that leaves its plane the
/// section comes back turned about the path: that turn is taken back evenly along it, so the ends
/// match. `None` for a path with another curve or a corner in it, one with no length or shorter than
/// its ends, a closed one with a shaped end, a section that reaches an arc's axis, or a tolerance the
/// samples cannot hold.
#[must_use]
pub fn stations(
    path: &[PathSpan],
    x: Vec3,
    y: Vec3,
    points: &[Vec2],
    tol: f64,
    ends: [PathEnd; 2],
) -> Option<Stations> {
    let legs = legs(path, x, y)?;
    let (samples, closed) = sampled(&legs, ends)?;
    if !(tol.is_finite() && tol > 0.0)
        || samples
            .iter()
            .any(|p| points.iter().any(|q| p.bend.dot(p.arm(*q)) >= 1.0))
    {
        return None;
    }
    let reach = points
        .iter()
        .map(|q| crate::det::hypot(q.x, q.y))
        .fold(0.0, f64::max);
    if reach * STEP_STRAY > tol {
        return None;
    }
    let length = samples.last()?.s;
    let mut cuts = vec![0.0];
    if closed {
        cuts.push(samples.get(samples.len() / 2)?.s);
    }
    if let [PathEnd::Taper(l), _] = ends {
        cuts.push(l);
    }
    if let [_, PathEnd::Taper(l)] = ends {
        cuts.push(length - l);
    }
    cuts.push(length);
    cuts.dedup_by(|b, a| *b - *a <= SAME);
    let stretches = cuts
        .windows(2)
        .map(|w| {
            let (from, to) = (*w.first()?, *w.last()?);
            let within = samples
                .iter()
                .filter(|p| p.s >= from - SAME && p.s <= to + SAME)
                .map(|p| shaped(p, length, (from + to) * 0.5, ends));
            laid(&within.collect::<Vec<Station>>(), points, HELD * tol)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Stations { stretches, closed })
}

/// `p`, on a stretch with its middle at `middle` of a path `length` long, at the size `ends` give
/// the section there. Where a straight shrinking end starts, its growth is the stretch's own.
fn shaped(p: &Station, length: f64, middle: f64, [first, last]: [PathEnd; 2]) -> Station {
    let own = |end: PathEnd, d: f64, middle: f64| match end {
        PathEnd::Taper(l) if middle < l => end.size(d.min(l * (1.0 - 1e-15))),
        PathEnd::Taper(_) => (1.0, 0.0),
        _ => end.size(d),
    };
    let (a, up) = own(first, p.s, middle);
    let (b, down) = own(last, length - p.s, length - middle);
    Station {
        size: a * b,
        growth: up * b - down * a,
        ..*p
    }
}

/// The fewest of `samples`, the first and the last among them, whose rails hold between them.
fn laid(samples: &[Station], points: &[Vec2], tol: f64) -> Option<Vec<Station>> {
    let last = samples.len().checked_sub(1).filter(|last| *last > 0)?;
    let mut at = vec![*samples.first()?];
    // As far as holds, from twice as far as the one before.
    let (mut i, mut step) = (0, last);
    while i < last {
        let mut j = (i + step).min(last);
        // (down to one step at worst, where a line meets an arc: one always holds, by [`STEP_STRAY`])
        while !holds(samples.get(i..=j)?, points, tol) {
            j = i + (j - i) / 2;
        }
        at.push(*samples.get(j)?);
        (i, step) = (j, 2 * (j - i));
    }
    Some(at)
}

/// Whether the rails of `points` between the first and the last of `samples` keep within `tol` of
/// every one between them, across the path: along it a rail runs on over itself.
fn holds(samples: &[Station], points: &[Vec2], tol: f64) -> bool {
    let (Some(a), Some(b)) = (samples.first(), samples.last()) else {
        return false;
    };
    let h = b.s - a.s;
    samples.iter().skip(1).rev().skip(1).all(|p| {
        let u = (p.s - a.s) / h;
        let (v, uu) = (1.0 - u, u * u);
        points.iter().all(|&q| {
            let on = a.point(q) * ((1.0 + 2.0 * u) * v * v)
                + a.speed(q) * (h * u * v * v)
                + b.point(q) * (uu * (3.0 - 2.0 * u))
                - b.speed(q) * (h * uu * v);
            let off = on - p.point(q);
            (off - p.along * off.dot(p.along)).len() <= tol
        })
    })
}

/// The knots of every rail through `at`, on the path's length: cubic, C1 at each station.
#[must_use]
pub fn rail_knots(at: &[Station]) -> Vec<f64> {
    let ends = |p: Option<&Station>| std::iter::repeat_n(p.map_or(0.0, |p| p.s), 4);
    let inner = at.get(1..at.len().saturating_sub(1)).unwrap_or(&[]);
    ends(at.first())
        .chain(inner.iter().flat_map(|p| [p.s, p.s]))
        .chain(ends(at.last()))
        .collect()
}

/// The control points of the rail of the section's point `q` through `at`, on [`rail_knots`].
#[must_use]
pub fn rail(at: &[Station], q: Vec2) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = at.first().map(|p| p.point(q)).into_iter().collect();
    for (a, b) in at.iter().zip(at.iter().skip(1)) {
        let third = (b.s - a.s) / 3.0;
        out.push(a.point(q) + a.speed(q) * third);
        out.push(b.point(q) - b.speed(q) * third);
    }
    out.extend(at.last().map(|p| p.point(q)));
    out
}

/// One span of the path: where it starts along it, its length, its start, direction and bend there,
/// its centre, axis and turn (none for a line), and the section's axes at its start.
struct Leg {
    s: f64,
    length: f64,
    a: Vec3,
    along: Vec3,
    bend: Vec3,
    about: Option<(Vec3, Vec3, f64)>,
    x: Vec3,
    y: Vec3,
}

impl Leg {
    /// The section's frame `s` mm along the path, on this span.
    fn at(&self, s: f64) -> Station {
        let f = ((s - self.s) / self.length).clamp(0.0, 1.0);
        let turned = |v: Vec3| match self.about {
            Some((_, k, turn)) => rotate_about(v, Vec3::ZERO, k, turn * f),
            None => v,
        };
        Station {
            s,
            origin: match self.about {
                Some((center, k, turn)) => rotate_about(self.a, center, k, turn * f),
                None => self.a + self.along * (self.length * f),
            },
            x: turned(self.x),
            y: turned(self.y),
            size: 1.0,
            along: turned(self.along),
            bend: turned(self.bend),
            twist: 0.0,
            growth: 0.0,
        }
    }
}

/// The spans of `path`, the section's axes carried along them from `x` and `y`.
fn legs(path: &[PathSpan], x: Vec3, y: Vec3) -> Option<Vec<Leg>> {
    let mut out: Vec<Leg> = Vec::with_capacity(path.len());
    let (mut x, mut y, mut s) = (x, y, 0.0);
    for span in path {
        let (a, along, bend, about, length) = match *span {
            PathSpan::Line { a, b } => (a, (b - a).normalized()?, Vec3::ZERO, None, (b - a).len()),
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => {
                let k = axis.normalized()? * angle.signum();
                let (out, turn) = (a - center, angle.abs());
                let radius = out.len();
                let along = k.cross(out).normalized()?;
                let bend = out * (-1.0 / (radius * radius));
                (a, along, bend, Some((center, k, turn)), radius * turn)
            }
            PathSpan::Curve { .. } | PathSpan::Bezier(_) => return None,
        };
        if !(length.is_finite() && length > 0.0) {
            return None;
        }
        if let Some(before) = out.last() {
            let end = before.at(s);
            if end.origin.dist(a) > MEETS || end.along.dist(along) > MEETS {
                return None;
            }
            (x, y) = (end.x, end.y);
        }
        out.push(Leg {
            s,
            length,
            a,
            along,
            bend,
            about,
            x,
            y,
        });
        s += length;
    }
    Some(out)
}

/// The section's frames at samples along `legs` and along the path's shaped `ends`, its start and
/// its end among them, and whether the path closes on itself smoothly. At a joint the bend is the
/// mean of the two spans'.
fn sampled(legs: &[Leg], ends: [PathEnd; 2]) -> Option<(Vec<Station>, bool)> {
    let end = legs.last()?;
    let length = end.s + end.length;
    let mut places = vec![length];
    let apart = legs
        .iter()
        .filter_map(|leg| {
            leg.about
                .map(|(_, _, turn)| SAMPLE_TURN * leg.length / turn)
        })
        .fold(f64::INFINITY, f64::min);
    for leg in legs {
        let n = ((leg.length / apart).ceil() as usize).max(SAMPLES);
        if places.len() + n > MAX_SAMPLES {
            return None;
        }
        places.extend((0..n).map(|i| leg.s + leg.length * i as f64 / n as f64));
    }
    let shaped = ends.iter().any(|e| *e != PathEnd::Square);
    if shaped {
        let [a, b] = ends.map(PathEnd::length);
        if !(a >= 0.0 && b >= 0.0 && a + b <= length + SAME) {
            return None;
        }
        let [first, last] = ends;
        places.extend(first.places());
        places.extend(last.places().map(|d| length - d));
    }
    places.sort_by(f64::total_cmp);
    places.dedup_by(|b, a| *b - *a <= SAME);
    let mut out: Vec<Station> = Vec::with_capacity(places.len());
    let mut i = 0;
    for s in places {
        // (the last span that has started)
        while legs.get(i + 1).is_some_and(|next| next.s <= s + SAME) {
            i += 1;
        }
        let leg = legs.get(i)?;
        let mut here = leg.at(s);
        if s - leg.s <= SAME
            && let Some(before) = i.checked_sub(1).and_then(|i| legs.get(i))
        {
            here.bend = (here.bend + before.at(s).bend) * 0.5;
        }
        out.push(here);
    }
    let (first, last) = (*out.first()?, *out.last()?);
    let closed = first.origin.dist(last.origin) <= MEETS && first.along.dist(last.along) <= MEETS;
    if closed && shaped {
        return None;
    }
    if closed {
        let turn = crate::det::atan2(last.x.dot(first.y), last.x.dot(first.x));
        for p in &mut out {
            let back = -turn * p.s / length;
            p.x = rotate_about(p.x, Vec3::ZERO, p.along, back);
            p.y = rotate_about(p.y, Vec3::ZERO, p.along, back);
            p.twist = -turn / length;
        }
        let bend = (first.bend + last.bend) * 0.5;
        if let Some(p) = out.first_mut() {
            p.bend = bend;
        }
        let first = *out.first()?;
        *out.last_mut()? = Station { s: length, ..first };
    }
    Some((out, closed))
}

#[cfg(test)]
#[path = "carried_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
