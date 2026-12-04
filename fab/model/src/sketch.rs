//! A sketch: splines drawn on level planes over the bed (the sketch tool's), and the solids made
//! from them, as one object script the tool writes and reads back. A spline is a curve through its
//! points (plate mm, on the plane `z` mm over the bed), smooth or straight between them, closed or
//! open. Splines are not parts: the plate view draws them (`tools::sketch`); the solids are the
//! script's objects, rebuilt from the splines they name whenever a spline changes.
//!
//! The script's points are the plate's: its objects are placed at the bed's origin and do not
//! drop. [`Sketch::parse`] reads only what [`Sketch::source`] writes (a person's own edits that
//! keep that shape read back; others make the sketch read-only to the tool).
//!
//! ```text
//! let spline1 = {points: [[120mm, 80mm] [140mm, 82mm] [131mm, 99mm]] z: 0 smooth: true closed: true}
//! let loft1 = m.brep.loft({sections: [section(spline1) section(spline2)] plane: @xz})
//! object(loft1)
//! ```

/// An orthonormal 3D sketch plane in plate millimetres (Z-up right-handed: `u × v = normal`).
/// A spline point `(lx, ly)` at local offset `z` lies at `origin + u*lx + v*ly + normal*z`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchPlane {
    pub origin: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
    pub normal: [f64; 3],
}

impl SketchPlane {
    pub fn horizontal(z: f64) -> Self {
        Self {
            origin: [0.0, 0.0, z],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        }
    }

    /// Build a canonical right-handed plane (`u × v = normal`) at `origin` with outward
    /// `normal` (snapping near-cardinal normals within ~0.5° to exact axes).
    pub fn from_point_normal(origin: [f64; 3], normal: [f64; 3]) -> Self {
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if !len.is_finite() || len < 1e-9 {
            return Self::horizontal(origin[2]);
        }
        let mut n = [normal[0] / len, normal[1] / len, normal[2] / len];
        const CARDINALS: [[f64; 3]; 6] = [
            [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0], [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0], [0.0, 0.0, -1.0],
        ];
        for c in CARDINALS {
            if n[0] * c[0] + n[1] * c[1] + n[2] * c[2] > 0.99996 {
                n = c;
                break;
            }
        }
        let (u, v) = if n[2] > 0.9999 {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        } else if n[2] < -0.9999 {
            ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0])
        } else {
            let ux = -n[1];
            let uy = n[0];
            let ul = ux.hypot(uy).max(1e-12);
            let u = [ux / ul, uy / ul, 0.0];
            let v = [
                n[1] * u[2] - n[2] * u[1],
                n[2] * u[0] - n[0] * u[2],
                n[0] * u[1] - n[1] * u[0],
            ];
            (u, v)
        };
        Self { origin, u, v, normal: n }
    }

    pub fn is_horizontal_up(&self) -> bool {
        self.normal[2] > 0.9999 && self.u[0] > 0.9999 && self.v[1] > 0.9999
    }

    pub fn to_plate(&self, p: [f64; 2], h: f64) -> [f64; 3] {
        [
            self.origin[0] + self.u[0] * p[0] + self.v[0] * p[1] + self.normal[0] * h,
            self.origin[1] + self.u[1] * p[0] + self.v[1] * p[1] + self.normal[1] * h,
            self.origin[2] + self.u[2] * p[0] + self.v[2] * p[1] + self.normal[2] * h,
        ]
    }

    pub fn project_plate(&self, p3: [f64; 3]) -> ([f64; 2], f64) {
        let d = [p3[0] - self.origin[0], p3[1] - self.origin[1], p3[2] - self.origin[2]];
        let lx = d[0] * self.u[0] + d[1] * self.u[1] + d[2] * self.u[2];
        let ly = d[0] * self.v[0] + d[1] * self.v[1] + d[2] * self.v[2];
        let lz = d[0] * self.normal[0] + d[1] * self.normal[1] + d[2] * self.normal[2];
        ([lx, ly], lz)
    }

    /// Exact script-space `m.brep.place` `(at_mm, rotate_deg)` mapping local `@xz` solid
    /// coordinates `(lx, lz, -ly)` onto `origin + u*lx + v*ly + normal*lz` in plate space.
    pub fn to_script_at_rotate(&self) -> ([f64; 3], [f64; 3]) {
        let rot = [
            [self.u[0], self.normal[0], -self.v[0]],
            [self.u[2], self.normal[2], -self.v[2]],
            [-self.u[1], -self.normal[1], self.v[1]],
        ];
        let rotate = crate::eval::euler_xyz(&rot);
        let at = [self.origin[0], self.origin[2], -self.origin[1]];
        (at, rotate)
    }

    pub fn to_text(&self) -> String {
        let r4 = |v: f64| {
            let x = (v * 10000.0).round() / 10000.0;
            if x.abs() < 1e-12 { 0.0 } else { x }
        };
        let r6 = |v: f64| {
            let x = (v * 1_000_000.0).round() / 1_000_000.0;
            if x.abs() < 1e-12 { 0.0 } else { x }
        };
        format!(
            "{} {} {} {} {} {} {} {} {} {} {} {}",
            r4(self.origin[0]), r4(self.origin[1]), r4(self.origin[2]),
            r6(self.u[0]), r6(self.u[1]), r6(self.u[2]),
            r6(self.v[0]), r6(self.v[1]), r6(self.v[2]),
            r6(self.normal[0]), r6(self.normal[1]), r6(self.normal[2]),
        )
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let nums: Vec<f64> = text.split_whitespace().map(|w| w.parse::<f64>().ok()).collect::<Option<_>>()?;
        let [ox, oy, oz, ux, uy, uz, vx, vy, vz, nx, ny, nz] = nums[..] else { return None };
        if ![ox, oy, oz, ux, uy, uz, vx, vy, vz, nx, ny, nz].iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self {
            origin: [ox, oy, oz],
            u: [ux, uy, uz],
            v: [vx, vy, vz],
            normal: [nx, ny, nz],
        })
    }
}

/// Projection of a 2D spline onto a 3D target object (`instance/object`) along a unit
/// direction vector in plate space.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchProject {
    pub target: String,
    pub dir: [f64; 3],
}

impl SketchProject {
    pub fn to_text(&self) -> String {
        let r6 = |v: f64| {
            let x = (v * 1_000_000.0).round() / 1_000_000.0;
            if x.abs() < 1e-12 { 0.0 } else { x }
        };
        format!("{} {} {} {}", r6(self.dir[0]), r6(self.dir[1]), r6(self.dir[2]), self.target)
    }

    pub fn from_text(text: &str) -> Option<Self> {
        let mut rest = text.trim();
        let mut dir = [0.0; 3];
        for d in &mut dir {
            let (tok, after) = rest.split_once(char::is_whitespace)?;
            *d = tok.parse::<f64>().ok()?;
            rest = after.trim_start();
        }
        if rest.is_empty() || !dir.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self { target: rest.to_string(), dir })
    }
}

/// One spline: its points on its sketch plane (plate mm; horizontal at height `z` when `plane`
/// is `None`, or on `plane` at local offset `z` along `plane.normal`), how the points join and
/// whether it closes on its first point.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    pub name: String,
    pub points: Vec<[f64; 2]>,
    pub z: f64,
    pub smooth: bool,
    pub closed: bool,
    /// Per-vertex shaping `[turn_deg, scale]`: `turn_deg` rotates the vertex's curve tangent
    /// counter-clockwise (degrees, default `0.0`); `scale` scales its tangent length from `0.0`
    /// (pointy/sharp corner) through `1.0` (default Catmull-Rom) to softer/broader values (`> 1.0`).
    /// Empty when all vertices use defaults (`[0, 1]` for `smooth: true`, `[0, 0]` for `smooth: false`).
    pub handles: Vec<[f64; 2]>,
    /// A parametric shape's parameters (the sketch tool reads and writes them: `api::SketchShape`),
    /// its outline in `points`; none for a spline drawn point by point.
    pub shape: Option<String>,
    /// Optional 3D workplane (e.g. a vertical or angled face of a 3D object). `None` means the
    /// standard horizontal bed plane `(u = +X, v = +Y, normal = +Z)` at height `z`.
    pub plane: Option<SketchPlane>,
    /// Optional live projection onto a 3D target object (`instance/object`) along a plate-space
    /// projection ray direction.
    pub project: Option<SketchProject>,
}

/// What a solid of the sketch is made as, from splines named in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Make {
    /// Through closed splines, bottom to top, with optional independent top and bottom round or
    /// chamfer bevels (mm; none at 0).
    Loft {
        of: Vec<String>,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
    },
    /// A closed spline raised `height` mm off its plane, its top and bottom edges bevelled (mm;
    /// none at 0), each independently round (`false`) or chamfered (`true`). Height and bevels are
    /// the script's params, each with a handle in the view (a drag sets it) and a field in the
    /// part's panel. `taper`: the top outline scaled about its middle (1: straight up); `twist`:
    /// the top outline rotated about its middle (degrees CCW; 0: unrotated).
    Extrude {
        of: String,
        height: f64,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
        taper: f64,
        twist: f64,
    },
    /// A closed planar region (outer boundary + optional holes, in plate mm on plane `z`) raised
    /// `height` mm off its plane with independent top/bottom round or chamfer bevels, taper, and
    /// top rotation (`twist`, degrees CCW). Produced by extruding overlapping sketch fill areas
    /// or composed multi-segment shapes.
    ExtrudeRegion {
        z: f64,
        outer: Vec<[f64; 2]>,
        holes: Vec<Vec<[f64; 2]>>,
        height: f64,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
        taper: f64,
        twist: f64,
    },
    /// A spline read as a profile: across from its leftmost point the radius, along the bed's Y
    /// the height; turned about the upright through that point, standing on its plane.
    Lathe(String),
    /// A closed spline (the profile, about its middle) along an open one (the path).
    Sweep { profile: String, path: String },
    /// A wall standing `height` mm on a closed spline's outline, `thickness` mm thick, grown
    /// outward from it or inward. A `sheet` is the outline's own extrusion: a wall of a hair
    /// ([`SHEET`]) that never prints, to be thickened into a wall (a circle's: a pipe). Its top
    /// rim is spline `rim`: the outline lifted to its top ([`Sketch::sync_rims`]).
    Wall { of: String, rim: String, height: f64, thickness: f64, outward: bool, sheet: bool, taper: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub name: String,
    pub make: Make,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch {
    pub splines: Vec<Spline>,
    pub solids: Vec<Solid>,
    /// Non-sketch statements appended to the script (paint `m.strokes`, `m.fill`, `m.erase`,
    /// `m.paint_file`, `m.support_block`, `m.support_enforce`, `m.no_trees`, `m.settings`,
    /// `m.fixed`, `m.force`), preserved verbatim across sketch regenerations so painting and
    /// print/force annotations are never lost when editing taper, twist, height, bevels, or shapes.
    pub tail: Vec<String>,
}

/// A sheet's thickness (mm): enough to draw and pick.
pub const SHEET: f64 = 0.2;

/// The points along each loft section.
pub const LOFT_POINTS: usize = 48;

/// Default per-vertex tangent softness scale (`1.0` for smooth splines, `0.0` for sharp polylines).
pub fn default_vertex_scale(smooth: bool) -> f64 {
    if smooth { 1.0 } else { 0.0 }
}

/// Effective `[turn_deg, scale]` shaping handle at vertex `i`.
pub fn vertex_handle(handles: &[[f64; 2]], i: usize, smooth: bool) -> [f64; 2] {
    handles.get(i).copied().unwrap_or([0.0, default_vertex_scale(smooth)])
}

/// Whether any vertex deviates from the default `[0.0, default_vertex_scale(smooth)]` handle.
pub fn has_custom_handles(handles: &[[f64; 2]], smooth: bool) -> bool {
    let def = default_vertex_scale(smooth);
    handles.iter().any(|h| h[0].abs() > 1e-4 || (h[1] - def).abs() > 1e-4)
}

/// Whether the spline has at least one curved vertex (`scale > 0` or `turn_deg != 0`).
pub fn has_curves(n: usize, handles: &[[f64; 2]], smooth: bool) -> bool {
    n >= 2 && (0..n).any(|i| {
        let h = vertex_handle(handles, i, smooth);
        h[1] > 1e-6 || h[0].abs() > 1e-4
    })
}

/// Base (unrotated, unit-scale) Catmull-Rom tangent vector at vertex `i`.
pub fn base_vertex_tangent(points: &[[f64; 2]], closed: bool, i: usize) -> [f64; 2] {
    let n = points.len();
    if n < 2 {
        return [0.0, 0.0];
    }
    let at = |k: isize| -> [f64; 2] {
        if closed {
            points[k.rem_euclid(n as isize) as usize]
        } else {
            points[k.clamp(0, n as isize - 1) as usize]
        }
    };
    let prev = at(i as isize - 1);
    let next = at(i as isize + 1);
    [0.5 * (next[0] - prev[0]), 0.5 * (next[1] - prev[1])]
}

/// Incoming and outgoing cubic-Hermite tangent vectors `(m_in, m_out)` at vertex `i` (plate mm).
///
/// * `scale == 0`: incoming chord `curr - prev`, outgoing chord `next - curr` (crisp pointy corner
///   with full chord speed and bounded curvature — never zero-derivative!).
/// * `0 < scale < 1`: smooth linear blend from sharp chord tangents to the C1 Catmull-Rom tangent.
/// * `scale == 1`: exact uniform Catmull-Rom (`m_in == m_out == 0.5 * (next - prev)`).
/// * `scale > 1`: scaled C1 tangent for wider, softer curves.
/// * `turn_deg`: rotates both tangents CCW around the vertex (works even when pointy).
pub fn vertex_tangents(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, closed: bool, i: usize) -> ([f64; 2], [f64; 2]) {
    let n = points.len();
    if n < 3 || i >= n {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let at = |k: isize| -> [f64; 2] {
        if closed {
            points[k.rem_euclid(n as isize) as usize]
        } else {
            points[k.clamp(0, n as isize - 1) as usize]
        }
    };
    let prev = at(i as isize - 1);
    let curr = points[i];
    let next = at(i as isize + 1);
    let d_in = [curr[0] - prev[0], curr[1] - prev[1]];
    let d_out = [next[0] - curr[0], next[1] - curr[1]];
    let m_smooth = [0.5 * (next[0] - prev[0]), 0.5 * (next[1] - prev[1])];
    let [turn_deg, scale] = vertex_handle(handles, i, smooth);
    let s = scale.clamp(0.0, 4.0);
    let (in_base, out_base) = if s <= 1.0 {
        (
            [d_in[0] * (1.0 - s) + m_smooth[0] * s, d_in[1] * (1.0 - s) + m_smooth[1] * s],
            [d_out[0] * (1.0 - s) + m_smooth[0] * s, d_out[1] * (1.0 - s) + m_smooth[1] * s],
        )
    } else {
        ([m_smooth[0] * s, m_smooth[1] * s], [m_smooth[0] * s, m_smooth[1] * s])
    };
    let (sn, cs) = turn_deg.to_radians().sin_cos();
    let rot = |v: [f64; 2]| [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs];
    (rot(in_base), rot(out_base))
}

/// A spline's line: smooth, a Catmull-Rom curve (`per` steps a span) through every point; straight,
/// its corners; closed back to the first when `closed`. (The plate view draws the same.)
pub fn curve(points: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    curve_with_handles(points, &[], smooth, closed, per)
}

/// A spline's line honoring per-vertex `[turn_deg, scale]` handles: matches uniform Catmull-Rom
/// when all handles are `[0, 1]`, collapses sharp unrotated spans (`[0, 0]` at both ends) to
/// straight segments, and smoothly transitions each vertex from pointy (`scale = 0`) to soft (`scale > 1`).
pub fn curve_with_handles(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    let custom = has_custom_handles(handles, smooth);
    if n < 2 || (!custom && (!smooth || n < 3)) || !has_curves(n, handles, smooth) {
        let mut out = points.to_vec();
        if closed && n > 2 {
            out.push(points[0]);
        }
        return out;
    }
    let spans = if closed { n } else { n - 1 };
    let tangents: Vec<([f64; 2], [f64; 2])> = (0..n).map(|i| vertex_tangents(points, handles, smooth, closed, i)).collect();
    let mut out = Vec::with_capacity(spans * per + 1);
    for i in 0..spans {
        let i1 = (i + 1) % n;
        let p1 = points[i];
        let p2 = points[i1];
        let h1 = vertex_handle(handles, i, smooth);
        let h2 = vertex_handle(handles, i1, smooth);
        if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
            out.push(p1);
            continue;
        }
        let m1 = tangents[i].1;
        let m2 = tangents[i1].0;
        let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
        let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
        for k in 0..per {
            let t = k as f64 / per as f64;
            let u = 1.0 - t;
            let (u2, t2) = (u * u, t * t);
            let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
            out.push([
                w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
                w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
            ]);
        }
    }
    out.push(if closed { points[0] } else { points[n - 1] });
    out
}

/// `n` points evenly along a closed line (its last point its first), from its first.
pub fn resample(line: &[[f64; 2]], n: usize) -> Vec<[f64; 2]> {
    let seg = |i: usize| (line[i + 1][0] - line[i][0]).hypot(line[i + 1][1] - line[i][1]);
    let total: f64 = (0..line.len().saturating_sub(1)).map(seg).sum();
    if total <= 1e-9 || n == 0 {
        return line.iter().take(n).copied().collect();
    }
    let mut out = Vec::with_capacity(n);
    let (mut i, mut walked) = (0usize, 0.0);
    for k in 0..n {
        let want = total * k as f64 / n as f64;
        while i + 2 < line.len() && walked + seg(i) < want {
            walked += seg(i);
            i += 1;
        }
        let t = if seg(i) > 1e-12 { ((want - walked) / seg(i)).clamp(0.0, 1.0) } else { 0.0 };
        out.push([line[i][0] + (line[i + 1][0] - line[i][0]) * t, line[i][1] + (line[i + 1][1] - line[i][1]) * t]);
    }
    out
}

/// A closed outline (its points, handles, smooth or straight) grown by `d` mm (shrunk below 0),
/// as a sketch's text: a curved one a curve through its offset samples, a straight one its corners
/// mitred.
fn offset_points(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, d: f64) -> Vec<[f64; 2]> {
    let curved = has_curves(points.len(), handles, smooth);
    let ring = if curved { resample(&curve_with_handles(points, handles, smooth, true, 12), 96) } else { points.to_vec() };
    let n = ring.len();
    // the side that grows: outward of a counter-clockwise ring is its right
    let area: f64 = (0..n).map(|i| { let (a, b) = (ring[i], ring[(i + 1) % n]); a[0] * b[1] - b[0] * a[1] }).sum::<f64>() * 0.5;
    let out = if area >= 0.0 { 1.0 } else { -1.0 };
    let normal = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-12);
        [dy / l * out, -dx / l * out]
    };
    let moved: Vec<[f64; 2]> = (0..n).map(|i| {
        let (prev, here, next) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let (n0, n1) = (normal(prev, here), normal(here, next));
        let m = [n0[0] + n1[0], n0[1] + n1[1]];
        let ml = m[0].hypot(m[1]).max(1e-9);
        let m = [m[0] / ml, m[1] / ml];
        // a mitre: as far along the bisector as keeps each side `d` away (no further than 4 d)
        let k = (d / (m[0] * n0[0] + m[1] * n0[1]).max(0.25)).clamp(-4.0 * d.abs(), 4.0 * d.abs());
        [here[0] + m[0] * k, here[1] + m[1] * k]
    }).collect();
    moved
}

