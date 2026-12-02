//! Meshes made in code: a list of vertices (position, normal) and triangles that the guardrail (guardrail.rs: its
//! beam, posts, bolts and grass) and the mesh scenes' prototypes (mesh_scene.rs) are built with. A builder can also
//! mark the vertices it adds with the attributes a mesh scene's surface reads per hit (a material id and four free
//! parameters, `Builder::mark`), and mark a material as a sheet (a leaf: thin, seen from both sides, passing some of
//! the light, `Builder::mark_sheet`); the guardrail never marks, and its meshes carry none.
use makepad_draw::*;

use super::mesh_scene::{Prototype, VertexAttr};

/// Vertices and triangles as they are added, and from which vertex on each attribute holds (`mark`).
#[derive(Default)]
pub struct Builder {
    pub positions: Vec<Vec3f>,
    pub normals: Vec<Vec3f>,
    pub indices: Vec<u32>,
    /// (first vertex, its attribute) in the order marked: a vertex takes the last mark at or before it.
    marks: Vec<(u32, Mark)>,
    /// The thinnest part added so far (`bar`'s and `ball`'s widths, a sheet's `sheet_width`), metres: how fine a
    /// lookup's rays must be to see it.
    pub finest: f32,
    /// The thinnest solid part added so far (sheets left out).
    pub solid_finest: f32,
    /// The materials marked as sheets, a bit per material id.
    pub sheets: u64,
    /// Vertices whose parameters were set after they were added (`params_of`): they keep their material.
    fixed: Vec<(u32, [f32; 4])>,
}

/// A strip hanging by its own weight (`Builder::ribbon`): where it starts and the way it leaves, the axis its width
/// lies along (made square to the way), its length and half width, how much it droops (radians a strip of length 1
/// turns toward the ground over its length, under the weight still beyond each point), how much it twists about itself
/// and how far its two halves fold up from flat (radians), and the wind it turns toward (unit) by `wind_turn` a length.
#[derive(Clone, Copy, Debug)]
pub struct Ribbon {
    pub base: Vec3f,
    pub dir: Vec3f,
    pub width_axis: Vec3f,
    pub len: f32,
    pub half_wide: f32,
    pub droop: f32,
    pub twist: f32,
    pub fold: f32,
    pub wind: Vec3f,
    pub wind_turn: f32,
}

/// `d` (unit) turned toward `target` (unit) by `ang` radians, never past it.
pub fn turn_toward(d: Vec3f, target: Vec3f, ang: f32) -> Vec3f {
    let axis = Vec3f::cross(d, target);
    let s = axis.length();
    if s < 1.0e-7 || ang <= 0.0 {
        return d;
    }
    let axis = axis * (1.0 / s);
    let a = ang.min(s.atan2(d.dot(target)));
    (d * a.cos() + Vec3f::cross(axis, d) * a.sin()).normalize()
}

/// What the vertices from a mark on carry: one attribute, or a material with their distances along a line.
#[derive(Clone, Copy, Debug)]
enum Mark {
    Fixed(VertexAttr),
    Along { material: u8, a: Vec3f, b: Vec3f },
}

impl Builder {
    pub fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    /// The vertices added from now on carry `material` and the free parameters `params` (until the next mark).
    pub fn mark(&mut self, material: u8, params: [f32; 4]) {
        self.marks.push((self.positions.len() as u32, Mark::Fixed(VertexAttr { material, params })));
    }

    /// [`Self::mark`] for a sheet's material (a leaf, a petal): its triangles are thin, seen from both sides, and pass
    /// the share of the light their surface's translucency says (mesh_scene.rs `Prototype::with_sheets`).
    pub fn mark_sheet(&mut self, material: u8, params: [f32; 4]) {
        if material < 64 {
            self.sheets |= 1 << material;
        }
        self.mark(material, params);
    }

    /// A sheet `wide` metres across was added: the thinnest part, as far as a lookup's rays go (not a solid's).
    pub fn sheet_width(&mut self, wide: f32) {
        self.finest = if self.finest > 0.0 { self.finest.min(wide) } else { wide };
    }

    /// A solid part `wide` metres across was added.
    fn solid_width(&mut self, wide: f32) {
        self.finest = if self.finest > 0.0 { self.finest.min(wide) } else { wide };
        self.solid_finest = if self.solid_finest > 0.0 { self.solid_finest.min(wide) } else { wide };
    }

