//! A black hole among the sky's bodies (plan hdri-space; the owner's wish of 2026-11-15, a hole that also shows "wat
//! het effect van een zwart gat is op de omringende sterren"): a Schwarzschild hole seen by a viewer at rest r_o of its
//! Schwarzschild radii r_s away (r_s = 1 here), with its shadow, the photon ring, a thin hot accretion disk and, above
//! all, the bending of every look that passes it, so the stars, the nebula, the galaxies and the bodies behind it are
//! seen as the bent light shows them.
//!
//! **The geodesics.** A look `psi` from the hole has the impact parameter b = r_o sin psi / sqrt(1 - 1/r_o); its orbit
//! u = 1/r obeys u'' = -u + 1.5 u^2 over the angle phi it sweeps in its own plane, seen from the hole, from the viewer
//! (u(0) = 1/r_o, u'(0) = +-sqrt(1/b^2 - u^2 (1 - u)), + toward the hole). One table a distance (`Geodesics`): GEO_ROWS
//! looks spaced psi_c + GEO_ROW_A sinh(s), crowding round the shadow's edge psi_c where the rays wind round the photon
//! sphere, each integrated in f64 by RK4 (GEO_SUBSTEPS steps a column) and kept as u(phi) in f32 up to 3 pi (the disk's
//! first three crossings), with the phi where it escapes (u = 0) or falls in (u = 1) and its bend against flat space.
//! A row is made on its first read and kept (OnceLock, as `LazyGrid` keeps its rows: a geodesic is a row's work, not a
//! texel's), prefilled on the bake's own threads (`SkyBodies::new`'s `run`), and the tables are shared by the maps (a
//! memo by distance). Its escape angles agree with the exact quadrature to a few 1e-9 rad (the lane's proof).
//!
//! **The lensing.** An escaped look leaves along S = cos(phi_T) e1 + sin(phi_T) e2 (e1 from the hole to the viewer, e2
//! the look's part across it; flat space gives phi_T = pi - psi, S = the look). The sky behind is read along S over the
//! look's footprint carried back through the bend (`Lens`): radially the texel times |dphi_T/dpsi|, across it times
//! |sin phi_T| / sin psi; the narrower is the width the deep sky is read at, so a magnified star stays a point, and up
//! to LENS_TAPS reads lie along the wider, so a squeezed field is its mean and does not sparkle. Light keeps its
//! surface brightness; the whole sky's even blueshift a viewer at rest deep in the field sees ((1 - 1/r_o)^-2, 1.07 at
//! r_o 30) is left out, so the deep sky keeps its own level. The scene's sun and the night's moon are not bent: the key,
//! its refinement and the keyless copy reckon with their discs where they stand (the hole's shadow and disk still hide
//! them). A look inside psi_c falls in: the shadow, its edge covered
//! over the texel. The bend reaches the whole sky, and near the hole it is everything (the Einstein ring, the second
//! image, the field stretched round the shadow); where the shear it makes (the bend over sin psi, in the weak field
//! 1 / (r_o (1 - cos psi))) falls under LENS_SHEAR_KEPT the bend fades out to none at twice that angle (a remap within
//! a few per cent of the true one, too little to see), so a look outside that reach pays one cone test. A hole nearer
//! than about 50 r_s bends the whole sky.
//!
//! **The disk.** A thin disk in the hole's equatorial plane from `inner` (3 r_s, the last stable orbit) to `outer`,
//! tilted from the look by `tilt_deg` and turned about it by `turn_deg`, its gas orbiting counterclockwise about its
//! north. A look's plane meets the disk's along a line: the crossings lie at phi_k = phi_0 + k pi, each read off the
//! table (k = 0 the near side, 1 the far side lensed over the top and the underside seen under the shadow, 2 the photon
//! ring), front to back. Each crossing's light: the gas's temperature from the Page-Thorne flux (Novikov-Thorne, no
//! spin, zero at the last stable orbit) scaled to `kelvin` at its peak, shifted by g = 1 / (sqrt(1 - 1/r_o) u^t (1 -
//! Omega l_z)) (the Keplerian orbit's Doppler and gravitational shift together: brighter and bluer where the gas comes
//! toward the viewer), its luminance g^4 F (bolometric) times Chandrasekhar's limb law for electron scattering, its
//! colour a black body at g T. Its turbulence is gradient-noise fbm in (the orbit's angle, sheared by the Keplerian
//! orbits' differential turn, and ln r), wandering in radius, its octaves held to the footprint the crossing has on the
//! disk (worked out from the same crossing of looks a little way off, scaled to the texel), so close up it keeps its
//! fine filaments and far off it does not sparkle. The disk is optically thick: its opacity follows the radial envelope
//! only, and toward `outer` it thins out, its cover and its light together. A crossing whose texel spans more of the
//! disk's radius than the disk has (the thin rings near the shadow) is its mean over the texel: the disk's share of the
//! span times its light at the middle of the part on the disk. Only a look heading in whose orbit comes within `outer`
//! (its impact parameter) can meet the disk: the rest of the sky skips the crossings.
//!
//! Exact: the geodesics, g, the emission angle, the Page-Thorne shape, the kept surface brightness and the black body.
//! Not: the viewer is at rest (no aberration of an orbit of its own), the disk infinitely thin with no light from the
//! plunging gas inside the last orbit, no colour correction of the disk's spectrum, no spin of the hole (no Kerr shift
//! of the shadow), linear reads between the tables' rows and columns, the footprint an ellipse.