/// A closed outline (its points, handles, smooth or straight) grown by `d` mm (shrunk below 0),
/// as a sketch's text.
fn offset_sketch(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, d: f64) -> String {
    let curved = has_curves(points.len(), handles, smooth);
    sketch_text(&offset_points(points, handles, smooth, d), curved)
}

/// A closed outline as a sketch's text: a smooth curve through its points, or a polygon on them.
fn sketch_text(points: &[[f64; 2]], smooth: bool) -> String {
    if smooth {
        let through: Vec<[f64; 2]> = points[1..].iter().copied().chain(std::iter::once(points[0])).collect();
        format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&points[..1]), pts(&through))
    } else {
        format!("Polygon{{points: [{}]}}", pts(points))
    }
}

/// Emit a loft section with matched sharp-corner indices `sharp` (`sharp[0] < sharp[1] < ...`):
/// each run from `sharp[j]` to `sharp[(j+1)%k]` becomes either an exact `LineTo` (when purely
/// straight) or a single seamless `SplineTo` sampled from `curve_with_handles` — producing one
/// clean B-rep face per smooth run with crisp vertical creases at every shared sharp corner and
/// zero artificial G1-tangent vertical seams.
fn spline_loft_runs_text(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool, sharp: &[usize]) -> String {
    let n = points.len();
    if n < 3 || sharp.is_empty() {
        let ring = resample(&curve_with_handles(points, handles, smooth, true, 12), LOFT_POINTS);
        let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
        return format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&ring[..1]), pts(&through));
    }
    // A single `SplineTo` closing back on `from` is compiled by the B-rep kernel as a periodic C2
    // closed curve (smoothing across the single sharp corner into a tight curvature hairpin). Split
    // a 1-corner loop into two open `SplineTo` halves so the single sharp corner stays a true C0 vertex.
    let splits: Vec<usize> = if sharp.len() == 1 && n >= 4 {
        let a = sharp[0];
        let b = (a + n / 2) % n;
        if a < b { vec![a, b] } else { vec![b, a] }
    } else {
        sharp.to_vec()
    };
    let tangents: Vec<([f64; 2], [f64; 2])> = (0..n).map(|i| vertex_tangents(points, handles, smooth, true, i)).collect();
    let per = 6usize;
    let k = splits.len();
    let mut segs = Vec::with_capacity(k);
    for j in 0..k {
        let a = splits[j];
        let b = splits[(j + 1) % k];
        let steps = if b > a { b - a } else { n - a + b };
        if steps == 1 {
            let h1 = vertex_handle(handles, a, smooth);
            let h2 = vertex_handle(handles, b, smooth);
            if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
                segs.push(format!("LineTo{{to: [{}, {}]}}", mm(points[b][0]), mm(points[b][1])));
                continue;
            }
        }
        let mut run_pts = Vec::with_capacity(steps * per);
        for s in 0..steps {
            let i0 = (a + s) % n;
            let i1 = (a + s + 1) % n;
            let p1 = points[i0];
            let p2 = points[i1];
            let h1 = vertex_handle(handles, i0, smooth);
            let h2 = vertex_handle(handles, i1, smooth);
            if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
                run_pts.push(p2);
                continue;
            }
            let m1 = tangents[i0].1;
            let m2 = tangents[i1].0;
            let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
            let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
            for step in 1..=per {
                let t = step as f64 / per as f64;
                let u = 1.0 - t;
                let (u2, t2) = (u * u, t * t);
                let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
                run_pts.push([
                    w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
                    w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
                ]);
            }
        }
        segs.push(format!("SplineTo{{points: [{}]}}", pts(&run_pts)));
    }
    format!("Path{{from: {} segs: [{}]}}", pts(&[points[splits[0]]]), segs.join(" "))
}

/// A closed outline honoring per-vertex `[turn_deg, scale]` handles: emits exact `CubicTo` /
/// `LineTo` path segments when any vertex has a custom handle, collapsing to `Polygon` if every
/// vertex was scaled to sharp (`0`), or delegating to `sketch_text` when all handles are default.
fn spline_sketch_text(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool) -> String {
    if !has_custom_handles(handles, smooth) {
        return sketch_text(points, smooth);
    }
    let n = points.len();
    if n < 3 || !has_curves(n, handles, smooth) {
        return format!("Polygon{{points: [{}]}}", pts(points));
    }
    // Start at the first sharp/C0 vertex (if any) so contiguous C1 runs stay unsplit in `segs`.
    let start_idx = (0..n).find(|&i| vertex_handle(handles, i, smooth)[1] < 0.999).unwrap_or(0);
    let tangents: Vec<([f64; 2], [f64; 2])> = (0..n).map(|i| vertex_tangents(points, handles, smooth, true, i)).collect();
    let mut segs = Vec::with_capacity(n);
    for step in 0..n {
        let i0 = (start_idx + step) % n;
        let i1 = (start_idx + step + 1) % n;
        let p1 = points[i0];
        let p2 = points[i1];
        let h1 = vertex_handle(handles, i0, smooth);
        let h2 = vertex_handle(handles, i1, smooth);
        if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(p2[0]), mm(p2[1])));
        } else {
            let m1 = tangents[i0].1;
            let m2 = tangents[i1].0;
            let c1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
            let c2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
            segs.push(format!(
                "CubicTo{{c1: [{}, {}] c2: [{}, {}] to: [{}, {}]}}",
                mm4(c1[0]), mm4(c1[1]), mm4(c2[0]), mm4(c2[1]), mm(p2[0]), mm(p2[1])
            ));
        }
    }
    format!("Path{{from: {} segs: [{}]}}", pts(&[points[start_idx]]), segs.join(" "))
}

/// `points` scaled by `k` about `about`.
fn scaled(points: &[[f64; 2]], about: [f64; 2], k: f64) -> Vec<[f64; 2]> {
    points.iter().map(|p| [about[0] + (p[0] - about[0]) * k, about[1] + (p[1] - about[1]) * k]).collect()
}

/// `points` scaled by `k` and turned `twist_deg` degrees CCW about `about`.
pub fn transformed(points: &[[f64; 2]], about: [f64; 2], k: f64, twist_deg: f64) -> Vec<[f64; 2]> {
    if twist_deg.abs() < 1e-9 {
        return scaled(points, about, k);
    }
    let (sn, cs) = twist_deg.to_radians().sin_cos();
    points
        .iter()
        .map(|p| {
            let rx = (p[0] - about[0]) * k;
            let ry = (p[1] - about[1]) * k;
            [about[0] + rx * cs - ry * sn, about[1] + rx * sn + ry * cs]
        })
        .collect()
}

/// Remove consecutive duplicate vertices (within 1e-4 mm) from a closed ring.
fn dedup_ring(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-4) {
            out.push(p);
        }
    }
    while out.len() > 2 && (out[0][0] - out[out.len() - 1][0]).hypot(out[0][1] - out[out.len() - 1][1]) <= 1e-4 {
        out.pop();
    }
    out
}

/// Analytical 2D outline reconstructed from a closed planar region loop so `Make::ExtrudeRegion`
/// builds true cylindrical/NURBS B-rep surfaces instead of faceted polygonal prisms.
#[derive(Clone, Debug)]
enum RegionOutline {
    Circle { center: [f64; 2], radius: f64 },
    Polygon(Vec<[f64; 2]>),
    Path { start: [f64; 2], segs: Vec<RegionSeg> },
}

#[derive(Clone, Debug)]
enum RegionSeg {
    Line([f64; 2]),
    Arc { through: [f64; 2], to: [f64; 2] },
    Spline(Vec<[f64; 2]>),
}

/// Cosine threshold (~23 deg) below which a corner stays sharp (keeps 3..=15-sided regular
/// polygons crisp while allowing 6-seg rounded-rect arcs at 15 deg and 64-seg circles at 5.6 deg
/// to reconstruct as exact analytical arcs).
const REGION_SHARP_COS: f64 = 0.92;

fn circumcircle_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-10 {
        return None;
    }
    let s = |p: [f64; 2]| p[0] * p[0] + p[1] * p[1];
    let cx = (s(a) * (b[1] - c[1]) + s(b) * (c[1] - a[1]) + s(c) * (a[1] - b[1])) / d;
    let cy = (s(a) * (c[0] - b[0]) + s(b) * (a[0] - c[0]) + s(c) * (b[0] - a[0])) / d;
    let r = (a[0] - cx).hypot(a[1] - cy);
    if !cx.is_finite() || !cy.is_finite() || !r.is_finite() || r <= 1e-3 || r >= 1e6 {
        return None;
    }
    Some(([cx, cy], r))
}

fn pt_line_dist_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    if len < 1e-12 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len
}

fn wrap_pi(mut a: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let pi = std::f64::consts::PI;
    while a <= -pi {
        a += tau;
    }
    while a > pi {
        a -= tau;
    }
    a
}

fn round_mm(p: [f64; 2]) -> [f64; 2] {
    [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0]
}

fn arc_tol(r: f64) -> f64 {
    // Tight enough to reject ellipses/freehand splines, loose enough to tolerate 0.001 mm
    // script rounding and legacy 64-gon chord-sagitta endpoints (~0.12% of r).
    0.015_f64.max(r * 1.5e-3)
}

/// Verify an `ArcTo{to, through}` stays strictly non-degenerate after scaling by `min_scale`
/// and rounding to `0.001 mm` (matching `mm()`).
fn arc_valid_after_mm(start: [f64; 2], through: [f64; 2], to: [f64; 2], min_scale: f64) -> bool {
    let s = min_scale.clamp(0.05, 1.0);
    let a = round_mm([start[0] * s, start[1] * s]);
    let m = round_mm([through[0] * s, through[1] * s]);
    let b = round_mm([to[0] * s, to[1] * s]);
    let dab = (b[0] - a[0]).hypot(b[1] - a[1]);
    let dam = (m[0] - a[0]).hypot(m[1] - a[1]);
    let dmb = (b[0] - m[0]).hypot(b[1] - m[1]);
    if dab < 0.02 || dam < 0.02 || dmb < 0.02 {
        return false;
    }
    let cross = ((m[0] - a[0]) * (b[1] - a[1]) - (m[1] - a[1]) * (b[0] - a[0])).abs();
    let sagitta = cross / dab;
    cross > 1e-5 && sagitta > 0.005
}

/// Test whether `run` lies monotonically on one exact circle `(center, radius, a0, sweep_rad)`.
fn fit_circle_run(run: &[[f64; 2]], closed: bool, strict: bool) -> Option<([f64; 2], f64, f64, f64)> {
    let n = run.len();
    if closed {
        if n < 24 {
            return None;
        }
    } else if n < 3 {
        return None;
    }
    let (p0, pm, p1) = if closed {
        (run[0], run[n / 3], run[(2 * n) / 3])
    } else {
        let m = n - 1;
        let chord_end = (run[m][0] - run[0][0]).hypot(run[m][1] - run[0][1]);
        let chord_mid = (run[m / 2][0] - run[0][0]).hypot(run[m / 2][1] - run[0][1]);
        if m >= 6 && chord_end < chord_mid * 0.5 {
            (run[0], run[m / 3], run[(2 * m) / 3])
        } else {
            (run[0], run[m / 2], run[m])
        }
    };
    let (c, r) = circumcircle_2d(p0, pm, p1)?;
    let tol = if strict { 0.003_f64.max(r * 3e-4) } else { arc_tol(r) };
    for &p in run {
        if ((p[0] - c[0]).hypot(p[1] - c[1]) - r).abs() > tol {
            return None;
        }
    }
    let steps = if closed { n } else { n - 1 };
    let mut sweep = 0.0;
    let mut dir: f64 = 0.0;
    let a0 = (run[0][1] - c[1]).atan2(run[0][0] - c[0]);
    for i in 0..steps {
        let a = run[i];
        let b = run[(i + 1) % n];
        let aa = (a[1] - c[1]).atan2(a[0] - c[0]);
        let ab = (b[1] - c[1]).atan2(b[0] - c[0]);
        let da = wrap_pi(ab - aa);
        if da.abs() < 1e-6 || da.abs() > 0.45 {
            return None;
        }
        if dir == 0.0 {
            dir = da.signum();
        } else if da.signum() != dir {
            return None;
        }
        sweep += da;
    }
    // Reject sharp internal corners inside the fitted run.
    let corner_range = if closed { 0..n } else { 1..(n - 1) };
    for i in corner_range {
        let prev = run[(i + n - 1) % n];
        let curr = run[i];
        let next = run[(i + 1) % n];
        let d0 = [curr[0] - prev[0], curr[1] - prev[1]];
        let d1 = [next[0] - curr[0], next[1] - curr[1]];
        let l0 = d0[0].hypot(d0[1]);
        let l1 = d1[0].hypot(d1[1]);
        if l0 > 1e-9 && l1 > 1e-9 {
            let cos = (d0[0] * d1[0] + d0[1] * d1[1]) / (l0 * l1);
            if cos < 0.90 {
                return None;
            }
        }
    }
    if closed {
        if (sweep.abs() - std::f64::consts::TAU).abs() > 0.05 {
            return None;
        }
    } else if sweep.abs() < 0.03 || sweep.abs() >= std::f64::consts::TAU - 1e-3 {
        return None;
    }
    Some((c, r, a0, sweep))
}

