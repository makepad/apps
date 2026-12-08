//! A motoryacht's aft deck round the eye (the yacht scenes, plan hdri-yacht): the part of the yacht one eye point on its
//! aft deck sees, as a subdivision cage (resources/yacht/motoryacht_aft_cage.bin: what rays from the eye met over the
//! whole sphere and one ring of faces round it, its creases marked) and the cabin's painted face (its decal: a grey
//! mask on the cabin's faces, and where its two downlights sit). The shape source is the Motoryacht of BlendSwap 21605
//! (fxman4u, 2018), released CC0; the cage and its decal are data made from it, the rest is our own code.
//!
//! The cage is subdivided here (`subdivide`: Catmull-Clark with sharp creases) twice, the salon door's faces twice more
//! (`refine_door`: their frame's round corners), its normals smooth within the faces its creases leave joined, and laid down as one prototype of a mesh scene (props.rs "yacht aft deck"), its
//! origin on the water under the eye, +y up, the yacht's stern toward -z (north at no turn). Its faces carry their
//! material (surface.rs: teak, the cushions' cloth, white gelcoat, the cabin's painted gelcoat, stainless steel, dark
//! glass, the lamps' lenses).
use makepad_draw::*;
use std::collections::HashMap;
use std::sync::OnceLock;

use super::mesh_scene::{Prototype, VertexAttr};

pub mod fore;
pub mod lights;
mod surface;
pub mod wake;
pub use surface::surface;

/// The yacht's materials (mesh_scene `VertexAttr::material`), past the props' others (beach_litter's end at 36).
pub const TEAK: u8 = 40;
pub const TEAK_DARK: u8 = 41;
pub const FABRIC: u8 = 42;
pub const GELCOAT: u8 = 43;
pub const CABIN: u8 = 44;
pub const STEEL: u8 = 45;
pub const GLASS: u8 = 46;
pub const LAMP: u8 = 47;
/// The LED strip's diffuser (lights.rs: it glows after dusk).
pub const LED: u8 = 48;
/// The foredeck's white lacquered table and its hatch's black rubber.
pub const TABLE: u8 = 49;
pub const RUBBER: u8 = 50;
pub const LAST: u8 = RUBBER;

static CAGE: &[u8] = include_bytes!("../../resources/yacht/motoryacht_aft_cage.bin");
static DECAL: &[u8] = include_bytes!("../../resources/yacht/motoryacht_aft_decal.bin");

/// The cage's eye in the model's frame (x across, y aft, z up, metres): where the prototype's camera stood, 1.7 m over
/// the teak. Our eye stands on the same spot (the floor's eye sets its height).
const CAGE_EYE: [f32; 3] = [0.0, 9.4, 3.44];
/// The teak's walking surface over the water, metres (the model's z).
pub const DECK_Z: f32 = 1.74;

/// A polygon mesh: corners, faces (each its corners, in order), per face its material and its corners' place on the
/// decal (empty where it has none), and the sharp edges (both ends, the lower first).
#[derive(Clone, Default)]
struct Poly {
    pos: Vec<Vec3f>,
    faces: Vec<Vec<u32>>,
    mat: Vec<u8>,
    uv: Vec<Vec<[f32; 2]>>,
    crease: std::collections::HashSet<u64>,
}

fn edge_key(a: u32, b: u32) -> u64 {
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    ((a as u64) << 32) | b as u64
}

/// The aft deck as the scene uses it, made once: the mesh, the cushions' islands and the cabin's decal.
pub struct AftDeck {
    pub prototype_parts: (Vec<Vec3f>, Vec<Vec3f>, Vec<VertexAttr>, Vec<u32>),
    /// Each cushion's frame: its middle (the yacht's frame), its two level axes (unit) and its half sizes along them.
    pub islands: Vec<Island>,
    /// The cabin's painted mask, `mask_size` square, 0..15 per texel (rows bottom up, as the decal's v).
    pub mask: Vec<u8>,
    pub mask_size: usize,
    /// The downlights on the flybridge's overhang: where each sits (the yacht's frame), the way it faces and its radius.
    pub downlights: Vec<(Vec3f, Vec3f, f32)>,
    /// The LED strip inside the bulwark: its pieces' ends (the yacht's frame) and the level way into the deck.
    pub strip: Vec<(Vec3f, Vec3f, Vec3f)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Island {
    pub middle: Vec3f,
    pub u: Vec3f,
    pub v: Vec3f,
    pub half: [f32; 2],
    pub top: f32,
}

/// The model's point (x starboard, y aft, z up) in the yacht's frame (x, y up, z; the stern toward -z), over the water
/// under the eye.
pub(crate) fn to_frame(p: [f32; 3]) -> Vec3f {
    vec3f(p[0] - CAGE_EYE[0], p[2], -(p[1] - CAGE_EYE[1]))
}

/// The aft deck, read and built once.
pub fn aft_deck() -> &'static AftDeck {
    static DECK: OnceLock<AftDeck> = OnceLock::new();
    DECK.get_or_init(|| build(read_cage().expect("resources/yacht cage"), 2))
}

