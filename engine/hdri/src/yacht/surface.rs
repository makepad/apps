//! The yacht's surfaces (mod.rs's materials): a laid teak deck (planks fore and aft with black caulk between, a king
//! plank on the centreline, staggered butts, each plank its own tone, a fine grain; a cap or a step one board along
//! its length), the cushions' blue cloth (its folds and piping from one tension map, the owner's recipe: the corners
//! pull the cover taut, fans of folds run from them into the slack middle, the piping on the outline crisp where the
//! pull runs along it and puckered where it crosses it; all of it height, lit through its normal), white gelcoat, the
//! cabin's gelcoat under its painted mask, stainless steel, dark glass and the lamps' lenses. Detail finer than the
//! footprint fades to its mean.
use makepad_draw::*;

use super::super::mesh_scene::{Surface, SurfacePoint};
use super::super::noise::{hash01, perlin3};
use super::{aft_deck, cabin_mask, fore::fore_deck, CABIN, DECK_Z, FABRIC, GELCOAT, GLASS, LAMP, LED, RUBBER, STEEL, TABLE, TEAK, TEAK_DARK};

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of a band `w` wide round d = 0 that covers a footprint `fw` wide.
fn band(d: f32, w: f32, fw: f32) -> f32 {
    ((0.5 * w - d.abs()) / fw.max(1.0e-6) + 0.5).clamp(0.0, 1.0)
}

fn plain(albedo: Vec3f, n: Vec3f, rough: f32, specular: f32) -> Surface {
    Surface { albedo, normal: n, rough, specular, translucent: Vec3f::default() }
}

pub fn surface(at: &SurfacePoint) -> Surface {
    match at.material {
        TEAK => teak(at, false),
        TEAK_DARK => teak(at, true),
        FABRIC => cloth(at),
        CABIN => {
            let mask = if at.params[2] > 0.5 { cabin_mask(at.params[0], at.params[1]) } else { 1.0 };
            // (the painted gelcoat: its seams, hatches and vents darker; the mask's white is the gelcoat's)
            let a = 0.80 * (0.25 + 0.75 * mask);
            plain(vec3f(a, a, a * 0.985), at.n, 0.12, 0.05)
        }
        GELCOAT => plain(vec3f(0.80, 0.80, 0.79), at.n, 0.12, 0.05),
        STEEL => plain(Vec3f::all(0.18), at.n, 0.12, 0.6),
        GLASS => plain(vec3f(0.012, 0.014, 0.016), at.n, 0.02, 0.04),
        LAMP => plain(Vec3f::all(0.85), at.n, 0.3, 0.04),
        LED => plain(Vec3f::all(0.7), at.n, 0.4, 0.04),
        // (a lacquered white top: a mirror's gloss over a white base)
        TABLE => plain(vec3f(0.80, 0.80, 0.78), at.n, 0.03, 0.05),
        RUBBER => plain(Vec3f::all(0.03), at.n, 0.55, 0.03),
        _ => plain(Vec3f::all(0.5), at.n, 0.5, 0.04),
    }
}

