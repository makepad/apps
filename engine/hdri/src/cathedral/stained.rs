//! The stained-glass glazier's kit, in a window's own frame (metres): the glass colours, and how a point of a piece
//! is glazed, painted and aged once a design (designs.rs) has said which piece it lies in, of what glass, how far
//! from its lead and what trace paint lies over it.
//!
//! - A piece is a sheet of art glass as in his pictures (`glass_texture`): its own thickness (each channel its colour
//!   to that power), its sheet paler near the design's light, a ramp across the piece (thin, light and leaning to its
//!   neighbour hue at one side, thick and deep at the other), clouds sharpened into blotches, broad wisps on the
//!   streaky sheets, a grain of thinner and thicker specks, a crackle of paler veins, seeds (bubbles), ruby's thin
//!   flashed layer streakier, each pale sheet its own tint; nothing in it runs one way.
//! - It is unpainted (`glaze`): an even film of grime and corrosion, each piece its own weight; the design's trace lines
//!   (the tree's painted limbs) over it. Then aged: grime in large soft clouds, clustered corrosion pits, corroded
//!   potash glass dimmed in its own colour by its crust. A few pieces were replaced in a wrong colour, a few cracked and
//!   mended with a strap lead (`mend`), a few cut from a neighbouring sheet (`swapped`).
//! - Every line is the share of the footprint it covers (`cover`), every fine noise fades to its mean once the
//!   footprint no longer resolves it (`fade`), so the point function filters itself down to the pieces' scale; the
//!   picture past that is the design's mip (designs.rs).
//!
//! The generator (`Rng`) is SplitMix64 and the hash (`hash3`) a 32-bit integer mix.
//!
//! Cost: glazing and ageing a point are about twenty value-noise reads, skipped where the footprint has faded them.

use std::f32::consts::PI;

/// SplitMix64: the designs' dealer. Uniforms take the top 53 bits.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn random(&mut self) -> f32 {
        ((self.next() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)) as f32
    }

    pub fn uniform(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.random()
    }

    /// An integer in 0..n.
    pub fn below(&mut self, n: usize) -> usize {
        ((self.random() * n as f32) as usize).min(n.max(1) - 1)
    }

    pub fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len())]
    }
}

/// A hash of three integers to [0, 1).
#[inline]
pub fn hash3(a: i64, b: i64, c: i64) -> f32 {
    let mut x = (a as u32).wrapping_mul(73_856_093) ^ (b as u32).wrapping_mul(19_349_663) ^ (c as u32).wrapping_mul(83_492_791);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x as f64 / 4_294_967_296.0) as f32
}

/// Value noise on the unit lattice, smoothstepped.
#[inline]
pub fn vnoise(x: f32, y: f32, seed: i64) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (i, j) = (ix as i64, iy as i64);
    let a = hash3(i, j, seed);
    let b = hash3(i + 1, j, seed);
    let c = hash3(i, j + 1, seed);
    let d = hash3(i + 1, j + 1, seed);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

/// How much of a noise of `freq` cycles a metre a footprint `fw` still resolves.
#[inline]
pub fn fade(fw: f32, freq: f32) -> f32 {
    (1.0 - fw * freq * 1.2).clamp(0.0, 1.0)
}

/// Value noise at `freq` cycles a metre, faded to its mean as the footprint stops resolving it.
#[inline]
pub fn fnoise(x: f32, y: f32, freq: f32, seed: i64, fw: f32) -> f32 {
    let k = fade(fw, freq);
    if k <= 0.0 {
        return 0.5;
    }
    0.5 + (vnoise(x * freq, y * freq, seed) - 0.5) * k
}

/// Noise stretched `fa` cycles a metre along `a`, `fb` across, faded by the finer.
#[inline]
pub fn anoise(a: f32, b: f32, fa: f32, fb: f32, seed: i64, fw: f32) -> f32 {
    let k = fade(fw, fa.max(fb));
    if k <= 0.0 {
        return 0.5;
    }
    0.5 + (vnoise(a * fa, b * fb, seed) - 0.5) * k
}

/// `octaves` of `fnoise` from `freq` up, each seeded apart.
pub fn fbm(x: f32, y: f32, freq: f32, seed: i64, fw: f32, octaves: u32) -> f32 {
    let (mut s, mut amp, mut tot) = (0.0, 0.5, 0.0);
    for o in 0..octaves {
        s += amp * fnoise(x, y, freq * (1 << o) as f32, seed + 17 * o as i64, fw);
        tot += amp;
        amp *= 0.5;
    }
    s / tot
}

