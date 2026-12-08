//! The seats and people at an eye seated in the crowd (round 4 U3: Krakow's rows within a few metres are real
//! seats and people, not cards). Past `NEAR_FIGURES_M` a seat and its person are the card turned to the eye
//! (`stadium_seats::cards`), which is exact for their outline there; nearer the eye sees round them: the pan from
//! above, the backrest's shell, a person's shoulders, neck and the back of the head. Each is a small distance field
//! in the seat's own frame (x along the row, y up from the tread, z toward the pitch: the way the person faces),
//! posed once per stadium from the person's own hashes (the card's person: the same coat, hair and hat), marched
//! along the ray inside its box, its edge's coverage from the closest approach over the texel's footprint, lit by its
//! seat's light cube through the field's normal with the field's own occlusion.

use super::noise::{hash01, value3};
use super::stadium_light::{cube_e, Cube};
use super::stadium_seats::{look, Kit, Layers, Look, Person, Row, Seat};

/// Seats nearer the eye than this (from the eye to the seat's chest height) are drawn as figures, farther ones as
/// cards: decided once per seat (`NearSet::skip`), so a person is wholly one or the other whatever the look.
pub(crate) const NEAR_FIGURES_M: f32 = 6.5;
/// The least box a figure is marched in, in the seat's frame (the seat and its shell); each figure's own box grows
/// to hold its posed body (`Body::bounds`).
const BOX_LO: [f32; 3] = [-0.42, -0.02, -0.42];
const BOX_HI: [f32; 3] = [0.42, 1.95, 0.66];

fn hh(seed: u32, k: i32) -> f32 {
    hash01(seed as i32, k, 3, 11)
}

#[derive(Clone, Copy, Debug)]
struct Cap {
    a: [f32; 3],
    b: [f32; 3],
    r: f32,
    mat: u8,
}

/// A posed person: limbs as capsules, the torso a rounded box along the spine, the head an ellipsoid.
#[derive(Clone, Debug)]
struct Body {
    caps: [Cap; 14],
    /// The torso: its centre, half extents and rounding, and its frame (the spine's up and forward).
    t_c: [f32; 3],
    t_h: [f32; 3],
    t_up: [f32; 3],
    t_fw: [f32; 3],
    head_c: [f32; 3],
    head_r: [f32; 3],
    /// The head's turn (its face's way in x z).
    head_turn: f32,
    shoes: [[f32; 3]; 2],
    shoe_h: [f32; 3],
    hood: bool,
    /// The scarf round the neck's foot: its centre and colours.
    scarf: Option<([f32; 3], [f32; 3], [f32; 3])>,
    look: Look,
    seed: u32,
    puffer: bool,
    gloss: f32,
    hairline: f32,
    /// The hair's thickness over the cranium (0 under a hood; under a cap or a beanie, cut at the hat's band; bald but
    /// for the horseshoe `bald`).
    hair_t: f32,
    bald: bool,
    /// The spine's foot (the pelvis), the shoulders' half breadth and height up the spine, how far the person leans
    /// forward (radians; back when negative), seated or not: the coat's tension map's frame (`coat_h`).
    pelvis: [f32; 3],
    shw: f32,
    sh_up: f32,
    lean: f32,
    seated: bool,
    /// A puffer's channel spacing up the spine and its phase.
    band: f32,
    band_ph: f32,
}

/// One seat near the eye with its person.
#[derive(Clone, Debug)]
pub(crate) struct Figure {
    pub seat: usize,
    stand: usize,
    /// Its light at the chest less the lamps over it (`NearSet::light`).
    cube: Cube,
    o: [f32; 3],
    ex: [f32; 2],
    ez: [f32; 2],
    col: [f32; 3],
    folded: bool,
    cond: u8,
    body: Option<Body>,
    /// The box it is marched in (seat frame): the seat's and its body's.
    lo: [f32; 3],
    hi: [f32; 3],
}

// --- distance functions -------------------------------------------------------------------------------------------

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    mul(a, 1.0 / len(a).max(1.0e-9))
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn capsule(p: [f32; 3], c: &Cap) -> f32 {
    let (pa, ba) = (sub(p, c.a), sub(c.b, c.a));
    let t = (dot(pa, ba) / dot(ba, ba).max(1.0e-9)).clamp(0.0, 1.0);
    len(sub(pa, mul(ba, t))) - c.r
}

fn rbox(q: [f32; 3], h: [f32; 3], r: f32) -> f32 {
    let d = [q[0].abs() - h[0] + r, q[1].abs() - h[1] + r, q[2].abs() - h[2] + r];
    len([d[0].max(0.0), d[1].max(0.0), d[2].max(0.0)]) + d[0].max(d[1]).max(d[2]).min(0.0) - r
}