/// Teak (teak_deck.osl's recipe): on the walking deck long planks 50 mm wide running fore and aft with a 5.5 mm caulk
/// seam beside each, a 150 mm king plank on the centreline, each lane its own plank lengths and offset; on a cap, a
/// step or a rung (anything off the deck's level) one board along its length.
fn teak(at: &SurfacePoint, dark: bool) -> Surface {
    const PLANK: f32 = 0.050;
    const CAULK: f32 = 0.0055;
    const KING: f32 = 0.150;
    let p = at.local;
    let fw = at.footprint.max(1.0e-5);
    let (teak, teak_dark) = if dark { (vec3f(0.20, 0.085, 0.032), vec3f(0.11, 0.045, 0.018)) } else { (vec3f(0.40, 0.18, 0.065), vec3f(0.22, 0.095, 0.035)) };
    let caulk_c = vec3f(0.018, 0.017, 0.016);
    // (the walking level: the aft deck's, or the one a deck's teak carries in its parameters: the foredeck's)
    let level = if at.params[3] > 0.5 { at.params[2] } else { DECK_Z };
    let deck = !dark && at.n.y > 0.8 && (p.y - level).abs() < 0.12;
    let (al, ac) = (p.z, p.x);
    let (lane, seg, cover) = if deck {
        let pitch = PLANK + CAULK;
        let half_king = 0.5 * KING;
        let side = if ac < 0.0 { -1.0 } else { 1.0 };
        let (lane, d_seam, in_king) = if ac.abs() < half_king {
            (0.0, half_king + 0.5 * CAULK - ac.abs(), true)
        } else {
            let x = ac.abs() - half_king - CAULK;
            let k = (x / pitch).floor();
            let q = x - k * pitch;
            let c = PLANK + 0.5 * CAULK;
            let d = (q - c).abs().min((q - c + pitch).abs());
            (if k < 0.0 { 0.0 } else { side * (k + 1.0) }, d, k < 0.0)
        };
        let seam_long = band(d_seam, CAULK, fw);
        let li = lane as i32;
        let len = if in_king { 9.0 } else { 2.4 + 2.8 * hash01(li, 3, 0, 71) };
        let off = hash01(li, 5, 0, 71) * len;
        let s = (al + off) / len;
        let seg = s.floor();
        let fs = s - seg;
        let seam_end = band(fs.min(1.0 - fs) * len, CAULK, fw);
        (lane, seg, seam_long.max(seam_end))
    } else {
        (7.0, 0.0, 0.0)
    };
    let (li, si) = (lane as i32, seg as i32);
    let tone = 0.86 + 0.28 * hash01(li * 17 + si, 9, 1, 71);
    let warm = hash01(li * 13 + si, 11, 1, 71);
    // the grain along the plank, faded to its mean under two footprints
    let gk = 1.0 - smooth(0.002, 0.006, fw);
    let (grain, streak) = if gk > 0.0 {
        let gx = ac * 260.0 + 0.6 * perlin3(al * 0.8, ac * 30.0, lane, 73);
        let grain = 0.5 + 0.5 * perlin3(gx, al * 2.5, lane * 3.1 + seg, 74);
        let streak = smooth(0.62, 0.8, 0.5 + 0.5 * perlin3(ac * 90.0, al * 0.6, lane * 5.3 + seg, 75));
        (0.5 + (grain - 0.5) * gk, 0.1 + (streak - 0.1) * gk)
    } else {
        (0.5, 0.1)
    };
    let wood = teak.mix(teak_dark, 0.35 * grain + 0.45 * streak) * tone;
    let wood = vec3f(wood.x * (1.0 + 0.05 * warm), wood.y * (1.0 - 0.02 * warm), wood.z * (1.0 - 0.1 * warm));
    let albedo = wood.mix(caulk_c, cover);
    let rough = 0.48 + 0.08 * grain + (0.38 - 0.48) * cover;
    plain(albedo, at.n, rough * rough, 0.035)
}

