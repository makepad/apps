//! The stadium's optional roof over the whole bowl (his words, 2026-11-25: "i still miss the optionol roof on the
//! stadium, the hangar roof en structure can be used there but with mroe winows"; StadiumParams::roof "arched"): the
//! hangar's arched roof over the pitch and the stands. One cross-section swept along the pitch's length as the hangar
//! is (arch.rs `ArchSection`: straight side walls under a circular arc, through stadium_roof.rs `Section`, which sets
//! it on the springings' chord as the stands' roofs do), its ribs the hangar's lattice trusses (arch.rs `Truss`,
//! through stadium_roof.rs `lattice`; each member seen as arch.rs `member_cover` sees it) in planes across the pitch
//! every bay, its purlins painted on the sheet's underside (room.rs `purlin_cover`), the sheet the hangar's corrugated
//! cladding (`corrugated`, its profile summed by room_material.rs `profile_sum`), and its skylights the hangar's
//! milky panels (room.rs `Skylights`, `skylit`, `with_skylight_light`): each panel glows with the outside light on it
//! spread by the glass, a little uneven from panel to panel, dirtier toward its lower edge, darker at its lapped edge.
//! The hangar has two rows of panels in every other bay; this roof has `ROWS` rows in every bay, about a third of the
//! vault glazed. The gables over the end stands are glazed in the same milky sheet between mullions and transoms, and
//! a clad wall stands under each springing behind the side stands.
//!
//! By day the vault's skylights and gables light the bowl (no sun patch: the milky glass spreads the sun's light, as
//! the hangar's does): the stands' light cubes see the vault's mean glow where they saw the sky (`VaultShape`), and the
//! pitch takes the share of the open sky's light that the vault passes (`Stadium::daylight_under`, made once per bake
//! on a 2 m grid). At night the floodlights hang under it on a catwalk along each side, hung from the ribs
//! (`hung_heads`; corner masts would stand through the roof).
//!
//! Everything is drawn the hangar's way: the nearest member of a rib as wide as the ray sees it, covering its share of
//! the texel's footprint; the panels and bars box-filtered over it; nothing is a mesh.

use super::noise::{hash01, value3};
use super::stadium_light::{cube_e, Cube, CubeGrid};
use super::arch::{member_cover, stripe};
use super::stadium_roof::{corrugated, lattice, Section};
use super::stadium_seats::Layers;

/// The vault's half span (its side walls at x = +-`HALF_X`, just behind the side stands' roofs, whose backs are at
/// 54.6 m), its springings' height (over those roofs' backs at 8-9 m), its rise over them and its half length (the
/// gables just behind the end stands' roofs' backs at 73.6 m); the gables' foot (on the end roofs' backs, 8.4 m).
pub(crate) const HALF_X: f32 = 56.0;
pub(crate) const SPRING_Y: f32 = 9.8;
const RISE: f32 = 24.0;
pub(crate) const HALF_Z: f32 = 73.9;
const GABLE_FOOT: f32 = 8.3;
/// The bays along the pitch (an odd number, so the centre spot sits mid-bay and not in a rib's plane, as a stand's
/// roof's: review R7), and the ribs: their top chord's inset under the sheet, their depth (a span of 112 m: about a
/// 37th of it), their chords' and web's half widths and how thick they are across their plane.
const BAYS: usize = 13;
const RIB_TOP: f32 = 0.35;
const RIB_DEPTH: f32 = 3.0;
const RIB_CHORD: f32 = 0.16;
const RIB_WEB: f32 = 0.07;
const RIB_SLAB: f32 = 0.42;
/// The purlins painted on the sheet (room.rs `purlin_cover`): their spacing round the vault and half width, and the
/// shadow each throws beside it (its width and how dark).
const PURLIN_M: f32 = 2.6;
const PURLIN_HALF: f32 = 0.06;
const PURLIN_SHADOW: (f32, f32) = (0.12, 0.3);
/// The skylights: rows round the vault (the hangar has two, in every other bay), each panel `PANEL_ROUND` round and
/// as long as its bay less `PANEL_CLEAR` at each end; the rows spread evenly over the middle `ROW_SPREAD` of the arc.
const ROWS: usize = 12;
const PANEL_ROUND: f32 = 3.6;
const PANEL_CLEAR: f32 = 0.8;
const ROW_SPREAD: f32 = 0.78;
/// The milky sheet: what passes of the outside light, its tint, what it sends back of the light inside (room.rs
/// SKYLIGHT_REFLECT is a weathered sheet's 0.05; a newer one's, as a stadium's is kept, twice that: at night under the
/// floods the panels read as dark grey panes, not holes in the sheet), its lapped edge's width (SKYLIGHT_EDGE).
const GLASS: f32 = 0.5;
const TINT: [f32; 3] = [1.0, 0.98, 0.92];
const REFLECT: f32 = 0.1;
const EDGE: f32 = 0.05;
/// The gables' mullions and transoms: their spacing across and up, and half width.
const MULLION: [f32; 2] = [2.4, 3.0];
const MULLION_HALF: f32 = 0.06;
/// The painted steel of the ribs, the catwalks and the bars (a light grey, as big arched roofs' steel is), the sheet's
/// underside (a grey steel deck: a closed stadium's roof reads dark grey over its lit pitch at night, Marvel Stadium's
/// photograph) and the walls' cladding.
const STEEL: [f32; 3] = [0.46, 0.46, 0.45];
const SHEET: [f32; 3] = [0.38, 0.39, 0.38];
const WALL: [f32; 3] = [0.30, 0.31, 0.31];
/// What a wall seen from inside the vault gives the light, as a share of the glazed vault's mean (`VaultShape::meets`).
const WALL_SHARE: f32 = 0.25;
/// The floodlights' catwalks along both sides (`hung_heads`): their middle over the pitch (x), how far under the ribs'
/// bottom chord they hang, their reach along the pitch either way, and the heads' spacing along them.
const CATWALK_X: f32 = 28.0;
const CATWALK_UNDER: f32 = 1.2;
const CATWALK_Z: f32 = 56.0;
const HEAD_STEP: f32 = 1.5;

