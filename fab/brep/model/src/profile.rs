//! Sketches as exact kernel curves: lines and arcs stay lines and arcs.

use crate::guard::BrepError;
use makepad_csg_brep::curve::curve::Curve;
use makepad_csg_brep::geom::axis2_placement::Axis2Placement;
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::math::{Point3, Vec3};
use makepad_csg_brep::nurbs::b_spline_curve::p1::NurbCircleParam;
use makepad_csg_brep::nurbs::b_spline_curve::BSplineCurve;
use makepad_csg_brep::nurbs::math::CPoint;
use makepad_csg_brep::primitive::api_curves;
use makepad_csg_cad::{Seg, Shape, Sketch};

type P2 = [f64; 2];

/// A sketch plane: where sketch (u, v) lands in the model.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
}

impl Frame {
    pub fn at(&self, p: P2) -> Point3 {
        let o = self.origin;
        Point3::new(
            o[0] + self.u[0] * p[0] + self.v[0] * p[1],
            o[1] + self.u[1] * p[0] + self.v[1] * p[1],
            o[2] + self.u[2] * p[0] + self.v[2] * p[1],
        )
    }
    fn dir(a: [f64; 3]) -> Vec3 {
        Vec3::new(a[0], a[1], a[2])
    }
}

fn input(message: impl Into<String>) -> BrepError {
    BrepError::Input(message.into())
}

fn line(f: &Frame, a: P2, b: P2) -> Result<Curve, BrepError> {
    Ok(Curve::from(api_curves::create_line_segment(f.at(a), f.at(b))?))
}

/// The arc about `c` from angle `a0` to `a1` degrees, counter-clockwise when `a1 > a0`.
fn arc(k: &Kernel, f: &Frame, c: P2, r: f64, a0: f64, a1: f64) -> Result<Curve, BrepError> {
    if r <= 0.0 {
        return Err(input("an arc needs a positive radius"));
    }
    let (lo, hi, reversed) = if a1 >= a0 { (a0, a1, false) } else { (a1, a0, true) };
    let frame = Axis2Placement::new(f.at(c), Frame::dir(f.u), Frame::dir(f.v));
    let curve = BSplineCurve::create_circle_segment(3, &frame, r, lo, hi, NurbCircleParam::Quadratic)?;
    let mut curve = Curve::from(curve);
    if reversed {
        let interval = curve.natural_interval();
        curve.reverse_parameterization(k, &interval)?;
    }
    Ok(curve)
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(a: P2) -> f64 {
    a[0].hypot(a[1])
}

fn deg(a: P2) -> f64 {
    a[1].atan2(a[0]).to_degrees()
}

/// The circle through three points.
fn circumcircle(a: P2, b: P2, c: P2) -> Result<(P2, f64), BrepError> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-12 {
        return Err(input("an arc's three points are in line"));
    }
    let s = |p: P2| p[0] * p[0] + p[1] * p[1];
    let x = (s(a) * (b[1] - c[1]) + s(b) * (c[1] - a[1]) + s(c) * (a[1] - b[1])) / d;
    let y = (s(a) * (c[0] - b[0]) + s(b) * (a[0] - c[0]) + s(c) * (b[0] - a[0])) / d;
    Ok(([x, y], len(sub(a, [x, y]))))
}

/// A path's pieces in 2D: corners are rounded here, where both sides are known.
#[derive(Clone, Debug)]
enum Piece {
    Line(P2, P2),
    /// Centre, radius, from and to angle in degrees (to > from: counter-clockwise).
    Arc(P2, f64, f64, f64),
    Spline(Vec<P2>),
    /// One or more C1-joined cubic Bezier spans `[p0, c1, c2, p3]`.
    CubicChain(Vec<[P2; 4]>),
}

impl Piece {
    /// The direction arriving at its end.
    fn end_dir(&self) -> P2 {
        match self {
            Piece::Line(a, b) => sub(*b, *a),
            Piece::Arc(_, _, a0, a1) => {
                let t = a1.to_radians();
                let s = if a1 >= a0 { 1.0 } else { -1.0 };
                [-t.sin() * s, t.cos() * s]
            }
            Piece::Spline(p) => sub(p[p.len() - 1], p[p.len() - 2]),
            Piece::CubicChain(spans) => {
                let last = spans[spans.len() - 1];
                let d = sub(last[3], last[2]);
                if len(d) > 1e-9 { d } else { sub(last[3], last[0]) }
            }
        }
    }
    fn curve(&self, k: &Kernel, f: &Frame) -> Result<Curve, BrepError> {
        match self {
            Piece::Line(a, b) => line(f, *a, *b),
            Piece::Arc(c, r, a0, a1) => arc(k, f, *c, *r, *a0, *a1),
            // Exact uniform Catmull-Rom as a single C1 degree-3 B-spline with double interior
            // knots, matching the sketch viewport (`tools::sketch::curve`) and field engine
            // (`csg_cad::sketch::catmull_rom`) to machine precision with O(n) construction.
            Piece::Spline(p) => catmull_rom_curve(f, p),
            Piece::CubicChain(spans) => cubic_chain_curve(f, spans),
        }
    }
}

