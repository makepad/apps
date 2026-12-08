//! The dust in the nave's air (plan hdri-cathedral, stage 2; stage 7): light scattered toward the viewer by the
//! air, so the sun's beams through the windows show as shafts, the air toward the sun glows with the glass's colours
//! and the far end of the nave greys a little, while the shade and the recesses keep their depth.
//!
//! The air takes out `haze` of the light crossing it per metre (its extinction); the dust's colour is the share of
//! what it takes out that it scatters, per channel, and the rest it absorbs (the motes' light below it tints the
//! same way, as a colour, not a share). The room's diffuse light (the sky's
//! through the windows and the bounce) it scatters at that rate; the light the sun sends through the glass on its way
//! (its beams and the glass's forward lobe round them) it scatters at the rate of the dust and smoke motes (`motes` a
//! metre), which is denser. That split is a choice, made for the reference (the main session's decision 2): its air
//! glows where the sun crosses it and lays next to nothing over the shade, where one dust scattering the room's
//! diffuse light at the beams' rate would fill the shade (the sky's light is four fifths of the room's here, and at
//! 0.025 a metre its even veil and the sun's lifted the recesses by 0.7 of a stop). What the motes scatter past their
//! phase's forward peak they take out of the sun's light on its way from the glass (`sun_through`: the beams, the
//! lobe, the pools and the probes' pools all dimmed at `sun_out`), while what they scatter into the peak goes on with
//! it (the delta-Eddington scaling); a view ray sees the motes by that same rest alone, at the rest's own phase
//! (`MOTES_SEEN`, `SEEN_G`), so what the air sends toward viewers all round is what the beam loses and the light
//! stays one light: the pool, the shaft and the haze's share add up to what came through the glass. A
//! view ray is dimmed at `haze` alone (the motes are seen only where the sun lights them, so the shade keeps its
//! depth: the same choice). With no haze there are no motes either. Three lights reach it:
//!
//! - The sun, inside the beams its windows throw. Each sunlit window's beam is a slanted prism, its glass's
//!   outline swept along the sun into the building, and a view ray crosses it over an interval found from three
//!   linear tests (the point's projection onto the glass along the sun lies in the window's box and it lies on the
//!   room's side, short of the beam's farthest stone). Only those intervals are stepped, a handful of steps each, and
//!   only where no beam is crossed nothing is stepped; a ray that misses the box round a group of beams' prisms tests
//!   none of them. A step reads the window's cookie, built once: the glass's light's luminance (the air carries the
//!   window's mixed colour, `Beam::mixed`) on a 4 cm grid over the window as a summed-area table (image_light.rs
//!   `SummedArea`), read as a box mean over the
//!   sun's disc and the glass's spread at that distance and over the step's own span on the glass (so the beam is cut
//!   into rays by the bars near the window and merges farther off, and no step aliases), and on a 12 cm grid how far
//!   along the sun the beam runs before stone stops it (one cast per cell, read by four soft tests): a pier's shadow
//!   in the beam. The dust scatters forward (Henyey-Greenstein, clouds.rs `hg_phase`, past its forward peak), so a
//!   shaft is brightest seen looking toward the sun.
//! - The glass's forward lobe round the sun's way from every sunlit window (`Glow`), on a lattice of two metres over
//!   the building, per unit of the sun's irradiance: each window's cookie read over the lobe's box on the glass, so a
//!   broad soft glow leaves each window along its beam and the air toward the sun glows with the colours of every
//!   window it crosses; a cell only where the window's beam reaches it past the stone (the beam's depth grid) and
//!   which lies in the air. A view ray reads the lattice a cell apart (in ten even steps past ten cells); a read whose
//!   eight cells are all dark loads none of them.
//! - The room's diffuse light, measured once over a lattice of the nave's air: the stone's as one even radiance (the
//!   bounce's sky part, and its sun part per unit of the sun's irradiance), the windows' sky as small sources
//!   scattered by the same phase, kept per view direction in a small table: the veil. (The glass's even milkiness
//!   lights the air only through the stone it falls on: it is in the bounce.)
//!
//! With no haze nothing here is built or read, and the map is the clean air's bit for bit.
//!
//! Cost: building the cookies is a glass lookup per 4 cm cell and a cast per 12 cm cell of the sunlit windows
//! (about 110,000 and 12,000 for six bays), the glow's lattice a box mean per sunlit window seen at each of its
//! few thousand cells (with up to 16 by 16 of its depth grid's cells), all spread over the caller's workers, and the
//! veil's table (a few hundred points, each window seen from each). Per texel: an exponential and a table read for
//! the veil, up to ten reads of the glow's lattice (eight cells each, none where all eight are dark), a box test per group of beams and, for a box the ray crosses, two glass planes' tests and a few
//! windows' boxes; and per beam crossed 2 to 10 steps of a one-channel box mean and four depth tests each. On the
//! high panorama a ray crosses about 1.1 groups' boxes, 1.4 beams and 3 steps. Past its forward peak the motes' phase
//! sends about a fourteenth as much back as forward, so every ray reads the glow.

use makepad_draw::*;
use makepad_render_material::ibl::EnvMap;
use std::sync::{Arc, Mutex};

use crate::clouds::hg_phase;
use crate::image_light::SummedArea;

use super::glass::{pane, Glazing};
use super::light::{Light, GLASS_SPREAD, SUN_ANGLE};
use super::nave::{Nave, Recess, Seat};
use super::probes::Probes;
use super::stained::sstep;
use super::windows::{Windows, LOBE, MILK_FORWARD, SUN_DIRECT};

