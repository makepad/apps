//! The nave's windows as lights (plan hdri-cathedral, stage 1), built once per nave.
//!
//! Each window is its glass's outline on the glass's plane, cut into three panels (the lower and upper halves of
//! its lights and its head; a great window into columns of these, `PANEL`), each holding the mean of what its glass
//! lets through (bars, leads and iron counted), measured once on a grid. What a window sends into the room toward a
//! point is that mean times the outside seen through it in that direction: the sky looking up through a window, under
//! the horizon the ground (or, for the clerestory, the aisles' lead roofs right outside, which cuts the light a vault
//! web over its windows gets straight from them), and the sun's light scattered by the glass's milkiness on the
//! sun's side of the building (taken out of the sun's beam: `SUN_DIRECT`). A point gets each panel's light by the
//! exact form factor of its outline when it is near (Lambert's formula, as room.rs `Opening::on` does for a
//! rectangle, here for any outline cut by the point's horizon), as a small source farther off; only the part of the
//! glass its reveal's mouth lets the point see (`Mouth`: a point beside or over a window, close to its wall, sees
//! little of glass a metre deep), and only as far as the arcade's openings and the piers let it through (`seen`).
//!
//! A window's light turns slowly a few metres from it, so the far windows' light is held on a grid (`bake`: the
//! probes' layout three times finer, a cube of six faces at each, every window weighed by `WindowLight::far_share`)
//! with the probes' bounce added to it (`add_bounce`), and a point works out only the windows near it or near its own
//! wall in front of them, listed by where it lies (`Cells`).
//!
//! `sun_path` follows the sun's ray from a point to the glass it would leave through on the sun's side (the
//! clerestory's, an aisle's or an end wall's): a cheap conservative test that lets a shaded point skip the exact sun
//! ray, and how far the sun's light runs through the nave's air to it.
//!
//! Cost: building it is about 2,000 glass lookups a window and the grid (about 20,000 probes, each window's light on
//! six faces where it holds any, worked out as exactly as `BAKE` says: a second or two spread over the workers); a
//! lookup reads the grid (eight probes) and works out the one to three windows listed for its cell, a few flops a
//! panel, the exact form factor (about 17 edges) only for panels close by.

use makepad_draw::*;

use super::glass::{pane, Glazing, Palette};
use super::light::Light;
use super::nave::{Nave, Recess, Seat, Space};
use super::probes::Probes;
use super::section::IMPOST;

/// The most corners a panel's outline has (the head: its springing line, three points up each arc and the apex).
const CORNERS: usize = 9;
/// The segments each side of a head's arch is cut into.
const ARC: usize = 4;
/// The widest a window's panel is (m): a great window is cut into columns, each lit by its own panels, so near it the
/// exact outline is worked out only for the columns close by.
const PANEL: f32 = 3.5;
/// The grid a panel's mean transmittance is measured on (m).
const CELL: f32 = 0.1;
/// Within `near` of its own sizes a panel is lit by its exact outline, past the next one as a small source; past `far`
/// of its sizes a whole window is one small source, past the next all of it (`Reach`). A small source over-reads a
/// panel seen square on by about 1 / (pi s^2) at s of its sizes (8 % at two, 3 % at three and a half) and under-reads
/// one seen at a slant by a few percent, so the grid, which holds the far windows' light for every lookup near it, is
/// worked out with the outlines far out (`BAKE`) at the build's cost; a lookup works out only the windows near it,
/// which mostly lie within one of their panels' sizes, so its small sources begin sooner (`LOOKUP`).
#[derive(Clone, Copy, Debug)]
struct Reach {
    near: f32,
    far: f32,
}
const LOOKUP: Reach = Reach { near: 1.0, far: 2.0 };
const BAKE: Reach = Reach { near: 2.5, far: 3.0 };
/// The share of the sun on a window's outer face that its glass scatters, evenly and into a forward lobe about
/// `LOBE` (rad) wide round the sun's direction: old glass is seedy, corroded and dirty, so a window on the sun's
/// side of the building glows brighter than its twin in the shade, most of all looking toward the sun.
const MILK_EVEN: f32 = 0.08;
pub(super) const MILK_FORWARD: f32 = 0.15;
pub(super) const LOBE: f32 = 0.30;
/// The share of the sun's light through the glass that keeps its way (the rest the milkiness scatters): what the
/// sun's beam, its pools and its shafts carry.
pub(super) const SUN_DIRECT: f32 = 1.0 - MILK_EVEN - MILK_FORWARD;
const HALF_PI: f32 = 0.5 * std::f32::consts::PI;
/// Over the quarter of the sphere an upright face sees above the horizon, with `o` the face's normal and `p` level
/// across it: the integrals of o.d, (o.d)^2, (o.d)^3 and (p.d)^2 o.d, then the same each times the square root of the
/// direction's height (`Windows::sky_on`; numerically, 2000 x 4000 cells).
const SKY_ON: [[f32; 4]; 2] = [
    [HALF_PI, std::f32::consts::FRAC_PI_3, std::f32::consts::FRAC_PI_4, std::f32::consts::FRAC_PI_8],
    [0.958515, 0.598401, 0.426007, 0.213004],
];
/// The most corners a panel's outline has once cut by its reveal's mouth (four more) and the point's horizon (one).
const CLIPPED: usize = CORNERS + 5;
/// A pier's radius as an occluder of window light (m): the core and its shafts.
const PIER_R: f32 = 0.9;

/// A part of a window's glass: its outline in the room's frame, its middle, area and size, and the mean of what
/// its glass lets through.
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    corners: [Vec3f; CORNERS],
    n: usize,
    pub centre: Vec3f,
    pub area: f32,
    size: f32,
    /// Half its height (m).
    half_h: f32,
    /// Its box on the glass: along the wall (its seat's `along`) from, to and y from, to.
    bounds: [f32; 4],
    pub t: Vec3f,
    /// The mean of what its paint scatters of `t` (glass.rs `Pane::keeps`): an even glow of the sun on its glass.
    pub ts: Vec3f,
}

/// What of a window's glass a point sees past its reveal: the boxes of the mouth (the outline grown by the splay, on
/// the wall's face) and of each moulded order behind it, seen from the point and carried back onto the glass's
/// plane, the part all of them let through, as along the wall from, to and y from, to.
/// A point in front of the face sees its glass through that box; the box narrows the closer the point stands to
/// the wall and the farther to the side, until a point on the wall beside the window sees none of it.
#[derive(Clone, Copy, Debug)]
struct Mouth([f32; 4]);