    /// The vertices added from now on carry `material`, and as their parameters their distances from `a` and from `b`
    /// along the line a to b (metres): a member's surface knows how near its ends (its joints) a point is, and the two
    /// summed give its length.
    pub fn mark_along(&mut self, material: u8, a: Vec3f, b: Vec3f) {
        self.marks.push((self.positions.len() as u32, Mark::Along { material, a, b }));
    }

    /// A flat face of four corners (in order round it) facing `normal`: two triangles.
    pub fn quad(&mut self, corners: [Vec3f; 4], normal: Vec3f) {
        let first = self.positions.len() as u32;
        self.positions.extend(corners);
        self.normals.extend([normal; 4]);
        self.triangle(first, first + 1, first + 2);
        self.triangle(first, first + 2, first + 3);
    }

    /// An angle bar (an L section of two flanges `flange` metres wide, no thickness) from `a` to `b`, opening toward
    /// `inward` (any direction off the axis). With `heel_out` its heel lies on the line and both flanges run off it at
    /// 45 degrees either side of `inward` (a tower's leg at its corner); otherwise one flange lies across the member in
    /// the plane square to `inward`, centred on the line, and the other runs inward from its edge (a brace in a face).
    /// Four triangles.
    pub fn angle(&mut self, a: Vec3f, b: Vec3f, flange: f32, inward: Vec3f, heel_out: bool) {
        let axis = b - a;
        let len = axis.length();
        if !(len > 0.0) {
            return;
        }
        let t = axis * (1.0 / len);
        let v = {
            let s = inward - t * inward.dot(t);
            if s.length() > 1.0e-5 { s.normalize() } else { Self::square_to(t) }
        };
        let u = Vec3f::cross(t, v);
        let (p, q, o) = if heel_out { ((v + u) * std::f32::consts::FRAC_1_SQRT_2, (v - u) * std::f32::consts::FRAC_1_SQRT_2, Vec3f::default()) } else { (u, v, u * (-0.5 * flange)) };
        let (a0, b0) = (a + o, b + o);
        self.quad([a0, b0, b0 + p * flange, a0 + p * flange], q);
        self.quad([a0, b0, b0 + q * flange, a0 + q * flange], p);
        self.solid_width(flange);
    }

    /// A round rod of `radius` from `a` to `b`: `sides` faces round it with the round normals (smooth), and with
    /// `ends` flat ends (an open tube without: where its ends are hidden in a fitting, or too small to be seen).
    pub fn rod(&mut self, a: Vec3f, b: Vec3f, radius: f32, sides: usize, ends: bool) {
        let axis = b - a;
        let len = axis.length();
        if !(len > 0.0) {
            return;
        }
        let t = axis * (1.0 / len);
        let (u, v) = {
            let u = Self::square_to(t);
            (u, Vec3f::cross(t, u))
        };
        let sides = sides.max(3);
        let first = self.positions.len() as u32;
        for k in 0..=sides {
            let phi = std::f32::consts::TAU * k as f32 / sides as f32;
            let n = u * phi.cos() + v * phi.sin();
            self.positions.extend([a + n * radius, b + n * radius]);
            self.normals.extend([n, n]);
        }
        for k in 0..sides as u32 {
            let (i, j) = (first + 2 * k, first + 2 * k + 2);
            self.triangle(i, j, i + 1);
            self.triangle(j, j + 1, i + 1);
        }
        for (end, normal, off) in [(a, -t, 0u32), (b, t, 1u32)].into_iter().filter(|_| ends) {
            let centre = self.positions.len() as u32;
            self.positions.push(end);
            self.normals.push(normal);
            for k in 0..sides as u32 {
                let (i, j) = (first + 2 * k + off, first + 2 * k + 2 + off);
                let p = [self.positions[i as usize], self.positions[j as usize]];
                let at = self.positions.len() as u32;
                self.positions.extend(p);
                self.normals.extend([normal; 2]);
                self.triangle(centre, at, at + 1);
            }
        }
        let wide = 2.0 * radius;
        self.solid_width(wide);
    }

