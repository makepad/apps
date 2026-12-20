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

    /// Exact script-space `m.brep.place` `(at_mm, rotate_deg)` mapping local `@xy` revolve
    /// coordinates `(r, h, z_local)` (radius `+X`, revolution axis `+Y`, out-of-plane `+Z`) onto
    /// `axis_origin + u*r + v*h + normal*z_local` in plate space.
    pub fn to_script_lathe_at_rotate(&self, axis_origin: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        let rot = [
            [self.u[0], self.v[0], self.normal[0]],
            [self.u[2], self.v[2], self.normal[2]],
            [-self.u[1], -self.v[1], -self.normal[1]],
        ];
        let rotate = crate::eval::euler_xyz(&rot);
        let at = [axis_origin[0], axis_origin[2], -axis_origin[1]];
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

/// Wall/sheet thickness settings carried by a `Make::Loft` converted from (or acting as) an open
/// or hollow sheet/wall loft.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoftWall {
    pub thickness: f64,
    pub outward: bool,
    pub sheet: bool,
}

/// What a solid of the sketch is made as, from splines named in it.
#[derive(Clone, Debug, PartialEq)]
pub enum Make {
    /// Through closed or open splines, bottom to top, with optional independent top and bottom
    /// round or chamfer bevels (mm; none at 0). When `wall` is `Some`, lofts an open or hollow
    /// sheet/wall of the given thickness instead of a capped solid.
    Loft {
        of: Vec<String>,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
        wall: Option<LoftWall>,
    },
    /// A closed spline raised `height` mm off its plane, its top and bottom edges bevelled (mm;
    /// none at 0), each independently round (`false`) or chamfered (`true`). Height and bevels are
    /// the script's params, each with a handle in the view (a drag sets it) and a field in the
    /// part's panel. `taper`: `[scale_x, scale_y]` scaling the top outline about its middle
    /// (`[1.0, 1.0]`: straight up; equal values: uniform taper; unequal values: non-uniform /
    /// elliptical taper); `twist`: the top outline rotated about its middle (degrees CCW; 0: unrotated).
    Extrude {
        of: String,
        height: f64,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
        taper: [f64; 2],
        twist: f64,
    },
    /// A closed planar region (outer boundary + optional holes, in plate mm on plane `z`) raised
    /// `height` mm off its plane with independent top/bottom round or chamfer bevels, `[scale_x, scale_y]`
    /// taper, and top rotation (`twist`, degrees CCW). Produced by extruding overlapping sketch fill
    /// areas or composed multi-segment shapes.
    ExtrudeRegion {
        z: f64,
        outer: Vec<[f64; 2]>,
        holes: Vec<Vec<[f64; 2]>>,
        height: f64,
        top: f64,
        bottom: f64,
        top_chamfer: bool,
        bottom_chamfer: bool,
        taper: [f64; 2],
        twist: f64,
    },
    /// A spline revolved around the vertical `+Z` axis. On an open spline, `wall` sets the
    /// revolved shell thickness in mm (`> 0`: grown outward from the spline; `< 0`: grown inward
    /// toward the axis; `0`: closed solid down to the Z axis).
    Lathe { of: String, wall: f64 },
    /// A closed spline (the profile, about its middle) swept along an open, closed, or projected
    /// rail (`path`). When `path` is projected onto a 3D surface, `path_3d` holds the sampled
    /// plate-space `[x, y, z]` mm points on that surface (closed loops repeat the first point).
    Sweep { profile: String, path: String, path_3d: Vec<[f64; 3]> },
    /// A wall standing `height` mm on a closed spline's outline, `thickness` mm thick, grown
    /// outward from it or inward. A `sheet` is the outline's own extrusion: a wall of a hair
    /// ([`SHEET`]) that never prints, to be thickened into a wall (a circle's: a pipe). Its top
    /// rim is spline `rim`: the outline lifted to its top ([`Sketch::sync_rims`]).
    Wall { of: String, rim: String, height: f64, thickness: f64, outward: bool, sheet: bool, taper: [f64; 2] },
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

/// Signed area (×2) of a 2D polygon loop; positive is CCW.
fn signed_area2(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum
}

/// Outward (+R when moving +Z) unit normal of an open 2D polyline at vertex `i`.
fn open_outward_normal(pts: &[[f64; 2]], i: usize) -> [f64; 2] {
    let n = pts.len();
    let tv = if i == 0 {
        [pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]]
    } else if i + 1 >= n {
        [pts[n - 1][0] - pts[n - 2][0], pts[n - 1][1] - pts[n - 2][1]]
    } else {
        [pts[i + 1][0] - pts[i - 1][0], pts[i + 1][1] - pts[i - 1][1]]
    };
    let len = tv[0].hypot(tv[1]);
    if len > 1e-9 {
        [tv[1] / len, -tv[0] / len]
    } else {
        [1.0, 0.0]
    }
}

/// Remove folded/reversed swallowtail segments on an offset open curve relative to `base`.
fn clean_open_offset(base: &[[f64; 2]], off: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    if off.len() <= 2 || base.len() != off.len() {
        return off;
    }
    let mut keep = vec![true; off.len()];
    for i in 1..off.len() - 1 {
        let bt = [base[i + 1][0] - base[i - 1][0], base[i + 1][1] - base[i - 1][1]];
        let ot = [off[i + 1][0] - off[i - 1][0], off[i + 1][1] - off[i - 1][1]];
        if bt[0] * ot[0] + bt[1] * ot[1] <= 0.0 {
            keep[i] = false;
        }
    }
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(off.len());
    for (i, p) in off.into_iter().enumerate() {
        if !keep[i] {
            continue;
        }
        if out.last().is_some_and(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3) {
            continue;
        }
        out.push(p);
    }
    out
}

/// Emit Splash `Path` segments (`CubicTo` / `LineTo` / `SplineTo`) tracing open curve `pts`
/// from `pts[0]` to `pts[last]`.
fn push_open_curve_segs(
    segs: &mut Vec<String>,
    raw: &[[f64; 2]],
    handles: &[[f64; 2]],
    smooth: bool,
    custom: bool,
    clamp_x_nonneg: bool,
) {
    let curves = has_curves(raw.len(), handles, smooth);
    if curves && raw.len() >= 3 {
        if custom && handles.len() == raw.len() {
            let n = raw.len();
            let tangents: Vec<([f64; 2], [f64; 2])> =
                (0..n).map(|i| vertex_tangents(raw, handles, smooth, false, i)).collect();
            for i in 0..n - 1 {
                let p1 = raw[i];
                let p2 = raw[i + 1];
                if (p1[0] - p2[0]).hypot(p1[1] - p2[1]) < 1e-6 {
                    continue;
                }
                let h1 = vertex_handle(handles, i, smooth);
                let h2 = vertex_handle(handles, i + 1, smooth);
                if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(p2[0]), mm(p2[1])));
                } else {
                    let m1 = tangents[i].1;
                    let m2 = tangents[i + 1].0;
                    let c1x = p1[0] + m1[0] / 3.0;
                    let c2x = p2[0] - m2[0] / 3.0;
                    let c1 = [if clamp_x_nonneg { c1x.max(0.0) } else { c1x }, p1[1] + m1[1] / 3.0];
                    let c2 = [if clamp_x_nonneg { c2x.max(0.0) } else { c2x }, p2[1] - m2[1] / 3.0];
                    segs.push(format!(
                        "CubicTo{{c1: [{}, {}] c2: [{}, {}] to: [{}, {}]}}",
                        mm4(c1[0]), mm4(c1[1]), mm4(c2[0]), mm4(c2[1]), mm(p2[0]), mm(p2[1])
                    ));
                }
            }
        } else {
            segs.push(format!("SplineTo{{points: [{}]}}", pts(&raw[1..])));
        }
    } else {
        for p in &raw[1..] {
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(p[0]), mm(p[1])));
        }
    }
}

/// Integer grid resolution for exact planar 2D ribbon union (`1 unit = 0.001 mm`), matching
/// [`mm`] serialization precision losslessly so formatted polygon vertices never shift or collapse.
const RIBBON_GRID: f64 = 1000.0;

/// Built 2D cross-section(s) for an open-spline sheet or wall.
enum OpenRibbon {
    /// Clean smooth open curve whose exact NURBS `Path` was verified free of self-intersections.
    SmoothPath(String),
    /// Guaranteed simple planar regions `(outer_ccw, holes_cw)` on the `0.001 mm` grid.
    Regions(Vec<(Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>)>),
}

fn point_seg_dist_sq_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len2 = abx * abx + aby * aby;
    if len2 <= 1e-18 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return dx * dx + dy * dy;
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len2).clamp(0.0, 1.0);
    let dx = p[0] - (a[0] + abx * t);
    let dy = p[1] - (a[1] + aby * t);
    dx * dx + dy * dy
}

fn seg_seg_dist_sq_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> f64 {
    point_seg_dist_sq_2d(a, c, d)
        .min(point_seg_dist_sq_2d(b, c, d))
        .min(point_seg_dist_sq_2d(c, a, b))
        .min(point_seg_dist_sq_2d(d, a, b))
}

fn segs_intersect_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let eps = 1e-9;
    if a[0].max(b[0]) < c[0].min(d[0]) - eps
        || c[0].max(d[0]) < a[0].min(b[0]) - eps
        || a[1].max(b[1]) < c[1].min(d[1]) - eps
        || c[1].max(d[1]) < a[1].min(b[1]) - eps
    {
        return false;
    }
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let on_box = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        r[0] >= p[0].min(q[0]) - eps
            && r[0] <= p[0].max(q[0]) + eps
            && r[1] >= p[1].min(q[1]) - eps
            && r[1] <= p[1].max(q[1]) + eps
    };
    let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    let oeps = 1e-12;
    if (o1 > oeps && o2 < -oeps || o1 < -oeps && o2 > oeps)
        && (o3 > oeps && o4 < -oeps || o3 < -oeps && o4 > oeps)
    {
        return true;
    }
    (o1.abs() <= oeps && on_box(a, b, c))
        || (o2.abs() <= oeps && on_box(a, b, d))
        || (o3.abs() <= oeps && on_box(c, d, a))
        || (o4.abs() <= oeps && on_box(c, d, b))
}

/// True when `loop_pts` is a strictly simple, positive-area CCW ribbon loop with no self-crossings
/// and non-degenerate clearance between non-local sides (safe to emit directly as a smooth B-rep
/// `Path` or crisp mitered `Polygon`).
fn is_simple_ribbon_loop(loop_pts: &[[f64; 2]], thickness: f64) -> bool {
    let n = loop_pts.len();
    if n < 4 {
        return false;
    }
    if signed_area2(loop_pts) <= thickness * 0.05 {
        return false;
    }
    let min_clear = (thickness * 0.12).min(0.02);
    let min_clear_sq = min_clear * min_clear;
    for i in 0..n {
        let a = loop_pts[i];
        let b = loop_pts[(i + 1) % n];
        if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4 {
            return false;
        }
        for j in (i + 2)..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            let c = loop_pts[j];
            let d = loop_pts[(j + 1) % n];
            if segs_intersect_2d(a, b, c, d) {
                return false;
            }
            let ring_gap = (j - i).min(n - (j - i));
            if ring_gap > 2 && seg_seg_dist_sq_2d(a, b, c, d) < min_clear_sq {
                return false;
            }
        }
    }
    true
}

/// Exact integer-grid segment intersection check (`i128` predicates).
fn grid_segs_intersect(a: makepad_fab_slicer::Pt, b: makepad_fab_slicer::Pt, c: makepad_fab_slicer::Pt, d: makepad_fab_slicer::Pt) -> bool {
    if a.x.max(b.x) < c.x.min(d.x) || c.x.max(d.x) < a.x.min(b.x) || a.y.max(b.y) < c.y.min(d.y) || c.y.max(d.y) < a.y.min(b.y) {
        return false;
    }
    let orient = |p: makepad_fab_slicer::Pt, q: makepad_fab_slicer::Pt, r: makepad_fab_slicer::Pt| -> i128 {
        (q.x as i128 - p.x as i128) * (r.y as i128 - p.y as i128) - (q.y as i128 - p.y as i128) * (r.x as i128 - p.x as i128)
    };
    let on_box = |p: makepad_fab_slicer::Pt, q: makepad_fab_slicer::Pt, r: makepad_fab_slicer::Pt| -> bool {
        r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
    };
    let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
    if (o1 > 0 && o2 < 0 || o1 < 0 && o2 > 0) && (o3 > 0 && o4 < 0 || o3 < 0 && o4 > 0) {
        return true;
    }
    (o1 == 0 && on_box(a, b, c))
        || (o2 == 0 && on_box(a, b, d))
        || (o3 == 0 && on_box(c, d, a))
        || (o4 == 0 && on_box(c, d, b))
}

fn pt_in_or_on_tri(p: makepad_fab_slicer::Pt, a: makepad_fab_slicer::Pt, b: makepad_fab_slicer::Pt, c: makepad_fab_slicer::Pt) -> bool {
    let orient = |u: makepad_fab_slicer::Pt, v: makepad_fab_slicer::Pt, w: makepad_fab_slicer::Pt| -> i128 {
        (v.x as i128 - u.x as i128) * (w.y as i128 - u.y as i128) - (v.y as i128 - u.y as i128) * (w.x as i128 - u.x as i128)
    };
    let (d1, d2, d3) = (orient(a, b, p), orient(b, c, p), orient(c, a, p));
    let has_neg = d1 < 0 || d2 < 0 || d3 < 0;
    let has_pos = d1 > 0 || d2 > 0 || d3 > 0;
    !(has_neg && has_pos)
}

/// Remove micro-edges and near-collinear vertices from an integer-grid ring while strictly
/// preserving simplicity, orientation, and disjointness from `other_rings`.
fn clean_grid_ring(mut ring: Vec<makepad_fab_slicer::Pt>, other_rings: &[&[makepad_fab_slicer::Pt]], min_edge: i64) -> Vec<makepad_fab_slicer::Pt> {
    let area2 = |pts: &[makepad_fab_slicer::Pt]| -> i128 {
        let n = pts.len();
        if n < 3 {
            return 0;
        }
        (0..n)
            .map(|i| {
                let a = pts[i];
                let b = pts[(i + 1) % n];
                a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
            })
            .sum()
    };
    let orig_area2 = area2(&ring);
    if orig_area2 == 0 || ring.len() <= 3 {
        return ring;
    }
    let min_edge_sq = (min_edge as i128) * (min_edge as i128);
    let mut cur_area2 = orig_area2;
    let mut changed = true;
    while changed && ring.len() > 3 {
        changed = false;
        let mut i = 0usize;
        while i < ring.len() && ring.len() > 3 {
            let n = ring.len();
            let prev = ring[(i + n - 1) % n];
            let curr = ring[i];
            let next = ring[(i + 1) % n];
            let d0_sq = (curr.x as i128 - prev.x as i128).pow(2) + (curr.y as i128 - prev.y as i128).pow(2);
            let d1_sq = (next.x as i128 - curr.x as i128).pow(2) + (next.y as i128 - curr.y as i128).pow(2);
            let chord_sq = (next.x as i128 - prev.x as i128).pow(2) + (next.y as i128 - prev.y as i128).pow(2);
            let tri_area2 = (curr.x as i128 - prev.x as i128) * (next.y as i128 - prev.y as i128)
                - (curr.y as i128 - prev.y as i128) * (next.x as i128 - prev.x as i128);
            // Candidate for removal: micro-edge (< min_edge) or near-collinear (< 1.5 µm deviation).
            let near_collinear = chord_sq > 0 && (tri_area2 * tri_area2) * 4 <= chord_sq * 9;
            let short = d0_sq < min_edge_sq || d1_sq < min_edge_sq;
            if !(short || near_collinear) || prev == next {
                i += 1;
                continue;
            }
            let next_area2 = cur_area2 - tri_area2;
            if next_area2.signum() != orig_area2.signum() || next_area2.abs() * 2 < orig_area2.abs() {
                i += 1;
                continue;
            }
            // Reject if chord (prev, next) crosses any other edge of `ring` or `other_rings`, or
            // if any vertex of `ring`/`other_rings` lies inside triangle (prev, curr, next).
            let pi = (i + n - 1) % n;
            let ni = (i + 1) % n;
            let mut safe = true;
            for j in 0..n {
                let j1 = (j + 1) % n;
                if j == pi || j == i || j == ni || j1 == pi || j1 == i {
                    continue;
                }
                if grid_segs_intersect(prev, next, ring[j], ring[j1]) {
                    safe = false;
                    break;
                }
            }
            if safe {
                for (k, &pt) in ring.iter().enumerate() {
                    if k != pi && k != i && k != ni && pt_in_or_on_tri(pt, prev, curr, next) {
                        safe = false;
                        break;
                    }
                }
            }
            if safe {
                'outer: for &other in other_rings {
                    let m = other.len();
                    for j in 0..m {
                        if grid_segs_intersect(prev, next, other[j], other[(j + 1) % m])
                            || pt_in_or_on_tri(other[j], prev, curr, next)
                        {
                            safe = false;
                            break 'outer;
                        }
                    }
                }
            }
            if safe {
                ring.remove(i);
                cur_area2 = next_area2;
                changed = true;
            } else {
                i += 1;
            }
        }
    }
    ring
}

/// Build guaranteed simple, watertight planar 2D region(s) for ANY open spline (including sharp
/// hairpins, backtracking segments, acute polylines, and self-intersecting loops) via exact `i128`
/// planar union on the `0.001 mm` grid.
fn build_open_ribbon_regions(
    raw: &[[f64; 2]],
    handles: &[[f64; 2]],
    smooth: bool,
    custom: bool,
    curves: bool,
    signed_t: f64,
) -> Vec<(Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>)> {
    use makepad_fab_slicer::clip::{self, FillRule};
    use makepad_fab_slicer::offset::{self, Join};
    use makepad_fab_slicer::{Polygon, Pt};

    let outward = signed_t >= 0.0;
    let t = signed_t.abs().max(0.05);
    let raw_center: Vec<[f64; 2]> = if curves && raw.len() >= 3 {
        let per = (192 / raw.len().max(1)).clamp(8, 16);
        curve_with_handles(raw, if custom { handles } else { &[] }, smooth, false, per)
    } else {
        raw.to_vec()
    };
    let mut center: Vec<[f64; 2]> = Vec::with_capacity(raw_center.len());
    for &p in &raw_center {
        if center.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) >= 0.005) {
            center.push(p);
        }
    }
    if let Some(&last) = raw_center.last() {
        if center.last().is_some_and(|q| (last[0] - q[0]).hypot(last[1] - q[1]) >= 1e-4) {
            center.push(last);
        }
    }
    if center.len() < 2 {
        return Vec::new();
    }
    let to_pt = |p: [f64; 2]| Pt::new((p[0] * RIBBON_GRID).round() as i64, (p[1] * RIBBON_GRID).round() as i64);

    // Precompute segment geometry so adjacent quads and convex round-join fans share exact grid
    // corners and cancel seamlessly along shared interior seams.
    struct SegInfo {
        b: [f64; 2],
        dir: [f64; 2],
        ov: [f64; 2],
        pa: Pt,
        pb: Pt,
        qa: Pt,
        qb: Pt,
    }
    let mut segs: Vec<SegInfo> = Vec::with_capacity(center.len() - 1);
    for w in center.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l = dx.hypot(dy);
        if l < 1e-4 {
            continue;
        }
        let dir = [dx / l, dy / l];
        let ov = if outward { [dir[1] * t, -dir[0] * t] } else { [-dir[1] * t, dir[0] * t] };
        let (pa, pb) = (to_pt(a), to_pt(b));
        if pa == pb {
            continue;
        }
        let qa = to_pt([a[0] + ov[0], a[1] + ov[1]]);
        let qb = to_pt([b[0] + ov[0], b[1] + ov[1]]);
        segs.push(SegInfo { b, dir, ov, pa, pb, qa, qb });
    }
    if segs.is_empty() {
        return Vec::new();
    }

    let mut polys: Vec<Polygon> = Vec::with_capacity(segs.len() * 2);
    for s in &segs {
        let mut quad = if outward {
            vec![s.pa, s.qa, s.qb, s.pb]
        } else {
            vec![s.pa, s.pb, s.qb, s.qa]
        };
        quad.dedup();
        if quad.len() >= 3 {
            let p = Polygon::new(quad);
            if p.area2() > 0 {
                polys.push(p);
            }
        }
    }
    for w in segs.windows(2) {
        let (s0, s1) = (&w[0], &w[1]);
        let cross = s0.dir[0] * s1.dir[1] - s0.dir[1] * s1.dir[0];
        let dot = s0.dir[0] * s1.dir[0] + s0.dir[1] * s1.dir[1];
        let exact_rev = cross.abs() <= 1e-9 && dot < -0.5;
        let is_convex = exact_rev || if outward { cross > 1e-9 } else { cross < -1e-9 };
        if !is_convex {
            continue;
        }
        let theta = if exact_rev { std::f64::consts::PI } else { cross.abs().atan2(dot) };
        let steps = ((theta / (std::f64::consts::PI / 6.0)).ceil() as usize).clamp(1, 8);
        let a0 = s0.ov[1].atan2(s0.ov[0]);
        let sgn = if outward { 1.0 } else { -1.0 };
        let mut arc: Vec<Pt> = Vec::with_capacity(steps + 1);
        arc.push(s0.qb);
        for k in 1..steps {
            let ang = a0 + sgn * theta * (k as f64 / steps as f64);
            arc.push(to_pt([s0.b[0] + t * ang.cos(), s0.b[1] + t * ang.sin()]));
        }
        arc.push(s1.qa);
        let mut fan: Vec<Pt> = Vec::with_capacity(arc.len() + 1);
        fan.push(s0.pb);
        if outward {
            fan.extend(arc);
        } else {
            fan.extend(arc.into_iter().rev());
        }
        fan.dedup();
        while fan.len() > 2 && fan[0] == *fan.last().unwrap() {
            fan.pop();
        }
        if fan.len() >= 3 {
            let p = Polygon::new(fan);
            if p.area2() > 0 {
                polys.push(p);
            }
        }
    }
    if polys.is_empty() {
        return Vec::new();
    }

    let mut ex = clip::union(&polys, FillRule::Positive);
    if ex.is_empty() {
        return Vec::new();
    }

    // If any vertex is shared by two rings or visited twice in one ring (pinch vertex), a tiny
    // morphological grow resolves the exact grid touch into strictly disjoint simple loops.
    let has_pinch = |regions: &[makepad_fab_slicer::ExPolygon]| {
        let mut seen = std::collections::HashSet::new();
        regions.iter().flat_map(|e| e.rings()).flat_map(|r| &r.pts).any(|&pt| !seen.insert(pt))
    };
    for grow in [2.0, 5.0] {
        if !has_pinch(&ex) {
            break;
        }
        let grown = offset::offset_ex(&ex, grow, Join::Miter(2.0));
        if !grown.is_empty() {
            ex = grown;
        }
    }

    // Filter microscopic sliver islands/holes (< 0.01 mm² for holes, < 0.001 mm² for islands).
    const MIN_ISLAND_AREA2: i128 = 2_000;
    const MIN_HOLE_AREA2: i128 = 20_000;
    let largest_idx = (0..ex.len()).max_by_key(|&i| ex[i].contour.area2()).unwrap_or(0);
    let min_edge = ((t * 0.04).clamp(0.004, 0.015) * RIBBON_GRID).round() as i64;
    let mut out = Vec::new();
    for (idx, e) in ex.into_iter().enumerate() {
        if idx != largest_idx && e.contour.area2() < MIN_ISLAND_AREA2 {
            continue;
        }
        let mut holes: Vec<Vec<Pt>> = e
            .holes
            .into_iter()
            .filter(|h| h.pts.len() >= 3 && h.area2().abs() >= MIN_HOLE_AREA2)
            .map(|h| h.pts)
            .collect();
        let hole_refs: Vec<&[Pt]> = holes.iter().map(Vec::as_slice).collect();
        let contour_pts = clean_grid_ring(e.contour.pts, &hole_refs, min_edge);
        if contour_pts.len() < 3 {
            continue;
        }
        let mut cleaned_holes: Vec<Vec<[f64; 2]>> = Vec::with_capacity(holes.len());
        for hi in 0..holes.len() {
            let hole = std::mem::take(&mut holes[hi]);
            let mut others: Vec<&[Pt]> = Vec::with_capacity(holes.len());
            others.push(&contour_pts);
            for (hj, other) in holes.iter().enumerate() {
                if hj != hi && !other.is_empty() {
                    others.push(other);
                }
            }
            let ch = clean_grid_ring(hole, &others, min_edge);
            if ch.len() >= 3 {
                let mut h_mm: Vec<[f64; 2]> = ch.iter().map(|p| [p.x as f64 / RIBBON_GRID, p.y as f64 / RIBBON_GRID]).collect();
                if signed_area2(&h_mm) > 0.0 {
                    h_mm.reverse();
                }
                holes[hi] = ch;
                cleaned_holes.push(h_mm);
            }
        }
        let mut outer_mm: Vec<[f64; 2]> = contour_pts.iter().map(|p| [p.x as f64 / RIBBON_GRID, p.y as f64 / RIBBON_GRID]).collect();
        if signed_area2(&outer_mm) < 0.0 {
            outer_mm.reverse();
        }
        if outer_mm.len() >= 3 {
            out.push((outer_mm, cleaned_holes));
        }
    }
    out
}