/// The numbers after `"key":` in a small JSON text (an array's, or one).
fn json_numbers(text: &str, key: &str) -> Vec<f32> {
    let Some(at) = text.find(&format!("\"{key}\":")) else { return Vec::new() };
    let rest = &text[at + key.len() + 3..];
    let end = if rest.starts_with('[') { rest.find(']').map_or(rest.len(), |e| e + 1) } else { rest.find([',', '}']).unwrap_or(rest.len()) };
    rest[..end].trim_matches(|c| c == '[' || c == ']').split(',').filter_map(|s| s.trim().parse::<f32>().ok()).collect()
}

fn json_strings(text: &str, key: &str) -> Vec<String> {
    let Some(at) = text.find(&format!("\"{key}\":[")) else { return Vec::new() };
    let rest = &text[at + key.len() + 4..];
    let end = rest.find(']').unwrap_or(rest.len());
    rest[..end].split(',').map(|s| s.trim().trim_matches('"').to_string()).collect()
}

struct Read<'a> {
    b: &'a [u8],
    at: usize,
}

impl Read<'_> {
    fn u16(&mut self) -> Option<u16> {
        let v = u16::from_le_bytes(self.b.get(self.at..self.at + 2)?.try_into().ok()?);
        self.at += 2;
        Some(v)
    }
    fn u32(&mut self) -> Option<u32> {
        let v = u32::from_le_bytes(self.b.get(self.at..self.at + 4)?.try_into().ok()?);
        self.at += 4;
        Some(v)
    }
    fn index(&mut self, big: bool) -> Option<u32> {
        if big { self.u32() } else { self.u16().map(|v| v as u32) }
    }
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let v = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(v)
    }
}

struct Cage {
    poly: Poly,
    mask: Vec<u8>,
    mask_size: usize,
    downlights: Vec<(Vec3f, Vec3f, f32)>,
}