    /// A box standing on `base`: `lateral` (from, to) out along `out`, `half_along` each way along `along`, between
    /// the heights `heights` over the base. It leans by `lean` (out, along) a metre of height about the height
    /// `pivot`. Six flat faces.
    #[allow(clippy::too_many_arguments)]
    pub fn block(&mut self, base: Vec3f, out: Vec3f, along: Vec3f, lateral: [f32; 2], half_along: f32, heights: [f32; 2], lean: (f32, f32), pivot: f32) {
        let up = vec3f(0.0, 1.0, 0.0);
        let corner = |l: usize, a: f32, h: usize| base + out * (lateral[l] + lean.0 * (heights[h] - pivot)) + along * (a * half_along + lean.1 * (heights[h] - pivot)) + up * heights[h];
        // each face: its four corners and its normal
        let faces: [([Vec3f; 4], Vec3f); 6] = [
            ([corner(0, -1.0, 0), corner(0, 1.0, 0), corner(0, 1.0, 1), corner(0, -1.0, 1)], -out),
            ([corner(1, -1.0, 0), corner(1, 1.0, 0), corner(1, 1.0, 1), corner(1, -1.0, 1)], out),
            ([corner(0, -1.0, 0), corner(1, -1.0, 0), corner(1, -1.0, 1), corner(0, -1.0, 1)], -along),
            ([corner(0, 1.0, 0), corner(1, 1.0, 0), corner(1, 1.0, 1), corner(0, 1.0, 1)], along),
            ([corner(0, -1.0, 1), corner(1, -1.0, 1), corner(1, 1.0, 1), corner(0, 1.0, 1)], up),
            ([corner(0, -1.0, 0), corner(1, -1.0, 0), corner(1, 1.0, 0), corner(0, 1.0, 0)], -up),
        ];
        for (corners, normal) in faces {
            let first = self.positions.len() as u32;
            self.positions.extend(corners);
            self.normals.extend([normal; 4]);
            self.triangle(first, first + 1, first + 2);
            self.triangle(first, first + 2, first + 3);
        }
    }

    /// A straight bar of square section `wide` across from `a` to `b`, turned about its axis so one face looks
    /// along `face` (made square to the axis; any direction off the axis). Four flat sides and its two ends.
    pub fn bar(&mut self, a: Vec3f, b: Vec3f, wide: f32, face: Vec3f) {
        let axis = b - a;
        let len = axis.length();
        if !(len > 0.0) {
            return;
        }
        let axis = axis * (1.0 / len);
        let side = {
            let s = face - axis * face.dot(axis);
            if s.length() > 1.0e-4 { s.normalize() } else { Self::square_to(axis) }
        };
        let other = Vec3f::cross(axis, side);
        let h = 0.5 * wide;
        let corner = |end: Vec3f, i: usize| end + side * (if i == 0 || i == 3 { h } else { -h }) + other * (if i < 2 { h } else { -h });
        for i in 0..4 {
            let j = (i + 1) % 4;
            let normal = (corner(Vec3f::default(), i) + corner(Vec3f::default(), j)).normalize();
            let first = self.positions.len() as u32;
            self.positions.extend([corner(a, i), corner(a, j), corner(b, j), corner(b, i)]);
            self.normals.extend([normal; 4]);
            self.triangle(first, first + 1, first + 2);
            self.triangle(first, first + 2, first + 3);
        }
        for (end, normal) in [(a, -axis), (b, axis)] {
            let first = self.positions.len() as u32;
            self.positions.extend((0..4).map(|i| corner(end, i)));
            self.normals.extend([normal; 4]);
            self.triangle(first, first + 1, first + 2);
            self.triangle(first, first + 2, first + 3);
        }
        self.solid_width(wide);
    }

    /// A ball of `radius` round `centre`: `rings` bands from pole to pole, twice as many sides round, its normals
    /// the sphere's (smooth).
    pub fn ball(&mut self, centre: Vec3f, radius: f32, rings: usize) {
        let rings = rings.max(3);
        let sides = 2 * rings;
        let first = self.positions.len() as u32;
        for r in 0..=rings {
            let theta = std::f32::consts::PI * r as f32 / rings as f32;
            for s in 0..=sides {
                let phi = std::f32::consts::TAU * s as f32 / sides as f32;
                let n = vec3f(theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin());
                self.positions.push(centre + n * radius);
                self.normals.push(n);
            }
        }
        let row = sides as u32 + 1;
        for r in 0..rings as u32 {
            for s in 0..sides as u32 {
                let (a, b) = (first + r * row + s, first + (r + 1) * row + s);
                if r > 0 {
                    self.triangle(a, a + 1, b);
                }
                if r + 1 < rings as u32 {
                    self.triangle(a + 1, b + 1, b);
                }
            }
        }
        let wide = 2.0 * radius;
        self.solid_width(wide);
    }

