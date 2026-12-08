//! The room's surface materials (`RoomParams::floor_material`, `wall_material`, `ceiling_material`): procedural, in
//! metres on the surface's own plane (`u` across, `v` along: on the floor and the ceiling x and z, on a wall along it
//! and up from the floor), seen at a footprint `foot` (m: what one texel of the map covers there).
//!
//! Each material is a pattern round the surface's own colour (`RoomParams::floor`, `wall`, `ceiling`): its mean over
//! any area larger than its pattern is that colour, so the room's bounce (its mean albedo) and the colour controls keep
//! meaning what they did, and None (no material) is the flat colour itself. Each gives an albedo and, for the floor's
//! mirror, a factor on its gloss and a roughness added (joints, grain and grime mirror less).
//!
//! Every detail is band-limited: a feature of wavelength `lam` fades into its own mean as the footprint passes a
//! quarter to a half of it (`lod`), so a surface far off or at a grazing angle is its mean and never shimmers. The
//! relief shows as what it does to the albedo (a recessed joint's shade, a bevel's dark line), not through the
//! normal: the room's light on a plane is one smooth grid (`room.rs`, plan P3), which a tilted normal would have to
//! sum again per texel. Only the floor's mirror takes a laid unit's slope (`Surface::tilt`): one reflected ray a texel,
//! turned about the unit's own face.
//!
//! Wear (`RoomParams::wear`, 0 new to 1 well used) lays the room's own geometry over it (`Weather`): grime and dust
//! gather where the floor meets a wall, a grime band and kick marks run along a wall's foot, and the materials age in
//! their own way (paint peels, plaster takes stains and leaks from the ceiling's seam, brick keeps remnants of plaster,
//! a concrete floor takes oil and repairs).
//!
//! The techniques follow the references the owner pointed to (a survey of material add-ons: a tile
//! coordinate core with a random per element and a texture read at an offset per element, Voronoi edge distance for
//! terrazzo's angular chips, masks from the distance to a seam with a wandering radius, FBM thresholded into patches
//! with a lip), written our own way; the look targets are photographs of real walls and floors.
use crate::noise::hash3_u32;
use crate::patterns::{
    curtain, edge, fbm, from_holes, gl, gn, grunge, h01, hang, kick_marks, leak_columns, lod, mix3, mul3, over, runs, seam_grime, skirting_band, smooth,
    water_stain, wet_stain,
};
use makepad_draw::*;

/// What a surface of the room can be made of (`ROOM_MATERIAL_NAMES` after "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomMaterial {
    /// Paint on plaster: a roller's stipple, a trowel's long undulation, touch-up patches; with wear stains, leaks
    /// from the ceiling's seam and peeling paint.
    Plaster,
    /// Bare brick in running bond: every brick its own tone and hue, lighter recessed mortar, worn and chipped edges;
    /// with wear remnants of plaster and a pale bloom of salts low on the wall.
    Brick,
    /// Brick under paint (the surface's colour): the bond shows through as shade in the joints and a little per
    /// brick; with wear the paint peels off to the brick.
    PaintedBrick,
    /// Concrete cast against plywood: panel seams, tie holes, bug holes, the pour's mottle and streaks.
    FormConcrete,
    /// A ground and sealed concrete floor: mottle at three scales, cut aggregate, cloudy burnish, hairline cracks, saw
    /// joints every 4 m; with wear oil stains and patched repairs.
    PolishedConcrete,
    /// Terrazzo: angular chips of marble in two sizes, white, grey, black and rose, in a binder of the surface's colour.
    Terrazzo,
    /// A painted floor (epoxy): even colour, satin, with scuffs, fine scratches and rubber marks.
    Epoxy,
    /// Long lacquered planks: staggered boards each its own tone and hue, flat-sawn grain, pores, bevelled edges.
    Planks,
    /// Oak blocks in a 90 degree herringbone, 7 x 42 cm.
    Herringbone,
    /// Oak boards in a chevron: mitred ends meeting on straight centre lines, 9 cm boards in 60 cm columns.
    Chevron,
    /// Basket weave: squares of three slats, turned a quarter between neighbours.
    BasketWeave,
    /// Profiled steel sheet (a shed's or a hangar's cladding): a trapezoidal profile 20 cm apart across u, its ribs
    /// running along v (up a wall, round a vault), sheets 1 m wide and 6 m long with their lapped ends, each its own
    /// tone and a few replaced; with wear streaks along the ribs and rust at the laps.
    Corrugated,
    /// A roof's concrete pavers on pedestals, 60 cm square with open joints of their own widths (some opened, some
    /// choked with grit), every one a little off level and about one in four rocked on its pedestals (a few
    /// millimetres proud or sunk, tilted, askew; its face mirrors off the deck's), some laid crooked, some corners
    /// chipped, after rain the sunk ones holding water; with wear lichen, grime, moss in some joints and a replaced
    /// paver now and then.
    Pavers,
    /// Stone slabs laid in courses of their own widths (travertine, an old terrace): wide dark joints, pits and bedding
    /// streaks, about one in four sunk, proud or askew, some chipped or cracked, some older; with wear grime and green.
    StoneSlabs,
    /// A car park deck's in-situ concrete, power floated: a fine sand grain, the float's cloudy passes, the pour's
    /// bays meeting at sealed joints that wander a little, hairline cracks; with wear patched repairs and grime.
    DeckConcrete,
}

impl RoomMaterial {
    /// The material a name of `ROOM_MATERIAL_NAMES` stands for; None for "none" or a name it does not know.
    pub fn from_name(name: &str) -> Option<RoomMaterial> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "plaster" => RoomMaterial::Plaster,
            "brick" => RoomMaterial::Brick,
            "painted_brick" => RoomMaterial::PaintedBrick,
            "form_concrete" => RoomMaterial::FormConcrete,
            "polished_concrete" => RoomMaterial::PolishedConcrete,
            "terrazzo" => RoomMaterial::Terrazzo,
            "epoxy" => RoomMaterial::Epoxy,
            "planks" => RoomMaterial::Planks,
            "herringbone" => RoomMaterial::Herringbone,
            "chevron" => RoomMaterial::Chevron,
            "basket_weave" => RoomMaterial::BasketWeave,
            "corrugated" => RoomMaterial::Corrugated,
            "pavers" => RoomMaterial::Pavers,
            "stone_slabs" => RoomMaterial::StoneSlabs,
            "deck_concrete" => RoomMaterial::DeckConcrete,
            _ => return None,
        })
    }

    /// Its gloss and roughness change from point to point (a floor's mirror reads them).
    fn wood(self) -> bool {
        matches!(self, RoomMaterial::Planks | RoomMaterial::Herringbone | RoomMaterial::Chevron | RoomMaterial::BasketWeave)
    }
}

/// One point of a surface: its albedo, a factor on the floor's gloss (mean about 1) and roughness added to it, the
/// share of it in pits that hold water after rain (a stone's voids: `Room::radiance` fills them on a wet roof), and the
/// slope of a laid unit's face off the floor's plane (its rise per metre along u and along v: a paver rocked on its
/// pedestals mirrors the sky and the lights a little off the deck's, the floor's light itself staying the plane's; on
/// a wall or a vault, a brick barrel's relief, `barrel_brick`, which the room lights through the normal it turns to),
/// and the share of it under a skin of rain (a sunk paver's: `Room::radiance` joins it to a wet roof's patches, a
/// film as theirs).
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub albedo: Vec3f,
    pub gloss: f32,
    pub roughness: f32,
    pub pits: f32,
    pub tilt: (f32, f32),
    pub skin: f32,
}

/// Which of the room's surfaces a point lies on, for its wear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Floor,
    Wall,
    Ceiling,
}

/// The room's geometry at a point, for wear: the surface, the distance to the nearest seam with a wall (m; on a
/// wall its height over the floor), on a wall the distance down from the ceiling (infinite on the floor and the
/// ceiling), and how worn the room is (0..1); the distance to the nearest open wall (a mouth, where rain and daylight
/// come in; infinite in a closed room), and for each wall its distance when open (infinite when closed) and the point's
/// place along its edge (m), for the leaks; how many of a cast wall's or vault's panels sit out of true (0..1,
/// `RoomParams::uneven_panels`: 0 all flush), and the camera's look at the point along the surface's u and v per unit
/// toward the surface (how wide a step's edge looks: its depth times that; 0 where unknown). It is the camera's look
/// also where a glossy floor mirrors the wall: there an underside would read as a top, but the steps are millimetres
/// in a blurred image. The panels' edges and shadows (`out_of_true`) are not taken out of the material's mean: they
/// darken a Road tunnel's wall by well under a hundredth.
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    pub side: Side,
    pub seam_m: f32,
    pub top_m: f32,
    pub amount: f32,
    pub open_m: f32,
    pub mouths: [(f32, f32); 4],
    pub uneven: f32,
    pub look: (f32, f32),
    /// The dew over a floor (`RoomParams::dew`, 0 dry to 1; 0 off the floor): `pavers` soak it unit by unit, any other
    /// floor darkens under it evenly but for its slow lows (`dew_on`).
    pub dew: f32,
    /// The rain still on a roof's floor (`RoomParams::puddles` under an open ceiling; 0 elsewhere): `pavers` sunk on
    /// their pedestals hold a skin of it, proud ones have shed it.
    pub rain: f32,
    /// On an arched room's vault and side walls (a barrel: `brick` there is `barrel_brick`), how far down from the
    /// crown the point lies along the lining (m: round the arc on the vault, on down a wall past the springing, which
    /// lies `springing_m` down) and which half of the barrel it is in (-1 west, +1 east): (fall, springing_m, side).
    /// None on every other surface.
    pub barrel: Option<(f32, f32, f32)>,
}

/// Standing water on a floor at (x, z) metres, seen at a footprint `foot` (`pooled` on a slab with no grid or joints):
/// (the share under water, the share damp). The slab's shallow hollows are FBM metres across, and the water fills them
/// from the lowest up as `amount` (0..1) rises: next to none at 0.1, about a fifth of the floor at 0.5, most of it at
/// 1. The concrete round the water is damp well up its slopes (a wet deck dries last in its hollows), so at 0.5 most
/// of the floor is damp and only its crowns are dry (`Room::radiance` mirrors the water, and gives the damp concrete a
/// dark sheen that streaks the lights).
#[cfg(test)]
pub fn puddles(x: f32, z: f32, foot: f32, amount: f32, seed: u32) -> (f32, f32) {
    pooled(x, z, foot, amount, seed, None)
}

/// How much slower the slab's lie (`pooled`) varies along z than across: its low spots are long along the deck.
const POOL_STRETCH: f32 = 0.6;

/// A deck slab's lie under its standing water (`pooled`): its column grid (the first column line's place across and
/// along, the bays across and along, m in the puddles' own frame) and its saw joints if it has any (their spacing, and
/// where a joint line lies across and along).
#[derive(Clone, Copy, Debug)]
pub struct SlabLie {
    pub columns: (f32, f32, f32, f32),
    pub joints: Option<(f32, f32, f32)>,
}

/// Standing water on a deck slab (`puddles`; round 4, the owner: puddles of natural shapes, never camouflage
/// blotches), pooled where a real slab holds it: a suspended deck sags between its columns, so its low spots lie
/// round the middles of the bays (`lie`'s grid; not in every one, as the slab's own slow unevenness, metres to a dozen
/// across and longer along the deck, lifts some bays and sinks others), the water's edge smooth with a little rag at
/// decimetres (a puddle's outline, never lace), and along stretches of the saw joints where their edges have settled a
/// narrow line of water or damp. Round each pool the damp concrete fades out over a soft ring (`DECK_DAMP_MARGIN`),
/// darkest at the water: a soft wet edge, never a hard blotch; the rest of the deck is dry. `lie` None: the slab's own
/// unevenness alone (no grid, no joints).
pub fn pooled(x: f32, z: f32, foot: f32, amount: f32, seed: u32, lie: Option<SlabLie>) -> (f32, f32) {
    if !(amount > 0.0) {
        return (0.0, 0.0);
    }
    // (the FBM's spread is about 0.2: the level runs from well under it to a little over its mean)
    // (the slab's own lie: long along z, as a deck laid to fall along its length; a rag at decimetres)
    let zl = POOL_STRETCH * z;
    let mut h = 0.75 * fbm(x, zl, 14.0, 2, foot, seed ^ 0x0051_7cc1) + 0.25 * fbm(x, zl, 4.0, 2, foot, seed) + 0.05 * fbm(x, z, 0.7, 2, foot, seed ^ 0x5bd1_e995);
    if let Some(SlabLie { columns: (cx, cz, bx, bz), joints }) = lie {
        // the sag: lowest mid-bay, none over the columns (a raised cosine each way, its mean taken out)
        let (sx, sz) = (0.5 - 0.5 * (std::f32::consts::TAU * (x - cx) / bx).cos(), 0.5 - 0.5 * (std::f32::consts::TAU * (z - cz) / bz).cos());
        h -= 0.22 * (sx * sz - 0.25);
        // the joints: a shallow trough along stretches of each, a few decimetres wide
        for (s, off, along, line) in joints.map(|(s, jx, jz)| [(s, x - jx, z, 0.0f32), (s, z - jz, x, 1000.0)]).into_iter().flatten() {
            let k = (off / s).round();
            let d = (off - k * s).abs();
            if d < 0.3 + foot {
                let depth = smooth(0.0, 0.4, gn(along / 6.0, (k + line) * 1.7, seed ^ 0x77));
                h -= 0.12 * depth * (1.0 - smooth(0.0, 0.3 + foot, d));
            }
        }
    }
    let level = 0.8 * (-0.55 + 0.84 * amount - 0.21 * amount * amount) - 0.02;
    let soft = 0.012 + 0.15 * foot;
    let water = smooth(level + soft, level - soft, h);
    // (a deck under its slab dries from its open floor in: damp only in a ring round each pool, its bays and aisles
    // mostly dry and light, round 4b; a slab with no lie keeps its wide damp)
    let margin = if lie.is_some() { DECK_DAMP_MARGIN } else { 0.6 };
    (water, smooth(level + margin, level - soft, h).max(water))
}

/// How far up a deck's slab (`pooled`, in its lie's units) the damp reaches over its pools' water: a soft ring a metre
/// or two wide round each pool (about a fifth of the floor damp or under water at the garage's puddles, against two
/// thirds with the wide margin, round 4b).
const DECK_DAMP_MARGIN: f32 = 0.15;

/// An open deck's wet patches after rain at (x, z) metres, seen at a footprint `foot`: (the share wet, how soaked that
/// share is: 0 at a patch's edge, where its film thins out, to 1 a little way in). A roof under the sky dries from its
/// crowns and its edges in: what stays wet are darker patches over the slab's hollows (the hollows `puddles` fills, at
/// the same `amount`), their edges ragged at decimetres and centimetres as a drying film's are, never a smooth blob's,
/// wet a little further up the slopes than `puddles`' water would stand. No water stands on it: a film, which
/// `Room::radiance` darkens and gives a sheen (the lights streak in it, the sky shows in it at a graze). `fall` lowers
/// the slab there (a deck laid to falls toward its drains: the water lies longest round them); 0 for a level slab.
pub fn wet_patches(x: f32, z: f32, foot: f32, amount: f32, seed: u32, fall: f32) -> (f32, f32) {
    if !(amount > 0.0) {
        return (0.0, 0.0);
    }
    let h = fbm(x, z, 5.0, 4, foot, seed) + 0.25 * fbm(x, z, 0.8, 2, foot, seed ^ 0x5bd1_e995) - fall;
    // (the drying edge's rag: lobes of three decimetres down to a few centimetres)
    let h = h + 0.09 * fbm(x, z, 0.3, 4, foot, seed ^ 0x27d4_eb2f);
    let level = -0.55 + 0.84 * amount - 0.21 * amount * amount;
    let soft = 0.008 + 0.15 * foot;
    let edge = level + 0.16;
    let wet = smooth(edge + soft, edge - soft, h);
    (wet, smooth(edge, edge - 0.1, h))
}

/// A parking deck's oil stains on its floor at (x, z) (m from the middle of its column grid, whose bays are `bay`
/// across and along), seen at a footprint `foot`: (the soaked core's share, the paler spread's, each weighted by how
/// fresh the stain is). The two aisles through the grid's middle hold no cars; every other bay holds three stalls
/// side by side along it, the cars standing across them nosed in from the aisle or backed in, and under about a third
/// of the stalls engines have dripped for years (1 to 1.4 m in from the bay's edge on the aisle's side under a car
/// backed in, 3.6 to 4 m under one nosed in, a little off the stall's middle; a bay further out is laid as the one by
/// the aisle, as a deck's lane runs along its column line there): a dark core 40 to 90 cm across, wicked out into a paler spread
/// two to three times as wide, its edge ragged; some drawn out along the stall by the tyres. A stain may reach over
/// into the aisle or the next stall, so the stalls round the point are each looked at.
/// Since round 4 (the owner: stains that read at a glance where cars stand) four stalls in five have one, each a dark
/// core 70 cm to 1.4 m across with drips round it and a soaked spread darkest at its tide line; and every stall
/// has been driven into for years: its two tyre tracks, dark rubber and grime 20 cm wide, run from a metre and a half
/// out in the aisle to where the wheels stop, darkest at the stall's mouth where the tyres turn. Since round 4b the two
/// aisles through the middle carry their lanes' wheel paths and drips as well (`aisle_wear`). (the soaked core's
/// share, the spread's, the tracks')
pub fn oil_stains(x: f32, z: f32, bay: (f32, f32), foot: f32, seed: u32) -> (f32, f32, f32) {
    let (bx, bz) = bay;
    let stall = bz / 3.0;
    let (ix, k) = ((x / bx + 0.5).floor(), ((z + 0.5 * bz) / stall).floor());
    let (mut soaked, mut wicked, mut tyres) = (0.0f32, 0.0f32, 0.0f32);
    for i in [ix - 1.0, ix, ix + 1.0] {
        // (the aisle: the middle bay across)
        if i == 0.0 {
            continue;
        }
        let s = i.signum();
        // the bay's edge on its aisle's side, and how far in from it the point lies (negative out in the aisle)
        let mouth = (i - 0.5 * s) * bx;
        let into = (x - mouth) * s;
        for k in [k - 1.0, k, k + 1.0] {
            // (the aisle along: the middle three stalls)
            if (k / 3.0).floor() == 0.0 {
                continue;
            }
            let h = hash3_u32(i as i32, k as i32, 5, seed);
            let mid = (k + 0.5) * stall - 0.5 * bz;
            tyres = tyres.max(tracks(x, z, into, z - mid - 0.15 * (2.0 * h01(h, 10) - 1.0), foot, h));
            if h01(h, 1) >= 0.8 {
                continue;
            }
            let inward = if h01(h, 2) < 0.5 { 1.0 } else { 3.6 } + 0.4 * h01(h, 9);
            let cx = mouth + inward * s;
            let cz = mid + 0.25 * (2.0 * h01(h, 3) - 1.0);
            let core = 0.35 + 0.35 * h01(h, 4);
            let spread = core * (1.6 + 0.6 * h01(h, 5));
            let smear = if h01(h, 6) < 0.4 { 1.5 + h01(h, 7) } else { 1.0 };
            let (dx, dz) = ((x - cx) / smear, z - cz);
            if let Some((s, k)) = deck_stain(x, z, dx, dz, core, spread, h, foot) {
                soaked = soaked.max(s);
                wicked = wicked.max(k);
            }
        }
    }
    let (drips, spread, paths) = aisle_wear(x, z, bay, foot, seed);
    (soaked.max(drips), wicked.max(spread), tyres.max(paths))
}

