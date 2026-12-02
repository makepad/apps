//! The lights standing on 3D stands on a room's floor (light_model.rs `FloorSolid`; the owner, 2026-11-26, to "Finish
//! the stands with shadows, floor reflection and slimmer clamps?": "Yes, finish them"): their shadows on the floor and
//! their stands in its mirror.
//!
//! Shadows. The stands (and their heads) get shades, baked once per map (`Standing::new`): a square of the floor round
//! a stand's shadows, each texel the irradiance the solids keep off that point of the floor. From every light: the
//! light's pieces (`RoomLight`, its face cut up) are sampled over their discs (SHADE_SAMPLES points, SHADE_FIRST
//! first: where those all agree that is the answer), and the share the solids block takes that share of the light's
//! own form factor there off (`lit_by`): a soft shadow, as wide as the light is over its distance. From the room's
//! bounce (its even `ambient`): near a stand's feet, the share of the floor's cosine lobe the solids hide
//! (CONTACT_RAYS), the contact shadow. A floor texel of the room reads the first shade that holds it, one bilinear
//! lookup, and takes that off its irradiance (`Room::surface_irradiance`); a shade leaves out what an earlier one
//! holds (which saw every solid already), so overlapping shadows are never taken off twice.
//!
//! Mirror. The floor mirrors the stands as it mirrors the room: a flat floor's mirrored ray from a floor point is the
//! ray from the camera's image under the floor (`eye`) through that point, so the stands are drawn once as that eye
//! sees them into an equirect (premultiplied radiance and cover), summed for blurring, and read along the mirrored ray
//! over the floor's lobe (`mirror_lobe`, as the lights' layers are); where the lobe is narrower than that table's
//! texel the stand is cast directly. What the stand covers hides the room mirrored behind it.
use makepad_draw::*;
use makepad_render_material::ibl::{dir_to_equirect_uv, equirect_uv_to_dir, EnvMap};

use super::{lit_by, mirror_lobe, smooth, RoomLight};
use crate::image_light::SummedArea;
use crate::light_model::FloorSolid;

/// The most texels along a shade's longer side, and the finest texel, metres: a shade over a whole studio's floor is
/// a texel about 2 cm across, one round a stand's feet 8 mm.
const SHADE_TEXELS: f32 = 512.0;
const SHADE_STEP_M: f32 = 0.008;
/// Points a light is sampled at over its pieces' discs for a floor point's shadow, and how many first; SETS sets of
/// them (and of the contact rays), each texel of a shade taking one by a hash of its place, so a thin tube's shadow
/// from a broad light is never SHADE_SAMPLES hard copies of it: the lights' shade is blurred over BLUR texels each
/// side (a tent), which takes in every set, the contact shade over one.
const SHADE_SAMPLES: usize = 16;
const SHADE_FIRST: usize = 4;
const SETS: usize = 8;
const BLUR: usize = 1;
/// The lights' shade is worked out on every LIGHT_STRIDE-th texel each way, the rest bilinear between (its blur
/// spreads a light's shadow over BLUR of those, as soft as the narrowest any of these lights casts).
const LIGHT_STRIDE: usize = 2;
/// A shade's lights are worked out first at every COARSE-th texel each way; a texel whose coarse neighbours (one
/// coarse cell past its own) are all unshaded is unshaded (a light's shadow narrower than COARSE texels lies at a
/// stand's feet, under its contact shadow).
const COARSE: usize = 4;
/// Rays over the floor's cosine lobe for a point's contact shadow, and how many first; how far past a stand's feet
/// they are cast, metres (past it a 2 cm tube hides under a hundredth of the lobe).
const CONTACT_RAYS: usize = 24;
const CONTACT_FIRST: usize = 8;
const CONTACT_PAST_M: f32 = 0.15;
/// The square round a stand's feet: its texel, metres, and how far past its feet it reaches (past its contact shadow).
const FEET_STEP_M: f32 = 0.015;
const FEET_PAST_M: f32 = 0.2;
/// The mirror's table's width: two of the map's texels a texel, from 64 to 512 wide (a lobe narrower than its texel
/// casts the stand directly).
const IMAGE_MIN: usize = 64;
const IMAGE_MAX: usize = 512;