#[inline]
pub fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of a box footprint `fw` wide, its middle `d` from a line's axis, that a band `hw` either side of the
/// axis covers.
#[inline]
pub fn cover(d: f32, hw: f32, fw: f32) -> f32 {
    let fw = fw.max(1.0e-5);
    let lo = (d - 0.5 * fw).max(-hw);
    let hi = (d + 0.5 * fw).min(hw);
    ((hi - lo) / fw).clamp(0.0, 1.0)
}

/// The share of a footprint inside a region whose signed distance there is `d`.
#[inline]
pub fn edge_in(d: f32, fw: f32) -> f32 {
    (0.5 - d / fw.max(1.0e-5)).clamp(0.0, 1.0)
}

/// Irregular cells on the unit lattice of (`u`, `v`), each site jittered by `jit`, the lattice `m` metres a unit
/// along each; `period` > 0 wraps `v` (the cells' hashes repeat every `period` rows). The point's cell, the distance
/// in from its edge (m) and the offset from the point to its site (lattice units).
pub fn cells(u: f32, v: f32, jit: f32, seed: i64, period: i64, m: [f32; 2]) -> (i64, i64, f32, [f32; 2]) {
    let (iu, iv) = (u.floor(), v.floor());
    let (fu, fv) = (u - iu, v - iv);
    let (iu, iv) = (iu as i64, iv as i64);
    let wrap = |j: i64| if period > 0 { j.rem_euclid(period) } else { j };
    let site = |cu: i64, cv: i64| (jit * (hash3(cu, wrap(cv), seed) - 0.5), jit * (hash3(cu, wrap(cv), seed + 101) - 0.5));
    let (mut best, mut br, mut bc) = (1.0e9f32, [0.0f32; 2], (iu, iv));
    let mut near = [[0.0f32; 2]; 9];
    for (k, (dj, di)) in (-1..=1).flat_map(|j| (-1..=1).map(move |i| (j, i))).enumerate() {
        let (cu, cv) = (iu + di, iv + dj);
        let (ju, jv) = site(cu, cv);
        let r = [di as f32 + 0.5 + ju - fu, dj as f32 + 0.5 + jv - fv];
        near[k] = r;
        let d = (r[0] * m[0]).powi(2) + (r[1] * m[1]).powi(2);
        if d < best {
            (best, br, bc) = (d, r, (cu, cv));
        }
    }
    // the edge: the nearest bisector between the site and the others round it (the 3 x 3 suffices for jit < 1)
    let mut md = 1.0e9f32;
    for r in near {
        let (dx, dy) = ((r[0] - br[0]) * m[0], (r[1] - br[1]) * m[1]);
        let l2 = dx * dx + dy * dy;
        if l2 > 1.0e-12 {
            md = md.min((0.5 * (br[0] + r[0]) * m[0] * dx + 0.5 * (br[1] + r[1]) * m[1] * dy) / l2.sqrt());
        }
    }
    (bc.0, wrap(bc.1), md, br)
}

/// The glass colours. `PAL` gives each its transmittance at its sheet's own thickness.
pub type Key = u8;
pub const RUBY: Key = 0;
pub const RUBYP: Key = 1;
pub const RUBYD: Key = 2;
pub const BLUE: Key = 3;
pub const BLUEL: Key = 4;
pub const BLUED: Key = 5;
pub const GREEN: Key = 6;
pub const OLIVE: Key = 7;
pub const GREEND: Key = 8;
pub const GOLD: Key = 9;
pub const AMBER: Key = 10;
pub const YELLOW: Key = 11;
pub const MURREY: Key = 12;
pub const VIOLET: Key = 13;
pub const WHITE: Key = 14;
pub const WHITEG: Key = 15;
pub const FLESH: Key = 16;
pub const PINK: Key = 17;
pub const STAIN: Key = 18;
pub const BROWN: Key = 19;
pub const TEAL: Key = 20;
pub const AQUA: Key = 21;
pub const LEAF: Key = 22;
pub const FOREST: Key = 23;
pub const STRAW: Key = 24;
pub const FOGTEAL: Key = 25;
pub const FOGGREY: Key = 26;
pub const TEALD: Key = 27;
const KEYS: usize = 28;