/// Format one planar `(outer, holes)` region as a Splash sketch (`Polygon` or `Sketch{shapes}`).
fn region_sketch_expr(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> String {
    if holes.is_empty() {
        format!("Polygon{{points: [{}]}}", pts(outer))
    } else {
        let mut shapes = Vec::with_capacity(1 + holes.len());
        shapes.push(format!("Polygon{{points: [{}]}}", pts(outer)));
        for h in holes {
            shapes.push(format!("Polygon{{points: [{}]}}", pts(h)));
        }
        format!("Sketch{{shapes: [{}]}}", shapes.join(" "))
    }
}

/// Build watertight CCW 2D ribbon cross-section(s) from an open spline thickened by `signed_t` mm
/// (`> 0` on the right-hand normal side, `< 0` on the left-hand normal side). Preserves an exact
/// smooth NURBS `Path` when the offset is provably simple, and falls back to exact `i128` planar
/// union (`makepad_fab_slicer::clip::union`) for hairpins, acute bends, and self-crossing splines.
fn open_ribbon_regions(
    raw_in: &[[f64; 2]],
    handles_in: &[[f64; 2]],
    smooth: bool,
    signed_t: f64,
) -> OpenRibbon {
    let mut raw = raw_in.to_vec();
    let custom = has_custom_handles(handles_in, smooth) && handles_in.len() == raw.len();
    let handles = if custom { handles_in.to_vec() } else { Vec::new() };
    if !custom {
        raw.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
    }
    if raw.len() < 2 {
        return OpenRibbon::SmoothPath(format!("Polygon{{points: [{}]}}", pts(&raw)));
    }
    let curves = has_curves(raw.len(), &handles, smooth);
    let outward = signed_t >= 0.0;
    let t = signed_t.abs().max(0.05);
    let st = if outward { t } else { -t };
    let dist2 = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);

    // Fast path for clean smooth open curves: verify the actual interpolated `Path` loop is
    // strictly simple before emitting exact NURBS `SplineTo` segments.
    if curves && raw.len() >= 3 {
        let mut base_pts = curve_with_handles(&raw, if custom { &handles } else { &[] }, smooth, false, 6);
        base_pts.dedup_by(|a, b| dist2(*a, *b) < 1e-4);
        if base_pts.len() >= 2 {
            let raw_off: Vec<[f64; 2]> = (0..base_pts.len())
                .map(|i| {
                    let n = open_outward_normal(&base_pts, i);
                    [base_pts[i][0] + st * n[0], base_pts[i][1] + st * n[1]]
                })
                .collect();
            let off = clean_open_offset(&base_pts, raw_off);
            if off.len() == base_pts.len() && off.len() >= 2 {
                let raw_dense = curve_with_handles(&raw, if custom { &handles } else { &[] }, smooth, false, 12);
                let off_dense = if off.len() >= 3 { curve(&off, true, false, 4) } else { off.clone() };
                let mut check_loop: Vec<[f64; 2]> = if outward {
                    off_dense.into_iter().chain(raw_dense.into_iter().rev()).collect()
                } else {
                    raw_dense.into_iter().chain(off_dense.into_iter().rev()).collect()
                };
                check_loop.dedup_by(|a, b| dist2(*a, *b) < 1e-5);
                while check_loop.len() > 2 && dist2(check_loop[0], *check_loop.last().unwrap()) < 1e-5 {
                    check_loop.pop();
                }
                if is_simple_ribbon_loop(&check_loop, t) {
                    let mut segs: Vec<String> = Vec::new();
                    let from = if outward {
                        let start = off[0];
                        if off.len() >= 3 {
                            segs.push(format!("SplineTo{{points: [{}]}}", pts(&off[1..])));
                        } else {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off[1][0]), mm(off[1][1])));
                        }
                        let raw_last = raw[raw.len() - 1];
                        if dist2(off[off.len() - 1], raw_last) > 1e-4 {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(raw_last[0]), mm(raw_last[1])));
                        }
                        let mut raw_rev = raw.clone();
                        raw_rev.reverse();
                        let mut h_rev = handles.clone();
                        if custom {
                            h_rev.reverse();
                        }
                        push_open_curve_segs(&mut segs, &raw_rev, &h_rev, smooth, custom, false);
                        if dist2(raw[0], start) > 1e-4 {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(start[0]), mm(start[1])));
                        }
                        start
                    } else {
                        let start = raw[0];
                        push_open_curve_segs(&mut segs, &raw, &handles, smooth, custom, false);
                        let off_last = off[off.len() - 1];
                        if dist2(raw[raw.len() - 1], off_last) > 1e-4 {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off_last[0]), mm(off_last[1])));
                        }
                        let mut off_rev = off.clone();
                        off_rev.reverse();
                        if off_rev.len() >= 3 {
                            segs.push(format!("SplineTo{{points: [{}]}}", pts(&off_rev[1..])));
                        } else {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off_rev[1][0]), mm(off_rev[1][1])));
                        }
                        if dist2(off[0], start) > 1e-4 {
                            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(start[0]), mm(start[1])));
                        }
                        start
                    };
                    return OpenRibbon::SmoothPath(format!("Path{{from: {} segs: [{}]}}", pts(&[from]), segs.join(" ")));
                }
            }
        }
    } else {
        // Fast path for clean non-crossing straight polylines: keep crisp mitered corners when
        // the mitered polygon is strictly simple.
        let seg_n = |i: usize| -> [f64; 2] {
            let d = [raw[i + 1][0] - raw[i][0], raw[i + 1][1] - raw[i][1]];
            let l = d[0].hypot(d[1]).max(1e-9);
            [d[1] / l, -d[0] / l]
        };
        let n_pts = raw.len();
        let off: Vec<[f64; 2]> = (0..n_pts)
            .map(|i| {
                if i == 0 {
                    let n = seg_n(0);
                    [raw[0][0] + st * n[0], raw[0][1] + st * n[1]]
                } else if i + 1 == n_pts {
                    let n = seg_n(n_pts - 2);
                    [raw[i][0] + st * n[0], raw[i][1] + st * n[1]]
                } else {
                    let n0 = seg_n(i - 1);
                    let n1 = seg_n(i);
                    let b = [n0[0] + n1[0], n0[1] + n1[1]];
                    let bl = b[0].hypot(b[1]);
                    if bl > 1e-6 {
                        let bu = [b[0] / bl, b[1] / bl];
                        let cos_h = (n0[0] * bu[0] + n0[1] * bu[1]).max(0.33);
                        let sc = (st / cos_h).clamp(-3.0 * t, 3.0 * t);
                        [raw[i][0] + sc * bu[0], raw[i][1] + sc * bu[1]]
                    } else {
                        [raw[i][0] + st * n0[0], raw[i][1] + st * n0[1]]
                    }
                }
            })
            .collect();
        let mut loop_pts: Vec<[f64; 2]> = if outward {
            off.iter().copied().chain(raw.iter().rev().copied()).collect()
        } else {
            raw.iter().copied().chain(off.iter().rev().copied()).collect()
        };
        loop_pts.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
        while loop_pts.len() > 2 && dist2(loop_pts[0], loop_pts[loop_pts.len() - 1]) < 1e-6 {
            loop_pts.pop();
        }
        if is_simple_ribbon_loop(&loop_pts, t) {
            return OpenRibbon::Regions(vec![(loop_pts, Vec::new())]);
        }
    }

    // General path: exact `i128` planar union handles hairpins, acute reversals, clustered points,
    // and self-intersecting splines without ever producing a self-intersecting B-rep profile.
    let regions = build_open_ribbon_regions(&raw, &handles, smooth, custom, curves, st);
    if !regions.is_empty() {
        return OpenRibbon::Regions(regions);
    }
    OpenRibbon::SmoothPath(format!("Polygon{{points: [{}]}}", pts(&raw)))
}

/// Build a watertight CCW closed 2D ribbon sketch from an open spline thickened by `signed_t` mm
/// (`> 0` on the right-hand normal side, `< 0` on the left-hand normal side). Used for open-spline
/// flat sheets (`Make::Wall { sheet: true }`), extruded/thickened open walls (`sheet: false`), and
/// open-spline loft sheets (`Make::Loft`).
fn open_ribbon_sketch_text(
    raw_in: &[[f64; 2]],
    handles_in: &[[f64; 2]],
    smooth: bool,
    signed_t: f64,
) -> String {
    match open_ribbon_regions(raw_in, handles_in, smooth, signed_t) {
        OpenRibbon::SmoothPath(sk) => sk,
        OpenRibbon::Regions(regions) => {
            if let Some((outer, holes)) = regions.first() {
                region_sketch_expr(outer, holes)
            } else {
                format!("Polygon{{points: [{}]}}", pts(raw_in))
            }
        }
    }
}

/// Build a flat closed CCW 2D sketch bounded between two coplanar open splines (used when lofting
/// two open curves lying on the same plane into a flat sheet).
fn coplanar_open_loft_sketch(
    s0: &Spline,
    pts0: &[[f64; 2]],
    s1: &Spline,
    pts1: &[[f64; 2]],
) -> String {
    let dist2 = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut a = curve_with_handles(pts0, &s0.handles, s0.smooth, false, 8);
    let mut b = curve_with_handles(pts1, &s1.handles, s1.smooth, false, 8);
    a.dedup_by(|p, q| dist2(*p, *q) < 1e-4);
    b.dedup_by(|p, q| dist2(*p, *q) < 1e-4);
    if a.len() < 2 || b.len() < 2 {
        return open_ribbon_sketch_text(pts0, &s0.handles, s0.smooth, SHEET);
    }
    // Match orientation so connecting a[last]->b[last] and b[0]->a[0] does not cross.
    let same_dir = dist2(a[0], b[0]) + dist2(*a.last().unwrap(), *b.last().unwrap());
    let opp_dir = dist2(a[0], *b.last().unwrap()) + dist2(*a.last().unwrap(), b[0]);
    if opp_dir < same_dir {
        b.reverse();
    }
    let mut loop_pts: Vec<[f64; 2]> = a.into_iter().chain(b.into_iter().rev()).collect();
    loop_pts.dedup_by(|p, q| dist2(*p, *q) < 1e-4);
    while loop_pts.len() > 2 && dist2(loop_pts[0], *loop_pts.last().unwrap()) < 1e-4 {
        loop_pts.pop();
    }
    if signed_area2(&loop_pts) < 0.0 {
        loop_pts.reverse();
    }
    format!("Polygon{{points: [{}]}}", pts(&loop_pts))
}

/// Evenly sample `n` points (`n >= 2`) along an open polyline from `line[0]` to `line[last]`.
fn resample_open(line: &[[f64; 2]], n: usize) -> Vec<[f64; 2]> {
    if line.len() < 2 || n < 2 {
        return line.to_vec();
    }
    let seg = |i: usize| (line[i + 1][0] - line[i][0]).hypot(line[i + 1][1] - line[i][1]);
    let total: f64 = (0..line.len() - 1).map(seg).sum();
    if total <= 1e-9 {
        return vec![line[0], line[line.len() - 1]];
    }
    let mut out = Vec::with_capacity(n);
    let (mut i, mut walked) = (0usize, 0.0);
    for k in 0..n {
        if k == 0 {
            out.push(line[0]);
            continue;
        }
        if k + 1 == n {
            out.push(line[line.len() - 1]);
            continue;
        }
        let want = total * k as f64 / (n - 1) as f64;
        while i + 2 < line.len() && walked + seg(i) < want {
            walked += seg(i);
            i += 1;
        }
        let s = seg(i);
        let t = if s > 1e-12 { ((want - walked) / s).clamp(0.0, 1.0) } else { 0.0 };
        out.push([line[i][0] + (line[i + 1][0] - line[i][0]) * t, line[i][1] + (line[i + 1][1] - line[i][1]) * t]);
    }
    out
}

/// Remove consecutive duplicate vertices (within 1e-4 mm) from a closed ring while keeping
/// matching per-vertex handles synchronized.
fn dedup_ring_with_handles(pts: &mut Vec<[f64; 2]>, handles: &mut Vec<[f64; 2]>) {
    let keep_h = handles.len() == pts.len();
    let mut out_p: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    let mut out_h: Vec<[f64; 2]> = if keep_h { Vec::with_capacity(handles.len()) } else { Vec::new() };
    for (i, &p) in pts.iter().enumerate() {
        if out_p.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-4) {
            out_p.push(p);
            if keep_h {
                out_h.push(handles[i]);
            }
        }
    }
    while out_p.len() > 2 && (out_p[0][0] - out_p[out_p.len() - 1][0]).hypot(out_p[0][1] - out_p[out_p.len() - 1][1]) <= 1e-4 {
        out_p.pop();
        if keep_h {
            out_h.pop();
        }
    }
    *pts = out_p;
    if keep_h {
        *handles = out_h;
    }
}

/// Remove consecutive duplicate vertices (within 1e-4 mm) from an open curve while keeping
/// matching per-vertex handles synchronized.
fn dedup_open_with_handles(pts: &mut Vec<[f64; 2]>, handles: &mut Vec<[f64; 2]>) {
    let keep_h = handles.len() == pts.len();
    let mut out_p: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    let mut out_h: Vec<[f64; 2]> = if keep_h { Vec::with_capacity(handles.len()) } else { Vec::new() };
    for (i, &p) in pts.iter().enumerate() {
        if out_p.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-4) {
            out_p.push(p);
            if keep_h {
                out_h.push(handles[i]);
            }
        }
    }
    *pts = out_p;
    if keep_h {
        *handles = out_h;
    }
}

/// Uniform 4-curve CCW closed ribbon sketch for open-spline lofts (`SplineTo`, `LineTo`,
/// `SplineTo`, `LineTo`), guaranteeing identical curve topology across any mix of straight
/// polylines, 2-point lines, smooth Catmull-Rom curves, and custom-handle splines.
fn open_loft_ribbon_sketch_text(
    raw_in: &[[f64; 2]],
    handles_in: &[[f64; 2]],
    smooth: bool,
    signed_t: f64,
) -> String {
    const SAMPLES: usize = 16;
    let mut raw = raw_in.to_vec();
    let mut handles = handles_in.to_vec();
    dedup_open_with_handles(&mut raw, &mut handles);
    if raw.len() < 2 {
        return format!("Polygon{{points: [{}]}}", pts(&raw));
    }
    let sampled = curve_with_handles(&raw, &handles, smooth, false, 12);
    let mut base = resample_open(&sampled, SAMPLES);
    base.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
    if base.len() < 2 {
        base = vec![raw[0], raw[raw.len() - 1]];
    }
    if base.len() == 2 {
        base = resample_open(&base, SAMPLES);
    }
    let t = signed_t.abs().max(0.05);
    let outward = signed_t >= 0.0;
    let st = if outward { t } else { -t };
    let mut off: Vec<[f64; 2]> = (0..base.len())
        .map(|i| {
            let n = open_outward_normal(&base, i);
            [base[i][0] + st * n[0], base[i][1] + st * n[1]]
        })
        .collect();
    off = clean_open_offset(&base, off);
    if off.len() < 3 {
        let n0 = open_outward_normal(&base, 0);
        let n1 = open_outward_normal(&base, base.len() - 1);
        let a = [base[0][0] + st * n0[0], base[0][1] + st * n0[1]];
        let b = [base[base.len() - 1][0] + st * n1[0], base[base.len() - 1][1] + st * n1[1]];
        off = vec![a, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], b];
    }
    let base_last = base[base.len() - 1];
    let off_last = off[off.len() - 1];
    if outward {
        let mut base_rev = base.clone();
        base_rev.reverse();
        format!(
            "Path{{from: {} segs: [SplineTo{{points: [{}]}} LineTo{{to: [{}, {}]}} SplineTo{{points: [{}]}} LineTo{{to: [{}, {}]}}]}}",
            pts(&[off[0]]),
            pts(&off[1..]),
            mm(base_last[0]),
            mm(base_last[1]),
            pts(&base_rev[1..]),
            mm(off[0][0]),
            mm(off[0][1]),
        )
    } else {
        let mut off_rev = off.clone();
        off_rev.reverse();
        format!(
            "Path{{from: {} segs: [SplineTo{{points: [{}]}} LineTo{{to: [{}, {}]}} SplineTo{{points: [{}]}} LineTo{{to: [{}, {}]}}]}}",
            pts(&[base[0]]),
            pts(&base[1..]),
            mm(off_last[0]),
            mm(off_last[1]),
            pts(&off_rev[1..]),
            mm(base[0][0]),
            mm(base[0][1]),
        )
    }
}

/// Normalize a closed 2D loop (and optional matching per-vertex handles) to counter-clockwise winding.
fn normalize_closed_ccw(pts: &mut Vec<[f64; 2]>, handles: &mut Vec<[f64; 2]>) {
    if pts.len() >= 3 && signed_area2(pts) < 0.0 {
        pts.reverse();
        if handles.len() == pts.len() {
            handles.reverse();
            for h in handles.iter_mut() {
                h[0] = -h[0];
            }
        }
    }
}

fn dist3_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    dx * dx + dy * dy + dz * dz
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Map plate-frame mm `(px, py, pz)` (Z-up) to script-frame mm `(px, pz, -py)` (Y-up, Z-front).
fn plate_to_script(p: [f64; 3]) -> [f64; 3] {
    [p[0], p[2], -p[1]]
}

fn fmt_unit3(v: [f64; 3]) -> String {
    let r6 = |x: f64| {
        let y = (x * 1_000_000.0).round() / 1_000_000.0;
        if y.abs() < 1e-12 { 0.0 } else { y }
    };
    format!("[{}, {}, {}]", r6(v[0]), r6(v[1]), r6(v[2]))
}

/// Cyclically rotate `pts` (and matching `handles`) to best align its 3D points with `prev_3d`.
/// Supports both matching-count rings (exact vertex-to-vertex sum) and mismatched-count rings
/// (sampled angular correspondence so periodic splines never twist 180°).
fn align_ring_start_3d(
    prev_3d: &[[f64; 3]],
    pts: &mut Vec<[f64; 2]>,
    handles: &mut Vec<[f64; 2]>,
    to_3d: impl Fn([f64; 2]) -> [f64; 3],
) {
    let n = pts.len();
    let m = prev_3d.len();
    if n < 3 || m < 3 {
        return;
    }
    let cur_3d: Vec<[f64; 3]> = pts.iter().map(|&p| to_3d(p)).collect();
    let best = if m == n {
        (0..n)
            .min_by(|&a, &b| {
                let cost = |shift: usize| -> f64 {
                    (0..n).map(|i| dist3_sq(prev_3d[i], cur_3d[(i + shift) % n])).sum()
                };
                cost(a).total_cmp(&cost(b))
            })
            .unwrap_or(0)
    } else {
        let probes = 8usize.min(m).min(n);
        (0..n)
            .min_by(|&a, &b| {
                let cost = |shift: usize| -> f64 {
                    (0..probes)
                        .map(|k| {
                            let pi = (k * m) / probes;
                            let qi = (shift + (k * n) / probes) % n;
                            dist3_sq(prev_3d[pi], cur_3d[qi])
                        })
                        .sum()
                };
                cost(a).total_cmp(&cost(b))
            })
            .unwrap_or(0)
    };
    if best > 0 {
        pts.rotate_left(best);
        if handles.len() == n {
            handles.rotate_left(best);
        }
    }
}

/// Parse an exact rounded-rectangle spline (`// shape name: rect cx cy sx sy corner sides turn`
/// with `corner > 0`) into its 4 unfilleted 2D corners (in the spline's own plane) and a safe
/// fillet radius guaranteed to preserve all 4 straight sides and 4 circular arcs (8 curves total),
/// even when the rounding grip was dragged all the way to a pill/stadium shape.
fn parse_rounded_rect(sp: &Spline) -> Option<([[f64; 2]; 4], f64)> {
    let shape = sp.shape.as_deref()?;
    let mut words = shape.split_whitespace();
    if words.next()? != "rect" {
        return None;
    }
    let nums: Vec<f64> = words.map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let [cx, cy, sx, sy, corner, _sides, turn] = nums[..] else { return None };
    let (hw, hh) = (sx.abs() * 0.5, sy.abs() * 0.5);
    if hw <= 1e-4 || hh <= 1e-4 || corner <= 1e-6 {
        return None;
    }
    let min_half = hw.min(hh);
    let max_r = (min_half - 0.02).min(min_half * 0.995);
    if max_r <= 1e-4 {
        return None;
    }
    let r = corner.min(max_r);
    let (sn, cs) = turn.to_radians().sin_cos();
    let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
        .map(|p| [cx + p[0] * cs - p[1] * sn, cy + p[0] * sn + p[1] * cs]);
    Some((corners, r))
}

/// Build the closed 2D profile sketch (radius `x >= 0`, height `y >= 0`) for `Make::Lathe` and
/// return any extra vertical shift `dz` (mm) needed when an outward floor extends below `y = 0`.
///
/// - When `!closed && wall.abs() >= 1e-4`: thickens the open profile by `wall` mm (`> 0` outward,
///   `< 0` inward) into a watertight open-walled ribbon instead of closing solidly to the Z axis.
///   Endpoints lying on `x = 0` remain sealed on the axis (e.g. a hollow vase with a solid floor).
/// - Otherwise (`closed` or `wall == 0.0`): closes to the `x = 0` revolution axis with CCW
///   outward winding, smooth analytical curves, and interior waist pinch protection.
fn lathe_sketch_text(
    mut raw: Vec<[f64; 2]>,
    mut handles: Vec<[f64; 2]>,
    smooth: bool,
    closed: bool,
    wall: f64,
) -> (String, f64) {
    let custom = has_custom_handles(&handles, smooth) && handles.len() == raw.len();
    let curves = has_curves(raw.len(), &handles, smooth);
    if closed {
        if !custom {
            raw.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
            while raw.len() > 2 && (raw[0][0] - raw[raw.len() - 1][0]).hypot(raw[0][1] - raw[raw.len() - 1][1]) < 1e-6 {
                raw.pop();
            }
        }
        if signed_area2(&raw) < 0.0 {
            raw.reverse();
            if custom {
                handles.reverse();
            }
        }
        let sk = if curves && raw.len() >= 3 {
            if custom && handles.len() == raw.len() {
                spline_sketch_text(&raw, &handles, smooth)
            } else {
                let through: Vec<[f64; 2]> = raw[1..].iter().copied().chain(std::iter::once(raw[0])).collect();
                format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&raw[..1]), pts(&through))
            }
        } else {
            format!("Polygon{{points: [{}]}}", pts(&raw))
        };
        return (sk, 0.0);
    }
    // Normalize open profiles bottom-to-top so outward normals (+R) and CCW winding are invariant
    // to whether the user drew bottom-to-top or top-to-bottom.
    if raw.len() >= 2 && raw[0][1] > raw[raw.len() - 1][1] {
        raw.reverse();
        if custom {
            handles.reverse();
        }
    }
    if !custom {
        raw.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
    }
    if raw.len() < 2 {
        return (format!("Polygon{{points: [{}]}}", pts(&raw)), 0.0);
    }
    // Hollow thin-walled lathe ribbon when `wall != 0`.
    if wall.abs() >= 1e-4 {
        let outward = wall > 0.0;
        let mut t = wall.abs().max(0.2);
        let start_on_axis = raw[0][0] <= 1e-4;
        let end_on_axis = raw[raw.len() - 1][0] <= 1e-4;
        if start_on_axis {
            raw[0][0] = 0.0;
        }
        if end_on_axis {
            let last = raw.len() - 1;
            raw[last][0] = 0.0;
        }
        let base_pts: Vec<[f64; 2]> = if curves && raw.len() >= 3 {
            let mut s = curve_with_handles(&raw, if custom { &handles } else { &[] }, smooth, false, 5);
            s.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4);
            s
        } else {
            raw.clone()
        };
        if !outward {
            // Keep inward wall thickness clear of the Z axis at non-axis points.
            let min_nonzero_r = base_pts
                .iter()
                .enumerate()
                .filter(|&(i, _)| !(i == 0 && start_on_axis) && !(i + 1 == base_pts.len() && end_on_axis))
                .map(|(_, p)| p[0])
                .fold(f64::MAX, f64::min);
            if min_nonzero_r.is_finite() {
                let cap = if min_nonzero_r > 0.35 { (min_nonzero_r - 0.25).max(0.05) } else { (min_nonzero_r * 0.5).max(0.02) };
                t = t.min(cap);
            }
        }
        let signed_t = if outward { t } else { -t };
        let mut off: Vec<[f64; 2]> = if curves && raw.len() >= 3 {
            (0..base_pts.len())
                .map(|i| {
                    let n = open_outward_normal(&base_pts, i);
                    [base_pts[i][0] + signed_t * n[0], base_pts[i][1] + signed_t * n[1]]
                })
                .collect()
        } else {
            // Mitered offset for straight polylines.
            let seg_n = |i: usize| -> [f64; 2] {
                let d = [base_pts[i + 1][0] - base_pts[i][0], base_pts[i + 1][1] - base_pts[i][1]];
                let l = d[0].hypot(d[1]).max(1e-9);
                [d[1] / l, -d[0] / l]
            };
            let n_pts = base_pts.len();
            (0..n_pts)
                .map(|i| {
                    if i == 0 {
                        let n = seg_n(0);
                        [base_pts[0][0] + signed_t * n[0], base_pts[0][1] + signed_t * n[1]]
                    } else if i + 1 == n_pts {
                        let n = seg_n(n_pts - 2);
                        [base_pts[i][0] + signed_t * n[0], base_pts[i][1] + signed_t * n[1]]
                    } else {
                        let n0 = seg_n(i - 1);
                        let n1 = seg_n(i);
                        let b = [n0[0] + n1[0], n0[1] + n1[1]];
                        let bl = b[0].hypot(b[1]);
                        if bl > 1e-6 {
                            let bu = [b[0] / bl, b[1] / bl];
                            let cos_h = (n0[0] * bu[0] + n0[1] * bu[1]).max(0.33);
                            let sc = (signed_t / cos_h).clamp(-3.0 * t, 3.0 * t);
                            [base_pts[i][0] + sc * bu[0], base_pts[i][1] + sc * bu[1]]
                        } else {
                            [base_pts[i][0] + signed_t * n0[0], base_pts[i][1] + signed_t * n0[1]]
                        }
                    }
                })
                .collect()
        };
        if start_on_axis {
            off[0][0] = 0.0;
            if (off[0][1] - raw[0][1]).abs() < 0.25 * t {
                off[0][1] = raw[0][1] - signed_t;
            }
        }
        if end_on_axis {
            let last = off.len() - 1;
            off[last][0] = 0.0;
            if (off[last][1] - raw[raw.len() - 1][1]).abs() < 0.25 * t {
                off[last][1] = raw[raw.len() - 1][1] + signed_t;
            }
        }
        for (i, p) in off.iter_mut().enumerate() {
            let on_ax = (i == 0 && start_on_axis) || (i + 1 == base_pts.len() && end_on_axis);
            let floor_x = if outward { 0.25 } else { (base_pts[i][0] * 0.35).clamp(0.02, 0.25) };
            if !on_ax && p[0] < floor_x {
                p[0] = floor_x;
            }
        }
        off = clean_open_offset(&base_pts, off);
        let min_y = raw.iter().chain(off.iter()).map(|p| p[1]).fold(0.0_f64, f64::min);
        if min_y < 0.0 {
            for p in &mut raw {
                p[1] -= min_y;
            }
            for p in &mut off {
                p[1] -= min_y;
            }
        }
        let dist2 = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        if curves && raw.len() >= 3 && off.len() >= 2 {
            let mut segs: Vec<String> = Vec::new();
            let from = if outward {
                let start = off[0];
                if off.len() >= 3 {
                    segs.push(format!("SplineTo{{points: [{}]}}", pts(&off[1..])));
                } else {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off[1][0]), mm(off[1][1])));
                }
                let raw_last = raw[raw.len() - 1];
                if dist2(off[off.len() - 1], raw_last) > 1e-4 {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(raw_last[0]), mm(raw_last[1])));
                }
                let mut raw_rev = raw.clone();
                raw_rev.reverse();
                let mut h_rev = handles.clone();
                if custom {
                    h_rev.reverse();
                }
                push_open_curve_segs(&mut segs, &raw_rev, &h_rev, smooth, custom, true);
                if dist2(raw[0], start) > 1e-4 {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(start[0]), mm(start[1])));
                }
                start
            } else {
                let start = raw[0];
                push_open_curve_segs(&mut segs, &raw, &handles, smooth, custom, true);
                let off_last = off[off.len() - 1];
                if dist2(raw[raw.len() - 1], off_last) > 1e-4 {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off_last[0]), mm(off_last[1])));
                }
                let mut off_rev = off.clone();
                off_rev.reverse();
                if off_rev.len() >= 3 {
                    segs.push(format!("SplineTo{{points: [{}]}}", pts(&off_rev[1..])));
                } else {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(off_rev[1][0]), mm(off_rev[1][1])));
                }
                if dist2(off[0], start) > 1e-4 {
                    segs.push(format!("LineTo{{to: [{}, {}]}}", mm(start[0]), mm(start[1])));
                }
                start
            };
            return (format!("Path{{from: {} segs: [{}]}}", pts(&[from]), segs.join(" ")), min_y);
        }
        // Straight polyline ribbon: CCW polygon loop.
        let mut loop_pts: Vec<[f64; 2]> = if outward {
            off.iter().copied().chain(raw.iter().rev().copied()).collect()
        } else {
            raw.iter().copied().chain(off.iter().rev().copied()).collect()
        };
        loop_pts.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
        while loop_pts.len() > 2 && dist2(loop_pts[0], loop_pts[loop_pts.len() - 1]) < 1e-6 {
            loop_pts.pop();
        }
        return (format!("Polygon{{points: [{}]}}", pts(&loop_pts)), min_y);
    }
    if raw.len() >= 3 && (raw[0][0] > 0.05 || raw[raw.len() - 1][0] > 0.05) {
        // Keep interior vertices slightly clear of the `x = 0` revolution axis so the closing
        // axis segment never slices through a zero-radius waist.
        const MIN_NECK_R: f64 = 0.25;
        let last_i = raw.len() - 1;
        for p in &mut raw[1..last_i] {
            if p[0] < MIN_NECK_R {
                p[0] = MIN_NECK_R;
            }
        }
        if curves {
            let sampled = curve_with_handles(&raw, if custom { &handles } else { &[] }, smooth, false, 12);
            if sampled.len() > 6 {
                let min_inner = sampled[2..sampled.len() - 2]
                    .iter()
                    .map(|p| p[0])
                    .fold(f64::MAX, f64::min);
                if min_inner < 0.15 {
                    let bump = MIN_NECK_R - min_inner;
                    for p in &mut raw[1..last_i] {
                        p[0] += bump;
                    }
                }
            }
        }
    }
    if curves && raw.len() >= 3 {
        if raw[0][0] < 1e-4 {
            raw[0][0] = 0.0;
        }
        let last_i = raw.len() - 1;
        if raw[last_i][0] < 1e-4 {
            raw[last_i][0] = 0.0;
        }
        let first = raw[0];
        let last = raw[last_i];
        let mut segs: Vec<String> = Vec::new();
        push_open_curve_segs(&mut segs, &raw, &handles, smooth, custom, true);
        if last[0] > 1e-4 {
            segs.push(format!("LineTo{{to: [0, {}]}}", mm(last[1])));
        }
        if (last[1] - first[1]).abs() > 1e-4 {
            segs.push(format!("LineTo{{to: [0, {}]}}", mm(first[1])));
        }
        if first[0] > 1e-4 {
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm(first[0]), mm(first[1])));
        }
        return (format!("Path{{from: {} segs: [{}]}}", pts(&[first]), segs.join(" ")), 0.0);
    }
    let (first, last) = (raw[0], raw[raw.len() - 1]);
    raw.push([0.0, last[1]]);
    raw.insert(0, [0.0, first[1]]);
    raw.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
    while raw.len() > 2 && (raw[0][0] - raw[raw.len() - 1][0]).hypot(raw[0][1] - raw[raw.len() - 1][1]) < 1e-6 {
        raw.pop();
    }
    (format!("Polygon{{points: [{}]}}", pts(&raw)), 0.0)
}