/// Exact uniform Catmull-Rom curve through `raw` as a single C1 degree-3 B-spline with double
/// interior knots. When `raw` ends where it starts (with at least 3 distinct points), the end
/// tangents wrap periodically so the seam is smooth too.
fn catmull_rom_curve(f: &Frame, raw: &[P2]) -> Result<Curve, BrepError> {
    let mut pts: Vec<P2> = Vec::with_capacity(raw.len());
    for &q in raw {
        if pts.last().is_none_or(|&prev| len(sub(q, prev)) >= 1e-9) {
            pts.push(q);
        }
    }
    let closed = pts.len() >= 4 && len(sub(pts[0], pts[pts.len() - 1])) < 1e-9;
    if closed {
        pts.pop();
    }
    let n = pts.len();
    if n < 2 {
        return Err(input("a spline needs at least two distinct points"));
    }
    if !closed && n == 2 {
        return Ok(Curve::from(BSplineCurve::create_line_segment(3, f.at(pts[0]), f.at(pts[1]))?));
    }
    let at = |i: isize| -> Point3 {
        let idx = if closed {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        };
        f.at(pts[idx])
    };
    let spans = if closed { n } else { n - 1 };
    let to_cp = CPoint::from_point;
    let mut cp = Vec::with_capacity(2 * spans + 2);
    cp.push(to_cp(at(0)));
    for i in 0..spans as isize {
        let [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        let b1 = Point3::new(
            p1.x + (p2.x - p0.x) / 6.0,
            p1.y + (p2.y - p0.y) / 6.0,
            p1.z + (p2.z - p0.z) / 6.0,
        );
        let b2 = Point3::new(
            p2.x - (p3.x - p1.x) / 6.0,
            p2.y - (p3.y - p1.y) / 6.0,
            p2.z - (p3.z - p1.z) / 6.0,
        );
        cp.push(to_cp(b1));
        cp.push(to_cp(b2));
    }
    cp.push(to_cp(at(spans as isize)));
    let mut u = Vec::with_capacity(2 * spans + 6);
    u.extend([0.0, 0.0, 0.0, 0.0]);
    for i in 1..spans {
        let k = i as f64;
        u.push(k);
        u.push(k);
    }
    let end = spans as f64;
    u.extend([end, end, end, end]);
    Ok(Curve::from(BSplineCurve::from_data(3, cp.len() - 1, u.len() - 1, 3, &cp, &u)?))
}

/// Normalize a cubic Bezier `[p0, c1, c2, p3]` so endpoint derivatives stay strictly non-zero
/// (required by B-rep face normals, offsets, and fillets), collapsing pure straight chords to
/// `Piece::Line`.
fn cubic_piece(p0: P2, mut c1: P2, mut c2: P2, p3: P2) -> Piece {
    let chord = sub(p3, p0);
    if len(chord) < 1e-9 {
        return Piece::Line(p0, p3);
    }
    let d1 = sub(c1, p0);
    let d2 = sub(c2, p3);
    let z1 = len(d1) < 1e-6;
    let z2 = len(d2) < 1e-6;
    if z1 && z2 {
        return Piece::Line(p0, p3);
    }
    if z1 {
        let dir = if len(sub(c2, p0)) > 1e-6 { sub(c2, p0) } else { chord };
        c1 = [p0[0] + dir[0] * 1e-3, p0[1] + dir[1] * 1e-3];
    }
    if z2 {
        let dir = if len(sub(c1, p3)) > 1e-6 { sub(c1, p3) } else { sub(p0, p3) };
        c2 = [p3[0] + dir[0] * 1e-3, p3[1] + dir[1] * 1e-3];
    }
    Piece::CubicChain(vec![[p0, c1, c2, p3]])
}

/// Whether two adjacent cubic Bezier spans meet with collinear G1 tangents (eligible to coalesce
/// into a single double-knot non-uniform cubic B-spline with zero geometric error and no redundant
/// interior seam edge). Returns the exact knot-interval ratio `h_next / h_prev = |v_out| / |v_in|`.
fn g1_cubic_join_ratio(prev: &[P2; 4], next: &[P2; 4]) -> Option<f64> {
    let p = prev[3];
    let q = next[0];
    if len(sub(p, q)) > 1e-4 {
        return None;
    }
    let v_in = sub(p, prev[2]);
    let v_out = sub(next[1], q);
    let li = len(v_in);
    let lo = len(v_out);
    let ch_a = len(sub(prev[3], prev[0])).max(1e-3);
    let ch_b = len(sub(next[3], next[0])).max(1e-3);
    // Keep nudged zero-tangent sharp corners as distinct C0 B-rep edges.
    if li <= 5e-3 * ch_a || lo <= 5e-3 * ch_b {
        return None;
    }
    let cos = (v_in[0] * v_out[0] + v_in[1] * v_out[1]) / (li * lo);
    if cos < 0.9995 {
        return None;
    }
    let ratio = lo / li;
    if !(0.05..=20.0).contains(&ratio) {
        return None;
    }
    // Check that the B-spline's interpolated junction point `(lo * c2_prev + li * c1_next) / (li + lo)`
    // matches `p` within sub-micron accuracy (exact when tangents are collinear).
    let inv = 1.0 / (li + lo);
    let mid = [(lo * prev[2][0] + li * next[1][0]) * inv, (lo * prev[2][1] + li * next[1][1]) * inv];
    if len(sub(mid, p)) > 1e-3 {
        return None;
    }
    Some(ratio)
}

/// True when coalescing `prev` followed by `next` keeps every knot span in the combined chain
/// within a well-conditioned ratio (`[0.02, 50.0]` relative to span 0).
fn can_coalesce_cubic_chains(prev: &[[P2; 4]], next: &[[P2; 4]]) -> bool {
    let (Some(last), Some(first)) = (prev.last(), next.first()) else {
        return false;
    };
    let Some(join_ratio) = g1_cubic_join_ratio(last, first) else {
        return false;
    };
    let mut h = 1.0_f64;
    let mut lo = 1.0_f64;
    let mut hi = 1.0_f64;
    for w in prev.windows(2) {
        let Some(r) = g1_cubic_join_ratio(&w[0], &w[1]) else {
            return false;
        };
        h *= r;
        lo = lo.min(h);
        hi = hi.max(h);
    }
    h *= join_ratio;
    lo = lo.min(h);
    hi = hi.max(h);
    for w in next.windows(2) {
        let Some(r) = g1_cubic_join_ratio(&w[0], &w[1]) else {
            return false;
        };
        h *= r;
        lo = lo.min(h);
        hi = hi.max(h);
    }
    hi / lo <= 200.0
}

/// Coalesce consecutive G1 cubic Bezier pieces (including across a closed loop's start/end seam)
/// into single double-knot non-uniform cubic B-splines while preserving sharp C0 corners.
fn coalesce_cubics(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match (out.last_mut(), piece) {
            (Some(Piece::CubicChain(prev)), Piece::CubicChain(mut next))
                if can_coalesce_cubic_chains(prev, &next) =>
            {
                prev.append(&mut next);
            }
            (_, p) => out.push(p),
        }
    }
    if out.len() >= 2 {
        let wrap_g1 = match (out.last(), out.first()) {
            (Some(Piece::CubicChain(last)), Some(Piece::CubicChain(first))) => {
                can_coalesce_cubic_chains(last, first)
            }
            _ => false,
        };
        if wrap_g1 {
            if let Some(Piece::CubicChain(mut tail)) = out.pop() {
                if let Some(Piece::CubicChain(first)) = out.first_mut() {
                    tail.append(first);
                    *first = tail;
                }
            }
        }
    }
    out
}

