//! The summit proof's own noise (`hash3`, `h01`, `vnoise`, `fbm`, `fbm_lod`, `worley`, `smooth`, `vor2`): the shapes
//! passed at the bar (2026-11-18) were drawn with these, so the port keeps their arithmetic (the 32-bit hash is the
//! as wrapping u32 arithmetic) rather than noise.rs's lowbias32 lattice, whose cells would give other rocks, stones and
//! lichens. Everything in f32: the summit's coordinates stay within 80 m and its finest lattice is the lichen's 520 per
//! metre.

/// The proof's lattice hash (core.py `hash3`).
#[inline(always)]
pub fn hash3(ix: i32, iy: i32, iz: i32, seed: i32) -> u32 {
    let h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add((iz as u32).wrapping_mul(1_274_126_177))
        .wrapping_add((seed as u32).wrapping_mul(2_246_822_519));
    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

/// The hash in 0..1.
#[inline(always)]
pub fn h01(ix: i32, iy: i32, iz: i32, seed: i32) -> f32 {
    (hash3(ix, iy, iz, seed) as f64 * (1.0 / 4_294_967_296.0)) as f32
}

/// A hash's bits `>> shift & mask` in 0..1 (the proof's `((hh >> s) & 1023) / 1023.0`).
#[inline(always)]
pub fn bits(h: u32, shift: u32, mask: u32) -> f32 {
    ((h >> shift) & mask) as f32 / mask as f32
}

#[inline(always)]
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
fn fade(f: f32) -> f32 {
    f * f * f * (f * (f * 6.0 - 15.0) + 10.0)
}

/// Value noise in -1..1, quintic fade.
pub fn vnoise(x: f32, y: f32, z: f32, seed: i32) -> f32 {
    let (fx0, fy0, fz0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - fx0, y - fy0, z - fz0);
    let (ix, iy, iz) = (fx0 as i32, fy0 as i32, fz0 as i32);
    let (ux, uy, uz) = (fade(fx), fade(fy), fade(fz));
    let a = h01(ix, iy, iz, seed);
    let b = h01(ix + 1, iy, iz, seed);
    let c = h01(ix, iy + 1, iz, seed);
    let d = h01(ix + 1, iy + 1, iz, seed);
    let e = h01(ix, iy, iz + 1, seed);
    let f = h01(ix + 1, iy, iz + 1, seed);
    let g = h01(ix, iy + 1, iz + 1, seed);
    let h = h01(ix + 1, iy + 1, iz + 1, seed);
    let k0 = a + (b - a) * ux;
    let k1 = c + (d - c) * ux;
    let k2 = e + (f - e) * ux;
    let k3 = g + (h - g) * ux;
    let l0 = k0 + (k1 - k0) * uy;
    let l1 = k2 + (k3 - k2) * uy;
    2.0 * (l0 + (l1 - l0) * uz) - 1.0
}

/// fbm, renormalised, lacunarity 2.03, each octave shifted and seeded.
pub fn fbm(x: f32, y: f32, z: f32, freq: f32, octaves: i32, seed: i32) -> f32 {
    let (mut s, mut amp, mut norm, mut f) = (0.0, 0.5, 0.0, freq);
    for o in 0..octaves {
        let of = o as f32;
        s += amp * vnoise(x * f + 0.37 * of, y * f - 0.71 * of, z * f + 0.13 * of, seed + 17 * o);
        norm += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    s / norm
}

/// fbm whose octaves fade out as their wavelength nears the footprint.
pub fn fbm_lod(x: f32, y: f32, z: f32, freq: f32, octaves: i32, seed: i32, foot: f32) -> f32 {
    let (mut s, mut amp, mut norm, mut f) = (0.0, 0.5, 0.0, freq);
    for o in 0..octaves {
        let wl = 1.0 / f;
        let k = ((wl / foot.max(1.0e-6) - 1.5) / 2.0).clamp(0.0, 1.0);
        if k <= 0.0 {
            break;
        }
        let of = o as f32;
        s += k * amp * vnoise(x * f + 0.37 * of, y * f - 0.71 * of, z * f + 0.13 * of, seed + 17 * o);
        norm += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    if norm == 0.0 { 0.0 } else { s / norm }
}

/// Cellular on a unit lattice, one jittered point a cell: (F1, F2, the nearest cell's hash).
pub fn worley(x: f32, y: f32, z: f32, seed: i32) -> (f32, f32, u32) {
    let (ix, iy, iz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let (mut f1, mut f2, mut hb) = (9.0f32, 9.0f32, 0u32);
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (cx, cy, cz) = (ix + dx, iy + dy, iz + dz);
                let hh = hash3(cx, cy, cz, seed);
                let px = cx as f32 + (hh & 1023) as f32 / 1023.0;
                let py = cy as f32 + ((hh >> 10) & 1023) as f32 / 1023.0;
                let pz = cz as f32 + ((hh >> 20) & 1023) as f32 / 1023.0;
                let d = (px - x) * (px - x) + (py - y) * (py - y) + (pz - z) * (pz - z);
                if d < f1 {
                    f2 = f1;
                    f1 = d;
                    hb = hh;
                } else if d < f2 {
                    f2 = d;
                }
            }
        }
    }
    (f1.sqrt(), f2.sqrt(), hb)
}

/// A 2D Voronoi on a jittered unit lattice (ground3.py `vor2c`): the signed distance to the bisector of the two nearest
/// sites (the cell edge), their ids and the two sites.
pub struct Vor2 {
    pub f1: f32,
    pub edge: f32,
    pub id1: u32,
    pub id2: u32,
    pub p1: (f32, f32),
    pub p2: (f32, f32),
}

pub fn vor2(u: f32, v: f32, seed: i32) -> Vor2 {
    let (iu, iv) = (u.floor() as i32, v.floor() as i32);
    let (mut f1, mut f2) = (1.0e9f32, 1.0e9f32);
    let (mut id1, mut id2) = (0u32, 0u32);
    let (mut p1, mut p2) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    for dv in -1..=1 {
        for du in -1..=1 {
            let (cu, cv) = (iu + du, iv + dv);
            let hh = hash3(cu, cv, 0, seed);
            let pu = cu as f32 + 0.1 + 0.8 * ((hh & 1023) as f32 / 1023.0);
            let pv = cv as f32 + 0.1 + 0.8 * (((hh >> 10) & 1023) as f32 / 1023.0);
            let d = (pu - u) * (pu - u) + (pv - v) * (pv - v);
            if d < f1 {
                f2 = f1;
                id2 = id1;
                p2 = p1;
                f1 = d;
                id1 = hh;
                p1 = (pu, pv);
            } else if d < f2 {
                f2 = d;
                id2 = hh;
                p2 = (pu, pv);
            }
        }
    }
    let (mu, mv) = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
    let (nu, nv) = (p2.0 - p1.0, p2.1 - p1.1);
    let nl = (nu * nu + nv * nv).sqrt() + 1.0e-12;
    let edge = ((mu - u) * nu + (mv - v) * nv) / nl;
    Vor2 { f1: f1.sqrt(), edge, id1, id2, p1, p2 }
}

/// The proof's small deterministic generator (numpy's draws are replaced by this; placements are the proof's rules,
/// not its exact draws).
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(0x2545_f491_4f6c_dd1d) | 1)
    }
    pub fn next_u32(&mut self) -> u32 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }
    /// 0..1
    pub fn f(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    pub fn int(&mut self, a: i32, b: i32) -> i32 {
        a + (self.next_u32() % ((b - a).max(1) as u32)) as i32
    }
    pub fn normal(&mut self) -> f32 {
        let u1 = self.f().max(1.0e-7);
        let u2 = self.f();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
    }
}
