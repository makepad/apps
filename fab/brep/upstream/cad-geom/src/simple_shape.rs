//! The simple shape (a box, a cylinder or a sphere) that best stands in for a closed triangle
//! mesh: of the shapes that hold every vertex, the one of least volume. A box is tried with its
//! sides along the mesh's principal axes of inertia and along the axes its points are given in,
//! and a cylinder along each of those six axes. A simulator collides these shapes far faster than
//! a mesh: they are a robot export's simple collision shapes. Points are `[x, y, z]`.
//!
//! The smallest circle and the smallest ball round a set of points are Welzl's (1991): the
//! points are taken in a fixed shuffled order, and each one outside the circle or ball found so
//! far is put on its edge. The shuffle keeps the expected work linear in the number of points.

use cad_mesh::Mesh;

use crate::eigen::symmetric3;
use crate::mass::closed_mesh_mass_properties;
use crate::vector::{add, cross, dot, length_squared, non_negative_sqrt, scaled, sub, unit};

/// A point this far outside a circle or a ball, as a share of its radius, counts as on it: a
/// circle through three points never leaves one of them out by rounding.
const ON_EDGE: f64 = 1e-9;

/// The axes the points are given in.
const GIVEN: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A box, a cylinder or a sphere. Lengths are whole lengths, not halves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SimpleShape {
    /// A box.
    Box {
        /// The box's centre.
        centre: [f64; 3],
        /// The directions of its sides: unit, at right angles to each other and right-handed.
        axes: [[f64; 3]; 3],
        /// The lengths of its sides along `axes`.
        size: [f64; 3],
    },
    /// A cylinder along the third of its `axes`.
    Cylinder {
        /// The cylinder's centre: the middle of its axis.
        centre: [f64; 3],
        /// Unit, at right angles to each other and right-handed: the third is the cylinder's
        /// axis.
        axes: [[f64; 3]; 3],
        /// The cylinder's radius.
        radius: f64,
        /// The cylinder's length along its axis.
        length: f64,
    },
    /// A sphere.
    Sphere {
        /// The sphere's centre.
        centre: [f64; 3],
        /// The sphere's radius.
        radius: f64,
    },
}

impl SimpleShape {
    /// The volume the shape holds.
    #[must_use]
    pub fn volume(&self) -> f64 {
        use std::f64::consts::PI;
        match *self {
            Self::Box { size, .. } => size.iter().product(),
            Self::Cylinder { radius, length, .. } => PI * radius * radius * length,
            Self::Sphere { radius, .. } => 4.0 / 3.0 * PI * radius * radius * radius,
        }
    }

    /// The shape's own frame as a row-vector placement map: its axes as the first three rows,
    /// its centre as the last. A sphere's axes are the ones its points were given in.
    #[must_use]
    pub fn frame(&self) -> [[f64; 4]; 4] {
        let (centre, axes) = match *self {
            Self::Box { centre, axes, .. } | Self::Cylinder { centre, axes, .. } => (centre, axes),
            Self::Sphere { centre, .. } => (centre, GIVEN),
        };
        let row = |[x, y, z]: [f64; 3], w: f64| [x, y, z, w];
        let [a0, a1, a2] = axes;
        [row(a0, 0.0), row(a1, 0.0), row(a2, 0.0), row(centre, 1.0)]
    }
}

/// What [`best_fit`] finds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimpleFit {
    /// The shape of least volume that holds every vertex of the mesh.
    pub shape: SimpleShape,
    /// The mesh's volume over the shape's, from 0 to 1: 1 for a mesh that fills its shape.
    pub fill: f64,
}