/// The vault's shape and mean light, for the bowl's light (`LightSet::cube`, `Stadium::daylight_under`): its arc (in
/// the stadium's (x, y)), its half length, and what a look meeting its glazed underside or gables takes (pi times
/// their mean radiance: the irradiance a face would take from it over its whole hemisphere).
#[derive(Clone, Debug)]
pub(crate) struct VaultShape {
    pub sec: Section,
    pub e: [f32; 3],
}

impl VaultShape {
    /// The arc's height over x (between the walls).
    pub fn top(&self, x: f32) -> f32 {
        let r = self.sec.arch.radius;
        SPRING_Y + RISE - r + (r * r - x * x).max(0.0).sqrt()
    }

    /// What a look from `p` (under the vault) along `v` meets of it: its glazed roof or gables (1), a wall (`WALL_SHARE`),
    /// or nothing (None: it leaves under the springings past the walls' ends, or through the open corners under the
    /// gables, to the sky).
    pub fn meets(&self, p: [f32; 3], v: [f32; 3]) -> Option<f32> {
        if v[1] > 0.0 {
            if let Some((t, _)) = self.sec.hit(p[0], p[1], v[0], v[1], 1.0e-4, 1.0e5) {
                if (p[2] + v[2] * t).abs() <= HALF_Z {
                    return Some(1.0);
                }
            }
        }
        if v[2].abs() > 1.0e-6 {
            let t = (HALF_Z * v[2].signum() - p[2]) / v[2];
            if t > 0.0 {
                let (x, y) = (p[0] + v[0] * t, p[1] + v[1] * t);
                if x.abs() < HALF_X && y >= GABLE_FOOT && y <= self.top(x) {
                    return Some(1.0);
                }
            }
        }
        if v[0].abs() > 1.0e-6 {
            let t = (HALF_X * v[0].signum() - p[0]) / v[0];
            if t > 0.0 {
                let (y, z) = (p[1] + v[1] * t, p[2] + v[2] * t);
                if y >= 0.0 && y <= SPRING_Y && z.abs() < HALF_Z {
                    return Some(WALL_SHARE);
                }
            }
        }
        None
    }
}

/// What a ray meets of the vault: the sheet's underside (with its skylights), a gable, a side wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Sheet,
    Gable,
    Wall,
}