/// The cage and its decal from their files (zlib: a JSON header's length and text, then the body; see the module's
/// head).
fn read_cage() -> Option<Cage> {
    let raw = makepad_fast_inflate::inflate::decompress_to_vec_zlib(CAGE).ok()?;
    let mut r = Read { b: &raw, at: 0 };
    let n = r.u32()? as usize;
    let head = std::str::from_utf8(r.bytes(n)?).ok()?.to_string();
    let (lo, hi) = (json_numbers(&head, "lo"), json_numbers(&head, "hi"));
    let count = |k: &str| json_numbers(&head, k).first().map(|v| *v as usize);
    let (nv, nf, nc) = (count("nv")?, count("nf")?, count("nc")?);
    let big = head.contains("\"big\":true");
    let names = json_strings(&head, "mats");
    let ours: Vec<u8> = names
        .iter()
        .map(|m| match m.as_str() {
            "teak" => TEAK,
            "teak_dark" => TEAK_DARK,
            "fabric_blue" => FABRIC,
            "cabin_decal" => CABIN,
            "steel" => STEEL,
            "glass_dark" => GLASS,
            "lamp" => LAMP,
            _ => GELCOAT,
        })
        .collect();
    let mut poly = Poly::default();
    for _ in 0..nv {
        let q = [r.u16()?, r.u16()?, r.u16()?];
        let p = [0, 1, 2].map(|k| lo[k] + q[k] as f32 / 65535.0 * (hi[k] - lo[k]));
        poly.pos.push(to_frame(p));
    }
    let mats: Vec<u8> = r.bytes(nf)?.to_vec();
    let sizes: Vec<u8> = r.bytes(nf)?.to_vec();
    for f in 0..nf {
        let face: Option<Vec<u32>> = (0..sizes[f]).map(|_| r.index(big)).collect();
        poly.faces.push(face?);
        poly.mat.push(*ours.get(mats[f] as usize).unwrap_or(&GELCOAT));
        poly.uv.push(Vec::new());
    }
    for _ in 0..nc {
        let (a, b) = (r.index(big)?, r.index(big)?);
        poly.crease.insert(edge_key(a, b));
    }
    // the decal: its header, the mask (zlib of its own), then per cabin face its corners' places
    let raw = makepad_fast_inflate::inflate::decompress_to_vec_zlib(DECAL).ok()?;
    let mut r = Read { b: &raw, at: 0 };
    let n = r.u32()? as usize;
    let head = std::str::from_utf8(r.bytes(n)?).ok()?.to_string();
    let size = json_numbers(&head, "size").first().map_or(2048, |v| *v as usize);
    let m = r.u32()? as usize;
    let mask = makepad_fast_inflate::inflate::decompress_to_vec_zlib(r.bytes(m)?).ok()?;
    if mask.len() != size * size {
        return None;
    }
    let faces = r.u32()? as usize;
    for _ in 0..faces {
        let f = r.u32()? as usize;
        let k = poly.faces.get(f)?.len();
        let uv: Option<Vec<[f32; 2]>> = (0..k).map(|_| Some([r.u16()? as f32 / 65535.0, r.u16()? as f32 / 65535.0])).collect();
        poly.uv[f] = uv?;
    }
    // the downlights: "p", "n" and "r" per light, in order
    let mut downlights = Vec::new();
    let mut rest = head.as_str();
    while let Some(at) = rest.find("{\"p\":") {
        let item = &rest[at..rest[at..].find('}').map_or(rest.len(), |e| at + e + 1)];
        let (p, n, rr) = (json_numbers(item, "p"), json_numbers(item, "n"), json_numbers(item, "r"));
        if p.len() == 3 && n.len() == 3 {
            let pp = to_frame([p[0], p[1], p[2]]);
            let nn = vec3f(n[0], n[2], -n[1]);
            downlights.push((pp, nn, rr.first().copied().unwrap_or(0.1)));
        }
        rest = &rest[at + item.len()..];
    }
    Some(Cage { poly, mask, mask_size: size, downlights })
}

