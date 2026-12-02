//! What a mesh scene (mesh_scene.rs) leaves of the key's and the sky's light on the ground it stands on, found once and
//! read by each ground texel in a few lookups, instead of looks cast through the scene from every texel (which cost the
//! ground a hundred casts and grid marches a texel under foliage):
//! - `SunMaps`, once per scene and key: each instance seen from the key, a sun shadow map of it on a plane across the
//!   key: its triangles laid on the plane at four samples a cell, each sample keeping the share of the key's light that
//!   passes everything of the instance standing over the ground on its line (a solid triangle none, each sheet its
//!   share), and how far along the key the light was taken off before the ground (the occluders' height over it). A
//!   ground point reads it as the key's disc sees it: the occluders' run round the point first, then the map averaged
//!   over the penumbra that run makes (the disc's radius times it) and over the texel's footprint, through the map's
//!   coarser levels, so the shade under a crown 10 m up is as soft as its 15 cm penumbra and a trunk's at its foot is
//!   sharp, with no steps and no grain. The same map read over a cone 12.5 degrees round the key is the aureole the
//!   instance hides.
//! - `GroundSky`, once per scene (the sky does not turn with the key): the share of the sky the scene hides from the
//!   ground, on a grid over the ground round it: the instances' foliage (their leaf grids at a coarse level) and their
//!   solid parts (by their area) laid into one volume, cosine-spread looks marched through it from each cell of the
//!   ground (the island proof's light grid, meshpass.py `build_grid`, `grid_vis`). Things lower than SKY_SMALL_M (what
//!   lies on the ground: husks, stones, driftwood) hide the sky round them over a few centimetres, finer than the
//!   volume's cells: those are looked at exactly from the few texels near them.
//! - The scene's own light where it hides the sky (`SunMaps::glow`, made with the sun maps): a crown is not black to
//!   the ground under it but drawn lit, its leaves passing the key from behind and taking the sky's and the ground's
//!   light; looked at from points of the ground in the scene's shade, as the mesh pass lights what it meets, the shade
//!   takes that light back for the sky the scene hides there.
use makepad_draw::*;
use std::sync::OnceLock;

use super::mesh_scene::MeshScene;

/// How fine an instance's sun map is: the angle (radians, a 2048 map's texel) a cell spans from the eye at the
/// instance's nearest point, never finer than SUN_CELL_LEAST nor coarser than SUN_CELL_MOST metres, and no more than
/// SUN_CELLS_MOST cells along a side (a bigger instance takes coarser cells).
const SUN_CELL_ANGLE: f32 = 0.003;
const SUN_CELL_LEAST: f32 = 0.005;
const SUN_CELL_MOST: f32 = 0.5;
const SUN_CELLS_MOST: usize = 512;
/// How much coarser a held bake's sun maps are (a drag of the key: made again at each step, a sixteenth of the samples).
const SUN_HELD_COARSER: f32 = 4.0;
/// The widest light a sun map is read for (the tangent of its radius: the aureole's 12.5 degrees round the key): how
/// far round its instance a map is looked for. A map is binned by its reach for the sharpest lookups that read it
/// (narrower than BROAD_FULL of the broad map's cells) and BIN_PAD round it.
const SPREAD_MOST: f32 = 0.25;
const BIN_PAD: f32 = 0.5;
/// The cells of the scene's broad sun map (metres; coarser where the scene is wider than BROAD_CELLS_MOST of them): all
/// the instances' maps together, read where a lookup is at least as wide (the aureole, a far texel, a crown's soft
/// shade), and first by every lookup, which finds most of the ground with nothing over it in one read. A lookup
/// between BROAD_FROM and BROAD_FULL of its cells wide reads both it and the instances' own maps and mixes them, so no
/// line shows where one gives way to the other.
const BROAD_CELL: f32 = 0.25;
const BROAD_CELLS_MOST: usize = 2048;
const BROAD_FROM: f32 = 1.5;
const BROAD_FULL: f32 = 2.5;
/// The samples along the longer side of a footprint a lookup averages, at most: each as wide as its shorter side, or
/// wider where the footprint is longer than this many of them, so the samples always cover the whole footprint.
const TAPS_MOST: usize = 16;

/// The volume of the sky's light under a scene: its cells (metres; SKY_HELD_COARSER times coarser for a held bake),
/// never more than SKY_VOXELS_MOST of them (a scene too big for that takes coarser ones), and how far round the viewer
/// it is made (metres).
const SKY_VOXEL_M: f32 = 0.3;
const SKY_HELD_COARSER: f32 = 2.0;
const SKY_VOXELS_MOST: usize = 8_000_000;
const SKY_REACH_M: f32 = 300.0;
/// Things lower than this (metres) hide the sky round them over less than the volume's cells: looked at exactly, out
/// to SKY_SMALL_REACH times their height from them, what they hide fading out over the last two thirds of that.
const SKY_SMALL_M: f32 = 0.6;
const SKY_SMALL_REACH: f32 = 3.0;
/// The cosine-spread looks each cell of the ground takes at the sky through the volume, and each texel near a small thing
/// takes at it.
const SKY_LOOKS: usize = 32;
/// The optical depth past which a look is taken as wholly stopped.
const SKY_DEPTH_MOST: f32 = 8.0;

fn luminance(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

/// The cosine-spread looks at the sky (about +y), fixed: a texel's neighbours take the same, so the sky hidden is
/// smooth from texel to texel.
fn sky_looks() -> [Vec3f; SKY_LOOKS] {
    std::array::from_fn(|i| {
        let r = ((i as f32 + 0.5) / SKY_LOOKS as f32).sqrt();
        let a = i as f32 * 2.399_963;
        vec3f(r * a.cos(), (1.0 - r * r).max(0.0).sqrt(), r * a.sin())
    })
}

/// The points of the ground under each thing (a side of a square over its plan, fewer for a held bake) the scene's own
/// light is looked at from (`Glow`).
const GLOW_SIDE: usize = 3;
const GLOW_SIDE_HELD: usize = 2;
/// The bands of the sky a point hides (in even shares of 0 to 1) its glow is kept apart by: deep under a thicket the
/// leaves over the ground are themselves in the dark, under an open crown they are lit.
pub const GLOW_BANDS: usize = 4;

/// What the ground in a scene's shade sees of the scene itself where it hides the sky (`SunMaps::glow`): per band of
/// the sky the point hides (GLOW_BANDS) and per look of `sky_looks`, summed over points of the ground in its things'
/// shade (each by the share of the plan it stands for and by how deep in the shade it lies), the
/// share of the looks a thing meets (`hidden`) and the light those things send down that look as the mesh pass draws
/// them, in parts: per unit of the key's light at normal incidence (`key`), of the sky's on a face turned up (`up`) and
/// of the ground's on a face turned down (`down`). A leaf sends down what it passes of the key from behind, and of the
/// sky's and the ground's light what its two faces take (its translucency from behind, its albedo in front) as far as
/// the crown leaves it open; a solid face what it takes of the key and of the light round it by its albedo.
#[derive(Clone, Copy, Default)]
struct GlowLook {
    hidden: f32,
    key: Vec3f,
    up: Vec3f,
    down: Vec3f,
}

/// A scene's instances seen from one key (`SunMaps` in the module's notes).
pub struct SunMaps {
    key: Vec3f,
    held: bool,
    across: (Vec3f, Vec3f),
    glow: [[GlowLook; SKY_LOOKS]; GLOW_BANDS],
    maps: Vec<SunMap>,
    /// Each instance's map among `maps` (u32::MAX where it has none: it takes nothing off).
    of_instance: Vec<u32>,
    broad: Option<SunMap>,
    /// The maps by where they may be read on the plane: a grid of bins `size` wide from `lo`, each with the maps whose
    /// reach crosses it.
    lo: [f32; 2],
    size: f32,
    n: [usize; 2],
    bins: Vec<Vec<u32>>,
}

impl std::fmt::Debug for SunMaps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SunMaps").field("maps", &self.maps.len()).field("cells", &self.cells()).finish()
    }
}

