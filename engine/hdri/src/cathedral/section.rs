//! The carved stone of a cathedral bay as signed distances (metres, negative in the stone): the clustered pier's plan,
//! its base and capital as that plan offset by height, the vaulting shafts with their rings and capitals, the arcade
//! arch cut across (its orders with rolls and hollows, or as plain square steps), the rib's keeled roll, the string
//! course, a small opening's moulded jambs, a window's reveal in moulded orders and the thin shafts standing on a
//! bay's wall.
//!
//! A moulding is a 2D section swept along a curve. Its section is read at (the distance from the curve in the curve's
//! plane, the distance from that plane): both are exact distances at right angles to each other, so the section's
//! distance is the 3D distance wherever the curve bends more slowly than the section is wide. The nave marches these
//! fields only inside each moulding's thin tube (nave.rs), so a roll is real stone in silhouette and costs nothing
//! where there is none.
//!
//! The sections are kept sharp where the stone is (plain min and max, no smooth blends): the dark lines of the hollows
//! are what make a moulding read.

/// A circle's signed distance.
#[inline]
pub fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt() - r
}

/// The corner region {x <= x0, y >= y0}: exact outside, the nearer face inside.
#[inline]
fn quarter(x: f32, y: f32, x0: f32, y0: f32) -> f32 {
    let (qx, qy) = (x - x0, y0 - y);
    let (mx, my) = (qx.max(0.0), qy.max(0.0));
    (mx * mx + my * my).sqrt() + qx.max(qy).min(0.0)
}

/// A box of half sizes (`hx`, `hy`) round (`cx`, `cy`).
#[inline]
fn rect(x: f32, y: f32, cx: f32, cy: f32, hx: f32, hy: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    let (mx, my) = (qx.max(0.0), qy.max(0.0));
    (mx * mx + my * my).sqrt() + qx.max(qy).min(0.0)
}

// ---------------------------------------------------------------------------------------------------------------------
// The clustered pier

/// The pier's core radius, its eight shafts (four on the axes, four on the diagonals: radius and the centre's distance
/// from the pier's axis), the octagonal plinth's apothem and the heights of its parts above the floor.
pub const CORE: f32 = 0.72;
const AXIS_R: f32 = 0.15;
const AXIS_AT: f32 = CORE + 0.4 * AXIS_R;
const DIAG_R: f32 = 0.11;
const DIAG_AT: f32 = CORE + 0.3 * DIAG_R;
pub const PLINTH: f32 = 1.10;
const PLINTH_TOP: f32 = 0.32;
const NECK: f32 = 6.32;
const BELL_TOP: f32 = 6.82;
/// The capital's top (the impost the arches spring from) and how far the abacus stands out from the cluster.
pub const IMPOST: f32 = 7.0;
const ABACUS: f32 = 0.30;
const PLINTH_CORNER: f32 = PLINTH * 1.0824;
const ABACUS_TIP: f32 = AXIS_AT + AXIS_R + ABACUS;
/// How far the pier reaches from its axis at most (the plinth's corner or the abacus round an axial shaft, whichever
/// is further), for its bounding cylinder.
pub const PIER_REACH: f32 = if PLINTH_CORNER > ABACUS_TIP { PLINTH_CORNER } else { ABACUS_TIP } + 0.01;

/// The pier's plan at waist height round its axis (x across the nave, z along it): the core and its shafts, the
/// hollows between them kept sharp. Eight-fold: the point is folded into the first eighth (no trigonometry).
pub fn pier_plan(x: f32, z: f32) -> f32 {
    let (mut a, mut b) = (x.abs(), z.abs());
    if b > a {
        std::mem::swap(&mut a, &mut b);
    }
    let len = (a * a + b * b).sqrt();
    let d = std::f32::consts::FRAC_1_SQRT_2 * DIAG_AT;
    (len - CORE).min(circle(a, b, AXIS_AT, 0.0, AXIS_R)).min(circle(a, b, d, d, DIAG_R))
}

/// An octagon of apothem `ap` round the origin (a close bound inside, exact on the faces).
fn octagon(x: f32, z: f32, ap: f32) -> f32 {
    let (a, b) = (x.abs(), z.abs());
    a.max(b).max((a + b) * std::f32::consts::FRAC_1_SQRT_2) - ap
}