/// An ellipsoid's distance (the usual bound: exact on the surface, a little short off it).
fn ellipsoid(q: [f32; 3], r: [f32; 3]) -> f32 {
    let k0 = len([q[0] / r[0], q[1] / r[1], q[2] / r[2]]);
    let k1 = len([q[0] / (r[0] * r[0]), q[1] / (r[1] * r[1]), q[2] / (r[2] * r[2])]);
    if k1 < 1.0e-9 {
        return -r[0].min(r[1]).min(r[2]);
    }
    k0 * (k0 - 1.0) / k1
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

/// Materials.
const SHELL: u8 = 0;
const FRAME: u8 = 1;
const COAT: u8 = 2;
const TROUSERS: u8 = 3;
const SHOE: u8 = 4;
const SKIN: u8 = 5;
const HEAD: u8 = 6;
const SCARF: u8 = 7;
const HAIR: u8 = 8;

impl Figure {
    /// The seat: its shell (backrest bent round the sitter and tilted back, the pan, or the pan folded up) and its
    /// bracket; a missing seat leaves the bracket's stubs.
    fn seat_d(&self, p: [f32; 3]) -> (f32, u8) {
        let frame = {
            let q = sub(p, [0.0, 0.20, -0.16]);
            rbox(q, [0.17, 0.20, 0.025], 0.012)
        };
        if self.cond == 1 {
            let q = [p[0].abs() - 0.17, p[1] - 0.36, p[2] + 0.16];
            return (rbox(q, [0.02, 0.05, 0.03], 0.005).min(frame), FRAME);
        }
        // the backrest: a shell 2 cm thick, bent round x by 0.55 x^2, tilted back 12 degrees about its foot
        let (bh, bc) = if self.cond == 2 { (0.07, 0.55) } else { (0.19, 0.67) };
        let (s, c) = (0.21f32.sin(), 0.21f32.cos());
        let (y0, z0) = (p[1] - 0.47, p[2] + 0.19 - 0.55 * p[0] * p[0]);
        let (yr, zr) = (c * y0 - s * z0, s * y0 + c * z0);
        let back = rbox([p[0], yr + 0.47 - bc, zr], [0.215, bh, 0.016], 0.014) * 0.85;
        let pan = if self.folded {
            rbox(sub(p, [0.0, 0.62, -0.135]), [0.205, 0.19, 0.018], 0.015)
        } else {
            // dished: its sides a little higher
            let q = sub(p, [0.0, 0.445 + 0.25 * p[0] * p[0], 0.03]);
            rbox(q, [0.21, 0.02, 0.20], 0.016) * 0.9
        };
        let shell = back.min(pan);
        if shell < frame { (shell, SHELL) } else { (frame, FRAME) }
    }

    fn body_d(b: &Body, p: [f32; 3]) -> (f32, u8) {
        let (mut d, mut m) = (f32::INFINITY, COAT);
        for c in &b.caps {
            let dc = capsule(p, c);
            if dc < d {
                d = dc;
                m = c.mat;
            }
        }
        // the torso in its frame, blended into the shoulders and arms' tops
        let q = sub(p, b.t_c);
        let side = cross(b.t_up, b.t_fw);
        let ql = [dot(q, side), dot(q, b.t_up), dot(q, b.t_fw)];
        // (its edges rounded as a trunk's section is: the top's corners under the sloping shoulders)
        let dt = rbox(ql, b.t_h, 0.10);
        if dt < d {
            m = COAT;
        }
        d = smin(dt, d, 0.04);
        for sh in &b.shoes {
            let ds = rbox(sub(p, *sh), b.shoe_h, 0.03);
            if ds < d {
                d = ds;
                m = SHOE;
            }
        }
        if let Some((sc, _, _)) = b.scarf {
            let ds = ellipsoid(sub(p, sc), [0.105, 0.05, 0.095]);
            if ds < d {
                d = ds;
                m = SCARF;
            }
        }
        if b.hood {
            let hc = add(b.caps[8].a, [0.0, 0.05, -0.08]);
            let dh = ellipsoid(sub(p, hc), [0.14, 0.085, 0.09]);
            if dh < d {
                d = dh;
                m = COAT;
            }
        }
        let (dh, mh) = head_d(b, p);
        if dh < d {
            d = dh;
            m = mh;
        }
        (d, m)
    }

    fn dist(&self, p: [f32; 3]) -> (f32, u8) {
        let (ds, ms) = self.seat_d(p);
        match &self.body {
            Some(b) => {
                let (db, mb) = Figure::body_d(b, p);
                if db < ds { (db, mb) } else { (ds, ms) }
            }
            None => (ds, ms),
        }
    }

    fn normal(&self, p: [f32; 3], e: f32) -> [f32; 3] {
        let k = [[1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, 1.0f32]];
        let mut n = [0.0f32; 3];
        for v in &k {
            let d = self.dist(add(p, mul(*v, e))).0;
            n = add(n, mul(*v, d));
        }
        norm(n)
    }
}

/// A point in a head's own frame: turned with the head, from its centre (x across, y up, z toward the face).
fn head_frame(b: &Body, p: [f32; 3]) -> [f32; 3] {
    let q = sub(p, b.head_c);
    let (st, ct) = b.head_turn.sin_cos();
    [ct * q[0] - st * q[2], q[1], st * q[0] + ct * q[2]]
}

/// A head (an adult's proportions: the cranium deepest at its back and widest over the ears, the jaw narrower and
/// lower, the ears on its sides) and its hair as a shell over the cranium cut at the hairline (low at the nape, up
/// round the ears, at the person's own height on the brow; a bald head keeps a horseshoe low round its back). What
/// was an ellipsoid painted with a hairline: from behind and above, the head's outline, its ears and the hair's edge
/// on the nape are the field's own, lit through its normal.
fn head_d(b: &Body, p: [f32; 3]) -> (f32, u8) {
    let q = head_frame(b, p);
    let r = b.head_r;
    // (far from the head, the distance to a sphere round all of it, hair and ears: a bound the march may step by;
    // the head's own parts and the hair's noise only near it, where they matter. Past 10 cm only: the bound falls
    // short of the head's sides by up to 6 cm, and the occlusion's probe 7 cm off a surface must read the field
    // itself, or the bound darkens the head)
    let bound = len(q) - (r[0].max(r[1]).max(r[2]) * 1.12 + b.hair_t * 1.35 + 0.02);
    if bound > 0.10 {
        return (bound, HEAD);
    }
    let cran_c = [0.0, 0.10 * r[1], -0.06 * r[2]];
    let cran_r = [r[0] * 1.06, r[1] * 0.80, r[2] * 1.00];
    let cran = ellipsoid(sub(q, cran_c), cran_r);
    let jaw = ellipsoid(sub(q, [0.0, -0.40 * r[1], 0.22 * r[2]]), [r[0] * 0.80, r[1] * 0.58, r[2] * 0.74]);
    let mut skull = smin(cran, jaw, 0.022);
    for sg in [-1.0f32, 1.0] {
        let ear = ellipsoid(sub(q, [sg * r[0] * 0.98, -0.10 * r[1], -0.05 * r[2]]), [0.010, 0.030, 0.019]);
        skull = smin(skull, ear, 0.005);
    }
    if b.hair_t <= 0.0 {
        return (skull, HEAD);
    }
    let (hy, hz) = ((q[1] - cran_c[1]) / cran_r[1], (q[2] - cran_c[2]) / cran_r[2]);
    let hx = q[0] / cran_r[0];
    // (the hair's thickness swells a little over the head, its edge on the nape and round the ears uneven; short hair
    // from behind is a smooth mass: lumps of 2 cm read as curls)
    let clump = 0.9 + 0.2 * value3(hx * 2.0, hy * 2.0, hz * 2.0, b.seed + 31);
    // (under a cap or a beanie the hair shows below its band only, up to where the material's hat is whole (its line
    // in the head's units, here in the cranium's), so no skin shows between the hair and the hat; pressed under the
    // band, it thins toward it to a fifth, so the cut is no lit ledge round the hat's foot)
    let hat_line = if b.look.cap {
        Some((0.335 - 0.10) / 0.80)
    } else if b.look.beanie {
        Some((0.155 - 0.10) / 0.80)
    } else {
        None
    };
    let press = hat_line.map_or(1.0, |line| 0.2 + 0.8 * super::stadium_seats::smooth(line, line - 0.45, hy));
    let t = b.hair_t * clump * press;
    let shell = ellipsoid(sub(q, cran_c), [cran_r[0] + t, cran_r[1] + t, cran_r[2] + t]);
    let ragged = 0.07 * (value3(hx * 14.0, hy * 3.0, hz * 14.0, b.seed + 32) - 0.5);
    let cut = if b.bald {
        // the horseshoe: low round the back and sides, none on the crown or the brow
        ((hy + 0.05) * cran_r[1]).max((-0.62 - hy) * cran_r[1]).max((hz - 0.25) * cran_r[2])
    } else {
        // the hairline: low at the nape, up over the ears, the person's own on the brow
        let line = -0.62 + (b.hairline + 0.62) * super::stadium_seats::smooth(-0.5, 0.7, hz);
        let ears = 0.45 * super::stadium_seats::smooth(0.55, 0.85, hx.abs()) * super::stadium_seats::smooth(-0.6, 0.0, hz) * super::stadium_seats::smooth(0.7, 0.2, hz);
        (line + ears + ragged - hy) * cran_r[1]
    };
    let cut = match hat_line {
        Some(line) => cut.max((hy - line - 0.3 * ragged) * cran_r[1]),
        None => cut,
    };
    let hair = shell.max(cut);
    if hair < skull { (hair, HAIR) } else { (skull, HEAD) }
}

/// A coat's fold height (metres, out along its normal) at `p` (seat frame), from one tension map (the owner's fabric
/// recipe): the coat hangs from the shoulders, the pull points, and its drape folds fan down from each toward the
/// waist (noise in each fan's polar frame, the arc's length across, about 6 cm apart, stretched along the pull and
/// warped, a crease profile; weighed by the inverse square of the distance, taut at the shoulder); seated, the coat is
/// pushed up from the seat and bunches in folds across the small of the back, more as the person leans back; a
/// sleeve crumples in rings round the bent elbow; a puffer's channels run round the body up the spine, each puffed
/// its own amount, the stitch lines between them pinched in. All of it height: the light shows it.
fn coat_h(b: &Body, p: [f32; 3]) -> f32 {
    let n3 = |x: f32, y: f32, z: f32, k: u32| 2.0 * value3(x, y, z, b.seed.wrapping_add(k)) - 1.0;
    let side = cross(b.t_up, b.t_fw);
    let q = sub(p, b.pelvis);
    let (x, y, z) = (dot(q, side), dot(q, b.t_up), dot(q, b.t_fw));
    let crease = |v: f32| 0.35 * (1.0 - (2.0 * v - 1.0).abs()) + 0.65 * v - 0.5;
    // the sleeves: the nearer arm's elbow
    let mut h = 0.0f32;
    let mut sleeve = 0.0f32;
    for j in 0..2 {
        let (sh, el, hand) = (b.caps[4 + j].a, b.caps[4 + j].b, b.caps[6 + j].b);
        let de = len(sub(p, el));
        let on = capsule(p, &b.caps[4 + j]).min(capsule(p, &b.caps[6 + j]));
        if on < 0.03 {
            let k = super::stadium_seats::smooth(0.20, 0.03, de);
            let ax = norm(sub(hand, sh));
            let a = dot(sub(p, el), ax);
            let around = (dot(sub(p, el), cross(ax, [0.0, 1.0, 0.0])) / 0.06).atan2(dot(sub(p, el), [0.0, 1.0, 0.0]) / 0.06);
            let v = 0.5 + 0.5 * n3(a / 0.022, around * 1.3, j as f32 * 5.0, 40);
            sleeve = sleeve.max(k);
            h += 0.020 * k * crease(v);
        }
    }
    // the drape from the shoulders
    let (warp_x, warp_y) = (0.03 * n3(x * 6.0, y * 6.0, z * 6.0, 41), 0.03 * n3(x * 6.0 + 7.0, y * 6.0, z * 6.0, 42));
    let (xw, yw) = (x + warp_x, y + warp_y);
    let (mut fan, mut wsum) = (0.0f32, 0.0f32);
    for (j, sg) in [-1.0f32, 1.0].into_iter().enumerate() {
        let (da, db) = (sg * (xw - sg * b.shw * 0.8), b.sh_up - yw);
        let r = (da * da + db * db).sqrt().max(0.02);
        // (toward the waist's middle below: the fan's way)
        let th = da.atan2(db) - (-b.shw * 0.6).atan2(b.sh_up);
        let v = 0.5 + 0.5 * n3(r * 2.5, r * th / 0.03, j as f32 * 3.0 + z * 4.0, 43 + j as u32);
        let amp = super::stadium_seats::smooth(0.04, 0.30, r) * (1.0 - super::stadium_seats::smooth(0.6, 1.3, th.abs()));
        let w = 1.0 / (r * r);
        fan += w * amp * crease(v);
        wsum += w;
    }
    h += 0.020 * fan / wsum * (1.0 - sleeve);
    // seated: the coat bunched across the small of the back
    if b.seated {
        let k = (1.0 - super::stadium_seats::smooth(0.06, 0.26, yw)) * super::stadium_seats::smooth(0.3, -0.15, b.lean) * (1.0 - sleeve);
        if k > 0.0 {
            let v = 0.5 + 0.5 * n3(xw / 0.10, yw / 0.022, z * 3.0, 44);
            h += 0.018 * k * crease(v);
        }
    }
    // a puffer's channels round the body
    if b.puffer {
        let f = y / b.band + b.band_ph;
        let ch = f.floor();
        let puff = 0.8 + 0.4 * hh(b.seed, 60 + ch as i32);
        let fr = f - ch;
        h += 0.011 * puff * ((std::f32::consts::PI * fr).sin().max(0.0).sqrt() - 0.6) * (1.0 - sleeve);
    }
    h
}

impl Body {
    /// The posed body's bounds in the seat's frame: each part's own (a capsule's ends and radius, the torso's box as
    /// turned, the head, the shoes, the scarf, the hood) and a margin for the blend's bulge (`smin`'s k / 4) and the
    /// march's last step.
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut take = |c: [f32; 3], e: [f32; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k] - e[k]);
                hi[k] = hi[k].max(c[k] + e[k]);
            }
        };
        for c in &self.caps {
            take(c.a, [c.r; 3]);
            take(c.b, [c.r; 3]);
        }
        let side = cross(self.t_up, self.t_fw);
        take(self.t_c, [0, 1, 2].map(|k| side[k].abs() * self.t_h[0] + self.t_up[k].abs() * self.t_h[1] + self.t_fw[k].abs() * self.t_h[2]));
        take(self.head_c, self.head_r.map(|v| v * 1.12 + self.hair_t + 0.02));
        for sh in &self.shoes {
            take(*sh, self.shoe_h);
        }
        if let Some((sc, _, _)) = self.scarf {
            take(sc, [0.105, 0.05, 0.095]);
        }
        if self.hood {
            take(add(self.caps[8].a, [0.0, 0.05, -0.08]), [0.14, 0.085, 0.09]);
        }
        let m = 0.02;
        (lo.map(|v| v - m), hi.map(|v| v + m))
    }
}

