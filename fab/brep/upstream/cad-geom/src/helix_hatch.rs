//! A schematic helical hatch drawn on the triangles of round walls, as a cosmetic thread is
//! marked: which of many walls a cylinder lies on ([`WallIndex`]), the strokes one triangle of
//! a wall carries ([`HelixHatch`]), and the strokes of a whole body ([`hatch_mesh`]).

use std::collections::HashMap;

use cad_mesh::Mesh;

use crate::cylinder::{on_turn_about, quarter_radials, station};
use crate::det::DetMath;
use crate::vector::{add, cross, dot, length_squared, scaled, sub};

/// A round wall: a cylinder of `radius` about the unit `axis` through `point`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    /// A point on the axis.
    pub point: [f64; 3],
    /// The axis' unit direction.
    pub axis: [f64; 3],
    /// The distance of the wall from its axis.
    pub radius: f64,
}

/// Two axes this close to parallel (the cosine between them) are one direction.
const PARALLEL: f64 = 1.0 - 1e-6;
/// More than the sine of the angle [`PARALLEL`] allows, `sqrt(2e-6)`.
const TURN: f64 = 1.5e-3;
/// A direction no grid of walls is square to, so walls side by side have keys apart. It is a hair
/// shorter than a unit (0.9999), so keys are never farther apart than the points they are of.
const ACROSS: [f64; 3] = [0.537_6, 0.731_3, 0.419_5];

impl Wall {
    /// How far a cylinder's axis and radius may be from this wall's and still be it.
    fn tolerance(&self) -> f64 {
        (self.radius * 1e-6).max(1e-7)
    }

    /// Whether the cylinder `other` is this wall: about the same axis line, either way along it,
    /// with the same radius.
    #[must_use]
    pub fn is(&self, other: &Wall) -> bool {
        let off = sub(other.point, self.point);
        let across = sub(off, scaled(self.axis, dot(off, self.axis)));
        let tolerance = self.tolerance();
        dot(other.axis, self.axis).abs() > PARALLEL
            && length_squared(across) < tolerance * tolerance
            && (other.radius - self.radius).abs() < tolerance
    }

    /// Where the wall's axis line lies along [`ACROSS`]: its point nearest the origin, measured
    /// along that direction. It doesn't depend on which point of the line names it, or which way
    /// along it the axis points.
    fn key(&self) -> f64 {
        dot(
            sub(self.point, scaled(self.axis, dot(self.point, self.axis))),
            ACROSS,
        )
    }
}

/// Walls in the order of their keys, so the ones a cylinder lies on are found without trying
/// every wall: a plate's thousand holes are looked up among a few neighbours each.
#[derive(Clone, Debug, Default)]
pub struct WallIndex {
    /// Each wall with its key and its place in the list the index was made of, by key.
    keyed: Vec<(f64, usize, Wall)>,
    /// The largest of the walls' tolerances.
    tolerance: f64,
}

impl WallIndex {
    /// An index of `walls`, which it names by their places in that order.
    #[must_use]
    pub fn new(walls: impl IntoIterator<Item = Wall>) -> WallIndex {
        let mut keyed: Vec<_> = walls
            .into_iter()
            .enumerate()
            .map(|(i, w)| (w.key(), i, w))
            .collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tolerance = keyed
            .iter()
            .map(|(_, _, w)| w.tolerance())
            .fold(0.0, f64::max);
        WallIndex { keyed, tolerance }
    }

    /// The walls `cylinder` lies on ([`Wall::is`]), by their places in the list.
    ///
    /// Only walls with a key near the cylinder's are tried. With `P` and `Q` the projections
    /// square to the two axes, the keys differ by at most `|P a - Q b|` for the points `a` and
    /// `b`, which is `|Q (a - b) + (P - Q) a|`: under the tolerance, plus the sine of the angle
    /// between the axes times `|a|`. No wall that passes is left out.
    pub fn on<'a>(&'a self, cylinder: &'a Wall) -> impl Iterator<Item = usize> + 'a {
        let key = cylinder.key();
        let reach = self.tolerance + TURN * length_squared(cylinder.point).sqrt();
        let from = self.keyed.partition_point(|(k, ..)| *k < key - reach);
        self.keyed
            .iter()
            .skip(from)
            .take_while(move |(k, ..)| *k <= key + reach)
            .filter(move |(_, _, w)| w.is(cylinder))
            .map(|(_, i, _)| *i)
    }
}