/// The pier from the floor to the impost, round its axis: the octagonal plinth, the base (a torus over a hollow under
/// a smaller torus, each the plan offset out, so the base follows every shaft), the shafts, the necking, the bell
/// widening to the abacus. Above the impost only the vaulting shafts go on (`vaulting_shafts`).
pub fn pier(x: f32, y: f32, z: f32) -> f32 {
    let d2 = pier_plan(x, z);
    let mut f = if y < PLINTH_TOP + 0.4 {
        let plinth = octagon(x, z, PLINTH).max(y - PLINTH_TOP);
        // the base's section in (out from the plan, height)
        let lower = circle(d2, y, 0.07, 0.40, 0.08);
        let upper = circle(d2, y, 0.035, 0.60, 0.05);
        let scotia = circle(d2, y, 0.10, 0.51, 0.045);
        plinth.min(lower.min(upper).max(-scotia)).min(d2.max(PLINTH_TOP - y))
    } else if y < NECK - 0.06 {
        d2
    } else {
        let neck = circle(d2, y, 0.02, NECK, 0.045);
        // the bell: the cluster offset out as it rises, a concave curve (its slope up to about 1, so the distance
        // is divided by its Lipschitz bound)
        let t = ((y - (NECK + 0.04)) / (BELL_TOP - NECK - 0.04)).clamp(0.0, 1.0);
        let bell = (d2 - 0.24 * t * t) * 0.69;
        // the abacus, chamfered underneath
        let abacus = (d2 - ABACUS).max((d2 - ABACUS + (BELL_TOP + 0.06 - y)) * std::f32::consts::FRAC_1_SQRT_2).max(BELL_TOP - y);
        neck.min(bell.max(y - BELL_TOP)).min(abacus).min(d2.max(NECK - y))
    };
    f = f.max(-y).max(y - IMPOST);
    f
}

/// The thinner vaulting shafts beside the main one (centre across and along, radius) and how far their capitals'
/// abaci stand out from every shaft.
const SIDE_X: f32 = -0.74;
const SIDE_Z: f32 = 0.30;
const SIDE_R: f32 = 0.10;
const SHAFT_ABACUS: f32 = 0.12;
/// How far the vaulting shafts and their capitals reach from the pier's axis toward the nave and along the wall, for
/// their bounding box.
pub const SHAFT_REACH_X: f32 = AXIS_AT + AXIS_R + SHAFT_ABACUS + 0.02;
pub const SHAFT_REACH_Z: f32 = SIDE_Z + SIDE_R + SHAFT_ABACUS + 0.02;

/// The vaulting shafts on the pier's nave face (toward -x), from the floor to the vault's springing `spring`: the
/// cluster's nave shaft runs on up, with two thinner ones beside it from the impost for the diagonal ribs; rings
/// where the string courses `rings` pass and small capitals under the springing.
pub fn vaulting_shafts(x: f32, y: f32, z: f32, rings: &[f32], spring: f32) -> f32 {
    let main = circle(x, z, -AXIS_AT, 0.0, AXIS_R);
    let side = if y > IMPOST - 0.02 { circle(x, z.abs(), SIDE_X, SIDE_Z, SIDE_R) } else { 1.0e3 };
    let mut d = main.min(side);
    // rings: a roll round each shaft at a string course's height
    for &r in rings {
        if (y - r).abs() < 0.2 {
            d = d.min(circle(d, y, 0.0, r, 0.055));
        }
    }
    // the capitals under the springing: a necking and a bell to an abacus
    let top = spring - 0.5;
    if y > top - 0.08 {
        let t = ((y - top) / 0.32).clamp(0.0, 1.0);
        let bell = (d - 0.10 * t * t) * 0.8;
        let abacus = (d - SHAFT_ABACUS).max(spring - 0.12 - y);
        d = d.min(circle(d, y, 0.0, top, 0.035)).min(bell.max(y - (spring - 0.12))).min(abacus);
    }
    d.max(y - spring).max(-y)
}

// ---------------------------------------------------------------------------------------------------------------------
// The arcade arch