/// Exact G1 cubic Bezier chain as a single degree-3 B-spline with double interior knots whose
/// interval ratios `h_i / h_{i-1} = |v_out| / |v_in|` preserve each Bezier span identically.
fn cubic_chain_curve(f: &Frame, spans: &[[P2; 4]]) -> Result<Curve, BrepError> {
    let m = spans.len();
    if m == 0 {
        return Err(input("a cubic curve needs at least one span"));
    }
    let to_cp = |p: P2| CPoint::from_point(f.at(p));
    let mut cp = Vec::with_capacity(2 * m + 2);
    cp.push(to_cp(spans[0][0]));
    for s in spans {
        cp.push(to_cp(s[1]));
        cp.push(to_cp(s[2]));
    }
    cp.push(to_cp(spans[m - 1][3]));
    let mut steps = Vec::with_capacity(m);
    let mut h = 1.0_f64;
    steps.push(h);
    for w in spans.windows(2) {
        let r = g1_cubic_join_ratio(&w[0], &w[1]).unwrap_or(1.0);
        h *= r;
        steps.push(h);
    }
    let total: f64 = steps.iter().sum();
    let scale = (m as f64) / total.max(1e-12);
    let mut u = Vec::with_capacity(2 * m + 6);
    u.extend([0.0, 0.0, 0.0, 0.0]);
    let mut acc = 0.0;
    for step in &steps[..m - 1] {
        acc += step * scale;
        u.push(acc);
        u.push(acc);
    }
    let end = m as f64;
    u.extend([end, end, end, end]);
    Ok(Curve::from(BSplineCurve::from_data(3, cp.len() - 1, u.len() - 1, 3, &cp, &u)?))
}