use makepad_draw::*;
use super::noise::perlin3;
use super::spectrum::{planck, spectrum_rgb};
use super::{dir_from_az_el, SkyBodyParams};
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

/// The table's looks (rows), their sinh spacing's scale round the shadow's edge (radians), its columns of phi a pi,
/// how far along phi it keeps u (3 pi: the crossings k = 0, 1, 2) and how far it follows a ray (5 pi: a ray still
/// winding there lies within about 1e-6 of the shadow's edge, under any texel, and is taken as fallen in).
const GEO_ROWS: usize = 2048;
const GEO_ROW_A: f64 = 1.0e-6;
const GEO_COLS_PER_PI: usize = 128;
const GEO_COLS: usize = 3 * GEO_COLS_PER_PI + 1;
const GEO_PHI_MAX: f64 = 5.0 * PI;
const GEO_SUBSTEPS: usize = 8;
/// Tables the memo keeps beside those a map holds.
const GEO_KEEP: usize = 2;
/// The shear under which the bend fades out (2 %: the faded remap is within 3 % of the true one).
const LENS_SHEAR_KEPT: f64 = 0.02;
/// Most reads of the sky behind along a footprint's wider axis; past it each read is that much wider.
pub(crate) const LENS_TAPS: usize = 8;
/// The disk's turbulence: the orbit's angle and ln r's scales in the noise, the octaves' contrast (as an exponent of
/// the fbm), the shear of the Keplerian orbits (radians of differential turn per unit of Omega), the bands' wander in
/// radius, the octaves' persistence and the most octaves (the finest a few hundredths of r_s close up).
const DISK_ANGLE_SCALE: f64 = 1.6;
const DISK_LOG_R_SCALE: f64 = 10.0;
const DISK_CONTRAST: f64 = 2.4;
const DISK_SHEAR: f64 = 60.0;
const DISK_WANDER: f64 = 1.2;
const DISK_PERSISTENCE: f64 = 0.5;
const DISK_OCTAVES: usize = 10;
/// The disk's optical depth at its middle (opaque), the share of `inner` over which it fades in there, and the outer
/// share of its radius over which it thins out (its cover and its light together).
const DISK_TAU: f64 = 8.0;
const DISK_EDGE_FADE: f64 = 0.12;
const DISK_OUTER_SOFT: f64 = 0.35;
/// The disk's luminance where the flux peaks, unshifted, face-on, at level_ev 0 (the map's linear units): a hot disk a
/// little over the lit faces of the planets in the space presets, its approaching inner part the only part that clips.
const DISK_LEVEL: f64 = 0.6;