/// How far either side of an aisle's middle its two lanes run (one each way), and how far apart a car's wheels are.
const AISLE_LANE: f32 = 1.8;
const WHEEL_HALF: f32 = 0.775;

/// The wear in a parking deck's two aisles through the grid's middle (`oil_stains`; round 4b, the owner: tyre tracks
/// and drips that read at a glance from the aisle the eye stands in): each aisle has a lane each way, `AISLE_LANE` off
/// its middle, and the years' cars have laid down two dark wheel paths along each lane (rubber and grime, about half a
/// metre wide and soft-edged, wandering a little along it as the drivers' lines do) and dripped oil along its middle
/// (spots of 4 to 12 cm a metre or two apart, now and then a bigger one where cars queued). (the drips' cores, their
/// spread, the wheel paths)
fn aisle_wear(x: f32, z: f32, bay: (f32, f32), foot: f32, seed: u32) -> (f32, f32, f32) {
    let w = 0.5 * foot;
    let (mut drips, mut spread, mut paths) = (0.0f32, 0.0f32, 0.0f32);
    // (the aisle along z where |x| is under half a bay, the one along x where |z| is: across it `off`, along it `along`)
    for (off, along, half, line) in [(x, z, 0.5 * bay.0, 0u32), (z, x, 0.5 * bay.1, 1)] {
        if off.abs() > half {
            continue;
        }
        for (lane, s) in [(0u32, -1.0f32), (1, 1.0)] {
            let ls = seed ^ (0x6a09_e667u32.wrapping_mul(2 * line + lane + 1));
            // (the drivers' line drifts slowly along the lane)
            let middle = s * AISLE_LANE + 0.3 * gn(along / 7.0, 0.5, ls);
            let a = off - middle;
            // the wheel paths: no tyre's own crisp edge (thousands of cars, each on its own line), a soft band darkest
            // along its middle, faint grime either side
            let gap = (a.abs() - WHEEL_HALF).abs();
            let wide = 0.22 + 0.06 * gl(x, z, 1.5, foot, ls ^ 3);
            if gap < wide + 0.35 + w {
                let band = 0.8 * (1.0 - smooth(0.0, wide + w, gap)) + 0.3 * (1.0 - smooth(wide, wide + 0.35 + w, gap));
                let streak = 0.75 + 0.25 * smooth(-0.35, 0.35, gl(off * 3.0, along * 0.3, 0.3, foot, ls ^ 4));
                let patchy = 0.7 + 0.3 * smooth(-0.3, 0.3, gl(x, z, 3.0, foot, ls ^ 5));
                paths = paths.max(band.min(1.0) * streak * patchy);
            }
            // the drips along its middle: a cell every 1.4 m along, about half holding one
            let step = 1.4;
            if a.abs() < 0.6 + w {
                let c = (along / step).floor();
                for c in [c - 1.0, c, c + 1.0] {
                    let h = hash3_u32(c as i32, lane as i32, 11 + line as i32, seed);
                    if h01(h, 1) > 0.55 {
                        continue;
                    }
                    let big = h01(h, 2) < 0.12;
                    let core = if big { 0.2 + 0.15 * h01(h, 3) } else { 0.04 + 0.08 * h01(h, 3) };
                    let (cx, ca) = ((c + 0.2 + 0.6 * h01(h, 4)) * step, 0.3 * (2.0 * h01(h, 5) - 1.0));
                    // (a spot under the footprint keeps its share of it, never grows)
                    let k = (core / (core + w)).powi(2);
                    if let Some((s1, s2)) = stain(x, z, along - cx, a - ca, core, core * 1.8, h, foot) {
                        drips = drips.max(k * s1);
                        spread = spread.max(k * s2 * 0.7);
                    }
                }
            }
        }
    }
    (drips, spread, paths)
}

/// A stall's two tyre tracks at (x, z) on a deck (`oil_stains`), the point `into` metres in from the stall's mouth
/// (negative out in the aisle) and `across` metres off the stall's middle line, its hash `h`: the share of the track
/// there, weighted by how dark it is. A car's wheels 1.55 m apart, its tyres 20 cm wide; the rubber laid down where they
/// turn into the stall (its mouth and a metre and a half of the aisle in front of it) and thinning in to the stop, in
/// streaks along the track (each tyre's own, decimetres across), as the years' cars wandered a little across it.
fn tracks(x: f32, z: f32, into: f32, across: f32, foot: f32, h: u32) -> f32 {
    if !(into > -1.8 && into < 5.0) {
        return 0.0;
    }
    let w = 0.5 * foot;
    let gap = (across.abs() - 0.775).abs();
    let wide = 0.1 + 0.04 * gl(x, z, 1.5, foot, h ^ 3);
    if gap > wide + 0.15 + w {
        return 0.0;
    }
    // (the core of the track and a fainter grime either side, where other cars ran)
    let band = (1.0 - smooth(wide - 0.03 - w, wide + w, gap)) + 0.35 * (1.0 - smooth(wide, wide + 0.15 + w, gap));
    let along = smooth(-1.8, -0.2, into) * (1.0 - 0.6 * smooth(0.6, 4.6, into));
    // (streaks along the track: noise stretched along it, the point's x, ten times over its z)
    let streak = 0.55 + 0.45 * smooth(-0.35, 0.35, gl(x * 0.12, z, 0.06, foot, h ^ 4));
    (band.min(1.0) * along * streak) * (0.55 + 0.45 * h01(h, 11))
}

/// One oil stain on a parking deck (`oil_stains`), as `stain` but heavier: a darker blotched core, drips round it (five
/// spots of 2 to 6 cm within one and a half of its radii), and its spread wicked out darkest at its tide line, the
/// ring where the oil stopped. (the core's share, the spread's), each weighted by how fresh it is; None out of reach.
#[allow(clippy::too_many_arguments)]
fn deck_stain(x: f32, z: f32, dx: f32, dz: f32, core: f32, spread: f32, h: u32, foot: f32) -> Option<(f32, f32)> {
    let w = 0.5 * foot;
    let r2 = dx * dx + dz * dz;
    let reach = 1.5 * spread + w;
    if r2 > reach * reach {
        return None;
    }
    let rag = 1.0 + 0.25 * gl(x, z, 0.3, foot, h) + 0.1 * gl(x, z, 0.06, foot, h ^ 1);
    let d = r2.sqrt() / rag.max(0.3);
    let fresh = 0.6 + 0.4 * h01(h, 8);
    let blot = (1.0 - smooth(0.45 * core - w, core + w, d)) * (0.8 + 0.2 * gl(x, z, 0.1, foot, h ^ 2));
    let mut drip = 0.0f32;
    if d < 1.6 * core + w {
        for j in 0..5u32 {
            let hj = hash3_u32(j as i32, 0, 7, h);
            let a = std::f32::consts::TAU * h01(hj, 1);
            let r = core * (0.5 + h01(hj, 2));
            let size = 0.02 + 0.04 * h01(hj, 3);
            let (px, pz) = (dx - r * a.cos(), dz - r * a.sin());
            let e = (px * px + pz * pz).sqrt();
            // (a spot under the footprint keeps its share of it, never vanishes or grows)
            let k = (size / (size + w)).powi(2);
            drip = drip.max(k * (1.0 - smooth(size * 0.6, size + w, e)));
        }
    }
    let halo = 1.0 - smooth(0.3 * spread - w, spread + w, d);
    let tide = 1.0 - smooth(0.0, 0.2 + w, (d - 0.85 * spread).abs());
    Some((blot.max(0.9 * drip) * fresh, (0.75 * halo + 0.3 * tide).min(1.0) * fresh))
}

/// One oil stain at (x, z) on a floor, `(dx, dz)` off its middle (drawn out by the tyres where scaled down along the
/// stall), its soaked core `core` and its paler spread `spread` metres across (radius), its hash `h`, seen at a
/// footprint `foot`: (the core's share, the spread's), each weighted by how fresh it is; None out of its reach.
#[allow(clippy::too_many_arguments)]
pub fn stain(x: f32, z: f32, dx: f32, dz: f32, core: f32, spread: f32, h: u32, foot: f32) -> Option<(f32, f32)> {
    let w = 0.5 * foot;
    let r2 = dx * dx + dz * dz;
    let reach = 1.5 * spread + w;
    if r2 > reach * reach {
        return None;
    }
    // (the edge ragged at three decimetres and at a few centimetres, the core blotched)
    let rag = 1.0 + 0.25 * gl(x, z, 0.3, foot, h) + 0.1 * gl(x, z, 0.06, foot, h ^ 1);
    let d = r2.sqrt() / rag.max(0.3);
    let fresh = 0.45 + 0.55 * h01(h, 8);
    Some(((1.0 - smooth(0.5 * core - w, core + w, d)) * (0.8 + 0.2 * gl(x, z, 0.1, foot, h ^ 2)) * fresh, (1.0 - smooth(0.3 * spread - w, spread + w, d)) * fresh))
}

