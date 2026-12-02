//! The stadium's light, made once per bake (plan hdri-stadium sections 4 and 6): nothing loops over the fittings per
//! texel and nothing samples them at random, so there is no grain.
//!
//! - The floodlights (`Floods`): four corner masts with their headframes (Mezokovesd's layout, the default) or a row
//!   along each roof's front edge (Krakow's). Each fitting a Gaussian beam with a little spill, cut above its aim by its
//!   visor, aimed at a shuffled grid over the pitch; its flux, beam, Kelvin each with a seeded spread, a few missing.
//! - The lamps under the roofs (`Lamp`): open battens hung in the bays, a Lambertian lobe down and a share of their flux
//!   up onto the sheet and the steel round them; a few dead.
//! - Per seat and on grids over each stand, an ambient cube (the irradiance on six faces) of the floods with the roofs'
//!   shadows (each cluster of fittings weighed by the share of its fixed representative fittings that see the point:
//!   many overlapping soft shadows, never grain), the lamps, the lit pitch's bounce (its exact form factor) with a dim
//!   ambient, and the map's own sky and sun (the floor's light, `floor::FloorLighting`) with the roofs' shade.
//! - The pitch's irradiance from the floods on a ground grid the floor reads (`ground`).
//!
//! Units: the scene's (`atmosphere::SUN_IRRADIANCE` is a high sun's 100 klx), lifted as the night is lifted
//! (`night::adaptation`), as the street lamps are: a lux is `lux` of them.

use makepad_draw::*;

use super::floor::FloorLighting;

/// The irradiance on six faces: +x, -x, +y, -y, +z, -z (the stadium's frame).
pub(crate) type Cube = [[f32; 3]; 6];

/// A cube's irradiance on a face of unit normal `n` (the squares of its parts weigh the three faces it looks at).
pub(crate) fn cube_e(c: &Cube, n: [f32; 3]) -> [f32; 3] {
    let fx = if n[0] > 0.0 { &c[0] } else { &c[1] };
    let fy = if n[1] > 0.0 { &c[2] } else { &c[3] };
    let fz = if n[2] > 0.0 { &c[4] } else { &c[5] };
    let (x, y, z) = (n[0] * n[0], n[1] * n[1], n[2] * n[2]);
    [fx[0] * x + fy[0] * y + fz[0] * z, fx[1] * x + fy[1] * y + fz[1] * z, fx[2] * x + fy[2] * y + fz[2] * z]
}

/// The six faces' normals, in the cube's order.
pub(crate) const FACES: [[f32; 3]; 6] = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];

/// Linear sRGB of a white light at `k` Kelvin, luminance 1 (a fit over 3000 to 6500 K).
pub(crate) fn kelvin_rgb(k: f32) -> [f32; 3] {
    let t = ((k - 3000.0) / 3500.0).clamp(0.0, 1.2);
    let (r, g, b) = (1.32 - 0.33 * t, 0.96 + 0.02 * t, 0.45 + 0.55 * t);
    let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [r / l, g / l, b / l]
}

/// One floodlight fitting.
#[derive(Clone, Debug)]
pub(crate) struct Fitting {
    pub pos: [f32; 3],
    pub aim: [f32; 3],
    /// The visor's up: the unit above the aim in the vertical plane through it.
    pub up: [f32; 3],
    /// Peak intensity, cd (the flux over pi sigma^2), 1/sigma^2, the visor's 1/(0.45 sigma)^2.
    pub i0: f32,
    pub inv_s2: f32,
    pub inv_v2: f32,
    pub colour: [f32; 3],
    pub cluster: u16,
}

impl Fitting {
    /// Its intensity (cd) toward the unit `v` from it: a Gaussian core and a little spill, cut above the aim by the
    /// visor. The angles from the cosines by their series (theta^2 = 2x + x^2 / 3 with x = 1 - cos: within a percent
    /// to 50 degrees, where the core is long gone).
    pub fn intensity(&self, v: [f32; 3]) -> f32 {
        let c = v[0] * self.aim[0] + v[1] * self.aim[1] + v[2] * self.aim[2];
        if !(c > 0.0) {
            return 0.0;
        }
        let x = 1.0 - c;
        let th2 = 2.0 * x + x * x * (1.0 / 3.0);
        let mut i = self.i0 * ((-th2 * self.inv_s2).exp() + 0.003 * (-th2 * self.inv_s2 * (1.0 / 12.25)).exp() + 0.00012 * c);
        let up = v[0] * self.up[0] + v[1] * self.up[1] + v[2] * self.up[2];
        if up > 0.0 {
            let a = up + up * up * up * (1.0 / 6.0);
            i *= 0.15 + 0.85 * (-a * a * self.inv_v2).exp();
        }
        i
    }
}

