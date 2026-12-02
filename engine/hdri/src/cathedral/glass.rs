//! Stained glass as a picture in a window's own frame (tracery.rs), drawn by code: what each point of a light lets
//! through (its transmittance, RGB) and how much of it lead and iron cover.
//!
//! The glass is laid out as glaziers lay it out, in designed regions, never free crazy paving:
//! - a border up every light's jambs (two strips cut across, a white pearled fillet inside; round the head only the
//!   fillet, which the head's lobes would drown in a full border), a column of medallions
//!   (circles and quatrefoils, each a rosette: an eye, a ring of petals, a band of pieces, a coloured fillet) on a
//!   mosaic ground of diamonds with roundels at their corners (`medallion`);
//! - grisaille: pale quarries painted with a trellis of leaves on a matt ground, strapwork circles with coloured
//!   bosses and a coloured band across (`grisaille`); clear quarries (`quarries`);
//! - designed windows: an abstract design over the whole window (a tree of life against a sun, a rose, a shard
//!   mosaic, quarries, flowing leaves), a lead network generated from the window's seed and outline whose cells are
//!   pieces glazed, painted and aged as a glass painter works (designs.rs, built per window and kept with its
//!   `Glazing`);
//! - the tracery's circles, foils and a rose's parts: a ruby fillet round the edge, one strong ground colour
//!   (neighbouring circles alternate), a rosette in the middle of a large one (`round`, `spoke`).
//! Every piece is 5 to 12 cm, one colour with its
//! own density, streaks and a little milkiness, as pot metal is; ruby is flashed, so streakier. A piece never lets
//! through more than all the light. Leads (6 mm) run round every piece, iron T-bars (25 mm) between the panels and
//! saddle bars (12 mm) across them; in a medallion window the armature bends round the medallions.
//!
//! Seen from far, nothing sparkles: every line is the share of the footprint it covers (patterns.rs `edge`) and
//! fades to its mean once its spacing is unresolved, every small shape mixes in by its cover, and a piece's own
//! colour fades to its region's as the piece passes under the footprint (`lod`).
//!
//! The palettes (`Palette`): blue and red (13th-century Chartres), red, blue and gold, grisaille, clear, designed. The
//! first four's transmittances are set so that, against the sky, coloured glass sits 3 to 5 stops over stone lit at
//! 1/128 of the sky, pale glass 5 to 6 and clear 6.5 to 7 (as measured on real interiors); the designed glass's are its
//! own (stained.rs `PAL`).
//!
//! Cost: one lookup is a few region tests, one lattice and at most three noise reads and a few powers.

use makepad_draw::*;

use std::sync::{Arc, OnceLock};

use super::designs::{Design, DesignGlass};
use super::stained::cover;
use super::tracery::{foil, Motif, Part, Window};
use crate::noise::hash3_u32;
use crate::patterns::{edge, gl, h01, lod, smooth};

/// A window's glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    /// Deep cobalt grounds with ruby, medallions of every colour (13th-century Chartres).
    BlueRed,
    /// Gold and white grounds with ruby rings and borders, cobalt roundels and petals.
    RedBlueGold,
    /// Pale painted quarries, coloured bosses and a band.
    Grisaille,
    /// Plain leaded quarries.
    Clear,
    /// A designed window: an abstract design generated from the window's seed over the whole window, in glass of
    /// many colours piece by piece, painted and aged (designs.rs).
    Designed(Design),
    /// Clear quarries inside a coloured border: a window a later glazier reglazed plainly, keeping a border.
    Plain,
    /// A church's mixed glazing: the nave deals each window its own glass by its storey and place (nave.rs
    /// `scheme`); read on its own it is grisaille.
    Mixed,
}

/// What a point of the glass does: the light it lets through (already times what lead and iron leave of it) and
/// the share lead and iron cover (they are opaque; their own face is lit from the room).
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub t: Vec3f,
    pub opaque: f32,
    /// The share of `t` that keeps its way through the glass (what the sun's beam, its pools and its shafts carry);
    /// the rest the paint scatters, so it leaves the glass's inner face as an even glow (windows.rs `outside`). A
    /// grisaille's matt ground is a layer of fired oxide grains that lets light through but no view (`trellis`):
    /// what it passes is scattered, and only where the painter scraped the leaves out does the sun keep its way.
    /// Unpainted glass keeps it all.
    pub keeps: f32,
}

impl Pane {
    fn clear(t: Vec3f, opaque: f32) -> Pane {
        Pane { t, opaque, keeps: 1.0 }
    }
}

const fn rgb(x: f32, y: f32, z: f32) -> Vec3f {
    Vec3f { x, y, z }
}

// The glass colours, as transmittance: pot metal of the 13th century, clean enough that coloured glass sits 3.5 to
// 4.5 stops over the stone lit round it (as the real Groote Kerk measures).
const RUBY: Vec3f = rgb(0.58, 0.05, 0.04);
const COBALT: Vec3f = rgb(0.07, 0.15, 0.58);
const GOLD: Vec3f = rgb(0.56, 0.32, 0.05);
const EMERALD: Vec3f = rgb(0.09, 0.29, 0.10);
const MURREY: Vec3f = rgb(0.31, 0.09, 0.20);
const FLESH: Vec3f = rgb(0.62, 0.43, 0.33);
/// White glass is pale grey with a little green in it (potash glass with iron in it), its inner face dimmed and
/// yellowed a little by age and grime, and where its maker cleared it with manganese gone a faint pink in the sun of
/// the centuries: about 0.6 of the light, where clean window glass passes 0.85.
const WHITE: Vec3f = rgb(0.61, 0.59, 0.54);
const CLEAR: Vec3f = rgb(0.80, 0.84, 0.78);

