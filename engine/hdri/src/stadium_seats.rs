//! The stands' seats and the people in them (plan hdri-stadium stage 3, his word on the crowd: "En het publiek zit
//! er nog niet"), as a function per seat, never meshes. Ported from the lane's round 2 rig (r2/fin/code crowd.py, the
//! review's R1 to R3 applied).
//!
//! Each row of a stand is a line on its tread with its seats in a table, each seat its own state (its colour after its
//! own fading, tip-up or bucket, missing or broken) and, from the occupancy, its own person. An HDRI has one eye, so
//! every seat is drawn on a vertical card through its centre turned to the ray: an exact impostor for that eye. The
//! ray meets the card at the seat's own distance, so rows and neighbours hide each other in true depth, front to back,
//! with partial coverage over the texel's footprint (a far row turns into its mean, the fine texture a crowd makes in
//! the photographs, with no sparkle).
//!
//! The figure is the owner's crowd strip shader (refs/crowd/crowd_strip_user_v2.glsl, "may be adapted") re-cut to one
//! person per seat: a rounded torso, foreshortened thighs and shins, a head with its hairline, hair kinds, caps and
//! beanies, hoods, scarves, raised arms, a seen back for rows in front of the eye; winter coats, mostly dark, a spread
//! of colour, team blocks behind the goals with people standing. Each person's traits are their own hashes of the
//! seat, and who sits where is nested in the occupancy (a seat's group fills when its own hash is under the fill), so
//! a small change of the setting adds or takes people and never deals the crowd again.

use super::noise::hash01;
use super::stadium_light::{cube_e, Cube};

/// Metres per body unit of the owner's shader.
const SC: f32 = 0.90;
/// A card's half width and height over the seat (a raised arm, a lean, the size spread: review R1).
pub(crate) const CARD_HALF_M: f32 = 0.80;
const CARD_TOP_M: f32 = 2.45;

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn h(seed: u32, k: i32) -> f32 {
    hash01(seed as i32, k, 0, 7)
}

/// One seat of a row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seat {
    /// Along the row (sorted within it), and its centre on the tread (stadium frame).
    pub u: f32,
    pub c: [f32; 3],
    /// Its plastic after its own fading and dirt.
    pub col: [f32; 3],
    pub tipup: bool,
    /// 0 sound, 1 missing, 2 its back broken.
    pub cond: u8,
    pub row: u32,
    /// For the occupancy: the stand, its tier, the block between gangways, the row in its tier and the tier's rows,
    /// the zone (0 general, 1 the home end, 2 the away block, 3 family blocks, -1 the empty segregation block).
    pub stand: u8,
    pub tier: u8,
    pub block: u16,
    pub row_in_tier: u16,
    pub rows_in_tier: u16,
    pub zone: i8,
}

/// The person in an occupied seat.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Person {
    pub seed: u32,
    pub scale: f32,
    pub standing: bool,
    /// 0 none, 1 home colours, 2 away.
    pub team: u8,
    pub scarf: u8,
    pub turn: f32,
}

/// A row: its seat line at u = 0 on the tread, its frame, its seats in the table and its box for a ray.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub p: [f32; 3],
    pub eu: [f32; 2],
    pub ew: [f32; 2],
    /// Its seat line's distance from the pitch (the stand's w): rows are kept in its order within a stand.
    pub w: f32,
    pub first: usize,
    pub n: usize,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

/// The crowd's colours: home and its second, away and its second.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kit {
    pub home: [f32; 3],
    pub home2: [f32; 3],
    pub away: [f32; 3],
    pub away2: [f32; 3],
}

impl Kit {
    fn main(&self, team: u8) -> [f32; 3] {
        if team < 2 { self.home } else { self.away }
    }
    fn second(&self, team: u8) -> [f32; 3] {
        if team < 2 { self.home2 } else { self.away2 }
    }
}