fn emit_arc_segs(
    out: &mut Vec<RegionSeg>,
    start: [f64; 2],
    end: [f64; 2],
    c: [f64; 2],
    r: f64,
    a0: f64,
    sweep: f64,
    min_scale: f64,
) {
    // Split arcs wider than 200 deg at their exact midpoint so `circumcircle(start, through, end)`
    // in the B-rep kernel is always widely conditioned (even for 350 deg Pac-Man arcs).
    if sweep.abs() > 200.0_f64.to_radians() {
        let half = sweep * 0.5;
        let am = a0 + half;
        let mid = [c[0] + r * am.cos(), c[1] + r * am.sin()];
        emit_arc_segs(out, start, mid, c, r, a0, half, min_scale);
        emit_arc_segs(out, mid, end, c, r, am, half, min_scale);
        return;
    }
    let am = a0 + sweep * 0.5;
    let through = [c[0] + r * am.cos(), c[1] + r * am.sin()];
    if arc_valid_after_mm(start, through, end, min_scale) {
        out.push(RegionSeg::Arc { through, to: end });
    } else {
        out.push(RegionSeg::Line(end));
    }
}

fn collinear_end(chain: &[[f64; 2]], start: usize) -> usize {
    let m = chain.len() - 1;
    let mut best = start + 1;
    for end in (start + 2)..=m {
        let a = chain[start];
        let b = chain[end];
        let ab = [b[0] - a[0], b[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        if len2 < 1e-12 {
            break;
        }
        let mut ok = true;
        let mut prev_proj = 0.0_f64;
        for &p in &chain[(start + 1)..end] {
            if pt_line_dist_2d(p, a, b) > 1e-3 {
                ok = false;
                break;
            }
            let proj = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2;
            if proj <= prev_proj || proj >= 1.0 {
                ok = false;
                break;
            }
            prev_proj = proj;
        }
        if ok {
            best = end;
        } else {
            break;
        }
    }
    best
}

fn maximal_arc_from(chain: &[[f64; 2]], start: usize) -> Option<(usize, [f64; 2], f64, f64, f64)> {
    let m = chain.len() - 1;
    if start + 3 > m {
        return None;
    }
    let mut best = fit_circle_run(&chain[start..=(start + 3)], false, true)
        .map(|(c, r, a0, sw)| (start + 3, c, r, a0, sw))?;
    for end in (start + 4)..=m {
        if let Some((c, r, a0, sw)) = fit_circle_run(&chain[start..=end], false, true) {
            best = (end, c, r, a0, sw);
        } else {
            break;
        }
    }
    // Inside a mixed/unsplit smooth chain, require at least a 35 deg sweep so smoothly varying
    // non-circular curves (ellipses, organic freehand splines) never fracture into tiny osculating
    // arc patches and instead become a single smooth B-spline face.
    (best.4.abs() >= 35.0_f64.to_radians()).then_some(best)
}

fn seg_len(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Segment an open chain (between sharp corners, or a rotated smooth closed loop) into exact
/// lines, circular arcs, and smooth Catmull-Rom B-splines.
fn segment_open_chain(chain: &[[f64; 2]], min_scale: f64, out: &mut Vec<RegionSeg>) {
    let m = chain.len() - 1;
    if m == 0 {
        return;
    }
    if m == 1 {
        out.push(RegionSeg::Line(chain[1]));
        return;
    }
    if collinear_end(chain, 0) == m {
        out.push(RegionSeg::Line(chain[m]));
        return;
    }
    if let Some((c, r, a0, sweep)) = fit_circle_run(chain, false, false) {
        emit_arc_segs(out, chain[0], chain[m], c, r, a0, sweep, min_scale);
        return;
    }
    let is_long_straight_step = |idx: usize| -> bool {
        if idx >= m {
            return false;
        }
        let cur = seg_len(chain[idx], chain[idx + 1]);
        let next_short = idx + 2 <= m && cur > 2.2 * seg_len(chain[idx + 1], chain[idx + 2]).max(1e-6);
        let prev_short = idx > 0 && cur > 2.2 * seg_len(chain[idx - 1], chain[idx]).max(1e-6);
        next_short || prev_short
    };
    let mut i = 0;
    while i < m {
        let col = collinear_end(chain, i);
        if col >= i + 2 {
            out.push(RegionSeg::Line(chain[col]));
            i = col;
            continue;
        }
        if let Some((end, c, r, a0, sweep)) = maximal_arc_from(chain, i) {
            emit_arc_segs(out, chain[i], chain[end], c, r, a0, sweep, min_scale);
            i = end;
            continue;
        }
        if i + 1 == m
            || maximal_arc_from(chain, i + 1).is_some()
            || is_long_straight_step(i)
        {
            out.push(RegionSeg::Line(chain[i + 1]));
            i += 1;
            continue;
        }
        // Accumulate a smooth non-circular curve run until the next straight/arc transition.
        let mut end = i + 1;
        while end < m {
            if collinear_end(chain, end) >= end + 2
                || maximal_arc_from(chain, end).is_some()
                || is_long_straight_step(end)
            {
                break;
            }
            end += 1;
        }
        if end == i + 1 {
            out.push(RegionSeg::Line(chain[end]));
        } else {
            out.push(RegionSeg::Spline(chain[(i + 1)..=end].to_vec()));
        }
        i = end;
    }
}

/// Pick the best starting vertex for a smooth closed ring that failed the full-circle check
/// (e.g., a rounded rectangle's straight-to-arc tangent vertex or a shallow circle-circle cusp).
fn best_smooth_ring_start(pts: &[[f64; 2]]) -> usize {
    let n = pts.len();
    let lens: Vec<f64> = (0..n).map(|i| seg_len(pts[i], pts[(i + 1) % n])).collect();
    // 1. Prefer a dramatic edge-length jump (e.g. rounded rectangle straight side -> corner arc).
    let mut best_ratio = 2.0_f64;
    let mut best_idx = None;
    for i in 0..n {
        let prev = lens[(i + n - 1) % n].max(1e-6);
        let next = lens[i].max(1e-6);
        let r = (next / prev).max(prev / next);
        if r > best_ratio {
            best_ratio = r;
            best_idx = Some(i);
        }
    }
    if let Some(idx) = best_idx {
        return idx;
    }
    // 2. Otherwise prefer maximum signed curvature jump (e.g. shallow intersection of two circles).
    let curv: Vec<f64> = (0..n)
        .map(|i| {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            let d0 = [b[0] - a[0], b[1] - a[1]];
            let d1 = [c[0] - b[0], c[1] - b[1]];
            let d2 = [c[0] - a[0], c[1] - a[1]];
            let denom = (d0[0].hypot(d0[1]) * d1[0].hypot(d1[1]) * d2[0].hypot(d2[1])).max(1e-12);
            2.0 * (d0[0] * d1[1] - d0[1] * d1[0]) / denom
        })
        .collect();
    let mut best_jump = 0.0_f64;
    let mut jump_idx = 0;
    for i in 0..n {
        let jump = (curv[i] - curv[(i + n - 1) % n]).abs();
        if jump > best_jump {
            best_jump = jump;
            jump_idx = i;
        }
    }
    jump_idx
}

/// Decompose a closed planar region ring into analytical curves (`Circle`, `Polygon`, or `Path`
/// with `LineTo` / `ArcTo` / `SplineTo`).
fn decompose_region_loop(ring: &[[f64; 2]], min_scale: f64) -> RegionOutline {
    let pts = dedup_ring(ring);
    let n = pts.len();
    if n < 3 {
        return RegionOutline::Polygon(pts);
    }
    let mut sharp = Vec::new();
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let d0 = [curr[0] - prev[0], curr[1] - prev[1]];
        let d1 = [next[0] - curr[0], next[1] - curr[1]];
        let l0 = d0[0].hypot(d0[1]);
        let l1 = d1[0].hypot(d1[1]);
        if l0 > 1e-9 && l1 > 1e-9 {
            let cos = (d0[0] * d1[0] + d0[1] * d1[1]) / (l0 * l1);
            if cos < REGION_SHARP_COS {
                sharp.push(i);
            }
        }
    }
    if sharp.len() == n {
        return RegionOutline::Polygon(pts);
    }
    if sharp.is_empty() {
        if let Some((center, radius, _, _)) = fit_circle_run(&pts, true, false) {
            return RegionOutline::Circle { center, radius };
        }
        let start_idx = best_smooth_ring_start(&pts);
        let mut chain = Vec::with_capacity(n + 1);
        for k in 0..=n {
            chain.push(pts[(start_idx + k) % n]);
        }
        let mut segs = Vec::new();
        segment_open_chain(&chain, min_scale, &mut segs);
        if segs.iter().all(|s| matches!(s, RegionSeg::Line(_))) {
            return RegionOutline::Polygon(pts);
        }
        return RegionOutline::Path { start: chain[0], segs };
    }
    let mut segs = Vec::new();
    let sc = sharp.len();
    for s in 0..sc {
        let a = sharp[s];
        let b = sharp[(s + 1) % sc];
        let len = if b > a { b - a + 1 } else { n - a + b + 1 };
        let mut chain = Vec::with_capacity(len);
        for k in 0..len {
            chain.push(pts[(a + k) % n]);
        }
        segment_open_chain(&chain, min_scale, &mut segs);
    }
    if segs.iter().all(|s| matches!(s, RegionSeg::Line(_))) {
        let mut poly = Vec::with_capacity(segs.len());
        poly.push(pts[sharp[0]]);
        for seg in segs.iter().take(segs.len().saturating_sub(1)) {
            if let RegionSeg::Line(p) = *seg {
                poly.push(p);
            }
        }
        return RegionOutline::Polygon(if poly.len() >= 3 { poly } else { pts });
    }
    RegionOutline::Path { start: pts[sharp[0]], segs }
}

fn transform_pt_2d(p: [f64; 2], about: [f64; 2], k: f64, twist_deg: f64) -> [f64; 2] {
    if twist_deg.abs() < 1e-9 {
        return [about[0] + (p[0] - about[0]) * k, about[1] + (p[1] - about[1]) * k];
    }
    let (sn, cs) = twist_deg.to_radians().sin_cos();
    let rx = (p[0] - about[0]) * k;
    let ry = (p[1] - about[1]) * k;
    [about[0] + rx * cs - ry * sn, about[1] + rx * sn + ry * cs]
}

fn transform_region_outline(outline: &RegionOutline, about: [f64; 2], k: f64, twist_deg: f64) -> RegionOutline {
    let xf = |p: [f64; 2]| transform_pt_2d(p, about, k, twist_deg);
    match outline {
        RegionOutline::Circle { center, radius } => RegionOutline::Circle {
            center: xf(*center),
            radius: (radius * k).max(1e-3),
        },
        RegionOutline::Polygon(pts) => RegionOutline::Polygon(pts.iter().copied().map(xf).collect()),
        RegionOutline::Path { start, segs } => RegionOutline::Path {
            start: xf(*start),
            segs: segs
                .iter()
                .map(|seg| match seg {
                    RegionSeg::Line(to) => RegionSeg::Line(xf(*to)),
                    RegionSeg::Arc { through, to } => RegionSeg::Arc { through: xf(*through), to: xf(*to) },
                    RegionSeg::Spline(pts) => RegionSeg::Spline(pts.iter().copied().map(xf).collect()),
                })
                .collect(),
        },
    }
}

fn region_outline_text(outline: &RegionOutline) -> String {
    match outline {
        RegionOutline::Circle { center, radius } => {
            format!("Circle{{radius: {} at: [{}, {}]}}", mm(*radius), mm(center[0]), mm(center[1]))
        }
        RegionOutline::Polygon(points) => format!("Polygon{{points: [{}]}}", pts(points)),
        RegionOutline::Path { start, segs } => {
            let parts: Vec<String> = segs
                .iter()
                .map(|seg| match seg {
                    RegionSeg::Line(to) => format!("LineTo{{to: [{}, {}]}}", mm(to[0]), mm(to[1])),
                    RegionSeg::Arc { through, to } => format!(
                        "ArcTo{{to: [{}, {}] through: [{}, {}]}}",
                        mm(to[0]),
                        mm(to[1]),
                        mm(through[0]),
                        mm(through[1])
                    ),
                    RegionSeg::Spline(points) => format!("SplineTo{{points: [{}]}}", pts(points)),
                })
                .collect();
            format!("Path{{from: [{}, {}] segs: [{}]}}", mm(start[0]), mm(start[1]), parts.join(" "))
        }
    }
}

/// Reconstruct an analytical Splash sketch (`Circle{...}` or `Path{...}` with `ArcTo`/`SplineTo`)
/// from a densely sampled polygonal loop when it represents smooth curves, returning `(text, seg_count)`.
/// Returns `None` for genuine sharp polygons (triangles, rectangles, stars, <=15-gon regular polygons).
pub fn upgrade_faceted_polygon(ring: &[[f64; 2]]) -> Option<(String, usize)> {
    let outline = decompose_region_loop(ring, 1.0);
    match &outline {
        RegionOutline::Polygon(_) => None,
        RegionOutline::Circle { .. } => Some((region_outline_text(&outline), 1)),
        RegionOutline::Path { segs, .. } => Some((region_outline_text(&outline), segs.len())),
    }
}

/// Convert a closed planar region loop (e.g. a densely sampled `ExtrudeRegion` crescent, lens,
/// circle, rounded rectangle, or polygon) into a compact, editable vector spline
/// `(points, smooth, handles)` with sharp corners (`scale = 0`) at cusps/line junctions and
/// clean smooth control points (`scale = 1`) along curved arcs and freeform spans.
pub fn region_to_vector_spline(ring: &[[f64; 2]]) -> (Vec<[f64; 2]>, bool, Vec<[f64; 2]>) {
    let round_pt = |p: [f64; 2]| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0];
    let norm2 = |v: [f64; 2]| -> [f64; 2] {
        let l = v[0].hypot(v[1]);
        if l > 1e-12 { [v[0] / l, v[1] / l] } else { [1.0, 0.0] }
    };
    let outline = decompose_region_loop(ring, 1.0);
    match outline {
        RegionOutline::Circle { center, radius } => {
            let n = 8usize;
            let pts: Vec<[f64; 2]> = (0..n)
                .map(|i| {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    round_pt([center[0] + radius * a.cos(), center[1] + radius * a.sin()])
                })
                .collect();
            (pts, true, Vec::new())
        }
        RegionOutline::Polygon(poly) => {
            let pts: Vec<[f64; 2]> = dedup_ring(&poly).into_iter().map(round_pt).collect();
            (pts, false, Vec::new())
        }
        RegionOutline::Path { start, segs } => {
            #[derive(Clone)]
            enum Prim {
                Line { from: [f64; 2], to: [f64; 2] },
                Arc { from: [f64; 2], to: [f64; 2], center: [f64; 2], radius: f64, a0: f64, sweep: f64 },
                Spline { pts: Vec<[f64; 2]> },
            }
            impl Prim {
                fn start(&self) -> [f64; 2] {
                    match self {
                        Self::Line { from, .. } | Self::Arc { from, .. } => *from,
                        Self::Spline { pts } => pts[0],
                    }
                }
                fn is_line(&self) -> bool {
                    matches!(self, Self::Line { .. })
                }
                fn tangents(&self, norm2: &dyn Fn([f64; 2]) -> [f64; 2]) -> ([f64; 2], [f64; 2]) {
                    match self {
                        Self::Line { from, to } => {
                            let d = norm2([to[0] - from[0], to[1] - from[1]]);
                            (d, d)
                        }
                        Self::Arc { a0, sweep, .. } => {
                            let s = sweep.signum();
                            let t0 = [-s * a0.sin(), s * a0.cos()];
                            let a1 = a0 + sweep;
                            let t1 = [-s * a1.sin(), s * a1.cos()];
                            (t0, t1)
                        }
                        Self::Spline { pts } => {
                            let n = pts.len();
                            let t0 = norm2([pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]]);
                            let t1 = norm2([pts[n - 1][0] - pts[n - 2][0], pts[n - 1][1] - pts[n - 2][1]]);
                            (t0, t1)
                        }
                    }
                }
            }

            let mut prims: Vec<Prim> = Vec::with_capacity(segs.len());
            let mut cur = start;
            for seg in segs {
                match seg {
                    RegionSeg::Line(to) => {
                        if seg_len(cur, to) > 1e-4 {
                            prims.push(Prim::Line { from: cur, to });
                            cur = to;
                        }
                    }
                    RegionSeg::Arc { through, to } => {
                        if let Some((center, radius)) = circumcircle_2d(cur, through, to) {
                            let a0 = (cur[1] - center[1]).atan2(cur[0] - center[0]);
                            let am = (through[1] - center[1]).atan2(through[0] - center[0]);
                            let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                            let mut d0 = wrap_pi(am - a0);
                            let mut d1 = wrap_pi(a1 - am);
                            if d0 * d1 < 0.0 {
                                // Choose the consistent orientation through `am`.
                                if d0.abs() > d1.abs() {
                                    d1 += if d0 > 0.0 { std::f64::consts::TAU } else { -std::f64::consts::TAU };
                                } else {
                                    d0 += if d1 > 0.0 { std::f64::consts::TAU } else { -std::f64::consts::TAU };
                                }
                            }
                            let sweep = d0 + d1;
                            if sweep.abs() > 1e-4 {
                                prims.push(Prim::Arc { from: cur, to, center, radius, a0, sweep });
                                cur = to;
                                continue;
                            }
                        }
                        if seg_len(cur, to) > 1e-4 {
                            prims.push(Prim::Line { from: cur, to });
                            cur = to;
                        }
                    }
                    RegionSeg::Spline(pts) => {
                        let mut chain = Vec::with_capacity(pts.len() + 1);
                        chain.push(cur);
                        for p in pts {
                            if seg_len(*chain.last().unwrap(), p) > 1e-4 {
                                chain.push(p);
                            }
                        }
                        if chain.len() >= 2 {
                            cur = *chain.last().unwrap();
                            prims.push(Prim::Spline { pts: chain });
                        }
                    }
                }
            }
            if prims.is_empty() {
                let pts: Vec<[f64; 2]> = dedup_ring(ring).into_iter().map(round_pt).collect();
                return (pts, false, Vec::new());
            }

            // Recombine consecutive circular arcs belonging to the exact same circle (e.g. >200 deg
            // crescent arcs that `emit_arc_segs` split at their midpoint) so interior vector points
            // distribute evenly across the full arc.
            let same_arc = |a: &Prim, b: &Prim| -> Option<Prim> {
                let (
                    Prim::Arc { from, center: ca, radius: ra, a0, sweep: sa, .. },
                    Prim::Arc { to, center: cb, radius: rb, sweep: sb, .. },
                ) = (a, b) else {
                    return None;
                };
                let tol = 0.05_f64.max(ra * 5e-3);
                if (ca[0] - cb[0]).hypot(ca[1] - cb[1]) <= tol
                    && (ra - rb).abs() <= tol
                    && sa * sb > 0.0
                    && (sa + sb).abs() < std::f64::consts::TAU - 1e-3
                {
                    Some(Prim::Arc { from: *from, to: *to, center: *ca, radius: *ra, a0: *a0, sweep: sa + sb })
                } else {
                    None
                }
            };
            let mut merged: Vec<Prim> = Vec::with_capacity(prims.len());
            for p in prims {
                if let Some(last) = merged.last() {
                    if let Some(comb) = same_arc(last, &p) {
                        *merged.last_mut().unwrap() = comb;
                        continue;
                    }
                }
                merged.push(p);
            }
            if merged.len() >= 2 {
                if let Some(comb) = same_arc(merged.last().unwrap(), &merged[0]) {
                    merged.pop();
                    merged[0] = comb;
                }
            }

            let m = merged.len();
            let mut raw_pts: Vec<([f64; 2], bool)> = Vec::new();
            for i in 0..m {
                let prev = &merged[(i + m - 1) % m];
                let cur_p = &merged[i];
                let (_, t_in) = prev.tangents(&norm2);
                let (t_out, _) = cur_p.tangents(&norm2);
                let dot = t_in[0] * t_out[0] + t_in[1] * t_out[1];
                let sharp = prev.is_line() || cur_p.is_line() || dot < 0.96;
                raw_pts.push((cur_p.start(), sharp));
                match cur_p {
                    Prim::Line { .. } => {}
                    Prim::Arc { center, radius, a0, sweep, .. } => {
                        let k = (sweep.abs() / 48.0_f64.to_radians()).ceil().max(2.0) as usize;
                        for step in 1..k {
                            let a = a0 + sweep * (step as f64 / k as f64);
                            raw_pts.push(([center[0] + radius * a.cos(), center[1] + radius * a.sin()], false));
                        }
                    }
                    Prim::Spline { pts } if pts.len() >= 3 => {
                        let mut lens = Vec::with_capacity(pts.len());
                        lens.push(0.0_f64);
                        for w in pts.windows(2) {
                            lens.push(lens.last().unwrap() + seg_len(w[0], w[1]));
                        }
                        let total = *lens.last().unwrap();
                        let mut turn = 0.0_f64;
                        for j in 1..(pts.len() - 1) {
                            let d0 = norm2([pts[j][0] - pts[j - 1][0], pts[j][1] - pts[j - 1][1]]);
                            let d1 = norm2([pts[j + 1][0] - pts[j][0], pts[j + 1][1] - pts[j][1]]);
                            turn += (d0[0] * d1[0] + d0[1] * d1[1]).clamp(-1.0, 1.0).acos();
                        }
                        let k = (turn / 48.0_f64.to_radians()).ceil().clamp(2.0, 8.0) as usize;
                        if total > 1e-4 {
                            let mut seg_i = 0usize;
                            for step in 1..k {
                                let target = total * (step as f64 / k as f64);
                                while seg_i + 2 < pts.len() && lens[seg_i + 1] < target {
                                    seg_i += 1;
                                }
                                let seg_d = (lens[seg_i + 1] - lens[seg_i]).max(1e-9);
                                let u = ((target - lens[seg_i]) / seg_d).clamp(0.0, 1.0);
                                let a = pts[seg_i];
                                let b = pts[seg_i + 1];
                                raw_pts.push(([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u], false));
                            }
                        }
                    }
                    Prim::Spline { .. } => {}
                }
            }

            // Dedup consecutive near-identical points while preserving any sharp corner flag.
            let mut clean: Vec<([f64; 2], bool)> = Vec::with_capacity(raw_pts.len());
            for (p, sh) in raw_pts {
                let p = round_pt(p);
                if let Some(last) = clean.last_mut() {
                    if seg_len(last.0, p) < 0.05 {
                        last.1 |= sh;
                        continue;
                    }
                }
                clean.push((p, sh));
            }
            while clean.len() > 3 && seg_len(clean[0].0, clean.last().unwrap().0) < 0.05 {
                let (_, sh) = clean.pop().unwrap();
                clean[0].1 |= sh;
            }
            if clean.len() < 3 {
                let pts: Vec<[f64; 2]> = dedup_ring(ring).into_iter().map(round_pt).collect();
                return (pts, false, Vec::new());
            }
            let all_sharp = clean.iter().all(|(_, sh)| *sh);
            let all_smooth = clean.iter().all(|(_, sh)| !*sh);
            let points: Vec<[f64; 2]> = clean.iter().map(|(p, _)| *p).collect();
            if all_sharp {
                (points, false, Vec::new())
            } else if all_smooth {
                (points, true, Vec::new())
            } else {
                let handles = clean.iter().map(|(_, sh)| if *sh { [0.0, 0.0] } else { [0.0, 1.0] }).collect();
                (points, true, handles)
            }
        }
    }
}