/// Lead came, iron T-bar and saddle bar widths (m).
const LEAD: f32 = 0.006;
const T_BAR: f32 = 0.025;
const SADDLE: f32 = 0.012;
/// The armature's panels: a T-bar at most this far from the next.
const PANEL: f32 = 0.72;

/// The colours a palette gives each role (the red, blue and gold windows on a gold and white ground, so their light
/// is the warm peach of the reference's apse): the diaper's ground (its cells alternating `ground` and `ground2`) and
/// its roundels, the border's strips and fillet, a medallion's ring, petals, band and eye, the tracery circles'
/// grounds. Real windows hold more white and pale glass than their strong colours suggest, and that glass carries
/// most of their light, so the light they throw is milder than their colours.
struct Colours {
    ground: Vec3f,
    ground2: Vec3f,
    node: Vec3f,
    border: [Vec3f; 3],
    fillet: Vec3f,
    ring: Vec3f,
    petals: [Vec3f; 2],
    band: [Vec3f; 2],
    lobes: [Vec3f; 2],
    eye: Vec3f,
}

fn colours(p: Palette) -> Colours {
    match p {
        Palette::BlueRed | Palette::Grisaille | Palette::Clear | Palette::Mixed => Colours {
            ground: COBALT,
            ground2: COBALT,
            node: WHITE,
            border: [COBALT, WHITE, GOLD],
            fillet: WHITE,
            ring: RUBY,
            petals: [WHITE, EMERALD],
            band: [COBALT, WHITE],
            lobes: [COBALT, RUBY],
            eye: GOLD,
        },
        Palette::RedBlueGold | Palette::Plain => Colours {
            ground: GOLD,
            ground2: WHITE,
            node: COBALT,
            border: [RUBY, COBALT, GOLD],
            fillet: WHITE,
            ring: RUBY,
            petals: [COBALT, FLESH],
            band: [MURREY, WHITE],
            lobes: [RUBY, GOLD],
            eye: WHITE,
        },
        // a designed window's glass is its design's: `pane` returns it before it asks for colours
        Palette::Designed(_) => unreachable!("designed glass has no palette colours"),
    }
}