/// The arc from `a` through `m` to `b`.
fn arc_through(a: P2, m: P2, b: P2) -> Result<Piece, BrepError> {
    let (c, r) = circumcircle(a, m, b)?;
    let a0 = deg(sub(a, c));
    let (mut am, mut a1) = (deg(sub(m, c)), deg(sub(b, c)));
    // Counter-clockwise when going a -> m -> b does not wrap past b.
    while am < a0 {
        am += 360.0;
    }
    while a1 < a0 {
        a1 += 360.0;
    }
    if am <= a1 {
        Ok(Piece::Arc(c, r, a0, a1))
    } else {
        Ok(Piece::Arc(c, r, a0, a1 - 360.0))
    }
}

/// An arc to `to` of radius `r` (positive counter-clockwise).
fn arc_radius(a: P2, to: P2, r: f64, large: bool) -> Result<Piece, BrepError> {
    let chord = sub(to, a);
    let d = len(chord);
    let radius = r.abs();
    if d < 1e-12 || d > 2.0 * radius + 1e-9 {
        return Err(input(format!("an arc of radius {radius} cannot span {d}")));
    }
    let h = (radius * radius - d * d * 0.25).max(0.0).sqrt();
    let n = [-chord[1] / d, chord[0] / d];
    let side = if (r > 0.0) != large { 1.0 } else { -1.0 };
    let c = [(a[0] + to[0]) * 0.5 + n[0] * h * side, (a[1] + to[1]) * 0.5 + n[1] * h * side];
    let a0 = deg(sub(a, c));
    let mut a1 = deg(sub(to, c));
    if r > 0.0 {
        while a1 < a0 {
            a1 += 360.0;
        }
    } else {
        while a1 > a0 {
            a1 -= 360.0;
        }
    }
    Ok(Piece::Arc(c, radius, a0, a1))
}

/// An arc from the previous piece's end, tangent to it, to `to`.
fn arc_tangent(a: P2, dir: P2, to: P2) -> Result<Piece, BrepError> {
    let dl = len(dir).max(1e-12);
    let n = [-dir[1] / dl, dir[0] / dl];
    let chord = sub(to, a);
    let denom = 2.0 * (chord[0] * n[0] + chord[1] * n[1]);
    if denom.abs() < 1e-12 {
        return Ok(Piece::Line(a, to));
    }
    let s = (chord[0] * chord[0] + chord[1] * chord[1]) / denom;
    let c = [a[0] + n[0] * s, a[1] + n[1] * s];
    let a0 = deg(sub(a, c));
    let mut a1 = deg(sub(to, c));
    if s > 0.0 {
        while a1 < a0 {
            a1 += 360.0;
        }
    } else {
        while a1 > a0 {
            a1 -= 360.0;
        }
    }
    Ok(Piece::Arc(c, s.abs(), a0, a1))
}

/// A smooth curve starting at `a` through `points` (the kernel interpolates).
fn spline(a: P2, points: &[P2]) -> Piece {
    let mut p = Vec::with_capacity(points.len() + 1);
    p.push(a);
    p.extend_from_slice(points);
    Piece::Spline(p)
}

/// Rounds or cuts the corner between the last line and the next line of a path.
fn corner(pieces: &mut Vec<Piece>, next_to: P2, size: f64, round: bool) -> Result<P2, BrepError> {
    let Some(Piece::Line(a, b)) = pieces.last().cloned() else {
        return Err(input("Fillet and Chamfer in a path round a corner between two lines"));
    };
    let (in_d, out_d) = (sub(b, a), sub(next_to, b));
    let (li, lo) = (len(in_d), len(out_d));
    if li < 1e-12 || lo < 1e-12 {
        return Err(input("a corner's lines have no length"));
    }
    let (ui, uo) = ([in_d[0] / li, in_d[1] / li], [out_d[0] / lo, out_d[1] / lo]);
    let turn = ui[0] * uo[1] - ui[1] * uo[0];
    let cos = ui[0] * uo[0] + ui[1] * uo[1];
    if turn.abs() < 1e-9 {
        return Err(input("a corner's lines are in line"));
    }
    // The tangent length of a round is r tan(turn / 2).
    let back = if round { size * ((1.0 - cos).max(0.0) / (1.0 + cos).max(1e-12)).sqrt() } else { size };
    if back > li + 1e-9 || back > lo + 1e-9 {
        return Err(input(format!("a corner of {size} does not fit between its lines")));
    }
    let p0 = [b[0] - ui[0] * back, b[1] - ui[1] * back];
    let p1 = [b[0] + uo[0] * back, b[1] + uo[1] * back];
    pieces.pop();
    pieces.push(Piece::Line(a, p0));
    if round {
        let n = if turn > 0.0 { [-ui[1], ui[0]] } else { [ui[1], -ui[0]] };
        let c = [p0[0] + n[0] * size, p0[1] + n[1] * size];
        let (a0, mut a1) = (deg(sub(p0, c)), deg(sub(p1, c)));
        if turn > 0.0 {
            while a1 < a0 {
                a1 += 360.0;
            }
        } else {
            while a1 > a0 {
                a1 -= 360.0;
            }
        }
        pieces.push(Piece::Arc(c, size, a0, a1));
    } else {
        pieces.push(Piece::Line(p0, p1));
    }
    Ok(p1)
}

