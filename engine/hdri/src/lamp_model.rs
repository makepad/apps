//! The street lamps' models (floor.rs: `street_lamps` places them, `FloorModel::lamps_seen` draws them). Two meshes
//! the owner handed over (2026-11-07), packed by tools/street_lamp_models.py into resources/lamps and carried in the
//! engine: Modern, an LED cobra head on a straight pole with a short arm (Street_light.blend), and Classic, a globe
//! lamp on a curved pole (Street Lamp.c4d). Both are normalised: the pole's foot at the origin, y up, the arm along
//! +z (in over the road), the light's centre 1.0 up, so a lamp `height` tall is the model scaled by `height`. A mesh
//! is read once (`LampMesh::get`) into a triangle list under a bounding volume hierarchy, and a lookup casts rays
//! through it (`hit`): what the ray meets is drawn by its material and its normal.
//!
//! The file: b"MPLAMP1\0"; u32 vertices, u32 triangles; f32 light centre (3), light radius (its bound), the light's
//! projected area (looking up at it), the pole's radius near the foot, bound centre (3), bound radius; f32
//! quantisation corner (3) and step (3); per vertex i16 q (3: position = corner + (q + 32500) * step) and i8 normal
//! (3, over 127); per triangle u16 corners (3) and u8 material. Little-endian; lengths in the normalised unit.

use makepad_draw::*;
use std::sync::OnceLock;

use super::params::LampModel;

/// What a face of a lamp is: its pole (painted metal, the base and its fittings too), its light (the glass or the
/// LED window: lit after dusk), or its housing (the head's casing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LampMaterial {
    Pole,
    Light,
    Housing,
}

/// Where a ray met a lamp: how far along the ray (the model's unit), the normal there (unit, interpolated across the
/// face and turned to the side the ray sees) and the face's material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampHit {
    pub t: f32,
    pub n: Vec3f,
    pub material: LampMaterial,
}

/// One box of the hierarchy: a leaf holds `count` triangles of `order` from `first`; an inner box (count 0) has its
/// children at `first` and `first + 1`.
#[derive(Clone, Copy)]
struct Node {
    min: Vec3f,
    max: Vec3f,
    first: u32,
    count: u32,
}

/// The most triangles a leaf holds.
const LEAF_TRIANGLES: usize = 4;

/// A lamp's mesh, normalised (the module's head), with the hierarchy over its triangles and the measures a lookup
/// needs before it casts: the light's centre, bounding radius and projected area, the pole's radius (how fine the
/// thinnest part is: the lookup's supersampling follows it) and the whole lamp's bounding sphere.
pub struct LampMesh {
    normals: Vec<Vec3f>,
    indices: Vec<u32>,
    materials: Vec<LampMaterial>,
    bvh: TriBvh,
    pub light: Vec3f,
    pub light_r: f32,
    pub light_area: f32,
    pub pole_r: f32,
    pub bound: Vec3f,
    pub bound_r: f32,
}

static MODERN: OnceLock<LampMesh> = OnceLock::new();
static CLASSIC: OnceLock<LampMesh> = OnceLock::new();