/// The vault, made once per bake.
#[derive(Clone, Debug)]
pub(crate) struct Vault {
    pub shape: VaultShape,
    /// The ribs: the first one's z and the bay.
    rib0: f32,
    bay: f32,
    /// The web's panel round the arc.
    pitch: f32,
    /// The skylight rows' middles round the arc (s), and each row's panels' radiance into the bowl (the outside light
    /// on it through the milky sheet); the gables' (south, at -z, and north).
    rows: Vec<f32>,
    glow: Vec<[f32; 3]>,
    gable_glow: [[f32; 3]; 2],
    /// The light on the steel and the sheet: cubes over (z, s), the truss zone's middle.
    pub nodes: CubeGrid,
    /// The catwalks' height (their underside), when the floodlights hang from the vault.
    catwalk: Option<f32>,
    seed: u32,
}

impl Vault {
    /// The vault over the bowl; `outside(n)` is the outside light (irradiance) on a face of normal `n` (stadium frame)
    /// facing the sky; `hung` whether the floodlights hang from it.
    pub fn new(seed: u32, outside: &dyn Fn([f32; 3]) -> [f32; 3], hung: bool) -> Vault {
        let sec = Section::new(-HALF_X, SPRING_Y, HALF_X, SPRING_Y, RISE);
        let length = sec.length();
        let bay = 2.0 * HALF_Z / BAYS as f32;
        let rows: Vec<f32> = (0..ROWS).map(|r| length * (0.5 + ROW_SPREAD * ((r as f32 + 0.5) / ROWS as f32 - 0.5))).collect();
        let glass = |e: [f32; 3]| [0, 1, 2].map(|ch| e[ch].max(0.0) * GLASS * TINT[ch] / std::f32::consts::PI);
        let glow: Vec<[f32; 3]> = rows
            .iter()
            .map(|&s| {
                let (nx, ny) = sec.normal_in(s);
                glass(outside([-nx, -ny, 0.0]))
            })
            .collect();
        let gable_glow = [glass(outside([0.0, 0.0, -1.0])), glass(outside([0.0, 0.0, 1.0]))];
        // the vault's mean light: its panels' share of the sheet at their mean glow (the sheet between them and the
        // purlins send back next to nothing of the light inside)
        let fill = ROWS as f32 * PANEL_ROUND * (bay - 2.0 * PANEL_CLEAR) / (length * bay);
        let mean = [0, 1, 2].map(|ch| glow.iter().map(|g| g[ch]).sum::<f32>() / ROWS as f32);
        let e = mean.map(|g| std::f32::consts::PI * g * fill);
        let ns = ((length / 4.0).ceil() as usize + 1).max(2);
        let nz = BAYS * 2 + 1;
        let nodes = CubeGrid { origin: [-HALF_Z, 0.0, 0.0], step: [bay / 2.0, length / (ns - 1) as f32, 1.0], n: [nz, ns, 1], cubes: Vec::new() };
        let shape = VaultShape { sec, e };
        let catwalk = hung.then(|| shape.top(CATWALK_X + 0.5) - RIB_TOP - RIB_DEPTH - CATWALK_UNDER);
        Vault { shape, rib0: -HALF_Z, bay, pitch: RIB_DEPTH, rows, glow, gable_glow, nodes, catwalk, seed }
    }

    /// Where the nodes of the light (`nodes`) stand: at (z, s), in the truss zone's middle.
    pub fn node_at(&self, iz: usize, is: usize) -> [f32; 3] {
        let g = &self.nodes;
        let (x, y) = self.shape.sec.point(is as f32 * g.step[1], RIB_TOP + 0.5 * RIB_DEPTH);
        [x, y, g.origin[0] + iz as f32 * g.step[0]]
    }

    /// The floodlights' heads on the catwalks (`hung_heads`): each its place (stadium frame), the side stand whose
    /// frame its row is drawn in (0: the main stand at +x, 1: the opposite one) and its place along that stand.
    pub fn hung_heads(&self, seed: u32) -> Vec<([f32; 3], usize, f32)> {
        let Some(y) = self.catwalk else { return Vec::new() };
        let n = (2.0 * CATWALK_Z / HEAD_STEP).floor() as usize;
        let mut heads = Vec::new();
        for (si, side) in [(0usize, 1.0f32), (1, -1.0)] {
            for k in 0..n {
                let z = -CATWALK_Z + (k as f32 + 0.5) * 2.0 * CATWALK_Z / n as f32 + (hash01(k as i32, si as i32, 41, seed) - 0.5) * 0.06;
                // (the stand's u along it: the main stand's runs to -z, the opposite one's to +z)
                let u = -side * z;
                heads.push(([side * CATWALK_X, y - 0.45, z], si, u));
            }
        }
        heads
    }