/// The cookie's light grid and its depth grid (m).
const CELL: f32 = 0.04;
const DEPTH_CELL: f32 = 0.12;
/// How far along the beam a depth test softens (m): the coarse grid's own blur.
const DEPTH_SOFT: f32 = 0.2;
/// The dust's forward scattering (Henyey-Greenstein's g): smoke and dust of a micrometre or so scatter most of their
/// light within a few tens of degrees of its way (g about 0.7 for such particles), so a window seen through the air
/// wears a halo and a beam glows brightest looking toward the sun.
const DUST_G: f32 = 0.7;
/// The share of what the motes scatter that goes on within their phase's forward peak, about the sun's way (the
/// delta-Eddington scaling's g squared): it stays in the beam, so the motes take out of the sun's light through the
/// glass only the rest (`sun_out`). The shaft and the glass's lobe round it, the pool the beam makes and the probes'
/// pools keep it; a view ray crossing the beam sees the dust by the rest alone (`MOTES_SEEN`, `SEEN_G`).
const FORWARD_PEAK: f32 = DUST_G * DUST_G;
/// The share of the motes' scattering a view ray sees (all but the forward peak, which goes on in the beam and is seen
/// only as the glass it came through), and its phase past the peak: delta-Eddington's g' = (g - g^2) / (1 - g^2) =
/// g / (1 + g), about 0.41. Each metre of a beam then sends toward viewers all round just what it loses to the motes.
const MOTES_SEEN: f32 = 1.0 - FORWARD_PEAK;
const SEEN_G: f32 = DUST_G / (1.0 + DUST_G);

/// What the air of `haze` and `motes` a metre takes out of the sun's light through the glass a metre along it: its
/// own, and of what the motes scatter all but the forward peak (`FORWARD_PEAK`).
#[inline]
pub(super) fn sun_out(haze: f32, motes: f32) -> f32 {
    haze + motes * (1.0 - FORWARD_PEAK)
}
/// The steps across one beam: enough that each step's box on the glass is no wider than the beam's own blur there,
/// and that a step spans no more than `DEPTH_STEP` along the beam. Past `MOST_STEPS` the steps' boxes on the glass
/// and their depth tests widen to the step's span instead, so a long crossing blurs the rays and the piers' shadows in
/// them a little rather than costing more or aliasing.
const DEPTH_STEP: f32 = 1.5;
const MOST_STEPS: f32 = 10.0;