/// A car park deck's in-situ concrete, power floated (`RoomMaterial::DeckConcrete`), aging with `w`: (albedo, gloss
/// factor, roughness added). The paste's fine sand grain and its mottle at three scales; the float's passes as soft
/// cloudy patches a little darker and duller (never drawn rings); the pour's bays 6 m square meeting at sealed joints
/// 8 mm wide that wander a few centimetres; hairline cracks (Voronoi edges 2.5 m apart, warped, about half shown); with
/// wear patches of newer concrete in their own tone with a dark seam, and a dull grime.
fn deck_concrete(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (Vec3f, f32, f32) {
    // (the FBM's spread is about 0.2 and the noise's 0.3: the pour's tone some 8 % across metres, the paste's mottle 3 %
    // at half a metre, faint beside the grain)
    let mott = 0.25 * fbm(u, v, 8.0, 2, foot, seed ^ 2) + 0.25 * fbm(u, v, 2.5, 3, foot, seed) + 0.15 * fbm(u, v, 0.5, 3, foot, seed ^ 1);
    // (and its grain, most of it at one to three centimetres, what a 2048 map's texel resolves a few metres off: the
    // float's drag, dirt in the pores; the sand's millimetres for a finer map)
    let sand = 1.0
        + 0.15 * gl(u, v, 0.002, foot, seed ^ 3)
        + 0.12 * gl(u, v, 0.006, foot, seed ^ 4)
        + 0.22 * gl(u, v, 0.012, foot, seed ^ 15)
        + 0.2 * gl(u, v, 0.03, foot, seed ^ 13)
        + 0.12 * gl(u, v, 0.08, foot, seed ^ 14);
    let float = smooth(-0.25, 0.45, fbm(u + 3.0, v - 7.0, 1.1, 3, foot, seed ^ 5));
    // the pour's joints: a 6 m grid, each line wandering a few centimetres along its length; the grid laid from the
    // seed, its lines 2 to 4 m from the room's middle, so no two of them cross under the eye
    let (gu, gv) = (u + 2.0 + 2.0 * h01(seed, 30), v + 2.0 + 2.0 * h01(seed, 31));
    let ju = gu + 0.03 * gn(gv / 3.0, 0.5 * (gu / 6.0).round(), seed ^ 11);
    let jv = gv + 0.03 * gn(gu / 3.0, 7.5 + 0.5 * (gv / 6.0).round(), seed ^ 12);
    let jx = (ju / 6.0 - (ju / 6.0).round()).abs() * 6.0;
    let jz = (jv / 6.0 - (jv / 6.0).round()).abs() * 6.0;
    let jw = 0.004f32.max(0.5 * foot);
    let joint = (1.0 - smooth(0.0, jw, jx.min(jz))) * (0.004 / jw);
    // hairline cracks off the joints
    let wu = u + 0.08 * gn(u / 0.3, v / 0.3, seed ^ 7);
    let wv = v + 0.08 * gn(u / 0.3 + 3.0, v / 0.3, seed ^ 7);
    let (_, ce, _) = voronoi(wu / 2.5, wv / 2.5, seed ^ 8);
    let cw = (0.0008f32).max(0.5 * foot);
    let crack = (1.0 - smooth(0.0, cw, ce * 2.5)) * (0.0008 / cw) * smooth(0.0, 0.35, gn(u / 3.0, v / 3.0, seed ^ 9));
    let mut c = base * ((1.0 + mott) * sand * (1.0 - 0.07 * float + 0.07 * 0.35) * (1.0 - 0.6 * crack) * (1.0 - 0.75 * joint));
    let mut gloss = 1.0 - 0.15 * float - 0.8 * joint;
    let mut rough = 0.02 * float;
    if w.amount > 0.0 {
        let a = w.amount;
        let grime = smooth(0.1, 0.5, fbm(u, v, 2.0, 4, foot, seed ^ 20));
        c = c * (1.0 - 0.12 * a * grime);
        // repairs: patches of newer concrete in a 4 m grid laid from the seed, their own tone, a dark seam round them
        let (u, v) = (u + 4.0 * h01(seed, 32), v + 4.0 * h01(seed, 33));
        let (ri, rj) = ((u / 4.0).floor(), (v / 4.0).floor());
        let rh = hash3_u32(ri as i32, rj as i32, 23, seed);
        if h01(rh, 1) < 0.15 * a {
            let (x0, z0) = (ri * 4.0 + 0.4 + 1.6 * h01(rh, 2), rj * 4.0 + 0.4 + 1.6 * h01(rh, 3));
            let (x1, z1) = (x0 + 0.5 + 1.2 * h01(rh, 4), z0 + 0.4 + 1.0 * h01(rh, 5));
            let e = (u - x0).min(x1 - u).min(v - z0).min(z1 - v);
            let inside = 1.0 - edge(e, foot, 4.0, 0.9);
            let seam = (1.0 - smooth(0.0, (0.004f32).max(0.5 * foot), e.abs())) * (0.004 / (0.004f32).max(0.5 * foot));
            c = c * (1.0 + inside * 0.12 * (h01(rh, 6) - 0.35)) * (1.0 - 0.5 * seam);
            gloss -= 0.3 * inside;
            rough += 0.1 * inside;
        }
    }
    (c, gloss.max(0.0), rough)
}

fn luma(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

fn grey(l: f32) -> Vec3f {
    vec3f(l, l, l)
}

/// The nearest of jittered points, cells of 1, to (x, y): (its cell's offset from the point's cell, its place in that
/// frame, the squared distance to it, its hash).
fn nearest(x: f32, y: f32, seed: u32) -> ((i32, i32), (f32, f32), f32, u32, (i32, i32), (f32, f32)) {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - ix as f32, y - iy as f32);
    let (mut best, mut bx, mut by, mut bh, mut bc) = (1.0e9f32, 0.0, 0.0, 0u32, (0, 0));
    for j in -1..=1 {
        for i in -1..=1 {
            let (px, py, h) = site(ix, iy, i, j, seed);
            let d = (px - fx) * (px - fx) + (py - fy) * (py - fy);
            if d < best {
                best = d;
                bx = px;
                by = py;
                bh = h;
                bc = (i, j);
            }
        }
    }
    (bc, (bx, by), best, bh, (ix, iy), (fx, fy))
}

/// The jittered point of cell (ix + i, iy + j), in the frame of cell (ix, iy), and its hash.
fn site(ix: i32, iy: i32, i: i32, j: i32, seed: u32) -> (f32, f32, u32) {
    let h = hash3_u32(ix + i, iy + j, 7, seed);
    let ox = (h & 0xffff) as f32 / 65535.0;
    let oy = (h >> 16) as f32 / 65535.0;
    (i as f32 + 0.1 + 0.8 * ox, j as f32 + 0.1 + 0.8 * oy, h)
}

/// Voronoi of jittered points, cells of 1: the distance to the nearest point and that cell's hash (no edge).
fn voronoi_near(x: f32, y: f32, seed: u32) -> (f32, u32) {
    let (_, _, best, h, _, _) = nearest(x, y, seed);
    (best.sqrt(), h)
}

/// Voronoi of jittered points, cells of 1: (the distance to the nearest point, the distance to the nearest cell edge,
/// the nearest cell's hash). The edge is sought among the cells round the nearest point's (with points jittered
/// within 0.1..0.9 of their cells those hold every neighbour but in rare corners, where the edge is a little long).
fn voronoi(x: f32, y: f32, seed: u32) -> (f32, f32, u32) {
    let ((ci, cj), (bx, by), best, bh, (ix, iy), (fx, fy)) = nearest(x, y, seed);
    let mut edge = 1.0e9f32;
    for j in cj - 1..=cj + 1 {
        for i in ci - 1..=ci + 1 {
            let (px, py, _) = site(ix, iy, i, j, seed);
            let (dx, dy) = (px - bx, py - by);
            let l2 = dx * dx + dy * dy;
            if l2 < 1.0e-8 {
                continue;
            }
            let (mx, my) = (0.5 * (px + bx) - fx, 0.5 * (py + by) - fy);
            edge = edge.min((mx * dx + my * dy) / l2.sqrt());
        }
    }
    (best.sqrt(), edge, bh)
}

/// A large offset from a hash: a texture read at (u, v) plus it is a different part of it for every element.
fn offset(h: u32) -> (f32, f32) {
    (37.0 + 300.0 * h01(h, 91), -53.0 + 300.0 * h01(h, 92))
}

// ---------------------------------------------------------------------------------------------------------------------
// Wood

/// A board of wood seen at (a across it, b along it, both from its corner; m), its own hash `h`: the grain's albedo
/// factor (mean about 1). Flat-sawn: the rings cut by a plane slightly tilted to the log, so they show as arches
/// (cathedrals) down the board, wavering with the log; pores as fine dark streaks along it; broad figure.
fn grain(a: f32, b: f32, width: f32, h: u32, foot: f32) -> f32 {
    let ring = 0.0035 + 0.003 * h01(h, 1);
    // about a third of the boards are quarter-sawn: straight lines along the board
    let quarter = h01(h, 8) < 0.35;
    // the log's axis across the board and its depth under the face, drifting along the board
    let c = width * (0.2 + 0.6 * h01(h, 2)) + 0.02 * gn(b * 0.7, 3.0, h);
    let depth = 0.04 + 0.08 * h01(h, 3) + 0.03 * gn(b * 0.35 + 5.0, 1.0, h ^ 9) + b * 0.03 * (h01(h, 4) - 0.5);
    let r = if quarter {
        a + 0.004 * gn(a / 0.02, b / 0.4, h ^ 4)
    } else {
        ((a - c) * (a - c) * 6.0 + depth * depth).sqrt()
    } + 0.0015 * gl(a, b * 0.016, 0.004, foot, h ^ 3);
    let t = r / ring;
    let k = lod(ring, foot);
    // late wood: a darker band a third of each ring, its edge toward the bark sharp
    let f = t.fract();
    let late = smooth(0.55, 0.75, f) * (1.0 - smooth(0.92, 1.0, f));
    let mean_late = 0.31;
    let tone = 1.0 - 0.30 * (k * late + (1.0 - k) * mean_late) + 0.30 * mean_late;
    // pores: fine dark streaks along the board
    let kp = lod(0.0015, foot);
    let pore = if kp > 0.0 { smooth(0.55, 0.85, gn(a / 0.0007, b / 0.012, h ^ 77)) * kp } else { 0.0 };
    let pore_mean = 0.12;
    let tone = tone * (1.0 - 0.18 * (pore + (1.0 - kp) * pore_mean) + 0.18 * pore_mean);
    // figure: broad lighter and darker streaks along the board
    let figure = 1.0 + 0.10 * gl(a, b * 0.05, 0.03, foot, h ^ 5) + 0.06 * gl(a, b * 0.053, 0.08, foot, h ^ 6);
    tone * figure
}

/// The board under (u, v) of a floor laid as `m` (a wood): (across, along, its width, its length, its hash).
fn board(m: RoomMaterial, u: f32, v: f32, seed: u32) -> (f32, f32, f32, f32, u32) {
    match m {
        RoomMaterial::Planks => {
            let w = 0.19;
            let row = (u / w).floor();
            let rh = hash3_u32(row as i32, 0, 21, seed);
            let len = 1.2 + 1.0 * h01(rh, 1);
            let vv = v + len * h01(rh, 2);
            let bi = (vv / len).floor();
            (u - row * w, vv - bi * len, w, len, hash3_u32(row as i32, bi as i32, 22, seed))
        }
        RoomMaterial::Herringbone => herringbone(u, v, 0.07, 6.0, seed),
        RoomMaterial::Chevron => chevron(u, v, 0.6, 0.09, seed),
        _ => basket(u, v, 0.27, 3, seed),
    }
}

/// The herringbone block under (u, v): blocks `w` wide and `k` widths long, a 90 degree herringbone turned 45 degrees
/// (its zigzag running along v). The tiling's lattice is m (1, 1) + n (k, -k) in widths, each cell one block lying
/// along x at the lattice point and one standing along y beside it at (k, 1 - k): (across, along, width, length, hash).
fn herringbone(u: f32, v: f32, w: f32, k: f32, seed: u32) -> (f32, f32, f32, f32, u32) {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let (x, y) = ((u * s - v * s) / w, (u * s + v * s) / w);
    let m0 = ((x + y) * 0.5).floor();
    let n0 = ((x - y) / (2.0 * k)).floor();
    // (x + y) / 2 - m is in [0, (k + 2) / 2) in either block, so its lattice point's m is at most that far below m0
    let reach = ((k + 2.0) * 0.5).ceil() as i32 - 1;
    for dm in -reach..=0 {
        for dn in -1..=1 {
            let (m, n) = (m0 + dm as f32, n0 + dn as f32);
            let (ox, oy) = (m + n * k, m - n * k);
            // the block lying along x
            let (lx, ly) = (x - ox, y - oy);
            if (0.0..k).contains(&lx) && (0.0..1.0).contains(&ly) {
                return (ly * w, lx * w, w, k * w, hash3_u32(m as i32, n as i32, 23, seed));
            }
            // the block standing along y
            let (sx, sy) = (x - ox - k, y - oy - (1.0 - k));
            if (0.0..1.0).contains(&sx) && (0.0..k).contains(&sy) {
                return (sx * w, sy * w, w, k * w, hash3_u32(m as i32, n as i32, 24, seed));
            }
        }
    }
    (0.5 * w, 0.5 * k * w, w, k * w, 0)
}

/// The chevron board under (u, v): columns `col` wide along v, each of two halves of boards `w` wide at 45 degrees,
/// mitred where the halves meet on the column's centre line and at its edges: (across, along, width, length, hash).
fn chevron(u: f32, v: f32, col: f32, w: f32, seed: u32) -> (f32, f32, f32, f32, u32) {
    let ci = (u / col).floor();
    let x = u - ci * col;
    let half = 0.5 * col;
    let right = x > half;
    // the distance in from the column's edge (the board's along), the same on both halves, so they meet in a V
    let a = if right { col - x } else { x };
    let pitch = w * std::f32::consts::SQRT_2;
    let s = (v - a) / pitch;
    let bi = s.floor();
    let across = (s - bi) * w;
    let along = a * std::f32::consts::SQRT_2;
    let len = half * std::f32::consts::SQRT_2;
    // a mitred end is cut square to the column: the board's along runs to its end at the centre line and the edge
    (across, along, w, len, hash3_u32(ci as i32 * 2 + right as i32, bi as i32, 25, seed))
}

/// The basket-weave slat under (u, v): squares `sq` wide of `n` slats, turned a quarter between neighbours.
fn basket(u: f32, v: f32, sq: f32, n: u32, seed: u32) -> (f32, f32, f32, f32, u32) {
    let (i, j) = ((u / sq).floor(), (v / sq).floor());
    let (x, y) = (u - i * sq, v - j * sq);
    let turned = (i as i32 + j as i32).rem_euclid(2) == 1;
    let (across, along) = if turned { (y, x) } else { (x, y) };
    let w = sq / n as f32;
    let si = (across / w).floor();
    (across - si * w, along, w, sq, hash3_u32(i as i32 * 8 + si as i32, j as i32, 26, seed))
}

/// A wooden floor at (u, v): each board its own tone (much spread) and hue (little), its grain read at its own
/// offset, bevelled edges with a dark seam. (albedo factor, gloss factor, roughness added)
fn wood(m: RoomMaterial, base: Vec3f, u: f32, v: f32, foot: f32, seed: u32) -> (Vec3f, f32, f32) {
    let (a, b, w, l, h) = board(m, u, v, seed);
    let e = a.min(w - a).min(b).min(l - b);
    // the seams' share of a board's area at 1.5 mm each side: what a far floor takes for them
    let seam_mean = (0.0015 / w + 0.0015 / l).min(0.5);
    let bev = edge(e - 0.0015, foot, w, seam_mean);
    let kb = lod(w * 2.0, foot);
    let g = grain(a, b, w, h, foot);
    // each board its own tone and warmth (the boards' spread is the first thing a wooden floor shows)
    let t = 1.0 + kb * (0.36 * (h01(h, 9) - 0.5));
    let warm = kb * (h01(h, 10) - 0.5);
    let tone = t * (1.0 + 0.04 * fbm(u, v, 1.5, 2, foot, seed ^ 31));
    let bc = vec3f(base.x * (1.0 + 0.08 * warm), base.y * (1.0 + 0.01 * warm), base.z * (1.0 - 0.14 * warm)) * tone;
    let c = bc * (g * (1.0 - 0.6 * bev + 0.6 * seam_mean));
    (c, 1.0 + kb * 0.3 * (h01(h, 11) - 0.5) - 0.7 * (bev - seam_mean), kb * 0.02 * h01(h, 12))
}

// ---------------------------------------------------------------------------------------------------------------------
// Brick

/// A brick's length and height and the joint between them, metres (a metric brick, 10 mm joints).
const BRICK_L: f32 = 0.215;
const BRICK_H: f32 = 0.065;
const JOINT: f32 = 0.010;
/// The share of a brick wall's face that is mortar.
const JOINT_SHARE: f32 = 1.0 - BRICK_L * BRICK_H / ((BRICK_L + JOINT) * (BRICK_H + JOINT));

/// The brick of a running bond under (u, v up from the floor): (its hash, the distance in from its edge (negative in
/// the joint), how far down its bed joint from the brick above it is as a share of the joint (0 at that brick, for
/// its shade; 1 off the bed joints), how far it is chipped (0 none, 1 in the chip)).
fn bond(u: f32, v: f32, foot: f32, seed: u32) -> (u32, f32, f32, f32) {
    let (cw, ch) = (BRICK_L + JOINT, BRICK_H + JOINT);
    let row = (v / ch).floor();
    let rh = hash3_u32(row as i32, 0, 40, seed);
    // running bond: every other course half a brick over, laid by hand (a few millimetres off)
    let shift = 0.5 * (row as i32).rem_euclid(2) as f32 + 0.04 * (h01(rh, 1) - 0.5);
    let uu = u / cw + shift;
    let col = uu.floor();
    let h = hash3_u32(col as i32, row as i32, 41, seed);
    let (a, b) = ((uu - col) * cw, v - row * ch);
    // the joint's width wanders, and the brick's edge is not a ruled line
    let jw = JOINT * (0.85 + 0.3 * h01(h, 2)) + 0.002 * gl(u, v, 0.15, foot, seed ^ 42);
    let wob = 0.0025 * gl(u, v, 0.015, foot, seed ^ 43) + 0.0012 * gl(u, v, 0.005, foot, seed ^ 44);
    let (ea, eb) = ((a - 0.5 * jw).min(cw - 0.5 * jw - a), (b - 0.5 * jw).min(ch - 0.5 * jw - b));
    let e = ea.min(eb) + wob;
    // in a bed joint, how far down from the brick above it the point is, as a share of the joint (its upper part is
    // in that brick's shadow); 1 off the bed joints
    let under = if b < 0.5 * jw {
        (0.5 * jw - b) / jw
    } else if b > ch - 0.5 * jw {
        0.5 + (ch - b) / jw
    } else {
        1.0
    };
    // a quarter of the bricks have a corner or an edge knocked off: a line through the brick at a random angle
    let chip = if h01(h, 3) < 0.25 {
        let ang = h01(h, 4) * std::f32::consts::TAU;
        let (nx, ny) = (ang.cos(), ang.sin());
        let (px, py) = ((a - 0.5 * cw) / (0.5 * cw), (b - 0.5 * ch) / (0.5 * ch));
        let cut = px * nx + py * ny - (0.75 + 0.3 * h01(h, 5)) + 0.08 * gl(u, v, 0.02, foot, seed ^ 45);
        smooth(-0.02, 0.02, cut) * lod(0.03, foot)
    } else {
        0.0
    };
    (h, e, under, chip)
}

/// Bare brick round the wall's colour `base`.
fn brick(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    let (h, e, under, chip) = bond(u, v, foot, seed);
    let mortar = edge(e, foot, BRICK_H + JOINT, JOINT_SHARE);
    let (bc, mc, norm) = brick_and_mortar(base, h, e, under, chip, u, v, foot, seed);
    let mut c = mul3(mix3(bc, mc, mortar), norm);
    if w.amount > 0.0 {
        let a = w.amount;
        // salts bloom pale low on the wall, where damp rises
        if w.seam_m < 1.4 {
            let bloom = (1.0 - smooth(0.2, 0.9 + 0.5 * gn(u / 1.5, 0.0, seed ^ 50), w.seam_m)) * smooth(0.0, 0.6, fbm(u, v, 0.5, 4, foot, seed ^ 51) + 0.3);
            c = mix3(c, grey(0.55) * vec3f(1.0, 0.99, 0.96), 0.45 * a * bloom);
        }
        // remnants of plaster: a large field over a threshold, ragged, with a raised edge and a dark rim on the brick
        let f = fbm(u, v, 2.0, 5, foot, seed ^ 52) + 0.25 * fbm(u, v, 0.15, 3, foot, seed ^ 53);
        let t = 0.5 - 0.4 * a;
        let wide = (0.5 * foot).max(5.0e-4);
        let pl = smooth(t - wide * 2.0, t + wide * 2.0, f);
        let rim = (smooth(t - 0.06, t, f) - smooth(t, t + 0.01, f)).max(0.0) * lod(0.03, foot);
        c = c * (1.0 - 0.35 * rim);
        if pl > 0.0 {
            let plaster = vec3f(0.62, 0.6, 0.55)
                * (1.0 + 0.10 * fbm(u, v, 0.12, 4, foot, seed ^ 54) - 0.3 * smooth(0.65, 0.9, gl(u, v, 0.006, foot, seed ^ 58)));
            c = mix3(c, plaster, pl);
        }
    }
    c
}

/// A brick's colour and its joint's at (u, v) (`bond`'s brick `h`, `e` in from its edge, `under` its bed joint's
/// shade share, `chip` its knocked-off corner), round the wall's colour `base`: (the brick's, the mortar's, the factor
/// that keeps the wall's mean at `base` once the two are mixed by the joint's share). Bare brick (`brick`) and a brick
/// barrel's (`barrel_brick`) are both this brick.
#[allow(clippy::too_many_arguments)]
fn brick_and_mortar(base: Vec3f, h: u32, e: f32, under: f32, chip: f32, u: f32, v: f32, foot: f32, seed: u32) -> (Vec3f, Vec3f, Vec3f) {
    let kb = lod(2.0 * (BRICK_H + JOINT), foot);
    // the brick's own colour: value spread wide, hue from orange to brown, a few nearly black or pale (overfired,
    // underfired)
    let (r1, r2, r3) = (h01(h, 11), h01(h, 12), h01(h, 13));
    let mut tone = 0.74 + 0.52 * r1;
    let hue = 2.0 * r2 - 1.0;
    let mut tint = vec3f(1.0 + 0.10 * hue, 1.0 - 0.03 * hue, 1.0 - 0.20 * hue);
    if r3 < 0.04 {
        tone *= 0.6;
        tint = vec3f(0.9, 0.95, 1.1);
    } else if r3 > 0.95 {
        tone *= 1.15;
        tint = vec3f(1.0, 1.12, 1.25);
    }
    let tone = 1.0 + kb * (tone - 1.0);
    let tint = mix3(vec3f(1.0, 1.0, 1.0), tint, kb);
    // the face: a fired mottle read at the brick's own offset, fine pits, darker toward its worn edges
    let (ox, oy) = offset(h);
    // (one end of a brick fired darker than the other; the fired skin's patches; sand and pits a few mm across)
    let fired = 0.10 * kb * (h01(h, 14) - 0.5) * gn(u / 0.25 + ox, v / 0.25 + oy, seed ^ 45);
    let face = 1.0 + fired + 0.20 * fbm(u + ox, v + oy, 0.07, 4, foot, seed ^ 46) * kb + 0.07 * gl(u, v, 0.0025, foot, seed ^ 55)
        - 0.22 * smooth(0.55, 0.85, gl(u, v, 0.004, foot, seed ^ 47));
    let worn = 1.0 - 0.18 * (1.0 - smooth(0.0, 0.006, e)) * lod(0.012, foot) - 0.25 * chip;
    let bc = mul3(base, tint) * (tone * face * worn);
    // mortar: lighter and greyer than the bricks, lumpy, the bed joint's top in the shade of the brick above
    let ml = (1.9 * luma(base)).min(0.7);
    let lump = 1.0 + 0.15 * gl(u, v, 0.005, foot, seed ^ 48) + 0.12 * gl(u, v, 0.015, foot, seed ^ 49) + 0.08 * gl(u, v, 0.05, foot, seed ^ 56)
        - 0.25 * smooth(0.6, 0.9, gl(u, v, 0.002, foot, seed ^ 57));
    let shade = 1.0 - 0.45 * (1.0 - smooth(0.0, 0.6, under)) * lod(2.0 * JOINT, foot) * kb;
    let mc = vec3f(ml * 1.02, ml, ml * 0.94) * (lump * shade);
    // what the bricks and mortar average to, without the pattern: the wall's mean is its colour
    let mean = base * (1.0 - JOINT_SHARE) + vec3f(ml * 1.02, ml, ml * 0.94) * (JOINT_SHARE * (1.0 - 0.45 * 0.3 * 0.67));
    let norm = vec3f(base.x / mean.x.max(1.0e-4), base.y / mean.y.max(1.0e-4), base.z / mean.z.max(1.0e-4));
    (bc, mc, norm)
}

// ---------------------------------------------------------------------------------------------------------------------
// A brick barrel

/// How far a barrel's joints lie back from the bricks' faces (m): raked, washed out by the damp, repointed nearly flush.
const RAKED: f32 = 0.010;
const WASHED: f32 = 0.016;
const REPOINTED: f32 = 0.0015;
/// How far in a barrel brick's arris is worn round (m), and how far its face falls over that.
const ARRIS: f32 = 0.008;
const ARRIS_DROP: f32 = 0.003;
/// How much higher a barrel brick's worn face stands in its middle than at its edges (m): a cushion.
const BULGE: f32 = 0.002;
/// How far the springing course's blue engineering headers stand proud of the wall under them (m).
const SPRINGING_PROUD: f32 = 0.012;
/// The face rings' soffit at each mouth, m along the barrel: two rings of headers, a header's width each.
const RING_W: f32 = BRICK_L + JOINT;

/// Which bond a course of a barrel's brick is laid in (`course`).
#[derive(Clone, Copy, PartialEq)]
enum Bond {
    /// The walls': English bond, a course of stretchers and a course of headers centred on their joints.
    English,
    /// The soffit's: running stretchers, about one in five a pair of headers (birbeck's soffit).
    Soffit,
    /// The face rings' and the springing course's: headers alone, each course half a header over.
    Headers,
}

/// A brick of a barrel's course (`course`): its hash, its cell's width (m along u), the point in it (a along, b up), how
/// far in from its edge (m, negative in the joint; and without its edge's ragged millimetres, the joint's line), how
/// far in from its nearest head joint and from its nearest bed joint (the joints' lines) with each one's rise per
/// metre along u and v, half its joint's width there, the bed joint's shade share and the chip, as `bond` gives them.
#[derive(Clone, Copy)]
struct Course {
    h: u32,
    a: f32,
    b: f32,
    cw: f32,
    e: f32,
    line: f32,
    across: (f32, f32),
    up: (f32, f32),
    jh: f32,
    under: f32,
    chip: f32,
}

/// The brick of a barrel's course under (u along the courses, v across them; m) in `kind`'s bond, each course laid by
/// hand a few millimetres off (`bond`'s joints and edges).
fn course(u: f32, v: f32, foot: f32, kind: Bond, seed: u32) -> Course {
    let (sc, ch) = (BRICK_L + JOINT, BRICK_H + JOINT);
    let hc = 0.5 * sc;
    let row = (v / ch).floor();
    let odd = (row as i32).rem_euclid(2) as f32;
    let rh = hash3_u32(row as i32, 0, 140, seed);
    let (cw, shift) = match kind {
        Bond::English if odd > 0.5 => (hc, 0.5),
        Bond::English => (sc, 0.0),
        Bond::Soffit => (sc, 0.5 * odd),
        Bond::Headers => (hc, 0.5 * odd),
    };
    let uu = u / cw + shift + 0.04 * (h01(rh, 1) - 0.5);
    let col = uu.floor();
    let mut h = hash3_u32(col as i32, row as i32, 141, seed);
    let (mut a, mut cw) = ((uu - col) * cw, cw);
    if kind == Bond::Soffit && h01(h, 6) < 0.2 {
        let half = (a / hc).floor();
        (a, cw) = (a - half * hc, hc);
        h = hash3_u32(2 * col as i32 + half as i32, row as i32, 142, seed);
    }
    let b = v - row * ch;
    let jw = JOINT * (0.85 + 0.3 * h01(h, 2)) + 0.002 * gl(u, v, 0.15, foot, seed ^ 42);
    let wob = 0.0025 * gl(u, v, 0.015, foot, seed ^ 43) + 0.0012 * gl(u, v, 0.005, foot, seed ^ 44);
    let (ea, dea) = if a < 0.5 * cw { (a - 0.5 * jw, 1.0) } else { (cw - 0.5 * jw - a, -1.0) };
    let (eb, deb) = if b < 0.5 * ch { (b - 0.5 * jw, 1.0) } else { (ch - 0.5 * jw - b, -1.0) };
    let line = ea.min(eb);
    let e = line + wob;
    let under = if b < 0.5 * jw {
        (0.5 * jw - b) / jw
    } else if b > ch - 0.5 * jw {
        0.5 + (ch - b) / jw
    } else {
        1.0
    };
    let chip = if h01(h, 3) < 0.25 {
        let ang = h01(h, 4) * std::f32::consts::TAU;
        let (px, py) = ((a - 0.5 * cw) / (0.5 * cw), (b - 0.5 * ch) / (0.5 * ch));
        let cut = px * ang.cos() + py * ang.sin() - (0.75 + 0.3 * h01(h, 5)) + 0.08 * gl(u, v, 0.02, foot, seed ^ 45);
        smooth(-0.02, 0.02, cut) * lod(0.03, foot)
    } else {
        0.0
    };
    Course { h, a, b, cw, e, line, across: (ea, dea), up: (eb, deb), jh: 0.5 * jw, under, chip }
}

/// The height of a barrel brick's face over the wall's plane (m) at `g` from its joint's middle line (`Course::e` plus
/// half the joint `jh`; the brick across the joint the same, mirrored): the joint `recess` back, the arris worn round
/// over ARRIS, the face `d` proud (sunk when negative).
fn barrel_height(g: f32, jh: f32, d: f32, recess: f32) -> f32 {
    let e = g.abs() - jh;
    if e >= ARRIS {
        d
    } else if e >= 0.0 {
        let t = 1.0 - e / ARRIS;
        d - ARRIS_DROP * t * t
    } else {
        -recess
    }
}

/// Old brick in a barrel (an arched room's vault and side walls in `brick`, `Weather::barrel`: an arch bridge over a
/// road), round the wall's colour `base`, at (u along the barrel, v round the arc on the vault and up on a wall; m),
/// worn by `w` (`w.amount`, the room's wear): (its albedo, its face's rise per metre along u and v, which the room
/// lights through the normal it turns to: `Room::relief`).
///
/// The references are birbeck_street_underpass's barrel and the railway arches of Forlease Road, A1088 and Oldfield
/// Road: the courses wander a few millimetres to a centimetre over a metre or two, following each other, and step where
/// a patch was relaid in another brick (its own bond half a brick and two centimetres off, toothed in by whole
/// bricks); the walls are in English bond, the soffit in stretchers with now and then a pair of headers, the face rings
/// at each mouth headers, and two courses of blue engineering headers stand proud on the walls' tops as the springing
/// course; one brick in six stands a few millimetres proud or sunk and every face leans its own way, its arris worn
/// round; the joints are raked back, washed out deeper where the damp runs, repointed nearly flush and lighter in
/// patches, the new mortar smeared over the bricks' edges. With wear: soot darkens the crown and hangs from it in
/// streaks; leaks through the crown run down in damp columns with white lime bloom under the joints; lime blooms along
/// the springing where the water from the back of the vault comes out; the road splashes the walls' feet darker; a few
/// bricks have their face spalled off to the redder core. All of it that has depth (joints, arrises, proud and sunk
/// faces, leans, spalls) is a height whose slope is box-filtered over the footprint, so a far barrel is its mean.
#[allow(clippy::too_many_arguments)]
fn barrel_brick(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, (fall, springing, side): (f32, f32, f32), seed: u32) -> (Vec3f, (f32, f32)) {
    let a = w.amount;
    let vault = w.side == Side::Ceiling;
    let ch = BRICK_H + JOINT;
    // the courses wander, each following the last
    let (uw, vw) = (u + 0.012 * gl(u, v, 2.3, foot, seed ^ 90), v + 0.006 * gl(u, v, 1.7, foot, seed ^ 91) + 0.0025 * gl(u, v, 0.6, foot, seed ^ 92));
    // the face rings at a mouth (from the mouth, a joint's half outside it), the springing course (down from the
    // springing), the barrel's own brick and a relaid patch in it (by its brick's middle, so it is toothed in)
    let (ring, spring) = (w.open_m < RING_W, !vault && w.top_m < 2.0 * ch);
    let tail = |c: &Course, patch: bool| barrel_face(base, u, v, foot, w, (fall, springing, side), seed, c, (patch, ring, spring));
    if ring {
        return tail(&course(w.open_m + 0.5 * JOINT, vw, foot, Bond::Headers, seed ^ 0x70), false);
    }
    if spring {
        return tail(&course(uw, w.top_m, foot, Bond::Headers, seed ^ 0x71), false);
    }
    let kind = if vault { Bond::Soffit } else { Bond::English };
    // (whether the patch's brick at (u, v) is relaid: by its middle, so whole bricks are)
    let relaid = |u: f32, v: f32, uw: f32, vw: f32| {
        let p = course(uw + 0.11, vw + 0.023, foot, kind, seed ^ 0x72);
        let (mu, mv) = (u - (p.a - 0.5 * p.cw), v - (p.b - 0.5 * ch));
        let on = fbm(mu, mv, 1.2, 3, foot, seed ^ 93) + 0.3 * gl(mu, mv, 4.0, foot, seed ^ 94) > 0.36 - 0.06 * a;
        (p, on)
    };
    let (p, patch) = relaid(u, v, uw, vw);
    let c = if patch { p } else { course(uw, vw, foot, kind, seed) };
    // Each brick's own colour, its kind (relaid or not) and its lime are those of the brick the look's middle lies in,
    // and they change at the joint's middle line: there, where the mortar covers only part of the texel, a pale brick
    // beside a dark one, a relaid patch's outline and the lime under a joint switched a texel at a time, in teeth. So
    // within a footprint of that line the brick across it is mixed in by its share of a tent two texels wide (as the
    // joints' lines are filtered), drawn on this brick's own joints so the mortar stays where it is.
    let f = (2.0 * foot).max(2.0e-4);
    let across = |c: &Course| {
        let d = c.line + c.jh;
        let step = d + 0.01;
        let (du, dv) = if c.across.0 < c.up.0 { (-c.across.1 * step, 0.0) } else { (0.0, -c.up.1 * step) };
        (d, du, dv)
    };
    let blend = |(oc, os): (Vec3f, (f32, f32)), (nc, ns): (Vec3f, (f32, f32)), k: f32| (mix3(nc, oc, k), (ns.0 + (os.0 - ns.0) * k, ns.1 + (os.1 - ns.1) * k));
    let (d, du, dv) = across(&c);
    if d < 0.5 * f {
        let (q, relaid_there) = relaid(u + du, v + dv, uw + du, vw + dv);
        let h = if relaid_there { q.h } else { course(uw + du, vw + dv, foot, kind, seed).h };
        return blend(tail(&c, patch), tail(&Course { h, ..c }, relaid_there), 0.5 + d / f);
    }
    if !patch {
        // (a relaid patch's outline lies on the patch's joints, not this brick's: its share where it is near)
        let (d, du, dv) = across(&p);
        if d < 0.5 * f && relaid(u + du, v + dv, uw + du, vw + dv).1 {
            return blend(tail(&c, false), tail(&p, true), 0.5 + d / f);
        }
    }
    tail(&c, patch)
}

/// The face of a barrel's brick `c` at (u, v) (`barrel_brick`'s, the brick and its kind chosen): (patch, ring, spring)
/// says whether it is a relaid patch's, a face ring's or the springing course's.
#[allow(clippy::too_many_arguments)]
fn barrel_face(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, (fall, springing, side): (f32, f32, f32), seed: u32, c: &Course, (patch, ring, spring): (bool, bool, bool)) -> (Vec3f, (f32, f32)) {
    let a = w.amount;
    let vault = w.side == Side::Ceiling;
    let ch = BRICK_H + JOINT;
    let kb = lod(2.0 * ch, foot);
    // which brick: the barrel's, the patch's (a harder red, more even), the rings' (the best brick, darker), the
    // springing's (blue engineering headers)
    let here = if spring {
        vec3f(0.11, 0.105, 0.115)
    } else if ring {
        mul3(base, vec3f(0.82, 0.74, 0.74))
    } else if patch {
        mul3(base, vec3f(0.9, 0.78, 0.76))
    } else {
        base
    };
    // (a joint's lines are box-filtered over two footprints, as a tent two texels wide is: a line about a texel wide
    // in a box one texel wide is all in one texel or shared by two in turn along its length, and the pale lines
    // (repointed joints, the lime) beaded a texel at a time when the map is magnified)
    let line_foot = 2.0 * foot;
    let mortar = edge(c.e, line_foot, ch, JOINT_SHARE);
    let (bc, mc, norm) = brick_and_mortar(here, c.h, c.e, c.under, c.chip, u, v, foot, seed);

    // the water: soot from the crown and streaks hanging from it (the vault), leaks through the crown in long damp
    // columns, lime out at the springing, the road's splash on a wall's foot
    let crown = if vault { (1.0 - smooth(0.4, 2.6 + 0.8 * gn(u / 3.0, side, seed ^ 96), fall)) * (0.55 + 0.45 * grunge(u, v, 0.5, foot, seed ^ 97)) } else { 0.0 };
    let (streak, near) = curtain(u + 23.0 * side, fall, foot, 0.4, 1.0 + 2.5 * a, 0.25 + 0.45 * a, false, seed ^ 98);
    // (a leak's column is cut where the next column, dry, begins: its mean over the footprint across it, so the cut and
    // the lime hanging in it are no sharper than a footprint)
    let leak_at = |du: f32| leak_columns(u + 11.0 * side + du, 0.45 * fall, foot, a, seed ^ 99).unwrap_or(0.0);
    let leak = (leak_at(-0.5 * line_foot) + leak_at(0.0) + leak_at(0.5 * line_foot)) * (1.0 / 3.0);
    let at_springing = (1.0 - smooth(0.0, 0.45 + 0.3 * gn(u / 1.3, side, seed ^ 100), (fall - springing).abs())) * smooth(-0.15, 0.25, fbm(u, v, 0.6, 3, foot, seed ^ 101));
    let splash = if vault { 0.0 } else { 1.0 - smooth(0.2, 0.65 + 0.25 * gn(u / 0.8, 0.0, seed ^ 102), w.seam_m) };
    let damp = (leak + 0.6 * at_springing + 0.5 * splash).min(1.0) * a;

    // the joints: raked, washed out where the damp runs, repointed nearly flush in patches (and round a relaid patch)
    let repointed = if patch { 1.0 } else { smooth(0.26, 0.34, fbm(u, v, 2.5, 3, foot, seed ^ 103)) };
    let recess = (RAKED + (WASHED - RAKED) * damp) * (1.0 - repointed) + REPOINTED * repointed;
    // (new mortar smeared over the bricks' edges)
    let smear = repointed * smooth(0.1, 0.5, gl(u, v, 0.08, foot, seed ^ 104));
    let mortar = mortar.max(edge(c.e - 0.004 * smear, line_foot, ch, JOINT_SHARE));
    let mc = mix3(mc, vec3f(0.46, 0.45, 0.43) * (1.0 + 0.06 * gl(u, v, 0.03, foot, seed ^ 105)), 0.8 * repointed);
    // (a joint lies back in its groove, its soot and dirt kept there: the deeper, the darker, as birbeck's are darker
    // than its bricks)
    let mc = mul3(mc, vec3f(0.95, 0.93, 0.9)) * (1.0 - 0.8 * recess / WASHED);

    // the brick's face: proud or sunk, leaning, a spall down to the redder core
    let h = c.h;
    let d = if spring {
        SPRINGING_PROUD
    } else {
        let off = if h01(h, 25) < 0.17 { (if h01(h, 27) < 0.6 { -1.0 } else { 1.0 }) * (0.003 + 0.005 * h01(h, 26)) } else { 0.0 };
        0.0012 * (2.0 * h01(h, 24) - 1.0) + off
    };
    // (each face leans its own way, and is worn to a cushion BULGE high in its middle)
    let (pu, pv) = (2.0 * c.a / c.cw - 1.0, 2.0 * c.b / ch - 1.0);
    let lean = (
        (0.03 * (2.0 * h01(h, 28) - 1.0) - BULGE * 4.0 * pu / c.cw) * kb,
        (0.03 * (2.0 * h01(h, 29) - 1.0) - BULGE * 4.0 * pv / ch) * kb,
    );
    // (the head joints' grooves and the bed joints', each with its arrises, box-filtered over the footprint across the
    // joint: its mean slope there, nothing over its middle line; along the joint's line, the ragged edge's millimetres
    // being the albedo's; at most 0.4, a texel over a joint being mostly face, its groove's walls lighting each other)
    let f = foot.max(0.002);
    // (and faded from a footprint of half a joint's width to a whole one: a groove about a footprint wide, its slope
    // box-filtered over one footprint, takes its sign from where the texel's middle falls in it, so along a joint that
    // runs a little off the texels' rows its arrises lit and shaded in turn a texel at a time, a zipper; the joint's
    // recess still darkens its mortar)
    let sharp = lod(2.0 * JOINT, foot);
    let groove = |(e, de): (f32, f32)| {
        let g = e + c.jh;
        ((barrel_height(g + 0.5 * f, c.jh, d, recess) - barrel_height(g - 0.5 * f, c.jh, d, recess)) / f).clamp(-0.4, 0.4) * de * sharp
    };
    let on_face = smooth(-0.5 * f, 0.5 * f, c.line);
    let mut slope = (groove(c.across) + on_face * lean.0, groove(c.up) + on_face * lean.1);
    let mut bc = bc;
    if !spring && !ring && h01(h, 20) < 0.04 + 0.05 * a {
        let (cx, cy, rad) = (h01(h, 21) * c.cw, h01(h, 22) * ch, 0.02 + 0.04 * h01(h, 23));
        let (dx, dy) = (c.a - cx, c.b - cy);
        let r = (dx * dx + dy * dy).sqrt().max(1.0e-5);
        let q = r / rad + 0.3 * gl(u, v, 0.012, foot, seed ^ 106);
        let fq = f / rad;
        let depth = |q: f32| -0.006 * (1.0 - smooth(0.85, 1.0, q));
        let ds = (depth(q + 0.5 * fq) - depth(q - 0.5 * fq)) / f;
        slope = (slope.0 + on_face * ds * dx / r, slope.1 + on_face * ds * dy / r);
        let core = 1.0 - smooth(0.85, 1.0, q);
        bc = mix3(bc, mul3(bc, vec3f(1.3, 1.05, 0.85)) * (1.0 + 0.15 * gl(u, v, 0.006, foot, seed ^ 107)), core * kb);
    }
    // (the barrel's own brick keeps the wall's mean at its colour; the others are their own colour)
    let mut col = if spring || ring || patch { mix3(bc, mc, mortar) } else { mul3(mix3(bc, mc, mortar), norm) };

    if a > 0.0 {
        let new = if patch || ring { 0.4 } else { 1.0 };
        // soot: the crown blackened, streaks hanging from it
        col = mix3(col, mul3(col, vec3f(0.42, 0.41, 0.41)), 0.7 * a * crown * new);
        col = wet_stain(col, streak * new, near, 0.0, u, fall, foot, seed ^ 108);
        // damp: darker where it runs; white lime under the joints it passes and along the springing
        col = col * (1.0 - 0.3 * damp);
        // (how far under the bed joint above it the point lies, down being away from the crown)
        let below = if vault && side > 0.0 { c.b } else { ch - c.b };
        let (runs_f, lost) = runs(u, below, foot, seed ^ 109);
        // (under one joint in three, from the joint's middle line over a footprint, where `below` starts afresh; the
        // run's edge, where the field passes its threshold rising 24 per metre down and
        // the broad runs' field changes up to 16 per metre, softened over the footprint: `over`'s own width is the
        // unresolved variance only, so a run resolved by the texels ended in teeth a texel sharp)
        let under_joint = if h01(c.h, 30) < 0.35 { hang(below / 0.05, runs_f, lost + 60.0 * line_foot * line_foot) * smooth(0.0, line_foot, below) } else { 0.0 };
        let bloom = (0.7 * leak * under_joint
            + 0.35 * at_springing * smooth(0.1, 0.5, gl(u, v, 0.25, foot, seed ^ 110) + 0.3))
            * smooth(-0.2, 0.3, gl(u, v, 0.15, foot, seed ^ 111))
            * lod(0.04, foot).max(0.35);
        col = mix3(col, vec3f(0.74, 0.73, 0.69), (0.75 * a * bloom).min(0.85));
        // the road's splash on a wall's foot, darker and greyer
        col = mix3(col, mul3(col, vec3f(0.5, 0.5, 0.53)), a * splash);
    }
    (col, slope)
}

/// Brick under paint of the wall's colour `base`.
fn painted_brick(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    let (h, e, under, chip) = bond(u, v, foot, seed);
    let mortar = edge(e, foot, BRICK_H + JOINT, JOINT_SHARE);
    let kb = lod(2.0 * (BRICK_H + JOINT), foot);
    // the paint over a brick takes its porosity a little (a few percent per brick), its edges round and shaded
    let tone = 1.0 + kb * 0.06 * (h01(h, 11) - 0.5) + 0.03 * fbm(u, v, 0.4, 3, foot, seed ^ 60);
    let worn = 1.0 - 0.10 * (1.0 - smooth(0.0, 0.005, e)) * lod(0.01, foot) - 0.12 * chip;
    // the joint is recessed: shade in it, deepest under the brick above
    let joint = 0.80 - 0.15 * (1.0 - smooth(0.0, 0.6, under)) * lod(2.0 * JOINT, foot);
    let stipple = 1.0 + 0.02 * gl(u, v, 0.002, foot, seed ^ 61);
    let mean = (1.0 - JOINT_SHARE) * (1.0 - 0.10 * 0.08) + JOINT_SHARE * (0.80 - 0.15 * 0.3 * 0.67);
    let mut c = base * (tone * stipple * (worn * (1.0 - mortar) + joint * mortar) / mean);
    if w.amount > 0.0 {
        let a = w.amount;
        // the paint peels off to the brick, most low on the wall and round its seams
        // (a few large areas, most low on the wall, their edges ragged at a few centimetres)
        let low = 0.15 * (1.0 - smooth(0.0, 1.5, w.seam_m));
        let f = fbm(u, v, 3.0, 6, foot, seed ^ 62) + 0.12 * fbm(u, v, 0.12, 3, foot, seed ^ 63) + low;
        let t = 0.48 - 0.34 * a;
        let wide = (0.5 * foot).max(5.0e-4);
        let bare = smooth(t - 2.0 * wide, t + 2.0 * wide, f);
        let lip = (smooth(t - 0.03, t, f) - smooth(t, t + 0.006, f)).max(0.0) * lod(0.02, foot);
        c = c * (1.0 + 0.15 * lip);
        if bare > 0.0 {
            let red = brick(vec3f(0.30, 0.14, 0.09), u, v, foot, &Weather { amount: 0.0, barrel: None, ..*w }, seed);
            // white paint stays in the joints and the pores of the bare brick
            let left = mortar * 0.6 + 0.15;
            c = mix3(c, mix3(red, base, left), bare);
        }
    }
    c
}

// ---------------------------------------------------------------------------------------------------------------------
// Plaster, concrete, terrazzo, epoxy

/// Paint on plaster, aging with `w`. (albedo factor)
fn plaster(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    // roller stipple (orange peel) 1-3 mm, the paint's faint unevenness, the trowel's long undulation
    let st = gl(u, v, 0.0018, foot, seed) + 0.6 * gl(u, v, 0.004, foot, seed ^ 1);
    let tone = 1.0 + 0.015 * fbm(u, v, 0.6, 4, foot, seed ^ 3) + 0.012 * st;
    // touch-up patches: cells of paint from another tin, a shade off, edges sharp
    let (_, pe, ph) = voronoi(u / 1.1 + 0.3 * gn(u, v, seed ^ 4), v / 1.1, seed ^ 5);
    let patch = if h01(ph, 1) < 0.3 { (h01(ph, 2) - 0.5) * 0.035 * smooth(0.0, (foot / 1.1).max(0.004), pe) } else { 0.0 };
    let mut c = base * (tone + patch);
    if w.amount > 0.0 {
        let a = w.amount;
        // stains: a brown water mark where the field passes a threshold, its tide line darker
        let (s, tide) = water_stain(u, v, foot, a, seed ^ 6);
        c = mul3(c, mix3(vec3f(1.0, 1.0, 1.0), vec3f(0.93, 0.88, 0.76), a * s)) * (1.0 - 0.10 * a * tide);
        // leaks from the ceiling's seam on a wall: columns, each its own length, fading down
        if w.side == Side::Wall {
            if let Some(k) = leak_columns(u, w.top_m, foot, a, seed) {
                c = mul3(c, mix3(vec3f(1.0, 1.0, 1.0), vec3f(0.80, 0.74, 0.62), 0.6 * k));
            }
        }
        // peeling paint: where a field passes a high threshold the plaster shows, greyer, a light lip on the paint's
        // edge and its shade on the plaster beside it
        let f = fbm(u, v, 2.5, 6, foot, seed ^ 10) + 0.1 * fbm(u, v, 0.1, 3, foot, seed ^ 12) + 0.15 * (1.0 - smooth(0.0, 1.0, w.seam_m.min(w.top_m)));
        let t = 0.52 - 0.34 * a;
        let wide = (0.5 * foot).max(5.0e-4);
        let bare = smooth(t - 2.0 * wide, t + 2.0 * wide, f);
        let lip = (smooth(t - 0.025, t, f) - smooth(t, t + 0.004, f)).max(0.0) * lod(0.015, foot);
        let rim = (smooth(t, t + 0.004, f) - smooth(t + 0.01, t + 0.04, f)).max(0.0) * lod(0.015, foot);
        let bare_c = vec3f(0.66, 0.63, 0.57) * (1.0 + 0.08 * gl(u, v, 0.02, foot, seed ^ 11));
        c = mix3(c * (1.0 + 0.12 * lip), bare_c * (1.0 - 0.3 * rim), bare);
    }
    c
}

/// Form concrete's panels out of true (`form_concrete` on a wall or a vault, `uneven` 0..1 of
/// `RoomParams::uneven_panels`), the point at (a, b) in panel (pi, pj) of FORM_PANEL, the camera's look at it `look`
/// (`Weather::look`): (its signed distance to the nearest joint's edge, negative in the joint; the shade of the steps
/// beside the joints, a factor).
/// The recipe of the plaza's concrete slabs (floor kinds/plaza.rs: each its own tilt, about one in four sagging),
/// stood up on a wall: about one panel in four at 1 sits back or proud of the wall's face, out of plumb and askew; the
/// rest stay flush and square. Since round 4 (the owner: some blocks visibly sunk or tilted, readable at a normal
/// distance) the faults are those of a sloppy pour, not millimetres: a panel sits 8 to 25 mm back or proud, its face
/// leans by up to 30 mm over its height and 10 mm across it, and it is turned in the wall's plane by up to half a
/// degree (its corners up to 1 cm off, so the joints round it taper). A leaning face also turns from the light, which
/// comes mostly from above at a grazing angle: a panel whose top stands out is darker all over, one whose foot stands
/// out lighter (five times its lean, up to about 6 %: a tone step, never a gradient across its face).
/// Every joint is its own width, each side of it its own 1 to 3 mm, narrowing or widening a millimetre along it, so a
/// joint's line wanders off its neighbours'.
/// The relief shows as the light it catches (this module's head). A proud panel's edge shows where the camera sees
/// it, as wide as the step looks from there: its top lit (a room's light comes mostly from above, at a grazing angle
/// on a wall: half as much again), its underside dark (only the bounce off the floor), its ends about as the face. A
/// proud panel's underside throws a shadow under it about 2.7 times the step (the half of the light from that side),
/// its ends one twice the step to either side (a fifth of it), where the camera sees past the proud edge.
fn out_of_true(pi: f32, pj: f32, a: f32, b: f32, foot: f32, uneven: f32, look: (f32, f32), seed: u32) -> (f32, f32) {
    let (pw, ph) = FORM_PANEL;
    // a panel out of true: its hash, or None when it stands flush and square
    let fault = |i: f32, j: f32| {
        let h = hash3_u32(i as i32, j as i32, 2, seed);
        (h01(h, 1) < 0.25 * uneven).then_some(h)
    };
    // a panel's face off the wall's (m, proud positive) at (a, b) in it, by its fault
    let face = |fault: Option<u32>, a: f32, b: f32| -> f32 {
        let Some(h) = fault else { return 0.0 };
        let d = (0.008 + 0.017 * h01(h, 2)) * if h01(h, 3) < 0.5 { -1.0 } else { 1.0 };
        d + PANEL_LEAN * (2.0 * h01(h, 4) - 1.0) * (b / ph - 0.5) + 0.01 * (2.0 * h01(h, 5) - 1.0) * (a / pw - 0.5)
    };
    let depth = |i: f32, j: f32, a: f32, b: f32| face(fault(i, j), a, b);
    // this panel's turn in the wall's plane (rad, from u toward v): its edges move by it about its middle
    let mine = fault(pi, pj);
    let turn = mine.map_or(0.0, |h| 0.008 * (2.0 * h01(h, 6) - 1.0));
    let (du, dv) = (turn * (b - 0.5 * ph), turn * (a - 0.5 * pw));
    // a joint's half on one side (k 1 or 2) at t (0..1 along it)
    let half = |h: u32, k: u32, t: f32| (0.002 + uneven * (0.001 * (2.0 * h01(h, k) - 1.0) + 0.001 * (2.0 * h01(h, k + 2) - 1.0) * (2.0 * t - 1.0))).max(5.0e-4);
    let (left, right) = (hash3_u32(pi as i32, pj as i32, 3, seed), hash3_u32(pi as i32 + 1, pj as i32, 3, seed));
    let (low, high) = (hash3_u32(pi as i32, pj as i32, 4, seed), hash3_u32(pi as i32, pj as i32 + 1, 4, seed));
    let (tv, tu) = (b / ph, a / pw);
    // (a turned panel's sides move across the joints by -du, its top and bottom by dv; a joint narrows to a hairline)
    let el = a + du - half(left, 2, tv).max(2.5e-4 + du);
    let er = pw - a - du - half(right, 1, tv).max(2.5e-4 - du);
    let eb = b - dv - half(low, 2, tu).max(2.5e-4 - dv);
    let et = ph - b + dv - half(high, 1, tu).max(2.5e-4 + dv);
    // the share of the footprint round x that lies in [x0, x1]
    let f = foot.max(2.0e-4);
    let cover = |x: f32, x0: f32, x1: f32| ((x + 0.5 * f).min(x1) - (x - 0.5 * f).max(x0)).max(0.0) / f;
    let own = |a: f32, b: f32| face(mine, a, b);
    let mut lip = 1.0;
    // each joint: the distance from its edge, the step up to the neighbour across it, the camera's look toward that
    // neighbour (per unit toward the wall), the shade of this panel's edge facing it and of the shadow the neighbour's
    // edge throws on this one, and that shadow's length per unit of step
    for (x, step, toward, k_edge, k_shadow, shadow) in [
        (el, depth(pi - 1.0, pj, pw, b) - own(0.0, b), -look.0, 1.0, 0.8, 2.0),
        (er, depth(pi + 1.0, pj, 0.0, b) - own(pw, b), look.0, 1.0, 0.8, 2.0),
        (eb, depth(pi, pj - 1.0, a, ph) - own(a, 0.0), -look.1, 0.3, 1.0, 0.0),
        (et, depth(pi, pj + 1.0, a, 0.0) - own(a, ph), look.1, 1.5, 0.55, 2.7),
    ] {
        if step < 0.0 && toward > 0.0 {
            // this panel stands proud: its edge, seen from the neighbour's side, covers the strip as deep as it looks
            lip *= 1.0 + (k_edge - 1.0) * cover(x, 0.0, -step * toward);
        } else if step > 0.0 {
            // the neighbour stands proud: its shadow, less what its edge hides from a camera on its side
            let hidden = step * toward.max(0.0);
            lip *= 1.0 + (k_shadow - 1.0) * cover(x, hidden, hidden.max(shadow * step));
        }
    }
    // the leaning face's tone: its slope out toward its top (rad), five times that darker
    let lean = mine.map_or(0.0, |h| PANEL_LEAN * (2.0 * h01(h, 4) - 1.0) / ph);
    let lip = lip * (1.0 - 5.0 * lean);
    let k = lod(pw, foot);
    (el.min(er).min(eb).min(et), 1.0 + (lip - 1.0) * k)
}

/// How far a panel out of true (`out_of_true`) leans at most over its height, m.
const PANEL_LEAN: f32 = 0.03;

/// Form concrete's plywood panels, across and up (m).
const FORM_PANEL: (f32, f32) = (1.2, 2.4);

/// Concrete cast against plywood forms, on a wall or a vault its panels out of true by `uneven` (`out_of_true`).
/// (albedo factor)
fn form_concrete(u: f32, v: f32, foot: f32, uneven: f32, look: (f32, f32), seed: u32) -> f32 {
    // plywood forms 1.2 x 2.4 m: a panel's own tone, its seams, tie holes 30 cm in from its edges
    let (pw, ph) = FORM_PANEL;
    let (pi, pj) = ((u / pw).floor(), (v / ph).floor());
    let (a, b) = (u - pi * pw, v - pj * ph);
    let panel_h = hash3_u32(pi as i32, pj as i32, 1, seed);
    let es = a.min(pw - a).min(b).min(ph - b);
    let (es, lip) = if uneven > 0.0 { out_of_true(pi, pj, a, b, foot, uneven, look, seed) } else { (es - 0.002, 1.0) };
    let seam = edge(es, foot, pw, 0.004 / pw + 0.004 / ph);
    // tie holes: 25 mm cones, 60 cm apart, 30 cm in
    let (ta, tb) = (((a - 0.3) / 0.6).round() * 0.6 + 0.3, ((b - 0.3) / 0.6).round() * 0.6 + 0.3);
    let td = ((a - ta).powi(2) + (b - tb).powi(2)).sqrt();
    let in_panel = ta < pw - 0.1 && tb < ph - 0.1;
    let hole_mean = 0.0125f32.powi(2) * std::f32::consts::PI / 0.36;
    let hole = if in_panel { edge(td - 0.0125, foot, 0.6, hole_mean) } else { (1.0 - lod(0.05, foot)) * hole_mean };
    // bug holes: small pits, the Voronoi cells that get one
    let pk = lod(0.008, foot);
    let pit = if pk > 0.0 {
        let (bd, bh) = voronoi_near(u / 0.035, v / 0.035, seed ^ 11);
        if h01(bh, 1) < 0.18 { 1.0 - smooth(0.06, 0.06 + 0.12 * h01(bh, 2), bd) } else { 0.0 }
    } else {
        0.0
    };
    let pit = pit * pk + (1.0 - pk) * 0.006;
    // the pour's mottle, vertical streaks of laitance, the plywood's grain printed in the face
    let mott = fbm(u, v, 0.8, 4, foot, seed ^ 12);
    let streak = gl(u, v * 0.04, 0.05, foot, seed ^ 13);
    let wood = gl(u, v * 0.027, 0.004, foot, seed ^ 14);
    let panel = 1.0 + lod(1.0, foot) * 0.16 * (h01(panel_h, 1) - 0.5);
    let k = panel * (1.0 + 0.10 * mott + 0.05 * streak + 0.025 * wood) * (1.0 - 0.6 * hole) * (1.0 - 0.25 * seam) * (1.0 - 0.45 * pit) * lip;
    k / ((1.0 - 0.6 * hole_mean) * (1.0 - 0.25 * (0.004 / pw + 0.004 / ph)) * (1.0 - 0.45 * 0.006))
}

/// A ground and sealed concrete floor, aging with `w`. (albedo, gloss factor, roughness added)
fn polished_concrete(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (Vec3f, f32, f32) {
    let mott = 0.09 * fbm(u, v, 2.5, 2, foot, seed) + 0.06 * fbm(u, v, 0.35, 3, foot, seed ^ 1);
    // cut aggregate: stones of 4 to 14 mm, about a quarter of the face, each its own grey (some warm)
    let s = 0.011;
    let ka = lod(2.0 * s, foot);
    let (d, h) = if ka > 0.0 { voronoi_near(u / s, v / s, seed ^ 2) } else { (1.0, 0) };
    let r = 0.18 + 0.25 * h01(h, 1);
    let stone = if ka > 0.0 && h01(h, 2) < 0.55 { 1.0 - smooth(r - 0.06, r + 0.02, d) } else { 0.0 };
    let (st_tone, warm) = if ka > 0.0 { (0.75 + 0.5 * h01(h, 3), h01(h, 4)) } else { (1.0, 0.5) };
    let stone_c = vec3f(st_tone * (1.0 + 0.06 * warm), st_tone, st_tone * (1.0 - 0.08 * warm));
    let sand = 1.0 + 0.06 * gl(u, v, 0.0015, foot, seed ^ 3);
    // burnish: the grinder and the sealer leave cloudy patches a little darker and duller (rings drawn round the
    // trowel's strokes read as drawn, even faint)
    let burnish = smooth(-0.3, 0.5, fbm(u + 7.0, v - 3.0, 0.9, 3, foot, seed ^ 5));
    // hairline cracks: Voronoi edges 1.6 m apart, warped, about half of them shown
    let wu = u + 0.05 * gn(u / 0.15, v / 0.15, seed ^ 7);
    let wv = v + 0.05 * gn(u / 0.15 + 3.0, v / 0.15, seed ^ 7);
    let (_, ce, _) = voronoi(wu / 1.6, wv / 1.6, seed ^ 8);
    let cw = (0.0006f32).max(0.5 * foot);
    let crack = (1.0 - smooth(0.0, cw, ce * 1.6)) * (0.0006 / cw) * smooth(0.0, 0.4, gn(u / 2.0, v / 2.0, seed ^ 9));
    // saw joints every 4 m: 4 mm wide, dark
    let jx = (u / 4.0 - (u / 4.0).round()).abs() * 4.0;
    let jz = (v / 4.0 - (v / 4.0).round()).abs() * 4.0;
    let jw = 0.002f32.max(0.5 * foot);
    let joint = (1.0 - smooth(0.0, jw, jx.min(jz))) * (0.002 / jw);
    let stone_mix = stone * ka * 0.8 + (1.0 - ka) * 0.8 * 0.55 * 0.2;
    let mut c = mix3(base * (1.0 + mott) * sand, mul3(base, stone_c), stone_mix);
    c = c * (1.0 - 0.04 * burnish + 0.04 * 0.4) * (1.0 - 0.5 * crack) * (1.0 - 0.7 * joint);
    // (its sheen only a little: on a near-mirror floor any roughness more widens the lights' images patch by patch)
    let mut gloss = 1.0 - 0.1 * burnish - 0.8 * joint;
    let mut rough = 0.01 * burnish;
    if w.amount > 0.0 {
        let a = w.amount;
        // oil: dark blots, darkest in their middle, glossier
        let f = fbm(u, v, 1.4, 5, foot, seed ^ 20);
        let oil = smooth(0.42 - 0.2 * a, 0.55 - 0.2 * a, f) * smooth(0.0, 0.5, gn(u / 6.0, v / 6.0, seed ^ 21) + 0.2);
        c = c * (1.0 - 0.5 * a * oil);
        gloss += 0.3 * a * oil;
        // repairs: rectangles of newer concrete in a 3 m grid, their own tone, a dark seam round them
        let (ri, rj) = ((u / 3.0).floor(), (v / 3.0).floor());
        let rh = hash3_u32(ri as i32, rj as i32, 22, seed);
        if h01(rh, 1) < 0.25 * a {
            let (x0, z0) = (ri * 3.0 + 0.3 + 1.2 * h01(rh, 2), rj * 3.0 + 0.3 + 1.2 * h01(rh, 3));
            let (x1, z1) = (x0 + 0.6 + 0.9 * h01(rh, 4), z0 + 0.5 + 0.9 * h01(rh, 5));
            let e = (u - x0).min(x1 - u).min(v - z0).min(z1 - v);
            let inside = 1.0 - edge(e, foot, 3.0, 0.9);
            let seam = (1.0 - smooth(0.0, (0.004f32).max(0.5 * foot), e.abs())) * (0.004 / (0.004f32).max(0.5 * foot));
            c = c * (1.0 + inside * 0.14 * (h01(rh, 6) - 0.4)) * (1.0 - 0.5 * seam);
            gloss -= 0.5 * inside;
            rough += 0.2 * inside;
        }
    }
    (c, gloss.max(0.0), rough)
}

/// Terrazzo: angular chips (the inside of Voronoi cells past a margin) in two sizes, each from a palette of marbles,
/// in a binder of the surface's colour. (albedo factor)
fn terrazzo(u: f32, v: f32, foot: f32, seed: u32) -> Vec3f {
    // the palette's factors on the surface's colour (mean 1): white, light grey, black, rose, warm grey
    let palette = |h: u32| -> Vec3f {
        match (h01(h, 1) * 5.0) as u32 {
            0 => vec3f(1.55, 1.55, 1.5),
            1 => vec3f(1.15, 1.15, 1.15),
            2 => vec3f(0.3, 0.3, 0.32),
            3 => vec3f(1.2, 0.95, 0.9),
            _ => vec3f(0.85, 0.8, 0.75),
        }
    };
    let mut c = vec3f(1.0, 1.0, 1.0);
    for (size, margin, share, k) in [(0.03f32, 0.12f32, 0.85f32, 0u32), (0.009, 0.14, 0.7, 1)] {
        let lk = lod(2.0 * size, foot);
        if lk <= 0.0 {
            continue;
        }
        let warp = 0.15 * gn(u / (size * 2.0), v / (size * 2.0), seed ^ (70 + k));
        let (_, e, h) = voronoi(u / size + warp, v / size, seed ^ (72 + k));
        if h01(h, 2) > share {
            continue;
        }
        let chip = smooth(margin - (foot / size).max(0.01), margin + (foot / size).max(0.01), e) * lk;
        let face = 1.0 + 0.08 * gl(u, v, size * 0.4, foot, h);
        c = mix3(c, palette(h) * face, chip);
    }
    c * (1.0 + 0.03 * gl(u, v, 0.002, foot, seed ^ 74))
}

/// A painted floor. (albedo factor, gloss factor, roughness added)
fn epoxy(u: f32, v: f32, foot: f32, seed: u32) -> (f32, f32, f32) {
    let mott = 0.035 * fbm(u, v, 1.5, 3, foot, seed);
    // fine scratches: straight strokes in cells of 25 cm, any direction, lighter
    let mut scr = 0.0;
    let ks = lod(0.01, foot);
    if ks > 0.0 {
        for k in 0..3u32 {
            let cs = 0.25;
            let (ci, cj) = ((u / cs + 0.37 * k as f32).floor(), (v / cs + 0.61 * k as f32).floor());
            let hh = hash3_u32(ci as i32, cj as i32, 30 + k as i32, seed);
            if h01(hh, 1) < 0.5 {
                let ang = h01(hh, 2) * std::f32::consts::PI;
                let (ca, sa) = (ang.cos(), ang.sin());
                let (px, py) = ((u / cs + 0.37 * k as f32 - ci - 0.5) * cs, (v / cs + 0.61 * k as f32 - cj - 0.5) * cs);
                let along = px * ca + py * sa;
                let across = (-px * sa + py * ca + 0.002 * gn(along / 0.05, 1.0, hh)).abs();
                let len = 0.05 + 0.1 * h01(hh, 3);
                let ww = 0.0004f32.max(0.5 * foot);
                scr += (1.0 - smooth(0.0, ww, across)) * (0.0004 / ww) * (1.0 - smooth(len * 0.6, len, along.abs()));
            }
        }
    }
    let scr = scr.min(1.0) * ks;
    // rubber marks: short dark smears, stretched along a wandering heading
    let ang = gn(u / 3.0, v / 3.0, seed ^ 40) * 3.0;
    let (ca, sa) = (ang.cos(), ang.sin());
    let (ru, rv) = (u * ca + v * sa, -u * sa + v * ca);
    let rk = lod(0.06, foot);
    let rub = (smooth(0.55, 0.9, gn(ru / 0.25, rv / 0.03, seed ^ 41)) * rk + (1.0 - rk) * 0.06) * smooth(0.2, 0.6, gn(u / 1.2, v / 1.2, seed ^ 42));
    ((1.0 + mott) * (1.0 + 0.35 * scr) * (1.0 - 0.45 * rub), 1.0 - 0.5 * scr - 0.3 * rub, 0.25 * scr + 0.1 * rub)
}

/// A profiled steel sheet's trapezoid across u (m from a crest's edge, one period CORRUGATION apart): its crest, the
/// web falling from it, its valley and the web rising to the next crest, each with the shade the room's light (mostly
/// from one side and below) leaves on it: (where each face ends, its shade).
const CORRUGATION: f32 = 0.2;
const PROFILE: [(f32, f32); 4] = [(0.05, 1.3), (0.08, 0.3), (0.17, 0.9), (0.2, 1.5)];
/// A sheet's width across the profile and its length along it (m).
const SHEET: (f32, f32) = (1.0, 6.0);

/// A profile's shade summed from 0 to `x` (m, any sign), for its box filter: `profile` its faces across one period
/// as (where each ends, its shade), the last one's end the period (PROFILE here; the stadium's roof sheet its own).
pub(crate) fn profile_sum(x: f32, profile: &[(f32, f32)]) -> f32 {
    let p = profile[profile.len() - 1].0;
    let period = (x / p).floor();
    let mut sum = period * profile.iter().fold((0.0, 0.0), |(sum, from), &(to, k)| (sum + (to - from) * k, to)).0;
    let (mut from, rest) = (0.0, x - period * p);
    for &(to, k) in profile {
        sum += (rest.min(to) - from).max(0.0) * k;
        from = to;
    }
    sum
}

/// Profiled steel sheet at (u across its profile, v along its ribs), worn by `w`. (albedo factor)
fn corrugated(u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    // the profile's faces, box-filtered over the footprint (exact: a far sheet is its mean, a near one never steps)
    let mean = profile_sum(CORRUGATION, &PROFILE) / CORRUGATION;
    let f = foot.max(1.0e-4);
    let relief = (profile_sum(u + 0.5 * f, &PROFILE) - profile_sum(u - 0.5 * f, &PROFILE)) / (f * mean);
    // the sheets: each row of them starts at its own place along v, each sheet its own tone, a few replaced (newer,
    // a little lighter and cooler), and a dark line where one laps over the next
    let (sw, sl) = SHEET;
    let si = (u / sw).floor();
    let row = h01(hash3_u32(si as i32, 0, 90, seed), 1) * sl;
    let sj = ((v - row) / sl).floor();
    let sh = hash3_u32(si as i32, sj as i32, 91, seed);
    let k = lod(sw, foot);
    let replaced = h01(sh, 2) < 0.06;
    let tone = 1.0 + k * (0.06 * (h01(sh, 1) - 0.5) + if replaced { 0.1 } else { 0.0 });
    let lap_at = v - row - sj * sl;
    let lap = edge(lap_at.min(sl - lap_at) - 0.008, foot, sl, 0.016 / sl);
    // the steel's own mottle, long streaks along its ribs and, worn, rust bleeding from the laps
    let mott = 0.05 * fbm(u, v, 2.0, 3, foot, seed ^ 92);
    let a = w.amount;
    let streak = 0.5 + 0.5 * gl(u, v * 0.04, 0.12, foot, seed ^ 93) + 0.3 * gl(u, v * 0.1, 0.5, foot, seed ^ 94);
    let mut c = vec3f(1.0, 1.0, 1.0) * (tone * relief * (1.0 + mott) * (1.0 - 0.25 * lap) * (1.0 - 0.12 * a * streak.clamp(0.0, 1.0)));
    if replaced {
        c = mul3(c, vec3f(0.98, 1.0, 1.03));
    }
    if a > 0.0 {
        let below = (lap_at.min(sl - lap_at)).abs();
        let rust = (1.0 - smooth(0.0, 0.3 + 0.9 * a, below)) * smooth(0.2, 0.6, gl(u, v * 0.2, 0.25, foot, seed ^ 95) + 0.4 * a - 0.2);
        c = mix3(c, mul3(c, vec3f(0.85, 0.62, 0.42)), 0.6 * rust);
    }
    c
}

// ---------------------------------------------------------------------------------------------------------------------
// Laid units: pavers and slabs

/// The cell under `x` of a row of cells `step` long whose every boundary is moved by up to `jitter` (under half the
/// step) by its own hash, keyed by `key`: (its index, where it starts, its length).
fn irregular(x: f32, step: f32, jitter: f32, key: i32, seed: u32) -> (i32, f32, f32) {
    let at = |i: i32| i as f32 * step + jitter * (2.0 * h01(hash3_u32(i, key, 31, seed), 1) - 1.0);
    let mut i = (x / step).floor() as i32;
    if x < at(i) {
        i -= 1;
    } else if x >= at(i + 1) {
        i += 1;
    }
    (i, at(i), at(i + 1) - at(i))
}

/// The light a laid unit (a paver, a slab) catches along its edges where it does not sit level with its neighbours:
/// each edge as (how far in from it the point is, m; the step up to the neighbour across it, m, positive where that one
/// stands proud). A proud neighbour keeps a strip of the sky's light off this unit's edge about 2.5 times the step wide
/// (a shade line along the joint), and a proud unit shows its lit arris about as wide as the step; each filtered over
/// the footprint `foot`. A factor on the albedo (this module's relief as light, its head).
fn steps(edges: [(f32, f32); 4], foot: f32) -> f32 {
    let f = foot.max(2.0e-4);
    let cover = |x: f32, x0: f32, x1: f32| ((x + 0.5 * f).min(x1) - (x - 0.5 * f).max(x0)).max(0.0) / f;
    let mut k = 1.0;
    for (x, step) in edges {
        if step > 0.0 {
            k *= 1.0 - 0.45 * cover(x, 0.0, 2.5 * step);
        } else if step < 0.0 {
            k *= 1.0 + 0.3 * cover(x, 0.0, -step);
        }
    }
    k
}

/// Pedestal pavers' side (m).
const PAVER: f32 = 0.6;
/// A paver joint's half on each side (m): 1.5 to 2.7 mm, and one joint in six opened by its pavers' creep another 2 to
/// 6 mm (`pavers`).
const PAVER_HALF: (f32, f32) = (0.0015, 0.0012);
const PAVER_OPENED: (f32, f32, f32) = (0.15, 0.002, 0.004);
/// The share of a paver deck that is open joint (about 5 mm a joint, the opened ones in).
const PAVER_JOINT_SHARE: f32 = 2.0 * (PAVER_HALF.0 + 0.5 * PAVER_HALF.1 + PAVER_OPENED.0 * (PAVER_OPENED.1 + 0.5 * PAVER_OPENED.2)) / PAVER;
/// The share of a paver deck under moss at full wear, where its joints are no longer drawn (`pavers`): 0.3 of the joints
/// mossy, a paver's four edges each beside one, the cushions' mean creep onto it about a millimetre (their fullness 0.4
/// on the mean, taken twice as it scales the creep too, a half for their rag, 13 mm at their full on the mean).
const PAVER_MOSS_SHARE: f32 = 4.0 * 0.3 * 0.4 * 0.4 * 0.5 * 0.013 / PAVER;

/// A roof's concrete pavers on pedestals round the floor's colour `base`, aging with `w`, and the slope of the face
/// under (u, v) (`Surface::tilt`). The deck is laid square, each joint line a few millimetres off its place and every
/// joint its own 3 to 5 mm, open: the dark void under the deck shows in it, and one joint in six has opened to 7 to
/// 17 mm, one in four is choked with grit and, with wear, some hold moss that creeps onto the pavers' edges. Each
/// paver its own tone and warmth, a washed face of small stones, its arris a little worn; every one sits a millimetre
/// or two off level on its pedestals and about one in four rocked: 2 to 7 mm proud or sunk, tilted by up to 5 mm
/// across, turned up to a third of a degree, and one in twelve laid crooked, turned up to 1.3 degrees and pushed a few
/// millimetres off its place, so its joints taper. A tilted face mirrors the sky and the floodlights off the deck's
/// mirror (on a wet deck the lights' columns break paver by paver), a proud one shows its lit arris and casts a shade
/// line on the one below, and after rain a sunk one holds a skin of water (darker, glossier) while a proud one has
/// shed it. About one corner in twelve is chipped off (2 to 11 cm, broken back to its stones). With wear:
/// grime and green along some joints far more than others, damp patches, black lichen dots in drifts, and one paver
/// in twenty-five replaced in another make (a newer paler grey, a buff, a darker grey), clean.
/// What reads at an HDRI's texels is what a paver's place does to its light: its face's slope in the mirror, its tone
/// and its water, its joints' width and fill, a chip of a few centimetres; the millimetres of its lip and its turn are
/// filtered over the footprint and show only near the camera, as in a photograph.
/// (albedo, gloss factor, roughness added, the face's slope along u and v, the share under a skin of rain)
fn pavers(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (Vec3f, f32, f32, (f32, f32), f32) {
    let (i, u0, pw) = irregular(u, PAVER, 0.005, 0, seed);
    let (j, v0, ph) = irregular(v, PAVER, 0.005, 1, seed);
    let (a, b) = (u - u0, v - v0);
    let unit = |i: i32, j: i32| hash3_u32(i, j, 32, seed);
    let h = unit(i, j);
    let rocked = |h: u32| h01(h, 1) < 0.25;
    // a paver's face off the deck's (m, proud positive): its level and its rise across u and across v
    let lay = |h: u32| {
        if rocked(h) {
            let d = (0.002 + 0.005 * h01(h, 2)) * if h01(h, 3) < 0.5 { -1.0 } else { 1.0 };
            (d, 0.005 * (2.0 * h01(h, 4) - 1.0), 0.005 * (2.0 * h01(h, 5) - 1.0))
        } else {
            (0.001 * (2.0 * h01(h, 14) - 1.0), 0.0015 * (2.0 * h01(h, 15) - 1.0), 0.0015 * (2.0 * h01(h, 16) - 1.0))
        }
    };
    let face = |h: u32, a: f32, b: f32, pw: f32, ph: f32| {
        let (d, su, sv) = lay(h);
        d + su * (a / pw - 0.5) + sv * (b / ph - 0.5)
    };
    // its turn in the deck's plane (its edges move by it about its middle) and a crooked one's push off its place
    let crooked = h01(h, 17) < 0.08;
    let turn = if crooked {
        (0.01 + 0.012 * h01(h, 18)) * if h01(h, 19) < 0.5 { -1.0 } else { 1.0 }
    } else if rocked(h) {
        0.006 * (2.0 * h01(h, 6) - 1.0)
    } else {
        0.0
    };
    let (pu, pv) = if crooked { (0.003 * (2.0 * h01(h, 20) - 1.0), 0.003 * (2.0 * h01(h, 21) - 1.0)) } else { (0.0, 0.0) };
    let (du, dv) = (turn * (b - 0.5 * ph) - pu, turn * (a - 0.5 * pw) - pv);
    // each joint keyed by itself (shared with the paver across it): its half on this side, whether it has opened, its
    // fill (grit, moss) and how much grime it gathers
    let jkey = |i: i32, j: i32, k: i32| hash3_u32(i, j, 33 + k, seed);
    let half = |jh: u32| PAVER_HALF.0 + PAVER_HALF.1 * h01(jh, 1) + if h01(jh, 2) < PAVER_OPENED.0 { PAVER_OPENED.1 + PAVER_OPENED.2 * h01(jh, 3) } else { 0.0 };
    let joints = [jkey(i, j, 0), jkey(i + 1, j, 0), jkey(i, j, 1), jkey(i, j + 1, 1)];
    let es = [a + du - half(joints[0]), pw - a - du - half(joints[1]), b - dv - half(joints[2]), ph - b + dv - half(joints[3])];
    let mut near_k = 0;
    for k in 1..4 {
        if es[k] < es[near_k] {
            near_k = k;
        }
    }
    let (e, jh) = (es[near_k], joints[near_k]);
    // (along the nearest joint, for its moss)
    let along = if near_k < 2 { v } else { u };
    let joint = edge(e, foot, PAVER, PAVER_JOINT_SHARE);
    let kp = lod(2.0 * PAVER, foot);
    // (a face's slope turns the one mirror ray a texel casts: only while a paver spans four texels or more, as its
    // joints are drawn, `edge`; past that a texel would take one of two or three pavers' slopes and a floodlight's
    // narrow column, sampled paver by paver, breaks into speckle)
    let kt = lod(PAVER, foot);
    let own = |a: f32, b: f32| face(h, a, b, pw, ph);
    let next = |di: i32, dj: i32, a: f32, b: f32| face(unit(i + di, j + dj), a, b, PAVER, PAVER);
    let lip = steps(
        [(es[0], next(-1, 0, PAVER, b) - own(0.0, b)), (es[1], next(1, 0, 0.0, b) - own(pw, b)), (es[2], next(0, -1, a, PAVER) - own(a, 0.0)), (es[3], next(0, 1, a, 0.0) - own(a, ph))],
        foot,
    );
    let lip = 1.0 + (lip - 1.0) * kp;
    let (level, su, sv) = lay(h);
    // (a far texel holds many pavers: their slopes' mean, the deck's own)
    let tilt = (kt * su / pw, kt * sv / ph);
    let replaced = w.amount > 0.0 && h01(h, 9) < 0.04;
    // a replaced paver's own make: a newer paler grey, a buff, a darker grey
    let (renew, rehue) = if replaced {
        match (h01(h, 12) * 3.0) as u32 {
            0 => (1.22, vec3f(0.98, 1.0, 1.03)),
            1 => (1.08, vec3f(1.07, 1.0, 0.86)),
            _ => (0.76, vec3f(1.0, 1.0, 1.01)),
        }
    } else {
        (1.0, vec3f(1.0, 1.0, 1.0))
    };
    // the paver: its own tone and warmth, a mottle read at its own offset, washed aggregate, pores, a worn arris
    let tone = 1.0 + kp * (0.16 * (h01(h, 7) - 0.5) + renew - 1.0);
    let warm = kp * (h01(h, 8) - 0.5);
    let (ox, oy) = offset(h);
    let mott = 1.0 + 0.07 * fbm(u + ox, v + oy, 0.25, 3, foot, seed ^ 34);
    // the face's grain: the washed stones thicker and thinner over it at one to four centimetres, and on about one paver
    // in five a soft darker stain of water and dirt over part of it
    let grain = 1.0 + 0.06 * gl(u + ox, v + oy, 0.015, foot, seed ^ 52) + 0.08 * gl(u + ox, v + oy, 0.04, foot, seed ^ 53);
    let stain = if h01(h, 22) < 0.2 { 1.0 - kp * 0.16 * smooth(0.0, 0.3, fbm(u + ox, v + oy, 0.2, 3, foot, seed ^ 54)) } else { 1.0 };
    let mott = mott * grain * stain;
    let s = 0.006;
    let ka = lod(2.0 * s, foot);
    let agg = if ka > 0.0 {
        let (d, sh) = voronoi_near(u / s, v / s, seed ^ 35);
        let stone = if h01(sh, 1) < 0.6 { 1.0 - smooth(0.3, 0.42, d) } else { 0.0 };
        1.0 + ka * stone * 0.4 * (h01(sh, 2) - 0.5)
    } else {
        1.0
    };
    let pores = 1.0 - 0.25 * smooth(0.6, 0.85, gl(u, v, 0.002, foot, seed ^ 36));
    let arris = 1.0 - 0.12 * (1.0 - smooth(0.0, 0.004, e)) * lod(0.012, foot);
    let make = vec3f(1.0 + (rehue.x - 1.0) * kp, 1.0, 1.0 + (rehue.z - 1.0) * kp);
    let tint = mul3(vec3f(1.0 + 0.05 * warm, 1.0, 1.0 - 0.07 * warm), make);
    let mut c = mul3(base, tint) * (tone * mott * agg * pores * arris * lip / 0.985);
    // a chipped corner: a corner in twelve broken off in a rough wedge 2 to 11 cm along its edges, its broken face back to
    // the stones and dirtier, darker into the corner where it is deepest
    let corner = (a + du > 0.5 * pw) as usize + 2 * (b - dv > 0.5 * ph) as usize;
    let ch = hash3_u32(i, j, 60 + corner as i32, seed);
    let mut chip = 0.0;
    if h01(ch, 1) < 0.08 {
        let r = 0.035 + 0.045 * h01(ch, 2);
        let kc = lod(2.0 * r, foot);
        if kc > 0.0 {
            let (rx, ry) = (r * (0.6 + 0.8 * h01(ch, 3)), r * (0.6 + 0.8 * h01(ch, 4)));
            let (x, y) = (es[corner & 1].max(0.0), es[2 + (corner >> 1)].max(0.0));
            let jag = 0.22 * gl(u, v, 0.008, foot, ch) + 0.12 * gl(u, v, 0.003, foot, ch ^ 7);
            let q = x / rx + y / ry + jag;
            // (its rim filtered over the footprint: the distance in from it about (1 - q) of the wedge's smaller side)
            let f = foot.max(2.0e-4);
            chip = kc * (0.5 + (1.0 - q) * rx.min(ry) / f).clamp(0.0, 1.0);
            let deep = kc * (1.0 - smooth(0.15, 0.55, q));
            c = c * (1.0 - chip * (0.45 + 0.4 * deep));
        }
    }
    if w.amount > 0.0 && !replaced {
        let a = w.amount;
        // grime and a green film along the joints, wider and darker where the deck stays damp, and along the joints
        // that gather it (some joints a lot, many hardly any)
        let gathers = 0.15 + 1.7 * h01(jh, 6) * h01(jh, 6);
        let damp = smooth(-0.15, 0.35, fbm(u, v, 2.5, 4, foot, seed ^ 39));
        let reach = 0.008 + 0.025 * damp * a;
        let near = (1.0 - smooth(0.0, reach, e)) * lod(0.02, foot);
        c = mix3(c, mul3(c, vec3f(0.62, 0.66, 0.52)), (0.7 * a * near * gathers).min(0.9));
        c = c * (1.0 - 0.14 * a * damp);
        // lichen and old dirt: soft dark blotches of a few centimetres to a decimetre, in drifts across the deck
        let drift = smooth(0.05, 0.3, fbm(u, v, 1.6, 4, foot, seed ^ 38) + 0.25 * a - 0.12);
        let blot = smooth(0.2, 0.45, fbm(u + ox, v + oy, 0.12, 3, foot, seed ^ 37)) * drift;
        c = mix3(c, mul3(c, vec3f(0.55, 0.56, 0.52)), 0.8 * blot);
    }
    // moss in some joints (more with wear), in cushions along them that creep 6 to 20 mm onto the pavers' edges; drawn
    // per joint while the joints are (`edge`'s fade), and past them the deck's mean, as the joints' own share is: a far
    // texel lands on one paver's nearest joint, and that joint's moss drawn over the whole footprint speckled the far
    // deck by the joints' hashes
    let kj = lod(PAVER, foot);
    let mossy = w.amount > 0.0 && h01(jh, 5) < 0.3 * w.amount;
    let mut moss = PAVER_MOSS_SHARE * w.amount.max(0.0) * (1.0 - kj);
    if mossy && kj > 0.0 {
        let km = lod(0.1, foot);
        // (cushions a decimetre or two long with bare stretches between, their rims ragged at a centimetre and soft; both
        // sides of a joint read the same cushions)
        let key = 3.7 * (near_k >> 1) as f32;
        let cushions = smooth(-0.1, 0.2, gn(along / 0.15, key, jh)) * km + 0.4 * (1.0 - km);
        let rag = 0.5 + 0.5 * gl(along, key, 0.012, foot, jh ^ 9);
        let creep = (0.006 + 0.014 * h01(jh, 7)) * cushions * rag;
        let soft = foot.max(0.003);
        moss += kj * cushions * (1.0 - smooth(creep - soft, creep + soft, e)) * (1.0 - joint);
    }
    if moss > 0.0 {
        c = mix3(c, vec3f(0.045, 0.06, 0.025), 0.85 * moss);
    }
    // the rain still on the deck: a sunk paver holds a skin of it, a proud one has shed it. The skin is a wet patch's film
    // (`Surface::skin`, a share of the paver: the room joins it to its wet patches, so a sunk paver inside one is as wet
    // as its neighbours, not darker again); a shed one is a touch paler and duller
    let mut sheen = 1.0 + kp * 0.3 * (h01(h, 13) - 0.5);
    let mut skin = 0.0;
    if w.rain > 0.0 {
        let k = (3.0 * w.rain).min(1.0) * kp;
        let held = smooth(0.0005, 0.003, -level) - smooth(0.0005, 0.003, level);
        c = c * (1.0 + 0.04 * k * (-held).max(0.0));
        sheen *= 1.0 - 0.3 * k * (-held).max(0.0);
        skin = PAVER_SKIN * k * held.max(0.0);
    }
    // the dew: each paver its own dampness (its own porosity, how much of the morning's sun and wind it has had),
    // a sunk one wetter, damp longest along its edges where the joint keeps the water, in the deck's slow lows more
    if w.dew > 0.0 {
        let sunk = rocked(h) && level < 0.0;
        let soaks = (0.25 + 0.75 * h01(h, 10) + if sunk { 0.35 } else { 0.0 }).min(1.0);
        // (a far paver its mean)
        let soaks = 0.62 + (soaks - 0.62) * kp;
        let rag = 0.5 + 0.5 * gl(u, v, 0.12, foot, seed ^ 50);
        // (some pavers keep a wide damp border, some have dried to their edges)
        let rim = (1.0 - smooth(0.0, (0.04 + 0.1 * rag) * (0.2 + 1.3 * h01(h, 11)), e)) * lod(0.08, foot);
        let low = smooth(-0.25, 0.3, fbm(u, v, 3.0, 3, foot, seed ^ 51));
        let wet = (w.dew * (soaks * (0.7 + 0.3 * low) + 0.6 * rim)).min(1.0);
        c = c * (1.0 - DEW_DARKENS * wet);
        sheen *= 1.0 + DEW_SHEEN * wet;
    }
    // the open joint: the shade under the deck, darker with the water it holds; grit chokes one in four near its top (a
    // grey-brown in the joint's shade), and moss has its own
    let void = if h01(jh, 4) < 0.25 { vec3f(0.1, 0.092, 0.078) * (1.0 - 0.35 * w.dew) } else { vec3f(0.035, 0.034, 0.03) * (1.0 - 0.4 * w.dew) };
    let void = if mossy { mix3(void, vec3f(0.04, 0.055, 0.022), 0.7) } else { void };
    let matt = (1.0 - joint) * (1.0 - 0.3 * (1.0 - pores)) * (1.0 - 0.6 * chip) * (1.0 - 0.7 * moss);
    (mix3(c, void, joint), sheen * matt, 0.06 + 0.3 * joint + 0.25 * chip + 0.3 * moss, tilt, skin * (1.0 - joint))
}

/// The share of a sunk paver's face its skin of rain covers (`pavers`, `Surface::skin`): the water lies over its low
/// side and its middle, its high rim dry (a quarter darker over the face as a whole, as the film darkens it by
/// `Room`'s PUDDLE_DARKENS 0.45).
const PAVER_SKIN: f32 = 0.55;

/// How much darker a laid unit or a slab is soaked by dew than dry (`Weather::dew` 1), and how much more it mirrors
/// (a factor on its gloss less one): soaked concrete is near half as dark again and takes a faint sheen, never a film's.
const DEW_DARKENS: f32 = 0.45;
const DEW_SHEEN: f32 = 0.8;

/// The dew on a floor that is not laid units (`Weather::dew`) at (u, v): (a factor on its albedo, on its gloss). Even
/// but for the slab's slow lows, which stay damp longest.
fn dew_on(u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (f32, f32) {
    if !(w.dew > 0.0) {
        return (1.0, 1.0);
    }
    let low = smooth(-0.25, 0.3, fbm(u, v, 3.0, 3, foot, seed ^ 51));
    let wet = w.dew * (0.75 + 0.25 * low);
    (1.0 - 0.9 * DEW_DARKENS * wet, 1.0 + DEW_SHEEN * wet)
}

/// Stone slabs' courses (m): their step and how far each boundary moves (both ends moving, a course is 0.6 to 1.3 m
/// wide).
const COURSE: (f32, f32) = (0.95, 0.175);
/// Travertine's pits (`stone_slabs`): the share of a slab's face in its fine pits (1 to 2 cm, drawn out along the
/// bedding) and in its larger voids (5 to 12 cm, soft-edged), each its noise's share over its threshold, which a far
/// slab keeps as its mean.
const FINE_PITS: f32 = 0.036;
const VOIDS: f32 = 0.022;

/// How much of the joint `width` wide beyond a unit's edge (`e`, the distance in from that edge, m: the joint lies at
/// `e` from -width to 0) a texel whose footprint is `foot` takes: its band under a tent a footprint either side, as a
/// texel's light spreads into its neighbours'. A joint narrower than the footprint shows as faint as its share and
/// spread over two or three texels, never as a stair of whole dark texels (a step's box filter, `edge`, took everything
/// past the edge as joint and each texel alone).
fn band(e: f32, width: f32, foot: f32) -> f32 {
    let f = foot.max(2.0e-4);
    // the tent's integral from -inf to t, a footprint either side of 0
    let below = |t: f32| {
        let t = (t / f).clamp(-1.0, 1.0);
        if t < 0.0 { 0.5 * (1.0 + t) * (1.0 + t) } else { 1.0 - 0.5 * (1.0 - t) * (1.0 - t) }
    };
    below(-e) - below(-width - e)
}
/// The share of a slab floor that is joint (about 11 mm a joint, the slabs about 0.95 x 1.5 m).
const SLAB_JOINT_SHARE: f32 = 0.011 / 0.95 + 0.011 / 1.5;

/// Stone slabs round the floor's colour `base` (travertine: a castle's terrace), aging with `w`: laid in courses of
/// their own widths across v, each course of slabs its own mean length along u, every boundary moved by its own hash,
/// so no two joints line up as a grid's; joints 8 to 14 mm of dark worn mortar. Each slab its own tone and warmth,
/// bedding streaks along it and its pits (travertine's voids, drawn out along the bedding, dark with dirt), its face
/// worn smooth, a cloudy mottle and a grain of light and dark specks over it, its larger voids (4 to 8 cm, ragged)
/// dark; one slab in four is an older, greyer stone. About one in four is sunk or proud
/// by 3 to 9 mm, tilted by up to 5 mm across, a little askew; one in four has a corner knocked off and one in eight a
/// crack across. With wear grime in the pits and a grey film on the older slabs, green in the joints and the damp
/// patches. Each joint is filtered as the band it is (`band`). (albedo, gloss factor, roughness added, the share in pits)
fn stone_slabs(base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (Vec3f, f32, f32, f32) {
    let (c, v0, ch) = irregular(v, COURSE.0, COURSE.1, 2, seed);
    // the slab of course `c` under `u`: its index, start, length and hash
    let slab = |c: i32, u: f32| {
        let k = hash3_u32(c, 0, 40, seed);
        let len = 1.0 + 1.0 * h01(k, 1);
        let shift = len * h01(k, 2);
        // (a course's slabs are 1 to 2 m long on the mean, each 0.65 to 1.35 times that)
        let (i, u0, l) = irregular(u + shift, len, 0.175 * len, 7 * c + 3, seed);
        (i, u0 - shift, l, hash3_u32(i, c, 41, seed))
    };
    let (i, u0, sl, h) = slab(c, u);
    let (a, b) = (u - u0, v - v0);
    let laid = |h: u32| h01(h, 1) < 0.25;
    // a slab's face off the floor's (m, proud positive) at (a, b) of a slab (sl, ch)
    let face = |h: u32, a: f32, b: f32, sl: f32, ch: f32| {
        if !laid(h) {
            return 0.0;
        }
        let d = (0.003 + 0.006 * h01(h, 2)) * if h01(h, 3) < 0.6 { -1.0 } else { 1.0 };
        d + 0.005 * (2.0 * h01(h, 4) - 1.0) * (a / sl - 0.5) + 0.005 * (2.0 * h01(h, 5) - 1.0) * (b / ch - 0.5)
    };
    let turn = if laid(h) { 0.008 * (2.0 * h01(h, 6) - 1.0) } else { 0.0 };
    let (du, dv) = (turn * (b - 0.5 * ch), turn * (a - 0.5 * sl));
    // each joint's half on this side: along the course keyed by the joint, between the courses by the slab
    let half = |k: u32| 0.004 + 0.003 * h01(k, 1);
    let el = a + du - half(hash3_u32(i, c, 42, seed));
    let er = sl - a - du - half(hash3_u32(i + 1, c, 42, seed));
    let eb = b - dv - half(hash3_u32(i, c, 43, seed));
    let et = ch - b + dv - half(hash3_u32(i, c, 44, seed));
    // a corner knocked off: a ragged line across the corner, the mortar under it
    let chip = if h01(h, 10) < 0.25 {
        let (ca, cb) = (if h01(h, 11) < 0.5 { a } else { sl - a }, if h01(h, 12) < 0.5 { b } else { ch - b });
        ca + cb - (0.03 + 0.07 * h01(h, 13)) + 0.01 * gl(u, v, 0.02, foot, h)
    } else {
        f32::INFINITY
    };
    let e = el.min(er).min(eb).min(et).min(chip);
    // each joint as its band, both its halves (a knocked-off corner: the mortar past its line)
    let joints = [(el, hash3_u32(i, c, 42, seed)), (er, hash3_u32(i + 1, c, 42, seed)), (eb, hash3_u32(i, c, 43, seed)), (et, hash3_u32(i, c, 44, seed))];
    let banded = joints.iter().fold(0.0f32, |most, &(e, k)| most.max(band(e, 2.0 * half(k), foot)));
    let chipped = (0.5 - chip / foot.max(2.0e-4)).clamp(0.0, 1.0);
    let kj = lod(COURSE.0, foot);
    let joint = kj * banded.max(chipped) + (1.0 - kj) * SLAB_JOINT_SHARE;
    let ks = lod(2.0 * COURSE.0, foot);
    let own = |a: f32, b: f32| face(h, a, b, sl, ch);
    // the neighbours: along the course the slabs before and after, across it the slab of the next course here (its
    // near edge: the top of the course below, the foot of the one above)
    let across = |c: i32, b: f32| {
        let (_, n0, nl, nh) = slab(c, u);
        face(nh, u - n0, b, nl, COURSE.0)
    };
    let (_, _, pl, ph) = slab(c, u0 - 1.0e-3);
    let (_, _, nl, nh) = slab(c, u0 + sl + 1.0e-3);
    let lip = steps(
        [(el, face(ph, pl, b, pl, ch) - own(0.0, b)), (er, face(nh, 0.0, b, nl, ch) - own(sl, b)), (eb, across(c - 1, COURSE.0) - own(a, 0.0)), (et, across(c + 1, 0.0) - own(a, ch))],
        foot,
    );
    let lip = 1.0 + (lip - 1.0) * ks;
    // the stone: its own tone and warmth (cream to grey; one slab in four an older, greyer one), faint bedding
    // streaks along the slab, a cloudy mottle at a few centimetres, its pits, fine pitting
    let old = h01(h, 17) < 0.25;
    let tone = 1.0 + ks * (0.2 * (h01(h, 7) - 0.5) - if old { 0.22 } else { 0.0 });
    let warm = ks * (h01(h, 8) - 0.5 - if old { 0.4 } else { 0.0 });
    let (ox, oy) = offset(h);
    let bed = 1.0 + 0.03 * gl((u + ox) * 0.3, v + oy, 0.03, foot, seed ^ 44) + 0.05 * fbm(u + ox, v + oy, 0.4, 3, foot, seed ^ 45);
    let mott = 1.0 + 0.16 * fbm(u + ox, v + oy, 0.08, 3, foot, seed ^ 47) + 0.12 * fbm(u + ox, v + oy, 0.35, 2, foot, seed ^ 49);
    let kv = lod(0.012, foot);
    let pit = smooth(0.45, 0.65, gn((u + ox) / 0.02, (v + oy) / 0.009, seed ^ 42)) * kv + (1.0 - kv) * FINE_PITS;
    // the larger voids, ragged at three centimetres
    let kw = lod(0.1, foot);
    let void = if kw > 0.0 {
        let rag = 0.3 * gl(u + ox, v + oy, 0.03, foot, seed ^ 51);
        smooth(0.5, 0.7, gn((u + ox) / 0.12, (v + oy) / 0.05, seed ^ 50) + rag) * kw + (1.0 - kw) * VOIDS
    } else {
        VOIDS
    };
    let fine = 1.0 - 0.15 * smooth(0.6, 0.85, gl(u, v, 0.003, foot, seed ^ 43));
    // the grain: light and dark specks from a few millimetres to four centimetres
    let grain = 1.0 + 0.15 * gl(u + ox, v + oy, 0.004, foot, seed ^ 52) + 0.2 * gl(u + ox, v + oy, 0.015, foot, seed ^ 53) + 0.3 * gl(u + ox, v + oy, 0.04, foot, seed ^ 54);
    // a crack across one slab in eight, wandering, a dark hairline
    let crack = if h01(h, 14) < 0.125 {
        let ang = h01(h, 15) * std::f32::consts::PI;
        let off = (h01(h, 16) - 0.5) * 0.5 * sl.min(ch);
        let dist = ((a - 0.5 * sl) * ang.cos() + (b - 0.5 * ch) * ang.sin() - off + 0.01 * gl(a, b, 0.08, foot, h ^ 5)).abs();
        let cw = 0.0008f32.max(0.5 * foot);
        (1.0 - smooth(0.0, cw, dist)) * (0.0008 / cw)
    } else {
        0.0
    };
    let tint = vec3f(1.0 + 0.06 * warm, 1.0 + 0.01 * warm, 1.0 - 0.1 * warm);
    let mut col = mul3(base, tint) * (tone * bed * mott * fine * grain * (1.0 - 0.55 * pit) * (1.0 - 0.35 * void) * (1.0 - 0.6 * crack) * lip / 0.93);
    // the mortar: dark, worn back, dirty
    let mut mortar = mul3(base, vec3f(0.3, 0.29, 0.27)) * (1.0 + 0.2 * gl(u, v, 0.01, foot, seed ^ 46));
    if w.amount > 0.0 {
        let a = w.amount;
        // grime in the pits and a grey film on the older slabs, green in the joints and the damp
        col = mix3(col, mul3(col, vec3f(0.5, 0.49, 0.47)), a * (0.6 * pit + 0.3 * void + if old { 0.25 } else { 0.0 }));
        let damp = smooth(-0.1, 0.4, fbm(u, v, 3.0, 4, foot, seed ^ 48));
        col = col * (1.0 - 0.12 * a * damp);
        let near = (1.0 - smooth(0.0, 0.01 + 0.02 * damp, e)) * lod(0.02, foot);
        col = mix3(col, mul3(col, vec3f(0.6, 0.64, 0.5)), 0.6 * a * near);
        mortar = mix3(mortar, mul3(mortar, vec3f(0.55, 0.62, 0.45)), a * damp);
    }
    let pits = (1.0 - (1.0 - pit) * (1.0 - void)) * (1.0 - joint);
    (mix3(col, mortar, joint), (1.0 - 0.8 * joint) * (1.0 - 0.5 * pits), 0.03 + 0.2 * joint + 0.1 * pits, pits)
}

/// Wear the room's geometry lays over any material: on a floor grime in a band along its seams with the walls (its
/// width wandering, darker where it is narrow) and a lighter fluff of dust beyond it; on a wall a grime band over the
/// floor and kick marks under 25 cm. (albedo factor, roughness added)
fn weather(w: &Weather, u: f32, v: f32, foot: f32, seed: u32) -> (Vec3f, f32) {
    if w.amount <= 0.0 || w.side == Side::Ceiling {
        return (vec3f(1.0, 1.0, 1.0), 0.0);
    }
    let a = w.amount;
    // (past the dust on a floor, over the kick marks on a wall, wear leaves the surface as it is)
    if (w.side == Side::Floor && w.seam_m > 0.5) || (w.side == Side::Wall && w.seam_m > 0.25) {
        return (vec3f(1.0, 1.0, 1.0), 0.0);
    }
    let grunge = grunge(u, v, 0.4, foot, seed ^ 60);
    if w.side == Side::Floor {
        let (grime, dust) = seam_grime(u, v, w.seam_m, grunge, seed ^ 61);
        let c = vec3f(1.0, 1.0, 1.0) * (1.0 - 0.55 * a * grime) + vec3f(0.06, 0.055, 0.05) * (a * dust);
        (c, 0.25 * a * (grime + dust))
    } else {
        let band = skirting_band(w.seam_m, grunge);
        let kick = kick_marks(u, v, w.seam_m, foot, seed ^ 62);
        // (the grime a little warm, as much as it is there)
        let c = mix3(vec3f(1.0, 1.0, 1.0), vec3f(1.0, 0.99, 0.97), a * band) * ((1.0 - 0.25 * a * band) * (1.0 - 0.4 * a * kick));
        (c, 0.1 * a * kick)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Leaks

/// The leaks the material `m` takes at (u, v) on a wall or, along an open edge, a ceiling (worn by `w`): from the
/// wall's top dark grime, turning to green and brown moss where daylight and rain come in (within a few metres of an
/// opening) with a mossy band where the water collects at the foot; on cast concrete a pale wash of lime from the
/// panels' joints and rust from the tie holes' ends; on brick a wash of cement from the top; on a ceiling (a deck's
/// soffit) streaks of grime and lime in from its open edges. Walls of other materials keep their own (plaster's columns).
fn leaks(c: Vec3f, m: RoomMaterial, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Vec3f {
    let a = w.amount;
    if a <= 0.0 || !matches!(m, RoomMaterial::FormConcrete | RoomMaterial::Brick) {
        return c;
    }
    // moss grows where light and rain reach: near an opening
    let moss_share = if w.open_m.is_finite() { 1.0 - smooth(3.0, 10.0, w.open_m) } else { 0.0 };
    let share = (0.2 + 0.8 * a).min(0.95);
    let mut c = c;
    let stain = |c: Vec3f, cov: f32, near: f32, moss: f32, u: f32, d: f32| wet_stain(c, cov, near, moss, u, d, foot, seed);
    let wash = |c: Vec3f, cov: f32| mix3(c, vec3f(0.72, 0.71, 0.68), 0.35 * cov);
    match w.side {
        Side::Wall if w.top_m.is_finite() => {
            let height = w.seam_m + w.top_m;
            let reach = (0.8 + 4.5 * a).min(0.6 * height);
            let moss = moss_share * (0.55 + 0.45 * smooth(-0.3, 0.3, gl(u, 0.0, 2.5, foot, seed ^ 72)));
            // the mossy band where the water collects at the foot, its upper edge in tufts
            if moss > 0.0 && w.seam_m < 0.8 {
                let (f, lost) = runs(u, w.seam_m, foot, seed ^ 73);
                let band = over(f, -0.6 + 1.2 * w.seam_m / (0.15 + 0.4 * a), lost) * smooth(-0.5, 0.2, gl(u, 0.0, 1.5, foot, seed ^ 74));
                c = stain(c, 0.8 * band * moss, 0.0, 1.0, u, w.seam_m);
            }
            if m == RoomMaterial::FormConcrete {
                // lime from the panels' horizontal joints (2.4 m), under the top
                let joint = (v / 2.4).ceil() * 2.4;
                if joint < height - 0.05 {
                    let (cov, _) = curtain(u, joint - v, foot, 0.6, 0.1 + 0.5 * a, 0.1 + 0.3 * a, true, seed ^ 75);
                    c = wash(c, cov);
                }
                // rust from the ends of the tie rods (holes 0.6 m apart, 0.3 m in)
                let (cov, near) = from_holes(u, v, height, foot, 0.6, 0.3, 0.15 + 0.9 * a, 0.02 + 0.16 * a, seed ^ 76);
                if cov > 0.0 {
                    let rust = mix3(vec3f(0.30, 0.16, 0.08), vec3f(0.15, 0.075, 0.04), near);
                    c = mix3(c, rust, 0.85 * cov);
                }
            } else {
                // a wash of cement from the top, its drips
                let (cov, _) = curtain(u + 13.0, w.top_m, foot, 0.7, 0.3 + 0.9 * a, 0.15 + 0.4 * a, true, seed ^ 77);
                c = wash(c, cov);
            }
            let (cov, near) = curtain(u, w.top_m, foot, 0.9, reach, share, true, seed ^ 78);
            stain(c, cov, near, moss, u, w.top_m)
        }
        Side::Ceiling if w.open_m.is_finite() => {
            // the deck's edges: water creeps in under them before it drips; lime first, then grime. Each open edge
            // hangs its own (by its own place along it), so where two meet at a corner both lie over each other.
            let reach = 0.3 + 1.2 * a;
            let open = || w.mouths.iter().filter(|(d, _)| d.is_finite());
            for &(d, u) in open() {
                let (cov, _) = curtain(u + 7.0, d, foot, 0.5, 0.6 * reach, 0.1 + 0.4 * a, false, seed ^ 79);
                c = wash(c, cov);
            }
            for &(d, u) in open() {
                let (cov, near) = curtain(u, d, foot, 0.9, reach, share, false, seed ^ 80);
                c = stain(c, cov, near, 0.3 * moss_share, u, d);
            }
            c
        }
        _ => c,
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Cladding

/// Painted profiled steel sheet (`RoomHut::cladding`, a stair head's or a plant room's walls), across its ribs: one
/// period of the trapezoid, m, and its faces in order from a crest's start: (where each ends, how much of the light it
/// takes). The crest and the pan face out and take the sky; the webs between them stand edge-on to the wall and take
/// less, the one turned from the light the least.
const RIB_PERIOD: f32 = 0.2;
const RIB_FACES: [(f32, f32); 4] = [(0.035, 1.08), (0.065, 0.66), (0.165, 1.0), (0.2, 0.84)];
/// The sheets' width across the ribs (m): each its own run of paint, lapped over the next at a rib.
const SHEET_WIDTH: f32 = 1.0;

/// The light the profile's faces take, summed from 0 to `x` (m, any sign): its box filter's integral.
fn rib_light_to(x: f32) -> f32 {
    let whole = (x / RIB_PERIOD).floor();
    let (mut sum, mut from) = (0.0, 0.0);
    let mut period = 0.0;
    for &(to, k) in &RIB_FACES {
        period += (to - from) * k;
        from = to;
    }
    let rest = x - whole * RIB_PERIOD;
    from = 0.0;
    for &(to, k) in &RIB_FACES {
        sum += (rest.min(to) - from).max(0.0) * k;
        from = to;
    }
    whole * period + sum
}

/// A wall of painted profiled steel sheet of colour `paint` at `u` (m along the wall, across the ribs) and `v` (m up
/// from the floor), seen at the footprint `foot`, worn by `w`: the ribs' faces box-filtered over the footprint (a far
/// wall is its mean colour, a near one never steps), each sheet its own run of the paint with a dark line where it
/// laps the next and one in twenty a newer, cleaner sheet, grime washed down the ribs from the top in streaks, and
/// the wear along the foot every wall takes (`weather`). Its mean over a wall is `paint`. With it, the share of the
/// albedo the sheet's relief makes (its ribs, its laps and each sheet's tone): what a door or a louvre set in the wall
/// does not take (`Room::hut_face`), where its grime and wear it does.
pub fn cladding(paint: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> (Surface, f32) {
    let f = foot.max(1.0e-4);
    let mean = rib_light_to(RIB_PERIOD) / RIB_PERIOD;
    let ribs = (rib_light_to(u + 0.5 * f) - rib_light_to(u - 0.5 * f)) / (f * mean);
    // the sheets, each its own tone; a newer one cleaner; the lap a dark line a centimetre wide on its rib
    let sheet = (u / SHEET_WIDTH).floor() as i32;
    let h = hash3_u32(sheet, 0, 0x6c61_6464, seed);
    let k = lod(SHEET_WIDTH, foot);
    let newer = h01(h, 1) < 0.05;
    let tone = 1.0 + k * (0.05 * (h01(h, 2) - 0.5) + if newer { 0.06 } else { 0.0 });
    let at = u - sheet as f32 * SHEET_WIDTH;
    let lap = edge(at.min(SHEET_WIDTH - at) - 0.005, foot, SHEET_WIDTH, 0.01 / SHEET_WIDTH);
    // grime run down the pans from the top (`w.top_m` over the point), long and narrow, less on a newer sheet
    let a = w.amount * if newer { 0.3 } else { 1.0 };
    let runs = (0.5 + 0.5 * gl(u, v * 0.05, 0.15, foot, seed ^ 0x51) + 0.25 * gl(u, v * 0.2, 0.6, foot, seed ^ 0x52)).clamp(0.0, 1.0);
    let from_top = 1.0 - smooth(0.0, 1.5 + 1.5 * runs, w.top_m);
    let grime = a * (0.08 * runs + 0.12 * from_top * runs);
    let mottle = 1.0 + 0.03 * fbm(u, v, 1.5, 3, foot, seed ^ 0x53);
    let relief = ribs * tone * (1.0 - 0.3 * lap);
    let c = paint * (ribs * tone * mottle * (1.0 - 0.3 * lap) * (1.0 - grime));
    let c = mix3(c, mul3(c, vec3f(0.97, 0.95, 0.9)), (4.0 * grime).min(1.0));
    let (wc, wr) = weather(w, u, v, foot, seed);
    let albedo = mul3(c, wc);
    (Surface { albedo: vec3f(albedo.x.clamp(0.0, 1.0), albedo.y.clamp(0.0, 1.0), albedo.z.clamp(0.0, 1.0)), gloss: 1.0, roughness: wr, pits: 0.0, tilt: (0.0, 0.0), skin: 0.0 }, relief)
}

/// The surface of material `m` (its mean colour `base`) at (u, v) seen at footprint `foot` (m), worn by `w`.
pub fn surface(m: RoomMaterial, base: Vec3f, u: f32, v: f32, foot: f32, w: &Weather, seed: u32) -> Surface {
    let (mut pits, mut tilt, mut skin) = (0.0, (0.0, 0.0), 0.0);
    let (c, gloss, rough) = match m {
        RoomMaterial::Plaster => (plaster(base, u, v, foot, w, seed), 1.0, 0.0),
        RoomMaterial::Brick => match w.barrel {
            // (a barrel's old brick in relief: its slope turns the face's normal, `Room::radiance` lights it)
            Some(barrel) => {
                let (c, slope) = barrel_brick(base, u, v, foot, w, barrel, seed);
                tilt = slope;
                (c, 1.0, 0.0)
            }
            None => (brick(base, u, v, foot, w, seed), 1.0, 0.0),
        },
        RoomMaterial::PaintedBrick => (painted_brick(base, u, v, foot, w, seed), 1.0, 0.0),
        RoomMaterial::FormConcrete => (base * form_concrete(u, v, foot, w.uneven, w.look, seed), 1.0, 0.0),
        RoomMaterial::PolishedConcrete => polished_concrete(base, u, v, foot, w, seed),
        RoomMaterial::Terrazzo => (mul3(base, terrazzo(u, v, foot, seed)), 1.0, 0.0),
        RoomMaterial::Epoxy => {
            let (k, g, r) = epoxy(u, v, foot, seed);
            (base * k, g, r)
        }
        RoomMaterial::Corrugated => (mul3(base, corrugated(u, v, foot, w, seed)), 1.0, 0.0),
        RoomMaterial::Pavers => {
            let (c, gloss, rough, slope, held) = pavers(base, u, v, foot, w, seed);
            (tilt, skin) = (slope, held);
            (c, gloss, rough)
        }
        RoomMaterial::DeckConcrete => deck_concrete(base, u, v, foot, w, seed),
        RoomMaterial::StoneSlabs => {
            let (c, gloss, rough, held) = stone_slabs(base, u, v, foot, w, seed);
            pits = held;
            (c, gloss, rough)
        }
        _ if m.wood() => wood(m, base, u, v, foot, seed),
        _ => (base, 1.0, 0.0),
    };
    let c = leaks(c, m, u, v, foot, w, seed);
    let (wc, wr) = weather(w, u, v, foot, seed);
    let albedo = mul3(c, wc);
    // (the pavers soak the dew themselves, each its own way)
    let (dew, gloss) = if m == RoomMaterial::Pavers || !(w.dew > 0.0) {
        (1.0, gloss)
    } else {
        let (k, g) = dew_on(u, v, foot, w, seed);
        (k, gloss * g)
    };
    let albedo = albedo * dew;
    Surface { albedo: vec3f(albedo.x.clamp(0.0, 1.0), albedo.y.clamp(0.0, 1.0), albedo.z.clamp(0.0, 1.0)), gloss: gloss * (1.0 - wr).max(0.0), roughness: rough + wr, pits, tilt, skin }
}