/// Convert a spline (on Floor, Front, Side, or an arbitrary tilted 3D View plane) into a
/// `(radius >= 0, height >= 0)` profile and its Z-axis base origin in plate mm.
///
/// Lathes always revolve around the world `+Z` axis:
/// - On vertical / tilted 3D workplanes (`|pl.v.z| >= 0.15`), profiles lying on either side of the
///   workplane's Z axis (`u = 0`) revolve directly around that Z axis (`u = 0`, mirroring `-u`
///   profiles cleanly); profiles crossing `u = 0` fall back to `min_u` so radii stay non-negative.
/// - On tilted 3D planes (e.g. `View`), each 3D curve point `(X, Y, Z)` maps to its cylindrical
///   `(hypot(X - ax, Y - ay), Z)` coordinates so the drawn 3D curve lies on the revolved surface.
/// - On horizontal bed planes, the profile revolves around `+Z` through its leftmost point.
fn lathe_profile_and_origin(s: &Spline) -> (Vec<[f64; 2]>, Vec<[f64; 2]>, [f64; 3]) {
    let (mut min_u, mut max_u) = s
        .points
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
    if s.has_curves() && s.points.len() >= 3 {
        for p in curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 12) {
            min_u = min_u.min(p[0]);
            max_u = max_u.max(p[0]);
        }
    }
    if let Some(pl) = s.plane.filter(|pl| pl.v[2].abs() >= 0.15) {
        let (axis_u, mirror) = if min_u >= -1e-4 {
            (0.0, false)
        } else if max_u <= 1e-4 {
            (0.0, true)
        } else {
            (min_u, false)
        };
        let axis_xy = pl.to_plate([axis_u, 0.0], s.z);
        let mut raw: Vec<[f64; 2]> = if pl.v[2] > 0.999 {
            s.points
                .iter()
                .map(|p| {
                    let r = if mirror { (-p[0]).max(0.0) } else { (p[0] - axis_u).max(0.0) };
                    [r, pl.origin[2] + p[1]]
                })
                .collect()
        } else {
            let (ax, ay) = (axis_xy[0], axis_xy[1]);
            s.points
                .iter()
                .map(|p| {
                    let q = pl.to_plate(*p, s.z);
                    [(q[0] - ax).hypot(q[1] - ay), q[2]]
                })
                .collect()
        };
        let z0 = raw.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
        for p in &mut raw {
            p[1] -= z0;
        }
        let handles = if mirror && s.has_custom_handles() {
            s.handles.iter().map(|h| [-h[0], h[1]]).collect()
        } else {
            s.handles.clone()
        };
        return (raw, handles, [axis_xy[0], axis_xy[1], z0]);
    }
    let y0 = s.points.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
    let raw: Vec<[f64; 2]> = s.points.iter().map(|p| [(p[0] - min_u).max(0.0), p[1] - y0]).collect();
    let axis_origin = match s.plane {
        Some(pl) => pl.to_plate([min_u, y0], s.z),
        None => [min_u, y0, s.z],
    };
    (raw, s.handles.clone(), axis_origin)
}

/// `points` scaled by `k` about `about`.
fn taper_is_straight(t: [f64; 2]) -> bool {
    (t[0] - 1.0).abs() < 1e-6 && (t[1] - 1.0).abs() < 1e-6
}

fn taper_is_uniform(t: [f64; 2]) -> bool {
    (t[0] - t[1]).abs() < 1e-6
}

fn format_taper_token(t: [f64; 2]) -> String {
    if taper_is_uniform(t) {
        format!("{}", t[0])
    } else {
        format!("{}x{}", t[0], t[1])
    }
}

fn parse_taper_token(s: &str) -> Option<[f64; 2]> {
    if let Some((a, b)) = s.split_once('x') {
        let tx: f64 = a.parse().ok()?;
        let ty: f64 = b.parse().ok()?;
        Some([tx, ty])
    } else {
        let t: f64 = s.parse().ok()?;
        Some([t, t])
    }
}

fn scaled_xy(points: &[[f64; 2]], about: [f64; 2], k: [f64; 2]) -> Vec<[f64; 2]> {
    points.iter().map(|p| [about[0] + (p[0] - about[0]) * k[0], about[1] + (p[1] - about[1]) * k[1]]).collect()
}

/// `points` scaled by `[kx, ky]` and turned `twist_deg` degrees CCW about `about`.
pub fn transformed_xy(points: &[[f64; 2]], about: [f64; 2], k: [f64; 2], twist_deg: f64) -> Vec<[f64; 2]> {
    if twist_deg.abs() < 1e-9 {
        return scaled_xy(points, about, k);
    }
    let (sn, cs) = twist_deg.to_radians().sin_cos();
    points
        .iter()
        .map(|p| {
            let rx = (p[0] - about[0]) * k[0];
            let ry = (p[1] - about[1]) * k[1];
            [about[0] + rx * cs - ry * sn, about[1] + rx * sn + ry * cs]
        })
        .collect()
}

/// `points` scaled uniformly by `k` and turned `twist_deg` degrees CCW about `about`.
pub fn transformed(points: &[[f64; 2]], about: [f64; 2], k: f64, twist_deg: f64) -> Vec<[f64; 2]> {
    transformed_xy(points, about, [k, k], twist_deg)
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

fn place_at_rotate(expr: &str, at: [f64; 3], rot: [f64; 3]) -> String {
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

fn place_on_plane(expr: &str, pl: SketchPlane) -> String {
    let (at, rot) = pl.to_script_at_rotate();
    place_at_rotate(expr, at, rot)
}

/// A shape's outline as the kernel draws it exactly, where its points only approximate it: a
/// rectangle with round corners (its four corners, filleted: straight sides and true arcs) or a
/// circle. Scaled by `k` about the points' middle (a taper's), then grown by `grow` mm (a wall's
/// side; below 0: shrunk, a corner sharp once its rounding is used up). None for any other
/// spline, whose points are its outline (a polygon, a star, a sharp rectangle: exact already),
/// or a shape grown to nothing.
/// Parsed text shape metadata stored in `// shape <name>: text ...` or `text2 ...`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedTextShape {
    pub text: String,
    pub size: f64,
    pub center: [f64; 2],
    pub turn: f64,
    pub font: String,
    pub style: String,
    pub weight: u16,
    pub italic: bool,
    pub spacing: f64,
    pub line_height: f64,
    pub align: u8,
    pub kerning: bool,
    pub uppercase: bool,
}

fn unescape_text_body(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => text.push('\n'),
                Some('\\') => text.push('\\'),
                Some(other) => {
                    text.push('\\');
                    text.push(other);
                }
                None => text.push('\\'),
            }
        } else {
            text.push(c);
        }
    }
    text
}

fn pct_decode_token(tok: &str) -> String {
    if tok == "-" {
        return String::new();
    }
    let bytes = tok.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| tok.to_string())
}

/// Parse a text shape tag (`text ...` legacy or `text2 ...` full typography).
pub fn parse_text_shape(shape: &str) -> Option<ParsedTextShape> {
    if let Some(rest) = shape.strip_prefix("text2 ") {
        let mut iter = rest.splitn(14, ' ');
        let cx: f64 = iter.next()?.parse().ok()?;
        let cy: f64 = iter.next()?.parse().ok()?;
        let size: f64 = iter.next()?.parse().ok()?;
        let turn: f64 = iter.next()?.parse().ok()?;
        let spacing: f64 = iter.next()?.parse().ok()?;
        let line_height: f64 = iter.next()?.parse().ok()?;
        let align: u8 = iter.next()?.parse().ok()?;
        let weight: u16 = iter.next()?.parse().ok()?;
        let italic = iter.next()? == "1";
        let kerning = iter.next()? != "0";
        let uppercase = iter.next()? == "1";
        let font = pct_decode_token(iter.next()?);
        let style = pct_decode_token(iter.next()?);
        let raw = iter.next().unwrap_or("");
        if ![cx, cy, size, turn, spacing, line_height].iter().all(|v| v.is_finite()) || size <= 0.0 {
            return None;
        }
        return Some(ParsedTextShape {
            text: unescape_text_body(raw),
            size,
            center: [cx, cy],
            turn,
            font: if font.is_empty() { "IBM Plex Sans".to_string() } else { font },
            style: if style.is_empty() { "Regular".to_string() } else { style },
            weight: weight.clamp(100, 900),
            italic,
            spacing,
            line_height: line_height.clamp(0.4, 6.0),
            align: align.min(2),
            kerning,
            uppercase,
        });
    }
    let rest = shape.strip_prefix("text ")?;
    let mut iter = rest.splitn(6, ' ');
    let cx: f64 = iter.next()?.parse().ok()?;
    let cy: f64 = iter.next()?.parse().ok()?;
    let size: f64 = iter.next()?.parse().ok()?;
    let mono = match iter.next()? {
        "1" | "mono" | "true" => true,
        "0" | "sans" | "false" => false,
        _ => return None,
    };
    let turn: f64 = iter.next()?.parse().ok()?;
    let raw = iter.next().unwrap_or("");
    if ![cx, cy, size, turn].iter().all(|v| v.is_finite()) || size <= 0.0 {
        return None;
    }
    Some(ParsedTextShape {
        text: unescape_text_body(raw),
        size,
        center: [cx, cy],
        turn,
        font: if mono { "Liberation Mono".to_string() } else { "IBM Plex Sans".to_string() },
        style: if mono { "Regular".to_string() } else { "SemiBold".to_string() },
        weight: if mono { 400 } else { 600 },
        italic: false,
        spacing: 0.0,
        line_height: 1.6,
        align: 1,
        kerning: true,
        uppercase: false,
    })
}

fn push_text_typography_opts(t: &ParsedTextShape, opts: &mut Vec<String>) {
    if t.spacing.abs() > 1e-4 {
        opts.push(format!("spacing: {}", mm(t.spacing)));
    }
    if (t.line_height - 1.6).abs() > 1e-4 {
        opts.push(format!("line_height: {:.3}", t.line_height).trim_end_matches('0').trim_end_matches('.').to_string());
    }
    let align_sym = match t.align {
        0 => "@left",
        2 => "@right",
        _ => "@center",
    };
    opts.push(format!("align: {align_sym}"));
    if t.align != 1 {
        opts.push("valign: 0.5".to_string());
    }
    let fam = t.font.trim();
    if fam.eq_ignore_ascii_case("Liberation Mono") || fam.eq_ignore_ascii_case("mono") {
        if t.style.eq_ignore_ascii_case("Regular") && !t.italic && t.weight == 400 {
            opts.push("font: @mono".to_string());
        } else {
            opts.push(format!("font: {}", splash_string_lit(fam)));
            opts.push(format!("style: {}", splash_string_lit(&t.style)));
            opts.push(format!("weight: {}", t.weight));
            if t.italic {
                opts.push("italic: true".to_string());
            }
        }
    } else if fam.is_empty() || fam.eq_ignore_ascii_case("IBM Plex Sans") || fam.eq_ignore_ascii_case("sans") {
        if t.style.eq_ignore_ascii_case("SemiBold") && !t.italic && t.weight == 600 {
            opts.push("font: @sans".to_string());
        } else {
            opts.push(format!("font: {}", splash_string_lit("IBM Plex Sans")));
            if !t.style.is_empty() {
                opts.push(format!("style: {}", splash_string_lit(&t.style)));
            }
            opts.push(format!("weight: {}", t.weight));
            if t.italic {
                opts.push("italic: true".to_string());
            }
        }
    } else {
        opts.push(format!("font: {}", splash_string_lit(fam)));
        if !t.style.is_empty() {
            opts.push(format!("style: {}", splash_string_lit(&t.style)));
        }
        opts.push(format!("weight: {}", t.weight));
        if t.italic {
            opts.push("italic: true".to_string());
        }
    }
    if !t.kerning {
        opts.push("kerning: false".to_string());
    }
    if t.uppercase {
        opts.push("uppercase: true".to_string());
    }
}

fn splash_string_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Emit local `@xz` `m.brep.text({text: ..., size: ..., depth: <height_expr>, ...})` positioned
/// at `sp`'s local 2D centre `(center[0], base_z_expr, -center[1])` and in-plane `turn` (before
/// any `sp.plane` placement so `{edges: {top: true}}` / `{edges: {bottom: true}}` operate cleanly
/// in local upright coordinates even for 3-axis rotated text).
fn text_local_brep_expr(sp: &Spline, height_expr: &str, base_z_expr: &str) -> Option<String> {
    let t = parse_text_shape(sp.shape.as_deref()?)?;
    if t.text.trim().is_empty() {
        return None;
    }
    let mut opts = vec![
        format!("text: {}", splash_string_lit(&t.text)),
        format!("size: {}", mm(t.size)),
        format!("depth: {height_expr}"),
    ];
    push_text_typography_opts(&t, &mut opts);
    opts.push("plane: @xz".to_string());
    if base_z_expr != "0" || t.center[0].abs() > 1e-4 || t.center[1].abs() > 1e-4 {
        opts.push(format!("at: [{}, {base_z_expr}, {}]", mm(t.center[0]), mm(-t.center[1])));
    }
    if t.turn.abs() > 1e-4 {
        opts.push(format!("rotate: [0°, {}, 0°]", deg(t.turn)));
    }
    Some(format!("m.brep.text({{{}}})", opts.join(" ")))
}

/// Emit `m.brep.text({text: ..., size: ..., depth: <height_expr>, ...})` positioned on `sp`'s
/// plane, centre, `z`, and `turn`.
fn text_extrude_expr(sp: &Spline, height_val: f64, height_expr: &str) -> Option<String> {
    let t = parse_text_shape(sp.shape.as_deref()?)?;
    if t.text.trim().is_empty() {
        return None;
    }
    let z0 = if height_val < 0.0 { sp.z + height_val } else { sp.z };
    let (at, rot) = if let Some(pl) = sp.plane {
        let origin = pl.to_plate(t.center, z0);
        let (sn, cs) = t.turn.to_radians().sin_cos();
        let u = [
            pl.u[0] * cs + pl.v[0] * sn,
            pl.u[1] * cs + pl.v[1] * sn,
            pl.u[2] * cs + pl.v[2] * sn,
        ];
        let v = [
            -pl.u[0] * sn + pl.v[0] * cs,
            -pl.u[1] * sn + pl.v[1] * cs,
            -pl.u[2] * sn + pl.v[2] * cs,
        ];
        SketchPlane { origin, u, v, normal: pl.normal }.to_script_at_rotate()
    } else {
        ([t.center[0], z0, -t.center[1]], [0.0, t.turn, 0.0])
    };
    let mut opts = vec![
        format!("text: {}", splash_string_lit(&t.text)),
        format!("size: {}", mm(t.size)),
        format!("depth: {height_expr}"),
    ];
    push_text_typography_opts(&t, &mut opts);
    opts.push("plane: @xz".to_string());
    if at.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("at: [{}, {}, {}]", mm(at[0]), mm(at[1]), mm(at[2])));
    }
    if rot.iter().any(|v| v.abs() > 1e-4) {
        opts.push(format!("rotate: [{}, {}, {}]", deg(rot[0]), deg(rot[1]), deg(rot[2])));
    }
    Some(format!("m.brep.text({{{}}})", opts.join(" ")))
}

/// Emit an exact B-rep Splash expression extruding closed spline `sp` from local height `z_start`
/// by positive `height` mm (`height > 0`) in plate-origin script coordinates (Y up, Z front),
/// including `sp.plane` placement and text support. Does not rely on `HELPERS`.
pub fn extrude_brep_expr(sp: &Spline, z_start: f64, height: f64) -> Option<String> {
    if !sp.closed || sp.points.len() < 3 || !height.is_finite() || height <= 1e-4 {
        return None;
    }
    let mut sp2 = sp.clone();
    sp2.z = z_start;
    if let Some(text_expr) = text_extrude_expr(&sp2, height, &mm(height)) {
        return Some(text_expr);
    }
    let mut pts_norm = sp2.points.clone();
    let mut h_norm = sp2.handles.clone();
    normalize_closed_ccw(&mut pts_norm, &mut h_norm);
    sp2.points = pts_norm;
    sp2.handles = h_norm;
    let sk = exact_outline(&sp2, 1.0, 0.0, 0.0)
        .unwrap_or_else(|| spline_sketch_text(&sp2.points, &sp2.handles, sp2.smooth));
    let body = format!("m.brep.extrude({{sketch: {sk} plane: @xz height: {} at: [0, {}, 0]}})", mm(height), mm(z_start));
    Some(match sp2.plane {
        Some(pl) => place_on_plane(&body, pl),
        None => body,
    })
}

fn plane_same(a: Option<SketchPlane>, b: Option<SketchPlane>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(pa), Some(pb)) => {
            let eq3 = |u: [f64; 3], v: [f64; 3], tol: f64| {
                (u[0] - v[0]).abs() <= tol && (u[1] - v[1]).abs() <= tol && (u[2] - v[2]).abs() <= tol
            };
            eq3(pa.origin, pb.origin, 1e-3)
                && eq3(pa.u, pb.u, 1e-4)
                && eq3(pa.v, pb.v, 1e-4)
                && eq3(pa.normal, pb.normal, 1e-4)
        }
        _ => false,
    }
}

fn point_in_poly_2d(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        if ((yi > p[1]) != (yj > p[1]))
            && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Group closed coplanar splines into `(outer_index, hole_indices)` regions using even-odd
/// strict containment. Disjoint splines each become `(i, vec![])`; concentric annular inset rings
/// become `(outer_idx, vec![inner_idx])`.
pub fn group_coplanar_regions(splines: &[Spline]) -> Vec<(usize, Vec<usize>)> {
    let n = splines.len();
    if n <= 1 {
        return (0..n).map(|i| (i, Vec::new())).collect();
    }
    let areas: Vec<f64> = splines
        .iter()
        .map(|s| if s.closed && s.points.len() >= 3 { signed_area_2d(&s.points).abs() } else { 0.0 })
        .collect();
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut depth: Vec<usize> = vec![0; n];
    for i in 0..n {
        if areas[i] <= 1e-6 {
            continue;
        }
        let sample = splines[i].points[0];
        let mut best_parent: Option<(usize, f64)> = None;
        let mut count = 0usize;
        for j in 0..n {
            if i == j || areas[j] <= areas[i] * 1.001 {
                continue;
            }
            if (splines[i].z - splines[j].z).abs() > 1e-3 || !plane_same(splines[i].plane, splines[j].plane) {
                continue;
            }
            if point_in_poly_2d(sample, &splines[j].points) {
                count += 1;
                if best_parent.is_none_or(|(_, ba)| areas[j] < ba) {
                    best_parent = Some((j, areas[j]));
                }
            }
        }
        depth[i] = count;
        parent[i] = best_parent.map(|(j, _)| j);
    }
    let mut holes_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        if depth[i] % 2 == 1 {
            if let Some(p) = parent[i] {
                holes_of[p].push(i);
            }
        }
    }
    let mut out = Vec::new();
    for i in 0..n {
        if depth[i] % 2 == 0 {
            out.push((i, std::mem::take(&mut holes_of[i])));
        }
    }
    if out.is_empty() {
        return (0..n).map(|i| (i, Vec::new())).collect();
    }
    out
}

/// Emit an exact B-rep Splash expression extruding closed outer spline `outer` with optional
/// coplanar interior hole splines `holes` from local height `z_start` by positive `height` mm.
pub fn extrude_region_brep_expr(
    outer: &Spline,
    holes: &[&Spline],
    z_start: f64,
    height: f64,
) -> Option<String> {
    if holes.is_empty() {
        return extrude_brep_expr(outer, z_start, height);
    }
    if !outer.closed || outer.points.len() < 3 || !height.is_finite() || height <= 1e-4 {
        return None;
    }
    let sketch_of = |sp: &Spline| -> Option<String> {
        if !sp.closed || sp.points.len() < 3 {
            return None;
        }
        let mut sp2 = sp.clone();
        sp2.z = z_start;
        let mut pts_norm = sp2.points.clone();
        let mut h_norm = sp2.handles.clone();
        normalize_closed_ccw(&mut pts_norm, &mut h_norm);
        sp2.points = pts_norm;
        sp2.handles = h_norm;
        Some(
            exact_outline(&sp2, 1.0, 0.0, 0.0)
                .unwrap_or_else(|| spline_sketch_text(&sp2.points, &sp2.handles, sp2.smooth)),
        )
    };
    let mut shapes = Vec::with_capacity(1 + holes.len());
    shapes.push(sketch_of(outer)?);
    for h in holes {
        shapes.push(sketch_of(h)?);
    }
    let body = format!(
        "m.brep.extrude({{sketch: Sketch{{shapes: [{}]}} plane: @xz height: {} at: [0, {}, 0]}})",
        shapes.join(" "),
        mm(height),
        mm(z_start),
    );
    Some(match outer.plane {
        Some(pl) => place_on_plane(&body, pl),
        None => body,
    })
}

/// Proper 2D segment-segment intersection test (`(a, b)` vs `(c, d)`), returning true when they
/// cross or touch within `eps`.
fn segs_touch_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2], eps: f64) -> bool {
    seg_seg_dist_sq_2d(a, b, c, d) <= eps * eps
}

/// Ray `orig + t * dir` (`t > 0`) intersection with axis-aligned box `[u0, u1] x [v0, v1]`
/// (assuming `orig` lies strictly inside the box). Returns `(hit_point, perimeter_s)` where
/// `perimeter_s` runs CCW in `[0, 4)`: bottom `[0,1)`, right `[1,2)`, top `[2,3)`, left `[3,4)`.
fn ray_hit_box_2d(orig: [f64; 2], dir: [f64; 2], u0: f64, v0: f64, u1: f64, v1: f64) -> Option<([f64; 2], f64)> {
    let w = (u1 - u0).max(1e-9);
    let h = (v1 - v0).max(1e-9);
    let mut best_t = f64::INFINITY;
    let mut best_hit = [0.0; 2];
    let mut best_s = 0.0;
    // Right edge u = u1
    if dir[0] > 1e-12 {
        let t = (u1 - orig[0]) / dir[0];
        let v = orig[1] + t * dir[1];
        if t > 0.0 && t < best_t && v >= v0 - 1e-6 && v <= v1 + 1e-6 {
            let vc = v.clamp(v0, v1);
            best_t = t;
            best_hit = [u1, vc];
            best_s = 1.0 + (vc - v0) / h;
        }
    }
    // Left edge u = u0
    if dir[0] < -1e-12 {
        let t = (u0 - orig[0]) / dir[0];
        let v = orig[1] + t * dir[1];
        if t > 0.0 && t < best_t && v >= v0 - 1e-6 && v <= v1 + 1e-6 {
            let vc = v.clamp(v0, v1);
            best_t = t;
            best_hit = [u0, vc];
            best_s = 3.0 + (v1 - vc) / h;
        }
    }
    // Top edge v = v1
    if dir[1] > 1e-12 {
        let t = (v1 - orig[1]) / dir[1];
        let u = orig[0] + t * dir[0];
        if t > 0.0 && t < best_t && u >= u0 - 1e-6 && u <= u1 + 1e-6 {
            let uc = u.clamp(u0, u1);
            best_t = t;
            best_hit = [uc, v1];
            best_s = 2.0 + (u1 - uc) / w;
        }
    }
    // Bottom edge v = v0
    if dir[1] < -1e-12 {
        let t = (v0 - orig[1]) / dir[1];
        let u = orig[0] + t * dir[0];
        if t > 0.0 && t < best_t && u >= u0 - 1e-6 && u <= u1 + 1e-6 {
            let uc = u.clamp(u0, u1);
            best_t = t;
            best_hit = [uc, v0];
            best_s = (uc - u0) / w;
        }
    }
    best_t.is_finite().then_some((best_hit, best_s.rem_euclid(4.0)))
}

fn unit_2d(v: [f64; 2]) -> Option<[f64; 2]> {
    let l = v[0].hypot(v[1]);
    (l > 1e-9 && l.is_finite()).then(|| [v[0] / l, v[1] / l])
}

fn rot_2d(v: [f64; 2], deg: f64) -> [f64; 2] {
    let (s, c) = deg.to_radians().sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

fn signed_area_2d(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        a += p[0] * q[1] - q[0] * p[1];
    }
    0.5 * a
}