fn path_pieces(start: P2, segs: &[Seg]) -> Result<Vec<Piece>, BrepError> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut at = start;
    let mut pending: Option<(f64, bool)> = None;
    for (i, seg) in segs.iter().enumerate() {
        let target = match seg {
            Seg::Line(p) => Some(*p),
            Seg::Rel(d) => Some([at[0] + d[0], at[1] + d[1]]),
            Seg::H(dx) => Some([at[0] + dx, at[1]]),
            Seg::V(dy) => Some([at[0], at[1] + dy]),
            Seg::Polar { len, deg } => {
                let a = deg.to_radians();
                Some([at[0] + len * a.cos(), at[1] + len * a.sin()])
            }
            _ => None,
        };
        if let Some((size, round)) = pending.take() {
            let to = match (target, seg) {
                (Some(t), _) => t,
                _ => return Err(input(format!("segment {i}: a Fillet or Chamfer in a path needs a line after it"))),
            };
            at = corner(&mut pieces, to, size, round)?;
        }
        match seg {
            Seg::Line(_) | Seg::Rel(_) | Seg::H(_) | Seg::V(_) | Seg::Polar { .. } => {
                let to = target.unwrap_or(at);
                pieces.push(Piece::Line(at, to));
                at = to;
            }
            Seg::ArcThrough { through, to } => {
                pieces.push(arc_through(at, *through, *to)?);
                at = *to;
            }
            Seg::ArcRadius { to, r, large } => {
                pieces.push(arc_radius(at, *to, *r, *large)?);
                at = *to;
            }
            Seg::Tangent(to) => {
                let dir = pieces.last().map(Piece::end_dir).ok_or_else(|| input("a path can't start with a Tangent arc"))?;
                pieces.push(arc_tangent(at, dir, *to)?);
                at = *to;
            }
            Seg::Spline(points) => {
                if points.is_empty() {
                    return Err(input(format!("segment {i}: a spline needs points")));
                }
                pieces.push(spline(at, points));
                at = points[points.len() - 1];
            }
            Seg::Cubic { c1, c2, to } => {
                if len(sub(*to, at)) > 1e-9 {
                    pieces.push(cubic_piece(at, *c1, *c2, *to));
                }
                at = *to;
            }
            Seg::Fillet(r) => pending = Some((*r, true)),
            Seg::Chamfer(d) => pending = Some((*d, false)),
        }
    }
    // A corner at the last point rounds toward the closing line.
    if let Some((size, round)) = pending {
        at = corner(&mut pieces, start, size, round)?;
    }
    if len(sub(at, start)) > 1e-9 {
        pieces.push(Piece::Line(at, start));
    }
    Ok(coalesce_cubics(pieces))
}

fn rect_pieces(center: P2, size: P2, corner_r: f64, chamfer: f64) -> Vec<Piece> {
    let (hx, hy) = (size[0] * 0.5, size[1] * 0.5);
    let (cx, cy) = (center[0], center[1]);
    let d = corner_r.max(chamfer);
    let p = |x: f64, y: f64| [cx + x, cy + y];
    if d <= 0.0 {
        return vec![
            Piece::Line(p(-hx, -hy), p(hx, -hy)),
            Piece::Line(p(hx, -hy), p(hx, hy)),
            Piece::Line(p(hx, hy), p(-hx, hy)),
            Piece::Line(p(-hx, hy), p(-hx, -hy)),
        ];
    }
    let mut out = Vec::with_capacity(8);
    let corners = [(hx - d, -hy + d, -90.0), (hx - d, hy - d, 0.0), (-hx + d, hy - d, 90.0), (-hx + d, -hy + d, 180.0)];
    let mut prev = p(-hx + d, -hy);
    for (x, y, a) in corners {
        let c = p(x, y);
        let (s, e) = (a as f64, a as f64 + 90.0);
        let from = [c[0] + d * s.to_radians().cos(), c[1] + d * s.to_radians().sin()];
        let to = [c[0] + d * e.to_radians().cos(), c[1] + d * e.to_radians().sin()];
        out.push(Piece::Line(prev, from));
        if corner_r > 0.0 {
            out.push(Piece::Arc(c, d, s, e));
        } else {
            out.push(Piece::Line(from, to));
        }
        prev = to;
    }
    out
}