impl LampMesh {
    /// The model's mesh, read on first use.
    pub fn get(model: LampModel) -> &'static LampMesh {
        match model {
            LampModel::Modern => MODERN.get_or_init(|| LampMesh::read(include_bytes!("../resources/lamps/modern.lamp")).expect("resources/lamps/modern.lamp")),
            LampModel::Classic => CLASSIC.get_or_init(|| LampMesh::read(include_bytes!("../resources/lamps/classic.lamp")).expect("resources/lamps/classic.lamp")),
        }
    }

    pub fn triangles(&self) -> usize {
        self.bvh.triangles()
    }

    /// Reads a .lamp file (the module's head). Bad data is an error, never a panic.
    pub fn read(bytes: &[u8]) -> Result<LampMesh, String> {
        let mut at = Reader { bytes, at: 0 };
        if at.take(8)? != b"MPLAMP1\0" {
            return Err("not a MPLAMP1 file".to_string());
        }
        let nv = at.u32()? as usize;
        let nt = at.u32()? as usize;
        let light = at.vec3()?;
        let light_r = at.f32()?;
        let light_area = at.f32()?;
        let pole_r = at.f32()?;
        let bound = at.vec3()?;
        let bound_r = at.f32()?;
        let corner = at.vec3()?;
        let step = at.vec3()?;
        if nv > u16::MAX as usize + 1 || nt == 0 || nv == 0 || bytes.len() < at.at + nv * 9 + nt * 7 {
            return Err(format!("{nv} vertices and {nt} triangles do not fit {} bytes", bytes.len()));
        }
        let mut positions = Vec::with_capacity(nv);
        let mut normals = Vec::with_capacity(nv);
        for _ in 0..nv {
            let q = [at.i16()?, at.i16()?, at.i16()?];
            positions.push(corner + vec3f((q[0] as f32 + 32500.0) * step.x, (q[1] as f32 + 32500.0) * step.y, (q[2] as f32 + 32500.0) * step.z));
            let n = [at.i8()?, at.i8()?, at.i8()?];
            let n = vec3f(n[0] as f32, n[1] as f32, n[2] as f32) * (1.0 / 127.0);
            normals.push(if n.length() > 1.0e-3 { n.normalize() } else { n });
        }
        let mut indices = Vec::with_capacity(nt * 3);
        let mut materials = Vec::with_capacity(nt);
        for _ in 0..nt {
            for _ in 0..3 {
                let i = at.u16()? as u32;
                if i as usize >= nv {
                    return Err(format!("corner {i} of {nv} vertices"));
                }
                indices.push(i);
            }
            materials.push(match at.u8()? {
                0 => LampMaterial::Pole,
                1 => LampMaterial::Light,
                2 => LampMaterial::Housing,
                m => return Err(format!("material {m}")),
            });
        }
        let nt = indices.len() / 3;
        let corners = (0..nt).map(|t| [0, 1, 2].map(|j| positions[indices[t * 3 + j] as usize])).collect();
        Ok(LampMesh { normals, indices, materials, bvh: TriBvh::new(corners), light, light_r, light_area, pole_r, bound, bound_r })
    }

    /// Where the ray from `ro` along unit `rd` first meets the mesh (the model's frame). None when it misses.
    pub fn hit(&self, ro: Vec3f, rd: Vec3f) -> Option<LampHit> {
        let BvhHit { t, tri, u, v, face } = self.bvh.hit(ro, rd)?;
        let mut face = face;
        if face.dot(rd) > 0.0 {
            face = -face;
        }
        let [n0, n1, n2] = [0, 1, 2].map(|j| self.normals[self.indices[tri * 3 + j] as usize]);
        let mut n = n0 * (1.0 - u - v) + n1 * u + n2 * v;
        if !(n.length() > 1.0e-6) {
            n = face;
        }
        n = n.normalize();
        if n.dot(face) < 0.0 {
            n = -n;
        }
        Some(LampHit { t, n, material: self.materials[tri] })
    }
}

/// Where a ray met a triangle of a `TriBvh`: how far along the ray (in the ray's own units), which triangle (its
/// index in the list the hierarchy was built from), the barycentric u and v there (toward its second and third
/// corners) and its geometric normal (unit, as its corners wind: (p1 - p0) x (p2 - p0), either side of the ray).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BvhHit {
    pub t: f32,
    pub tri: usize,
    pub u: f32,
    pub v: f32,
    pub face: Vec3f,
}

/// A bounding volume hierarchy over a list of triangles, and a ray cast through it: the street lamps' meshes
/// (`LampMesh`) and the studio lights' models (light_model.rs) share it.
#[derive(Clone)]
pub struct TriBvh {
    /// The triangles in the hierarchy's leaf order, and their corners in that order, side by side.
    order: Vec<u32>,
    corners: Vec<[Vec3f; 3]>,
    nodes: Vec<Node>,
}