/// Pot metal of medieval glass, thin flashed ruby, warm old whites (a warm green-grey), silver stain, and the
/// copper greens and turquoises of later glass. The deep pot metals let through a few percent of the light (ruby
/// and cobalt about 3.5 %, their paler sheets twice that, the darker half), nearly all of it in their own colour:
/// copper ruby passes the red end and leans orange, cobalt the blue with a little green; half a percent to a few
/// percent of the other channels is what keeps them deep where the pale pieces burn out (each sheet takes its colour
/// to the power of its thickness, 0.6 to 1.6: `glass_texture`). The pale glass, the yellows and the flesh
/// pass most of the light and carry the highlights; after seven centuries their inner faces are dulled by corrosion
/// and grime, so the whites pass about half the light (clean, 0.7 to 0.8); the white leans a faint pink where its
/// maker cleared it with manganese, which the sun has turned. Silver stain, the flesh and the pinks are that white glass
/// stained, washed or cleared, so aged as it is, no channel of theirs passes more than the old white's (they kept
/// their clean values, 0.64 to 0.72 in the red, and with the yellow pot metal they were the glass's brightest tenth: in
/// the building the glass sat 0.8 of a stop over her render's against the stone, stage 10 H3).
pub const PAL: [[f32; 3]; KEYS] = [
    [0.16, 0.0050, 0.0035],
    [0.28, 0.016, 0.010],
    [0.10, 0.0022, 0.0016],
    [0.012, 0.025, 0.18],
    [0.06, 0.12, 0.34],
    [0.006, 0.012, 0.11],
    [0.035, 0.13, 0.025],
    [0.17, 0.19, 0.035],
    [0.012, 0.065, 0.018],
    [0.62, 0.38, 0.045],
    [0.52, 0.18, 0.015],
    [0.52, 0.44, 0.17],
    [0.13, 0.014, 0.065],
    [0.075, 0.022, 0.15],
    [0.55, 0.52, 0.46],
    [0.44, 0.48, 0.38],
    [0.50, 0.39, 0.31],
    [0.52, 0.36, 0.34],
    [0.50, 0.37, 0.10],
    [0.20, 0.070, 0.012],
    [0.02, 0.15, 0.17],
    [0.30, 0.50, 0.48],
    [0.10, 0.28, 0.035],
    // the quarries' pale forest glass: potash glass greened by its sand's iron, seedy, both its faces weathered to a
    // dull crust after centuries, so pale in hue but no brighter than the amber among them (his 14: the pale panes and
    // the ambers burn alike), about two fifths of what an old white passes (a green-grey, a grey-gold straw, a pale
    // teal, a grey), their chroma as his pale panes' (stage 11: his pale panes' saturation on screen 0.5 to 0.66, ours
    // was 0.38 to 0.57)
    [0.16, 0.215, 0.10],
    [0.24, 0.205, 0.095],
    [0.115, 0.20, 0.19],
    [0.195, 0.2, 0.15],
    // the deep copper teal of his flowing lines' ground (his 15: the teals 3.3 stops under the golds, the blues 4.3;
    // the turquoise above sits 1.6 under, and from the floor at her rule its ground read a pale cyan): the turquoise's
    // colour at about one and a half times its thickness
    [0.004, 0.05, 0.065],
];

/// The neighbouring sheets a mass's few odd pieces were cut from (-1: none).
const SWAP: [[i8; 3]; KEYS] = {
    let mut s = [[-1i8; 3]; KEYS];
    s[RUBY as usize] = [RUBYD as i8, RUBYP as i8, MURREY as i8];
    s[BLUE as usize] = [BLUED as i8, BLUEL as i8, VIOLET as i8];
    s[GREEN as usize] = [OLIVE as i8, GREEND as i8, LEAF as i8];
    s[WHITE as usize] = [WHITEG as i8, STAIN as i8, WHITEG as i8];
    s[GOLD as usize] = [AMBER as i8, YELLOW as i8, AMBER as i8];
    s[STAIN as usize] = [YELLOW as i8, GOLD as i8, YELLOW as i8];
    s[MURREY as usize] = [VIOLET as i8, RUBYD as i8, VIOLET as i8];
    s[VIOLET as usize] = [MURREY as i8; 3];
    s[OLIVE as usize] = [GREEN as i8; 3];
    s[FLESH as usize] = [PINK as i8; 3];
    s[PINK as usize] = [FLESH as i8; 3];
    s[BROWN as usize] = [AMBER as i8; 3];
    s[TEAL as usize] = [AQUA as i8, BLUEL as i8, GREEN as i8];
    s[AQUA as usize] = [TEAL as i8, WHITEG as i8, BLUEL as i8];
    s[LEAF as usize] = [GREEN as i8, OLIVE as i8, YELLOW as i8];
    s
};

