//! Pure 2D CAD sketch construction geometry and analytical constraint solvers.
//!
//! Provides exact closed-form constructors for:
//! - **Circles**: Center+Radius, 2-Point (diameter), 3-Point (circumcircle), and Tangent
//!   (Apollonius solver covering LLL, LLC, LCC, CCC, and 2-tangent + cursor point).
//! - **Arcs**: 3-Point (start, end, bulge point), Center+Start+End (with continuous sweep tracking),
//!   and Tangent Arc (tangent to an existing line/circle/arc/spline at start, reaching end).
//! - **Rectangles**: Corner-to-Corner, Center-to-Corner, and 3-Point (rotated).
//! - **Polygons**: Inscribed (center to corner), Circumscribed (center to flat), and Edge.

use crate::api::{ShapeKind, SketchShape};

const MIN_RADIUS: f64 = 0.5;
const MAX_RADIUS: f64 = 50_000.0;

/// Creation method for `SketchToolKind::Circle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CircleMode {
    #[default]
    Center,
    TwoPoint,
    ThreePoint,
    Tangent,
}

impl CircleMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Center => "Center",
            Self::TwoPoint => "2-Point",
            Self::ThreePoint => "3-Point",
            Self::Tangent => "Tangent",
        }
    }
}

/// Creation method for `SketchToolKind::Arc`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArcMode {
    #[default]
    ThreePoint,
    Center,
    Tangent,
}

impl ArcMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::ThreePoint => "3-Point",
            Self::Center => "Center",
            Self::Tangent => "Tangent",
        }
    }
}

/// Creation method for `SketchToolKind::Rect`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RectMode {
    #[default]
    Corner,
    Center,
    ThreePoint,
}

impl RectMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Corner => "Corner",
            Self::Center => "Center",
            Self::ThreePoint => "3-Point",
        }
    }
}

/// Creation method for `SketchToolKind::Polygon` and `SketchToolKind::Triangle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PolyMode {
    #[default]
    Inscribed,
    Circumscribed,
    Edge,
}

impl PolyMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inscribed => "Inscribed",
            Self::Circumscribed => "Circumscribed",
            Self::Edge => "Edge",
        }
    }
}

/// Geometric primitive backing a tangent constraint picked from an existing sketch element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TangentGeom {
    /// Supporting line of a segment from `a` to `b` (2D workplane mm).
    Line { a: [f64; 2], b: [f64; 2] },
    /// Circle (or supporting circle of an Arc) with `center` and `radius` (2D workplane mm).
    Circle { center: [f64; 2], radius: f64 },
}

/// A picked or hovered tangent entity on the active sketch workplane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TangentRef {
    pub geom: TangentGeom,
    /// Point on the entity where the user clicked/hovered (2D workplane mm).
    pub pick: [f64; 2],
    /// Unit tangent direction along the entity at `pick`.
    pub tangent: [f64; 2],
    /// True when `pick` snapped to an open endpoint (so `tangent` is the preferred outward heading).
    pub at_endpoint: bool,
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn mul(a: [f64; 2], s: f64) -> [f64; 2] {
    [a[0] * s, a[1] * s]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn unit(v: [f64; 2]) -> Option<[f64; 2]> {
    let l = v[0].hypot(v[1]);
    (l > 1e-9).then_some([v[0] / l, v[1] / l])
}

/// Normalize angle in degrees into `[0, 360)`.
pub fn norm_deg_pos(deg: f64) -> f64 {
    deg.rem_euclid(360.0)
}

/// Normalize angle in degrees into `(-180, 180]`.
pub fn norm_deg_signed(deg: f64) -> f64 {
    let mut a = deg.rem_euclid(360.0);
    if a > 180.0 {
        a -= 360.0;
    }
    a
}

// ---- Circles ---------------------------------------------------------------

/// Circle defined by two opposite diameter endpoints `a` and `b`.
pub fn circle_from_2_points(a: [f64; 2], b: [f64; 2]) -> Option<([f64; 2], f64)> {
    let r = dist(a, b) * 0.5;
    if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return None;
    }
    Some(([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], r))
}

/// Exact circumcircle through three non-collinear points `a`, `b`, `c`.
pub fn circle_from_3_points(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-6 {
        return None;
    }
    let a2 = a[0] * a[0] + a[1] * a[1];
    let b2 = b[0] * b[0] + b[1] * b[1];
    let c2 = c[0] * c[0] + c[1] * c[1];
    let ux = (a2 * (b[1] - c[1]) + b2 * (c[1] - a[1]) + c2 * (a[1] - b[1])) / d;
    let uy = (a2 * (c[0] - b[0]) + b2 * (a[0] - c[0]) + c2 * (b[0] - a[0])) / d;
    let center = [ux, uy];
    let r = dist(center, a);
    if !ux.is_finite() || !uy.is_finite() || !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return None;
    }
    Some((center, r))
}

