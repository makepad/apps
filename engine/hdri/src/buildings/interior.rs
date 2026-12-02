//! The office kit's rooms behind the near offices' glass, as furniture boxes in an interior-mapped room.
//!
//! Once per process the office kit lays out its open floor, cubicles and bench desks at two seeds each
//! (`office::stuff::build`): six templates, each primitive over 8 cm below 2 m one box turned about the vertical in
//! its top's colour (`office::material::look`); lit monitors and pendants glow at night. The ceiling fittings light
//! floor and desks by a 0.5 m light map (the furniture's shadows), their faces by their glare cut-off (EN 12464-1:
//! a panel cos, a troffer or downlight cos^2, lumens held). A far room takes the templates' means (`Far`).
//!
//! A ray in a room (facade.rs `room_planes`) walks the template's 1 m cells and takes the nearest box before the
//! room's planes; the template repeats along a wider wing, offset and mirrored by the seed. At each chair a sitter
//! and a person standing, a torso and a head (`meet`'s `who`); a partition's frosted band a box, its clear glass left out.
use makepad_draw::*;

use super::lots::pick;
use crate::noise::hash3_u32;
use crate::office::material::{look, Mat};
use crate::patterns::h01;
use crate::office::scene::{Hit as OHit, Shape, What};
use crate::office::{stuff, Kind, Settings};

/// One kept piece: its middle, half sizes in its own frame, yaw (cosine, sine), albedo, and whether its sides glow
/// at night (a lit monitor) or its underside (a hung fitting's diffuser, at luminance `l`, scene units; 0 when off);
/// or a person (`glow` 3 seated, 4 standing) at chair `id`.
#[derive(Clone, Copy, Debug)]
struct Piece {
    c: Vec3f,
    h: Vec3f,
    yaw: (f32, f32),
    albedo: Vec3f,
    glow: u8,
    l: f32,
    id: u16,
}

/// A ceiling fitting: its middle (x, z), half sizes along x and z, its face's luminance (scene units; 0 off) as a
/// Lambert face of its lumens, its optics' cut-off `m` (its face's luminance cos^m off its axis: 1 a panel's or a linear
/// diffuser's, 2 a louvre troffer's or a downlight's).
#[derive(Clone, Copy, Debug)]
struct Fitting {
    x: f32,
    z: f32,
    hx: f32,
    hz: f32,
    l: f32,
    m: i32,
}

/// A fitting's face seen `c` (the cosine) off its axis, its lumens held: (m + 2) / 2 cos^m of its Lambert face's.
fn cut(m: i32, c: f32) -> f32 {
    0.5 * (m + 2) as f32 * c.clamp(0.0, 1.0).powi(m)
}

/// One office template.
pub struct Template {
    /// Its room: x along the window wall, y up, z in from the glass (m).
    pub size: Vec3f,
    pieces: Vec<Piece>,
    nx: usize,
    nz: usize,
    cell: f32,
    start: Vec<u32>,
    items: Vec<u32>,
    /// Each cell's top: the highest of its pieces (m).
    tops: Vec<f32>,
    /// The furniture's top (m).
    top: f32,
    fittings: Vec<Fitting>,
    /// The fittings' light (irradiance, scene units, for the lamps at their own luminance) at the floor and at desk
    /// height on a 0.5 m grid.
    map_nx: usize,
    map_nz: usize,
    floor_e: Vec<f32>,
    desk_e: Vec<f32>,
    /// The fittings' light on the back wall (irradiance, facing the glass) on a 0.5 m by WALL_DY grid, along x and up:
    /// the scallops under the last row and its fall toward the floor.
    wall_ny: usize,
    wall_e: Vec<f32>,
    /// The template's floor, walls; the share of its floor the furniture covers seen from above and that cover's mean.
    pub floor: Vec3f,
    pub wall: Vec3f,
    pub cover: f32,
    pub cover_c: Vec3f,
    /// Its mean light at the floor.
    pub mean_e: f32,
}

