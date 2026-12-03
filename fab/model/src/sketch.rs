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

/// One spline: its points on the bed (plate mm), its plane's height, how the points join and
/// whether it closes on its first point.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    pub name: String,
    pub points: Vec<[f64; 2]>,
    pub z: f64,
    pub smooth: bool,
    pub closed: bool,
    /// A parametric shape's parameters (the sketch tool reads and writes them: `api::SketchShape`),
    /// its outline in `points`; none for a spline drawn point by point.
    pub shape: Option<String>,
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

/// A spline's line: smooth, a Catmull-Rom curve (`per` steps a span) through every point; straight,
/// its corners; closed back to the first when `closed`. (The plate view draws the same.)
pub fn curve(points: &[[f64; 2]], smooth: bool, closed: bool, per: usize) -> Vec<[f64; 2]> {
    let n = points.len();
    if !smooth || n < 3 {
        let mut out = points.to_vec();
        if closed && n > 2 {
            out.push(points[0]);
        }
        return out;
    }
    let at = |i: isize| -> [f64; 2] {
        if closed { points[i.rem_euclid(n as isize) as usize] } else { points[i.clamp(0, n as isize - 1) as usize] }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * per + 1);
    for i in 0..spans as isize {
        let [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        for k in 0..per {
            let t = k as f64 / per as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push(std::array::from_fn(|c| {
                0.5 * (2.0 * p1[c] + (p2[c] - p0[c]) * t + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t2
                    + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t3)
            }));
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

/// A closed outline (its points, smooth or straight) grown by `d` mm (shrunk below 0), as a
/// sketch's text: a smooth one a curve through its offset samples, a straight one its corners
/// mitred.
fn offset_points(points: &[[f64; 2]], smooth: bool, d: f64) -> Vec<[f64; 2]> {
    let ring = if smooth { resample(&curve(points, true, true, 12), 96) } else { points.to_vec() };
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

/// A closed outline (its points, smooth or straight) grown by `d` mm (shrunk below 0), as a
/// sketch's text.
fn offset_sketch(points: &[[f64; 2]], smooth: bool, d: f64) -> String {
    sketch_text(&offset_points(points, smooth, d), smooth)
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
    /// Its points' middle (the middle of their box).
    pub fn centre(&self) -> [f64; 2] {
        let (lo, hi) = self.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        });
        [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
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
                if of.windows(2).any(|w| (w[0].z - w[1].z).abs() < 1e-6) {
                    return Err("Loft: its splines must each be at another height (move one up with the widget's Z arrow, or G then Z)".into());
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

    /// The builder of `make` (about the bed's origin, the script frame: Y up, Z toward the bed's
    /// front).
    fn builder(&self, make: &Make) -> String {
        match make {
            // Matching straight polygons keep crisp corners, matching smooth splines keep their
            // exact control loops, and mixed shapes resample cleanly so any pair lofts together.
            Make::Loft { of, .. } => {
                let mut of: Vec<&Spline> = of.iter().filter_map(|n| self.spline(n)).collect();
                of.sort_by(|a, b| a.z.total_cmp(&b.z));
                let all_straight = !of.is_empty() && of.iter().all(|s| !s.smooth);
                let straight_rings: Option<Vec<Vec<[f64; 2]>>> = if all_straight {
                    let rings: Vec<Vec<[f64; 2]>> = of.iter().map(|s| dedup_ring(&s.points)).collect();
                    let n0 = rings[0].len();
                    (n0 >= 3 && rings.iter().all(|r| r.len() == n0)).then_some(rings)
                } else {
                    None
                };
                let all_smooth = !of.is_empty() && of.iter().all(|s| s.smooth && s.points.len() >= 3);
                let sections: Vec<String> = if let Some(rings) = straight_rings {
                    of.iter()
                        .zip(&rings)
                        .map(|(s, ring)| format!("Section{{sketch: Polygon{{points: [{}]}} at: {}}}", pts(ring), mm(s.z)))
                        .collect()
                } else if all_smooth {
                    of.iter()
                        .map(|s| format!("Section{{sketch: {} at: {}}}", sketch_text(&s.points, true), mm(s.z)))
                        .collect()
                } else {
                    of.iter()
                        .map(|s| {
                            let ring = resample(&curve(&s.points, s.smooth, true, 12), LOFT_POINTS);
                            let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
                            format!("Section{{sketch: Path{{from: {} segs: [SplineTo{{points: [{}]}}]}} at: {}}}", pts(&ring[..1]), pts(&through), mm(s.z))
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
                    let grown = offset_sketch(&sp.points, sp.smooth, if *outward { t } else { -t });
                    let (outer, inner) = if *outward { (grown, format!("outline({s})")) } else { (format!("outline({s})"), grown) };
                    return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {s}.z, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {s}.z - 1mm, 0]}}))", mm(*height), mm(height + 2.0));
                }
                // tapered: each side a loft from its outline to the same scaled about the middle;
                // the cutter's reaching a millimetre past each end, scaled on the same slope
                let c = sp.centre();
                let ring = if sp.smooth { resample(&curve(&sp.points, true, true, 12), 96) } else { sp.points.clone() };
                let grown = offset_points(&sp.points, sp.smooth, if *outward { t } else { -t });
                let (outer, inner) = if *outward { (grown, ring) } else { (ring, grown) };
                let at = |k: f64| 1.0 + (taper - 1.0) * k;
                let loft = |p: &[[f64; 2]], z0: f64, k0: f64, z1: f64, k1: f64| format!(
                    "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                    sketch_text(&scaled(p, c, at(k0)), sp.smooth), mm(z0), sketch_text(&scaled(p, c, at(k1)), sp.smooth), mm(z1));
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
                let top = transformed(&sp.points, sp.centre(), *taper, *twist);
                format!("m.brep.loft({{sections: [Section{{sketch: outline({s}) at: {s}.z}} Section{{sketch: {} at: {s}.z + HEIGHT}}] plane: @xz}})", sketch_text(&top, sp.smooth))
            }
            // (a round-cornered rectangle or a circle extruded exactly: [`exact_outline`])
            Make::Extrude { of: s, .. } => {
                let exact = self.spline(s).and_then(|sp| exact_outline(sp, 1.0, 0.0, 0.0));
                format!("m.brep.extrude({{sketch: {} plane: @xz height: HEIGHT at: [0, {s}.z, 0]}})", exact.unwrap_or_else(|| format!("outline({s})")))
            }
            Make::ExtrudeRegion { z, outer, holes, height, taper, twist, .. } => {
                let z_s = if mm(*z) == "0" { "0mm".to_string() } else { mm(*z) };
                if (taper - 1.0).abs() > 1e-6 || twist.abs() > 1e-6 {
                    let c = points_centre(outer);
                    let top = transformed(outer, c, *taper, *twist);
                    let outer_loft = format!(
                        "m.brep.loft({{sections: [Section{{sketch: Polygon{{points: [{}]}} at: {z_s}}} Section{{sketch: Polygon{{points: [{}]}} at: {z_s} + HEIGHT}}] plane: @xz}})",
                        pts(outer),
                        pts(&top),
                    );
                    if holes.is_empty() {
                        outer_loft
                    } else {
                        let h_ref = height.max(0.2);
                        let at = |k: f64| (1.0 + (taper - 1.0) * k).max(0.05);
                        let mut expr = outer_loft;
                        for hole in holes {
                            let h_lo = transformed(hole, c, at(-1.0 / h_ref), twist * (-1.0 / h_ref));
                            let h_hi = transformed(hole, c, at(1.0 + 1.0 / h_ref), twist * (1.0 + 1.0 / h_ref));
                            let cut = format!(
                                "m.brep.loft({{sections: [Section{{sketch: Polygon{{points: [{}]}} at: {z_s} - 1mm}} Section{{sketch: Polygon{{points: [{}]}} at: {z_s} + HEIGHT + 1mm}}] plane: @xz}})",
                                pts(&h_lo),
                                pts(&h_hi),
                            );
                            expr = format!("m.brep.subtract({expr}, {cut})");
                        }
                        expr
                    }
                } else if holes.is_empty() {
                    format!("m.brep.extrude({{sketch: Polygon{{points: [{}]}} plane: @xz height: HEIGHT at: [0, {z_s}, 0]}})", pts(outer))
                } else {
                    let mut shapes = Vec::with_capacity(1 + holes.len());
                    shapes.push(format!("Polygon{{points: [{}]}}", pts(outer)));
                    for hole in holes {
                        shapes.push(format!("Polygon{{points: [{}]}}", pts(hole)));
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
                let sketch = if s.smooth && s.closed {
                    let through: Vec<[f64; 2]> = prof[1..].iter().copied().chain(std::iter::once(prof[0])).collect();
                    format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&prof[..1]), pts(&through))
                } else {
                    format!("Polygon{{points: [{}]}}", pts(&prof))
                };
                format!("m.brep.revolve({{sketch: {sketch} at: [{}, {}, {}]}})", mm(x0), mm(s.z), mm(-y0))
            }
            Make::Sweep { profile, path } => {
                let (Some(p), Some(path)) = (self.spline(profile), self.spline(path)) else { return String::new() };
                let c = p.centre();
                let local: Vec<[f64; 2]> = p.points.iter().map(|q| [q[0] - c[0], q[1] - c[1]]).collect();
                let sketch = if p.smooth {
                    let through: Vec<[f64; 2]> = local[1..].iter().copied().chain(std::iter::once(local[0])).collect();
                    format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", pts(&local[..1]), pts(&through))
                } else {
                    format!("Polygon{{points: [{}]}}", pts(&local))
                };
                let along = if path.smooth { path.points.clone() } else { path.edges() };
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
                let mut secs: Vec<&Spline> = of.iter().filter_map(|s| self.spline(s)).collect();
                secs.sort_by(|a, b| a.z.total_cmp(&b.z));
                let span_of = |sp: &Spline| {
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
                    });
                    (hi[0] - lo[0]).min(hi[1] - lo[1]).max(0.2)
                };
                let (lo_sp, hi_sp) = (secs.first().copied(), secs.last().copied());
                let height = match (lo_sp, hi_sp) {
                    (Some(a), Some(b)) => (b.z - a.z).abs().max(0.2),
                    _ => 10.0,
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
                out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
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
                    out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.fillet({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ if {n}_bottom < 0 {{ m.brep.chamfer({n}_up, 0mm - {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ m.brep.place({n}_up, {{}}) }} }}\n"));
                    let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                    out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {s}.z, {cy}] to: [{cx}, {s}.z + {n}_height, {cy}]}})\n"));
                    // (the bevels' arrows stay oriented inward so positive drags fillet and opposite
                    // drags past 0 chamfer, even when already chamfered)
                    out.push_str(&format!("let {n}_top_from = if {n}_top < 0 {{ {s}.z + {n}_height - {n}_top + 1mm }} else {{ {s}.z + {n}_height + 1mm }}\n"));
                    out.push_str(&format!("let {n}_bottom_from = if {n}_bottom < 0 {{ {s}.z + {n}_bottom - 1mm }} else {{ {s}.z - 1mm }}\n"));
                    out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {n}_top_from, {ey}] to: [{ex}, {s}.z + {n}_height - {n}_top, {ey}]}})\n"));
                    out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {n}_bottom_from, {ey}] to: [{ex}, {s}.z + {n}_bottom, {ey}]}})\n"));
                    out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                }
                _ => out.push_str(&format!("let {n} = {}\nobject({n})\n", self.builder(&solid.make))),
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
                sketch.splines.push(Spline { name: name.into(), points, z: num(z)?, smooth: smooth.trim() == "true", closed: closed.trim() == "true", shape });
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
                (r.points, r.smooth, r.closed, r.shape, r.z) = (points, of.smooth, of.closed, shape, of.z + height);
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
                let top_pts: Vec<[f64; 2]> = transformed(&base.points, base.centre(), taper, twist)
                    .into_iter()
                    .map(round_pt)
                    .collect();
                let top_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: top_name.clone(),
                    points: top_pts,
                    z: ((base.z + height) * 1000.0).round() / 1000.0,
                    smooth: base.smooth,
                    closed: true,
                    shape: None,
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
                let bot_pts: Vec<[f64; 2]> = dedup_ring(&outer).into_iter().map(round_pt).collect();
                if bot_pts.len() < 3 {
                    return Err("Extruded region outline has too few points.".into());
                }
                let c = points_centre(&bot_pts);
                let top_pts: Vec<[f64; 2]> = transformed(&bot_pts, c, taper, twist)
                    .into_iter()
                    .map(round_pt)
                    .collect();
                let bot_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: bot_name.clone(),
                    points: bot_pts,
                    z: (z * 1000.0).round() / 1000.0,
                    smooth: false,
                    closed: true,
                    shape: None,
                });
                let top_name = self.free_name("spline");
                self.splines.push(Spline {
                    name: top_name.clone(),
                    points: top_pts,
                    z: ((z + height) * 1000.0).round() / 1000.0,
                    smooth: false,
                    closed: true,
                    shape: None,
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
                if secs.len() < 2 {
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