/// The marker the script starts with: what makes a script a sketch.
pub const MARK: &str = "// Fab sketch:";

/// The script's helpers: a spline's points closed, its outline (a section's sketch, about the
/// bed's origin).
const HELPERS: &str = r#"fn closed(s) { return for i in 0..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } } }
fn outline(s) { return if s.smooth { Path{from: s.points[0] segs: [SplineTo{points: for i in 1..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } }}]} } else { Polygon{points: s.points} } }
fn section(s) { return Section{sketch: outline(s) at: s.z} }
"#;

fn mm(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v == 0.0 { "0".into() } else { format!("{v}mm") }
}

fn mm4(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    if v == 0.0 { "0".into() } else { format!("{v}mm") }
}

fn deg(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v.abs() < 1e-9 { "0°".to_string() } else { format!("{v}°") }
}

fn place_on_plane(expr: &str, pl: SketchPlane) -> String {
    let (at, rot) = pl.to_script_at_rotate();
    let mut opts = Vec::new();
    if at.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("at: [{}, {}, {}]", mm(at[0]), mm(at[1]), mm(at[2])));
    }
    if rot.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("rotate: [{}, {}, {}]", deg(rot[0]), deg(rot[1]), deg(rot[2])));
    }
    if opts.is_empty() {
        format!("m.brep.place({expr}, {{}})")
    } else {
        format!("m.brep.place({expr}, {{{}}})", opts.join(" "))
    }
}

/// A shape's outline as the kernel draws it exactly, where its points only approximate it: a
/// rectangle with round corners (its four corners, filleted: straight sides and true arcs) or a
/// circle. Scaled by `k` about the points' middle (a taper's), then grown by `grow` mm (a wall's
/// side; below 0: shrunk, a corner sharp once its rounding is used up). None for any other
/// spline, whose points are its outline (a polygon, a star, a sharp rectangle: exact already),
/// or a shape grown to nothing.
fn exact_outline(sp: &Spline, k: f64, grow: f64, twist_deg: f64) -> Option<String> {
    let w: Vec<f64> = sp.shape.as_ref()?.split_whitespace().skip(1).map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let kind = sp.shape.as_ref()?.split_whitespace().next()?;
    let [cx, cy, sx, sy, corner, _sides, turn] = w[..] else { return None };
    let c = sp.centre();
    let at = [c[0] + (cx - c[0]) * k, c[1] + (cy - c[1]) * k];
    match kind {
        "circle" => {
            let r = sx.abs() * k + grow;
            (r > 1e-6).then(|| format!("Circle{{radius: {} at: [{}, {}]}}", mm(r), mm(at[0]), mm(at[1])))
        }
        "rect" if corner > 1e-6 => {
            let (hw, hh) = (sx.abs() * 0.5 * k + grow, sy.abs() * 0.5 * k + grow);
            if hw <= 1e-6 || hh <= 1e-6 {
                return None;
            }
            // (arcs that meet leave no side between them: a hair of one stays)
            let r = (corner.min(sx.abs() * 0.5).min(sy.abs() * 0.5) * k + grow).max(0.0).min(hw.min(hh) * 0.999);
            let (sn, cs) = (turn + twist_deg).to_radians().sin_cos();
            let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|p| [at[0] + p[0] * cs - p[1] * sn, at[1] + p[0] * sn + p[1] * cs]);
            Some(format!("Polygon{{points: [{}] fillet: {}}}", pts(&corners), if r > 1e-6 { mm(r) } else { "0".into() }))
        }
        _ => None,
    }
}

fn pts(points: &[[f64; 2]]) -> String {
    points.iter().map(|p| format!("[{}, {}]", mm(p[0]), mm(p[1]))).collect::<Vec<_>>().join(" ")
}