/// A person posed in their seat from their own hashes: seated leaning forward or back, the arms on the lap, crossed,
/// in pockets or a hand at the chin, the knees apart or together; standing straight with the seat folded.
fn pose(p: &Person, kit: &Kit) -> Body {
    let hs = p.seed;
    let lk = look(p, kit);
    let s = p.scale;
    let fat = 1.0 + 0.35 * super::stadium_seats::smooth(0.62, 1.0, hash01(hs as i32, 19, 0, 7));
    let off = (hh(hs, 1) - 0.5) * 0.08;
    let (hip_y, hip_z) = if p.standing { (0.93 * s, -0.10) } else { (0.53, -0.08) };
    let fwd = if p.standing { 0.03 + 0.06 * hh(hs, 2) } else { -0.10 + 0.45 * hh(hs, 2) };
    let lat = (hh(hs, 3) - 0.5) * 0.14;
    let up = norm([lat.sin(), fwd.cos() * lat.cos(), fwd.sin()]);
    let fw = norm(cross([1.0, 0.0, 0.0], up));
    let fw = if fw[2] < 0.0 { mul(fw, -1.0) } else { fw };
    let pelvis = [off, hip_y + 0.04, hip_z];
    // (proportions of their own beside the height `s` and the build `fat`: the shoulders' breadth (about +-4 % as
    // adults' biacromial breadth spreads), the trunk's length and the neck's)
    let broad = 0.92 + 0.16 * hh(hs, 30);
    let trunk = 0.95 + 0.10 * hh(hs, 31);
    let t_h = [0.165 * fat * broad.sqrt() * s, 0.235 * trunk * s, 0.10 * fat * s];
    let t_c = add(pelvis, mul(up, 0.25 * trunk * s));
    let sh_up = 0.50 * trunk * s;
    let sh_c = add(pelvis, mul(up, sh_up));
    let shw = 0.185 * fat * broad * s;
    let neck_a = add(sh_c, mul(up, 0.03 * s));
    let neck_b = add(sh_c, mul(up, (0.09 + 0.04 * hh(hs, 32)) * s));
    let head_c = add(add(neck_b, mul(up, 0.10 * s)), mul(fw, 0.015));
    let hsz = s * (0.94 + 0.12 * hh(hs, 4));
    let head_r = [0.072 * hsz, 0.101 * hsz, 0.091 * hsz];
    let spread = 0.02 + 0.10 * hh(hs, 5);
    let arm_r = 0.052 * s * fat.sqrt();
    let leg_r = 0.078 * s * fat.sqrt();
    let mut caps = [Cap { a: [0.0; 3], b: [0.0; 3], r: 0.0, mat: COAT }; 14];
    let (knee, ankle): ([[f32; 3]; 2], [[f32; 3]; 2]) = if p.standing {
        let k = [-1.0f32, 1.0].map(|sg| [off + sg * 0.10 * s, 0.50 * s, -0.06]);
        let a = [-1.0f32, 1.0].map(|sg| [off + sg * 0.11 * s, 0.08, -0.04]);
        (k, a)
    } else {
        let kz = 0.34 * s + 0.04 * hh(hs, 6);
        let k = [-1.0f32, 1.0].map(|sg| [off + sg * (0.10 * s + spread), hip_y + 0.03, kz]);
        let a = [-1.0f32, 1.0].map(|sg| [off + sg * (0.11 * s + spread * 0.7), 0.085, (kz - 0.02 - 0.08 * hh(hs, 7)).min(0.33)]);
        (k, a)
    };
    for (j, sg) in [-1.0f32, 1.0].into_iter().enumerate() {
        let hip = [off + sg * 0.095 * s, hip_y, hip_z + 0.02];
        caps[j] = Cap { a: hip, b: knee[j], r: leg_r, mat: TROUSERS };
        caps[2 + j] = Cap { a: knee[j], b: ankle[j], r: 0.058 * s, mat: TROUSERS };
    }
    // the arms: shoulder, elbow, hand
    let pose = hh(hs, 8);
    // (a team's fan on their feet with the arms up, or one up and a scarf held at the chest: the card's same person,
    // `stadium_seats::person`)
    let raise = p.standing && p.team > 0 && hash01(hs as i32, 71, 0, 7) < 0.12;
    let one_low = hash01(hs as i32, 29, 0, 7) < 0.4;
    let lap = |sg: f32| [off + sg * 0.11 * s, hip_y + 0.10, if p.standing { 0.02 } else { 0.22 * s }];
    for (j, sg) in [-1.0f32, 1.0].into_iter().enumerate() {
        let shoulder = add(add(sh_c, [sg * shw, 0.0, 0.0]), mul(up, -0.03 * s));
        let (elbow, hand) = if raise && !(one_low && sg > 0.0) {
            let e = add(shoulder, [sg * 0.10, 0.22 * s, 0.04]);
            (e, add(e, [sg * (0.03 + 0.06 * hh(hs, 17 + j as i32)), 0.27 * s, 0.02]))
        } else if raise {
            let e = add(shoulder, [sg * 0.05, -0.22 * s, 0.10]);
            (e, add(sh_c, [sg * 0.05, -0.10 * s, 0.17 * fat * s]))
        } else if p.standing {
            let e = add(shoulder, [sg * 0.04, -0.28 * s, 0.03]);
            (e, add(e, [sg * 0.01, -0.25 * s, 0.06 + 0.10 * hh(hs, 9 + j as i32)]))
        } else if pose < 0.30 {
            // crossed over the chest
            let e = add(shoulder, [sg * 0.03, -0.27 * s, 0.07]);
            (e, add(add(sh_c, mul(up, -0.20 * s)), [-sg * 0.11 * s, 0.0, 0.13 * fat * s]))
        } else if pose < 0.40 && sg > 0.0 {
            // the elbow on the knee, the hand at the chin
            let e = add(knee[j], [-0.02, 0.06, -0.02]);
            (e, add(head_c, [0.0, -0.10 * hsz, 0.09 * hsz]))
        } else if pose < 0.60 {
            // in the coat's pockets
            let e = add(shoulder, [sg * 0.07, -0.26 * s, -0.01]);
            (e, add(pelvis, [sg * 0.15 * s, 0.10, 0.07]))
        } else {
            let e = add(shoulder, [sg * 0.04, -0.27 * s, 0.05]);
            (e, lap(sg))
        };
        caps[4 + j] = Cap { a: shoulder, b: elbow, r: arm_r, mat: COAT };
        caps[6 + j] = Cap { a: elbow, b: hand, r: arm_r * 0.88, mat: COAT };
        let hand_tip = add(hand, mul(norm(sub(hand, elbow)), 0.05 * s));
        caps[9 + j] = Cap { a: hand, b: hand_tip, r: 0.038 * s, mat: if hh(hs, 12) < 0.25 { SHOE } else { SKIN } };
    }
    caps[8] = Cap { a: neck_a, b: neck_b, r: 0.052 * s, mat: SKIN };
    // the shoulders' line: from the neck's foot down to each shoulder, about 20 degrees (a horizontal bar across them
    // read as a box's square top from above)
    for (j, sg) in [(11usize, -1.0f32), (13, 1.0)] {
        caps[j] = Cap { a: add(sh_c, mul(up, 0.035 * s)), b: add(add(sh_c, [sg * shw * 0.9, 0.0, 0.0]), mul(up, -0.035 * s)), r: 0.072 * s * fat.sqrt(), mat: COAT };
    }
    // the collar round the neck's foot
    caps[12] = Cap { a: add(sh_c, [-0.06 * s, 0.02, -0.02]), b: add(sh_c, [0.06 * s, 0.02, -0.02]), r: 0.065 * s, mat: COAT };
    let shoes = [0, 1].map(|j| add(ankle[j], [0.0, -0.03, 0.07]));
    let hair_style = hh(hs, 13);
    let scarf = (p.scarf > 0).then(|| {
        let (a, b) = if p.scarf < 2 { (kit.home, kit.home2) } else { (kit.away, kit.away2) };
        (add(sh_c, mul(up, 0.04 * s)), a, b)
    });
    let puffer = hh(hs, 14) < 0.45;
    let gloss = if hh(hs, 15) < 0.12 { 0.35 } else if puffer { 0.10 } else { 0.03 };
    // the hair's thickness by its style: cropped, short, full (none under a hood; under a cap or a beanie pressed flat,
    // no more than short, showing below the hat's band at the nape and round the ears; a bald head's horseshoe is
    // cropped)
    let hair_t = if lk.hood {
        0.0
    } else if (lk.beanie || lk.cap) && !lk.bald {
        if hair_style < 0.35 {
            0.004
        } else {
            0.007
        }
    } else if lk.bald {
        0.003
    } else if hair_style < 0.35 {
        0.004
    } else if hair_style < 0.8 {
        0.009
    } else {
        0.018
    };
    Body {
        caps,
        t_c,
        t_h,
        t_up: up,
        t_fw: fw,
        head_c,
        head_r,
        head_turn: p.turn * 0.45 + (hh(hs, 16) - 0.5) * 0.4,
        shoes,
        shoe_h: [0.045 * s, 0.035, 0.11 * s],
        hood: lk.hood,
        scarf,
        look: lk,
        seed: hs,
        puffer,
        gloss,
        hairline: 0.10 + 0.35 * hair_style,
        hair_t,
        bald: lk.bald,
        pelvis,
        shw,
        sh_up,
        lean: fwd,
        seated: !p.standing,
        band: 0.085 + 0.05 * hh(hs, 33),
        band_ph: hh(hs, 34),
    }
}