impl Mouth {
    /// Everything seen (a point inside the reveal, past the mouth).
    const OPEN: Mouth = Mouth([f32::MIN, f32::MAX, f32::MIN, f32::MAX]);
    /// Nothing seen.
    const SHUT: Mouth = Mouth([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);

    /// The share of the box `b` (along from, to, y from, to) inside the mouth.
    fn share(&self, b: &[f32; 4]) -> f32 {
        let m = &self.0;
        let along = (b[1].min(m[1]) - b[0].max(m[0])).max(0.0) / (b[1] - b[0]).max(1.0e-6);
        let up = (b[3].min(m[3]) - b[2].max(m[2])).max(0.0) / (b[3] - b[2]).max(1.0e-6);
        along * up
    }

    /// Whether the box `b` lies wholly inside the mouth.
    fn holds(&self, b: &[f32; 4]) -> bool {
        let m = &self.0;
        b[0] >= m[0] && b[1] <= m[1] && b[2] >= m[2] && b[3] <= m[3]
    }

    /// The outline `corners` (on the glass's plane of a wall running along `along`) cut to the mouth, into `out`:
    /// its corner count.
    fn clip(&self, along: Vec3f, corners: &[Vec3f], out: &mut [Vec3f; CLIPPED]) -> usize {
        let mut a = [Vec3f::default(); CLIPPED];
        let mut n = corners.len().min(CLIPPED);
        a[..n].copy_from_slice(&corners[..n]);
        // one side of the box at a time (Sutherland and Hodgman): the coordinate (along or y), the bound, which side
        for (axis, bound, keep_above) in [(0, self.0[0], true), (0, self.0[1], false), (1, self.0[2], true), (1, self.0[3], false)] {
            let coord = |v: Vec3f| if axis == 0 { v.dot(along) } else { v.y };
            let inside = |v: Vec3f| if keep_above { coord(v) >= bound } else { coord(v) <= bound };
            let mut m = 0;
            for i in 0..n {
                let (p, q) = (a[i], a[(i + 1) % n]);
                let (pi, qi) = (inside(p), inside(q));
                if pi && m < CLIPPED {
                    out[m] = p;
                    m += 1;
                }
                if pi != qi && m < CLIPPED {
                    let (cp, cq) = (coord(p), coord(q));
                    out[m] = p + (q - p) * ((bound - cp) / (cq - cp));
                    m += 1;
                }
            }
            n = m;
            a[..n].copy_from_slice(&out[..n]);
            if n < 3 {
                return 0;
            }
        }
        n
    }
}

/// One window as a light: its seat (nave.rs `Seat`: its wall, where it stands in it, the space it lights), its
/// glass (palette and seed), its panels, and the whole window's middle, area and mean transmittance.
#[derive(Clone, Debug)]
pub struct WindowLight {
    pub seat: usize,
    pub wall: u8,
    pub k: i32,
    /// The side of the nave its wall stands on (0 for an end wall), the space it lights and whether it looks down on
    /// the aisles' roofs.
    pub side: f32,
    pub space: Space,
    roofed: bool,
    /// Its wall's normal into the stone and the axis it runs along.
    into: Vec3f,
    along: Vec3f,
    pub palette: Palette,
    pub seed: u32,
    pub panels: Vec<Panel>,
    pub centre: Vec3f,
    pub area: f32,
    pub t: Vec3f,
    pub ts: Vec3f,
    size: f32,
    half_h: f32,
    /// The farthest a corner lies from its middle.
    reach: f32,
    /// Its box on the glass (as `Panel::bounds`), its reveal's narrowest openings (`Recess::throats`: the mouth's box
    /// on the wall's face, then the last order's where it begins and at the tracery's front, each with how far in from
    /// the face it stands), the face (as `q · into`) and how far behind it the glass lies.
    bounds: [f32; 4],
    mouth: [([f32; 4], f32); 3],
    face: f32,
    depth: f32,
}

/// Where a point's air lies, for which windows it can see: the nave, an aisle or the gallery's passage on a side,
/// or inside a window's reveal in wall `wall` (seat `seat`, -1 for none), which sees out of its own reveal only and
/// of the other walls' windows what the space it opens into (`aisle` on side `sigma`, or the nave) sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Nave,
    Aisle(f32),
    Passage(f32),
    Reveal { seat: i32, wall: u8, aisle: bool, sigma: f32 },
}

/// The nave's windows, and the light of the far ones held on the probes' grid (`bake`): each window's share by its
/// distance (`far_share`) on the six faces of a cube at every probe of the space, read as the probes' bounce is.
#[derive(Clone, Debug)]
pub struct Windows {
    pub list: Vec<WindowLight>,
    /// The far windows' grid (`bake`): the sky's part and the sun's per unit of its irradiance, and the two put
    /// together for the light's sun.
    far_sky: Option<Probes>,
    far_sun: Option<Probes>,
    far: Option<Probes>,
    /// The far windows' grid with the probes' bounce added (`add_bounce`): the room's light but the near windows'.
    room: Option<Probes>,
    /// Which windows a point works out itself, by where it lies (`Cells`).
    cells: Option<Cells>,
}

/// The windows a point may work out itself (whose `far_share` is under one somewhere near it), listed for each cell
/// of a lattice `CELL_M` on a side over the building: its corner, its cells along x, y and z, each cell's first entry
/// in `list` (and the next cell's, its end) and the windows by their number in `Windows::list`. A point off the
/// lattice works out every window.
#[derive(Clone, Debug)]
struct Cells {
    lo: Vec3f,
    n: [usize; 3],
    start: Vec<u32>,
    list: Vec<u16>,
}

const CELL_M: f32 = 1.0;

impl Cells {
    fn new(nave: &Nave, windows: &[WindowLight]) -> Cells {
        let lo = vec3f(-nave.outer - 1.5, -0.5, -1.5);
        let hi = vec3f(nave.outer + 1.5, nave.vault.crown + 1.0, nave.length + 1.5);
        let n = [((hi.x - lo.x) / CELL_M).ceil() as usize, ((hi.y - lo.y) / CELL_M).ceil() as usize, ((hi.z - lo.z) / CELL_M).ceil() as usize];
        // a cell's corners lie within half its diagonal of its middle, so a window is listed where its share is
        // under one within that of the middle
        let r = 0.5 * CELL_M * 3.0f32.sqrt();
        let mut start = Vec::with_capacity(n[0] * n[1] * n[2] + 1);
        let mut list = Vec::new();
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    start.push(list.len() as u32);
                    let c = lo + vec3f((i as f32 + 0.5) * CELL_M, (j as f32 + 0.5) * CELL_M, (k as f32 + 0.5) * CELL_M);
                    for (wi, w) in windows.iter().enumerate() {
                        if w.near_within(c, r) {
                            list.push(wi as u16);
                        }
                    }
                }
            }
        }
        start.push(list.len() as u32);
        Cells { lo, n, start, list }
    }

    /// The windows listed for the cell `p` lies in, none when it lies off the lattice.
    #[inline]
    fn at(&self, p: Vec3f) -> Option<&[u16]> {
        let f = (p - self.lo) * (1.0 / CELL_M);
        if f.x < 0.0 || f.y < 0.0 || f.z < 0.0 {
            return None;
        }
        let (i, j, k) = (f.x as usize, f.y as usize, f.z as usize);
        if i >= self.n[0] || j >= self.n[1] || k >= self.n[2] {
            return None;
        }
        let c = (k * self.n[1] + j) * self.n[0] + i;
        Some(&self.list[self.start[c] as usize..self.start[c + 1] as usize])
    }
}