/// One instance's sun map: its cells from `lo` on the plane across the key (the plane's two axes), `cell` wide at the
/// finest level, each level twice as coarse as the one before; per cell the share of the key's light taken off and
/// that share times the run along the key from where it was taken off to the ground (so a coarser cell's run is the
/// mean of its finer ones' by what they take off), as sixteen-bit shares of 1 and of the longest such run, `far`.
struct SunMap {
    lo: [f32; 2],
    cell: f32,
    levels: Vec<([usize; 2], Vec<[u16; 2]>)>,
    far: f32,
}

/// A share of 0 to 1 in sixteen bits.
const FULL: f32 = 65535.0;

impl SunMaps {
    /// The sun maps of `scene`'s instances for `key` (unit, upward), SUN_HELD_COARSER times coarser when `held`, the
    /// instances over `run`'s workers; None once `cancelled` (an instance a worker skipped is made here otherwise).
    pub fn new(scene: &MeshScene, key: Vec3f, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<SunMaps> {
        let coarser = if held { SUN_HELD_COARSER } else { 1.0 };
        let side = if key.y.abs() < 0.99 { Vec3f::cross(key, vec3f(0.0, 1.0, 0.0)) } else { Vec3f::cross(key, vec3f(1.0, 0.0, 0.0)) }.normalize();
        let across = (side, Vec3f::cross(key, side).normalize());
        let count = scene.instances().len();
        let made: Vec<OnceLock<Option<SunMap>>> = (0..count).map(|_| OnceLock::new()).collect();
        run(count, &|i| {
            let _ = made[i].set(SunMap::new(scene, i, key, across, coarser));
        });
        let mut maps = Vec::with_capacity(count);
        let mut of_instance = vec![u32::MAX; count];
        for (i, done) in made.into_iter().enumerate() {
            let map = match done.into_inner() {
                Some(map) => map,
                None if cancelled() => return None,
                None => SunMap::new(scene, i, key, across, coarser),
            };
            if let Some(map) = map {
                of_instance[i] = maps.len() as u32;
                maps.push(map);
            }
        }
        // the broad map: each cell the light all the maps over it keep (their means over the cell, one after the other),
        // its run their runs' mean by what each takes off
        let broad = {
            let mut bound = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
            for m in &maps {
                let n = m.levels[0].0;
                bound = [bound[0].min(m.lo[0]), bound[1].min(m.lo[1]), bound[2].max(m.lo[0] + n[0] as f32 * m.cell), bound[3].max(m.lo[1] + n[1] as f32 * m.cell)];
            }
            let cell = BROAD_CELL.max((bound[2] - bound[0]).max(bound[3] - bound[1]) / BROAD_CELLS_MOST as f32);
            (!maps.is_empty())
                .then(|| {
                    let n = [((bound[2] - bound[0]) / cell).ceil() as usize + 2, ((bound[3] - bound[1]) / cell).ceil() as usize + 2];
                    let origin = [bound[0] - cell, bound[1] - cell];
                    let mut keep = vec![1.0f32; n[0] * n[1]];
                    let mut taken = vec![[0.0f32; 2]; n[0] * n[1]];
                    for m in &maps {
                        let mn = m.levels[0].0;
                        let (x0, y0) = (((m.lo[0] - origin[0]) / cell).floor().max(0.0) as usize, ((m.lo[1] - origin[1]) / cell).floor().max(0.0) as usize);
                        let (x1, y1) = ((((m.lo[0] + mn[0] as f32 * m.cell - origin[0]) / cell).ceil() as usize).min(n[0]), (((m.lo[1] + mn[1] as f32 * m.cell - origin[1]) / cell).ceil() as usize).min(n[1]));
                        for y in y0..y1 {
                            for x in x0..x1 {
                                let q = [origin[0] + (x as f32 + 0.5) * cell - m.lo[0], origin[1] + (y as f32 + 0.5) * cell - m.lo[1]];
                                let [o, run] = m.box_mean(q, 0.5 * cell);
                                if o > 0.0 {
                                    let k = y * n[0] + x;
                                    keep[k] *= (1.0 - o).max(0.0);
                                    taken[k][0] += o;
                                    taken[k][1] += run;
                                }
                            }
                        }
                    }
                    let cells: Vec<[f32; 2]> = keep.iter().zip(&taken).map(|(&k, t)| if t[0] > 0.0 { [1.0 - k, (1.0 - k) * t[1] / t[0]] } else { [0.0; 2] }).collect();
                    SunMap::from_cells(origin, cell, n, cells)
                })
                .flatten()
        };
        // the bins: each map in those its reach for a fine lookup crosses (one narrower than BROAD_FULL of the broad
        // map's cells, its footprint and penumbra together reaching less than twice that)
        let reach = |m: &SunMap| {
            let n = m.levels[0].0;
            let grow = 4.0 * broad.as_ref().map_or(BROAD_CELL, |b| b.cell) + BIN_PAD + m.cell;
            [m.lo[0] - grow, m.lo[1] - grow, m.lo[0] + n[0] as f32 * m.cell + grow, m.lo[1] + n[1] as f32 * m.cell + grow]
        };
        let mut bound = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for m in &maps {
            let r = reach(m);
            bound = [bound[0].min(r[0]), bound[1].min(r[1]), bound[2].max(r[2]), bound[3].max(r[3])];
        }
        let (lo, mut size, mut n, mut bins) = ([0.0f32; 2], 1.0f32, [0usize; 2], Vec::new());
        if !maps.is_empty() {
            size = ((bound[2] - bound[0]).max(bound[3] - bound[1]) / 256.0).max(0.5);
            n = [((bound[2] - bound[0]) / size).ceil() as usize + 1, ((bound[3] - bound[1]) / size).ceil() as usize + 1];
            bins = vec![Vec::new(); n[0] * n[1]];
            for (k, m) in maps.iter().enumerate() {
                let r = reach(m);
                let (x0, y0) = (((r[0] - bound[0]) / size) as usize, ((r[1] - bound[1]) / size) as usize);
                let (x1, y1) = ((((r[2] - bound[0]) / size) as usize).min(n[0] - 1), (((r[3] - bound[1]) / size) as usize).min(n[1] - 1));
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        bins[y * n[0] + x].push(k as u32);
                    }
                }
            }
        }
        let lo = if maps.is_empty() { lo } else { [bound[0], bound[1]] };
        let glow = glow_looks(scene, key, held, run, cancelled)?;
        Some(SunMaps { key, held, across, glow, maps, of_instance, broad, lo, size, n, bins })
    }

    /// The scene's own light where it hides the sky from the ground under it, as a share of the sky it hides, per
    /// channel and per band of the sky the ground hides (`GlowLook`): its things as the mesh pass draws them under a key
    /// of `key_light` (at normal incidence), a sky giving `up` on a face turned up and a ground giving `down` on one
    /// turned down, over the sky `sky` draws along each look (None for a look to leave out: the key's disc). A band no
    /// point of the ground fell in takes the nearest band's; none of it where the scene hides no sky.
    pub fn glow(&self, key_light: Vec3f, up: Vec3f, down: Vec3f, sky: &dyn Fn(Vec3f) -> Option<Vec3f>) -> [Vec3f; GLOW_BANDS] {
        let mul = |a: Vec3f, b: Vec3f| vec3f(a.x * b.x, a.y * b.y, a.z * b.z);
        let seen: Vec<Option<Vec3f>> = sky_looks().iter().map(|d| sky(*d)).collect();
        let bands = self.glow.each_ref().map(|band| {
            let (mut drawn, mut hidden) = (Vec3f::default(), Vec3f::default());
            for (g, s) in band.iter().zip(&seen) {
                let Some(s) = s.filter(|_| g.hidden > 0.0) else { continue };
                drawn += mul(g.key, key_light) + mul(g.up, up) + mul(g.down, down);
                hidden += s * g.hidden;
            }
            let share = |a: f32, b: f32| (a / b).max(0.0);
            (hidden.x > 0.0 && hidden.y > 0.0 && hidden.z > 0.0).then(|| vec3f(share(drawn.x, hidden.x), share(drawn.y, hidden.y), share(drawn.z, hidden.z)))
        });
        std::array::from_fn(|b| (0..GLOW_BANDS).filter_map(|o| bands[o].map(|g| (o.abs_diff(b), g))).min_by_key(|(far, _)| *far).map_or(Vec3f::default(), |(_, g)| g))
    }

    /// The key they were made for.
    pub fn key(&self) -> Vec3f {
        self.key
    }

    /// Whether they were made coarse, for a held bake.
    pub fn held(&self) -> bool {
        self.held
    }

    /// The share of the key's light (by luminance) instance `i` leaves along the ray from `p` along `d` (unit, within
    /// the key's disc of the key), read from its own map where the ray crosses the plane through the middle of the
    /// instance's box `middle` (the map holds its whole line along the key, so `p` must lie outside that box: the
    /// instance then stands wholly before it or not at all). All of it where the instance has no map.
    pub fn kept_along(&self, i: usize, middle: Vec3f, p: Vec3f, d: Vec3f) -> f32 {
        let Some(map) = self.of_instance.get(i).and_then(|&m| self.maps.get(m as usize)) else { return 1.0 };
        let t = (middle - p).dot(self.key) / d.dot(self.key).max(1.0e-3);
        let at = p + d * t;
        1.0 - map.at(0, [at.dot(self.across.0) - map.lo[0], at.dot(self.across.1) - map.lo[1]])[0]
    }

    /// The cells of all the maps' levels (each two sixteen-bit numbers).
    pub fn cells(&self) -> usize {
        self.maps.iter().chain(&self.broad).map(|m| m.levels.iter().map(|l| l.1.len()).sum::<usize>()).sum()
    }

    /// The share of the key's light (by luminance) a point `p` on the ground keeps under the scene, for the key a disc
    /// `spreads[0]` wide (the tangent of its radius) and for the light round it `spreads[1]` wide (its aureole), the
    /// point standing for a footprint of the two half-extents `foot` (metres, on the ground): the map of each instance
    /// whose reach holds it, averaged over the penumbra its occluders' run makes and over the footprint.
    pub fn kept(&self, p: Vec3f, foot: (Vec3f, Vec3f), spreads: [f32; 2]) -> [f32; 2] {
        let Some(broad) = &self.broad else { return [1.0; 2] };
        let q = [p.dot(self.across.0), p.dot(self.across.1)];
        // the footprint on the plane: its longer half-extent as a vector, its shorter as a length
        let flat = |v: Vec3f| [v.dot(self.across.0), v.dot(self.across.1)];
        let (fa, fb) = (flat(foot.0), flat(foot.1));
        let len = |v: [f32; 2]| (v[0] * v[0] + v[1] * v[1]).sqrt();
        let (long, short) = if len(fa) >= len(fb) { (fa, len(fb)) } else { (fb, len(fa)) };
        let ll = len(long);
        let qb = [q[0] - broad.lo[0], q[1] - broad.lo[1]];
        spreads.map(|spread| {
            let spread = spread.clamp(0.0, SPREAD_MOST);
            // what stands over the ground round the point, on the whole: nothing on most of the ground
            let [o, run] = broad.box_mean(qb, ll.max(short) + spread * broad.far);
            if !(o > 1.0e-5) {
                return 1.0;
            }
            let r = (spread * run / o).max(short);
            // a wide lookup reads the broad map, a sharp one each instance's own map, and one in between both, mixed
            let wide = ((r.max(ll) / broad.cell - BROAD_FROM) / (BROAD_FULL - BROAD_FROM)).clamp(0.0, 1.0);
            let wide = wide * wide * (3.0 - 2.0 * wide);
            let coarse = if wide > 0.0 { broad.spread_over(qb, long, ll, r) } else { 1.0 };
            if wide >= 1.0 {
                return coarse;
            }
            let (bx, by) = ((q[0] - self.lo[0]) / self.size, (q[1] - self.lo[1]) / self.size);
            let fine = if !(bx >= 0.0 && by >= 0.0) || bx as usize >= self.n[0] || by as usize >= self.n[1] {
                1.0
            } else {
                let mut keep = 1.0f32;
                for &k in &self.bins[by as usize * self.n[0] + bx as usize] {
                    keep *= self.maps[k as usize].kept(q, long, short, spread);
                    if keep <= 0.0 {
                        break;
                    }
                }
                keep
            };
            fine + (coarse - fine) * wide
        })
    }
}