/// One level of Catmull-Clark over `p`: every face cut into quads round its middle, sharp edges kept sharp (their
/// points the edge's middle; a corner on two of them slides along them, on three or more it stays), the decal's
/// places carried along linearly. The corners `pinned` names (by index, which a corner keeps from level to level)
/// stay where they are.
fn subdivide(p: &Poly, pinned: &[bool]) -> Poly {
    let nv = p.pos.len();
    let mut edge_at: HashMap<u64, u32> = HashMap::new();
    let mut edges: Vec<(u32, u32)> = Vec::new();
    let mut edge_faces: Vec<Vec<u32>> = Vec::new();
    for (f, face) in p.faces.iter().enumerate() {
        for i in 0..face.len() {
            let (a, b) = (face[i], face[(i + 1) % face.len()]);
            let k = edge_key(a, b);
            let e = *edge_at.entry(k).or_insert_with(|| {
                edges.push((a.min(b), a.max(b)));
                edge_faces.push(Vec::new());
                (edges.len() - 1) as u32
            });
            edge_faces[e as usize].push(f as u32);
        }
    }
    let ne = edges.len();
    let face_pt: Vec<Vec3f> = p.faces.iter().map(|f| f.iter().fold(Vec3f::default(), |s, &i| s + p.pos[i as usize]) * (1.0 / f.len() as f32)).collect();
    let sharp: Vec<bool> = (0..ne).map(|e| edge_faces[e].len() != 2 || p.crease.contains(&edge_key(edges[e].0, edges[e].1))).collect();
    let edge_pt: Vec<Vec3f> = (0..ne)
        .map(|e| {
            let (a, b) = (p.pos[edges[e].0 as usize], p.pos[edges[e].1 as usize]);
            if sharp[e] {
                (a + b) * 0.5
            } else {
                (a + b + face_pt[edge_faces[e][0] as usize] + face_pt[edge_faces[e][1] as usize]) * 0.25
            }
        })
        .collect();
    // per corner: the faces' points' sum, the edges' middles' sum, their counts, and its sharp edges' far ends
    let mut fsum = vec![Vec3f::default(); nv];
    let mut fcount = vec![0u32; nv];
    let mut rsum = vec![Vec3f::default(); nv];
    let mut rcount = vec![0u32; nv];
    let mut sharp_ends: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (f, face) in p.faces.iter().enumerate() {
        for &i in face {
            fsum[i as usize] += face_pt[f];
            fcount[i as usize] += 1;
        }
    }
    for e in 0..ne {
        let (a, b) = edges[e];
        let mid = (p.pos[a as usize] + p.pos[b as usize]) * 0.5;
        for (v, o) in [(a, b), (b, a)] {
            rsum[v as usize] += mid;
            rcount[v as usize] += 1;
            if sharp[e] {
                sharp_ends[v as usize].push(o);
            }
        }
    }
    let mut out = Poly::default();
    out.pos.reserve(nv + ne + p.faces.len());
    for v in 0..nv {
        let pv = p.pos[v];
        let s = &sharp_ends[v];
        let np = match s.len() {
            _ if pinned.get(v).copied().unwrap_or(false) => pv,
            0 | 1 if fcount[v] >= 3 && rcount[v] == fcount[v] => {
                let n = fcount[v] as f32;
                let q = fsum[v] * (1.0 / n);
                let r = rsum[v] * (1.0 / rcount[v] as f32);
                (q + r * 2.0 + pv * (n - 3.0)) * (1.0 / n)
            }
            2 => (p.pos[s[0] as usize] + pv * 6.0 + p.pos[s[1] as usize]) * 0.125,
            _ => pv,
        };
        out.pos.push(np);
    }
    out.pos.extend_from_slice(&edge_pt);
    out.pos.extend_from_slice(&face_pt);
    let e_of = |a: u32, b: u32| nv as u32 + edge_at[&edge_key(a, b)];
    for (f, face) in p.faces.iter().enumerate() {
        let k = face.len();
        let c = (nv + ne + f) as u32;
        let uv = &p.uv[f];
        let uvc = if uv.is_empty() { [0.0; 2] } else { uv.iter().fold([0.0f32; 2], |s, q| [s[0] + q[0], s[1] + q[1]]).map(|v| v / k as f32) };
        for i in 0..k {
            let (prev, here, next) = (face[(i + k - 1) % k], face[i], face[(i + 1) % k]);
            out.faces.push(vec![here, e_of(here, next), c, e_of(prev, here)]);
            out.mat.push(p.mat[f]);
            if uv.is_empty() {
                out.uv.push(Vec::new());
            } else {
                let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
                out.uv.push(vec![uv[i], mid(uv[i], uv[(i + 1) % k]), uvc, mid(uv[(i + k - 1) % k], uv[i])]);
            }
        }
    }
    for e in 0..ne {
        if sharp[e] {
            let (a, b) = edges[e];
            let m = (nv + e) as u32;
            out.crease.insert(edge_key(a, m));
            out.crease.insert(edge_key(m, b));
        }
    }
    out
}

/// The cushions' islands: the cloth faces joined by edges, each with its level frame (the main axes of its corners'
/// level spread) and its top.
fn islands(p: &Poly) -> (Vec<u16>, Vec<Island>) {
    let nf = p.faces.len();
    let mut by_edge: HashMap<u64, Vec<u32>> = HashMap::new();
    for (f, face) in p.faces.iter().enumerate() {
        if p.mat[f] != FABRIC {
            continue;
        }
        for i in 0..face.len() {
            by_edge.entry(edge_key(face[i], face[(i + 1) % face.len()])).or_default().push(f as u32);
        }
    }
    let mut of = vec![u16::MAX; nf];
    let mut list = Vec::new();
    for start in 0..nf {
        if p.mat[start] != FABRIC || of[start] != u16::MAX {
            continue;
        }
        let id = list.len() as u16;
        let mut stack = vec![start as u32];
        of[start] = id;
        let mut corners: Vec<Vec3f> = Vec::new();
        while let Some(f) = stack.pop() {
            let face = &p.faces[f as usize];
            corners.extend(face.iter().map(|&i| p.pos[i as usize]));
            for i in 0..face.len() {
                for &g in &by_edge[&edge_key(face[i], face[(i + 1) % face.len()])] {
                    if of[g as usize] == u16::MAX {
                        of[g as usize] = id;
                        stack.push(g);
                    }
                }
            }
        }
        // the level spread's main axes
        let n = corners.len() as f32;
        let m = corners.iter().fold(Vec3f::default(), |s, c| s + *c) * (1.0 / n);
        let (mut sxx, mut szz, mut sxz) = (0.0f32, 0.0f32, 0.0f32);
        for c in &corners {
            let (dx, dz) = (c.x - m.x, c.z - m.z);
            sxx += dx * dx;
            szz += dz * dz;
            sxz += dx * dz;
        }
        let ang = 0.5 * (2.0 * sxz).atan2(sxx - szz);
        let u = vec3f(ang.cos(), 0.0, ang.sin());
        let v = vec3f(-ang.sin(), 0.0, ang.cos());
        let (mut lu, mut hu, mut lv, mut hv, mut top) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN, f32::MIN);
        for c in &corners {
            let d = *c - m;
            lu = lu.min(d.dot(u));
            hu = hu.max(d.dot(u));
            lv = lv.min(d.dot(v));
            hv = hv.max(d.dot(v));
            top = top.max(c.y);
        }
        let middle = m + u * (0.5 * (lu + hu)) + v * (0.5 * (lv + hv));
        list.push(Island { middle, u, v, half: [0.5 * (hu - lu), 0.5 * (hv - lv)], top });
    }
    (of, list)
}