/// The strokes of a helical hatch on one wall, taken a triangle at a time. A stroke rises
/// `turns` × `spacing` a turn: right-handed for a positive `turns`, left-handed for a negative
/// one, whichever way the axis points. With a whole number of `turns` there are as many strokes
/// side by side, `spacing` apart along the axis.
#[derive(Clone, Debug)]
pub struct HelixHatch {
    wall: Wall,
    /// Where round the wall angles are measured from, and a quarter turn on from it.
    radial: [f64; 3],
    tangent: [f64; 3],
    /// Whether the triangles to mark face the axis (a bore) or away from it (a shaft).
    inside: bool,
    /// The marked part, measured along the axis from the wall's point.
    start: f64,
    end: f64,
    spacing: f64,
    turns: f64,
    /// The strokes of the triangle drawn last, by band (rising) and place in the output: one that
    /// runs on straight into the next triangle is made longer, not drawn as two.
    last: Vec<(i64, usize)>,
    /// Those of the triangle before it, while one is drawn.
    before: Vec<(i64, usize)>,
    /// The last triangle's corners with their heights and angles: neighbours in a mesh share two
    /// corners, and the angle is most of a triangle's work.
    corners: [Corner; 3],
}

/// A corner, its height along the axis from the wall's point, and its angle round it.
type Corner = ([f64; 3], f64, f64);

/// The most strokes one hatch may have along its wall: more is no hatch but a mistake.
pub const MAX_BANDS: f64 = 65_536.0;

impl HelixHatch {
    /// `None` when a number is not finite, the marked part is empty, or `spacing` would give more
    /// than [`MAX_BANDS`] strokes along it.
    #[must_use]
    pub fn new(
        wall: Wall,
        inside: bool,
        [start, end]: [f64; 2],
        spacing: f64,
        turns: f64,
    ) -> Option<HelixHatch> {
        let [radial, tangent, ..] = quarter_radials(wall.axis, 1.0);
        let finite = wall
            .point
            .iter()
            .chain(&wall.axis)
            .chain(&radial)
            .chain([&wall.radius, &start, &end, &spacing, &turns])
            .all(|v| v.is_finite());
        (finite
            && end > start
            && spacing > 0.0
            && (end - start) / spacing + turns.abs() <= MAX_BANDS)
            .then_some(HelixHatch {
                wall,
                radial,
                tangent,
                inside,
                start,
                end,
                spacing,
                turns,
                last: Vec::new(),
                before: Vec::new(),
                corners: [([f64::NAN; 3], 0.0, 0.0); 3],
            })
    }

    /// Adds the strokes on `triangle` (counter-clockwise seen from outside the body) to `out`,
    /// which holds this hatch's earlier ones. A triangle facing the other way carries none.
    pub fn draw(&mut self, triangle: [[f64; 3]; 3], out: &mut Vec<[[f64; 3]; 2]>) {
        std::mem::swap(&mut self.last, &mut self.before);
        self.last.clear();
        let [a, b, c] = triangle;
        let centre = sub(scaled(add(add(a, b), c), 1.0 / 3.0), self.wall.point);
        let radial = sub(centre, scaled(self.wall.axis, dot(centre, self.wall.axis)));
        if (dot(cross(sub(b, a), sub(c, a)), radial) < 0.0) != self.inside {
            return;
        }
        let Some(phases) = self.phases(triangle) else {
            return;
        };
        // A long face can reach far past the marked part. The corners' angles are within a whole
        // turn either way, so a stroke in the marked part has a phase within `turns` of it.
        let turns = self.turns.abs();
        let least = phases.into_iter().fold(f64::INFINITY, f64::min);
        let most = phases.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let from = least.max(-turns).ceil();
        let to = most
            .min((self.end - self.start) / self.spacing + turns)
            .floor();
        let [pa, pb, pc] = phases;
        let near = self.wall.radius * 1e-7;
        let mut before = self.before.iter().peekable();
        for band in from as i64..=to as i64 {
            let level = band as f64;
            let mut ends = [(a, pa, b, pb), (b, pb, c, pc), (c, pc, a, pa)]
                .into_iter()
                .filter(|(_, p, _, q)| (*p <= level) != (*q <= level))
                .map(|(v, p, w, q)| add(v, scaled(sub(w, v), (level - p) / (q - p))));
            let (Some(p), Some(q)) = (ends.next(), ends.next()) else {
                continue;
            };
            let Some(stroke) = self.trimmed(p, q) else {
                continue;
            };
            while before.next_if(|(b, _)| *b < band).is_some() {}
            let joined = before
                .next_if(|(b, _)| *b == band)
                .map(|(_, at)| *at)
                .filter(|at| {
                    out.get_mut(*at)
                        .is_some_and(|earlier| lengthen(earlier, stroke, near))
                });
            let at = joined.unwrap_or_else(|| {
                out.push(stroke);
                out.len() - 1
            });
            self.last.push((band, at));
        }
    }