/// The parts of `GlowLook` for `scene` under a key along `key`: from points spread over the plan of the shade of each
/// thing at least SKY_SMALL_M tall (GLOW_SIDE a side, GLOW_SIDE_HELD for a `held` bake), each by the share of the key the
/// scene takes off it (the ground in its shade, which this light fills), the looks of `sky_looks` cast through the
/// scene, each thing a look meets lit as the mesh pass lights it (mesh_pass.rs `shade`: the key through the crown over
/// it, a leaf's two faces, the share of the sky its crown leaves open at it), the things over `run`'s workers; None once
/// `cancelled`.
fn glow_looks(scene: &MeshScene, key: Vec3f, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<[[GlowLook; SKY_LOOKS]; GLOW_BANDS]> {
    let count = scene.instances().len();
    let side = if held { GLOW_SIDE_HELD } else { GLOW_SIDE };
    let looks = sky_looks();
    let mul = |a: Vec3f, b: Vec3f| vec3f(a.x * b.x, a.y * b.y, a.z * b.z);
    let add = |to: &mut GlowLook, p: &GlowLook| {
        to.hidden += p.hidden;
        to.key += p.key;
        to.up += p.up;
        to.down += p.down;
    };
    let one = |i: usize| -> [[GlowLook; SKY_LOOKS]; GLOW_BANDS] {
        let mut out = [[GlowLook::default(); SKY_LOOKS]; GLOW_BANDS];
        let (lo, hi) = scene.instance_box(i);
        if hi.y - lo.y < SKY_SMALL_M {
            return out;
        }
        // (over the plan of its shade: its box's plan moved off along the key by its middle's height over the ground)
        let (cx, cz) = (0.5 * (lo.x + hi.x), 0.5 * (lo.z + hi.z));
        let rise = key.y.max(1.0e-3);
        let off = (0.5 * (lo.y + hi.y) - scene.ground_y(cx, cz)).max(0.0) / rise;
        let (sx, sz) = (-key.x * off, -key.z * off);
        let area = (hi.x - lo.x) * (hi.z - lo.z) / (side * side) as f32;
        for k in 0..side * side {
            let (fx, fz) = (((k % side) as f32 + 0.5) / side as f32, ((k / side) as f32 + 0.5) / side as f32);
            let (x, z) = (lo.x + (hi.x - lo.x) * fx + sx, lo.z + (hi.z - lo.z) * fz + sz);
            let g = vec3f(x, scene.ground_y(x, z) + 0.02, z);
            // (each point by how much of the key the scene takes off it: the light of the things over a shade)
            let w = area * (1.0 - luminance(scene.transmit(g, key, f32::INFINITY, None, super::floor::KEY_DISC, None))).clamp(0.0, 1.0);
            if !(w > 0.0) {
                continue;
            }
            // (the point's looks first, then laid into the band of the sky it hides)
            let mut point = [GlowLook::default(); SKY_LOOKS];
            for (d, to) in looks.iter().zip(point.iter_mut()) {
                let Some(hit) = scene.hit(g, *d, f32::INFINITY) else { continue };
                // (a look a small thing lying by the point stops is left out, as the ground's band of the sky hidden
                // leaves it out, `GroundSky::hidden`: the sand under it keeps its own dark, no glow fills it)
                let (lo, hi) = scene.instance_box(hit.instance as usize);
                if hi.y - lo.y < SKY_SMALL_M {
                    continue;
                }
                let at = scene.point_at(g, *d, &hit, 1.0e-3);
                let surf = scene.surface(&at);
                let sheet = scene.on_sheet(&hit);
                let own = hit.instance as usize;
                let mut n = surf.normal;
                if n.dot(*d) > 0.0 {
                    n = at.n;
                }
                let pass_on = if sheet { surf.translucent } else { Vec3f::default() };
                // the key: through a leaf from behind, or on the face turned to it, as far as the crown over it lets it
                let lift = 2.0e-4 + 1.0e-5 * hit.t;
                let (mut cs, mut through) = (n.dot(key), false);
                if sheet && cs < 0.0 {
                    cs = -cs;
                    through = true;
                }
                if cs > 0.0 && (through || at.face.dot(key) > -0.05) {
                    let from = if through { at.p - at.face * lift } else { at.p + at.face * lift };
                    let skip = if sheet { scene.leaf_cell(own).map(|c| (own, 0.75 * c)) } else { None };
                    let pass = scene.transmit(from, key, f32::INFINITY, skip, super::floor::KEY_DISC, None);
                    let f = if through { pass_on } else { surf.albedo } * (cs / std::f32::consts::PI);
                    to.key += mul(f, pass) * w;
                }
                // the sky's and the ground's light on its two faces (the one the look sees, `n`, and its back)
                let open = if sheet { scene.sky_open(own, at.p) } else { 1.0 } / std::f32::consts::PI;
                let (top, bottom) = (0.5 * (1.0 + n.y), 0.5 * (1.0 - n.y));
                to.up += (surf.albedo * top + pass_on * bottom) * (open * w);
                to.down += (surf.albedo * bottom + pass_on * top) * (open * w);
                to.hidden += w;
            }
            let hides = point.iter().filter(|p| p.hidden > 0.0).count() as f32 / SKY_LOOKS as f32;
            let band = ((hides * GLOW_BANDS as f32) as usize).min(GLOW_BANDS - 1);
            for (to, p) in out[band].iter_mut().zip(&point) {
                add(to, p);
            }
        }
        out
    };
    let made: Vec<OnceLock<[[GlowLook; SKY_LOOKS]; GLOW_BANDS]>> = (0..count).map(|_| OnceLock::new()).collect();
    run(count, &|i| {
        let _ = made[i].set(one(i));
    });
    let mut sum = [[GlowLook::default(); SKY_LOOKS]; GLOW_BANDS];
    for (i, done) in made.into_iter().enumerate() {
        let part = match done.into_inner() {
            Some(part) => part,
            None if cancelled() => return None,
            None => one(i),
        };
        for (s, p) in sum.iter_mut().flatten().zip(part.iter().flatten()) {
            add(s, p);
        }
    }
    Some(sum)
}

impl SunMap {
    /// Instance `i` of `scene` seen from `key` on the plane of axes `across`, `coarser` times coarser than its own
    /// cells (None where it takes no light off the ground: all of it under the ground, or edge-on).
    fn new(scene: &MeshScene, i: usize, key: Vec3f, across: (Vec3f, Vec3f), coarser: f32) -> Option<SunMap> {
        let inst = &scene.instances()[i];
        let proto = &scene.prototypes()[inst.prototype as usize];
        let (lo, hi) = scene.instance_box(i);
        let (mut u0, mut v0, mut u1, mut v1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for k in 0..8 {
            let c = vec3f(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z });
            let (u, v) = (c.dot(across.0), c.dot(across.1));
            (u0, v0, u1, v1) = (u0.min(u), v0.min(v), u1.max(u), v1.max(v));
        }
        let nearest = vec3f(0.0f32.clamp(lo.x, hi.x), 0.0f32.clamp(lo.y, hi.y), 0.0f32.clamp(lo.z, hi.z)).length();
        let cell = coarser * (SUN_CELL_ANGLE * nearest).clamp(SUN_CELL_LEAST, SUN_CELL_MOST).max((u1 - u0).max(v1 - v0) / SUN_CELLS_MOST as f32);
        if !(cell.is_finite() && cell > 0.0) {
            return None;
        }
        let n = [((u1 - u0) / cell).ceil() as usize + 2, ((v1 - v0) / cell).ceil() as usize + 2];
        let origin = [u0 - cell, v0 - cell];
        // the ground under it: its height on a grid over the instance's plan, read bilinearly
        let step = ((hi.x - lo.x).max(hi.z - lo.z) / 32.0).clamp(0.05, 0.5);
        let gn = [((hi.x - lo.x) / step).ceil() as usize + 2, ((hi.z - lo.z) / step).ceil() as usize + 2];
        let heights: Vec<f32> = (0..gn[0] * gn[1]).map(|k| scene.ground_y(lo.x + (k % gn[0]) as f32 * step, lo.z + (k / gn[0]) as f32 * step)).collect();
        let ground = |x: f32, z: f32| {
            let (fx, fz) = (((x - lo.x) / step).clamp(0.0, (gn[0] - 1) as f32), ((z - lo.z) / step).clamp(0.0, (gn[1] - 1) as f32));
            let (ix, iz) = ((fx as usize).min(gn[0] - 2), (fz as usize).min(gn[1] - 2));
            let (ax, az) = (fx - ix as f32, fz - iz as f32);
            let h = |x: usize, z: usize| heights[z * gn[0] + x];
            (h(ix, iz) * (1.0 - ax) + h(ix + 1, iz) * ax) * (1.0 - az) + (h(ix, iz + 1) * (1.0 - ax) + h(ix + 1, iz + 1) * ax) * az
        };
        // its triangles laid on the plane at 2 x 2 samples a cell: each sample the light kept along its line, and what
        // was taken off with the run from there to the ground (a sheet takes off what it does not pass on)
        let (sw, sh) = (n[0] * 2, n[1] * 2);
        let mut keep = vec![1.0f32; sw * sh];
        let mut taken = vec![[0.0f32; 2]; sw * sh];
        let pass = luminance(proto.sheet_pass()).clamp(0.0, 1.0);
        let inv = 2.0 / cell;
        let rise = key.y.max(1.0e-3);
        proto.each_triangle(&mut |corners, sheet| {
            let w = corners.map(|c| inst.to_world(c));
            let s = w.map(|p| [(p.dot(across.0) - origin[0]) * inv - 0.5, (p.dot(across.1) - origin[1]) * inv - 0.5]);
            let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
            if !(area.abs() > 1.0e-9) {
                return;
            }
            let x0 = s.iter().fold(f32::INFINITY, |m, p| m.min(p[0])).ceil().max(0.0) as usize;
            let y0 = s.iter().fold(f32::INFINITY, |m, p| m.min(p[1])).ceil().max(0.0) as usize;
            let x1 = (s.iter().fold(f32::NEG_INFINITY, |m, p| m.max(p[0])).floor() as i64).min(sw as i64 - 1);
            let y1 = (s.iter().fold(f32::NEG_INFINITY, |m, p| m.max(p[1])).floor() as i64).min(sh as i64 - 1);
            if x1 < x0 as i64 || y1 < y0 as i64 {
                return;
            }
            let inv_area = 1.0 / area;
            for y in y0..=y1 as usize {
                for x in x0..=x1 as usize {
                    let (px, py) = (x as f32, y as f32);
                    let edge = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]) * (py - a[1]) - (px - a[0]) * (b[1] - a[1])) * inv_area;
                    let (l0, l1, l2) = (edge(s[1], s[2]), edge(s[2], s[0]), edge(s[0], s[1]));
                    if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                        continue;
                    }
                    // (a part under the ground, a root or the buried half of a husk, takes nothing off it)
                    let p = w[0] * l0 + w[1] * l1 + w[2] * l2;
                    let over = p.y - ground(p.x, p.z);
                    if !(over > 0.0) {
                        continue;
                    }
                    let k = y * sw + x;
                    let off = if sheet { 1.0 - pass } else { 1.0 };
                    keep[k] *= 1.0 - off;
                    taken[k][0] += off;
                    taken[k][1] += off * over / rise;
                }
            }
        });
        let mut cells = vec![[0.0f32; 2]; n[0] * n[1]];
        for y in 0..n[1] {
            for x in 0..n[0] {
                let (mut o, mut weight, mut run) = (0.0f32, 0.0f32, 0.0f32);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let k = (y * 2 + dy) * sw + x * 2 + dx;
                    o += 0.25 * (1.0 - keep[k]);
                    weight += taken[k][0];
                    run += taken[k][1];
                }
                if o > 0.0 && weight > 0.0 {
                    cells[y * n[0] + x] = [o, o * run / weight];
                }
            }
        }
        SunMap::from_cells(origin, cell, n, cells)
    }

    /// The map of `cells` (`n` from `origin`, `cell` wide: each the share taken off and that share times its run) with
    /// its coarser levels, each cell the mean of the four under it, down to a few cells a side; None where it takes
    /// nothing off.
    fn from_cells(origin: [f32; 2], cell: f32, n: [usize; 2], cells: Vec<[f32; 2]>) -> Option<SunMap> {
        let far = cells.iter().filter(|c| c[0] > 0.0).fold(0.0f32, |m, c| m.max(c[1] / c[0]));
        if !(far > 0.0) {
            return None;
        }
        let quantised = |cells: &[[f32; 2]]| -> Vec<[u16; 2]> { cells.iter().map(|c| [(c[0] * FULL).round() as u16, (c[1] / far * FULL).round() as u16]).collect() };
        let mut levels = vec![(n, quantised(&cells))];
        let (mut nn, mut below) = (n, cells);
        while nn[0] > 2 || nn[1] > 2 {
            let up = [nn[0].div_ceil(2), nn[1].div_ceil(2)];
            let mut level = vec![[0.0f32; 2]; up[0] * up[1]];
            for y in 0..nn[1] {
                for x in 0..nn[0] {
                    let (c, to) = (below[y * nn[0] + x], &mut level[y / 2 * up[0] + x / 2]);
                    to[0] += 0.25 * c[0];
                    to[1] += 0.25 * c[1];
                }
            }
            levels.push((up, quantised(&level)));
            (nn, below) = (up, level);
        }
        Some(SunMap { lo: origin, cell, levels, far })
    }

    /// The share taken off and that share times the run, at `q` (the plane, from the map's corner) bilinearly from
    /// level `l` (none outside).
    fn at(&self, l: usize, q: [f32; 2]) -> [f32; 2] {
        let (n, cells) = (&self.levels[l].0, &self.levels[l].1);
        let c = self.cell * (1u32 << l) as f32;
        let (fx, fy) = (q[0] / c - 0.5, q[1] / c - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (ax, ay) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let scale = [1.0 / FULL, self.far / FULL];
        let read = |x: i64, y: i64| if x >= 0 && y >= 0 && (x as usize) < n[0] && (y as usize) < n[1] { cells[y as usize * n[0] + x as usize].map(|v| v as f32) } else { [0.0; 2] };
        let (a, b, c2, d) = (read(x0, y0), read(x0 + 1, y0), read(x0, y0 + 1), read(x0 + 1, y0 + 1));
        [0, 1].map(|k| ((a[k] * (1.0 - ax) + b[k] * ax) * (1.0 - ay) + (c2[k] * (1.0 - ax) + d[k] * ax) * ay) * scale[k])
    }

    /// The share taken off and that share times the run, averaged over a square of half-side `r` round `q`: four
    /// bilinear reads at its quarter points from the level whose cells are half as wide (between two levels, both
    /// mixed), so the four reach over the square and no farther.
    fn box_mean(&self, q: [f32; 2], r: f32) -> [f32; 2] {
        let top = self.levels.len() - 1;
        let level = (0.5 * r / self.cell).max(1.0).log2().min(top as f32);
        let (l0, mix) = (level.floor() as usize, level.fract());
        let h = 0.5 * r;
        let four = |l: usize| {
            let mut s = [0.0f32; 2];
            for (dx, dy) in [(-h, -h), (h, -h), (-h, h), (h, h)] {
                let v = self.at(l, [q[0] + dx, q[1] + dy]);
                s[0] += 0.25 * v[0];
                s[1] += 0.25 * v[1];
            }
            s
        };
        let a = four(l0);
        if mix > 1.0e-3 && l0 < top {
            let b = four(l0 + 1);
            [a[0] + (b[0] - a[0]) * mix, a[1] + (b[1] - a[1]) * mix]
        } else {
            a
        }
    }

    /// The share of the key's light kept at `p` (the plane) for a disc `spread` wide and a footprint of half-extents
    /// `long` (a vector) and `short` (a length): the occluders' run round it, then the mean over the penumbra it makes
    /// (and the footprint's width), a few times along the footprint's length.
    fn kept(&self, p: [f32; 2], long: [f32; 2], short: f32, spread: f32) -> f32 {
        let q = [p[0] - self.lo[0], p[1] - self.lo[1]];
        let n = self.levels[0].0;
        let ll = (long[0] * long[0] + long[1] * long[1]).sqrt();
        let reach = ll + short + spread * self.far + self.cell;
        if q[0] < -reach || q[1] < -reach || q[0] > n[0] as f32 * self.cell + reach || q[1] > n[1] as f32 * self.cell + reach {
            return 1.0;
        }
        // what stands over the ground round the point, and how far along the key it stands, on the whole
        let [o, run] = self.box_mean(q, ll.max(short) + spread * self.far);
        if !(o > 1.0e-5) {
            return 1.0;
        }
        self.spread_over(q, long, ll, (spread * run / o).max(short).max(0.25 * self.cell))
    }

    /// The share of the key's light kept over squares of half-side `r` round `q` (the map's corner) and along the
    /// footprint's longer half-extent `long` (`ll` long), a few of them, side by side over its whole length (wider than
    /// `r` where TAPS_MOST of that would not reach its ends).
    fn spread_over(&self, q: [f32; 2], long: [f32; 2], ll: f32, r: f32) -> f32 {
        let taps = ((ll / r).ceil() as usize).clamp(1, TAPS_MOST);
        let r = r.max(ll / taps as f32);
        let mut off = 0.0f32;
        for j in 0..taps {
            let t = if taps == 1 { 0.0 } else { 2.0 * (j as f32 + 0.5) / taps as f32 - 1.0 };
            off += self.box_mean([q[0] + long[0] * t, q[1] + long[1] * t], r)[0];
        }
        (1.0 - off / taps as f32).clamp(0.0, 1.0)
    }
}