fn points_centre(points: &[[f64; 2]]) -> [f64; 2] {
    let (lo, hi) = points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

fn parse_pts(s: &str) -> Option<Vec<[f64; 2]>> {
    let s = s.trim();
    if s.is_empty() {
        return Some(Vec::new());
    }
    s.split("] [")
        .map(|p| {
            let p = p.trim_matches(|c| c == '[' || c == ']');
            let (x, y) = p.split_once(',')?;
            Some([num(x)?, num(y)?])
        })
        .collect()
}

impl Spline {
    /// Whether any vertex has custom `[turn_deg, scale]` shaping handles.
    pub fn has_custom_handles(&self) -> bool {
        has_custom_handles(&self.handles, self.smooth)
    }

    /// Whether any vertex produces a curved span (`scale > 0`).
    pub fn has_curves(&self) -> bool {
        has_curves(self.points.len(), &self.handles, self.smooth)
    }

    /// Its points' middle (the middle of their box).
    pub fn centre(&self) -> [f64; 2] {
        let (lo, hi) = self.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        });
        [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
    }

    /// Its 3D orthonormal workplane (horizontal bed plane when `plane` is `None`).
    pub fn plane_frame(&self) -> SketchPlane {
        self.plane.unwrap_or_else(|| SketchPlane::horizontal(0.0))
    }

    /// Map a 2D point on this spline (plus optional offset `extra_h` along the plane normal)
    /// into plate 3D millimetres.
    pub fn point_3d(&self, p: [f64; 2], extra_h: f64) -> [f64; 3] {
        match self.plane {
            Some(pl) => pl.to_plate(p, self.z + extra_h),
            None => [p[0], p[1], self.z + extra_h],
        }
    }

    /// A straight spline's path: its corners (closed when it is), with points along each edge (a
    /// sweep runs a smooth curve through its path; these keep it straight).
    pub fn edges(&self) -> Vec<[f64; 2]> {
        let n = self.points.len();
        let spans = if self.closed { n } else { n - 1 };
        let mut out = Vec::with_capacity(spans * 8 + 1);
        for i in 0..spans {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            for k in 0..8 {
                let t = k as f64 / 8.0;
                out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        out.push(if self.closed { self.points[0] } else { self.points[n - 1] });
        out
    }
}

impl Make {
    /// The splines it is made from.
    pub fn splines(&self) -> Vec<&str> {
        match self {
            Make::Loft { of, .. } => of.iter().map(String::as_str).collect(),
            Make::Extrude { of: s, .. } | Make::Lathe(s) => vec![s.as_str()],
            Make::ExtrudeRegion { .. } => Vec::new(),
            Make::Wall { of, rim, .. } => vec![of.as_str(), rim.as_str()],
            Make::Sweep { profile, path } => vec![profile.as_str(), path.as_str()],
        }
    }
}

impl Sketch {
    /// Whether `source` is a sketch the tool wrote.
    pub fn is_sketch(source: &str) -> bool {
        source.lines().any(|l| l.trim_start().starts_with(MARK))
    }

    pub fn spline(&self, name: &str) -> Option<&Spline> {
        self.splines.iter().find(|s| s.name == name)
    }

    /// Why `make` can't be made of this sketch's splines, if it can't.
    pub fn check(&self, make: &Make) -> Result<(), String> {
        let get = |n: &str| self.spline(n).ok_or_else(|| format!("no spline {n} in the sketch"));
        match make {
            Make::Loft { of, .. } => {
                let of = of.iter().map(|n| get(n)).collect::<Result<Vec<_>, _>>()?;
                if of.len() < 2 {
                    return Err("Loft: select two closed splines at least".into());
                }
                if of.iter().any(|s| !s.closed) {
                    return Err("Loft: its splines must be closed (click a spline's first point to close it)".into());
                }
                let base_pl = of[0].plane_frame();
                let mut heights: Vec<f64> = Vec::with_capacity(of.len());
                for s in &of {
                    let pl = s.plane_frame();
                    let dot = base_pl.normal[0] * pl.normal[0]
                        + base_pl.normal[1] * pl.normal[1]
                        + base_pl.normal[2] * pl.normal[2];
                    if dot < 0.999 {
                        return Err("Loft: its splines must lie on parallel planes".into());
                    }
                    heights.push(base_pl.project_plate(s.point_3d([0.0, 0.0], 0.0)).1);
                }
                heights.sort_by(|a, b| a.total_cmp(b));
                if heights.windows(2).any(|w| (w[0] - w[1]).abs() < 1e-6) {
                    return Err("Loft: its splines must each be at another height along the plane normal".into());
                }
            }
            Make::Extrude { of: s, height: h, taper, twist, .. } => {
                if !get(s)?.closed {
                    return Err("Extrude: the spline must be closed".into());
                }
                if !h.is_finite() || *h <= 0.0 {
                    return Err("Extrude: the height must be above zero".into());
                }
                if !taper.is_finite() || *taper <= 0.0 {
                    return Err("Extrude: the taper must be above zero".into());
                }
                if !twist.is_finite() {
                    return Err("Extrude: the rotation angle must be finite".into());
                }
            }
            Make::ExtrudeRegion { outer, holes, height, taper, twist, .. } => {
                if outer.len() < 3 {
                    return Err("Extrude: the composed shape needs at least three points".into());
                }
                if holes.iter().any(|h| h.len() < 3) {
                    return Err("Extrude: each hole needs at least three points".into());
                }
                if !height.is_finite() || *height <= 0.0 {
                    return Err("Extrude: the height must be above zero".into());
                }
                if !taper.is_finite() || *taper <= 0.0 {
                    return Err("Extrude: the taper must be above zero".into());
                }
                if !twist.is_finite() {
                    return Err("Extrude: the rotation angle must be finite".into());
                }
            }
            Make::Wall { of, height, thickness, .. } => {
                if !get(of)?.closed {
                    return Err("A wall stands on a closed spline".into());
                }
                if *height <= 0.0 || *thickness <= 0.0 {
                    return Err("A wall needs a height and a thickness above zero".into());
                }
            }
            Make::Lathe(s) => {
                if get(s)?.points.len() < 2 {
                    return Err("Lathe: the spline needs two points at least".into());
                }
            }
            Make::Sweep { profile, path } => {
                if !get(profile)?.closed {
                    return Err("Sweep: its profile must be a closed spline".into());
                }
                if get(path)?.closed {
                    return Err("Sweep: its path must be an open spline (end it with a middle click or Enter)".into());
                }
            }
        }
        Ok(())
    }

    /// The off-axis 3D sketch plane of `make`, if its defining spline(s) lie on one.
    fn solid_plane(&self, make: &Make) -> Option<SketchPlane> {
        match make {
            Make::Loft { of, .. } => of.first().and_then(|n| self.spline(n)).and_then(|s| s.plane),
            Make::Extrude { of, .. } | Make::Wall { of, .. } | Make::Lathe(of) => self.spline(of).and_then(|s| s.plane),
            Make::Sweep { path, .. } => self.spline(path).and_then(|s| s.plane),
            Make::ExtrudeRegion { .. } => None,
        }
    }

    /// Reproject a loft section into `base_plane` coordinates (identity when it already shares `base_plane`).
    fn loft_section_in_plane(s: &Spline, base_plane: Option<SketchPlane>) -> (Vec<[f64; 2]>, f64) {
        match (base_plane, s.plane) {
            (Some(bp), Some(sp)) if bp != sp => {
                let pts = s.points.iter().map(|&p| bp.project_plate(sp.to_plate(p, s.z)).0).collect();
                let z = bp.project_plate(sp.to_plate([0.0, 0.0], s.z)).1;
                (pts, z)
            }
            (Some(bp), None) => {
                let pts = s.points.iter().map(|&p| bp.project_plate([p[0], p[1], s.z]).0).collect();
                let z = bp.project_plate([0.0, 0.0, s.z]).1;
                (pts, z)
            }
            _ => (s.points.clone(), s.z),
        }
    }

    /// The builder of `make` (about the bed's origin, the script frame: Y up, Z toward the bed's
    /// front).
    fn builder(&self, make: &Make) -> String {
        match make {
            // Matching straight polygons keep crisp corners, matching smooth splines keep their
            // exact control loops, and mixed shapes resample cleanly so any pair lofts together.
            Make::Loft { of, .. } => {
                let base_plane = self.solid_plane(make);
                let mut of: Vec<(&Spline, Vec<[f64; 2]>, f64)> = of
                    .iter()
                    .filter_map(|n| {
                        let s = self.spline(n)?;
                        let (pts, z) = Self::loft_section_in_plane(s, base_plane);
                        Some((s, pts, z))
                    })
                    .collect();
                of.sort_by(|a, b| a.2.total_cmp(&b.2));
                let all_straight = !of.is_empty() && of.iter().all(|(s, _, _)| !s.has_curves());
                let straight_rings: Option<Vec<Vec<[f64; 2]>>> = if all_straight {
                    let rings: Vec<Vec<[f64; 2]>> = of.iter().map(|(_, p, _)| dedup_ring(p)).collect();
                    let n0 = rings[0].len();
                    (n0 >= 3 && rings.iter().all(|r| r.len() == n0)).then_some(rings)
                } else {
                    None
                };
                let any_custom_handles = of.iter().any(|(s, _, _)| s.has_custom_handles());
                let all_same_len = !of.is_empty()
                    && of[0].1.len() >= 3
                    && of.iter().all(|(_, p, _)| p.len() == of[0].1.len());
                // All-default smooth splines compile to a single closed SplineTo curve each
                // (so even sections with different point counts loft directly).
                let all_default_smooth = !of.is_empty()
                    && !any_custom_handles
                    && of.iter().all(|(s, p, _)| s.smooth && p.len() >= 3);
                // When every section has the exact same vertex count and at least one vertex is
                // sharp (`scale = 0`), split every section at the union of sharp indices so each
                // smooth run becomes one seamless `SplineTo` (or `LineTo` when straight) with
                // crisp vertical creases and zero artificial G1-tangent vertical seams.
                let union_sharp: Option<Vec<usize>> = if all_same_len {
                    let n = of[0].1.len();
                    let sharp: Vec<usize> = (0..n)
                        .filter(|&i| of.iter().any(|(s, _, _)| vertex_handle(&s.handles, i, s.smooth)[1] < 1e-4))
                        .collect();
                    (!sharp.is_empty()).then_some(sharp)
                } else {
                    None
                };
                let sections: Vec<String> = if let Some(rings) = straight_rings {
                    of.iter()
                        .zip(&rings)
                        .map(|((_, _, z), ring)| format!("Section{{sketch: Polygon{{points: [{}]}} at: {}}}", pts(ring), mm(*z)))
                        .collect()
                } else if all_default_smooth {
                    of.iter()
                        .map(|(_, p, z)| format!("Section{{sketch: {} at: {}}}", sketch_text(p, true), mm(*z)))
                        .collect()
                } else if let Some(sharp) = union_sharp {
                    of.iter()
                        .map(|(s, p, z)| format!("Section{{sketch: {} at: {}}}", spline_loft_runs_text(p, &s.handles, s.smooth, &sharp), mm(*z)))
                        .collect()
                } else {
                    of.iter()
                        .map(|(s, p, z)| {
                            let ring = resample(&curve_with_handles(p, &s.handles, s.smooth, true, 12), LOFT_POINTS);
                            let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
                            format!("Section{{sketch: Path{{from: {} segs: [SplineTo{{points: [{}]}}]}} at: {}}}", pts(&ring[..1]), pts(&through), mm(*z))
                        })
                        .collect()
                };
                format!("m.brep.loft({{sections: [{}] plane: @xz}})", sections.join("\n    "))
            }
            // the outline grown (outward) or shrunk (inward) by the thickness, less the other; the
            // cutter a millimetre taller each way (no faces in common)
            Make::Wall { of: s, height, thickness, outward, sheet, taper, .. } => {
                let t = if *sheet { SHEET } else { *thickness };
                let Some(sp) = self.spline(s) else { return String::new() };
                // (the kernel offsets no spline: the offset outline is written out, a smooth
                // curve's as a smooth curve through its offset samples, a polygon's mitred)
                // a shape the kernel draws exactly: its outline and its grown one exact too
                let d = if *outward { t } else { -t };
                if let (Some(own), Some(grown)) = (exact_outline(sp, 1.0, 0.0, 0.0), exact_outline(sp, 1.0, d, 0.0)) {
                    let (outer, inner) = if *outward { (grown, own) } else { (own, grown) };
                    if (taper - 1.0).abs() < 1e-6 {
                        return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {s}.z, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {s}.z - 1mm, 0]}}))", mm(*height), mm(height + 2.0));
                    }
                    // tapered: its sides scale (the wall's thickness with them), the cutter's
                    // a millimetre past each end on the same slope
                    let at = |k: f64| 1.0 + (taper - 1.0) * k;
                    let side = |g: f64, z0: f64, k0: f64, z1: f64, k1: f64| -> Option<String> { Some(format!(
                        "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                        exact_outline(sp, at(k0), g * at(k0), 0.0)?, mm(z0), exact_outline(sp, at(k1), g * at(k1), 0.0)?, mm(z1))) };
                    let (z, h) = (sp.z, *height);
                    let (go, gi) = if *outward { (t, 0.0) } else { (0.0, -t) };
                    if let (Some(o), Some(i)) = (side(go, z, 0.0, z + h, 1.0), side(gi, z - 1.0, -1.0 / h, z + h + 1.0, 1.0 + 1.0 / h)) {
                        return format!("m.brep.subtract({o}, {i})");
                    }
                }
                if (taper - 1.0).abs() < 1e-6 {
                    let own = if sp.has_custom_handles() {
                        spline_sketch_text(&sp.points, &sp.handles, sp.smooth)
                    } else {
                        format!("outline({s})")
                    };
                    let grown = offset_sketch(&sp.points, &sp.handles, sp.smooth, if *outward { t } else { -t });
                    let (outer, inner) = if *outward { (grown, own) } else { (own, grown) };
                    return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {s}.z, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {s}.z - 1mm, 0]}}))", mm(*height), mm(height + 2.0));
                }
                // tapered: each side a loft from its outline to the same scaled about the middle;
                // the cutter's reaching a millimetre past each end, scaled on the same slope
                let c = sp.centre();
                let curved = sp.has_curves();
                let ring = if curved { resample(&curve_with_handles(&sp.points, &sp.handles, sp.smooth, true, 12), 96) } else { sp.points.clone() };
                let grown = offset_points(&sp.points, &sp.handles, sp.smooth, if *outward { t } else { -t });
                let (outer, inner) = if *outward { (grown, ring) } else { (ring, grown) };
                let at = |k: f64| 1.0 + (taper - 1.0) * k;
                let loft = |p: &[[f64; 2]], z0: f64, k0: f64, z1: f64, k1: f64| format!(
                    "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                    sketch_text(&scaled(p, c, at(k0)), curved), mm(z0), sketch_text(&scaled(p, c, at(k1)), curved), mm(z1));
                let (z, h) = (sp.z, *height);
                format!("m.brep.subtract({}, {})", loft(&outer, z, 0.0, z + h, 1.0), loft(&inner, z - 1.0, -1.0 / h, z + h + 1.0, 1.0 + 1.0 / h))
            }
            // (its params and handles are written about it: [`Sketch::source`])
            // tapered or twisted: a loft from the base outline to the scaled/rotated top outline
            Make::Extrude { of: s, taper, twist, .. } if (taper - 1.0).abs() > 1e-6 || twist.abs() > 1e-6 => {
                let Some(sp) = self.spline(s) else { return String::new() };
                // a shape the kernel draws exactly: both ends exact (round corners stay round)
                if let (Some(foot), Some(top)) = (exact_outline(sp, 1.0, 0.0, 0.0), exact_outline(sp, *taper, 0.0, *twist)) {
                    return format!("m.brep.loft({{sections: [Section{{sketch: {foot} at: {s}.z}} Section{{sketch: {top} at: {s}.z + HEIGHT}}] plane: @xz}})");
                }
                let base_sk = if sp.has_custom_handles() {
                    spline_sketch_text(&sp.points, &sp.handles, sp.smooth)
                } else {
                    format!("outline({s})")
                };
                let top = transformed(&sp.points, sp.centre(), *taper, *twist);
                format!("m.brep.loft({{sections: [Section{{sketch: {base_sk} at: {s}.z}} Section{{sketch: {} at: {s}.z + HEIGHT}}] plane: @xz}})", spline_sketch_text(&top, &sp.handles, sp.smooth))
            }
            // (a round-cornered rectangle or a circle extruded exactly: [`exact_outline`])
            Make::Extrude { of: s, .. } => {
                let exact = self.spline(s).and_then(|sp| {
                    exact_outline(sp, 1.0, 0.0, 0.0)
                        .or_else(|| sp.has_custom_handles().then(|| spline_sketch_text(&sp.points, &sp.handles, sp.smooth)))
                });
                format!("m.brep.extrude({{sketch: {} plane: @xz height: HEIGHT at: [0, {s}.z, 0]}})", exact.unwrap_or_else(|| format!("outline({s})")))
            }
            Make::ExtrudeRegion { z, outer, holes, height, taper, twist, .. } => {
                let z_s = if mm(*z) == "0" { "0mm".to_string() } else { mm(*z) };
                if (taper - 1.0).abs() > 1e-6 || twist.abs() > 1e-6 {
                    let c = points_centre(outer);
                    let outer_base = decompose_region_loop(outer, taper.min(1.0));
                    let outer_top = transform_region_outline(&outer_base, c, *taper, *twist);
                    let outer_loft = format!(
                        "m.brep.loft({{sections: [Section{{sketch: {} at: {z_s}}} Section{{sketch: {} at: {z_s} + HEIGHT}}] plane: @xz}})",
                        region_outline_text(&outer_base),
                        region_outline_text(&outer_top),
                    );
                    if holes.is_empty() {
                        outer_loft
                    } else {
                        let h_ref = height.max(0.2);
                        let at = |k: f64| (1.0 + (taper - 1.0) * k).max(0.05);
                        let mut expr = outer_loft;
                        for hole in holes {
                            let s_lo = at(-1.0 / h_ref);
                            let s_hi = at(1.0 + 1.0 / h_ref);
                            let h_base = decompose_region_loop(hole, s_lo.min(s_hi));
                            let h_lo = transform_region_outline(&h_base, c, s_lo, twist * (-1.0 / h_ref));
                            let h_hi = transform_region_outline(&h_base, c, s_hi, twist * (1.0 + 1.0 / h_ref));
                            let cut = format!(
                                "m.brep.loft({{sections: [Section{{sketch: {} at: {z_s} - 1mm}} Section{{sketch: {} at: {z_s} + HEIGHT + 1mm}}] plane: @xz}})",
                                region_outline_text(&h_lo),
                                region_outline_text(&h_hi),
                            );
                            expr = format!("m.brep.subtract({expr}, {cut})");
                        }
                        expr
                    }
                } else if holes.is_empty() {
                    let outline = decompose_region_loop(outer, 1.0);
                    format!("m.brep.extrude({{sketch: {} plane: @xz height: HEIGHT at: [0, {z_s}, 0]}})", region_outline_text(&outline))
                } else {
                    let mut shapes = Vec::with_capacity(1 + holes.len());
                    shapes.push(region_outline_text(&decompose_region_loop(outer, 1.0)));
                    for hole in holes {
                        shapes.push(region_outline_text(&decompose_region_loop(hole, 1.0)));
                    }
                    format!("m.brep.extrude({{sketch: Sketch{{shapes: [{}]}} plane: @xz height: HEIGHT at: [0, {z_s}, 0]}})", shapes.join(" "))
                }
            }
            Make::Lathe(name) => {
                let Some(s) = self.spline(name) else { return String::new() };
                // the profile: across from the leftmost point (the axis), along Y up; open, it
                // closes down the axis
                let x0 = s.points.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
                let y0 = s.points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
                let mut prof: Vec<[f64; 2]> = s.points.iter().map(|p| [p[0] - x0, p[1] - y0]).collect();
                if !s.closed {
                    let (first, last) = (prof[0], prof[prof.len() - 1]);
                    prof.push([0.0, last[1]]);
                    prof.insert(0, [0.0, first[1]]);
                }
                // (a point already on the axis is not doubled; nor is the first at the end)
                prof.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
                while prof.len() > 2 && (prof[0][0] - prof[prof.len() - 1][0]).hypot(prof[0][1] - prof[prof.len() - 1][1]) < 1e-6 {
                    prof.pop();
                }
                let sketch = if s.has_curves() && s.closed {
                    if s.has_custom_handles() && prof.len() == s.points.len() {
                        spline_sketch_text(&prof, &s.handles, s.smooth)
                    } else {
                        let through: Vec<[f64; 2]> = prof[1..].iter().copied().chain(std::iter::once(prof[0])).collect();
                        format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&prof[..1]), pts(&through))
                    }
                } else {
                    format!("Polygon{{points: [{}]}}", pts(&prof))
                };
                format!("m.brep.revolve({{sketch: {sketch} at: [{}, {}, {}]}})", mm(x0), mm(s.z), mm(-y0))
            }
            Make::Sweep { profile, path } => {
                let (Some(p), Some(path)) = (self.spline(profile), self.spline(path)) else { return String::new() };
                let c = p.centre();
                let local: Vec<[f64; 2]> = p.points.iter().map(|q| [q[0] - c[0], q[1] - c[1]]).collect();
                let sketch = spline_sketch_text(&local, &p.handles, p.smooth);
                let along = if path.has_custom_handles() {
                    curve_with_handles(&path.points, &path.handles, path.smooth, false, 8)
                } else if path.smooth {
                    path.points.clone()
                } else {
                    path.edges()
                };
                let way: Vec<String> = along.iter().map(|q| format!("[{}, {}, {}]", mm(q[0]), mm(path.z), mm(-q[1]))).collect();
                format!("m.brep.sweep({{sketch: {sketch} path: [{}]}})", way.join(" "))
            }
        }
    }

    /// The script: its splines, its solids.
    pub fn source(&self) -> String {
        let mut out = String::from(crate::program::EMPTY);
        out.push_str(&format!("{MARK} splines on level planes over the bed (plate mm) and the solids made from them.\n"));
        out.push_str("// The plate view draws the splines; the sketch tool writes this script.\n");
        out.push_str(HELPERS);
        for s in &self.splines {
            if let Some(shape) = &s.shape {
                out.push_str(&format!("// shape {}: {}\n", s.name, shape));
            }
            if let Some(plane) = s.plane {
                out.push_str(&format!("// plane {}: {}\n", s.name, plane.to_text()));
            }
            if let Some(proj) = &s.project {
                out.push_str(&format!("// project {}: {}\n", s.name, proj.to_text()));
            }
            if has_custom_handles(&s.handles, s.smooth) {
                let hs: Vec<String> = (0..s.points.len())
                    .map(|i| {
                        let [turn, scale] = vertex_handle(&s.handles, i, s.smooth);
                        let t = (turn * 10.0).round() / 10.0;
                        let sc = (scale * 1000.0).round() / 1000.0;
                        let t = if t.abs() < 1e-9 { 0.0 } else { t };
                        let sc = if sc.abs() < 1e-9 { 0.0 } else { sc };
                        format!("{t},{sc}")
                    })
                    .collect();
                out.push_str(&format!("// handles {}: {}\n", s.name, hs.join(" ")));
            }
            out.push_str(&format!("let {} = {{points: [{}] z: {} smooth: {} closed: {}}}\n", s.name, pts(&s.points), mm(s.z), s.smooth, s.closed));
        }
        for solid in &self.solids {
            let n = &solid.name;
            let tag = match &solid.make {
                Make::Loft { .. } => "loft".to_string(),
                Make::Extrude { .. } => "extrude".to_string(),
                Make::ExtrudeRegion { .. } => "region".to_string(),
                Make::Lathe(_) => "lathe".to_string(),
                Make::Sweep { .. } => "sweep".to_string(),
                Make::Wall { .. } => "wall".to_string(),
            };
            let of = match &solid.make {
                Make::ExtrudeRegion { z, .. } => mm(*z),
                _ => solid.make.splines().join(" "),
            };
            let bevel_style = |top_chamfer: bool, bottom_chamfer: bool| match (top_chamfer, bottom_chamfer) {
                (false, false) => "round",
                (true, true) => "chamfer",
                (true, false) => "chamfer/round",
                (false, true) => "round/chamfer",
            };
            let extra = match &solid.make {
                Make::Loft { top_chamfer, bottom_chamfer, .. } => {
                    format!(" {}", bevel_style(*top_chamfer, *bottom_chamfer))
                }
                Make::Extrude { top_chamfer, bottom_chamfer, taper, twist, .. }
                | Make::ExtrudeRegion { top_chamfer, bottom_chamfer, taper, twist, .. } => {
                    let style = bevel_style(*top_chamfer, *bottom_chamfer);
                    if twist.abs() > 1e-6 {
                        let tw = (twist * 1000.0).round() / 1000.0;
                        format!(" {style} {taper} {tw}")
                    } else {
                        format!(" {style} {taper}")
                    }
                }
                Make::Sweep { .. } => " profile-path".to_string(),
                Make::Wall { height, thickness, outward, sheet, taper, .. } => format!(" {} {} {} {} {taper}", mm(*height), mm(*thickness), if *outward { "out" } else { "in" }, if *sheet { "sheet" } else { "solid" }),
                _ => String::new(),
            };
            out.push_str(&format!("// {tag}: {of}{extra} => {n}\n"));
            if let Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer } = &solid.make {
                let base_plane = self.solid_plane(&solid.make);
                let mut secs: Vec<(&Spline, f64)> = of
                    .iter()
                    .filter_map(|s| {
                        let sp = self.spline(s)?;
                        let (_, z) = Self::loft_section_in_plane(sp, base_plane);
                        Some((sp, z))
                    })
                    .collect();
                secs.sort_by(|a, b| a.1.total_cmp(&b.1));
                let span_of = |sp: &Spline| {
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
                    });
                    (hi[0] - lo[0]).min(hi[1] - lo[1]).max(0.2)
                };
                let (lo_sp, hi_sp) = (secs.first().copied(), secs.last().copied());
                let height = match (lo_sp, hi_sp) {
                    (Some((_, za)), Some((_, zb))) => (zb - za).abs().max(0.2),
                    _ => 10.0,
                };
                let most_top = (height * 0.4).min(hi_sp.map_or(10.0, |(sp, _)| span_of(sp)) * 0.4).max(0.1);
                let most_bottom = (height * 0.4).min(lo_sp.map_or(10.0, |(sp, _)| span_of(sp)) * 0.4).max(0.1);
                let (top_v, bot_v) = (top.min(most_top), bottom.min(most_bottom));
                let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(top_v, *top_chamfer)), len(most_top), len(most_top)));
                out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(bot_v, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make)));
                out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                if let Some(pl) = base_plane {
                    out.push_str(&format!("let {n}_bot = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ {n}_up }} }}\n"));
                    out.push_str(&format!("let {n}_done = {}\n", place_on_plane(&format!("{n}_bot"), pl)));
                } else {
                    out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                }
                out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                continue;
            }
            if let Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, .. } = &solid.make {
                out.push_str(&format!("// region_outer {n}: {}\n", pts(outer)));
                for h in holes {
                    out.push_str(&format!("// region_hole {n}: {}\n", pts(h)));
                }
                let c = points_centre(outer);
                let edge = outer.iter().copied().fold([f64::MIN, 0.0], |a, p| if p[0] > a[0] { p } else { a });
                let (lo, hi) = outer.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                let min_span = (hi[0] - lo[0]).min(hi[1] - lo[1]);
                let most_top = (height * 0.4).min(min_span * taper * 0.4).max(0.1);
                let most_bottom = (height * 0.4).min(min_span * 0.4).max(0.1);
                let (top, bottom) = (top.min(most_top), bottom.min(most_bottom));
                let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                let z_s = len(*z);
                out.push_str(&format!("let {n}_height = param({}, min: 0.2mm, max: 400mm, label: \"Height\", group: \"{n}\")\n", mm(*height)));
                out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(top, *top_chamfer)), len(most_top), len(most_top)));
                out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(bottom, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make).replace("HEIGHT", &format!("{n}_height"))));
                out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {z_s}, {cy}] to: [{cx}, {z_s} + {n}_height, {cy}]}})\n"));
                out.push_str(&format!("let {n}_top_from = if {n}_top < 0 {{ {z_s} + {n}_height - {n}_top + 1mm }} else {{ {z_s} + {n}_height + 1mm }}\n"));
                out.push_str(&format!("let {n}_bottom_from = if {n}_bottom < 0 {{ {z_s} + {n}_bottom - 1mm }} else {{ {z_s} - 1mm }}\n"));
                out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {n}_top_from, {ey}] to: [{ex}, {z_s} + {n}_height - {n}_top, {ey}]}})\n"));
                out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {n}_bottom_from, {ey}] to: [{ex}, {z_s} + {n}_bottom, {ey}]}})\n"));
                out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                continue;
            }
            match (&solid.make, solid.make.splines().first().and_then(|s| self.spline(s))) {
                // an extrusion: its height and bevels as params, each with a handle (from its
                // middle up; down from the top and up from the bottom at its rightmost point)
                (Make::Extrude { of: s, height, top, bottom, top_chamfer, bottom_chamfer, taper, .. }, Some(sp)) => {
                    let c = sp.centre();
                    let edge = sp.points.iter().copied().fold([f64::MIN, 0.0], |a, p| if p[0] > a[0] { p } else { a });
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                    // each bevel at most 40 % of the height and of the shorter side at that end
                    // (scaled by taper on the top): the top's and the bottom's fillets never meet
                    // or overrun a narrowed tapered top (where the kernel's fillet fails, slowly)
                    let min_span = sp
                        .shape
                        .as_deref()
                        .and_then(|text| {
                            let mut w = text.split_whitespace();
                            let kind = w.next()?;
                            let nums: Vec<f64> = w.map(|v| v.parse().ok()).collect::<Option<_>>()?;
                            let [_cx, _cy, sx, sy, ..] = nums[..] else { return None };
                            match kind {
                                "circle" => Some(sx.abs() * 2.0),
                                "rect" => Some(sx.abs().min(sy.abs())),
                                _ => None,
                            }
                        })
                        .unwrap_or_else(|| (hi[0] - lo[0]).min(hi[1] - lo[1]));
                    let most_top = (height * 0.4).min(min_span * taper * 0.4).max(0.1);
                    let most_bottom = (height * 0.4).min(min_span * 0.4).max(0.1);
                    let (top, bottom) = (&top.min(most_top), &bottom.min(most_bottom));
                    let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                    out.push_str(&format!("let {n}_height = param({}, min: 0.2mm, max: 400mm, label: \"Height\", group: \"{n}\")\n", mm(*height)));
                    // (lengths with their unit, 0 as well: a bare number is a plain number to the
                    // handles, its drag in metres against limits in millimetres; negative = chamfer)
                    let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                    out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(*top, *top_chamfer)), len(most_top), len(most_top)));
                    out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(*bottom, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                    out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make).replace("HEIGHT", &format!("{n}_height"))));
                    // (a bevel of 0 is none; positive fillets inward, negative chamfers outward;
                    // the part is emitted by the solid's name, whichever step it ends at)
                    out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                    if let Some(pl) = sp.plane {
                        out.push_str(&format!("let {n}_bot = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ {n}_up }} }}\n"));
                        out.push_str(&format!("let {n}_done = {}\n", place_on_plane(&format!("{n}_bot"), pl)));
                    } else {
                        out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                        let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                        out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {s}.z, {cy}] to: [{cx}, {s}.z + {n}_height, {cy}]}})\n"));
                        // (the bevels' arrows stay oriented inward so positive drags fillet and opposite
                        // drags past 0 chamfer, even when already chamfered)
                        out.push_str(&format!("let {n}_top_from = if {n}_top < 0 {{ {s}.z + {n}_height - {n}_top + 1mm }} else {{ {s}.z + {n}_height + 1mm }}\n"));
                        out.push_str(&format!("let {n}_bottom_from = if {n}_bottom < 0 {{ {s}.z + {n}_bottom - 1mm }} else {{ {s}.z - 1mm }}\n"));
                        out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {n}_top_from, {ey}] to: [{ex}, {s}.z + {n}_height - {n}_top, {ey}]}})\n"));
                        out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {n}_bottom_from, {ey}] to: [{ex}, {s}.z + {n}_bottom, {ey}]}})\n"));
                    }
                    out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                }
                _ => {
                    let built = self.builder(&solid.make);
                    let placed = match self.solid_plane(&solid.make) {
                        Some(pl) => place_on_plane(&built, pl),
                        None => built,
                    };
                    out.push_str(&format!("let {n} = {placed}\nobject({n})\n"));
                }
            }
        }
        for stmt in &self.tail {
            out.push_str(stmt);
            if !stmt.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    /// The sketch `source` holds, if it is one the tool wrote (else None: the tool leaves it).
    pub fn parse(source: &str) -> Option<Sketch> {
        if !Self::is_sketch(source) {
            return None;
        }
        let mut sketch = Sketch::default();
        let mut pending: Option<(Make, Option<String>)> = None;
        let mut shape: Option<(String, String)> = None;
        let mut plane_note: Option<(String, SketchPlane)> = None;
        let mut project_note: Option<(String, SketchProject)> = None;
        let mut handles_note: Option<(String, Vec<[f64; 2]>)> = None;
        let mut region_outers: std::collections::HashMap<String, Vec<[f64; 2]>> = std::collections::HashMap::new();
        let mut region_holes: std::collections::HashMap<String, Vec<Vec<[f64; 2]>>> = std::collections::HashMap::new();
        // params the script declares (an extrusion's height and bevels): by name
        let mut params: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        let mut lines = source.lines().peekable();
        while let Some(raw) = lines.next() {
            let line = raw.trim();
            if is_preserved_stmt(line) {
                let mut stmt = raw.trim_end().to_string();
                let mut depth = brace_paren_delta(line);
                while depth > 0 {
                    if let Some(next_raw) = lines.next() {
                        stmt.push('\n');
                        stmt.push_str(next_raw.trim_end());
                        depth += brace_paren_delta(next_raw);
                    } else {
                        break;
                    }
                }
                sketch.tail.push(stmt);
                continue;
            }
            // a shape's parameters: the line before its spline
            if let Some((name, params)) = line.strip_prefix("// shape ").and_then(|l| l.split_once(": ")) {
                shape = Some((name.to_string(), params.to_string()));
                continue;
            }
            if let Some((name, body)) = line.strip_prefix("// plane ").and_then(|l| l.split_once(": ")) {
                if let Some(pl) = SketchPlane::from_text(body) {
                    plane_note = Some((name.trim().to_string(), pl));
                }
                continue;
            }
            if let Some((name, body)) = line.strip_prefix("// project ").and_then(|l| l.split_once(": ")) {
                if let Some(proj) = SketchProject::from_text(body) {
                    project_note = Some((name.trim().to_string(), proj));
                }
                continue;
            }
            // per-vertex shaping handles `[turn_deg, scale]`: the line before its spline
            if let Some((name, body)) = line.strip_prefix("// handles ").and_then(|l| l.split_once(": ")) {
                let parsed: Option<Vec<[f64; 2]>> = body
                    .split_whitespace()
                    .map(|pair| {
                        let (t, s) = pair.split_once(',')?;
                        Some([t.parse::<f64>().ok()?, s.parse::<f64>().ok()?])
                    })
                    .collect();
                if let Some(hs) = parsed {
                    handles_note = Some((name.trim().to_string(), hs));
                }
                continue;
            }
            if let Some((name, body)) = line.strip_prefix("// region_outer ").and_then(|l| l.split_once(": ")) {
                if let Some(points) = parse_pts(body) {
                    region_outers.insert(name.trim().to_string(), points);
                }
                continue;
            }
            if let Some((name, body)) = line.strip_prefix("// region_hole ").and_then(|l| l.split_once(": ")) {
                if let Some(points) = parse_pts(body) {
                    region_holes.entry(name.trim().to_string()).or_default().push(points);
                }
                continue;
            }
            // a solid's note: what it is made of, the line before it
            // (`=> name`: the solid it is of, written after its params; without, the next `let`)
            if let Some(note) = line.strip_prefix("// ").and_then(|n| n.split_once(": ")) {
                let (made, named) = match note.1.split_once(" => ") {
                    Some((m, n)) => (m, Some(n.trim().to_string())),
                    None => (note.1, None),
                };
                let words: Vec<&str> = made.split_whitespace().collect();
                let parse_style = |s: &str| match s {
                    "chamfer" => Some((true, true)),
                    "chamfer/round" => Some((true, false)),
                    "round/chamfer" => Some((false, true)),
                    "round" => Some((false, false)),
                    _ => None,
                };
                let make = match (note.0, words.as_slice()) {
                    ("loft", of) if !of.is_empty() => {
                        let (splines, (top_chamfer, bottom_chamfer)) = if of.len() >= 2 {
                            if let Some(st) = parse_style(of[of.len() - 1]) {
                                (&of[..of.len() - 1], st)
                            } else {
                                (of, (false, false))
                            }
                        } else {
                            (of, (false, false))
                        };
                        Some(Make::Loft {
                            of: splines.iter().map(|s| s.to_string()).collect(),
                            top: 0.0,
                            bottom: 0.0,
                            top_chamfer,
                            bottom_chamfer,
                        })
                    }
                    ("extrude", [s, style, rest @ ..]) => {
                        let (top_chamfer, bottom_chamfer) = parse_style(style).unwrap_or((false, false));
                        Some(Make::Extrude {
                            of: s.to_string(),
                            height: num(style).unwrap_or(10.0),
                            top: 0.0,
                            bottom: 0.0,
                            top_chamfer,
                            bottom_chamfer,
                            taper: rest.first().and_then(|t| t.parse().ok()).unwrap_or(1.0),
                            twist: rest.get(1).and_then(|t| t.parse().ok()).unwrap_or(0.0),
                        })
                    }
                    ("region", [z, style, rest @ ..]) => {
                        let (top_chamfer, bottom_chamfer) = parse_style(style).unwrap_or((false, false));
                        Some(Make::ExtrudeRegion {
                            z: num(z)?,
                            outer: Vec::new(),
                            holes: Vec::new(),
                            height: 10.0,
                            top: 0.0,
                            bottom: 0.0,
                            top_chamfer,
                            bottom_chamfer,
                            taper: rest.first().and_then(|t| t.parse().ok()).unwrap_or(1.0),
                            twist: rest.get(1).and_then(|t| t.parse().ok()).unwrap_or(0.0),
                        })
                    }
                    ("lathe", [s]) => Some(Make::Lathe(s.to_string())),
                    ("wall", [of, rim, h, t, way, kind, rest @ ..]) => Some(Make::Wall { of: of.to_string(), rim: rim.to_string(), height: num(h)?, thickness: num(t)?, outward: *way == "out", sheet: *kind == "sheet", taper: rest.first().and_then(|t| t.parse().ok()).unwrap_or(1.0) }),
                    ("sweep", [profile, path, "profile-path"]) => Some(Make::Sweep { profile: profile.to_string(), path: path.to_string() }),
                    _ => None,
                };
                pending = make.map(|m| (m, named));
                continue;
            }
            // an extrusion or loft is emitted by its name (`object(e1_done, name: "e1")`)
            if let Some(named) = line.strip_prefix("object(").and_then(|l| l.split_once("name: \"")).and_then(|(_, n)| n.split_once('"')).map(|(n, _)| n) {
                if pending.as_ref().is_some_and(|(_, n)| n.as_deref() == Some(named)) {
                    let (mut make, _) = pending.take()?;
                    let p = |k: &str| params.get(&format!("{named}_{k}")).copied();
                    match &mut make {
                        Make::Extrude { height, top, bottom, top_chamfer, bottom_chamfer, .. }
                        | Make::ExtrudeRegion { height, top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            *height = p("height").unwrap_or(*height);
                            let (tv, bv) = (p("top").unwrap_or(0.0), p("bottom").unwrap_or(0.0));
                            *top = tv.abs();
                            *bottom = bv.abs();
                            if tv < 0.0 { *top_chamfer = true; } else if tv > 0.0 { *top_chamfer = false; }
                            if bv < 0.0 { *bottom_chamfer = true; } else if bv > 0.0 { *bottom_chamfer = false; }
                        }
                        Make::Loft { top, bottom, top_chamfer, bottom_chamfer, .. } => {
                            let (tv, bv) = (p("top").unwrap_or(0.0), p("bottom").unwrap_or(0.0));
                            *top = tv.abs();
                            *bottom = bv.abs();
                            if tv < 0.0 { *top_chamfer = true; } else if tv > 0.0 { *top_chamfer = false; }
                            if bv < 0.0 { *bottom_chamfer = true; } else if bv > 0.0 { *bottom_chamfer = false; }
                        }
                        _ => {}
                    }
                    if let Make::ExtrudeRegion { outer, holes, .. } = &mut make {
                        *outer = region_outers.remove(named).unwrap_or_default();
                        *holes = region_holes.remove(named).unwrap_or_default();
                    }
                    sketch.solids.push(Solid { name: named.into(), make });
                }
                continue;
            }
            let Some(rest) = line.strip_prefix("let ") else { continue };
            let Some((name, value)) = rest.split_once(" = ") else { continue };
            let name = name.trim();
            if let Some(v) = value.strip_prefix("param(").and_then(|v| v.split(',').next()) {
                if let Some(v) = num(v) {
                    params.insert(name.to_string(), v);
                }
                continue;
            }
            if let Some(body) = value.strip_prefix("{points: [").and_then(|v| v.strip_suffix('}')) {
                let (pts, tail) = body.rsplit_once("] z: ")?;
                let (z, flags) = tail.split_once(" smooth: ")?;
                let (smooth, closed) = flags.split_once(" closed: ").unwrap_or((flags, "true"));
                let points = pts.split("] [").map(|p| {
                    let p = p.trim_matches(|c| c == '[' || c == ']');
                    let (x, y) = p.split_once(',')?;
                    Some([num(x)?, num(y)?])
                }).collect::<Option<Vec<_>>>()?;
                let shape = shape.take().filter(|(n, _)| n == name).map(|(_, p)| p);
                let plane = plane_note.take().filter(|(n, _)| n == name).map(|(_, pl)| pl);
                let project = project_note.take().filter(|(n, _)| n == name).map(|(_, pr)| pr);
                let is_smooth = smooth.trim() == "true";
                let mut handles = handles_note.take().filter(|(n, _)| n == name).map(|(_, h)| h).unwrap_or_default();
                if !handles.is_empty() && handles.len() != points.len() {
                    handles.resize(points.len(), [0.0, default_vertex_scale(is_smooth)]);
                }
                sketch.splines.push(Spline { name: name.into(), points, z: num(z)?, smooth: is_smooth, closed: closed.trim() == "true", handles, shape, plane, project });
            } else if pending.as_ref().is_some_and(|(_, n)| n.as_deref().is_none_or(|n| n == name)) {
                let (mut make, _) = pending.take()?;
                // an extrusion's height and bevels are its params' (a handle's drag sets them)
                if let Make::Extrude { height, top, bottom, top_chamfer, bottom_chamfer, .. } = &mut make {
                    let p = |k: &str| params.get(&format!("{name}_{k}")).copied();
                    *height = p("height").unwrap_or(*height);
                    let (tv, bv) = (p("top").unwrap_or(0.0), p("bottom").unwrap_or(0.0));
                    *top = tv.abs();
                    *bottom = bv.abs();
                    if tv < 0.0 {
                        *top_chamfer = true;
                    } else if tv > 0.0 {
                        *top_chamfer = false;
                    }
                    if bv < 0.0 {
                        *bottom_chamfer = true;
                    } else if bv > 0.0 {
                        *bottom_chamfer = false;
                    }
                }
                sketch.solids.push(Solid { name: name.into(), make });
            }
        }
        Some(sketch)
    }

    /// The first free name `stem1`, `stem2`, ... among its splines and solids.
    pub fn free_name(&self, stem: &str) -> String {
        (1..).map(|i| format!("{stem}{i}")).find(|n| !self.splines.iter().any(|s| &s.name == n) && !self.solids.iter().any(|l| &l.name == n)).unwrap()
    }

    /// Each wall's top rim as its outline lifted to its top: the rim follows the outline's
    /// points and plane and the wall's height.
    pub fn sync_rims(&mut self) {
        let lifts: Vec<(String, Spline, f64, f64)> = self.solids.iter().filter_map(|s| match &s.make {
            Make::Wall { of, rim, height, taper, .. } => Some((rim.clone(), self.spline(of)?.clone(), *height, *taper)),
            _ => None,
        }).collect();
        for (rim, of, height, taper) in lifts {
            if let Some(r) = self.splines.iter_mut().find(|s| s.name == rim) {
                // (scaled by the taper: its top; a shape's parameters no longer describe it then)
                let points = scaled(&of.points, of.centre(), taper).iter().map(|p| p.map(|v| (v * 1000.0).round() / 1000.0)).collect();
                let shape = if (taper - 1.0).abs() < 1e-6 { of.shape } else { None };
                (r.points, r.smooth, r.closed, r.handles, r.shape, r.plane, r.project, r.z) = (points, of.smooth, of.closed, of.handles, shape, of.plane, None, of.z + height);
            }
        }
    }

    /// Convert an extruded solid (`Make::Extrude` or hole-free `Make::ExtrudeRegion`) into a
    /// `Make::Loft` by materializing its extruded top end shape (with current taper & rotation)
    /// as a real editable freeform spline at `z + height` while preserving all top/bottom bevel
    /// and chamfer properties. Returns the newly created top spline's name.
    pub fn convert_extrude_to_loft(&mut self, solid_name: &str) -> Result<String, String> {
        let Some(idx) = self.solids.iter().position(|s| s.name == solid_name) else {
            return Err(format!("Extrusion '{solid_name}' is no longer in the sketch."));
        };
        let round_pt = |p: [f64; 2]| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0];
        match self.solids[idx].make.clone() {
            Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => {
                let Some(base) = self.spline(&of).cloned() else {
                    return Err(format!("Base spline '{of}' is missing from the sketch."));
                };
                // A rounded rectangle's parametric outline holds 28 densely sampled straight points;
                // simplify its converted top spline into compact editable vector handles instead.
                let is_rounded_rect = base.shape.as_deref().is_some_and(|sh| {
                    let mut w = sh.split_whitespace();
                    w.next() == Some("rect")
                        && w.nth(4).and_then(|v| v.parse::<f64>().ok()).is_some_and(|r| r > 1e-6)
                });
                let (top_pts, top_smooth, top_handles) = if is_rounded_rect {
                    let transformed_ring = transformed(&base.points, base.centre(), taper, twist);
                    region_to_vector_spline(&transformed_ring)
                } else {
                    let pts: Vec<[f64; 2]> = transformed(&base.points, base.centre(), taper, twist)
                        .into_iter()
                        .map(round_pt)
                        .collect();
                    (pts, base.smooth, base.handles.clone())
                };
                let top_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: top_name.clone(),
                    points: top_pts,
                    z: ((base.z + height) * 1000.0).round() / 1000.0,
                    smooth: top_smooth,
                    closed: true,
                    handles: top_handles,
                    shape: None,
                    plane: base.plane,
                    project: None,
                });
                self.solids[idx].make = Make::Loft {
                    of: vec![of, top_name.clone()],
                    top,
                    bottom,
                    top_chamfer,
                    bottom_chamfer,
                };
                Ok(top_name)
            }
            Make::ExtrudeRegion { z, outer, holes, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist } => {
                if !holes.is_empty() {
                    return Err("Convert to spline is only supported for extrusions without inner holes.".into());
                }
                let (bot_pts, smooth, handles) = region_to_vector_spline(&outer);
                if bot_pts.len() < 3 {
                    return Err("Extruded region outline has too few points.".into());
                }
                let c = points_centre(&outer);
                let top_pts: Vec<[f64; 2]> = transformed(&bot_pts, c, taper, twist)
                    .into_iter()
                    .map(round_pt)
                    .collect();
                let bot_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: bot_name.clone(),
                    points: bot_pts,
                    z: (z * 1000.0).round() / 1000.0,
                    smooth,
                    closed: true,
                    handles: handles.clone(),
                    shape: None,
                    plane: None,
                    project: None,
                });
                let top_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: top_name.clone(),
                    points: top_pts,
                    z: ((z + height) * 1000.0).round() / 1000.0,
                    smooth,
                    closed: true,
                    handles,
                    shape: None,
                    plane: None,
                    project: None,
                });
                self.solids[idx].make = Make::Loft {
                    of: vec![bot_name, top_name.clone()],
                    top,
                    bottom,
                    top_chamfer,
                    bottom_chamfer,
                };
                Ok(top_name)
            }
            _ => Err(format!("'{solid_name}' is not an extrusion.")),
        }
    }

    /// Keep only tail statements that do not directly reference a removed solid variable
    /// (preserving `m.strokes(...)`, `Flood{...}`, and fills on surviving solids).
    pub fn filtered_tail(&self, kept_solids: &[Solid]) -> Vec<String> {
        let removed: Vec<&str> = self
            .solids
            .iter()
            .filter(|s| !kept_solids.iter().any(|k| k.name == s.name))
            .map(|s| s.name.as_str())
            .collect();
        if removed.is_empty() {
            return self.tail.clone();
        }
        self.tail
            .iter()
            .filter(|stmt| !stmt_targets_removed(stmt, &removed))
            .cloned()
            .collect()
    }

    /// Its splines and solids less `gone` (splines), with the solids made of them.
    pub fn without(&self, gone: &[String]) -> Sketch {
        let kept_solids: Vec<Solid> = self
            .solids
            .iter()
            .filter(|s| !s.make.splines().iter().any(|n| gone.iter().any(|g| g == n)))
            .cloned()
            .collect();
        let tail = self.filtered_tail(&kept_solids);
        Sketch {
            splines: self.splines.iter().filter(|s| !gone.contains(&s.name)).cloned().collect(),
            solids: kept_solids,
            tail,
        }
    }

    /// Its splines and solids less `gone` (solids), preserving all user-drawn shapes/splines
    /// that those solids were made from (dropping only auto-generated wall top rims that no
    /// surviving solid references) and pruning tail statements that targeted the removed solids.
    pub fn without_solids(&self, gone: &[String]) -> Sketch {
        let kept_solids: Vec<Solid> = self
            .solids
            .iter()
            .filter(|s| !gone.contains(&s.name))
            .cloned()
            .collect();
        let kept_refs: std::collections::HashSet<&str> = kept_solids
            .iter()
            .flat_map(|s| s.make.splines())
            .collect();
        let drop_rims: std::collections::HashSet<&str> = self
            .solids
            .iter()
            .filter(|s| gone.contains(&s.name))
            .filter_map(|s| match &s.make {
                Make::Wall { rim, .. } if !rim.is_empty() && !kept_refs.contains(rim.as_str()) => {
                    Some(rim.as_str())
                }
                _ => None,
            })
            .collect();
        let tail = self.filtered_tail(&kept_solids);
        Sketch {
            splines: self
                .splines
                .iter()
                .filter(|s| !drop_rims.contains(s.name.as_str()))
                .cloned()
                .collect(),
            solids: kept_solids,
            tail,
        }
    }
}