    /// The nearest face of the vault along the ray (stadium frame) before `tmax`: its distance, what it is, its normal
    /// toward the eye and where on it (the sheet's s round the arc, a gable's x, a wall's side).
    pub fn hit(&self, o: [f32; 3], d: [f32; 3], tmax: f32) -> Option<(f32, Part, [f32; 3], f32)> {
        let mut best: Option<(f32, Part, [f32; 3], f32)> = None;
        let mut take = |t: f32, part: Part, n: [f32; 3], aux: f32| {
            if t > 1.0e-3 && t < tmax && best.is_none_or(|b| t < b.0) {
                best = Some((t, part, n, aux));
            }
        };
        let sec = &self.shape.sec;
        if let Some((t, s)) = sec.hit(o[0], o[1], d[0], d[1], 1.0e-3, tmax) {
            if (o[2] + d[2] * t).abs() <= HALF_Z {
                let (nx, ny) = sec.normal_in(s);
                take(t, Part::Sheet, [nx, ny, 0.0], s);
            }
        }
        if d[2].abs() > 1.0e-6 {
            let t = (HALF_Z * d[2].signum() - o[2]) / d[2];
            let (x, y) = (o[0] + d[0] * t, o[1] + d[1] * t);
            if x.abs() < HALF_X && y >= GABLE_FOOT && y <= self.shape.top(x) {
                take(t, Part::Gable, [0.0, 0.0, -d[2].signum()], x);
            }
        }
        if d[0].abs() > 1.0e-6 {
            let t = (HALF_X * d[0].signum() - o[0]) / d[0];
            let (y, z) = (o[1] + d[1] * t, o[2] + d[2] * t);
            if y >= 0.0 && y <= SPRING_Y && z.abs() < HALF_Z {
                take(t, Part::Wall, [-d[0].signum(), 0.0, 0.0], d[0].signum());
            }
        }
        best
    }

    /// The light at (z, s) on a face of normal `n`.
    fn light(&self, z: f32, s: f32, n: [f32; 3]) -> [f32; 3] {
        let c: Cube = self.nodes.at([z, s, 0.0]);
        cube_e(&c, n)
    }