/// The share of the sky a scene hides from the ground round it (`GroundSky` in the module's notes): a grid over the
/// ground (x, z) from `lo`, `cell` wide at the finest level, each level twice as coarse; and the things too small for
/// it, looked at exactly.
pub struct GroundSky {
    held: bool,
    lo: [f32; 2],
    cell: f32,
    levels: Vec<([usize; 2], Vec<f32>)>,
    small: Vec<u32>,
}

impl std::fmt::Debug for GroundSky {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroundSky").field("cell", &self.cell).field("cells", &self.levels.first().map_or(0, |l| l.1.len())).field("small", &self.small.len()).finish()
    }
}

impl GroundSky {
    /// The sky `scene` hides from its ground, coarser when `held` (a drag's step that moved a thing: made again at
    /// each such step), its volume's slices and the ground's rows over `run`'s workers; None once `cancelled`.
    pub fn new(scene: &MeshScene, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<GroundSky> {
        let count = scene.instances().len();
        let height = |i: usize| {
            let (lo, hi) = scene.instance_box(i);
            hi.y - lo.y
        };
        let small: Vec<u32> = (0..count).filter(|&i| height(i) < SKY_SMALL_M).map(|i| i as u32).collect();
        let big: Vec<usize> = (0..count).filter(|&i| height(i) >= SKY_SMALL_M).collect();
        let none = GroundSky { held, lo: [0.0; 2], cell: 1.0, levels: Vec::new(), small: small.clone() };
        if big.is_empty() {
            return Some(none);
        }
        let (mut lo, mut hi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        for &i in &big {
            let (a, b) = scene.instance_box(i);
            lo = Vec3f::min_componentwise(lo, a);
            hi = Vec3f::max_componentwise(hi, b);
        }
        let clip = |v: f32| v.clamp(-SKY_REACH_M, SKY_REACH_M);
        (lo.x, lo.z, hi.x, hi.z) = (clip(lo.x), clip(lo.z), clip(hi.x), clip(hi.z));
        if !(hi.x > lo.x && hi.z > lo.z && hi.y > lo.y) {
            return Some(none);
        }
        // the volume: cells SKY_VOXEL_M wide, coarser while there would be too many
        let mut vox = SKY_VOXEL_M * if held { SKY_HELD_COARSER } else { 1.0 };
        let dims = |vox: f32| [hi.x - lo.x, hi.y - lo.y, hi.z - lo.z].map(|e| (e / vox).ceil() as usize + 2);
        while dims(vox).iter().product::<usize>() > SKY_VOXELS_MOST {
            vox *= 1.25;
        }
        let n = dims(vox);
        let min = lo - Vec3f::all(vox);
        // each prototype's solid parts by their area in a grid of its own frame (the light a face of that area across a
        // cell of leaves would take: half of it), a prototype a worker
        let used: Vec<bool> = {
            let mut used = vec![false; scene.prototypes().len()];
            for &i in &big {
                used[scene.instances()[i].prototype as usize] = true;
            }
            used
        };
        let solids: Vec<OnceLock<Option<SolidGrid>>> = used.iter().map(|_| OnceLock::new()).collect();
        run(used.len(), &|k| {
            if used[k] {
                let _ = solids[k].set(SolidGrid::new(&scene.prototypes()[k], vox));
            }
        });
        if cancelled() {
            return None;
        }
        let solids: Vec<Option<SolidGrid>> = solids.into_iter().enumerate().map(|(k, done)| done.into_inner().unwrap_or_else(|| if used[k] { SolidGrid::new(&scene.prototypes()[k], vox) } else { None })).collect();
        // each slice (z) a worker: every instance whose box crosses it, its leaf grid and its solid grid at the volume's
        // cell
        let slice = |z: usize| -> Vec<f32> {
            let mut out = vec![0.0f32; n[0] * n[1]];
            let zc = min.z + (z as f32 + 0.5) * vox;
            for &i in &big {
                let (a, b) = scene.instance_box(i);
                if zc < a.z || zc > b.z {
                    continue;
                }
                let inst = &scene.instances()[i];
                let proto = &scene.prototypes()[inst.prototype as usize];
                let (leafy, solid) = (scene.has_sheets(i), solids[inst.prototype as usize].as_ref());
                if !leafy && solid.is_none() {
                    continue;
                }
                let (x0, x1) = (((a.x - min.x) / vox).floor().max(0.0) as usize, (((b.x - min.x) / vox).ceil() as usize).min(n[0]));
                let (y0, y1) = (((a.y - min.y) / vox).floor().max(0.0) as usize, (((b.y - min.y) / vox).ceil() as usize).min(n[1]));
                let size = inst.size().max(1.0e-6);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let l = inst.to_local(vec3f(min.x + (x as f32 + 0.5) * vox, min.y + (y as f32 + 0.5) * vox, zc));
                        let mut sigma = if leafy { proto.leaf_sigma(l, vox / size) } else { 0.0 };
                        if let Some(solid) = solid {
                            sigma += solid.at(l);
                        }
                        out[y * n[0] + x] += sigma / size;
                    }
                }
            }
            out
        };
        let slices: Vec<OnceLock<Vec<f32>>> = (0..n[2]).map(|_| OnceLock::new()).collect();
        run(n[2], &|z| {
            let _ = slices[z].set(slice(z));
        });
        let mut volume = Vec::with_capacity(n[0] * n[1] * n[2]);
        for (z, done) in slices.into_iter().enumerate() {
            match done.into_inner() {
                Some(s) => volume.extend(s),
                None if cancelled() => return None,
                None => volume.extend(slice(z)),
            }
        }
        let inv = 1.0 / vox;
        // the ground round it: as far out as the scene is tall, a row a worker; each cell's cosine-spread looks marched
        // through the volume (a step of half a cell, longer farther out, where the sky's light spreads)
        let reach = hi.y - lo.y;
        let (gx0, gz0) = (clip(lo.x - reach), clip(lo.z - reach));
        let gn = [((clip(hi.x + reach) - gx0) / vox).ceil() as usize + 1, ((clip(hi.z + reach) - gz0) / vox).ceil() as usize + 1];
        let looks = sky_looks();
        let vmax = min + vec3f(n[0] as f32, n[1] as f32, n[2] as f32) * vox;
        let sample = |p: Vec3f| -> f32 {
            let f = (p - min) * inv - Vec3f::all(0.5);
            let (ix, iy, iz) = (f.x.floor(), f.y.floor(), f.z.floor());
            if ix < 0.0 || iy < 0.0 || iz < 0.0 || ix as usize + 1 >= n[0] || iy as usize + 1 >= n[1] || iz as usize + 1 >= n[2] {
                return 0.0;
            }
            let (fx, fy, fz) = (f.x - ix, f.y - iy, f.z - iz);
            let (x, y, z) = (ix as usize, iy as usize, iz as usize);
            let at = |dx: usize, dy: usize, dz: usize| volume[((z + dz) * n[1] + y + dy) * n[0] + x + dx];
            let row = |dy: usize, dz: usize| at(0, dy, dz) * (1.0 - fx) + at(1, dy, dz) * fx;
            (row(0, 0) * (1.0 - fy) + row(1, 0) * fy) * (1.0 - fz) + (row(0, 1) * (1.0 - fy) + row(1, 1) * fy) * fz
        };
        let row = |z: usize| -> Vec<f32> {
            let pz = gz0 + (z as f32 + 0.5) * vox;
            (0..gn[0])
                .map(|x| {
                    let px = gx0 + (x as f32 + 0.5) * vox;
                    let g = vec3f(px, scene.ground_y(px, pz) + 0.02, pz);
                    let mut open = 0.0f32;
                    for d in &looks {
                        // (where the look leaves the volume's box)
                        let mut end = f32::INFINITY;
                        for (o, dd, a, b) in [(g.x, d.x, min.x, vmax.x), (g.y, d.y, min.y, vmax.y), (g.z, d.z, min.z, vmax.z)] {
                            if dd.abs() > 1.0e-6 {
                                end = end.min(((if dd > 0.0 { b } else { a }) - o) / dd);
                            }
                        }
                        let (mut t, mut tau) = (0.5 * vox, 0.0f32);
                        while t < end && tau < SKY_DEPTH_MOST {
                            let step = 0.5 * vox + 0.08 * t;
                            tau += sample(g + *d * (t + 0.5 * step)) * step;
                            t += step;
                        }
                        open += (-tau).exp();
                    }
                    1.0 - open / SKY_LOOKS as f32
                })
                .collect()
        };
        let rows: Vec<OnceLock<Vec<f32>>> = (0..gn[1]).map(|_| OnceLock::new()).collect();
        run(gn[1], &|z| {
            let _ = rows[z].set(row(z));
        });
        let mut cells = Vec::with_capacity(gn[0] * gn[1]);
        for (z, done) in rows.into_iter().enumerate() {
            match done.into_inner() {
                Some(r) => cells.extend(r),
                None if cancelled() => return None,
                None => cells.extend(row(z)),
            }
        }
        let mut levels = vec![(gn, cells)];
        while let Some((nn, below)) = levels.last().filter(|(nn, _)| nn[0] > 2 || nn[1] > 2) {
            let up = [nn[0].div_ceil(2), nn[1].div_ceil(2)];
            let mut level = vec![0.0f32; up[0] * up[1]];
            for y in 0..nn[1] {
                for x in 0..nn[0] {
                    level[y / 2 * up[0] + x / 2] += 0.25 * below[y * nn[0] + x];
                }
            }
            levels.push((up, level));
        }
        Some(GroundSky { held, lo: [gx0, gz0], cell: vox, levels, small })
    }