/// The LED strip's height over the teak and its own height, and how far in from the deck's edge it stands (metres).
const STRIP_OVER: f32 = 0.06;
const STRIP_TALL: f32 = 0.015;
const STRIP_IN: f32 = 0.025;

/// Where the LED strip runs (the prototype's `led_strip`): along the walking deck's outer edge, where the bulwark
/// stands on it (the deck's border edges out by the sides and the stern, not those round the cabin and the sofa's
/// base), each piece with the level way into the deck.
fn strip(p: &Poly) -> Vec<(Vec3f, Vec3f, Vec3f)> {
    let deck: Vec<usize> = (0..p.faces.len()).filter(|&f| p.mat[f] == TEAK && p.faces[f].iter().all(|&i| (p.pos[i as usize].y - DECK_Z).abs() < 0.04)).collect();
    let mut count: HashMap<u64, (u32, u32, usize, u32)> = HashMap::new();
    for &f in &deck {
        let face = &p.faces[f];
        for i in 0..face.len() {
            let (a, b) = (face[i], face[(i + 1) % face.len()]);
            count.entry(edge_key(a, b)).and_modify(|e| e.3 += 1).or_insert((a, b, f, 1));
        }
    }
    // (taken in the deck faces' order, not the map's: the pieces' order is the order the lights sum in, and a map's
    // order differs from run to run)
    let border = deck.iter().flat_map(|&f| {
        let face = &p.faces[f];
        (0..face.len()).map(move |i| edge_key(face[i], face[(i + 1) % face.len()]))
    });
    let mut out = Vec::new();
    for key in border {
        let (a, b, f, n) = count[&key];
        if n != 1 {
            continue;
        }
        let (pa, pb) = (p.pos[a as usize], p.pos[b as usize]);
        let m = (pa + pb) * 0.5;
        // (the model's x across and y aft: the sides past 2.85 m out, the stern past 11.7 m aft)
        let aft = CAGE_EYE[1] - m.z;
        if !(m.x.abs() > 2.85 || aft > 11.7) {
            continue;
        }
        let c = p.faces[f].iter().fold(Vec3f::default(), |s, &i| s + p.pos[i as usize]) * (1.0 / p.faces[f].len() as f32);
        let t = vec3f(pb.x - pa.x, 0.0, pb.z - pa.z);
        let mut inward = vec3f(-t.z, 0.0, t.x);
        if inward.dot(c - m) < 0.0 {
            inward = -inward;
        }
        if inward.length() > 1.0e-6 {
            out.push((pa, pb, inward.normalize()));
        }
    }
    out
}

/// Faces added to the mesh as (corner, normal, material) triangles.
#[derive(Default)]
struct Extra {
    p: Vec<Vec3f>,
    n: Vec<Vec3f>,
    m: Vec<u8>,
}