/// Each order of the arch steps out by this much in the wall's plane and toward the face across it; the wall is
/// twice `ARCH_FACE` thick.
pub const ORDER: f32 = 0.2;
pub const ARCH_FACE: f32 = 0.7;
/// How far out from the inner order's outline the mouldings reach (the hood mould's top), and how far in front of
/// the face the hood stands.
pub const ARCH_REACH: f32 = 0.86;
pub const HOOD_OUT: f32 = 0.12;
const ROLL: f32 = 0.075;

/// The arch's order faces across the wall: order 0 (the soffit, in the wall's middle) to order 2 (the face).
const FACES: [f32; 3] = [0.3, 0.5, ARCH_FACE];

/// The arcade arch cut across: `s` out from the inner order's outline in the wall's plane (negative in the opening),
/// `w` from the wall's middle plane toward a face (both faces alike). Three orders, each `ORDER` further out and
/// nearer the face, and a hood mould on the face over the outermost.
///
/// With `rolls` each order's arris is a roll (a three-quarter round) with a quirk beside it, a hollow is cut into
/// every inner corner, the soffit carries a fillet between two grooves and the hood is a roll with a hollow under
/// it; without, the orders are plain square steps and the hood a square label.
pub fn arch(s: f32, w: f32, rolls: bool) -> f32 {
    let w = w.abs();
    let mut d = 1.0e3f32;
    for (i, &fw) in FACES.iter().enumerate() {
        let si = ORDER * i as f32;
        let q = if rolls { quarter(w, s, fw - ROLL, si + ROLL) - ROLL } else { quarter(w, s, fw, si) };
        d = d.min(q);
    }
    if rolls {
        for (i, &fw) in FACES.iter().enumerate() {
            let si = ORDER * i as f32;
            // the quirk: a narrow groove on the soffit face just inside the roll
            d = d.max(-circle(w, s, fw - 2.0 * ROLL - 0.03, si, 0.028));
            // the hollow in the inner corner where the next order's soffit meets this order's face
            if i + 1 < FACES.len() {
                d = d.max(-circle(w, s, fw + 0.005, si + ORDER, 0.075));
            }
        }
        // the soffit's fillet between two grooves
        d = d.max(-circle(w, s, 0.09, 0.0, 0.03));
        // the hood: a roll on the face with a hollow under it
        let hood = circle(w, s, FACES[2] + 0.04, 0.70, 0.08).max(FACES[2] - 0.02 - w);
        d = d.min(hood).max(-circle(w, s, FACES[2] + 0.005, 0.585, 0.045));
    } else {
        d = d.min(rect(w, s, FACES[2] + 0.05, 0.70, 0.07, 0.09));
    }
    d
}

// ---------------------------------------------------------------------------------------------------------------------
// Ribs and string courses

/// How far a rib hangs under the web (its roll's lowest point) and its half width.
pub const RIB_HANG: f32 = 0.36;
pub const RIB_HALF: f32 = 0.16;

/// A rib cut across: `s` down from the web into the air, `w` across the rib. A keeled roll on a narrow body, a
/// smaller roll on each side with a hollow between it and the keel, the body running up into the web.
pub fn rib(s: f32, w: f32) -> f32 {
    let w = w.abs();
    let body = rect(w, s, 0.0, 0.0, 0.085, 0.27);
    let roll = circle(w, s, 0.0, 0.27, 0.085);
    let keel = rect(w, s, 0.0, 0.33, 0.018, 0.03);
    let side = circle(w, s, 0.115, 0.12, 0.045);
    let hollow = circle(w, s, 0.125, 0.215, 0.05);
    body.min(roll).min(keel).max(-hollow).min(side)
}

/// A string course cut across: `d` out from the wall's face, `h` up from the course's line. A roll with a hollow
/// under it, and a sloped top that throws the rain off.
pub fn string_course(d: f32, h: f32) -> f32 {
    let roll = circle(d, h, 0.075, 0.0, 0.07);
    let top = (d - 0.12).max((h - 0.05 - (0.12 - d)) * std::f32::consts::FRAC_1_SQRT_2).max(-0.02 - h).max(-0.05 - d);
    roll.min(top).max(-circle(d, h, 0.03, -0.085, 0.045)).max(-0.05 - d)
}