fn mix3(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

fn luma(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

/// One piece of glass of colour `c` (its hash `h`, its size `size`): a density of its own (thicker glass is deeper
/// and darker), streaks and seed through it, flashed ruby streakier, a little milky weathering; all faded to the
/// colour itself as the piece passes under the footprint.
fn piece(c: Vec3f, h: u32, size: f32, x: f32, y: f32, foot: f32) -> Vec3f {
    // seen over more than a piece and past its swells and streaks (a far read, a sun pool's) a piece is its glass:
    // everything below fades to nothing there
    if foot >= size.max(0.04) {
        return c;
    }
    // pieces alternate, so their pattern's wavelength is two pieces
    let k = lod(2.0 * size, foot);
    let dense = 1.0 + k * 0.75 * (h01(h, 1) - 0.45);
    let mut t = vec3f(c.x.powf(dense), c.y.powf(dense), c.z.powf(dense));
    // blown glass is thicker in places (a slow swell through the piece) and streaked one way; flashed ruby's thin
    // red layer varies most
    let ang = h01(h, 2) * std::f32::consts::PI;
    let (ca, sa) = (ang.cos(), ang.sin());
    let (u, v) = (x * ca + y * sa, -x * sa + y * ca);
    let ruby = (c.x > 4.0 * c.y) as i32 as f32;
    let swell = gl(x, y, 0.07, foot, h ^ 5);
    let streak = gl(u, 4.0 * v, 0.05, foot, h);
    t = t * (1.0 + 0.22 * swell + 0.10 * streak);
    t.x *= 1.0 + 0.30 * ruby * gl(u, 8.0 * v, 0.08, foot, h ^ 7);
    // pot metal from one batch to the next leans warmer or cooler
    let lean = 0.3 * k * (h01(h, 6) - 0.5);
    t = vec3f(t.x * (1.0 + lean), t.y, t.z * (1.0 - lean));
    // weathering: many pieces a little milky, a few much, their colour greyed
    let milk = 0.5 * h01(h, 3) * h01(h, 4) * k;
    mix3(t, vec3f(1.0, 1.0, 1.0) * luma(t), milk)
}

/// The matt paint glaziers wash toward a piece's edges, `e` metres in from its lead: its factor on the light.
fn matt(e: f32, foot: f32) -> f32 {
    matt_to(e, foot, 0.92)
}

/// `matt` fading to `mean` (what it leaves of a piece's light on the whole, which the smaller the pieces the less)
/// once the pieces' edges pass under the footprint.
fn matt_to(e: f32, foot: f32, mean: f32) -> f32 {
    let k = lod(0.05, foot);
    1.0 - k * 0.28 * (1.0 - smooth(0.003, 0.022, e)) - (1.0 - k) * (1.0 - mean)
}

/// The lead's share at `e` metres from the nearest lead line's middle, the lines `spacing` apart.
fn lead(e: f32, foot: f32, spacing: f32) -> f32 {
    edge(e - 0.5 * LEAD, foot, spacing, (2.0 * LEAD / spacing).min(1.0))
}

/// The distance from `x` to the nearest multiple of `p`.
fn to_grid(x: f32, p: f32) -> f32 {
    let f = x / p;
    (f - f.round()).abs() * p
}

/// The armature across a light from its sill `sill` to its top `top`: T-bars between panels (none inside a
/// medallion, `inside` > 0, where the iron bends round it instead) and a saddle bar across each panel's middle. Its
/// cover.
pub(super) fn armature(y: f32, sill: f32, top: f32, inside: f32, foot: f32) -> f32 {
    let n = ((top - sill) / PANEL).ceil().max(1.0);
    let p = (top - sill) / n;
    let yy = y - sill;
    let tbar = if inside > 0.0 && yy > 0.5 * p && yy < (n - 0.5) * p { 0.0 } else { edge(to_grid(yy, p) - 0.5 * T_BAR, foot, p, T_BAR / p) };
    let saddle = edge(to_grid(yy - 0.5 * p, p) - 0.5 * SADDLE, foot, p, SADDLE / p);
    1.0 - (1.0 - tbar) * (1.0 - saddle)
}

/// A mosaic ground of diamonds of side `s` with a roundel of `node` at each corner: its colour and the distance to
/// its nearest lead.
fn diaper(x: f32, y: f32, s: f32, ground: Vec3f, ground2: Vec3f, node: Vec3f, foot: f32, seed: u32) -> (Vec3f, f32) {
    let q = 1.0 / (s * std::f32::consts::SQRT_2);
    let (a, b) = ((x + y) * q * std::f32::consts::SQRT_2, (y - x) * q * std::f32::consts::SQRT_2);
    let (ia, ib) = (a.floor(), b.floor());
    let line = ((a - a.round()).abs().min((b - b.round()).abs())) * s;
    let (na, nb) = (a - a.round(), b - b.round());
    let rn = 0.16 * s;
    let dn = (na * na + nb * nb).sqrt() * s - rn;
    let h = hash3_u32(ia as i32, ib as i32, 7, seed);
    // the cells alternate the two grounds, which mix to their mean once the footprint passes a pair of cells
    let k = lod(2.0 * s, foot);
    let mean = (ground + ground2) * 0.5;
    let cell = if (ia + ib) as i32 & 1 == 0 { ground } else { ground2 };
    let g = piece(mean + (cell - mean) * k, h, s, x, y, foot);
    let hn = hash3_u32(a.round() as i32, b.round() as i32, 8, seed);
    let n = piece(node, hn, 2.0 * rn, x, y, foot);
    let cover = edge(dn, foot, s, std::f32::consts::PI * rn * rn / (s * s));
    let e = if dn < 0.0 { -dn } else { line.min(dn) };
    (mix3(g, n, cover), e)
}

/// Where a point lies in a light: its place across and up, how far in from the light's glass edge, the light's
/// glass width and its sill and top (m, in the light's frame).
#[derive(Clone, Copy)]
struct InLight {
    x: f32,
    y: f32,
    d: f32,
    w: f32,
    sill: f32,
    top: f32,
}

/// A window's glass: its palette, its seed, what the seed deals a grisaille window (`grisaille_set`) and, for a
/// designed window, its design (designs.rs), built the first time the window's glass is read and kept: a `Glazing`
/// belongs to one window's tracery.
#[derive(Clone)]
pub struct Glazing {
    pub palette: Palette,
    pub seed: u32,
    grisaille: GrisailleSet,
    designed: Arc<OnceLock<DesignGlass>>,
}

impl Glazing {
    pub fn new(palette: Palette, seed: u32) -> Glazing {
        Glazing { palette, seed, grisaille: grisaille_set(seed), designed: Arc::new(OnceLock::new()) }
    }

    /// The designed glass of the window `win` this glazing belongs to (None for another palette), dealt the first
    /// time it is asked for.
    pub fn designed(&self, win: &Window) -> Option<&DesignGlass> {
        match self.palette {
            Palette::Designed(d) => Some(self.designed.get_or_init(|| DesignGlass::new(win, d, self.seed))),
            _ => None,
        }
    }
}

impl std::fmt::Debug for Glazing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Glazing").field("palette", &self.palette).field("seed", &self.seed).field("drawn", &self.designed.get().is_some()).finish()
    }
}

/// The glass at a point of a window: the probe's part and its distance in from the glass edge (`-sd`), the window's
/// glazing and the footprint.
pub fn pane(win: &Window, part: &Part, d: f32, glass: &Glazing, foot: f32) -> Pane {
    let (palette, seed) = (glass.palette, glass.seed);
    if let Some(g) = glass.designed(win) {
        let (t, opaque) = g.at(win, part, d, foot);
        return Pane::clear(vec3f(t[0], t[1], t[2]), opaque);
    }
    let seed = seed ^ (part.index as u32).wrapping_mul(0x9e37_79b9) ^ part.copy.wrapping_mul(0x85eb_ca6b);
    let c = colours(palette);
    let bar = win.sections[part.order].width;
    if let Some(rose) = win.rose {
        return match part.index {
            0 => round(&c, palette, part.lx, part.ly, d, rose.eye - 0.5 * win.sections[1].width, 0, foot, seed),
            1 => spoke(&c, palette, part, d, rose.light_w, rose.ring - rose.ring_r - rose.eye, foot, seed),
            _ => round(&c, palette, part.lx, part.ly, d, rose.ring_r - 0.5 * bar, 0, foot, seed),
        };
    }
    match win.motif(part.index) {
        Motif::Light { w, k, .. } => {
            let at = InLight { x: part.lx, y: part.ly, d, w: w - bar, sill: win.sill, top: super::tracery::apex(w, k) };
            match palette {
                Palette::BlueRed | Palette::RedBlueGold => medallion(&c, &at, foot, seed),
                Palette::Designed(_) => unreachable!("designed glass returns first"),
                Palette::Grisaille | Palette::Mixed => grisaille(&at, foot, &glass.grisaille, seed),
                Palette::Clear => quarries(&at, foot, seed),
                Palette::Plain => plain(&c, &at, foot, seed),
            }
        }
        Motif::Circle { r, .. } => round(&c, palette, part.lx, part.ly, d, r - 0.5 * bar, part.index as u32 + part.copy, foot, seed),
    }
}

