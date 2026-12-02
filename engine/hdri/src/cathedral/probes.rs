//! The nave's bounced light (plan hdri-cathedral, stage 1): light probes, filled once when the light is built and
//! read per texel.
//!
//! Each space has its own grid of probes, so light never leaks through a wall: the nave's (four across, every 3 m
//! up to under the vault, three a bay), and each aisle's (three across, four up under its vault). A probe holds the
//! light arriving at it as an ambient cube: the irradiance on the six faces of a cube round it (RGB), which a surface
//! reads by its normal's squared components. That is enough for the soft, slowly turning light of a bounce, never
//! negative, and a face counts only the light in front of it (the mean of first-order harmonics counts the light
//! behind a surface too, which brightened the floor round a pool). It is filled from `RAYS` rays cast through the
//! nave once (`trace`): each hit's stone and its direct light (the sun and the windows), lit again in each further
//! pass with the last pass's bounce read there: several bounces from one set of casts (light.rs). A probe inside
//! stone is left out of every lookup.
//!
//! A lookup (`at`) finds the space of the air in front of the surface, weighs the eight probes round it by distance
//! and by facing (a probe behind the surface counts little) and reads their blended cube on the surface's normal.
//! In the arcade wall's thickness (a pier's sides, an arch's soffit) the nave's grid and the aisle's are blended
//! across the wall, so no line runs down the wall's middle. Probes hold only bounced light: the windows' own light
//! and the sun's are each point's own (windows.rs, the sun's exact ray), so glass seen by a probe ray counts as dark.
//!
//! Cost: a lookup is eight weights and a cube's read, about 0.1 us. The build is `RAYS` casts and shadings per
//! probe, about 1,000 probes for six bays, and a cheap pass a bounce over what they met, spread over the caller's
//! workers by `run`.

use makepad_draw::*;
use std::sync::Mutex;

use super::nave::Nave;
use super::windows::{Place, Windows};

/// The directions each probe gathers (an even spherical Fibonacci set).
pub const RAYS: usize = 64;

/// The cube's faces: +x, -x, +y, -y, +z, -z.
type Cube = [Vec3f; 6];

/// What a probe's ray met: where, facing which way, the stone's albedo over pi (zero for glass or nothing) and its
/// direct light in two parts: the sky's through the windows (`direct`) and the sun's per unit of its irradiance, by
/// channel (`sun`: its pool and what the glass scatters of it), so the bounce of each is filled apart and a change
/// of the sun's strength or colour only rescales its part (light.rs `Lighting::sun_to`). The windows' light in both
/// already carries the hit's contact shadow, as the view gives it; `open` is that shadow, which the bounce read there
/// takes too (light.rs `shade`: the room's light times its contact), so the stone sends on the light the view shows on
/// it and not the open stone's from every hollow and moulding.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub p: Vec3f,
    pub n: Vec3f,
    pub albedo: Vec3f,
    pub direct: Vec3f,
    pub sun: Vec3f,
    pub open: f32,
}

/// One space's probes on a box grid from `lo`, `step` apart, `n` of them along x, y and z; each probe's cube and
/// whether it lies in the air.
#[derive(Clone, Debug)]
struct Grid {
    lo: Vec3f,
    step: Vec3f,
    n: [usize; 3],
    cube: Vec<Cube>,
    air: Vec<bool>,
}