fn polygon_pieces(points: &[P2], fillet: f64) -> Result<Vec<Piece>, BrepError> {
    let mut pts: Vec<P2> = Vec::with_capacity(points.len());
    for &p in points {
        if pts.last().is_none_or(|&prev| len(sub(p, prev)) >= 1e-9) {
            pts.push(p);
        }
    }
    if pts.len() > 1 && len(sub(pts[0], pts[pts.len() - 1])) < 1e-9 {
        pts.pop();
    }
    let n = pts.len();
    if n < 3 {
        return Err(input("a polygon needs three points"));
    }
    if fillet <= 0.0 {
        return Ok((0..n).map(|i| Piece::Line(pts[i], pts[(i + 1) % n])).collect());
    }
    // Round every corner (including vertex 0) symmetrically from the original polygon edges so
    // the closing corner is never left sharp and tangent-meeting arcs work cleanly.
    let mut corners: Vec<(f64, P2, P2, Option<Piece>)> = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[(i + n - 1) % n];
        let b = pts[i];
        let c = pts[(i + 1) % n];
        let (in_d, out_d) = (sub(b, a), sub(c, b));
        let (li, lo) = (len(in_d), len(out_d));
        if li < 1e-12 || lo < 1e-12 {
            return Err(input("a corner's lines have no length"));
        }
        let (ui, uo) = ([in_d[0] / li, in_d[1] / li], [out_d[0] / lo, out_d[1] / lo]);
        let turn = ui[0] * uo[1] - ui[1] * uo[0];
        let cos = ui[0] * uo[0] + ui[1] * uo[1];
        if turn.abs() < 1e-9 {
            corners.push((0.0, b, b, None));
            continue;
        }
        let back = fillet * ((1.0 - cos).max(0.0) / (1.0 + cos).max(1e-12)).sqrt();
        let p_in = [b[0] - ui[0] * back, b[1] - ui[1] * back];
        let p_out = [b[0] + uo[0] * back, b[1] + uo[1] * back];
        let perp = if turn > 0.0 { [-ui[1], ui[0]] } else { [ui[1], -ui[0]] };
        let center = [p_in[0] + perp[0] * fillet, p_in[1] + perp[1] * fillet];
        let (a0, mut a1) = (deg(sub(p_in, center)), deg(sub(p_out, center)));
        if turn > 0.0 {
            while a1 < a0 {
                a1 += 360.0;
            }
        } else {
            while a1 > a0 {
                a1 -= 360.0;
            }
        }
        corners.push((back, p_in, p_out, Some(Piece::Arc(center, fillet, a0, a1))));
    }
    for i in 0..n {
        let edge_len = len(sub(pts[(i + 1) % n], pts[i]));
        let used = corners[i].0 + corners[(i + 1) % n].0;
        if used > edge_len + 1e-9 {
            return Err(input(format!("a corner of {fillet} does not fit between its lines")));
        }
    }
    let mut pieces = Vec::with_capacity(n * 2);
    for i in 0..n {
        let next = (i + 1) % n;
        let from = corners[i].2;
        let to = corners[next].1;
        if len(sub(to, from)) > 1e-9 {
            pieces.push(Piece::Line(from, to));
        }
        if let Some(arc) = corners[next].3.clone() {
            pieces.push(arc);
        }
    }
    Ok(pieces)
}