/// The figures near an eye seated in a stand, and which of them each direction from the eye can meet: a grid over
/// azimuth and elevation (`BINS` degrees) of the figures' boxes as the eye sees them.
#[derive(Clone, Debug, Default)]
pub(crate) struct NearSet {
    figs: Vec<Figure>,
    bins: Vec<Vec<u32>>,
    /// The seats the cards leave out, a bit per seat: the figures' and the eye's own (empty for an eye elsewhere).
    skip: Vec<u64>,
}

const BINS: f32 = 2.0;
const NAZ: usize = (360.0 / BINS) as usize;
const NEL: usize = (180.0 / BINS) as usize;

fn bin_of(d: [f32; 3]) -> (usize, usize) {
    let az = d[2].atan2(d[0]).to_degrees() + 180.0;
    let el = d[1].clamp(-1.0, 1.0).asin().to_degrees() + 90.0;
    (((az / BINS) as usize).min(NAZ - 1), ((el / BINS) as usize).min(NEL - 1))
}

impl NearSet {
    /// Each figure's light less its roof's lamps, from its seat.
    pub fn light(&mut self, cube: &dyn Fn(usize) -> Cube) {
        for f in &mut self.figs {
            f.cube = cube(f.seat);
        }
    }

    /// The seats the cards leave out (`stadium_seats::cards`).
    pub fn skip(&self) -> &[u64] {
        &self.skip
    }