/// Who sits where (the rig's `occupancy`, review R3): blocks fill by their own share of `occ` (the home end fullest,
/// the away block in a corner with its empty segregation block beside it, the upper corners and the front rows
/// emptier); along a row people come in groups, each group seated where its own hash is under the fill, and a seat in
/// it a hole where its own hash is under the hole rate. Every trait is the seat's own hash, so raising the setting
/// only adds people, each the same person.
pub(crate) fn occupancy(seats: &[Seat], blocks_per_tier: &dyn Fn(u8, u8) -> u16, occ: f32, seed: u32) -> Vec<Option<Person>> {
    let mut out = vec![None; seats.len()];
    if !(occ > 0.0) {
        return out;
    }
    let full = occ >= 0.999;
    let hx = |k: usize, j: i32| hash01(k as i32, j, 77, seed);
    let fill_of = |s: &Seat| -> f32 {
        let hb = hash01(s.stand as i32 * 64 + s.tier as i32, s.block as i32, 1, seed);
        let mut f = occ * (0.72 + 0.56 * hb);
        match s.zone {
            1 => f = (occ + 0.35).min(1.0),
            2 => f = if occ > 0.12 { (occ * 1.25).min(1.0) } else { 0.0 },
            -1 => f = if occ < 0.97 { 0.0 } else { occ },
            _ => {}
        }
        let nbl = blocks_per_tier(s.stand, s.tier);
        if s.tier > 0 && (s.block == 0 || s.block + 1 == nbl) {
            f *= 0.6;
        }
        if full && s.zone != -1 { 1.0 } else { f.clamp(0.0, 1.0) }
    };
    let (mut prev_row, mut prev_u, mut g0, mut gpos) = (u32::MAX, -1.0e9f32, 0usize, 0u32);
    for (k, s) in seats.iter().enumerate() {
        let fill = fill_of(s);
        let rr = s.row_in_tier as f32 / (s.rows_in_tier as f32).max(1.0);
        let fill_r = (fill * (0.78 + 0.22 * (rr / 0.2).min(1.0)) + if full { fill } else { 0.0 }).min(1.0);
        if s.row != prev_row || s.u - prev_u > 0.8 || hx(k, 1) < 0.30 {
            g0 = k;
            gpos = 0;
        }
        prev_row = s.row;
        prev_u = s.u;
        let g_occ = hx(g0, 2) < fill_r;
        let ps = match s.zone {
            1 => 0.85,
            2 => 0.75,
            _ => 0.05,
        };
        let g_stand = hx(g0, 3) < ps;
        let hole = hx(k, 4) < 0.05 * (1.0 - occ.powi(4));
        if g_occ && !hole && s.cond != 1 {
            let mut p = Person {
                seed: 1 + (hx(k, 5) * ((1u32 << 30) - 2) as f32) as u32,
                scale: 0.86 + 0.24 * hx(k, 6),
                standing: g_stand && hx(k, 9) < 0.92,
                team: 0,
                scarf: 0,
                turn: 0.0,
            };
            if s.zone == 3 && gpos >= 1 && hx(k, 7) < 0.35 {
                // a child between its parents
                p.scale = 0.66 + 0.12 * hx(k, 8);
            }
            match s.zone {
                // (a night match's crowd is a dark mass of winter coats with the colours as accents, Krakow's: a home end's
                // shirts and scarves a share of it, the away block's more, elsewhere a few)
                1 => {
                    p.team = if hx(k, 10) < 0.10 { 1 } else { 0 };
                    p.scarf = if hx(k, 11) < 0.25 { 1 } else { 0 };
                }
                2 => {
                    p.team = if hx(k, 10) < 0.22 { 2 } else { 0 };
                    p.scarf = if hx(k, 11) < 0.40 { 2 } else { 0 };
                }
                _ => {
                    p.team = if hx(k, 10) < (if s.zone == 3 { 0.06 } else { 0.03 }) { 1 } else { 0 };
                    p.scarf = if hx(k, 11) < 0.10 { 1 } else { 0 };
                }
            }
            let t = hx(k, 12);
            p.turn = if t < 0.12 { -1.0 } else if t < 0.24 { 1.0 } else { 0.0 };
            out[k] = Some(p);
        }
        gpos += 1;
    }
    out
}

/// What a card accumulates, front to back within the figure (OVER): straight colour, coverage, the bulge normal in the
/// card's frame (x along the card, y up, z toward the eye).
#[derive(Clone, Copy, Default)]
struct Acc {
    c: [f32; 3],
    a: f32,
    n: [f32; 3],
}

impl Acc {
    fn over(&mut self, c: [f32; 3], n: [f32; 3], m: f32) {
        if !(m > 0.0) {
            return;
        }
        for i in 0..3 {
            self.c[i] += (c[i] - self.c[i]) * m;
            self.n[i] += (n[i] - self.n[i]) * m;
        }
        self.a += (1.0 - self.a) * m;
    }
}

/// The coverage of a signed distance over a soft edge `bl` (the footprint).
fn cov(d: f32, bl: f32) -> f32 {
    smooth(bl, -bl, d)
}