/// Build a closed 2D CCW Splash sketch expression (`Polygon{...}` or `Path{...}`) for the
/// half-space cutter bounded by open drawing object `sp` and closed around outer rectangle
/// `target_uv = ([tu0, tv0], [tu1, tv1])` in `sp`'s plane, emitting one Splash sketch expression
/// per uniform scale factor in `scales` (scaled about `[0, 0]` with guaranteed identical curve
/// count and topology across every scale — used for perspective-projected cutting lofts).
///
/// Returns `(splash_sketch_exprs, closed_polygon_2d)` where `closed_polygon_2d` is a dense CCW
/// 2D polygon approximation of the exact unscaled (`1.0`) half-space region.
pub fn open_slice_half_space_scaled(
    sp: &Spline,
    target_uv: ([f64; 2], [f64; 2]),
    scales: &[f64],
) -> Result<(Vec<String>, Vec<[f64; 2]>), String> {
    if sp.closed {
        return Err("Expected an open curve for half-space slicing.".into());
    }
    let has_h = sp.handles.len() == sp.points.len();
    let mut raw: Vec<[f64; 2]> = Vec::with_capacity(sp.points.len());
    let mut handles: Vec<[f64; 2]> = Vec::with_capacity(sp.handles.len());
    for (i, &p) in sp.points.iter().enumerate() {
        if raw.last().is_none_or(|prev| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-4) {
            raw.push(p);
            if has_h {
                handles.push(sp.handles[i]);
            }
        }
    }
    if raw.len() < 2 {
        return Err("The selected curve needs at least two distinct points to slice.".into());
    }

    // Exact circular arc shape (`arc cx cy r sweep 0 0 turn`) when non-degenerate.
    let arc_exact = sp.shape.as_deref().and_then(|s| {
        let mut it = s.split_whitespace();
        if it.next()? != "arc" {
            return None;
        }
        let w: Vec<f64> = it.map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let [cx, cy, r, sweep, _, _, turn] = w[..] else { return None };
        if r <= 1e-3 || sweep.abs() < 1.0 || sweep.abs() > 350.0 {
            return None;
        }
        let a0 = turn.to_radians();
        let am = (turn + sweep * 0.5).to_radians();
        let a1 = (turn + sweep).to_radians();
        let p0 = [cx + r * a0.cos(), cy + r * a0.sin()];
        let pm = [cx + r * am.cos(), cy + r * am.sin()];
        let p1 = [cx + r * a1.cos(), cy + r * a1.sin()];
        let sgn = sweep.signum();
        let tan_end = [-a1.sin() * sgn, a1.cos() * sgn];
        let tan_start_back = [a0.sin() * sgn, -a0.cos() * sgn];
        let steps = ((sweep.abs() / 6.0).ceil() as usize).clamp(8, 72);
        let mut pts_arc = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let a = (turn + sweep * (k as f64 / steps as f64)).to_radians();
            pts_arc.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
        Some((p0, pm, p1, tan_start_back, tan_end, pts_arc))
    });

    let sampled: Vec<[f64; 2]> = if let Some((_, _, _, _, _, ref arc_pts)) = arc_exact {
        arc_pts.clone()
    } else {
        let dense = curve_with_handles(&raw, &handles, sp.smooth, false, 16);
        let mut out = Vec::with_capacity(dense.len());
        for p in dense {
            if out.last().is_none_or(|prev: &[f64; 2]| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-4) {
                out.push(p);
            }
        }
        out
    };
    if sampled.len() < 2 {
        return Err("The selected curve is too short to slice.".into());
    }
    let total_len: f64 = sampled.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
    if total_len < 0.1 {
        return Err("The selected curve is too short to slice.".into());
    }
    for i in 0..sampled.len().saturating_sub(1) {
        for j in (i + 2)..sampled.len().saturating_sub(1) {
            if segs_touch_2d(sampled[i], sampled[i + 1], sampled[j], sampled[j + 1], 1e-3) {
                return Err("Cannot slice with a self-intersecting curve — adjust the spline so it does not cross itself.".into());
            }
        }
    }

    // Outer rectangle strictly enclosing both the target's 2D footprint and the curve.
    let (mut u0, mut v0) = (target_uv.0[0], target_uv.0[1]);
    let (mut u1, mut v1) = (target_uv.1[0], target_uv.1[1]);
    for &p in &sampled {
        u0 = u0.min(p[0]);
        v0 = v0.min(p[1]);
        u1 = u1.max(p[0]);
        v1 = v1.max(p[1]);
    }
    let diag = (u1 - u0).hypot(v1 - v0);
    let pad = (diag * 0.75 + 25.0).max(30.0);
    let (bu0, bv0, bu1, bv1) = (u0 - pad, v0 - pad, u1 + pad, v1 + pad);

    let p_start = sampled[0];
    let p_end = *sampled.last().unwrap();
    let mid = [
        sampled.iter().map(|p| p[0]).sum::<f64>() / sampled.len() as f64,
        sampled.iter().map(|p| p[1]).sum::<f64>() / sampled.len() as f64,
    ];
    let chord = unit_2d([p_end[0] - p_start[0], p_end[1] - p_start[1]]).unwrap_or([1.0, 0.0]);
    let (tan_start_back, tan_end) = if let Some((_, _, _, ts, te, _)) = &arc_exact {
        (*ts, *te)
    } else {
        let te = unit_2d([p_end[0] - sampled[sampled.len() - 2][0], p_end[1] - sampled[sampled.len() - 2][1]]).unwrap_or(chord);
        let ts = unit_2d([p_start[0] - sampled[1][0], p_start[1] - sampled[1][1]]).unwrap_or([-chord[0], -chord[1]]);
        (ts, te)
    };

    // Check ray (origin -> hit) avoids intersecting the sampled curve and doesn't fold back onto
    // its adjacent endpoint segment.
    let ray_clear = |origin: [f64; 2], hit: [f64; 2], dir: [f64; 2], is_end: bool| -> bool {
        let adj_away = if is_end {
            unit_2d([sampled[sampled.len() - 2][0] - p_end[0], sampled[sampled.len() - 2][1] - p_end[1]])
        } else {
            unit_2d([sampled[1][0] - p_start[0], sampled[1][1] - p_start[1]])
        };
        if let Some(a) = adj_away {
            // Never fold back within ~10 deg of the curve itself.
            if dir[0] * a[0] + dir[1] * a[1] > 0.985 {
                return false;
            }
        }
        let skip = if is_end { sampled.len() - 2 } else { 0 };
        for i in 0..sampled.len() - 1 {
            if i == skip {
                continue;
            }
            if segs_touch_2d(origin, hit, sampled[i], sampled[i + 1], 1e-2) {
                return false;
            }
        }
        true
    };

    let build_candidates = |primary: [f64; 2], fallback: [f64; 2], radial: Option<[f64; 2]>| -> Vec<[f64; 2]> {
        let mut dirs = vec![primary, fallback];
        if let Some(r) = radial {
            dirs.push(r);
        }
        for deg in [15.0, -15.0, 30.0, -30.0, 45.0, -45.0, 60.0, -60.0, 90.0, -90.0, 120.0, -120.0, 150.0, -150.0] {
            dirs.push(rot_2d(primary, deg));
            dirs.push(rot_2d(fallback, deg));
        }
        dirs
    };

    let end_dirs = build_candidates(tan_end, chord, unit_2d([p_end[0] - mid[0], p_end[1] - mid[1]]));
    let start_dirs = build_candidates(tan_start_back, [-chord[0], -chord[1]], unit_2d([p_start[0] - mid[0], p_start[1] - mid[1]]));

    let mut chosen: Option<([f64; 2], f64, [f64; 2], f64)> = None;
    'search: for &de in &end_dirs {
        let Some((exit_e, s_e)) = ray_hit_box_2d(p_end, de, bu0, bv0, bu1, bv1) else { continue };
        if !ray_clear(p_end, exit_e, de, true) {
            continue;
        }
        for &ds in &start_dirs {
            let Some((exit_s, s_s)) = ray_hit_box_2d(p_start, ds, bu0, bv0, bu1, bv1) else { continue };
            if !ray_clear(p_start, exit_s, ds, false) {
                continue;
            }
            if (exit_e[0] - exit_s[0]).hypot(exit_e[1] - exit_s[1]) < 1.0 {
                continue;
            }
            if segs_touch_2d(p_end, exit_e, p_start, exit_s, 1e-2) {
                continue;
            }
            chosen = Some((exit_e, s_e, exit_s, s_s));
            break 'search;
        }
    }
    let Some((exit_end, s_end, exit_start, s_start)) = chosen else {
        return Err("Could not extend the open curve cleanly across the object — try simplifying or straightening its ends.".into());
    };

    // Walk CCW around B's boundary from s_end to s_start.
    let box_corners = [[bu0, bv0], [bu1, bv0], [bu1, bv1], [bu0, bv1]];
    let delta_s = (s_start - s_end).rem_euclid(4.0);
    let mut corners_ccw: Vec<[f64; 2]> = Vec::new();
    let first_k = (s_end.floor() as i32) + 1;
    for step in 0..4 {
        let k = first_k + step;
        let advance = (k as f64) - s_end;
        if advance > 1e-6 && advance < delta_s - 1e-6 {
            let corner = box_corners[(k.rem_euclid(4)) as usize];
            if (corner[0] - exit_end[0]).hypot(corner[1] - exit_end[1]) > 1e-3
                && (corner[0] - exit_start[0]).hypot(corner[1] - exit_start[1]) > 1e-3
            {
                corners_ccw.push(corner);
            }
        }
    }

    // Build dense 2D polygon approximation and verify positive CCW area.
    let mut poly = sampled.clone();
    let push_pt = |list: &mut Vec<[f64; 2]>, p: [f64; 2]| {
        if list.last().is_none_or(|prev| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-4) {
            list.push(p);
        }
    };
    push_pt(&mut poly, exit_end);
    for &c in &corners_ccw {
        push_pt(&mut poly, c);
    }
    push_pt(&mut poly, exit_start);
    if poly.len() > 2 && (poly[0][0] - poly.last().unwrap()[0]).hypot(poly[0][1] - poly.last().unwrap()[1]) < 1e-4 {
        poly.pop();
    }
    if signed_area_2d(&poly) <= 1e-3 {
        return Err("Could not construct a valid half-space from this curve.".into());
    }

    let sc = |p: [f64; 2], k: f64| [p[0] * k, p[1] * k];

    // Pure 2-point straight line: collinear exit_start -> raw[0] -> raw[1] -> exit_end collapses
    // into one crisp straight edge on the cutting plane (zero extra seam vertices).
    if arc_exact.is_none() && raw.len() == 2 {
        let v01 = [raw[1][0] - raw[0][0], raw[1][1] - raw[0][1]];
        let l01 = v01[0].hypot(v01[1]).max(1e-9);
        let c1 = ((exit_end[0] - raw[0][0]) * v01[1] - (exit_end[1] - raw[0][1]) * v01[0]).abs() / l01;
        let c2 = ((exit_start[0] - raw[0][0]) * v01[1] - (exit_start[1] - raw[0][1]) * v01[0]).abs() / l01;
        if c1 < 1e-3 && c2 < 1e-3 {
            let mut quad = Vec::with_capacity(2 + corners_ccw.len());
            quad.push(exit_start);
            quad.push(exit_end);
            quad.extend_from_slice(&corners_ccw);
            let exprs = scales
                .iter()
                .map(|&k| {
                    let qk: Vec<[f64; 2]> = quad.iter().map(|&p| sc(p, k)).collect();
                    format!("Polygon{{points: [{}]}}", pts(&qk))
                })
                .collect();
            return Ok((exprs, poly));
        }
    }

    let base_start_pt = arc_exact.as_ref().map_or(raw[0], |(p0, _, _, _, _, _)| *p0);
    let has_end_ext = (exit_end[0] - p_end[0]).hypot(exit_end[1] - p_end[1]) > 1e-3;
    let has_start_ext = (exit_start[0] - base_start_pt[0]).hypot(exit_start[1] - base_start_pt[1]) > 1e-3;
    let custom = has_custom_handles(&handles, sp.smooth);

    let mut exprs = Vec::with_capacity(scales.len());
    for &k in scales {
        let mut segs: Vec<String> = Vec::new();
        let start_pt = if let Some((p0, pm, p1, _, _, _)) = &arc_exact {
            let pmk = sc(*pm, k);
            let p1k = sc(*p1, k);
            segs.push(format!(
                "ArcTo{{through: [{}, {}] to: [{}, {}]}}",
                mm4(pmk[0]), mm4(pmk[1]), mm4(p1k[0]), mm4(p1k[1])
            ));
            sc(*p0, k)
        } else {
            let raw_k: Vec<[f64; 2]> = raw.iter().map(|&p| sc(p, k)).collect();
            push_open_curve_segs(&mut segs, &raw_k, &handles, sp.smooth, custom, false);
            raw_k[0]
        };
        if has_end_ext {
            let ek = sc(exit_end, k);
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm4(ek[0]), mm4(ek[1])));
        }
        for &c in &corners_ccw {
            let ck = sc(c, k);
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm4(ck[0]), mm4(ck[1])));
        }
        let sk = sc(exit_start, k);
        segs.push(format!("LineTo{{to: [{}, {}]}}", mm4(sk[0]), mm4(sk[1])));
        if has_start_ext {
            segs.push(format!("LineTo{{to: [{}, {}]}}", mm4(start_pt[0]), mm4(start_pt[1])));
        }
        exprs.push(format!(
            "Path{{from: [{}, {}] segs: [{}]}}",
            mm4(start_pt[0]), mm4(start_pt[1]), segs.join(" ")
        ));
    }
    Ok((exprs, poly))
}

/// `target_uv = ([tu0, tv0], [tu1, tv1])` in `sp`'s plane.
///
/// Returns `(splash_sketch_expr, closed_polygon_2d)` where `closed_polygon_2d` is a dense CCW
/// 2D polygon approximation of the exact half-space region.
pub fn open_slice_half_space(
    sp: &Spline,
    target_uv: ([f64; 2], [f64; 2]),
) -> Result<(String, Vec<[f64; 2]>), String> {
    let (mut exprs, poly) = open_slice_half_space_scaled(sp, target_uv, &[1.0])?;
    Ok((exprs.pop().unwrap(), poly))
}

/// Build a closed 2D CCW Splash sketch expression (or `None` sketch with `Some(text_expr)` for
/// text shapes) plus a dense 2D polygon approximation of closed drawing object `sp` in `sp`'s plane.
pub fn closed_slice_sketch(sp: &Spline) -> Result<(String, Vec<[f64; 2]>), String> {
    if !sp.closed || sp.points.len() < 3 {
        return Err("Expected a closed drawing shape with at least three points.".into());
    }
    let mut sp2 = sp.clone();
    let mut pts_norm = sp2.points.clone();
    let mut h_norm = sp2.handles.clone();
    normalize_closed_ccw(&mut pts_norm, &mut h_norm);
    sp2.points = pts_norm;
    sp2.handles = h_norm;
    let sk = exact_outline(&sp2, 1.0, 0.0, 0.0)
        .unwrap_or_else(|| spline_sketch_text(&sp2.points, &sp2.handles, sp2.smooth));
    let poly = curve_with_handles(&sp2.points, &sp2.handles, sp2.smooth, true, 16);
    if poly.len() < 3 || signed_area_2d(&poly).abs() < 1e-4 {
        return Err("The selected closed shape has zero area.".into());
    }
    Ok((sk, poly))
}

/// Emit `m.text(...)` for a text spline shifted relative to `origin_plate` from `w_lo` by positive
/// `height` mm along `sp`'s plane normal. Returns `None` if `sp` is not a text shape.
pub fn text_slice_body_expr(sp: &Spline, origin_plate: [f64; 3], w_lo: f64, height: f64) -> Option<String> {
    let mut sp2 = sp.clone();
    sp2.z = w_lo;
    if let Some(mut pl) = sp2.plane {
        pl.origin = [
            pl.origin[0] - origin_plate[0],
            pl.origin[1] - origin_plate[1],
            pl.origin[2] - origin_plate[2],
        ];
        sp2.plane = Some(pl);
    } else {
        sp2.plane = Some(SketchPlane {
            origin: [-origin_plate[0], -origin_plate[1], -origin_plate[2]],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        });
    }
    text_extrude_expr(&sp2, height, &mm(height))
}

