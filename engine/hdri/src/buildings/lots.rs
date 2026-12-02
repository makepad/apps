//! The city round the viewer: a lattice of blocks and streets, each block cut into lots, each lot a building of a
//! few boxes (body, podium, set-back section, plant) with its style.
//!
//! The lot rules are the skyline's (engine/skyline/src/city.rs), rewritten for the CPU: heights heavy-tailed toward
//! downtown, a district noise, set-backs, roof boxes, curtain walls on some towers. Boxes and styles are worked out
//! once here, so a ray walks a table.
//!
//! Frame: x east, y up (the street at 0), z south. The viewer's building stands on the block whose north building
//! line is z 0, centred on x 0.
use makepad_draw::*;

use super::relief::{Balc, Front, Relief};
use super::street::Profile;
use crate::noise::{hash3_u32, value2};
use crate::patterns::h01;
use crate::BuildingsParams;

/// A building's type (the plan's numbering: 1 to 6, 5 plain).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 1: a glass office tower, a mullion grid over dark or tinted glass with spandrel bands.
    Glass,
    /// 2: a frame tower, piers and spandrels of concrete or stone round recessed windows.
    Frame,
    /// 3: a residential tower in render, balconies cantilevered in stacks or loggias cut into it.
    Tower,
    /// 4: a modernist slab, long and thin, a balcony band along each storey with dividers between the homes.
    Slab,
    /// 5: mid-rise flats in render, punched windows.
    Flats,
    /// 6: pre-war masonry, brick or stone, tall windows with sills and lintels, a cornice, shopfronts.
    Masonry,
    /// 7: a contemporary mid-rise: panels over a glazed ground storey, ribbon windows along each storey or punched ones
    /// each at a place of its own in its bay, offices behind them.
    Contemporary,
}

/// A lot's use (the owner's zoning, from the District setting): offices, a hotel, shops under homes, homes. It picks
/// the kind, the ground storey, the windows and the rooms behind them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Office,
    Hotel,
    Mixed,
    Homes,
}

/// What a facade's wall is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wall {
    Panel,
    Concrete,
    Render,
    Brick,
    Stone,
}

/// One building's look, drawn from its lot's hash.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub kind: Kind,
    pub wall: Wall,
    pub seed: u32,
    /// The ground storey's height, the storeys' above it, a bay's width (m).
    pub ground: f32,
    pub storey: f32,
    pub bay: f32,
    /// The wall's albedo, the trim's (mullions, frames, sills, cornice), the glass's tint, the roof's.
    pub base: Vec3f,
    pub trim: Vec3f,
    pub glass: Vec3f,
    pub roof: Vec3f,
    /// The glass's reflectance head on (0.04 plain, up to 0.35 coated).
    pub f0: f32,
    /// A window's width as a share of its bay, its sill and head as heights in its storey (m).
    pub win: f32,
    pub sill: f32,
    pub head: f32,
    /// A mullion's or a frame's width (m), the window's depth behind the wall's face (m).
    pub mullion: f32,
    pub reveal: f32,
    /// How far the panes' planes wander (radians).
    pub wobble: f32,
    /// A shopfront ground storey.
    pub shops: bool,
    /// In the foreground: drawn in full (rooms behind the glass, jambs, the walls' materials, its glass mirroring the
    /// kit), else a mass with its grid's mean pattern.
    pub detail: bool,
    /// Its balconies, AC boxes, fire escapes, cornice (relief.rs), on the faces its parts' `shell` names.
    pub relief: Relief,
    /// Its courses (the Poly Haven kits' stack): a plinth this high (m), a band along each storey's sills this tall.
    pub plinth: f32,
    pub band: f32,
    /// A warehouse (masonry: tall storeys, wide arched windows of many panes, loading doors); exterior louvres on its
    /// windows; its corners: 0 like its sides, 1 a window wrapping round, 2 a solid pier, 3 quoins.
    pub ware: bool,
    pub louvre: bool,
    pub corner: u8,
    pub zone: Zone,
    /// An office's facade (Portland's towers): a frame's 1 a precast grid of wide windows deep in their frames, 2 piers
    /// standing proud (`reveal` deep) with the spandrels and the glass set back between them, 3 spandrel bands proud
    /// over a ribbon of glass; a curtain wall's 1 opaque spandrel panels and pressure caps `reveal` proud; 0 none.
    pub sys: u8,
}

/// A part's role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Body,
    Podium,
    /// A plant room or lift overrun: louvred metal.
    Plant,
    /// The viewer's own building: casts shadows and shows in glass, never seen from inside.
    Viewer,
    /// The box round a roof's plant: no surface; a ray that misses it skips the `var` parts that follow it.
    Group,
    /// A stair head: the building's wall, a door (`var`: the side it faces, as facade.rs counts sides).
    Head,
    /// The slab over a stair head or a plant room, overhanging it: the light cap that reads furthest.
    Cap,
    /// A packaged rooftop unit on its skid: `var` fans on top, a dark coil at one end.
    Unit,
    /// A water tank on legs: a stand, a cylinder, a shallow cone (`trace::hit_tank`); `var` its kind.
    Tank,
    /// A field of solar rows (tilted panels in strips along x, walkways between).
    Solar,
    /// A split condenser on its rack by the parapet, its fan on the side `var` faces.
    Split,
    /// A vent stack or a small housing.
    Vent,
    /// A glazed skylight on its curb.
    Skylight,
    /// A mast's ballast box, its pole, a drum dish on it (`var`: the side it faces).
    Ballast,
    Pole,
    Drum,
    /// The box round all of a lot's parts and the relief before them: as a group, for the walk's sake only (last, so
    /// the others keep the numbers their hashes take).
    Lot,
    /// A tower crane's lattice: its mast and tower head (`var` 1), its jib (`var` 1 toward +x, 2 toward -x) and counter-jib
    /// (0); its cab and
    /// counterweights are `Ballast`.
    Mast,
    Jib,
    /// What stands on the street (life.rs): a car (`var` its hash, its front and whether it is moving), a person, a
    /// lamp post with its arm over the road (`var`: the side the arm points, and whether it is a corner's). `Tree` is
    /// placed no more (the street trees are the mesh carrier's, `City::trees`): it keeps the numbers the roles after it
    /// are hashed by (facade.rs `part_hash`).
    Car,
    Tree,
    Person,
    Lamp,
    /// A lit sign, no text or pictures: `var` 1 a billboard on posts over a low roof, 2 a blade sign on a pier.
    Sign,
    /// A window-cleaning gondola's trolley (Urbaniac's) parked on its track round a tall office's roof.
    Gondola,
}

impl Role {
    /// Whether the part is roof plant (drawn by its own recipe, no storeys).
    pub fn plant(self) -> bool {
        !matches!(self, Role::Body | Role::Podium | Role::Viewer | Role::Group | Role::Lot)
    }

    /// Whether the part stands on the street (life.rs: no style of its own).
    pub fn life(self) -> bool {
        matches!(self, Role::Car | Role::Person | Role::Lamp)
    }
}

/// One box of a building, its style's index, the height of the parapet round its flat roof (0: none), its role and
/// a number its role reads (a group's count of parts, a door's side, a unit's fans, a tank's kind); the faces whose
/// relief stands in a shell before them (a bit per side as facade.rs counts them, 1 << (side - 1)), and the faces
/// another building stands against (`party`, the same bits: party walls, blank where they rise over it).
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub lo: Vec3f,
    pub hi: Vec3f,
    pub style: u32,
    pub parapet: f32,
    pub role: Role,
    pub var: u32,
    pub shell: u8,
    pub party: u8,
}

/// A cell of the lattice: its parts (a range of `City::parts`), the tallest of them, its yards (a range of
/// `City::yards`), the groups of what stands on its two streets (along x, along z) and in its car parks (life.rs;
/// u32::MAX: none).
#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub start: u32,
    pub end: u32,
    pub top: f32,
    pub yards: (u32, u32),
    pub life: [u32; 3],
    /// Where in its parts what stands on its streets begins (they come last), and the tallest of them: a ray higher over
    /// the cell than that passes them all by.
    pub street: u32,
    pub street_top: f32,
}

/// What an open piece of a block is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// A car park: asphalt with painted bays either side of an aisle.
    Parking,
    /// An empty lot of gravel and dirt, tyre tracks across it, weeds at its edges.
    Gravel,
    /// A garden: lawn with planted beds (dark masses until trees come), a path.
    Garden,
    /// A paved court behind the buildings, planted beds along its sides.
    Court,
    /// A drive between two buildings: asphalt.
    Drive,
}

/// An open piece of a block: its rectangle (x, z), its use, its seed.
#[derive(Clone, Copy, Debug)]
pub struct Yard {
    pub lo: (f32, f32),
    pub hi: (f32, f32),
    pub kind: Use,
    pub seed: u32,
}

/// The viewer's own building: its footprint (x, z), its top (m, its parapet's coping), and the side its eye looks to
/// (x, z; zero all round): the foreground reaches furthest that way.
#[derive(Clone, Copy, Debug)]
pub struct Viewer {
    pub lo: (f32, f32),
    pub hi: (f32, f32),
    pub top: f32,
    pub facing: (f32, f32),
    /// The parapet round its roof (m).
    pub parapet: f32,
    /// The eye's height over the street (m): what the buildings opposite an office are aimed at (unused on a roof,
    /// whose neighbours are aimed at its own roof).
    pub eye: f32,
    /// The eye stands on its roof: the lots of its block are cut round it (its neighbours stand against its walls, as
    /// on a city block) instead of left out, and the buildings near it are drawn round its own height
    /// (`ROOF_NEAR_M`).
    pub eye_on_roof: bool,
}

/// The lattice of blocks and streets round the viewer, out to `reach`, with every part of every building in it.
pub struct City {
    /// The lattice's lines: cell i spans xl[i]..xl[i+1], its block xl[i]..xl[i+1] - street, its street the rest.
    pub xl: Vec<f32>,
    pub zl: Vec<f32>,
    pub street: f32,
    pub pave: f32,
    pub cells: Vec<Cell>,
    pub parts: Vec<Part>,
    pub styles: Vec<Style>,
    pub yards: Vec<Yard>,
    /// The tallest part, the mean height of the buildings (for the street's sky), how far the kit reaches.
    pub top: f32,
    pub mean_h: f32,
    pub reach: f32,
    pub seed: u32,
    pub wear: f32,
    /// The owner's Lit windows (0..1): the share of rooms whose lamps are on.
    pub lit: f32,
    /// The streets' cross-section, the pavements' slabs, people per square metre of pavement.
    pub profile: Profile,
    pub paving: Vec3f,
    pub people: f32,
    /// The street trees in their pits: drawn as the mesh carrier's (bush.rs `street_tree`) by the mesh pass
    /// (`Buildings::with_trees`), not parts of the lattice.
    pub trees: Vec<super::life::Tree>,
}

/// How far from the viewer's building the foreground reaches (m): its buildings are drawn in full. Aimed: this
/// far where the eye looks, `FOREGROUND_SIDE_M` to the sides and behind, between them by the cosine; all round
/// `FOREGROUND_RING_M` where the eye looks every way.
pub const FOREGROUND_M: f32 = 200.0;
pub const FOREGROUND_SIDE_M: f32 = 60.0;
pub const FOREGROUND_RING_M: f32 = 150.0;

/// What a district is: its blocks' mean lengths (x, z), lots' widths, the downtown weight's range, downtown's
/// distance and reach (m).
struct District {
    block: (f32, f32),
    lot: (f32, f32),
    weight: (f32, f32),
    old: f32,
    /// The share of cities with bike lanes, people per square metre of pavement.
    bike: f32,
    people: f32,
    centre: (f32, f32, f32),
    /// The shares of its lots' uses (`Zone`: offices, hotels, shops under homes, homes).
    zones: [f32; 4],
}