/// Top-level paint, support, settings, or force statements appended to a sketch script that
/// `Sketch::parse` / `Sketch::source` must preserve across geometry edits.
fn is_preserved_stmt(trimmed: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "m.strokes(",
        "m.fill(",
        "m.erase(",
        "m.stroke(",
        "m.paint_file(",
        "m.facets(",
        "m.support_block(",
        "m.support_enforce(",
        "m.no_trees(",
        "m.settings(",
        "m.fixed(",
        "m.force(",
    ];
    PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

fn brace_paren_delta(s: &str) -> i32 {
    let mut in_str = false;
    let mut esc = false;
    let mut d = 0i32;
    for ch in s.chars() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '(' | '{' | '[' => d += 1,
            ')' | '}' | ']' => d -= 1,
            _ => {}
        }
    }
    d
}

/// True if a preserved statement's first argument directly names a deleted solid's variable
/// (e.g. `m.fill(extrude1_done, ...)` or `m.support_block(wall1)`).
fn stmt_targets_removed(stmt: &str, removed: &[&str]) -> bool {
    let trimmed = stmt.trim();
    let Some(open) = trimmed.find('(') else { return false };
    let args = trimmed[open + 1..].trim_start();
    let ident: String = args.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if ident.is_empty() {
        return false;
    }
    removed.iter().any(|name| {
        ident == *name
            || ident == format!("{name}_done")
            || ident == format!("{name}_up")
            || ident == format!("{name}_body")
    })
}