/// A border `bw` wide round a light: strips cut across it every 9 cm in the border's colours, a stem of painted
/// foliage along it, and a white fillet inside with painted pearls. Its colour, its paint and the distance to its
/// nearest lead; None off the border.
fn border(c: &Colours, at: &InLight, bw: f32, foot: f32, seed: u32) -> Option<(Vec3f, f32, f32)> {
    let fw = (0.18 * bw).clamp(0.012, 0.024);
    // the border runs up the jambs; round the head, whose lobes it would fill, only its fillet goes on
    if at.d >= bw || (at.y > 0.0 && at.d >= fw) {
        return None;
    }
    let bw = if at.y > 0.0 { fw } else { bw };
    let cut = 0.09;
    if at.d > bw - fw {
        let h = hash3_u32((at.y / cut).floor() as i32, 3, 11, seed);
        let g = piece(c.fillet, h, cut, at.x, at.y, foot);
        // pearls: clear beads every 2.8 cm in a dark painted line
        let by = at.y - to_grid_c(at.y, 0.028);
        let r = ((at.d - (bw - 0.5 * fw)).powi(2) + (at.y - by).powi(2)).sqrt();
        let bead = edge(r - 0.33 * fw, foot, 0.028, bead_share(fw));
        let paint = 1.0 - 0.85 * (1.0 - bead);
        return Some((g, paint, (at.d - (bw - fw)).min(bw - at.d).max(0.0)));
    }
    // the band in two strips, each cut across every 4.5 cm and staggered, so its colours mix as a border's do
    let outer = at.d < 0.5 * (bw - fw);
    let cut = 0.5 * cut;
    let i = (at.y / cut + 0.5 * outer as i32 as f32).floor();
    let h = hash3_u32(i as i32, 2 + outer as i32, 10, seed);
    // each piece one of the three colours, which mix to their mean once the footprint passes a few pieces (a sun pool
    // through the border, seen far or at a slant, would otherwise pick one piece's colour a texel: a dotted fringe)
    let k = lod(3.0 * cut, foot);
    let mean = (c.border[0] + c.border[1] + c.border[2]) * (1.0 / 3.0);
    let g = piece(mean + (c.border[(h % 3) as usize] - mean) * k, h, cut, at.x, at.y, foot);
    // a painted stem winding along the border
    let span = bw - fw;
    let s = at.d - 0.5 * span - 0.28 * span * (std::f32::consts::TAU * at.y / 0.18).sin();
    let stem = edge(s.abs() - 0.0025, foot, 0.09, 0.06);
    let e = to_grid(at.y + 0.5 * cut * outer as i32 as f32, cut).min(bw - fw - at.d).min((at.d - 0.5 * (bw - fw)).abs());
    Some((g, (1.0 - 0.85 * stem) * matt(e, foot), e))
}

/// The share of a fillet `fw` wide that its clear pearls take (each 0.33 of it in radius, one every 2.8 cm).
fn bead_share(fw: f32) -> f32 {
    (std::f32::consts::PI * (0.33 * fw) * (0.33 * fw) / (fw * 0.028)).min(1.0)
}

/// `x`'s nearest multiple of `p`'s distance below or above it (signed), so `x - to_grid_c` is that multiple.
fn to_grid_c(x: f32, p: f32) -> f32 {
    x - (x / p).round() * p
}

/// A medallion lancet: a border, then a column of medallions on a diaper ground.
fn medallion(c: &Colours, at: &InLight, foot: f32, seed: u32) -> Pane {
    let bw = (0.16 * at.w).clamp(0.06, 0.15);
    let field_lo = at.sill + bw;
    let field_hi = 0.0;
    let span = (field_hi - field_lo).max(0.3);
    let n = ((span + 0.2) / 1.35).floor().max(1.0);
    let pitch = span / n;
    let i = ((at.y - field_lo) / pitch - 0.5).round().clamp(0.0, n - 1.0);
    let (mx, my) = (at.x, at.y - (field_lo + pitch * (i + 0.5)));
    let rq = (0.5 * at.w - bw - 0.03).min(0.46 * pitch).max(0.05);
    let quatrefoil = (i as i32) % 2 == 1;
    let sd = if quatrefoil { foil(mx, my, 4, rq, 1.0).0 } else { (mx * mx + my * my).sqrt() - 0.94 * rq };
    let (col, paint, e, opaque_ring);
    if let Some((g, p, ee)) = border(c, at, bw, foot, seed) {
        (col, paint, e, opaque_ring) = (g, p, ee, 0.0);
    } else if sd < 0.5 * T_BAR {
        // the bent iron round the medallion, a coloured fillet inside it, then the rosette
        opaque_ring = edge(sd.abs() - 0.5 * T_BAR, foot, rq, 0.1);
        let r = (mx * mx + my * my).sqrt();
        let ang = mx.atan2(my);
        let fill_w = 0.035;
        let inner = 0.94 * rq - 0.5 * T_BAR - fill_w;
        let hm = hash3_u32(i as i32, 0, 20, seed);
        if sd > -(0.5 * T_BAR + fill_w) {
            let segs = (std::f32::consts::TAU * (0.94 * rq) / 0.07).round().max(6.0);
            let k = (ang / std::f32::consts::TAU * segs).floor();
            let h = hash3_u32(k as i32, i as i32, 21, seed);
            col = piece(c.ring, h, 0.07, mx, my, foot);
            let ea = to_grid(ang / std::f32::consts::TAU * segs, 1.0) * std::f32::consts::TAU * r / segs;
            e = ea.min((sd + 0.5 * T_BAR + fill_w).abs());
            paint = matt(e, foot);
        } else {
            let (cl, ce, cp) = rosette(c, mx, my, r, inner, hm, foot, seed);
            (col, e, paint) = (cl, ce, cp);
        }
    } else {
        let (g, ee) = diaper(at.x, at.y, 0.085, c.ground, c.ground2, c.node, foot, seed);
        col = g;
        e = ee.min(sd - 0.5 * T_BAR);
        paint = matt(ee, foot);
        opaque_ring = 0.0;
    }
    let iron = armature(at.y, at.sill, at.top, -sd, foot);
    let lead_cover = lead(e, foot, 0.08);
    let opaque = 1.0 - (1.0 - iron) * (1.0 - opaque_ring) * (1.0 - lead_cover);
    Pane::clear(col * (paint * (1.0 - opaque)), opaque)
}