impl Extra {
    fn tri(&mut self, a: Vec3f, b: Vec3f, c: Vec3f, n: [Vec3f; 3], mat: u8) {
        self.p.extend_from_slice(&[a, b, c]);
        self.n.extend_from_slice(&n);
        self.m.extend_from_slice(&[mat; 3]);
    }
    fn quad(&mut self, q: [Vec3f; 4], n: Vec3f, mat: u8) {
        self.tri(q[0], q[1], q[2], [n; 3], mat);
        self.tri(q[0], q[2], q[3], [n; 3], mat);
    }
    /// A disc of radius `r` at `c` facing `n`.
    fn disc(&mut self, c: Vec3f, n: Vec3f, r: f32, mat: u8) {
        let (u, v) = frame_of(n);
        let k = 16;
        for i in 0..k {
            let (a0, a1) = (i as f32 / k as f32 * std::f32::consts::TAU, (i + 1) as f32 / k as f32 * std::f32::consts::TAU);
            self.tri(c, c + (u * a1.cos() + v * a1.sin()) * r, c + (u * a0.cos() + v * a0.sin()) * r, [n; 3], mat);
        }
    }
    /// A round can from `a` to `b` of radius `r`, its side smooth, its back closed.
    fn can(&mut self, a: Vec3f, b: Vec3f, r: f32, mat: u8) {
        let ax = (b - a).normalize();
        let (u, v) = frame_of(ax);
        let k = 16;
        for i in 0..k {
            let (a0, a1) = (i as f32 / k as f32 * std::f32::consts::TAU, (i + 1) as f32 / k as f32 * std::f32::consts::TAU);
            let (d0, d1) = (u * a0.cos() + v * a0.sin(), u * a1.cos() + v * a1.sin());
            self.tri(a + d0 * r, a + d1 * r, b + d1 * r, [d0, d1, d1], mat);
            self.tri(a + d0 * r, b + d1 * r, b + d0 * r, [d0, d1, d0], mat);
        }
        self.disc(a, -ax, r, mat);
    }
}

fn frame_of(n: Vec3f) -> (Vec3f, Vec3f) {
    let n = n.normalize();
    let t = if n.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
    let u = Vec3f::cross(n, t).normalize();
    (u, Vec3f::cross(n, u))
}

/// The deck's lights as faces: the LED strip's diffuser along `strip`, the downlights' lenses and the rail spots
/// (a steel can, its lens to the sofa).
fn fixtures(strip: &[(Vec3f, Vec3f, Vec3f)], downlights: &[(Vec3f, Vec3f, f32)]) -> Extra {
    let mut x = Extra::default();
    for &(a, b, inward) in strip {
        let lift = |p: Vec3f, h: f32| p + inward * STRIP_IN + vec3f(0.0, STRIP_OVER + h, 0.0);
        x.quad([lift(a, 0.0), lift(b, 0.0), lift(b, STRIP_TALL), lift(a, STRIP_TALL)], inward, LED);
    }
    for &(p, n, r) in downlights {
        let n = if n.y < 0.0 { n.normalize() } else { vec3f(0.0, -1.0, 0.0) };
        x.disc(p + n * 0.004, n, (0.6 * r).clamp(0.03, 0.08), LAMP);
    }
    let aim = to_frame(lights::SPOT_AIM);
    for s in lights::RAIL_SPOTS {
        let at = to_frame(s);
        let d = (aim - at).normalize();
        x.can(at - d * 0.05, at + d * 0.04, 0.045, STEEL);
        x.disc(at + d * 0.041, d, 0.038, LAMP);
    }
    x
}

/// The salon's double door under the flybridge's overhang (the yacht's frame): its glass, the reveal round it, the
/// white frame 6 cm wide standing 14 mm proud of the glass and the frame's step back to the wall. Its frame's faces
/// are long and thin, and their corners' edges are smooth: the subdivided frame turns round each corner of the glass in
/// a curve some 0.3 m across, which two levels draw in four straight pieces.
fn in_door(p: Vec3f) -> bool {
    // (the model's y aft, as `strip` takes it)
    let aft = CAGE_EYE[1] - p.z;
    p.x.abs() < 1.17 && p.y > 1.76 && p.y < 3.84 && aft > 6.27 && aft < 6.30
}

/// The levels the door's faces take past the rest: its corners' curves in sixteen pieces each (a piece's sagitta
/// about 0.3 mm, a tenth of a texel at 8192 from the eye 3.1 m off).
const DOOR_LEVELS: usize = 2;