type V = [f64; 3];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(a: V, b: V, k: f64) -> V {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn scale(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}

fn v64(v: Vec3f) -> V {
    [v.x as f64, v.y as f64, v.z as f64]
}

fn v32(v: V) -> Vec3f {
    vec3f(v[0] as f32, v[1] as f32, v[2] as f32)
}

/// Any unit vector square to `a` (unit).
fn square_to(a: V) -> V {
    let r = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    unit(add(r, a, -dot(a, r)))
}

/// The shadow's angular radius for a viewer at rest r_o r_s away (r_o >= 3): sin psi_c = (3 sqrt 3 / 2) / r_o sqrt(1 -
/// 1/r_o).
fn shadow_radius(r_o: f64) -> f64 {
    (1.5 * 3f64.sqrt() / r_o * (1.0 - 1.0 / r_o).sqrt()).min(1.0).asin()
}

/// The distance (r_s) at which the shadow is `psi_c` radians in radius (up to 45 degrees: the shadow seen from the last
/// stable orbit, 3 r_s): it falls as the distance grows from 3, so bisection.
fn distance_for(psi_c: f64) -> f64 {
    let psi_c = psi_c.clamp(1.0e-6, PI / 4.0);
    let (mut lo, mut hi) = (3.0f64, 1.0e9f64);
    for _ in 0..200 {
        let mid = (lo * hi).sqrt();
        if shadow_radius(mid) > psi_c { lo = mid } else { hi = mid }
    }
    (lo * hi).sqrt()
}

/// The columns from `next` on, past a ray's `end` where u reaches `to` (0 escaped, 1 fallen in): the line from the last
/// column written through (end, to), so a read between that column and the next reaches `to` at `end` and a read a
/// little past it (a look between two rows that end apart) goes on as the ray would.
fn beyond(cols: &mut [f32], next: usize, end: f64, to: f64) {
    if next == 0 || next >= cols.len() {
        return;
    }
    let col = PI / GEO_COLS_PER_PI as f64;
    let (phi_j, u_j) = ((next - 1) as f64 * col, cols[next - 1] as f64);
    let slope = (to - u_j) / (end - phi_j).max(1.0e-12);
    for (c, u) in cols.iter_mut().enumerate().skip(next) {
        *u = (u_j + slope * (c as f64 * col - phi_j)) as f32;
    }
}

/// One look of the table: u at each column (past where it ended, the line on through that end: `beyond`), where it
/// ended, its bend against flat space there (escaped) and whether it fell in.
struct GeoRow {
    u: Box<[f32]>,
    end: f64,
    bend: f64,
    captured: bool,
}

/// The table of one distance (see the module's head).
struct Geodesics {
    r_o: f64,
    psi_c: f64,
    s_lo: f64,
    s_hi: f64,
    rows: Vec<OnceLock<GeoRow>>,
}

impl Geodesics {
    fn new(r_o: f64) -> Geodesics {
        let psi_c = shadow_radius(r_o);
        Geodesics {
            r_o,
            psi_c,
            s_lo: (-psi_c / GEO_ROW_A).asinh(),
            s_hi: ((PI - psi_c) / GEO_ROW_A).asinh(),
            rows: (0..GEO_ROWS).map(|_| OnceLock::new()).collect(),
        }
    }

    fn psi_of(&self, i: usize) -> f64 {
        let s = self.s_lo + (self.s_hi - self.s_lo) * i as f64 / (GEO_ROWS - 1) as f64;
        (self.psi_c + GEO_ROW_A * s.sinh()).clamp(0.0, PI)
    }

    /// The (fractional) row of look `psi`, and how many rows a radian of psi spans there.
    fn row_at(&self, psi: f64) -> (f64, f64) {
        let x = (psi - self.psi_c) / GEO_ROW_A;
        let per_s = (GEO_ROWS - 1) as f64 / (self.s_hi - self.s_lo);
        let f = ((x.asinh() - self.s_lo) * per_s).clamp(0.0, GEO_ROWS as f64 - 1.001);
        (f, per_s / (GEO_ROW_A * GEO_ROW_A + (psi - self.psi_c) * (psi - self.psi_c)).sqrt())
    }

    fn row(&self, i: usize) -> &GeoRow {
        self.rows[i].get_or_init(|| self.integrate(self.psi_of(i)))
    }

    /// Makes row `i` now (the prefill), the bits its first read would make.
    fn fill_row(&self, i: usize) {
        if i < GEO_ROWS {
            self.row(i);
        }
    }

    /// The orbit of look `psi` by RK4 in f64 (see the module's head).
    fn integrate(&self, psi: f64) -> GeoRow {
        let r_o = self.r_o;
        let uo = 1.0 / r_o;
        let b = r_o * psi.sin().max(1.0e-12) / (1.0 - uo).sqrt();
        let mut v = (1.0 / (b * b) - uo * uo * (1.0 - uo)).max(0.0).sqrt();
        if psi > 0.5 * PI {
            v = -v;
        }
        let mut u = uo;
        let step = PI / (GEO_COLS_PER_PI * GEO_SUBSTEPS) as f64;
        let mut cols = vec![0.0f32; GEO_COLS];
        cols[0] = u as f32;
        let deriv = |u: f64, v: f64| (v, -u + 1.5 * u * u);
        let steps = (GEO_PHI_MAX / step).ceil() as usize;
        for n in 1..=steps {
            let phi = (n - 1) as f64 * step;
            let next = (n - 1) / GEO_SUBSTEPS + 1;
            // (a ray so steep it leaves or falls in within a step, near psi 0 or pi, goes straight there: RK4 would
            // overshoot it into nonsense)
            if u + step * v <= 0.0 || u + step * v >= 1.0 {
                let escaped = v < 0.0;
                let end = phi + if escaped { u / -v } else { (1.0 - u) / v };
                beyond(&mut cols, next, end, if escaped { 0.0 } else { 1.0 });
                return GeoRow { u: cols.into(), end, bend: if escaped { end - (PI - psi) } else { 0.0 }, captured: !escaped };
            }
            let (k1u, k1v) = deriv(u, v);
            let (k2u, k2v) = deriv(u + 0.5 * step * k1u, v + 0.5 * step * k1v);
            let (k3u, k3v) = deriv(u + 0.5 * step * k2u, v + 0.5 * step * k2v);
            let (k4u, k4v) = deriv(u + step * k3u, v + step * k3v);
            let un = u + step / 6.0 * (k1u + 2.0 * k2u + 2.0 * k3u + k4u);
            let vn = v + step / 6.0 * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
            if un <= 0.0 {
                let end = phi + step * u / (u - un);
                beyond(&mut cols, next, end, 0.0);
                return GeoRow { u: cols.into(), end, bend: end - (PI - psi), captured: false };
            }
            if un >= 1.0 {
                let end = phi + step * (1.0 - u) / (un - u);
                beyond(&mut cols, next, end, 1.0);
                return GeoRow { u: cols.into(), end, bend: 0.0, captured: true };
            }
            (u, v) = (un, vn);
            if n % GEO_SUBSTEPS == 0 && n / GEO_SUBSTEPS < GEO_COLS {
                cols[n / GEO_SUBSTEPS] = u as f32;
            }
        }
        GeoRow { u: cols.into(), end: GEO_PHI_MAX, bend: 0.0, captured: true }
    }

    /// u of row `i` at `phi` (within the kept columns), linear between columns.
    fn u_at(&self, i: usize, phi: f64) -> f64 {
        let c = (phi * GEO_COLS_PER_PI as f64 / PI).clamp(0.0, (GEO_COLS - 1) as f64 - 1.0e-9);
        let j = c as usize;
        let t = c - j as f64;
        let u = &self.row(i).u;
        u[j] as f64 + (u[j + 1] as f64 - u[j] as f64) * t
    }
}

/// The tables the maps share, by distance's bits: built once, kept while a map holds them and GEO_KEEP more besides.
static TABLES: Mutex<Vec<(u64, Arc<Geodesics>)>> = Mutex::new(Vec::new());

fn table_for(r_o: f64) -> Arc<Geodesics> {
    let mut kept = TABLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, table)) = kept.iter().find(|(k, _)| *k == r_o.to_bits()) {
        return table.clone();
    }
    while kept.iter().filter(|(_, t)| Arc::strong_count(t) == 1).count() > GEO_KEEP {
        if let Some(i) = kept.iter().position(|(_, t)| Arc::strong_count(t) == 1) {
            kept.remove(i);
        }
    }
    let table = Arc::new(Geodesics::new(r_o));
    kept.push((r_o.to_bits(), table.clone()));
    table
}