/// Construct a `SketchShape` for Circle/Ellipse under `mode` given `pts` (`[p0, p1]` or `[p0, p1, p2]`).
/// When `lock_aspect` is `false` (default), `Center` and `TwoPoint` draw free ellipses (`rx, ry`);
/// when `lock_aspect` is `true` (Shift held), they lock to exact circles (`rx == ry`).
/// `ThreePoint` always constructs the exact circumcircle through the 3 points.
pub fn circle_shape_from_points_ex(mode: CircleMode, pts: &[[f64; 2]], lock_aspect: bool) -> Option<SketchShape> {
    match (mode, pts) {
        (CircleMode::Center, [a, b]) => {
            let dx = (b[0] - a[0]).abs();
            let dy = (b[1] - a[1]).abs();
            if lock_aspect {
                let r = dx.max(dy);
                if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
                    return None;
                }
                Some(SketchShape { kind: ShapeKind::Circle, center: *a, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            } else {
                if !(MIN_RADIUS..=MAX_RADIUS).contains(&dx) || !(MIN_RADIUS..=MAX_RADIUS).contains(&dy) {
                    return None;
                }
                let size = if (dx - dy).abs() <= 1e-4 * dx.max(dy) { [dx, 0.0] } else { [dx, dy] };
                Some(SketchShape { kind: ShapeKind::Circle, center: *a, size, corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            }
        }
        (CircleMode::TwoPoint, [a, b]) => {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            if lock_aspect {
                let side = dx.abs().max(dy.abs());
                let r = side * 0.5;
                if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
                    return None;
                }
                let center = if dy.abs() < 1e-6 {
                    [(a[0] + b[0]) * 0.5, a[1]]
                } else if dx.abs() < 1e-6 {
                    [a[0], (a[1] + b[1]) * 0.5]
                } else {
                    let sx = if dx < 0.0 { -1.0 } else { 1.0 };
                    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
                    [a[0] + sx * r, a[1] + sy * r]
                };
                Some(SketchShape { kind: ShapeKind::Circle, center, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            } else {
                let rx = dx.abs() * 0.5;
                let ry = dy.abs() * 0.5;
                if !(MIN_RADIUS..=MAX_RADIUS).contains(&rx) || !(MIN_RADIUS..=MAX_RADIUS).contains(&ry) {
                    return None;
                }
                let center = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                let size = if (rx - ry).abs() <= 1e-4 * rx.max(ry) { [rx, 0.0] } else { [rx, ry] };
                Some(SketchShape { kind: ShapeKind::Circle, center, size, corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
            }
        }
        (CircleMode::ThreePoint, [a, b, c]) => {
            let (center, r) = circle_from_3_points(*a, *b, *c)?;
            Some(SketchShape { kind: ShapeKind::Circle, center, size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 })
        }
        _ => None,
    }
}

/// Construct a `SketchShape` for Circle/Ellipse under `mode` given `pts` (`[p0, p1]` or `[p0, p1, p2]`).
pub fn circle_shape_from_points(mode: CircleMode, pts: &[[f64; 2]]) -> Option<SketchShape> {
    circle_shape_from_points_ex(mode, pts, false)
}

// ---- Apollonius Tangent Circle Solver --------------------------------------

#[derive(Clone, Copy)]
enum Constraint {
    /// Unit normal `n`, signed offset `d` so `dot(n, p) = d`.
    Line { n: [f64; 2], d: f64 },
    /// Center `o`, radius `rad` (`rad == 0.0` represents a point constraint).
    Circle { o: [f64; 2], rad: f64 },
}

fn to_constraint(g: TangentGeom) -> Option<Constraint> {
    match g {
        TangentGeom::Line { a, b } => {
            let dir = unit(sub(b, a))?;
            let n = [-dir[1], dir[0]];
            Some(Constraint::Line { n, d: dot(n, a) })
        }
        TangentGeom::Circle { center, radius } => {
            Some(Constraint::Circle { o: center, rad: radius.abs() })
        }
    }
}

/// Exact contact point where a circle centered at `center` touches `geom`.
pub fn tangent_point_on(geom: TangentGeom, center: [f64; 2]) -> [f64; 2] {
    match geom {
        TangentGeom::Line { a, b } => {
            if let Some(dir) = unit(sub(b, a)) {
                let t = dot(sub(center, a), dir);
                add(a, mul(dir, t))
            } else {
                a
            }
        }
        TangentGeom::Circle { center: o, radius } => {
            if let Some(u) = unit(sub(center, o)) {
                add(o, mul(u, radius))
            } else {
                [o[0] + radius, o[1]]
            }
        }
    }
}

fn is_tangent(c: Constraint, center: [f64; 2], r: f64) -> bool {
    if !center[0].is_finite() || !center[1].is_finite() || !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return false;
    }
    let tol = 1e-2_f64.max(r * 1e-4);
    match c {
        Constraint::Line { n, d } => ((dot(n, center) - d).abs() - r).abs() <= tol,
        Constraint::Circle { o, rad } => {
            let dc = dist(center, o);
            (dc - (r + rad)).abs() <= tol || (dc - (r - rad).abs()).abs() <= tol
        }
    }
}

fn solve_quadratic(a: f64, b: f64, c: f64, out: &mut Vec<f64>) {
    if a.abs() < 1e-11 {
        if b.abs() > 1e-11 {
            out.push(-c / b);
        }
        return;
    }
    let disc = b * b - 4.0 * a * c;
    if disc < -1e-7 {
        return;
    }
    let sq = disc.max(0.0).sqrt();
    out.push((-b - sq) / (2.0 * a));
    if sq > 1e-11 {
        out.push((-b + sq) / (2.0 * a));
    }
}

/// Intersect line `dot(n, p) = d` (unit `n`) with circle `|p - o| = rad_target`.
fn intersect_line_circle(n: [f64; 2], d: f64, o: [f64; 2], rad_target: f64, out: &mut Vec<[f64; 2]>) {
    if rad_target < 0.0 {
        return;
    }
    let signed = d - dot(n, o);
    let h2 = rad_target * rad_target - signed * signed;
    if h2 < -1e-6 {
        return;
    }
    let base = add(o, mul(n, signed));
    let u = [-n[1], n[0]];
    let h = h2.max(0.0).sqrt();
    out.push(add(base, mul(u, h)));
    if h > 1e-9 {
        out.push(sub(base, mul(u, h)));
    }
}

/// Solve `a1*x + b1*y = k1 + m1*r` and `a2*x + b2*y = k2 + m2*r` together with
/// `|c - o|² = (r + s*rad)²`, pushing valid `(center, r)` candidates.
#[allow(clippy::too_many_arguments)]
fn solve_two_linear_and_circle(
    a1: f64, b1: f64, k1: f64, m1: f64,
    a2: f64, b2: f64, k2: f64, m2: f64,
    o: [f64; 2], rad: f64, s: f64,
    out: &mut Vec<([f64; 2], f64)>,
) {
    let det = a1 * b2 - a2 * b1;
    if det.abs() > 1e-9 {
        let x0 = (k1 * b2 - k2 * b1) / det;
        let x1 = (m1 * b2 - m2 * b1) / det;
        let y0 = (a1 * k2 - a2 * k1) / det;
        let y1 = (a1 * m2 - a2 * m1) / det;
        let dx0 = x0 - o[0];
        let dy0 = y0 - o[1];
        let qa = x1 * x1 + y1 * y1 - 1.0;
        let qb = 2.0 * (dx0 * x1 + dy0 * y1 - s * rad);
        let qc = dx0 * dx0 + dy0 * dy0 - rad * rad;
        let mut rs = Vec::with_capacity(2);
        solve_quadratic(qa, qb, qc, &mut rs);
        for r in rs {
            if (MIN_RADIUS..=MAX_RADIUS).contains(&r) {
                out.push(([x0 + x1 * r, y0 + y1 * r], r));
            }
        }
        return;
    }
    // Parallel linear equations in (x, y): normalize row 1 and eliminate (x, y) to solve for r directly.
    let len1 = a1.hypot(b1);
    let len2 = a2.hypot(b2);
    if len1 < 1e-9 || len2 < 1e-9 {
        return;
    }
    let n1 = [a1 / len1, b1 / len1];
    let k1n = k1 / len1;
    let m1n = m1 / len1;
    let sign = if a1 * a2 + b1 * b2 >= 0.0 { 1.0 } else { -1.0 };
    let k2n = sign * k2 / len2;
    let m2n = sign * m2 / len2;
    let dm = m1n - m2n;
    if dm.abs() < 1e-9 {
        return;
    }
    let r = (k2n - k1n) / dm;
    if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return;
    }
    let d_line = k1n + m1n * r;
    let target = (r + s * rad).abs();
    let mut pts = Vec::with_capacity(2);
    intersect_line_circle(n1, d_line, o, target, &mut pts);
    for c in pts {
        out.push((c, r));
    }
}

fn solve_apollonius_raw(constraints: [Constraint; 3]) -> Vec<([f64; 2], f64)> {
    let mut lines = Vec::with_capacity(3);
    let mut circles = Vec::with_capacity(3);
    for c in constraints {
        match c {
            Constraint::Line { n, d } => lines.push((n, d)),
            Constraint::Circle { o, rad } => circles.push((o, rad)),
        }
    }
    let mut raw = Vec::new();
    match (lines.len(), circles.len()) {
        // LLL: 3x3 linear system for each sign tuple.
        (3, 0) => {
            let [(n0, d0), (n1, d1), (n2, d2)] = [lines[0], lines[1], lines[2]];
            for s0 in [-1.0_f64, 1.0] {
                for s1 in [-1.0_f64, 1.0] {
                    for s2 in [-1.0_f64, 1.0] {
                        let det = n0[0] * (n1[1] * (-s2) - (-s1) * n2[1])
                            - n0[1] * (n1[0] * (-s2) - (-s1) * n2[0])
                            + (-s0) * (n1[0] * n2[1] - n1[1] * n2[0]);
                        if det.abs() < 1e-9 {
                            continue;
                        }
                        let dx = d0 * (n1[1] * (-s2) - (-s1) * n2[1])
                            - n0[1] * (d1 * (-s2) - (-s1) * d2)
                            + (-s0) * (d1 * n2[1] - n1[1] * d2);
                        let dy = n0[0] * (d1 * (-s2) - (-s1) * d2)
                            - d0 * (n1[0] * (-s2) - (-s1) * n2[0])
                            + (-s0) * (n1[0] * d2 - d1 * n2[0]);
                        let dr = n0[0] * (n1[1] * d2 - d1 * n2[1])
                            - n0[1] * (n1[0] * d2 - d1 * n2[0])
                            + d0 * (n1[0] * n2[1] - n1[1] * n2[0]);
                        let r = dr / det;
                        if (MIN_RADIUS..=MAX_RADIUS).contains(&r) {
                            raw.push(([dx / det, dy / det], r));
                        }
                    }
                }
            }
        }
        // LLC (and LLP when rad == 0)
        (2, 1) => {
            let [(n0, d0), (n1, d1)] = [lines[0], lines[1]];
            let (o2, r2) = circles[0];
            let s2_list: &[f64] = if r2 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            for s0 in [-1.0_f64, 1.0] {
                for s1 in [-1.0_f64, 1.0] {
                    for &s2 in s2_list {
                        solve_two_linear_and_circle(
                            n0[0], n0[1], d0, s0,
                            n1[0], n1[1], d1, s1,
                            o2, r2, s2,
                            &mut raw,
                        );
                    }
                }
            }
        }
        // LCC (and LCP when one rad == 0)
        (1, 2) => {
            let (n0, d0) = lines[0];
            let [(o1, r1), (o2, r2)] = [circles[0], circles[1]];
            let s1_list: &[f64] = if r1 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            let s2_list: &[f64] = if r2 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            let o1_2 = o1[0] * o1[0] + o1[1] * o1[1];
            let o2_2 = o2[0] * o2[0] + o2[1] * o2[1];
            let a2 = 2.0 * (o2[0] - o1[0]);
            let b2 = 2.0 * (o2[1] - o1[1]);
            let k2 = (o2_2 - o1_2) - (r2 * r2 - r1 * r1);
            for s0 in [-1.0_f64, 1.0] {
                for &s1 in s1_list {
                    for &s2 in s2_list {
                        let m2 = 2.0 * (s1 * r1 - s2 * r2);
                        solve_two_linear_and_circle(
                            n0[0], n0[1], d0, s0,
                            a2, b2, k2, m2,
                            o1, r1, s1,
                            &mut raw,
                        );
                    }
                }
            }
        }
        // CCC (and CCP when one rad == 0)
        (0, 3) => {
            let [(o0, r0), (o1, r1), (o2, r2)] = [circles[0], circles[1], circles[2]];
            let s0_list: &[f64] = if r0 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            let s1_list: &[f64] = if r1 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            let s2_list: &[f64] = if r2 < 1e-9 { &[1.0] } else { &[-1.0, 1.0] };
            let o0_2 = o0[0] * o0[0] + o0[1] * o0[1];
            let o1_2 = o1[0] * o1[0] + o1[1] * o1[1];
            let o2_2 = o2[0] * o2[0] + o2[1] * o2[1];
            let a1 = 2.0 * (o1[0] - o0[0]);
            let b1 = 2.0 * (o1[1] - o0[1]);
            let k1 = (o1_2 - o0_2) - (r1 * r1 - r0 * r0);
            let a2 = 2.0 * (o2[0] - o0[0]);
            let b2 = 2.0 * (o2[1] - o0[1]);
            let k2 = (o2_2 - o0_2) - (r2 * r2 - r0 * r0);
            for &s0 in s0_list {
                for &s1 in s1_list {
                    let m1 = 2.0 * (s0 * r0 - s1 * r1);
                    for &s2 in s2_list {
                        let m2 = 2.0 * (s0 * r0 - s2 * r2);
                        solve_two_linear_and_circle(
                            a1, b1, k1, m1,
                            a2, b2, k2, m2,
                            o0, r0, s0,
                            &mut raw,
                        );
                    }
                }
            }
        }
        _ => {}
    }
    raw.into_iter()
        .filter(|&(c, r)| constraints.iter().all(|&con| is_tangent(con, c, r)))
        .collect()
}

/// Solve the circle tangent to three sketch entities (`t1`, `t2`, `t3`), choosing the solution
/// whose tangent points best match where the user clicked (`pick`) and `cursor`.
pub fn circle_tangent_3(
    t1: &TangentRef,
    t2: &TangentRef,
    t3: &TangentRef,
    cursor: [f64; 2],
) -> Option<([f64; 2], f64)> {
    let cs = [to_constraint(t1.geom)?, to_constraint(t2.geom)?, to_constraint(t3.geom)?];
    let refs = [t1, t2, t3];
    let cands = solve_apollonius_raw(cs);
    cands
        .into_iter()
        .min_by(|&(c_a, r_a), &(c_b, r_b)| {
            let score = |center: [f64; 2], r: f64| -> f64 {
                let contact_err: f64 = refs
                    .iter()
                    .map(|tr| dist(tangent_point_on(tr.geom, center), tr.pick))
                    .sum();
                contact_err + dist(center, cursor) * 0.05 + r * 0.02
            };
            score(c_a, r_a).total_cmp(&score(c_b, r_b))
        })
}

/// Solve the circle tangent to two sketch entities (`t1`, `t2`) passing through `cursor`
/// (with parallel-line fallback that keeps the circle centered on the midline nearest `cursor`).
pub fn circle_tangent_2_point(
    t1: &TangentRef,
    t2: &TangentRef,
    cursor: [f64; 2],
) -> Option<([f64; 2], f64)> {
    let c1 = to_constraint(t1.geom)?;
    let c2 = to_constraint(t2.geom)?;
    // Special case: two parallel lines -> unique radius = half gap, slide smoothly along midline.
    if let (Constraint::Line { n: n1, d: d1 }, Constraint::Line { n: n2, d: d2 }) = (c1, c2) {
        if (n1[0] * n2[1] - n1[1] * n2[0]).abs() < 1e-6 {
            let d2_aligned = if dot(n1, n2) >= 0.0 { d2 } else { -d2 };
            let r = (d2_aligned - d1).abs() * 0.5;
            if (MIN_RADIUS..=MAX_RADIUS).contains(&r) {
                let d_mid = (d1 + d2_aligned) * 0.5;
                let u = [-n1[1], n1[0]];
                let along = dot(cursor, u);
                let center = add(mul(n1, d_mid), mul(u, along));
                return Some((center, r));
            }
        }
    }
    let pt_constraint = Constraint::Circle { o: cursor, rad: 0.0 };
    let cands = solve_apollonius_raw([c1, c2, pt_constraint]);
    cands
        .into_iter()
        .min_by(|&(c_a, r_a), &(c_b, r_b)| {
            let score = |center: [f64; 2], r: f64| -> f64 {
                let e1 = dist(tangent_point_on(t1.geom, center), t1.pick);
                let e2 = dist(tangent_point_on(t2.geom, center), t2.pick);
                e1 + e2 + r * 0.25
            };
            score(c_a, r_a).total_cmp(&score(c_b, r_b))
        })
}

// ---- Arcs ------------------------------------------------------------------

/// 3-Point Arc: starts at `start`, ends at `end`, and passes through `through`.
pub fn arc_from_3_points(start: [f64; 2], end: [f64; 2], through: [f64; 2]) -> Option<SketchShape> {
    let (center, r) = circle_from_3_points(start, through, end)?;
    let a0 = norm_deg_pos((start[1] - center[1]).atan2(start[0] - center[0]).to_degrees());
    let am = norm_deg_pos((through[1] - center[1]).atan2(through[0] - center[0]).to_degrees());
    let a1 = norm_deg_pos((end[1] - center[1]).atan2(end[0] - center[0]).to_degrees());
    let ccw_end = norm_deg_pos(a1 - a0);
    let ccw_mid = norm_deg_pos(am - a0);
    let sweep = if ccw_mid > 1e-6 && ccw_mid < ccw_end - 1e-6 {
        ccw_end
    } else {
        -(360.0 - ccw_end)
    };
    if sweep.abs() < 1.0 || sweep.abs() > 359.0 {
        return None;
    }
    Some(SketchShape {
        kind: ShapeKind::Arc,
        center,
        size: [r, sweep],
        corner: 0.0,
        sides: 0,
        turn: a0,
        height: 0.0,
    })
}

/// Center-Start-End Arc: centered at `center`, starting at `start`, sweeping toward `end_dir`.
/// `prev_sweep` tracks cumulative signed sweep from the prior mouse move so the user can smoothly
/// sweep either CCW or CW and cross past 180° up to 359° without jumping.
pub fn arc_from_center(
    center: [f64; 2],
    start: [f64; 2],
    end_dir: [f64; 2],
    prev_sweep: Option<f64>,
) -> Option<SketchShape> {
    let r = dist(center, start);
    if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return None;
    }
    if dist(center, end_dir) < 0.2 {
        return None;
    }
    let a0 = norm_deg_pos((start[1] - center[1]).atan2(start[0] - center[0]).to_degrees());
    let a1 = norm_deg_pos((end_dir[1] - center[1]).atan2(end_dir[0] - center[0]).to_degrees());
    let raw_signed = norm_deg_signed(a1 - a0);
    let sweep = if let Some(prev) = prev_sweep {
        let delta = norm_deg_signed(a1 - (a0 + prev));
        (prev + delta).clamp(-359.0, 359.0)
    } else {
        raw_signed
    };
    if sweep.abs() < 1.0 {
        return None;
    }
    Some(SketchShape {
        kind: ShapeKind::Arc,
        center,
        size: [r, sweep],
        corner: 0.0,
        sides: 0,
        turn: a0,
        height: 0.0,
    })
}

/// Tangent Arc: starts at `tref.pick`, leaves tangent to `tref.tangent`, and ends at `end`.
pub fn arc_from_tangent(tref: &TangentRef, end: [f64; 2]) -> Option<SketchShape> {
    let start = tref.pick;
    let d = sub(end, start);
    let chord2 = dot(d, d);
    if chord2 < 1.0 {
        return None;
    }
    let mut tan = unit(tref.tangent)?;
    // When picked in the interior of a line/curve rather than at a free endpoint, flip the
    // tangent direction to head toward `end` so the user can arc cleanly to either side.
    if !tref.at_endpoint && dot(d, tan) < 0.0 {
        tan = [-tan[0], -tan[1]];
    }
    let normal = [-tan[1], tan[0]];
    let denom = 2.0 * dot(d, normal);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = chord2 / denom;
    let r = t.abs();
    if !(MIN_RADIUS..=MAX_RADIUS).contains(&r) {
        return None;
    }
    let center = add(start, mul(normal, t));
    let a0 = norm_deg_pos((start[1] - center[1]).atan2(start[0] - center[0]).to_degrees());
    let a1 = norm_deg_pos((end[1] - center[1]).atan2(end[0] - center[0]).to_degrees());
    let sweep = if t > 0.0 {
        // Center is on +normal (left of `tan`), so departing along +`tan` sweeps CCW.
        norm_deg_pos(a1 - a0)
    } else {
        // Center is on -normal (right of `tan`), so departing along +`tan` sweeps CW.
        -norm_deg_pos(a0 - a1)
    };
    if sweep.abs() < 1.0 || sweep.abs() > 359.0 {
        return None;
    }
    Some(SketchShape {
        kind: ShapeKind::Arc,
        center,
        size: [r, sweep],
        corner: 0.0,
        sides: 0,
        turn: a0,
        height: 0.0,
    })
}

// ---- Rectangles & Polygons -------------------------------------------------

/// Construct a `SketchShape` for Rectangle/Square under `mode`.
/// When `lock_aspect` is `true` (Shift held), locks width == height (square).
pub fn rect_shape_from_points_ex(mode: RectMode, pts: &[[f64; 2]], lock_aspect: bool) -> Option<SketchShape> {
    match (mode, pts) {
        (RectMode::Corner, [a, b]) => {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            if lock_aspect {
                let side = dx.abs().max(dy.abs());
                let sx = if dx < 0.0 { -1.0 } else { 1.0 };
                let sy = if dy < 0.0 { -1.0 } else { 1.0 };
                (side >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Rect,
                    center: [a[0] + sx * side * 0.5, a[1] + sy * side * 0.5],
                    size: [side, side],
                    corner: 0.0,
                    sides: 4,
                    turn: 0.0,
                    height: 0.0,
                })
            } else {
                let (w, h) = (dx.abs(), dy.abs());
                (w >= 1.0 && h >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Rect,
                    center: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
                    size: [w, h],
                    corner: 0.0,
                    sides: 4,
                    turn: 0.0,
                    height: 0.0,
                })
            }
        }
        (RectMode::Center, [c, corner]) => {
            let (dx, dy) = ((corner[0] - c[0]).abs(), (corner[1] - c[1]).abs());
            if lock_aspect {
                let side = dx.max(dy) * 2.0;
                (side >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Rect,
                    center: *c,
                    size: [side, side],
                    corner: 0.0,
                    sides: 4,
                    turn: 0.0,
                    height: 0.0,
                })
            } else {
                let (w, h) = (dx * 2.0, dy * 2.0);
                (w >= 1.0 && h >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Rect,
                    center: *c,
                    size: [w, h],
                    corner: 0.0,
                    sides: 4,
                    turn: 0.0,
                    height: 0.0,
                })
            }
        }
        (RectMode::ThreePoint, [p0, p1, p2]) => {
            let edge = sub(*p1, *p0);
            let w = edge[0].hypot(edge[1]);
            if w < 1.0 {
                return None;
            }
            let u = [edge[0] / w, edge[1] / w];
            let v = [-u[1], u[0]];
            let raw_signed_h = dot(sub(*p2, *p0), v);
            let (h, signed_h) = if lock_aspect {
                (w, if raw_signed_h < 0.0 { -w } else { w })
            } else {
                let h = raw_signed_h.abs();
                if h < 1.0 {
                    return None;
                }
                (h, raw_signed_h)
            };
            let mid_edge = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5];
            let center = add(mid_edge, mul(v, signed_h * 0.5));
            let turn = u[1].atan2(u[0]).to_degrees();
            Some(SketchShape {
                kind: ShapeKind::Rect,
                center,
                size: [w, h],
                corner: 0.0,
                sides: 4,
                turn,
                height: 0.0,
            })
        }
        _ => None,
    }
}