    /// Whether it was made coarse, for a held bake.
    pub fn held(&self) -> bool {
        self.held
    }

    /// The share of the sky hidden from the ground point `g` (`up` its normal) by `scene` (the one it was made from),
    /// read over a footprint `wide` metres: the grid's, and the things too small for it near `g` looked at exactly; and
    /// of it the share the grid's things hide where the small ones leave the sky open (what `SunMaps::glow` lights: a
    /// small thing's underside over the sand is in its own shade).
    pub fn hidden(&self, scene: &MeshScene, g: Vec3f, up: Vec3f, wide: f32) -> (f32, f32) {
        let big = self.at(g.x, g.z, wide).clamp(0.0, 1.0);
        let mut kept = 1.0 - big;
        let mut small_kept = 1.0f32;
        if !self.small.is_empty() {
            // (the small things whose box lies within SKY_SMALL_REACH times its own height of the point, and how far
            // the nearest is in shares of that)
            let apart = |lo: Vec3f, hi: Vec3f| {
                let inside = vec3f(g.x.clamp(lo.x, hi.x), g.y.clamp(lo.y, hi.y), g.z.clamp(lo.z, hi.z));
                (inside - g).length() / (SKY_SMALL_REACH * (hi.y - lo.y).clamp(0.0, SKY_SMALL_M))
            };
            let mut among: Vec<u32> = Vec::new();
            let mut nearest = 1.0f32;
            scene.instances_where(&|lo, hi| apart(lo, hi) < 1.0, &mut |i| {
                let (lo, hi) = scene.instance_box(i);
                if hi.y - lo.y < SKY_SMALL_M {
                    among.push(i as u32);
                    nearest = nearest.min(apart(lo, hi));
                }
            });
            if !among.is_empty() {
                // (what they hide, in full within their own height, fading out to none at the reach's end)
                let fade = ((1.0 - nearest) * 1.5).clamp(0.0, 1.0);
                let fade = fade * fade * (3.0 - 2.0 * fade);
                let (tx, tz) = {
                    let a = if up.x.abs() > 0.9 { vec3f(0.0, 0.0, 1.0) } else { vec3f(1.0, 0.0, 0.0) };
                    let t = Vec3f::cross(a, up).normalize();
                    (t, Vec3f::cross(up, t))
                };
                let lift = up * 0.004;
                let open: f32 = sky_looks().iter().map(|d| scene.transmit_among(g + lift, tx * d.x + up * d.y + tz * d.z, &among)).sum();
                small_kept = 1.0 - fade * (1.0 - open / SKY_LOOKS as f32);
                kept *= small_kept;
            }
        }
        ((1.0 - kept).clamp(0.0, 1.0), big * small_kept.clamp(0.0, 1.0))
    }