    /// One vertex carrying `material` and `params` (a sheet's material with `sheet`); its index. A mark is added only
    /// where the attribute changes.
    pub fn vertex(&mut self, p: Vec3f, n: Vec3f, material: u8, params: [f32; 4], sheet: bool) -> u32 {
        let attr = VertexAttr { material, params };
        let same = matches!(self.marks.last(), Some((_, Mark::Fixed(last))) if *last == attr);
        if !same {
            if sheet {
                self.mark_sheet(material, params);
            } else {
                self.mark(material, params);
            }
        }
        self.positions.push(p);
        self.normals.push(n);
        self.positions.len() as u32 - 1
    }

    /// A strip hanging from `r.base` by its own weight (a leaflet, a leaf, a blade, a strand of fibre), built along the
    /// `stations` (place along it 0..1, width there as a share of `r.half_wide`; the last of width 0 is its tip): each
    /// segment turns toward the ground by the droop times the weight still beyond it ((1 - t)^2, a cantilever), toward
    /// `r.wind` by `r.wind_turn` a length, and twists about itself; its two halves fold up by `r.fold` (a V in its
    /// normals). Its normals face up (the upper face is the one that looks at the sky). Each vertex carries `material`
    /// and the parameters [place along, side (-1, 0 on the midline, 1), extra[0], extra[1]].
    pub fn ribbon(&mut self, r: &Ribbon, stations: &[(f32, f32)], material: u8, sheet: bool, extra: [f32; 2]) {
        let down = vec3f(0.0, -1.0, 0.0);
        let mut d = r.dir.normalize();
        let w0 = r.width_axis - d * r.width_axis.dot(d);
        let mut w = if w0.length() > 1.0e-6 { w0.normalize() } else { Self::square_to(d) };
        let mut p = r.base;
        let first = self.positions.len() as u32;
        let (fs, fc) = r.fold.sin_cos();
        let mut count = 0u32;
        for j in 0..stations.len() {
            let (t, wf) = stations[j];
            if j > 0 {
                let dt = t - stations[j - 1].0;
                let load = (1.0 - 0.5 * (t + stations[j - 1].0)).powi(2);
                let ang = r.droop * load * dt * 2.2 * ((1.0 - d.dot(down).powi(2)).max(0.0) + 0.05).sqrt();
                let mut dn = turn_toward(d, down, ang);
                if r.wind_turn != 0.0 {
                    dn = turn_toward(dn, r.wind, r.wind_turn * dt);
                }
                let w1 = w - dn * w.dot(dn);
                w = if w1.length() > 1.0e-6 { w1.normalize() } else { Self::square_to(dn) };
                let (ts, tc) = (r.twist * dt).sin_cos();
                w = (w * tc + Vec3f::cross(dn, w) * ts).normalize();
                p += (d + dn) * (0.5 * r.len * dt);
                d = dn;
            }
            let face = Vec3f::cross(d, w);
            let face = if face.length() > 1.0e-6 { face.normalize() } else { vec3f(0.0, 1.0, 0.0) };
            let flip = if face.y < 0.0 { -1.0 } else { 1.0 };
            let nf = face * flip;
            if wf <= 0.0 {
                self.vertex(p, nf, material, [t, 0.0, extra[0], extra[1]], sheet);
                count += 1;
            } else {
                let h = r.half_wide * wf;
                self.vertex(p - w * h, (nf * fc - w * (fs * flip)).normalize(), material, [t, -1.0, extra[0], extra[1]], sheet);
                self.vertex(p + w * h, (nf * fc + w * (fs * flip)).normalize(), material, [t, 1.0, extra[0], extra[1]], sheet);
                count += 2;
            }
        }
        // (every station two vertices but the tip's one)
        let s = stations.len() as u32;
        if s < 2 || count != 2 * s - 1 {
            return;
        }
        for q in 0..s - 2 {
            let (a, b) = (first + 2 * q, first + 2 * q + 2);
            self.triangle(a, b, b + 1);
            self.triangle(a, b + 1, a + 1);
        }
        self.triangle(first + 2 * (s - 2), first + count - 1, first + 2 * (s - 2) + 1);
        let widest = stations.iter().map(|st| st.1).fold(0.0f32, f32::max);
        if sheet {
            self.sheet_width(2.0 * r.half_wide * widest);
        } else {
            self.solid_width((2.0 * r.half_wide * widest).max(0.004));
        }
    }