/// A medallion's rosette inside radius `inner`: an eye, a ring of petals, the ground between them, and a band of
/// pieces outside. Its colour, the distance to its nearest lead and its paint.
fn rosette(c: &Colours, x: f32, y: f32, r: f32, inner: f32, hm: u32, foot: f32, seed: u32) -> (Vec3f, f32, f32) {
    let eye = 0.2 * inner;
    let petal_r = 0.62 * inner;
    let n = if hm & 1 == 0 { 6 } else { 8 };
    let ang = x.atan2(y);
    if r < eye {
        let col = piece(c.eye, hm ^ 1, 2.0 * eye, x, y, foot);
        return (col, eye - r, matt(eye - r, foot));
    }
    let (fs, lobe) = foil(x, y, n, petal_r, 1.0);
    if fs < 0.0 {
        let h = hash3_u32(lobe as i32, 1, 30, seed ^ hm);
        let col = piece(c.petals[(hm >> 1) as usize & 1], h, 0.1, x, y, foot);
        let e = (-fs).min(r - eye);
        return (col, e, matt(e, foot));
    }
    if r < petal_r {
        let h = hash3_u32(lobe as i32, 2, 30, seed ^ hm);
        let col = piece(c.ground, h, 0.06, x, y, foot);
        let e = fs.min(petal_r - r);
        return (col, e, matt(e, foot));
    }
    // the band: two rings of pieces, alternating, cut radially
    let ring = if r < 0.5 * (petal_r + inner) { 0 } else { 1 };
    let segs = (2 * n) as f32;
    let k = ((ang / std::f32::consts::TAU) * segs + 0.5 * ring as f32).floor();
    let h = hash3_u32(k as i32, ring, 31, seed ^ hm);
    let which = ((k as i32 + ring) & 1) as usize;
    let col = piece(c.band[which], h, 0.08, x, y, foot);
    let er = (r - petal_r).min((r - 0.5 * (petal_r + inner)).abs()).min(inner - r);
    let ea = to_grid(ang / std::f32::consts::TAU * segs + 0.5 * ring as f32, 1.0) * std::f32::consts::TAU * r / segs;
    let e = er.min(ea);
    (col, e, matt(e, foot))
}

/// Quarries: diamonds 13 cm across and 19 cm tall, a lead round each. The point's quarry (its hash), its place in
/// it and the distance to its lead.
fn quarry(x: f32, y: f32, seed: u32) -> (u32, f32, f32, f32) {
    let (qa, qb) = (0.13, 0.19);
    let (a, b) = (x / qa + y / qb, -x / qa + y / qb);
    let grad = (1.0 / (qa * qa) + 1.0 / (qb * qb)).sqrt();
    let e = (a - a.round()).abs().min((b - b.round()).abs()) / grad;
    let (ia, ib) = (a.floor(), b.floor());
    // the quarry's middle
    let (ca, cb) = (ia + 0.5, ib + 0.5);
    let (cx, cy) = (0.5 * qa * (ca - cb), 0.5 * qb * (ca + cb));
    (hash3_u32(ia as i32, ib as i32, 40, seed), x - cx, y - cy, e)
}

/// The share of a box footprint `foot` wide, its middle `r` from a disc's centre, that a disc of radius `radius`
/// covers: the band cover across the radius, scaled so that over the plane it adds up to the disc's area (taken across
/// the radius alone, a footprint wider than the disc gave it its area times foot / (2 radius)).
#[inline]
fn disc_cover(r: f32, radius: f32, foot: f32) -> f32 {
    let (f, rr) = (foot.max(1.0e-5), radius.max(1.0e-5));
    // the band cover's sum over the plane is pi (R^2 + f^2 / 12) up to f = 2R, pi (R f / 2 + 2 R^3 / (3 f)) past it
    let k = if f <= 2.0 * rr { rr * rr / (rr * rr + f * f / 12.0) } else { rr / (0.5 * f + 2.0 * rr * rr / (3.0 * f)) };
    cover(r, rr, f) * k
}

/// The share of the light a grisaille's matt passes that keeps its way: the fired grains scatter nearly all of it
/// (grisaille lets the day in and shows nothing through it).
const MATT_KEEPS: f32 = 0.1;

/// The share of the light a grisaille's old white glass passes that keeps its way through the weathering crust on it,
/// paint or none (the rest the crust scatters, leaving the inner face as an even glow, windows.rs `scattered`):
/// measured on a photograph of the thirteenth-century grisaille of Heiligenkreuz's cloister in sun (Wikimedia
/// Commons, Karl Gruber, CC BY 3.0; the run's refs/grisaille-sun): no piece shows anything of the outside, the
/// unpainted ones glow as evenly as the painted, and the sun's patch on the reveal beside the glass is 3.1 stops over
/// the same stone in its shade and under the glass's own unpainted pieces (ours, keeping it all on the scraped leaves:
/// the sill's patches 3.4 stops over the sill's shade on the whole and 4.8 at their brightest faces, a sky to be
/// seen through every leaf).
const CRUST_KEEPS: f32 = 0.5;