/// How much of a window's light a point takes from the grid (`Windows::bake`, `WindowLight::far_share`): none within
/// `FAR_FROM` of the window's glass (its box on the glass's plane, so a great window's far lights count as near as its
/// middle), all past `FAR_TO`, a smooth step between; and none within `WALL_FROM` of the window's own wall, all past
/// `WALL_TO`. Past a few metres a window's light turns slowly across the room, so the grid (the probes' laid out
/// `GRID_FINE` times finer: 0.7 to 1.1 m apart) holds it, and a point works out only the windows near it, where the
/// light changes fast: against every window worked out at every texel the views differ by a hundredth of a stop on the
/// whole and a fifth at most at their 1st and 99th percentiles (the reveal of a great window three metres off). Near
/// its own wall and in front of it or close beside it (within `BESIDE_FROM` of its box on the wall, none past
/// `BESIDE_TO`), a window's light turns sharply with what its reveal lets a point see (its reveal sees its own window
/// only, the wall's face none), which the grid in front of the wall (its first probes 0.6 m out, the next a metre on)
/// does not hold: there it is worked out. Farther along the wall its reveal shuts it off from the wall's face and the
/// grid's few percent of it are kept.
const FAR_FROM: f32 = 2.0;
const FAR_TO: f32 = 3.0;
const WALL_FROM: f32 = 0.6;
const WALL_TO: f32 = 1.64;
const BESIDE_FROM: f32 = 1.0;
const BESIDE_TO: f32 = 2.5;
const GRID_FINE: usize = 3;

fn ramp(x: f32, from: f32, to: f32) -> f32 {
    if x <= from {
        0.0
    } else if x >= to {
        1.0
    } else {
        smooth01((x - from) / (to - from))
    }
}

fn mul3(a: Vec3f, b: Vec3f) -> Vec3f {
    vec3f(a.x * b.x, a.y * b.y, a.z * b.z)
}

fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Light in two parts: the sky's (and the ground's and roofs') through the glass, and the sun's per unit of its
/// irradiance by channel (what the glass's milkiness scatters of it). Worked out together, as a window's form factors
/// are the same for both; kept apart in the far windows' grid so a change of the sun's strength or colour rescales
/// its part (`Windows::sun_to`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Split {
    pub sky: Vec3f,
    pub sun: Vec3f,
}

impl std::ops::Add for Split {
    type Output = Split;
    fn add(self, o: Split) -> Split {
        Split { sky: self.sky + o.sky, sun: self.sun + o.sun }
    }
}

impl std::ops::Sub for Split {
    type Output = Split;
    fn sub(self, o: Split) -> Split {
        Split { sky: self.sky - o.sky, sun: self.sun - o.sun }
    }
}

impl std::ops::Mul<f32> for Split {
    type Output = Split;
    fn mul(self, k: f32) -> Split {
        Split { sky: self.sky * k, sun: self.sun * k }
    }
}

/// The angle between two unit directions from the sine `s` (>= 0) and the cosine `c` of it: atan2(s, c) by a
/// polynomial (minimax on the octant, within 2e-5 rad), about a third of the library's cost; the form factor sums a
/// handful of these.
#[inline]
fn angle(s: f32, c: f32) -> f32 {
    let (lo, hi) = (s.min(c.abs()), s.max(c.abs()));
    if hi <= 0.0 {
        return 0.0;
    }
    let x = lo / hi;
    let x2 = x * x;
    let mut a = x * (0.999_866 + x2 * (-0.330_299_5 + x2 * (0.180_141 + x2 * (-0.085_133 + x2 * 0.020_835_1))));
    if s > c.abs() {
        a = std::f32::consts::FRAC_PI_2 - a;
    }
    if c < 0.0 {
        a = std::f32::consts::PI - a;
    }
    a
}

/// The irradiance a surface at `x` facing `n` gets from a polygon (`corners`, any winding) per unit of its
/// radiance: Lambert's formula (half the sum over the edges of the angle each spans times the cosine of its
/// plane's normal with `n`), the polygon first cut to the half-space `n` faces, as room.rs `Opening::on` does for
/// a rectangle.
fn polygon_on(corners: &[Vec3f], x: Vec3f, n: Vec3f) -> f32 {
    let mut poly = [Vec3f::default(); CLIPPED + 1];
    let mut count = 0;
    let m = corners.len();
    for i in 0..m {
        let (a, b) = (corners[i] - x, corners[(i + 1) % m] - x);
        let (da, db) = (n.dot(a), n.dot(b));
        if da >= 0.0 {
            poly[count] = a;
            count += 1;
        }
        if (da >= 0.0) != (db >= 0.0) {
            poly[count] = a + (b - a) * (da / (da - db));
            count += 1;
        }
    }
    if count < 3 {
        return 0.0;
    }
    // each corner's direction once (a corner on the point itself spans nothing)
    let mut unit = [None; CLIPPED + 1];
    for (u, c) in unit.iter_mut().zip(&poly[..count]) {
        let l = c.length();
        if l > 1.0e-6 {
            *u = Some(*c / l);
        }
    }
    let mut sum = 0.0f32;
    for i in 0..count {
        let (Some(a), Some(b)) = (unit[i], unit[(i + 1) % count]) else { continue };
        let cross = Vec3f::cross(a, b);
        let len = cross.length();
        if len > 1.0e-9 {
            sum += angle(len, a.dot(b)) * n.dot(cross) / len;
        }
    }
    0.5 * sum.abs()
}