/// The glass streaked through each colour's sheets: its neighbour in hue, as a sheet of streaky glass carries a second
/// colour swirled through the first (a ruby streaked with orange, a cobalt with teal, a gold with amber); the pale glass
/// streaked with pale glass, so a design's light stays pale.
const PARTNER: [Key; KEYS] = {
    let mut p = [WHITE; KEYS];
    p[RUBY as usize] = AMBER;
    p[RUBYP as usize] = GOLD;
    p[RUBYD as usize] = MURREY;
    p[BLUE as usize] = TEAL;
    p[BLUEL as usize] = AQUA;
    p[BLUED as usize] = VIOLET;
    p[GREEN as usize] = LEAF;
    p[OLIVE as usize] = GOLD;
    p[GREEND as usize] = TEAL;
    p[GOLD as usize] = AMBER;
    p[AMBER as usize] = RUBYP;
    p[YELLOW as usize] = STAIN;
    p[MURREY as usize] = VIOLET;
    p[VIOLET as usize] = BLUE;
    p[WHITE as usize] = YELLOW;
    p[WHITEG as usize] = AQUA;
    p[FLESH as usize] = PINK;
    p[PINK as usize] = FLESH;
    p[STAIN as usize] = GOLD;
    p[BROWN as usize] = RUBYD;
    p[TEAL as usize] = GREEN;
    p[AQUA as usize] = WHITEG;
    p[LEAF as usize] = YELLOW;
    p[FOREST as usize] = STRAW;
    p[STRAW as usize] = FOREST;
    p[FOGTEAL as usize] = FOREST;
    p[FOGGREY as usize] = FOGTEAL;
    p[TEALD as usize] = BLUE;
    p
};

/// What later glaziers put back in a wrong colour.
const WRONG: [Key; 7] = [WHITEG, BLUEL, OLIVE, AMBER, PINK, STAIN, WHITE];

fn streaky(k: Key) -> f32 {
    match k {
        RUBY | RUBYP | RUBYD => 0.45,
        BLUE => 0.2,
        MURREY => 0.3,
        WHITE | WHITEG => 0.28,
        FLESH => 0.18,
        STAIN => 0.25,
        GREEN | LEAF | TEAL | TEALD => 0.22,
        FOREST | STRAW | FOGTEAL | FOGGREY => 0.25,
        PINK => 0.2,
        _ => 0.14,
    }
}

fn is_ruby(k: Key) -> bool {
    matches!(k, RUBY | RUBYP | RUBYD)
}

pub fn is_pale(k: Key) -> bool {
    matches!(k, WHITE | WHITEG | YELLOW | STAIN | FLESH | PINK | AQUA | FOREST | STRAW | FOGTEAL | FOGGREY)
}

fn is_potash(k: Key) -> f32 {
    matches!(k, BLUE | BLUED | MURREY | VIOLET | FOREST | STRAW | FOGTEAL | FOGGREY) as i32 as f32
}

/// What fired iron-oxide paint lets through of a channel (a warm brown).
const PAINT_RES: [f32; 3] = [0.06, 0.042, 0.024];

/// The sheet's clouds, its ramp across a piece, its grain (specks of thinner and thicker glass) and its crackle (paler
/// veins), each as a share of its light either way, and the share of a sheet the veins' profile covers on the whole
/// (value noise's ridge between 0.9 and 0.98: 0.097).
const CLOUD: f32 = 0.15;
const RAMP: f32 = 0.3;
const GRAIN: f32 = 0.65;
const CRACKLE: f32 = 0.25;
const VEINS: f32 = 0.097;
/// The grain's thick specks against its thin: the thin ones small and crisp (the noise past 0.6 to 0.7, 18 % of the
/// sheet), the thick broad and soft (under 0.48 to 0.3, 26 %), weighed so the grain's mean is nought.
const SPECKS: f32 = 0.70;

/// The weathering film over a designed window's pieces: a piece of his pictures is unpainted art glass, its light and
/// dark the glass's own, so where a figure window's painter laid a matt heavier into the leads and scrubbed the light
/// out of the middle (a dark rim round a glowing heart, which no piece of his has), the designed glass has an even
/// film of grime and corrosion, each piece its own weight, each pattern's set so it takes as much of the light on the
/// whole as the matt did (designs.rs `DesignGlass::new`).
const FILM: f32 = 0.8;

/// A came's half width (m): 8 to 11 mm across, uneven (`glaze`); a design may lay broader leads (designs.rs).
pub const CAME: f32 = 0.0047;