    /// A tube along `path` (a section of `sides` corners round it, scaled by `radius` at each point and by `flat` across
    /// (the frame's two axes: a flattened stalk)), its frames carried along the path without turning (parallel
    /// transport), its normals the section's, leaning by the taper. Each ring's vertices carry `material` and the
    /// parameters `params(point)`. With `ends` both ends are closed. Registers its middle width as a part's.
    #[allow(clippy::too_many_arguments)]
    pub fn tube(&mut self, path: &[Vec3f], radius: &[f32], flat: [f32; 2], sides: usize, material: u8, params: &dyn Fn(usize) -> [f32; 4], ends: bool) {
        let k = path.len();
        if k < 2 || radius.len() < k {
            return;
        }
        let sides = sides.max(3);
        let tangent = |i: usize| {
            let d = path[(i + 1).min(k - 1)] - path[i.saturating_sub(1)];
            if d.length() > 1.0e-9 { d.normalize() } else { vec3f(0.0, 1.0, 0.0) }
        };
        let mut x = Self::square_to(tangent(0));
        let first = self.positions.len() as u32;
        for i in 0..k {
            let t = tangent(i);
            let x1 = x - t * x.dot(t);
            x = if x1.length() > 1.0e-6 { x1.normalize() } else { Self::square_to(t) };
            let y = Vec3f::cross(t, x);
            let seg = (path[(i + 1).min(k - 1)] - path[i.saturating_sub(1)]).length().max(1.0e-6);
            let dr = (radius[(i + 1).min(k - 1)] - radius[i.saturating_sub(1)]) / seg;
            let attr = params(i);
            for j in 0..=sides {
                let phi = std::f32::consts::TAU * j as f32 / sides as f32;
                let (s, c) = phi.sin_cos();
                let pos = path[i] + x * (c * radius[i] * flat[0]) + y * (s * radius[i] * flat[1]);
                let n = (x * (c / flat[0]) + y * (s / flat[1])).normalize();
                self.vertex(pos, (n - t * dr).normalize(), material, attr, false);
            }
        }
        let row = sides as u32 + 1;
        for i in 0..k as u32 - 1 {
            for j in 0..sides as u32 {
                let (a, b) = (first + i * row + j, first + (i + 1) * row + j);
                self.triangle(a, b, b + 1);
                self.triangle(a, b + 1, a + 1);
            }
        }
        if ends {
            for (i, sign) in [(0usize, -1.0f32), (k - 1, 1.0)] {
                let n = tangent(i) * sign;
                let centre = self.vertex(path[i], n, material, params(i), false);
                for j in 0..sides as u32 {
                    let (a, b) = (first + i as u32 * row + j, first + i as u32 * row + j + 1);
                    let (pa, pb) = (self.positions[a as usize], self.positions[b as usize]);
                    let va = self.vertex(pa, n, material, params(i), false);
                    let vb = self.vertex(pb, n, material, params(i), false);
                    if sign < 0.0 {
                        self.triangle(centre, vb, va);
                    } else {
                        self.triangle(centre, va, vb);
                    }
                }
            }
        }
        let mid = radius[k / 2] * flat[0].min(flat[1]);
        self.solid_width(2.0 * mid);
    }