/// The distance to the segment a-b: (distance, t along it, offset from its nearest point).
fn seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> (f32, f32, f32, f32) {
    let (pax, pay, bax, bay) = (px - ax, py - ay, bx - ax, by - ay);
    let t = ((pax * bax + pay * bay) / (bax * bax + bay * bay + 1.0e-12)).clamp(0.0, 1.0);
    let (vx, vy) = (pax - bax * t, pay - bay * t);
    ((vx * vx + vy * vy).sqrt(), t, vx, vy)
}

/// The owner's fake normal of a rounded shape; v the offset from its centre, -1..1 across it.
fn bulge(vx: f32, vy: f32) -> [f32; 3] {
    let l = (vx * vx + vy * vy).sqrt();
    let k = l.min(1.0) / l.max(1.0e-4);
    [vx * k, vy * k, (1.0 - 0.98 * (l * l).min(1.0)).max(0.0).sqrt()]
}

fn rbox(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let (dx, dy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
    let (ox, oy) = (dx.max(0.0), dy.max(0.0));
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r
}

fn scale3(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// A coat for a cold night: mostly dark, a believable spread of colour; team blocks wear the colours.
fn jacket(hs: u32, team: u8, kit: &Kit) -> [f32; 3] {
    if team > 0 {
        let v = 0.75 + 0.35 * hash01(hs as i32, 3, 1, 5);
        let c = if hash01(hs as i32, 4, 1, 5) < 0.25 { kit.second(team) } else { kit.main(team) };
        return scale3(c, v);
    }
    let u = hash01(hs as i32, 1, 1, 5);
    let v = 0.80 + 0.40 * hash01(hs as i32, 2, 1, 5);
    // (Krakow's crowd: nine in ten in black, charcoal, navy, olive, brown or grey; the rest the accents)
    const COATS: [(f32, [f32; 3]); 14] = [
        (0.27, [0.022, 0.022, 0.024]),
        (0.43, [0.050, 0.050, 0.055]),
        (0.56, [0.025, 0.032, 0.075]),
        (0.64, [0.060, 0.065, 0.040]),
        (0.72, [0.075, 0.050, 0.032]),
        (0.81, [0.15, 0.15, 0.155]),
        (0.86, [0.36, 0.29, 0.20]),
        (0.895, [0.40, 0.045, 0.035]),
        (0.925, [0.62, 0.61, 0.58]),
        (0.955, [0.18, 0.28, 0.45]),
        (0.965, [0.60, 0.20, 0.03]),
        (0.985, [0.05, 0.20, 0.08]),
        (0.995, [0.20, 0.035, 0.05]),
        (1.01, [0.70, 0.62, 0.05]),
    ];
    let c = COATS.iter().find(|(top, _)| u < *top).map_or(COATS[13].1, |(_, c)| *c);
    scale3(c, v)
}

/// A person's clothes, skin and hair, all from their own hashes (the cards and the near figures wear the same).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub coat: [f32; 3],
    pub trousers: [f32; 3],
    pub skin: [f32; 3],
    pub hair: [f32; 3],
    pub hat: [f32; 3],
    pub beanie: bool,
    pub cap: bool,
    pub hood: bool,
    pub bald: bool,
}

pub(crate) fn look(p: &Person, kit: &Kit) -> Look {
    let hs = p.seed;
    let coat = jacket(hs, p.team, kit);
    // trousers
    let pc = h(hs, 17);
    let trousers = if pc < 0.40 {
        let q = h(hs, 123);
        [0.05 + 0.08 * q, 0.07 + 0.10 * q, 0.14 + 0.18 * q]
    } else if pc < 0.75 {
        [0.025, 0.025, 0.028]
    } else if pc < 0.87 {
        [0.14, 0.14, 0.15]
    } else if pc < 0.95 {
        [0.30, 0.25, 0.17]
    } else {
        [0.55, 0.53, 0.48]
    };
    // skin: mostly pale (a European autumn crowd), a spread to deep brown
    let sk = h(hs, 77).powf(1.6);
    let skin = if sk < 0.5 { mix3([0.42, 0.30, 0.24], [0.30, 0.19, 0.13], sk * 2.0) } else { mix3([0.30, 0.19, 0.13], [0.10, 0.06, 0.045], sk * 2.0 - 1.0) };
    let hc = h(hs, 37);
    let hair = if hc < 0.32 {
        [0.035, 0.03, 0.025]
    } else if hc < 0.60 {
        [0.16, 0.10, 0.055]
    } else if hc < 0.75 {
        [0.45, 0.36, 0.18]
    } else if hc < 0.80 {
        [0.32, 0.12, 0.05]
    } else {
        [0.40, 0.40, 0.39]
    };
    let hw = h(hs, 61);
    let beanie = hw < 0.24;
    let cap = (0.24..0.31).contains(&hw);
    let hood = (0.31..0.38).contains(&hw);
    let bald = !beanie && !cap && !hood && h(hs, 23) < 0.10;
    let bq = h(hs, 83);
    let hat = if p.team > 0 && bq < 0.5 {
        kit.main(p.team)
    } else if bq < 0.75 {
        [0.03, 0.03, 0.035]
    } else if bq > 0.92 {
        [0.65, 0.64, 0.62]
    } else {
        [0.5 * coat[0] + 0.2, 0.5 * coat[1] + 0.2, 0.5 * coat[2] + 0.2]
    };

    Look { coat, trousers, skin, hair, hat, beanie, cap, hood, bald }
}

/// One spectator in body units (X across, Y up from the feet on the tread); front view, or from behind (`back`).
/// `tdown` is the tangent of how far the look dips to the card (0 level): a card is upright, but the body it stands
/// for has depth, and from above its back half shows over its front's outline (the tops of the shoulders, the crown).
#[allow(clippy::too_many_arguments)]
fn person(x0: f32, y0: f32, p: &Person, back: bool, bl: f32, tdown: f32, kit: &Kit, acc: &mut Acc) {
    let hs = p.seed;
    let s = p.scale;
    // nobody sits centred on the seat's axis at its nominal height: a sideways offset, a slouch, a lean
    let off = (h(hs, 201) - 0.5) * 0.24;
    let slouch = (h(hs, 202) - 0.6) * 0.16;
    let x = x0 / s - off;
    let y = y0 / s - slouch;
    let bl = bl / s;
    let ax = x.abs();
    let side = if x > 0.0 { 1.0 } else { -1.0 };
    let fat = 1.0 + 0.5 * smooth(0.62, 1.0, h(hs, 19));
    let sh = 0.2 * (fat - 1.0);
    let tall = -0.11 + 0.19 * h(hs, 31);
    let ln = h(hs, 59) * 2.0 - 1.0;
    let hip = 0.53;
    let lift = if p.standing { 0.44 } else { 0.0 };
    let yu = y - hip - lift;
    let xu = x - 0.12 * ln * ln.abs() * yu.max(0.0);
    let axu = xu.abs();
    let Look { coat, trousers, skin, hair, hat, beanie, cap, hood, bald } = look(p, kit);

    // legs
    if !back {
        if p.standing {
            let (d, t, vx, vy) = seg(ax, y, 0.11, 0.98, 0.12, 0.06);
            let d = d - 0.075 * (0.8 + 0.2 * fat);
            let b = bulge(vx / 0.08, vy / 0.08);
            let c = if t > 0.92 { [0.03, 0.03, 0.03] } else { trousers };
            acc.over(c, [b[0] * side, b[1], b[2]], cov(d, bl));
        } else {
            // the shin with a shoe, then the foreshortened thigh and knee in front
            let (d, t, vx, vy) = seg(ax, y, 0.13, 0.50, 0.13, 0.05);
            let d = d - 0.062;
            let b = bulge(vx / 0.062, vy / 0.062);
            let c = if t > 0.86 {
                if h(hs, 43) < 0.3 { [0.55, 0.55, 0.53] } else { [0.025, 0.025, 0.025] }
            } else {
                scale3(trousers, 0.8)
            };
            acc.over(c, [b[0] * side, b[1], b[2]], cov(d, bl));
            let rt = 0.085 + 0.3 * sh;
            let (d, _, vx, vy) = seg(ax, y, 0.10 + 0.5 * sh, 0.60, 0.13 + 0.5 * sh, 0.50);
            let b = bulge(vx / rt, vy / rt);
            acc.over(trousers, [b[0] * side, b[1] * 0.5 + 0.5, b[2]], cov(d - rt, bl));
        }
    }

    // torso
    let tcy = 0.27 + 0.5 * tall;
    let (thx, thy) = (0.215 * fat, 0.24 + 0.5 * tall);
    // (seen from above, the shoulders' tops: the trunk's depth, about 0.12 m either side of its middle, over the
    // front's outline by the look's dip, round across the shoulders as the trunk's section is)
    let ext = 0.12 * fat * tdown * (1.0 - (xu / (thx + 0.07)).powi(2)).max(0.0).sqrt();
    let d = rbox(xu, yu, 0.0, tcy + 0.5 * ext, thx, thy + 0.5 * ext, 0.07);
    let nb = bulge(xu / (thx + 0.07), (yu - tcy) / (thy + 0.07));
    let top_face = smooth(tcy + thy - 0.02, tcy + thy + 0.05, yu) * smooth(0.0, 0.03, ext);
    let nb = [nb[0] * (1.0 - top_face), nb[1] + (0.85 - nb[1]) * top_face, nb[2] + (0.53 - nb[2]) * top_face];
    let top = tcy + thy + 0.05;
    let m = cov(d, bl);
    let mut jc = coat;
    if !back {
        let kind = h(hs, 53);
        if p.team > 0 && kind < 0.15 {
            let st = smooth(-0.3, 0.3, (yu * 40.0).sin()) * smooth(0.06, 0.02, bl);
            jc = mix3(coat, kit.second(p.team), st);
        } else if kind < 0.55 {
            let z = cov(axu - 0.012, bl) * cov(yu - top + 0.02, bl);
            jc = scale3(coat, 1.0 - 0.4 * z);
        }
    }
    let chin = if back { 0.0 } else { cov((xu * xu + ((yu - top + 0.03) * 1.6).powi(2)).sqrt() - 0.11, bl) };
    acc.over(scale3(jc, 1.0 - 0.35 * chin), nb, m);

    // arms
    let pose = h(hs, 71);
    let raise = p.standing && p.team > 0 && pose < 0.12;
    let (hx, hy) = if raise {
        if h(hs, 29) < 0.4 && side > 0.0 {
            (0.24 + sh, top - 0.45)
        } else {
            (0.30 + sh + 0.06 * (6.28 * h(hs, 72)).sin(), top + 0.55)
        }
    } else if pose < 0.25 && !back {
        (0.06, top - 0.30)
    } else if pose < 0.55 {
        (0.17 + 0.3 * sh, top - 0.62)
    } else {
        (0.25 + sh, top - 0.58)
    };
    let ra = 0.052 + 0.2 * sh;
    let (d, t, vx, vy) = seg(axu, yu, 0.21 + sh, top - 0.07, hx, hy);
    let b = bulge(vx / ra, vy / ra);
    let c = if t > 0.88 && !(pose >= 0.55 && !raise) { scale3(skin, 0.9) } else { scale3(coat, 0.92) };
    acc.over(c, [b[0] * side, b[1], b[2]], cov(d - ra, bl));

    // scarf
    if p.scarf > 0 {
        let sc = kit.main(p.scarf);
        let d = rbox(xu, yu, 0.0, top - 0.02, 0.12, 0.045, 0.02);
        acc.over(sc, bulge(xu / 0.14, (yu - top + 0.02) / 0.07), cov(d, bl));
        if !back {
            let ex = if h(hs, 9) < 0.5 { 0.06 } else { -0.06 };
            let d = rbox(xu, yu, ex, top - 0.20, 0.035, 0.16, 0.0);
            let bar = smooth(-0.2, 0.2, (yu * 55.0).sin()) * smooth(0.05, 0.015, bl);
            acc.over(mix3(sc, kit.second(p.scarf), bar), [0.0, 0.0, 1.0], cov(d, bl));
        }
    }

    // head: a real head's size on a neck; the hair covers the crown and the temples
    let hcy = top + 0.155;
    // (from above the crown shows over the head's outline: its 0.10 m depth by the look's dip)
    let (hxr, hyr) = (0.085, (0.118f32 * 0.118 + (0.10 * tdown).powi(2)).sqrt());
    let rr = ((xu / hxr).powi(2) + ((yu - hcy) / hyr).powi(2)).sqrt();
    let dh = (rr - 1.0) * 0.105;
    let nh = bulge(xu / (hxr + 0.02), (yu - hcy) / (hyr + 0.02));
    let d = rbox(xu, yu, 0.0, top + 0.01, 0.045, 0.045, 0.01);
    if !back {
        acc.over(scale3(skin, 0.55), [0.0, -0.2, 0.98], cov(d, bl));
    }
    let st = h(hs, 47);
    let plain = !beanie && !cap && !hood && !bald;
    if plain {
        if st < 0.22 {
            let (d, _, _, _) = seg(axu, yu, 0.075, hcy + 0.03, 0.09, hcy - 0.17);
            acc.over(hair, bulge(xu / 0.17, (yu - hcy) / 0.22), cov(d - 0.045, bl));
        } else if st < 0.32 {
            let d = (xu * xu + (yu - hcy - 0.035).powi(2)).sqrt() - 0.13;
            acc.over(hair, bulge(xu / 0.14, (yu - hcy) / 0.14), cov(d, bl));
        }
    }
    if hood {
        let d = (xu * xu + ((yu - hcy - 0.01) * 0.85).powi(2)).sqrt() - 0.14;
        acc.over(scale3(coat, 1.05), bulge(xu / 0.15, (yu - hcy) / 0.17), cov(d, bl));
    }
    let m = cov(dh, bl);
    if back {
        let c = if beanie || cap {
            let neck = smooth(hcy - 0.05, hcy - 0.10, yu);
            mix3(hat, skin, neck * 0.6)
        } else if hood {
            scale3(coat, 1.05)
        } else if bald {
            skin
        } else {
            let line = hcy - 0.07 - 0.04 * h(hs, 91);
            mix3(skin, hair, smooth(line - 0.02, line + 0.02, yu))
        };
        acc.over(c, nh, m);
    } else if hood {
        let d2 = (((xu - p.turn * 0.02) / 0.07).powi(2) + ((yu - hcy + 0.01) / 0.095).powi(2)).sqrt() - 1.0;
        acc.over(skin, nh, cov(d2 * 0.07, bl));
    } else {
        let line = if beanie {
            hcy + 0.02
        } else if cap {
            hcy + 0.035
        } else if bald {
            hcy + 0.30
        } else {
            hcy + 0.035 + 0.04 * h(hs, 91)
        };
        let mut q = smooth(line, line + 0.02, yu);
        let crown = if plain {
            // the temples and the sides of the head are hair, the face an oval in the middle
            q = q.max(smooth(0.062, 0.080, axu) * smooth(hcy - 0.05, hcy - 0.01, yu));
            if p.turn != 0.0 {
                q = q.max(smooth(-0.01, 0.04, xu * p.turn - 0.02) * smooth(hcy - 0.08, hcy - 0.03, yu));
            }
            hair
        } else if bald {
            skin
        } else {
            hat
        };
        // the face a little darker under the brow and toward the chin
        let shade = 1.0 - 0.25 * smooth(hcy - 0.02, hcy - 0.11, yu);
        acc.over(mix3(scale3(skin, shade), crown, q), nh, m);
        if beanie {
            let d = rbox(xu, yu, 0.0, line + 0.012, 0.10, 0.018, 0.0);
            acc.over(scale3(hat, 0.85), nh, cov(d.max(dh - 0.01), bl));
        }
        if cap {
            let d = rbox(xu, yu, 0.0, line, 0.12, 0.014, 0.0);
            acc.over(scale3(hat, 0.8), [0.0, 0.6, 0.8], cov(d, bl));
        }
    }
    if beanie {
        let d = ((xu / 0.103).powi(2) + ((yu - hcy - 0.01) / 0.135).powi(2)).sqrt() * 0.105 - 0.105;
        let d = d.max(hcy + 0.02 - yu);
        acc.over(hat, bulge(xu / 0.12, (yu - hcy) / 0.15), cov(d, bl));
    }
}

/// The plastic seat on its tread in metres (X across, Y up from the tread): backrest, pan (down, or folded up for an
/// empty tip-up seat), seen from the front or the back.
#[allow(clippy::too_many_arguments)]
fn seat_fn(x: f32, y: f32, col: [f32; 3], cond: u8, folded: bool, slope: f32, back: bool, bl: f32, acc: &mut Acc) {
    let ax = x.abs();
    if cond == 1 {
        // missing: the two bracket stubs on the riser
        let d = rbox(ax, y, 0.18, 0.38, 0.018, 0.05, 0.0);
        acc.over([0.05, 0.05, 0.05], [0.0, 0.3, 0.95], cov(d, bl));
        return;
    }
    if back {
        let (hb, cy) = if cond < 2 { (0.185, 0.665) } else { (0.07, 0.55) };
        let d = rbox(x, y, 0.0, cy, 0.20, hb, 0.04);
        acc.over(scale3(col, 0.8), [x / 0.25 * 0.3, 0.25, 0.92], cov(d, bl));
        return;
    }
    if folded {
        let d = rbox(x, y, 0.0, 0.84, 0.205, 0.035, 0.03);
        acc.over(col, [0.0, 0.3, 0.95], cov(d, bl));
        let d = rbox(x, y, 0.0, 0.64, 0.205, 0.20, 0.035);
        let q = smooth(0.52, 0.80, y);
        acc.over(scale3(col, 0.55 + 0.25 * q), [x / 0.25 * 0.25, -0.15, 0.97], cov(d, bl));
        let d = rbox(x, y, 0.0, 0.43, 0.19, 0.012, 0.0);
        acc.over([0.03, 0.03, 0.03], [0.0, 0.0, 1.0], cov(d, bl));
        return;
    }
    if cond < 2 {
        let d = rbox(x, y, 0.0, 0.665, 0.205, 0.185, 0.04);
        acc.over(col, [x / 0.26 * 0.35, 0.21, 0.95], cov(d, bl));
    } else {
        let d = rbox(x, y, 0.0, 0.55, 0.205, 0.07, 0.02);
        acc.over(scale3(col, 0.9), [0.0, 0.2, 0.97], cov(d, bl));
    }
    // the pan: its front lip, and its top when the eye looks down on it
    let top = 0.465 + (0.36 * (-slope).max(0.0)).min(0.30);
    let d = rbox(x, y, 0.0, (0.40 + top) * 0.5, 0.225, (top - 0.40) * 0.5, 0.025);
    let k = smooth(0.47, 0.50, y);
    acc.over(scale3(col, 0.85 + 0.25 * k), [0.0, 0.2 + 0.75 * k, 0.95 - 0.6 * k], cov(d, bl));
    // the pan's shadow on the riser below it
    let d = rbox(x, y, 0.0, 0.25, 0.2, 0.14, 0.03);
    acc.over([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.45 * cov(d, bl));
}

/// The front-to-back layers of a ray (`Stadium::trace`): each its distance, its lit straight colour and its coverage.
/// A ray keeps the nearest LAYERS of them; past that many the farthest are folded into the last one kept (composited
/// behind it), so their coverage still dims what lies behind (a grazing look along a full row).
pub(crate) const LAYERS: usize = 64;

pub(crate) struct Layers {
    pub n: usize,
    pub t: [f32; LAYERS],
    pub c: [[f32; 3]; LAYERS],
    pub a: [f32; LAYERS],
}

impl Layers {
    pub fn new() -> Layers {
        Layers { n: 0, t: [0.0; LAYERS], c: [[0.0; 3]; LAYERS], a: [0.0; LAYERS] }
    }

    pub fn push(&mut self, t: f32, c: [f32; 3], a: f32) {
        if !(a > 0.002) || !c.iter().all(|v| v.is_finite()) {
            return;
        }
        let mut j = self.n;
        if self.n < LAYERS {
            self.n += 1;
        } else if t >= self.t[LAYERS - 1] {
            self.fold_last(c, a);
            return;
        } else {
            // (the farthest kept goes behind the one before it once this is in)
            let (fc, fa) = (self.c[LAYERS - 1], self.a[LAYERS - 1]);
            j = LAYERS - 1;
            while j > 0 && self.t[j - 1] > t {
                self.t[j] = self.t[j - 1];
                self.c[j] = self.c[j - 1];
                self.a[j] = self.a[j - 1];
                j -= 1;
            }
            self.t[j] = t;
            self.c[j] = c;
            self.a[j] = a;
            self.fold_last(fc, fa);
            return;
        }
        while j > 0 && self.t[j - 1] > t {
            self.t[j] = self.t[j - 1];
            self.c[j] = self.c[j - 1];
            self.a[j] = self.a[j - 1];
            j -= 1;
        }
        self.t[j] = t;
        self.c[j] = c;
        self.a[j] = a;
    }

    /// A layer behind the last one kept composited into it (straight colour, coverage).
    fn fold_last(&mut self, c: [f32; 3], a: f32) {
        let k = LAYERS - 1;
        let (ka, pass) = (self.a[k], 1.0 - self.a[k]);
        let na = ka + pass * a;
        if na > 0.0 {
            self.c[k] = [0, 1, 2].map(|ch| (ka * self.c[k][ch] + pass * a * c[ch]) / na);
        }
        self.a[k] = na.min(1.0);
    }

    /// Composited front to back before `tmax`: the premultiplied sum and what passes behind.
    pub fn composite(&self, tmax: f32) -> ([f32; 3], f32) {
        let (mut s, mut tr) = ([0.0f32; 3], 1.0f32);
        for i in 0..self.n {
            if self.t[i] >= tmax {
                break;
            }
            for (k, v) in s.iter_mut().enumerate() {
                *v += tr * self.a[i] * self.c[i][k];
            }
            tr *= 1.0 - self.a[i];
            if tr < 0.002 {
                tr = 0.0;
                break;
            }
        }
        (s, tr)
    }
}

/// The seats and people along a ray (stadium frame, `d` unit) up to `tmax`, into `layers`. `foot` is the texel's
/// angular size; `skip` the seats left out, a bit per seat (an eye seated in the crowd: `stadium_near`'s figures stand
/// there, and its own seat; empty for an eye elsewhere).
#[allow(clippy::too_many_arguments)]
pub(crate) fn cards(o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, skip: &[u64], rows: &[Row], seats: &[Seat], people: &[Option<Person>], cubes: &[Cube], kit: &Kit, layers: &mut Layers) {
    let hl = (d[0] * d[0] + d[2] * d[2]).sqrt();
    if hl < 0.03 {
        return;
    }
    let (ux, uz) = (d[0] / hl, d[2] / hl);
    // the card's horizontal axis
    let (sx, sz) = (uz, -ux);
    let slope = d[1] / hl;
    let inv = [1.0 / d[0], 1.0 / d[1], 1.0 / d[2]];
    for row in rows {
        // the row's box
        let (mut tn, mut tf) = (0.0f32, tmax);
        for k in 0..3 {
            let (a, b) = ((row.lo[k] - o[k]) * inv[k], (row.hi[k] - o[k]) * inv[k]);
            let (a, b) = if a.is_nan() || b.is_nan() { (f32::NEG_INFINITY, f32::INFINITY) } else { (a.min(b), a.max(b)) };
            tn = tn.max(a);
            tf = tf.min(b);
        }
        if !(tf >= tn) {
            continue;
        }
        let ([eux, euz], [ewx, ewz]) = (row.eu, row.ew);
        let dd = -ux * euz + eux * uz;
        let (axx, azz) = (row.p[0] - o[0], row.p[2] - o[2]);
        // the seats the ray passes within a card's half width of: the window over its crossing, bounded by the row
        // alone (review R2: a ray along a stand passes near every seat of it)
        let (uc, win) = if dd.abs() > 0.04 { ((ux * azz - uz * axx) / dd, CARD_HALF_M / dd.abs()) } else { (-(axx * eux + azz * euz), f32::INFINITY) };
        let list = &seats[row.first..row.first + row.n];
        let lo = list.partition_point(|s| s.u < uc - win);
        let back = ux * ewx + uz * ewz < 0.0;
        for (i, seat) in list[lo..].iter().enumerate() {
            if seat.u > uc + win {
                break;
            }
            let k = row.first + lo + i;
            let [cx, cy, cz] = seat.c;
            let tk = ((cx - o[0]) * ux + (cz - o[2]) * uz) / hl;
            if !(tk > 0.05 && tk < tmax) || super::stadium_near::skipped(skip, k) {
                continue;
            }
            let (px, py, pz) = (o[0] + d[0] * tk, o[1] + d[1] * tk, o[2] + d[2] * tk);
            let x = (px - cx) * sx + (pz - cz) * sz;
            let y = py - cy;
            if !(x.abs() < CARD_HALF_M && y > -0.05 && y < CARD_TOP_M) {
                continue;
            }
            let bl = (0.5 * foot * tk).max(0.004);
            let mut acc = Acc::default();
            let person = people[k];
            let folded = seat.tipup && person.is_none_or(|p| p.standing);
            if !back {
                seat_fn(x, y, seat.col, seat.cond, folded, slope, false, bl, &mut acc);
            }
            if let Some(p) = &person {
                person_card(x, y, p, back, bl, (-slope).clamp(0.0, 1.5), kit, &mut acc);
            }
            if back {
                seat_fn(x, y, seat.col, seat.cond, folded, slope, true, bl, &mut acc);
            }
            if acc.a > 0.002 {
                // the bulge normal (card frame) to the stadium frame, lit by the seat's cube
                let [nx, ny, nz] = acc.n;
                let w = [nx * sx - nz * ux, ny, nx * sz - nz * uz];
                let l = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt() + 1.0e-9;
                let e = cube_e(&cubes[k], [w[0] / l, w[1] / l, w[2] / l]);
                // contact occlusion: the row in front hides the legs, the seat's own gap
                let ao = (0.40 + 0.60 * smooth(0.05, 1.0, y)) / std::f32::consts::PI;
                let ia = 1.0 / acc.a;
                layers.push(tk, [acc.c[0] * ia * e[0] * ao, acc.c[1] * ia * e[1] * ao, acc.c[2] * ia * e[2] * ao], acc.a);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn person_card(x: f32, y: f32, p: &Person, back: bool, bl: f32, tdown: f32, kit: &Kit, acc: &mut Acc) {
    person(x / SC, y / SC, p, back, bl / SC, tdown, kit, acc);
}