/// Geometric frame of one sketch solid in sketch coordinates (plate mm: XY on plane, Z up) used
/// to warp painted brush strokes and smooth-flood seeds smoothly when taper, twist, height, base
/// shape, or loft sections change.
#[derive(Clone, Debug)]
struct SolidFrame {
    min: [f64; 3],
    max: [f64; 3],
    c_bot: [f64; 2],
    c_top: [f64; 2],
    z_bot: f64,
    z_top: f64,
    base_span: [f64; 2],
    base_turn: f64,
    top_taper: [f64; 2],
    top_twist: f64,
}

impl SolidFrame {
    fn points_span(points: &[[f64; 2]]) -> [f64; 2] {
        let (lo, hi) = points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        });
        [((hi[0] - lo[0]) * 0.5).max(1e-3), ((hi[1] - lo[1]) * 0.5).max(1e-3)]
    }

    fn shape_span_turn(sp: &Spline) -> ([f64; 2], f64) {
        if let Some(text) = sp.shape.as_deref() {
            let mut w = text.split_whitespace();
            if let Some(kind) = w.next() {
                let nums: Vec<f64> = w.filter_map(|v| v.parse().ok()).collect();
                if nums.len() >= 7 {
                    let [_cx, _cy, sx, sy, _corner, _sides, turn] = nums[..7] else { unreachable!() };
                    let span = match kind {
                        "rect" => [(sx.abs() * 0.5).max(1e-3), (sy.abs() * 0.5).max(1e-3)],
                        _ => [sx.abs().max(1e-3), sx.abs().max(1e-3)],
                    };
                    return (span, turn);
                }
            }
        }
        (Self::points_span(&sp.points), 0.0)
    }

    fn bounds_of(bot: &[[f64; 2]], top: &[[f64; 2]], z_bot: f64, z_top: f64) -> ([f64; 3], [f64; 3]) {
        let (mut lo, mut hi) = ([f64::MAX, f64::MAX, z_bot.min(z_top)], [f64::MIN, f64::MIN, z_bot.max(z_top)]);
        for p in bot.iter().chain(top.iter()) {
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
        (lo, hi)
    }

    fn from_solid(sketch: &Sketch, solid: &Solid) -> Option<Self> {
        match &solid.make {
            Make::Extrude { of, height, taper, twist, .. } => {
                let sp = sketch.spline(of)?;
                if sp.plane.is_some() {
                    return None;
                }
                let c = sp.centre();
                let top_pts = transformed(&sp.points, c, *taper, *twist);
                let (min, max) = Self::bounds_of(&sp.points, &top_pts, sp.z, sp.z + height);
                let (base_span, base_turn) = Self::shape_span_turn(sp);
                Some(Self {
                    min,
                    max,
                    c_bot: c,
                    c_top: c,
                    z_bot: sp.z,
                    z_top: sp.z + height,
                    base_span,
                    base_turn,
                    top_taper: [*taper, *taper],
                    top_twist: *twist,
                })
            }
            Make::ExtrudeRegion { z, outer, height, taper, twist, .. } if outer.len() >= 3 => {
                let c = points_centre(outer);
                let top_pts = transformed(outer, c, *taper, *twist);
                let (min, max) = Self::bounds_of(outer, &top_pts, *z, *z + height);
                Some(Self {
                    min,
                    max,
                    c_bot: c,
                    c_top: c,
                    z_bot: *z,
                    z_top: *z + height,
                    base_span: Self::points_span(outer),
                    base_turn: 0.0,
                    top_taper: [*taper, *taper],
                    top_twist: *twist,
                })
            }
            Make::Wall { of, height, taper, .. } => {
                let sp = sketch.spline(of)?;
                if sp.plane.is_some() {
                    return None;
                }
                let c = sp.centre();
                let top_pts = transformed(&sp.points, c, *taper, 0.0);
                let (min, max) = Self::bounds_of(&sp.points, &top_pts, sp.z, sp.z + height);
                let (base_span, base_turn) = Self::shape_span_turn(sp);
                Some(Self {
                    min,
                    max,
                    c_bot: c,
                    c_top: c,
                    z_bot: sp.z,
                    z_top: sp.z + height,
                    base_span,
                    base_turn,
                    top_taper: [*taper, *taper],
                    top_twist: 0.0,
                })
            }
            Make::Loft { of, .. } => {
                let mut secs: Vec<&Spline> = of.iter().filter_map(|n| sketch.spline(n)).collect();
                if secs.len() < 2 || secs.iter().any(|s| s.plane.is_some()) {
                    return None;
                }
                secs.sort_by(|a, b| a.z.total_cmp(&b.z));
                let (lo, hi) = (secs[0], secs[secs.len() - 1]);
                let (min, max) = Self::bounds_of(&lo.points, &hi.points, lo.z, hi.z);
                let (base_span, base_turn) = Self::shape_span_turn(lo);
                let top_span = Self::points_span(&hi.points);
                Some(Self {
                    min,
                    max,
                    c_bot: lo.centre(),
                    c_top: hi.centre(),
                    z_bot: lo.z,
                    z_top: hi.z,
                    base_span,
                    base_turn,
                    top_taper: [
                        (top_span[0] / base_span[0]).clamp(0.05, 20.0),
                        (top_span[1] / base_span[1]).clamp(0.05, 20.0),
                    ],
                    top_twist: 0.0,
                })
            }
            _ => None,
        }
    }

    fn ruled_matrix(&self, u: f64) -> [[f64; 2]; 2] {
        let (sn, cs) = self.top_twist.to_radians().sin_cos();
        let a = 1.0 - u;
        [
            [a + u * self.top_taper[0] * cs, -u * self.top_taper[1] * sn],
            [u * self.top_taper[0] * sn, a + u * self.top_taper[1] * cs],
        ]
    }

    fn nearly_same(&self, other: &Self) -> bool {
        let eq = |a: f64, b: f64| (a - b).abs() < 1e-6;
        eq(self.c_bot[0], other.c_bot[0])
            && eq(self.c_bot[1], other.c_bot[1])
            && eq(self.c_top[0], other.c_top[0])
            && eq(self.c_top[1], other.c_top[1])
            && eq(self.z_bot, other.z_bot)
            && eq(self.z_top, other.z_top)
            && eq(self.base_span[0], other.base_span[0])
            && eq(self.base_span[1], other.base_span[1])
            && eq(self.base_turn, other.base_turn)
            && eq(self.top_taper[0], other.top_taper[0])
            && eq(self.top_taper[1], other.top_taper[1])
            && eq(self.top_twist, other.top_twist)
    }

    fn box_dist2(&self, p: [f64; 3]) -> f64 {
        (0..3)
            .map(|k| {
                let d = if p[k] < self.min[k] {
                    self.min[k] - p[k]
                } else if p[k] > self.max[k] {
                    p[k] - self.max[k]
                } else {
                    0.0
                };
                d * d
            })
            .sum()
    }

    fn map_sketch_point(&self, next: &Self, p: [f64; 3]) -> [f64; 3] {
        let h0 = (self.z_top - self.z_bot).max(1e-6);
        let h1 = (next.z_top - next.z_bot).max(1e-6);
        let u = ((p[2] - self.z_bot) / h0).clamp(0.0, 1.0);
        let dz = p[2] - (self.z_bot + u * h0);
        let c0 = [
            self.c_bot[0] + (self.c_top[0] - self.c_bot[0]) * u,
            self.c_bot[1] + (self.c_top[1] - self.c_bot[1]) * u,
        ];
        let c1 = [
            next.c_bot[0] + (next.c_top[0] - next.c_bot[0]) * u,
            next.c_bot[1] + (next.c_top[1] - next.c_bot[1]) * u,
        ];
        let rel = [p[0] - c0[0], p[1] - c0[1]];
        let m0 = self.ruled_matrix(u);
        let det = m0[0][0] * m0[1][1] - m0[0][1] * m0[1][0];
        if !det.is_finite() || det.abs() < 1e-6 {
            return [c1[0] + rel[0], c1[1] + rel[1], next.z_bot + u * h1 + dz];
        }
        // Invert old ruled-loft matrix at u back to base-profile offset.
        let v0 = [
            (m0[1][1] * rel[0] - m0[0][1] * rel[1]) / det,
            (-m0[1][0] * rel[0] + m0[0][0] * rel[1]) / det,
        ];
        // Apply any change in base 2D shape/spline scale or rotation.
        let v1 = if (self.base_span[0] - next.base_span[0]).abs() > 1e-6
            || (self.base_span[1] - next.base_span[1]).abs() > 1e-6
            || (self.base_turn - next.base_turn).abs() > 1e-6
        {
            let (s0, c0t) = self.base_turn.to_radians().sin_cos();
            let loc = [v0[0] * c0t + v0[1] * s0, -v0[0] * s0 + v0[1] * c0t];
            let sc = [
                loc[0] * (next.base_span[0] / self.base_span[0]),
                loc[1] * (next.base_span[1] / self.base_span[1]),
            ];
            let (s1, c1t) = next.base_turn.to_radians().sin_cos();
            [sc[0] * c1t - sc[1] * s1, sc[0] * s1 + sc[1] * c1t]
        } else {
            v0
        };
        // Forward map through new ruled-loft matrix at u.
        let m1 = next.ruled_matrix(u);
        [
            c1[0] + m1[0][0] * v1[0] + m1[0][1] * v1[1],
            c1[1] + m1[1][0] * v1[0] + m1[1][1] * v1[1],
            next.z_bot + u * h1 + dz,
        ]
    }
}