/// A black body's colour at luminance 1 (Planck's law against the CIE 1931 observer, spectrum.rs), tabled over ln T
/// from 500 to 100 000 K.
const BB_STEPS: usize = 512;
const BB_LO: f64 = 6.214_608_1; // ln 500
const BB_HI: f64 = 11.512_925_5; // ln 100000

fn black_body(kelvin: f64) -> Vec3f {
    static TABLE: OnceLock<Vec<Vec3f>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..BB_STEPS).map(|i| spectrum_rgb(&planck((BB_LO + (BB_HI - BB_LO) * i as f64 / (BB_STEPS - 1) as f64).exp() as f32))).collect()
    });
    let x = ((kelvin.max(1.0).ln() - BB_LO) / (BB_HI - BB_LO) * (BB_STEPS - 1) as f64).clamp(0.0, (BB_STEPS - 1) as f64 - 1.0e-6);
    let i = x as usize;
    let t = (x - i as f64) as f32;
    table[i] + (table[i + 1] - table[i]) * t
}

/// The Page-Thorne flux's shape of a disk round a hole with no spin (r in r_s, x = sqrt(2 r)): 0 inside the last stable
/// orbit (r 3).
fn page_thorne(r: f64) -> f64 {
    let x = (2.0 * r).sqrt();
    let x0 = 6f64.sqrt();
    if x <= x0 {
        return 0.0;
    }
    let s3 = 3f64.sqrt();
    let bracket = x - x0 - 0.5 * s3 * ((x - s3) / (x0 - s3)).ln() + 0.5 * s3 * ((x + s3) / (x0 + s3)).ln();
    bracket / (x.powi(5) * (x * x - 3.0))
}