/// The glass at a point whose piece is known (its colour `key`, its piece `pid`): a sheet of art glass, each piece its
/// own thickness, a ramp across it, clouds, broad wisps on a streaky sheet, ruby's flash streakier, a second glass
/// coming in on its thin side, a grain of specks, a crackle of veins, seeds.
fn glass_texture(key: Key, pid: i64, light: f32, x: f32, y: f32, fw: f32, seed: i64) -> [f32; 3] {
    let base = PAL[key as usize];
    let (h1, h2) = (hash3(pid, seed, 21), hash3(pid, seed, 22));
    let ang = h2 * PI;
    let (ca, sa) = (ang.cos(), ang.sin());
    let (u, v) = (x * ca + y * sa, -x * sa + y * ca);
    let sk = streaky(key);
    // the piece's own place in its sheet, so no two pieces share their clouds, grain and veins; the clouds' place bent
    // by a slow warp, so they are rounded blotches and wisps, never a lattice
    let (px, py) = (x + 37.0 * h1, y + 53.0 * h2);
    let (qx, qy) = (px + 0.05 * (fnoise(px, py, 6.0, seed + 71, fw) - 0.5), py + 0.05 * (fnoise(px + 5.2, py, 6.0, seed + 72, fw) - 0.5));
    // the sheet's clouds: dense and thin patches a few to a hand across (11 and 26 cycles a metre), warped into
    // rounded blotches and sharpened; nothing in them runs one way
    let cloud = 0.62 * fnoise(qx, qy, 11.0, seed + 73, fw) + 0.38 * fnoise(qx, qy, 26.0, seed + 74, fw);
    let blotch = sstep(0.38, 0.62, cloud);
    // a slow ramp across the piece along its own way: one side thin and light, the other thick and deep
    let wedge = vnoise(u * 3.2 + 50.0 * hash3(pid, seed, 23), 0.37 + 9.0 * h1, seed + 33);
    let wedge = 0.5 + (wedge - 0.5) * fade(fw, 3.2);
    let streak = anoise(u, v, 7.0, 16.0, seed + 31, fw);
    // the sheet's thickness, against the colour's own: a blown sheet runs about 2 to 6 mm, so a pot metal's depth
    // goes from about 0.6 to 1.6 times its colour's (a deep metal stays deep: a thinned cobalt is a strong blue, never
    // a periwinkle); its sheets toward the design's light (`light`) a little thinner. Within a piece as much: a
    // cylinder sheet thins toward its ends, so a piece is wedged across (a slow ramp along its own direction), and the
    // glass is thicker in its clouds. Each channel goes as the colour to the power of the thickness, so a deep
    // piece runs from a glow of its hue where it is thin to near black where thick. A window is paled toward its light
    // by the glass cut there (`paler`), not by thinning its deep metals. These fields stay under 8 cycles a metre, so the
    // window's mip (four 2 cm reads a 4 cm cell) resolves them and its far read keeps the near's mean. Ruby's colour
    // lies in a thin flashed layer whose own thickness streaks, so its exponent takes the flash as well (a thin flash
    // passes more of every channel, most of all the green and blue). A deep sheet's clouds and ramp swing about half as
    // far as a pale one's (`swing`): his deep pieces measure 1.0 stop from their darkest quarter to their lightest after
    // the blur, his pale ones 1.3, where at one swing ours were 1.7 and 1.2
    let swing = if is_pale(key) { 1.0 } else { 0.55 };
    let mut k = (1.15 - 0.3 * light.clamp(0.0, 1.0)) * (0.85 + 0.3 * h1) * (1.0 + 0.4 * swing * (wedge - 0.5)) * (1.0 + 0.28 * swing * (blotch - 0.5)) * (1.0 + 0.5 * sk * (streak - 0.5));
    if is_ruby(key) {
        // a flashed layer runs from a thin skin to a deep one from sheet to sheet: ruby's pieces span from a light
        // orange red to near black
        k *= (0.7 + 0.8 * hash3(pid, seed, 25)) * (0.92 + 0.16 * fnoise(qx, qy, 14.0, seed + 37, fw));
    }
    let mut t = [base[0].clamp(1.0e-4, 1.0).powf(k), base[1].clamp(1.0e-4, 1.0).powf(k), base[2].clamp(1.0e-4, 1.0).powf(k)];
    // streaky glass: most sheets carry their neighbour in hue (`PARTNER`) swirled through them in broad streaks along
    // the sheet's own way, a piece's worth across, so a piece goes from one glass into the next as his pieces do (a
    // ruby into orange, a cobalt into teal) and no piece is a flat fill. A sixth carry none, the rest up to two thirds
    // of the second glass; mixed linearly, so a far read of the faded streaks keeps the near's mean
    // (the second glass comes in on the thin side of the piece's ramp and in its thin clouds, so a piece's colour
    // shifts across it as his do, light and toward its neighbour hue at one side, deep at the other; a deep sheet's
    // neighbour is a stop or two lighter or darker, a ruby's amber, so it comes in less: his deep pieces drift 5 degrees
    // in hue from their darkest quarter to their lightest, his pale ones 13)
    let mix = if is_pale(key) { 0.8 } else { 0.5 } * (hash3(pid, seed, 39) - 0.17).max(0.0) * sstep(0.2, 0.8, 0.6 * (1.0 - wedge) + 0.4 * (1.0 - blotch));
    if mix > 0.0 {
        let b2 = PAL[PARTNER[key as usize] as usize];
        for (c, b) in t.iter_mut().zip(b2) {
            *c += (b.clamp(1.0e-4, 1.0).powf(k) - *c) * mix;
        }
    }
    // a pale sheet barely darkens with its thickness (its colour's power stays near 1), so what tells its pieces apart
    // is their tint: each white a little green, blue, straw or pink as its batch came out, and its own clarity
    let pale = is_pale(key) as i32 as f32;
    let tint = [0.08 + 0.16 * pale, 0.08 + 0.08 * pale, 0.08 + 0.24 * pale];
    let clarity = 1.0 - pale * 0.35 * hash3(pid, seed, 26);
    for ((c, s), w) in t.iter_mut().zip([3, 4, 5]).zip(tint) {
        *c *= (1.0 + w * (hash3(pid, seed, s) - 0.5)) * clarity;
    }
    // the sheet as his pieces are, measured beside his 14 and 15 at one light width (stage 11, meas.py, footprint
    // 4 mm; his: a piece's darkest quarter 1.3 to 1.4 stops under its lightest, 0.9 to 0.95 after an 8 mm blur, a fine
    // grain of 0.31 to 0.34 (log2 of a pixel over its blur), nothing running one way; ours had a painted rim, a fine
    // streak at 140 cycles a metre one way (0.6 to 0.8 one way) and, under them, flat glass: 0.6 stops, 0.12 of grain):
    // its density in clouds (`CLOUD`) and along its ramp (`RAMP`), and over them a grain of specks of thinner and
    // thicker glass about a centimetre across (`GRAIN`: frost and seed, granular through and through) and a crackle of
    // fine paler veins (`CRACKLE`). Each a factor of mean one: the clouds and the specks are as many thin as thick
    // (symmetric about the middle of their noise, and faded toward it, or the specks by their own fade, over the
    // footprint), the veins give back their mean share (`VEINS`) as they fade, so a far read keeps the near's mean; on
    // a sheet near the glass's ceiling (0.95, a pale sheet at the heart) they swing only as far as its headroom, so none
    // is cut off there
    let gk = fade(fw, 90.0);
    // (the seedy, weathered forest glass of the quarries the more granular: his 14's grain 0.39, his 15's 0.32)
    let gm = if matches!(key, FOREST | STRAW | FOGTEAL | FOGGREY) { 1.5 } else { 1.0 };
    let grain = if gk > 0.0 {
        let n = 0.6 * vnoise(px * 70.0, py * 70.0, seed + 39) + 0.4 * vnoise(px * 125.0 + 3.1, py * 125.0, seed + 40);
        gk * (sstep(0.6, 0.7, n) - SPECKS * (1.0 - sstep(0.3, 0.48, n))) * gm
    } else {
        0.0
    };
    let kv = fade(fw, 140.0);
    let vein = if kv > 0.0 {
        let n = vnoise(qx * 22.0, qy * 22.0, seed + 45);
        kv * (sstep(0.9, 0.98, 1.0 - (2.0 * n - 1.0).abs()) - VEINS)
    } else {
        0.0
    };
    // the broad part (clouds, ramp), which the window's mip resolves, swings within its headroom as before; the fine
    // part (specks, veins), which fades by the footprint, within what is left of it at its own most: a thin speck
    // alone lifts a sheet 1.65 times (1.98 on the forest sheets), the veins 1.23, so swung as far as the broad part's
    // 40 % a pale sheet's specks were cut off at the ceiling while its thick ones were not, and its near reads came
    // out darker than its far (the tree 5 to 7 %, the rose 3 %). The fine part's room is taken from its most, not
    // from the noise at the point, so its mean stays nought
    let broad = (1.0 + CLOUD * swing * (1.0 - 2.0 * blotch)) * (1.0 + RAMP * swing * (1.0 - 2.0 * wedge));
    let fine = (1.0 + GRAIN * grain) * (1.0 + CRACKLE * vein);
    let fine_most = (1.0 + GRAIN * gm * gk) * (1.0 + CRACKLE * (1.0 - VEINS) * kv) - 1.0;
    for c in t.iter_mut() {
        let room = ((0.95 - *c) / (0.4 * *c).max(1.0e-6)).clamp(0.0, 1.0);
        let c1 = *c * (1.0 + (broad - 1.0) * room);
        let room_fine = ((0.95 - c1) / (fine_most * c1).max(1.0e-6)).clamp(0.0, 1.0);
        *c = c1 * (1.0 + (fine - 1.0) * room_fine);
    }
    // seeds: a small bubble in one cell of 8 mm in four, past their scale their mean brightening. A footprint wider
    // than a cell covers several cells' bubbles, so the far read takes the sheet's mean (a quarter of the cells, a
    // bubble's mean area over a cell's: 0.0159), not the point's own cell's bubble over the footprint, which gave
    // (cell / footprint)^2 of it (a sixth at the mip's 2 cm); the near read blends into it as the footprint passes
    // one cell to two
    let bs = 0.008;
    let far = sstep(bs, 2.0 * bs, fw);
    let mut bub = 0.0;
    if far < 1.0 {
        let (gx, gy) = ((px / bs).floor(), (py / bs).floor());
        let (i, j) = (gx as i64, gy as i64);
        if hash3(i, j, seed + 41) > 0.75 {
            let rb = 0.0006 + 0.001 * hash3(i, j, seed + 44);
            let bx = (gx + 0.2 + 0.6 * hash3(i, j, seed + 42)) * bs;
            let by = (gy + 0.2 + 0.6 * hash3(i, j, seed + 43)) * bs;
            bub = cover((px - bx).hypot(py - by), rb, fw) * (1.0 - far);
        }
    }
    // E[rb^2] for rb uniform over 0.6 to 1.6 mm: 1.2933e-6 m^2
    bub += far * 0.25 * PI * 1.2933e-6 / (bs * bs);
    for c in t.iter_mut() {
        *c *= 1.0 + 0.35 * bub;
    }
    [t[0].clamp(0.0, 0.95), t[1].clamp(0.0, 0.95), t[2].clamp(0.0, 0.95)]
}