impl Panel {
    /// A panel of window `rc` in `seat`: its outline given in the window's frame (`uv`), measured on a grid for its
    /// glass (the points of the grid inside the window, across from `l` to `r` and up from `v0` to `v1`).
    fn new(rc: &Recess, seat: &Seat, glass: &Glazing, uv: &[(f32, f32)], (l, r): (f32, f32), v0: f32, v1: f32) -> Panel {
        let to_room = |u: f32, v: f32| seat.at(seat.glass, u, rc.spring + v);
        let mut corners = [Vec3f::default(); CORNERS];
        for (c, &(u, v)) in corners.iter_mut().zip(uv) {
            *c = to_room(u, v);
        }
        let (nu, nv) = (((r - l) / CELL).ceil().max(1.0) as usize, ((v1 - v0) / CELL).ceil().max(1.0) as usize);
        let (du, dv) = ((r - l) / nu as f32, (v1 - v0) / nv as f32);
        let (mut sum, mut scat, mut mid, mut inside) = (Vec3f::default(), Vec3f::default(), (0.0f32, 0.0f32), 0usize);
        for j in 0..nv {
            for i in 0..nu {
                let (u, v) = (l + (i as f32 + 0.5) * du, v0 + (j as f32 + 0.5) * dv);
                if rc.win.outer(u, v) >= 0.0 {
                    continue;
                }
                inside += 1;
                mid = (mid.0 + u, mid.1 + v);
                let probe = rc.win.probe(u, v, 0.3);
                if probe.sd < 0.0 {
                    let g = pane(&rc.win, &probe.part, -probe.sd, glass, du.max(dv));
                    sum += g.t;
                    scat += g.t * (1.0 - g.keeps);
                }
            }
        }
        let n = inside.max(1) as f32;
        let area = inside as f32 * du * dv;
        let bounds = corners[..uv.len()].iter().fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |b, c| {
            let a = c.dot(seat.along);
            [b[0].min(a), b[1].max(a), b[2].min(c.y), b[3].max(c.y)]
        });
        Panel { corners, n: uv.len(), centre: to_room(mid.0 / n, mid.1 / n), area, size: area.sqrt().max(0.1), half_h: 0.5 * (v1 - v0), bounds, t: sum / n, ts: scat / n }
    }

    /// The irradiance this panel's light (radiance `l`) gives a point at `p` facing `n`, the window's outward
    /// normal `out`, of the part its reveal's `mouth` lets the point see: the exact form factor near it, a small
    /// source far from it, blended between.
    fn on(&self, p: Vec3f, n: Vec3f, out: Vec3f, along: Vec3f, dist: f32, dir: Vec3f, mouth: &Mouth, near: f32) -> f32 {
        let far = || self.area * mouth.share(&self.bounds) * n.dot(dir).max(0.0) * dir.dot(out).max(0.0) / (dist * dist);
        let s = dist / self.size;
        if s >= near + 1.0 {
            return far();
        }
        let exact = if mouth.holds(&self.bounds) {
            polygon_on(&self.corners[..self.n], p, n)
        } else {
            let mut cut = [Vec3f::default(); CLIPPED];
            let m = mouth.clip(along, &self.corners[..self.n], &mut cut);
            if m < 3 { 0.0 } else { polygon_on(&cut[..m], p, n) }
        };
        if s <= near {
            return exact;
        }
        exact + (far() - exact) * (s - near)
    }
}

impl WindowLight {
    fn new(nave: &Nave, si: usize) -> WindowLight {
        let seat = &nave.seats[si];
        let rc = nave.recess(seat);
        let glass = nave.glazing(si);
        let win = &rc.win;
        let (l, sill, r, _) = win.extent();
        let mid = 0.5 * sill;
        // the head: the springing line, then up the right arc (its centre `a` across the axis) to the apex and down
        // the left
        let rr = win.k * win.w;
        let a = rr - 0.5 * win.w;
        let top = (a / rr).clamp(-1.0, 1.0).acos();
        let apex = (rr * rr - a * a).max(0.0).sqrt();
        let mut panels = Vec::new();
        let cols = ((r - l) / PANEL).ceil().max(1.0) as usize;
        if cols == 1 {
            let mut head = [(0.0f32, 0.0f32); CORNERS];
            head[0] = (l, 0.0);
            head[1] = (r, 0.0);
            for i in 1..ARC {
                let th = top * i as f32 / ARC as f32;
                let (u, v) = (-a + rr * th.cos(), rr * th.sin());
                head[1 + i] = (u, v);
                head[CORNERS - i] = (-u, v);
            }
            head[1 + ARC] = (0.0, apex);
            let low = [(l, sill), (r, sill), (r, mid), (l, mid)];
            let up = [(l, mid), (r, mid), (r, 0.0), (l, 0.0)];
            panels.push(Panel::new(rc, seat, glass, &low, (l, r), sill, mid));
            panels.push(Panel::new(rc, seat, glass, &up, (l, r), mid, 0.0));
            panels.push(Panel::new(rc, seat, glass, &head, (l, r), 0.0, apex));
        } else {
            // a great window is cut into columns of no more than `PANEL`, each its lower and upper lights and its
            // strip of the head (the head's outline over the strip at five points and the apex where it lies in it)
            let arc = |u: f32| (rr * rr - (u.abs() + a) * (u.abs() + a)).max(0.0).sqrt();
            for c in 0..cols {
                let (x0, x1) = (l + (r - l) * c as f32 / cols as f32, l + (r - l) * (c + 1) as f32 / cols as f32);
                panels.push(Panel::new(rc, seat, glass, &[(x0, sill), (x1, sill), (x1, mid), (x0, mid)], (x0, x1), sill, mid));
                panels.push(Panel::new(rc, seat, glass, &[(x0, mid), (x1, mid), (x1, 0.0), (x0, 0.0)], (x0, x1), mid, 0.0));
                let mut strip = [(0.0f32, 0.0f32); CORNERS];
                let mut n = 0;
                for p in [(x0, 0.0), (x1, 0.0)] {
                    strip[n] = p;
                    n += 1;
                }
                for i in 0..5 {
                    let u = x1 + (x0 - x1) * i as f32 / 4.0;
                    if i > 0 && (u < 0.0) != (x1 + (x0 - x1) * (i - 1) as f32 / 4.0 < 0.0) {
                        strip[n] = (0.0, apex);
                        n += 1;
                    }
                    strip[n] = (u, arc(u));
                    n += 1;
                }
                panels.push(Panel::new(rc, seat, glass, &strip[..n], (x0, x1), 0.0, apex));
            }
        }
        let area: f32 = panels.iter().map(|p| p.area).sum();
        let w = |f: &dyn Fn(&Panel) -> Vec3f| panels.iter().fold(Vec3f::default(), |s, p| s + f(p) * p.area) / area.max(1.0e-6);
        let centre = w(&|p| p.centre);
        let t = w(&|p| p.t);
        let ts = w(&|p| p.ts);
        let reach = panels.iter().flat_map(|p| p.corners[..p.n].iter()).fold(0.0f32, |m, c| m.max((*c - centre).length()));
        let bounds = panels.iter().fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |b, p| [b[0].min(p.bounds[0]), b[1].max(p.bounds[1]), b[2].min(p.bounds[2]), b[3].max(p.bounds[3])]);
        let (za, zb) = (seat.mid + seat.s * l, seat.mid + seat.s * r);
        let mouth = rc.throats().map(|(e, s)| ([za.min(zb) - s, za.max(zb) + s, rc.spring + sill - s, rc.spring + apex + s], e));
        WindowLight {
            seat: si,
            wall: seat.wall,
            k: seat.k,
            side: if seat.wall < 4 { seat.into.x } else { 0.0 },
            space: seat.space,
            roofed: seat.roofed,
            into: seat.into,
            along: seat.along,
            palette: glass.palette,
            seed: glass.seed,
            panels,
            centre,
            area,
            t,
            ts,
            size: area.sqrt(),
            half_h: 0.5 * (apex - sill),
            reach,
            bounds,
            mouth,
            face: seat.face,
            depth: seat.glass - seat.face,
        }
    }

    /// The window's outward normal.
    #[inline]
    pub fn out(&self) -> Vec3f {
        self.into
    }

    /// Whether any of the window's glass lies in front of the plane through `p` facing `n` (its box's corner farthest
    /// along `n`): a surface on the window's own wall, or turned away from it, sees none of it.
    #[inline]
    fn before(&self, p: Vec3f, n: Vec3f) -> bool {
        let b = &self.bounds;
        let (na, ny) = (n.dot(self.along), n.y);
        let base = (self.face + self.depth - p.dot(self.into)) * n.dot(self.into) - p.dot(self.along) * na - p.y * ny;
        base + (b[0] * na).max(b[1] * na) + (b[2] * ny).max(b[3] * ny) > 0.0
    }

    /// How far `p` lies from the window's glass: from its box on the glass's plane.
    #[inline]
    fn from_glass(&self, p: Vec3f) -> f32 {
        let b = &self.bounds;
        let a = p.dot(self.along);
        let (da, dy) = ((b[0] - a).max(a - b[1]).max(0.0), (b[2] - p.y).max(p.y - b[3]).max(0.0));
        let h = self.face + self.depth - p.dot(self.into);
        (da * da + dy * dy + h * h).sqrt()
    }

    /// Whether `far_share` may be under one somewhere within `r` of `c` (it is one past `FAR_TO` of the glass, unless
    /// within `WALL_TO` of the wall and `BESIDE_TO` of the window's box on it).
    fn near_within(&self, c: Vec3f, r: f32) -> bool {
        if self.from_glass(c) - r < FAR_TO {
            return true;
        }
        if self.face - c.dot(self.into) - r >= WALL_TO {
            return false;
        }
        let b = &self.bounds;
        let a = c.dot(self.along);
        let (da, dy) = ((b[0] - a).max(a - b[1]).max(0.0), (b[2] - c.y).max(c.y - b[3]).max(0.0));
        (da * da + dy * dy).sqrt() - r < BESIDE_TO
    }

    /// How much of its light a point at `p` takes from the grid (see `FAR_FROM` and `WALL_FROM`).
    #[inline]
    fn far_share(&self, p: Vec3f) -> f32 {
        let d = self.from_glass(p);
        if d <= FAR_FROM {
            return 0.0;
        }
        // off the wall, or beside the window along it (outside its box on the wall by more than `BESIDE_TO`)
        let off = ramp(self.face - p.dot(self.into), WALL_FROM, WALL_TO);
        let wall = if off >= 1.0 {
            1.0
        } else {
            let b = &self.bounds;
            let a = p.dot(self.along);
            let (da, dy) = ((b[0] - a).max(a - b[1]).max(0.0), (b[2] - p.y).max(p.y - b[3]).max(0.0));
            1.0 - (1.0 - off) * (1.0 - ramp((da * da + dy * dy).sqrt(), BESIDE_FROM, BESIDE_TO))
        };
        if wall <= 0.0 {
            return 0.0;
        }
        wall * ramp(d, FAR_FROM, FAR_TO)
    }

    /// What of its glass a point at `p` sees past the reveal: each of its throats' boxes seen from `p` on the glass's
    /// plane (a point at `h` in front of the face sees the edge `m` of a throat `e` deep at
    /// `m + (depth - e) / (h + e) (m - p)` there), and of those the part all of them let through. A point behind the
    /// face sees all of it from inside the reveal and none from inside the wall's thickness under or beside it (an
    /// arch's soffit, a pier's side under the clerestory).
    fn mouth(&self, p: Vec3f) -> Mouth {
        let h = self.face - p.dot(self.into);
        let pa = p.dot(self.along);
        if h <= 0.0 {
            let m = &self.mouth[0].0;
            let inside = pa >= m[0] && pa <= m[1] && p.y >= m[2] && p.y <= m[3];
            return if inside { Mouth::OPEN } else { Mouth::SHUT };
        }
        let mut seen = Mouth::OPEN.0;
        for (m, e) in &self.mouth {
            let k = (self.depth - e) / (h + e).max(1.0e-4);
            seen = [seen[0].max(m[0] + k * (m[0] - pa)), seen[1].min(m[1] + k * (m[1] - pa)), seen[2].max(m[2] + k * (m[2] - p.y)), seen[3].min(m[3] + k * (m[3] - p.y))];
            // shut already (most windows a point does not see are shut by the mouth at the face)
            if seen[0] >= seen[1] || seen[2] >= seen[3] {
                return Mouth::SHUT;
            }
        }
        Mouth(seen)
    }
}