fn shape_pieces(shape: &Shape) -> Result<Vec<Piece>, BrepError> {
    match shape {
        Shape::Rect { center, size, corner, chamfer } => Ok(rect_pieces(*center, *size, *corner, *chamfer)),
        Shape::Circle { center, r } => Ok(vec![Piece::Arc(*center, *r, 0.0, 360.0)]),
        Shape::Ellipse { .. } => Err(input("an Ellipse sketch is not available in a brep profile yet; use a spline Path")),
        Shape::Gear { .. } => Err(input("a Gear2D sketch is not available in a brep profile yet; m.extrude or m.sweep make it as a mesh")),
        Shape::Slot { a, b, r } => {
            let d = sub(*b, *a);
            let l = len(d);
            if l < 1e-12 {
                return Ok(vec![Piece::Arc(*a, *r, 0.0, 360.0)]);
            }
            let n = [-d[1] / l * r, d[0] / l * r];
            let a0 = deg(n);
            Ok(vec![
                Piece::Line([a[0] - n[0], a[1] - n[1]], [b[0] - n[0], b[1] - n[1]]),
                Piece::Arc(*b, *r, a0 - 180.0, a0),
                Piece::Line([b[0] + n[0], b[1] + n[1]], [a[0] + n[0], a[1] + n[1]]),
                Piece::Arc(*a, *r, a0, a0 + 180.0),
            ])
        }
        Shape::Regular { center, r, sides, deg } => {
            let n = (*sides).max(3);
            let at = |i: usize| {
                let a = deg.to_radians() + std::f64::consts::TAU * i as f64 / n as f64;
                [center[0] + r * a.cos(), center[1] + r * a.sin()]
            };
            Ok((0..n).map(|i| Piece::Line(at(i), at((i + 1) % n))).collect())
        }
        Shape::Polygon { points, fillet } => polygon_pieces(points, *fillet),
        Shape::Path { start, segs } => path_pieces(*start, segs),
        Shape::Offset { of, d } => match makepad_csg_cad::sketch::offset_shape(of, *d) {
            Some(exact) => shape_pieces(&exact.map_err(input)?),
            None => Err(input("an Offset of an Ellipse, a Path or a filleted Polygon is not available in a brep profile yet; offset a Rect, Circle, Slot, Regular or sharp Polygon")),
        },
    }
}

/// Build an exact 2D glyph-outline [`Sketch`] matching `Op::Text`'s layout (`cap_height`,
/// `spacing`, `line_height`, `align`, `valign`, `kerning`, `uppercase`) for [`makepad_csg_graph::BrepOp::Text`].
pub fn text_sketch_for(
    text: &str,
    size: f64,
    spacing: f64,
    line_height: f64,
    align: makepad_csg_graph::Align,
    valign: Option<f64>,
    font: &makepad_csg_graph::Font,
    kerning: bool,
    uppercase: bool,
) -> Result<Sketch, BrepError> {
    let align_f = match align {
        makepad_csg_graph::Align::Left => 0.0,
        makepad_csg_graph::Align::Center => 0.5,
        makepad_csg_graph::Align::Right => 1.0,
    };
    let style = makepad_csg_cad::TextStyle {
        cap_height: size,
        spacing,
        line_height,
        align: align_f,
        valign: valign.unwrap_or(if align_f == 0.5 { 0.5 } else { 0.0 }),
        kerning,
        uppercase,
    };
    let resolved = makepad_csg_graph::font::resolve(font).map_err(input)?;
    makepad_csg_cad::text_sketch_with(resolved.as_ref(), text, &style)
        .map_err(input)
}

/// Flatten `text` into 2D glyph [`makepad_csg_cad::Region`]s (CCW outer loops + CW holes) using
/// the same layout as [`text_sketch_for`].
pub fn text_regions_for(
    text: &str,
    size: f64,
    spacing: f64,
    line_height: f64,
    align: makepad_csg_graph::Align,
    valign: Option<f64>,
    font: &makepad_csg_graph::Font,
    kerning: bool,
    uppercase: bool,
    tol: &makepad_csg_cad::Tolerance,
) -> Result<Vec<makepad_csg_cad::Region>, BrepError> {
    let align_f = match align {
        makepad_csg_graph::Align::Left => 0.0,
        makepad_csg_graph::Align::Center => 0.5,
        makepad_csg_graph::Align::Right => 1.0,
    };
    let style = makepad_csg_cad::TextStyle {
        cap_height: size,
        spacing,
        line_height,
        align: align_f,
        valign: valign.unwrap_or(if align_f == 0.5 { 0.5 } else { 0.0 }),
        kerning,
        uppercase,
    };
    let resolved = makepad_csg_graph::font::resolve(font).map_err(input)?;
    makepad_csg_cad::text_regions_with(resolved.as_ref(), text, &style, tol)
        .map_err(input)
}