/// The quarries' lead spacing (across a lead, from one to the next).
const QUARRY_SPACING: f32 = 0.107;

/// What a grisaille window's seed deals, so no two grisaille windows are alike: its border's two colours, where its
/// coloured band lies (as a share of the light's height) and its colour, the strapwork circles' pitch and size, and
/// which colour the bosses start from.
#[derive(Clone, Copy, Debug)]
struct GrisailleSet {
    border: [Vec3f; 2],
    band_at: f32,
    band: Vec3f,
    pitch: f32,
    strap: f32,
    boss0: i32,
}

fn grisaille_set(win_seed: u32) -> GrisailleSet {
    let h = hash3_u32(win_seed as i32, 0, 55, 0x9a1f);
    let pairs = [[RUBY, COBALT], [RUBY, GOLD], [COBALT, RUBY], [RUBY, EMERALD], [COBALT, GOLD], [MURREY, GOLD]];
    GrisailleSet {
        border: pairs[(h % 6) as usize],
        band_at: 0.28 + 0.3 * h01(h, 1),
        band: [COBALT, RUBY, MURREY, EMERALD][(h01(h, 2) * 4.0) as usize % 4],
        pitch: 0.52 + 0.2 * h01(h, 3),
        strap: 0.17 + 0.05 * h01(h, 4),
        boss0: (h01(h, 5) * 3.0) as i32,
    }
}

/// A grisaille lancet: a narrow coloured border, pale quarries painted with a leaf trellis on a matt ground,
/// strapwork circles with coloured bosses up the middle, and one coloured band across, as its window's seed dealt
/// them (`set`); `seed` the light's own.
fn grisaille(at: &InLight, foot: f32, set: &GrisailleSet, seed: u32) -> Pane {
    let bw = 0.055;
    let span = (0.0 - at.sill).max(0.5);
    let band_lo = at.sill + set.band_at * span;
    let band_hi = band_lo + 0.36;
    // strapwork: a circle up the middle every pitch, a boss in each
    let pitch = set.pitch;
    let ci = ((at.y - at.sill) / pitch - 0.5).round();
    let (sx, sy) = (at.x, at.y - (at.sill + pitch * (ci + 0.5)));
    let sr = (sx * sx + sy * sy).sqrt();
    let strap_r = (0.5 * at.w - bw - 0.04).min(set.strap);
    let boss = 0.32 * strap_r;
    // what lies inside the border: the band across, or the ground with its strapwork; each as the light it lets
    // through, the part of it that keeps its way and the distance to the nearest lead
    let inside = || -> (Vec3f, Vec3f, f32) {
        if at.y > band_lo && at.y < band_hi {
            let fw = 0.02;
            let ey = (at.y - band_lo).min(band_hi - at.y);
            let (col, e, way);
            if ey < fw {
                let h = hash3_u32((at.x / 0.08).floor() as i32, (at.y > 0.5 * (band_lo + band_hi)) as i32, 51, seed);
                col = piece(WHITE, h, 0.08, at.x, at.y, foot);
                e = ey.min(fw - ey).min(to_grid(at.x, 0.08));
                // the fillets are the grisaille's old white glass under its crust, as the straps are
                way = CRUST_KEEPS;
            } else {
                let (g, ee) = diaper(at.x, at.y - band_lo, 0.07, set.band, set.band, GOLD, foot, seed ^ 52);
                col = g;
                e = ee.min(ey - fw);
                way = 1.0;
            }
            let t = col * matt(e, foot);
            return (t, t * way, e);
        }
        // the ground: painted quarries with their trellis, inside the straps as round them, as grisaille is laid
        // (inside they were left unpainted, so a sun pool through grisaille was a ring of clear glass's light); over
        // it the strapwork, each strap of unpainted white glass and each boss of pot metal taken as the share of the
        // footprint it covers, so a pool or a far read takes their mean and not, a texel at a time, one piece's light
        let (h, qx, qy, qe) = quarry(at.x, at.y, seed);
        let mut e = qe;
        let (mut ws, mut wb) = (0.0, 0.0);
        let (mut strap, mut bossed) = (Vec3f::default(), Vec3f::default());
        if at.y > at.sill + bw + 0.1 {
            let (ri, ro) = (strap_r - 0.015, strap_r + 0.015);
            ws = cover(sr - strap_r, 0.015, foot);
            wb = disc_cover(sr, boss, foot);
            if ws > 0.0 {
                let hs = hash3_u32(ci as i32, (sx.atan2(sy) * 2.0).floor() as i32, 54, seed);
                strap = piece(WHITE, hs, 0.1, sx, sy, foot) * (matt((sr - ri).min(ro - sr).max(0.0), foot) * 0.85);
            }
            if wb > 0.0 {
                let hb = hash3_u32(ci as i32, 0, 53, seed);
                let k = [RUBY, COBALT, GOLD][(ci as i32 + set.boss0).rem_euclid(3) as usize];
                bossed = piece(k, hb, 2.0 * boss, sx, sy, foot) * matt((boss - sr).max(0.0), foot);
            }
            // a strap and a boss are each their own piece: the quarries' leads stop at them
            let rims = (sr - ri).abs().min((sr - ro).abs()).min((sr - boss).abs());
            e = if (sr - strap_r).abs() < 0.015 || sr < boss { rims } else { e.min(rims) };
        }
        let clear = strap * ws + bossed * wb;
        // the white straps are the grisaille's old glass under its crust; the bosses pot metal
        let clear_way = strap * (ws * CRUST_KEEPS) + bossed * wb;
        // the ground under what the strapwork leaves of the footprint (none of it inside a strap or a boss)
        let wg = 1.0 - ws - wb;
        if wg <= 0.0 {
            return (clear, clear_way, e);
        }
        let (gp, gk) = trellis(qx, qy, h, foot);
        let ground = piece(WHITE, h, 0.12, at.x, at.y, foot) * (gp * wg);
        (ground + clear, ground * gk + clear_way, e)
    };
    // the border up the jambs, two colours cut across every 6 cm, taken as the share of the footprint it covers (one
    // piece's colour a texel was a crisp coloured fringe round every pool the window threw)
    let wbd = cover(at.d - 0.5 * bw, 0.5 * bw, foot);
    let (mut t, mut way, mut e) = (Vec3f::default(), Vec3f::default(), f32::MAX);
    if wbd < 1.0 {
        (t, way, e) = inside();
        t = t * (1.0 - wbd);
        way = way * (1.0 - wbd);
    }
    if wbd > 0.0 {
        let cut = 0.06;
        let i = (at.y / cut).floor();
        let h = hash3_u32(i as i32, 0, 50, seed);
        // the two colours alternate, mixing to their mean once the footprint passes a pair of pieces
        let k = lod(2.0 * cut, foot);
        let mean = (set.border[0] + set.border[1]) * 0.5;
        let col = piece(mean + (set.border[(i as i32 & 1) as usize] - mean) * k, h, cut, at.x, at.y, foot);
        let eb = to_grid(at.y, cut).min((bw - at.d).max(0.0));
        let b = col * (matt(eb, foot) * wbd);
        t = t + b;
        way = way + b;
        if at.d < bw {
            e = eb;
        }
    }
    e = e.min((at.d - bw).abs());
    let (sum, kept) = (t.x + t.y + t.z, way.x + way.y + way.z);
    let keeps = if sum > 1.0e-9 { (kept / sum).clamp(0.0, 1.0) } else { 1.0 };
    let iron = armature(at.y, at.sill, at.top, 0.0, foot);
    let lead_cover = lead(e, foot, QUARRY_SPACING);
    let opaque = 1.0 - (1.0 - iron) * (1.0 - lead_cover);
    Pane { t: t * (1.0 - opaque), opaque, keeps }
}