/// What a ray meets in a template: how far along it, its albedo, its light by day (a factor on the daylight the room's
/// floor gets at that depth) and at night (irradiance, scene units), what it gives off when lit.
pub struct Met {
    pub t: f32,
    pub albedo: Vec3f,
    pub day: f32,
    pub night_e: f32,
    pub emit: f32,
}

const MAP: f32 = 0.5;
const WALL_DY: f32 = 0.25;
/// A piece whose underside is higher than this hangs at the ceiling (m): it is left to the kit's ceiling plane.
const HUNG_FROM: f32 = 2.0;
/// A fitting within this of the template's ceiling is drawn on the kit's ceiling plane (m); one hung lower (a pendant)
/// is its own piece.
const CEILING_BAND: f32 = 0.4;
/// The furniture's cover of the floor is found on a grid this fine (m), from the pieces standing on the floor (their
/// underside below COVER_FROM, their top above 0.3 m).
const COVER_GRID: f32 = 0.1;
const COVER_FROM: f32 = 1.5;
/// A lit monitor's face (140 cd/m2, scene units).
const MONITOR: f32 = 140.0 / 6690.0;

pub(crate) fn lum(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

impl Template {
    fn new(kind: Kind, seed: u32) -> Template {
        let s = Settings::new(kind, seed, 1.0 / 6690.0);
        let scene = stuff::build(&s);
        let size = scene.size;
        let mut pieces = Vec::new();
        let mut chairs = 0u16;
        for (i, p) in scene.prims.iter().enumerate() {
            let yaw = (p.yaw.x, p.yaw.y);
            if p.mat == Mat::Glass && p.seed & 1 == 1 {
                // (a frosted band: office/material.rs pane_pass)
                let h = p.half();
                if p.c.y - h.y < 1.0 && p.c.y + h.y > 1.45 {
                    pieces.push(Piece { c: vec3f(p.c.x, 1.225, p.c.z), h: vec3f(h.x, 0.225, h.z.max(0.01)), yaw, albedo: vec3f(0.72, 0.73, 0.73), glow: 0, l: 0.0, id: 0 });
                }
            }
            if matches!(p.shape, Shape::Shell { .. }) && matches!(p.mat, Mat::Fabric | Mat::Plastic) && (0.4..0.53).contains(&p.c.y) {
                // a chair's seat (its frame's +z where the sitter looks): a sitter's torso and head over it, a person
                // standing beside it; clothes dark, mid or a pale shirt
                let w = |x: f32, y: f32, z: f32| vec3f(p.c.x + yaw.0 * x + yaw.1 * z, y, p.c.z - yaw.1 * x + yaw.0 * z);
                let cl = pick(seed.wrapping_add(chairs as u32), 9, &[[0.05, 0.05, 0.06], [0.07, 0.07, 0.1], [0.2, 0.21, 0.24], [0.13, 0.17, 0.3], [0.32, 0.3, 0.27], [0.62, 0.62, 0.6], [0.5, 0.2, 0.17]]);
                let head = vec3f(0.2, 0.15, 0.12);
                for (c, h, a, g) in [(w(0.0, 0.82, -0.12), vec3f(0.2, 0.3, 0.11), cl, 3), (w(0.0, 1.24, -0.1), vec3f(0.085, 0.11, 0.1), head, 3), (w(0.62, 0.72, -0.15), vec3f(0.2, 0.72, 0.12), cl, 4), (w(0.62, 1.58, -0.15), vec3f(0.09, 0.12, 0.1), head, 4)] {
                    pieces.push(Piece { c, h, yaw, albedo: a, glow: g, l: 0.0, id: chairs });
                }
                chairs += 1;
            }
            if matches!(p.mat, Mat::Glass | Mat::Paper | Mat::Keys | Mat::Mug | Mat::Chrome) {
                continue;
            }
            let (lo, hi) = p.bounds();
            let (c, h, yaw) = match p.shape {
                Shape::Box { .. } | Shape::Shell { .. } => (p.c, p.half(), yaw),
                _ => ((lo + hi) * 0.5, (hi - lo) * 0.5, (1.0, 0.0)),
            };
            if h.x.max(h.y).max(h.z) < 0.04 || c.y - h.y > HUNG_FROM {
                continue;
            }
            let hit = OHit { t: 1.0, p: c + vec3f(0.0, h.y, 0.0), n: vec3f(0.0, 1.0, 0.0), what: What::Prim(i as u32), edge: false };
            let albedo = look(&scene, &hit, vec3f(0.0, -1.0, 0.0), 1.0, 0.0, s.monitor, seed, true).albedo;
            let glow = match p.mat {
                Mat::MonitorOn => 1,
                Mat::Lamp => 2,
                _ => 0,
            };
            pieces.push(Piece { c, h, yaw, albedo, glow, l: if glow == 2 { lum(p.color) } else { 0.0 }, id: 0 });
        }
        // every fitting looking down lights the map; those at the ceiling are also drawn on it
        // (each with its optics' cut-off: m 1 a panel's or a linear diffuser's face, 2 a louvre troffer's or a downlight's)
        let down: Vec<(Fitting, f32)> = scene.panels.iter().filter(|q| q.normal.y < -0.5).map(|q| {
            let (hx, hz) = if q.u.x.abs() > q.u.y.abs() { (q.half.x, q.half.y) } else { (q.half.y, q.half.x) };
            (Fitting { x: q.center.x, z: q.center.z, hx, hz, l: lum(q.radiance), m: 1 + (q.troffer || hx.max(hz) < 0.1) as i32 }, q.center.y)
        }).collect();
        let fittings: Vec<Fitting> = down.iter().filter(|(_, y)| *y > size.y - CEILING_BAND).map(|(f, _)| *f).collect();
        // the cells
        let cell = 1.0f32;
        let (nx, nz) = ((size.x / cell).ceil().max(1.0) as usize, (size.z / cell).ceil().max(1.0) as usize);
        let cell = size.x / nx as f32;
        let cz = size.z / nz as f32;
        let mut lists = vec![Vec::new(); nx * nz];
        let mut top = 0.0f32;
        for (k, p) in pieces.iter().enumerate() {
            let e = vec3f(p.yaw.0.abs() * p.h.x + p.yaw.1.abs() * p.h.z, p.h.y, p.yaw.1.abs() * p.h.x + p.yaw.0.abs() * p.h.z);
            top = top.max(p.c.y + e.y);
            let (i0, i1) = (((p.c.x - e.x) / cell).floor().max(0.0) as usize, (((p.c.x + e.x) / cell).floor() as usize).min(nx - 1));
            let (j0, j1) = (((p.c.z - e.z) / cz).floor().max(0.0) as usize, (((p.c.z + e.z) / cz).floor() as usize).min(nz - 1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    lists[j * nx + i].push(k as u32);
                }
            }
        }
        let tops: Vec<f32> = lists.iter().map(|l| l.iter().fold(0.0f32, |m, &k| {
            let p = &pieces[k as usize];
            m.max(p.c.y + p.h.y)
        })).collect();
        let mut start = Vec::with_capacity(nx * nz + 1);
        let mut items = Vec::new();
        for l in &lists {
            start.push(items.len() as u32);
            items.extend_from_slice(l);
        }
        start.push(items.len() as u32);
        // the light maps
        let (mx, mz) = ((size.x / MAP).ceil() as usize + 1, (size.z / MAP).ceil() as usize + 1);
        // a fitting's light on a plane at a point `dy` under it, `dn` along the plane's normal toward it: its face's
        // luminance cos^m off its axis, its lumens held ((m + 2) / 2 at the axis)
        let lit = |f: &Fitting, dy: f32, dn: f32, r2: f32| f.l * 4.0 * f.hx * f.hz * cut(f.m, dy / r2.sqrt()) * dy * dn / (r2 * r2);
        let wall_ny = (size.y / WALL_DY).ceil() as usize + 1;
        let mut wall_e = Vec::with_capacity(mx * wall_ny);
        for j in 0..wall_ny {
            for i in 0..mx {
                let (x, y) = ((i as f32 * MAP).min(size.x), (j as f32 * WALL_DY).min(size.y));
                wall_e.push(down.iter().fold(0.0f32, |a, &(f, h)| {
                    let (dx, dy, dz) = (f.x - x, h - y, size.z - f.z);
                    let r2 = dx * dx + dy * dy + dz * dz;
                    if dy <= 0.0 || dz <= 0.0 { a } else { a + lit(&f, dy, dz, r2) }
                }));
            }
        }
        // the furniture's cover of the floor seen from above (each grid cell covered once, by the highest piece over
        // its middle) and that cover's mean colour
        let (gx, gz) = ((size.x / COVER_GRID).ceil().max(1.0) as usize, (size.z / COVER_GRID).ceil().max(1.0) as usize);
        let mut seen: Vec<(f32, Vec3f)> = vec![(f32::NEG_INFINITY, Vec3f::default()); gx * gz];
        for p in pieces.iter().filter(|p| p.c.y + p.h.y > 0.3 && p.c.y - p.h.y < COVER_FROM && p.glow < 3) {
            let (c, s) = p.yaw;
            let e = (c.abs() * p.h.x + s.abs() * p.h.z, s.abs() * p.h.x + c.abs() * p.h.z);
            let (i0, i1) = (((p.c.x - e.0) / COVER_GRID).floor().max(0.0) as usize, (((p.c.x + e.0) / COVER_GRID).floor().max(0.0) as usize).min(gx - 1));
            let (j0, j1) = (((p.c.z - e.1) / COVER_GRID).floor().max(0.0) as usize, (((p.c.z + e.1) / COVER_GRID).floor().max(0.0) as usize).min(gz - 1));
            let top = p.c.y + p.h.y;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    // the cell's middle in the piece's own frame (as `meet` turns a ray into it)
                    let (x, z) = ((i as f32 + 0.5) * COVER_GRID - p.c.x, (j as f32 + 0.5) * COVER_GRID - p.c.z);
                    let (lx, lz) = (c * x - s * z, s * x + c * z);
                    let g = &mut seen[j * gx + i];
                    if lx.abs() <= p.h.x && lz.abs() <= p.h.z && top > g.0 {
                        *g = (top, p.albedo);
                    }
                }
            }
        }
        let (n, ac) = seen.iter().filter(|g| g.0 > f32::NEG_INFINITY).fold((0usize, Vec3f::default()), |(n, a), g| (n + 1, a + g.1));
        let cover = n as f32 / seen.len() as f32;
        let cover_c = if n > 0 { ac / n as f32 } else { scene.style.floor_tone };
        let mut t = Template { size, pieces, nx, nz, cell, start, items, tops, top, fittings, map_nx: mx, map_nz: mz, floor_e: Vec::new(), desk_e: Vec::new(), wall_ny, wall_e, floor: scene.style.floor_tone, wall: scene.style.wall, cover, cover_c, mean_e: 0.0 };
        // the floor's and the desks' light in the furniture's shadows: a fitting is hidden where a piece stands
        // between the point and its middle (people cast none); tested where it gives 1 % of the light or more
        let e_at = |x: f32, y: f32, z: f32| {
            let c = |&(f, h): &(Fitting, f32)| {
                let (dx, dy, dz) = (f.x - x, h - y, f.z - z);
                if dy <= 0.0 { 0.0 } else { lit(&f, dy, dy, dx * dx + dy * dy + dz * dz) }
            };
            let all: f32 = down.iter().map(c).sum();
            let o = vec3f(x, y + 0.01, z);
            let seen = |f: &Fitting, h: f32| {
                let v = vec3f(f.x, h, f.z) - o;
                t.walk(o, v.normalize(), v.length() - 0.3, (0, 0.0, 0.0)).is_none()
            };
            down.iter().map(|q| (c(q), q)).filter(|&(e, (f, h))| e > 0.0 && (e < 0.01 * all || seen(f, *h))).map(|(e, _)| e).sum::<f32>()
        };
        let (mut fe, mut de) = (Vec::with_capacity(mx * mz), Vec::with_capacity(mx * mz));
        for j in 0..mz {
            for i in 0..mx {
                let (x, z) = ((i as f32 * MAP).min(size.x), (j as f32 * MAP).min(size.z));
                fe.push(e_at(x, 0.0, z));
                de.push(e_at(x, 0.75, z));
            }
        }
        t.mean_e = fe.iter().sum::<f32>() / fe.len() as f32;
        (t.floor_e, t.desk_e) = (fe, de);
        t
    }

    /// What it holds, for the harnesses' logs.
    pub fn summary(&self) -> String {
        format!("{:.1} x {:.2} x {:.1} m, {} pieces, {} fittings, floor light {:.4} (lux {:.0}), cover {:.2}, top {:.2} m", self.size.x, self.size.y, self.size.z, self.pieces.len(), self.fittings.len(), self.mean_e, self.mean_e * 6690.0, self.cover, self.top)
    }

    /// The fittings' light at (x, z) at the floor (`desk` false) or at desk height.
    pub fn light(&self, x: f32, z: f32, desk: bool) -> f32 {
        self.map(if desk { &self.desk_e } else { &self.floor_e }, x / MAP, z / MAP, self.map_nz)
    }

    /// The fittings' light on the back wall at (x, y): the template's own back wall (its depth), where the kit draws
    /// a room's at the room's depth; so the scallops are the template's last row's, not the row in front of the wall
    /// drawn (an approximation, as the floor's map is).
    pub fn wall_light(&self, x: f32, y: f32) -> f32 {
        self.map(&self.wall_e, x / MAP, y / WALL_DY, self.wall_ny)
    }

    /// A light map `ny` rows of `map_nx`, bilinear at (fx, fy) in its cells.
    fn map(&self, m: &[f32], fx: f32, fy: f32, ny: usize) -> f32 {
        let (fx, fy) = (fx.clamp(0.0, (self.map_nx - 1) as f32 - 1.0e-3), fy.clamp(0.0, (ny - 1) as f32 - 1.0e-3));
        let (i, j) = (fx.floor() as usize, fy.floor() as usize);
        let (a, b) = (fx - i as f32, fy - j as f32);
        let at = |i: usize, j: usize| m[j.min(ny - 1) * self.map_nx + i.min(self.map_nx - 1)];
        (at(i, j) * (1.0 - a) + at(i + 1, j) * a) * (1.0 - b) + (at(i, j + 1) * (1.0 - a) + at(i + 1, j + 1) * a) * b
    }

    /// The share of a footprint `f` round (x, z) on the ceiling that a lit fitting covers, times its luminance seen `c`
    /// (the cosine) off its axis (its cut-off: from across the street a panel 75-88 degrees off is a quarter of its
    /// Lambert face's or less); one in `every` lit (the cleaners' lights: the rest off, their share of the light under
    /// them).
    pub fn fittings_at(&self, x: f32, z: f32, f: f32, every: usize, c: f32) -> f32 {
        use super::facade::span;
        let lit = |i: usize, q: &Fitting| if i % every == 0 { q.l * cut(q.m, c) } else { 0.0 };
        self.fittings.iter().enumerate().filter(|(_, q)| (q.x - x).abs() < q.hx + f && (q.z - z).abs() < q.hz + f).map(|(i, q)| lit(i, q) * span(x, q.x - q.hx, q.x + q.hx, f) * span(z, q.z - q.hz, q.z + q.hz, f)).sum()
    }

    /// The nearest piece a ray from `o` (the template's frame) along `d` meets before `tmax` (its distance, index and
    /// normal); of the people, those of `who` (a room's seed, the shares of chairs with a sitter and one standing by).
    fn walk(&self, o: Vec3f, d: Vec3f, tmax: f32, who: (u32, f32, f32)) -> Option<(f32, usize, Vec3f)> {
        // the stretch under the furniture's top
        let (mut t0, mut t1) = (0.0f32, tmax);
        if d.y < 0.0 {
            t0 = t0.max((self.top - o.y) / d.y);
        } else if o.y > self.top {
            return None;
        } else if d.y > 0.0 {
            t1 = t1.min((self.top - o.y) / d.y);
        }
        if t0 >= t1 {
            return None;
        }
        // walk the cells along x and z (x wraps: the template repeats)
        let p = o + d * t0;
        let cz = self.size.z / self.nz as f32;
        let (mut ix, mut iz) = ((p.x / self.cell).floor() as i64, (p.z / cz).floor() as i64);
        let (sx, sz) = (if d.x >= 0.0 { 1i64 } else { -1 }, if d.z >= 0.0 { 1i64 } else { -1 });
        let (dx, dz) = (if d.x.abs() > 1.0e-9 { self.cell / d.x.abs() } else { f32::INFINITY }, if d.z.abs() > 1.0e-9 { cz / d.z.abs() } else { f32::INFINITY });
        let next = |i: i64, c: f32, po: f32, dd: f32| if dd.abs() < 1.0e-9 { f32::INFINITY } else { (((i + (dd > 0.0) as i64) as f32) * c - po) / dd };
        let (mut tx, mut tz) = (next(ix, self.cell, o.x, d.x), next(iz, cz, o.z, d.z));
        let mut best: Option<(f32, usize, Vec3f)> = None;
        let w = self.size.x;
        let mut t_in = t0;
        loop {
            if iz < 0 || iz >= self.nz as i64 {
                break;
            }
            let wrap = ix.div_euclid(self.nx as i64);
            let i = ix.rem_euclid(self.nx as i64) as usize;
            let shift = vec3f(wrap as f32 * w, 0.0, 0.0);
            let cell = iz as usize * self.nx + i;
            // (a cell whose pieces all stand under the ray where it crosses the cell is passed by)
            let t_out = tx.min(tz).min(t1);
            let low = (o.y + d.y * t_in).min(o.y + d.y * t_out);
            let pieces = if low > self.tops[cell] { &[][..] } else { &self.items[self.start[cell] as usize..self.start[cell + 1] as usize] };
            for &k in pieces {
                let q = &self.pieces[k as usize];
                if q.glow >= 3 {
                    // (each copy of the template along a wide wing its own people)
                    let x = h01(hash3_u32(q.id as i32, 5, wrap as i32, who.0), 1);
                    if if q.glow == 3 { x >= who.1 } else { x < who.1 || x >= who.1 + who.2 } {
                        continue;
                    }
                }
                let (c, s) = q.yaw;
                let l = |v: Vec3f| vec3f(c * v.x - s * v.z, v.y, s * v.x + c * v.z);
                let (lo, ld) = (l(o - shift - q.c), l(d));
                let mut te = f32::NEG_INFINITY;
                let mut tl = f32::INFINITY;
                let mut ax = 0usize;
                for (a, (oc, dc, h)) in [(lo.x, ld.x, q.h.x), (lo.y, ld.y, q.h.y), (lo.z, ld.z, q.h.z)].into_iter().enumerate() {
                    let inv = 1.0 / if dc.abs() < 1.0e-9 { 1.0e-9f32.copysign(dc) } else { dc };
                    let (a0, a1) = ((-h - oc) * inv, (h - oc) * inv);
                    let (a0, a1) = if a0 < a1 { (a0, a1) } else { (a1, a0) };
                    if a0 > te {
                        te = a0;
                        ax = a;
                    }
                    tl = tl.min(a1);
                }
                if te <= tl && te > t0 - 1.0e-4 && te < t1 && best.map_or(true, |b| te < b.0) {
                    let ln = match ax {
                        0 => vec3f(-ld.x.signum(), 0.0, 0.0),
                        1 => vec3f(0.0, -ld.y.signum(), 0.0),
                        _ => vec3f(0.0, 0.0, -ld.z.signum()),
                    };
                    // back to the template's frame
                    let n = vec3f(c * ln.x + s * ln.z, ln.y, -s * ln.x + c * ln.z);
                    best = Some((te, k as usize, n));
                }
            }
            let t_cell = tx.min(tz);
            if best.map_or(false, |b| b.0 <= t_cell) || t_cell >= t1 {
                break;
            }
            t_in = t_cell;
            if tx < tz {
                ix += sx;
                tx += dx;
            } else {
                iz += sz;
                tz += dz;
            }
        }
        best
    }

    /// What `walk` meets, lit.
    pub fn meet(&self, o: Vec3f, d: Vec3f, tmax: f32, who: (u32, f32, f32)) -> Option<Met> {
        let (t, k, n) = self.walk(o, d, tmax, who)?;
        let w = self.size.x;
        let q = &self.pieces[k];
        let at = o + d * t;
        let (x, z) = (at.x.rem_euclid(w), at.z);
        let e = self.light(x, z, at.y > 0.5);
        // a face looking up takes the map's light, a side face less, an underside a quarter of the floor's; by day the
        // window's light from the glass side (-z) more than from behind
        let (night_e, day) = if n.y > 0.5 {
            (e, 1.0)
        } else if n.y < -0.5 {
            (0.25 * self.light(x, z, false), 0.25)
        } else {
            (0.45 * e, if n.z < -0.5 { 1.3 } else if n.z > 0.5 { 0.35 } else { 0.7 })
        };
        let emit = match q.glow {
            1 if n.y.abs() < 0.5 => MONITOR,
            2 if n.y < -0.5 => q.l * cut(1, d.y / d.length()),
            _ => 0.0,
        };
        Some(Met { t, albedo: q.albedo, day, night_e, emit })
    }
}