/// The simple shape of least volume that holds every vertex of `mesh`, and how much of it the
/// mesh fills. Each shape is convex, so holding the vertices it holds the whole mesh. `None` for
/// a mesh that is not closed (see [`closed_mesh_mass_properties`]).
#[must_use]
pub fn best_fit(mesh: &Mesh) -> Option<SimpleFit> {
    let triangles = mesh.triangle_indices();
    let mass = closed_mesh_mass_properties(&mesh.positions, triangles)?;
    // The vertices the triangles use, measured from the centre of mass, on the part's own scale.
    let mut used = vec![false; mesh.positions.len()];
    for &i in triangles.iter().flatten() {
        if let Some(u) = used.get_mut(i as usize) {
            *u = true;
        }
    }
    let points: Vec<[f64; 3]> = mesh
        .positions
        .iter()
        .zip(&used)
        .filter(|(_, u)| **u)
        .map(|(p, _)| sub((*p).into(), mass.centroid))
        .collect();
    let mut shapes = Vec::new();
    for axes in std::iter::once(GIVEN).chain(principal_axes(mass.inertia)) {
        shapes.extend(in_frame(&points, mass.centroid, axes));
    }
    if let Some((centre, radius)) = enclosing_ball(&points) {
        let centre = add(mass.centroid, centre);
        shapes.push(SimpleShape::Sphere { centre, radius });
    }
    // The first of equal volumes wins: a box before a cylinder before a sphere.
    let best = shapes
        .into_iter()
        .filter(|s| s.volume().is_finite() && s.volume() > 0.0)
        .min_by(|a, b| a.volume().total_cmp(&b.volume()))?;
    let fill = (mass.volume / best.volume()).min(1.0);
    Some(SimpleFit { shape: best, fill })
}

/// The principal axes of the inertia tensor `inertia`, as unit vectors, right-handed. `None`
/// when the eigen solver gives none. The tensor is scaled to its largest entry first, so the
/// solver's absolute test of convergence holds for a part of any size.
fn principal_axes(inertia: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let scale: f64 = inertia.iter().flatten().fold(0.0, |m, x| m.max(x.abs()));
    if !scale.is_normal() {
        return None;
    }
    let e = symmetric3(inertia.map(|row| row.map(|x| x / scale))).ok()?;
    // Column `c` of the solver's matrix is the eigenvector of its value `c`.
    let [r0, r1, r2] = e.vectors;
    let first = unit([r0[0], r1[0], r2[0]])?;
    let second = unit([r0[1], r1[1], r2[1]])?;
    let third = unit(cross(first, second))?;
    Some([first, second, third])
}

/// The least and the greatest of `points` along `a`.
fn span(points: &[[f64; 3]], a: [f64; 3]) -> (f64, f64) {
    let mut out = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in points {
        let t = dot(p, a);
        out = (out.0.min(t), out.1.max(t));
    }
    out
}

/// The point `origin + c[0] axes[0] + c[1] axes[1] + c[2] axes[2]`.
fn at(origin: [f64; 3], axes: [[f64; 3]; 3], c: [f64; 3]) -> [f64; 3] {
    let [a0, a1, a2] = axes;
    let [c0, c1, c2] = c;
    let along = add(scaled(a0, c0), scaled(a1, c1));
    add(origin, add(along, scaled(a2, c2)))
}

/// The box round `points` with its sides along `axes`, and the cylinder round them along each
/// of `axes`: the smallest circle round the points seen along the axis, as long as their span
/// along it. The points are measured from `origin`, and the shapes are placed from it.
fn in_frame(points: &[[f64; 3]], origin: [f64; 3], axes: [[f64; 3]; 3]) -> Vec<SimpleShape> {
    let [a0, a1, a2] = axes;
    let mid = |(lo, hi): (f64, f64)| (lo + hi) / 2.0;
    let (s0, s1, s2) = (span(points, a0), span(points, a1), span(points, a2));
    let mut shapes = vec![SimpleShape::Box {
        centre: at(origin, axes, [mid(s0), mid(s1), mid(s2)]),
        axes,
        size: [s0.1 - s0.0, s1.1 - s1.0, s2.1 - s2.0],
    }];
    // Each axis after the two others in turn, so each cylinder's axes stay right-handed.
    for (u, v, axis, along) in [(a0, a1, a2, s2), (a1, a2, a0, s0), (a2, a0, a1, s1)] {
        let flat: Vec<[f64; 2]> = points.iter().map(|&p| [dot(p, u), dot(p, v)]).collect();
        let Some(([cu, cv], radius)) = enclosing_circle(&flat) else {
            continue;
        };
        shapes.push(SimpleShape::Cylinder {
            centre: at(origin, [u, v, axis], [cu, cv, mid(along)]),
            axes: [u, v, axis],
            radius,
            length: along.1 - along.0,
        });
    }
    shapes
}