/// Construct a `SketchShape` for Rectangle under `mode`.
pub fn rect_shape_from_points(mode: RectMode, pts: &[[f64; 2]]) -> Option<SketchShape> {
    rect_shape_from_points_ex(mode, pts, false)
}

/// Construct a `SketchShape` for Polygon / Triangle under `mode`.
/// In `Inscribed` mode: draws a free-aspect polygon (`rx, ry`) by default, and locks to a regular
/// polygon (`rx == ry`) when `lock_aspect` is `true` (Shift held).
pub fn poly_shape_from_points_ex(mode: PolyMode, sides: u32, pts: &[[f64; 2]], lock_aspect: bool) -> Option<SketchShape> {
    let n = sides.max(3);
    let [a, b] = pts else { return None };
    match mode {
        PolyMode::Inscribed => {
            let dx = (b[0] - a[0]).abs();
            let dy = (b[1] - a[1]).abs();
            if lock_aspect {
                let r = dx.max(dy);
                (r >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Polygon,
                    center: *a,
                    size: [r, 0.0],
                    corner: 0.0,
                    sides: n,
                    turn: 0.0,
                    height: 0.0,
                })
            } else {
                let size = if (dx - dy).abs() <= 1e-4 * dx.max(dy) { [dx, 0.0] } else { [dx, dy] };
                (dx >= 1.0 && dy >= 1.0).then_some(SketchShape {
                    kind: ShapeKind::Polygon,
                    center: *a,
                    size,
                    corner: 0.0,
                    sides: n,
                    turn: 0.0,
                    height: 0.0,
                })
            }
        }
        PolyMode::Circumscribed => {
            let r_in = dist(*a, *b);
            if r_in < 1.0 {
                return None;
            }
            let half = std::f64::consts::PI / n as f64;
            let r_out = r_in / half.cos();
            let dir_deg = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
            // Align flat midpoint with the cursor vector (vertex 0 sits at +90° + turn).
            let turn = norm_deg_signed(dir_deg - 90.0 + 180.0 / n as f64);
            Some(SketchShape {
                kind: ShapeKind::Polygon,
                center: *a,
                size: [r_out, 0.0],
                corner: 0.0,
                sides: n,
                turn,
                height: 0.0,
            })
        }
        PolyMode::Edge => {
            let edge = sub(*b, *a);
            let len = edge[0].hypot(edge[1]);
            if len < 1.0 {
                return None;
            }
            let u = [edge[0] / len, edge[1] / len];
            let v = [-u[1], u[0]];
            let half = std::f64::consts::PI / n as f64;
            let r = len / (2.0 * half.sin());
            let apothem = len / (2.0 * half.tan());
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            let center = add(mid, mul(v, apothem));
            let a0_deg = (a[1] - center[1]).atan2(a[0] - center[0]).to_degrees();
            // `SketchShape::outline` places vertex 0 at angle `90° + turn`.
            let turn = norm_deg_signed(a0_deg - 90.0);
            Some(SketchShape {
                kind: ShapeKind::Polygon,
                center,
                size: [r, 0.0],
                corner: 0.0,
                sides: n,
                turn,
                height: 0.0,
            })
        }
    }
}