fn exact_outline(sp: &Spline, k: f64, grow: f64, twist_deg: f64) -> Option<String> {
    let w: Vec<f64> = sp.shape.as_ref()?.split_whitespace().skip(1).map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let kind = sp.shape.as_ref()?.split_whitespace().next()?;
    let [cx, cy, sx, sy, corner, _sides, turn] = w[..] else { return None };
    let c = sp.centre();
    let at = [c[0] + (cx - c[0]) * k, c[1] + (cy - c[1]) * k];
    match kind {
        "circle" if sy <= 1e-6 || (sx.abs() - sy.abs()).abs() <= 1e-4 * sx.abs().max(sy.abs()).max(1.0) => {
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

/// Sample a sketch spline's 2D rail densely enough that `m.brep.sweep`'s centripetal C2 cubic
/// B-spline closely follows the exact curve drawn in the viewport (`curve_with_handles`), including
/// uneven-span smooth splines, custom tangent handles, and mixed straight+curved spans.
fn sweep_path_points(path: &Spline) -> Vec<[f64; 2]> {
    let n = path.points.len();
    if n < 2 {
        return path.points.clone();
    }
    let custom = path.has_custom_handles();
    // 2-point straight segment: keep exact 2-point line segment.
    if !path.closed && n == 2 && !custom {
        return path.points.clone();
    }
    // Parametric spirals are already densely sampled uniformly in turn angle; preserve their
    // exact sample cadence so `spiral_height()` rises linearly with turn angle.
    if !custom && path.shape.as_deref().is_some_and(|s| s.starts_with("spiral ")) {
        return path.points.clone();
    }
    if !path.smooth && !custom {
        return path.edges();
    }
    let spans = if path.closed { n } else { n - 1 };
    if !custom && spans >= 32 {
        let mut pts = path.points.clone();
        if path.closed && pts.len() >= 3 {
            pts.push(pts[0]);
        }
        return pts;
    }
    if !has_curves(n, &path.handles, path.smooth) {
        return path.edges();
    }
    // Distribute ~48 samples across spans proportionally to each span's chord length so adjacent
    // long and short spans keep uniform sample spacing across anchors (preventing C2 cubic
    // interpolation overshoot when a long span meets a short tight turn).
    let span_lens: Vec<f64> = (0..spans)
        .map(|i| {
            let a = path.points[i];
            let b = path.points[(i + 1) % n];
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .collect();
    let total_len: f64 = span_lens.iter().sum::<f64>().max(1e-9);
    let target_total: f64 = if !custom && spans >= 16 { (spans * 2) as f64 } else { 64.0 };
    let min_per: usize = if !custom && spans >= 16 { 2 } else { 4 };
    let max_per: usize = 32;
    let span_steps: Vec<usize> = span_lens
        .iter()
        .map(|&l| ((l / total_len) * target_total).round() as usize)
        .map(|k| k.clamp(min_per, max_per))
        .collect();
    let tangents: Vec<([f64; 2], [f64; 2])> = (0..n)
        .map(|i| vertex_tangents(&path.points, &path.handles, path.smooth, path.closed, i))
        .collect();
    let total_steps: usize = span_steps.iter().sum();
    let mut out = Vec::with_capacity(total_steps + 1);
    for i in 0..spans {
        let per = span_steps[i];
        let i1 = (i + 1) % n;
        let p1 = path.points[i];
        let p2 = path.points[i1];
        let h1 = vertex_handle(&path.handles, i, path.smooth);
        let h2 = vertex_handle(&path.handles, i1, path.smooth);
        if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
            // Subdivide straight spans inside mixed-handle splines so C2 sweep interpolation
            // stays tight along the straight segment instead of bowing.
            for k in 0..per {
                let t = k as f64 / per as f64;
                out.push([p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t]);
            }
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
    out.push(if path.closed { path.points[0] } else { path.points[n - 1] });
    out
}

/// Remove consecutive near-duplicate 3D sweep waypoints (which would fail `ops::sweep`'s
/// non-zero step guard after `mm()` rounding), always preserving exact start/end endpoints.
fn dedup_sweep_way_3d(pts: Vec<[f64; 3]>, closed: bool) -> Vec<[f64; 3]> {
    if pts.len() <= 2 {
        return pts;
    }
    const MIN_STEP_SQ: f64 = 5e-3 * 5e-3;
    let dist_sq = |a: [f64; 3], b: [f64; 3]| {
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
    };
    let last = *pts.last().unwrap();
    let mut out = Vec::with_capacity(pts.len());
    out.push(pts[0]);
    for &p in &pts[1..pts.len() - 1] {
        if dist_sq(*out.last().unwrap(), p) >= MIN_STEP_SQ {
            out.push(p);
        }
    }
    let end_pt = if closed { pts[0] } else { last };
    while out.len() > 1 && dist_sq(*out.last().unwrap(), end_pt) < MIN_STEP_SQ {
        out.pop();
    }
    out.push(end_pt);
    out
}

/// Centered 2D Splash sketch expression for a sweep profile, using exact analytical primitives
/// (`Circle`, filleted `Polygon`) when applicable so circular profiles sweep cleanly.
fn sweep_profile_sketch(p: &Spline, local: &[[f64; 2]]) -> String {
    if !p.has_custom_handles() {
        if let Some(sh) = p.shape.as_deref() {
            let mut it = sh.split_whitespace();
            if let Some(kind) = it.next() {
                if let Some(w) = it.map(|v| v.parse::<f64>().ok()).collect::<Option<Vec<f64>>>() {
                    if let [_, _, sx, sy, corner, _sides, turn] = w[..] {
                        match kind {
                            "circle" if sy <= 1e-6 || (sx.abs() - sy.abs()).abs() <= 1e-4 * sx.abs().max(sy.abs()).max(1.0) => {
                                let r = sx.abs();
                                if r > 1e-6 {
                                    return format!("Circle{{radius: {}}}", mm(r));
                                }
                            }
                            "rect" if corner > 1e-6 => {
                                let (hw, hh) = (sx.abs() * 0.5, sy.abs() * 0.5);
                                if hw > 1e-6 && hh > 1e-6 {
                                    let r = corner.min(hw).min(hh).min(hw.min(hh) * 0.999);
                                    let (sn, cs) = turn.to_radians().sin_cos();
                                    let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
                                        .map(|q| [q[0] * cs - q[1] * sn, q[0] * sn + q[1] * cs]);
                                    return format!("Polygon{{points: [{}] fillet: {}}}", pts(&corners), mm(r));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    spline_sketch_text(local, &p.handles, p.smooth)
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

    /// Signed 3D rise (mm along the sketch plane normal) if this spline is a 3D spiral
    /// (`// shape <name>: spiral cx cy outer inner turns sides turn <height>`).
    pub fn spiral_height(&self) -> f64 {
        let Some(text) = self.shape.as_deref() else { return 0.0 };
        let mut w = text.split_whitespace();
        if w.next() != Some("spiral") {
            return 0.0;
        }
        w.nth(7).and_then(|tok| tok.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0)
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
            Make::Extrude { of: s, .. } | Make::Lathe { of: s, .. } => vec![s.as_str()],
            Make::ExtrudeRegion { .. } => Vec::new(),
            Make::Wall { of, rim, .. } => vec![of.as_str(), rim.as_str()],
            Make::Sweep { profile, path, .. } => vec![profile.as_str(), path.as_str()],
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
            Make::Loft { of, wall, .. } => {
                if let Some(w) = wall {
                    if !w.thickness.is_finite() || w.thickness <= 0.0 {
                        return Err("Loft: wall thickness must be above zero".into());
                    }
                }
                let of = of.iter().map(|n| get(n)).collect::<Result<Vec<_>, _>>()?;
                if of.len() < 2 {
                    return Err("Loft: select two splines at least".into());
                }
                let all_closed = of.iter().all(|s| s.closed);
                let all_open = of.iter().all(|s| !s.closed);
                if !all_closed && !all_open {
                    return Err("Loft: select either all closed splines or all open splines".into());
                }
                let min_pts = if all_closed { 3 } else { 2 };
                for s in &of {
                    let mut p = s.points.clone();
                    let mut h = s.handles.clone();
                    if all_closed {
                        dedup_ring_with_handles(&mut p, &mut h);
                    } else {
                        dedup_open_with_handles(&mut p, &mut h);
                    }
                    if p.len() < min_pts {
                        return Err("Loft: each spline needs enough points".into());
                    }
                }
                if Self::loft_sections_parallel(&of) {
                    let base_plane = of[0].plane;
                    let mut heights: Vec<f64> = of
                        .iter()
                        .map(|s| Self::loft_section_in_plane(s, base_plane).1)
                        .collect();
                    heights.sort_by(|a, b| a.total_cmp(b));
                    let coplanar_open = all_open && of.len() == 2 && (heights[0] - heights[1]).abs() < 1e-4;
                    if !coplanar_open && heights.windows(2).any(|w| (w[0] - w[1]).abs() < 1e-4) {
                        return Err("Loft: move one spline to a different height along the plane normal (or select two open splines to span a flat sheet)".into());
                    }
                } else {
                    // Non-parallel 3D multi-plane loft: verify sections do not collapse to one point.
                    let centers: Vec<[f64; 3]> = of.iter().map(|s| s.point_3d(s.centre(), 0.0)).collect();
                    let mut max_d2 = 0.0_f64;
                    for i in 0..centers.len() {
                        for j in i + 1..centers.len() {
                            max_d2 = max_d2.max(dist3_sq(centers[i], centers[j]));
                        }
                    }
                    if max_d2 < 1e-4 {
                        return Err("Loft: move one spline away from the other in 3D space so their sections do not overlap at the same center".into());
                    }
                }
            }
            Make::Extrude { of: s, height: h, taper, twist, .. } => {
                let sp = get(s)?;
                if !sp.closed {
                    return Err("Extrude: the spline must be closed".into());
                }
                if let Some(sh) = sp.shape.as_deref() {
                    if let Some(t) = parse_text_shape(sh) {
                        if t.text.trim().is_empty() {
                            return Err("Extrude: enter at least one character of text".into());
                        }
                        if t.size <= 0.0 {
                            return Err("Extrude: text size must be above zero".into());
                        }
                    }
                }
                if !h.is_finite() || h.abs() < 0.05 {
                    return Err("Extrude: the height must be non-zero".into());
                }
                if !taper[0].is_finite() || !taper[1].is_finite() || taper[0] <= 0.0 || taper[1] <= 0.0 {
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
                if !height.is_finite() || height.abs() < 0.05 {
                    return Err("Extrude: the height must be non-zero".into());
                }
                if !taper[0].is_finite() || !taper[1].is_finite() || taper[0] <= 0.0 || taper[1] <= 0.0 {
                    return Err("Extrude: the taper must be above zero".into());
                }
                if !twist.is_finite() {
                    return Err("Extrude: the rotation angle must be finite".into());
                }
            }
            Make::Wall { of, height, thickness, .. } => {
                let sp = get(of)?;
                let min_pts = if sp.closed { 3 } else { 2 };
                if sp.points.len() < min_pts {
                    return Err("A sheet or wall needs at least two points".into());
                }
                if !height.is_finite() || height.abs() < 0.05 || !thickness.is_finite() || *thickness <= 0.0 {
                    return Err("A sheet or wall needs a non-zero height and a thickness above zero".into());
                }
            }
            Make::Lathe { of: s, .. } => {
                if get(s)?.points.len() < 2 {
                    return Err("Lathe: the spline needs two points at least".into());
                }
            }
            Make::Sweep { profile, path, .. } => {
                if profile == path {
                    return Err("Sweep: profile and rail must be two different curves".into());
                }
                let prof = get(profile)?;
                if !prof.closed || prof.points.len() < 3 {
                    return Err("Sweep: its profile must be a closed shape or spline".into());
                }
                let rail = get(path)?;
                let min_pts = if rail.closed { 3 } else { 2 };
                if rail.points.len() < min_pts {
                    return Err("Sweep: its rail needs at least two points".into());
                }
            }
        }
        Ok(())
    }

    /// Whether all loft splines share parallel workplane normals (within ~2.5°).
    fn loft_sections_parallel(of: &[&Spline]) -> bool {
        let Some(first) = of.first() else { return true };
        let base_n = first.plane_frame().normal;
        of.iter().all(|s| dot3(base_n, s.plane_frame().normal).abs() >= 0.999)
    }

    /// The off-axis 3D sketch plane of `make`, if its defining spline(s) lie on one and its
    /// builder emits local `@xz` geometry. (`Make::Lathe` builds in the `@xy` revolve plane and
    /// applies [`place_lathe_on_plane`] directly inside [`Self::builder`]; `Make::Sweep` and
    /// non-parallel 3D lofts place their 3D path / sections directly in script coordinates.)
    fn solid_plane(&self, make: &Make) -> Option<SketchPlane> {
        match make {
            Make::Loft { of, .. } => {
                let secs: Vec<&Spline> = of.iter().filter_map(|n| self.spline(n)).collect();
                if Self::loft_sections_parallel(&secs) {
                    secs.first().and_then(|s| s.plane)
                } else {
                    None
                }
            }
            Make::Extrude { of, .. } | Make::Wall { of, .. } => self.spline(of).and_then(|s| s.plane),
            Make::Lathe { .. } | Make::ExtrudeRegion { .. } | Make::Sweep { .. } => None,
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
            (None, Some(sp)) => {
                let pts: Vec<[f64; 2]> = s.points.iter().map(|&p| {
                    let q = sp.to_plate(p, s.z);
                    [q[0], q[1]]
                }).collect();
                let z = sp.to_plate([0.0, 0.0], s.z)[2];
                (pts, z)
            }
            _ => (s.points.clone(), s.z),
        }
    }

    /// The builder of `make` (about the bed's origin, the script frame: Y up, Z toward the bed's
    /// front).
    fn builder(&self, make: &Make) -> String {
        match make {
            // Matching rounded rects keep exact analytical arcs, matching straight polygons keep
            // crisp corners, matching smooth splines keep their control loops, mixed shapes
            // resample cleanly with 3D seam alignment, open splines loft as uniform 4-curve
            // ribbons, and non-parallel 3D planes loft directly on their own 3D frames.
            Make::Loft { of, wall, .. } => {
                struct LoftSec<'a> {
                    sp: &'a Spline,
                    pts: Vec<[f64; 2]>,
                    handles: Vec<[f64; 2]>,
                    /// Parallel-mode scalar offset along `base_plane` normal.
                    z: f64,
                    /// Optional explicit 3D frame in plate mm `(origin, u, v)` for non-parallel lofts.
                    plate_frame: Option<([f64; 3], [f64; 3], [f64; 3])>,
                    /// True when `u` was negated relative to `sp.plane_frame()` so `u × v` aligns
                    /// with the loft progression.
                    flipped_u: bool,
                }
                impl<'a> LoftSec<'a> {
                    fn to_3d(&self, p: [f64; 2]) -> [f64; 3] {
                        match self.plate_frame {
                            Some((o, u, v)) => [
                                o[0] + u[0] * p[0] + v[0] * p[1],
                                o[1] + u[1] * p[0] + v[1] * p[1],
                                o[2] + u[2] * p[0] + v[2] * p[1],
                            ],
                            None => [p[0], p[1], self.z],
                        }
                    }
                    fn emit_section(&self, sketch_expr: &str) -> String {
                        match self.plate_frame {
                            Some((o, u, v)) => {
                                let os = plate_to_script(o);
                                let us = plate_to_script(u);
                                let vs = plate_to_script(v);
                                format!(
                                    "Section{{sketch: {sketch_expr} origin: [{}, {}, {}] u: {} v: {}}}",
                                    mm(os[0]),
                                    mm(os[1]),
                                    mm(os[2]),
                                    fmt_unit3(us),
                                    fmt_unit3(vs),
                                )
                            }
                            None => format!("Section{{sketch: {sketch_expr} at: {}}}", mm(self.z)),
                        }
                    }
                }

                let raw_secs: Vec<&Spline> = of.iter().filter_map(|n| self.spline(n)).collect();
                if raw_secs.len() < 2 {
                    return String::new();
                }
                let parallel = Self::loft_sections_parallel(&raw_secs);
                let base_plane = if parallel { raw_secs[0].plane } else { None };
                let mut secs: Vec<LoftSec<'_>> = if parallel {
                    let mut list: Vec<LoftSec<'_>> = raw_secs
                        .into_iter()
                        .map(|s| {
                            let (mut pts, z) = Self::loft_section_in_plane(s, base_plane);
                            let mut handles = s.handles.clone();
                            if s.closed {
                                dedup_ring_with_handles(&mut pts, &mut handles);
                                normalize_closed_ccw(&mut pts, &mut handles);
                            } else {
                                dedup_open_with_handles(&mut pts, &mut handles);
                            }
                            LoftSec { sp: s, pts, handles, z, plate_frame: None, flipped_u: false }
                        })
                        .collect();
                    list.sort_by(|a, b| a.z.total_cmp(&b.z));
                    list
                } else {
                    // Order non-parallel sections along their 3D centroid progression (for 2
                    // sections keep selected order; for 3+ sort along the widest pair axis).
                    let mut ordered: Vec<(&Spline, [f64; 3])> = raw_secs
                        .into_iter()
                        .map(|s| (s, s.point_3d(s.centre(), 0.0)))
                        .collect();
                    if ordered.len() > 2 {
                        let mut best = (0usize, 1usize, -1.0_f64);
                        for i in 0..ordered.len() {
                            for j in i + 1..ordered.len() {
                                let d2 = dist3_sq(ordered[i].1, ordered[j].1);
                                if d2 > best.2 {
                                    best = (i, j, d2);
                                }
                            }
                        }
                        let a = ordered[best.0].1;
                        let b = ordered[best.1].1;
                        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                        let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-9);
                        let axis = [d[0] / dl, d[1] / dl, d[2] / dl];
                        ordered.sort_by(|x, y| dot3(x.1, axis).total_cmp(&dot3(y.1, axis)));
                    }
                    let centers: Vec<[f64; 3]> = ordered.iter().map(|(_, c)| *c).collect();
                    let mut list = Vec::with_capacity(ordered.len());
                    let mut prev_oriented_n: Option<[f64; 3]> = None;
                    for (i, (s, _)) in ordered.into_iter().enumerate() {
                        let pl = s.plane_frame();
                        let prog = if i == 0 {
                            [centers[1][0] - centers[0][0], centers[1][1] - centers[0][1], centers[1][2] - centers[0][2]]
                        } else if i + 1 == centers.len() {
                            [centers[i][0] - centers[i - 1][0], centers[i][1] - centers[i - 1][1], centers[i][2] - centers[i - 1][2]]
                        } else {
                            [centers[i + 1][0] - centers[i - 1][0], centers[i + 1][1] - centers[i - 1][1], centers[i + 1][2] - centers[i - 1][2]]
                        };
                        let pl_len = (prog[0] * prog[0] + prog[1] * prog[1] + prog[2] * prog[2]).sqrt();
                        let align_dir = if pl_len > 1e-6 {
                            let u_prog = [prog[0] / pl_len, prog[1] / pl_len, prog[2] / pl_len];
                            if dot3(pl.normal, u_prog).abs() >= 1e-3 {
                                u_prog
                            } else {
                                prev_oriented_n.unwrap_or(pl.normal)
                            }
                        } else {
                            prev_oriented_n.unwrap_or(pl.normal)
                        };
                        let flipped_u = dot3(pl.normal, align_dir) < 0.0;
                        let u = if flipped_u { [-pl.u[0], -pl.u[1], -pl.u[2]] } else { pl.u };
                        let v = pl.v;
                        let oriented_n = if flipped_u { [-pl.normal[0], -pl.normal[1], -pl.normal[2]] } else { pl.normal };
                        prev_oriented_n = Some(oriented_n);
                        let origin = pl.to_plate([0.0, 0.0], s.z);
                        let mut pts = if flipped_u {
                            s.points.iter().map(|p| [-p[0], p[1]]).collect()
                        } else {
                            s.points.clone()
                        };
                        let mut handles = s.handles.clone();
                        if flipped_u {
                            for h in &mut handles {
                                h[0] = -h[0];
                            }
                        }
                        if s.closed {
                            dedup_ring_with_handles(&mut pts, &mut handles);
                            normalize_closed_ccw(&mut pts, &mut handles);
                        } else {
                            dedup_open_with_handles(&mut pts, &mut handles);
                        }
                        list.push(LoftSec {
                            sp: s,
                            pts,
                            handles,
                            z: 0.0,
                            plate_frame: Some((origin, u, v)),
                            flipped_u,
                        });
                    }
                    list
                };

                let all_open = secs.iter().all(|sec| !sec.sp.closed);
                if all_open {
                    let wall_t = wall.map_or(SHEET, |w| if w.sheet { SHEET } else { w.thickness });
                    let wall_out = wall.map_or(true, |w| w.outward);
                    if parallel && secs.len() == 2 && (secs[0].z - secs[1].z).abs() < 1e-4 {
                        let sk = coplanar_open_loft_sketch(secs[0].sp, &secs[0].pts, secs[1].sp, &secs[1].pts);
                        return format!("m.brep.extrude({{sketch: {sk} plane: @xz height: {} at: [0, {}, 0]}})", mm(wall_t), mm(secs[0].z));
                    }
                    // Align consecutive open spline directions in 3D space so the loft ribbon
                    // never twists 180° when two splines were drawn in opposite directions.
                    for i in 1..secs.len() {
                        let p0 = secs[i - 1].to_3d(secs[i - 1].pts[0]);
                        let p1 = secs[i - 1].to_3d(*secs[i - 1].pts.last().unwrap());
                        let q0 = secs[i].to_3d(secs[i].pts[0]);
                        let q1 = secs[i].to_3d(*secs[i].pts.last().unwrap());
                        let same = dist3_sq(p0, q0).sqrt() + dist3_sq(p1, q1).sqrt();
                        let opp = dist3_sq(p0, q1).sqrt() + dist3_sq(p1, q0).sqrt();
                        if opp < same {
                            secs[i].pts.reverse();
                            if secs[i].handles.len() == secs[i].pts.len() {
                                secs[i].handles.reverse();
                                for h in &mut secs[i].handles {
                                    h[0] = -h[0];
                                }
                            }
                        }
                    }
                    // Keep 3D ribbon offset side consistent across non-parallel planes.
                    let first_signed_t = if wall_out { wall_t } else { -wall_t };
                    let mut prev_off_3d: Option<[f64; 3]> = None;
                    let mut sections: Vec<String> = Vec::with_capacity(secs.len());
                    for sec in &secs {
                        let n2 = open_outward_normal(&sec.pts, 0);
                        let p_a = sec.to_3d([0.0, 0.0]);
                        let p_b = sec.to_3d(n2);
                        let off_3d = [p_b[0] - p_a[0], p_b[1] - p_a[1], p_b[2] - p_a[2]];
                        let signed_t = if let Some(prev) = prev_off_3d {
                            if dot3(prev, off_3d) < 0.0 { -wall_t } else { wall_t }
                        } else {
                            first_signed_t
                        };
                        let eff_off = if signed_t < 0.0 { [-off_3d[0], -off_3d[1], -off_3d[2]] } else { off_3d };
                        prev_off_3d = Some(eff_off);
                        let sk = open_loft_ribbon_sketch_text(&sec.pts, &sec.handles, sec.sp.smooth, signed_t);
                        sections.push(sec.emit_section(&sk));
                    }
                    return format!("m.brep.loft({{sections: [{}] plane: @xz}})", sections.join("\n    "));
                }

                // Closed hollow sheet/wall loft: subtract an end-extended inner loft from the outer loft.
                if let Some(w) = wall {
                    let t = if w.sheet { SHEET } else { w.thickness };
                    let d = if w.outward { t } else { -t };
                    let all_straight = secs.iter().all(|sec| !sec.sp.has_curves());
                    let all_same_len = secs[0].pts.len() >= 3 && secs.iter().all(|sec| sec.pts.len() == secs[0].pts.len());
                    let straight_poly = all_straight && all_same_len;
                    let mut outer_rings: Vec<Vec<[f64; 2]>> = Vec::with_capacity(secs.len());
                    let mut inner_rings: Vec<Vec<[f64; 2]>> = Vec::with_capacity(secs.len());
                    for sec in &secs {
                        let (mut own, mut grown) = if straight_poly {
                            (sec.pts.clone(), offset_points(&sec.pts, &sec.handles, false, d))
                        } else {
                            let own_raw = resample(&curve_with_handles(&sec.pts, &sec.handles, sec.sp.smooth, true, 12), LOFT_POINTS);
                            let grown_raw = resample(&offset_points(&sec.pts, &sec.handles, sec.sp.smooth, d), LOFT_POINTS);
                            (own_raw, grown_raw)
                        };
                        let mut empty_h = Vec::new();
                        normalize_closed_ccw(&mut own, &mut empty_h);
                        normalize_closed_ccw(&mut grown, &mut empty_h);
                        if w.outward {
                            outer_rings.push(grown);
                            inner_rings.push(own);
                        } else {
                            outer_rings.push(own);
                            inner_rings.push(grown);
                        }
                    }
                    for i in 1..secs.len() {
                        let prev_o: Vec<[f64; 3]> = outer_rings[i - 1].iter().map(|&p| secs[i - 1].to_3d(p)).collect();
                        let prev_i: Vec<[f64; 3]> = inner_rings[i - 1].iter().map(|&p| secs[i - 1].to_3d(p)).collect();
                        let mut empty_h = Vec::new();
                        let sec_i = &secs[i];
                        align_ring_start_3d(&prev_o, &mut outer_rings[i], &mut empty_h, |p| sec_i.to_3d(p));
                        align_ring_start_3d(&prev_i, &mut inner_rings[i], &mut empty_h, |p| sec_i.to_3d(p));
                    }
                    let ring_sketch = |ring: &[[f64; 2]]| -> String {
                        if straight_poly {
                            format!("Polygon{{points: [{}]}}", pts(ring))
                        } else {
                            let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
                            format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&ring[..1]), pts(&through))
                        }
                    };
                    let outer_secs: Vec<String> = secs
                        .iter()
                        .zip(&outer_rings)
                        .map(|(sec, ring)| sec.emit_section(&ring_sketch(ring)))
                        .collect();
                    let outer_loft = format!("m.brep.loft({{sections: [{}] plane: @xz}})", outer_secs.join("\n    "));

                    let emit_at_z = |ring: &[[f64; 2]], z: f64| -> String {
                        format!("Section{{sketch: {} at: {}}}", ring_sketch(ring), mm(z))
                    };
                    let inner_secs: Vec<String> = if parallel {
                        if secs.len() == 2 && inner_rings[0].len() == inner_rings[1].len() {
                            let dz = (secs[1].z - secs[0].z).abs().max(0.2);
                            let k_lo = -1.0 / dz;
                            let k_hi = 1.0 + 1.0 / dz;
                            let lerp_ring = |k: f64| -> Vec<[f64; 2]> {
                                inner_rings[0]
                                    .iter()
                                    .zip(&inner_rings[1])
                                    .map(|(a, b)| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k])
                                    .collect()
                            };
                            let ext_lo = lerp_ring(k_lo);
                            let ext_hi = lerp_ring(k_hi);
                            let a0 = signed_area2(&inner_rings[0]).max(1e-6);
                            let a1 = signed_area2(&inner_rings[1]).max(1e-6);
                            if signed_area2(&ext_lo) > 0.2 * a0 && signed_area2(&ext_hi) > 0.2 * a1 {
                                vec![
                                    emit_at_z(&ext_lo, secs[0].z - 1.0),
                                    emit_at_z(&ext_hi, secs[1].z + 1.0),
                                ]
                            } else {
                                vec![
                                    emit_at_z(&inner_rings[0], secs[0].z - 1.0),
                                    emit_at_z(&inner_rings[0], secs[0].z),
                                    emit_at_z(&inner_rings[1], secs[1].z),
                                    emit_at_z(&inner_rings[1], secs[1].z + 1.0),
                                ]
                            }
                        } else {
                            let mut list = Vec::with_capacity(secs.len() + 2);
                            list.push(emit_at_z(&inner_rings[0], secs[0].z - 1.0));
                            for (sec, ring) in secs.iter().zip(&inner_rings) {
                                list.push(sec.emit_section(&ring_sketch(ring)));
                            }
                            let last = secs.len() - 1;
                            list.push(emit_at_z(&inner_rings[last], secs[last].z + 1.0));
                            list
                        }
                    } else {
                        let emit_shifted = |sec: &LoftSec<'_>, ring: &[[f64; 2]], delta: f64| -> String {
                            let sk = ring_sketch(ring);
                            if let Some((o, u, v)) = sec.plate_frame {
                                let n = [
                                    u[1] * v[2] - u[2] * v[1],
                                    u[2] * v[0] - u[0] * v[2],
                                    u[0] * v[1] - u[1] * v[0],
                                ];
                                let o2 = [o[0] + n[0] * delta, o[1] + n[1] * delta, o[2] + n[2] * delta];
                                let os = plate_to_script(o2);
                                let us = plate_to_script(u);
                                let vs = plate_to_script(v);
                                format!(
                                    "Section{{sketch: {sk} origin: [{}, {}, {}] u: {} v: {}}}",
                                    mm(os[0]), mm(os[1]), mm(os[2]), fmt_unit3(us), fmt_unit3(vs),
                                )
                            } else {
                                sec.emit_section(&sk)
                            }
                        };
                        let mut list = Vec::with_capacity(secs.len() + 2);
                        list.push(emit_shifted(&secs[0], &inner_rings[0], -1.0));
                        for (sec, ring) in secs.iter().zip(&inner_rings) {
                            list.push(sec.emit_section(&ring_sketch(ring)));
                        }
                        let last = secs.len() - 1;
                        list.push(emit_shifted(&secs[last], &inner_rings[last], 1.0));
                        list
                    };
                    let inner_loft = format!("m.brep.loft({{sections: [{}] plane: @xz}})", inner_secs.join("\n    "));
                    return format!("m.brep.subtract({outer_loft}, {inner_loft})");
                }

                // Exact analytical rounded-rectangle loft when every section is a rounded rect:
                // emits exact 4-line + 4-arc loops (8 curves each, including max-rounded pills)
                // aligned in 3D space.
                let rounded_rects: Option<Vec<(Vec<[f64; 2]>, f64)>> = secs
                    .iter()
                    .map(|sec| {
                        let (raw_corners, r) = parse_rounded_rect(sec.sp)?;
                        let mut corners: Vec<[f64; 2]> = if parallel {
                            match (base_plane, sec.sp.plane) {
                                (Some(bp), Some(sp)) if bp != sp => {
                                    raw_corners.iter().map(|&p| bp.project_plate(sp.to_plate(p, sec.sp.z)).0).collect()
                                }
                                (Some(bp), None) => {
                                    raw_corners.iter().map(|&p| bp.project_plate([p[0], p[1], sec.sp.z]).0).collect()
                                }
                                (None, Some(sp)) => {
                                    raw_corners.iter().map(|&p| {
                                        let q = sp.to_plate(p, sec.sp.z);
                                        [q[0], q[1]]
                                    }).collect()
                                }
                                _ => raw_corners.to_vec(),
                            }
                        } else if sec.flipped_u {
                            raw_corners.iter().map(|&p| [-p[0], p[1]]).collect()
                        } else {
                            raw_corners.to_vec()
                        };
                        let mut empty_h = Vec::new();
                        normalize_closed_ccw(&mut corners, &mut empty_h);
                        Some((corners, r))
                    })
                    .collect();
                if let Some(mut rects) = rounded_rects {
                    for i in 1..rects.len() {
                        let prev_3d: Vec<[f64; 3]> = rects[i - 1].0.iter().map(|&p| secs[i - 1].to_3d(p)).collect();
                        let mut empty_h = Vec::new();
                        let sec_i = &secs[i];
                        align_ring_start_3d(&prev_3d, &mut rects[i].0, &mut empty_h, |p| sec_i.to_3d(p));
                    }
                    let sections: Vec<String> = secs
                        .iter()
                        .zip(&rects)
                        .map(|(sec, (corners, r))| {
                            let sk = format!("Polygon{{points: [{}] fillet: {}}}", pts(corners), mm(*r));
                            sec.emit_section(&sk)
                        })
                        .collect();
                    return format!("m.brep.loft({{sections: [{}] plane: @xz}})", sections.join("\n    "));
                }

                // Align cyclic starting vertices in 3D space across consecutive closed sections
                // (works for both matching and differing vertex counts so periodic seams align).
                for i in 1..secs.len() {
                    let prev_3d: Vec<[f64; 3]> = secs[i - 1].pts.iter().map(|&p| secs[i - 1].to_3d(p)).collect();
                    let (left, right) = secs.split_at_mut(i);
                    let _ = left;
                    let cur = &mut right[0];
                    let frame = cur.plate_frame;
                    let z = cur.z;
                    align_ring_start_3d(&prev_3d, &mut cur.pts, &mut cur.handles, |p| match frame {
                        Some((o, u, v)) => [
                            o[0] + u[0] * p[0] + v[0] * p[1],
                            o[1] + u[1] * p[0] + v[1] * p[1],
                            o[2] + u[2] * p[0] + v[2] * p[1],
                        ],
                        None => [p[0], p[1], z],
                    });
                }

                let all_straight = secs.iter().all(|sec| !sec.sp.has_curves());
                let all_same_len = secs[0].pts.len() >= 3 && secs.iter().all(|sec| sec.pts.len() == secs[0].pts.len());
                let any_custom_handles = secs.iter().any(|sec| sec.sp.has_custom_handles());
                let all_default_smooth = !any_custom_handles && secs.iter().all(|sec| sec.sp.smooth && sec.pts.len() >= 3);
                let union_sharp: Option<Vec<usize>> = if all_same_len {
                    let n = secs[0].pts.len();
                    let sharp: Vec<usize> = (0..n)
                        .filter(|&i| secs.iter().any(|sec| vertex_handle(&sec.handles, i, sec.sp.smooth)[1] < 1e-4))
                        .collect();
                    (!sharp.is_empty()).then_some(sharp)
                } else {
                    None
                };

                let sections: Vec<String> = if all_straight && all_same_len {
                    secs.iter()
                        .map(|sec| sec.emit_section(&format!("Polygon{{points: [{}]}}", pts(&sec.pts))))
                        .collect()
                } else if all_default_smooth {
                    secs.iter()
                        .map(|sec| sec.emit_section(&sketch_text(&sec.pts, true)))
                        .collect()
                } else if let Some(sharp) = union_sharp {
                    secs.iter()
                        .map(|sec| sec.emit_section(&spline_loft_runs_text(&sec.pts, &sec.handles, sec.sp.smooth, &sharp)))
                        .collect()
                } else {
                    // Resample every section to `LOFT_POINTS` and align the resampled loops in 3D
                    // space so mixed shapes (e.g. rect + rounded rect, circle + spline, differing
                    // vertex counts) loft smoothly without seam twist.
                    let mut rings: Vec<Vec<[f64; 2]>> = secs
                        .iter()
                        .map(|sec| resample(&curve_with_handles(&sec.pts, &sec.handles, sec.sp.smooth, true, 12), LOFT_POINTS))
                        .collect();
                    for i in 1..rings.len() {
                        let prev_3d: Vec<[f64; 3]> = rings[i - 1].iter().map(|&p| secs[i - 1].to_3d(p)).collect();
                        let mut empty_h = Vec::new();
                        let sec_i = &secs[i];
                        align_ring_start_3d(&prev_3d, &mut rings[i], &mut empty_h, |p| sec_i.to_3d(p));
                    }
                    secs.iter()
                        .zip(&rings)
                        .map(|(sec, ring)| {
                            let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
                            let sk = format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&ring[..1]), pts(&through));
                            sec.emit_section(&sk)
                        })
                        .collect()
                };
                format!("m.brep.loft({{sections: [{}] plane: @xz}})", sections.join("\n    "))
            }
            // Open spline sheet/wall: closed offset ribbon extruded (or lofted when tapered) along
            // signed `height`. Closed spline sheet/wall: outer minus inner offset extrusion.
            Make::Wall { of: s, height, thickness, outward, sheet, taper, .. } => {
                let t = if *sheet { SHEET } else { *thickness };
                let Some(sp) = self.spline(s) else { return String::new() };
                let h = height.abs();
                let z0 = if *height < 0.0 { sp.z + *height } else { sp.z };
                let z1 = z0 + h;
                if !sp.closed {
                    let st = if *outward { t } else { -t };
                    let base = open_ribbon_regions(&sp.points, &sp.handles, sp.smooth, st);
                    if taper_is_straight(*taper) {
                        return match base {
                            OpenRibbon::SmoothPath(sk) => {
                                format!("m.brep.extrude({{sketch: {sk} plane: @xz height: {} at: [0, {}, 0]}})", mm(h), mm(z0))
                            }
                            OpenRibbon::Regions(regions) => {
                                let mut exprs = regions.into_iter().map(|(outer, holes)| {
                                    let sk = region_sketch_expr(&outer, &holes);
                                    format!("m.brep.extrude({{sketch: {sk} plane: @xz height: {} at: [0, {}, 0]}})", mm(h), mm(z0))
                                });
                                let Some(first) = exprs.next() else { return String::new() };
                                exprs.fold(first, |acc, next| format!("m.brep.union({acc}, {next})"))
                            }
                        };
                    }
                    let c = sp.centre();
                    if let OpenRibbon::SmoothPath(base_sk) = base {
                        let top_pts = scaled_xy(&sp.points, c, *taper);
                        let t_mean = (taper[0] + taper[1]) * 0.5;
                        if let OpenRibbon::SmoothPath(top_sk) = open_ribbon_regions(&top_pts, &sp.handles, sp.smooth, st * t_mean.max(0.2)) {
                            let (s_lo, s_hi) = if *height < 0.0 { (top_sk, base_sk) } else { (base_sk, top_sk) };
                            return format!("m.brep.loft({{sections: [Section{{sketch: {s_lo} at: {}}} Section{{sketch: {s_hi} at: {}}}] plane: @xz}})", mm(z0), mm(z1));
                        }
                    }
                    let regions = match open_ribbon_regions(&sp.points, &sp.handles, sp.smooth, st) {
                        OpenRibbon::Regions(r) => r,
                        OpenRibbon::SmoothPath(_) => {
                            let custom = has_custom_handles(&sp.handles, sp.smooth) && sp.handles.len() == sp.points.len();
                            let curves = has_curves(sp.points.len(), &sp.handles, sp.smooth);
                            build_open_ribbon_regions(&sp.points, &sp.handles, sp.smooth, custom, curves, st)
                        }
                    };
                    let h_ref = h.max(0.2);
                    let at_scale = |k: f64| [(1.0 + (taper[0] - 1.0) * k).max(0.05), (1.0 + (taper[1] - 1.0) * k).max(0.05)];
                    let (k_lo, k_hi) = if *height < 0.0 { (1.0 + 1.0 / h_ref, -1.0 / h_ref) } else { (-1.0 / h_ref, 1.0 + 1.0 / h_ref) };
                    let mut exprs = regions.into_iter().map(|(outer, holes)| {
                        let top_outer = scaled_xy(&outer, c, *taper);
                        let (lo_o, hi_o) = if *height < 0.0 { (top_outer, outer) } else { (outer, top_outer) };
                        let mut expr = format!(
                            "m.brep.loft({{sections: [Section{{sketch: Polygon{{points: [{}]}} at: {}}} Section{{sketch: Polygon{{points: [{}]}} at: {}}}] plane: @xz}})",
                            pts(&lo_o), mm(z0), pts(&hi_o), mm(z1)
                        );
                        for hole in holes {
                            let h_lo = scaled_xy(&hole, c, at_scale(k_lo));
                            let h_hi = scaled_xy(&hole, c, at_scale(k_hi));
                            let cut = format!(
                                "m.brep.loft({{sections: [Section{{sketch: Polygon{{points: [{}]}} at: {}}} Section{{sketch: Polygon{{points: [{}]}} at: {}}}] plane: @xz}})",
                                pts(&h_lo), mm(z0 - 1.0), pts(&h_hi), mm(z1 + 1.0)
                            );
                            expr = format!("m.brep.subtract({expr}, {cut})");
                        }
                        expr
                    });
                    let Some(first) = exprs.next() else { return String::new() };
                    return exprs.fold(first, |acc, next| format!("m.brep.union({acc}, {next})"));
                }
                let d = if *outward { t } else { -t };
                if taper_is_uniform(*taper) {
                    if let (Some(own), Some(grown)) = (exact_outline(sp, 1.0, 0.0, 0.0), exact_outline(sp, 1.0, d, 0.0)) {
                        let (outer, inner) = if *outward { (grown, own) } else { (own, grown) };
                        if taper_is_straight(*taper) {
                            return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {}, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {}, 0]}}))", mm(h), mm(z0), mm(h + 2.0), mm(z0 - 1.0));
                        }
                        let tp = taper[0];
                        let k_for_z = |z_at: f64| if *height < 0.0 { (sp.z - z_at) / h } else { (z_at - sp.z) / h };
                        let at = |k: f64| (1.0 + (tp - 1.0) * k).max(0.05);
                        let side = |g: f64, za: f64, zb: f64| -> Option<String> {
                            let (ka, kb) = (k_for_z(za), k_for_z(zb));
                            Some(format!(
                                "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                                exact_outline(sp, at(ka), g * at(ka), 0.0)?, mm(za), exact_outline(sp, at(kb), g * at(kb), 0.0)?, mm(zb)
                            ))
                        };
                        let (go, gi) = if *outward { (t, 0.0) } else { (0.0, -t) };
                        if let (Some(o), Some(i)) = (side(go, z0, z1), side(gi, z0 - 1.0, z1 + 1.0)) {
                            return format!("m.brep.subtract({o}, {i})");
                        }
                    }
                }
                if taper_is_straight(*taper) {
                    let own = if sp.has_custom_handles() {
                        spline_sketch_text(&sp.points, &sp.handles, sp.smooth)
                    } else {
                        format!("outline({s})")
                    };
                    let grown = offset_sketch(&sp.points, &sp.handles, sp.smooth, if *outward { t } else { -t });
                    let (outer, inner) = if *outward { (grown, own) } else { (own, grown) };
                    return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {}, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {}, 0]}}))", mm(h), mm(z0), mm(h + 2.0), mm(z0 - 1.0));
                }
                let c = sp.centre();
                let curved = sp.has_curves();
                let ring = if curved { resample(&curve_with_handles(&sp.points, &sp.handles, sp.smooth, true, 12), 96) } else { sp.points.clone() };
                let grown = offset_points(&sp.points, &sp.handles, sp.smooth, if *outward { t } else { -t });
                let (outer, inner) = if *outward { (grown, ring) } else { (ring, grown) };
                let k_for_z = |z_at: f64| if *height < 0.0 { (sp.z - z_at) / h } else { (z_at - sp.z) / h };
                let at = |k: f64| [(1.0 + (taper[0] - 1.0) * k).max(0.05), (1.0 + (taper[1] - 1.0) * k).max(0.05)];
                let loft = |p: &[[f64; 2]], za: f64, zb: f64| format!(
                    "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                    sketch_text(&scaled_xy(p, c, at(k_for_z(za))), curved), mm(za), sketch_text(&scaled_xy(p, c, at(k_for_z(zb))), curved), mm(zb));
                format!("m.brep.subtract({}, {})", loft(&outer, z0, z1), loft(&inner, z0 - 1.0, z1 + 1.0))
            }
            // text extrusion: exact B-rep glyph curves in local @xz space (placed onto sp.plane
            // after top/bottom bevels & chamfers in `source()`)
            Make::Extrude { of: s, .. } if self.spline(s).and_then(|sp| text_local_brep_expr(sp, "ABS_HEIGHT", "BASE_Z")).is_some() => {
                self.spline(s)
                    .and_then(|sp| text_local_brep_expr(sp, "ABS_HEIGHT", "BASE_Z"))
                    .unwrap_or_default()
            }
            // tapered or twisted: a loft from the base outline to the scaled/rotated top outline
            // (ordered strictly bottom-to-top for both positive and negative signed heights)
            Make::Extrude { of: s, height, taper, twist, .. } if !taper_is_straight(*taper) || twist.abs() > 1e-6 => {
                let Some(sp) = self.spline(s) else { return String::new() };
                let (foot, top) = if taper_is_uniform(*taper) {
                    if let (Some(f), Some(t)) = (exact_outline(sp, 1.0, 0.0, 0.0), exact_outline(sp, taper[0], 0.0, *twist)) {
                        (f, t)
                    } else {
                        let base_sk = if sp.has_custom_handles() {
                            spline_sketch_text(&sp.points, &sp.handles, sp.smooth)
                        } else {
                            format!("outline({s})")
                        };
                        let top_pts = transformed_xy(&sp.points, sp.centre(), *taper, *twist);
                        (base_sk, spline_sketch_text(&top_pts, &sp.handles, sp.smooth))
                    }
                } else {
                    let base_sk = if sp.has_custom_handles() {
                        spline_sketch_text(&sp.points, &sp.handles, sp.smooth)
                    } else {
                        format!("outline({s})")
                    };
                    let top_pts = transformed_xy(&sp.points, sp.centre(), *taper, *twist);
                    (base_sk, spline_sketch_text(&top_pts, &sp.handles, sp.smooth))
                };
                if *height < 0.0 {
                    format!("m.brep.loft({{sections: [Section{{sketch: {top} at: BASE_Z}} Section{{sketch: {foot} at: BASE_Z + ABS_HEIGHT}}] plane: @xz}})")
                } else {
                    format!("m.brep.loft({{sections: [Section{{sketch: {foot} at: BASE_Z}} Section{{sketch: {top} at: BASE_Z + ABS_HEIGHT}}] plane: @xz}})")
                }
            }
            // (a round-cornered rectangle or a circle extruded exactly: [`exact_outline`])
            Make::Extrude { of: s, .. } => {
                let exact = self.spline(s).and_then(|sp| {
                    exact_outline(sp, 1.0, 0.0, 0.0)
                        .or_else(|| sp.has_custom_handles().then(|| spline_sketch_text(&sp.points, &sp.handles, sp.smooth)))
                });
                format!("m.brep.extrude({{sketch: {} plane: @xz height: ABS_HEIGHT at: [0, BASE_Z, 0]}})", exact.unwrap_or_else(|| format!("outline({s})")))
            }
            Make::ExtrudeRegion { outer, holes, height, taper, twist, .. } => {
                let h_abs = height.abs();
                if !taper_is_straight(*taper) || twist.abs() > 1e-6 {
                    let c = points_centre(outer);
                    let (lo_sk, hi_sk) = if taper_is_uniform(*taper) {
                        let outer_base = decompose_region_loop(outer, taper[0].min(1.0));
                        let outer_top = transform_region_outline(&outer_base, c, taper[0], *twist);
                        if *height < 0.0 {
                            (region_outline_text(&outer_top), region_outline_text(&outer_base))
                        } else {
                            (region_outline_text(&outer_base), region_outline_text(&outer_top))
                        }
                    } else {
                        let (base_pts, smooth, handles) = region_to_vector_spline(outer);
                        let top_pts = transformed_xy(&base_pts, c, *taper, *twist);
                        let b_sk = spline_sketch_text(&base_pts, &handles, smooth);
                        let t_sk = spline_sketch_text(&top_pts, &handles, smooth);
                        if *height < 0.0 { (t_sk, b_sk) } else { (b_sk, t_sk) }
                    };
                    let outer_loft = format!(
                        "m.brep.loft({{sections: [Section{{sketch: {lo_sk} at: BASE_Z}} Section{{sketch: {hi_sk} at: BASE_Z + ABS_HEIGHT}}] plane: @xz}})"
                    );
                    if holes.is_empty() {
                        outer_loft
                    } else {
                        let h_ref = h_abs.max(0.2);
                        let at_xy = |k: f64| [(1.0 + (taper[0] - 1.0) * k).max(0.05), (1.0 + (taper[1] - 1.0) * k).max(0.05)];
                        let (k_lo, k_hi) = if *height < 0.0 { (1.0 + 1.0 / h_ref, -1.0 / h_ref) } else { (-1.0 / h_ref, 1.0 + 1.0 / h_ref) };
                        let mut expr = outer_loft;
                        for hole in holes {
                            let s_lo = at_xy(k_lo);
                            let s_hi = at_xy(k_hi);
                            let (h_lo_sk, h_hi_sk) = if taper_is_uniform(*taper) {
                                let h_base = decompose_region_loop(hole, s_lo[0].min(s_hi[0]));
                                let h_lo = transform_region_outline(&h_base, c, s_lo[0], twist * k_lo);
                                let h_hi = transform_region_outline(&h_base, c, s_hi[0], twist * k_hi);
                                (region_outline_text(&h_lo), region_outline_text(&h_hi))
                            } else {
                                let (h_pts, h_smooth, h_handles) = region_to_vector_spline(hole);
                                let lo_pts = transformed_xy(&h_pts, c, s_lo, twist * k_lo);
                                let hi_pts = transformed_xy(&h_pts, c, s_hi, twist * k_hi);
                                (spline_sketch_text(&lo_pts, &h_handles, h_smooth), spline_sketch_text(&hi_pts, &h_handles, h_smooth))
                            };
                            let cut = format!(
                                "m.brep.loft({{sections: [Section{{sketch: {h_lo_sk} at: BASE_Z - 1mm}} Section{{sketch: {h_hi_sk} at: BASE_Z + ABS_HEIGHT + 1mm}}] plane: @xz}})",
                            );
                            expr = format!("m.brep.subtract({expr}, {cut})");
                        }
                        expr
                    }
                } else if holes.is_empty() {
                    let outline = decompose_region_loop(outer, 1.0);
                    format!("m.brep.extrude({{sketch: {} plane: @xz height: ABS_HEIGHT at: [0, BASE_Z, 0]}})", region_outline_text(&outline))
                } else {
                    let mut shapes = Vec::with_capacity(1 + holes.len());
                    shapes.push(region_outline_text(&decompose_region_loop(outer, 1.0)));
                    for hole in holes {
                        shapes.push(region_outline_text(&decompose_region_loop(hole, 1.0)));
                    }
                    format!("m.brep.extrude({{sketch: Sketch{{shapes: [{}]}} plane: @xz height: ABS_HEIGHT at: [0, BASE_Z, 0]}})", shapes.join(" "))
                }
            }
            Make::Lathe { of: name, wall } => {
                let Some(s) = self.spline(name) else { return String::new() };
                let (raw, handles, mut axis_origin) = lathe_profile_and_origin(s);
                let (sketch, dz) = lathe_sketch_text(raw, handles, s.smooth, s.closed, *wall);
                axis_origin[2] += dz;
                format!(
                    "m.brep.revolve({{sketch: {sketch} at: [{}, {}, {}]}})",
                    mm(axis_origin[0]),
                    mm(axis_origin[2]),
                    mm(-axis_origin[1]),
                )
            }
            Make::Sweep { profile, path, path_3d } => {
                let (Some(p), Some(path)) = (self.spline(profile), self.spline(path)) else { return String::new() };
                let c = p.centre();
                let local: Vec<[f64; 2]> = p.points.iter().map(|q| [q[0] - c[0], q[1] - c[1]]).collect();
                let sketch = sweep_profile_sketch(p, &local);
                let way: Vec<String> = if !path_3d.is_empty() {
                    path_3d
                        .iter()
                        .map(|w| format!("[{}, {}, {}]", mm(w[0]), mm(w[2]), mm(-w[1])))
                        .collect()
                } else {
                    let along = sweep_path_points(path);
                    let height = path.spiral_height();
                    let last_idx = along.len().saturating_sub(1).max(1) as f64;
                    let pts_3d: Vec<[f64; 3]> = along
                        .iter()
                        .enumerate()
                        .map(|(i, q)| {
                            let extra_h = if height.abs() > 1e-6 {
                                height * (1.0 - i as f64 / last_idx)
                            } else {
                                0.0
                            };
                            path.point_3d(*q, extra_h)
                        })
                        .collect();
                    let pts_3d = dedup_sweep_way_3d(pts_3d, path.closed);
                    pts_3d
                        .iter()
                        .map(|w| format!("[{}, {}, {}]", mm(w[0]), mm(w[2]), mm(-w[1])))
                        .collect()
                };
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
                Make::Lathe { .. } => "lathe".to_string(),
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
                Make::Loft { top_chamfer, bottom_chamfer, wall, .. } => {
                    let mut s = format!(" {}", bevel_style(*top_chamfer, *bottom_chamfer));
                    if let Some(w) = wall {
                        s.push_str(&format!(
                            " wall {} {} {}",
                            mm(w.thickness),
                            if w.outward { "out" } else { "in" },
                            if w.sheet { "sheet" } else { "solid" },
                        ));
                    }
                    s
                }
                Make::Extrude { top_chamfer, bottom_chamfer, taper, twist, .. }
                | Make::ExtrudeRegion { top_chamfer, bottom_chamfer, taper, twist, .. } => {
                    let style = bevel_style(*top_chamfer, *bottom_chamfer);
                    let tp = format_taper_token(*taper);
                    if twist.abs() > 1e-6 {
                        let tw = (twist * 1000.0).round() / 1000.0;
                        format!(" {style} {tp} {tw}")
                    } else {
                        format!(" {style} {tp}")
                    }
                }
                Make::Lathe { wall, .. } if wall.abs() >= 1e-4 => format!(" {}", mm(*wall)),
                Make::Sweep { .. } => " profile-path".to_string(),
                Make::Wall { height, thickness, outward, sheet, taper, .. } => format!(" {} {} {} {} {}", mm(*height), mm(*thickness), if *outward { "out" } else { "in" }, if *sheet { "sheet" } else { "solid" }, format_taper_token(*taper)),
                _ => String::new(),
            };
            if let Make::Sweep { path_3d, .. } = &solid.make {
                if !path_3d.is_empty() {
                    let pts_str: Vec<String> = path_3d
                        .iter()
                        .map(|p| {
                            let r = |v: f64| {
                                let x = (v * 1000.0).round() / 1000.0;
                                if x.abs() < 1e-9 { 0.0 } else { x }
                            };
                            format!("{},{},{}", r(p[0]), r(p[1]), r(p[2]))
                        })
                        .collect();
                    out.push_str(&format!("// sweep_path {n}: {}\n", pts_str.join(" ")));
                }
            }
            out.push_str(&format!("// {tag}: {of}{extra} => {n}\n"));
            if let Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall: None } = &solid.make {
                let raw_secs: Vec<&Spline> = of.iter().filter_map(|s| self.spline(s)).collect();
                let parallel = Self::loft_sections_parallel(&raw_secs);
                let base_plane = self.solid_plane(&solid.make);
                let span_of = |sp: &Spline| {
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
                    });
                    (hi[0] - lo[0]).min(hi[1] - lo[1]).max(0.2)
                };
                let (lo_sp, hi_sp, height) = if parallel {
                    let mut secs: Vec<(&Spline, f64)> = raw_secs
                        .iter()
                        .map(|&sp| (sp, Self::loft_section_in_plane(sp, base_plane).1))
                        .collect();
                    secs.sort_by(|a, b| a.1.total_cmp(&b.1));
                    let (lo, hi) = (secs.first().copied(), secs.last().copied());
                    let h = match (lo, hi) {
                        (Some((_, za)), Some((_, zb))) => (zb - za).abs().max(0.2),
                        _ => 10.0,
                    };
                    (lo.map(|(s, _)| s), hi.map(|(s, _)| s), h)
                } else {
                    let lo = raw_secs.first().copied();
                    let hi = raw_secs.last().copied();
                    let h = match (lo, hi) {
                        (Some(a), Some(b)) => dist3_sq(a.point_3d(a.centre(), 0.0), b.point_3d(b.centre(), 0.0)).sqrt().max(0.2),
                        _ => 10.0,
                    };
                    (lo, hi, h)
                };
                let most_top = (height * 0.4).min(hi_sp.map_or(10.0, span_of) * 0.4).max(0.1);
                let most_bottom = (height * 0.4).min(lo_sp.map_or(10.0, span_of) * 0.4).max(0.1);
                let (top_v, bot_v) = (top.min(most_top), bottom.min(most_bottom));
                let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(top_v, *top_chamfer)), len(most_top), len(most_top)));
                out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(bot_v, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make)));
                out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                let post = self.post_ops_for(n);
                let done_lhs = post.map_or_else(|| format!("{n}_done"), |(b, _)| b.to_string());
                if let Some(pl) = base_plane {
                    out.push_str(&format!("let {n}_bot = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ {n}_up }} }}\n"));
                    out.push_str(&format!("let {done_lhs} = {}\n", place_on_plane(&format!("{n}_bot"), pl)));
                } else {
                    out.push_str(&format!("let {done_lhs} = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                }
                if let Some((_, body)) = post {
                    out.push_str(body);
                    if !body.ends_with('\n') {
                        out.push('\n');
                    }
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
                let h_abs = height.abs();
                let most_top = (h_abs * 0.4).min(min_span * taper[0].min(taper[1]) * 0.4).max(0.1);
                let most_bottom = (h_abs * 0.4).min(min_span * 0.4).max(0.1);
                let (top, bottom) = (top.min(most_top), bottom.min(most_bottom));
                let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                let z_s = len(*z);
                out.push_str(&format!("let {n}_height = param({}, min: -400mm, max: 400mm, label: \"Height\", group: \"{n}\")\n", mm(*height)));
                out.push_str(&format!("let {n}_h = if {n}_height < 0 {{ 0mm - {n}_height }} else {{ {n}_height }}\n"));
                out.push_str(&format!("let {n}_z0 = if {n}_height < 0 {{ {z_s} + {n}_height }} else {{ {z_s} }}\n"));
                out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(top, *top_chamfer)), len(most_top), len(most_top)));
                out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(bottom, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make).replace("ABS_HEIGHT", &format!("{n}_h")).replace("BASE_Z", &format!("{n}_z0"))));
                out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                let post = self.post_ops_for(n);
                let done_lhs = post.map_or_else(|| format!("{n}_done"), |(b, _)| b.to_string());
                out.push_str(&format!("let {done_lhs} = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                if let Some((_, body)) = post {
                    out.push_str(body);
                    if !body.ends_with('\n') {
                        out.push('\n');
                    }
                }
                let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {z_s}, {cy}] to: [{cx}, {z_s} + {n}_height, {cy}]}})\n"));
                out.push_str(&format!("let {n}_top_from = if {n}_top < 0 {{ {n}_z0 + {n}_h - {n}_top + 1mm }} else {{ {n}_z0 + {n}_h + 1mm }}\n"));
                out.push_str(&format!("let {n}_bottom_from = if {n}_bottom < 0 {{ {n}_z0 + {n}_bottom - 1mm }} else {{ {n}_z0 - 1mm }}\n"));
                out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {n}_top_from, {ey}] to: [{ex}, {n}_z0 + {n}_h - {n}_top, {ey}]}})\n"));
                out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {n}_bottom_from, {ey}] to: [{ex}, {n}_z0 + {n}_bottom, {ey}]}})\n"));
                out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                continue;
            }
            match (&solid.make, solid.make.splines().first().and_then(|s| self.spline(s))) {
                // an extrusion: its height and bevels as params, each with a handle (from its
                // middle along signed height; down from the top and up from the bottom at its rightmost point)
                (Make::Extrude { of: s, height, top, bottom, top_chamfer, bottom_chamfer, taper, .. }, Some(sp)) => {
                    let c = sp.centre();
                    let edge = sp.points.iter().copied().fold([f64::MIN, 0.0], |a, p| if p[0] > a[0] { p } else { a });
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                    let span_cap = |scale: [f64; 2]| -> f64 {
                        if let Some(t) = sp.shape.as_deref().and_then(parse_text_shape) {
                            (t.size.abs() * 0.12).max(0.2)
                        } else if let Some(cap) = sp.shape.as_deref().and_then(|text| {
                            let mut w = text.split_whitespace();
                            let kind = w.next()?;
                            let nums: Vec<f64> = w.map(|v| v.parse().ok()).collect::<Option<_>>()?;
                            let [_cx, _cy, sx, sy, ..] = nums[..] else { return None };
                            match kind {
                                "circle" => {
                                    let rx = sx.abs() * scale[0];
                                    let ry = (if sy > 1e-6 { sy.abs() } else { sx.abs() }) * scale[1];
                                    Some(ellipse_bevel_limit(rx, ry))
                                }
                                "rect" => Some((sx.abs() * scale[0]).min(sy.abs() * scale[1]) * 0.4),
                                _ => None,
                            }
                        }) {
                            cap
                        } else {
                            (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale[0].min(scale[1]) * 0.4
                        }
                    };
                    let h_abs = height.abs();
                    let most_top = (h_abs * 0.4).min(span_cap(*taper)).max(0.1);
                    let most_bottom = (h_abs * 0.4).min(span_cap([1.0, 1.0])).max(0.1);
                    let (top, bottom) = (&top.min(most_top), &bottom.min(most_bottom));
                    let signed = |v: f64, ch: bool| if ch && v > 0.0 { -v } else { v };
                    out.push_str(&format!("let {n}_height = param({}, min: -400mm, max: 400mm, label: \"Height\", group: \"{n}\")\n", mm(*height)));
                    out.push_str(&format!("let {n}_h = if {n}_height < 0 {{ 0mm - {n}_height }} else {{ {n}_height }}\n"));
                    out.push_str(&format!("let {n}_z0 = if {n}_height < 0 {{ {s}.z + {n}_height }} else {{ {s}.z }}\n"));
                    let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                    out.push_str(&format!("let {n}_top = param({}, min: -{}, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(signed(*top, *top_chamfer)), len(most_top), len(most_top)));
                    out.push_str(&format!("let {n}_bottom = param({}, min: -{}, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(signed(*bottom, *bottom_chamfer)), len(most_bottom), len(most_bottom)));
                    out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make).replace("ABS_HEIGHT", &format!("{n}_h")).replace("BASE_Z", &format!("{n}_z0"))));
                    out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.fillet({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ if {n}_top < 0 {{ m.brep.chamfer({n}_body, 0mm - {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }} }}\n"));
                    let post = self.post_ops_for(n);
                    let done_lhs = post.map_or_else(|| format!("{n}_done"), |(b, _)| b.to_string());
                    if let Some(pl) = sp.plane {
                        out.push_str(&format!("let {n}_bot = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ {n}_up }} }}\n"));
                        out.push_str(&format!("let {done_lhs} = {}\n", place_on_plane(&format!("{n}_bot"), pl)));
                        if let Some((_, body)) = post {
                            out.push_str(body);
                            if !body.ends_with('\n') {
                                out.push('\n');
                            }
                        }
                    } else {
                        out.push_str(&format!("let {done_lhs} = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                        if let Some((_, body)) = post {
                            out.push_str(body);
                            if !body.ends_with('\n') {
                                out.push('\n');
                            }
                        }
                        let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                        out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {s}.z, {cy}] to: [{cx}, {s}.z + {n}_height, {cy}]}})\n"));
                        out.push_str(&format!("let {n}_top_from = if {n}_top < 0 {{ {n}_z0 + {n}_h - {n}_top + 1mm }} else {{ {n}_z0 + {n}_h + 1mm }}\n"));
                        out.push_str(&format!("let {n}_bottom_from = if {n}_bottom < 0 {{ {n}_z0 + {n}_bottom - 1mm }} else {{ {n}_z0 - 1mm }}\n"));
                        out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {n}_top_from, {ey}] to: [{ex}, {n}_z0 + {n}_h - {n}_top, {ey}]}})\n"));
                        out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {n}_bottom_from, {ey}] to: [{ex}, {n}_z0 + {n}_bottom, {ey}]}})\n"));
                    }
                    out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                }
                _ => {
                    let built = self.builder(&solid.make);
                    let placed = match self.solid_plane(&solid.make) {
                        Some(pl) => place_on_plane(&built, pl),
                        None => built,
                    };
                    let post = self.post_ops_for(n);
                    let lhs = post.map_or(n.as_str(), |(b, _)| b);
                    out.push_str(&format!("let {lhs} = {placed}\n"));
                    if let Some((_, body)) = post {
                        out.push_str(body);
                        if !body.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    out.push_str(&format!("object({n})\n"));
                }
            }
        }
        for stmt in &self.tail {
            if decode_post_ops(stmt).is_some() {
                continue;
            }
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
        let mut pending_post: Option<(String, Vec<String>)> = None;
        let mut shape: Option<(String, String)> = None;
        let mut plane_note: Option<(String, SketchPlane)> = None;
        let mut project_note: Option<(String, SketchProject)> = None;
        let mut handles_note: Option<(String, Vec<[f64; 2]>)> = None;
        let mut region_outers: std::collections::HashMap<String, Vec<[f64; 2]>> = std::collections::HashMap::new();
        let mut region_holes: std::collections::HashMap<String, Vec<Vec<[f64; 2]>>> = std::collections::HashMap::new();
        let mut sweep_paths: std::collections::HashMap<String, Vec<[f64; 3]>> = std::collections::HashMap::new();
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
            if let Some((name, body)) = line.strip_prefix("// sweep_path ").and_then(|l| l.split_once(": ")) {
                let parsed: Option<Vec<[f64; 3]>> = body
                    .split_whitespace()
                    .map(|tok| {
                        let mut it = tok.split(',');
                        let x = it.next()?.parse::<f64>().ok()?;
                        let y = it.next()?.parse::<f64>().ok()?;
                        let z = it.next()?.parse::<f64>().ok()?;
                        (x.is_finite() && y.is_finite() && z.is_finite()).then_some([x, y, z])
                    })
                    .collect();
                if let Some(pts3) = parsed.filter(|v| v.len() >= 2) {
                    sweep_paths.insert(name.trim().to_string(), pts3);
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
                        let (rest, wall) = if of.len() >= 6 && of[of.len() - 4] == "wall" {
                            if let (Some(thickness), true, true) = (
                                num(of[of.len() - 3]),
                                matches!(of[of.len() - 2], "out" | "in"),
                                matches!(of[of.len() - 1], "sheet" | "solid"),
                            ) {
                                (
                                    &of[..of.len() - 4],
                                    Some(LoftWall {
                                        thickness,
                                        outward: of[of.len() - 2] == "out",
                                        sheet: of[of.len() - 1] == "sheet",
                                    }),
                                )
                            } else {
                                (of, None)
                            }
                        } else {
                            (of, None)
                        };
                        let (splines, (top_chamfer, bottom_chamfer)) = if rest.len() >= 2 {
                            if let Some(st) = parse_style(rest[rest.len() - 1]) {
                                (&rest[..rest.len() - 1], st)
                            } else {
                                (rest, (false, false))
                            }
                        } else {
                            (rest, (false, false))
                        };
                        Some(Make::Loft {
                            of: splines.iter().map(|s| s.to_string()).collect(),
                            top: 0.0,
                            bottom: 0.0,
                            top_chamfer,
                            bottom_chamfer,
                            wall,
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
                            taper: rest.first().and_then(|t| parse_taper_token(t)).unwrap_or([1.0, 1.0]),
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
                            taper: rest.first().and_then(|t| parse_taper_token(t)).unwrap_or([1.0, 1.0]),
                            twist: rest.get(1).and_then(|t| t.parse().ok()).unwrap_or(0.0),
                        })
                    }
                    ("lathe", [s]) => Some(Make::Lathe { of: s.to_string(), wall: 0.0 }),
                    ("lathe", [s, w]) => Some(Make::Lathe { of: s.to_string(), wall: num(w)? }),
                    ("wall", [of, rim, h, t, way, kind, rest @ ..]) => Some(Make::Wall { of: of.to_string(), rim: rim.to_string(), height: num(h)?, thickness: num(t)?, outward: *way == "out", sheet: *kind == "sheet", taper: rest.first().and_then(|t| parse_taper_token(t)).unwrap_or([1.0, 1.0]) }),
                    ("sweep", [profile, path, "profile-path"]) => Some(Make::Sweep { profile: profile.to_string(), path: path.to_string(), path_3d: Vec::new() }),
                    _ => None,
                };
                pending = make.map(|m| (m, named));
                pending_post = None;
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
                    if let Make::Sweep { path_3d, .. } = &mut make {
                        *path_3d = sweep_paths.remove(named).unwrap_or_default();
                    }
                    if let Some((base_var, steps)) = pending_post.take() {
                        let identity = format!("let {named}_done = {base_var}");
                        let identity_place = format!("let {named}_done = m.brep.place({base_var}, {{}})");
                        let is_noop = steps.len() == 1
                            && (steps[0].trim() == identity || steps[0].trim() == identity_place);
                        if !steps.is_empty() && !is_noop {
                            sketch.tail.push(encode_post_ops(named, &base_var, &steps));
                        }
                    }
                    sketch.solids.push(Solid { name: named.into(), make });
                }
                continue;
            }
            let Some(rest) = line.strip_prefix("let ") else { continue };
            let mut full_let = raw.trim_end().to_string();
            let mut depth = brace_paren_delta(line);
            while depth > 0 {
                if let Some(next_raw) = lines.next() {
                    full_let.push('\n');
                    full_let.push_str(next_raw.trim_end());
                    depth += brace_paren_delta(next_raw);
                } else {
                    break;
                }
            }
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
            } else if let Some((ref make_ref, Some(ref named))) = pending {
                let uses_done = matches!(make_ref, Make::Loft { wall: None, .. } | Make::Extrude { .. } | Make::ExtrudeRegion { .. });
                let done_var = format!("{named}_done");
                let done_prefix = format!("{named}_done_");
                let direct_prefix = format!("{named}_");
                if uses_done && name.starts_with(&done_prefix) {
                    if let Some((_, steps)) = &mut pending_post {
                        steps.push(full_let.trim_start().to_string());
                    } else {
                        pending_post = Some((name.to_string(), Vec::new()));
                    }
                    continue;
                } else if uses_done && name == done_var {
                    if let Some((_, steps)) = &mut pending_post {
                        steps.push(full_let.trim_start().to_string());
                    }
                    continue;
                } else if !uses_done && name.starts_with(&direct_prefix) {
                    if let Some((_, steps)) = &mut pending_post {
                        steps.push(full_let.trim_start().to_string());
                    } else {
                        pending_post = Some((name.to_string(), Vec::new()));
                    }
                    continue;
                } else if named == name {
                    let (mut make, _) = pending.take()?;
                    if let Some((base_var, mut steps)) = pending_post.take() {
                        steps.push(full_let.trim_start().to_string());
                        let identity = format!("let {name} = {base_var}");
                        let identity_place = format!("let {name} = m.brep.place({base_var}, {{}})");
                        let is_noop = steps.len() == 1
                            && (steps[0].trim() == identity || steps[0].trim() == identity_place);
                        if !is_noop {
                            sketch.tail.push(encode_post_ops(name, &base_var, &steps));
                        }
                    }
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
                    if let Make::Sweep { path_3d, .. } = &mut make {
                        *path_3d = sweep_paths.remove(name).unwrap_or_default();
                    }
                    sketch.solids.push(Solid { name: name.into(), make });
                }
            } else if pending.as_ref().is_some_and(|(_, n)| n.is_none()) {
                let (mut make, _) = pending.take()?;
                pending_post = None;
                if let Make::Sweep { path_3d, .. } = &mut make {
                    *path_3d = sweep_paths.remove(name).unwrap_or_default();
                }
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
        let lifts: Vec<(String, Spline, f64, [f64; 2])> = self.solids.iter().filter_map(|s| match &s.make {
            Make::Wall { of, rim, height, taper, .. } => Some((rim.clone(), self.spline(of)?.clone(), *height, *taper)),
            _ => None,
        }).collect();
        for (rim, of, height, taper) in lifts {
            if let Some(r) = self.splines.iter_mut().find(|s| s.name == rim) {
                // (scaled by the taper: its top; a shape's parameters no longer describe it then)
                let points = scaled_xy(&of.points, of.centre(), taper).iter().map(|p| p.map(|v| (v * 1000.0).round() / 1000.0)).collect();
                let shape = if taper_is_straight(taper) { of.shape } else { None };
                (r.points, r.smooth, r.closed, r.handles, r.shape, r.plane, r.project, r.z) = (points, of.smooth, of.closed, of.handles, shape, of.plane, None, of.z + height);
            }
        }
    }

    /// Promote any `Make::Wall` whose top `rim` spline was edited (diverging from its base outline)
    /// into a `Make::Loft` carrying the wall's thickness/sheet settings, so moving vertices or
    /// reshaping the top rim converts the extrusion into an editable loft instead of snapping back
    /// during [`Self::sync_rims`]. Returns `Ok(true)` if at least one wall was converted.
    pub fn promote_edited_wall_rims(&mut self, old: &Sketch, edited: &[&str]) -> Result<bool, String> {
        if edited.is_empty() {
            return Ok(false);
        }
        let mut promoted = false;
        let round_pt = |p: [f64; 2]| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0];
        let rim_matches_synced = |of: &Spline, rim: &Spline, height: f64, taper: [f64; 2]| -> bool {
            if rim.points.len() != of.points.len()
                || rim.smooth != of.smooth
                || rim.closed != of.closed
                || rim.handles != of.handles
                || rim.plane != of.plane
                || (rim.z - (of.z + height)).abs() > 1e-3
            {
                return false;
            }
            let expected_shape = if taper_is_straight(taper) { of.shape.as_deref() } else { None };
            if rim.shape.as_deref() != expected_shape {
                return false;
            }
            let expected_pts: Vec<[f64; 2]> = scaled_xy(&of.points, of.centre(), taper).into_iter().map(round_pt).collect();
            rim.points
                .iter()
                .zip(&expected_pts)
                .all(|(a, b)| (a[0] - b[0]).abs() <= 1e-3 && (a[1] - b[1]).abs() <= 1e-3)
        };
        for idx in 0..self.solids.len() {
            let Make::Wall { of, rim, height, thickness, outward, sheet, taper } = self.solids[idx].make.clone() else {
                continue;
            };
            if rim.is_empty() || !edited.iter().any(|&n| n == rim) {
                continue;
            }
            let (Some(cur_of), Some(cur_rim)) = (self.spline(&of), self.spline(&rim)) else {
                continue;
            };
            if old.spline(&rim) == Some(cur_rim) {
                continue;
            }
            // If base and rim were edited together in lockstep (e.g. multi-selected and shifted as one),
            // keep it as a Wall extrusion.
            if edited.iter().any(|&n| n == of) && rim_matches_synced(cur_of, cur_rim, height, taper) {
                continue;
            }
            let candidate = Make::Loft {
                of: vec![of, rim],
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                wall: Some(LoftWall { thickness, outward, sheet }),
            };
            self.check(&candidate)?;
            self.solids[idx].make = candidate;
            promoted = true;
        }
        Ok(promoted)
    }

    /// Convert an extruded solid (`Make::Extrude`, hole-free `Make::ExtrudeRegion`, or `Make::Wall`)
    /// into a `Make::Loft` by materializing its extruded top end shape (with current taper &
    /// rotation) as a real editable freeform spline at `z + height` while preserving bevel/chamfer
    /// or wall/sheet properties. Returns the top spline's name.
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
                    let transformed_ring = transformed_xy(&base.points, base.centre(), taper, twist);
                    region_to_vector_spline(&transformed_ring)
                } else {
                    let pts: Vec<[f64; 2]> = transformed_xy(&base.points, base.centre(), taper, twist)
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
                    wall: None,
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
                let top_pts: Vec<[f64; 2]> = transformed_xy(&bot_pts, c, taper, twist)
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
                    wall: None,
                };
                Ok(top_name)
            }
            Make::Wall { of, rim, thickness, outward, sheet, .. } => {
                self.sync_rims();
                if rim.is_empty() || self.spline(&rim).is_none() {
                    return Err(format!("Top rim spline '{rim}' is missing from the sketch."));
                }
                let candidate = Make::Loft {
                    of: vec![of, rim.clone()],
                    top: 0.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    wall: Some(LoftWall { thickness, outward, sheet }),
                };
                self.check(&candidate)?;
                self.solids[idx].make = candidate;
                Ok(rim)
            }
            _ => Err(format!("'{solid_name}' is not an extrusion.")),
        }
    }
}