/// The cover's height over its flat face at (fu, fv) metres from the cushion's middle along its axes, `half` its half
/// sizes, and the tension there (1 taut at a corner, 0 slack): the corners' fans of folds, the piping's ridge and its
/// puckers, broad soft folds.
fn cover_height(fu: f32, fv: f32, half: [f32; 2], seed: f32) -> f32 {
    let (su, sv) = (2.0 * half[0], 2.0 * half[1]);
    let (u, v) = (fu + half[0], fv + half[1]);
    let reach = (0.42 * su.min(sv)).clamp(0.12, 0.38);
    let (mut fold, mut wsum, mut tension, mut tx, mut ty) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for i in 0..4 {
        let cx = if i == 1 || i == 3 { su } else { 0.0 };
        let cy = if i >= 2 { sv } else { 0.0 };
        let (dx, dy) = (u - cx, v - cy);
        let r = (dx * dx + dy * dy).sqrt() + 1.0e-3;
        let w = 1.0 / (r * r);
        let fade = 1.0 - smooth(0.15 * reach, reach, r);
        let ang = dy.atan2(dx);
        let k = i as f32 * 7.1 + seed;
        let wa = perlin3(u * 6.0, v * 6.0, 1.3 + k, 81);
        let wb = perlin3(u * 6.0 + 3.3, v * 6.0 - 1.7, 2.9 + k, 81);
        let along = r * 5.0 + 0.6 * wa;
        let across = ang * 7.0 + wb;
        let n = 0.5 + 0.5 * perlin3(along, across, i as f32 * 3.7 + seed, 82);
        let crease = n + (1.0 - (2.0 * n - 1.0).abs() - n) * 0.22;
        fold += w * fade * (crease - 0.5);
        wsum += w;
        tension = tension.max(fade);
        tx += w * fade * dx / r;
        ty += w * fade * dy / r;
    }
    let mut h = 0.0025 * 2.0 * fold / wsum;
    // the piping on the outline: crisp where the pull runs along it, puckered where it crosses it
    let (du, dv) = (u.min(su - u), v.min(sv - v));
    let sd = du.min(dv).max(0.0);
    let (ex, ey) = if du < dv { (0.0, 1.0) } else { (1.0, 0.0) };
    let s = if du < dv { v } else { u };
    let tl = (tx * tx + ty * ty).sqrt() + 1.0e-6;
    let along_seam = ((tx * ex + ty * ey) / tl).abs();
    let slack = (1.0 - along_seam) * tension.clamp(0.0, 1.0);
    let ridge = (-(sd / 0.0045) * (sd / 0.0045)).exp();
    h += 0.0022 * (0.75 + 0.25 * along_seam) * ridge;
    let spacing = 0.035 + (0.016 - 0.035) * tension.clamp(0.0, 1.0);
    let pw = perlin3(s * 25.0, 0.5, 9.1 + seed, 83);
    let puck = 0.5 + 0.5 * (std::f32::consts::TAU * s / spacing + 2.0 * pw).sin();
    h -= 0.0022 * 0.9 * slack * puck * (-(sd / 0.016) * (sd / 0.016)).exp();
    // broad soft folds over the panel
    h += 0.0012 * perlin3(u * 3.0, v * 3.0, 17.0 + seed, 84) * (1.0 - ridge);
    h
}

/// The cushions' cloth: the woven blue's mean (its yarns are under a millimetre: never resolved by a map), on the
/// tops its cover's folds and piping lit through the height's normal, faded out as the footprint passes them.
fn cloth(at: &SurfacePoint) -> Surface {
    // (the warp and weft yarns' mean with the weave's holes: cushion_fabric.osl's colours)
    let albedo = vec3f(0.016, 0.050, 0.18) * (0.5 * 0.86) + vec3f(0.035, 0.100, 0.31) * (0.47 * 0.86) + vec3f(0.003, 0.008, 0.030) * 0.03;
    let mut n = at.n;
    // (the islands of the deck the cushion is on: the aft deck's, or the foredeck's where its parameters say so)
    let islands = if at.params[1] > 0.5 { &fore_deck().islands } else { &aft_deck().islands };
    let id = at.params[0].round() as usize;
    if let Some(isl) = islands.get(id) {
        let fade = 1.0 - smooth(0.004, 0.012, at.footprint);
        if fade > 0.0 && n.y > 0.5 {
            let d = at.local - isl.middle;
            let (fu, fv) = (d.dot(isl.u), d.dot(isl.v));
            let e = 0.002;
            let seed = id as f32 * 3.1;
            let h0 = cover_height(fu, fv, isl.half, seed);
            let hu = (cover_height(fu + e, fv, isl.half, seed) - h0) / e;
            let hv = (cover_height(fu, fv + e, isl.half, seed) - h0) / e;
            // (the island's axes are the prototype's: turned into the map frame with the deck)
            let to_map = |v: Vec3f| at.axes[0] * v.x + at.axes[1] * v.y + at.axes[2] * v.z;
            let bent = n - to_map(isl.u) * (hu * fade) - to_map(isl.v) * (hv * fade);
            if bent.length() > 1.0e-6 {
                n = bent.normalize();
            }
        }
    }
    // (cloth has no gloss of its own: its fibres scatter, no sun's highlight)
    plain(albedo, n, 0.75, 0.0)
}