impl TriBvh {
    /// The hierarchy over `corners`, one triangle each: the triangles split at the median of their centres along the widest axis, down to leaves
    /// of LEAF_TRIANGLES.
    pub fn new(corners: Vec<[Vec3f; 3]>) -> TriBvh {
        let nt = corners.len();
        let centres: Vec<Vec3f> = corners.iter().map(|c| (c[0] + c[1] + c[2]) * (1.0 / 3.0)).collect();
        let mut order: Vec<u32> = (0..nt as u32).collect();
        let mut nodes = Vec::with_capacity(2 * nt / LEAF_TRIANGLES + 1);
        nodes.push(Node { min: Vec3f::default(), max: Vec3f::default(), first: 0, count: 0 });
        let mut stack: Vec<(usize, usize, usize)> = vec![(0, 0, nt)];
        while let Some((node, from, to)) = stack.pop() {
            let (mut min, mut max) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
            for &t in &order[from..to] {
                for &p in &corners[t as usize] {
                    min = Vec3f::min_componentwise(min, p);
                    max = Vec3f::max_componentwise(max, p);
                }
            }
            nodes[node].min = min;
            nodes[node].max = max;
            if to - from <= LEAF_TRIANGLES {
                nodes[node].first = from as u32;
                nodes[node].count = (to - from) as u32;
                continue;
            }
            let (mut cmin, mut cmax) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
            for &t in &order[from..to] {
                cmin = Vec3f::min_componentwise(cmin, centres[t as usize]);
                cmax = Vec3f::max_componentwise(cmax, centres[t as usize]);
            }
            let span = cmax - cmin;
            let axis = if span.x >= span.y && span.x >= span.z { 0 } else if span.y >= span.z { 1 } else { 2 };
            let key = |t: u32| -> f32 {
                let c = centres[t as usize];
                match axis {
                    0 => c.x,
                    1 => c.y,
                    _ => c.z,
                }
            };
            let mid = from + (to - from) / 2;
            order[from..to].select_nth_unstable_by(mid - from, |&a, &b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
            let first = nodes.len();
            nodes[node].first = first as u32;
            nodes[node].count = 0;
            nodes.push(Node { min: Vec3f::default(), max: Vec3f::default(), first: 0, count: 0 });
            nodes.push(Node { min: Vec3f::default(), max: Vec3f::default(), first: 0, count: 0 });
            stack.push((first, from, mid));
            stack.push((first + 1, mid, to));
        }
        let corners = order.iter().map(|&t| corners[t as usize]).collect();
        TriBvh { order, corners, nodes }
    }

    /// How many triangles it holds.
    pub fn triangles(&self) -> usize {
        self.order.len()
    }

    /// Every triangle's corners, in the hierarchy's leaf order.
    pub fn corners(&self) -> &[[Vec3f; 3]] {
        &self.corners
    }


    /// Where the ray from `ro` along `rd` first meets a triangle. None when it misses. `rd` need not be unit: `t`
    /// is in its units.
    pub fn hit(&self, ro: Vec3f, rd: Vec3f) -> Option<BvhHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        let mut best = f32::INFINITY;
        let mut found: Option<(usize, f32, f32)> = None;
        let mut stack: [u32; 64] = [0; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let i = stack[depth] as usize;
            let node = self.nodes[i];
            if box_entry(node.min, node.max, ro, inv) >= best {
                continue;
            }
            if node.count == 0 {
                let (a, b) = (node.first as usize, node.first as usize + 1);
                let (ta, tb) = (box_entry(self.nodes[a].min, self.nodes[a].max, ro, inv), box_entry(self.nodes[b].min, self.nodes[b].max, ro, inv));
                // the nearer child last, so it is searched first
                let (near, far, t_far) = if ta <= tb { (a, b, tb) } else { (b, a, ta) };
                if t_far < best && depth < 63 {
                    stack[depth] = far as u32;
                    depth += 1;
                }
                if depth < 63 {
                    stack[depth] = near as u32;
                    depth += 1;
                }
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                let [p0, p1, p2] = self.corners[k];
                if let Some((t, u, v)) = ray_triangle(ro, rd, p0, p1, p2) {
                    if t < best {
                        best = t;
                        found = Some((k, u, v));
                    }
                }
            }
        }
        let (k, u, v) = found?;
        let [p0, p1, p2] = self.corners[k];
        Some(BvhHit { t: best, tri: self.order[k] as usize, u, v, face: Vec3f::cross(p1 - p0, p2 - p0).normalize() })
    }
}


impl TriBvh {
    /// Every triangle the ray from `ro` along `rd` meets before `t_max` (in `rd`'s units), in no particular order,
    /// handed to `each` (its index in the list the hierarchy was built from, and the hit's geometric normal), until
    /// `each` answers false: one walk for a shadow ray that passes glass and stops at the first solid.
    pub fn each_hit(&self, ro: Vec3f, rd: Vec3f, t_max: f32, mut each: impl FnMut(usize, Vec3f) -> bool) {
        if self.nodes.is_empty() {
            return;
        }
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        let mut stack: [u32; 64] = [0; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = self.nodes[stack[depth] as usize];
            if box_entry(node.min, node.max, ro, inv) >= t_max {
                continue;
            }
            if node.count == 0 {
                if depth < 62 {
                    stack[depth] = node.first;
                    stack[depth + 1] = node.first + 1;
                    depth += 2;
                }
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                let [p0, p1, p2] = self.corners[k];
                if let Some((t, _, _)) = ray_triangle(ro, rd, p0, p1, p2) {
                    if t < t_max && !each(self.order[k] as usize, Vec3f::cross(p1 - p0, p2 - p0).normalize()) {
                        return;
                    }
                }
            }
        }
    }
}