fn district(name: &str) -> District {
    match name {
        "old_town" => District { block: (72.0, 64.0), lot: (12.0, 20.0), weight: (0.0, 0.12), old: 1.0, bike: 0.0, people: 0.035, centre: (2500.0, 2500.0, 600.0), zones: [0.08, 0.07, 0.45, 0.4] },
        "downtown" => District { block: (110.0, 90.0), lot: (26.0, 48.0), weight: (0.55, 1.0), old: 0.0, bike: 0.7, people: 0.05, centre: (0.0, 220.0, 700.0), zones: [0.72, 0.1, 0.11, 0.07] },
        // a business district (an office's, set by its caller): mid-rise and towers, mostly offices
        "business" => District { block: (100.0, 80.0), lot: (22.0, 40.0), weight: (0.3, 0.8), old: 0.1, bike: 0.5, people: 0.045, centre: (150.0, 450.0, 600.0), zones: [0.7, 0.1, 0.13, 0.07] },
        _ => District { block: (92.0, 76.0), lot: (16.0, 34.0), weight: (0.15, 0.7), old: 0.4, bike: 0.4, people: 0.025, centre: (450.0, 900.0, 500.0), zones: [0.25, 0.05, 0.35, 0.35] },
    }
}

/// `h01` kept out of line for the build's many draws (a few hundred call sites; none per texel).
#[inline(never)]
pub(crate) fn hk(h: u32, k: u32) -> f32 {
    h01(h, k)
}