fn mul3(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The part of [`t0`, `t1`] where `a + b t` lies within [`lo`, `hi`].
fn clip(span: (f32, f32), a: f32, b: f32, lo: f32, hi: f32) -> (f32, f32) {
    if b.abs() < 1.0e-9 {
        return if a >= lo && a <= hi { span } else { (1.0, 0.0) };
    }
    let (ta, tb) = ((lo - a) / b, (hi - a) / b);
    (span.0.max(ta.min(tb)), span.1.min(ta.max(tb)))
}

/// One sunlit window's beam: its window's axis along its wall (its seat's `mid`), its cookie's corner in the window's
/// frame, the light grid's luminance as a summed-area table (what keeps its way, the shafts', and all the glass lets
/// through, the milky lobe's: glass.rs `Pane::keeps`), the window's mixed colour of each (`tint` of what keeps its
/// way, `tint_all` of it all: a grisaille's kept light leans to its border's and bosses' pot metal, which keep it all
/// where its matt ground scatters nine tenths), the depth grid and the farthest depth.
#[derive(Clone, Debug)]
struct Beam {
    seat: usize,
    mid: f32,
    u0: f32,
    v0: f32,
    light: Arc<SummedArea<2>>,
    tint: Vec3f,
    tint_all: Vec3f,
    nd: (usize, usize),
    depth: Vec<f32>,
    reach: f32,
}

/// The luminance of a colour.
#[inline]
fn lum(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Beam {
    /// The glass's light of luminance `c` read off the cookie as the air carries it: as bright as the glass there, in the window's
    /// mixed colour. The light a window's pieces let through crosses and mixes in the air (the seedy, reamy glass
    /// spreads each piece's light over a few degrees and a view ray crossing a beam passes through many pieces'
    /// rays), so the shaft and the lobe round it glow with the whole window's colour while the picture lands only on
    /// the stone the beam meets (the pools, nave.rs `Nave::sun`). Read as the picture, a design whose colours run in
    /// order across the window (the leaves' flames, a tree's warm heart under a blue sky) threw a spectrum band into
    /// the air seen along the beam. So the cookie keeps the luminance alone, a third of the reads.
    #[inline]
    fn mixed(&self, c: f64) -> Vec3f {
        self.tint * c as f32
    }

    /// The glass's whole light of luminance `c` (the milky lobe's) in the window's mixed colour of it all.
    #[inline]
    fn mixed_all(&self, c: f64) -> Vec3f {
        self.tint_all * c as f32
    }
}

impl Beam {
    /// How much of the beam reaches `s` along it from the glass at (`u`, `v`): four tests of the depth grid, each
    /// softened over `soft` along the beam.
    fn lit(&self, u: f32, v: f32, s: f32, soft: f32) -> f32 {
        let (nu, nv) = self.nd;
        let fx = ((u - self.u0) / DEPTH_CELL - 0.5).clamp(0.0, (nu - 1) as f32);
        let fy = ((v - self.v0) / DEPTH_CELL - 0.5).clamp(0.0, (nv - 1) as f32);
        let (i, j) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - i as f32, fy - j as f32);
        let (i1, j1) = ((i + 1).min(nu - 1), (j + 1).min(nv - 1));
        let test = |i: usize, j: usize| smooth01((self.depth[j * nu + i] - s) / soft + 0.5);
        let top = test(i, j) + (test(i1, j) - test(i, j)) * tx;
        let bottom = test(i, j1) + (test(i1, j1) - test(i, j1)) * tx;
        top + (bottom - top) * ty
    }

    /// The share of the window's glass within `h` of (`u`, `v`) whose beam runs past `s` along it, each test softened
    /// over `soft`: how much of a window's lobe reaches a point past the stone. Read on at most 16 by 16 of the depth
    /// grid's cells over the box (it is built once, for the glow's lattice).
    fn reach_share(&self, u: f32, v: f32, h: f32, s: f32, soft: f32) -> f32 {
        let (nu, nv) = self.nd;
        let span = |a: f32, b: f32, n: usize| ((a / DEPTH_CELL).floor().clamp(0.0, n as f32) as usize, (b / DEPTH_CELL).ceil().clamp(0.0, n as f32) as usize);
        let (i0, i1) = span(u - h - self.u0, u + h - self.u0, nu);
        let (j0, j1) = span(v - h - self.v0, v + h - self.v0, nv);
        if i1 <= i0 || j1 <= j0 {
            return 0.0;
        }
        let (si, sj) = ((i1 - i0).div_ceil(16), (j1 - j0).div_ceil(16));
        let (mut on, mut count) = (0.0f32, 0.0f32);
        for j in (j0..j1).step_by(sj) {
            for i in (i0..i1).step_by(si) {
                let d = self.depth[j * nu + i];
                if d > 0.0 {
                    count += 1.0;
                    on += smooth01((d - s) / soft + 0.5);
                }
            }
        }
        if count > 0.0 {
            on / count
        } else {
            0.0
        }
    }
}

/// The veil's table of view directions: azimuths round and elevations from the floor to the vault.
const VEIL_AZ: usize = 32;
const VEIL_EL: usize = 16;

/// The glow's lattice (m), the most steps a view ray reads it in, and the farthest a ray reads it.
const GLOW_CELL: f32 = 2.0;
const GLOW_STEPS: usize = 10;
const GLOW_REACH: f32 = 150.0;

/// The mean over a box `h` cells either side of (`x`, `y`) of a cookie's light, the cookie dark outside its grid
/// (`SummedArea::box_mean` holds its edge instead): a box far wider than the window takes the window's light over
/// the box's whole area.
fn padded(sat: &SummedArea<2>, x: f64, y: f64, h: f64) -> [f64; 2] {
    let (w, ht) = (sat.width() as f64, sat.height() as f64);
    let (x0, x1, y0, y1) = ((x - h).max(0.0), (x + h).min(w), (y - h).max(0.0), (y + h).min(ht));
    if x1 <= x0 || y1 <= y0 || h <= 0.0 {
        return [0.0; 2];
    }
    let m = sat.box_mean(0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.5 * (x1 - x0), 0.5 * (y1 - y0));
    let k = (x1 - x0).max(1.0) * (y1 - y0).max(1.0) / (4.0 * h * h).max(1.0);
    [m[0] * k, m[1] * k]
}

/// The light of the sunlit glass's forward lobe (about `LOBE` round the sun's way, so scattered by the dust's phase
/// toward the sun) in the nave's air, per unit of the sun's irradiance by channel and times the motes' density a view
/// sees (`MOTES_SEEN`), on a
/// lattice `GLOW_CELL` on a side over the building (corner `lo`, `n` cells along x, y and z); and for each cell,
/// whether any of the eight a read based there blends is lit (about two thirds of the building's air is not: the lobes
/// reach the nave's sun side and the end the sun shines on), so such a read takes no loads.
#[derive(Clone, Debug)]
struct Glow {
    lo: Vec3f,
    n: [usize; 3],
    cells: Vec<[f32; 3]>,
    open: Vec<bool>,
}

impl Glow {
    /// The lattice at `p`, between its eight nearest cells (held at its edges).
    #[inline]
    fn at(&self, p: Vec3f) -> Vec3f {
        let f = (p - self.lo) * (1.0 / GLOW_CELL) - vec3f(0.5, 0.5, 0.5);
        let axis = |x: f32, n: usize| {
            let x = x.clamp(0.0, (n - 1) as f32);
            let i = (x as usize).min(n.saturating_sub(2));
            (i, (i + 1).min(n - 1), x - i as f32)
        };
        let (i0, i1, tx) = axis(f.x, self.n[0]);
        let (j0, j1, ty) = axis(f.y, self.n[1]);
        let (k0, k1, tz) = axis(f.z, self.n[2]);
        if !self.open[(k0 * self.n[1] + j0) * self.n[0] + i0] {
            return Vec3f::default();
        }
        let at = |i: usize, j: usize, k: usize| &self.cells[(k * self.n[1] + j) * self.n[0] + i];
        let mut out = [0.0f32; 3];
        for (k, wz) in [(k0, 1.0 - tz), (k1, tz)] {
            for (j, wy) in [(j0, 1.0 - ty), (j1, ty)] {
                let (a, b) = (at(i0, j, k), at(i1, j, k));
                let w = wz * wy;
                for c in 0..3 {
                    out[c] += w * (a[c] + (b[c] - a[c]) * tx);
                }
            }
        }
        vec3f(out[0], out[1], out[2])
    }
}

/// The nave's air: how much it takes out and scatters of the room's diffuse light (`haze`, per metre), the dust's
/// colour, how much the motes scatter of the sun's light through the glass (`motes`, per metre), the sky's light it
/// scatters toward a viewer looking each way (the stone's, even, and the windows' through the dust's phase, by view
/// direction), the sunlit windows' beams (none when the sun is down), in groups: the clerestory's on the sun's side by
/// bay, the aisle's by bay, then each sunlit end window alone; and the sun's light outside the beams (`Glow`).
#[derive(Clone, Debug)]
pub struct Air {
    pub haze: f32,
    pub dust: Vec3f,
    pub motes: f32,
    /// The colour the light through the glass and its lead gives the haze (nave.rs `GLASS_HAZE`), luminance one: laid
    /// on the veil and the glass's lobe, not on the shafts.
    pub glass_haze: Vec3f,
    /// The stone's even radiance the air scatters: the sky's part, the sun's per unit of its irradiance and the two
    /// put together for the light's sun.
    pub ambient: Vec3f,
    sky_ambient: Vec3f,
    sun_ambient: Vec3f,
    veil: Vec<Vec3f>,
    beams: Vec<Beam>,
    groups: Vec<Group>,
    glow: Option<Glow>,
}

/// Beams read together: the seat of their first window (its wall's frame and glass plane, the same for all), their
/// design, the farthest any reaches, their first in `Air::beams`, how many, the bay that steps them (0 for one
/// window alone), and the box round all their prisms (`lo`, `hi`): a view ray that misses it crosses none of them.
#[derive(Clone, Debug)]
struct Group {
    seat: usize,
    rc: Recess,
    reach: f32,
    first: usize,
    count: usize,
    bay: f32,
    lo: Vec3f,
    hi: Vec3f,
}

/// The part of [`t0`, `t1`] of the ray from `o` along `d` (its reciprocal `inv`) inside the box `lo`..`hi`.
#[inline]
fn in_box(t: (f32, f32), o: Vec3f, inv: Vec3f, lo: Vec3f, hi: Vec3f) -> (f32, f32) {
    let (mut t0, mut t1) = t;
    for (o, inv, lo, hi) in [(o.x, inv.x, lo.x, hi.x), (o.y, inv.y, lo.y, hi.y), (o.z, inv.z, lo.z, hi.z)] {
        if inv.is_finite() {
            let (a, b) = ((lo - o) * inv, (hi - o) * inv);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        } else if o < lo || o > hi {
            return (1.0, 0.0);
        }
    }
    (t0, t1)
}

/// A cookie being built: each row of its light grid and of its depth grid, filled by one call each.
struct Rows {
    light: Vec<Mutex<Vec<[f32; 7]>>>,
    depth: Vec<Mutex<Vec<f32>>>,
}

/// What a beam's cookie is measured over: its window (where it stands, its design and glass), the cookie's corner
/// and its two grids' sizes.
struct Plan<'a> {
    si: usize,
    seat: &'a Seat,
    rc: &'a Recess,
    glass: &'a Glazing,
    u0: f32,
    v0: f32,
    n: (usize, usize),
    nd: (usize, usize),
}

