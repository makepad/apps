//! A narrow bump in an otherwise flat spline face: a wall drawn with a spline whose points all lie
//! on a line but for a few (#36318). A round, a bevel or an offset must follow the bump, which
//! bends far more sharply than the rest of the face, so a caller names it when one is refused.

use crate::vector::{cross, dot, length_and_unit};

/// The most control points along either direction that may be off the plane, one for each this many:
/// a face with more is a curved face, not a flat one with a narrow bump.
const ONE_IN: usize = 10;

/// Where a spline face that is flat but for a narrow bump has it, on its plane under the middle of
/// the bump: `points` are the face's control points, `count[0]` rows of `count[1]`, and one within
/// `tol` of the plane of the net's corners is flat. None for a face flat all over, for one curved
/// over more than a tenth of its points along each direction, and for one whose ends are off.
///
/// The control points tell: a piece of the surface lies within the hull of its own few, so away
/// from those off the plane the face is flat.
#[must_use]
pub fn narrow_bump(points: &[[f64; 3]], count: [usize; 2], tol: f64) -> Option<[f64; 3]> {
    let [rows, columns] = count;
    if rows < 2 || columns < 2 || points.len() != rows.checked_mul(columns)? {
        return None;
    }
    let at = |i: usize, j: usize| points.get(i * columns + j).copied();
    let origin = at(0, 0)?;
    let from = |p: [f64; 3]| [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
    let across = cross(from(at(rows - 1, 0)?), from(at(0, columns - 1)?));
    let (_, normal) = length_and_unit(across)?;
    let (mut off_rows, mut off_columns) = (vec![false; rows], vec![false; columns]);
    let (mut sum, mut n) = ([0.0; 3], 0_usize);
    for (i, row) in points.chunks(columns).enumerate() {
        for (j, &p) in row.iter().enumerate() {
            let height = dot(from(p), normal);
            if height.abs() <= tol {
                continue;
            }
            if let (Some(r), Some(c)) = (off_rows.get_mut(i), off_columns.get_mut(j)) {
                (*r, *c) = (true, true);
            }
            for ((s, x), a) in sum.iter_mut().zip(p).zip(normal) {
                *s += x - height * a;
            }
            n += 1;
        }
    }
    let few = |off: &[bool]| off.iter().filter(|o| **o).count() * ONE_IN <= off.len();
    let inside = |off: &[bool]| off.first() == Some(&false) && off.last() == Some(&false);
    let narrow = [&off_rows, &off_columns]
        .into_iter()
        .any(|off| few(off) && inside(off));
    (n > 0 && narrow && sum.iter().all(|x| x.is_finite())).then(|| sum.map(|x| x / n as f64))
}

/// The plane a flat face lies on, asked whether a spline face in its place still does.
#[derive(Clone, Copy, Debug)]
pub struct FlatSide {
    /// Its unit normal.
    pub normal: [f64; 3],
    /// A point of it.
    pub point: [f64; 3],
}

/// One direction of a spline face: its knots, how far along them the face runs and its degree.
#[derive(Clone, Copy, Debug)]
pub struct Along<'a> {
    /// The knots, in rising order.
    pub knots: &'a [f64],
    /// The first and the last parameter of the face.
    pub domain: [f64; 2],
    /// The degree.
    pub degree: usize,
}

impl<'a> Along<'a> {
    /// In each knot span, one more place than the degree: a polynomial that is 0 at that many
    /// places is 0 all along, so nothing lies between them, however narrow.
    fn places(self) -> impl Iterator<Item = f64> + 'a {
        let [first, last] = self.domain;
        let n = self.degree + 1;
        self.knots.windows(2).flat_map(move |span| {
            let (lo, hi) = match span {
                [a, b] => (a.max(first), b.min(last)),
                _ => (last, last),
            };
            let n = if hi > lo { n } else { 0 };
            (0..n).map(move |i| lo + (hi - lo) * (i as f64 + 0.5) / n as f64)
        })
    }
}

impl FlatSide {
    /// How far `p` is from the plane.
    fn off(&self, p: [f64; 3]) -> f64 {
        let ([x, y, z], [a, b, c]) = (p, self.point);
        dot([x - a, y - b, z - c], self.normal).abs()
    }

    /// Whether every one of `points` is within `tol` of the plane.
    #[must_use]
    pub fn holds(&self, points: &[[f64; 3]], tol: f64) -> bool {
        points.iter().all(|p| self.off(*p) <= tol)
    }

    /// Whether a spline face leaves the plane by more than `tol` anywhere between its knots, along
    /// `u` and `v`. `at` is its surface's point at a parameter pair, and `on_face` whether that
    /// point lies inside the face's edges, asked only of one off the plane.
    pub fn left_by(
        &self,
        [u, v]: [Along<'_>; 2],
        tol: f64,
        at: impl Fn([f64; 2]) -> Option<[f64; 3]>,
        on_face: impl Fn([f64; 3]) -> bool,
    ) -> bool {
        let vs: Vec<f64> = v.places().collect();
        u.places().any(|u| {
            vs.iter()
                .any(|v| at([u, *v]).is_some_and(|p| self.off(p) > tol && on_face(p)))
        })
    }
}

#[cfg(test)]
#[path = "narrow_bump_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