/// Construct a `SketchShape` for Polygon / Triangle under `mode`.
pub fn poly_shape_from_points(mode: PolyMode, sides: u32, pts: &[[f64; 2]]) -> Option<SketchShape> {
    poly_shape_from_points_ex(mode, sides, pts, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn circle_two_point_and_three_point_exact() {
        let (c2, r2) = circle_from_2_points([10.0, 20.0], [50.0, 20.0]).unwrap();
        assert!(approx(c2[0], 30.0, 1e-6) && approx(c2[1], 20.0, 1e-6) && approx(r2, 20.0, 1e-6));

        let (c3, r3) = circle_from_3_points([10.0, 0.0], [0.0, 10.0], [-10.0, 0.0]).unwrap();
        assert!(approx(c3[0], 0.0, 1e-6) && approx(c3[1], 0.0, 1e-6) && approx(r3, 10.0, 1e-6));
        assert!(circle_from_3_points([0.0, 0.0], [5.0, 5.0], [10.0, 10.0]).is_none(), "collinear");
    }

    #[test]
    fn tangent_circle_lll_incircle_and_parallel_lines() {
        // Right triangle with legs 30 and 40 (hypotenuse 50): inradius = (30+40-50)/2 = 10 at (10, 10).
        let l1 = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [30.0, 0.0] }, pick: [10.0, 0.0], tangent: [1.0, 0.0], at_endpoint: false };
        let l2 = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [0.0, 40.0] }, pick: [0.0, 10.0], tangent: [0.0, 1.0], at_endpoint: false };
        let l3 = TangentRef { geom: TangentGeom::Line { a: [30.0, 0.0], b: [0.0, 40.0] }, pick: [18.0, 16.0], tangent: [-0.6, 0.8], at_endpoint: false };
        let (c, r) = circle_tangent_3(&l1, &l2, &l3, [12.0, 12.0]).expect("incircle");
        assert!(approx(c[0], 10.0, 1e-3) && approx(c[1], 10.0, 1e-3) && approx(r, 10.0, 1e-3), "got {c:?} r={r}");

        // Parallel horizontal lines y=0 and y=20 with transversal x=0 -> r=10 at (10, 10).
        let p1 = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [50.0, 0.0] }, pick: [10.0, 0.0], tangent: [1.0, 0.0], at_endpoint: false };
        let p2 = TangentRef { geom: TangentGeom::Line { a: [0.0, 20.0], b: [50.0, 20.0] }, pick: [10.0, 20.0], tangent: [1.0, 0.0], at_endpoint: false };
        let p3 = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [0.0, 20.0] }, pick: [0.0, 10.0], tangent: [0.0, 1.0], at_endpoint: false };
        let (cp, rp) = circle_tangent_3(&p1, &p2, &p3, [12.0, 10.0]).expect("parallel+transversal");
        assert!(approx(cp[0], 10.0, 1e-3) && approx(cp[1], 10.0, 1e-3) && approx(rp, 10.0, 1e-3), "got {cp:?} r={rp}");
    }

    #[test]
    fn tangent_circle_llc_lcc_ccc_and_two_tangent_point() {
        // CCC: three circles of radius 10 at vertices of an equilateral triangle of side 20
        // (touching each other): inner Soddy circle at centroid with r = 20/sqrt(3) - 10 ≈ 1.547.
        let s3 = 3.0_f64.sqrt();
        let c1 = TangentRef { geom: TangentGeom::Circle { center: [0.0, 0.0], radius: 10.0 }, pick: [5.0, 3.0], tangent: [0.0, 1.0], at_endpoint: false };
        let c2 = TangentRef { geom: TangentGeom::Circle { center: [20.0, 0.0], radius: 10.0 }, pick: [15.0, 3.0], tangent: [0.0, 1.0], at_endpoint: false };
        let c3 = TangentRef { geom: TangentGeom::Circle { center: [10.0, 10.0 * s3], radius: 10.0 }, pick: [10.0, 10.0 * s3 - 9.0], tangent: [1.0, 0.0], at_endpoint: false };
        let (cc, rc) = circle_tangent_3(&c1, &c2, &c3, [10.0, 10.0 / s3]).expect("CCC Soddy circle");
        let want_r = 20.0 / s3 - 10.0;
        assert!(approx(cc[0], 10.0, 1e-2) && approx(cc[1], 10.0 / s3, 1e-2) && approx(rc, want_r, 1e-2), "got {cc:?} r={rc} want r={want_r}");

        // LLC: two perpendicular lines x=0, y=0 and circle at (30, 30) r=10
        let lx = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [40.0, 0.0] }, pick: [15.0, 0.0], tangent: [1.0, 0.0], at_endpoint: false };
        let ly = TangentRef { geom: TangentGeom::Line { a: [0.0, 0.0], b: [0.0, 40.0] }, pick: [0.0, 15.0], tangent: [0.0, 1.0], at_endpoint: false };
        let circ = TangentRef { geom: TangentGeom::Circle { center: [30.0, 30.0], radius: 10.0 }, pick: [23.0, 23.0], tangent: [-0.7, 0.7], at_endpoint: false };
        let (cllc, rllc) = circle_tangent_3(&lx, &ly, &circ, [15.0, 15.0]).expect("LLC");
        assert!(approx(cllc[0], rllc, 1e-2) && approx(cllc[1], rllc, 1e-2));
        assert!(approx(dist(cllc, [30.0, 30.0]), rllc + 10.0, 1e-2));

        // 2-Tangent + Cursor point: tangent to x=0 and y=0 passing through (10, 0) / (20, 10)
        let (c2p, r2p) = circle_tangent_2_point(&lx, &ly, [20.0, 10.0]).expect("LLP");
        assert!(approx(c2p[0], r2p, 1e-2) && approx(c2p[1], r2p, 1e-2));
        assert!(approx(dist(c2p, [20.0, 10.0]), r2p, 1e-2));
    }

    #[test]
    fn arcs_three_point_center_and_tangent_exact() {
        // 3-Point semicircular arc from (10, 0) to (-10, 0) through (0, 10) -> CCW +180°
        let a3 = arc_from_3_points([10.0, 0.0], [-10.0, 0.0], [0.0, 10.0]).unwrap();
        assert!(approx(a3.center[0], 0.0, 1e-5) && approx(a3.center[1], 0.0, 1e-5));
        assert!(approx(a3.size[0], 10.0, 1e-5) && approx(a3.size[1], 180.0, 1e-3));

        // Passing through (0, -10) sweeps CW -180°
        let a3_cw = arc_from_3_points([10.0, 0.0], [-10.0, 0.0], [0.0, -10.0]).unwrap();
        assert!(approx(a3_cw.size[1], -180.0, 1e-3));

        // Center arc crossing past 180° smoothly using prev_sweep
        let ac1 = arc_from_center([0.0, 0.0], [10.0, 0.0], [-8.0, 6.0], None).unwrap();
        assert!(ac1.size[1] > 120.0 && ac1.size[1] < 160.0);
        let ac2 = arc_from_center([0.0, 0.0], [10.0, 0.0], [-8.0, -6.0], Some(ac1.size[1])).unwrap();
        assert!(ac2.size[1] > 200.0 && ac2.size[1] < 240.0, "swept smoothly past 180°: {}", ac2.size[1]);

        // Tangent arc from (0, 0) heading +X to (10, 10) -> center (0, 10), r=10, sweep +90°
        let tref = TangentRef { geom: TangentGeom::Line { a: [-20.0, 0.0], b: [0.0, 0.0] }, pick: [0.0, 0.0], tangent: [1.0, 0.0], at_endpoint: true };
        let at = arc_from_tangent(&tref, [10.0, 10.0]).unwrap();
        assert!(approx(at.center[0], 0.0, 1e-4) && approx(at.center[1], 10.0, 1e-4));
        assert!(approx(at.size[0], 10.0, 1e-4) && approx(at.size[1], 90.0, 1e-3), "got {at:?}");
    }

    #[test]
    fn rect_center_three_point_and_poly_modes() {
        let rc = rect_shape_from_points(RectMode::Center, &[[10.0, 20.0], [25.0, 30.0]]).unwrap();
        assert_eq!(rc.center, [10.0, 20.0]);
        assert_eq!(rc.size, [30.0, 20.0]);

        let r3 = rect_shape_from_points(RectMode::ThreePoint, &[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0]]).unwrap();
        assert!(approx(r3.center[0], 10.0, 1e-5) && approx(r3.center[1], 5.0, 1e-5));
        assert!(approx(r3.size[0], 20.0, 1e-5) && approx(r3.size[1], 10.0, 1e-5) && approx(r3.turn, 0.0, 1e-5));

        // Edge hexagon on (0,0)->(10,0): every edge is length 10 and outline visits (0,0) and (10,0).
        let hex = poly_shape_from_points(PolyMode::Edge, 6, &[[0.0, 0.0], [10.0, 0.0]]).unwrap();
        let (pts, _) = hex.outline();
        assert_eq!(pts.len(), 6);
        assert!(pts.iter().any(|p| dist(*p, [0.0, 0.0]) < 1e-4));
        assert!(pts.iter().any(|p| dist(*p, [10.0, 0.0]) < 1e-4));
    }

    #[test]
    fn free_aspect_default_and_shift_lock_aspect_for_circle_rect_polygon() {
        // Circle/Ellipse Center: default is ellipse (rx, ry); lock_aspect=true is exact circle.
        let ell = circle_shape_from_points_ex(CircleMode::Center, &[[10.0, 20.0], [40.0, 35.0]], false).unwrap();
        assert!(!ell.is_circular() && ell.radii() == (30.0, 15.0) && ell.center == [10.0, 20.0]);
        let circ = circle_shape_from_points_ex(CircleMode::Center, &[[10.0, 20.0], [40.0, 35.0]], true).unwrap();
        assert!(circ.is_circular() && circ.radii() == (30.0, 30.0) && circ.center == [10.0, 20.0]);

        // Circle/Ellipse TwoPoint: default is bounding ellipse; lock_aspect=true is exact circle pinned at a.
        let ell2 = circle_shape_from_points_ex(CircleMode::TwoPoint, &[[0.0, 0.0], [40.0, 20.0]], false).unwrap();
        assert!(!ell2.is_circular() && ell2.center == [20.0, 10.0] && ell2.radii() == (20.0, 10.0));
        let circ2 = circle_shape_from_points_ex(CircleMode::TwoPoint, &[[0.0, 0.0], [40.0, 20.0]], true).unwrap();
        assert!(circ2.is_circular() && circ2.center == [20.0, 20.0] && circ2.radii() == (20.0, 20.0));

        // Rect Corner / Center / ThreePoint: default free rect; lock_aspect=true is exact square.
        let r_free = rect_shape_from_points_ex(RectMode::Corner, &[[10.0, 10.0], [50.0, 30.0]], false).unwrap();
        assert_eq!(r_free.size, [40.0, 20.0]);
        let r_sq = rect_shape_from_points_ex(RectMode::Corner, &[[10.0, 10.0], [50.0, 30.0]], true).unwrap();
        assert_eq!(r_sq.size, [40.0, 40.0]);
        assert_eq!(r_sq.center, [30.0, 30.0]);

        let rc_sq = rect_shape_from_points_ex(RectMode::Center, &[[10.0, 20.0], [25.0, 28.0]], true).unwrap();
        assert_eq!(rc_sq.size, [30.0, 30.0]);
        assert_eq!(rc_sq.center, [10.0, 20.0]);

        let r3_sq = rect_shape_from_points_ex(RectMode::ThreePoint, &[[0.0, 0.0], [20.0, 0.0], [20.0, 8.0]], true).unwrap();
        assert!(approx(r3_sq.size[0], 20.0, 1e-5) && approx(r3_sq.size[1], 20.0, 1e-5));

        // Polygon Inscribed: default elliptical polygon; lock_aspect=true is regular polygon.
        let p_free = poly_shape_from_points_ex(PolyMode::Inscribed, 6, &[[0.0, 0.0], [24.0, 12.0]], false).unwrap();
        assert!(!p_free.is_circular() && p_free.radii() == (24.0, 12.0));
        let p_reg = poly_shape_from_points_ex(PolyMode::Inscribed, 6, &[[0.0, 0.0], [24.0, 12.0]], true).unwrap();
        assert!(p_reg.is_circular() && p_reg.radii() == (24.0, 24.0));
    }
}