impl Plan<'_> {
    /// The room's point of the glass at (`u`, `v`) of this window.
    fn room(&self, u: f32, v: f32) -> Vec3f {
        self.seat.at(self.seat.glass, u, self.rc.spring + v)
    }

    /// The glass's light at a light cell's middle, times the cell's share of glass (its bars' edges filtered over the
    /// cell): what keeps its way, the luminance of all it lets through, and all it lets through.
    fn light(&self, i: usize, j: usize) -> [f32; 7] {
        let (u, v) = (self.u0 + (i as f32 + 0.5) * CELL, self.v0 + (j as f32 + 0.5) * CELL);
        let win = &self.rc.win;
        let probe = win.probe(u, v, 0.3);
        let share = (0.5 - probe.sd / CELL).clamp(0.0, 1.0);
        if share <= 0.0 {
            return [0.0; 7];
        }
        let g = pane(win, &probe.part, (-probe.sd).max(0.0), self.glass, CELL);
        let t = g.t * (g.keeps * share);
        let all = g.t * share;
        [t.x, t.y, t.z, 0.2126 * all.x + 0.7152 * all.y + 0.0722 * all.z, all.x, all.y, all.z]
    }

    /// How far along the sun's way into the building the beam from a depth cell's middle runs before stone stops it:
    /// 0 outside the window or where the reveal shuts it (its mouth at the face or a deeper order: nave.rs
    /// `Recess::throats`), else to the face and one cast on from there.
    fn depth(&self, nave: &Nave, sun: Vec3f, i: usize, j: usize) -> f32 {
        let (u, v) = (self.u0 + (i as f32 + 0.5) * DEPTH_CELL, self.v0 + (j as f32 + 0.5) * DEPTH_CELL);
        let (rc, seat) = (self.rc, self.seat);
        if rc.win.outer(u, v) > DEPTH_CELL {
            return 0.0;
        }
        let g = self.room(u, v);
        let toward = sun.dot(seat.into).abs();
        let to_face = (seat.glass - seat.face) / toward;
        for (e, s) in rc.throats() {
            let (ue, ve) = seat.uv(rc, g - sun * ((seat.glass - seat.face - e) / toward));
            if rc.win.outer(ue, ve) > s {
                return 0.0;
            }
        }
        let f = g - sun * to_face;
        let start = 0.05;
        let hit = nave.cast(f - sun * start, -sun, 1.0e-4);
        to_face + start + hit.t.min(1.0e4)
    }
}