/// Repairs over the centuries: a piece in fifty put back in a wrong colour, one in twenty cracked and held with a
/// strap lead across it. The colour and the distance to the strap.
pub fn mend(key: Key, pid: i64, x: f32, y: f32, seed: i64) -> (Key, f32) {
    let h = hash3(pid, seed, 61);
    let mut key = key;
    if h < 0.02 && !is_pale(key) {
        key = WRONG[((hash3(pid, seed, 62) * 7.0) as usize).min(6)];
    }
    let crack = if h > 0.95 {
        let ang = hash3(pid, seed, 63) * PI;
        let u = x * ang.cos() + y * ang.sin() + hash3(pid, seed, 64) * 0.3;
        (u / 0.3 - (u / 0.3).round()).abs() * 0.3
    } else {
        1.0e3
    };
    (key, crack)
}

/// The odd piece of a mass cut from a neighbouring sheet: the colour a piece `pid` of colour `kk` takes when a share
/// `swp` of them are.
/// The glass a glazier cuts where his design's light is (`light` 1 at it): there he sets pale sheets among the deep,
/// the more the nearer, each piece cut from the pale glass of its colour's family (a warm one from silver stain, an
/// old white or a pinkish white, a cool one from the whites and the aqua, a green from yellow or a greenish white), so
/// a window burns pale and white round its light and keeps its deep colours away from it. Pale glass, gold and the
/// pieces under a third of the light keep their own.
fn paler(key: Key, pid: i64, light: f32, seed: i64) -> Key {
    let p = ((light - 0.45) / 0.55).clamp(0.0, 1.0);
    if p <= 0.0 || is_pale(key) || key == GOLD || hash3(pid, seed, 27) >= 0.75 * p {
        return key;
    }
    let family = match key {
        RUBY | RUBYP | RUBYD | MURREY | AMBER | BROWN => [STAIN, WHITE, PINK],
        BLUE | BLUED | BLUEL | VIOLET | TEAL | TEALD => [WHITE, WHITEG, AQUA],
        _ => [YELLOW, WHITEG, STAIN],
    };
    family[((hash3(pid, seed, 28) * 3.0) as usize).min(2)]
}

