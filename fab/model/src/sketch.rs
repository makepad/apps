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
    /// Through closed splines, bottom to top.
    Loft(Vec<String>),
    /// A closed spline raised `height` mm off its plane, its top and bottom edges bevelled (mm;
    /// none at 0), round or with a chamfer. Height and bevels are the script's params, each with
    /// a handle in the view (a drag sets it) and a field in the part's panel.
    /// `taper`: the top outline scaled about its middle (1: straight up).
    Extrude { of: String, height: f64, top: f64, bottom: f64, chamfer: bool, taper: f64 },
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


/// The marker the script starts with: what makes a script a sketch.
pub const MARK: &str = "// Fab sketch:";

/// The script's helpers: a spline's points closed, its outline (a section's sketch, about the
/// bed's origin).
const HELPERS: &str = r#"fn closed(s) { return for i in 0..s.points.len() + 1 { if i == s.points.len() { s.points[0] } else { s.points[i] } } }
fn outline(s) { return if s.smooth { Path{from: s.points[0] segs: [SplineTo{points: for i in 1..s.points.len() + 1 { closed(s)[i] }}]} } else { Polygon{points: s.points} } }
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
fn exact_outline(sp: &Spline, k: f64, grow: f64) -> Option<String> {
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
            let (sn, cs) = turn.to_radians().sin_cos();
            let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|p| [at[0] + p[0] * cs - p[1] * sn, at[1] + p[0] * sn + p[1] * cs]);
            Some(format!("Polygon{{points: [{}] fillet: {}}}", pts(&corners), if r > 1e-6 { mm(r) } else { "0".into() }))
        }
        _ => None,
    }
}