/// Direction of a box-modeling edge loop cut (`Ctrl+R`) on an extruded or lofted sketch solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeLoopAxis {
    /// Horizontal cross-section ring cut(s) between section `span` and `span + 1`.
    Horizontal { span: usize },
    /// Vertical longitudinal loop cut(s) splitting perimeter segment `edge` (and optional opposite
    /// segment `opp_edge`) across every cross-section spline of the solid.
    Vertical { edge: usize, opp_edge: Option<usize> },
}

/// Evaluate a point at parameter `t` in `(0, 1)` along segment `seg` of `s` (cubic Bezier when
/// curved, linear chord when straight).
fn eval_spline_segment(s: &Spline, seg: usize, t: f64) -> [f64; 2] {
    let n = s.points.len();
    let i1 = (seg + 1) % n;
    let p1 = s.points[seg];
    let p2 = s.points[i1];
    if !s.has_curves() {
        return [p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t];
    }
    let h1 = vertex_handle(&s.handles, seg, s.smooth);
    let h2 = vertex_handle(&s.handles, i1, s.smooth);
    if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
        return [p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t];
    }
    let m1 = vertex_tangents(&s.points, &s.handles, s.smooth, s.closed, seg).1;
    let m2 = vertex_tangents(&s.points, &s.handles, s.smooth, s.closed, i1).0;
    let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
    let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
    let u = 1.0 - t;
    let (u2, t2) = (u * u, t * t);
    let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
    [
        w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
        w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
    ]
}