pub fn swapped(kk: Key, pid: i64, sd: i64, swp: f32) -> Key {
    if hash3(pid, sd, 11) < swp {
        let s = SWAP[kk as usize][((hash3(pid, sd, 12) * 3.0) as usize).min(2)];
        if s >= 0 {
            return s as Key;
        }
    }
    kk
}

/// What a point of a piece lets through and the lead's share there: the piece's glass `key`, its id `pid`, the
/// distance to its nearest lead `lead_d` and the lead's half width there `lead_hw`, the design's trace paint over it
/// `trace`, the weight of the film over it `weight` (1 the `FILM`), how near the design's light it lies `light` (1 at
/// it), at (`x`, `y`)
/// seen over `fw`, the window's `seed`; `odd` whether a few pieces are cut from a neighbouring sheet or put back in a
/// wrong colour.
#[allow(clippy::too_many_arguments)]
pub fn glaze(key: Key, pid: i64, lead_d: f32, lead_hw: f32, trace: f32, weight: f32, light: f32, odd: bool, x: f32, y: f32, fw: f32, seed: i64) -> ([f32; 3], f32) {
    let key = paler(key, pid, light, seed);
    let (key, crack) = if odd { mend(swapped(key, pid, seed, 0.05), pid, x, y, seed) } else { (key, mend(key, pid, x, y, seed).1) };
    let lead_d = lead_d.min(crack);
    // The FILM: grime and corrosion on the inner face, even across a piece, each piece its own weight (some lightly
    // dulled, some heavily: `FILM`, by the pattern's weight)
    let h = hash3(pid, seed, 29);
    let m = (FILM * weight * (0.8 + 0.35 * h * h)).clamp(0.0, 0.97);
    // the design's TRACE lines over it (the tree's painted limbs); the paint's own body uneven along the strokes
    let tr = trace.clamp(0.0, 1.0);
    let a = if tr > 0.0 {
        let ang = hash3(pid, seed, 32) * PI;
        let (u, v) = (x * ang.cos() + y * ang.sin(), -x * ang.sin() + y * ang.cos());
        let brush = 0.65 + 0.7 * fnoise(u, v * 0.12, 70.0, seed + 31, fw);
        1.0 - (1.0 - m) * (1.0 - tr).clamp(1.0e-4, 1.0).powf(brush)
    } else {
        m
    };
    let mut t = glass_texture(key, pid, light, x, y, fw, seed);
    for (c, r) in t.iter_mut().zip(PAINT_RES) {
        *c *= 1.0 - a + a * r;
    }
    // grime, soft and large, in clouds that dull a run of pieces; corrosion pits, clustered, more on potash glass
    let g = fbm(x, y, 2.2, seed + 61, fw, 3);
    let grime = (0.55 + 0.7 * g).clamp(0.35, 1.05);
    let cs = 0.016;
    let (gx, gy) = ((x / cs).floor(), (y / cs).floor());
    let (i, j) = (gx as i64, gy as i64);
    let potash = is_potash(key);
    let clus = sstep(0.45, 0.8, fnoise(x, y, 7.0, seed + 75, 0.0));
    let mut pit = 0.0;
    if hash3(i, j, seed + 11) < (0.10 + 0.30 * potash) * (0.3 + 1.4 * clus) {
        let r = 0.001 + 0.0018 * hash3(i, j, seed + 14);
        pit = if fw < 0.02 {
            let px = (gx + 0.2 + 0.6 * hash3(i, j, seed + 12)) * cs;
            let py = (gy + 0.2 + 0.6 * hash3(i, j, seed + 13)) * cs;
            cover((x - px).hypot(y - py), r, fw)
        } else {
            (PI * r * r / (fw * fw)).min(1.0)
        };
    }
    // milky weathering over corroded glass, most on potash glass: the crust scatters what crosses it, which has crossed
    // the coloured body as well, so it dims the piece in its own colour and adds no colourless light
    let milk = 0.3 * sstep(0.5, 0.85, fbm(x, y, 3.0, seed + 91, fw, 2)) * (0.5 + 0.5 * potash);
    let k = grime * (1.0 - 0.6 * pit) * (1.0 - milk);
    // the leads: cames `lead_hw` either side of their line (`CAME`, 8 to 11 mm, or the design's broader ones), uneven,
    // soft edged, each the share of the footprint it covers, so a far read (the mip's, over 2 cm) has as much lead as
    // the near ones under it
    let hw = lead_hw * (1.0 + 0.3 * (fnoise(x, y, 25.0, seed + 86, 0.0) - 0.5));
    let lead = cover(lead_d, hw, fw.max(0.0016));
    let o = (1.0 - lead) * k;
    ([t[0] * o * 0.98, t[1] * o * 0.94, t[2] * o * 0.84], lead)
}