fn pts(points: &[[f64; 2]]) -> String {
    points.iter().map(|p| format!("[{}, {}]", mm(p[0]), mm(p[1]))).collect::<Vec<_>>().join(" ")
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
            Make::Loft(of) => of.iter().map(String::as_str).collect(),
            Make::Extrude { of: s, .. } | Make::Lathe(s) => vec![s.as_str()],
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
            Make::Loft(of) => {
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
            Make::Extrude { of: s, height: h, .. } => {
                if !get(s)?.closed {
                    return Err("Extrude: the spline must be closed".into());
                }
                if *h <= 0.0 {
                    return Err("Extrude: the height must be above zero".into());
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
            // each section one smooth curve through as many points along its outline as every
            // other's: shapes of any kind and count of corners loft together
            Make::Loft(of) => {
                let mut of: Vec<&Spline> = of.iter().filter_map(|n| self.spline(n)).collect();
                of.sort_by(|a, b| a.z.total_cmp(&b.z));
                let sections: Vec<String> = of.iter().map(|s| {
                    let ring = resample(&curve(&s.points, s.smooth, true, 12), LOFT_POINTS);
                    let through: Vec<[f64; 2]> = ring[1..].iter().copied().chain(std::iter::once(ring[0])).collect();
                    format!("Section{{sketch: Path{{from: {} segs: [SplineTo{{points: [{}]}}]}} at: {}}}", pts(&ring[..1]), pts(&through), mm(s.z))
                }).collect();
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
                if let (Some(own), Some(grown)) = (exact_outline(sp, 1.0, 0.0), exact_outline(sp, 1.0, d)) {
                    let (outer, inner) = if *outward { (grown, own) } else { (own, grown) };
                    if (taper - 1.0).abs() < 1e-6 {
                        return format!("m.brep.subtract(m.brep.extrude({{sketch: {outer} plane: @xz height: {} at: [0, {s}.z, 0]}}), m.brep.extrude({{sketch: {inner} plane: @xz height: {} at: [0, {s}.z - 1mm, 0]}}))", mm(*height), mm(height + 2.0));
                    }
                    // tapered: its sides scale (the wall's thickness with them), the cutter's
                    // a millimetre past each end on the same slope
                    let at = |k: f64| 1.0 + (taper - 1.0) * k;
                    let side = |g: f64, z0: f64, k0: f64, z1: f64, k1: f64| -> Option<String> { Some(format!(
                        "m.brep.loft({{sections: [Section{{sketch: {} at: {}}} Section{{sketch: {} at: {}}}] plane: @xz}})",
                        exact_outline(sp, at(k0), g * at(k0))?, mm(z0), exact_outline(sp, at(k1), g * at(k1))?, mm(z1))) };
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
            // tapered: a loft from the outline to the same scaled about its middle
            Make::Extrude { of: s, taper, .. } if (taper - 1.0).abs() > 1e-6 => {
                let Some(sp) = self.spline(s) else { return String::new() };
                // a shape the kernel draws exactly: both ends exact (round corners stay round)
                if let (Some(foot), Some(top)) = (exact_outline(sp, 1.0, 0.0), exact_outline(sp, *taper, 0.0)) {
                    return format!("m.brep.loft({{sections: [Section{{sketch: {foot} at: {s}.z}} Section{{sketch: {top} at: {s}.z + HEIGHT}}] plane: @xz}})");
                }
                let top = scaled(&sp.points, sp.centre(), *taper);
                format!("m.brep.loft({{sections: [Section{{sketch: outline({s}) at: {s}.z}} Section{{sketch: {} at: {s}.z + HEIGHT}}] plane: @xz}})", sketch_text(&top, sp.smooth))
            }
            // (a round-cornered rectangle or a circle extruded exactly: [`exact_outline`])
            Make::Extrude { of: s, .. } => {
                let exact = self.spline(s).and_then(|sp| exact_outline(sp, 1.0, 0.0));
                format!("m.brep.extrude({{sketch: {} plane: @xz height: HEIGHT at: [0, {s}.z, 0]}})", exact.unwrap_or_else(|| format!("outline({s})")))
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
                Make::Loft(_) => "loft".to_string(),
                Make::Extrude { .. } => "extrude".to_string(),
                Make::Lathe(_) => "lathe".to_string(),
                Make::Sweep { .. } => "sweep".to_string(),
                Make::Wall { .. } => "wall".to_string(),
            };
            let of = solid.make.splines().join(" ");
            let extra = match &solid.make {
                Make::Extrude { chamfer, taper, .. } => format!("{} {taper}", if *chamfer { " chamfer" } else { " round" }),
                Make::Sweep { .. } => " profile-path".to_string(),
                Make::Wall { height, thickness, outward, sheet, taper, .. } => format!(" {} {} {} {} {taper}", mm(*height), mm(*thickness), if *outward { "out" } else { "in" }, if *sheet { "sheet" } else { "solid" }),
                _ => String::new(),
            };
            out.push_str(&format!("// {tag}: {of}{extra} => {n}\n"));
            match (&solid.make, self.spline(solid.make.splines()[0])) {
                // an extrusion: its height and bevels as params, each with a handle (from its
                // middle up; down from the top and up from the bottom at its rightmost point)
                (Make::Extrude { of: s, height, top, bottom, chamfer, .. }, Some(sp)) => {
                    let c = sp.centre();
                    let edge = sp.points.iter().copied().fold([f64::MIN, 0.0], |a, p| if p[0] > a[0] { p } else { a });
                    let (lo, hi) = sp.points.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
                    // each bevel at most 40 % of the height and of the shorter side: the top's and the
                    // bottom's fillets never meet (where the kernel's fillet fails, slowly)
                    let most = (height * 0.4).min((hi[0] - lo[0]).min(hi[1] - lo[1]) * 0.4).max(0.1);
                    let (top, bottom) = (&top.min(most), &bottom.min(most));
                    let round = if *chamfer { "chamfer" } else { "fillet" };
                    out.push_str(&format!("let {n}_height = param({}, min: 0.2mm, max: 400mm, label: \"Height\", group: \"{n}\")\n", mm(*height)));
                    // (lengths with their unit, 0 as well: a bare number is a plain number to the
                    // handles, its drag in metres against limits in millimetres)
                    let len = |v: f64| if mm(v) == "0" { "0mm".to_string() } else { mm(v) };
                    out.push_str(&format!("let {n}_top = param({}, min: 0mm, max: {}, label: \"Top bevel\", group: \"{n}\")\n", len(*top), len(most)));
                    out.push_str(&format!("let {n}_bottom = param({}, min: 0mm, max: {}, label: \"Bottom bevel\", group: \"{n}\")\n", len(*bottom), len(most)));
                    out.push_str(&format!("let {n}_body = {}\n", self.builder(&solid.make).replace("HEIGHT", &format!("{n}_height"))));
                    // (a bevel of 0 is none: a kernel's fillet needs a size; the part is emitted
                    // by the solid's name, whichever step it ends at)
                    out.push_str(&format!("let {n}_up = if {n}_top > 0 {{ m.brep.{round}({n}_body, {n}_top, {{edges: {{top: true}}}}) }} else {{ {n}_body }}\n"));
                    out.push_str(&format!("let {n}_done = if {n}_bottom > 0 {{ m.brep.{round}({n}_up, {n}_bottom, {{edges: {{bottom: true}}}}) }} else {{ {n}_up }}\n"));
                    let (cx, cy, ex, ey) = (mm(c[0]), mm(-c[1]), mm(edge[0]), mm(-edge[1]));
                    out.push_str(&format!("handle({n}_height, Arrow{{from: [{cx}, {s}.z, {cy}] to: [{cx}, {s}.z + {n}_height, {cy}]}})\n"));
                    // (the bevels' arrows start a millimetre outside their edge: at a bevel of 0 an
                    // arrow from the edge to itself has no direction, and a drag along it none)
                    out.push_str(&format!("handle({n}_top, Arrow{{from: [{ex}, {s}.z + {n}_height + 1mm, {ey}] to: [{ex}, {s}.z + {n}_height - {n}_top, {ey}]}})\n"));
                    out.push_str(&format!("handle({n}_bottom, Arrow{{from: [{ex}, {s}.z - 1mm, {ey}] to: [{ex}, {s}.z + {n}_bottom, {ey}]}})\n"));
                    out.push_str(&format!("object({n}_done, name: \"{n}\")\n"));
                }
                _ => out.push_str(&format!("let {n} = {}\nobject({n})\n", self.builder(&solid.make))),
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
        // params the script declares (an extrusion's height and bevels): by name
        let mut params: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for line in source.lines().map(str::trim) {
            // a shape's parameters: the line before its spline
            if let Some((name, params)) = line.strip_prefix("// shape ").and_then(|l| l.split_once(": ")) {
                shape = Some((name.to_string(), params.to_string()));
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
                let make = match (note.0, words.as_slice()) {
                    ("loft", of) if !of.is_empty() => Some(Make::Loft(of.iter().map(|s| s.to_string()).collect())),
                    ("extrude", [s, style, rest @ ..]) => Some(Make::Extrude { of: s.to_string(), height: num(style).unwrap_or(10.0), top: 0.0, bottom: 0.0, chamfer: *style == "chamfer", taper: rest.first().and_then(|t| t.parse().ok()).unwrap_or(1.0) }),
                    ("lathe", [s]) => Some(Make::Lathe(s.to_string())),
                    ("wall", [of, rim, h, t, way, kind, rest @ ..]) => Some(Make::Wall { of: of.to_string(), rim: rim.to_string(), height: num(h)?, thickness: num(t)?, outward: *way == "out", sheet: *kind == "sheet", taper: rest.first().and_then(|t| t.parse().ok()).unwrap_or(1.0) }),
                    ("sweep", [profile, path, "profile-path"]) => Some(Make::Sweep { profile: profile.to_string(), path: path.to_string() }),
                    _ => None,
                };
                pending = make.map(|m| (m, named));
                continue;
            }
            // an extrusion is emitted by its name (`object(e1_done, name: "e1")`)
            if let Some(named) = line.strip_prefix("object(").and_then(|l| l.split_once("name: \"")).and_then(|(_, n)| n.split_once('"')).map(|(n, _)| n) {
                if pending.as_ref().is_some_and(|(_, n)| n.as_deref() == Some(named)) {
                    let (mut make, _) = pending.take()?;
                    if let Make::Extrude { height, top, bottom, .. } = &mut make {
                        let p = |k: &str| params.get(&format!("{named}_{k}")).copied();
                        *height = p("height").unwrap_or(*height);
                        *top = p("top").unwrap_or(0.0);
                        *bottom = p("bottom").unwrap_or(0.0);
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
                if let Make::Extrude { height, top, bottom, .. } = &mut make {
                    let p = |k: &str| params.get(&format!("{name}_{k}")).copied();
                    *height = p("height").unwrap_or(*height);
                    *top = p("top").unwrap_or(0.0);
                    *bottom = p("bottom").unwrap_or(0.0);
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

    /// Its splines and solids less `gone` (splines), with the solids made of them.
    pub fn without(&self, gone: &[String]) -> Sketch {
        Sketch {
            splines: self.splines.iter().filter(|s| !gone.contains(&s.name)).cloned().collect(),
            solids: self.solids.iter().filter(|s| !s.make.splines().iter().any(|n| gone.iter().any(|g| g == n))).cloned().collect(),
        }
    }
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
        // an extrusion's height and bevels are the script's own: no value kept beside it
        if let Make::Extrude { .. } = s.make {
            for p in ["height", "top", "bottom"] {
                out.push(Change::Param { instance: instance.into(), name: format!("{}_{p}", s.name), value: None });
            }
        }
    }
    out
}