/// What a far office room (facade.rs `room_planes` without a template) takes from the templates: the mean light
/// (irradiance over pi, scene units) on the floor, the back wall and the side walls (0.4 of the desks'); the walls'
/// colour; the fittings' mean luminance, the share of their lumens behind a cos^2 cut-off, their cover of the ceiling.
#[derive(Clone, Copy, Debug)]
pub struct Far {
    pub floor: f32,
    pub back: f32,
    pub side: f32,
    pub wall: Vec3f,
    pub face: f32,
    pub cut2: f32,
    pub cover: f32,
}

impl Far {
    /// The fittings' faces' mean luminance seen `c` (the cosine) off their axis.
    pub fn face(&self, c: f32) -> f32 {
        self.face * ((1.0 - self.cut2) * cut(1, c) + self.cut2 * cut(2, c))
    }
}

/// The six templates: each office kind at two seeds; and their means for the far rooms.
pub struct Interiors {
    pub templates: Vec<Template>,
    pub far: Far,
}

impl Interiors {
    /// The templates, laid out the first time they are asked for and shared from then on (they depend on nothing the
    /// kit is built from).
    pub fn shared() -> &'static Interiors {
        static ONCE: std::sync::OnceLock<Interiors> = std::sync::OnceLock::new();
        ONCE.get_or_init(|| {
            let mut templates = Vec::with_capacity(6);
            for seed in [3u32, 8] {
                for kind in [Kind::Open, Kind::Cubicles, Kind::Bench] {
                    templates.push(Template::new(kind, seed));
                }
            }
            let mean = |m: &[f32]| m.iter().sum::<f32>() / m.len().max(1) as f32;
            let n = templates.len() as f32;
            let (mut floor, mut back, mut side, mut wall, mut area) = (0.0f32, 0.0f32, 0.0f32, Vec3f::default(), 0.0f32);
            let (mut a, mut al, mut al2) = (0.0f32, 0.0f32, 0.0f32);
            for t in &templates {
                floor += t.mean_e;
                back += mean(&t.wall_e) + 0.15 * t.mean_e;
                side += 0.4 * mean(&t.desk_e);
                wall += t.wall;
                area += t.size.x * t.size.z;
                for q in &t.fittings {
                    let qa = 4.0 * q.hx * q.hz;
                    (a, al, al2) = (a + qa, al + qa * q.l, al2 + if q.m == 2 { qa * q.l } else { 0.0 });
                }
            }
            let k = 1.0 / (n * std::f32::consts::PI);
            let far = Far { floor: floor * k, back: back * k, side: side * k, wall: wall / n, face: al / a.max(1.0e-6), cut2: al2 / al.max(1.0e-9), cover: a / area.max(1.0e-6) };
            Interiors { templates, far }
        })
    }
}