    fn new(eye: [f32; 3], figs: Vec<Figure>, skip: Vec<u64>) -> NearSet {
        let mut bins = vec![Vec::new(); NAZ * NEL];
        for (i, f) in figs.iter().enumerate() {
            // the box's corners from the eye, in angle about the direction to its middle
            let corners: Vec<[f32; 3]> = (0..8)
                .map(|c| {
                    let l = [if c & 1 == 0 { f.lo[0] } else { f.hi[0] }, if c & 2 == 0 { f.lo[1] } else { f.hi[1] }, if c & 4 == 0 { f.lo[2] } else { f.hi[2] }];
                    let w = [f.o[0] + l[0] * f.ex[0] + l[2] * f.ez[0], f.o[1] + l[1], f.o[2] + l[0] * f.ex[1] + l[2] * f.ez[1]];
                    sub(w, eye)
                })
                .collect();
            let mid = norm(corners.iter().fold([0.0; 3], |a, c| add(a, *c)));
            let az0 = mid[2].atan2(mid[0]).to_degrees();
            let (mut a_lo, mut a_hi, mut e_lo, mut e_hi) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
            let mut inside = false;
            for c in &corners {
                let l = len(*c);
                if l < 0.05 {
                    inside = true;
                }
                let u = mul(*c, 1.0 / l.max(1.0e-6));
                let mut da = u[2].atan2(u[0]).to_degrees() - az0;
                da -= 360.0 * (da / 360.0).round();
                let el = u[1].clamp(-1.0, 1.0).asin().to_degrees();
                a_lo = a_lo.min(da);
                a_hi = a_hi.max(da);
                e_lo = e_lo.min(el);
                e_hi = e_hi.max(el);
            }
            // (an eye inside the box, or nearly, may meet it from anywhere; a box's middle between corners bulges a
            // little past their angles: a bin's margin)
            let l = [0, 1, 2].map(|k| (eye[k] - f.o[k]).abs());
            inside |= l[0] < 0.7 && l[2] < 0.7 && eye[1] > f.o[1] - 0.1 && eye[1] < f.o[1] + 2.0;
            let (a_lo, a_hi, e_lo, e_hi) = if inside || a_hi - a_lo > 170.0 { (-180.0, 180.0, -90.0, 90.0) } else { (a_lo - BINS, a_hi + BINS, e_lo - BINS, e_hi + BINS) };
            let ea = (((e_lo + 90.0) / BINS).floor().max(0.0) as usize).min(NEL - 1);
            let eb = (((e_hi + 90.0) / BINS).floor().max(0.0) as usize).min(NEL - 1);
            let na = (((a_hi - a_lo) / BINS).ceil() as usize + 1).min(NAZ);
            for j in 0..na {
                let az = az0 + a_lo + j as f32 * BINS + 180.0;
                let ia = ((az.rem_euclid(360.0) / BINS) as usize).min(NAZ - 1);
                for ie in ea..=eb {
                    let cell = &mut bins[ia * NEL + ie];
                    if cell.last() != Some(&(i as u32)) {
                        cell.push(i as u32);
                    }
                }
            }
        }
        NearSet { figs, bins, skip }
    }
}

