//! The chapel ruin (the proof's ruin2.py `chapel`, masonry5/masonry6_ruin: the plan, the break and the keep rule, the
//! quoins long and short in turn, the jambs, the arches; REFERENCES.md section 4, "what a ruin is"): a small summit
//! chapel, roofless, its walls 0.8 m thick of rough rubble in rough wavy courses of 8-30 cm laid in old lime, built of
//! the summit's own stone. The west front stands as a gable with a round-arched door and a small arched window over it;
//! the side walls fall in stepped diagonals toward the open east end, the north wall with a small window; the east wall
//! is down to its lowest courses with a breach where the way in was. Corners, gables and jambs stand longest.
//!
//! How it is made (his words bind it: "the stones are to regular ... some can be a bit crooked", "deze stenen zijn er
//! te netjes en te hoekig uit", "stones dont stack like that"):
//! - each face is laid course by course; a course's bed wanders along the wall, its stones are 1.3 to 2.8 times as long
//!   as it is high, their joints of uneven width breaking from course to course; every stone a worn, fractured rubble
//!   body of its own (stones.rs `rubble_block`) stretched to its place, a few set crooked in their bed, proud or back;
//! - quoins, jambs, sills and voussoirs are dressed stones a century old (stones.rs `dressed_block`), the quoins long and
//!   short in turn with a real bond;
//! - the break: a stone stays only if its top lies under the face's break line there and the course under it carries
//!   it (more than half its bed on kept stones): the top steps by whole stones, never along a smooth curve, and nothing
//!   is perched;
//! - between the faces the core: old lime, recessed 3-5 cm behind the faces (so the joints are deep and dark), its broken
//!   top a lumpy band studded with small rubble set in it;
//! - the wall leans a little and bulges (an old wall settled), so no course runs dead level and no face is a plane.
use makepad_draw::*;

use super::bedrock::Field;
use super::noise::{fbm, Rng};
use super::stones::{self, rot_axis, rot_mul, Library};
use crate::mesh_scene::{Instance, Prototype, VertexAttr};

pub const T_WALL: f32 = 0.8;

/// One opening: its middle along the wall, its width, its sill and its arch's spring (metres over the floor), and the
/// arch ring's depth.
#[derive(Clone, Copy)]
pub struct Opening {
    pub u: f32,
    pub w: f32,
    pub sill: f32,
    pub spring: f32,
    pub ring: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Which {
    West,
    Left,
    Right,
    East,
}

/// One wall of the chapel (ruin2.py `Wall`): its centre line's origin (x, z), its way along and out, its inner span and
/// how far the corner courses run past each end, its break line, its openings, its lean and bulge.
pub struct Wall {
    pub which: Which,
    pub o: (f32, f32),
    pub eu: (f32, f32),
    pub en: (f32, f32),
    pub u0: f32,
    pub u1: f32,
    pub ext: (f32, f32),
    pub openings: Vec<Opening>,
    pub lean: f32,
    pub bulge: f32,
}

fn noise1(u: f32, s: f32) -> f32 {
    fbm(u, 0.0, s, 0.45, 3, 700 + s as i32)
}

fn bites(u: f32, centres: &[(f32, f32, f32)]) -> f32 {
    centres.iter().map(|&(c, w, d)| { let t = (u - c).abs() / w; if t < 1.0 { d * (1.0 - t * t) } else { 0.0 } }).sum()
}

impl Wall {
    /// The break line's height over the floor at u on a face (`side` 1 outside, -1 inside).
    pub fn profile(&self, u: f32, side: f32) -> f32 {
        match self.which {
            Which::West => {
                let gable = 3.7 + (1.35 * (1.0 - u.abs() / 4.2)).max(0.0);
                let loss = bites(u, &[(-2.6, 1.6, 1.3), (1.0, 0.7, 0.45), (2.9, 1.0, 0.7)]) + 0.18 * noise1(u * 1.4, 3.0 + side);
                let corner = 0.6 * (1.0 - (u + 4.4).abs().min((u - 4.4).abs()) / 0.7).max(0.0);
                (gable - loss + corner).min(5.0) + if side < 0.0 { 0.12 } else { 0.0 } * noise1(u * 3.0, 9.0)
            }
            Which::Left => {
                let z = u;
                let mut top = (3.5 - 0.42 * (z + 9.4).max(0.0)).max(0.9);
                top -= bites(z, &[(-3.3, 0.9, 0.75)]) + 0.15 * noise1(z * 1.2, 11.0 + side);
                let corner = 1.0 * (1.0 - (z + 10.4).abs() / 0.8).max(0.0) + 0.3 * (1.0 - (z + 1.1).abs() / 0.9).max(0.0);
                (top + corner).max(0.25)
            }
            Which::Right => {
                let z = u;
                let mut top = 4.0 - 0.75 * (z + 9.6).max(0.0);
                top = top.max(1.5 + 0.35 * noise1(z * 0.7, 21.0));
                top -= bites(z, &[(-4.4, 1.1, 1.25), (-7.0, 0.5, 0.4)]) + 0.15 * noise1(z * 1.3, 23.0 + side);
                let corner = 0.25 * (1.0 - (z + 1.1).abs() / 0.9).max(0.0);
                (top + corner).max(0.3)
            }
            Which::East => {
                let top = 0.62 + 0.2 * noise1(u * 1.5, 31.0 + side) - bites(u, &[(0.2, 2.6, 1.2), (-3.0, 0.6, 0.2)]);
                let corner = 0.4 * (1.0 - (u + 4.4).abs() / 1.0).max(0.0) + 0.25 * (1.0 - (u - 4.4).abs() / 1.0).max(0.0);
                (top + corner).max(0.05)
            }
        }
    }