    /// A profile of (radius, height) points, bottom to top, turned round the y axis with `sides` faces (a nut, a pod, a
    /// lump), each point then placed by `place` and its normal turned by `turn`; its normals from the profile's slope.
    /// Every vertex carries `material` and `params`. Returns the first vertex (a caller may bend the points and then
    /// take `smooth_normals`).
    #[allow(clippy::too_many_arguments)]
    pub fn lathe(&mut self, profile: &[(f32, f32)], sides: usize, material: u8, params: [f32; 4], place: &dyn Fn(Vec3f) -> Vec3f, turn: &dyn Fn(Vec3f) -> Vec3f) -> u32 {
        let k = profile.len();
        let sides = sides.max(3);
        let first = self.positions.len() as u32;
        for i in 0..k {
            let (a, b) = (profile[i.saturating_sub(1)], profile[(i + 1).min(k - 1)]);
            let (dr, dy) = (b.0 - a.0, b.1 - a.1);
            let ln = (dr * dr + dy * dy).sqrt().max(1.0e-9);
            let (nr, ny) = (dy / ln, -dr / ln);
            for j in 0..=sides {
                let phi = std::f32::consts::TAU * j as f32 / sides as f32;
                let (s, c) = phi.sin_cos();
                let pos = vec3f(c * profile[i].0, profile[i].1, -s * profile[i].0);
                let n = vec3f(c * nr, ny, -s * nr);
                self.vertex(place(pos), turn(n).normalize(), material, params, false);
            }
        }
        let row = sides as u32 + 1;
        for i in 0..k as u32 - 1 {
            for j in 0..sides as u32 {
                let (a, b) = (first + i * row + j, first + (i + 1) * row + j);
                self.triangle(a, b, b + 1);
                self.triangle(a, b + 1, a + 1);
            }
        }
        let wide = profile.iter().map(|p| p.0).fold(0.0f32, f32::max);
        let size = (place(vec3f(wide, 0.0, 0.0)) - place(Vec3f::default())).length();
        self.solid_width(2.0 * size);
        first
    }

    /// The normals of the vertices from `first_vertex` on worked out again from the triangles from `first_index` on
    /// (each the area-weighted mean of its faces'): after their points were bent.
    pub fn smooth_normals(&mut self, first_vertex: u32, first_index: usize) {
        let from = first_vertex as usize;
        for n in &mut self.normals[from..] {
            *n = Vec3f::default();
        }
        for t in self.indices[first_index..].chunks(3) {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            let f = Vec3f::cross(self.positions[b] - self.positions[a], self.positions[c] - self.positions[a]);
            for v in [a, b, c] {
                if v >= from {
                    self.normals[v] += f;
                }
            }
        }
        for n in &mut self.normals[from..] {
            *n = if n.length() > 1.0e-12 { n.normalize() } else { vec3f(0.0, 1.0, 0.0) };
        }
    }

    /// The parameters of vertex `v` (added already) set to `params`, its material kept: for a shape whose points are
    /// bent after it was made and whose surface reads where each point went.
    pub fn params_of(&mut self, v: usize, params: [f32; 4]) {
        self.fixed.push((v as u32, params));
    }

    /// A unit direction square to `axis` (unit).
    pub fn square_to(axis: Vec3f) -> Vec3f {
        let pick = if axis.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        Vec3f::cross(axis, pick).normalize()
    }

    /// The mesh as a mesh scene's prototype: each vertex with the attribute marked last at or before it (material 0,
    /// parameters 0 before any mark).
    pub fn into_prototype(self) -> Prototype {
        let attrs = self.attributes();
        let solid = if self.solid_finest > 0.0 { self.solid_finest } else { self.finest };
        Prototype::new(self.positions, self.normals, attrs, self.indices, self.finest).with_sheets(self.sheets, solid)
    }

    /// Each vertex's attribute, as [`Self::into_prototype`] hands them on: the mark last at or before it, the
    /// parameters set afterwards kept.
    pub fn attributes(&self) -> Vec<VertexAttr> {
        let mut attrs = Vec::with_capacity(self.positions.len());
        let mut at = 0;
        let mut now = Mark::Fixed(VertexAttr::default());
        for v in 0..self.positions.len() as u32 {
            while at < self.marks.len() && self.marks[at].0 <= v {
                now = self.marks[at].1;
                at += 1;
            }
            attrs.push(match now {
                Mark::Fixed(attr) => attr,
                Mark::Along { material, a, b } => {
                    let axis = b - a;
                    let len = axis.length();
                    let s = if len > 0.0 { ((self.positions[v as usize] - a).dot(axis) / len).clamp(0.0, len) } else { 0.0 };
                    VertexAttr { material, params: [s, len - s, 0.0, 0.0] }
                }
            });
        }
        for &(v, params) in &self.fixed {
            if let Some(attr) = attrs.get_mut(v as usize) {
                attr.params = params;
            }
        }
        attrs
    }
}