/// `items` in a fixed shuffled order (Fisher and Yates, with an xorshift generator of a fixed
/// seed): the same input always gives the same order.
fn shuffled<T: Copy>(items: &[T]) -> Vec<T> {
    let mut out = items.to_vec();
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in (1..out.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        // A pick from 0 to i by the high half of a 128-bit product, which needs no division.
        let j = ((u128::from(state) * (i as u128 + 1)) >> 64) as usize;
        out.swap(i, j);
    }
    out
}

/// The widest of three circles or balls.
fn widest<T: Copy>(candidates: [(T, f64); 3]) -> (T, f64) {
    let [a, b, c] = candidates;
    let wide = if a.1 >= b.1 { a } else { b };
    if wide.1 >= c.1 { wide } else { c }
}

/// The squared distance between two points in the plane.
fn distance_squared2(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    x * x + y * y
}

/// Whether the circle (centre, radius) holds `p`, to [`ON_EDGE`].
fn holds2((centre, radius): ([f64; 2], f64), p: [f64; 2]) -> bool {
    let reach = radius * (1.0 + ON_EDGE);
    distance_squared2(centre, p) <= reach * reach
}

/// The circle with `p` and `q` at the ends of a diameter.
fn circle_on(p: [f64; 2], q: [f64; 2]) -> ([f64; 2], f64) {
    let centre = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    (centre, non_negative_sqrt(distance_squared2(p, q)) / 2.0)
}