/// The plastic constants of the R2 and R3 sequences (each prefix spread evenly).
const R2: [f32; 2] = [0.754_877_7, 0.569_840_3];
const R3: [f32; 3] = [0.819_172_5, 0.671_043_5, 0.549_700_5];

/// One light's sample points over its pieces' discs (SETS sets of SHADE_SAMPLES), and the sphere round them.
struct Lamp {
    entry: usize,
    pieces: Vec<usize>,
    samples: Vec<Vec<Vec3f>>,
    mid: Vec3f,
    radius: f32,
}

/// A square of the floor: texel (i, j) at (x0 + i step, z0 + j step), the irradiance kept off it.
struct Shade {
    x0: f32,
    z0: f32,
    step: f32,
    nx: usize,
    nz: usize,
    lost: Vec<Vec3f>,
}

impl Shade {
    fn holds(&self, x: f32, z: f32) -> bool {
        let (u, v) = ((x - self.x0) / self.step, (z - self.z0) / self.step);
        u >= 0.0 && v >= 0.0 && u <= (self.nx - 1) as f32 && v <= (self.nz - 1) as f32
    }

    /// Bilinear between its four texels round (x, z), which it holds.
    fn at(&self, x: f32, z: f32) -> Vec3f {
        let (u, v) = ((x - self.x0) / self.step, (z - self.z0) / self.step);
        let (i, j) = ((u as usize).min(self.nx - 2), (v as usize).min(self.nz - 2));
        let (fu, fv) = (u - i as f32, v - j as f32);
        let at = |i: usize, j: usize| self.lost[j * self.nx + i];
        let top = at(i, j) + (at(i + 1, j) - at(i, j)) * fu;
        let bottom = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fu;
        top + (bottom - top) * fv
    }
}

/// The stands as the camera's image under the floor sees them (see the module's head).
struct Image {
    table: SummedArea<4>,
    eye: Vec3f,
}

/// The lights standing on 3D stands on a room's floor: their shadows and their image in its mirror.
pub(super) struct Standing {
    solids: Vec<FloorSolid>,
    shades: Vec<Shade>,
    image: Option<Image>,
}

impl std::fmt::Debug for Standing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Standing {{ {} solids, {} shades of {} texels, image: {} }}", self.solids.len(), self.shades.len(), self.shades.iter().map(|s| s.lost.len()).sum::<usize>(), self.image.is_some())
    }
}

/// Whether the segment from `o` along `d` (unit) `reach` long passes within `r` of `c`.
fn passes(o: Vec3f, d: Vec3f, reach: f32, c: Vec3f, r: f32) -> bool {
    let to = c - o;
    let along = to.dot(d).clamp(0.0, reach);
    (to - d * along).length() <= r
}

/// The distance from `c` to the segment `a..b`.
fn to_segment(c: Vec3f, a: Vec3f, b: Vec3f) -> f32 {
    let ab = b - a;
    let s = ((c - a).dot(ab) / ab.dot(ab).max(1.0e-12)).clamp(0.0, 1.0);
    (c - (a + ab * s)).length()
}