/// A grisaille quarry's paint at (`x`, `y`) from its middle: a matt ground laid over the whole quarry, heavier on
/// some quarries than others, with a stem up the middle and two leaves scraped out of it clear, each outlined by a
/// trace line, as grisaille is painted (the matt, a thin wash stippled with the brush, passes 0.4 to 0.55 of the
/// light, the leaves all of it, so the window reads as a silvery lace and not as a blank pale sheet, and the quarry
/// passes about 0.6 of what its glass does). Its factor on the light, and the share of what it passes that keeps its
/// way (`Pane::keeps`): all of it through the scraped leaves, under the matt only `MATT_KEEPS` of it.
fn trellis(x: f32, y: f32, h: u32, foot: f32) -> (f32, f32) {
    let ground = 0.40 + 0.15 * h01(h, 9);
    let far = (ground + (1.0 - ground) * 0.27) * (1.0 - 0.85 * 0.13);
    let far_way = (ground * MATT_KEEPS + (1.0 - ground * MATT_KEEPS) * 0.27) * (1.0 - 0.85 * 0.13);
    let k = lod(0.03, foot);
    if k <= 0.0 {
        // past the leaves' size only their mean is seen (a sun pool's read, a far one's)
        return (far, CRUST_KEEPS * far_way / far.max(1.0e-6));
    }
    let flip = if h & 1 == 0 { 1.0 } else { -1.0 };
    let stem = (x - flip * 0.008 * (std::f32::consts::TAU * y / 0.09).sin()).abs() - 0.0018;
    // a leaf: an ellipse off the stem on alternate sides
    let leaf = |lx: f32, ly: f32| {
        let (u, v) = ((x - lx) / 0.024, (y - ly) / 0.014);
        ((u * u + v * v).sqrt() - 1.0) * 0.014
    };
    let l = leaf(0.024 * flip, 0.03).min(leaf(-0.024 * flip, -0.028));
    let clear = edge(l, foot, 0.06, 0.27);
    let trace = edge(stem.min(l.abs() - 0.001), foot, 0.03, 0.13);
    let near = (ground + (1.0 - ground) * clear) * (1.0 - 0.85 * trace);
    let near_way = (ground * MATT_KEEPS + (1.0 - ground * MATT_KEEPS) * clear) * (1.0 - 0.85 * trace);
    let t = k * near + (1.0 - k) * far;
    (t, CRUST_KEEPS * (k * near_way + (1.0 - k) * far_way) / t.max(1.0e-6))
}

/// Clear quarries inside a coloured border (`border`, strips cut across in the palette's colours and a pearled white
/// fillet), as a later glazier reglazed a window plainly and kept its border.
fn plain(c: &Colours, at: &InLight, foot: f32, seed: u32) -> Pane {
    let bw = (0.14 * at.w).clamp(0.06, 0.11);
    let Some((col, paint, e)) = border(c, at, bw, foot, seed) else {
        return quarries(&InLight { d: at.d - bw, ..*at }, foot, seed);
    };
    let iron = armature(at.y, at.sill, at.top, 0.0, foot);
    let lead_cover = lead(e, foot, 0.045);
    let opaque = 1.0 - (1.0 - iron) * (1.0 - lead_cover);
    Pane::clear(col * (paint * (1.0 - opaque)), opaque)
}