/// Deformation mapping between an old and updated [`Sketch`] for warping 3D painted brush strokes
/// and `Flood{seed: ...}` points so paint stays glued to tapered, twisted, resized, or moved solids.
#[derive(Clone, Debug, Default)]
pub struct SketchWarp {
    solids: Vec<(SolidFrame, Option<SolidFrame>)>,
}

impl SketchWarp {
    pub fn between(old: &Sketch, new: &Sketch) -> Self {
        let mut solids = Vec::new();
        for old_s in &old.solids {
            let Some(f0) = SolidFrame::from_solid(old, old_s) else { continue };
            let next_frame = new
                .solids
                .iter()
                .find(|s| s.name == old_s.name)
                .and_then(|new_s| {
                    // Converting Extrude/ExtrudeRegion -> Loft preserves exact geometry (identity).
                    let is_to_loft = matches!(old_s.make, Make::Extrude { .. } | Make::ExtrudeRegion { .. })
                        && matches!(new_s.make, Make::Loft { .. });
                    if is_to_loft {
                        return None;
                    }
                    let f1 = SolidFrame::from_solid(new, new_s)?;
                    (!f0.nearly_same(&f1)).then_some(f1)
                });
            solids.push((f0, next_frame));
        }
        Self { solids }
    }

    /// True if at least one solid's geometry changed in a way that requires warping paint points.
    pub fn is_active(&self) -> bool {
        self.solids.iter().any(|(_, next)| next.is_some())
    }

    /// Map a 3D model-frame point (`[mx, my, mz]` in mm, Y-up `@xz` sketch frame) across the edit.
    pub fn map_model_point(&self, p: [f64; 3]) -> [f64; 3] {
        if !self.is_active() {
            return p;
        }
        // Sketch coordinates (plate mm): (sx, sy, sz) = (mx, -mz, my).
        let sk = [p[0], -p[2], p[1]];
        let best = self
            .solids
            .iter()
            .min_by(|(a, _), (b, _)| a.box_dist2(sk).total_cmp(&b.box_dist2(sk)));
        let Some((f0, Some(f1))) = best else {
            return p;
        };
        let mapped = f0.map_sketch_point(f1, sk);
        [mapped[0], mapped[2], -mapped[1]]
    }

    /// Remap any `Flood{seed: [X, Y, Z] ...}` coordinates inside preserved tail statements.
    pub fn remap_tail(&self, tail: &mut [String]) {
        if !self.is_active() {
            return;
        }
        for stmt in tail.iter_mut() {
            if let Some(updated) = remap_flood_seeds(stmt, |p| self.map_model_point(p)) {
                *stmt = updated;
            }
        }
    }
}

/// Build a single-solid [`SketchWarp`] directly from pre/post extrusion parameters (used for
/// live 60 FPS preview paint warping during taper/twist/height drags).
pub fn extrude_warp_point(
    c: [f64; 2],
    z: f64,
    h0: f64,
    t0: f64,
    tw0: f64,
    h1: f64,
    t1: f64,
    tw1: f64,
    model_p: [f64; 3],
) -> [f64; 3] {
    let f0 = SolidFrame {
        min: [0.0; 3],
        max: [0.0; 3],
        c_bot: c,
        c_top: c,
        z_bot: z,
        z_top: z + h0,
        base_span: [1.0, 1.0],
        base_turn: 0.0,
        top_taper: [t0, t0],
        top_twist: tw0,
    };
    let f1 = SolidFrame {
        z_top: z + h1,
        top_taper: [t1, t1],
        top_twist: tw1,
        ..f0.clone()
    };
    let sk = [model_p[0], -model_p[2], model_p[1]];
    let out = f0.map_sketch_point(&f1, sk);
    [out[0], out[2], -out[1]]
}

/// Remap a 3D point linearly from `[old_min, old_max]` to `[new_min, new_max]` (used for
/// non-sketch single-solid parametric dimension edits such as `m.box` / `m.cylinder`).
pub fn remap_aabb_point(
    p: [f64; 3],
    old_min: [f64; 3],
    old_max: [f64; 3],
    new_min: [f64; 3],
    new_max: [f64; 3],
) -> [f64; 3] {
    std::array::from_fn(|k| {
        let span0 = old_max[k] - old_min[k];
        let span1 = new_max[k] - new_min[k];
        if span0.abs() > 1e-5 && span1.abs() > 1e-5 {
            new_min[k] + (p[k] - old_min[k]) * (span1 / span0)
        } else {
            p[k] + 0.5 * ((new_min[k] + new_max[k]) - (old_min[k] + old_max[k]))
        }
    })
}

/// Rewrite every `Flood{seed: [Xmm, Ymm, Zmm] ...}` coordinate in `stmt` using `map`.
pub fn remap_flood_seeds(stmt: &str, mut map: impl FnMut([f64; 3]) -> [f64; 3]) -> Option<String> {
    const NEEDLE: &str = "Flood{seed: [";
    if !stmt.contains(NEEDLE) {
        return None;
    }
    let mut out = String::with_capacity(stmt.len());
    let mut rest = stmt;
    let mut changed = false;
    while let Some(pos) = rest.find(NEEDLE) {
        let vec_start = pos + NEEDLE.len();
        out.push_str(&rest[..vec_start]);
        let after = &rest[vec_start..];
        let Some(close) = after.find(']') else {
            out.push_str(after);
            return changed.then_some(out);
        };
        let inside = &after[..close];
        let parts: Vec<&str> = inside
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() == 3 {
            if let (Some(x), Some(y), Some(z)) = (num(parts[0]), num(parts[1]), num(parts[2])) {
                let m = map([x, y, z]);
                let fmt = |v: f64| {
                    let v = (v * 100.0).round() / 100.0;
                    if v == 0.0 { "0".to_string() } else { format!("{v}mm") }
                };
                out.push_str(&format!("{}, {}, {}", fmt(m[0]), fmt(m[1]), fmt(m[2])));
                changed = true;
            } else {
                out.push_str(inside);
            }
        } else {
            out.push_str(inside);
        }
        out.push(']');
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    changed.then_some(out)
}

/// Like [`changes`], while also warping any painted brush strokes (`.strokes`, `.block.strokes`,
/// `.enforce.strokes`) and `Flood{seed: ...}` paint regions in `sketch.tail` from `old` to
/// `sketch` in the same atomic undoable batch.
pub fn changes_preserving_paint(
    strokes: &crate::StrokeFiles,
    instance: &str,
    file: &str,
    new: bool,
    renew: bool,
    old: Option<&Sketch>,
    sketch: &Sketch,
) -> Vec<crate::Change> {
    let mut sketch = sketch.clone();
    let warp = old.map(|o| SketchWarp::between(o, &sketch)).unwrap_or_default();
    if warp.is_active() {
        warp.remap_tail(&mut sketch.tail);
    }
    let mut out = changes(instance, file, new, renew, &sketch);
    if warp.is_active() {
        let src = sketch.source();
        for sf in crate::program::strokes_files(&src) {
            if let Some(log) = strokes.get(&sf) {
                if !log.is_empty() {
                    let mapped = log.mapped(|p| warp.map_model_point(p));
                    out.push(crate::Change::StrokesSet { file: sf, strokes: std::sync::Arc::new(mapped) });
                }
            }
        }
    }
    out
}

/// A length the script wrote (`12.5mm`, `0`).
fn num(s: &str) -> Option<f64> {
    let s = s.trim();
    s.strip_suffix("mm").unwrap_or(s).trim().parse().ok()
}

/// Whether `source` is a sketch written while splines were parts (each a rod with a place of its
/// own): it is rewritten whole ([`changes`]' `renew`).
pub fn has_rods(source: &str) -> bool {
    source.lines().any(|l| l.trim_start().starts_with("let ") && l.contains("_rod = "))
}

/// The plate's changes that make `instance` (script `file`) this sketch, one batch (one undo
/// step): the script written whole (a new instance when `new`; with `renew`, the old one taken
/// off and put back, its places gone with it), each solid placed at the bed's origin, not dropped.
pub fn changes(instance: &str, file: &str, new: bool, renew: bool, sketch: &Sketch) -> Vec<crate::Change> {
    use crate::{Change, PlaceArg};
    let mut sketch = sketch.clone();
    sketch.sync_rims();
    let sketch = &sketch;
    let add = Change::AddInstance { file: file.into(), source: Some(sketch.source()), name: Some(instance.into()), at: Some([0.0, 0.0]) };
    let mut out = if new {
        vec![add]
    } else if renew {
        vec![Change::RemoveInstance { instance: instance.into() }, add]
    } else {
        vec![Change::Script { file: file.into(), edit: crate::Edit::Program { source: sketch.source() } }]
    };
    for s in &sketch.solids {
        let place = |arg| Change::Place { instance: instance.into(), object: s.name.clone(), arg };
        // (a sketch's solid stands where its splines are: moved, turned or scaled, its splines
        // are; a placement of its own would part it from them)
        out.extend([place(PlaceArg::Drop(false)), place(PlaceArg::At(Some([0.0, 0.0]))), place(PlaceArg::Rotate([0.0; 3])), place(PlaceArg::Scale([1.0; 3]))]);
        // a sheet never prints: it is to be thickened
        if let Make::Wall { sheet, .. } = s.make {
            out.push(place(PlaceArg::Print(!sheet)));
        }
        // an extrusion's or loft's height/bevels are the script's own: no value kept beside it
        if matches!(s.make, Make::Extrude { .. } | Make::ExtrudeRegion { .. }) {
            for p in ["height", "top", "bottom"] {
                out.push(Change::Param { instance: instance.into(), name: format!("{}_{p}", s.name), value: None });
            }
        } else if matches!(s.make, Make::Loft { .. }) {
            for p in ["top", "bottom"] {
                out.push(Change::Param { instance: instance.into(), name: format!("{}_{p}", s.name), value: None });
            }
        }
    }
    out
}