impl Standing {
    /// Bakes the shades of `solids` standing on the floor at height `min.y` (the map's frame) in the room between
    /// `min` and `max`, under its `lights` through their beams (`beam(entry, toward the light)`) and its even bounce
    /// `ambient`; and, for a glossy floor (`glossy`), their image in its mirror for a map of texel `texel` radians.
    /// `surface(x, z)` is the room's floor or cove over (x, z) and its normal (a shade over a cove's foot lies on the
    /// cove). `run(n, row)` runs rows 0..n, in parallel where it can. None without solids, or where the runner skipped
    /// rows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        solids: Vec<FloorSolid>,
        lights: &[RoomLight],
        ambient: Vec3f,
        (min, max): (Vec3f, Vec3f),
        glossy: bool,
        texel: f32,
        surface: &(dyn Fn(f32, f32) -> (Vec3f, Vec3f) + Sync),
        beam: &(dyn Fn(usize, Vec3f) -> f32 + Sync),
        run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)),
    ) -> Option<Standing> {
        if solids.is_empty() {
            return None;
        }
        let floor = min.y;
        let ctx = Bake { solids: &solids, lights, lamps: lamps(lights), contact: contact_rays(), ambient, surface, beam };
        let mut shades: Vec<Shade> = Vec::new();
        // Round each stand's feet, finely: its contact shadow and the lights' shadows where they start, sharp.
        for solid in &solids {
            let (foot, feet) = solid.feet();
            let r = feet + FEET_PAST_M;
            let (lo, hi) = ((foot.x - r, foot.z - r), (foot.x + r, foot.z + r));
            let (lo, hi) = ((lo.0.max(min.x), lo.1.max(min.z)), (hi.0.min(max.x), hi.1.min(max.z)));
            if hi.0 > lo.0 && hi.1 > lo.1 {
                let shade = ctx.bake(lo, hi, FEET_STEP_M, LIGHT_STRIDE, true, &shades, run)?;
                shades.push(shade);
            }
        }
        // Round all their shadows, coarser: the lights' soft shadows (the feet's squares hold their own).
        for solid in &solids {
            let Some((lo, hi)) = shade_box(solid, lights, min, max) else { continue };
            // (a square an earlier shade holds whole is that one's)
            if shades.iter().any(|s| s.holds(lo.0, lo.1) && s.holds(hi.0, hi.1)) {
                continue;
            }
            let step = ((hi.0 - lo.0).max(hi.1 - lo.1) / SHADE_TEXELS).max(SHADE_STEP_M);
            let shade = ctx.bake(lo, hi, step, LIGHT_STRIDE, false, &shades, run)?;
            shades.push(shade);
        }
        let image = if glossy { image(&solids, floor, texel, run) } else { None };
        Some(Standing { solids, shades, image })
    }

    /// The irradiance `e` on the floor at `p` less what the solids keep off it (the first shade holding it).
    pub(super) fn shaded(&self, p: Vec3f, e: Vec3f) -> Vec3f {
        let Some(shade) = self.shades.iter().find(|s| s.holds(p.x, p.z)) else { return e };
        let lost = shade.at(p.x, p.z);
        vec3f((e.x - lost.x).max(0.0), (e.y - lost.y).max(0.0), (e.z - lost.z).max(0.0))
    }

    /// What the floor at `o` mirrors along `r` (unit) for a floor of `roughness`, the map's texel `texel`: `under`
    /// (the room mirrored there) behind the stands as the floor's lobe takes them.
    pub(super) fn over(&self, o: Vec3f, r: Vec3f, roughness: f32, texel: f32, under: Vec3f) -> Vec3f {
        let Some(image) = &self.image else { return under };
        let from_eye = (o - image.eye).length();
        // The nearest stand the lobe round `r` may meet, its distance and the lobe's half-angle there.
        let streak = 1.0 / r.y.max(0.15).sqrt();
        let mut near: Option<(f32, f32)> = None;
        for solid in &self.solids {
            let (c, rad) = solid.bounds()[0];
            let along = (c - o).dot(r);
            if !(along > -rad) {
                continue;
            }
            let t = along.max(0.01);
            let spread = mirror_lobe(roughness, t, from_eye + t);
            // (the lobe as long as its streak, round the sphere as the eye sees it)
            let to = c - image.eye;
            let dist = to.length();
            let angle = if dist > rad { (rad / dist).asin() } else { std::f32::consts::PI };
            let reach = (angle + spread * streak + 2.0 * texel).min(std::f32::consts::PI);
            if r.dot(to / dist.max(1.0e-6)) < reach.cos() {
                continue;
            }
            if near.is_none_or(|(tn, _)| t < tn) {
                near = Some((t, spread));
            }
        }
        let Some((_, spread)) = near else { return under };
        let (w, h) = (image.table.width() as f64, image.table.height() as f64);
        let table_texel = std::f32::consts::TAU / w as f32;
        let blurred = smooth(table_texel, 2.0 * table_texel, spread);
        let (mut cover, mut seen) = (0.0f32, Vec3f::default());
        if blurred > 0.0 {
            let uv = dir_to_equirect_uv([r.x, r.y, r.z]);
            let rx = (spread as f64 / std::f64::consts::PI) * h / (r.y.abs().min(0.999) as f64).acos().sin().max(0.05);
            let ry = ((spread * streak) as f64 / std::f64::consts::PI) * h;
            let m = image.table.box_mean(uv[0] as f64 * w, uv[1] as f64 * h, rx.min(0.5 * w), ry);
            cover += m[3] as f32 * blurred;
            seen += vec3f(m[0] as f32, m[1] as f32, m[2] as f32) * blurred;
        }
        if blurred < 1.0 {
            let hit = self.solids.iter().filter_map(|s| s.mirrored(o, r)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, radiance)) = hit {
                cover += 1.0 - blurred;
                seen += radiance * (1.0 - blurred);
            }
        }
        under * (1.0 - cover.min(1.0)) + seen
    }
}