/// A lamp under a roof: an open batten.
#[derive(Clone, Debug)]
pub(crate) struct Lamp {
    pub pos: [f32; 3],
    /// Its face's normal (down, tilted toward the pitch), half its length and width.
    pub n: [f32; 3],
    pub half: [f32; 2],
    pub flux: f32,
    pub up: f32,
    pub colour: [f32; 3],
    pub on: bool,
}

impl Lamp {
    /// Its face's luminance, cd/m^2: the flux it sends down over pi and its face's area (none when dead).
    pub fn luminance(&self) -> f32 {
        if self.on { self.flux * (1.0 - self.up) / (std::f32::consts::PI * 4.0 * self.half[0] * self.half[1]) } else { 0.0 }
    }
}

/// The lights of a stadium and what the map's own sky and sun give, for the cubes.
#[derive(Clone)]
pub(crate) struct LightSet {
    pub fittings: Vec<Fitting>,
    /// Per cluster of fittings: its representative fittings (the shadow rays' ends).
    pub reps: Vec<Vec<usize>>,
    pub lamps: Vec<Lamp>,
    /// Scene units per lux, and the lights' lit share.
    pub lux: f32,
    /// The lit pitch as a Lambertian rectangle (its corners in the stadium frame) and its mean radiance (scene units),
    /// and the dim ambient share round the bowl (the stands opposite, the air).
    pub pitch: [f32; 4],
    pub pitch_radiance: [f32; 3],
    pub ambient: f32,
    /// The map's light (the floor's), the key's direction and the ground's albedo, in the map's frame; the stadium's
    /// axes x and z in the map (across, along).
    pub env: Option<EnvLight>,
    /// The roof over the whole bowl (stadium_vault.rs), when it has one: a look that meets it sees its glazing's mean
    /// light where it saw the sky, the sun is shut out, and the ground's bounce is the share of the open sky's light
    /// its skylights pass on to the pitch (`vault_bounce`).
    pub vault: Option<super::stadium_vault::VaultShape>,
    pub vault_bounce: [f32; 3],
}

#[derive(Clone)]
pub(crate) struct EnvLight {
    pub lit: FloorLighting,
    pub key: Option<[f32; 3]>,
    pub ground: Vec3f,
    pub across: [f32; 2],
    pub along: [f32; 2],
}

impl EnvLight {
    /// A stadium-frame direction in the map's frame.
    pub fn to_map(&self, v: [f32; 3]) -> [f32; 3] {
        [v[0] * self.across[0] + v[2] * self.along[0], v[1], v[0] * self.across[1] + v[2] * self.along[1]]
    }
    /// The key's direction in the stadium frame.
    pub fn key_here(&self) -> Option<[f32; 3]> {
        self.key.map(|k| [k[0] * self.across[0] + k[2] * self.across[1], k[1], k[0] * self.along[0] + k[2] * self.along[1]])
    }
}

/// Cosine-weighted looks over a hemisphere about +z (the sky's openness from a point, by face).
const OPEN_LOOKS: [[f32; 3]; 8] = [
    [0.33, 0.0, 0.94],
    [-0.33, 0.0, 0.94],
    [0.0, 0.33, 0.94],
    [0.0, -0.33, 0.94],
    [0.70, 0.40, 0.59],
    [-0.70, 0.40, 0.59],
    [0.40, -0.70, 0.59],
    [-0.40, -0.70, 0.59],
];