/// Whether the cards leave seat `k` out (a figure's, or the eye's own).
pub(crate) fn skipped(skip: &[u64], k: usize) -> bool {
    skip.get(k >> 6).is_some_and(|w| (w >> (k & 63)) & 1 != 0)
}

/// The figures of the seats within reach of an eye seated in a stand (none for an eye elsewhere): each seat whose
/// chest height lies within `NEAR_FIGURES_M` of the eye, decided once for the seat, so the cards leave exactly these
/// out and a person is never half figure, half card across the looks that meet them.
pub(crate) fn figures(eye: [f32; 3], near: f32, rows: &[Row], seats: &[Seat], people: &[Option<Person>], kit: &Kit) -> NearSet {
    let mut out = Vec::new();
    if !(near > 0.0) {
        return NearSet::default();
    }
    let mut skip = vec![0u64; seats.len().div_ceil(64)];
    for row in rows {
        for k in row.first..row.first + row.n {
            let s = &seats[k];
            let v = sub(s.c, eye);
            if len([v[0], v[1] + 0.8, v[2]]) > near {
                continue;
            }
            skip[k >> 6] |= 1 << (k & 63);
            // (the eye's own seat is where it sits: neither a figure nor a card)
            if (v[0] * v[0] + v[2] * v[2]).sqrt() < 0.35 && v[1].abs() < 1.6 {
                continue;
            }
            let person = people[k];
            let folded = s.tipup && person.is_none_or(|p| p.standing);
            let body = person.as_ref().map(|p| pose(p, kit));
            let (mut lo, mut hi) = (BOX_LO, BOX_HI);
            if let Some((bl, bh)) = body.as_ref().map(Body::bounds) {
                lo = [0, 1, 2].map(|j| lo[j].min(bl[j]));
                hi = [0, 1, 2].map(|j| hi[j].max(bh[j]));
            }
            out.push(Figure { seat: k, stand: s.stand as usize, cube: [[0.0; 3]; 6], o: s.c, ex: row.eu, ez: [-row.ew[0], -row.ew[1]], col: s.col, folded, cond: s.cond, body, lo, hi });
        }
    }
    NearSet::new(eye, out, skip)
}