/// What a shade is baked from (`Standing::new`).
struct Bake<'a> {
    solids: &'a [FloorSolid],
    lights: &'a [RoomLight],
    lamps: Vec<Lamp>,
    contact: Vec<Vec<Vec3f>>,
    ambient: Vec3f,
    surface: &'a (dyn Fn(f32, f32) -> (Vec3f, Vec3f) + Sync),
    beam: &'a (dyn Fn(usize, Vec3f) -> f32 + Sync),
}

impl Bake<'_> {
    /// The shade of the floor's square from `lo` to `hi` (x, z), texels `step` apart: the lights' shadows worked out
    /// on every `stride`-th texel each way (bilinear between, blurred over BLUR of those), with `contact` the
    /// contact shadows; nothing where a shade of `earlier` holds the texel. None where `run` skipped rows.
    #[allow(clippy::too_many_arguments)]
    fn bake(&self, lo: (f32, f32), hi: (f32, f32), step: f32, stride: usize, contact: bool, earlier: &[Shade], run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Shade> {
        let zero = Vec3f::default();
        let nx = ((hi.0 - lo.0) / step).ceil() as usize + 2;
        let nz = ((hi.1 - lo.1) / step).ceil() as usize + 2;
        // (a texel's point on the floor, or on a cove's foot over it, lifted off it, and the surface's normal there)
        let on = |i: usize, j: usize| {
            let (p, n) = (self.surface)(lo.0 + i as f32 * step, lo.1 + j as f32 * step);
            (p + n * 1.0e-3, n)
        };
        let at = |i: usize, j: usize| on(i, j).0;
        let set = |i: usize, j: usize| ((i as u32).wrapping_mul(0x9e37_79b1) ^ (j as u32).wrapping_mul(0x85eb_ca77)).wrapping_mul(0xc2b2_ae3d) as usize >> 29;
        // The lights' shadows at the coarse texels, then at every texel near a shaded one.
        let (lx, lz) = ((nx - 1).div_ceil(stride) + 1, (nz - 1).div_ceil(stride) + 1);
        // (what an earlier shade holds by more than this shade's blur is that one's: left out)
        let margin = (BLUR + 1) as f32 * stride as f32 * step;
        let held = |p: Vec3f| earlier.iter().any(|s| s.holds(p.x - margin, p.z - margin) && s.holds(p.x + margin, p.z + margin));
        let lit_at = |i: usize, j: usize| {
            let (i, j) = ((i * stride).min(nx - 1), (j * stride).min(nz - 1));
            let (p, n) = on(i, j);
            if held(p) { zero } else { lights_lost(p, n, set(i, j), self.solids, self.lights, &self.lamps, self.beam) }
        };
        let (cx, cz) = ((lx - 1).div_ceil(COARSE) + 1, (lz - 1).div_ceil(COARSE) + 1);
        let coarse = rows_of(cz, run, &|cj| (0..cx).map(|ci| lit_at((ci * COARSE).min(lx - 1), (cj * COARSE).min(lz - 1))).collect())?;
        let lit = rows_of(lz, run, &|j| {
            (0..lx)
                .map(|i| {
                    let (ci, cj) = (i / COARSE, j / COARSE);
                    if i % COARSE == 0 && j % COARSE == 0 {
                        return coarse[cj][ci];
                    }
                    let near = (ci.saturating_sub(1)..=(ci + 2).min(cx - 1)).any(|a| (cj.saturating_sub(1)..=(cj + 2).min(cz - 1)).any(|b| coarse[b][a] != zero));
                    if near { lit_at(i, j) } else { zero }
                })
                .collect()
        })?;
        let lit = blur(&lit, lx, lz, BLUR, run)?;
        let lights_at = |i: usize, j: usize| {
            let (u, v) = (i as f32 / stride as f32, j as f32 / stride as f32);
            let (a, b) = ((u as usize).min(lx - 2), (v as usize).min(lz - 2));
            let (fu, fv) = (u - a as f32, v - b as f32);
            let g = |a: usize, b: usize| lit[b * lx + a];
            let top = g(a, b) + (g(a + 1, b) - g(a, b)) * fu;
            let bottom = g(a, b + 1) + (g(a + 1, b + 1) - g(a, b + 1)) * fu;
            top + (bottom - top) * fv
        };
        // The bounce the solids hide near their feet, and where it does (by their feet and legs) the lights' shadows
        // at every texel: there they start, sharp.
        let (bounce, sharp) = if contact {
            let hidden = rows_of(nz, run, &|j| (0..nx).map(|i| if held(at(i, j)) { zero } else { contact_lost(at(i, j), &self.contact[set(i, j)], self.solids, self.ambient) }).collect())?;
            let sharp = rows_of(nz, run, &|j| (0..nx).map(|i| if hidden[j][i] != zero { lights_lost(on(i, j).0, on(i, j).1, set(i, j), self.solids, self.lights, &self.lamps, self.beam) } else { lights_at(i, j) }).collect())?;
            (Some(blur(&hidden, nx, nz, BLUR, run)?), Some(blur(&sharp, nx, nz, BLUR, run)?))
        } else {
            (None, None)
        };
        let lost = (0..nz * nx)
            .map(|k| {
                let (i, j) = (k % nx, k / nx);
                let p = at(i, j);
                if earlier.iter().any(|s| s.holds(p.x, p.z)) {
                    return zero;
                }
                sharp.as_ref().map_or_else(|| lights_at(i, j), |f| f[k]) + bounce.as_ref().map_or(zero, |b| b[k])
            })
            .collect();
        Some(Shade { x0: lo.0, z0: lo.1, step, nx, nz, lost })
    }
}