    /// The grid's share at (x, z) over a footprint `wide` metres (none outside it).
    fn at(&self, x: f32, z: f32, wide: f32) -> f32 {
        if self.levels.is_empty() {
            return 0.0;
        }
        let top = self.levels.len() - 1;
        let level = (wide / self.cell).max(1.0).log2().min(top as f32);
        let (l0, mix) = (level.floor() as usize, level.fract());
        let read = |l: usize| {
            let (n, cells) = (&self.levels[l].0, &self.levels[l].1);
            let c = self.cell * (1u32 << l) as f32;
            let (fx, fz) = ((x - self.lo[0]) / c - 0.5, (z - self.lo[1]) / c - 0.5);
            let (x0, z0) = (fx.floor(), fz.floor());
            let (ax, az) = (fx - x0, fz - z0);
            let at = |i: i64, j: i64| if i >= 0 && j >= 0 && (i as usize) < n[0] && (j as usize) < n[1] { cells[j as usize * n[0] + i as usize] } else { 0.0 };
            let (i, j) = (x0 as i64, z0 as i64);
            (at(i, j) * (1.0 - ax) + at(i + 1, j) * ax) * (1.0 - az) + (at(i, j + 1) * (1.0 - ax) + at(i + 1, j + 1) * ax) * az
        };
        let a = read(l0);
        if mix > 1.0e-3 && l0 < top { a + (read(l0 + 1) - a) * mix } else { a }
    }
}