// ---------------------------------------------------------------------------------------------------------------------
// A small opening's jambs, a window's reveal and the shafts on a wall

/// How far each order of a small opening's jambs (the gallery's) steps in from the one in front of it, and back.
pub const JAMB_STEP: f32 = 0.06;
const JAMB_ROLL: f32 = 0.022;

/// A small opening's jambs and arch cut across: `s` out from the outline of its front order in the wall's plane
/// (negative in the opening), `e` into the wall from its face. Three orders, each `JAMB_STEP` further into the
/// opening and as much deeper, each arris a roll, a hollow cut into the corner behind each.
pub fn jamb(s: f32, e: f32) -> f32 {
    let mut d = 1.0e3f32;
    for i in 0..3 {
        let o = JAMB_STEP * i as f32;
        d = d.min(quarter(-e, s, -o - JAMB_ROLL, JAMB_ROLL - o) - JAMB_ROLL);
    }
    for i in 1..3 {
        let o = JAMB_STEP * i as f32;
        d = d.max(-circle(-e, s, -o, JAMB_STEP - o, 0.022));
    }
    d
}

/// A window's reveal cut across: `s` out from the window's outline (negative inside it), `e` in from the wall's
/// face. Three orders step in from the mouth at the face (`splay` out from the outline) to a third of it at the
/// tracery's front (`front` deep), each a third of the splay wide and a third of the front deep; each arris a roll
/// and a hollow in the corner behind it, so the jamb reads as a moulded frame of lines round the window.
pub fn reveal(s: f32, e: f32, splay: f32, front: f32) -> f32 {
    let (ds, de) = (splay / 3.0, front / 3.0);
    let r = (0.3 * ds).min(0.035);
    let mut d = 1.0e3f32;
    for i in 0..3 {
        let (si, ei) = (splay - ds * i as f32, de * i as f32);
        d = d.min(quarter(-e, s, -ei - r, si + r) - r);
    }
    for i in 1..3 {
        d = d.max(-circle(-e, s, -de * i as f32, splay - ds * (i - 1) as f32, 0.7 * r));
    }
    d
}

/// A thin shaft on a wall: its radius and how far its axis stands in front of the wall's face; how far it and its
/// capital reach from the face, with a margin (so a ray passing just in front of the abacus still enters its box and
/// is seen as a near miss), for its box.
pub const COL_R: f32 = 0.065;
pub const COL_AT: f32 = COL_R + 0.015;
pub const COL_REACH: f32 = COL_AT + COL_R + 0.09 + 0.02;

/// A thin shaft on a wall at `e` from the wall's face (negative in front of it), `y` up and `z` along the wall from
/// its axis: its square plinth seated on a string course at `seat` (down into the course's sloped top, so they meet),
/// its moulded base at `foot`, a ring where a string course passes at `ring` (a roll round the shaft standing proud of
/// the course), a small capital under `top`.
pub fn colonnette(e: f32, y: f32, z: f32, seat: f32, foot: f32, ring: f32, top: f32) -> f32 {
    let mut d = circle(e, z, -COL_AT, 0.0, COL_R);
    if y < foot + 0.3 {
        // the base: a torus over a smaller one, on a square plinth
        let plinth = rect(e, z, -COL_AT, 0.0, COL_R + 0.04, COL_R + 0.04).max(y - (foot + 0.08));
        d = d.min(circle(d, y, 0.02, foot + 0.12, 0.04)).min(circle(d, y, 0.0, foot + 0.2, 0.025)).min(plinth);
    }
    if (y - ring).abs() < 0.15 {
        d = d.min(circle(d, y, 0.0, ring, 0.035));
    }
    let neck = top - 0.3;
    if y > neck - 0.06 {
        let t = ((y - neck) / 0.22).clamp(0.0, 1.0);
        let bell = (d - 0.07 * t * t) * 0.85;
        let abacus = (d - 0.09).max(top - 0.08 - y);
        d = d.min(circle(d, y, 0.0, neck, 0.025)).min(bell.max(y - (top - 0.08))).min(abacus);
    }
    d.max(y - top).max(seat - y)
}