/// The texture of a material at a point of a figure (seat frame) and its normal's bump: (albedo, normal, gloss).
fn material(f: &Figure, m: u8, p: [f32; 3], n: [f32; 3], foot: f32) -> ([f32; 3], [f32; 3], f32) {
    let fine = |x: f32, y: f32, z: f32, k: u32| 2.0 * value3(x, y, z, k) - 1.0;
    // detail fades as its scale nears the footprint
    let lod = |scale: f32| 1.0 - super::stadium_seats::smooth(0.3 * scale, 1.2 * scale, foot);
    match (m, &f.body) {
        (SHELL, _) => {
            let g = 1.0 + 0.06 * fine(p[0] * 30.0, p[1] * 30.0, p[2] * 30.0, 5) * lod(0.03);
            (mul(f.col, g), n, 0.12)
        }
        (FRAME, _) => ([0.05, 0.05, 0.055], n, 0.05),
        (SHOE, Some(_)) => ([0.03, 0.03, 0.032], n, 0.10),
        (TROUSERS, Some(b)) => {
            let g = 1.0 + 0.10 * fine(p[0] * 60.0, p[1] * 25.0, p[2] * 60.0, b.seed) * lod(0.02);
            (mul(b.look.trousers, g), n, 0.03)
        }
        (SCARF, Some(b)) => {
            let (_, a, c2) = b.scarf.unwrap_or(([0.0; 3], b.look.coat, b.look.coat));
            let bars = super::stadium_seats::smooth(-0.3, 0.3, (p[0] * 70.0).sin()) * lod(0.02);
            (mix(a, c2, bars), n, 0.02)
        }
        (COAT, Some(b)) => {
            // the folds' normal from the height's slope along the surface (`coat_h`: the coat's tension map), faded as
            // the footprint nears the folds' size (about 6 cm); the cloth's colour is its own
            let k = lod(0.03);
            if k <= 0.0 {
                return (b.look.coat, n, b.gloss);
            }
            let e = 0.004;
            let g = [0, 1, 2].map(|a| {
                let mut dp = [0.0f32; 3];
                dp[a] = e;
                (coat_h(b, add(p, dp)) - coat_h(b, sub(p, dp))) / (2.0 * e)
            });
            let gt = sub(g, mul(n, dot(g, n)));
            (b.look.coat, norm(sub(n, mul(gt, k))), b.gloss)
        }
        (SKIN, Some(b)) => (mul(b.look.skin, 0.95), n, 0.05),
        (HAIR, Some(b)) => {
            // strands from the crown down and back: their light along the strands (a sheen on the crown from the lamps
            // overhead), a little tone by strand
            let q = head_frame(b, p);
            let (hx, hy, hz) = (q[0] / b.head_r[0], q[1] / b.head_r[1], q[2] / b.head_r[2]);
            let strands = 0.85 + 0.30 * (value3(hx * 9.0, hy * 38.0, hz * 9.0, b.seed) - 0.5) * lod(0.004) + 0.15 * lod(0.003) * (value3(hx * 25.0, hy * 90.0, hz * 25.0, b.seed + 1) - 0.5);
            let hair = mul(b.look.hair, strands * (1.0 + 0.6 * super::stadium_seats::smooth(0.35, 0.95, n[1])));
            (hair, n, 0.08)
        }
        (HEAD, Some(b)) => {
            // the skin (the hair is its own field); a hat, a cap or a hood painted on the cranium
            let q = head_frame(b, p);
            let (hx, hy, hz) = (q[0] / b.head_r[0], q[1] / b.head_r[1], q[2] / b.head_r[2]);
            let lk = &b.look;
            let face = super::stadium_seats::smooth(-0.15, 0.25, hz) * super::stadium_seats::smooth(0.85, 0.6, hx.abs());
            let mut c = mul(lk.skin, 1.0 - 0.25 * super::stadium_seats::smooth(0.0, -0.8, hy) * face);
            let cover = if lk.beanie {
                Some((lk.hat, super::stadium_seats::smooth(0.09, 0.15, hy)))
            } else if lk.cap {
                Some((lk.hat, super::stadium_seats::smooth(0.27, 0.33, hy)))
            } else if lk.hood {
                Some((mul(lk.coat, 1.05), super::stadium_seats::smooth(0.15, -0.05, face)))
            } else {
                None
            };
            if let Some((cc, k)) = cover {
                let knit = if lk.beanie { 0.85 + 0.3 * (0.5 + 0.5 * (hx * 60.0).sin()) * lod(0.006) } else { 1.0 };
                c = mix(c, mul(cc, knit), k);
            }
            (c, n, if lk.bald { 0.10 } else { 0.06 })
        }
        _ => ([0.1, 0.1, 0.1], n, 0.0),
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// The figures along a ray (stadium frame, `d` unit) up to `tmax`, into `layers`: each marched in its box, its
/// coverage from the closest approach over the texel's footprint.
#[allow(clippy::too_many_arguments)]
pub(crate) fn trace(o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, near: &NearSet, lamps: &dyn Fn(usize, [f32; 3], [f32; 3]) -> [f32; 3], layers: &mut Layers) {
    let pi = std::f32::consts::PI;
    if near.figs.is_empty() {
        return;
    }
    let (ia, ie) = bin_of(d);
    for &i in &near.bins[ia * NEL + ie] {
        let f = &near.figs[i as usize];
        // the ray in the seat's frame
        let v = sub(o, f.o);
        let ol = [v[0] * f.ex[0] + v[2] * f.ex[1], v[1], v[0] * f.ez[0] + v[2] * f.ez[1]];
        let dl = [d[0] * f.ex[0] + d[2] * f.ex[1], d[1], d[0] * f.ez[0] + d[2] * f.ez[1]];
        let (mut tn, mut tf) = (0.0f32, tmax);
        for k in 0..3 {
            if dl[k].abs() < 1.0e-9 {
                if ol[k] < f.lo[k] || ol[k] > f.hi[k] {
                    tf = -1.0;
                }
                continue;
            }
            let (a, b) = ((f.lo[k] - ol[k]) / dl[k], (f.hi[k] - ol[k]) / dl[k]);
            tn = tn.max(a.min(b));
            tf = tf.min(a.max(b));
        }
        if !(tf > tn) {
            continue;
        }
        // march: the cone's radius at t is half the footprint; the step at least `least` of it. A ray grazing a
        // surface steps little; past 64 steps its least step grows by a seventh a step, so it still crosses the whole
        // box (what lies behind the graze is met, never left out because the steps ran out)
        let mut t = tn;
        let (mut best, mut best_t) = (f32::INFINITY, tn);
        let mut hit = false;
        let (mut least, mut steps) = (0.4f32, 0u32);
        loop {
            let p = add(ol, mul(dl, t));
            let (dd, _) = f.dist(p);
            let r = (0.5 * foot * t).max(2.0e-4);
            let q = dd / r;
            if q < best {
                best = q;
                best_t = t;
            }
            if dd < 0.1 * r {
                hit = true;
                break;
            }
            t += dd.max(least * r) * 0.8;
            if t > tf {
                break;
            }
            steps += 1;
            if steps >= 64 {
                least *= 1.15;
            }
        }
        let cover = if hit { 1.0 } else { (1.0 - best).clamp(0.0, 1.0) };
        if cover <= 0.002 {
            continue;
        }
        let p = add(ol, mul(dl, best_t));
        let (_, m) = f.dist(p);
        let r = (0.5 * foot * best_t).max(2.0e-4);
        let n = f.normal(p, r.max(1.5e-3));
        let (alb, nb, gloss) = material(f, m, p, n, foot * best_t);
        // the field's own occlusion, and the tread's under the seat
        let ao_d = f.dist(add(p, mul(nb, 0.07))).0;
        let mut ao = (0.35 + 0.65 * (ao_d / 0.07).clamp(0.0, 1.0)) * (0.55 + 0.45 * super::stadium_seats::smooth(0.0, 0.40, p[1]));
        // (a coat's fold valley sees less of the light round it than its ridge)
        if let (COAT, Some(b)) = (m, &f.body) {
            let k = 1.0 - super::stadium_seats::smooth(0.009, 0.036, foot * best_t);
            ao *= 1.0 - 0.25 * k * (0.5 - coat_h(b, p) / 0.02).clamp(0.0, 1.0);
        }
        let to_s = |w: [f32; 3]| [w[0] * f.ex[0] + w[2] * f.ez[0], w[1], w[0] * f.ex[1] + w[2] * f.ez[1]];
        let ns = to_s(nb);
        let cube = &f.cube;
        let pw = add(f.o, to_s(p));
        let e = add(cube_e(cube, ns), lamps(f.stand, pw, ns));
        // a sheen: the light from the mirror direction, by a Schlick share
        let dn = dot(dl, nb);
        let refl = sub(dl, mul(nb, 2.0 * dn));
        let rs = to_s(refl);
        let es = add(cube_e(cube, rs), lamps(f.stand, pw, rs));
        let fres = 0.04 + 0.96 * (1.0 - (-dn).clamp(0.0, 1.0)).powi(5);
        let c = [0, 1, 2].map(|ch| (alb[ch] * e[ch] * ao + gloss * fres * es[ch] * ao.sqrt()) / pi);
        layers.push(best_t, c, cover);
    }
}