impl Air {
    /// The air of `nave` under `light`: the room's even light from its windows and probes, and each sunlit window's
    /// cookie. `run(n, f)` must call f(i) for every i in 0..n; it spreads the cookies over the caller's workers.
    pub fn new(nave: &Nave, light: &Light, windows: &Windows, sky: &Probes, sun_part: &Probes, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Air {
        let (sky_ambient, veil) = Self::room_light(nave, &light.sky_part(), windows, sky);
        let sun_ambient = Self::stone_light(nave, sun_part);
        let ambient = sky_ambient + mul3(sun_ambient, light.sun_e);
        let sun = light.sun;
        let mut air = Air { haze: nave.haze, dust: nave.dust, motes: nave.motes, glass_haze: nave.glass_haze, ambient, sky_ambient, sun_ambient, veil, beams: Vec::new(), groups: Vec::new(), glow: None };
        if sun.y <= 0.0 {
            return air;
        }
        // the windows the sun shines on, in their seats' order: the clerestory's on the sun's side, then the aisle's,
        // each bay, as groups; then the end walls', each alone
        let mut plans = Vec::new();
        let sides = 4 * nave.bays as usize;
        for (si, seat) in nave.seats.iter().enumerate() {
            if sun.dot(seat.into) < 1.0e-3 || seat.door {
                continue;
            }
            let rc = nave.recess(seat);
            let (l, sill, r, top) = rc.win.extent();
            let n = (((r - l) / CELL).ceil() as usize, ((top - sill) / CELL).ceil() as usize);
            let nd = (((r - l) / DEPTH_CELL).ceil() as usize, ((top - sill) / DEPTH_CELL).ceil() as usize);
            let bay = if si < sides { nave.bay } else { 0.0 };
            let starts = air.groups.last().map_or(true, |g| g.bay == 0.0 || bay == 0.0 || nave.seats[g.seat].wall != seat.wall);
            if starts {
                air.groups.push(Group { seat: si, rc: rc.clone(), reach: 0.0, first: plans.len(), count: 0, bay, lo: Vec3f::default(), hi: Vec3f::default() });
            }
            if let Some(g) = air.groups.last_mut() {
                g.count += 1;
            }
            plans.push(Plan { si, seat, rc, glass: nave.glazing(si), u0: l, v0: sill, n, nd });
        }
        let rows: Vec<Rows> = plans
            .iter()
            .map(|p| Rows {
                light: (0..p.n.1).map(|_| Mutex::new(Vec::new())).collect(),
                depth: (0..p.nd.1).map(|_| Mutex::new(Vec::new())).collect(),
            })
            .collect();
        // one job a row of either grid
        let mut jobs = Vec::new();
        for (b, p) in plans.iter().enumerate() {
            jobs.extend((0..p.n.1).map(|j| (b, false, j)));
            jobs.extend((0..p.nd.1).map(|j| (b, true, j)));
        }
        let fill = |i: usize| {
            let Some(&(b, deep, j)) = jobs.get(i) else { return };
            let p = &plans[b];
            if deep {
                let row: Vec<f32> = (0..p.nd.0).map(|i| p.depth(nave, sun, i, j)).collect();
                if let Ok(mut out) = rows[b].depth[j].lock() {
                    *out = row;
                }
            } else {
                let row: Vec<[f32; 7]> = (0..p.n.0).map(|i| p.light(i, j)).collect();
                if let Ok(mut out) = rows[b].light[j].lock() {
                    *out = row;
                }
            }
        };
        run(jobs.len(), &fill);
        for (b, (p, r)) in plans.iter().zip(rows).enumerate() {
            // a row a skipped call never filled stays dark
            let mut data = Vec::with_capacity(p.n.0 * p.n.1);
            // the window's mean of all the light it lets through
            let mut mean_all = [0.0f64; 3];
            for row in r.light {
                let row = row.into_inner().unwrap_or_default();
                for i in 0..p.n.0 {
                    let t = row.get(i).copied().unwrap_or([0.0; 7]);
                    for c in 0..3 {
                        mean_all[c] += t[4 + c] as f64;
                    }
                    data.push([t[0], t[1], t[2], t[3]]);
                }
            }
            let mut depth = Vec::with_capacity(p.nd.0 * p.nd.1);
            for row in r.depth {
                let row = row.into_inner().unwrap_or_default();
                depth.extend((0..p.nd.0).map(|i| row.get(i).copied().unwrap_or(0.0)));
            }
            // the window's mean light over its whole grid, as a colour of luminance one (none for a window that lets
            // nothing through)
            let mut mean = [0.0f64; 3];
            for t in &data {
                for c in 0..3 {
                    mean[c] += t[c] as f64;
                }
            }
            let hue = |m: [f64; 3]| {
                let l = lum(m);
                if l > 1.0e-12 { vec3f((m[0] / l) as f32, (m[1] / l) as f32, (m[2] / l) as f32) } else { Vec3f::default() }
            };
            let (tint, tint_all) = (hue(mean), hue(mean_all));
            let map = EnvMap { width: p.n.0, height: p.n.1, data };
            let light = Arc::new(SummedArea::build(&map, |t| [lum([t[0] as f64, t[1] as f64, t[2] as f64]), t[3] as f64]));
            let reach = depth.iter().fold(0.0f32, |m, d| m.max(*d));
            if let Some(g) = air.groups.iter_mut().find(|g| b >= g.first && b < g.first + g.count) {
                g.reach = g.reach.max(reach);
            }
            air.beams.push(Beam { seat: p.si, mid: p.seat.mid, u0: p.u0, v0: p.v0, light, tint, tint_all, nd: p.nd, depth, reach });
        }
        // each group's box: its windows' glass grown by the margin the shafts are read over, swept back along the sun
        // as far as they are read
        let spread = SUN_ANGLE + GLASS_SPREAD;
        for g in &mut air.groups {
            let m = 0.5 * spread * g.reach + CELL;
            let (mut lo, mut hi) = (vec3f(f32::MAX, f32::MAX, f32::MAX), vec3f(f32::MIN, f32::MIN, f32::MIN));
            for beam in &air.beams[g.first..g.first + g.count] {
                let seat = &nave.seats[beam.seat];
                let rc = nave.recess(seat);
                let (l, sill, r, top) = rc.win.extent();
                let back = sun * -g.reach.max(beam.reach + DEPTH_SOFT);
                for (u, v) in [(l - m, sill - m), (r + m, sill - m), (l - m, top + m), (r + m, top + m)] {
                    let p = seat.at(seat.glass, u, rc.spring + v);
                    for q in [p, p + back] {
                        lo = vec3f(lo.x.min(q.x), lo.y.min(q.y), lo.z.min(q.z));
                        hi = vec3f(hi.x.max(q.x), hi.y.max(q.y), hi.z.max(q.z));
                    }
                }
            }
            (g.lo, g.hi) = (lo, hi);
        }
        // without motes the sun's light through the glass lights no air: no beams are read
        if air.motes > 0.0 {
            air.glow = Some(air.glow_lattice(nave, sun, windows, run));
        }
        air
    }

    /// The glass's forward lobe in the air (`Glow`), worked out at each cell of the lattice from each sunlit window
    /// as the cell sees it (`Windows::sight`): a Gaussian about `LOBE` round the sun's way, read as the mean of the
    /// window's cookie over the box on the glass where the lines from the cell within the lobe meet it (a box of the
    /// Gaussian's own area, so a window far smaller than the lobe gives the lobe's value times its solid angle and a
    /// window filling it gives its own light), dimmed by the air on its way from the glass.
    fn glow_lattice(&self, nave: &Nave, sun: Vec3f, windows: &Windows, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Glow {
        let lo = vec3f(-nave.outer - 1.5, -0.5, -1.5);
        let hi = vec3f(nave.outer + 1.5, nave.vault.crown + 1.0, nave.length + 1.5);
        let n = [((hi.x - lo.x) / GLOW_CELL).ceil() as usize, ((hi.y - lo.y) / GLOW_CELL).ceil() as usize, ((hi.z - lo.z) / GLOW_CELL).ceil() as usize];
        let mut beam_of = vec![usize::MAX; nave.seats.len()];
        for (b, beam) in self.beams.iter().enumerate() {
            beam_of[beam.seat] = b;
        }
        let motes = self.motes;
        let cell = |q: Vec3f| -> [f32; 3] {
            // a cell in the stone glows not (its trilinear read would carry it into the room beside the wall)
            if nave.field(q) < 0.0 {
                return [0.0; 3];
            }
            let mut lobe = Vec3f::default();
            windows.sight(nave, q, |w, _dir, _dist, _omega, vis| {
                let Some(beam) = self.beams.get(beam_of[w.seat]) else { return };
                let seat = &nave.seats[w.seat];
                let ci = sun.dot(seat.into);
                // where the line from the cell back along the sun meets the glass, and how far it runs
                let s = (seat.glass - q.dot(seat.into)) / ci;
                if ci <= 1.0e-3 || s <= 0.0 {
                    return;
                }
                let rc = nave.recess(seat);
                let g = q + sun * s;
                let (u, v) = (seat.s * (g.dot(seat.along) - beam.mid), g.y - rc.spring);
                // the beam's own depth grid: a cell behind the stone that stops the lines from the glass in the lobe
                // (a pier, the spandrel over the far arcade, the vault, a wall) takes none of this window's lobe
                let h = 1.25 * LOBE * s / ci.sqrt();
                let lit = beam.reach_share(u, v, h, s, GLOW_CELL);
                if lit <= 0.0 {
                    return;
                }
                let c = padded(&beam.light, ((u - beam.u0) / CELL) as f64, ((v - beam.v0) / CELL) as f64, (h / CELL) as f64);
                lobe += beam.mixed_all(c[1]) * (MILK_FORWARD * ci * vis * lit * self.sun_through(s));
            });
            let lobe = lobe * (motes * MOTES_SEEN);
            [lobe.x, lobe.y, lobe.z]
        };
        let slices: Vec<Mutex<Vec<[f32; 3]>>> = (0..n[2]).map(|_| Mutex::new(Vec::new())).collect();
        let fill = |k: usize| {
            let Some(slice) = slices.get(k) else { return };
            let mut out = Vec::with_capacity(n[0] * n[1]);
            for j in 0..n[1] {
                for i in 0..n[0] {
                    out.push(cell(lo + vec3f((i as f32 + 0.5) * GLOW_CELL, (j as f32 + 0.5) * GLOW_CELL, (k as f32 + 0.5) * GLOW_CELL)));
                }
            }
            if let Ok(mut s) = slice.lock() {
                *s = out;
            }
        };
        run(n[2], &fill);
        let mut cells = Vec::with_capacity(n[0] * n[1] * n[2]);
        for s in slices {
            let s = s.into_inner().unwrap_or_default();
            cells.extend((0..n[0] * n[1]).map(|i| s.get(i).copied().unwrap_or([0.0; 3])));
        }
        let lit = |i: usize, j: usize, k: usize| {
            let c = cells[(k * n[1] + j) * n[0] + i];
            c[0] + c[1] + c[2] > 0.0
        };
        let mut open = Vec::with_capacity(cells.len());
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    let (i1, j1, k1) = ((i + 1).min(n[0] - 1), (j + 1).min(n[1] - 1), (k + 1).min(n[2] - 1));
                    open.push([(i, j, k), (i1, j, k), (i, j1, k), (i1, j1, k), (i, j, k1), (i1, j, k1), (i, j1, k1), (i1, j1, k1)].iter().any(|&(i, j, k)| lit(i, j, k)));
                }
            }
        }
        Glow { lo, n, cells, open }
    }

    /// The direction of the veil table's entry (`i` round, `j` up).
    fn veil_dir(i: usize, j: usize) -> Vec3f {
        let az = (i as f32 + 0.5) / VEIL_AZ as f32 * std::f32::consts::TAU;
        let el = ((j as f32 + 0.5) / VEIL_EL as f32 - 0.5) * std::f32::consts::PI;
        vec3f(el.cos() * az.sin(), el.sin(), el.cos() * az.cos())
    }

    /// The points of the nave's air the room's light is measured over: two a bay along it, three across, five up.
    fn air_points(nave: &Nave) -> Vec<Vec3f> {
        let across = 0.6 * nave.face;
        let mut out = Vec::new();
        for j in 0..(2 * nave.bays) {
            let z = (j as f32 + 0.5) * 0.5 * nave.bay;
            for x in [-across, 0.0, across] {
                for y in [2.0, 7.0, 12.0, 17.0, 22.0] {
                    let p = vec3f(x, y, z);
                    if nave.field(p) >= 0.3 {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    /// The stone's mean radiance in `probes`' bounce over the nave's air (`air_points`): near even, so scattered at
    /// its mean; each point's irradiance on a cube's six faces is the light from all round weighed by |x| + |y| + |z|,
    /// whose mean over the sphere is 1.5.
    fn stone_light(nave: &Nave, probes: &Probes) -> Vec3f {
        let faces = [vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0)];
        let points = Self::air_points(nave);
        let mut stone = Vec3f::default();
        for p in &points {
            for n in faces {
                stone += probes.at(nave, *p, n);
            }
        }
        stone / (6.0 * std::f32::consts::PI * points.len().max(1) as f32)
    }

    /// The sky's light the dust scatters toward the viewer, over the nave's air (`air_points`): the stone's
    /// (`stone_light` of the bounce's sky part), and the windows' (each a small bright source, scattered toward each
    /// view direction of the table by the dust's phase: the side windows reach a view down the nave at about half the
    /// even rate, a view toward the windows at several times it). The stone's mean radiance and the windows' table.
    fn room_light(nave: &Nave, light: &Light, windows: &Windows, probes: &Probes) -> (Vec3f, Vec<Vec3f>) {
        let dirs: Vec<Vec3f> = (0..VEIL_EL).flat_map(|j| (0..VEIL_AZ).map(move |i| Self::veil_dir(i, j))).collect();
        let mut table = vec![Vec3f::default(); dirs.len()];
        let points = Self::air_points(nave);
        for p in &points {
            windows.glow_at(nave, light, *p, |w, l| {
                for (t, d) in table.iter_mut().zip(&dirs) {
                    *t += l * hg_phase(w.dot(*d), DUST_G);
                }
            });
        }
        let n = points.len().max(1) as f32;
        for t in &mut table {
            *t = *t / n;
        }
        (Self::stone_light(nave, probes), table)
    }

    /// The air under a sun of irradiance `sun_e` (its direction, the sky and the glass as they were): the sun's bounce
    /// in the veil put together again; its beams and the glass's lobe are read per unit of it.
    pub fn sun_to(&mut self, sun_e: Vec3f) {
        self.ambient = self.sky_ambient + mul3(self.sun_ambient, sun_e);
    }

    /// The room's light the dust scatters toward a viewer looking along `d` (per unit of scattering): the stone's
    /// mean and the windows' read from the table between its four nearest directions.
    fn room_seen(&self, d: Vec3f) -> Vec3f {
        let az = d.x.atan2(d.z).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * VEIL_AZ as f32 - 0.5;
        let el = ((d.y.clamp(-1.0, 1.0).asin() / std::f32::consts::PI + 0.5) * VEIL_EL as f32 - 0.5).clamp(0.0, (VEIL_EL - 1) as f32);
        let (fi, ti) = (az.floor(), az - az.floor());
        let i0 = (fi as i32).rem_euclid(VEIL_AZ as i32) as usize;
        let i1 = (i0 + 1) % VEIL_AZ;
        let (j0, tj) = (el.floor() as usize, el - el.floor());
        let j1 = (j0 + 1).min(VEIL_EL - 1);
        let at = |i: usize, j: usize| self.veil[j * VEIL_AZ + i];
        let low = at(i0, j0) + (at(i1, j0) - at(i0, j0)) * ti;
        let high = at(i0, j1) + (at(i1, j1) - at(i0, j1)) * ti;
        self.ambient + low + (high - low) * tj
    }

    /// The share of a surface's light `t` away that the air lets through.
    #[inline]
    pub fn through(&self, t: f32) -> f32 {
        (-self.haze * t).exp()
    }

    /// The share of the sun's light through the glass that keeps its way `s` along it from the glass: the air takes
    /// out its own and the motes what they scatter of it past their forward peak (`sun_out`).
    #[inline]
    pub fn sun_through(&self, s: f32) -> f32 {
        (-sun_out(self.haze, self.motes) * s).exp()
    }

    /// A surface's radiance `rgb` seen along `d` through `t` of air: dimmed by it, and the veil the room's light in
    /// that air scatters toward the viewer laid over it.
    #[inline]
    pub fn veil(&self, rgb: Vec3f, d: Vec3f, t: f32) -> Vec3f {
        let tr = self.through(t);
        rgb * tr + mul3(mul3(self.dust, self.glass_haze), self.room_seen(d)) * (1.0 - tr)
    }

    /// The sun's light the dust in the sunlit windows' beams scatters toward a viewer at `o` looking along `d`, up to
    /// a surface `t_end` away.
    pub fn beams(&self, nave: &Nave, light: &Light, o: Vec3f, d: Vec3f, t_end: f32) -> Vec3f {
        if self.glow.is_none() {
            return Vec3f::default();
        }
        let sun = light.sun;
        let spread = SUN_ANGLE + GLASS_SPREAD;
        let inv = vec3f(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut sum = Vec3f::default();
        for g in &self.groups {
            let boxed = in_box((0.0, t_end.min(1.0e4)), o, inv, g.lo, g.hi);
            if boxed.0 >= boxed.1 {
                continue;
            }
            let (seat, rc, reach) = (&nave.seats[g.seat], &g.rc, g.reach);
            // along the ray: how far the point lies from the glass along the sun (s), and where that line meets the
            // glass (y up from the springing, along the wall), each linear in t
            let toward = sun.dot(seat.into);
            let s0 = (seat.glass - o.dot(seat.into)) / toward;
            let s1 = -d.dot(seat.into) / toward;
            let (v0, v1) = (o.y + sun.y * s0 - rc.spring, d.y + sun.y * s1);
            let sa = sun.dot(seat.along);
            let (z0, z1) = (o.dot(seat.along) + sa * s0, d.dot(seat.along) + sa * s1);
            let (l, sill, r, top) = rc.win.extent();
            let m = 0.5 * spread * reach + CELL;
            let mut span = clip(boxed, s0, s1, 0.0, reach);
            span = clip(span, v0, v1, sill - m, top + m);
            if span.0 >= span.1 {
                continue;
            }
            // the bays whose windows the line's foot passes (a window alone is its own)
            let (k0, k1) = if g.bay > 0.0 {
                let (za, zb) = (z0 + z1 * span.0, z0 + z1 * span.1);
                let k0 = ((za.min(zb) - m) / g.bay).floor().max(0.0) as usize;
                let k1 = ((za.max(zb) + m) / g.bay).floor();
                if k1 < 0.0 {
                    continue;
                }
                (k0, (k1 as usize).min(g.count.saturating_sub(1)))
            } else {
                (0, 0)
            };
            for k in k0..=k1 {
                let beam = &self.beams[g.first + k];
                let (u0, u1) = (seat.s * (z0 - beam.mid), seat.s * z1);
                let mut part = clip(span, u0, u1, l - m, r + m);
                part = clip(part, s0, s1, 0.0, beam.reach + DEPTH_SOFT);
                if part.0 >= part.1 {
                    continue;
                }
                sum += self.march(beam, part, (s0, s1), (u0, u1), (v0, v1), spread);
            }
        }
        // the beam carries the share of the sun the glass lets keep its way, as the pools it makes do; the glass's
        // milky lobe goes about the sun's way too. The motes are seen past their forward peak (`MOTES_SEEN`, `SEEN_G`):
        // what keeps its way in the peak is the beam itself. The lobe's air takes the glass's colour (`glass_haze`); the
        // shafts keep their window's own
        let phase = hg_phase(d.dot(sun), SEEN_G);
        let glow = mul3(self.glow_along(o, d, t_end) * phase, self.glass_haze);
        let along = sum * (SUN_DIRECT * self.motes * MOTES_SEEN * phase) + glow;
        mul3(mul3(along, light.sun_e), self.dust)
    }

    /// The glass's forward lobe (`Glow`) the motes along the ray from `o` along `d` scatter toward the viewer up to a
    /// surface `t_end` away, per unit of the sun's irradiance and of the phase: the lattice read a cell apart (a ray
    /// whose run through the lattice's box is longer than `GLOW_STEPS` cells in that many even steps of it, halved for a
    /// ray that ends early in the box), each dimmed by the air on to the viewer. The last step
    /// is the part of a cell left before the surface, weighed by its length, so the sum grows smoothly with the ray's
    /// length and no step count shows as a contour. Six even steps on any ray read a 3 to 5 m column of glow 10 m
    /// apart on a view down the nave: it lit an aisle's wall up to 0.45 of a stop and cut it off along a line.
    #[inline]
    fn glow_along(&self, o: Vec3f, d: Vec3f, t_end: f32) -> Vec3f {
        let Some(glow) = &self.glow else { return Vec3f::default() };
        let reach = t_end.min(GLOW_REACH);
        // the steps are spaced by how far the ray runs through the lattice, not by where it meets a surface: rays side by
        // side read the lattice at the same points whatever depth their surfaces lie at, so the mouldings of a wall
        // behind the glow do not each move the steps over the beams (a step a tenth of the ray read a 2 m beam at one
        // or two points, which as the steps moved showed as vertical bands down the wall)
        let (lo, n) = (glow.lo, glow.n);
        let hi = lo + vec3f(n[0] as f32, n[1] as f32, n[2] as f32) * GLOW_CELL;
        let inv = vec3f(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let through = in_box((0.0, GLOW_REACH), o, inv, lo, hi).1.clamp(reach, GLOW_REACH);
        let coarse = GLOW_CELL.max(through / GLOW_STEPS as f32);
        // a ray that meets its surface early in a long box (a pier across the nave) read so far apart that a beam
        // between fell on one step or none: its steps are halved, octave by octave, until it reads about every quarter
        // of its length (never closer than a cell). The steps stay on the octave's places, the same for its neighbours
        // whatever their depths; across the last quarter of an octave the two octaves' sums blend, so no depth shows
        // a contour where the steps halve
        let need = GLOW_CELL.max(0.25 * reach);
        if coarse <= need {
            return self.glow_sum(glow, o, d, reach, coarse);
        }
        let lv = (coarse / need).log2();
        let dt = coarse / lv.floor().exp2();
        let w = sstep(0.75, 1.0, lv - lv.floor());
        let s = self.glow_sum(glow, o, d, reach, dt);
        if w <= 0.0 {
            return s;
        }
        s + (self.glow_sum(glow, o, d, reach, 0.5 * dt) - s) * w
    }

    /// The glow lattice's reads along the ray from `o` along `d` up to `reach`, `dt` apart, each dimmed by the air on
    /// to the viewer, the last the part of a step left before the surface, weighed by its length.
    #[inline]
    fn glow_sum(&self, glow: &Glow, o: Vec3f, d: Vec3f, reach: f32, dt: f32) -> Vec3f {
        let whole = (reach / dt).floor();
        let last = reach - whole * dt;
        // what the air lets through over a step and over the first half step
        let x = self.haze * dt;
        let fade = (-x).exp();
        let mut tr = (-0.5 * x).exp();
        let mut lobe = Vec3f::default();
        for k in 0..whole as usize {
            lobe += glow.at(o + d * ((k as f32 + 0.5) * dt)) * tr;
            tr *= fade;
        }
        lobe = lobe * dt;
        if last > 0.0 {
            let t = whole * dt + 0.5 * last;
            lobe += glow.at(o + d * t) * ((-self.haze * t).exp() * last);
        }
        lobe
    }

    /// The glass's light let through to the steps across one beam over `part` of the ray, each step's weight its
    /// length and what the air takes out of the light on its way from the glass and on to the viewer.
    fn march(&self, beam: &Beam, part: (f32, f32), s: (f32, f32), u: (f32, f32), v: (f32, f32), spread: f32) -> Vec3f {
        let len = part.1 - part.0;
        let on_glass = len * (u.1 * u.1 + v.1 * v.1).sqrt();
        let s_mid = (s.0 + s.1 * 0.5 * (part.0 + part.1)).max(0.0);
        let blur = spread * s_mid + CELL;
        let n = (on_glass / blur).max(len * s.1.abs() / DEPTH_STEP).ceil().clamp(2.0, MOST_STEPS);
        let dt = len / n;
        let step_on_glass = on_glass / n;
        let soft = DEPTH_SOFT.max(0.5 * dt * s.1.abs());
        let mut sum = Vec3f::default();
        for i in 0..n as usize {
            let t = part.0 + (i as f32 + 0.5) * dt;
            let sd = s.0 + s.1 * t;
            if sd <= 0.0 {
                continue;
            }
            let (uu, vv) = (u.0 + u.1 * t, v.0 + v.1 * t);
            let lit = beam.lit(uu, vv, sd, soft);
            if lit <= 0.0 {
                continue;
            }
            let half = 0.5 * (spread * sd + step_on_glass) / CELL;
            let x = ((uu - beam.u0) / CELL) as f64;
            let y = ((vv - beam.v0) / CELL) as f64;
            // dark past the window's grid (`padded`): the margin round the window only bounds the work, so the shaft
            // fades over its spread past the glass's edge and carries no light the glass does not let through
            let c = padded(&beam.light, x, y, half as f64)[0];
            let w = lit * (-self.haze * t - sun_out(self.haze, self.motes) * sd).exp() * dt;
            sum += beam.mixed(c) * w;
        }
        sum
    }
}