/// `n` rows of `row(j)` run by `run`; None where the runner skipped any (its job overtaken).
fn rows_of(n: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), row: &(dyn Fn(usize) -> Vec<Vec3f> + Sync)) -> Option<Vec<Vec<Vec3f>>> {
    let rows: Vec<std::sync::Mutex<Option<Vec<Vec3f>>>> = (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    run(n, &|j| *rows[j].lock().unwrap() = Some(row(j)));
    rows.into_iter().map(|r| r.into_inner().unwrap()).collect()
}

/// `grid` (`nz` rows of `nx`) under a tent `r` texels each side, its edges held, rows run by `run`.
fn blur(grid: &[Vec<Vec3f>], nx: usize, nz: usize, r: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Vec<Vec3f>> {
    let w: Vec<f32> = (0..=2 * r).map(|k| (r + 1 - (k as isize - r as isize).unsigned_abs()) as f32).collect();
    let sum: f32 = w.iter().sum();
    let tent = |at: &dyn Fn(usize) -> Vec3f, k: usize, n: usize| w.iter().enumerate().fold(Vec3f::default(), |s, (m, &wm)| s + at((k + m).saturating_sub(r).min(n - 1)) * wm) / sum;
    let across = rows_of(nz, run, &|j| (0..nx).map(|i| tent(&|x| grid[j][x], i, nx)).collect())?;
    let down = rows_of(nz, run, &|j| (0..nx).map(|i| tent(&|y| across[y][i], j, nz)).collect())?;
    Some(down.into_iter().flatten().collect())
}

/// SETS sets of CONTACT_RAYS directions over the floor's cosine lobe.
fn contact_rays() -> Vec<Vec<Vec3f>> {
    (0..SETS)
        .map(|set| {
            (0..CONTACT_RAYS)
                .map(|k| {
                    let n = (k + 1 + set * CONTACT_RAYS) as f32;
                    let [a, b] = R2.map(|g| (0.5 + g * n).fract());
                    let (rho, phi) = (a.sqrt(), std::f32::consts::TAU * b);
                    vec3f(rho * phi.cos(), (1.0 - a).max(0.0).sqrt(), rho * phi.sin())
                })
                .collect()
        })
        .collect()
}

/// The lights' pieces gathered by entry, each light's samples over its pieces' discs (by their share of its intensity).
fn lamps(lights: &[RoomLight]) -> Vec<Lamp> {
    let mut entries: Vec<usize> = lights.iter().map(|l| l.entry).collect();
    entries.sort_unstable();
    entries.dedup();
    entries
        .into_iter()
        .filter_map(|entry| {
            let pieces: Vec<usize> = (0..lights.len()).filter(|&i| lights[i].entry == entry).collect();
            let weight = |i: usize| {
                let c = lights[i].intensity;
                (c.x + c.y + c.z).max(0.0)
            };
            let total: f32 = pieces.iter().map(|&i| weight(i)).sum();
            if !(total > 0.0) {
                return None;
            }
            let point = |n: f32| {
                let [a, b, c] = R3.map(|g| (0.5 + g * n).fract());
                // the piece holding share `a` of the light
                let mut left = a * total;
                let i = *pieces
                    .iter()
                    .find(|&&i| {
                        left -= weight(i);
                        left < 0.0
                    })
                    .unwrap_or(pieces.last().unwrap());
                let l = &lights[i];
                let normal = if l.omni { vec3f(0.0, 1.0, 0.0) } else { l.normal };
                let e1 = if normal.y.abs() < 0.9 { Vec3f::cross(normal, vec3f(0.0, 1.0, 0.0)) } else { Vec3f::cross(normal, vec3f(1.0, 0.0, 0.0)) }.normalize();
                let e2 = Vec3f::cross(normal, e1);
                let (rho, phi) = (l.near.max(0.0).sqrt() * b.sqrt(), std::f32::consts::TAU * c);
                l.pos + e1 * (rho * phi.cos()) + e2 * (rho * phi.sin())
            };
            let samples: Vec<Vec<Vec3f>> = (0..SETS).map(|set| (0..SHADE_SAMPLES).map(|k| point((k + 1 + set * SHADE_SAMPLES) as f32)).collect()).collect();
            let all = || samples.iter().flatten();
            let mid = all().fold(Vec3f::default(), |s, p| s + *p) / (SETS * SHADE_SAMPLES) as f32;
            let radius = all().map(|p| (*p - mid).length()).fold(0.0f32, f32::max);
            Some(Lamp { entry, pieces, samples, mid, radius })
        })
        .collect()
}

/// The floor's square (x, z from lo to hi) round `solid`'s shadows from every light and its feet, inside the room;
/// None where nothing of it is left inside.
fn shade_box(solid: &FloorSolid, lights: &[RoomLight], min: Vec3f, max: Vec3f) -> Option<((f32, f32), (f32, f32))> {
    let floor = min.y;
    let (foot, feet) = solid.feet();
    let reach = feet + CONTACT_PAST_M;
    let (mut lo, mut hi) = ((foot.x - reach, foot.z - reach), (foot.x + reach, foot.z + reach));
    let mut whole = false;
    'lights: for l in lights {
        let margin = l.near.max(0.0).sqrt();
        for (c, r) in solid.bounds() {
            for k in 0..8 {
                let corner = c + vec3f(if k & 1 == 0 { -r } else { r }, if k & 2 == 0 { -r } else { r }, if k & 4 == 0 { -r } else { r });
                let corner = vec3f(corner.x, corner.y.max(floor), corner.z);
                if !(corner.y < l.pos.y - 1.0e-3) {
                    whole = true;
                    break 'lights;
                }
                let t = (l.pos.y - floor) / (l.pos.y - corner.y);
                let p = l.pos + (corner - l.pos) * t;
                let m = margin * (t - 1.0).max(0.0);
                lo = (lo.0.min(p.x - m), lo.1.min(p.z - m));
                hi = (hi.0.max(p.x + m), hi.1.max(p.z + m));
            }
        }
    }
    if whole {
        (lo, hi) = ((min.x, min.z), (max.x, max.z));
    }
    let lo = (lo.0.max(min.x), lo.1.max(min.z));
    let hi = (hi.0.min(max.x), hi.1.min(max.z));
    (hi.0 > lo.0 && hi.1 > lo.1).then_some((lo, hi))
}

/// Whether `solid` may stand in the way from `p` to `lamp`: a stand whose sphere the way to it passes (its own too:
/// an umbrella's canopy shines back down past its shaft and stand), or another light's head.
fn may_block(solid: &FloorSolid, p: Vec3f, lamp: &Lamp) -> bool {
    let [stand, head] = solid.bounds();
    let near = |(c, r): (Vec3f, f32)| to_segment(c, p, lamp.mid) <= r + lamp.radius;
    near(stand) || (solid.entry() != lamp.entry && near(head))
}

/// The irradiance the solids keep off the surface at `p` facing `n` of each lamp's: the share they block of it (over
/// sample set `set`) of what it gives there.
fn lights_lost(p: Vec3f, n: Vec3f, set: usize, solids: &[FloorSolid], lights: &[RoomLight], lamps: &[Lamp], beam: &(dyn Fn(usize, Vec3f) -> f32 + Sync)) -> Vec3f {
    let mut lost = Vec3f::default();
    for lamp in lamps {
        // (which solids may: one bit each, for the first 64; any past them is asked again per ray)
        let mask = solids.iter().take(64).enumerate().fold(0u64, |m, (k, s)| if may_block(s, p, lamp) { m | 1 << k } else { m });
        let may = |k: usize, s: &FloorSolid| if k < 64 { mask >> k & 1 == 1 } else { may_block(s, p, lamp) };
        if mask == 0 && !solids.iter().enumerate().skip(64).any(|(k, s)| may(k, s)) {
            continue;
        }
        let k = lamp.pieces.iter().fold(Vec3f::default(), |e, &i| e + lit_by(&lights[i], p, n, beam));
        if !(k.x + k.y + k.z > 0.0) {
            continue;
        }
        let blocked = |q: &Vec3f| {
            let v = *q - p;
            let len = v.length();
            if !(len > 1.0e-4) || !(v.dot(n) > 0.0) {
                return false;
            }
            let d = v / len;
            solids.iter().enumerate().any(|(k, s)| may(k, s) && s.blocks(p, d, len - 1.0e-3, lamp.entry))
        };
        let samples = &lamp.samples[set];
        let first = samples[..SHADE_FIRST].iter().filter(|q| blocked(q)).count();
        let share = if first == 0 || first == SHADE_FIRST {
            first as f32 / SHADE_FIRST as f32
        } else {
            (first + samples[SHADE_FIRST..].iter().filter(|q| blocked(q)).count()) as f32 / SHADE_SAMPLES as f32
        };
        lost += k * share;
    }
    lost
}

/// The room's bounce `ambient` the solids hide from the floor at `p` near their feet (over `rays`).
fn contact_lost(p: Vec3f, rays: &[Vec3f], solids: &[FloorSolid], ambient: Vec3f) -> Vec3f {
    let near = |s: &FloorSolid| {
        let (c, r) = s.feet();
        vec3f(p.x - c.x, 0.0, p.z - c.z).length() <= r + CONTACT_PAST_M
    };
    if !solids.iter().any(near) || !(ambient.x + ambient.y + ambient.z > 0.0) {
        return Vec3f::default();
    }
    let hidden = |d: &Vec3f| solids.iter().any(|s| near(s) && passes(p, *d, f32::MAX, s.bounds()[0].0, s.bounds()[0].1) && s.blocks(p, *d, f32::MAX, s.entry()));
    let first = rays[..CONTACT_FIRST].iter().filter(|d| hidden(d)).count();
    if first == 0 {
        return Vec3f::default();
    }
    ambient * ((first + rays[CONTACT_FIRST..].iter().filter(|d| hidden(d)).count()) as f32 / CONTACT_RAYS as f32)
}

/// The stands as the camera's image under the floor at height `floor` sees them, for a map of texel `texel`
/// (`Image`); None where nothing of them is drawn.
fn image(solids: &[FloorSolid], floor: f32, texel: f32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Image> {
    let eye = vec3f(0.0, 2.0 * floor, 0.0);
    let want = if texel > 0.0 { (std::f32::consts::TAU / (2.0 * texel)).round() as usize } else { IMAGE_MAX };
    let w = want.clamp(IMAGE_MIN, IMAGE_MAX).next_multiple_of(2);
    let h = w / 2;
    let cones: Vec<(Vec3f, f32)> = solids
        .iter()
        .map(|s| {
            let (c, r) = s.bounds()[0];
            let to = c - eye;
            let dist = to.length();
            (to / dist.max(1.0e-6), if dist > r { ((r / dist).asin() + 2.0 * std::f32::consts::PI / h as f32).cos() } else { -1.0 })
        })
        .collect();
    let rows: Vec<std::sync::Mutex<Vec<[f32; 4]>>> = (0..h).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    run(h, &|y| {
        let row: Vec<[f32; 4]> = (0..w)
            .map(|x| {
                let mut sum = [0.0f32; 4];
                for (a, b) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let d = equirect_uv_to_dir([(x as f32 + a) / w as f32, (y as f32 + b) / h as f32]);
                    let d = vec3f(d[0], d[1], d[2]);
                    if !(d.y > 0.0) {
                        continue;
                    }
                    let hit = solids.iter().zip(&cones).filter(|(_, (axis, cos))| d.dot(*axis) >= *cos).filter_map(|(s, _)| s.mirrored(eye, d)).min_by(|a, b| a.0.total_cmp(&b.0));
                    if let Some((_, c)) = hit {
                        sum = [sum[0] + 0.25 * c.x, sum[1] + 0.25 * c.y, sum[2] + 0.25 * c.z, sum[3] + 0.25];
                    }
                }
                sum
            })
            .collect();
        *rows[y].lock().unwrap() = row;
    });
    let rows: Vec<Vec<[f32; 4]>> = rows.into_iter().map(|r| r.into_inner().unwrap()).collect();
    if rows.iter().any(|r| r.len() != w) {
        return None;
    }
    let data: Vec<[f32; 4]> = rows.into_iter().flatten().collect();
    if !data.iter().any(|t| t[3] > 0.0) {
        return None;
    }
    let table = SummedArea::build(&EnvMap { width: w, height: h, data }, |t| [t[0] as f64, t[1] as f64, t[2] as f64, t[3] as f64]);
    Some(Image { table, eye })
}