    /// Where a triangle's corners lie on the hatch: the height along the axis past the start in
    /// units of `spacing`, less `turns` times the part of a turn round the axis. The points where
    /// this is one whole number make one stroke. The angles are taken on the turn about the first
    /// corner's, so a triangle across the seam at the half turn keeps its phases together, and
    /// with a whole number of `turns` a stroke goes on across the seam. `None` when a corner is
    /// on the axis or a number is not finite.
    fn phases(&mut self, triangle: [[f64; 3]; 3]) -> Option<[f64; 3]> {
        let [a, b, c] = triangle;
        let corners = [self.corner(a)?, self.corner(b)?, self.corner(c)?];
        self.corners = corners;
        let near = corners[0].2;
        let phases = corners.map(|(_, h, angle)| {
            let turn = on_turn_about(angle, near) / std::f64::consts::TAU;
            (h - self.start) / self.spacing - self.turns * turn
        });
        phases.iter().all(|p| p.is_finite()).then_some(phases)
    }

    fn corner(&self, p: [f64; 3]) -> Option<Corner> {
        if let Some(known) = self.corners.iter().find(|(q, ..)| *q == p) {
            return Some(*known);
        }
        let v = sub(p, self.wall.point);
        let h = dot(v, self.wall.axis);
        let off = sub(v, scaled(self.wall.axis, h));
        // On the axis (or not a number): no angle.
        let across = length_squared(off);
        (across > 0.0 && across.is_finite()).then(|| {
            let angle = dot(off, self.tangent).det_atan2(dot(off, self.radial));
            (p, h, angle)
        })
    }

    /// The part of the stroke from `p` to `q` between the ends of the marked part.
    fn trimmed(&self, p: [f64; 3], q: [f64; 3]) -> Option<[[f64; 3]; 2]> {
        let h = station(p, self.wall.point, self.wall.axis);
        let rise = dot(sub(q, p), self.wall.axis);
        if rise.abs() < 1e-12 {
            return (h >= self.start && h <= self.end).then_some([p, q]);
        }
        let (s, t) = ((self.start - h) / rise, (self.end - h) / rise);
        let (from, to) = (s.min(t).max(0.0), s.max(t).min(1.0));
        let at = |k: f64| add(p, scaled(sub(q, p), k));
        (to > from).then(|| [at(from), at(to)])
    }
}

/// Makes `earlier` run on over `next` when they meet end to end in one straight line, as the
/// strokes on the two triangles of a flat facet do (within the distance `near`). Whether it did.
fn lengthen(earlier: &mut [[f64; 3]; 2], next: [[f64; 3]; 2], near: f64) -> bool {
    let close = |a: [f64; 3], b: [f64; 3]| length_squared(sub(a, b)) < near * near;
    let ([a, b], [c, d]) = (*earlier, next);
    let (from, joint, to) = if close(b, c) {
        (a, b, d)
    } else if close(b, d) {
        (a, b, c)
    } else if close(a, c) {
        (b, a, d)
    } else if close(a, d) {
        (b, a, c)
    } else {
        return false;
    };
    let (whole, part) = (sub(to, from), sub(joint, from));
    let long = length_squared(whole);
    // The joint lies on the line between the outer ends, and between them.
    let straight = length_squared(cross(whole, part)) <= near * near * long
        && (0.0..=long).contains(&dot(whole, part));
    if straight {
        *earlier = [from, to];
    }
    straight
}

/// The strokes of `hatches` on the triangles of `mesh`, at most `most` of them, in one pass:
/// each triangle is given only to the hatches whose wall its face lies on. `cylinder` says which
/// cylinder a face of the mesh lies on, and is asked once a face.
#[must_use]
pub fn hatch_mesh(
    mesh: &Mesh,
    hatches: &mut [HelixHatch],
    mut cylinder: impl FnMut(u32) -> Option<Wall>,
    most: usize,
) -> Vec<[[f64; 3]; 2]> {
    let walls = WallIndex::new(hatches.iter().map(|h| h.wall));
    let mut on_face: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut out = Vec::new();
    for (tri, face) in mesh.triangles.iter().zip(&mesh.tri_face) {
        let on = on_face.entry(*face).or_insert_with(|| {
            cylinder(*face)
                .map(|w| walls.on(&w).collect())
                .unwrap_or_default()
        });
        if on.is_empty() {
            continue;
        }
        let Some(corners) = mesh.tri(tri) else {
            continue;
        };
        for i in on.iter() {
            if let Some(hatch) = hatches.get_mut(*i) {
                hatch.draw(corners.map(Into::into), &mut out);
            }
        }
        if out.len() >= most {
            out.truncate(most);
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "helix_hatch_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