fn basis(n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let a = if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let t = cross(a, n);
    let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
    let t = [t[0] / l, t[1] / l, t[2] / l];
    (t, cross(n, t))
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl LightSet {
    /// The cube at `p`: everything above, the lamps under the roofs only `with_lamps` (a roof's own truss zone takes
    /// its lamps exactly instead). `blocked(a, b)` says whether a roof stands between two points; `lit` is how lit the
    /// stadium's lights are.
    pub fn cube(&self, p: [f32; 3], blocked: &dyn Fn([f32; 3], [f32; 3]) -> bool, lit: f32, with_lamps: bool) -> Cube {
        let mut c: Cube = [[0.0; 3]; 6];
        if lit > 0.0 && !self.fittings.is_empty() {
            // per cluster, its fittings' irradiance on each face, then its visible share
            let ncl = self.reps.len();
            let mut per = vec![[[0.0f32; 3]; 6]; ncl];
            for f in &self.fittings {
                let v = [f.pos[0] - p[0], f.pos[1] - p[1], f.pos[2] - p[2]];
                let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                let d = d2.sqrt();
                let l = [v[0] / d, v[1] / d, v[2] / d];
                let i = f.intensity([-l[0], -l[1], -l[2]]);
                if !(i > 0.0) {
                    continue;
                }
                let e = i / d2;
                let slot = &mut per[f.cluster as usize];
                for (k, face) in FACES.iter().enumerate() {
                    let cs = face[0] * l[0] + face[1] * l[1] + face[2] * l[2];
                    if cs > 0.0 {
                        for ch in 0..3 {
                            slot[k][ch] += e * cs * f.colour[ch];
                        }
                    }
                }
            }
            for (cl, faces) in per.iter().enumerate() {
                if faces.iter().all(|f| f[1] <= 0.0) {
                    continue;
                }
                let reps = &self.reps[cl];
                let seen = reps.iter().filter(|&&r| !blocked(p, self.fittings[r].pos)).count();
                let vis = seen as f32 / reps.len().max(1) as f32;
                if vis > 0.0 {
                    for k in 0..6 {
                        for ch in 0..3 {
                            c[k][ch] += faces[k][ch] * vis * self.lux * lit;
                        }
                    }
                }
            }
        }
        // the lamps under the roofs (unshadowed: they hang over what they light)
        if lit > 0.0 && with_lamps {
            for lamp in self.lamps.iter().filter(|l| l.on) {
                let v = [lamp.pos[0] - p[0], lamp.pos[1] - p[1], lamp.pos[2] - p[2]];
                let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + 0.05;
                let d = d2.sqrt();
                let l = [v[0] / d, v[1] / d, v[2] / d];
                let ce = -(l[0] * lamp.n[0] + l[1] * lamp.n[1] + l[2] * lamp.n[2]);
                let e = if ce > 0.0 { lamp.flux * (1.0 - lamp.up) * ce } else { lamp.flux * lamp.up * -ce } / std::f32::consts::PI / d2;
                for (k, face) in FACES.iter().enumerate() {
                    let cs = face[0] * l[0] + face[1] * l[1] + face[2] * l[2];
                    if cs > 0.0 {
                        for ch in 0..3 {
                            c[k][ch] += e * cs * lamp.colour[ch] * self.lux * lit;
                        }
                    }
                }
            }
        }
        // the lit pitch's bounce (its exact form factor) and the dim ambient round the bowl
        for (k, face) in FACES.iter().enumerate() {
            let ff = rect_ff(p, *face, self.pitch);
            let pi = std::f32::consts::PI;
            for ch in 0..3 {
                c[k][ch] += pi * self.pitch_radiance[ch] * (0.8 * ff + self.ambient * (1.0 - ff));
            }
        }
        // the map's own sky and sun, shaded by the roofs
        if let Some(env) = &self.env {
            let key = env.key_here();
            let sun_seen = key.filter(|k| k[1] > 0.0).is_some_and(|k| !blocked(p, [p[0] + k[0] * 400.0, p[1] + k[1] * 400.0, p[2] + k[2] * 400.0]));
            // (under a roof over the bowl its milky glass spreads the sun's light: no sun falls in)
            let sun_seen = sun_seen && self.vault.is_none();
            for (k, face) in FACES.iter().enumerate() {
                let n = env.to_map(*face);
                // the sky's openness over this face: eight looks over its hemisphere, those that reach past the roofs
                let (t, b) = basis(*face);
                let mut open = 0.0;
                let mut looks = 0.0;
                let mut vaulted = 0.0;
                for q in OPEN_LOOKS {
                    let v = [t[0] * q[0] + b[0] * q[1] + face[0] * q[2], t[1] * q[0] + b[1] * q[1] + face[1] * q[2], t[2] * q[0] + b[2] * q[1] + face[2] * q[2]];
                    if v[1] <= 0.0 {
                        continue;
                    }
                    looks += 1.0;
                    if !blocked(p, [p[0] + v[0] * 200.0, p[1] + v[1] * 200.0, p[2] + v[2] * 200.0]) {
                        match self.vault.as_ref().and_then(|vs| vs.meets(p, v)) {
                            Some(share) => vaulted += share,
                            None => open += 1.0,
                        }
                    }
                }
                let open = if looks > 0.0 { open / looks } else { 1.0 };
                let cs = key.map_or(0.0, |kd| (face[0] * kd[0] + face[1] * kd[1] + face[2] * kd[2]).max(0.0)) * if sun_seen { 1.0 } else { 0.0 };
                let sky = env.lit.day(n, 0.0) + env.lit.night(n, 0.0);
                let all = env.lit.day(n, cs) + env.lit.night(n, cs);
                let (bd, bn) = env.lit.bounce(n, env.ground);
                let e = sky * open + (all - sky) + bd + bn;
                let e = match &self.vault {
                    // (no sun or moon falls in: their light comes through the glazing, spread)
                    Some(vs) => {
                        let vaulted = if looks > 0.0 { vaulted / looks } else { 0.0 };
                        let kb = self.vault_bounce;
                        sky * open + vec3f(vs.e[0], vs.e[1], vs.e[2]) * vaulted + (bd + bn) * vec3f(kb[0], kb[1], kb[2])
                    }
                    None => e,
                };
                c[k][0] += e.x.max(0.0);
                c[k][1] += e.y.max(0.0);
                c[k][2] += e.z.max(0.0);
            }
        }
        c
    }

    /// The floods' irradiance on level ground at (x, z) (scene units, unshadowed: the bowl's roofs stand outside the
    /// pitch and the masts' beams reach it from above them).
    pub fn ground(&self, x: f32, z: f32, lit: f32) -> [f32; 3] {
        let mut e = [0.0f32; 3];
        for f in &self.fittings {
            let v = [f.pos[0] - x, f.pos[1], f.pos[2] - z];
            let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            let d = d2.sqrt();
            let l = [v[0] / d, v[1] / d, v[2] / d];
            if !(l[1] > 0.0) {
                continue;
            }
            let i = f.intensity([-l[0], -l[1], -l[2]]) * l[1] / d2;
            for ch in 0..3 {
                e[ch] += i * f.colour[ch];
            }
        }
        [e[0] * self.lux * lit, e[1] * self.lux * lit, e[2] * self.lux * lit]
    }
}

/// The exact form factor from a point with normal `n` to the level rectangle [x0, x1] x [z0, z1] at y = 0, clipped to
/// the point's hemisphere (Lambert's polygon formula).
pub(crate) fn rect_ff(p: [f32; 3], n: [f32; 3], r: [f32; 4]) -> f32 {
    let [x0, z0, x1, z1] = r;
    let sx = [x0, x1, x1, x0];
    let sz = [z0, z0, z1, z1];
    let mut v = [[0.0f32; 3]; 8];
    let mut m = 0;
    for i in 0..4 {
        let a = [sx[i] - p[0], -p[1], sz[i] - p[2]];
        let j = (i + 1) % 4;
        let b = [sx[j] - p[0], -p[1], sz[j] - p[2]];
        let da = a[0] * n[0] + a[1] * n[1] + a[2] * n[2];
        let db = b[0] * n[0] + b[1] * n[1] + b[2] * n[2];
        if da > 1.0e-6 {
            v[m] = a;
            m += 1;
        }
        if (da > 1.0e-6) != (db > 1.0e-6) {
            let t = da / (da - db);
            v[m] = [a[0] + (b[0] - a[0]) * t + n[0] * 1.0e-5, a[1] + (b[1] - a[1]) * t + n[1] * 1.0e-5, a[2] + (b[2] - a[2]) * t + n[2] * 1.0e-5];
            m += 1;
        }
    }
    if m < 3 {
        return 0.0;
    }
    let mut s = 0.0f32;
    for i in 0..m {
        let (a, b) = (v[i], v[(i + 1) % m]);
        let la = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let lb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
        let cg = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb);
        let gam = cg.clamp(-1.0, 1.0).acos();
        let c = cross(a, b);
        let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt() + 1.0e-30;
        s += gam * (c[0] * n[0] + c[1] * n[1] + c[2] * n[2]) / cl;
    }
    s.abs() / (2.0 * std::f32::consts::PI)
}