/// Where the ray enters the box (the slab test), f32::INFINITY when it misses it; 0 from inside.
fn box_entry(min: Vec3f, max: Vec3f, ro: Vec3f, inv: Vec3f) -> f32 {
    let (tx0, tx1) = ((min.x - ro.x) * inv.x, (max.x - ro.x) * inv.x);
    let (ty0, ty1) = ((min.y - ro.y) * inv.y, (max.y - ro.y) * inv.y);
    let (tz0, tz1) = ((min.z - ro.z) * inv.z, (max.z - ro.z) * inv.z);
    let near = tx0.min(tx1).max(ty0.min(ty1)).max(tz0.min(tz1)).max(0.0);
    let far = tx0.max(tx1).min(ty0.max(ty1)).min(tz0.max(tz1));
    // (NaN from a zero direction across a slab's face compares false: a miss)
    if near <= far { near } else { f32::INFINITY }
}

/// Möller–Trumbore: how far along the ray the triangle is met, and the barycentric u and v there. Both sides.
fn ray_triangle(ro: Vec3f, rd: Vec3f, p0: Vec3f, p1: Vec3f, p2: Vec3f) -> Option<(f32, f32, f32)> {
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let p = Vec3f::cross(rd, e2);
    let det = e1.dot(p);
    if det.abs() < 1.0e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ro - p0;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = Vec3f::cross(s, e1);
    let v = rd.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t > 1.0e-6 { Some((t, u, v)) } else { None }
}

/// A little-endian reader over the file's bytes.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.at + n > self.bytes.len() {
            return Err(format!("the file ends at {} bytes", self.bytes.len()));
        }
        let s = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.take(1)?[0] as i8)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn vec3(&mut self) -> Result<Vec3f, String> {
        Ok(vec3f(self.f32()?, self.f32()?, self.f32()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both models read, normalised: the foot at the origin, the light's centre 1.0 up over the road's side (+z),
    /// the pole under it. A ray up the pole meets the pole; one at the light meets the light; one past the lamp
    /// meets nothing.
    #[test]
    fn the_lamp_models_read_and_cast() {
        for (model, reach) in [(LampModel::Modern, 0.28), (LampModel::Classic, 0.37)] {
            let mesh = LampMesh::get(model);
            assert!(mesh.triangles() > 1000, "{model:?}: {} triangles", mesh.triangles());
            assert!((mesh.light.y - 1.0).abs() < 1.0e-4 && (mesh.light.z - reach).abs() < 0.01 && mesh.light.x.abs() < 0.01, "{model:?}: the light at {:?}", mesh.light);
            assert!(mesh.light_r > 0.02 && mesh.light_r < 0.04 && mesh.light_area > 0.0005 && mesh.light_area < 0.003, "{model:?}: light r {} area {}", mesh.light_r, mesh.light_area);
            assert!(mesh.pole_r > 0.005 && mesh.pole_r < 0.02, "{model:?}: pole r {}", mesh.pole_r);
            assert!((mesh.bound - vec3f(0.0, 0.5, 0.15)).length() < 0.1 && mesh.bound_r > 0.5 && mesh.bound_r < 0.6, "{model:?}: bound {:?} r {}", mesh.bound, mesh.bound_r);
            // the corners read lie in the bound, the lowest at the foot (y 0), the highest a little over the light
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for c in mesh.bvh.corners() {
                for p in c {
                    assert!((*p - mesh.bound).length() <= mesh.bound_r + 1.0e-3, "{model:?}: {p:?} outside the bound");
                    lo = lo.min(p.y);
                    hi = hi.max(p.y);
                }
            }
            assert!(lo.abs() < 1.0e-3 && hi > 1.0 && hi < 1.1, "{model:?}: from {lo} to {hi}");
            // from the front (+x side), level with the pole's middle: the pole
            let pole = mesh.hit(vec3f(5.0, 0.3, 0.0), vec3f(-1.0, 0.0, 0.0)).expect("the pole");
            assert_eq!(pole.material, LampMaterial::Pole);
            assert!((pole.t - 5.0).abs() < 0.05 && pole.n.x > 0.9, "{model:?}: {pole:?}");
            // from under the light, straight up: the light
            let light = mesh.hit(vec3f(mesh.light.x, 0.0, mesh.light.z), vec3f(0.0, 1.0, 0.0)).expect("the light");
            assert_eq!(light.material, LampMaterial::Light, "{model:?}: {light:?}");
            assert!(light.t < 1.0 && light.t > 0.9 && light.n.y < -0.5, "{model:?}: {light:?}");
            // a ray well past the lamp
            assert!(mesh.hit(vec3f(5.0, 0.3, 2.0), vec3f(-1.0, 0.0, 0.0)).is_none());
            // the same ray from far away meets the same face
            let far = mesh.hit(vec3f(500.0, 0.3, 0.0), vec3f(-1.0, 0.0, 0.0)).expect("the pole from afar");
            assert!((far.t - 500.0 - (pole.t - 5.0)).abs() < 0.01);
        }
    }
}