/// Subdivides the faces `door` marks `DOOR_LEVELS` further, the rest as they are. The door's border is creased all
/// round (where its faces meet the others) and its corners there stay put, so its finer pieces end on the straight
/// edges of the faces beside it: no crack, and the faces beside it unchanged. The door's faces go last.
fn refine_door(poly: &mut Poly, island: &mut Vec<u16>, door: &[bool]) {
    let mut local: HashMap<u32, u32> = HashMap::new();
    let mut verts: Vec<u32> = Vec::new();
    let mut part = Poly::default();
    for (f, face) in poly.faces.iter().enumerate() {
        if !door[f] {
            continue;
        }
        let ids = face
            .iter()
            .map(|&v| {
                *local.entry(v).or_insert_with(|| {
                    verts.push(v);
                    (verts.len() - 1) as u32
                })
            })
            .collect();
        part.faces.push(ids);
        part.mat.push(poly.mat[f]);
        part.uv.push(poly.uv[f].clone());
    }
    if part.faces.is_empty() {
        return;
    }
    part.pos = verts.iter().map(|&v| poly.pos[v as usize]).collect();
    for (f, face) in poly.faces.iter().enumerate() {
        for i in 0..face.len() {
            let (a, b) = (face[i], face[(i + 1) % face.len()]);
            if door[f] && poly.crease.contains(&edge_key(a, b)) {
                part.crease.insert(edge_key(local[&a], local[&b]));
            }
        }
    }
    // (the corners the other faces share stay where they are)
    let mut pinned = vec![false; verts.len()];
    for (f, face) in poly.faces.iter().enumerate() {
        if !door[f] {
            for v in face {
                if let Some(&l) = local.get(v) {
                    pinned[l as usize] = true;
                }
            }
        }
    }
    for _ in 0..DOOR_LEVELS {
        part = subdivide(&part, &pinned);
    }
    // the merged mesh: the other faces as they were, then the door's; its corners at their old indices, the new ones
    // after the rest
    let base = poly.pos.len() as u32;
    let global = |l: u32| if (l as usize) < verts.len() { verts[l as usize] } else { base + l - verts.len() as u32 };
    for (l, &v) in verts.iter().enumerate() {
        poly.pos[v as usize] = part.pos[l];
    }
    poly.pos.extend_from_slice(&part.pos[verts.len()..]);
    let mut faces = Vec::with_capacity(poly.faces.len() + part.faces.len());
    let (mut mat, mut uv, mut isl) = (Vec::new(), Vec::new(), Vec::new());
    for (f, face) in std::mem::take(&mut poly.faces).into_iter().enumerate() {
        if !door[f] {
            faces.push(face);
            mat.push(poly.mat[f]);
            uv.push(std::mem::take(&mut poly.uv[f]));
            isl.push(island[f]);
        }
    }
    for (f, face) in part.faces.iter().enumerate() {
        faces.push(face.iter().map(|&l| global(l)).collect());
        mat.push(part.mat[f]);
        uv.push(std::mem::take(&mut part.uv[f]));
        isl.push(u16::MAX);
    }
    for k in &part.crease {
        poly.crease.insert(edge_key(global((k >> 32) as u32), global((*k & 0xffff_ffff) as u32)));
    }
    poly.faces = faces;
    poly.mat = mat;
    poly.uv = uv;
    *island = isl;
}