/// Plain clear quarries: each pane a slightly different green or straw, wavy.
fn quarries(at: &InLight, foot: f32, seed: u32) -> Pane {
    let bw = 0.03;
    let (h, _, _, qe) = quarry(at.x, at.y, seed);
    let tint = vec3f(1.0 - 0.06 * h01(h, 7), 1.0, 1.0 - 0.10 * h01(h, 8));
    let col = piece(vec3f(CLEAR.x * tint.x, CLEAR.y * tint.y, CLEAR.z * tint.z), h, 0.12, at.x, at.y, foot);
    let e = if at.d < bw { (bw - at.d).min(to_grid(at.y, 0.25)) } else { qe.min(at.d - bw) };
    let iron = armature(at.y, at.sill, at.top, 0.0, foot);
    let lead_cover = lead(e, foot, QUARRY_SPACING);
    let opaque = 1.0 - (1.0 - iron) * (1.0 - lead_cover);
    Pane::clear(col * (1.0 - opaque), opaque)
}

/// A round light of glass radius `r` (a tracery circle, a foil, a rose's eye or ring) at (`x`, `y`) from its middle:
/// a ruby fillet round its edge, a rosette in the middle of a large one, a diaper ground of the colour `alt` picks
/// (neighbouring circles alternate). Grisaille keeps its painted quarries round a coloured boss, clear glass its
/// quarries.
fn round(c: &Colours, palette: Palette, x: f32, y: f32, d: f32, r: f32, alt: u32, foot: f32, seed: u32) -> Pane {
    let len = (x * x + y * y).sqrt();
    // a boss is one piece of glass, so no wider than a piece
    let boss = (0.3 * r).min(0.07);
    let inner = if r > 0.15 { 0.45 * r } else { 0.0 };
    let mut keeps = 1.0;
    let (col, e, paint) = match palette {
        Palette::Clear | Palette::Plain => {
            let (h, _, _, qe) = quarry(x, y, seed);
            (piece(CLEAR, h, 0.12, x, y, foot), qe.min(d), 1.0)
        }
        Palette::Grisaille | Palette::Mixed if len >= boss => {
            let (h, qx, qy, qe) = quarry(x, y, seed);
            let paint;
            (paint, keeps) = trellis(qx, qy, h, foot);
            (piece(WHITE, h, 0.12, x, y, foot), qe.min(d).min(len - boss), paint)
        }
        Palette::Grisaille | Palette::Mixed => {
            let k = if alt & 1 == 0 { RUBY } else { COBALT };
            (piece(k, hash3_u32(alt as i32, 1, 60, seed), 2.0 * boss, x, y, foot), boss - len, 1.0)
        }
        _ => {
            let fw = (0.08 * r).clamp(0.012, 0.025);
            if d < fw {
                let ang = x.atan2(y);
                let segs = (std::f32::consts::TAU * r / 0.08).round().max(4.0);
                let k = (ang / std::f32::consts::TAU * segs).floor();
                let col = piece(c.ring, hash3_u32(k as i32, 0, 61, seed), 0.08, x, y, foot);
                let e = (fw - d).min(to_grid(ang / std::f32::consts::TAU * segs, 1.0) * std::f32::consts::TAU * len / segs);
                (col, e, matt(e, foot))
            } else if len < inner {
                let hm = hash3_u32(alt as i32, 2, 62, seed);
                rosette(c, x, y, len, inner, hm, foot, seed)
            } else {
                let (g, ee) = diaper(x, y, 0.06, c.lobes[(alt & 1) as usize], c.lobes[(alt & 1) as usize], c.node, foot, seed);
                let e = ee.min(d - fw).min(len - inner);
                (g, e, matt(ee, foot))
            }
        }
    };
    let lead_cover = lead(e, foot, 0.07);
    Pane { t: col * (paint * (1.0 - lead_cover)), opaque: lead_cover, keeps }
}

/// A rose's spoke light, `w` wide at its springing and `length` long from the eye: a ruby fillet along its edge, the
/// ground's colour on a diaper and a roundel two fifths of the way out, gold and white in turn.
fn spoke(c: &Colours, palette: Palette, part: &Part, d: f32, w: f32, length: f32, foot: f32, seed: u32) -> Pane {
    if matches!(palette, Palette::Grisaille | Palette::Clear | Palette::Plain | Palette::Mixed) {
        return round(c, palette, part.lx, part.ly, d, 10.0, part.copy, foot, seed);
    }
    let (x, y) = (part.lx, part.ly);
    let fw = 0.02;
    let rr = 0.2 * w;
    let my = y - 0.45 * length;
    let rm = (x * x + my * my).sqrt();
    let (col, e) = if d < fw {
        let h = hash3_u32((y / 0.08).floor() as i32, 0, 70, seed);
        (piece(c.ring, h, 0.08, x, y, foot), (fw - d).min(to_grid(y, 0.08)))
    } else if rm < rr {
        // a roundel is a small rosette of pieces, never one big piece
        let (col, e, paint) = rosette(c, x, my, rm, rr, hash3_u32(part.copy as i32, 0, 71, seed), foot, seed);
        return {
            let lead_cover = lead(e.min(rr - rm), foot, 0.07);
            Pane::clear(col * (paint * (1.0 - lead_cover)), lead_cover)
        };
    } else {
        let (g, ee) = diaper(x, y, 0.06, c.ground, c.ground2, c.node, foot, seed);
        (g, ee.min(d - fw).min(rm - rr))
    };
    let lead_cover = lead(e, foot, 0.07);
    Pane::clear(col * (matt(e, foot) * (1.0 - lead_cover)), lead_cover)
}