/// The flux's peak (about 4.1 r_s).
fn page_thorne_peak() -> f64 {
    static PEAK: OnceLock<f64> = OnceLock::new();
    *PEAK.get_or_init(|| (0..4000).map(|i| page_thorne(3.0 + i as f64 * 0.005)).fold(0.0, f64::max))
}

fn smooth01(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// What a look through the hole sees (`BlackHole::lens`): the sky behind it is read along `dir` over a footprint
/// `major` by `minor` radians wide, the wider along `axis` (square to `dir`), and shows by `through` (the disk and
/// the shadow in front of it hide the rest), under the disk's own light `light`.
pub(crate) struct Lens {
    pub(crate) dir: Vec3f,
    axis: Vec3f,
    major: f32,
    minor: f32,
    pub(crate) light: Vec3f,
    pub(crate) through: f32,
}

impl Lens {
    /// How many reads the footprint takes and the width each is read at: one at the narrower width, or up to
    /// LENS_TAPS along the wider, each as wide as its share of it.
    pub(crate) fn taps(&self) -> (usize, f32) {
        let ratio = self.major / self.minor.max(1.0e-9);
        if !(ratio > 1.5) {
            return (1, self.minor);
        }
        let n = (ratio.ceil() as usize).clamp(1, LENS_TAPS);
        (n, self.minor.max(self.major / LENS_TAPS as f32))
    }

    /// Read `i` of `n` along the wider axis, on the great circle through `dir`.
    pub(crate) fn tap(&self, i: usize, n: usize) -> Vec3f {
        if n <= 1 {
            return self.dir;
        }
        let o = ((i as f32 + 0.5) / n as f32 - 0.5) * self.major.min(std::f32::consts::PI);
        (self.dir * o.cos() + self.axis * o.sin()).normalize()
    }
}

/// The disk's frame and settings.
struct Disk {
    /// Its north (the gas orbits counterclockwise about it) and two axes in its plane.
    n: V,
    b1: V,
    b2: V,
    inner: f64,
    outer: f64,
    kelvin: f64,
    level: f64,
    seed: u32,
    /// The most sin psi of a look that comes within `outer` of the hole (a look out from it never does; the viewer
    /// within `outer`: any look, f64::MAX).
    sin_reach: f64,
}

impl Disk {
    /// Whether the look `psi` (its sine `sin_psi`) from the hole, `texel` wide, can meet the disk: one heading in whose
    /// orbit's nearest point (impact b = r/sqrt(1 - 1/r)) lies within `outer`, so the rest of the sky skips the crossings.
    fn seen(&self, psi: f64, sin_psi: f64, texel: f64) -> bool {
        self.sin_reach == f64::MAX || (psi - texel < 0.5 * PI && sin_psi - texel <= self.sin_reach)
    }
}

/// A black hole of one map (see the module's head).
pub(crate) struct BlackHole {
    pub(crate) centre: Vec3f,
    h: V,
    geo: Arc<Geodesics>,
    /// Where the bend starts to fade and where it is gone (None: it reaches the whole sky).
    fade: Option<(f64, f64)>,
    /// The cosine of its reach (-2: the whole sky).
    pub(crate) cos_reach: f32,
    disk: Option<Disk>,
}

impl BlackHole {
    /// The hole of `p` (kind "black hole", as clamp() holds it): its shadow `size_deg` across where it stands.
    pub(crate) fn new(p: &SkyBodyParams) -> BlackHole {
        let hp = p.hole.clone().unwrap_or_default();
        let centre = dir_from_az_el(p.azimuth_deg, p.elevation_deg).normalize();
        let h = unit(v64(centre));
        let r_o = distance_for((0.5 * p.size_deg as f64).to_radians());
        let geo = table_for(r_o);
        let disk = hp.disk.then(|| {
            // (the look's up: the sky's up across it, or north toward the hole at the zenith or the nadir, turned by
            // `turn_deg` about the look; the north tilted from the viewer toward it by `tilt_deg`)
            let world_up = if h[1].abs() > 0.999 { v64(dir_from_az_el(p.azimuth_deg, 0.0)) } else { [0.0, 1.0, 0.0] };
            let up = unit(add(world_up, h, -dot(h, world_up)));
            let side = cross(h, up);
            let (st, ct) = hp.turn_deg.to_radians().sin_cos();
            let up = add(scale(up, ct as f64), side, st as f64);
            let (si, ci) = (hp.tilt_deg as f64).to_radians().sin_cos();
            let n = unit(add(scale(h, -ci), up, si));
            let b1 = square_to(n);
            let b2 = cross(n, b1);
            let level = DISK_LEVEL * 2f64.powf(hp.level_ev as f64);
            let outer = hp.outer as f64;
            // (a look's impact b = r_o sin psi / sqrt(1 - 1/r_o); the orbit nearest `outer` has b = outer / sqrt(1 - 1/outer))
            let sin_reach = if r_o > outer { 1.0001 * outer / r_o * ((1.0 - 1.0 / r_o) / (1.0 - 1.0 / outer)).sqrt() } else { f64::MAX };
            Disk { n, b1, b2, inner: hp.inner as f64, outer, kelvin: hp.kelvin as f64, level, seed: p.seed, sin_reach }
        });
        // The bend fades where its shear 1 / (r_o (1 - cos psi)) falls under LENS_SHEAR_KEPT, out to twice that angle,
        // but never inside the disk's own reach; a hole that bends the sky that much everywhere reaches all of it.
        let knee = 1.0 / (r_o * LENS_SHEAR_KEPT);
        let disk_reach = disk.as_ref().map_or(0.0, |d| if d.outer < 0.9 * r_o { 1.2 * (d.outer / r_o).asin() } else { PI });
        let fade = (knee < 2.0).then(|| (1.0 - knee).acos().max(disk_reach)).filter(|&full| 2.0 * full < PI).map(|full| (full, 2.0 * full));
        let cos_reach = fade.map_or(-2.0, |(_, reach)| reach.cos() as f32);
        BlackHole { centre, h, geo, fade, cos_reach, disk }
    }

    /// Makes the table's rows on `run`'s threads (the bake's, never the UI's), the bits their first reads would make.
    pub(crate) fn prefill(&self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) {
        let geo = &self.geo;
        run(GEO_ROWS, &|i| geo.fill_row(i));
    }

    /// The bend's weight at `psi` and its slope.
    fn weight(&self, psi: f64) -> (f64, f64) {
        match self.fade {
            Some((full, reach)) if psi > full => {
                let x = ((reach - psi) / (reach - full)).clamp(0.0, 1.0);
                (x * x * (3.0 - 2.0 * x), if x > 0.0 && x < 1.0 { -6.0 * x * (1.0 - x) / (reach - full) } else { 0.0 })
            }
            _ => (1.0, 0.0),
        }
    }

    /// The look `d` (the map's frame) for a lookup `texel` wide (radians, > 0): None outside the hole's reach, else
    /// where and how the sky behind is read and what the hole shows over it.
    pub(crate) fn lens(&self, d: Vec3f, texel: f32) -> Option<Lens> {
        if !(d.dot(self.centre) > self.cos_reach) {
            return None;
        }
        let geo = &*self.geo;
        let texel = (texel as f64).max(1.0e-7);
        let d = unit(v64(d));
        let c = dot(d, self.h);
        let across = add(d, self.h, -c);
        let sin_psi = dot(across, across).sqrt();
        let psi = sin_psi.atan2(c);
        let e1 = scale(self.h, -1.0);
        let e2 = if sin_psi > 1.0e-12 { scale(across, 1.0 / sin_psi) } else { square_to(self.h) };
        let normal = cross(e1, e2);
        // The disk in front of whatever the look ends on.
        let (light, through) = match &self.disk {
            Some(disk) if disk.seen(psi, sin_psi, texel) => self.disk_along(disk, psi, e1, e2, texel),
            _ => (Vec3f::default(), 1.0),
        };
        // The shadow: the share of the texel past its edge; the sky there read along the escaped part's middle.
        let escaped = ((psi - geo.psi_c) / texel + 0.5).clamp(0.0, 1.0);
        let through = through * escaped as f32;
        let psi = psi.max(geo.psi_c + 0.25 * texel);
        let (f, rows_per_psi) = geo.row_at(psi);
        let i = f as usize;
        let t = f - i as f64;
        let (a, b) = (geo.row(i), geo.row(i + 1));
        if a.captured || b.captured {
            // (within about 1e-6 of the edge a ray still winds: it shows nothing behind)
            return Some(Lens { dir: v32(d), axis: v32(e2), major: texel as f32, minor: texel as f32, light, through: 0.0 });
        }
        let (w, dw) = self.weight(psi);
        let bend = a.bend + (b.bend - a.bend) * t;
        let phi = PI - psi + bend * w;
        let slope = -1.0 + (b.bend - a.bend) * rows_per_psi * w + bend * dw;
        let (sp, cp) = phi.sin_cos();
        let dir = add(scale(e1, cp), e2, sp);
        let radial = add(scale(e1, -sp), e2, cp);
        let along = texel * slope.abs();
        let square = texel * if psi.sin() > 1.0e-6 { sp.abs() / psi.sin() } else { slope.abs() };
        let (axis, major, minor) = if along >= square { (radial, along, square) } else { (normal, square, along) };
        Some(Lens { dir: v32(unit(dir)), axis: v32(axis), major: major as f32, minor: minor.max(1.0e-9) as f32, light, through })
    }

    /// The disk's crossings of the look `psi` from the hole in the plane (e1, e2), front to back: their light and the
    /// share of what lies behind them they let through.
    fn disk_along(&self, disk: &Disk, psi: f64, e1: V, e2: V, texel: f64) -> (Vec3f, f32) {
        let geo = &*self.geo;
        let r_o = geo.r_o;
        let (f, _) = geo.row_at(psi);
        let i = f as usize;
        let t = f - i as f64;
        let (a, b) = (geo.row(i), geo.row(i + 1));
        let end = if a.captured == b.captured { a.end + (b.end - a.end) * t } else if t < 0.5 { a.end } else { b.end };
        let normal = cross(e1, e2);
        let first = |e2: V| {
            let phi = (-dot(disk.n, e1)).atan2(dot(disk.n, e2));
            if phi < 0.0 { phi + PI } else if phi >= PI { phi - PI } else { phi }
        };
        let phi0 = first(e2);
        // the looks half a texel in and out from the hole and a texel across (turned about the hole), whose crossings
        // give the crossing's spread over the texel: secants a texel wide, which move smoothly from texel to texel where
        // a slope of the tables' linear reads would jump at each row and column (and step the turbulence's octaves)
        let turn = texel / psi.sin().max(1.0e-6);
        let e2x = add(scale(e2, turn.cos()), cross(self.h, e2), turn.sin());
        let mut phi0x = first(e2x);
        if phi0x - phi0 > 0.5 * PI {
            phi0x -= PI;
        } else if phi0 - phi0x > 0.5 * PI {
            phi0x += PI;
        }
        let g_o = 1.0 / (1.0 - 1.0 / r_o).sqrt();
        let impact = r_o * psi.sin() * g_o;
        let lz = -impact * dot(normal, disk.n);
        let u_row = |f: f64, phi: f64| {
            let i = f as usize;
            geo.u_at(i, phi) + (geo.u_at(i + 1, phi) - geo.u_at(i, phi)) * (f - i as f64)
        };
        let u_here = |phi: f64| u_row(f, phi);
        let (f_in, f_out) = (geo.row_at((psi - 0.5 * texel).max(0.0)).0, geo.row_at((psi + 0.5 * texel).min(PI)).0);
        let (mut light, mut through) = (Vec3f::default(), 1.0f64);
        let last = (GEO_COLS - 1) as f64 * PI / GEO_COLS_PER_PI as f64;
        for k in 0..3 {
            let phi = phi0 + k as f64 * PI;
            if phi >= end || phi > last || through < 1.0e-3 {
                break;
            }
            // (the viewer's own point when it stands in the disk's plane)
            if phi < 1.0e-6 {
                continue;
            }
            let u = u_here(phi);
            if !(u > 1.0e-6) {
                continue;
            }
            let r = 1.0 / u;
            // the crossing's spread over the texel: radially from the rows' slope, across from the turned look
            // (a look that escaped before phi counts as gone out to u 0 there)
            let (u_in, u_out) = (u_row(f_in, phi).max(0.0), u_row(f_out, phi).max(0.0));
            let dr_along = if u_in > 1.0e-6 && u_out > 1.0e-6 { (1.0 / u_in - 1.0 / u_out).abs() } else { r * r * (u_in - u_out).abs() };
            let phix = phi0x + k as f64 * PI;
            let ux = if phix > 0.0 && phix <= last { u_here(phix) } else { u };
            let rx = if ux > 1.0e-6 { 1.0 / ux } else { r };
            let dr_across = (rx - r).abs();
            let span = (dr_along * dr_along + dr_across * dr_across).sqrt();
            // the part of the span on the disk, and its middle
            let (lo, hi) = ((r - 0.5 * span).max(disk.inner), (r + 0.5 * span).min(disk.outer));
            if !(hi > lo) && !(span <= 0.0 && r >= disk.inner && r <= disk.outer) {
                continue;
            }
            let (share, r) = if span > 0.0 { (((hi - lo) / span).min(1.0), 0.5 * (lo + hi)) } else { (1.0, r) };
            // the radial envelope: the opacity fades in at `inner`; toward `outer` the gas thins out, the share of the
            // look it covers and its light falling off together (a veil, never an unlit dark band over the sky)
            let fade = smooth01((r - disk.inner) / (DISK_EDGE_FADE * disk.inner));
            let soft = smooth01((disk.outer - r) / (DISK_OUTER_SOFT * disk.outer));
            // (held to 1 where the disk is whole: a bright star behind must not show through a 3e-4 leak)
            let alpha = ((1.0 - (-DISK_TAU * fade).exp()) / (1.0 - (-DISK_TAU).exp())).min(1.0) * soft * share;
            if !(alpha > 0.0) {
                continue;
            }
            // the gas's shift, its emission angle and its temperature
            let ut = 1.0 / (1.0 - 1.5 / r).max(1.0e-9).sqrt();
            let omega = (0.5 / (r * r * r)).sqrt();
            let g_inf = 1.0 / (ut * (1.0 - omega * lz));
            let g = g_o * g_inf;
            let mu = ((impact * impact - lz * lz).max(0.0).sqrt() / r * g_inf).min(1.0);
            let limb = (1.0 + 2.06 * mu) / 3.06;
            let flux = page_thorne(r) / page_thorne_peak();
            // the turbulence at the crossing and at the turned look's, for its footprint
            let at = |phi: f64, e2: V, r: f64| -> V {
                let p = add(scale(e1, phi.cos()), e2, phi.sin());
                let az = dot(p, disk.b2).atan2(dot(p, disk.b1)) - (0.5 / (r * r * r)).sqrt() * DISK_SHEAR;
                [DISK_ANGLE_SCALE * az.cos(), DISK_ANGLE_SCALE * az.sin(), DISK_LOG_R_SCALE * r.ln()]
            };
            let q = at(phi, e2, r);
            let qx = at(phix, e2x, rx.clamp(disk.inner, disk.outer.max(disk.inner)));
            let dq = add(qx, q, -1.0);
            let foot_across = dot(dq, dq).sqrt();
            let foot_along = DISK_LOG_R_SCALE * dr_along / r;
            let foot = foot_across.max(foot_along);
            let n = self.turbulence(q, foot, disk.seed);
            let dens = (DISK_CONTRAST * n).exp();
            let lum = disk.level * limb * g.powi(4) * flux * dens;
            let colour = black_body(g * disk.kelvin * flux.powf(0.25) * dens.powf(0.25));
            light += colour * ((lum * alpha * through) as f32);
            through *= 1.0 - alpha;
        }
        (light, through as f32)
    }

    /// The disk's turbulence at noise point `q` for a footprint `foot` wide (noise units): an fbm of gradient noise
    /// whose bands wander in radius, each octave turned against the last, those finer than two footprints faded out
    /// (they count as their mean, 0).
    fn turbulence(&self, q: V, foot: f64, seed: u32) -> f64 {
        let wander = perlin3((0.6 * q[0] + 11.3) as f32, (0.6 * q[1] - 7.1) as f32, (0.3 * q[2] + 5.2) as f32, seed ^ 0x4248_5741) as f64;
        let (x, y, z) = (q[0], q[1], q[2] + DISK_WANDER * wander);
        let (mut sum, mut norm, mut amp, mut freq) = (0.0f64, 0.0f64, 1.0f64, 1.0f64);
        for o in 0..DISK_OCTAVES {
            let keep = (1.0 - (foot * freq - 0.25) / 0.25).clamp(0.0, 1.0);
            if keep > 0.0 {
                let (s, c) = (1.3 * o as f64).sin_cos();
                let (xx, yy) = (c * x - s * y, s * x + c * y);
                let v = perlin3((xx * freq + 17.1 * o as f64) as f32, (yy * freq - 5.3 * o as f64) as f32, (z * freq + 3.7 * o as f64) as f32, seed.wrapping_add((o as u32).wrapping_mul(0x9e37_79b9))) as f64;
                sum += keep * amp * v;
            }
            norm += amp;
            amp *= DISK_PERSISTENCE;
            freq *= 2.0;
        }
        sum / norm
    }
}