fn build(cage: Cage, levels: usize) -> AftDeck {
    let (island_of, islands) = islands(&cage.poly);
    let strip = strip(&cage.poly);
    let mut poly = cage.poly;
    // (the island carried per face through the levels: four children a quad's corner each, in order)
    let mut island = island_of;
    // (the salon door's faces, carried through the levels as the islands are)
    let mut door: Vec<bool> = poly.faces.iter().map(|f| f.iter().all(|&i| in_door(poly.pos[i as usize]))).collect();
    for _ in 0..levels {
        let next = subdivide(&poly, &[]);
        island = poly.faces.iter().zip(&island).flat_map(|(f, &i)| std::iter::repeat_n(i, f.len())).collect();
        door = poly.faces.iter().zip(&door).flat_map(|(f, &d)| std::iter::repeat_n(d, f.len())).collect();
        poly = next;
    }
    refine_door(&mut poly, &mut island, &door);
    // normals: each corner of each face takes the faces round its point that its sharp edges leave joined to it
    let nf = poly.faces.len();
    let face_n: Vec<Vec3f> = poly
        .faces
        .iter()
        .map(|f| {
            let q: Vec<Vec3f> = f.iter().map(|&i| poly.pos[i as usize]).collect();
            let mut n = Vec3f::default();
            for i in 1..q.len() - 1 {
                n += Vec3f::cross(q[i] - q[0], q[i + 1] - q[0]);
            }
            n
        })
        .collect();
    let first: Vec<usize> = poly.faces.iter().scan(0usize, |s, f| {
        let at = *s;
        *s += f.len();
        Some(at)
    }).collect();
    let corners = first.last().map_or(0, |&l| l + poly.faces[nf - 1].len());
    let mut parent: Vec<u32> = (0..corners as u32).collect();
    fn root(parent: &mut [u32], mut i: u32) -> u32 {
        while parent[i as usize] != i {
            parent[i as usize] = parent[parent[i as usize] as usize];
            i = parent[i as usize];
        }
        i
    }
    let mut by_edge: HashMap<u64, Vec<(u32, u32)>> = HashMap::new();
    for (f, face) in poly.faces.iter().enumerate() {
        for i in 0..face.len() {
            by_edge.entry(edge_key(face[i], face[(i + 1) % face.len()])).or_default().push((f as u32, i as u32));
        }
    }
    let corner_of = |f: u32, v: u32, poly: &Poly| -> u32 {
        let face = &poly.faces[f as usize];
        first[f as usize] as u32 + face.iter().position(|&x| x == v).unwrap_or(0) as u32
    };
    for (k, list) in &by_edge {
        if list.len() != 2 || poly.crease.contains(k) {
            continue;
        }
        let (a, b) = ((k >> 32) as u32, (*k & 0xffff_ffff) as u32);
        for v in [a, b] {
            let (c0, c1) = (corner_of(list[0].0, v, &poly), corner_of(list[1].0, v, &poly));
            let (r0, r1) = (root(&mut parent, c0), root(&mut parent, c1));
            if r0 != r1 {
                parent[r0 as usize] = r1;
            }
        }
    }
    let mut group_n = vec![Vec3f::default(); corners];
    for (f, face) in poly.faces.iter().enumerate() {
        for i in 0..face.len() {
            let r = root(&mut parent, (first[f] + i) as u32) as usize;
            group_n[r] += face_n[f];
        }
    }
    let mut positions = Vec::with_capacity(corners);
    let mut normals = Vec::with_capacity(corners);
    let mut attrs = Vec::with_capacity(corners);
    let mut indices = Vec::with_capacity(nf * 6);
    for (f, face) in poly.faces.iter().enumerate() {
        let base = positions.len() as u32;
        for (i, &v) in face.iter().enumerate() {
            let r = root(&mut parent, (first[f] + i) as u32) as usize;
            let n = group_n[r];
            positions.push(poly.pos[v as usize]);
            normals.push(if n.length() > 1.0e-12 { n.normalize() } else { Vec3f::default() });
            let params = match poly.mat[f] {
                CABIN if !poly.uv[f].is_empty() => [poly.uv[f][i][0], poly.uv[f][i][1], 1.0, 0.0],
                FABRIC => [island[f] as f32, 0.0, 0.0, 0.0],
                _ => [0.0; 4],
            };
            attrs.push(VertexAttr { material: poly.mat[f], params });
        }
        for i in 1..face.len() as u32 - 1 {
            indices.extend_from_slice(&[base, base + i, base + i + 1]);
        }
    }
    let extra = fixtures(&strip, &cage.downlights);
    for k in 0..extra.p.len() {
        indices.push(positions.len() as u32);
        positions.push(extra.p[k]);
        normals.push(extra.n[k]);
        attrs.push(VertexAttr { material: extra.m[k], params: [0.0; 4] });
    }
    AftDeck { prototype_parts: (positions, normals, attrs, indices), islands, mask: cage.mask, mask_size: cage.mask_size, downlights: cage.downlights, strip }
}

/// The aft deck as a prototype of a mesh scene (its origin on the water under the eye).
pub fn aft_deck_prototype() -> Prototype {
    let (p, n, a, i) = aft_deck().prototype_parts.clone();
    // (its thinnest parts: the rails' tubes, about 3 cm across)
    Prototype::new(p, n, a, i, 0.03)
}

/// The cabin's painted mask at decal place (u, v), 0..1 (bilinear).
pub fn cabin_mask(u: f32, v: f32) -> f32 {
    let d = aft_deck();
    let s = d.mask_size;
    let x = (u.clamp(0.0, 1.0) * s as f32 - 0.5).clamp(0.0, s as f32 - 1.0);
    let y = (v.clamp(0.0, 1.0) * s as f32 - 0.5).clamp(0.0, s as f32 - 1.0);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(s - 1), (y0 + 1).min(s - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    // (its rows run from the bottom up, as v does)
    let at = |xx: usize, yy: usize| d.mask[yy * s + xx] as f32 / 15.0;
    let a = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
    let b = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
    a * (1.0 - fy) + b * fy
}