/// Find the cyclic shift and reversal aligning `sec`'s 3D vertices to `ref_3d` (matching `n` points).
fn align_section_indices(ref_3d: &[[f64; 3]], sec: &Spline) -> (usize, bool) {
    let n = ref_3d.len();
    if n < 2 || sec.points.len() != n {
        return (0, false);
    }
    let cur_3d: Vec<[f64; 3]> = sec.points.iter().map(|&p| sec.point_3d(p, 0.0)).collect();
    let d2 = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
    let mut best = (0usize, false, f64::MAX);
    for rev in [false, true] {
        for shift in 0..n {
            let cost: f64 = (0..n)
                .map(|i| {
                    let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                    d2(ref_3d[i], cur_3d[j])
                })
                .sum();
            if cost < best.2 {
                best = (shift, rev, cost);
            }
        }
    }
    (best.0, best.1)
}

/// Map a segment index `seg` from reference section onto an aligned section with `(shift, rev)`.
fn map_segment_index(n: usize, seg: usize, shift: usize, rev: bool) -> (usize, bool) {
    if !rev {
        ((shift + seg) % n, false)
    } else {
        // Reversed vertex order maps segment (seg -> seg+1) to ((shift - seg - 1) -> (shift - seg)) reversed.
        ((shift + n - (seg + 1) % n) % n, true)
    }
}

/// Insert `cuts` evenly spaced vertices into `seg_list` (each `(seg_idx, reversed)`) of spline `s`.
fn insert_cuts_into_spline(s: &mut Spline, segs: &[(usize, bool)], cuts: usize) {
    let round_pt = |p: [f64; 2]| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0];
    let n = s.points.len();
    let max_seg = if s.closed { n } else { n.saturating_sub(1) };
    let mut plan: Vec<(usize, Vec<[f64; 2]>)> = Vec::with_capacity(segs.len());
    for &(seg, rev) in segs {
        if seg >= max_seg || plan.iter().any(|(idx, _)| *idx == seg) {
            continue;
        }
        let mut pts = Vec::with_capacity(cuts);
        for c in 1..=cuts {
            let raw_t = c as f64 / (cuts + 1) as f64;
            let t = if rev { 1.0 - raw_t } else { raw_t };
            pts.push(round_pt(eval_spline_segment(s, seg, t)));
        }
        if rev {
            pts.reverse();
        }
        plan.push((seg, pts));
    }
    // Insert from highest segment index down so earlier segment indices remain valid.
    plan.sort_by(|a, b| b.0.cmp(&a.0));
    let had_handles = !s.handles.is_empty();
    let default_h = if s.smooth { [0.0, 1.0] } else { [0.0, 0.0] };
    if had_handles && s.handles.len() < s.points.len() {
        s.handles.resize(s.points.len(), default_h);
    }
    for (seg, pts) in plan {
        let insert_at = seg + 1;
        let is_straight_seg = !s.has_curves()
            || ({
                let h1 = vertex_handle(&s.handles, seg, s.smooth);
                let h2 = vertex_handle(&s.handles, (seg + 1) % s.points.len(), s.smooth);
                h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4
            });
        let h_new = if is_straight_seg { [0.0, 0.0] } else { [0.0, 1.0] };
        for (k, pt) in pts.into_iter().enumerate() {
            s.points.insert(insert_at + k, pt);
            if had_handles {
                s.handles.insert(insert_at + k, h_new);
            }
        }
    }
    s.shape = None;
}