    /// The radiance of the vault's face at `p` (stadium frame), met as `part` with normal `n` and `aux`
    /// (`Vault::hit`), for a footprint `foot` metres wide there.
    pub fn shade(&self, part: Part, p: [f32; 3], n: [f32; 3], aux: f32, foot: f32) -> [f32; 3] {
        let pi = std::f32::consts::PI;
        let length = self.shape.sec.length();
        match part {
            Part::Sheet => {
                let (z, s) = (p[2], aux);
                let e = self.light(z, s, n);
                // the cladding's underside, its purlins painted on it with their shadows (room.rs `purlin_cover`)
                let (k, replaced) = corrugated(z, s, foot, self.seed);
                let mut mm = k * (1.0 + 0.08 * (2.0 * value3(z * 0.3, s * 0.05, 0.0, self.seed + 61) - 1.0));
                if replaced {
                    mm *= 0.97;
                }
                let off = s - (s / PURLIN_M).round() * PURLIN_M;
                let cover = stripe(off, PURLIN_HALF, foot);
                let side = if s < 0.5 * length { -off } else { off };
                let shadow = stripe(side - PURLIN_HALF - 0.5 * PURLIN_SHADOW.0, 0.5 * PURLIN_SHADOW.0, foot);
                let alb = [0, 1, 2].map(|ch| {
                    let v = SHEET[ch] * mm * (1.0 - PURLIN_SHADOW.1 * shadow);
                    v + (STEEL[ch] - v) * cover
                });
                let mut c = [0, 1, 2].map(|ch| alb[ch] * e[ch] / pi);
                // the skylight panels over it (room.rs `skylit`): this bay's panel in the nearest row
                let j = ((z - self.rib0) / self.bay).floor();
                if j >= 0.0 && (j as usize) < BAYS {
                    let dz = z - (self.rib0 + (j + 0.5) * self.bay);
                    let r = self.rows.partition_point(|&rs| rs < s);
                    let r = match (r.checked_sub(1), (r < self.rows.len()).then_some(r)) {
                        (Some(a), Some(b)) => if (s - self.rows[a]).abs() < (self.rows[b] - s).abs() { a } else { b },
                        (Some(a), None) => a,
                        (None, Some(b)) => b,
                        (None, None) => return c,
                    };
                    let ds = s - self.rows[r];
                    let (hz, hs) = (0.5 * self.bay - PANEL_CLEAR, 0.5 * PANEL_ROUND);
                    let pc = stripe(dz, hz, foot) * stripe(ds, hs, foot) * (1.0 - cover);
                    if pc > 0.0 {
                        let h = super::noise::hash3_u32(j as i32, r as i32, 97, 0x5c7a_11e5 ^ self.seed);
                        let h01 = |k: u32| ((h.rotate_left(k * 7) >> 8) & 0xffff) as f32 / 65535.0;
                        let rim = (hz - dz.abs()).min(hs - ds.abs());
                        // (its lower edge: toward the nearer springing)
                        let down = 0.5 + 0.5 * (ds / hs) * if s < 0.5 * length { -1.0 } else { 1.0 };
                        // (a film that gathers toward the lower edge, broken up a little: soft, never patches)
                        let n = 0.65 * (2.0 * value3(z * 0.35, s * 0.5, 0.0, h) - 1.0) + 0.35 * (2.0 * value3(z * 1.3, s * 1.7, 0.5, h) - 1.0);
                        let dirt = super::stadium::smooth(-0.3, 0.9, 0.45 * n + 0.6 * down - 0.2);
                        let shade = (0.9 + 0.2 * h01(1)) * (1.0 - 0.22 * dirt) * (1.0 - 0.35 * stripe(rim - 0.5 * EDGE, 0.5 * EDGE, foot));
                        let g = self.glow[r];
                        for ch in 0..3 {
                            let panel = (g[ch] + REFLECT * e[ch] / pi) * shade;
                            c[ch] += (panel - c[ch]) * pc;
                        }
                    }
                }
                c
            }
            Part::Gable => {
                let (x, y) = (aux, p[1]);
                let side = if p[2] < 0.0 { 0 } else { 1 };
                let s = self.shape.sec.s_at(x, y.max(SPRING_Y)).clamp(0.0, length);
                let e = self.light(p[2] - p[2].signum() * 0.5 * self.bay, s, n);
                let mx = x - (x / MULLION[0]).round() * MULLION[0];
                let my = (y - GABLE_FOOT) - ((y - GABLE_FOOT) / MULLION[1]).round() * MULLION[1];
                let bar = 1.0 - (1.0 - stripe(mx, MULLION_HALF, foot)) * (1.0 - stripe(my, MULLION_HALF, foot));
                // (the arc's edge and the foot: a frame 0.3 m wide)
                let frame = stripe(self.shape.top(x) - y, 0.3, foot).max(stripe(y - GABLE_FOOT, 0.3, foot));
                let bar = bar.max(frame);
                let ix = (x / MULLION[0]).round() as i32;
                let iy = ((y - GABLE_FOOT) / MULLION[1]).round() as i32;
                let tone = 0.86 + 0.22 * hash01(ix, iy, side, self.seed + 5) - 0.12 * super::stadium::smooth(0.0, 6.0, GABLE_FOOT + 6.0 - y);
                let g = self.gable_glow[side as usize];
                [0, 1, 2].map(|ch| {
                    let pane = (g[ch] + REFLECT * e[ch] / pi) * tone;
                    let steel = STEEL[ch] * e[ch] / pi;
                    pane + (steel - pane) * bar
                })
            }
            Part::Wall => {
                let s = if aux > 0.0 { length } else { 0.0 };
                let e = self.light(p[2], s, n);
                let (k, _) = corrugated(p[2], p[1], foot, self.seed + 3);
                let dirt = 1.0 - 0.25 * super::stadium::smooth(2.5, 0.0, p[1]);
                [0, 1, 2].map(|ch| WALL[ch] * k * dirt * e[ch] / pi)
            }
        }
    }