/// A grid of cubes over a box of a stand's frame (u along it, w out from the pitch, y up), read trilinearly.
#[derive(Clone, Debug, Default)]
pub(crate) struct CubeGrid {
    pub origin: [f32; 3],
    pub step: [f32; 3],
    pub n: [usize; 3],
    pub cubes: Vec<Cube>,
}

impl CubeGrid {
    /// The cube at (u, w, y), trilinear between its eight nodes.
    pub fn at(&self, q: [f32; 3]) -> Cube {
        let mut i = [0usize; 3];
        let mut f = [0.0f32; 3];
        for k in 0..3 {
            // (an axis of one node: that node)
            if self.n[k] < 2 {
                continue;
            }
            let g = ((q[k] - self.origin[k]) / self.step[k]).clamp(0.0, (self.n[k] - 1) as f32 - 1.0e-3);
            let g = if g.is_nan() { 0.0 } else { g };
            i[k] = (g as usize).min(self.n[k] - 2);
            f[k] = g - i[k] as f32;
        }
        let mut out: Cube = [[0.0; 3]; 6];
        for corner in 0..8 {
            let (a, b, c) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
            let w = (if a == 1 { f[0] } else { 1.0 - f[0] }) * (if b == 1 { f[1] } else { 1.0 - f[1] }) * (if c == 1 { f[2] } else { 1.0 - f[2] });
            if w <= 0.0 {
                continue;
            }
            let idx = ((i[0] + a) * self.n[1] + (i[1] + b)) * self.n[2] + (i[2] + c);
            let cube = &self.cubes[idx];
            for k in 0..6 {
                for ch in 0..3 {
                    out[k][ch] += cube[k][ch] * w;
                }
            }
        }
        out
    }
}