/// One of `items` (colours as static triples) by a hash and a key (out of line: some sixty call sites).
#[inline(never)]
pub(crate) fn pick(h: u32, k: u32, items: &[[f32; 3]]) -> Vec3f {
    let c = items[((hk(h, k) * items.len() as f32) as usize).min(items.len() - 1)];
    vec3f(c[0], c[1], c[2])
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The box round some parts.
pub(crate) fn bound(parts: &[Part]) -> (Vec3f, Vec3f) {
    parts.iter().fold((vec3f(f32::MAX, f32::MAX, f32::MAX), vec3f(f32::MIN, f32::MIN, f32::MIN)), |(lo, hi), q| (vec3f(lo.x.min(q.lo.x), lo.y.min(q.lo.y), lo.z.min(q.lo.z)), vec3f(hi.x.max(q.hi.x), hi.y.max(q.hi.y), hi.z.max(q.hi.z))))
}

/// Where a lot stands: in a north row, the downtown weight, the district noise, its use, the height it is aimed at
/// (m, how strongly, the share rising past it, whether opposite an office: else round a roof), the storeys of the
/// street front a
/// plot is cut from, whether it ends its row on its left, its right (a street corner).
#[derive(Clone, Copy)]
struct Site {
    north: bool,
    w: f32,
    dn: f32,
    zone: Zone,
    aim: Option<(f32, f32, f32, bool)>,
    plot: Option<f32>,
    ends: (bool, bool),
}

/// How far a neighbour's wall stands off the viewer's own on a roof's block (m).
const PARTY_M: f32 = 0.3;
/// Round a roof the eye stands on, the buildings within this of its walls stand about as high as it, fading back to
/// the city's own heights at twice it (m): its own block and the blocks across its streets.
pub const ROOF_NEAR_M: f32 = 60.0;

/// What of a lot is left beside the viewer's building, `PARTY_M` off its walls: the largest of the four rectangles to
/// either side of it that keeps the lot's front on its street (its north edge in a north row, else its south) and 8 m
/// each way; None where none does.
fn cut_round(lot: ((f32, f32), (f32, f32)), v: Viewer, north: bool) -> Option<((f32, f32), (f32, f32))> {
    let ((x0, z0), (x1, z1)) = lot;
    let g = PARTY_M;
    let area = |r: &((f32, f32), (f32, f32))| (r.1 .0 - r.0 .0) * (r.1 .1 - r.0 .1);
    [((x0, z0), (x1.min(v.lo.0 - g), z1)), ((x0.max(v.hi.0 + g), z0), (x1, z1)), ((x0, z0), (x1, z1.min(v.lo.1 - g))), ((x0, z0.max(v.hi.1 + g)), (x1, z1))]
        .into_iter()
        .filter(|r| r.1 .0 - r.0 .0 >= 8.0 && r.1 .1 - r.0 .1 >= 8.0 && if north { r.0 .1 == z0 } else { r.1 .1 == z1 })
        .max_by(|a, b| area(a).total_cmp(&area(b)))
}

/// A building's style for its kind, from its hash, with its relief.
fn style(kind: Kind, h: u32, old: f32) -> Style {
    let mut st = style_of(kind, h, old);
    st.relief = relief(&st, h, old);
    st
}

/// A building's relief from its hash: towers in render with balconies in stacks (bar, cable, glass or solid fronts) or
/// loggias, slabs with a balcony band on each storey, about half the flats with balconies or loggias, AC boxes hung
/// under the windows of flats, towers and some frame buildings; on pre-war masonry a cornice (a crown over a bed
/// moulding), a string course over the ground storey, old window units in some windows, fire escapes on many.
fn relief(st: &Style, h: u32, old: f32) -> Relief {
    let u = |k: u32| hk(h, k + 200);
    let v3 = |r: f32, g: f32, b: f32| vec3f(r, g, b);
    let mut r = Relief::none();
    let floors = &[[0.46, 0.43, 0.39], [0.45, 0.28, 0.2], [0.55, 0.54, 0.5], [0.36, 0.35, 0.33], [0.6, 0.55, 0.47]];
    let front = |r: &mut Relief, k: u32, solid_c: Vec3f| {
        let x = u(k);
        r.front = if x < 0.38 { Front::Bars } else if x < 0.48 { Front::Cables } else if x < 0.68 { Front::Glass } else { Front::Solid };
        r.front_c = match r.front {
            Front::Bars | Front::Cables => pick(h, 210 + k, &[[0.06, 0.06, 0.065], [0.72, 0.72, 0.7], [0.45, 0.46, 0.47]]),
            Front::Glass => v3(0.55, 0.58, 0.58),
            Front::Solid => solid_c,
        };
    };
    let lighter = st.base * 0.35 + vec3f(0.75, 0.74, 0.71) * 0.65;
    match st.kind {
        Kind::Tower | Kind::Flats => {
            let tower = st.kind == Kind::Tower;
            if tower || u(1) < 0.55 {
                r.balc = if u(2) < if tower { 0.7 } else { 0.6 } { Balc::Stack } else { Balc::Loggia };
                r.depth = if r.balc == Balc::Stack { mix(1.1, if tower { 1.8 } else { 1.45 }, u(3)) } else { mix(1.2, 1.8, u(3)) };
                r.group = 2 + (u(4) < 0.35) as u32;
                r.width = if u(5) < 0.4 { r.group.min(2) } else { 1 };
                r.offset = ((r.group - r.width) as f32 * u(6)).round() as u32;
                r.stagger = r.balc == Balc::Stack && u(7) < 0.22;
                r.skip = if u(8) < 0.5 { 0.0 } else { 0.25 * u(9) };
                front(&mut r, 10, if u(11) < 0.5 { st.base } else { lighter });
                r.floor_c = pick(h, 219, floors);
            }
            r.ac = if u(12) < 0.75 { mix(0.08, 0.38, u(13)) } else { 0.0 };
            r.cornice = if u(14) < 0.4 { mix(0.2, 0.35, u(15)) } else { 0.0 };
        }
        Kind::Slab => {
            r.balc = Balc::Band;
            r.depth = mix(1.3, 2.0, u(3));
            r.group = 2 + (u(4) < 0.5) as u32;
            front(&mut r, 10, if u(11) < 0.6 { lighter } else { st.base });
            if u(16) < 0.55 {
                r.front = Front::Solid;
                r.front_c = lighter;
            }
            r.floor_c = pick(h, 219, floors);
            r.ac = if u(12) < 0.5 { mix(0.05, 0.2, u(13)) } else { 0.0 };
            r.cornice = mix(0.25, 0.4, u(15));
        }
        Kind::Masonry => {
            r.cornice = if u(14) < 0.85 { mix(0.5, 0.9, u(15)) } else { 0.0 };
            r.bed = true;
            r.course = mix(0.1, 0.18, u(17));
            r.fire = u(18) < 0.35 + 0.25 * old;
            r.window_unit = true;
            r.ac = if u(12) < 0.6 { mix(0.06, 0.25, u(13)) } else { 0.0 };
        }
        Kind::Frame => {
            r.ac = if u(12) < 0.35 { mix(0.05, 0.25, u(13)) } else { 0.0 };
            r.cornice = if u(14) < 0.35 { mix(0.25, 0.45, u(15)) } else { 0.0 };
        }
        Kind::Glass | Kind::Contemporary => {}
    }
    if matches!(st.kind, Kind::Tower | Kind::Flats | Kind::Slab | Kind::Contemporary) {
        // plants on many homes' balconies in some buildings, a few in the rest; a chair on some
        r.green = if u(30) < 0.65 { mix(0.15, 0.55, u(31)) } else { 0.05 };
        r.chairs = mix(0.03, 0.2, u(32));
        // a colour accent on about a fifth (his 18050): a column of bays up each face, or the balconies' slabs and
        // fronts
        if u(33) < 0.22 {
            r.paint = pick(h, 234, &[[0.72, 0.48, 0.2], [0.6, 0.3, 0.2], [0.18, 0.28, 0.62], [0.2, 0.46, 0.47], [0.78, 0.66, 0.3], [0.74, 0.5, 0.42], [0.45, 0.54, 0.4], [0.42, 0.58, 0.75]]);
            r.column = r.balc == Balc::None || u(35) < 0.55;
        }
        if st.kind == Kind::Contemporary {
            (r.green, r.chairs) = (0.0, 0.0);
        }
    }
    // the dense variant (PBG's Kowloon look) on some towers and flats: barred fronts, many AC boxes, cages over the
    // windows, pipes up the piers, planters on the sills (relief.rs `dense_cell`)
    if matches!(st.kind, Kind::Tower | Kind::Flats) && u(36) < if st.kind == Kind::Tower { 0.4 } else { 0.2 } {
        r.dense = true;
        r.ac = mix(0.45, 0.75, u(37));
        r.window_unit = false;
        r.front = Front::Bars;
        r.front_c = pick(h, 238, &[[0.06, 0.06, 0.065], [0.3, 0.3, 0.3], [0.2, 0.25, 0.22]]);
        r.green = r.green.max(0.3);
    }
    r
}

/// The ranges a kind's storeys and windows are drawn from, each on its own slot of the lot's hash: the ground storey (3),
/// a storey (4), a bay (5), a window's share of its bay (7), its sill (8) and head (9), its reveal (10); frame, tower
/// and slab, flats, masonry, contemporary with ribbon windows and with punched ones.
const RANGES: [[(f32, f32); 7]; 6] = [
    [(4.2, 5.2), (3.3, 3.7), (1.6, 2.6), (0.55, 0.75), (0.8, 1.0), (0.35, 0.6), (0.18, 0.4)],
    [(3.4, 4.4), (2.8, 3.05), (3.0, 3.6), (0.45, 0.6), (0.85, 1.0), (0.35, 0.5), (0.08, 0.14)],
    [(3.1, 4.2), (2.85, 3.1), (2.6, 3.4), (0.4, 0.58), (0.85, 1.0), (0.4, 0.6), (0.08, 0.16)],
    [(4.0, 4.9), (3.4, 3.9), (2.4, 3.2), (0.36, 0.48), (0.75, 0.95), (0.55, 0.85), (0.16, 0.26)],
    [(4.0, 5.0), (3.2, 3.6), (1.4, 1.8), (0.93, 0.97), (0.8, 1.0), (0.45, 0.7), (0.15, 0.3)],
    [(4.0, 5.0), (3.2, 3.6), (2.2, 3.0), (0.35, 0.5), (0.5, 0.9), (0.4, 0.8), (0.15, 0.3)],
];

/// A building's style for its kind, from its hash, without its relief.
fn style_of(kind: Kind, h: u32, old: f32) -> Style {
    let u = |k: u32| hk(h, k);
    let v3 = |r: f32, g: f32, b: f32| vec3f(r, g, b);
    // roofs: bitumen, grey membrane, pale gravel, an aged white membrane
    let roof = pick(h, 40, &[[0.11, 0.105, 0.10], [0.24, 0.235, 0.23], [0.33, 0.31, 0.28], [0.19, 0.185, 0.18], [0.5, 0.5, 0.48], [0.41, 0.4, 0.38]]);
    if kind == Kind::Glass {
        // the glass: dark grey, blue-green, bronze or blue; the grid white (15377), silver or dark
        let glass = pick(h, 1, &[[0.30, 0.33, 0.36], [0.24, 0.36, 0.40], [0.36, 0.30, 0.24], [0.22, 0.30, 0.44], [0.20, 0.22, 0.24]]);
        let trim = pick(h, 2, &[[0.70, 0.70, 0.68], [0.45, 0.46, 0.47], [0.06, 0.06, 0.065], [0.22, 0.22, 0.23]]);
        return Style {
            kind,
            wall: Wall::Panel,
            seed: h,
            ground: mix(4.5, 6.0, u(3)),
            storey: mix(3.6, 4.0, u(4)),
            bay: mix(1.35, 1.6, u(5)),
            base: if u(13) < 0.5 { glass * 0.28 } else { trim * 0.8 + vec3f(0.1, 0.1, 0.1) },
            trim,
            glass,
            roof,
            f0: mix(0.15, 0.38, u(6)),
            win: 1.0,
            sill: mix(0.75, 1.05, u(7)),
            head: mix(0.15, 0.35, u(8)),
            mullion: mix(0.06, 0.2, u(9) * u(9)),
            reveal: 0.0,
            wobble: mix(0.006, 0.016, u(11)),
            shops: false,
            detail: true,
            relief: Relief::none(),
            plinth: 0.0,
            band: 0.0,
            ware: false,
            louvre: false,
            corner: 0,
            zone: Zone::Office,
            sys: 0,
        };
    }
    let row = match kind {
        Kind::Frame => 0,
        Kind::Tower | Kind::Slab => 1,
        Kind::Flats => 2,
        Kind::Masonry => 3,
        _ => 4 + (u(12) >= 0.5) as usize,
    };
    let r = |k: usize, slot: u32| mix(RANGES[row][k].0, RANGES[row][k].1, u(slot));
    let mut st = Style {
        kind,
        wall: Wall::Render,
        seed: h,
        ground: r(0, 3),
        storey: r(1, 4),
        bay: r(2, 5),
        base: Vec3f::default(),
        trim: Vec3f::default(),
        glass: v3(0.45, 0.47, 0.48),
        roof,
        f0: 0.08,
        win: r(3, 7),
        sill: r(4, 8),
        head: r(5, 9),
        mullion: 0.06,
        reveal: r(6, 10),
        wobble: 0.003,
        shops: false,
        detail: true,
        relief: Relief::none(),
        plinth: 0.0,
        band: 0.0,
        ware: false,
        louvre: false,
        corner: 0,
        zone: Zone::Office,
        sys: 0,
    };
    // the course stack by kind (frame, tower and slab, flats, masonry, contemporary): a plinth, a band along the sills;
    // exterior louvres; a corner unlike the sides (quoins on brick)
    let (pp, bp, lp) = [(0.5, 0.3, 0.25), (0.3, 0.2, 0.15), (0.45, 0.35, 0.12), (0.7, 0.45, 0.0), (0.2, 0.0, 0.45)][row.min(4)];
    st.plinth = if u(33) < pp { mix(0.6, 1.0, u(34)) } else { 0.0 };
    st.band = if u(35) < bp { mix(0.15, 0.45, u(36)) } else { 0.0 };
    st.louvre = u(37) < lp;
    let c = u(38);
    st.corner = if kind == Kind::Masonry { 3 * (c < 0.55) as u8 } else if c < 0.3 { 1 } else { 2 * (c < 0.55) as u8 };
    match kind {
        Kind::Frame => {
            st.wall = if u(12) < 0.35 { Wall::Stone } else { Wall::Concrete };
            st.base = pick(h, 1, &[[0.42, 0.40, 0.37], [0.36, 0.355, 0.34], [0.46, 0.42, 0.36], [0.30, 0.29, 0.28], [0.40, 0.35, 0.30]]);
            st.trim = pick(h, 2, &[[0.10, 0.10, 0.10], [0.30, 0.30, 0.30], [0.55, 0.55, 0.53]]);
            st.glass = pick(h, 6, &[[0.42, 0.45, 0.46], [0.38, 0.42, 0.46], [0.45, 0.42, 0.38]]);
            st.f0 = mix(0.08, 0.12, u(13));
            st.wobble = 0.002;
            st.shops = u(14) < 0.6;
        }
        Kind::Tower | Kind::Slab => {
            // render or precast concrete, mostly pale (white, cream, a pale grey or ochre)
            if kind == Kind::Slab && u(12) < 0.5 {
                st.wall = Wall::Concrete;
            }
            st.base = pick(h, 1, &[[0.70, 0.69, 0.66], [0.66, 0.62, 0.54], [0.58, 0.58, 0.56], [0.62, 0.55, 0.44], [0.52, 0.52, 0.5]]);
            st.trim = pick(h, 2, &[[0.75, 0.75, 0.73], [0.14, 0.14, 0.15], [0.5, 0.5, 0.5]]);
            st.shops = u(14) < 0.35;
        }
        Kind::Flats => {
            st.base = pick(h, 1, &[[0.56, 0.53, 0.46], [0.60, 0.59, 0.57], [0.52, 0.42, 0.30], [0.54, 0.43, 0.39], [0.40, 0.40, 0.39], [0.50, 0.52, 0.45], [0.55, 0.49, 0.38]]);
            st.trim = pick(h, 2, &[[0.75, 0.75, 0.73], [0.12, 0.12, 0.12], [0.40, 0.30, 0.22], [0.70, 0.70, 0.68]]);
            st.shops = u(14) < 0.45;
        }
        Kind::Masonry => {
            let stone = u(12) < 0.3 - 0.1 * old;
            st.wall = if stone { Wall::Stone } else { Wall::Brick };
            st.base = if stone {
                pick(h, 1, &[[0.48, 0.44, 0.38], [0.42, 0.40, 0.36], [0.52, 0.48, 0.41]])
            } else {
                pick(h, 1, &[[0.30, 0.15, 0.10], [0.24, 0.15, 0.11], [0.35, 0.21, 0.14], [0.42, 0.35, 0.26], [0.27, 0.18, 0.14]])
            };
            st.trim = pick(h, 2, &[[0.60, 0.57, 0.50], [0.55, 0.53, 0.50], [0.66, 0.64, 0.60]]);
            st.glass = v3(0.42, 0.44, 0.45);
            st.mullion = 0.07;
            st.wobble = 0.004;
            st.shops = u(14) < 0.75;
        }
        _ => {
            // precast or fibre-cement panels (white, pale or warm grey, anthracite), dark frames; ribbon windows along
            // each storey (his 18725) or punched ones each at its own place in its bay (his 17607: `face`)
            st.wall = Wall::Concrete;
            st.base = pick(h, 1, &[[0.74, 0.74, 0.72], [0.62, 0.62, 0.6], [0.55, 0.52, 0.48], [0.2, 0.2, 0.21], [0.68, 0.66, 0.6]]);
            st.trim = pick(h, 2, &[[0.08, 0.08, 0.09], [0.2, 0.2, 0.21], [0.55, 0.55, 0.55]]);
            st.glass = pick(h, 6, &[[0.36, 0.42, 0.46], [0.3, 0.36, 0.4], [0.4, 0.42, 0.42]]);
            st.f0 = mix(0.1, 0.18, u(13));
            st.wobble = 0.002;
            // (always over a glazed ground storey)
            st.shops = true;
        }
    }
    st
}

impl City {
    /// The city for `p`, round a viewer whose own building is `viewer` (left empty of other lots), out to `reach`.
    pub fn new(p: &BuildingsParams, viewer: Option<Viewer>, reach: f32) -> City {
        let p = p.clamped();
        let dist = district(&p.district);
        let seed = p.seed.wrapping_mul(0x9e37_79b9) ^ 0x6b75_6c64;
        let street = p.street_width_m;
        let profile = Profile::new(street, hk(seed, 73) < dist.bike);
        let pave = profile.kerb;
        // the pavements' slabs: grey concrete, terracotta, a warm beige
        let paving = pick(seed, 72, &[[0.36, 0.35, 0.33], [0.4, 0.27, 0.21], [0.44, 0.4, 0.33], [0.3, 0.3, 0.29]]);
        let (bx, bz) = dist.block;
        let (px, pz) = (bx + street, bz + street);
        // the lattice: lines k = -n..=n+1, jittered by up to 18 % of a block (never at the viewer's block)
        let nx = (reach / px).ceil() as i32 + 2;
        let nz = (reach / pz).ceil() as i32 + 2;
        let jit = |k: i32, axis: u32, b: f32, keep: &[i32]| if keep.contains(&k) { 0.0 } else { (hk(hash3_u32(k, axis as i32, 0, seed), 1) - 0.5) * 0.36 * b };
        let xl: Vec<f32> = (-nx..=nx + 1).map(|k| -0.5 * bx + k as f32 * px + jit(k, 1, bx, &[0, 1])).collect();
        let zl: Vec<f32> = (-nz..=nz + 1).map(|k| k as f32 * pz + jit(k, 2, bz, &[0])).collect();
        // downtown: its centre and the district noise
        let hc = hash3_u32(7, 7, 7, seed);
        let (dc_r, r0) = (mix(dist.centre.0, dist.centre.1, hk(hc, 1)), dist.centre.2);
        let dc_a = std::f32::consts::TAU * hk(hc, 2);
        let dc = (dc_r * dc_a.cos(), dc_r * dc_a.sin());
        let mut city = City { xl, zl, street, pave, cells: Vec::new(), parts: Vec::new(), styles: Vec::new(), yards: Vec::new(), top: 0.0, mean_h: 0.0, reach, seed, wear: p.wear, lit: p.lit_windows, profile, paving, people: dist.people, trees: Vec::new() };
        let (cx, cz) = (city.xl.len() - 1, city.zl.len() - 1);
        city.cells = vec![Cell::default(); cx * cz];
        // the viewer's building: a glass tower on the block south of the street, one of the parts of the cell holding
        // its centre
        let mid = |v: Viewer| (city.cell_x(0.5 * (v.lo.0 + v.hi.0)), city.cell_z(0.5 * (v.lo.1 + v.hi.1)));
        let vcell = viewer.and_then(|v| match mid(v) {
            (Some(i), Some(j)) => Some((i, j)),
            _ => None,
        });
        let vpart = viewer.map(|v| {
            city.styles.push(style(Kind::Glass, hash3_u32(1, 2, 3, seed), 0.0));
            Part { lo: vec3f(v.lo.0, 0.0, v.lo.1), hi: vec3f(v.hi.0, v.top, v.hi.1), style: city.styles.len() as u32 - 1, parapet: v.parapet, role: Role::Viewer, var: 0, shell: 0, party: 0 }
        });
        let (mut h_sum, mut a_sum) = (0.0f32, 0.0f32);
        for j in 0..cz {
            for i in 0..cx {
                let start = city.parts.len() as u32;
                let y0 = city.yards.len() as u32;
                let (x0, x1) = (city.xl[i], city.xl[i + 1] - street);
                let (z0, z1) = (city.zl[j], city.zl[j + 1] - street);
                let (mx, mz) = (0.5 * (x0 + x1), 0.5 * (z0 + z1));
                if (mx * mx + mz * mz).sqrt() <= reach {
                    city.block(i, j, nx, nz, (x0, z0, x1, z1), viewer, &p, &dist, dc, r0);
                }
                if vcell == Some((i, j)) {
                    city.parts.extend(vpart);
                }
                let street_from = city.parts.len();
                let life = super::life::place(&mut city, i, j, y0 as usize);
                let street_top = city.parts[street_from..].iter().fold(0.0f32, |m, q| m.max(q.hi.y));
                let parts = &city.parts[start as usize..];
                let top = parts.iter().fold(0.0f32, |m, q| m.max(q.hi.y));
                for q in parts.iter().filter(|q| q.role == Role::Body) {
                    let a = (q.hi.x - q.lo.x) * (q.hi.z - q.lo.z);
                    h_sum += q.hi.y * a;
                    a_sum += a;
                }
                city.cells[j * cx + i] = Cell { start, end: city.parts.len() as u32, top, yards: (y0, city.yards.len() as u32), life, street: street_from as u32, street_top };
            }
        }
        city.party_walls();
        city.mean_h = if a_sum > 0.0 { h_sum / a_sum } else { 10.0 };
        city.top = city.cells.iter().fold(0.0f32, |m, c| m.max(c.top));
        // the foreground (the owner's rule): the buildings near the viewer's building (or the eye's place) are drawn
        // in full, the rest as masses; aimed at the side the eye looks to (FOREGROUND_M that way, FOREGROUND_SIDE_M
        // to the sides and behind), all round FOREGROUND_RING_M where it looks every way
        let (vx0, vz0, vx1, vz1) = viewer.map_or((0.0, 0.0, 0.0, 0.0), |v| (v.lo.0, v.lo.1, v.hi.0, v.hi.1));
        let facing = viewer.map_or((0.0, 0.0), |v| v.facing);
        let aimed = facing.0 * facing.0 + facing.1 * facing.1 > 1.0e-6;
        for st in city.styles.iter_mut() {
            st.detail = false;
        }
        for q in city.parts.iter().filter(|q| q.role != Role::Lot && !q.role.life()) {
            let dx = (vx0 - q.hi.x).max(q.lo.x - vx1).max(0.0);
            let dz = (vz0 - q.hi.z).max(q.lo.z - vz1).max(0.0);
            let reach = if aimed {
                let (cx, cz) = (0.5 * (q.lo.x + q.hi.x) - 0.5 * (vx0 + vx1), 0.5 * (q.lo.z + q.hi.z) - 0.5 * (vz0 + vz1));
                let c = (cx * facing.0 + cz * facing.1) / ((cx * cx + cz * cz).sqrt() * (facing.0 * facing.0 + facing.1 * facing.1).sqrt()).max(1.0e-6);
                FOREGROUND_SIDE_M + (FOREGROUND_M - FOREGROUND_SIDE_M) * c.max(0.0)
            } else {
                FOREGROUND_RING_M
            };
            if dx * dx + dz * dz < reach * reach {
                city.styles[q.style as usize].detail = true;
            }
        }
        // relief only on the foreground's buildings (the owner's rule)
        for k in 0..city.parts.len() {
            if !city.styles[city.parts[k].style as usize].detail {
                city.parts[k].shell = 0;
            }
        }
        city
    }

    /// The yard at (x, z) in cell (i, j), if an open piece of its block lies there.
    pub fn yard(&self, i: usize, j: usize, x: f32, z: f32) -> Option<&Yard> {
        let c = &self.cells[j * self.columns() + i];
        self.yards[c.yards.0 as usize..c.yards.1 as usize].iter().find(|y| x >= y.lo.0 && x < y.hi.0 && z >= y.lo.1 && z < y.hi.1)
    }

    /// The lots of the block in cell (i, j) (its block x0..x1, z0..z1) and their buildings.
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, i: usize, j: usize, nx: i32, nz: i32, b: (f32, f32, f32, f32), viewer: Option<Viewer>, p: &BuildingsParams, dist: &District, dc: (f32, f32), r0: f32) {
        let seed = self.seed;
        let (x0, z0, x1, z1) = b;
        let hb = hash3_u32(i as i32 - nx, j as i32 - nz, 11, seed);
        // one row of lots facing north, or two back to back where the block is deep enough
        let rows: Vec<(f32, f32, bool)> = if z1 - z0 >= 40.0 {
            let zm = 0.5 * (z0 + z1) + (hk(hb, 1) - 0.5) * 0.2 * (z1 - z0);
            vec![(z0, zm, true), (zm, z1, false)]
        } else {
            vec![(z0, z1, true)]
        };
        // (the block's first part, and its building sites that take a crane once its lots stand)
        let first = self.parts.len();
        let mut sites = Vec::new();
        // the viewer's cell: the lots across its streets stand opposite its glass (the owner's rule: a building always
        // opposite, never a view down the street), always built; round an office's tower, plazas either side of it
        // with the next lots of its row standing across them
        let vc = viewer.map(|v| (self.cell_x(0.5 * (v.lo.0 + v.hi.0)), self.cell_z(0.5 * (v.lo.1 + v.hi.1))));
        let office = viewer.filter(|v| !v.eye_on_roof);
        // a roof whose building stands alone over the district (`BuildingsParams::stands_alone`): the lots under it left
        // open, the others at the district's own heights
        let alone = viewer.is_some_and(|v| v.eye_on_roof) && p.stands_alone == Some(true);
        for (r, &(rz0, rz1, north)) in rows.iter().enumerate() {
            // (a stretch's side of the office: -1 west of its tower, 1 east, 0 a row without it)
            let mut segs = vec![(x0, x1, 0)];
            if let Some(v) = office.filter(|v| rz0 < v.hi.1 && rz1 > v.lo.1 && x0 < v.hi.0 && x1 > v.lo.0) {
                // (a plaza each side as wide as the street or a little less, so the buildings across it stand as far
                // off as the one across the street; narrower where the side is short so that a 10 m lot stands beside
                // it, and the whole side where not even a 6 m plaza and that lot fit)
                let pz = p.street_width_m * mix(0.75, 1.0, hk(hb, 5));
                let side = |room: f32| if room < 16.0 { room.max(0.0) } else { pz.min(room - 10.0).max(6.0) };
                let (a, b) = (v.lo.0 - side(v.lo.0 - x0), v.hi.0 + side(x1 - v.hi.0));
                segs = [(x0, a, -1), (b, x1, 1)].into_iter().filter(|s| s.1 - s.0 >= 8.0).collect();
                for (lo, hi) in [((a.max(x0), rz0), (v.lo.0, rz1)), ((v.hi.0, rz0), (b.min(x1), rz1)), ((v.lo.0, v.hi.1), (v.hi.0, rz1))] {
                    if hi.0 - lo.0 > 0.5 && hi.1 - lo.1 > 3.0 {
                        self.yards.push(Yard { lo, hi, kind: Use::Court, seed: hb ^ 0x51 });
                    }
                }
            }
            for (si, &(sx0, sx1, sd)) in segs.iter().enumerate() {
                let n = (((sx1 - sx0) / mix(dist.lot.0, dist.lot.1, hk(hb, 10 + (r + si * 7) as u32))).round() as usize).max(1);
                // split points jittered by a fifth of a lot
                let mut cuts = vec![sx0];
                for k in 1..n {
                    cuts.push(sx0 + (sx1 - sx0) * (k as f32 + (hk(hb, 20 + (r * 31 + si * 17 + k) as u32) - 0.5) * 0.4) / n as f32);
                }
                cuts.push(sx1);
                for k in 0..n {
                    let mut lot = ((cuts[k], rz0), (cuts[k + 1], rz1));
                    let hl = hash3_u32(hb as i32, (r * 64 + si * 32 + k) as i32, 13, seed);
                    if let Some(v) = viewer.filter(|v| v.eye_on_roof) {
                        // a roof's own block: the lots it stands on cut to what is left beside it
                        let over = lot.0 .0 < v.hi.0 + 0.5 && lot.1 .0 > v.lo.0 - 0.5 && lot.0 .1 < v.hi.1 + 0.5 && lot.1 .1 > v.lo.1 - 0.5;
                        if over && alone {
                            // (round its foot: a car park or a garden, as an empty lot is; the strips either side of
                            // it full depth, before and behind it its width)
                            let kind = if hk(hl, 90) < 0.6 { Use::Parking } else { Use::Garden };
                            let ((ax, az), (bx, bz)) = lot;
                            let (wa, wb) = (ax.max(v.lo.0), bx.min(v.hi.0));
                            for (lo, hi) in [((ax, az), (bx.min(v.lo.0), bz)), ((ax.max(v.hi.0), az), (bx, bz)), ((wa, az), (wb, bz.min(v.lo.1))), ((wa, az.max(v.hi.1)), (wb, bz))] {
                                if hi.0 - lo.0 > 3.0 && hi.1 - lo.1 > 3.0 {
                                    self.yards.push(Yard { lo, hi, kind, seed: hl });
                                }
                            }
                            continue;
                        }
                        if over {
                            match cut_round(lot, v, north) {
                                Some(l) => lot = l,
                                None => continue,
                            }
                        }
                    }
                    // opposite the viewer: across its street north (or south round a roof), the ends of the rows
                    // across its streets east and west round a roof, the lots across an office's plazas
                    let opp = match vc {
                        Some((Some(vi), Some(vj))) => {
                            let at = |di: i32, dj: i32| i as i32 == vi as i32 + di && j as i32 == vj as i32 + dj;
                            (at(0, -1) && !north) || (office.is_none() && ((at(0, 1) && north) || (at(1, 0) && k == 0) || (at(-1, 0) && k + 1 == n))) || (office.is_some() && at(0, 0) && ((sd == -1 && k + 1 == n) || (sd == 1 && k == 0)))
                        }
                        _ => false,
                    };
                    if hk(hl, 0) > p.density && !opp {
                        // an empty lot given a use: a car park, a gravel plot, a garden
                        let r = hk(hl, 90);
                        let kind = if r < 0.45 { Use::Parking } else if r < 0.75 { Use::Gravel } else { Use::Garden };
                        self.yards.push(Yard { lo: lot.0, hi: lot.1, kind, seed: hl });
                        if kind == Use::Gravel && hk(hl, 96) < 0.4 {
                            sites.push((lot, hl));
                        }
                        continue;
                    }
                    let (lx, lz) = (0.5 * (lot.0 .0 + lot.1 .0), 0.5 * (lot.0 .1 + lot.1 .1));
                    let (dx, dz) = (lx - dc.0, lz - dc.1);
                    let w = mix(dist.weight.0, dist.weight.1, 1.0 / (1.0 + (dx * dx + dz * dz) / (r0 * r0)));
                    let dn = value2(lx / 260.0, lz / 260.0, seed ^ 0x51);
                    // how far from the viewer's walls (m)
                    let near = viewer.map_or(f32::MAX, |v| (v.lo.0 - lx).max(lx - v.hi.0).max(0.0).hypot((v.lo.1 - lz).max(lz - v.hi.1).max(0.0)));
                    // its use by the district's shares; round an office homes are rare and further off (the owner's
                    // words: next to an office a home is less likely)
                    let mut zs = dist.zones;
                    if office.is_some() {
                        let f = ((near - 80.0) / 220.0).clamp(0.0, 1.0);
                        (zs[2], zs[3]) = (zs[2] * (0.4 + 0.6 * f), zs[3] * (0.1 + 0.9 * f));
                    }
                    let mut x = hk(hl, 89) * zs.iter().sum::<f32>();
                    let zi = zs.iter().position(|&z| {
                        x -= z;
                        x < 0.0
                    });
                    let zone = [Zone::Office, Zone::Hotel, Zone::Mixed, Zone::Homes][zi.unwrap_or(3)];
                    // round a roof the eye stands on: its roof's height (m) and how near the lot is (1 within
                    // ROOF_NEAR_M of its walls, none past twice that), a fifth rising past it; opposite an office,
                    // about its eye's height or rising past it
                    let aim = viewer.filter(|_| !alone).and_then(|v| {
                        if v.eye_on_roof {
                            let k = ((2.0 * ROOF_NEAR_M - near) / ROOF_NEAR_M).clamp(0.0, 1.0);
                            Some((v.top - v.parapet, k * k * (3.0 - 2.0 * k), 0.2 - 0.15 * dist.old * dist.old, false))
                        } else {
                            // (straight across from the glass a third rise past it, so the sky and the skyline often
                            // show over the building opposite; beside it and across the plazas three in five)
                            let across = !north && lot.0 .0 < v.hi.0 && lot.1 .0 > v.lo.0;
                            opp.then_some((v.eye, 1.0, if across { 0.35 } else { 0.6 }, true))
                        }
                    });
                    let site = Site { north, w, dn, zone, aim: aim.filter(|a| a.1 > 0.0), plot: None, ends: (sx0 == x0 && k == 0, sx1 == x1 && k + 1 == n) };
                    self.lot(lot, site, dist, p.height, hl);
                }
            }
        }
        for (lot, hl) in sites {
            self.crane(i, lot, viewer, p.height, hl, first);
        }
    }

    /// Marks the party walls: a building's face with another building (or the viewer's own) standing within a metre in
    /// front of it over half its length or more (on one block, so in one cell). Built once.
    fn party_walls(&mut self) {
        let wall = |q: &Part| matches!(q.role, Role::Body | Role::Podium | Role::Viewer);
        for c in 0..self.cells.len() {
            let (a, b) = (self.cells[c].start as usize, self.cells[c].end as usize);
            for i in a..b {
                if !wall(&self.parts[i]) {
                    continue;
                }
                let q = self.parts[i];
                let mut party = 0u8;
                for o in self.parts[a..b].iter().filter(|o| wall(o) && o.style != q.style && o.hi.y > q.lo.y + 3.0) {
                    // (along x for the x-facing sides, along z for the others: the share of the face the other covers)
                    let cover = |lo: f32, hi: f32, olo: f32, ohi: f32| (hi.min(ohi) - lo.max(olo)).max(0.0) >= 0.5 * (hi - lo);
                    let near = |d: f32| (-0.1..=1.0).contains(&d);
                    let zc = cover(q.lo.z, q.hi.z, o.lo.z, o.hi.z);
                    let xc = cover(q.lo.x, q.hi.x, o.lo.x, o.hi.x);
                    party |= (zc && near(o.lo.x - q.hi.x)) as u8 | ((zc && near(q.lo.x - o.hi.x)) as u8) << 1 | ((xc && near(o.lo.z - q.hi.z)) as u8) << 2 | ((xc && near(q.lo.z - o.hi.z)) as u8) << 3;
                }
                self.parts[i].party = party;
            }
        }
    }

    /// How many buildings are drawn in full.
    pub fn detailed(&self) -> usize {
        self.styles.iter().filter(|s| s.detail).count()
    }

    /// The cell column holding x, None outside the lattice.
    pub fn cell_x(&self, x: f32) -> Option<usize> {
        let i = self.xl.partition_point(|&l| l <= x);
        (i >= 1 && i < self.xl.len()).then(|| i - 1)
    }

    pub fn cell_z(&self, z: f32) -> Option<usize> {
        let j = self.zl.partition_point(|&l| l <= z);
        (j >= 1 && j < self.zl.len()).then(|| j - 1)
    }

    pub fn columns(&self) -> usize {
        self.xl.len() - 1
    }

    /// A lot's building: its kind and storeys by the skyline's rules and its use, its boxes.
    fn lot(&mut self, lot: ((f32, f32), (f32, f32)), site: Site, dist: &District, height: f32, h: u32) {
        let Site { north, w, dn, zone, aim, plot, ends } = site;
        let u = |k: u32| hk(h, k);
        // heavy-tailed heights (skyline city.rs: tall = h^mix(7, 2.4, w)): most lots a mid-rise block about Height
        // storeys, towers toward downtown up to several times it
        let mid = height * mix(0.6, 1.35, u(1)) * (0.85 + 0.3 * dn);
        let tall = u(2).powf(mix(7.0, 2.4, w));
        let tf = height * mix(2.0, 6.0, w);
        let mut floors = (mid + tall * (tf - mid).max(0.0)).round().max(2.0);
        // (a plot: its street front's storeys, one or two more or fewer)
        if let Some(f) = plot {
            floors = (f + ((u(97) - 0.5) * 4.4).round()).max(2.0);
        }
        let ((x0, z0), (x1, z1)) = lot;
        // the plot street (Urbaniac's): a mid-rise front cut into plots 10-14 m wide, each a building of its own (its
        // kind, material, storeys, ground storey and top), flush with its neighbours; more of them in old towns; none
        // opposite an office (its towers and commercial blocks stand whole)
        if plot.is_none() && aim.map_or(true, |a| a.2 < 0.3) && floors < 10.0 && x1 - x0 >= 18.0 && u(96) < 0.3 + 0.55 * dist.old {
            let n = ((x1 - x0) / mix(10.0, 14.0, u(98))).round().max(2.0) as usize;
            let mut a = x0;
            for k in 0..n {
                let b = if k + 1 == n { x1 } else { x0 + (x1 - x0) * (k as f32 + 1.0 + 0.3 * (hk(h, 100 + k as u32) - 0.5)) / n as f32 };
                let site = Site { plot: Some(floors), ends: (ends.0 && k == 0, ends.1 && k + 1 == n), aim: aim.map(|a| (a.0, a.1, 0.0, a.3)), ..site };
                self.lot(((a, z0), (b, z1)), site, dist, height, hash3_u32(h as i32, k as i32, 17, self.seed));
                a = b;
            }
            return;
        }
        if dist.old > 0.9 {
            floors = floors.min((height * 1.35).round());
        }
        // round a roof the eye stands on, the buildings near it about as high as it (copings and plant just over its
        // parapet), one in five a few storeys lower, one in five rising past it (fewer in old towns, none on plots);
        // opposite an office about its eye's height or past it, never under the Height setting's own block (metres:
        // the storeys counted again by the style's own below)
        let city_floors = floors;
        let aim = aim.map(|(eye, k, up, ofc)| {
            let r = u(93);
            let past = r >= 1.0 - up;
            (eye * if r < 0.25 * (1.0 - up) { mix(0.72, 0.9, u(94)) } else if !past { mix(0.93, 1.05, u(94)) } else { mix(1.3, 2.4 - 1.05 * dist.old * dist.old, u(94)) }, k, past, ofc)
        });
        let toward = |city: f32, t: f32| match aim {
            Some((_, k, _, false)) => city + (t - city) * k,
            Some((_, _, true, true)) => t.max(city),
            _ if city <= t => t,
            _ => t.max(city.min(height)),
        };
        if let Some((h_m, ..)) = aim {
            floors = toward(floors, h_m / 3.3).round().max(2.0);
        }
        // the kind by the use: offices in glass or a frame, contemporary commercial blocks, old office buildings in
        // masonry; hotels in a frame, masonry or a tower with balconies; homes and shops under them in flats, slabs,
        // masonry and residential towers (old towns mostly masonry, no slabs or contemporary blocks)
        let r = u(3);
        let new = dist.old < 0.9;
        let kind = match zone {
            Zone::Office if floors >= 14.0 => if r < mix(0.45, 0.7, w) { Kind::Glass } else { Kind::Frame },
            Zone::Hotel if floors >= 14.0 => if r < 0.3 { Kind::Glass } else if r < 0.7 { Kind::Frame } else { Kind::Tower },
            _ if floors >= 14.0 => Kind::Tower,
            Zone::Office => if r < 0.1 + 0.4 * dist.old || floors < 4.0 { Kind::Masonry } else if new && r < 0.6 { Kind::Contemporary } else if r < 0.85 || !new { Kind::Frame } else { Kind::Glass },
            Zone::Hotel => if r < 0.4 + 0.4 * dist.old || floors < 6.0 { Kind::Masonry } else if new && r < 0.75 { Kind::Contemporary } else { Kind::Frame },
            _ => {
                let masonry = (if zone == Zone::Mixed { 0.4 } else { 0.2 } + 0.45 * dist.old + if floors < 6.0 { 0.2 } else { 0.0 }).min(0.9);
                if r < masonry { Kind::Masonry } else if new && floors >= 6.0 && lot.1 .0 - lot.0 .0 >= 26.0 && u(92) < 0.5 { Kind::Slab } else if new && zone == Zone::Homes && u(95) < 0.15 { Kind::Contemporary } else { Kind::Flats }
            }
        };
        let mut st = style(kind, h, dist.old);
        // a warehouse among the low masonry (the Poly Haven factory facade): brick, tall storeys, wide arched windows of
        // many panes in a grid of piers, a stone plinth, loading doors or shops below, a plain corbelled top
        if kind == Kind::Masonry && floors <= 7.0 && u(99) < 0.25 + 0.15 * dist.old {
            let r = |a: f32, b: f32, k: u32| mix(a, b, u(k));
            (st.ware, st.wall, st.ground, st.storey, st.bay, st.win, st.sill, st.head, st.reveal) = (true, Wall::Brick, r(4.5, 5.5, 110), r(4.0, 4.6, 111), r(3.4, 4.4, 112), r(0.58, 0.7, 113), r(0.9, 1.1, 114), r(0.45, 0.7, 115), r(0.25, 0.35, 116));
            st.base = pick(h, 117, &[[0.33, 0.16, 0.1], [0.28, 0.14, 0.1], [0.4, 0.22, 0.14], [0.36, 0.3, 0.24]]);
            (st.shops, st.plinth, st.corner) = (u(118) < 0.3, r(0.8, 1.2, 119), 3 * (u(120) < 0.4) as u8);
            let rl = &mut st.relief;
            (rl.fire, rl.ac, rl.window_unit, rl.bed, rl.cornice) = (false, 0.0, false, false, r(0.25, 0.4, 121));
        }
        // what the use changes (after a warehouse's own, so the use keeps its ground storey): offices have no balconies
        // or plants and fewer AC boxes, coated glass on their frames and panels; a hotel's rooms alike (no dense
        // variant, no AC boxes, its balconies in even stacks); shops under homes; homes mostly over homes (a shop on
        // some corners)
        st.zone = zone;
        let rl = &mut st.relief;
        match zone {
            Zone::Office => {
                (rl.green, rl.chairs, rl.dense, rl.ac) = (0.0, 0.0, false, rl.ac * 0.3);
                if matches!(kind, Kind::Frame | Kind::Contemporary) {
                    st.f0 = st.f0.max(mix(0.12, 0.22, u(126)));
                }
                // an office's frame tower a precast grid, piers proud or spandrel bands over a ribbon (never a home's
                // punched windows); half the curtain walls with opaque spandrels and caps proud
                let r = |a: f32, b: f32, k: u32| mix(a, b, u(k));
                if kind == Kind::Frame {
                    let s = u(140);
                    st.sys = 1 + (s >= 0.36) as u8 + (s >= 0.7) as u8;
                    (st.storey, st.ground, st.wall, st.band, st.plinth, rl.ac, st.shops) = (r(3.6, 4.0, 143), r(5.0, 6.8, 149), Wall::Concrete, 0.0, 0.0, 0.0, true);
                    (st.bay, st.win, st.sill, st.head, st.reveal) = match st.sys {
                        1 => (r(3.4, 4.6, 141), r(0.8, 0.9, 142), r(0.95, 1.15, 144), r(0.6, 0.85, 145), r(0.35, 0.55, 146)),
                        2 => (r(1.5, 2.7, 141), r(0.72, 0.86, 142), r(0.85, 1.1, 144), r(0.45, 0.8, 145), r(0.3, 0.6, 146)),
                        _ => (r(1.4, 1.8, 141), 1.0, r(0.9, 1.2, 144), r(0.35, 0.6, 145), r(0.2, 0.4, 146)),
                    };
                    st.base = pick(h, 147, &[[0.42, 0.40, 0.35], [0.36, 0.35, 0.32], [0.47, 0.45, 0.40], [0.33, 0.31, 0.28], [0.56, 0.55, 0.52]]);
                    st.louvre &= st.sys == 3;
                    // (a precast grid or a ribbon in plain double glazing, the pier towers' coated)
                    if st.sys != 2 {
                        st.f0 = 0.15;
                    }
                } else if kind == Kind::Glass && u(150) < 0.5 {
                    (st.sys, st.reveal) = (1, r(0.08, 0.22, 151));
                }
            }
            Zone::Hotel => (rl.dense, rl.ac, rl.green, rl.skip, rl.stagger, st.shops) = (false, 0.0, rl.green * 0.2, 0.0, false, true),
            Zone::Mixed => st.shops = true,
            Zone::Homes => st.shops = (ends.0 || ends.1) && u(127) < 0.3,
        }
        if let Some((h_m, ..)) = aim {
            floors = toward(city_floors, (h_m - st.ground) / st.storey + 1.0).round().max(2.0);
        }
        let top = st.ground + (floors - 1.0) * st.storey;
        let reach = st.relief.reach();
        self.styles.push(st);
        let s = self.styles.len() as u32 - 1;
        // the front on the street: a little behind the building line (never a perfect grid), now and then set back
        let mut front = u(4) * 0.7;
        if u(5) < 0.12 {
            front += mix(2.0, 5.0, u(6));
        }
        // a north front's relief stands on the lot (in its cell, for the lattice walk): its wall back by the relief's depth
        if north {
            front += reach;
        }
        // a gap to one side now and then, deeper toward downtown; none on a lot too narrow to keep 8 m built
        let mut gap_l = if u(7) < mix(0.12, 0.4, w) { mix(1.5, 6.0, u(8)) } else { 0.0 };
        let mut gap_r = if u(9) < mix(0.08, 0.3, w) { mix(1.5, 6.0, u(10)) } else { 0.0 };
        if x1 - x0 - gap_l - gap_r < 8.0 || plot.is_some() {
            (gap_l, gap_r) = (0.0, 0.0);
        }
        let (bx0, bx1) = (x0 + gap_l, x1 - gap_r);
        let lot_d = z1 - z0;
        let tower = matches!(kind, Kind::Glass | Kind::Frame) && floors >= 12.0;
        let depth = if tower { lot_d.min(mix(24.0, 40.0, u(11))) } else if lot_d < 30.0 { lot_d } else { lot_d.min(mix(14.0, 24.0, u(11))) };
        // a box from the front `f` inward `d` metres, between a and b, kept on the lot (so in its cell: the lattice
        // walk tests a cell's own parts only)
        let span = |a: f32, b: f32, f: f32, d: f32| {
            let ((a, za), (b, zb)) = if north { ((a, z0 + f), (b, z0 + f + d)) } else { ((a, z1 - f - d), (b, z1 - f)) };
            ((a.max(x0), za.max(z0)), (b.min(x1), zb.min(z1)))
        };
        let parapet = match kind {
            Kind::Glass => mix(1.2, 2.6, u(12)),
            Kind::Frame => mix(1.0, 1.5, u(12)),
            _ => mix(0.8, 1.15, u(12)),
        };
        let push = |parts: &mut Vec<Part>, b: ((f32, f32), (f32, f32)), y0: f32, y1: f32, parapet: f32, role: Role| {
            if b.1 .0 - b.0 .0 > 2.0 && b.1 .1 - b.0 .1 > 2.0 && y1 > y0 + 1.0 {
                parts.push(Part { lo: vec3f(b.0 .0, y0, b.0 .1), hi: vec3f(b.1 .0, y1, b.1 .1), style: s, parapet, role, var: 0, shell: 0, party: 0 });
            }
        };
        let roof_y = top + parapet;
        // the box round the lot's parts, filled in at the end
        let lot_g = self.parts.len();
        self.parts.push(Part { lo: Vec3f::default(), hi: Vec3f::default(), style: s, parapet: 0.0, role: Role::Lot, var: 0, shell: 0, party: 0 });
        let first = self.parts.len();
        let body;
        let mut podium = None;
        // how deep from the front the building stands (the rest of the lot is its yard)
        let used;
        if tower && u(13) < 0.7 && bx1 - bx0 >= 16.0 {
            // a podium of one to three storeys over the lot (its roof at `pod`, inside a 1 m parapet), the tower set
            // in 2-6 m from its sides (less on a narrow lot, the tower at least 12 m wide) and 2 m from its back (never
            // a wall in the podium's plane: two parts' grids fought there), standing on that roof
            let pod = st.ground + (u(14) * 2.99).floor() * st.storey;
            let pod_d = lot_d.min(36.0).max(depth);
            push(&mut self.parts, span(bx0, bx1, front, pod_d), 0.0, pod + 1.0, 1.0, Role::Podium);
            podium = self.parts.last().filter(|q| q.style == s && q.role == Role::Podium).copied();
            used = pod_d;
            let (il, ir, fi) = (mix(2.0, 6.0, u(15)), mix(2.0, 6.0, u(16)), mix(2.0, 6.0, u(17)));
            let k = ((bx1 - bx0 - 12.0) / (il + ir)).min(1.0);
            body = span(bx0 + il * k, bx1 - ir * k, front + fi, (depth - 6.0).max(14.0).min(pod_d - fi - 2.0));
            push(&mut self.parts, body, pod, roof_y, parapet, Role::Body);
        } else {
            body = span(bx0, bx1, front, depth);
            used = depth;
            push(&mut self.parts, body, 0.0, roof_y, parapet, Role::Body);
        }
        let ((ax0, az0), (ax1, az1)) = body;
        let mut roof_top = roof_y;
        let mut roof_box = body;
        // a corner building's street corner cut off at 45 degrees, its own windows on the cut (the Poly Haven kits'):
        // more in old towns (`trace::cut`); else on some plots a top storey set back behind a railing
        let mut avoid = None;
        let corner = if ends.0 && gap_l == 0.0 { Some(-1.0f32) } else if ends.1 && gap_r == 0.0 { Some(1.0) } else { None };
        let c = mix(2.5, 4.5, u(122));
        if let (Some(ax), Some(q)) = (corner.filter(|_| !tower && u(123) < 0.25 + 0.35 * dist.old), self.parts.last_mut().filter(|q| q.style == s && q.role == Role::Body && podium.is_none() && (q.hi.x - q.lo.x).min(q.hi.z - q.lo.z) > 3.0 * c)) {
            q.var = ((c * 100.0) as u32) << 2 | (ax > 0.0) as u32 | (!north as u32) << 1;
            let (cx, cz) = (if ax > 0.0 { q.hi.x } else { q.lo.x }, if north { q.lo.z } else { q.hi.z });
            avoid = Some((cx.min(cx - ax * (c + 1.5)), cz.min(cz + if north { c + 1.5 } else { -c - 1.5 }), cx.max(cx - ax * (c + 1.5)), cz.max(cz + if north { c + 1.5 } else { -c - 1.5 })));
        } else if plot.is_some() && floors >= 4.0 && u(124) < 0.35 {
            let (sb, y0) = (mix(1.5, 3.0, u(125)), top - st.storey);
            if let Some(last) = self.parts.last_mut().filter(|q| q.style == s && q.role == Role::Body) {
                last.hi.y = y0 + 1.0;
                last.parapet = 1.0;
            }
            roof_box = span(bx0, bx1, front + sb, depth - sb);
            push(&mut self.parts, roof_box, y0, roof_y, parapet, Role::Body);
        }
        // blade signs out of the piers between some shops at the first floor (on the lot or over the cell's street)
        // (out of the front of what stands on the street: the podium, or the body standing on the ground; this lot's own
        // parts only)
        let st = self.styles[s as usize];
        let front_part = self.parts[first..].iter().find(|q| q.style == s && matches!(q.role, Role::Body | Role::Podium) && q.lo.y < 0.5).copied();
        let out = |q: &Part| if north { q.lo.z - z0 - 0.05 } else { 0.9 };
        if let Some(body) = front_part.filter(|q| st.shops && out(q) >= 0.5 && self.parts.last().map_or(false, |q| q.var == 0)) {
            let (ax0, az0, ax1, az1, out) = (body.lo.x, body.lo.z, body.hi.x, body.hi.z, out(&body));
            let len = ax1 - ax0;
            let sw = 2.0 * len / (len / st.bay).round().max(1.0);
            let (l, z) = (out.min(0.9), if north { az0 } else { az1 });
            // (never through a first storey's balcony: a pier with one either side of it, a band's, takes none)
            let g = super::relief::grid(&body, &st, len);
            let side = if north { 4 } else { 3 };
            let clear = |k: i32| (k - 1..=k).all(|iu| super::relief::balcony(&st.relief, &st, &g, side, iu, 0).map_or(true, |(a, b)| (k as f32 * g.bay - a).abs().min((k as f32 * g.bay - b).abs()) > 0.2 && !(a..b).contains(&(k as f32 * g.bay))));
            for i in 1..(len / sw).ceil() as i32 {
                if hk(h, 130 + i as u32) < 0.35 && clear((i as f32 * sw / g.bay).round() as i32) {
                    let x = if north { ax1 - i as f32 * sw } else { ax0 + i as f32 * sw };
                    let y = st.ground + 0.3;
                    let (za, zb) = if north { (z - l, z) } else { (z, z + l) };
                    self.parts.push(Part { lo: vec3f(x - 0.06, y, za), hi: vec3f(x + 0.06, y + mix(0.9, 1.5, hk(h, 150 + i as u32)), zb), style: s, parapet: 0.0, role: Role::Sign, var: 2, shell: 0, party: 0 });
                }
            }
        }
        // a set-back upper section on tall towers (the skyline: 10+ floors, 70 %; 18+ here, where it reads)
        if tower && floors >= 18.0 && u(18) < 0.55 {
            let n1 = (floors * mix(0.18, 0.45, u(19))).floor();
            let inset = mix(2.0, 5.0, u(20));
            let ub = ((ax0 + inset, az0 + inset), (ax1 - inset, az1 - inset));
            let uy0 = top - n1 * st.storey;
            if let Some(last) = self.parts.last_mut().filter(|q| q.style == s && q.role == Role::Body) {
                // the body ends where the upper section begins (its roof at uy0, inside a low parapet), the upper
                // section standing on that roof
                last.hi.y = uy0 + 1.0;
                last.parapet = 1.0;
            }
            push(&mut self.parts, ub, uy0, roof_y, parapet, Role::Body);
            roof_box = ub;
            roof_top = roof_y;
        }
        // a stepped crown on tall towers (the skyline's: two to seven storeys, 0.55-0.85 as wide as the section under
        // it, on 55 % of them; from 16 storeys here, where the kit's towers rise past a 12-storey roof): the section
        // under it ends in a low parapet at the crown's foot
        if tower && floors >= 16.0 && u(21) < 0.55 {
            let n2 = (2.0 + (u(22) * 5.99).floor()).min((0.25 * floors).floor());
            let s2 = mix(0.55, 0.85, u(23));
            let ((rx0, rz0), (rx1, rz1)) = roof_box;
            let (cx, cz, hx, hz) = (0.5 * (rx0 + rx1), 0.5 * (rz0 + rz1), 0.5 * s2 * (rx1 - rx0), 0.5 * s2 * (rz1 - rz0));
            let cb = ((cx - hx, cz - hz), (cx + hx, cz + hz));
            let cy0 = top - n2 * st.storey;
            let under = self.parts.last_mut().filter(|q| q.style == s && q.role == Role::Body && cy0 > q.lo.y + 2.0 * st.storey && hx >= 3.0 && hz >= 3.0);
            if let Some(last) = under {
                last.hi.y = cy0 + 1.0;
                last.parapet = 1.0;
                push(&mut self.parts, cb, cy0, roof_y, parapet, Role::Body);
                roof_box = cb;
            }
        }
        // the yard behind the building (a paved court with planted beds, a car park where it is deep and wide
        // enough, now and then a garden) and the drives in the gaps beside it
        let back = lot_d - front - used;
        if back >= 3.0 {
            let r = if north { ((x0, z0 + front + used), (x1, z1)) } else { ((x0, z0), (x1, z1 - front - used)) };
            let k = u(91);
            let kind = if k < 0.35 && back >= 11.0 && x1 - x0 >= 10.0 { Use::Parking } else if k < 0.85 { Use::Court } else { Use::Garden };
            self.yards.push(Yard { lo: r.0, hi: r.1, kind, seed: hash3_u32(h as i32, 3, 77, self.seed) });
        }
        let (bz0, bz1) = if north { (z0 + front, z0 + front + used) } else { (z1 - front - used, z1 - front) };
        for (a, b) in [(x0, x0 + gap_l), (x1 - gap_r, x1)] {
            if b - a > 0.5 {
                self.yards.push(Yard { lo: (a, bz0.max(z0)), hi: (b, bz1.min(z1)), kind: Use::Drive, seed: h });
            }
        }
        // the relief's shells on the faces with room for them on the lot (or on the street of the lot's own cell, east
        // and south of the block)
        if self.styles[s as usize].relief.any() {
            let i = self.cell_x(0.5 * (x0 + x1));
            let j = self.cell_z(0.5 * (z0 + z1));
            let east = i.map_or(false, |i| (self.xl[i + 1] - self.street - x1).abs() < 1.0e-3);
            let south = j.map_or(false, |j| (self.zl[j + 1] - self.street - z1).abs() < 1.0e-3);
            let need = reach + 0.05;
            for q in self.parts[first..].iter_mut().filter(|q| q.style == s && q.role == Role::Body) {
                let fits = |room: f32, open: bool| open || room >= need;
                q.shell = fits(x1 - q.hi.x, east) as u8 | (fits(q.lo.x - x0, false) as u8) << 1 | (fits(z1 - q.hi.z, south) as u8) << 2 | (fits(q.lo.z - z0, false) as u8) << 3;
            }
        }
        // the roof's plant, and a little on a podium's roof round its tower
        self.roof_plant(roof_box, roof_top - parapet, s, kind, floors, dist.old, avoid, hash3_u32(h as i32, 1, 77, self.seed));
        if let Some(pod) = podium {
            let r = ((pod.lo.x, pod.lo.z), (pod.hi.x, pod.hi.z));
            self.roof_plant(r, pod.hi.y - pod.parapet, s, kind, 2.0, dist.old, Some((ax0, az0, ax1, az1)), hash3_u32(h as i32, 2, 77, self.seed));
        }
        let kids = &self.parts[lot_g + 1..];
        if kids.is_empty() {
            self.parts.truncate(lot_g);
            return;
        }
        let g = if kids.iter().any(|q| q.shell != 0) { reach } else { 0.0 };
        let (lo, hi) = bound(kids);
        let n = kids.len() as u32;
        self.parts[lot_g] = Part { lo: lo - vec3f(g, 0.0, g), hi: hi + vec3f(g, 0.0, g), style: s, parapet: 0.0, role: Role::Lot, var: n, shell: 0, party: 0 };
    }

    /// A tower crane over a building site 150-450 m off, two in a city at most 150 m apart (his 23091): a lattice mast
    /// about twice the roofs, cab, tower head, a jib along x kept in its cell, the counter-jib and weights the other
    /// way, over the block's buildings from `first` on; yellow, white or red (`Buildings::shade_lattice`).
    #[allow(clippy::too_many_arguments)]
    fn crane(&mut self, i: usize, lot: ((f32, f32), (f32, f32)), viewer: Option<Viewer>, height: f32, h: u32, first: usize) {
        let (cx, cz) = (0.5 * (lot.0 .0 + lot.1 .0), 0.5 * (lot.0 .1 + lot.1 .1));
        let (vx, vz) = viewer.map_or((0.0, 0.0), |v| (0.5 * (v.lo.0 + v.hi.0), 0.5 * (v.lo.1 + v.hi.1)));
        let dist = ((cx - vx).powi(2) + (cz - vz).powi(2)).sqrt();
        let (x0, x1) = (self.xl[i] + 1.0, self.xl[i + 1] - 1.0);
        let s = if x1 - cx > cx - x0 { 1.0 } else { -1.0 };
        let (room, back) = if s > 0.0 { (x1 - cx, cx - x0) } else { (cx - x0, x1 - cx) };
        // (a second one stands 150 m or more from the first)
        let near = |q: &Part| q.role == Role::Mast && q.var == 1 && ((q.lo.x - cx).powi(2) + (q.lo.z - cz).powi(2)).sqrt() < 150.0;
        if !(150.0..450.0).contains(&dist) || room < 25.0 || back < 14.0 || self.parts.iter().filter(|q| q.role == Role::Mast && q.var == 1).count() >= 2 || self.parts.iter().any(near) {
            return;
        }
        let u = |k: u32| hk(h, k);
        let l = mix(30.0, 60.0, u(1)).min(room);
        // (its weights' foot 2 m over the tallest of the block's parts its jibs pass over)
        let (j0, j1) = if s > 0.0 { (cx - 13.0, cx + l) } else { (cx - l, cx + 13.0) };
        let over = self.parts[first..].iter().filter(|q| q.lo.x < j1 && q.hi.x > j0 && q.lo.z < cz + 1.3 && q.hi.z > cz - 1.3).fold(0.0f32, |m, q| m.max(q.hi.y));
        let y = (height * 3.3 * mix(1.9, 3.0, u(2))).max(45.0).max(over + 3.4);
        self.styles.push(style(Kind::Frame, h, 0.0));
        let st = self.styles.len() as u32 - 1;
        let g = self.parts.len();
        let mut add = |x: (f32, f32), y0: f32, y1: f32, hz: f32, role: Role, var: u32| {
            self.parts.push(Part { lo: vec3f(cx + x.0.min(x.1), y0, cz - hz), hi: vec3f(cx + x.0.max(x.1), y1, cz + hz), style: st, parapet: 0.0, role, var, shell: 0, party: 0 });
        };
        add((0.0, 0.0), 0.0, 0.0, 0.0, Role::Lot, 0);
        add((-0.9, 0.9), 0.0, y, 0.9, Role::Mast, 0);
        add((-1.3, 1.3), y, y + 2.6, 1.3, Role::Ballast, 0);
        add((-0.6, 0.6), y + 2.6, y + 9.0, 0.6, Role::Mast, 1);
        add((s * 1.3, s * l), y + 0.6, y + 2.4, 0.8, Role::Jib, if s > 0.0 { 1 } else { 2 });
        add((-s * 1.3, -s * 13.0), y + 0.9, y + 2.1, 0.9, Role::Jib, 0);
        add((-s * 9.5, -s * 12.5), y - 1.4, y + 0.9, 1.0, Role::Ballast, 0);
        let (lo, hi) = bound(&self.parts[g + 1..]);
        self.parts[g] = Part { lo, hi, style: st, parapet: 0.0, role: Role::Lot, var: 6, shell: 0, party: 0 };
    }

    /// The plant on a flat roof (what reads at 30-150 m): a capped stair head, a tower's plant room, units on skids, a
    /// tank, solar rows, skylights, a mast with dishes, a gondola, a billboard; on the floor `y` inside `rb` (the
    /// parapet's inner faces), a metre in, 0.8 m apart, clear of `avoid`. Its group's box lets a ray skip them.
    #[allow(clippy::too_many_arguments)]
    fn roof_plant(&mut self, rb: ((f32, f32), (f32, f32)), y: f32, s: u32, kind: Kind, floors: f32, old: f32, avoid: Option<(f32, f32, f32, f32)>, h: u32) {
        let u = |k: u32| hk(h, k);
        let m = super::trace::PARAPET_WALL + 1.0;
        let (ix0, iz0, ix1, iz1) = (rb.0 .0 + m, rb.0 .1 + m, rb.1 .0 - m, rb.1 .1 - m);
        let (rw, rd) = (ix1 - ix0, iz1 - iz0);
        if rw < 4.0 || rd < 4.0 {
            return;
        }
        let g = self.parts.len();
        self.parts.push(Part { lo: vec3f(ix0, y, iz0), hi: vec3f(ix1, y, iz1), style: s, parapet: 0.0, role: Role::Group, var: 0, shell: 0, party: 0 });
        type Rect = (f32, f32, f32, f32);
        let mut taken: Vec<Rect> = avoid.into_iter().collect();
        let free = |taken: &Vec<Rect>, r: Rect| r.0 >= ix0 - 1.0e-3 && r.2 <= ix1 + 1.0e-3 && r.1 >= iz0 - 1.0e-3 && r.3 <= iz1 + 1.0e-3 && taken.iter().all(|t| r.2 + 0.8 <= t.0 || t.2 + 0.8 <= r.0 || r.3 + 0.8 <= t.1 || t.3 + 0.8 <= r.1);
        let corner = |c: u32, sw: f32, sd: f32| {
            let x = if c & 1 == 0 { ix0 } else { ix1 - sw };
            let z = if c & 2 == 0 { iz0 } else { iz1 - sd };
            (x, z, x + sw, z + sd)
        };
        // (one call out of line for its thirty places)
        #[inline(never)]
        fn put(parts: &mut Vec<Part>, r: (f32, f32, f32, f32), y0: f32, y1: f32, style: u32, role: Role, var: u32) {
            parts.push(Part { lo: vec3f(r.0, y0, r.1), hi: vec3f(r.2, y1, r.3), style, parapet: 0.0, role, var, shell: 0, party: 0 });
        }
        let add = |parts: &mut Vec<Part>, r: Rect, y0: f32, y1: f32, role: Role, var: u32| put(parts, r, y0, y1, s, role, var);
        let cap = |r: Rect| (r.0 - 0.15, r.1 - 0.15, r.2 + 0.15, r.3 + 0.15);
        let c0 = (u(1) * 4.0) as u32 % 4;
        // the stair head in a corner, its door on the side toward the roof's middle, its cap slab over it
        if floors >= 3.0 {
            let (hw, hd, hh) = (mix(2.6, 4.2, u(2)).min(0.45 * rw), mix(2.4, 3.6, u(3)).min(0.45 * rd), mix(2.5, 3.1, u(4)));
            let r = corner(c0, hw, hd);
            if hw > 1.8 && hd > 1.8 && free(&taken, r) {
                add(&mut self.parts, r, y, y + hh, Role::Head, if c0 & 1 == 0 { 1 } else { 2 });
                add(&mut self.parts, cap(r), y + hh, y + hh + 0.22, Role::Cap, 0);
                taken.push(r);
            }
        }
        let tower = matches!(kind, Kind::Glass | Kind::Frame) && floors >= 12.0;
        let mut mast = None;
        // a window-cleaning gondola on most tall offices: its track inside the parapet, its trolley with its jib along
        // the edge and its cradle beside it
        let gondola = tower && u(210) < 0.65 && rw > 6.0;
        if gondola {
            let w = super::trace::PARAPET_WALL + 0.25;
            let (ox0, oz0, ox1, oz1) = (rb.0 .0 + w, rb.0 .1 + w, rb.1 .0 - w, rb.1 .1 - w);
            for r in [(ox0, oz0, ox1, oz0 + 0.4), (ox0, oz1 - 0.4, ox1, oz1), (ox0, oz0, ox0 + 0.4, oz1), (ox1 - 0.4, oz0, ox1, oz1)] {
                add(&mut self.parts, r, y, y + 0.3, Role::Ballast, 0);
            }
            let mx = ix0 + (rw - 2.4) * mix(0.2, 0.8, u(211));
            let (z0, z1) = if c0 & 2 == 0 { (oz1 - 2.4, oz1) } else { (oz0, oz0 + 2.4) };
            let r = (mx, z0, mx + 2.4, z1);
            add(&mut self.parts, r, y + 0.3, y + 3.3, Role::Gondola, 0);
            let zc = 0.5 * (z0 + z1);
            add(&mut self.parts, (mx - 1.5, zc - 0.2, (mx + 2.4 + mix(3.0, 6.0, u(212))).min(ox1), zc + 0.2), y + 3.3, y + 3.7, Role::Pole, 0);
            let (c0z, c1z) = if c0 & 2 == 0 { (z0 - 1.2, z0 - 0.3) } else { (z1 + 0.3, z1 + 1.2) };
            let cr = (mx - 0.3, c0z, mx + 2.7, c1z);
            if free(&taken, cr) {
                add(&mut self.parts, cr, y, y + 1.1, Role::Gondola, 1);
                taken.push(cr);
            }
            taken.push(r);
        }
        // a tower's plant room (its lift overrun and machinery) toward the middle, capped
        if tower {
            let (pw, pd) = ((rw * mix(0.25, 0.4, u(5))).max(4.0).min(rw - 2.0), (rd * mix(0.25, 0.4, u(6))).max(4.0).min(rd - 2.0));
            let (px, pz) = (ix0 + (rw - pw) * mix(0.3, 0.7, u(7)), iz0 + (rd - pd) * mix(0.3, 0.7, u(8)));
            let r = (px, pz, px + pw, pz + pd);
            if pw > 3.0 && pd > 3.0 && free(&taken, r) {
                let ph = mix(3.0, 4.5, u(9));
                add(&mut self.parts, r, y, y + ph, Role::Plant, 0);
                add(&mut self.parts, cap(r), y + ph, y + ph + 0.25, Role::Cap, 0);
                taken.push(r);
                // an antenna mast on a tall tower's plant room (the skyline's: 5-14 storeys, a quarter of the tower at
                // most), tapering in three lengths, a red light at its tip (`Pole`, `var` 1); after the plant's group, so
                // its box keeps to the plant's height
                if floors >= 20.0 && u(200) < mix(0.15, 0.45, ((floors - 20.0) / 40.0).clamp(0.0, 1.0)) {
                    let hm = mix(17.0, 48.0, u(201)).min(0.25 * y);
                    mast = Some((px + pw * mix(0.35, 0.65, u(202)), pz + 0.5 * pd, y + ph + 0.25, hm));
                }
            }
        }
        // solar rows over the half of a low roof away from the stair head: rows of panels 3 m apart along x
        let solar_p = match kind {
            Kind::Flats => 0.35,
            Kind::Frame if !tower => 0.2,
            Kind::Glass => 0.1,
            Kind::Contemporary => 0.3,
            _ => 0.08,
        };
        let mut solar = false;
        if floors >= 2.0 && u(10) < solar_p && rw * rd > 150.0 {
            let rows = ((0.55 * rd + 1.4) / 3.0).floor();
            if rows >= 2.0 {
                let len = rows * 3.0 - 1.4;
                let r = if c0 & 2 == 0 { (ix0, iz1 - len, ix1, iz1) } else { (ix0, iz0, ix1, iz0 + len) };
                if free(&taken, r) {
                    add(&mut self.parts, r, y, y + 0.9, Role::Solar, 0);
                    taken.push(r);
                    solar = true;
                }
            }
        }
        // packaged units on their skids in a row along x across the roof's other half, fans on top
        let n = ((rw * rd / 110.0).round() as u32).clamp(1, 8).min(if solar { 2 } else { 8 });
        let zc = iz0 + rd * if (c0 & 2 == 0) != solar { 0.68 } else { 0.32 };
        let mut x = ix0 + (rw * 0.25) * u(11);
        for k in 0..n {
            let (l, w, hu) = (mix(2.6, 4.6, u(20 + k)), mix(1.6, 2.2, u(30 + k)), mix(1.2, 1.8, u(40 + k)));
            let r = (x, zc - 0.5 * w, x + l, zc + 0.5 * w);
            if free(&taken, r) {
                add(&mut self.parts, r, y, y + hu, Role::Unit, 1 + (u(50 + k) * 2.99) as u32);
                taken.push(r);
            }
            x += l + mix(1.2, 2.5, u(60 + k));
        }
        // a water tank on its stand in the corner across from the stair head, mostly on older roofs
        let tank_p = match kind {
            Kind::Masonry => 0.35 + 0.2 * old,
            Kind::Flats | Kind::Tower | Kind::Slab => 0.15,
            Kind::Frame => 0.08,
            Kind::Glass | Kind::Contemporary => 0.0,
        };
        if floors >= 3.0 && u(12) < tank_p {
            let dia = mix(2.6, 4.2, u(13)).min(0.4 * rw).min(0.4 * rd);
            let r = corner(3 - c0, dia, dia);
            if dia > 1.8 && free(&taken, r) {
                add(&mut self.parts, r, y, y + dia * mix(1.7, 2.3, u(14)), Role::Tank, (u(15) * 1.99) as u32);
                taken.push(r);
            }
        }
        // a mast (a pipe 18 cm thick) on its ballast box on a few tall roofs, two or three drum dishes on it facing out
        if floors >= 10.0 && u(16) < 0.25 {
            let b = 3.0f32.min(0.35 * rw).min(0.35 * rd);
            let r = corner(c0 ^ 1, b, b);
            if b > 2.0 && free(&taken, r) {
                add(&mut self.parts, r, y, y + 0.9, Role::Ballast, 0);
                let (cx, cz) = (0.5 * (r.0 + r.2), 0.5 * (r.1 + r.3));
                let top = y + 0.9 + mix(7.0, 12.0, u(17));
                add(&mut self.parts, (cx - 0.09, cz - 0.09, cx + 0.09, cz + 0.09), y + 0.9, top, Role::Pole, 0);
                for k in 0..2 + (u(18) * 1.99) as u32 {
                    let side = 1 + (k + (u(19) * 4.0) as u32) % 4;
                    let dy = top - 1.6 - 1.5 * k as f32;
                    let (o, a) = (0.09, 0.59);
                    let r = match side {
                        1 => (cx + o, cz - 0.55, cx + a, cz + 0.55),
                        2 => (cx - a, cz - 0.55, cx - o, cz + 0.55),
                        3 => (cx - 0.55, cz + o, cx + 0.55, cz + a),
                        _ => (cx - 0.55, cz - a, cx + 0.55, cz - o),
                    };
                    add(&mut self.parts, r, dy, dy + 1.1, Role::Drum, side);
                }
                taken.push(r);
            }
        }
        // a billboard on two posts across a few low roofs, printed both ways (along x, so it faces both streets)
        if floors <= 6.0 && !tower && u(213) < 0.12 && rw >= 8.0 {
            let (wb, zc) = ((rw - 1.0).min(mix(6.0, 10.0, u(214))), iz0 + 0.5 * rd);
            let x0 = ix0 + (rw - wb) * u(215);
            let posts = [(x0 + 0.8, zc - 0.15, x0 + 1.1, zc + 0.15), (x0 + wb - 1.1, zc - 0.15, x0 + wb - 0.8, zc + 0.15)];
            if posts.iter().all(|&p| free(&taken, p)) {
                for p in posts {
                    add(&mut self.parts, p, y, y + 2.6, Role::Pole, 0);
                    taken.push(p);
                }
                add(&mut self.parts, (x0, zc - 0.15, x0 + wb, zc + 0.15), y + 2.6, y + 2.6 + mix(2.8, 3.5, u(216)), Role::Sign, 1);
            }
        }
        // skylights over the stairs and halls of low roofs
        if floors <= 8.0 && !tower && u(70) < 0.35 {
            for k in 0..1 + (u(71) * 2.99) as u32 {
                let x = ix0 + rw * (0.2 + 0.27 * k as f32);
                let r = (x, iz0 + 0.5 * rd - 1.3, x + 1.8, iz0 + 0.5 * rd + 1.3);
                if free(&taken, r) {
                    add(&mut self.parts, r, y, y + 0.55, Role::Skylight, 0);
                    taken.push(r);
                }
            }
        }
        // split condensers in a cluster along the parapet across from the stair head, on their rack, fans toward the roof
        let clear = |taken: &Vec<Rect>, r: Rect| taken.iter().all(|t| r.2 + 0.3 <= t.0 || t.2 + 0.3 <= r.0 || r.3 + 0.3 <= t.1 || t.3 + 0.3 <= r.1);
        if u(72) < 0.6 && !gondola {
            let n = 2 + (u(73) * (rw / 1.6 - 2.0).max(1.0)) as u32;
            let (z0, z1, face) = if c0 & 2 == 0 { (iz1 + 0.35, iz1 + 0.75, 4) } else { (iz0 - 0.75, iz0 - 0.35, 3) };
            let mut x = ix0 + (rw - 1.3 * n as f32).max(0.0) * u(74);
            for k in 0..n {
                let (w, hh) = if hk(h, 80 + k) < 0.25 { (1.0, 1.3) } else { (0.85, 0.7) };
                let r = (x, z0, x + w, z1);
                if x + w > ix1 {
                    break;
                }
                if clear(&taken, r) {
                    add(&mut self.parts, r, y, y + 0.25 + hh, Role::Split, face);
                }
                x += w + mix(0.2, 0.6, hk(h, 100 + k));
            }
            taken.push((ix0, z0, ix1, z1));
        }
        // vent stacks and small housings over the roof, a few darker dots past 100 m
        for k in 0..2 + (u(75) * 4.99) as u32 {
            let (x, z) = (ix0 + 0.5 + (rw - 1.0) * hk(h, 120 + k), iz0 + 0.5 + (rd - 1.0) * hk(h, 140 + k));
            let s0 = if hk(h, 160 + k) < 0.3 { 0.45 } else { 0.18 };
            let r = (x - s0, z - s0, x + s0, z + s0);
            if clear(&taken, r) {
                add(&mut self.parts, r, y, y + mix(0.5, 1.2, hk(h, 180 + k)), Role::Vent, 0);
                taken.push(r);
            }
        }
        // the group's box round what was placed
        let kids = self.parts.len() - g - 1;
        if kids == 0 {
            self.parts.truncate(g);
        } else {
            let (lo, hi) = bound(&self.parts[g + 1..]);
            self.parts[g] = Part { lo, hi, style: s, parapet: 0.0, role: Role::Group, var: kids as u32, shell: 0, party: 0 };
        }
        if let Some((cx, cz, mut y0, hm)) = mast {
            for (k, (half, share)) in [(0.5f32, 0.4f32), (0.3, 0.35), (0.12, 0.25)].into_iter().enumerate() {
                let y1 = y0 + hm * share;
                add(&mut self.parts, (cx - half, cz - half, cx + half, cz + half), y0, y1, Role::Pole, (k == 2) as u32);
                y0 = y1;
            }
        }
    }
}