impl Sketch {
    /// Cut `cuts` (`1..=24`) evenly spaced box-modeling edge loops into extruded/lofted/wall solid
    /// `solid_name`, returning the editable section spline name(s) to highlight/select afterwards.
    pub fn apply_edge_loop_cut(
        &mut self,
        solid_name: &str,
        axis: EdgeLoopAxis,
        cuts: usize,
    ) -> Result<Vec<String>, String> {
        let cuts = cuts.clamp(1, 24);
        let Some(idx) = self.solids.iter().position(|s| s.name == solid_name) else {
            return Err(format!("Solid '{solid_name}' is no longer in the sketch."));
        };
        let round_pt = |p: [f64; 2]| [(p[0] * 1000.0).round() / 1000.0, (p[1] * 1000.0).round() / 1000.0];
        let round_z = |z: f64| (z * 1000.0).round() / 1000.0;

        // Special-case Horizontal cuts directly on `Make::Extrude` so twist rotates smoothly
        // (`twist * t`) rather than linearly chord-interpolating rotated vertices.
        if let (EdgeLoopAxis::Horizontal { span: 0 }, Make::Extrude { of, height, top, bottom, top_chamfer, bottom_chamfer, taper, twist }) =
            (axis, self.solids[idx].make.clone())
        {
            let Some(base) = self.spline(&of).cloned() else {
                return Err(format!("Base spline '{of}' is missing from the sketch."));
            };
            let is_rounded_rect = base.shape.as_deref().is_some_and(|sh| {
                let mut w = sh.split_whitespace();
                w.next() == Some("rect")
                    && w.nth(4).and_then(|v| v.parse::<f64>().ok()).is_some_and(|r| r > 1e-6)
            });
            let c = base.centre();
            let make_section = |t: f64| -> (Vec<[f64; 2]>, bool, Vec<[f64; 2]>) {
                let tp = [1.0 + (taper[0] - 1.0) * t, 1.0 + (taper[1] - 1.0) * t];
                let tw = twist * t;
                if is_rounded_rect {
                    let ring = transformed_xy(&base.points, c, tp, tw);
                    region_to_vector_spline(&ring)
                } else {
                    let pts: Vec<[f64; 2]> = transformed_xy(&base.points, c, tp, tw)
                        .into_iter()
                        .map(round_pt)
                        .collect();
                    (pts, base.smooth, base.handles.clone())
                }
            };
            // Normalize rounded-rect base too so all sections share the exact same compact vector topology.
            if is_rounded_rect {
                let (b_pts, b_sm, b_h) = make_section(0.0);
                if let Some(bs) = self.splines.iter_mut().find(|s| s.name == of) {
                    bs.points = b_pts;
                    bs.smooth = b_sm;
                    bs.handles = b_h;
                    bs.shape = None;
                }
            } else if let Some(bs) = self.splines.iter_mut().find(|s| s.name == of) {
                bs.shape = None;
            }
            let mut section_names = Vec::with_capacity(cuts + 2);
            section_names.push(of.clone());
            let mut added_names = Vec::with_capacity(cuts);
            for k in 1..=cuts {
                let t = k as f64 / (cuts + 1) as f64;
                let (pts, smooth, handles) = make_section(t);
                let nm = self.free_name("spline");
                self.splines.push(Spline {
                    name: nm.clone(),
                    points: pts,
                    z: round_z(base.z + height * t),
                    smooth,
                    closed: true,
                    handles,
                    shape: None,
                    plane: base.plane,
                    project: None,
                });
                section_names.push(nm.clone());
                added_names.push(nm);
            }
            let (top_pts, top_sm, top_h) = make_section(1.0);
            let top_name = self.free_name("spline");
            self.splines.push(Spline {
                name: top_name.clone(),
                points: top_pts,
                z: round_z(base.z + height),
                smooth: top_sm,
                closed: true,
                handles: top_h,
                shape: None,
                plane: base.plane,
                project: None,
            });
            section_names.push(top_name);
            let candidate = Make::Loft {
                of: section_names,
                top,
                bottom,
                top_chamfer,
                bottom_chamfer,
                wall: None,
            };
            self.check(&candidate)?;
            self.solids[idx].make = candidate;
            return Ok(added_names);
        }

        // Convert Extrude / ExtrudeRegion / Wall into a Loft first so horizontal & vertical cuts
        // operate uniformly on editable cross-section splines.
        if !matches!(self.solids[idx].make, Make::Loft { .. }) {
            self.convert_extrude_to_loft(solid_name)?;
        }

        let Make::Loft { mut of, top, bottom, top_chamfer, bottom_chamfer, wall } = self.solids[idx].make.clone() else {
            return Err(format!("Edge loop cut is not supported on '{solid_name}'."));
        };
        if of.len() < 2 {
            return Err("Loft needs at least two sections to cut edge loops.".into());
        }

        match axis {
            EdgeLoopAxis::Horizontal { span } => {
                if span + 1 >= of.len() {
                    return Err(format!("Loop span {span} is out of range for '{solid_name}'."));
                }
                let Some(sec_a) = self.spline(&of[span]).cloned() else {
                    return Err(format!("Loft section '{}' is missing.", of[span]));
                };
                let Some(sec_b) = self.spline(&of[span + 1]).cloned() else {
                    return Err(format!("Loft section '{}' is missing.", of[span + 1]));
                };
                // Normalize both bounding sections into matching point counts & 3D vertex alignment.
                let (pts_a, h_a, pts_b, h_b, smooth_mid, closed_mid) = if sec_a.points.len() == sec_b.points.len() && sec_a.points.len() >= 2 {
                    let ref_3d: Vec<[f64; 3]> = sec_a.points.iter().map(|&p| sec_a.point_3d(p, 0.0)).collect();
                    let (shift, rev) = if sec_a.closed && sec_b.closed {
                        align_section_indices(&ref_3d, &sec_b)
                    } else {
                        (0, false)
                    };
                    let n = sec_a.points.len();
                    let aligned_b: Vec<[f64; 2]> = (0..n)
                        .map(|i| {
                            let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                            sec_b.points[j]
                        })
                        .collect();
                    let ha: Vec<[f64; 2]> = (0..n).map(|i| vertex_handle(&sec_a.handles, i, sec_a.smooth)).collect();
                    let hb: Vec<[f64; 2]> = (0..n)
                        .map(|i| {
                            let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                            vertex_handle(&sec_b.handles, j, sec_b.smooth)
                        })
                        .collect();
                    (sec_a.points.clone(), ha, aligned_b, hb, sec_a.smooth || sec_b.smooth, sec_a.closed && sec_b.closed)
                } else {
                    let sample_count = sec_a.points.len().max(sec_b.points.len()).clamp(16, LOFT_POINTS);
                    let ra = resample(&curve_with_handles(&sec_a.points, &sec_a.handles, sec_a.smooth, sec_a.closed, 12), sample_count);
                    let mut rb = resample(&curve_with_handles(&sec_b.points, &sec_b.handles, sec_b.smooth, sec_b.closed, 12), sample_count);
                    let ref_3d: Vec<[f64; 3]> = ra.iter().map(|&p| sec_a.point_3d(p, 0.0)).collect();
                    let tmp_b = Spline { points: rb.clone(), ..sec_b.clone() };
                    let (shift, rev) = align_section_indices(&ref_3d, &tmp_b);
                    let n = ra.len();
                    rb = (0..n)
                        .map(|i| {
                            let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                            rb[j]
                        })
                        .collect();
                    (ra, Vec::new(), rb, Vec::new(), true, sec_a.closed && sec_b.closed)
                };

                let plane_mid = if sec_a.plane == sec_b.plane { sec_a.plane } else { sec_a.plane.or(sec_b.plane) };
                let mut added_names = Vec::with_capacity(cuts);
                for k in 1..=cuts {
                    let t = k as f64 / (cuts + 1) as f64;
                    let (pts_k, z_k) = if sec_a.plane == sec_b.plane {
                        let pts_k: Vec<[f64; 2]> = pts_a
                            .iter()
                            .zip(&pts_b)
                            .map(|(a, b)| round_pt([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]))
                            .collect();
                        (pts_k, round_z(sec_a.z + (sec_b.z - sec_a.z) * t))
                    } else {
                        let pl = plane_mid.unwrap_or_else(|| SketchPlane::horizontal(0.0));
                        let mut z_sum = 0.0;
                        let mut pts_k = Vec::with_capacity(pts_a.len());
                        for (a, b) in pts_a.iter().zip(&pts_b) {
                            let pa = sec_a.point_3d(*a, 0.0);
                            let pb = sec_b.point_3d(*b, 0.0);
                            let pm = [pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t, pa[2] + (pb[2] - pa[2]) * t];
                            let (uv, h) = pl.project_plate(pm);
                            pts_k.push(round_pt(uv));
                            z_sum += h;
                        }
                        let z_avg = round_z(z_sum / pts_k.len().max(1) as f64);
                        (pts_k, z_avg)
                    };
                    let handles_k = if !h_a.is_empty() && h_a.len() == h_b.len() {
                        let blended: Vec<[f64; 2]> = h_a
                            .iter()
                            .zip(&h_b)
                            .map(|(a, b)| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
                            .collect();
                        if has_custom_handles(&blended, smooth_mid) {
                            blended
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                    let nm = self.free_name("spline");
                    self.splines.push(Spline {
                        name: nm.clone(),
                        points: pts_k,
                        z: z_k,
                        smooth: smooth_mid,
                        closed: closed_mid,
                        handles: handles_k,
                        shape: None,
                        plane: plane_mid,
                        project: None,
                    });
                    of.insert(span + k, nm.clone());
                    added_names.push(nm);
                }
                let candidate = Make::Loft { of, top, bottom, top_chamfer, bottom_chamfer, wall };
                self.check(&candidate)?;
                self.solids[idx].make = candidate;
                Ok(added_names)
            }
            EdgeLoopAxis::Vertical { edge, opp_edge } => {
                let Some(ref_sec) = self.spline(&of[0]).cloned() else {
                    return Err(format!("Base section '{}' is missing.", of[0]));
                };
                let n = ref_sec.points.len();
                let max_seg = if ref_sec.closed { n } else { n.saturating_sub(1) };
                if n < 2 || edge >= max_seg {
                    return Err("Selected vertical loop edge is out of range.".into());
                }
                if of.iter().any(|nm| self.spline(nm).is_none_or(|s| s.points.len() != n)) {
                    return Err("Vertical loop cuts require loft sections with matching vertex counts.".into());
                }
                let ref_3d: Vec<[f64; 3]> = ref_sec.points.iter().map(|&p| ref_sec.point_3d(p, 0.0)).collect();
                let mut ref_segs: Vec<usize> = vec![edge];
                if let Some(opp) = opp_edge {
                    if opp < max_seg && opp != edge {
                        ref_segs.push(opp);
                    }
                }
                for (si, nm) in of.iter().enumerate() {
                    let Some(sec) = self.splines.iter_mut().find(|s| s.name == *nm) else {
                        return Err(format!("Loft section '{nm}' is missing."));
                    };
                    let (shift, rev) = if si == 0 || !sec.closed {
                        (0, false)
                    } else {
                        align_section_indices(&ref_3d, sec)
                    };
                    let mapped: Vec<(usize, bool)> = ref_segs
                        .iter()
                        .map(|&seg| map_segment_index(n, seg, shift, rev))
                        .collect();
                    insert_cuts_into_spline(sec, &mapped, cuts);
                }
                let candidate = Make::Loft { of: of.clone(), top, bottom, top_chamfer, bottom_chamfer, wall };
                self.check(&candidate)?;
                self.solids[idx].make = candidate;
                // Select the top section spline so the newly created vertices are immediately visible.
                Ok(of.last().cloned().into_iter().collect())
            }
        }
    }
}

/// Direct-manipulation transform applied to a cap face of an extruded or lofted sketch solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SketchFaceOp {
    /// Translate the face by `delta` mm in sketch/plate coordinates.
    Move { delta: [f64; 3] },
    /// Rotate the face about `axis` (unit vector in sketch/plate coords) through `origin` by `deg` degrees.
    Rotate { axis: [f64; 3], deg: f64 },
    /// Scale the face about `origin` along orthonormal face tangents `(u, v)` by `[su, sv]`.
    Scale { factors: [f64; 2] },
}

fn rodrigues3(v: [f64; 3], axis: [f64; 3], rad: f64) -> [f64; 3] {
    let (s, c) = rad.sin_cos();
    let kdv = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
    let cx = axis[1] * v[2] - axis[2] * v[1];
    let cy = axis[2] * v[0] - axis[0] * v[2];
    let cz = axis[0] * v[1] - axis[1] * v[0];
    [
        v[0] * c + cx * s + axis[0] * kdv * (1.0 - c),
        v[1] * c + cy * s + axis[1] * kdv * (1.0 - c),
        v[2] * c + cz * s + axis[2] * kdv * (1.0 - c),
    ]
}

fn unit_vec3(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-12).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// Replace whole-word occurrences of `from` with `to` (where neither neighbor is ASCII identifier char).
fn replace_ident_token(text: &str, from: &str, to: &str) -> String {
    let bytes = text.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if text[i..].starts_with(from) {
            let before_ok = i == 0 || !is_id(bytes[i - 1]);
            let end = i + from.len();
            let after_ok = end == bytes.len() || !is_id(bytes[end]);
            if before_ok && after_ok {
                out.push_str(to);
                i = end;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

impl Sketch {
    /// Rewrite preserved post-op selectors for `solid_name` after converting an `Extrude` (whose
    /// caps are named `.top`/`.bottom`) into a `Loft` (whose caps are named `.end`/`.start`).
    fn rewrite_post_ops_extrude_to_loft(&mut self, solid_name: &str) {
        let top_from = format!("{solid_name}_body.top");
        let top_to = format!("{solid_name}_body.end");
        let bot_from = format!("{solid_name}_body.bottom");
        let bot_to = format!("{solid_name}_body.start");
        for entry in &mut self.tail {
            let Some((name, base, body)) = decode_post_ops(entry) else { continue };
            if name != solid_name {
                continue;
            }
            let base = base.to_string();
            let rewritten = replace_ident_token(&replace_ident_token(body, &top_from, &top_to), &bot_from, &bot_to);
            let lines: Vec<String> = rewritten.lines().map(str::to_string).collect();
            *entry = encode_post_ops(solid_name, &base, &lines);
        }
    }

    /// Transform a cap face (`top`/`bottom` or `start`/`end`) of an extruded or lofted solid in
    /// sketch/plate coordinates (`origin` = face pivot mm, `frame` = `[U, V, N]` unit axes).
    /// Converts `Extrude`/`ExtrudeRegion`/`Wall` into a `Loft` automatically whenever needed
    /// (sideways move, twist, 3D plane tilt, or scale) while preserving bevels and post-ops.
    pub fn transform_face_cap(
        &mut self,
        solid_name: &str,
        origin: [f64; 3],
        frame: [[f64; 3]; 3],
        op: SketchFaceOp,
    ) -> Result<(), String> {
        let Some(idx) = self.solids.iter().position(|s| s.name == solid_name) else {
            return Err(format!("Solid '{solid_name}' is no longer in the sketch."));
        };
        let round3 = |v: f64| {
            let r = (v * 1000.0).round() / 1000.0;
            if r.abs() < 1e-12 { 0.0 } else { r }
        };
        let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let floor_plane = SketchPlane {
            origin: [0.0, 0.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        };

        // Fast-path: pure normal translation on a plain Make::Extrude without post-ops adjusts
        // height (or base z + height for the bottom cap) without converting to a loft.
        if let SketchFaceOp::Move { delta } = op {
            if !self.has_post_ops(solid_name) {
                if let Make::Extrude { of, height, .. } = self.solids[idx].make.clone() {
                    if let Some(sp) = self.spline(&of).cloned() {
                        let pl = sp.plane.unwrap_or(floor_plane);
                        let dn = dot3(delta, pl.normal);
                        let perp = [
                            delta[0] - pl.normal[0] * dn,
                            delta[1] - pl.normal[1] * dn,
                            delta[2] - pl.normal[2] * dn,
                        ];
                        let perp_len = dot3(perp, perp).sqrt();
                        if perp_len < 1e-3 && dn.abs() > 1e-4 {
                            let c2 = sp.centre();
                            let bot_3d = pl.to_plate(c2, sp.z);
                            let top_3d = pl.to_plate(c2, sp.z + height);
                            let d_bot = dot3(
                                [origin[0] - bot_3d[0], origin[1] - bot_3d[1], origin[2] - bot_3d[2]],
                                pl.normal,
                            )
                            .abs();
                            let d_top = dot3(
                                [origin[0] - top_3d[0], origin[1] - top_3d[1], origin[2] - top_3d[2]],
                                pl.normal,
                            )
                            .abs();
                            if d_top <= d_bot {
                                let new_h = round3(height + dn);
                                if new_h.abs() < 0.2 {
                                    return Err("Extrusion height must stay at least 0.2 mm.".into());
                                }
                                if let Make::Extrude { height: h_ref, .. } = &mut self.solids[idx].make {
                                    *h_ref = new_h;
                                }
                                return Ok(());
                            } else {
                                let new_h = round3(height - dn);
                                if new_h.abs() < 0.2 {
                                    return Err("Extrusion height must stay at least 0.2 mm.".into());
                                }
                                if let Some(sp_mut) = self.splines.iter_mut().find(|s| s.name == of) {
                                    sp_mut.z = round3(sp_mut.z + dn);
                                }
                                if let Make::Extrude { height: h_ref, .. } = &mut self.solids[idx].make {
                                    *h_ref = new_h;
                                }
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }

        // Convert Extrude / ExtrudeRegion / Wall into a Loft so the cap spline can be moved,
        // sheared, twisted, tilted in 3D, or scaled independently of the base.
        if !matches!(self.solids[idx].make, Make::Loft { .. }) {
            let had_post = self.has_post_ops(solid_name);
            self.convert_extrude_to_loft(solid_name)?;
            if had_post {
                self.rewrite_post_ops_extrude_to_loft(solid_name);
            }
        }

        let Make::Loft { of, .. } = self.solids[idx].make.clone() else {
            return Err(format!("Solid '{solid_name}' does not support cap face transforms."));
        };
        if of.len() < 2 {
            return Err("Loft needs at least two sections.".into());
        }
        // Pick whichever end section (`of.first()` or `of.last()`) sits closest to `origin`.
        let dist_end = |name: &str| -> f64 {
            let Some(s) = self.spline(name) else { return f64::MAX };
            let c = s.point_3d(s.centre(), 0.0);
            let d = [c[0] - origin[0], c[1] - origin[1], c[2] - origin[2]];
            dot3(d, d)
        };
        let target_name = if dist_end(&of[of.len() - 1]) <= dist_end(&of[0]) {
            of[of.len() - 1].clone()
        } else {
            of[0].clone()
        };
        let Some(sp) = self.splines.iter_mut().find(|s| s.name == target_name) else {
            return Err(format!("Section spline '{target_name}' is missing from the sketch."));
        };

        let pl = sp.plane.unwrap_or(floor_plane);
        match op {
            SketchFaceOp::Move { delta } => {
                if let Some(mut p) = sp.plane {
                    p.origin = [
                        round3(p.origin[0] + delta[0]),
                        round3(p.origin[1] + delta[1]),
                        round3(p.origin[2] + delta[2]),
                    ];
                    sp.plane = Some(p);
                } else {
                    for pt in &mut sp.points {
                        pt[0] = round3(pt[0] + delta[0]);
                        pt[1] = round3(pt[1] + delta[1]);
                    }
                    sp.z = round3(sp.z + delta[2]);
                    sp.shape = None;
                }
            }
            SketchFaceOp::Rotate { axis, deg } => {
                let ax = unit_vec3(axis).ok_or_else(|| "Invalid rotation axis.".to_string())?;
                let rad = deg.to_radians();
                let align = dot3(ax, pl.normal);
                if align.abs() >= 0.9995 {
                    // Pure in-plane rotation (twist) around the cap's normal.
                    let signed_rad = if align >= 0.0 { rad } else { -rad };
                    let (s, c) = signed_rad.sin_cos();
                    let (c2, _) = pl.project_plate(origin);
                    for pt in &mut sp.points {
                        let dx = pt[0] - c2[0];
                        let dy = pt[1] - c2[1];
                        pt[0] = round3(c2[0] + c * dx - s * dy);
                        pt[1] = round3(c2[1] + s * dx + c * dy);
                    }
                    sp.shape = None;
                } else {
                    // 3D tilt out of the current plane: construct a rotated SketchPlane centered
                    // at `origin` so local 2D coordinates relative to `origin` stay exact.
                    let pts_local: Vec<[f64; 2]> = sp
                        .points
                        .iter()
                        .map(|&pt| {
                            let q3 = pl.to_plate(pt, sp.z);
                            let rel = [q3[0] - origin[0], q3[1] - origin[1], q3[2] - origin[2]];
                            [round3(dot3(rel, pl.u)), round3(dot3(rel, pl.v))]
                        })
                        .collect();
                    let u_rot = unit_vec3(rodrigues3(pl.u, ax, rad))
                        .ok_or_else(|| "Degenerate rotated plane U axis.".to_string())?;
                    let n_rot = unit_vec3(rodrigues3(pl.normal, ax, rad))
                        .ok_or_else(|| "Degenerate rotated plane normal.".to_string())?;
                    let v_raw = [
                        n_rot[1] * u_rot[2] - n_rot[2] * u_rot[1],
                        n_rot[2] * u_rot[0] - n_rot[0] * u_rot[2],
                        n_rot[0] * u_rot[1] - n_rot[1] * u_rot[0],
                    ];
                    let v_rot = unit_vec3(v_raw)
                        .ok_or_else(|| "Degenerate rotated plane V axis.".to_string())?;
                    sp.points = pts_local;
                    sp.z = 0.0;
                    sp.shape = None;
                    sp.plane = Some(SketchPlane {
                        origin: [round3(origin[0]), round3(origin[1]), round3(origin[2])],
                        u: u_rot,
                        v: v_rot,
                        normal: n_rot,
                    });
                }
            }
            SketchFaceOp::Scale { factors: [su, sv] } => {
                let (su, sv) = (su.clamp(0.05, 20.0), sv.clamp(0.05, 20.0));
                let [fu, fv, fnm] = frame;
                for pt in &mut sp.points {
                    let q3 = pl.to_plate(*pt, sp.z);
                    let rel = [q3[0] - origin[0], q3[1] - origin[1], q3[2] - origin[2]];
                    let du = dot3(rel, fu) * su;
                    let dv = dot3(rel, fv) * sv;
                    let dn = dot3(rel, fnm);
                    let q3_new = [
                        origin[0] + fu[0] * du + fv[0] * dv + fnm[0] * dn,
                        origin[1] + fu[1] * du + fv[1] * dv + fnm[1] * dn,
                        origin[2] + fu[2] * du + fv[2] * dv + fnm[2] * dn,
                    ];
                    let (p2, _) = pl.project_plate(q3_new);
                    pt[0] = round3(p2[0]);
                    pt[1] = round3(p2[1]);
                }
                sp.shape = None;
            }
        }

        let make = self.solids[idx].make.clone();
        self.check(&make)?;
        Ok(())
    }
}

/// Maximum valid bevel depth (mm) for a circle or 12-point spline ellipse with semi-axes `(rx, ry)`.
/// True circles keep the standard `40%` of diameter (`0.8 * r`); ellipses are additionally bounded
/// by the 12-point spline wall's minimum radius of curvature (`~0.81 * b^2 / a`).
pub fn ellipse_bevel_limit(rx: f64, ry: f64) -> f64 {
    let (rx, ry) = (rx.abs(), ry.abs());
    let a = rx.max(ry);
    let b = rx.min(ry);
    if a <= 1e-9 || b <= 1e-9 {
        return 0.0;
    }
    let span_cap = b * 2.0 * 0.4;
    if (a - b) <= 1e-4 * a.max(1.0) {
        span_cap
    } else {
        span_cap.min(0.81 * b * b / a)
    }
}

/// Summary of a sole full-cap bevel/chamfer post-op (`m.brep.fillet` or `m.brep.chamfer`
/// targeting the full top or bottom rim of a sketch extrusion).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapBevelPostOp {
    pub is_top: bool,
    pub size: f64,
    pub chamfer: bool,
    pub has_custom_mode: bool,
}

impl Sketch {
    /// Whether `solid_name` has preserved post-op statements (such as per-edge fillets/chamfers
    /// added via `Edit::After`) chained onto its generated solid variable.
    pub fn has_post_ops(&self, solid_name: &str) -> bool {
        self.post_ops_for(solid_name).is_some()
    }

    /// If `edges` (the selector inside `{edges: ...}`) addresses the full top (`Some(true)`) or
    /// full bottom (`Some(false)`) cap rim of `solid_name`, return that cap side.
    pub fn cap_side_of_edges_expr(&self, solid_name: &str, edges: &str) -> Option<bool> {
        let edges = edges.trim();
        if edges == "{top: true}" {
            return Some(true);
        }
        if edges == "{bottom: true}" {
            return Some(false);
        }
        // Single closed smooth wall (`side(0)` paired with `.top`/`.end` or `.bottom`/`.start`),
        // with or without trailing `{chain: true}` / `{near: [...]}` options.
        let solid = self.solids.iter().find(|s| s.name == solid_name)?;
        let single_wall = match &solid.make {
            Make::Extrude { of, .. } => self.spline(of).is_some_and(|sp| {
                sp.closed
                    && (sp.shape.as_deref().is_some_and(|t| t.starts_with("circle "))
                        || (sp.smooth && !sp.has_custom_handles()))
            }),
            _ => false,
        };
        if !single_wall {
            return None;
        }
        let body_var = format!("{solid_name}_body");
        let edge_args = edges.strip_prefix("m.edge(")?.strip_suffix(')')?;
        let mut args_it = edge_args.split(',');
        let a = args_it.next()?.trim();
        let b = args_it.next()?.trim();
        let side0 = format!("{body_var}.side(0)");
        let top_sel = format!("{body_var}.top");
        let end_sel = format!("{body_var}.end");
        let bot_sel = format!("{body_var}.bottom");
        let start_sel = format!("{body_var}.start");
        let is_pair = |x: &str, y: &str| (a == x && b == y) || (a == y && b == x);
        if is_pair(&side0, &top_sel) || is_pair(&side0, &end_sel) {
            Some(true)
        } else if is_pair(&side0, &bot_sel) || is_pair(&side0, &start_sel) {
            Some(false)
        } else {
            None
        }
    }

    /// If `solid_name`'s preserved post-ops consist solely of a single `m.brep.fillet` or
    /// `m.brep.chamfer` on its full top or bottom cap rim, return its cap side, size, and style.
    pub fn sole_cap_bevel_post_op(&self, solid_name: &str) -> Option<CapBevelPostOp> {
        let (_, body) = self.post_ops_for(solid_name)?;
        let stmts: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if stmts.len() != 1 {
            return None;
        }
        let stmt = stmts[0];
        let done_prefix = format!("let {solid_name}_done = ");
        let rhs = stmt.strip_prefix(&done_prefix)?.trim();
        let (chamfer, args) = if let Some(rest) = rhs.strip_prefix("m.brep.fillet(") {
            (false, rest.strip_suffix(')')?)
        } else if let Some(rest) = rhs.strip_prefix("m.brep.chamfer(") {
            (true, rest.strip_suffix(')')?)
        } else {
            return None;
        };
        let mut parts = args.splitn(3, ',');
        let _base = parts.next()?.trim();
        let size_str = parts.next()?.trim();
        let opts = parts.next()?.trim();
        let size = size_str
            .strip_suffix("mm")
            .unwrap_or(size_str)
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)?;
        let has_custom_mode = opts.contains("mode:") || opts.contains("tension:");
        let inner = opts.strip_prefix('{')?.strip_suffix('}')?.trim();
        let edges_part = inner.strip_prefix("edges:")?.trim();
        // Trim any trailing `mode: ...` / `tension: ...` options after the edge selector.
        let edges = edges_part
            .split(" mode:")
            .next()
            .unwrap_or(edges_part)
            .split(" tension:")
            .next()
            .unwrap_or(edges_part)
            .trim();
        let is_top = self.cap_side_of_edges_expr(solid_name, edges)?;
        Some(CapBevelPostOp { is_top, size, chamfer, has_custom_mode })
    }

    /// Remove preserved post-op statements belonging to `solid_name`. Returns true if any existed.
    pub fn drop_post_ops(&mut self, solid_name: &str) -> bool {
        let before = self.tail.len();
        self.tail.retain(|entry| {
            decode_post_ops(entry).is_none_or(|(name, _, _)| name != solid_name)
        });
        self.tail.len() != before
    }

    /// Keep preserved post-op cap face selectors synced when a sketch solid switches between
    /// straight `m.brep.extrude` (`.top`/`.bottom`) and tapered/twisted `m.brep.loft` (`.end`/`.start`).
    pub fn sync_post_ops_cap_names(&mut self, solid_name: &str, to_loft: bool) {
        if to_loft {
            self.rewrite_post_ops_extrude_to_loft(solid_name);
        } else {
            let top_from = format!("{solid_name}_body.end");
            let top_to = format!("{solid_name}_body.top");
            let bot_from = format!("{solid_name}_body.start");
            let bot_to = format!("{solid_name}_body.bottom");
            for entry in &mut self.tail {
                let Some((name, base, body)) = decode_post_ops(entry) else { continue };
                if name != solid_name {
                    continue;
                }
                let base = base.to_string();
                let rewritten = replace_ident_token(&replace_ident_token(body, &top_from, &top_to), &bot_from, &bot_to);
                let lines: Vec<String> = rewritten.lines().map(str::to_string).collect();
                *entry = encode_post_ops(solid_name, &base, &lines);
            }
        }
    }

    fn post_ops_for(&self, solid_name: &str) -> Option<(&str, &str)> {
        self.tail.iter().find_map(|entry| {
            let (name, base, body) = decode_post_ops(entry)?;
            (name == solid_name).then_some((base, body))
        })
    }

    /// Keep only tail statements that do not directly reference a removed solid variable
    /// (preserving `m.strokes(...)`, `Flood{...}`, fills, and post-ops on surviving solids).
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

const POST_OP_PREFIX: &str = "// post-op ";

fn encode_post_ops(solid_name: &str, base_var: &str, steps: &[String]) -> String {
    let mut s = format!("{POST_OP_PREFIX}{solid_name} {base_var}");
    for step in steps {
        s.push('\n');
        s.push_str(step);
    }
    s
}

fn decode_post_ops(entry: &str) -> Option<(&str, &str, &str)> {
    let rest = entry.strip_prefix(POST_OP_PREFIX)?;
    let (header, body) = rest.split_once('\n')?;
    let (solid_name, base_var) = header.split_once(' ')?;
    Some((solid_name, base_var, body))
}

/// True if a preserved statement's first argument directly names a deleted solid's variable
/// (e.g. `m.fill(extrude1_done, ...)` or `m.support_block(wall1)`).
fn stmt_targets_removed(stmt: &str, removed: &[&str]) -> bool {
    if let Some((solid_name, _, _)) = decode_post_ops(stmt) {
        return removed.iter().any(|name| *name == solid_name);
    }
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
                let top_pts = transformed_xy(&sp.points, c, *taper, *twist);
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
                    top_taper: *taper,
                    top_twist: *twist,
                })
            }
            Make::ExtrudeRegion { z, outer, height, taper, twist, .. } if outer.len() >= 3 => {
                let c = points_centre(outer);
                let top_pts = transformed_xy(outer, c, *taper, *twist);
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
                    top_taper: *taper,
                    top_twist: *twist,
                })
            }
            Make::Wall { of, height, taper, .. } => {
                let sp = sketch.spline(of)?;
                if sp.plane.is_some() {
                    return None;
                }
                let c = sp.centre();
                let top_pts = transformed_xy(&sp.points, c, *taper, 0.0);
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
                    top_taper: *taper,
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
        } else if let Make::Loft { wall: Some(w), .. } = s.make {
            out.push(place(PlaceArg::Print(!w.sheet)));
        }
        // an extrusion's or loft's height/bevels are the script's own: no value kept beside it
        if matches!(s.make, Make::Extrude { .. } | Make::ExtrudeRegion { .. }) {
            for p in ["height", "top", "bottom"] {
                out.push(Change::Param { instance: instance.into(), name: format!("{}_{p}", s.name), value: None });
            }
        } else if matches!(s.make, Make::Loft { wall: None, .. }) {
            for p in ["top", "bottom"] {
                out.push(Change::Param { instance: instance.into(), name: format!("{}_{p}", s.name), value: None });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spiral_height_parses_optional_8th_token() {
        let flat = Spline {
            name: "s1".into(),
            points: vec![[0.0, 0.0], [10.0, 0.0]],
            z: 0.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: Some("spiral 0 0 20 5 3 0 0".into()),
            plane: None,
            project: None,
        };
        assert_eq!(flat.spiral_height(), 0.0);

        let helix = Spline {
            shape: Some("spiral 0 0 20 20 3 0 0 45.5".into()),
            ..flat.clone()
        };
        assert!((helix.spiral_height() - 45.5).abs() < 1e-9);

        let downward = Spline {
            shape: Some("spiral 0 0 20 5 2 1 30 -25".into()),
            ..flat
        };
        assert!((downward.spiral_height() + 25.0).abs() < 1e-9);
    }

    #[test]
    fn sweep_along_3d_helical_spiral_rises_in_3d_and_does_not_double_place() {
        let profile = Spline {
            name: "p".into(),
            points: (0..12)
                .map(|i| {
                    let a = i as f64 / 12.0 * std::f64::consts::TAU;
                    [2.0 * a.cos(), 2.0 * a.sin()]
                })
                .collect(),
            z: 0.0,
            smooth: true,
            closed: true,
            handles: Vec::new(),
            shape: Some("circle 0 0 2 0 0 0 0".into()),
            plane: None,
            project: None,
        };
        // 2-turn cylindrical helix of radius 15mm, height 40mm starting at z = 5mm.
        let steps = 32usize;
        let path_pts: Vec<[f64; 2]> = (0..=steps)
            .map(|i| {
                let u = i as f64 / steps as f64;
                let a = u * 2.0 * std::f64::consts::TAU;
                [15.0 * a.cos(), 15.0 * a.sin()]
            })
            .collect();
        let path = Spline {
            name: "h".into(),
            points: path_pts,
            z: 5.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: Some("spiral 0 0 15 15 2 0 0 40".into()),
            plane: None,
            project: None,
        };
        let sketch = Sketch {
            splines: vec![profile, path],
            solids: vec![Solid {
                name: "spring".into(),
                make: Make::Sweep { profile: "p".into(), path: "h".into(), path_3d: Vec::new() },
            }],
            tail: Vec::new(),
        };
        let src = sketch.source();
        // Shape comment preserves the 8th height token across source/parse roundtrip.
        let parsed = Sketch::parse(&src).expect("3D spiral sweep sketch parses");
        assert!((parsed.spline("h").unwrap().spiral_height() - 40.0).abs() < 1e-6);

        // Generated m.brep.sweep path starts at raised inner/center top Y = 45mm (5 + 40) and
        // ends at the outer base Y = 5mm.
        let sweep_line = src
            .lines()
            .find(|l| l.contains("m.brep.sweep("))
            .expect("sweep builder line present");
        let top_pos = sweep_line.find("[15mm, 45mm, 0]").expect("start point at top z=45mm");
        let base_pos = sweep_line.find("[15mm, 5mm, 0]").expect("end point at base z=5mm");
        assert!(top_pos < base_pos, "inner start (45mm) precedes outer base (5mm): {sweep_line}");

        // Off-axis workplane sweep must NOT wrap m.brep.sweep in a redundant place_on_plane.
        let mut off_axis = sketch.clone();
        off_axis.splines[1].plane = Some(SketchPlane {
            origin: [10.0, 20.0, 30.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        });
        let off_src = off_axis.source();
        assert!(
            !off_src.contains("m.brep.place(m.brep.sweep("),
            "off-axis sweep path is already in 3D script coordinates and must not be double-placed"
        );
    }

    #[test]
    fn non_uniform_elliptical_taper_roundtrips_and_converts_to_ellipse_loft() {
        let circle_pts: Vec<[f64; 2]> = (0..12)
            .map(|i| {
                let a = i as f64 / 12.0 * std::f64::consts::TAU;
                [20.0 * a.cos(), 20.0 * a.sin()]
            })
            .collect();
        let sketch = Sketch {
            splines: vec![Spline {
                name: "c1".into(),
                points: circle_pts,
                z: 0.0,
                smooth: true,
                closed: true,
                handles: Vec::new(),
                shape: Some("circle 0 0 20 0 0 0 0".into()),
                plane: None,
                project: None,
            }],
            solids: vec![Solid {
                name: "e1".into(),
                make: Make::Extrude {
                    of: "c1".into(),
                    height: 30.0,
                    top: 0.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [0.5, 1.2],
                    twist: 15.0,
                },
            }],
            tail: Vec::new(),
        };
        let src = sketch.source();
        assert!(src.contains("0.5x1.2 15"), "non-uniform taper token formatted with twist: {src}");
        assert!(src.contains("m.brep.loft(") && !src.contains("Circle{"), "non-uniform circle taper lofts smooth ellipse splines");
        let parsed = Sketch::parse(&src).expect("non-uniform taper sketch parses cleanly");
        match &parsed.solids[0].make {
            Make::Extrude { taper, twist, .. } => {
                assert!((taper[0] - 0.5).abs() < 1e-6 && (taper[1] - 1.2).abs() < 1e-6, "parsed taper {taper:?}");
                assert!((twist - 15.0).abs() < 1e-6);
            }
            other => panic!("expected Extrude, got {other:?}"),
        }

        // Convert to Loft produces a true elliptical top spline with semi-axes 10mm x 24mm (rotated 15°).
        let mut conv = parsed;
        let top_name = conv.convert_extrude_to_loft("e1").expect("convert elliptical extrude to loft");
        let top_sp = conv.spline(&top_name).expect("converted top spline");
        let (sn, cs) = (-15.0f64).to_radians().sin_cos();
        let (mut max_x, mut max_y) = (0.0f64, 0.0f64);
        for p in &top_sp.points {
            let ux = (p[0] * cs - p[1] * sn).abs();
            let uy = (p[0] * sn + p[1] * cs).abs();
            max_x = max_x.max(ux);
            max_y = max_y.max(uy);
        }
        assert!((max_x - 10.0).abs() < 0.05 && (max_y - 24.0).abs() < 0.05, "elliptical semi-axes {max_x:.2} x {max_y:.2}");
    }

    #[test]
    fn ellipse_bevel_limit_and_cap_post_op_helpers() {
        // Circle keeps 0.8 * r; elongated ellipse is bounded by 0.81 * b^2 / a.
        assert!((ellipse_bevel_limit(50.0, 50.0) - 40.0).abs() < 1e-9);
        let lim = ellipse_bevel_limit(98.45, 43.6);
        assert!(lim > 15.0 && lim < 15.9, "ellipse limit should sit just inside R_min (~15.88), got {lim}");

        let pts: Vec<[f64; 2]> = (0..12)
            .map(|i| {
                let a = i as f64 / 12.0 * std::f64::consts::TAU;
                [98.45 * a.cos(), 43.6 * a.sin()]
            })
            .collect();
        let mut sk = Sketch {
            splines: vec![Spline {
                name: "spline1".into(),
                points: pts,
                z: 0.0,
                smooth: true,
                closed: true,
                handles: Vec::new(),
                shape: Some("circle 0 0 98.45 43.6 0 0 0".into()),
                plane: None,
                project: None,
            }],
            solids: vec![Solid {
                name: "extrude1".into(),
                make: Make::Extrude {
                    of: "spline1".into(),
                    height: 120.0,
                    top: 0.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                },
            }],
            tail: vec![encode_post_ops(
                "extrude1",
                "extrude1_done_base",
                &["let extrude1_done = m.brep.fillet(extrude1_done_base, 12mm, {edges: m.edge(extrude1_body.side(0), extrude1_body.top, {chain: true})})".into()],
            )],
        };
        let src = sk.source();
        assert!(src.contains("max: 15.6"), "extrude1_top max should use ellipse_bevel_limit:\n{src}");

        let cap = sk.sole_cap_bevel_post_op("extrude1").expect("detects sole cap bevel post-op");
        assert!(cap.is_top && !cap.chamfer && !cap.has_custom_mode && (cap.size - 12.0).abs() < 1e-9);

        // Switching to loft rewrites `.top` -> `.end` and stays recognized; switching back restores `.top`.
        sk.sync_post_ops_cap_names("extrude1", true);
        let cap_loft = sk.sole_cap_bevel_post_op("extrude1").expect("recognized after .top -> .end");
        assert!(cap_loft.is_top);
        assert!(sk.source().contains("extrude1_body.end"));

        sk.sync_post_ops_cap_names("extrude1", false);
        assert!(sk.source().contains("extrude1_body.top"));

        // Custom fillet modes are flagged so procedural preview defers to the exact kernel.
        sk.tail = vec![encode_post_ops(
            "extrude1",
            "extrude1_done_base",
            &["let extrude1_done = m.brep.fillet(extrude1_done_base, 8mm, {edges: m.edge(extrude1_body.side(0), extrude1_body.bottom) mode: @g2})".into()],
        )];
        let cap_g2 = sk.sole_cap_bevel_post_op("extrude1").expect("detects G2 bottom cap bevel");
        assert!(!cap_g2.is_top && cap_g2.has_custom_mode && (cap_g2.size - 8.0).abs() < 1e-9);

        assert!(sk.drop_post_ops("extrude1"));
        assert!(!sk.has_post_ops("extrude1"));
    }
}