    /// The wall's height as built (its original top over the floor).
    pub fn orig(&self, u: f32) -> f32 {
        match self.which {
            Which::West => 3.7 + (1.6 * (1.0 - u.abs() / 4.8)).max(0.0),
            _ => 4.2,
        }
    }

    /// A point of the wall's frame (u along, y up, n out) in the summit's frame, the wall's lean and bulge in.
    pub fn world(&self, u: f32, y: f32, n: f32, y0: f32, height: f32) -> Vec3f {
        let t = ((y - y0) / height.max(0.5)).clamp(0.0, 1.0);
        let span = (self.u1 - self.u0).max(1.0);
        let s = ((u - self.u0) / span).clamp(0.0, 1.0);
        let n = n + (y - y0).max(0.0) * self.lean.tan() + self.bulge * (std::f32::consts::PI * s).sin() * (std::f32::consts::PI * t).sin();
        vec3f(self.o.0 + self.eu.0 * u + self.en.0 * n, y, self.o.1 + self.eu.1 * u + self.en.1 * n)
    }

    /// The wall's frame axes (u, y, n) as rows of a turn, the lean in.
    fn axes(&self) -> [Vec3f; 3] {
        let eu = vec3f(self.eu.0, 0.0, self.eu.1);
        let en = vec3f(self.en.0, 0.0, self.en.1);
        let up = (vec3f(0.0, 1.0, 0.0) + en * self.lean.tan()).normalize();
        let en = (en - up * en.dot(up)).normalize();
        [eu, up, en]
    }

    /// (u, n) of a ground point in the wall's frame.
    pub fn local(&self, x: f32, z: f32) -> (f32, f32) {
        let (dx, dz) = (x - self.o.0, z - self.o.1);
        (dx * self.eu.0 + dz * self.eu.1, dx * self.en.0 + dz * self.en.1)
    }

    /// The span of u its own faces run over: the end walls (west, east) carry the corners.
    pub fn span(&self) -> (f32, f32) {
        match self.which {
            Which::West | Which::East => (self.u0 - T_WALL, self.u1 + T_WALL),
            _ => (self.u0, self.u1),
        }
    }
}

/// The chapel's walls (ruin2.py `chapel`): interior x -4..4, z -10..-1.5.
pub fn walls() -> Vec<Wall> {
    let tw = T_WALL;
    let (x_in, z_w, z_e) = (4.0f32, -10.0f32, -1.5f32);
    vec![
        Wall {
            which: Which::West,
            o: (0.0, z_w - tw / 2.0),
            eu: (1.0, 0.0),
            en: (0.0, -1.0),
            u0: -x_in,
            u1: x_in,
            ext: (tw, tw),
            openings: vec![Opening { u: 0.15, w: 1.0, sill: -0.05, spring: 1.7, ring: 0.32 }, Opening { u: -0.45, w: 0.5, sill: 3.0, spring: 3.65, ring: 0.24 }],
            lean: 0.9f32.to_radians(),
            bulge: 0.04,
        },
        Wall { which: Which::Left, o: (-x_in - tw / 2.0, 0.0), eu: (0.0, 1.0), en: (-1.0, 0.0), u0: z_w, u1: z_e, ext: (tw, tw), openings: vec![Opening { u: -7.6, w: 0.42, sill: 1.25, spring: 2.05, ring: 0.22 }], lean: 1.2f32.to_radians(), bulge: 0.06 },
        Wall { which: Which::Right, o: (x_in + tw / 2.0, 0.0), eu: (0.0, 1.0), en: (1.0, 0.0), u0: z_w, u1: z_e, ext: (tw, tw), openings: vec![], lean: 0.6f32.to_radians(), bulge: 0.03 },
        Wall { which: Which::East, o: (0.0, z_e + tw / 2.0), eu: (1.0, 0.0), en: (0.0, 1.0), u0: -x_in, u1: x_in, ext: (tw, tw), openings: vec![], lean: 0.0, bulge: 0.0 },
    ]
}

/// The u half-width an opening takes out of a band ylo..yhi (over the floor; ruin2.py `opening_gap`, with the arch's
/// ring kept for its voussoirs).
fn opening_gap(op: &Opening, ylo: f32, yhi: f32) -> f32 {
    let r = op.w / 2.0;
    let rout = r + op.ring + 0.01;
    if yhi <= op.sill + 0.01 || ylo >= op.spring + rout {
        return 0.0;
    }
    if ylo < op.spring {
        return r;
    }
    let dy = ylo - op.spring;
    (rout * rout - dy * dy).max(0.0).sqrt()
}

/// The hole an opening makes in the core at u: the y interval (over the floor) it takes, if any.
fn hole_at(op: &Opening, u: f32) -> Option<(f32, f32)> {
    let r = op.w / 2.0;
    let du = (u - op.u).abs();
    if du >= r {
        return None;
    }
    Some((op.sill, op.spring + (r * r - du * du).sqrt()))
}

/// What the chapel adds to the scene, and what the rest of the summit reads of it.
pub struct Chapel {
    pub walls: Vec<Wall>,
    /// The base the walls are founded on, and the floor inside (summit frame).
    pub y0: f32,
    pub floor: f32,
}

impl Chapel {
    /// How high the wall stands over the ground at a point of its line, and how much it lost there (metres): for the
    /// fallen stone and the apron.
    pub fn lost(&self, w: &Wall, u: f32, side: f32) -> f32 {
        (w.orig(u) - w.profile(u, side)).max(0.0)
    }