fn mul3(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The irradiance a cube gives a surface facing `n`.
fn read(c: &Cube, n: Vec3f) -> Vec3f {
    let x = if n.x >= 0.0 { c[0] } else { c[1] };
    let y = if n.y >= 0.0 { c[2] } else { c[3] };
    let z = if n.z >= 0.0 { c[4] } else { c[5] };
    x * (n.x * n.x) + y * (n.y * n.y) + z * (n.z * n.z)
}

impl Grid {
    fn new(nave: &Nave, lo: Vec3f, hi: Vec3f, n: [usize; 3]) -> Grid {
        let span = |a: f32, b: f32, k: usize| if k > 1 { (b - a) / (k - 1) as f32 } else { 0.0 };
        let step = vec3f(span(lo.x, hi.x, n[0]), span(lo.y, hi.y, n[1]), span(lo.z, hi.z, n[2]));
        let count = n[0] * n[1] * n[2];
        let mut g = Grid { lo, step, n, cube: vec![[Vec3f::default(); 6]; count], air: vec![false; count] };
        for i in 0..count {
            g.air[i] = nave.field(g.pos(i)) > 0.15;
        }
        g
    }

    /// The probe `i`'s place (x fastest, z slowest).
    fn pos(&self, i: usize) -> Vec3f {
        let (ix, iy, iz) = (i % self.n[0], (i / self.n[0]) % self.n[1], i / (self.n[0] * self.n[1]));
        self.lo + vec3f(self.step.x * ix as f32, self.step.y * iy as f32, self.step.z * iz as f32)
    }

    /// The irradiance on a surface at `p` facing `n` from the probes round it.
    fn at(&self, p: Vec3f, n: Vec3f) -> Vec3f {
        let cell = |v: f32, lo: f32, step: f32, k: usize| -> (usize, f32) {
            if k < 2 || step <= 0.0 {
                return (0, 0.0);
            }
            let f = ((v - lo) / step).clamp(0.0, (k - 1) as f32 - 1.0e-4);
            (f.floor() as usize, f.fract())
        };
        let (ix, fx) = cell(p.x, self.lo.x, self.step.x, self.n[0]);
        let (iy, fy) = cell(p.y, self.lo.y, self.step.y, self.n[1]);
        let (iz, fz) = cell(p.z, self.lo.z, self.step.z, self.n[2]);
        // a surface facing `n` reads three of a cube's six faces (`read`): only those are blended
        let faces = [if n.x >= 0.0 { 0 } else { 1 }, if n.y >= 0.0 { 2 } else { 3 }, if n.z >= 0.0 { 4 } else { 5 }];
        let mut acc = [Vec3f::default(); 6];
        let mut wsum = 0.0f32;
        for c in 0..8usize {
            let (bx, by, bz) = (c & 1, (c >> 1) & 1, (c >> 2) & 1);
            let (jx, jy, jz) = ((ix + bx).min(self.n[0] - 1), (iy + by).min(self.n[1] - 1), (iz + bz).min(self.n[2] - 1));
            let i = (jz * self.n[1] + jy) * self.n[0] + jx;
            if !self.air[i] {
                continue;
            }
            let tri = (if bx == 1 { fx } else { 1.0 - fx }) * (if by == 1 { fy } else { 1.0 - fy }) * (if bz == 1 { fz } else { 1.0 - fz });
            // a probe behind the surface sees the other side of what the surface faces: it counts little (its place
            // as `pos` gives it, from its row numbers without dividing them out of its index)
            let v = self.lo + vec3f(self.step.x * jx as f32, self.step.y * jy as f32, self.step.z * jz as f32) - p;
            let len = v.length();
            let facing = if len > 1.0e-4 { 0.5 * (v.dot(n) / len + 1.0) } else { 1.0 };
            let w = tri * (facing * facing + 0.05);
            let cube = &self.cube[i];
            for f in faces {
                acc[f] += cube[f] * w;
            }
            wsum += w;
        }
        if wsum <= 1.0e-6 {
            return Vec3f::default();
        }
        read(&acc, n) * (1.0 / wsum)
    }
}

/// The nave's probes: the nave's grid and each aisle's.
#[derive(Clone, Debug)]
pub struct Probes {
    grids: [Grid; 3],
}

/// The `i`-th of `RAYS` even directions on the sphere.
fn direction(i: usize) -> Vec3f {
    let y = 1.0 - (2.0 * i as f32 + 1.0) / RAYS as f32;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let phi = 2.399_963 * i as f32;
    vec3f(r * phi.cos(), y, r * phi.sin())
}

impl Probes {
    /// The grids of `nave`'s spaces, dark.
    pub fn layout(nave: &Nave) -> Probes {
        Self::layout_fine(nave, 1)
    }

    /// The grids `layout` lays out with `fine` times as many probes each way (but the first and last of each row, at
    /// the same places): for light that turns faster than the bounce does.
    pub fn layout_fine(nave: &Nave, fine: usize) -> Probes {
        let f = |n: usize| (n - 1) * fine.max(1) + 1;
        let nz = f(3 * nave.bays as usize);
        let (z0, z1) = (0.6, nave.length - 0.6);
        let inner = nave.face - 0.6;
        let nave_grid = Grid::new(nave, vec3f(-inner, 0.8, z0), vec3f(inner, nave.vault.crown - 1.5, z1), [f(4), f(9), nz]);
        let aisle = |sigma: f32| {
            let (a, b) = (sigma * (nave.aisle_face + 0.6), sigma * (nave.outer - 0.6));
            Grid::new(nave, vec3f(a.min(b), 0.8, z0), vec3f(a.max(b), nave.aisle_vault.crown - 1.2, z1), [f(3), f(4), nz])
        };
        Probes { grids: [nave_grid, aisle(-1.0), aisle(1.0)] }
    }

    /// How many probes there are.
    pub fn count(&self) -> usize {
        self.grids.iter().map(|g| g.cube.len()).sum()
    }

    /// Every slice of the grids across the nave (a grid's probes at one z), with the index of its first probe among
    /// all of them: the unit `trace` and `fill` hand to one call of `run`.
    fn slices(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        let mut first = 0;
        for (gi, g) in self.grids.iter().enumerate() {
            let per = g.n[0] * g.n[1];
            for iz in 0..g.n[2] {
                out.push((gi, iz, first));
                first += per;
            }
        }
        out
    }

    /// What every probe's rays meet, `seen(o, d)` for the ray from `o` along `d`: `RAYS` a probe, in the probes'
    /// order (a probe in stone meets nothing). `run(n, f)` must call f(i) for every i in 0..n (on the caller's
    /// workers); a slice a skipped call never traces meets nothing.
    pub fn trace(&self, seen: &(dyn Fn(Vec3f, Vec3f) -> Seen + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Vec<Seen> {
        let mut out = vec![Seen::default(); self.count() * RAYS];
        {
            let slices = self.slices();
            let mut parts = Vec::with_capacity(slices.len());
            let mut rest: &mut [Seen] = &mut out;
            for &(gi, _, _) in &slices {
                let g = &self.grids[gi];
                let (head, tail) = std::mem::take(&mut rest).split_at_mut(g.n[0] * g.n[1] * RAYS);
                parts.push(Mutex::new(head));
                rest = tail;
            }
            let job = |si: usize| {
                let (Some(&(gi, iz, _)), Some(part)) = (slices.get(si), parts.get(si)) else { return };
                let Ok(mut part) = part.lock() else { return };
                let g = &self.grids[gi];
                let per = g.n[0] * g.n[1];
                for j in 0..per {
                    let i = iz * per + j;
                    if !g.air[i] {
                        continue;
                    }
                    let o = g.pos(i);
                    for r in 0..RAYS {
                        part[j * RAYS + r] = seen(o, direction(r));
                    }
                }
            };
            run(slices.len(), &job);
        }
        out
    }

    /// These probes filled from what their rays met (`rays`, from `trace`): each hit's direct light as `direct` picks
    /// it (the sky's part or the sun's) and, when there is a `bounce`, that bounce read there. `run` as for `trace`; a
    /// probe a skipped call never fills stays dark.
    pub fn fill(&self, nave: &Nave, rays: &[Seen], direct: &(dyn Fn(&Seen) -> Vec3f + Sync), bounce: Option<&Probes>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Probes {
        let mut out = self.clone();
        let slices = self.slices();
        {
            let mut parts = Vec::with_capacity(slices.len());
            for g in out.grids.iter_mut() {
                let per = g.n[0] * g.n[1];
                for s in g.cube.chunks_mut(per) {
                    parts.push(Mutex::new(s));
                }
            }
            let job = |si: usize| {
                let (Some(&(gi, iz, first)), Some(part)) = (slices.get(si), parts.get(si)) else { return };
                let Ok(mut part) = part.lock() else { return };
                let g = &self.grids[gi];
                let per = g.n[0] * g.n[1];
                let solid = 4.0 * std::f32::consts::PI / RAYS as f32;
                for (j, cube) in part.iter_mut().enumerate() {
                    *cube = [Vec3f::default(); 6];
                    if !g.air[iz * per + j] {
                        continue;
                    }
                    let base = (first + j) * RAYS;
                    for r in 0..RAYS {
                        let Some(s) = rays.get(base + r) else { break };
                        if s.albedo.x + s.albedo.y + s.albedo.z <= 0.0 {
                            continue;
                        }
                        let e = direct(s) + bounce.map_or(Vec3f::default(), |b| b.at(nave, s.p, s.n) * s.open);
                        let l = mul3(s.albedo, e) * solid;
                        let d = direction(r);
                        for (f, w) in cube.iter_mut().zip([d.x, -d.x, d.y, -d.y, d.z, -d.z]) {
                            if w > 0.0 {
                                *f += l * w;
                            }
                        }
                    }
                }
            };
            run(slices.len(), &job);
        }
        out
    }

    /// These probes' grids filled directly, each probe with `f(its place, its space)`: the irradiance on its cube's
    /// faces (+x, -x, +y, -y, +z, -z). A light given everywhere by a formula (not gathered by rays) is carried on into
    /// the stone the grid's corners reach, so a surface whose nearest probes lie in the stone (a pocket of the vault
    /// over a window) reads that light carried on and not none: every probe is filled and counts as in the air.
    /// `run` as for `trace`; a probe a skipped call never fills stays dark.
    pub fn filled(&self, f: &(dyn Fn(Vec3f, Place) -> [Vec3f; 6] + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Probes {
        let mut out = self.clone();
        for g in out.grids.iter_mut() {
            g.air.iter_mut().for_each(|a| *a = true);
        }
        out.map(&|p, space, _| f(p, space), run)
    }

    /// `filled` for two lights at once: `f` gives both cubes at a probe, and each fills its own grid (the sky's part of
    /// a light and the sun's, worked out together where most of the work is shared).
    pub fn filled_two(&self, f: &(dyn Fn(Vec3f, Place) -> [[Vec3f; 6]; 2] + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> (Probes, Probes) {
        let mut out = [self.clone(), self.clone()];
        for o in out.iter_mut() {
            for g in o.grids.iter_mut() {
                g.air.iter_mut().for_each(|a| *a = true);
            }
        }
        let slices = self.slices();
        {
            let [a, b] = &mut out;
            let mut parts = Vec::with_capacity(slices.len());
            for (ga, gb) in a.grids.iter_mut().zip(b.grids.iter_mut()) {
                let per = ga.n[0] * ga.n[1];
                for (sa, sb) in ga.cube.chunks_mut(per).zip(gb.cube.chunks_mut(per)) {
                    parts.push(Mutex::new((sa, sb)));
                }
            }
            let job = |si: usize| {
                let (Some(&(gi, iz, _)), Some(part)) = (slices.get(si), parts.get(si)) else { return };
                let Ok(mut part) = part.lock() else { return };
                let g = &self.grids[gi];
                let per = g.n[0] * g.n[1];
                let space = Self::space(gi);
                let (sa, sb) = &mut *part;
                for (j, (ca, cb)) in sa.iter_mut().zip(sb.iter_mut()).enumerate() {
                    [*ca, *cb] = f(g.pos(iz * per + j), space);
                }
            };
            run(slices.len(), &job);
        }
        let [a, b] = out;
        (a, b)
    }

    /// These probes plus `other`'s times `k` by channel (the same layout): the sky's part of the light and the sun's
    /// per unit of its irradiance, put together for a sun of irradiance `k`.
    pub fn sum(&self, other: &Probes, k: Vec3f) -> Probes {
        let mut out = self.clone();
        for (g, o) in out.grids.iter_mut().zip(&other.grids) {
            for (c, d) in g.cube.iter_mut().zip(&o.cube) {
                for (f, e) in c.iter_mut().zip(d) {
                    *f += mul3(*e, k);
                }
            }
        }
        out
    }

    /// The space a grid's probes lie in, by its number.
    fn space(gi: usize) -> Place {
        match gi {
            0 => Place::Nave,
            1 => Place::Aisle(-1.0),
            _ => Place::Aisle(1.0),
        }
    }

    /// These probes with `f(its place, its space)` added to each one's cube. `run` as for `trace`.
    pub fn plus(&self, f: &(dyn Fn(Vec3f, Place) -> [Vec3f; 6] + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Probes {
        self.map(
            &|p, space, c| {
                let add = f(p, space);
                [c[0] + add[0], c[1] + add[1], c[2] + add[2], c[3] + add[3], c[4] + add[4], c[5] + add[5]]
            },
            run,
        )
    }

    /// These probes with every probe's cube `f(its place, its space, its cube)`.
    fn map(&self, f: &(dyn Fn(Vec3f, Place, &Cube) -> Cube + Sync), run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Probes {
        let mut out = self.clone();
        let slices = self.slices();
        {
            let mut parts = Vec::with_capacity(slices.len());
            for g in out.grids.iter_mut() {
                let per = g.n[0] * g.n[1];
                for s in g.cube.chunks_mut(per) {
                    parts.push(Mutex::new(s));
                }
            }
            let job = |si: usize| {
                let (Some(&(gi, iz, _)), Some(part)) = (slices.get(si), parts.get(si)) else { return };
                let Ok(mut part) = part.lock() else { return };
                let g = &self.grids[gi];
                let per = g.n[0] * g.n[1];
                let space = Self::space(gi);
                for (j, cube) in part.iter_mut().enumerate() {
                    *cube = f(g.pos(iz * per + j), space, cube);
                }
            };
            run(slices.len(), &job);
        }
        out
    }

    /// The bounced light's irradiance on a surface at `p` facing `n`: the probes of the space in front of it (the
    /// gallery's passage reads the nave's, cut by its screen).
    pub fn at(&self, nave: &Nave, p: Vec3f, n: Vec3f) -> Vec3f {
        self.at_in(nave, Windows::place(nave, p + n * 0.3), p, n)
    }

    /// Whether `at_in` blends the nave's grid and an aisle's at `p` facing `n` in `place`: in the arcade wall's
    /// thickness.
    #[inline]
    pub fn blends(nave: &Nave, place: Place, p: Vec3f, n: Vec3f) -> bool {
        let x = (p.x + n.x * 0.3).abs();
        matches!(place, Place::Nave | Place::Aisle(_)) && x > nave.face && x < nave.aisle_face
    }

    /// The grid of the space `place` lies in or opens into alone, read at `p` facing `n`, with no blend across the
    /// arcade wall: for light a space's air sees only of its own (windows.rs `Windows::room_in`).
    pub fn at_own(&self, place: Place, p: Vec3f, n: Vec3f) -> Vec3f {
        match place {
            Place::Aisle(s) | Place::Reveal { aisle: true, sigma: s, .. } => self.grids[if s < 0.0 { 1 } else { 2 }].at(p, n),
            Place::Nave | Place::Passage(_) | Place::Reveal { aisle: false, .. } => self.grids[0].at(p, n),
        }
    }

    /// `at` for a point whose air (`place` of `p + 0.3 n`) is known. In the arcade wall's thickness the nave's grid
    /// and the aisle's on that side are blended across it.
    pub fn at_in(&self, nave: &Nave, place: Place, p: Vec3f, n: Vec3f) -> Vec3f {
        let aisle = |s: f32| &self.grids[if s < 0.0 { 1 } else { 2 }];
        match place {
            Place::Nave | Place::Aisle(_) => {
                let x = (p.x + n.x * 0.3).abs();
                let s = if p.x < 0.0 { -1.0 } else { 1.0 };
                let across = smooth01((x - nave.face) / (nave.aisle_face - nave.face));
                if across <= 0.0 {
                    self.grids[0].at(p, n)
                } else if across >= 1.0 {
                    aisle(s).at(p, n)
                } else {
                    let (a, b) = (self.grids[0].at(p, n), aisle(s).at(p, n));
                    a + (b - a) * across
                }
            }
            Place::Reveal { aisle: false, .. } => self.grids[0].at(p, n),
            Place::Passage(_) => self.grids[0].at(p, n) * nave.passage_open,
            Place::Reveal { aisle: true, sigma: s, .. } => aisle(s).at(p, n),
        }
    }
}