    /// The vault's ribs, the catwalks and their hangers along the ray (stadium frame) before `tmax`, into `layers`.
    pub fn layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        // (nothing of it lies under the springings' height but the walls, met as faces)
        if d[1] <= 0.0 && o[1] < SPRING_Y {
            return;
        }
        let sec = &self.shape.sec;
        let length = sec.length();
        let steel = |z: f32, s: f32, n: [f32; 3]| -> [f32; 3] {
            let e = self.light(z, s, n);
            [0, 1, 2].map(|ch| STEEL[ch] * e[ch] / pi)
        };
        // the ribs: planes z = rib0 + k bay, the hangar's lattice truss round the arc
        if d[2].abs() > 1.0e-4 {
            let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let dn = d[2].abs();
            let pn = [0.0, 0.0, -d[2].signum()];
            // (where the ray is within the truss zone's height: over the springing)
            let t_lo = if d[1] > 0.0 { ((SPRING_Y - 0.5 - o[1]) / d[1]).max(0.0) } else { 0.0 };
            let t_hi = tmax.min(if d[1] < 0.0 { (SPRING_Y - 0.5 - o[1]) / d[1] } else { f32::INFINITY });
            if t_hi > t_lo {
                let (za, zb) = (o[2] + d[2] * t_lo, o[2] + d[2] * t_hi.min(1.0e4));
                let ka = (((za.min(zb) - self.rib0) / self.bay).ceil() as i64).max(0);
                let kb = (((za.max(zb) - self.rib0) / self.bay).floor() as i64).min(BAYS as i64);
                for k in ka..=kb {
                    let zk = self.rib0 + k as f32 * self.bay;
                    let t = (zk - o[2]) / d[2];
                    if !(t > t_lo && t < t_hi) {
                        continue;
                    }
                    let (x, y) = (o[0] + d[0] * t, o[1] + d[1] * t);
                    let (xc, yc) = sec.local(x, y);
                    if xc < -sec.arch.half - 0.3 || xc > sec.arch.half + 0.3 {
                        continue;
                    }
                    let (ox, oy) = (xc, yc - sec.arch.centre);
                    let rho = (ox * ox + oy * oy).sqrt().max(1.0e-6);
                    let depth = sec.arch.radius - rho;
                    if depth < -0.5 || depth > RIB_TOP + RIB_DEPTH + 0.5 + foot * t / dn {
                        continue;
                    }
                    let s = sec.s_at(xc, yc);
                    let grow = sec.dir(-ox / rho, -oy / rho);
                    let run = sec.dir(oy / rho, -ox / rho);
                    let (gap, n2, half) = lattice(depth, grow, s, run, RIB_TOP, RIB_DEPTH, RIB_CHORD, RIB_WEB, self.pitch);
                    let kx = d[0] * n2.0 + d[1] * n2.1;
                    let (cover, across) = member_cover(gap, half, RIB_SLAB, kx, dn, flat, foot * t);
                    if cover > 0.002 {
                        let n = if across {
                            pn
                        } else {
                            let sg = if kx > 0.0 { -1.0 } else { 1.0 };
                            [n2.0 * sg, n2.1 * sg, 0.0]
                        };
                        layers.push(t, steel(zk, s.clamp(0.0, length), n), cover);
                    }
                }
            }
        }
        // the catwalks along both sides, a box girder 0.8 m deep with the heads under it, hung from every rib
        if let Some(yc) = self.catwalk {
            for side in [-1.0f32, 1.0] {
                let xw = side * CATWALK_X;
                if d[0].abs() < 1.0e-5 {
                    continue;
                }
                let t = (xw - o[0]) / d[0];
                if !(t > 1.0e-3 && t < tmax) {
                    continue;
                }
                let (y, z) = (o[1] + d[1] * t, o[2] + d[2] * t);
                let fp = foot * t / d[0].abs().max(0.2);
                let n = [-d[0].signum(), 0.0, 0.0];
                let s = sec.s_at(sec.local(xw, yc).0, sec.local(xw, yc).1);
                let girder = stripe(y - (yc + 0.4), 0.4, fp) * stripe(z, CATWALK_Z + 0.5, fp);
                if girder > 0.002 {
                    // (its rail's top edge a little lighter, its underside's edge darker)
                    let lift = 1.0 + 0.25 * stripe(y - (yc + 0.76), 0.04, fp) - 0.4 * stripe(y - (yc + 0.03), 0.03, fp);
                    layers.push(t, steel(z, s, n).map(|v| v * lift), girder);
                }
                let top = self.shape.top(xw) - RIB_TOP - RIB_DEPTH;
                if y > yc + 0.8 && y < top + 0.2 && z.abs() < CATWALK_Z + 0.5 {
                    let k = ((z - self.rib0) / self.bay).round();
                    let zk = self.rib0 + k * self.bay;
                    let rod = stripe(z - zk, 0.03, fp);
                    if rod > 0.002 {
                        layers.push(t, steel(zk, s, n), rod);
                    }
                }
            }
        }
    }
}