    /// Whether (x, z) lies in a wall's footprint grown by `pad`.
    pub fn in_walls(&self, x: f32, z: f32, pad: f32) -> bool {
        self.walls.iter().any(|w| {
            let (u, n) = w.local(x, z);
            let (a, b) = w.span();
            u > a - pad && u < b + pad && n.abs() < T_WALL / 2.0 + pad
        })
    }

    /// Whether (x, z) lies in a wall's footprint grown by `pad` where the wall still stands over its heap (where it is
    /// gone to its footing the heap runs over its line and things lie on it: apron.rs).
    pub fn in_standing(&self, x: f32, z: f32, pad: f32) -> bool {
        self.walls.iter().any(|w| {
            let (u, n) = w.local(x, z);
            let (a, b) = w.span();
            u > a - pad && u < b + pad && n.abs() < T_WALL / 2.0 + pad && w.profile(u.clamp(a, b), 1.0) >= 0.15
        })
    }

    /// Whether (x, z) lies inside the chapel's room.
    pub fn inside(&self, x: f32, z: f32) -> bool {
        x > -4.0 && x < 4.0 && z > -10.0 && z < -1.5
    }
}

/// The libraries the walls are laid with: rubble stones (each axis -1..1) and dressed stones of a few proportions.
pub struct WallLibs {
    pub rubble: Vec<stones::Stone>,
    pub dressed: Vec<(Vec3f, stones::Stone)>,
}

pub fn libs(seed: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> WallLibs {
    let nr = 40;
    let shapes = [vec3f(0.36, 0.13, 0.2), vec3f(0.2, 0.13, 0.3), vec3f(0.3, 0.2, 0.18), vec3f(0.16, 0.16, 0.4), vec3f(0.3, 0.05, 0.4)];
    let nd = 24;
    let slots: Vec<std::sync::Mutex<Option<stones::Stone>>> = (0..nr + nd).map(|_| std::sync::Mutex::new(None)).collect();
    run(nr + nd, &|i| {
        let mut r = Rng::new(seed as u64 * 131 + i as u64 * 7 + 3);
        let s = if i < nr { stones::rubble_block(&mut r, 3) } else { stones::dressed_block(&mut r, shapes[(i - nr) % shapes.len()], 1.3, 0.12, 3) };
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(s);
        }
    });
    let mut made: Vec<stones::Stone> = slots.into_iter().map(|s| s.into_inner().ok().flatten().expect("made")).collect();
    let dressed = made.split_off(nr).into_iter().enumerate().map(|(k, s)| (shapes[k % shapes.len()], s)).collect();
    WallLibs { rubble: made, dressed }
}

/// The lime core of a wall as a mesh in the summit's frame: per column of 3 cm along the wall, its solid spans (the
/// base to the broken top, less the openings), a front and a back face recessed behind the stones' faces, a lumpy top
/// across the thickness, the openings' soffits and the reveals where a span ends. Params [depth, dirt run, height
/// over the ground, 0].
fn core_mesh(w: &Wall, ch: &Chapel, field: &Field, out: &mut (Vec<Vec3f>, Vec<VertexAttr>, Vec<u32>), lime: u8) {
    let (ua, ub) = w.span();
    let height = ch.floor + w.orig(0.0) - ch.y0;
    let recess = |side: f32| if (w.which == Which::Left && side > 0.0) || (w.which == Which::West && side > 0.0) { 0.05 } else { 0.035 };
    let top = |u: f32| ch.floor + w.profile(u, 1.0).min(w.profile(u, -1.0)) - 0.05 + 0.05 * fbm(u, 0.0, 3.1, 3.0, 3, 811 + w.which as i32);
    // the breakpoints: 3 cm columns, and the openings' edges exactly
    let mut us: Vec<f32> = Vec::new();
    let n = ((ub - ua) / 0.03).ceil() as usize;
    for i in 0..=n {
        us.push(ua + (ub - ua) * i as f32 / n as f32);
    }
    for op in &w.openings {
        us.push(op.u - op.w / 2.0);
        us.push(op.u + op.w / 2.0);
    }
    us.sort_by(|a, b| a.partial_cmp(b).unwrap());
    us.dedup_by(|a, b| (*a - *b).abs() < 1.0e-4);
    // the solid spans at u: from the base to the top, less the holes (each over the floor + floor)
    let spans = |u: f32| -> Vec<(f32, f32)> {
        let mut iv = vec![(ch.y0, top(u))];
        for op in &w.openings {
            if let Some((a, b)) = hole_at(op, u) {
                let (a, b) = (a + ch.floor, b + ch.floor);
                let mut nv = Vec::new();
                for &(p, q) in &iv {
                    if b <= p || a >= q {
                        nv.push((p, q));
                    } else {
                        if a > p {
                            nv.push((p, a));
                        }
                        if b < q {
                            nv.push((b, q));
                        }
                    }
                }
                iv = nv;
            }
        }
        iv.retain(|(p, q)| q - p > 0.01);
        iv
    };
    let (pts, attrs, idx) = out;
    let mut vert = |p: Vec3f, cav: f32, run: f32| -> u32 {
        let jd = (p.y - field.ground(p.x, p.z)).max(0.0);
        pts.push(p);
        attrs.push(VertexAttr { material: lime, params: [cav, run, jd, 0.0] });
        (pts.len() - 1) as u32
    };
    let quad = |a: u32, b: u32, c: u32, d: u32, idx: &mut Vec<u32>| idx.extend_from_slice(&[a, b, c, a, c, d]);
    let nf = T_WALL / 2.0 - recess(1.0);
    let nb = -(T_WALL / 2.0 - recess(-1.0));
    for i in 0..us.len() - 1 {
        let (u_a, u_b) = (us[i], us[i + 1]);
        let um = 0.5 * (u_a + u_b);
        let (sa, sb) = (spans(u_a + 1.0e-4), spans(u_b - 1.0e-4));
        let sm = spans(um);
        if sa.len() != sb.len() || sa.len() != sm.len() {
            continue;
        }
        for (k, (&(pa, qa), &(pb, qb))) in sa.iter().zip(&sb).enumerate() {
            let at = |u: f32, y: f32, n: f32| w.world(u, y, n, ch.y0, height);
            let run = 0.4 * (0.5 + 0.5 * fbm(um, 0.0, 1.7, 1.8, 2, 88));
            // front and back
            let f = [vert(at(u_a, pa, nf), 0.2, run), vert(at(u_b, pb, nf), 0.2, run), vert(at(u_b, qb, nf), 0.1, run), vert(at(u_a, qa, nf), 0.1, run)];
            quad(f[0], f[1], f[2], f[3], idx);
            let b = [vert(at(u_a, pa, nb), 0.2, run), vert(at(u_b, pb, nb), 0.2, run), vert(at(u_b, qb, nb), 0.1, run), vert(at(u_a, qa, nb), 0.1, run)];
            quad(b[1], b[0], b[3], b[2], idx);
            // the top across the thickness, lumpy (the broken core), in three strips; a soffit's underside flat
            let is_top = k == sa.len() - 1;
            let ns = [nb, nb * 0.33 + nf * 0.0, nf * 0.33, nf];
            let lump = |u: f32, n: f32| if is_top { 0.06 * fbm(u, 0.0, n, 6.0, 3, 813) + 0.03 * (0.5 - (n / (T_WALL / 2.0)).abs()) } else { 0.0 };
            let ta: Vec<u32> = ns.iter().map(|&n| vert(at(u_a, qa + lump(u_a, n), n), if is_top { 0.5 } else { 0.3 }, run)).collect();
            let tb: Vec<u32> = ns.iter().map(|&n| vert(at(u_b, qb + lump(u_b, n), n), if is_top { 0.5 } else { 0.3 }, run)).collect();
            for j in 0..3 {
                quad(ta[j], ta[j + 1], tb[j + 1], tb[j], idx);
            }
            // the underside where a span starts over a hole (a soffit) or over the base
            if pa > ch.y0 + 0.01 {
                let da = vert(at(u_a, pa, nb), 0.4, run);
                let db = vert(at(u_b, pb, nb), 0.4, run);
                let fa = vert(at(u_a, pa, nf), 0.4, run);
                let fb = vert(at(u_b, pb, nf), 0.4, run);
                quad(da, db, fb, fa, idx);
            }
        }
        // reveals: where the span count changes at this column's ends (a jamb), a side face across the thickness
        let s_next = if i + 2 < us.len() { spans(0.5 * (us[i + 1] + us[i + 2])) } else { Vec::new() };
        if s_next.len() != sm.len() {
            let u = u_b;
            let mine: Vec<(f32, f32)> = sm.clone();
            let theirs = s_next;
            for &(p, q) in &mine {
                // the part of [p, q] the next column does not hold
                let covered: Vec<(f32, f32)> = theirs.iter().filter_map(|&(a, b)| { let (lo, hi) = (a.max(p), b.min(q)); (hi > lo).then_some((lo, hi)) }).collect();
                let mut y = p;
                let mut gaps = Vec::new();
                for (lo, hi) in covered {
                    if lo > y {
                        gaps.push((y, lo));
                    }
                    y = y.max(hi);
                }
                if q > y {
                    gaps.push((y, q));
                }
                for (lo, hi) in gaps {
                    let at = |y: f32, n: f32| w.world(u, y, n, ch.y0, height);
                    let a = [vert(at(lo, nb), 0.3, 0.2), vert(at(lo, nf), 0.3, 0.2), vert(at(hi, nf), 0.3, 0.2), vert(at(hi, nb), 0.3, 0.2)];
                    quad(a[0], a[1], a[2], a[3], idx);
                }
            }
        }
        let s_prev = if i >= 1 { spans(0.5 * (us[i - 1] + us[i])) } else { Vec::new() };
        if s_prev.len() != sm.len() && i >= 1 {
            let u = u_a;
            for &(p, q) in &sm {
                let covered: Vec<(f32, f32)> = s_prev.iter().filter_map(|&(a, b)| { let (lo, hi) = (a.max(p), b.min(q)); (hi > lo).then_some((lo, hi)) }).collect();
                let mut y = p;
                let mut gaps = Vec::new();
                for (lo, hi) in covered {
                    if lo > y {
                        gaps.push((y, lo));
                    }
                    y = y.max(hi);
                }
                if q > y {
                    gaps.push((y, q));
                }
                for (lo, hi) in gaps {
                    let at = |y: f32, n: f32| w.world(u, y, n, ch.y0, height);
                    let a = [vert(at(lo, nb), 0.3, 0.2), vert(at(lo, nf), 0.3, 0.2), vert(at(hi, nf), 0.3, 0.2), vert(at(hi, nb), 0.3, 0.2)];
                    quad(a[0], a[3], a[2], a[1], idx);
                }
            }
        }
    }
}

/// One laid stone: its prototype (a library index), its centre in the wall's frame (u, y, n), its half-extents, its
/// own turn in the wall's frame (crooked in its bed), and whether it is dressed.
struct Laid {
    proto: u32,
    u: f32,
    y: f32,
    n: f32,
    half: Vec3f,
    crook: [Vec3f; 3],
}

/// The chapel built on `field`: its prototypes (numbered from `first`) and instances, lifted by `lift` (the summit's
/// frame to the map's), and the chapel the rest of the summit reads. `loose` is the summit's library of small stones
/// (the core's rubble, numbered from `loose_first`).
#[allow(clippy::too_many_arguments)]
pub fn build(field: &Field, libs: &WallLibs, seed: u32, first: u32, lift: Vec3f, loose: (&Library, u32), wall_mat: u8, lime_mat: u8) -> (Chapel, Vec<Prototype>, Vec<Instance>) {
    let ws = walls();
    let mut r = Rng::new(seed as u64 * 4099 + 11);
    // the base: under the lowest ground along the walls; the floor: the ground inside at the room's middle
    let mut gmin = f32::MAX;
    for w in &ws {
        let (a, b) = w.span();
        for i in 0..=60 {
            let u = a - 0.8 + (b - a + 1.6) * i as f32 / 60.0;
            for n in [-0.4f32, 0.0, 0.4] {
                let p = w.world(u, 0.0, n, 0.0, 1.0);
                gmin = gmin.min(field.ground(p.x, p.z));
            }
        }
    }
    let y0 = gmin - 0.25;
    let floor = field.ground(0.0, -5.5);
    let ch = Chapel { walls: ws, y0, floor };
    let mut prototypes = Vec::new();
    // the libraries' prototypes: rubble, then dressed
    for s in &libs.rubble {
        prototypes.push(stones::prototype(s, wall_mat, 0.01));
    }
    for (_, s) in &libs.dressed {
        prototypes.push(stones::prototype(s, wall_mat, 0.01));
    }
    let n_rubble = libs.rubble.len() as u32;
    let mut instances = Vec::new();
    // the courses: one table for the whole chapel (masonry5 `course_lines5`: 8-30 cm)
    let mut cl = vec![y0];
    while *cl.last().unwrap() < floor + 5.6 {
        let h = (0.165 + 0.05 * r.normal()).clamp(0.08, 0.30);
        cl.push(cl.last().unwrap() + h);
    }
    let dressed_for = |r: &mut Rng, half: Vec3f| -> u32 {
        // the dressed prototype whose proportions are nearest (each axis -1..1, so any is stretched to the stone)
        let ratio = |h: Vec3f| vec3f(h.x / h.y, 1.0, h.z / h.y);
        let want = ratio(half);
        let mut best = (f32::MAX, 0usize);
        for (k, (shape, _)) in libs.dressed.iter().enumerate() {
            let s = ratio(*shape);
            let d = (s.x.ln() - want.x.ln()).abs() + (s.z.ln() - want.z.ln()).abs() + 0.3 * r.f();
            if d < best.0 {
                best = (d, k);
            }
        }
        n_rubble + best.1 as u32
    };
    let mut lime = (Vec::new(), Vec::new(), Vec::new());
    for (wi, w) in ch.walls.iter().enumerate() {
        let height = floor + w.orig(0.0) - y0;
        let mut laid: Vec<Laid> = Vec::new();
        // ---- the quoins at this wall's outer corners (the end walls carry the corners: long on this wall, then short)
        let mut quoin_spans: Vec<(f32, f32, f32, f32)> = Vec::new();
        if matches!(w.which, Which::West | Which::East) {
            for end in [0, 1] {
                let other = ch.walls.iter().find(|o| o.which == if end == 0 { Which::Left } else { Which::Right }).expect("a side wall");
                let (ua, ub) = w.span();
                let sgn = if end == 0 { 1.0 } else { -1.0 };
                let uc = if end == 0 { ua } else { ub };
                let o_u = if w.which == Which::West { other.u0 } else { other.u1 };
                let lim = floor + (0..3).map(|q| { let d = [0.3, 0.6, 1.0][q]; w.profile(uc + sgn * d, 1.0).min(other.profile(o_u + if w.which == Which::West { d } else { -d }, 1.0)) }).fold(f32::MAX, f32::min);
                let mut k = 0usize;
                let mut long = r.f() < 0.5;
                let mut prev = true;
                while k + 1 < cl.len() && cl[k] < lim + 0.6 {
                    let mut nc = 1;
                    while k + nc < cl.len() - 1 && cl[k + nc] - cl[k] < 0.24 {
                        nc += 1;
                    }
                    let (ylo, yhi) = (cl[k], cl[(k + nc).min(cl.len() - 1)]);
                    let hq = yhi - ylo;
                    let lq = r.range(0.55, 0.9);
                    let dq = r.range(0.3, 0.5);
                    let keep = prev && ylo + hq < lim + 0.02;
                    let jh = r.range(0.006, 0.014);
                    // long: along this wall Lq, into the other dq; short: along this wall dq, Lq along the other
                    let (along, across) = if long { (lq, dq.max(T_WALL)) } else { (dq, lq.max(T_WALL)) };
                    let u_lo = if end == 0 { uc } else { uc - along };
                    quoin_spans.push((u_lo, u_lo + along, ylo, yhi));
                    if keep {
                        // its outer faces flush with this wall's outer face and the side wall's outer face (u = uc)
                        let half = vec3f(along * 0.5 - 0.006, (hq - jh) * 0.5, across.min(T_WALL) * 0.5);
                        laid.push(Laid { proto: dressed_for(&mut r, half), u: u_lo + along * 0.5, y: ylo + jh * 0.5 + (hq - jh) * 0.5, n: T_WALL * 0.5 - half.z, half, crook: crook(&mut r, 0.4) });
                    }
                    prev = keep;
                    long = !long;
                    k += nc;
                }
            }
        }
        // ---- the jambs, sills and voussoirs of the openings (both faces: through the wall outside, 0.3 m inside)
        let mut jamb_spans: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
        for op in &w.openings {
            let rr = op.w / 2.0;
            for side in [1.0f32, -1.0] {
                let depth = if side > 0.0 { T_WALL * 0.5 } else { 0.3 };
                for sgn in [-1.0f32, 1.0] {
                    let mut yb = op.sill;
                    let mut long = r.f() < 0.5;
                    while yb < op.spring - 0.04 {
                        let mut hj = r.range(0.2, 0.34).min(op.spring - yb);
                        if op.spring - (yb + hj) < 0.08 {
                            hj = op.spring - yb;
                        }
                        let lj = if long { r.range(0.38, 0.55) } else { r.range(0.2, 0.28) };
                        let a = op.u + sgn * rr;
                        let (u_lo, u_hi) = if sgn > 0.0 { (a, a + lj) } else { (a - lj, a) };
                        jamb_spans.push((u_lo, u_hi, floor + yb, floor + yb + hj, side));
                        let top_ok = floor + yb + hj <= floor + w.profile(0.5 * (u_lo + u_hi), side) + 0.03;
                        if top_ok {
                            let jh = r.range(0.006, 0.012);
                            let half = vec3f((lj - 0.012) * 0.5, (hj - jh) * 0.5, depth * 0.5);
                            laid.push(Laid { proto: dressed_for(&mut r, half), u: 0.5 * (u_lo + u_hi), y: floor + yb + jh * 0.5 + (hj - jh) * 0.5, n: side * (T_WALL * 0.5 - half.z), half, crook: crook(&mut r, 0.3) });
                        }
                        yb += hj;
                        long = !long;
                    }
                }
                // the voussoirs round the arch (ruin2.py `arch_stones`)
                let rm = rr + op.ring / 2.0;
                let mut n = (std::f32::consts::PI * rm / 0.24).round() as usize;
                if n % 2 == 0 {
                    n += 1;
                }
                for i in 0..n {
                    let th0 = std::f32::consts::PI * (1.0 - i as f32 / n as f32);
                    let th1 = std::f32::consts::PI * (1.0 - (i + 1) as f32 / n as f32);
                    let th = 0.5 * (th0 + th1);
                    let (u, y) = (op.u + rm * th.cos(), floor + op.spring + rm * th.sin());
                    if y + op.ring * 0.5 > floor + w.profile(u, side) + 0.05 {
                        continue;
                    }
                    let arc = rm * (th0 - th1);
                    let half = vec3f(arc * 0.5 - 0.006, op.ring * 0.5 - 0.004, depth * 0.5);
                    // turned in the wall's plane so its height runs out from the arch's centre
                    let m = rot_axis(vec3f(0.0, 0.0, 1.0), th - std::f32::consts::FRAC_PI_2);
                    laid.push(Laid { proto: dressed_for(&mut r, half), u, y, n: side * (T_WALL * 0.5 - half.z), half, crook: m });
                }
                if side > 0.0 && op.sill > 0.3 {
                    let hs = 0.09;
                    let half = vec3f((op.w + 0.3) * 0.5, (hs - 0.008) * 0.5, T_WALL * 0.5);
                    laid.push(Laid { proto: dressed_for(&mut r, half), u: op.u, y: floor + op.sill - hs * 0.5, n: 0.0, half, crook: crook(&mut r, 0.2) });
                }
            }
        }
        // ---- the rubble faces, course by course
        let (ua, ub) = w.span();
        for side in [1.0f32, -1.0] {
            let (fa, fb) = if side > 0.0 { (ua, ub) } else { (w.u0, w.u1) };
            let wander = |u: f32| 0.022 * fbm(u, 0.0, side * 1.7 + wi as f32 * 3.1, 0.45, 2, 900 + wi as i32) + 0.008 * fbm(u, 0.0, side + wi as f32, 2.5, 2, 950 + wi as i32);
            let weather = (w.which == Which::Left || w.which == Which::West) && side > 0.0;
            // kept stones of the course below, as u spans, to carry the next
            let mut below: Vec<(f32, f32)> = vec![(fa - 1.0, fb + 1.0)];
            for k in 0..cl.len() - 1 {
                let (ylo, yhi) = (cl[k], cl[k + 1]);
                let ch_ = yhi - ylo;
                let mut kept_now: Vec<(f32, f32)> = Vec::new();
                // the spans free of openings, quoins and jambs
                let mut iv = vec![(fa, fb)];
                let cut = |a: f32, b: f32, iv: &mut Vec<(f32, f32)>| {
                    let mut nv = Vec::new();
                    for &(p, q) in iv.iter() {
                        if b <= p || a >= q {
                            nv.push((p, q));
                        } else {
                            if a > p {
                                nv.push((p, a));
                            }
                            if b < q {
                                nv.push((b, q));
                            }
                        }
                    }
                    *iv = nv;
                };
                for op in &w.openings {
                    let hw = opening_gap(op, ylo - floor, yhi - floor);
                    if hw > 0.0 {
                        cut(op.u - hw, op.u + hw, &mut iv);
                    }
                }
                if side > 0.0 {
                    for &(a, b, lo, hi) in &quoin_spans {
                        if hi > ylo + 0.02 && lo < yhi - 0.02 {
                            cut(a, b, &mut iv);
                        }
                    }
                }
                for &(a, b, lo, hi, s) in &jamb_spans {
                    if s == side && hi > ylo + 0.02 && lo < yhi - 0.02 {
                        cut(a, b, &mut iv);
                    }
                }
                for (p, q) in iv {
                    let mut u = p + r.range(0.0, 0.5) * ch_ * if k % 2 == 0 { 1.0 } else { 0.4 };
                    if u - p < 0.06 {
                        u = p;
                    }
                    while u < q - 0.06 {
                        let mut len = (ch_ * r.range(1.3, 2.8)).clamp(0.16, 0.85);
                        if q - (u + len) < 0.12 {
                            len = q - u;
                        }
                        let joint = r.range(0.01, 0.03) * if weather { 1.4 } else { 1.0 };
                        let bed = r.range(0.008, 0.022);
                        let (s0, s1) = (u, u + len);
                        let uc = 0.5 * (s0 + s1);
                        let wl = wander(uc);
                        let (lo, hi) = (ylo + wl + bed * 0.5, yhi + wander(uc + 0.3) * 0.6 - bed * 0.5);
                        let h = (hi - lo).max(0.04);
                        let top_line = floor + w.profile(uc, side);
                        // carried: more than half its bed on kept stones below
                        let carried = below.iter().map(|&(a, b)| (b.min(s1) - a.max(s0)).max(0.0)).sum::<f32>() > 0.5 * len;
                        let keep = lo + h <= top_line + 0.03 && carried;
                        // buried wholly
                        let mid = w.world(uc, lo + h, side * T_WALL * 0.5, y0, height);
                        let buried = lo + h < field.ground(mid.x, mid.z) - 0.04;
                        if keep {
                            kept_now.push((s0, s1));
                            if !buried {
                                let depth = r.range(0.22, 0.38);
                                let mut proud = 0.008 * r.normal();
                                if r.f() < 0.1 {
                                    proud += r.range(-0.03, 0.03);
                                }
                                let half = vec3f((len - joint) * 0.5, h * 0.5, depth * 0.5);
                                let crooked = if r.f() < 0.12 { 0.06 } else { 0.02 };
                                laid.push(Laid { proto: r.int(0, n_rubble as i32) as u32, u: uc, y: lo + h * 0.5, n: side * (T_WALL * 0.5 - depth * 0.5 + proud), half, crook: crook(&mut r, crooked / 0.04) });
                            }
                        }
                        u += len;
                    }
                }
                // what carries the next course: this course's kept stones, and the openings' and corners' own stones
                below = kept_now;
                for &(a, b, lo, hi) in &quoin_spans {
                    if hi > ylo && lo < yhi + 0.3 {
                        below.push((a, b));
                    }
                }
                for &(a, b, lo, hi, s) in &jamb_spans {
                    if s == side && hi > ylo && lo < yhi + 0.3 {
                        below.push((a, b));
                    }
                }
                if below.is_empty() && yhi > floor + w.profile(0.5 * (fa + fb), side) + 0.5 {
                    break;
                }
            }
        }
        // ---- the core's rubble on the broken top: small stones set in the lime
        let (lib, lfirst) = loose;
        let mut u = ua + 0.03;
        while u < ub - 0.03 {
            let tp = floor + w.profile(u, 1.0).min(w.profile(u, -1.0)) - 0.05 + 0.05 * fbm(u, 0.0, 3.1, 3.0, 3, 811 + w.which as i32);
            let in_hole = w.openings.iter().any(|op| hole_at(op, u).is_some_and(|(_, b)| floor + b > tp - 0.1));
            if !in_hole {
                for _ in 0..3 {
                    let n = r.range(-0.3, 0.3);
                    let size = (r.range(0.03f32.ln(), 0.11f32.ln())).exp();
                    let p = w.world(u + r.range(-0.03, 0.03), tp, n, y0, height);
                    let k = r.int(0, lib.stones.len() as i32) as usize;
                    let m = rot_mul(&rot_axis(vec3f(0.0, 1.0, 0.0), r.range(0.0, 6.3)), &rot_axis(vec3f(1.0, 0.0, 0.0), r.range(-0.3, 0.3)));
                    let foot = p - vec3f(0.0, r.range(0.3, 0.6) * size, 0.0);
                    instances.push(stones::instance(lfirst + k as u32, foot + lift, &m, Vec3f::all(size), r.next_u32()));
                }
            }
            u += r.range(0.07, 0.14);
        }
        // ---- the laid stones as instances: the wall's frame (its lean in), the stone's crook, stretched to its box
        let ax = w.axes();
        let wall_m = [vec3f(ax[0].x, ax[1].x, ax[2].x), vec3f(ax[0].y, ax[1].y, ax[2].y), vec3f(ax[0].z, ax[1].z, ax[2].z)];
        for s in &laid {
            let centre = w.world(s.u, s.y, s.n, y0, height);
            let m = rot_mul(&wall_m, &s.crook);
            let mut inst = stones::instance(first + s.proto, centre + lift, &m, s.half, r.next_u32());
            inst.seed = (inst.seed & 0xFFF0_0000) | (hash_stone(wi as u32, s.u, s.y) & 0xF_FFFF);
            instances.push(inst);
        }
        core_mesh(w, &ch, field, &mut lime, lime_mat);
    }
    let (lp, la, li) = lime;
    let ln = super::vertex_normals(&lp, &li);
    let lp: Vec<Vec3f> = lp.into_iter().collect();
    instances.push(Instance::standing(first + prototypes.len() as u32, lift, 0.0, 0.0, 0.0, 1.0, 0x0010_0001));
    prototypes.push(Prototype::new(lp, ln, la, li, 0.02));
    (ch, prototypes, instances)
}

fn hash_stone(w: u32, u: f32, y: f32) -> u32 {
    super::noise::hash3((u * 100.0) as i32, (y * 100.0) as i32, w as i32, 977)
}

/// A small turn in the wall's frame (rows): about the wall's normal (crooked in its bed) and a little about u and y
/// (proud at one end), `amount` 1 for the usual 2 degrees.
fn crook(r: &mut Rng, amount: f32) -> [Vec3f; 3] {
    let a = rot_axis(vec3f(0.0, 0.0, 1.0), 0.035 * amount * r.normal());
    let b = rot_axis(vec3f(0.0, 1.0, 0.0), 0.02 * amount * r.normal());
    let c = rot_axis(vec3f(1.0, 0.0, 0.0), 0.015 * amount * r.normal());
    rot_mul(&rot_mul(&a, &b), &c)
}