/// The circle through `p`, `q` and `s`. Three points on one line (to rounding) have none: the
/// circle on the two farthest apart, which holds the third, stands in.
fn circle_through(p: [f64; 2], q: [f64; 2], s: [f64; 2]) -> ([f64; 2], f64) {
    let (bx, by) = (q[0] - p[0], q[1] - p[1]);
    let (cx, cy) = (s[0] - p[0], s[1] - p[1]);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() <= 1e-12 * (b2 + c2) {
        return widest([circle_on(p, q), circle_on(p, s), circle_on(q, s)]);
    }
    let (ux, uy) = ((cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d);
    let radius = non_negative_sqrt(ux * ux + uy * uy);
    ([p[0] + ux, p[1] + uy], radius)
}

/// The smallest circle round `points` (Welzl): its centre and radius, the radius out to the
/// farthest point from that centre whatever the rounding. `None` for no points.
fn enclosing_circle(points: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
    let points = shuffled(points);
    let mut circle = (*points.first()?, 0.0);
    for (i, &p) in points.iter().enumerate() {
        if holds2(circle, p) {
            continue;
        }
        circle = (p, 0.0);
        for (j, &q) in points.iter().take(i).enumerate() {
            if holds2(circle, q) {
                continue;
            }
            circle = circle_on(p, q);
            for &s in points.iter().take(j) {
                if !holds2(circle, s) {
                    circle = circle_through(p, q, s);
                }
            }
        }
    }
    let mut far: f64 = 0.0;
    for &p in &points {
        far = far.max(distance_squared2(circle.0, p));
    }
    Some((circle.0, non_negative_sqrt(far)))
}

/// Whether the ball (centre, radius) holds `p`, to [`ON_EDGE`].
fn holds((centre, radius): ([f64; 3], f64), p: [f64; 3]) -> bool {
    let reach = radius * (1.0 + ON_EDGE);
    length_squared(sub(p, centre)) <= reach * reach
}

/// The ball with `p` and `q` at the ends of a diameter.
fn ball_on(p: [f64; 3], q: [f64; 3]) -> ([f64; 3], f64) {
    let radius = non_negative_sqrt(length_squared(sub(q, p))) / 2.0;
    (scaled(add(p, q), 0.5), radius)
}

/// The smallest ball with `p`, `q` and `s` on its surface: its centre is in their plane. Three
/// points on one line (to rounding) have none: the ball on the two farthest apart stands in.
fn ball_through3(p: [f64; 3], q: [f64; 3], s: [f64; 3]) -> ([f64; 3], f64) {
    let (a, b) = (sub(q, p), sub(s, p));
    let (a2, b2) = (length_squared(a), length_squared(b));
    let normal = cross(a, b);
    let n2 = length_squared(normal);
    if n2 <= 1e-24 * a2 * b2 {
        return widest([ball_on(p, q), ball_on(p, s), ball_on(q, s)]);
    }
    // From p: ((|a|² b - |b|² a) × (a × b)) / (2 |a × b|²).
    let to_centre = scaled(cross(sub(scaled(b, a2), scaled(a, b2)), normal), 0.5 / n2);
    let radius = non_negative_sqrt(length_squared(to_centre));
    (add(p, to_centre), radius)
}

/// The ball with `p`, `q`, `s` and `t` on its surface. `None` for four points in one plane (to
/// rounding), which have none.
fn ball_through4(p: [f64; 3], q: [f64; 3], s: [f64; 3], t: [f64; 3]) -> Option<([f64; 3], f64)> {
    let (a, b, c) = (sub(q, p), sub(s, p), sub(t, p));
    let (a2, b2, c2) = (length_squared(a), length_squared(b), length_squared(c));
    let det = dot(a, cross(b, c));
    if det * det <= 1e-24 * a2 * b2 * c2 {
        return None;
    }
    // From p: (|a|² (b × c) + |b|² (c × a) + |c|² (a × b)) / (2 a · (b × c)).
    let bc_ca = add(scaled(cross(b, c), a2), scaled(cross(c, a), b2));
    let to_centre = scaled(add(bc_ca, scaled(cross(a, b), c2)), 0.5 / det);
    let radius = non_negative_sqrt(length_squared(to_centre));
    Some((add(p, to_centre), radius))
}

/// The smallest ball round `points` (Welzl): its centre and radius, the radius out to the
/// farthest point from that centre whatever the rounding. `None` for no points.
fn enclosing_ball(points: &[[f64; 3]]) -> Option<([f64; 3], f64)> {
    let points = shuffled(points);
    let mut ball = (*points.first()?, 0.0);
    for (i, &p) in points.iter().enumerate() {
        if holds(ball, p) {
            continue;
        }
        ball = (p, 0.0);
        for (j, &q) in points.iter().take(i).enumerate() {
            if holds(ball, q) {
                continue;
            }
            ball = ball_on(p, q);
            for (k, &s) in points.iter().take(j).enumerate() {
                if holds(ball, s) {
                    continue;
                }
                ball = ball_through3(p, q, s);
                for &t in points.iter().take(k) {
                    if holds(ball, t) {
                        continue;
                    }
                    // Four points in one plane have no ball through them: the last pass below
                    // reaches the fourth then.
                    if let Some(through) = ball_through4(p, q, s, t) {
                        ball = through;
                    }
                }
            }
        }
    }
    let mut far: f64 = 0.0;
    for &p in &points {
        far = far.max(length_squared(sub(p, ball.0)));
    }
    Some((ball.0, non_negative_sqrt(far)))
}

#[cfg(test)]
#[path = "simple_shape_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