/// Each shape of a sketch as a closed chain of exact curves, in `frame`.
pub fn sketch_curves(k: &Kernel, sketch: &Sketch, frame: &Frame) -> Result<Vec<Vec<Curve>>, BrepError> {
    crate::guard::check_entry(k, "sketch_curves")?;
    let mut out = Vec::with_capacity(sketch.shapes.len());
    for (i, shape) in sketch.shapes.iter().enumerate() {
        let pieces = shape_pieces(shape).map_err(|e| input(format!("sketch shape {i}: {e}")))?;
        let curves = pieces.iter().map(|p| p.curve(k, frame)).collect::<Result<Vec<_>, _>>().map_err(|e| e.input_context(format_args!("sketch shape {i}")))?;
        out.push(curves);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{new_kernel, Modelling};

    fn catmull_rom(pts: &[P2], closed: bool, seg: usize, t: f64) -> P2 {
        let n = pts.len() as isize;
        let at = |i: isize| {
            let idx = if closed { i.rem_euclid(n) as usize } else { i.clamp(0, n - 1) as usize };
            pts[idx]
        };
        let [p0, p1, p2, p3] = [at(seg as isize - 1), at(seg as isize), at(seg as isize + 1), at(seg as isize + 2)];
        let (t2, t3) = (t * t, t * t * t);
        std::array::from_fn(|c| {
            0.5 * (2.0 * p1[c]
                + (p2[c] - p0[c]) * t
                + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t2
                + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t3)
        })
    }

    #[test]
    fn closed_and_open_splines_match_catmull_rom_and_stay_c1_at_seam() {
        let k = new_kernel(Modelling::Fast);
        let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
        let cases: &[(&str, Vec<P2>, bool)] = &[
            ("3pt closed", vec![[0.0, -30.0], [35.0, 20.0], [-25.0, 30.0]], true),
            ("4pt closed", vec![[-30.0, -20.0], [30.0, -25.0], [35.0, 25.0], [-20.0, 30.0]], true),
            ("4pt open", vec![[0.0, 0.0], [15.0, 12.0], [35.0, -5.0], [50.0, 18.0]], false),
        ];
        for (name, pts, closed) in cases {
            let mut seg_pts = pts[1..].to_vec();
            if *closed {
                seg_pts.push(pts[0]);
            }
            let sketch = Sketch::new(vec![Shape::Path { start: pts[0], segs: vec![Seg::Spline(seg_pts)] }]);
            let curves = sketch_curves(&k, &sketch, &frame).unwrap();
            assert_eq!(curves.len(), 1);
            assert_eq!(curves[0].len(), if *closed { 1 } else { 2 });
            let curve = &curves[0][0];
            let spans = if *closed { pts.len() } else { pts.len() - 1 };
            let mut max_err = 0.0f64;
            for seg in 0..spans {
                for step in 0..=16 {
                    let t = step as f64 / 16.0;
                    let u = seg as f64 + t;
                    let got = curve.evaluate_point(&k, u).unwrap();
                    let want = frame.at(catmull_rom(pts, *closed, seg, t));
                    let err = ((got.x - want.x).powi(2) + (got.y - want.y).powi(2) + (got.z - want.z).powi(2)).sqrt();
                    max_err = max_err.max(err);
                }
            }
            assert!(max_err < 1e-11, "{name}: max deviation {max_err} exceeds 1e-11 mm");
            if *closed {
                let mut d0 = [Vec3::ZERO; 2];
                let mut d1 = [Vec3::ZERO; 2];
                curve.evaluate_into(&k, 0.0, false, false, &mut d0).unwrap();
                curve.evaluate_into(&k, spans as f64, true, false, &mut d1).unwrap();
                let diff = (d0[1] - d1[1]).length();
                assert!(diff < 1e-11, "{name}: seam tangent discontinuity {diff}");
            }
        }
    }

    #[test]
    fn filleted_polygon_rounds_every_corner_including_first() {
        let k = new_kernel(Modelling::Fast);
        let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
        let corners = vec![[-20.0, -10.0], [20.0, -10.0], [20.0, 10.0], [-20.0, 10.0]];
        let r = 6.0;
        let sketch = Sketch::new(vec![Shape::Polygon { points: corners.clone(), fillet: r }]);
        let pieces = shape_pieces(&sketch.shapes[0]).unwrap();
        let arc_count = pieces.iter().filter(|p| matches!(p, Piece::Arc(..))).count();
        let line_count = pieces.iter().filter(|p| matches!(p, Piece::Line(..))).count();
        assert_eq!((line_count, arc_count), (4, 4), "all 4 sides and all 4 corners must be rounded");

        let curves = &sketch_curves(&k, &sketch, &frame).unwrap()[0];
        assert_eq!(curves.len(), 8);
        // Continuous closed loop and every sampled point stays clear of all 4 sharp corners by r*(sqrt(2)-1).
        let min_clear = r * (2.0_f64.sqrt() - 1.0) - 1e-6;
        for (i, c) in curves.iter().enumerate() {
            let ivl = c.natural_interval();
            let next = &curves[(i + 1) % curves.len()];
            let end = c.evaluate_point(&k, ivl.max()).unwrap();
            let start_next = next.evaluate_point(&k, next.natural_interval().min()).unwrap();
            assert!((end - start_next).length() < 1e-9, "gap between curve {i} and next");
            for s in 0..=8 {
                let u = ivl.min() + (ivl.max() - ivl.min()) * (s as f64 / 8.0);
                let p = c.evaluate_point(&k, u).unwrap();
                for &corner in &corners {
                    let cp = frame.at(corner);
                    let d = (p - cp).length();
                    assert!(d >= min_clear, "point {p:?} hit sharp corner {corner:?} (dist {d} < {min_clear})");
                }
            }
        }
    }
}