impl Windows {
    /// Every window of the nave, in its seats' order: the clerestory's and the aisles', both sides, each bay, then the
    /// end walls'.
    pub fn new(nave: &Nave) -> Windows {
        let list: Vec<WindowLight> = (0..nave.seats.len()).filter(|&si| !nave.seats[si].door).map(|si| WindowLight::new(nave, si)).collect();
        let cells = Some(Cells::new(nave, &list));
        Windows { list, far_sky: None, far_sun: None, far: None, room: None, cells }
    }

    /// Holds the far windows' light on a grid of probes (the probes' layout `GRID_FINE` times finer, their places and
    /// which lie in the air): at each, every window's light on the cube's six faces, weighed by its share by distance
    /// (`far_share`), the sky's part and the sun's apart (`Split`), and the two put together for `light`'s sun. `run` as
    /// for the probes.
    pub fn bake(&mut self, nave: &Nave, light: &Light, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        let layout = Probes::layout_fine(nave, GRID_FINE);
        let faces = [vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0)];
        let me = &*self;
        let (sky, sun) = (light.sky_part(), light.sun_part());
        let (far_sky, far_sun) = layout.filled_two(
            &|g: Vec3f, place: Place| {
                let e = faces.map(|n| {
                    me.list.iter().fold(Split::default(), |e, w| {
                        let k = w.far_share(g);
                        if k <= 0.0 { e } else { e + Self::split(nave, &sky, &sun, place, w, g, n, BAKE) * k }
                    })
                });
                [e.map(|x| x.sky), e.map(|x| x.sun)]
            },
            run,
        );
        self.far = Some(far_sky.sum(&far_sun, light.sun_e));
        self.far_sky = Some(far_sky);
        self.far_sun = Some(far_sun);
    }

    /// The far windows' grid put together again for a sun of irradiance `sun_e` (its direction unchanged): a pass of
    /// sums over the grid in place of the bake. The bounce must be added again after (`add_bounce`).
    pub fn sun_to(&mut self, sun_e: Vec3f) {
        if let (Some(sky), Some(sun)) = (&self.far_sky, &self.far_sun) {
            self.far = Some(sky.sum(sun, sun_e));
        }
    }

    /// Adds the bounce `probes` hold to the far windows' grid, read at each of its probes on the cube's six faces, so a
    /// lookup reads the far windows and the bounce from one grid (`room_in`). `run` as for the probes.
    pub fn add_bounce(&mut self, nave: &Nave, probes: &Probes, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        let Some(far) = &self.far else { return };
        let faces = [vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0)];
        self.room = Some(far.plus(&|g, place| faces.map(|n| probes.at_in(nave, place, g, n)), run));
    }

    /// The windows' light and the bounce on a surface at `p` in `place` facing `n` (before its contact shadow): the
    /// near windows worked out, the far ones and the bounce read from one grid (`add_bounce`); in the gallery's
    /// passage, which sees out through its screen only, every window worked out and the bounce read from `probes`.
    /// In the arcade wall's thickness, where the bounce is blended across the wall (a pier's sides, an arch's soffit),
    /// the far windows are read from the grid of the point's own space alone, so a pier's face in an aisle takes
    /// nothing of the clerestory over the aisle's vault, which the nave's grid holds.
    pub fn room_in(&self, nave: &Nave, light: &Light, probes: &Probes, place: Place, p: Vec3f, n: Vec3f) -> Vec3f {
        match (place, &self.room, &self.far) {
            (Place::Passage(_), _, _) | (_, None, _) | (_, _, None) => self.light_in(nave, light, place, p, n) + probes.at_in(nave, place, p, n),
            (_, Some(_), Some(far)) if Probes::blends(nave, place, p, n) => {
                self.near(nave, light, place, p, n) + far.at_own(place, p, n) + probes.at_in(nave, place, p, n)
            }
            (_, Some(room), Some(_)) => self.near(nave, light, place, p, n) + room.at_in(nave, place, p, n),
        }
    }

    /// The near windows' share of their light at `p` (all of it for the windows the grid does not hold): the windows
    /// listed for its cell, or every window off the lattice.
    fn near(&self, nave: &Nave, light: &Light, place: Place, p: Vec3f, n: Vec3f) -> Vec3f {
        let mut e = Vec3f::default();
        let mut add = |w: &WindowLight| {
            let k = 1.0 - w.far_share(p);
            if k > 0.0 {
                e += Self::one(nave, light, place, w, p, n, LOOKUP) * k;
            }
        };
        match self.cells.as_ref().and_then(|c| c.at(p)) {
            Some(ids) => ids.iter().for_each(|&i| add(&self.list[i as usize])),
            None => self.list.iter().for_each(add),
        }
        e
    }

    /// The outside's radiance seen through a window whose outer face looks along `out`, looking along `w`, over a
    /// source reaching `spread` up and down from `w` (in w.y; a panel's half height over its distance): the sky
    /// above the horizon, under it the ground, or for a clerestory window (`roofed`) the aisle's lead roof right
    /// outside, mixed by how much of the source lies above the horizon; and the sun's light the glass scatters (an
    /// even share and a forward lobe round the sun's direction) when the sun is on the window's side.
    pub fn outside(light: &Light, w: Vec3f, out: Vec3f, roofed: bool, spread: f32) -> Vec3f {
        let above = light.sky(vec3f(w.x, w.y.max(0.0), w.z));
        let below = if roofed { light.roof } else { light.ground };
        let s = spread.max(1.0e-3);
        let sky = below + (above - below) * smooth01((w.y + s) / (2.0 * s));
        let ci = out.dot(light.sun);
        if ci <= 0.0 || light.sun.y <= 0.0 {
            return sky;
        }
        let s2 = LOBE * LOBE;
        let lobe = ((w.dot(light.sun) - 1.0) / s2).exp() / (std::f32::consts::TAU * s2);
        sky + light.sun_e * (ci * (MILK_EVEN / std::f32::consts::PI + MILK_FORWARD * lobe))
    }

    /// What the paint or the weathering crust of a window whose outer face looks along `out` scatters out of what would
    /// keep its way, for glass scattering `ts` of it (glass.rs `Pane::keeps`): all the outside's light that share of
    /// the glass passes, the sky's, the ground's or the aisle's roof's (`roofed`) and the sun's, leaving the glass's
    /// inner face evenly (the outer face's irradiance over pi), so nothing of the outside is seen through it. The rest
    /// of the glass, `t - ts`, shows the outside along its way (`outside`). (Stage 12's review: the sun's beam alone
    /// was scattered; the sky and the ground's edge were seen through every scraped leaf of a grisaille.)
    #[inline]
    pub fn scattered(light: &Light, out: Vec3f, roofed: bool, ts: Vec3f) -> Vec3f {
        let mut e = Self::sky_on(light, out) + (if roofed { light.roof } else { light.ground }) * HALF_PI;
        let ci = out.dot(light.sun);
        if ci > 0.0 && light.sun.y > 0.0 {
            // the beam's share and the milk's, which `outside` gives as its even share and its lobe
            e += light.sun_e * (ci * (SUN_DIRECT + MILK_EVEN + MILK_FORWARD));
        }
        mul3(ts, e) * (1.0 / std::f32::consts::PI)
    }

    /// The sky's irradiance on an upright face looking along `out` (its level part), from `Light::sky` in closed form:
    /// the horizon's colour drawn toward the glow as the square of how near the sun's bearing a direction lies, and
    /// toward the zenith as the square root of its height, each integrated over the quarter of the sphere the face
    /// sees above the horizon (`SKY_ON`: the integrals of the cosine, its square and cube, and the cube across, plain
    /// and under the square root of the height).
    #[inline]
    fn sky_on(light: &Light, out: Vec3f) -> Vec3f {
        let o = vec3f(out.x, 0.0, out.z);
        let ol = o.length();
        if ol < 1.0e-6 {
            return Vec3f::default();
        }
        let c = o.dot(light.bearing) / ol;
        let near = |k: [f32; 4]| 0.25 * k[0] + 0.5 * c * k[1] + 0.25 * (c * c * k[2] + (1.0 - c * c) * k[3]);
        let ([p0, ..], [r0, ..]) = (SKY_ON[0], SKY_ON[1]);
        light.horizon * (p0 - r0) + light.zenith * r0 + (light.glow - light.horizon) * (near(SKY_ON[0]) - near(SKY_ON[1]))
    }

    /// Where the air at `q` lies.
    pub fn place(nave: &Nave, q: Vec3f) -> Place {
        let ax = q.x.abs();
        let sigma = if q.x < 0.0 { -1.0 } else { 1.0 };
        let (k, _) = nave.bay_of(q.z);
        let side = |aisle: bool| {
            let seat = if k >= 0 && k < nave.bays as i32 { nave.side_seat(aisle, k, sigma) as i32 } else { -1 };
            Place::Reveal { seat, wall: 2 * aisle as u8 + (sigma > 0.0) as u8, aisle, sigma }
        };
        if ax > nave.outer - 0.01 {
            return side(true);
        }
        if q.y > nave.strings[1] - 0.05 && ax > nave.face - 0.01 {
            return side(false);
        }
        if ax > nave.face + nave.screen && ax < nave.passage_back + 0.01 && q.y > nave.passage_floor - 0.01 && q.y < nave.passage_ceiling + 0.01 {
            return Place::Passage(sigma);
        }
        // past an end wall's face: inside a window's reveal there
        if q.z < 0.01 || q.z > nave.length - 0.01 {
            let wall = if q.z < 0.01 { 4 } else { 5 };
            if let Some(si) = nave.end_seat_at(wall, q) {
                let aisle = matches!(nave.seats[si].space, Space::Aisle(_));
                return Place::Reveal { seat: si as i32, wall, aisle, sigma };
            }
        }
        if ax > nave.axis { Place::Aisle(sigma) } else { Place::Nave }
    }

    /// How much of the arcade on side `side` lets light through where the line from `q` to `c` crosses its middle
    /// plane, softened over `size` (the source's width) scaled to that crossing: open under an arch, shut on the
    /// wall over it, shut at a pier.
    fn arcade(nave: &Nave, side: f32, q: Vec3f, c: Vec3f, size: f32) -> f32 {
        let dx = c.x - q.x;
        if dx.abs() < 1.0e-6 {
            return 1.0;
        }
        let t = (side * nave.axis - q.x) / dx;
        if !(0.0..=1.0).contains(&t) {
            return 1.0;
        }
        let m = q + (c - q) * t;
        let width = 0.5 * size * t + 0.05;
        let (k, _) = nave.bay_of(m.z);
        if k < 0 || k >= nave.bays as i32 {
            return 0.0;
        }
        if m.y < IMPOST {
            let dz = (m.z - (m.z / nave.bay).round() * nave.bay).abs();
            smooth01((dz - PIER_R) / width + 0.5)
        } else {
            smooth01(0.5 - nave.arch_s(k, m.z, m.y) / width)
        }
    }

    /// How much of window `w` the air at `q` (in `place`) sees: its own reveal sees out of it only (none of the other
    /// windows on its side or in its end wall, and the rest as the space it opens into does); the nave sees the
    /// windows that light it (the clerestory's, the end walls') and the aisles' under the arcade's arches; an aisle
    /// its own windows, the far aisle's and those lighting the nave (but its own side's clerestory, over its vault)
    /// through the arches; the gallery's passage the far clerestory through its screen.
    fn seen(nave: &Nave, place: Place, w: &WindowLight, q: Vec3f) -> f32 {
        let base = match place {
            Place::Reveal { seat, wall, aisle, sigma } => {
                let same = if wall < 4 { w.wall < 4 && (w.wall & 1) == (wall & 1) } else { w.wall == wall };
                if same {
                    return (w.seat as i32 == seat) as i32 as f32;
                }
                if aisle { Place::Aisle(sigma) } else { Place::Nave }
            }
            p => p,
        };
        match base {
            Place::Nave => match w.space {
                Space::Nave => 1.0,
                Space::Aisle(ws) => Self::arcade(nave, ws, q, w.centre, w.size),
            },
            Place::Aisle(s) => match w.space {
                Space::Aisle(ws) if ws == s => 1.0,
                Space::Aisle(ws) => {
                    let near = Self::arcade(nave, s, q, w.centre, w.size);
                    near * Self::arcade(nave, ws, q, w.centre, w.size)
                }
                Space::Nave if w.side == s => 0.0,
                Space::Nave => Self::arcade(nave, s, q, w.centre, w.size),
            },
            Place::Passage(s) => {
                if w.space == Space::Nave && w.side == -s {
                    nave.passage_open
                } else {
                    0.0
                }
            }
            Place::Reveal { .. } => 0.0,
        }
    }

    /// The irradiance the windows give a point `p` on a surface facing `n` (before the surface's own contact
    /// shadow): every window's panels, each its glass's mean times the outside toward it, as far as its reveal's
    /// mouth and `seen` let it.
    pub fn light_at(&self, nave: &Nave, light: &Light, p: Vec3f, n: Vec3f) -> Vec3f {
        self.light_in(nave, light, Self::place(nave, p + n * 0.3), p, n)
    }

    /// `light_at` for a point whose air (`place` of `p + 0.3 n`) is known. The near windows are worked out here and
    /// the far ones read from the grid (`bake`) of the space the point lies in or its reveal opens into, alone (not
    /// blended across the arcade wall as the bounce is: an aisle's air does not see what the nave's does); in the
    /// gallery's passage, which sees out through its screen only, every window is worked out.
    pub fn light_in(&self, nave: &Nave, light: &Light, place: Place, p: Vec3f, n: Vec3f) -> Vec3f {
        match (place, &self.far) {
            (Place::Passage(_), _) | (_, None) => self.list.iter().fold(Vec3f::default(), |e, w| e + Self::one(nave, light, place, w, p, n, LOOKUP)),
            (_, Some(far)) => self.near(nave, light, place, p, n) + far.at_own(place, p, n),
        }
    }

    /// `light_at` in its two parts (`Split`): the sky's through the windows and the sun's per unit of its irradiance,
    /// the far windows read from the grid's two parts; for the probes' rays (light.rs), whose bounce is filled apart for
    /// each.
    pub fn split_at(&self, nave: &Nave, light: &Light, p: Vec3f, n: Vec3f) -> Split {
        let place = Self::place(nave, p + n * 0.3);
        let (sky, sun) = (light.sky_part(), light.sun_part());
        let near = |w: &WindowLight, k: f32| Self::split(nave, &sky, &sun, place, w, p, n, LOOKUP) * k;
        match (place, &self.far_sky, &self.far_sun) {
            (Place::Passage(_), _, _) | (_, None, _) | (_, _, None) => self.list.iter().fold(Split::default(), |e, w| e + near(w, 1.0)),
            (_, Some(fs), Some(fu)) => {
                let mut e = Split { sky: fs.at_own(place, p, n), sun: fu.at_own(place, p, n) };
                let mut add = |w: &WindowLight| {
                    let k = 1.0 - w.far_share(p);
                    if k > 0.0 {
                        e = e + near(w, k);
                    }
                };
                match self.cells.as_ref().and_then(|c| c.at(p)) {
                    Some(ids) => ids.iter().for_each(|&i| add(&self.list[i as usize])),
                    None => self.list.iter().for_each(add),
                }
                e
            }
        }
    }

    /// `one` for the sky's part of a light (`sky`) and the sun's per unit (`sun`) at once.
    #[allow(clippy::too_many_arguments)]
    fn split(nave: &Nave, sky: &Light, sun: &Light, place: Place, w: &WindowLight, p: Vec3f, n: Vec3f, reach: Reach) -> Split {
        let out = w.out();
        let (l, ts) = Self::one_by(nave, place, w, p, n, reach, |t, dir, spread| Split {
            sky: mul3(t, Self::outside(sky, dir, out, w.roofed, spread)),
            sun: mul3(t, Self::outside(sun, dir, out, w.roofed, spread)),
        });
        Split { sky: l.sky + Self::scattered(sky, out, w.roofed, ts), sun: l.sun + Self::scattered(sun, out, w.roofed, ts) }
    }

    /// The irradiance window `w` gives a point `p` in `place` on a surface facing `n`: its panels, each its glass's
    /// mean times the outside toward it, as far as its reveal's mouth and `seen` let it; worked out exactly as near as
    /// `reach` says.
    #[inline(always)]
    fn one(nave: &Nave, light: &Light, place: Place, w: &WindowLight, p: Vec3f, n: Vec3f, reach: Reach) -> Vec3f {
        let out = w.out();
        let (l, ts) = Self::one_by(nave, place, w, p, n, reach, |t, dir, spread| mul3(t, Self::outside(light, dir, out, w.roofed, spread)));
        l + Self::scattered(light, out, w.roofed, ts)
    }

    /// `one` with the light of glass passing `t` along its way (a panel's `t - ts`: what its paint and crust scatter
    /// shows nothing of the outside), seen along `dir` over a source reaching `spread` up and down, given by
    /// `lit` (one colour, or a `Split`); and the sum of what the panels' paint scatters (`ts`) weighed as their light
    /// is, the even glow `scattered` gives once for the window (it is the same each way, so it was worked out a panel
    /// at a time for nothing, in the hottest loop of a texel's light).
    #[inline(always)]
    fn one_by<T>(nave: &Nave, place: Place, w: &WindowLight, p: Vec3f, n: Vec3f, reach: Reach, lit: impl Fn(Vec3f, Vec3f, f32) -> T) -> (T, Vec3f)
    where
        T: Copy + Default + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + std::ops::Mul<f32, Output = T>,
    {
        let q = p + n * 0.3;
        let out = w.out();
        // a window the point stands behind (its wall), or wholly behind the surface's plane, gives nothing
        let v = w.centre - p;
        if v.dot(out) <= 0.0 || v.dot(n) < -w.reach || !w.before(p, n) {
            return (T::default(), Vec3f::default());
        }
        let vis = Self::seen(nave, place, w, q);
        if vis <= 0.0 {
            return (T::default(), Vec3f::default());
        }
        let mouth = w.mouth(p);
        if mouth.share(&w.bounds) <= 0.0 {
            return (T::default(), Vec3f::default());
        }
        // far off the whole window is one small source, near it each panel its own; between, the two blended
        let dist = v.length();
        let s = dist / w.size;
        let (mut whole, mut whole_ts) = (T::default(), Vec3f::default());
        if s > reach.far {
            let dir = v / dist;
            let f = w.area * mouth.share(&w.bounds) * n.dot(dir).max(0.0) * dir.dot(out) / (dist * dist);
            if f > 0.0 {
                whole = lit(w.t - w.ts, dir, w.half_h / dist) * f;
                whole_ts = w.ts * f;
            }
            if s >= reach.far + 1.0 {
                return (whole * vis, whole_ts * vis);
            }
        }
        let (mut parts, mut parts_ts) = (T::default(), Vec3f::default());
        for panel in &w.panels {
            let v = panel.centre - p;
            let dist = v.length().max(1.0e-3);
            let dir = v / dist;
            let f = panel.on(p, n, out, w.along, dist, dir, &mouth, reach.near);
            if f > 0.0 {
                parts = parts + lit(panel.t - panel.ts, dir, panel.half_h / dist) * f;
                parts_ts += panel.ts * f;
            }
        }
        let k = (s - reach.far).clamp(0.0, 1.0);
        ((parts + (whole - parts) * k) * vis, (parts_ts + (whole_ts - parts_ts) * k) * vis)
    }

    /// Each window as the air at `q` sees it from afar: `f(direction to its middle, its light times the solid angle
    /// it fills)`, as far as `seen` lets it through.
    pub(super) fn glow_at(&self, nave: &Nave, light: &Light, q: Vec3f, mut f: impl FnMut(Vec3f, Vec3f)) {
        self.sight(nave, q, |w, dir, dist, omega, vis| {
            f(dir, (mul3(w.t - w.ts, Self::outside(light, dir, w.out(), w.roofed, w.half_h / dist)) + Self::scattered(light, w.out(), w.roofed, w.ts)) * (omega * vis));
        });
    }

    /// Each window whose glass faces the air at `q` and that `seen` lets it see: `f(window, direction to its middle,
    /// distance, the solid angle it fills, how much of it is seen)`.
    pub(super) fn sight(&self, nave: &Nave, q: Vec3f, mut f: impl FnMut(&WindowLight, Vec3f, f32, f32, f32)) {
        let place = Self::place(nave, q);
        for w in &self.list {
            let out = w.out();
            let v = w.centre - q;
            if v.dot(out) <= 0.0 {
                continue;
            }
            let vis = Self::seen(nave, place, w, q);
            if vis <= 0.0 {
                continue;
            }
            let dist = v.length().max(1.0e-3);
            let dir = v / dist;
            let omega = (w.area * dir.dot(out) / (dist * dist)).min(std::f32::consts::TAU);
            f(w, dir, dist, omega, vis);
        }
    }

    /// How far the sun's ray from `p` runs to the glass of a window on the sun's side whose plane it crosses inside
    /// its outline grown by half a metre, passing its reveal: the clerestory's first, then the aisle's, then the end
    /// wall's facing the sun. None when it meets none (the sun under the horizon, or the point shut from the sun's
    /// side), so a surface point there skips the exact sun ray: a conservative test, false only where the sun cannot
    /// reach.
    pub fn sun_path(&self, nave: &Nave, sun: Vec3f, p: Vec3f) -> Option<f32> {
        let margin = 0.5;
        if sun.y <= 0.0 {
            return None;
        }
        if sun.x.abs() >= 1.0e-4 {
            let sigma = sun.x.signum();
            let in_sun_aisle = sigma * p.x > nave.axis;
            for aisle in [false, true] {
                if !aisle && in_sun_aisle && p.y < nave.strings[1] {
                    // the aisle's vault and the gallery stand between it and its own side's clerestory
                    continue;
                }
                let rc = if aisle { &nave.aisle_window } else { &nave.clerestory };
                let t = (sigma * rc.glass - p.x) / sun.x;
                if t <= 0.0 {
                    continue;
                }
                let g = p + sun * t;
                let (k, _) = nave.bay_of(g.z);
                if k < 0 || k >= nave.bays as i32 {
                    continue;
                }
                let seat = &nave.seats[nave.side_seat(aisle, k, sigma)];
                let (u, v) = seat.uv(rc, g);
                if rc.win.outer(u, v) > margin {
                    continue;
                }
                // the reveal's mouth at the wall's face is the outline grown by the splay
                let tf = (sigma * rc.face - p.x) / sun.x;
                if tf > 0.0 {
                    let (uf, vf) = seat.uv(rc, p + sun * tf);
                    if rc.win.outer(uf, vf) > rc.splay + margin {
                        continue;
                    }
                }
                return Some(t);
            }
        }
        // the end wall facing the sun
        for (_, seat) in nave.end_seats() {
            let toward = sun.dot(seat.into);
            if toward < 1.0e-4 || seat.door {
                continue;
            }
            let rc = nave.recess(seat);
            let t = (seat.glass - p.dot(seat.into)) / toward;
            if t <= 0.0 {
                continue;
            }
            let (u, v) = seat.uv(rc, p + sun * t);
            if rc.win.outer(u, v) > margin {
                continue;
            }
            let tf = (seat.face - p.dot(seat.into)) / toward;
            if tf > 0.0 {
                let (uf, vf) = seat.uv(rc, p + sun * tf);
                if rc.win.outer(uf, vf) > rc.splay + margin {
                    continue;
                }
            }
            return Some(t);
        }
        None
    }
}