/// A prototype's solid parts as a volume in its own frame (`GroundSky`): per cell the light a face of their area would
/// take of a look through it (half its area over the cell's volume), splatted at points spread over each triangle.
struct SolidGrid {
    min: Vec3f,
    cell: f32,
    n: [usize; 3],
    sigma: Vec<f32>,
}

impl SolidGrid {
    /// The solid triangles of `proto` in cells `cell` wide (None without any).
    fn new(proto: &super::mesh_scene::Prototype, cell: f32) -> Option<SolidGrid> {
        let mut tris: Vec<[Vec3f; 3]> = Vec::new();
        proto.each_triangle(&mut |corners, sheet| {
            if !sheet {
                tris.push(corners);
            }
        });
        if tris.is_empty() {
            return None;
        }
        let (mut lo, mut hi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        for t in &tris {
            for &p in t {
                lo = Vec3f::min_componentwise(lo, p);
                hi = Vec3f::max_componentwise(hi, p);
            }
        }
        let min = lo - Vec3f::all(cell);
        let n = [hi.x - lo.x, hi.y - lo.y, hi.z - lo.z].map(|e| (e / cell).ceil() as usize + 3);
        let mut sigma = vec![0.0f32; n[0] * n[1] * n[2]];
        let inv = 1.0 / cell;
        let per = 0.5 / (cell * cell * cell);
        for w in &tris {
            let area = 0.5 * Vec3f::cross(w[1] - w[0], w[2] - w[0]).length();
            if !(area > 0.0) {
                continue;
            }
            let k = ((area * inv * inv * 4.0).ceil() as usize).max(1);
            let share = area * per / k as f32;
            for s in 0..k {
                let (mut u, mut v) = (((s as f32 + 0.5) * 0.754_877_7).fract(), ((s as f32 + 0.5) * 0.569_840_3).fract());
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let f = (w[0] + (w[1] - w[0]) * u + (w[2] - w[0]) * v - min) * inv - Vec3f::all(0.5);
                let (ix, iy, iz) = (f.x.floor(), f.y.floor(), f.z.floor());
                let (fx, fy, fz) = (f.x - ix, f.y - iy, f.z - iz);
                for c in 0..8 {
                    let (dx, dy, dz) = (c & 1, c >> 1 & 1, c >> 2 & 1);
                    let (x, y, z) = (ix as i64 + dx as i64, iy as i64 + dy as i64, iz as i64 + dz as i64);
                    if x < 0 || y < 0 || z < 0 || x >= n[0] as i64 || y >= n[1] as i64 || z >= n[2] as i64 {
                        continue;
                    }
                    let wt = (if dx == 1 { fx } else { 1.0 - fx }) * (if dy == 1 { fy } else { 1.0 - fy }) * (if dz == 1 { fz } else { 1.0 - fz });
                    sigma[(z as usize * n[1] + y as usize) * n[0] + x as usize] += wt * share;
                }
            }
        }
        Some(SolidGrid { min, cell, n, sigma })
    }

    /// Its value at `p` (its frame), trilinear; none outside.
    fn at(&self, p: Vec3f) -> f32 {
        let f = (p - self.min) * (1.0 / self.cell) - Vec3f::all(0.5);
        let (ix, iy, iz) = (f.x.floor(), f.y.floor(), f.z.floor());
        if ix < 0.0 || iy < 0.0 || iz < 0.0 || ix as usize + 1 >= self.n[0] || iy as usize + 1 >= self.n[1] || iz as usize + 1 >= self.n[2] {
            return 0.0;
        }
        let (fx, fy, fz) = (f.x - ix, f.y - iy, f.z - iz);
        let (x, y, z) = (ix as usize, iy as usize, iz as usize);
        let n = self.n;
        let at = |dx: usize, dy: usize, dz: usize| self.sigma[((z + dz) * n[1] + y + dy) * n[0] + x + dx];
        let row = |dy: usize, dz: usize| at(0, dy, dz) * (1.0 - fx) + at(1, dy, dz) * fx;
        (row(0, 0) * (1.0 - fy) + row(1, 0) * fy) * (1.0 - fz) + (row(0, 1) * (1.0 - fy) + row(1, 1) * fy) * fz
    }
}
