//! The football stadium round the viewer (plan hdri-stadium stage 3): the stands, their seats and the crowd in them,
//! the roofs with their steel and lamps, the fascia and the facade, as analytic pieces met by each ray, and the
//! floodlights' light. Ported from the stadium lane's look rig (its geometry, crowd, roof and shading), whose look was
//! judged beside the night photographs (Mezokovesd from the grass, Krakow's stands).
//!
//! The stadium's frame: x across the pitch (touchlines at +-34 m), z along it (goal lines at +-52.5 m), y up from the
//! grass; the pitch's frame on the floor (`FloorParams::pitch_centre_m`, `pitch_heading_deg`) places it in the map, so
//! the viewer stands wherever the pitch is put round them. Four stands, each one low tier of eleven rows under a roof
//! 8.2-8.6 m high at its front, as a club ground's are (Mezokovesd): the main stand with a brick building behind it
//! and a press box, the opposite one, and two ends; corner towers on the sides; each stand a rake of treads and
//! risers cut by gangways with their half steps (and by vomitories in a tier of twelve rows or more), rails on the
//! fronts and the tops, a front wall of banners. LED boards round the pitch.
//!
//! - Each stand is met in its own frame (u along it, w away from the pitch, y up): a box first, then its faces in
//!   closed form (the rake's rows one by one, a few planes and boxes); the nearest opaque face is shaded once.
//! - In front of it, the layers with partial coverage, front to back (stadium_seats.rs `Layers`): the seats and the
//!   people on their cards, the rails and posts, the columns, the roof's ribs and girder (stadium_roof.rs), the lamps.
//! - Everything thin is the share of the texel's footprint it covers; every texture fades to its mean as the
//!   footprint grows past its features (no sparkle, no stair steps).
//! - The light is read, never summed per texel (stadium_light.rs): per seat, over a grid on each stand, over each
//!   roof's truss zone, an ambient cube made once per bake; the sheet's underside takes its own roof's lamps exactly
//!   (their pools on the corrugation).
//!
//! - The floods: corner masts (the pole, the headframe's lattice, each fitting's housing and lens) or a row of heads on
//!   each roof's fascia; the damp night air they light (stadium_mist.rs). The corner flags as cloth.
//! - The main stand's stair towers and its building's back wall are brick buildings (stadium_building.rs: the building
//!   kit's brick and grime, windows in reveals mirroring the stadium, doors with their lamps, signs, downpipes); the
//!   LED boards and the signs carry words in Makepad's own typefaces (stadium_text.rs).
//!
//! - The goals at the goal lines' middles (stadium_goal.rs): posts, crossbar and the net's frame as round tubes, the
//!   net's faces as its cords' share of the footprint, their shadows on the turf.
//! - The LED boards stand at the run-off's edge (pitch.rs `RUN_OFF_M`), the mown turf running on to them.
//! - With the roof "arched", the hangar's arched roof spans the whole bowl over the stands' roofs (stadium_vault.rs):
//!   its skylights light the bowl by day, and the floodlights hang under it on catwalks at night.

use std::sync::OnceLock;

use makepad_draw::*;

use super::noise::{hash01, value3};
use super::params::{FloorParams, StadiumParams};
use super::stadium_light::{cube_e, kelvin_rgb, Cube, CubeGrid, EnvLight, Fitting, Lamp, LightSet};
use super::stadium_mist::Mist;
use super::arch::{member_cover, stripe};
use super::stadium_roof::{corrugated, lattice, Section};
use super::stadium_building::{Face, FaceKind, Light};
use super::stadium_goal::{Goal, GOAL};
use super::stadium_seats::{cards, occupancy, Kit, Layers, Person, Row, Seat};
use super::stadium_vault::{Part, Vault};

const PITCH_HALF: [f32; 2] = [34.0, 52.5];
/// The lit pitch and its aprons as a rectangle for the bounce (x0, z0, x1, z1).
const PITCH_RECT: [f32; 4] = [-44.0, -63.0, 44.0, 63.0];
/// A gangway's width, a vomitory's half width.
const AISLE_M: f32 = 1.15;
const VOM_HALF_M: f32 = 1.25;
/// The LED boards' screens at full drive, per unit of their content, as run at a night match: their white 1.8 times
/// the turf before them (Krakow's LED boards: their blue field's blue at 1.4 times the turf's luminance, their white
/// letters clipped over 1.8; it stood at 3.0); the scoreboard idle.
const BOARD_NITS: f32 = 36.0;
/// A corner tower's (a stair core's) width along the stand, past its end.
const TOWER_M: f32 = 4.2;
/// The LED boards' rows: the side rows start at z -48 and run past +48 to the end of the board that crosses it, the
/// end rows run over |x| up to 30 (`make_boards`).
const BOARD_RUN: [f32; 2] = [48.0, 30.0];
/// At the feet of what stands on the turf (the boards, the goals' posts and ground bars, the corner flags' poles) the
/// mower leaves the blades uncut within this many metres (a cylinder mower's rollers stop short of a board; a
/// strimmer takes round a post unevenly), and they grow up to this much longer than the cut there.
const TURF_STRIP_M: f32 = 0.12;
const TURF_LONGER: f32 = 1.5;
/// Before the boards a row of grass of its own (pitch.rs `UNCUT_M` deep, its darker, varied tone the pitch's): uncut,
/// its blades up to this much longer than the cut at the boards' foot (24 cm on a 3 cm pitch), shorter toward the
/// pitch, so from anywhere on the pitch it stands up against the boards' foot.
const ROW_LONGER: f32 = 7.0;

/// What stands on the turf, for the GPU's mown turf (makepad-floor's `TurfFeet`), in the pitch's frame (u along its
/// length, v across; each mirrored about both axes): the boards' rows on the run-off's edges (pitch.rs `RUN_OFF_M`, the
/// turf's mown area) over |u| `boards[0]` and |v| `boards[1]`; the goals' posts at (`goal[0]`, `goal[1]`) of radius
/// `goal[2]` and the net's ground bars from |u| `goal[3]` back to `goal[4]` of radius `goal[5]`; the corner flags'
/// poles at (`flag[0]`, `flag[1]`) of radius `flag[2]`; the uncut strip at their feet and how much longer its blades
/// grow. The GPU grows the blades there and writes the share of each foot they hide, which `Env` lays over the
/// stadium (the planes' front cover).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurfFeet {
    pub boards: [f32; 2],
    pub goal: [f32; 6],
    pub flag: [f32; 3],
    pub strip: f32,
    pub longer: f32,
    /// The row of uncut grass before the boards: its depth and how much longer its blades grow at their foot.
    pub row: [f32; 2],
}

/// What stands on the turf of a stadium `sp` (`TurfFeet`); None without one.
pub fn turf_feet(sp: Option<&StadiumParams>) -> Option<TurfFeet> {
    let sp = sp.filter(|sp| sp.on)?;
    let r = 0.5 * GOAL.post;
    // (the rows' reach either way from the middle, as the boards are laid for this seed)
    let mut boards = [0.0f32; 2];
    for b in make_boards(sp.seed()) {
        boards[b.axis] = boards[b.axis].max(b.a.abs()).max(b.b.abs());
    }
    Some(TurfFeet {
        boards,
        goal: [PITCH_HALF[1] - r, 0.5 * GOAL.width + r, r, PITCH_HALF[1], PITCH_HALF[1] + GOAL.depth_foot, 0.5 * GOAL.frame],
        flag: [PITCH_HALF[1], PITCH_HALF[0], FLAG_POLE[1]],
        strip: TURF_STRIP_M,
        longer: TURF_LONGER,
        row: [super::pitch::UNCUT_M, ROW_LONGER],
    })
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn h3(a: i32, b: i32, c: i32, seed: u32) -> f32 {
    hash01(a, b, c, seed)
}

/// A value noise in -1..1.
fn vnoise(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    2.0 * value3(x, y, z, seed) - 1.0
}

/// An fbm whose octaves fade out as their wavelength nears the footprint (no sparkle far off), -1..1.
fn fbm_lod(x: f32, y: f32, z: f32, freq: f32, octaves: u32, seed: u32, foot: f32) -> f32 {
    let (mut s, mut amp, mut norm, mut f) = (0.0, 0.5, 0.0, freq);
    for o in 0..octaves {
        let k = ((1.0 / f / foot.max(1.0e-6) - 1.5) / 2.0).clamp(0.0, 1.0);
        if k <= 0.0 {
            break;
        }
        let of = o as f32;
        s += k * amp * vnoise(x * f + 0.37 * of, y * f - 0.71 * of, z * f + 0.13 * of, seed.wrapping_add(17 * o));
        norm += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    if norm > 0.0 { s / norm } else { 0.0 }
}

fn mul3(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Spread `n` items over `run` in chunks (one call: a call is a join of every worker, so more calls cost the slowest
/// worker's tail each), the items' order kept. None when a newer request overtook it: `cancelled` said so before or
/// after the call, or the runner skipped a chunk (an overtaken job's runner skips its rows); the caller then gives up
/// as an overtaken map does (`caster::rows_by`), never making the skipped chunks itself.
pub(crate) fn par<T: Send + Sync>(n: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool, f: &(dyn Fn(usize) -> T + Sync)) -> Option<Vec<T>> {
    const CHUNK: usize = 32;
    if cancelled() {
        return None;
    }
    let chunks = n.div_ceil(CHUNK);
    let cells: Vec<OnceLock<Vec<T>>> = (0..chunks).map(|_| OnceLock::new()).collect();
    run(chunks, &|c| {
        let _ = cells[c].set((c * CHUNK..((c + 1) * CHUNK).min(n)).map(f).collect());
    });
    if cancelled() {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for cell in cells {
        out.extend(cell.into_inner()?);
    }
    Some(out)
}

/// A tier of a stand's rake: row r's riser at w0 + r depth, its tread's top at y0 + r rise.
#[derive(Clone, Debug)]
struct Tier {
    w0: f32,
    y0: f32,
    rows: usize,
    depth: f32,
    rise: f32,
    /// The concourse under it (a tier over the one below): its floor's height and front (the lower tier's top).
    gap: Option<(f32, f32)>,
    boxes: bool,
    /// Its first row in the stadium's row table (rows without seats have none: every row has one entry).
    row0: usize,
}

impl Tier {
    fn w(&self, r: usize) -> f32 {
        self.w0 + r as f32 * self.depth
    }
    fn y(&self, r: usize) -> f32 {
        self.y0 + r as f32 * self.rise
    }
    fn top(&self) -> (f32, f32) {
        (self.w(self.rows), self.y(self.rows))
    }
}

#[derive(Clone, Debug)]
struct Vom {
    tier: usize,
    u: f32,
    r0: usize,
    r1: usize,
}

#[derive(Clone, Debug)]
struct Building {
    wb: f32,
    yb: f32,
    top: f32,
    u0: f32,
    u1: f32,
    uc: f32,
    /// The press box's glass: its foot and height (a band 0.3 m deep over and under it), 0.5 m before the facade.
    press_y: f32,
    press_h: f32,
}

#[derive(Clone, Debug)]
struct Tower {
    w0: f32,
    w1: f32,
    h: f32,
    brick: bool,
    albedo: [f32; 3],
}

/// A row of lamps under a roof: the plane through them (w, y and its normal in (w, y)) and its lamps (u, index).
#[derive(Clone, Debug)]
struct LampRow {
    w: f32,
    y: f32,
    n: [f32; 2],
    lamps: Vec<(f32, usize)>,
}

#[derive(Clone, Debug)]
struct Roof {
    sec: Section,
    u0: f32,
    u1: f32,
    w_b: f32,
    y_b: f32,
    /// The ribs: the first one's u, the bay, their count; the truss's outline inset, depths, members' half widths and
    /// thickness, its web's panel.
    rib0: f32,
    bay: f32,
    ribs: usize,
    top: f32,
    d0: f32,
    d1: f32,
    chord: f32,
    web: f32,
    slab: f32,
    pitch: f32,
    /// A column on the front girder every `props` ribs (0: a cantilever, no girder); the girder's plane, top, depth,
    /// chord.
    props: usize,
    w_g: f32,
    g_top: f32,
    g_depth: f32,
    g_chord: f32,
    lamp_rows: Vec<LampRow>,
    /// The truss zone's light: cubes over (u, s) without the lamps (they are added exactly).
    nodes: CubeGrid,
    lamps: Vec<usize>,
    y_lo: f32,
    y_hi: f32,
    steel: [f32; 3],
    purlin: f32,
    seed: u32,
    scoreboard: Option<(f32, f32)>,
}

#[derive(Clone, Debug)]
struct Banner {
    u0: f32,
    u1: f32,
    col: [f32; 3],
    seed: u32,
}

#[derive(Clone, Debug)]
struct Stand {
    ew: [f32; 2],
    eu: [f32; 2],
    u0: f32,
    u1: f32,
    fw: f32,
    fh: f32,
    tiers: Vec<Tier>,
    gang: Vec<f32>,
    voms: Vec<Vom>,
    building: Option<Building>,
    tower: Option<Tower>,
    roof: Option<Roof>,
    banners: Vec<Banner>,
    /// The back cladding's paint per block between the gangways (a stand without a building): its top row's seat
    /// colour, as a club ground paints the wall behind each block in that block's colour.
    panels: Vec<[f32; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    grid: CubeGrid,
    rows: std::ops::Range<usize>,
    seed: u32,
}

impl Stand {
    fn top(&self) -> (f32, f32) {
        self.tiers.last().map_or((self.fw, self.fh), Tier::top)
    }
    fn to_s(&self, q: [f32; 3]) -> [f32; 3] {
        [q[0] * self.eu[0] + q[1] * self.ew[0], q[2], q[0] * self.eu[1] + q[1] * self.ew[1]]
    }
    fn dir_s(&self, n: [f32; 3]) -> [f32; 3] {
        self.to_s(n)
    }
    fn local(&self, p: [f32; 3]) -> [f32; 3] {
        [p[0] * self.eu[0] + p[2] * self.eu[1], p[0] * self.ew[0] + p[2] * self.ew[1], p[1]]
    }
    fn in_gang(&self, u: f32) -> bool {
        self.gang.iter().any(|g| (u - g).abs() < 0.5 * AISLE_M)
    }
    /// The rake's top over w (the tread there, the concourse's ceiling, a tier's top).
    fn profile(&self, w: f32) -> f32 {
        let mut y = self.fh;
        for t in &self.tiers {
            if w < t.w0 {
                return match t.gap {
                    Some((_, w1)) if w >= w1 => t.y0 - t.rise,
                    _ => y,
                };
            }
            let r = ((w - t.w0) / t.depth).floor() as usize;
            y = if r < t.rows { t.y(r) } else { t.top().1 };
        }
        y
    }
}

/// The LED boards round the pitch: on a plane x = +-x0 or z = +-z0, segments along it.
#[derive(Clone, Debug)]
struct Board {
    /// 0: x = +-at (along z), 1: z = +-at (along x); the side's sign.
    axis: usize,
    sign: f32,
    at: f32,
    a: f32,
    b: f32,
    /// Its screen's mean drive (its ad's field and ink by their shares) and its sponsor (an index into stadium_text's
    /// SPONSORS).
    col: [f32; 3],
    kind: u32,
    seed: u32,
    /// The run of boards this one is in (they show one ad): its extent along the side.
    run: [f32; 2],
    /// Whether its ends (at `a`, at `b`) are free, no board beside them: a free end's outline is drawn by its
    /// coverage, a joint keeps its gap as it is (two coverages over one gap would show it twice).
    free: [bool; 2],
    cube: Cube,
}

/// The light the turf sends up as the map draws it, over the bowl's estimate of it (`LightSet::pitch_radiance`, the
/// floor kind's main albedo lit by the floods as a Lambertian ground). The drawn turf holds its sward's shade (pitch.rs
/// TURF_SHADE, the planes' PLANES_FLOOD_SHADE): measured at the centre spot under the roof's catwalks, 4.08 drawn
/// against 6.92 estimated (red; the floods' 147 on an albedo of 0.148). The roof over the bowl is lit by that light
/// alone at night, so it takes it as drawn; the stands keep the estimate they were judged by.
const VAULT_TURF_SEEN: f32 = 0.59;

/// What a ray meets first: its distance, the stand (or the boards: `usize::MAX`), what it is, its face's normal in
/// the stand's frame and the row it belongs to.
#[derive(Clone, Copy, Debug)]
struct Hit {
    t: f32,
    stand: usize,
    kind: Kind,
    n: [f32; 3],
    row: usize,
    aux: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Banner,
    Tread,
    Riser,
    Step,
    VomFloor,
    Mouth,
    VomWall,
    EndWall,
    ConcFloor,
    ConcWall,
    Balcony,
    BackWall,
    Cladding,
    Facade,
    PressGlass,
    PressBand,
    Walkway,
    Tower,
    Sheet,
    Fascia,
    Lip,
    Scoreboard,
    Board,
    /// The roof over the bowl (stadium_vault.rs): its `Part` by its index.
    Vault(u8),
}

/// The stadium, made once per bake.
#[derive(Clone)]
pub struct Stadium {
    across: [f32; 2],
    along: [f32; 2],
    centre: [f32; 2],
    eye: [f32; 3],
    stands: Vec<Stand>,
    rows: Vec<Row>,
    seats: Vec<Seat>,
    people: Vec<Option<Person>>,
    cubes: Vec<Cube>,
    kit: Kit,
    lights: LightSet,
    lit: f32,
    boards: Vec<Board>,
    ground: CubeGrid,
    /// How far round an eye seated in a stand its seats and people are figures (`stadium_near`), 0 for an eye
    /// elsewhere.
    near: f32,
    /// The stands' backs from the centre spot, across and along (`bowl_share`).
    bowl: [f32; 2],
    /// The corner masts (with that layout): their poles and headframes with the fittings' lenses.
    masts: Vec<Mast>,
    /// The roof-edge rows of heads (with that layout), one per roof.
    edge_rows: Vec<EdgeRow>,
    /// The damp night air the floods light (`stadium_mist`), None without one.
    mist: Option<std::sync::Arc<Mist>>,
    /// The four corner flags.
    flags: Vec<Flag>,
    /// The two goals.
    goals: Vec<Goal>,
    /// The seats and people near an eye seated in a stand, drawn as figures (`stadium_near`).
    near_set: super::stadium_near::NearSet,
    /// The roof over the whole bowl (roof "arched"), and the share of the open sky's light it passes to the ground under
    /// it (`daylight_under`; each node's first face), None without one.
    vault: Option<Vault>,
    under: Option<CubeGrid>,
}

/// A corner flag: its pole at the corner (`at`, stadium frame) and its cloth hanging limp from the pole's top on a
/// vertical plane turned `out` (unit, horizontal) from the pole, folded (`flag_fold`); the light on it there.
#[derive(Clone)]
struct Flag {
    at: [f32; 2],
    out: [f32; 2],
    seed: u32,
    cube: Cube,
    /// The size of its free corner turned back over the cloth, metres (0: hanging flat).
    flap: f32,
}

/// The corner flag's pole (its height and radius: the Laws of the Game's post, at least 1.5 m with a non-pointed top,
/// a 36 mm spring pole) and its cloth, the common 45 by 45 cm flag (the Laws set the post, not the flag): its hoist
/// tied to the pole at its top and `FLAG_TIE` down it, hanging in still air. Its 45 cm gathers into folds about 9 cm
/// apart and 4 cm deep, so it stands `FLAG_W` out from the pole (at its top and its foot), its foot `FLAG_L` down at
/// the pole and `FLAG_DROP` lower at the fly, where the free corner's weight pulls it; its top edge sags `FLAG_SAG`
/// at the fly.
const FLAG_POLE: [f32; 2] = [1.5, 0.018];
const FLAG_TIE: f32 = 0.42;
const FLAG_W: [f32; 2] = [0.24, 0.33];
const FLAG_L: f32 = 0.45;
const FLAG_DROP: f32 = 0.12;
const FLAG_SAG: f32 = 0.10;
/// A thin knitted polyester flag: the share of the light on its far face that comes through.
const FLAG_THROUGH: f32 = 0.35;

/// A corner mast: its tapered pole from the ground to under its headframe, and the headframe, a steel lattice of
/// `rows` x `cols` cells each holding a fitting (`cells`: the fitting's index, or none where one is missing), tilted
/// to the pitch (`eu` along it, `ev` up it, `n` its face, toward the pitch).
#[derive(Clone)]
struct Mast {
    base: [f32; 2],
    top: f32,
    ctr: [f32; 3],
    eu: [f32; 3],
    ev: [f32; 3],
    n: [f32; 3],
    size: [f32; 2],
    grid: [usize; 2],
    cells: Vec<Option<usize>>,
    /// The light on the steel at heights 0, 1/4 .. 1 of the pole and at the headframe.
    cubes: [Cube; 6],
}

/// A roof's edge row of floodlight heads on its fascia (the roof-edge layout): its stand, the row's plane (w) and
/// height (y) in the stand's frame, and its heads by u along the stand (their place, their fitting), in order of u.
#[derive(Clone)]
struct EdgeRow {
    stand: usize,
    w: f32,
    y: f32,
    heads: Vec<(f32, usize)>,
}

/// A mast's pole: its radius at the foot and under the headframe.
const POLE_R: [f32; 2] = [0.75, 0.42];
/// A fitting's housing and lens radius, and the headframe's members' half width.
const HOUSING_R: f32 = 0.40;
const LENS_R: f32 = 0.30;
const FRAME_HALF: f32 = 0.08;

/// The floodlights' layout.
#[derive(Clone, Copy, PartialEq)]
enum Floods {
    Masts,
    RoofEdge,
    /// Under the roof over the bowl: rows of heads on a catwalk along each side, hung from its ribs.
    Hung,
    Off,
}

struct StandSpec {
    axis: [f32; 2],
    len: f32,
    fw: f32,
    tiers: &'static [(usize, f32, f32, f32, f32, bool)],
    /// The roof: front edge w, its height, back w, back height.
    roof: [f32; 4],
    scheme: u8,
    gang: f32,
    building: bool,
    tower: Option<([f32; 3], bool)>,
    scoreboard: bool,
    /// A column on the roof's front girder every this many ribs.
    props: usize,
    /// How much older its seats are than the ground's others: their shells' fade added (the opposite stand's are
    /// Krakow's, bleached chalky and dusty before its low roof came).
    aged: f32,
}

/// A roof's bay along its stand (the ribs' spacing), and how far behind its front edge its front girder runs (the
/// girder's plane, where its props stand).
const ROOF_BAY_M: f32 = 5.3;
/// A roof's lattice purlins between its ribs: their spacing round the arc, depth, chords' and web's half widths
/// (Krakow's roof: light trusses about 0.6 m deep along the stand, every three metres or so).
const PURLIN_TRUSS: [f32; 4] = [3.2, 0.6, 0.045, 0.022];
const GIRDER_IN_M: f32 = 0.45;
/// A roof's fascia: how far it hangs under the front edge and stands over it (m). A low club roof's is a slim band
/// (Mezokovesd's about a metre); it was 2.05 m deep in all, drawn for roofs three times as high.
const FASCIA_M: [f32; 2] = [0.95, 0.35];
/// A roof's arc's rise over its chord, a share of the span. A low roof's sheet stays under its fascia's top as the
/// pitch sees it (its back a little under its front): it rose 0.06 of the span over a chord rising to the back, and
/// over a fascia this low its crown stood above it, the sheet's top seen from the pitch with a stair-stepped outline.
const ROOF_RISE: f32 = 0.03;

/// A roof's bays along a stand `len` long from `u0`: their count and the first rib's u. An odd number of bays, so an
/// eye on the stand's middle sits mid-bay, not in a rib's plane (review R7).
fn roof_ribs(u0: f32, len: f32) -> (usize, f32) {
    let nb = ((len / ROOF_BAY_M + 1.0e-3).floor() as usize).max(1);
    let nb = if nb % 2 == 0 { nb - 1 } else { nb };
    (nb, u0 + (len - nb as f32 * ROOF_BAY_M) / 2.0)
}

/// The tiers: rows, depth, rise, the concourse's width and height under it (0: none), hospitality boxes. Every stand
/// is one low tier of eleven rows under a roof whose front stands 8.2-8.6 m over the grass, as Mezokovesd's are (his
/// word on the last round's measure, "ja pas aan": from the corner flag its far stand rises about 4 degrees from its
/// foot to its roof; ours, two tiers under roofs at 15.5-23.6 m, rose 10.5 and the ground read small).
const SIDE_TIER: &[(usize, f32, f32, f32, f32, bool)] = &[(11, 0.80, 0.37, 0.0, 0.0, false)];
/// The opposite stand is one tier under a low roof, as the Krakow photograph's stand seen from its seats.
const OPP_TIER: &[(usize, f32, f32, f32, f32, bool)] = &[(11, 0.80, 0.37, 0.0, 0.0, false)];
const END_TIERS: &[(usize, f32, f32, f32, f32, bool)] = &[(11, 0.80, 0.37, 0.0, 0.0, false)];

/// The club ground of the rig (round 2's `default_params`): the main stand east (+x), the opposite stand west, the
/// two ends north (-z) and south (+z).
fn specs() -> [StandSpec; 4] {
    [
        StandSpec { axis: [1.0, 0.0], len: 106.0, fw: 43.0, tiers: SIDE_TIER, roof: [45.5, 8.4, 54.6, 9.0], scheme: 0, gang: 13.5, building: true, tower: Some(([0.22, 0.13, 0.058], true)), scoreboard: false, props: 3, aged: 0.0 },
        StandSpec { axis: [-1.0, 0.0], len: 106.0, fw: 43.0, tiers: OPP_TIER, roof: [45.2, 8.2, 54.4, 8.0], scheme: 1, gang: 13.0, building: false, tower: Some(([0.55, 0.30, 0.16], false)), scoreboard: false, props: 4, aged: 0.30 },
        StandSpec { axis: [0.0, -1.0], len: 96.0, fw: 62.0, tiers: END_TIERS, roof: [64.5, 8.6, 73.6, 8.4], scheme: 2, gang: 12.5, building: false, tower: None, scoreboard: false, props: 3, aged: 0.0 },
        StandSpec { axis: [0.0, 1.0], len: 96.0, fw: 62.0, tiers: END_TIERS, roof: [64.5, 8.6, 73.6, 8.4], scheme: 3, gang: 12.5, building: false, tower: None, scoreboard: false, props: 3, aged: 0.0 },
    ]
}

/// The seats' colours by the stand's scheme: blocks between the gangways, bands of rows (colour blocks, as real
/// stands are laid out).
fn seat_colour(scheme: u8, block: usize, nblocks: usize, row: usize, nrows: usize, tier: usize) -> [f32; 3] {
    const BLUE: [f32; 3] = [0.018, 0.075, 0.42];
    const YELLOW: [f32; 3] = [0.62, 0.40, 0.006];
    const LBLUE: [f32; 3] = [0.16, 0.42, 0.78];
    const ORANGE: [f32; 3] = [0.86, 0.15, 0.008];
    let db = (block as f32 - (nblocks as f32 - 1.0) / 2.0).abs();
    match scheme {
        0 => {
            if db < 1.0 && row >= 4 && row + 3 <= nrows {
                YELLOW
            } else if db < 2.0 && db >= 1.0 && (row + 2 == nrows || row + 1 == nrows) {
                YELLOW
            } else {
                BLUE
            }
        }
        1 => {
            if tier == 0 {
                if db < 1.0 && row >= 4 { LBLUE } else { YELLOW }
            } else if block % 3 != 1 {
                YELLOW
            } else {
                ORANGE
            }
        }
        // the ends in the club's two colours, block by block as Mezokovesd's stands (yellow and blue blocks between
        // the gangways, each tier the same); they were red and orange, which beside the veil read as one warm grey
        _ => {
            if (block + scheme as usize) % 2 == 0 { YELLOW } else { BLUE }
        }
    }
}

const ODD_COLOURS: [[f32; 3]; 6] = [[0.018, 0.075, 0.42], [0.62, 0.40, 0.006], [0.16, 0.42, 0.78], [0.60, 0.018, 0.014], [0.86, 0.15, 0.008], [0.75, 0.75, 0.74]];

/// The stadiums made last (the newest first, `KEEP_STADIUMS` of them), each by the hash of all it was made from
/// (`full`) and of what its light and geometry are made from (`lit`: its settings less the crowd's occupancy, the kits
/// and the mist, the pitch's frame, the eye, the units and the map's light). A bake of the same stadium under the same
/// light (a drag of anything else, a thumbnail, an export after a preview) takes it again; one that changes only the
/// crowd or the mist takes its light and geometry and makes only those again. A few are kept, so a thumbnail's
/// stadium (its own flat sky) does not push out the preview's. The lock is held only for the lookup and the store.
struct Made {
    full: u64,
    lit: u64,
    stadium: std::sync::Arc<Stadium>,
}
static MADE: std::sync::Mutex<Vec<Made>> = std::sync::Mutex::new(Vec::new());
const KEEP_STADIUMS: usize = 3;
/// The mists made last (the newest first), each by the hash of what it is made from (`Stadium::mist_key`); about
/// 28 MB each with the corner masts. The lock held only for the lookup and the store.
static MISTS: std::sync::Mutex<Vec<(u64, std::sync::Arc<Mist>)>> = std::sync::Mutex::new(Vec::new());
const KEEP_MISTS: usize = 2;

fn hash_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// `item` put first in a newest-first list kept to `keep` (the oldest go).
fn keep_newest<T>(list: &mut Vec<T>, item: T, keep: usize) {
    list.insert(0, item);
    list.truncate(keep.max(1));
}

impl Stadium {
    /// `new_par`, or a stadium made from the same inputs (`MADE`), or one made from the same light and geometry with
    /// its crowd and mist made again. None when a newer request overtook it (`par`); nothing is kept then.
    #[allow(clippy::too_many_arguments)]
    pub fn shared(sp: &StadiumParams, floor: Option<&FloorParams>, eye_m: f32, pitch_albedo: [f32; 3], env: Option<(super::floor::FloorLighting, Option<[f32; 3]>, Vec3f)>, lux: f32, night: f32, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<std::sync::Arc<Stadium>> {
        let frame = floor.map(|f| (f.pitch_centre(), f.pitch_heading()));
        let lit_sp = StadiumParams { occupancy: None, home_colour: None, home_second: None, away_colour: None, away_second: None, mist: None, ..sp.clone() };
        let lit = hash_of(&format!("{lit_sp:?}|{frame:?}|{}|{pitch_albedo:?}|{env:?}|{}|{}", eye_m.to_bits(), lux.to_bits(), night.to_bits()));
        let full = hash_of(&format!("{lit}|{sp:?}"));
        let (same, base) = {
            let made = MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            (made.iter().find(|m| m.full == full).map(|m| m.stadium.clone()), made.iter().find(|m| m.lit == lit).map(|m| m.stadium.clone()))
        };
        if let Some(same) = same {
            return Some(same);
        }
        // (made with the lock let go)
        let stadium = match base {
            Some(base) => {
                let mut stadium = (*base).clone();
                stadium.crowd(sp);
                stadium.mist = stadium.mist_for(sp, night, cancelled, run)?;
                stadium
            }
            None => Stadium::new_par(sp, floor, eye_m, pitch_albedo, env, lux, night, cancelled, run)?,
        };
        let made = std::sync::Arc::new(stadium);
        keep_newest(&mut MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), Made { full, lit, stadium: made.clone() }, KEEP_STADIUMS);
        Some(made)
    }

    /// Lets go of the stadiums and mists kept (a map whose stadium was turned off).
    pub fn forget() {
        MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        MISTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
    }

    /// The crowd of `sp` in the seats (its occupancy, nested by the seats' own hashes) and its kits.
    fn crowd(&mut self, sp: &StadiumParams) {
        let blocks: Vec<Vec<u16>> = self.stands.iter().map(|st| st.tiers.iter().map(|_| st.gang.len() as u16 + 1).collect()).collect();
        self.people = occupancy(&self.seats, &|s: u8, t: u8| blocks[s as usize][t as usize], sp.occupancy(), sp.seed());
        let [home, home2] = sp.home();
        let [away, away2] = sp.away();
        self.kit = Kit { home, home2, away, away2 };
        let mut near = super::stadium_near::figures(self.eye, self.near, &self.rows, &self.seats, &self.people, &self.kit);
        // (a figure's light less the lamps over it, which it takes exactly: their light falls from one side)
        let blocked = |a: [f32; 3], b: [f32; 3]| self.roof_blocks(a, b);
        near.light(&|k| {
            let s = &self.seats[k];
            let row = &self.rows[s.row as usize];
            let p = [s.c[0] - row.ew[0] * 0.15, s.c[1] + 0.95, s.c[2] - row.ew[1] * 0.15];
            self.lights.cube(p, &blocked, self.lit, false)
        });
        self.near_set = near;
    }

    /// What the mist is made from: the fittings (the seed, the layout, the roofs that carry and shade them), how lit
    /// they are, the mist's own setting, the eye in the stadium's frame, the units and how far after dusk it is.
    fn mist_key(&self, sp: &StadiumParams, night: f32) -> u64 {
        hash_of(&format!("{}|{}|{}|{}|{}|{:?}|{:?}|{}|{}", sp.seed(), sp.roofed(), sp.arched(), sp.floods(), self.lit.to_bits(), sp.mist.map(f32::to_bits), self.eye, self.lights.lux.to_bits(), night.to_bits()))
    }

    /// The mist (`stadium_mist`) from the eye, with a finer patch round each bank of fittings (a mast's headframe, a
    /// dozen of a roof's edge row), or the one made last from the same inputs (`MISTS`). Some(None) where there is
    /// none (clear air, by day, no floods); None when a newer request overtook it.
    fn mist_for(&self, sp: &StadiumParams, night: f32, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Option<std::sync::Arc<Mist>>> {
        let key = self.mist_key(sp, night);
        if let Some(kept) = MISTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, m)| m.clone()) {
            return Some(Some(kept));
        }
        let mut banks: Vec<([f32; 3], f32, Vec<u16>)> = self
            .masts
            .iter()
            .map(|m| {
                let mut ids: Vec<u16> = m.cells.iter().flatten().map(|&f| self.lights.fittings[f].cluster).collect();
                ids.sort_unstable();
                ids.dedup();
                (m.ctr, 0.5 * (m.size[0] * m.size[0] + m.size[1] * m.size[1]).sqrt(), ids)
            })
            .collect();
        // (a roof's edge row: a bank per cluster of its heads, at their centre, as wide as they reach)
        for row in &self.edge_rows {
            let mut ids: Vec<u16> = row.heads.iter().map(|&(_, f)| self.lights.fittings[f].cluster).collect();
            ids.sort_unstable();
            ids.dedup();
            for id in ids {
                let pos: Vec<[f32; 3]> = row.heads.iter().map(|&(_, f)| &self.lights.fittings[f]).filter(|f| f.cluster == id).map(|f| f.pos).collect();
                let n = pos.len().max(1) as f32;
                let c = [0, 1, 2].map(|k| pos.iter().map(|p| p[k]).sum::<f32>() / n);
                let r = pos.iter().map(|p| ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2)).sqrt()).fold(1.0f32, f32::max);
                banks.push((c, r, vec![id]));
            }
        }
        let blocked = |a: [f32; 3], b: [f32; 3]| self.roof_blocks(a, b);
        let made = Mist::new(&self.lights, self.lit, sp.mist(), night, self.eye, &banks, &blocked, cancelled, run)?.map(std::sync::Arc::new);
        if let Some(m) = &made {
            keep_newest(&mut MISTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), (key, m.clone()), KEEP_MISTS);
        }
        Some(made)
    }

    /// The stadium of `sp` placed by the floor's pitch (its centre spot and heading; under the viewer and heading
    /// north without one), seen from `eye_m` over the grass. `pitch_albedo` is the turf's mean (the bounce), `env` the
    /// map's light (the floor's, its key's direction and the ground's albedo; None in a map without one), `lux` the
    /// scene's units per lux, `night` how far after dusk it is (0 by day, 1 from 6 degrees down: the mist the floods
    /// light is the night's). Its tables and its light are spread over `run`; None when a newer request overtook it
    /// (`par`).
    #[allow(clippy::too_many_arguments)]
    pub fn new_par(sp: &StadiumParams, floor: Option<&FloorParams>, eye_m: f32, pitch_albedo: [f32; 3], env: Option<(super::floor::FloorLighting, Option<[f32; 3]>, Vec3f)>, lux: f32, night: f32, cancelled: &dyn Fn() -> bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Option<Stadium> {
        let (centre, heading) = match floor {
            Some(f) => {
                let [east, north] = f.pitch_centre();
                ([east, -north], f.pitch_heading().to_radians())
            }
            None => ([0.0, 0.0], 0.0),
        };
        // (x across to the left of the length's way, so the frame is right-handed as the rig's is: x, up, z)
        let along = [heading.sin(), -heading.cos()];
        let across = [along[1], -along[0]];
        let eye = [-(centre[0] * across[0] + centre[1] * across[1]), eye_m, -(centre[0] * along[0] + centre[1] * along[1])];
        let seed = sp.seed();
        let roofed = sp.roofed();
        let arched = sp.arched();
        let floods = match sp.floods() {
            "roof_edge" if roofed => Floods::RoofEdge,
            "roof_edge" => {
                log!("hdri stadium: the roof-edge floodlights stand on the roofs' fascia; without roofs the corner masts light it");
                Floods::Masts
            }
            "off" => Floods::Off,
            // (the corner masts would stand through a roof over the bowl: under one they hang from it)
            _ if arched => Floods::Hung,
            _ => Floods::Masts,
        };

        let mut stands = Vec::new();
        let mut rows = Vec::new();
        let mut seats = Vec::new();
        let mut lamps = Vec::new();
        let mut edge_heads: Vec<([f32; 3], usize, f32)> = Vec::new();
        for (si, spec) in specs().iter().enumerate() {
            let st = build_stand(si, spec, seed, roofed, &mut rows, &mut seats, &mut lamps, &mut edge_heads);
            stands.push(st);
        }

        // the roof over the bowl, its glazing lit by the map's sky and sun outside
        let vault = arched.then(|| {
            let outside = |n: [f32; 3]| -> [f32; 3] {
                let Some((lit, key, _)) = &env else { return [0.0; 3] };
                let nm = [n[0] * across[0] + n[2] * along[0], n[1], n[0] * across[1] + n[2] * along[1]];
                let cs = key.map_or(0.0, |k| (k[0] * nm[0] + k[1] * nm[1] + k[2] * nm[2]).max(0.0));
                let e = lit.day(nm, cs) + lit.night(nm, cs);
                [e.x, e.y, e.z]
            };
            Vault::new(seed, &outside, floods == Floods::Hung)
        });

        // the floodlights
        let mut fittings = Vec::new();
        let mut reps = Vec::new();
        let mut masts = Vec::new();
        let mut edge_rows = Vec::new();
        match floods {
            Floods::Masts => corner_masts(seed, &mut fittings, &mut reps, &mut masts),
            Floods::RoofEdge => roof_edge(seed, &edge_heads, &stands, &mut fittings, &mut reps, &mut edge_rows),
            Floods::Hung => {
                let heads = vault.as_ref().map_or(Vec::new(), |v| v.hung_heads(seed));
                hung(seed, &heads, &stands, &mut fittings, &mut reps, &mut edge_rows);
            }
            Floods::Off => {}
        }
        let lit = sp.lit();
        let mut lights = LightSet {
            fittings,
            reps,
            lamps,
            lux,
            pitch: PITCH_RECT,
            pitch_radiance: [0.0; 3],
            ambient: 0.05,
            env: env.map(|(lit, key, ground)| EnvLight { lit, key, ground, across, along }),
            vault: None,
            vault_bounce: [1.0; 3],
        };
        // under a roof over the bowl: the share of the open sky's light it passes to the ground (a 2 m grid), and its
        // mean over the pitch for the ground's bounce
        let under = match (&vault, &lights.env) {
            (Some(v), Some(env)) => {
                let shape = v.shape.clone();
                let (hx, hz) = (super::stadium_vault::HALF_X, super::stadium_vault::HALF_Z);
                let (nx, nz) = ((hx).ceil() as usize + 1, (hz).ceil() as usize + 1);
                let origin = [-hx, -hz, 0.0];
                let step = [2.0 * hx / (nx - 1) as f32, 2.0 * hz / (nz - 1) as f32, 1.0];
                let lit = &env.lit;
                let open = lit.sky + lit.sun * lit.sun_level + lit.night;
                let sky = lit.sky + lit.night;
                let stands = &stands;
                let ratio = par(nx * nz, run, cancelled, &|i| {
                    let (ix, iz) = (i / nz, i % nz);
                    let p = [origin[0] + ix as f32 * step[0], 0.05, origin[1] + iz as f32 * step[1]];
                    let e = daylight_looks(p, &shape, stands, [sky.x, sky.y, sky.z]);
                    let r = |e: f32, o: f32| if o > 0.0 { (e / o).min(1.0) } else { 0.0 };
                    let k = [r(e[0], open.x), r(e[1], open.y), r(e[2], open.z)];
                    [k, [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]]
                })?;
                let grid = CubeGrid { origin, step, n: [nx, nz, 1], cubes: ratio };
                let mut mean = [0.0f32; 3];
                let mut count = 0.0;
                for ix in 0..nx {
                    for iz in 0..nz {
                        let (x, z) = (origin[0] + ix as f32 * step[0], origin[1] + iz as f32 * step[1]);
                        if x.abs() <= PITCH_HALF[0] && z.abs() <= PITCH_HALF[1] {
                            let k = grid.cubes[ix * nz + iz][0];
                            for ch in 0..3 {
                                mean[ch] += k[ch];
                            }
                            count += 1.0;
                        }
                    }
                }
                lights.vault_bounce = mean.map(|m| m / f32::max(count, 1.0));
                lights.vault = Some(shape);
                Some(grid)
            }
            (Some(v), None) => {
                lights.vault = Some(v.shape.clone());
                lights.vault_bounce = [0.0; 3];
                None
            }
            _ => None,
        };
        // the pitch's irradiance from the floods (1 m nodes) and its mean over the pitch: the bounce's source
        let (gx, gz) = (161usize, 181usize);
        let ground_e = par(gx * gz, run, cancelled, &|i| {
            let (ix, iz) = (i / gz, i % gz);
            lights.ground(-80.0 + ix as f32, -90.0 + iz as f32, lit)
        })?;
        let mut mean = [0.0f32; 3];
        let mut count = 0.0;
        for ix in 0..gx {
            for iz in 0..gz {
                let (x, z) = (-80.0 + ix as f32, -90.0 + iz as f32);
                if x.abs() <= PITCH_HALF[0] && z.abs() <= PITCH_HALF[1] {
                    let e = ground_e[ix * gz + iz];
                    for ch in 0..3 {
                        mean[ch] += e[ch];
                    }
                    count += 1.0;
                }
            }
        }
        lights.pitch_radiance = [0, 1, 2].map(|ch| pitch_albedo[ch] * mean[ch] / count.max(1.0) / std::f32::consts::PI);
        let ground = CubeGrid { origin: [-80.0, -90.0, 0.0], step: [1.0, 1.0, 1.0], n: [gx, gz, 1], cubes: ground_e.iter().map(|e| [*e, [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]]).collect() };

        let bowl = stands.iter().fold([0.0f32; 2], |b, st| if st.ew[0].abs() > 0.5 { [b[0].max(st.hi[1]), b[1]] } else { [b[0], b[1].max(st.hi[1])] });
        let kit = Kit { home: [0.0; 3], home2: [0.0; 3], away: [0.0; 3], away2: [0.0; 3] };
        let mut stadium = Stadium { across, along, centre, eye, stands, rows, seats, people: Vec::new(), cubes: Vec::new(), kit, lights, lit, boards: Vec::new(), ground, near: 0.0, bowl, masts: Vec::new(), edge_rows, mist: None, flags: Vec::new(), goals: Vec::new(), near_set: Default::default(), vault: None, under };
        // an eye seated in the crowd sees the seats and people round it as figures, the cards only past them
        stadium.near = if stadium.stands.iter().any(|st| {
            let q = st.local(stadium.eye);
            q[0] > st.u0 && q[0] < st.u1 && q[1] > st.fw && q[1] < st.top().0
        }) {
            super::stadium_near::NEAR_FIGURES_M
        } else {
            0.0
        };
        stadium.crowd(sp);
        // the light: per seat, over each stand's grid, over each roof's truss zone, per board
        let blocked = |a: [f32; 3], b: [f32; 3]| stadium.roof_blocks(a, b);
        let cubes = par(stadium.seats.len(), run, cancelled, &|k| {
            let s = &stadium.seats[k];
            let row = &stadium.rows[s.row as usize];
            let p = [s.c[0] - row.ew[0] * 0.15, s.c[1] + 0.95, s.c[2] - row.ew[1] * 0.15];
            stadium.lights.cube(p, &blocked, lit, true)
        })?;
        let mut grids = Vec::new();
        let mut roof_grids = Vec::new();
        for st in &stadium.stands {
            let g = &st.grid;
            let n = g.n[0] * g.n[1] * g.n[2];
            grids.push(par(n, run, cancelled, &|i| {
                let (iu, rest) = (i / (g.n[1] * g.n[2]), i % (g.n[1] * g.n[2]));
                let (iw, iy) = (rest / g.n[2], rest % g.n[2]);
                let q = [g.origin[0] + iu as f32 * g.step[0], g.origin[1] + iw as f32 * g.step[1], g.origin[2] + iy as f32 * g.step[2]];
                stadium.lights.cube(st.to_s(q), &blocked, lit, true)
            })?);
            roof_grids.push(st.roof.as_ref().map(|roof| {
                let g = &roof.nodes;
                par(g.n[0] * g.n[1], run, cancelled, &|i| {
                    let (iu, js) = (i / g.n[1], i % g.n[1]);
                    let s = js as f32 * g.step[1];
                    let dep = roof.d0 + (roof.d1 - roof.d0) * (s / roof.sec.length()).clamp(0.0, 1.0);
                    let (w, y) = roof.sec.point(s, roof.top + 0.5 * dep);
                    stadium.lights.cube(st.to_s([g.origin[0] + iu as f32 * g.step[0], w, y]), &blocked, lit, false)
                })
            }).map_or(Some(None), |r| r.map(Some))?);
        }
        let boards = make_boards(seed);
        let board_cubes = par(boards.len(), run, cancelled, &|i| {
            let b = &boards[i];
            let m = 0.5 * (b.a + b.b);
            let p = if b.axis == 0 { [b.sign * (b.at - 0.3), 0.6, m] } else { [m, 0.6, b.sign * (b.at - 0.3)] };
            stadium.lights.cube(p, &blocked, lit, true)
        })?;
        stadium.cubes = cubes;
        for (st, (g, r)) in stadium.stands.iter_mut().zip(grids.into_iter().zip(roof_grids)) {
            st.grid.cubes = g;
            if let (Some(roof), Some(r)) = (st.roof.as_mut(), r) {
                roof.nodes.cubes = r;
            }
        }
        stadium.boards = boards.into_iter().zip(board_cubes).map(|(b, cube)| Board { cube, ..b }).collect();
        // the roof over the bowl: the light on its steel and sheet over (z, s)
        if let Some(mut v) = vault {
            let g = v.nodes.n;
            let vref = &v;
            let blocked = |a: [f32; 3], b: [f32; 3]| stadium.roof_blocks(a, b);
            // (the vault takes the pitch's light as the turf is drawn: `VAULT_TURF_SEEN`)
            let mut seen = stadium.lights.clone();
            seen.pitch_radiance = seen.pitch_radiance.map(|r| r * VAULT_TURF_SEEN);
            let seen = &seen;
            v.nodes.cubes = par(g[0] * g[1], run, cancelled, &|i| seen.cube(vref.node_at(i / g[1], i % g[1]), &blocked, lit, true))?;
            stadium.vault = Some(v);
        }
        // the masts' steel lit along the pole and at the headframe (the other masts' floods, the pitch's bounce)
        let blocked = |a: [f32; 3], b: [f32; 3]| stadium.roof_blocks(a, b);
        for m in &mut masts {
            let to_pitch = [-m.base[0].signum() * 1.2, 0.0, -m.base[1].signum() * 1.2];
            let ps: [[f32; 3]; 6] = std::array::from_fn(|k| {
                if k < 5 {
                    [m.base[0] + to_pitch[0], m.top * k as f32 / 4.0 + 0.5, m.base[1] + to_pitch[2]]
                } else {
                    [m.ctr[0] + m.n[0] * 1.5, m.ctr[1], m.ctr[2] + m.n[2] * 1.5]
                }
            });
            let cubes = par(6, run, cancelled, &|k| stadium.lights.cube(ps[k], &blocked, lit, false))?;
            m.cubes = std::array::from_fn(|k| cubes[k]);
        }
        // the corner flags, each hanging its own way out from the corner
        let flags = [(1.0f32, 1.0f32), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
            .iter()
            .enumerate()
            .map(|(k, &(sx, sz))| {
                let at = [sx * PITCH_HALF[0], sz * PITCH_HALF[1]];
                let a = sz.atan2(sx) + (h3(k as i32, 1, 0, seed) - 0.5) * 2.0;
                let out = [a.cos(), a.sin()];
                let cube = stadium.lights.cube([at[0], 1.2, at[1]], &blocked, lit, false);
                // (most flags hang with their free corner turned back, as left after the last wind)
                let flap = if h3(k as i32, 2, 0, seed) < 0.75 { 0.09 + 0.06 * h3(k as i32, 3, 0, seed) } else { 0.0 };
                Flag { at, out, seed: seed.wrapping_add(k as u32 * 17), cube, flap }
            })
            .collect();
        // the goals, each lit by a cube at its mouth
        let goals = [-1.0f32, 1.0]
            .iter()
            .map(|&side| {
                let cube = stadium.lights.cube([0.0, 1.3, side * (PITCH_HALF[1] + 0.5)], &blocked, lit, false);
                Goal::new(&GOAL, side, PITCH_HALF[1], cube, &stadium.lights)
            })
            .collect();
        stadium.masts = masts;
        stadium.flags = flags;
        stadium.goals = goals;
        stadium.mist = stadium.mist_for(sp, night, cancelled, run)?;
        Some(stadium)
    }

    /// The floodlights' irradiance on the grass at (x, z) metres from the viewer's foot (the map's frame), scene
    /// units.
    pub fn ground_irradiance(&self, x: f32, z: f32) -> Vec3f {
        let (px, pz) = (x - self.centre[0], z - self.centre[1]);
        let (sx, sz) = (px * self.across[0] + pz * self.across[1], px * self.along[0] + pz * self.along[1]);
        let g = &self.ground;
        if !(sx > -80.0 && sx < 80.0 && sz > -90.0 && sz < 90.0) {
            return Vec3f::default();
        }
        let c = g.at([sx, sz, 0.0]);
        // (the goals' shadows: the share of the floods' light they leave here)
        let left = self.goals.iter().fold(1.0f32, |k, goal| k * goal.light_left(sx, sz));
        let mut e = [c[0][0] * left, c[0][1] * left, c[0][2] * left];
        // the LED boards' own light on the grass before them (after dusk): each screen a long upright emitter of its
        // mean drive at the boards' white (`BOARD_NITS`), from 0.10 to 0.86 m up; on level ground x in front of it the
        // view factor of such a strip, (x / hypot(x, h0) - x / hypot(x, h1)) / 2 (0 at its foot, where the screen is
        // edge on; 0.31 at 0.3 m; 0.06 at 2 m), times the share of its length the point sees (the angle it spans)
        let glow = BOARD_NITS * self.lights.lux * self.lit;
        if glow > 0.0 {
            for b in &self.boards {
                let (k, along) = if b.axis == 0 { (sx, sz) } else { (sz, sx) };
                let x = (b.at - k * b.sign).max(0.0);
                if !(x > 0.0 && x < 3.0) || along < b.a - 3.0 || along > b.b + 3.0 {
                    continue;
                }
                let f = 0.5 * (x / (x * x + 0.01).sqrt() - x / (x * x + 0.86 * 0.86).sqrt());
                let share = (((b.b - along) / x).atan() - ((b.a - along) / x).atan()) / std::f32::consts::PI;
                let k = std::f32::consts::PI * f * share * glow;
                for ch in 0..3 {
                    e[ch] += b.col[ch] * k;
                }
            }
        }
        vec3f(e[0], e[1], e[2])
    }

    /// Under a roof over the bowl, the share of the open sky's light (day and night, the sun's and the moon's with it)
    /// that reaches the ground at (x, z) metres from the viewer's foot (the map's frame) through its skylights and
    /// gables, spread by their milky glass (`daylight_looks`), per channel; 1 a metre past its ends (the ground there,
    /// seen through the open corners, takes the open sky), blended over that metre. None without one.
    pub fn daylight_under(&self, x: f32, z: f32) -> Option<Vec3f> {
        let grid = self.under.as_ref()?;
        let (px, pz) = (x - self.centre[0], z - self.centre[1]);
        let (sx, sz) = (px * self.across[0] + pz * self.across[1], px * self.along[0] + pz * self.along[1]);
        let out = (sx.abs() - super::stadium_vault::HALF_X).max(sz.abs() - super::stadium_vault::HALF_Z);
        let inside = 1.0 - smooth(0.0, 1.0, out);
        if !(inside > 0.0) {
            return Some(Vec3f::all(1.0));
        }
        let k = grid.at([sx, sz, 0.0])[0];
        Some(vec3f(1.0 + (k[0] - 1.0) * inside, 1.0 + (k[1] - 1.0) * inside, 1.0 + (k[2] - 1.0) * inside))
    }

    /// How much of the ground at (x, z) metres from the viewer's foot (the map's frame) the bowl closes in: 1 inside
    /// the stands' backs, 0 from 15 m beyond them. That ground is seen over its own short distance, not blended into
    /// the horizon's haze as a plain's is (`Atmosphere::sky_over_near`).
    pub fn bowl_share(&self, x: f32, z: f32) -> f32 {
        let (px, pz) = (x - self.centre[0], z - self.centre[1]);
        let (sx, sz) = (px * self.across[0] + pz * self.across[1], px * self.along[0] + pz * self.along[1]);
        let out = (sx.abs() - self.bowl[0]).max(sz.abs() - self.bowl[1]);
        1.0 - smooth(0.0, 15.0, out)
    }

    /// The stadium along the unit `d` (the map's frame, from the eye) in front of `tmax` (where the grass is met, or
    /// infinity) for a texel `texel` radians wide: what it puts there (premultiplied) and the share of what lies behind
    /// that still shows. None where the look meets none of it.
    pub fn seen(&self, d: Vec3f, tmax: f32, texel: f32) -> Option<(Vec3f, f32, f32)> {
        let ds = [d.x * self.across[0] + d.z * self.across[1], d.y, d.x * self.along[0] + d.z * self.along[1]];
        let o = self.eye;
        let foot = texel.max(0.0);
        let mut best: Option<Hit> = None;
        let mut spans = [None; 4];
        for (si, st) in self.stands.iter().enumerate() {
            let ol = st.local(o);
            let dl = st.local(ds);
            if let Some(span) = slab(ol, dl, st.lo, st.hi, tmax) {
                spans[si] = Some(span);
                self.opaque(si, st, ol, dl, span, &mut best);
            }
        }
        self.board_hit(o, ds, &mut best, tmax, foot);
        self.vault_hit(o, ds, &mut best, tmax);
        let t_op = best.map_or(tmax, |h| h.t);
        let mut layers = Layers::new();
        if let Some(v) = &self.vault {
            v.layers(o, ds, t_op, foot, &mut layers);
        }
        self.board_layers(o, ds, t_op, foot, &mut layers);
        self.mast_layers(o, ds, t_op, foot, &mut layers);
        self.edge_layers(o, ds, t_op, foot, &mut layers);
        self.flag_layers(o, ds, t_op, foot, &mut layers);
        for goal in &self.goals {
            goal.layers(o, ds, t_op, foot, &GOAL, &mut layers);
        }
        for (si, st) in self.stands.iter().enumerate() {
            if let Some((t_in, t_out)) = spans[si] {
                let ol = st.local(o);
                let dl = st.local(ds);
                self.stand_layers(st, ol, dl, t_op, foot, &mut layers);
                // only the rows whose seat lines lie within a card's reach of the span the ray crosses (they are in
                // order of w)
                let t_end = t_out.min(t_op);
                if t_end > t_in {
                    let (wa, wb) = (ol[1] + dl[1] * t_in, ol[1] + dl[1] * t_end);
                    let (lo, hi) = (wa.min(wb) - 1.0, wa.max(wb) + 1.0);
                    let rows = &self.rows[st.rows.clone()];
                    let a = rows.partition_point(|r| r.w < lo);
                    let b = rows.partition_point(|r| r.w <= hi);
                    if b > a {
                        cards(o, ds, t_op, foot, self.near_set.skip(), &rows[a..b], &self.seats, &self.people, &self.cubes, &self.kit, &mut layers);
                    }
                }
            }
        }
        let lamps = |si: usize, p: [f32; 3], n: [f32; 3]| self.stands[si].roof.as_ref().map_or([0.0; 3], |r| self.lamps_e(&r.lamps, p, n));
        super::stadium_near::trace(o, ds, t_op, foot, &self.near_set, &lamps, &mut layers);
        if best.is_none() && layers.n == 0 {
            return None;
        }
        let (sum, tr) = layers.composite(t_op);
        let sum = vec3f(sum[0], sum[1], sum[2]);
        // (the depth the mist takes it at: its front layer's, else the face's)
        let front = if layers.n > 0 && layers.t[0] < t_op { layers.t[0] } else { t_op };
        match best {
            Some(hit) => {
                let c = self.shade(&hit, o, ds, foot);
                Some((sum + c * tr, 0.0, front))
            }
            None => Some((sum, tr, front)),
        }
    }

    /// The mist along the unit `d` (the map's frame) up to `t` metres: the light it adds and the share of what lies
    /// there that passes. None without a mist.
    pub fn mist_at(&self, d: Vec3f, t: f32) -> Option<(Vec3f, f32)> {
        let mist = self.mist.as_ref()?;
        let ds = [d.x * self.across[0] + d.z * self.across[1], d.y, d.x * self.along[0] + d.z * self.along[1]];
        let (s, tr) = mist.at(ds, t);
        Some((vec3f(s[0], s[1], s[2]), tr))
    }

    /// The corner flags along the ray (stadium frame) before `tmax`, into `layers`: each pole a thin yellow cylinder,
    /// each cloth on its plane, its outline the share of the footprint it covers, lit through the normal of its folds
    /// (`flag_fold`) by both faces' light, a thin cloth letting a share of the light behind it through.
    fn flag_layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        let flat2 = d[0] * d[0] + d[2] * d[2];
        if flat2 < 1.0e-8 {
            return;
        }
        let fl = flat2.sqrt();
        for f in &self.flags {
            let (ox, oz) = (o[0] - f.at[0], o[2] - f.at[1]);
            // the pole
            let t = -(ox * d[0] + oz * d[2]) / flat2;
            if t > 1.0e-3 && t < tmax {
                let y = o[1] + d[1] * t;
                let (qx, qz) = (ox + d[0] * t, oz + d[2] * t);
                let b = (qx * qx + qz * qz).sqrt();
                let fp = (foot * t / fl).max(1.0e-4);
                let cover = ((FLAG_POLE[1] - b) / fp + 0.5).clamp(0.0, 1.0) * ((FLAG_POLE[0] - y) / fp + 0.5).clamp(0.0, 1.0) * (y / fp + 0.5).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let (sx, sz) = (-d[2] / fl, d[0] / fl);
                    let side = ((qx * sx + qz * sz) / FLAG_POLE[1]).clamp(-1.0, 1.0);
                    let back = (1.0 - side * side).sqrt();
                    let n = [sx * side - d[0] / fl * back, 0.0, sz * side - d[2] / fl * back];
                    let e = cube_e(&f.cube, n);
                    let paint = [0.62, 0.44, 0.02];
                    layers.push(t, [0, 1, 2].map(|k| paint[k] * e[k] / pi), cover);
                }
            }
            // the cloth's plane: through the pole's axis along `out`
            let pn = [-f.out[1], 0.0, f.out[0]];
            let dn = d[0] * pn[0] + d[2] * pn[2];
            if dn.abs() < 1.0e-4 {
                continue;
            }
            let t = -(ox * pn[0] + oz * pn[2]) / dn;
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let (qx, qz) = (ox + d[0] * t, oz + d[2] * t);
            let a = qx * f.out[0] + qz * f.out[1];
            let b = FLAG_POLE[0] - (o[1] + d[1] * t);
            let fp = (foot * t / dn.abs().max(0.2)).max(1.0e-4);
            // the outline: out from the pole to the gathered width, its top edge sagging toward the fly, its foot
            // drooping to the free corner; the free edges follow the folds in and out
            let fx = |a: f32| (a / FLAG_W[1]).clamp(0.0, 1.0);
            let w = FLAG_W[0] + (FLAG_W[1] - FLAG_W[0]) * (b / FLAG_L).clamp(0.0, 1.0) + 0.8 * flag_fold(FLAG_W[1], b, f.seed);
            let top = FLAG_SAG * fx(a) * fx(a);
            let len = FLAG_L + FLAG_DROP * fx(a) + 0.5 * flag_fold(a, FLAG_L, f.seed);
            // the free corner turned back over the cloth (`Flag::flap`, 0: none): in the corner's own frame u from the
            // fly edge in, v from the foot up, both over the flap's size; the corner short of u + v = 1 is folded over
            // that line onto the triangle beyond it (u + v over 1, u and v under 1), so the outline loses the corner
            // and that triangle shows the cloth's reverse face
            let (u, v) = if f.flap > 0.0 { ((w - a) / f.flap, (len - b) / f.flap) } else { (9.0, 9.0) };
            let fold_fp = fp / f.flap.max(1.0e-3);
            let gone = if u < 1.0 && v < 1.0 { ((u + v - 1.0) / fold_fp + 0.5).clamp(0.0, 1.0) } else { 1.0 };
            let cover = ((a + 0.004) / fp + 0.5).clamp(0.0, 1.0) * ((w - a) / fp + 0.5).clamp(0.0, 1.0) * ((b - top) / fp + 0.5).clamp(0.0, 1.0) * ((len - b) / fp + 0.5).clamp(0.0, 1.0) * gone;
            if cover <= 0.0 {
                continue;
            }
            let on_flap = ((u + v - 1.0) / fold_fp + 0.5).clamp(0.0, 1.0) * ((1.0 - u) / fold_fp + 0.5).clamp(0.0, 1.0) * ((1.0 - v) / fold_fp + 0.5).clamp(0.0, 1.0);
            // the folds' normal from the height's slope (the folds are about 9 cm across: their detail fades as the
            // footprint reaches a third of that, to the gathered cloth's mean); the hems are 1.5 cm and fade sooner
            // (under two texels they are gone)
            let keep = smooth(0.035, 0.012, fp);
            let keep_hem = smooth(0.008, 0.003, fp);
            let e = 0.002f32;
            let h = |a: f32, b: f32| flag_fold(a, b, f.seed) * keep + flag_hem(a, b, w, len, f.seed) * keep_hem;
            let (h0, ha, hb) = (h(a, b), h(a + e, b), h(a, b + e));
            let (ga, gb) = ((ha - h0) / e, (hb - h0) / e);
            // (the plane's axes: a out along `out`, b down; the face toward the eye; the height is off the plane
            // toward the face's side)
            let face = if dn < 0.0 { pn } else { [-pn[0], 0.0, -pn[2]] };
            let n = [face[0] - ga * f.out[0], gb, face[2] - ga * f.out[1]];
            // (the flap lies open about 50 degrees from the cloth, turned on its fold line: its reverse face looks
            // toward the eye's side and up, out toward the fly)
            let nf = [face[0] * 0.64 + f.out[0] * 0.35, 0.68, face[2] * 0.64 + f.out[1] * 0.35];
            let n = [0, 1, 2].map(|k| n[k] * (1.0 - on_flap) + nf[k] * on_flap);
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1.0e-6);
            let n = [n[0] / l, n[1] / l, n[2] / l];
            let (ef, eb) = (cube_e(&f.cube, n), cube_e(&f.cube, [-n[0], -n[1], -n[2]]));
            let cloth = [0.80, 0.76, 0.54];
            // (a fold's valley sees less of the light round it than its ridge: the cloth's own occlusion, by the
            // height against the folds' depth (a 4 cm deep valley 9 cm across still sees about seven tenths of it); the
            // far face's valleys are this face's ridges)
            let depth = (0.5 + 0.5 * h0 / FLAG_FOLD_M).clamp(0.0, 1.0);
            let ao = (0.70 + 0.30 * depth) * keep + 0.85 * (1.0 - keep);
            let aob = (1.0 - 0.30 * depth) * keep + 0.85 * (1.0 - keep);
            // (the flap's shadow on the cloth just past its free edges (u = 1 and v = 1), soft over two centimetres;
            // along the fold's crease the flap's root is shaded by the cloth turned over it)
            let shade = if f.flap > 0.0 && on_flap < 1.0 {
                let past_u = ((u - 1.0) * f.flap / 0.02).clamp(0.0, 1.0);
                let past_v = ((v - 1.0) * f.flap / 0.02).clamp(0.0, 1.0);
                let near_u = (u >= 1.0 && v < 1.0 && u + v > 1.0) as u8 as f32 * (1.0 - past_u);
                let near_v = (v >= 1.0 && u < 1.0 && u + v > 1.0) as u8 as f32 * (1.0 - past_v);
                1.0 - 0.35 * near_u.max(near_v)
            } else {
                1.0
            };
            let crease = 1.0 - 0.3 * on_flap * smooth(0.25, 0.0, u + v - 1.0);
            let lit = ao * shade * crease;
            layers.push(t, [0, 1, 2].map(|k| cloth[k] * (lit * ef[k] + FLAG_THROUGH * aob * shade * eb[k]) / pi), cover);
        }
    }

    /// The corner masts along the ray (stadium frame) before `tmax`, into `layers`: each pole a tapered cylinder of
    /// galvanised steel, each headframe its lattice and the fittings' housings with their lenses, a lens at its
    /// intensity toward the eye over its area (its own face may clip; the glow round it is the mist's, never a lens
    /// effect). Every edge is the share of the footprint it covers.
    fn mast_layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        let galv = [0.38, 0.38, 0.36];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let flat2 = d[0] * d[0] + d[2] * d[2];
        for m in &self.masts {
            // the pole: the look's nearest pass by its axis
            if flat2 > 1.0e-8 {
                let (ox, oz) = (o[0] - m.base[0], o[2] - m.base[1]);
                let t = -(ox * d[0] + oz * d[2]) / flat2;
                if t > 1.0e-3 && t < tmax {
                    let y = o[1] + d[1] * t;
                    let (qx, qz) = (ox + d[0] * t, oz + d[2] * t);
                    let b = (qx * qx + qz * qz).sqrt();
                    let k = (y / m.top).clamp(0.0, 1.0);
                    let r = POLE_R[0] + (POLE_R[1] - POLE_R[0]) * k;
                    // (its footprint across the pole, horizontally: the texel's width over how flat the look is)
                    let fl = flat2.sqrt();
                    let fp = (foot * t / fl).max(1.0e-4);
                    let cover = ((r - b) / fp + 0.5).clamp(0.0, 1.0) * ((m.top + 0.3 - y) / fp + 0.5).clamp(0.0, 1.0) * ((y + 0.3) / fp).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        // its face's normal where the look meets it
                        let (sx, sz) = (-d[2] / fl, d[0] / fl);
                        let side = ((qx * sx + qz * sz) / r).clamp(-1.0, 1.0);
                        let back = (1.0 - side * side).sqrt();
                        let n = [sx * side - d[0] / fl * back, 0.0, sz * side - d[2] / fl * back];
                        let f = (k * 4.0).min(3.999);
                        let (i, a) = (f as usize, f - f.floor());
                        let (e0, e1) = (cube_e(&m.cubes[i], n), cube_e(&m.cubes[i + 1], n));
                        let e = [0, 1, 2].map(|ch| e0[ch] + (e1[ch] - e0[ch]) * a);
                        layers.push(t, [0, 1, 2].map(|ch| galv[ch] * e[ch] / pi), cover);
                    }
                }
            }
            // the headframe
            let dn = dot(d, m.n);
            if dn.abs() < 1.0e-4 {
                continue;
            }
            let t = dot([m.ctr[0] - o[0], m.ctr[1] - o[1], m.ctr[2] - o[2]], m.n) / dn;
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let q = [o[0] + d[0] * t - m.ctr[0], o[1] + d[1] * t - m.ctr[1], o[2] + d[2] * t - m.ctr[2]];
            let (x, y) = (dot(q, m.eu), dot(q, m.ev));
            let (hw, hh) = (0.5 * m.size[0], 0.5 * m.size[1]);
            let fp = (foot * t / dn.abs().max(0.25)).max(1.0e-4);
            if x.abs() > hw + FRAME_HALF + fp || y.abs() > hh + FRAME_HALF + fp {
                continue;
            }
            let (cw, ch) = (m.size[0] / m.grid[0] as f32, m.size[1] / m.grid[1] as f32);
            let (gx, gy) = ((x + hw) / cw, (y + hh) / ch);
            // the members: the nearest line of the lattice each way, within the frame
            let inside = |v: f32, h: f32| ((h + FRAME_HALF - v.abs()) / fp + 0.5).clamp(0.0, 1.0);
            let line = |g: f32, c: f32| ((FRAME_HALF - (g - g.round()).abs() * c) / fp + 0.5).clamp(0.0, 1.0);
            let beams = (line(gx, cw) * inside(y, hh)).max(line(gy, ch) * inside(x, hw));
            // the fitting in this cell
            let (ix, iy) = (gx.floor().clamp(0.0, m.grid[0] as f32 - 1.0) as usize, gy.floor().clamp(0.0, m.grid[1] as f32 - 1.0) as usize);
            let (cx, cy) = ((ix as f32 + 0.5) * cw - hw, (iy as f32 + 0.5) * ch - hh);
            let rho = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
            let (mut house, mut lens) = (0.0, 0.0);
            let mut glow = [0.0f32; 3];
            if let Some(fi) = m.cells[iy * m.grid[0] + ix] {
                house = ((HOUSING_R - rho) / fp + 0.5).clamp(0.0, 1.0);
                lens = ((LENS_R - rho) / fp + 0.5).clamp(0.0, 1.0);
                let f = &self.lights.fittings[fi];
                let v = [-d[0], -d[1], -d[2]];
                let ca = dot(f.aim, v);
                if ca > 0.0 && self.lit > 0.0 {
                    let l = f.intensity(v) * self.lights.lux * self.lit / (pi * LENS_R * LENS_R * ca.max(0.25));
                    glow = f.colour.map(|c| c * l);
                }
            }
            let cover = house + beams * (1.0 - house);
            if cover > 0.0 {
                let e = cube_e(&m.cubes[5], if dn < 0.0 { m.n } else { [-m.n[0], -m.n[1], -m.n[2]] });
                let steel = [0, 1, 2].map(|k| galv[k] * e[k] / pi);
                // (the housing's rim dark grey round its lens; the lattice between)
                let c = [0, 1, 2].map(|k| (glow[k] * lens + 0.35 * steel[k] * (house - lens) + steel[k] * beams * (1.0 - house)) / cover);
                layers.push(t, c, cover);
            }
        }
    }

    /// The roof-edge heads along the ray (stadium frame) before `tmax`, into `layers`: each a dark housing round its
    /// lens on the fascia's row, facing the pitch, the lens at its fitting's intensity toward the eye over its area (as
    /// a mast's, `mast_layers`); edges the share of the footprint they cover. A row is met on its plane, its nearest
    /// heads found by u.
    fn edge_layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for row in &self.edge_rows {
            let st = &self.stands[row.stand];
            let (ol, dl) = (st.local(o), st.local(d));
            if dl[1].abs() < 1.0e-4 {
                continue;
            }
            let t = (row.w - ol[1]) / dl[1];
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let (u, y) = (ol[0] + dl[0] * t, ol[2] + dl[2] * t);
            let fp = (foot * t / dl[1].abs().max(0.25)).max(1.0e-4);
            if (y - row.y).abs() > HOUSING_R + fp {
                continue;
            }
            // the nearest head by u
            let k = row.heads.partition_point(|h| h.0 < u);
            let near = [k.checked_sub(1), (k < row.heads.len()).then_some(k)].into_iter().flatten().min_by(|&a, &b| (row.heads[a].0 - u).abs().total_cmp(&(row.heads[b].0 - u).abs()));
            let Some(i) = near else { continue };
            let (hu, fi) = row.heads[i];
            let rho = ((u - hu).powi(2) + (y - row.y).powi(2)).sqrt();
            let house = ((HOUSING_R - rho) / fp + 0.5).clamp(0.0, 1.0);
            if house <= 0.0 {
                continue;
            }
            let lens = ((LENS_R - rho) / fp + 0.5).clamp(0.0, 1.0);
            let f = &self.lights.fittings[fi];
            let v = [-d[0], -d[1], -d[2]];
            let ca = dot(f.aim, v);
            let glow = if ca > 0.0 && self.lit > 0.0 { f.colour.map(|c| c * f.intensity(v) * self.lights.lux * self.lit / (pi * LENS_R * LENS_R * ca.max(0.25))) } else { [0.0; 3] };
            // (the housing's steel lit as the stand's light grid has it there, on its face toward the eye)
            let n = if dl[1] > 0.0 { [-st.ew[0], 0.0, -st.ew[1]] } else { [st.ew[0], 0.0, st.ew[1]] };
            let e = cube_e(&st.grid.at([hu, row.w, row.y]), n);
            let steel = e.map(|v| 0.35 * 0.38 * v / pi);
            let c = [0, 1, 2].map(|k| (glow[k] * lens + steel[k] * (house - lens)) / house);
            layers.push(t, c, house);
        }
    }

    /// Whether a roof's sheet stands between two points (stadium frame).
    fn roof_blocks(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let v = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        for st in &self.stands {
            let Some(roof) = &st.roof else { continue };
            let (ol, dl) = (st.local(a), st.local(v));
            // (the segment's box against the roof's)
            let (ylo, yhi) = (ol[2].min(ol[2] + dl[2]), ol[2].max(ol[2] + dl[2]));
            if yhi < roof.y_lo - 2.0 || ylo > roof.y_hi + 1.0 {
                continue;
            }
            if let Some((t, _)) = roof.sec.hit(ol[1], ol[2], dl[1], dl[2], 1.0e-4, 1.0) {
                let u = ol[0] + dl[0] * t;
                if u > roof.u0 - 0.5 && u < roof.u1 + 0.5 {
                    return true;
                }
            }
        }
        false
    }

    /// The nearest opaque face of stand `si` along the local ray.
    fn opaque(&self, si: usize, st: &Stand, o: [f32; 3], d: [f32; 3], span: (f32, f32), best: &mut Option<Hit>) {
        let (t_in, t_out) = span;
        // (the nearest so far, for the rake's rows to stop at)
        let near = std::cell::Cell::new(best.map_or(f32::INFINITY, |b| b.t));
        let mut take = |t: f32, kind: Kind, n: [f32; 3], row: usize, aux: f32| {
            if t > 1.0e-3 && t >= t_in - 1.0e-3 && t <= t_out + 1.0e-3 && best.is_none_or(|b| t < b.t) {
                *best = Some(Hit { t, stand: si, kind, n, row, aux });
                near.set(t);
            }
        };
        let at = |t: f32| [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
        let in_u = |u: f32| u > st.u0 && u < st.u1;
        // the front wall (its banners), seen from the pitch
        if d[1] > 0.0 {
            let t = (st.fw - 0.22 - o[1]) / d[1];
            let q = at(t);
            if in_u(q[0]) && q[2] >= 0.0 && q[2] <= st.fh {
                take(t, Kind::Banner, [0.0, -1.0, 0.0], usize::MAX, 0.0);
            }
        }
        // the rake, tier by tier
        for (ti, tier) in st.tiers.iter().enumerate() {
            let voms = || st.voms.iter().filter(move |v| v.tier == ti);
            let cut = |u: f32, r: usize| voms().any(|v| r > v.r0 && r <= v.r1 && (u - v.u).abs() < VOM_HALF_M);
            let last = ti + 1 == st.tiers.len();
            // the rows in the order the ray meets them, stopping past the nearest face found
            let n = tier.rows + 1;
            for k in 0..n {
                let r = if d[1] >= 0.0 { k } else { n - 1 - k };
                if d[1].abs() > 1.0e-4 {
                    let w_first = if d[1] > 0.0 { tier.w(r) - 0.01 } else { tier.w(r + 1) + 0.41 };
                    if (w_first - o[1]) / d[1] > near.get() {
                        break;
                    }
                }
                let (wr, yr) = (tier.w(r), tier.y(r));
                // the riser (the tier's top wall at r = rows)
                if d[1] > 0.0 {
                    let t = (wr - o[1]) / d[1];
                    let q = at(t);
                    if in_u(q[0]) && q[2] <= yr && q[2] >= yr - tier.rise && !cut(q[0], r) {
                        let gang_half = r > 0 && st.in_gang(q[0]) && q[2] < yr - 0.5 * tier.rise;
                        if !gang_half {
                            take(t, if r == tier.rows { Kind::BackWall } else { Kind::Riser }, [0.0, -1.0, 0.0], tier.row0 + r.min(tier.rows - 1), 0.0);
                        }
                    }
                    // a gangway's half step: its riser half way along the tread below
                    if r < tier.rows {
                        let t = (wr + 0.5 * tier.depth - o[1]) / d[1];
                        let q = at(t);
                        if in_u(q[0]) && st.in_gang(q[0]) && q[2] >= yr && q[2] <= yr + 0.5 * tier.rise && !cut(q[0], r) {
                            take(t, Kind::Step, [0.0, -1.0, 0.0], tier.row0 + r, 0.0);
                        }
                    }
                }
                // the tread (from above), and a gangway's half step's top
                if d[2] < 0.0 {
                    let t = (yr - o[2]) / d[2];
                    let q = at(t);
                    let end = if r == tier.rows { if last { wr + 0.4 } else { wr } } else { wr + tier.depth };
                    let vom_floor = voms().find(|v| v.r0 == r && (q[0] - v.u).abs() < VOM_HALF_M);
                    let end = vom_floor.map_or(end, |v| tier.w(v.r1 + 1));
                    if in_u(q[0]) && q[1] >= wr && q[1] <= end && !cut(q[0], r) {
                        let covered = r < tier.rows && st.in_gang(q[0]) && q[1] > wr + 0.5 * tier.depth;
                        if !covered {
                            let kind = if vom_floor.is_some() && q[1] > wr + tier.depth { Kind::VomFloor } else if r == tier.rows { Kind::Walkway } else { Kind::Tread };
                            take(t, kind, [0.0, 0.0, 1.0], tier.row0 + r.min(tier.rows - 1), 0.0);
                        }
                    }
                    if r < tier.rows {
                        let t = (yr + 0.5 * tier.rise - o[2]) / d[2];
                        let q = at(t);
                        if in_u(q[0]) && st.in_gang(q[0]) && q[1] >= wr + 0.5 * tier.depth && q[1] <= wr + tier.depth {
                            take(t, Kind::Step, [0.0, 0.0, 1.0], tier.row0 + r, 0.0);
                        }
                    }
                }
            }
            // the vomitories: the dark mouth and the side walls
            for v in voms() {
                let (y0, ym) = (tier.y(v.r0), tier.y(v.r1));
                let (wa, wb) = (tier.w(v.r0 + 1), tier.w(v.r1 + 1));
                if d[1] > 0.0 {
                    let t = (wb - o[1]) / d[1];
                    let q = at(t);
                    if (q[0] - v.u).abs() < VOM_HALF_M && q[2] >= y0 && q[2] <= ym {
                        take(t, Kind::Mouth, [0.0, -1.0, 0.0], usize::MAX, 0.0);
                    }
                }
                for side in [-1.0f32, 1.0] {
                    // (the wall on this side of the cut, seen from inside it)
                    if d[0] * side > 0.0 {
                        let t = (v.u + side * VOM_HALF_M - o[0]) / d[0];
                        let q = at(t);
                        if q[1] >= wa && q[1] <= wb && q[2] >= y0 && q[2] <= st.profile(q[1]) {
                            take(t, Kind::VomWall, [-side, 0.0, 0.0], usize::MAX, 0.0);
                        }
                    }
                }
            }
            // the concourse under a tier: its floor, its back wall, the balcony's front and underside
            if let Some((y1, w1)) = tier.gap {
                let back = tier.w0;
                if d[2] < 0.0 {
                    let t = (y1 - o[2]) / d[2];
                    let q = at(t);
                    if in_u(q[0]) && q[1] >= w1 && q[1] <= back {
                        take(t, Kind::ConcFloor, [0.0, 0.0, 1.0], usize::MAX, 0.0);
                    }
                }
                if d[1] > 0.0 {
                    let t = (back - o[1]) / d[1];
                    let q = at(t);
                    if in_u(q[0]) && q[2] >= y1 && q[2] <= tier.y0 - tier.rise {
                        take(t, Kind::ConcWall, [0.0, -1.0, 0.0], usize::MAX, if tier.boxes { 1.0 } else { 0.0 });
                    }
                    let t = (back - 0.4 - o[1]) / d[1];
                    let q = at(t);
                    if in_u(q[0]) && q[2] >= tier.y0 - 1.3 && q[2] <= tier.y0 + 0.2 {
                        take(t, Kind::Balcony, [0.0, -1.0, 0.0], usize::MAX, tier.y0 - 1.3);
                    }
                }
                if d[2] > 0.0 {
                    let t = (tier.y0 - 1.3 - o[2]) / d[2];
                    let q = at(t);
                    if in_u(q[0]) && q[1] >= back - 0.4 && q[1] <= back {
                        take(t, Kind::Balcony, [0.0, 0.0, -1.0], usize::MAX, tier.y0 - 1.3);
                    }
                    // the concourse's ceiling (the tier's underside)
                    let t = (tier.y0 - tier.rise - o[2]) / d[2];
                    let q = at(t);
                    if in_u(q[0]) && q[1] >= back && q[1] <= back + 0.4 {
                        take(t, Kind::ConcWall, [0.0, 0.0, -1.0], usize::MAX, 0.0);
                    }
                }
            }
        }
        // the stand's ends: walls under the rake's profile
        let (top_w, top_y) = st.top();
        for (uend, side) in [(st.u0, -1.0f32), (st.u1, 1.0)] {
            if d[0] * side < 0.0 {
                let t = (uend - o[0]) / d[0];
                let q = at(t);
                if q[1] >= st.fw - 0.22 && q[1] <= top_w + 0.4 && q[2] >= 0.0 && q[2] <= st.profile(q[1]).max(if q[1] < st.fw { st.fh } else { 0.0 }) {
                    take(t, Kind::EndWall, [side, 0.0, 0.0], usize::MAX, 0.0);
                }
            }
        }
        // behind the top row: the building's walkway and facade with its press box, or the back cladding up to the roof
        if let Some(b) = &st.building {
            if d[2] < 0.0 {
                let t = (b.yb - o[2]) / d[2];
                let q = at(t);
                if in_u(q[0]) && q[1] >= top_w + 0.4 && q[1] <= b.wb {
                    take(t, Kind::Walkway, [0.0, 0.0, 1.0], usize::MAX, 0.0);
                }
            }
            if d[1] > 0.0 {
                let t = (b.wb - o[1]) / d[1];
                let q = at(t);
                if q[0] > b.u0 && q[0] < b.u1 && q[2] >= b.yb && q[2] <= b.top {
                    take(t, Kind::Facade, [0.0, -1.0, 0.0], usize::MAX, 0.0);
                }
                let t = (b.wb - 0.5 - o[1]) / d[1];
                let q = at(t);
                if (q[0] - b.uc).abs() < 13.0 && q[2] >= b.press_y && q[2] <= b.press_y + b.press_h {
                    take(t, Kind::PressGlass, [0.0, -1.0, 0.0], usize::MAX, 0.0);
                }
                let t = (b.wb - 0.65 - o[1]) / d[1];
                let q = at(t);
                if (q[0] - b.uc).abs() < 13.3 && ((q[2] >= b.press_y - 0.3 && q[2] < b.press_y) || (q[2] > b.press_y + b.press_h && q[2] <= b.press_y + b.press_h + 0.3)) {
                    take(t, Kind::PressBand, [0.0, -1.0, 0.0], usize::MAX, 0.0);
                }
            }
        } else if let Some(roof) = &st.roof {
            if d[1] > 0.0 {
                let t = (top_w + 0.35 - o[1]) / d[1];
                let q = at(t);
                let y1 = roof.sec.y_at((top_w + 0.3).clamp(roof.sec.w_e, roof.w_b)) - 0.3;
                if in_u(q[0]) && q[2] >= top_y + 1.1 && q[2] <= y1 {
                    take(t, Kind::Cladding, [0.0, -1.0, 0.0], usize::MAX, 0.0);
                }
            }
        }
        // the corner towers (stair cores) past the stand's ends
        if let Some(tw) = &st.tower {
            for ua in [st.u0 - TOWER_M, st.u1] {
                if let Some((t, n)) = box_hit(o, d, [ua, tw.w0, 0.0], [ua + TOWER_M, tw.w1, tw.h]) {
                    take(t, Kind::Tower, n, usize::MAX, 0.0);
                }
            }
        }
        // the roof: the sheet's underside, the fascia and its lip, the scoreboard hung under it
        if let Some(roof) = &st.roof {
            if let Some((t, s)) = roof.sec.hit(o[1], o[2], d[1], d[2], 1.0e-3, t_out + 1.0) {
                let q = at(t);
                if q[0] > roof.u0 - 0.5 && q[0] < roof.u1 + 0.5 {
                    let (nw, ny) = roof.sec.normal_in(s);
                    // seen from inside the circle (below): the underside; from above, the top (its normal flipped)
                    let below = d[1] * nw + d[2] * ny < 0.0;
                    let n = if below { [0.0, nw, ny] } else { [0.0, -nw, -ny] };
                    take(t, Kind::Sheet, n, usize::MAX, s);
                }
            }
            let (w_e, y_e) = (roof.sec.w_e, roof.sec.y_e);
            let k = 0.25 / 2.05;
            let den = d[1] + k * d[2];
            if den.abs() > 1.0e-6 {
                let t = (w_e + k * (y_e - FASCIA_M[0]) - o[1] - k * o[2]) / den;
                let q = at(t);
                if q[0] > roof.u0 - 0.5 && q[0] < roof.u1 + 0.5 && q[2] >= y_e - FASCIA_M[0] && q[2] <= y_e + FASCIA_M[1] {
                    let l = (1.0 + k * k).sqrt();
                    let n = if den > 0.0 { [0.0, -1.0 / l, -k / l] } else { [0.0, 1.0 / l, k / l] };
                    take(t, Kind::Fascia, n, usize::MAX, y_e - FASCIA_M[0]);
                }
            }
            if d[2] > 0.0 {
                let t = (y_e - FASCIA_M[0] - o[2]) / d[2];
                let q = at(t);
                if q[0] > roof.u0 - 0.5 && q[0] < roof.u1 + 0.5 && q[1] >= w_e && q[1] <= w_e + 0.4 {
                    take(t, Kind::Lip, [0.0, 0.0, -1.0], usize::MAX, 0.0);
                }
            }
            if let Some((uc, sy)) = roof.scoreboard {
                if let Some((t, n)) = box_hit(o, d, [uc - 5.5, w_e + 2.65, sy - 2.3], [uc + 5.5, w_e + 3.35, sy + 2.3]) {
                    take(t, Kind::Scoreboard, n, usize::MAX, 0.0);
                }
            }
        }
    }

    /// The LED boards round the pitch.
    fn board_hit(&self, o: [f32; 3], d: [f32; 3], best: &mut Option<Hit>, tmax: f32, foot: f32) {
        // (a look level or up from over their tops never meets them)
        if o[1] > 0.95 && d[1] >= 0.0 {
            return;
        }
        for (i, b) in self.boards.iter().enumerate() {
            let (k, along) = if b.axis == 0 { (0, 2) } else { (2, 0) };
            if d[k].abs() < 1.0e-6 {
                continue;
            }
            let t = (b.sign * b.at - o[k]) / d[k];
            if !(t > 1.0e-3 && t < tmax) || best.is_some_and(|h| t >= h.t) {
                continue;
            }
            let (y, a) = (o[1] + d[1] * t, o[along] + d[along] * t);
            // (opaque only where the footprint lies wholly on it: its top and ends are `board_layers`' coverage)
            let hf = board_edge(foot, t);
            let (ha, hb) = (if b.free[0] { hf } else { 0.0 }, if b.free[1] { hf } else { 0.0 });
            if y >= 0.0 && y <= BOARD_TOP - hf && a >= b.a + ha && a <= b.b - hb {
                *best = Some(Hit { t, stand: usize::MAX, kind: Kind::Board, n: [0.0; 3], row: i, aux: self.board_front(b, o) });
            }
        }
    }

    /// Whether a board faces the eye at `o` (1: facing the pitch, or 0: its back to an eye behind it).
    fn board_front(&self, b: &Board, o: [f32; 3]) -> f32 {
        let k = if b.axis == 0 { 0 } else { 2 };
        if (o[k] - b.sign * b.at) * b.sign < 0.0 {
            1.0
        } else {
            0.0
        }
    }

    /// The boards' top edges and ends in front of `tmax` for a texel `foot` radians wide: the share of the footprint
    /// on the board, as a layer (an opaque hit a texel took the housing's outline in stair steps against what lies
    /// behind it).
    fn board_layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        if foot <= 0.0 || (o[1] > 0.95 && d[1] >= 0.0) {
            return;
        }
        for (i, b) in self.boards.iter().enumerate() {
            let (k, along) = if b.axis == 0 { (0, 2) } else { (2, 0) };
            if d[k].abs() < 1.0e-6 {
                continue;
            }
            let t = (b.sign * b.at - o[k]) / d[k];
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let (y, a) = (o[1] + d[1] * t, o[along] + d[along] * t);
            let hf = board_edge(foot, t);
            let (ha, hb) = (if b.free[0] { hf } else { 0.0 }, if b.free[1] { hf } else { 0.0 });
            if y < 0.0 || y > BOARD_TOP + hf || a < b.a - ha || a > b.b + hb {
                continue;
            }
            if y <= BOARD_TOP - hf && a >= b.a + ha && a <= b.b - hb {
                // (the opaque hit's)
                continue;
            }
            // (each way its share of the footprint; a joint's end is whole to the board's end, as the opaque hit is)
            let share = |x: f32, lo: f32, h: f32| if h > 0.0 { ((x - lo) / (2.0 * h) + 0.5).clamp(0.0, 1.0) } else { 1.0 };
            let cover = share(BOARD_TOP, y, hf) * share(a, b.a, ha) * share(b.b, a, hb);
            if cover <= 0.002 {
                continue;
            }
            let hit = Hit { t, stand: usize::MAX, kind: Kind::Board, n: [0.0; 3], row: i, aux: self.board_front(b, o) };
            let c = self.shade(&hit, o, d, foot);
            layers.push(t, [c.x, c.y, c.z], cover);
        }
    }

    /// The layers of stand `st` before `tmax`: rails and posts, columns, the roof's ribs and girder, the lamps.
    fn stand_layers(&self, st: &Stand, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let grid_lit = |q: [f32; 3], n: [f32; 3]| -> [f32; 3] { cube_e(&st.grid.at(q), st.dir_s(n)) };
        let pi = std::f32::consts::PI;
        // a horizontal tube along u at (w, y), and its posts every `posts` metres from y0 up to it
        let mut tube = |w: f32, y: f32, y0: f32, posts: f32, r: f32| {
            if d[1].abs() < 1.0e-5 {
                return;
            }
            let t = (w - o[1]) / d[1];
            if !(t > 1.0e-3 && t < tmax) {
                return;
            }
            let (u, yy) = (o[0] + d[0] * t, o[2] + d[2] * t);
            if !(u > st.u0 && u < st.u1) {
                return;
            }
            let fp = foot * t;
            let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
            let (cover, _) = member_cover(yy - y, r, r, d[2], d[1].abs(), flat, fp);
            let n = [0.0, -d[1].signum(), 0.0];
            let galv = [0.42, 0.42, 0.40];
            if cover > 0.0 {
                let e = grid_lit([u, w, y], n);
                layers.push(t, [galv[0] * e[0] / pi, galv[1] * e[1] / pi, galv[2] * e[2] / pi], cover);
            }
            if posts > 0.0 && yy > y0 && yy < y {
                let k = ((u - st.u0) / posts).round();
                let gap = u - (st.u0 + k * posts);
                let (cover, _) = member_cover(gap, 0.02, 0.02, d[0], d[1].abs(), flat, fp);
                if cover > 0.0 {
                    let e = grid_lit([u, w, yy], n);
                    layers.push(t, [galv[0] * e[0] / pi, galv[1] * e[1] / pi, galv[2] * e[2] / pi], cover);
                }
            }
        };
        tube(st.fw + 0.05, st.fh + 1.0, st.fh, 2.5, 0.025);
        for (ti, tier) in st.tiers.iter().enumerate() {
            let (tw, ty) = tier.top();
            tube(tw - 0.1, ty + 1.05, ty, 2.0, 0.025);
            if ti > 0 {
                tube(tier.w0 - 0.1, tier.y0 + 0.95, tier.y0 + 0.2, 2.2, 0.025);
            }
        }
        // columns: in the concourses every 9 m, the roof's props on its front girder and its back columns
        let mut column = |u: f32, w: f32, y0: f32, y1: f32, half: f32| {
            let (pu, pw) = (u - o[0], w - o[1]);
            let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if flat < 1.0e-5 {
                return;
            }
            let t = (pu * d[0] + pw * d[1]) / (flat * flat);
            if !(t > 1.0e-3 && t < tmax) {
                return;
            }
            let y = o[2] + d[2] * t;
            if !(y >= y0 && y <= y1) {
                return;
            }
            let gap = (pu * d[1] - pw * d[0]) / flat;
            let cover = stripe(gap, half, foot * t);
            if cover > 0.0 {
                let n = [-d[0] / flat, -d[1] / flat, 0.0];
                let e = grid_lit([u, w, y], n);
                let a = st.roof.as_ref().map_or([0.30, 0.29, 0.27], |r| r.steel);
                layers.push(t, [a[0] * e[0] / pi, a[1] * e[1] / pi, a[2] * e[2] / pi], cover);
            }
        };
        for tier in &st.tiers {
            if let Some((y1, w1)) = tier.gap {
                let mut cu = st.u0 + 3.0;
                while cu < st.u1 {
                    column(cu, w1 + 0.3, y1, tier.y0, 0.25);
                    cu += 9.0;
                }
            }
        }
        if let Some(roof) = &st.roof {
            for k in 0..roof.ribs {
                let tu = roof.rib0 + k as f32 * roof.bay;
                column(tu, roof.w_b - 0.25, 0.0, roof.y_b - 0.05, 0.21);
                if roof.props > 0 && k % roof.props == 0 {
                    column(tu, roof.w_g, 0.0, roof.g_top - roof.g_depth - 2.0 * roof.g_chord + 0.05, 0.17);
                }
            }
            self.roof_layers(st, roof, o, d, tmax, foot, layers);
        }
    }

    /// A roof's ribs, girder and lamps along the local ray (roof.py `roof_layers`).
    #[allow(clippy::too_many_arguments)]
    fn roof_layers(&self, st: &Stand, roof: &Roof, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        let steel_lit = |u: f32, s: f32, p: [f32; 3], n: [f32; 3]| -> [f32; 3] {
            let c = roof.nodes.at([u, s, 0.0]);
            let ns = st.dir_s(n);
            let mut e = cube_e(&c, ns);
            let l = self.lamps_e(&roof.lamps, st.to_s(p), ns);
            for ch in 0..3 {
                e[ch] += l[ch];
            }
            [roof.steel[0] * e[0] / pi, roof.steel[1] * e[1] / pi, roof.steel[2] * e[2] / pi]
        };
        let (mut tn, mut tf) = (0.0f32, tmax);
        let w_lo = roof.sec.w_e - 1.0;
        let w_hi = roof.w_b + 1.0;
        for (k, (lo, hi)) in [(roof.u0, roof.u1), (w_lo, w_hi), (roof.y_lo, roof.y_hi)].into_iter().enumerate() {
            if d[k].abs() > 1.0e-9 {
                let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
                tn = tn.max(a.min(b));
                tf = tf.min(a.max(b));
            } else if o[k] < lo || o[k] > hi {
                return;
            }
        }
        if !(tf > tn) {
            return;
        }
        let length = roof.sec.length();
        // the ribs: planes u = rib0 + k bay
        if d[0].abs() > 1.0e-4 {
            let (ua, ub) = (o[0] + d[0] * tn, o[0] + d[0] * tf);
            let ka = (((ua.min(ub) - roof.rib0) / roof.bay).ceil() as i64).max(0);
            let kb = (((ua.max(ub) - roof.rib0) / roof.bay).floor() as i64).min(roof.ribs as i64 - 1);
            let flat = (d[1] * d[1] + d[2] * d[2]).sqrt();
            let dn = d[0].abs();
            let pn = [-d[0].signum(), 0.0, 0.0];
            for k in ka..=kb {
                let uk = roof.rib0 + k as f32 * roof.bay;
                let t = (uk - o[0]) / d[0];
                if !(t > 0.0 && t < tmax) {
                    continue;
                }
                let (w, y) = (o[1] + d[1] * t, o[2] + d[2] * t);
                let (xc, yc) = roof.sec.local(w, y);
                if xc < -roof.sec.arch.half - 0.3 || xc > roof.sec.arch.half + 0.3 {
                    continue;
                }
                let (ox, oy) = (xc, yc - roof.sec.arch.centre);
                let rho = (ox * ox + oy * oy).sqrt().max(1.0e-6);
                let depth = roof.sec.arch.radius - rho;
                let s = roof.sec.s_at(xc, yc);
                let dd = roof.d0 + (roof.d1 - roof.d0) * (s / length).clamp(0.0, 1.0);
                if depth < -0.5 || depth > roof.top + dd + 0.5 + foot * t / dn {
                    continue;
                }
                let grow = roof.sec.dir(-ox / rho, -oy / rho);
                let run = roof.sec.dir(oy / rho, -ox / rho);
                let (gap, n2, half) = lattice(depth, grow, s, run, roof.top, dd, roof.chord, roof.web, roof.pitch);
                let kx = d[1] * n2.0 + d[2] * n2.1;
                let (cover, across) = member_cover(gap, half, roof.slab, kx, dn, flat, foot * t);
                if cover > 0.002 {
                    let n = if across { pn } else { let sg = if kx > 0.0 { -1.0 } else { 1.0 }; [0.0, n2.0 * sg, n2.1 * sg] };
                    layers.push(t, steel_lit(uk, s, [uk, w, y], n), cover);
                }
            }
        }
        // the girder along the front edge: the plane w = w_g, down from its top
        if roof.props > 0 && d[1].abs() > 1.0e-4 {
            let t = (roof.w_g - o[1]) / d[1];
            if t > 0.0 && t < tmax {
                let (u, y) = (o[0] + d[0] * t, o[2] + d[2] * t);
                let depth = roof.g_top - y;
                if u > roof.u0 && u < roof.u1 && depth > -0.3 && depth < roof.g_depth + 2.0 * roof.g_chord + 0.3 + foot * t {
                    let (gap, n2, half) = lattice(depth, (0.0, -1.0), u - roof.u0, (1.0, 0.0), roof.g_chord, roof.g_depth, roof.g_chord, 0.045, 2.0 * roof.g_depth);
                    let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
                    let dn = d[1].abs();
                    let kx = d[0] * n2.0 + d[2] * n2.1;
                    let (cover, across) = member_cover(gap, half, 0.10, kx, dn, flat, foot * t);
                    if cover > 0.002 {
                        let n = if across { [0.0, -d[1].signum(), 0.0] } else { let sg = if kx > 0.0 { -1.0 } else { 1.0 }; [n2.0 * sg, 0.0, n2.1 * sg] };
                        layers.push(t, steel_lit(u, 0.3, [u, roof.w_g, y], n), cover);
                    }
                }
            }
        }
        // the lattice purlins between the ribs (Krakow's roof: light trusses along the stand under the sheet, framing
        // into the ribs at their top chord, every `PURLIN_TRUSS[0]` round the arc): each in the plane through the arc's
        // radius at its place, swept along the stand, drawn as the girder is (the nearest member of its lattice, seen
        // through its thickness)
        let [p_sp, p_depth, p_chord, p_web] = PURLIN_TRUSS;
        let np = ((length - 2.0) / p_sp).floor().max(0.0) as usize;
        for k in 0..np {
            let sk = 1.0 + (k as f32 + 0.5) * (length - 2.0) / np as f32;
            let (pw, py) = roof.sec.point(sk, 0.0);
            let (iw, iy) = roof.sec.point(sk, 1.0);
            let rad = (iw - pw, iy - py);
            let nrm = (rad.1, -rad.0);
            let den = d[1] * nrm.0 + d[2] * nrm.1;
            if den.abs() < 1.0e-5 {
                continue;
            }
            let t = ((pw - o[1]) * nrm.0 + (py - o[2]) * nrm.1) / den;
            if !(t > tn.max(0.0) && t < tf.min(tmax)) {
                continue;
            }
            let (u, w, y) = (o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t);
            let depth = (w - pw) * rad.0 + (y - py) * rad.1;
            if u < roof.u0 || u > roof.u1 || depth < roof.top - 0.3 || depth > roof.top + p_depth + 0.3 + foot * t {
                continue;
            }
            let (gap, n2, half) = lattice(depth, (0.0, 1.0), u - roof.u0, (1.0, 0.0), roof.top, p_depth, p_chord, p_web, p_depth);
            let dr = d[1] * rad.0 + d[2] * rad.1;
            let kx = d[0] * n2.0 + dr * n2.1;
            let flat = (d[0] * d[0] + dr * dr).sqrt();
            let (cover, across) = member_cover(gap, half, 0.05, kx, den.abs(), flat, foot * t);
            if cover > 0.002 {
                let n = if across {
                    let sg = -den.signum();
                    [0.0, nrm.0 * sg, nrm.1 * sg]
                } else {
                    let sg = if kx > 0.0 { -1.0 } else { 1.0 };
                    [n2.0 * sg, n2.1 * sg * rad.0, n2.1 * sg * rad.1]
                };
                layers.push(t, steel_lit(u, sk, [u, w, y], n), cover);
            }
        }
        // the lamps: battens in the bays, their faces lit (seen from below), their housings dark
        for lr in &roof.lamp_rows {
            let den = d[1] * lr.n[0] + d[2] * lr.n[1];
            if den.abs() < 1.0e-6 {
                continue;
            }
            let t = ((lr.w - o[1]) * lr.n[0] + (lr.y - o[2]) * lr.n[1]) / den;
            if !(t > 0.0 && t < tmax) {
                continue;
            }
            let u = o[0] + d[0] * t;
            let (w, y) = (o[1] + d[1] * t, o[2] + d[2] * t);
            let v = (w - lr.w) * lr.n[1] - (y - lr.y) * lr.n[0];
            let k = lr.lamps.partition_point(|(tu, _)| *tu < u - 1.0);
            for &(tu, li) in &lr.lamps[k..] {
                if tu > u + 1.0 {
                    break;
                }
                let fp = foot * t;
                let slant = (-den).abs().max(0.05);
                let housing = stripe(u - tu, 0.76, fp) * stripe(v, 0.075, fp / slant);
                if housing <= 0.002 {
                    continue;
                }
                let lamp = &self.lights.lamps[li];
                let face = if den < 0.0 { stripe(u - tu, 0.725, fp) * stripe(v, 0.055, fp / slant) } else { 0.0 };
                let glow = lamp.luminance() * self.lights.lux * self.lit;
                let hn = [0.0, -lr.n[0], -lr.n[1]];
                let dark = steel_lit(tu, 0.3, [u, w, y], if den < 0.0 { [0.0, lr.n[0], lr.n[1]] } else { hn });
                let k_face = if housing > 0.0 { face / housing } else { 0.0 };
                let c = [0, 1, 2].map(|ch| dark[ch] * (1.0 - k_face) + glow * lamp.colour[ch] * k_face);
                layers.push(t, c, housing);
            }
        }
    }

    /// The exact irradiance of some lamps at `p` on a face of normal `n` (stadium frame).
    fn lamps_e(&self, idx: &[usize], p: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        let mut e = [0.0f32; 3];
        if !(self.lit > 0.0) {
            return e;
        }
        for &i in idx {
            let lamp = &self.lights.lamps[i];
            if !lamp.on {
                continue;
            }
            let v = [lamp.pos[0] - p[0], lamp.pos[1] - p[1], lamp.pos[2] - p[2]];
            let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + 0.05;
            let d = d2.sqrt();
            let l = [v[0] / d, v[1] / d, v[2] / d];
            let cn = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
            if !(cn > 0.0) {
                continue;
            }
            let ce = -(l[0] * lamp.n[0] + l[1] * lamp.n[1] + l[2] * lamp.n[2]);
            let k = if ce > 0.0 { lamp.flux * (1.0 - lamp.up) * ce } else { lamp.flux * lamp.up * -ce } / std::f32::consts::PI * cn / d2 * self.lights.lux * self.lit;
            for ch in 0..3 {
                e[ch] += k * lamp.colour[ch];
            }
        }
        e
    }

    /// The roof over the bowl along the ray (stadium frame), when it is nearer than `best`.
    fn vault_hit(&self, o: [f32; 3], d: [f32; 3], best: &mut Option<Hit>, tmax: f32) {
        let Some(v) = &self.vault else { return };
        let t_max = best.map_or(tmax, |b| b.t);
        if let Some((t, part, n, aux)) = v.hit(o, d, t_max) {
            let k = match part {
                Part::Sheet => 0,
                Part::Gable => 1,
                Part::Wall => 2,
            };
            *best = Some(Hit { t, stand: usize::MAX, kind: Kind::Vault(k), n, row: usize::MAX, aux });
        }
    }

    /// The radiance of an opaque face (scene units).
    fn shade(&self, hit: &Hit, o: [f32; 3], d: [f32; 3], foot0: f32) -> Vec3f {
        self.shade_at(hit, o, d, foot0, 0.0, 0)
    }

    /// `shade`, `bounce` mirrors deep (a window's glass mirrors only what is met first: no mirror in a mirror), the
    /// look's cone already `t_before` metres long at `o` (a mirror's bounce: the cone a flat pane hands on keeps its
    /// angle, so what it meets is filtered for the whole path from the eye).
    fn shade_at(&self, hit: &Hit, o: [f32; 3], d: [f32; 3], foot0: f32, t_before: f32, bounce: u8) -> Vec3f {
        let pi = std::f32::consts::PI;
        let p = [o[0] + d[0] * hit.t, o[1] + d[1] * hit.t, o[2] + d[2] * hit.t];
        let foot = foot0 * (t_before + hit.t);
        if hit.kind == Kind::Board {
            let b = &self.boards[hit.row];
            let a = if b.axis == 0 { p[2] } else { p[0] };
            let n = if b.axis == 0 { [-b.sign, 0.0, 0.0] } else { [0.0, 0.0, -b.sign] };
            if hit.aux < 0.5 {
                let e = cube_e(&b.cube, [-n[0], -n[1], -n[2]]);
                return vec3f(0.08 * e[0] / pi, 0.08 * e[1] / pi, 0.08 * e[2] / pi);
            }
            // (the footprint on the board stretched along it and up it as the look grazes it)
            let (k, along) = if b.axis == 0 { (0, 2) } else { (2, 0) };
            let dn = d[k].abs().max(0.05);
            let (fa, fy) = (foot * (d[k] * d[k] + d[along] * d[along]).sqrt() / dn, foot * (d[k] * d[k] + d[1] * d[1]).sqrt() / dn);
            let (alb, lit) = board_face(b, a, p[1], fa.min(20.0 * foot), fy.min(20.0 * foot));
            let e = cube_e(&b.cube, n);
            let glow = BOARD_NITS * self.lights.lux * self.lit;
            return vec3f(alb[0] * e[0] / pi + lit[0] * glow, alb[1] * e[1] / pi + lit[1] * glow, alb[2] * e[2] / pi + lit[2] * glow);
        }
        if let (Kind::Vault(k), Some(v)) = (hit.kind, &self.vault) {
            let part = match k {
                0 => Part::Sheet,
                1 => Part::Gable,
                _ => Part::Wall,
            };
            let c = v.shade(part, p, hit.n, hit.aux, foot);
            return vec3f(c[0], c[1], c[2]);
        }
        let st = &self.stands[hit.stand];
        let q = st.local(p);
        // a brick building's wall: its own face (stadium_building)
        if matches!(hit.kind, Kind::Tower | Kind::Facade) && hit.n[2].abs() < 0.5 {
            if let Some(c) = self.building_face(st, hit, p, q, d, foot, foot0, bounce) {
                return c;
            }
        }
        let ns = st.dir_s(hit.n);
        let (alb, emit) = self.surface(st, hit, p, q, foot);
        // the light: a row's seats' cubes, a roof's truss zone and its lamps exactly, else the stand's grid
        let e = match hit.kind {
            Kind::Tread | Kind::Riser | Kind::Step if hit.row < self.rows.len() && self.rows[hit.row].n > 0 => {
                let row = &self.rows[hit.row];
                let list = &self.seats[row.first..row.first + row.n];
                let k = list.partition_point(|s| s.u < q[0]).min(row.n - 1);
                let k = if k > 0 && (list[k - 1].u - q[0]).abs() < (list[k].u - q[0]).abs() { k - 1 } else { k };
                cube_e(&self.cubes[row.first + k], ns)
            }
            Kind::Sheet | Kind::Lip | Kind::Fascia if st.roof.is_some() => {
                let roof = st.roof.as_ref().unwrap_or_else(|| unreachable!());
                let s = if hit.kind == Kind::Sheet { hit.aux } else { 0.0 };
                let mut e = cube_e(&roof.nodes.at([q[0], s, 0.0]), ns);
                let l = self.lamps_e(&roof.lamps, p, ns);
                for ch in 0..3 {
                    e[ch] += l[ch];
                }
                e
            }
            _ => cube_e(&st.grid.at(q), ns),
        };
        vec3f(alb[0] * e[0] / pi + emit[0], alb[1] * e[1] / pi + emit[1], alb[2] * e[2] / pi + emit[2])
    }

    /// A wall of a brick building (a stair tower's face, the stand building's back wall) at `p` (`q` in the stand's
    /// frame) for the look `d`: its face's frame (along it to the viewer's right, up, out), where on it the point is,
    /// and the face evaluated there (stadium_building), lit by the stand's cube at the point for each face its look
    /// meets in the wall (the brick, a reveal's jamb or head, a frame) and mirroring the stadium in its glass.
    #[allow(clippy::too_many_arguments)]
    fn building_face(&self, st: &Stand, hit: &Hit, p: [f32; 3], q: [f32; 3], d: [f32; 3], foot: f32, foot0: f32, bounce: u8) -> Option<Vec3f> {
        let n_l = hit.n;
        let n_s = st.dir_s(n_l);
        let right_s = super::stadium_light::cross([-n_s[0], -n_s[1], -n_s[2]], [0.0, 1.0, 0.0]);
        let right_l = st.local(right_s);
        let j = if right_l[0].abs() > 0.5 { 0 } else { 1 };
        let (lo, hi, y0, face) = match hit.kind {
            Kind::Tower => {
                let tw = st.tower.as_ref()?;
                if !tw.brick {
                    return None;
                }
                // (which tower by the stand's middle: a point on a tower's face toward the stand lies on the stand's
                // end, u0 or u1 itself, where a test against the end flips texel by texel)
                let far_end = q[0] > 0.5 * (st.u0 + st.u1);
                let ua = if far_end { st.u1 } else { st.u0 - TOWER_M };
                let end = far_end as u32;
                let fi = if n_l[0].abs() > 0.5 { 2 + (n_l[0] > 0.0) as u32 } else { (n_l[1] > 0.0) as u32 };
                let seed = st.seed.wrapping_mul(16).wrapping_add(end * 4 + fi).wrapping_add(77);
                let kind = if n_l[1] < -0.5 { FaceKind::TowerFront } else { FaceKind::TowerSide };
                let (lo, hi) = ([ua, tw.w0], [ua + TOWER_M, tw.w1]);
                (lo, hi, 0.0, Face { kind, width: hi[j] - lo[j], height: tw.h, base: tw.albedo, seed })
            }
            _ => {
                let b = st.building.as_ref()?;
                let (lo, hi) = ([b.u0, b.wb], [b.u1, b.wb]);
                (lo, hi, b.yb, Face { kind: FaceKind::Facade, width: hi[j] - lo[j], height: b.top - b.yb, base: [0.22, 0.13, 0.058], seed: st.seed ^ 0x5eed })
            }
        };
        let s = if right_l[j] > 0.0 { q[j] - lo[j] } else { hi[j] - q[j] };
        let y = q[2] - y0;
        let dl = st.local(d);
        let df = [dl[0] * right_l[0] + dl[1] * right_l[1], dl[2], dl[0] * n_l[0] + dl[1] * n_l[1]];
        // a face-frame direction in the stand's frame, then the stadium's
        let to_s = |v: [f32; 3]| st.dir_s([right_l[0] * v[0] + n_l[0] * v[2], right_l[1] * v[0] + n_l[1] * v[2], v[1]]);
        let cube = st.grid.at(q);
        let e = |nf: [f32; 3]| cube_e(&cube, to_s(nf));
        let mirror = |rf: [f32; 3]| -> [f32; 3] {
            if bounce > 0 {
                return [0.0; 3];
            }
            let c = self.mirror(p, to_s(rf), foot0, hit.t);
            [c.x, c.y, c.z]
        };
        let night = self.lights.lux * self.lit;
        // (one footprint for both ways on the wall: widened as the look grazes it, so a wall seen edge on is its mean)
        let foot_w = foot / df[2].abs().max(0.25);
        let c = super::stadium_building::radiance(&face, s, y, df, foot_w, &Light { e: &e, mirror: &mirror, night });
        Some(vec3f(c[0], c[1], c[2]))
    }

    /// What a mirror at `p` sees along the unit `r` (the stadium's frame), the look's cone `t_eye` metres long at the
    /// pane: the stands and the boards, filtered for the whole path from the eye, in the mist's mean glow at that
    /// elevation (the mist's tables are the eye's: their halos lie where the eye sees the banks, so a pane read by
    /// direction showed a halo with no mast in it); past them the sky (or below the horizon the lit pitch). One
    /// bounce: what it meets is shaded without its own mirrors. The floodlights' lenses are left out: a pane's mirror
    /// of a headframe a hundred metres off is a grid of texel-sized points, sparkle on every window turned toward it.
    fn mirror(&self, p: [f32; 3], r: [f32; 3], foot0: f32, t_eye: f32) -> Vec3f {
        let tmax = 600.0;
        let mut best: Option<Hit> = None;
        for (si, st) in self.stands.iter().enumerate() {
            let (ol, dl) = (st.local(p), st.local(r));
            if let Some(span) = slab(ol, dl, st.lo, st.hi, tmax) {
                self.opaque(si, st, ol, dl, span, &mut best);
            }
        }
        self.board_hit(p, r, &mut best, tmax, 0.0);
        self.vault_hit(p, r, &mut best, tmax);
        let t_op = best.map_or(tmax, |h| h.t);
        let back = match best {
            Some(hit) => self.shade_at(&hit, p, r, foot0, t_eye, 1),
            None if r[1] < 0.0 => vec3f(self.lights.pitch_radiance[0], self.lights.pitch_radiance[1], self.lights.pitch_radiance[2]),
            None => self.lights.env.as_ref().map_or(Vec3f::default(), |env| env.lit.sky * (1.0 / std::f32::consts::PI)),
        };
        let c = back;
        match &self.mist {
            Some(m) => {
                let (s, t) = m.at_unplaced(r, t_op.min(300.0));
                c * t + vec3f(s[0], s[1], s[2])
            }
            None => c,
        }
    }

    /// A face's albedo and its own light (lit windows, an idle scoreboard).
    fn surface(&self, st: &Stand, hit: &Hit, p: [f32; 3], q: [f32; 3], foot: f32) -> ([f32; 3], [f32; 3]) {
        let night = self.lights.lux * self.lit;
        let none = [0.0; 3];
        let seed = st.seed;
        match hit.kind {
            Kind::Banner => {
                let b = st.banners.iter().find(|b| q[0] >= b.u0 && q[0] < b.u1).or(st.banners.last());
                let (col, bs) = b.map_or(([0.5; 3], 0), |b| (b.col, b.seed));
                // painted concrete, a section in each colour, lightly weathered: the paint a little uneven over
                // metres and the board marks' grain, faint rain streaks running down from the rail, and the foot
                // dulled by the mud and clippings splashed on it, grey-brown (it had mildew blotches over its whole
                // height, a green 0.30 mixed in up to 0.48: the white wall under the stands read as mould)
                let mm = 1.0 + 0.03 * fbm_lod(p[0], p[1], p[2], 0.5, 3, 42 + bs, foot) + 0.02 * fbm_lod(p[0], p[1], p[2], 5.0, 2, 44 + bs, foot);
                let streak = smooth(0.15, 0.6, fbm_lod(p[0] * 2.0, p[1] * 0.25, p[2] * 2.0, 1.0, 4, 43, foot)) * (0.5 + 0.5 * smooth(0.0, st.fh, q[2])) * 0.07;
                let splash = smooth(0.35, 0.0, q[2]) * (0.6 + 0.4 * smooth(-0.3, 0.3, fbm_lod(p[0], p[1], p[2], 2.5, 3, 45, foot))) * 0.16;
                let dirt = [0.25, 0.23, 0.19];
                ([0, 1, 2].map(|c| {
                    let v = col[c] * mm * (1.0 - streak);
                    v + (dirt[c] - v) * splash
                }), none)
            }
            Kind::Tread | Kind::Riser | Kind::Step | Kind::VomFloor | Kind::VomWall | Kind::EndWall | Kind::ConcFloor | Kind::BackWall | Kind::Walkway => {
                let (base, dirt) = match hit.kind {
                    Kind::Tread => ([0.31, 0.30, 0.28], 0.5),
                    Kind::Riser => ([0.27, 0.26, 0.245], 0.5),
                    // (a gangway's steps the treads' concrete, a little less worn dark: Krakow's)
                    Kind::Step => ([0.36, 0.35, 0.32], 0.35),
                    Kind::VomFloor => ([0.30, 0.29, 0.27], 0.6),
                    Kind::VomWall | Kind::EndWall => ([0.40, 0.38, 0.35], 0.5),
                    _ => ([0.36, 0.34, 0.31], 0.5),
                };
                (concrete(base, dirt, p, hit, q, foot, &self.rows, seed), none)
            }
            Kind::Mouth => ([0.012, 0.012, 0.013], none),
            Kind::ConcWall => {
                // the back wall of the concourse: dark openings every 9 m, the hospitality boxes' glass and frames
                if hit.aux > 0.5 {
                    let bu = 4.5;
                    let k = ((q[0] - st.u0) / bu).floor();
                    let x = q[0] - st.u0 - k * bu;
                    let on = h3(k as i32, 3, 0, seed) < 0.72;
                    if on && x > 0.12 && x < bu - 0.12 {
                        return ([0.03, 0.035, 0.04], [0.0; 3]);
                    }
                }
                let k = ((q[0] - st.u0 - 4.0) / 9.0).round();
                if (q[0] - st.u0 - 4.0 - k * 9.0).abs() < 0.9 && q[2] < self.tier_floor(st, q) + 2.3 {
                    return ([0.02, 0.02, 0.02], none);
                }
                (concrete([0.36, 0.33, 0.30], 0.6, p, hit, q, foot, &self.rows, seed), none)
            }
            Kind::Balcony | Kind::PressBand | Kind::Cladding | Kind::Lip => {
                let base = match hit.kind {
                    Kind::Cladding => {
                        let bi = st.gang.iter().filter(|&&g| g < q[0]).count();
                        st.panels.get(bi).copied().unwrap_or([0.30, 0.31, 0.31])
                    }
                    Kind::Lip => [0.30, 0.30, 0.29],
                    _ => [0.62, 0.62, 0.60],
                };
                (cladding(base, 0.5, p, foot), none)
            }
            Kind::PressGlass => ([0.04, 0.05, 0.06], none),
            Kind::Tower if st.tower.is_some() => {
                let tw = st.tower.as_ref().unwrap_or_else(|| unreachable!());
                if hit.n[2].abs() > 0.5 {
                    // its flat roof
                    return ([0.20, 0.20, 0.19], none);
                }
                // the face's own coordinate across it and its width; the face toward the pitch has the door
                let (s, width, front) = if hit.n[0].abs() > 0.5 {
                    (q[1] - tw.w0, tw.w1 - tw.w0, false)
                } else {
                    (if q[0] < 0.5 * (st.u0 + st.u1) { q[0] - (st.u0 - TOWER_M) } else { q[0] - st.u1 }, TOWER_M, hit.n[1] < 0.0)
                };
                // (a brick tower's walls are a brick building's: `building_face`; a concrete stair core's are here)
                let wall = concrete(tw.albedo, 0.5, p, hit, q, foot, &self.rows, seed);
                // (each tower's each face lights its own stairs)
                let end = (q[0] > 0.5 * (st.u0 + st.u1)) as u32;
                let face = if hit.n[0].abs() > 0.5 { 2 + (hit.n[0] > 0.0) as u32 } else { (hit.n[1] > 0.0) as u32 };
                let face_seed = st.seed.wrapping_mul(16).wrapping_add(end * 4 + face).wrapping_add(77);
                tower_face(wall, s, q[2], width, tw.h, front, foot, night, hit.n[0].abs() > 0.5, face_seed)
            }
            // (the stand building's back wall and a brick tower's walls are a brick building's: `building_face`)
            Kind::Facade | Kind::Tower => (concrete([0.36, 0.34, 0.31], 0.5, p, hit, q, foot, &self.rows, seed), none),
            Kind::Sheet => {
                let roof = st.roof.as_ref().unwrap_or_else(|| unreachable!());
                let s = hit.aux;
                if hit.n[2] > 0.0 {
                    // its top, seen from above
                    return ([0.45, 0.45, 0.45], none);
                }
                let (k, replaced) = corrugated(q[0], s, foot, roof.seed);
                let mut mm = k * (1.0 + 0.10 * fbm_lod(q[0] * 0.6, s * 0.08, 0.0, 1.0, 3, 61, foot));
                mm *= 1.0 - smooth(0.1, 0.7, fbm_lod(q[0] * 1.5, s * 0.12, 0.0, 1.0, 3, 62, foot)) * 0.18;
                let mut c = [0.42 * mm, 0.43 * mm, 0.42 * mm];
                if replaced {
                    c[0] *= 0.98;
                    c[2] *= 1.03;
                }
                let sp = roof.purlin;
                let off = s - (s / sp + 0.5).floor() * sp;
                let cov_p = stripe(off, 0.045, foot);
                let sh = stripe(off - 0.105, 0.06, foot);
                let c = [0, 1, 2].map(|ch| {
                    let v = c[ch] * (1.0 - 0.28 * sh);
                    v + (roof.steel[ch] - v) * cov_p
                });
                (c, none)
            }
            Kind::Fascia => (fascia(q[0], (q[2] - hit.aux) * (2.05 / (FASCIA_M[0] + FASCIA_M[1])), p, foot, seed), none),
            Kind::Scoreboard => ([0.02, 0.02, 0.025], [0.05 * BOARD_NITS * night, 0.05 * BOARD_NITS * night, 0.06 * BOARD_NITS * night]),
            Kind::Board | Kind::Vault(_) => ([0.5; 3], none),
        }
    }

    /// The floor of the concourse a point stands over (its height), or the ground.
    fn tier_floor(&self, st: &Stand, q: [f32; 3]) -> f32 {
        st.tiers.iter().filter_map(|t| t.gap).find(|(_, w1)| q[1] >= *w1 - 0.1).map_or(0.0, |(y1, _)| y1)
    }
}

/// Where a ray enters a box (local frame) and the face's normal.
fn box_hit(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<(f32, [f32; 3])> {
    let (mut tn, mut tf, mut axis, mut sign) = (f32::NEG_INFINITY, f32::INFINITY, 0usize, 0.0f32);
    for k in 0..3 {
        if d[k].abs() < 1.0e-9 {
            if o[k] < lo[k] || o[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
        let (near, s) = if a < b { (a, -1.0) } else { (b, 1.0) };
        if near > tn {
            tn = near;
            axis = k;
            sign = s;
        }
        tf = tf.min(a.max(b));
    }
    if tf < tn || tn <= 1.0e-3 {
        return None;
    }
    let mut n = [0.0; 3];
    n[axis] = sign;
    Some((tn, n))
}

/// The span of a ray inside a box (local frame), before `tmax`.
fn slab(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3], tmax: f32) -> Option<(f32, f32)> {
    let (mut tn, mut tf) = (0.0f32, tmax);
    for k in 0..3 {
        if d[k].abs() < 1.0e-9 {
            if o[k] < lo[k] || o[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
        tn = tn.max(a.min(b));
        tf = tf.min(a.max(b));
    }
    (tf >= tn).then_some((tn, tf))
}

/// The scale of a corner flag's folds, metres: the most `flag_fold` reaches either side of the cloth's plane.
const FLAG_FOLD_M: f32 = 0.05;

/// A hanging corner flag's fold height (metres, off its plane) at `a` out from the pole and `b` down from its top, by
/// the owner's fabric recipe, from one tension map. The pull points are its two ties on the pole (its top and
/// `FLAG_TIE` down) and the free lower corner, whose weight pulls the cloth down and out from both ties: each tie's
/// fan runs from it toward that corner. At each point the folds run along the fans (noise in each fan's polar frame,
/// distance along, angle across: stretched along the pull, squeezed across it, both warped by a low noise so the folds
/// wiggle and branch, shaped by a crease profile, a pinched ridge and a soft fold), weighed by the inverse square of
/// the distance to each tie; taut by a tie, slack and deepest where the cloth hangs free. The 45 cm cloth gathered
/// into about 30 cm makes folds about 9 cm apart and 2 cm deep either side (the arc's length over the gathered width,
/// 1.5, wants a depth near a quarter of the spacing), their slopes up to about 50 degrees: the noise's typical height
/// is about four tenths of `FLAG_FOLD_M`. Broad soft folds over the whole cloth are height too.
fn flag_fold(a: f32, b: f32, seed: u32) -> f32 {
    let corner = [FLAG_W[1], FLAG_L + FLAG_DROP];
    let mut h = 0.0;
    let mut wsum = 0.0;
    let warp_a = 0.05 * vnoise(a * 4.0, b * 4.0, 1.7, seed + 3);
    let warp_b = 0.05 * vnoise(a * 4.0 + 9.1, b * 4.0, 2.3, seed + 4);
    let (aw, bw) = (a + warp_a, b + warp_b);
    for (k, tie) in [0.0f32, FLAG_TIE].into_iter().enumerate() {
        // the fan's frame: along from the tie toward the free corner, the angle off that way across
        let (da, db) = (aw + 0.01, bw - tie);
        let r = (da * da + db * db).sqrt().max(0.01);
        let (ca, cb) = (corner[0], corner[1] - tie);
        let th = da.atan2(db) - ca.atan2(cb);
        // (across is the arc's length r theta: folds about 9 cm apart wherever they are, which merge toward the
        // tie as the arc closes (an angle's step drew them closer and closer there, a star); long along the pull)
        let v = 0.5 + 0.5 * vnoise(r * 2.2, r * th / 0.045, k as f32 * 7.3, seed + 5 + k as u32);
        // (mostly the soft fold: a hanging cloth's folds are round; the pinched ridge a third)
        let crease = 0.35 * (1.0 - (2.0 * v - 1.0).abs()) + 0.65 * v;
        // taut by the tie, slack below it; the fan's folds run along the pull toward the free corner and fade toward
        // right angles to it (along the top edge from the top tie the hem holds the cloth taut: no folds run there)
        let amp = (0.10 + 0.90 * smooth(0.04, 0.30, r)) * (1.0 - smooth(0.5, 1.1, th.abs()));
        let w = 1.0 / (r * r);
        h += w * amp * (2.0 * crease - 0.9);
        wsum += w;
    }
    // the broad soft folds of the whole cloth, about 20 cm, their own wiggle
    let broad = vnoise(aw * 4.5, bw * 3.0, 4.1, seed + 9);
    FLAG_FOLD_M * (0.75 * h / wsum + 0.25 * broad)
}

/// A corner flag's hems (metres of height): the fly edge's and the foot's 1.5 cm double fold, a ridge drawn into the
/// height. Along the fly the cloth's weight pulls along the hem: a straight taut ridge. Along the foot it pulls across
/// it: the hem puckers, short folds across it every few centimetres, deepest where the cloth is slack (away from the
/// pole). `w` and `len` are the fly edge's and the foot's place at this point.
fn flag_hem(a: f32, b: f32, w: f32, len: f32, seed: u32) -> f32 {
    let hem = 0.015f32;
    let ridge = |d: f32| {
        let x = (d / hem).clamp(0.0, 1.0);
        0.004 * (std::f32::consts::PI * x).sin()
    };
    let fly = ridge(w - a);
    let slack = (a / FLAG_W[1]).clamp(0.0, 1.0);
    let pucker = 1.0 + 0.8 * slack * vnoise(a * 28.0, 0.5, 3.3, seed + 11);
    let foot = ridge(len - b) * pucker;
    fly.max(foot)
}

/// A corner tower's face (a stair core): its wall `wall` at `s` across a face `width` wide and `y` up a tower `h`
/// tall, its pilasters at the corners, a concrete string course at each floor, the stair's slit windows climbing in a
/// zigzag up the middle (half a flight a slit, lit by the stair's lamps at night: `night` the stadium's lit units),
/// a steel door at the foot of the face toward the pitch (`front`), a coping on top; which stairs are lit by
/// `face_seed` (each face its own). Box-filtered over `foot`.
/// (albedo, its own light.)
#[allow(clippy::too_many_arguments)]
fn tower_face(wall: [f32; 3], s: f32, y: f32, width: f32, h: f32, front: bool, foot: f32, night: f32, side: bool, face_seed: u32) -> ([f32; 3], [f32; 3]) {
    let fp = foot.max(1.0e-4);
    let band = |x: f32, lo: f32, hi: f32| (((x - lo) / fp + 0.5).clamp(0.0, 1.0)) * (((hi - x) / fp + 0.5).clamp(0.0, 1.0));
    let mut c = wall;
    let mut emit = [0.0f32; 3];
    let mix = |c: &mut [f32; 3], to: [f32; 3], k: f32| {
        for ch in 0..3 {
            c[ch] += (to[ch] - c[ch]) * k;
        }
    };
    // the pilasters, a little proud and paler, and the coping
    let pil = band(s, -1.0, 0.35).max(band(s, width - 0.35, width + 1.0));
    mix(&mut c, wall.map(|v| v * 1.12), pil);
    let conc = [0.40, 0.39, 0.36];
    mix(&mut c, conc, band(y, h - 0.35, h + 1.0));
    // the floors' string courses every 3.2 m, a stain running down under each
    let fl = (y / 3.2).round();
    let dy = y - fl * 3.2;
    if fl >= 1.0 {
        mix(&mut c, conc, band(dy, -0.11, 0.11));
        let stain = band(dy, -0.9, -0.11) * smooth(-0.9, -0.11, dy) * 0.25;
        c = c.map(|v| v * (1.0 - stain));
    }
    // the stair's slits: half a flight every 1.6 m, each 0.55 m wide and 1.1 high, zigzagging 0.45 m either side of
    // the middle (the face across the stand's end shows its flights; the narrow one only a single column)
    let k = (y / 1.6).floor();
    let yy = y - k * 1.6;
    let zig = if side { if (k as i32).rem_euclid(2) == 0 { -0.45 } else { 0.45 } } else { 0.0 };
    let cx = 0.5 * width + zig;
    let door = if front { band(s, 0.5 * width - 0.65, 0.5 * width + 0.65) * band(y, -1.0, 2.3) } else { 0.0 };
    let slit = if k >= 1.0 && y < h - 1.2 { band(s, cx - 0.275, cx + 0.275) * band(yy, 0.3, 1.4) } else { 0.0 };
    if slit > 0.0 {
        // (most stairs lit, each slit its own level; cool fluorescent)
        let id = (k as i32) * 7 + (s > 0.5 * width) as i32;
        let lit = if h3(id, 11, 0, face_seed) < 0.8 { 0.6 + 0.6 * h3(id, 12, 0, face_seed) } else { 0.0 };
        mix(&mut c, [0.03, 0.035, 0.04], slit);
        let l = 22.0 * lit * night * slit;
        emit = [l * 0.92, l * 1.0, l * 1.05];
    }
    mix(&mut c, [0.10, 0.11, 0.12], door);
    (c, emit)
}

/// Concrete: mottled, rain streaks down its vertical faces, grime on its treads with the dark line under the seats'
/// pans (from the seat table's u) and a front edge worn lighter.
#[allow(clippy::too_many_arguments)]
fn concrete(base: [f32; 3], dirt: f32, p: [f32; 3], hit: &Hit, q: [f32; 3], foot: f32, rows: &[Row], seed: u32) -> [f32; 3] {
    let mut mm = 1.0 + 0.16 * fbm_lod(p[0], p[1], p[2], 0.35, 3, 31 + seed, foot) + 0.10 * fbm_lod(p[0], p[1], p[2], 4.0, 3, 32, foot);
    mm *= 1.0 + 0.06 * vnoise(p[0] * 40.0, p[1] * 40.0, p[2] * 40.0, 33) * smooth(0.04, 0.01, foot);
    let mut c = mul3(base, mm);
    if hit.n[2].abs() < 0.5 {
        let st = fbm_lod(p[0] * 2.0, p[1] * 0.25, p[2] * 2.0, 1.0, 4, 34, foot);
        let k = smooth(0.0, 0.5, st) * 0.45 * (0.4 + dirt);
        c = [c[0] * (1.0 - k), c[1] * (1.0 - k), c[2] * (1.0 - k * 0.9)];
        if hit.kind == Kind::Riser {
            // a riser stands behind the row below's seat backs: in their shade
            c = mul3(c, 0.62);
        }
    } else {
        let dd = smooth(-0.2, 0.5, fbm_lod(p[0], p[1], p[2], 1.5, 3, 35, foot)) * dirt * 0.5;
        c = mul3(c, 1.0 - dd);
        if hit.kind == Kind::Tread && hit.row < rows.len() {
            let row = &rows[hit.row];
            let wl = q[1] - (row.p[0] * row.ew[0] + row.p[2] * row.ew[1]);
            let mut ks = smooth(-0.34, -0.22, wl) * smooth(0.42, 0.30, wl);
            // the pans' shade comes and goes seat by seat (0.5 m), fading to its mean far off
            ks *= 0.75 + 0.25 * (q[0] * 12.566).cos() * smooth(0.05, 0.02, foot);
            let mut k = 1.0 - 0.55 * ks;
            k *= 1.0 + 0.18 * smooth(-0.30, -0.38, wl);
            c = mul3(c, k);
        }
    }
    c
}

/// Cladding panels: joints every 1.5 m (their darkening keeps its area as the footprint widens), streaks from the top.
fn cladding(base: [f32; 3], dirt: f32, p: [f32; 3], foot: f32) -> [f32; 3] {
    let s = p[0] + p[2];
    let j = ((s / 1.5) - (s / 1.5 + 0.5).floor()).abs() * 1.5;
    let ej = 0.025 + foot;
    let mut mm = if ej < 0.5 { 1.0 - 0.25 * (0.025 / ej) * smooth(ej, 0.0, j) } else { 1.0 - 0.25 * 0.025 / 1.5 };
    let st = fbm_lod(p[0] * 1.5, p[1] * 0.2, p[2] * 1.5, 1.0, 4, 40, foot);
    mm *= 1.0 - smooth(0.0, 0.6, st) * (0.06 + 0.16 * dirt);
    [base[0] * mm, base[1] * mm, base[2] * mm * 0.98]
}

/// The roof's fascia: grey cladding panels (1.2 m, joints), sections carrying a printed board with pale lettering
/// that fades to its mean as the footprint grows, dirt streaking down and gathering at its bottom edge, rust stains.
/// `v` is the height over its bottom edge.
fn fascia(u: f32, v: f32, p: [f32; 3], foot: f32, seed: u32) -> [f32; 3] {
    let sec = (u / 6.0).floor();
    let mut mm = 1.0 + 0.10 * fbm_lod(p[0] * 0.3, p[1], p[2] * 0.3, 0.5, 3, 44, foot);
    let pj = ((u / 1.2) - (u / 1.2 + 0.5).floor()).abs() * 1.2;
    let ej = 0.03 + foot;
    mm *= if ej < 0.5 { 1.0 - 0.35 * (0.03 / ej) * smooth(ej, 0.0, pj) } else { 1.0 - 0.35 * 0.025 };
    let mut c = [0.21, 0.215, 0.22];
    let hs = h3(sec as i32, seed as i32, 1, 45);
    if hs < 0.55 && v > 0.45 && v < 1.55 {
        let q = h3(sec as i32, 2, 0, 46);
        c = if q < 0.3 {
            [0.05, 0.10, 0.32]
        } else if q < 0.5 {
            [0.45, 0.04, 0.03]
        } else if q < 0.7 {
            [0.65, 0.64, 0.60]
        } else if q < 0.85 {
            [0.04, 0.04, 0.045]
        } else {
            [0.05, 0.28, 0.10]
        };
        let x = u - sec * 6.0;
        if x > 0.6 && x < 5.4 && v > 0.75 && v < 1.25 {
            let l = if !(0.5..=0.7).contains(&q) { [0.70, 0.70, 0.66] } else { [0.06, 0.08, 0.25] };
            let kl = smooth(0.30, 0.10, foot);
            let on = if h3((x * 2.2) as i32, sec as i32, 3, 47) > 0.25 { 1.0 } else { 0.0 };
            let cov = kl * on + (1.0 - kl) * 0.75;
            c = [0, 1, 2].map(|k| c[k] + (l[k] - c[k]) * cov);
        }
    }
    let st = fbm_lod(p[0] * 2.0, p[1] * 0.25, p[2] * 2.0, 1.0, 4, 48, foot);
    let k = smooth(-0.1, 0.6, st) * (0.25 + 0.45 * smooth(0.6, 0.0, v) + 0.25 * smooth(1.6, 2.05, v));
    let ru = smooth(0.55, 0.8, fbm_lod(p[0] * 1.3, p[1] * 0.5, p[2] * 1.3, 2.0, 3, 49, foot)) * 0.35;
    [c[0] * mm * (1.0 - k) + 0.10 * ru, c[1] * mm * (1.0 - k) + 0.05 * ru, c[2] * mm * (1.0 - k * 0.9) + 0.02 * ru]
}

/// An LED board's height (m): its housing's top.
const BOARD_TOP: f32 = 0.95;

/// Half a texel `foot` radians wide at `t` metres, as the band round a board's outline that is drawn by its coverage
/// (no wider than a quarter of the board's height, so a far board keeps an opaque core).
fn board_edge(foot: f32, t: f32) -> f32 {
    (0.5 * foot * t).min(0.25 * BOARD_TOP)
}

/// The share of a footprint `f` wide round `x` that lies in [a, b) + k p for any whole k: a periodic pulse box
/// filtered exactly (its integral's difference), its mean (b - a) / p once the footprint spans periods (the building
/// kit's `pulse`, buildings/facade.rs).
pub(crate) fn pulse(x: f32, a: f32, b: f32, p: f32, f: f32) -> f32 {
    let w = b - a;
    if w <= 0.0 {
        return 0.0;
    }
    if f < 1.0e-4 * p {
        return if (x - a).rem_euclid(p) < w { 1.0 } else { 0.0 };
    }
    let prim = |x: f32| {
        let k = ((x - a) / p).floor();
        k * w + (x - a - k * p).clamp(0.0, w)
    };
    ((prim(x + 0.5 * f) - prim(x - 0.5 * f)) / f).clamp(0.0, 1.0)
}

/// An LED board's face at `a` along it and `y` up it, for a footprint `foot` metres along it and `foot_y` up it: its albedo (the black housing and
/// the dark screen between the diodes, which the floods light) and what it shines, a share of the boards' white
/// (`BOARD_NITS`). The screen sits in a black housing (a padded top, a skirt at the foot); on it its sponsor's ad
/// (stadium_text.rs: an invented local firm's word in Makepad's own typefaces, its field and ink, a mark before the
/// word), the word drawn on the screen's own 16 mm diode grid as a board's controller scales a logo to it, repeated
/// along the run of boards that shows the one ad, each copy centred in its share of the run. The diodes are dots
/// filling about half of their cell, so close up the screen shows its rows of pixels and the word's stepped edges;
/// every edge is box-filtered over the footprint, the word through its coverage table, and the pixels fade to their
/// mean as the footprint passes them.
fn board_face(b: &Board, a: f32, y: f32, foot: f32, foot_y: f32) -> ([f32; 3], [f32; 3]) {
    use super::stadium_text::{words, LED_PITCH as PITCH, SPONSORS};
    const SCREEN: [f32; 2] = [0.10, 0.86];
    let (fp, fq) = (foot.max(1.0e-4), foot_y.max(1.0e-4));
    let band = |x: f32, lo: f32, hi: f32, f: f32| (((x - lo) / f + 0.5).clamp(0.0, 1.0)) * (((hi - x) / f + 0.5).clamp(0.0, 1.0));
    let housing = [0.018, 0.018, 0.02];
    let screen = band(y, SCREEN[0], SCREEN[1], fq) * band(a, b.a + 0.04, b.b - 0.04, fp);
    if screen <= 0.0 {
        return (housing, [0.0; 3]);
    }
    let sp = &SPONSORS[b.kind as usize % SPONSORS.len()];
    let word = &words().sponsors[b.kind as usize % SPONSORS.len()];
    // (along the board as the pitch sees it, left to right: boards on the far sides run the other way; measured along
    // the whole run, so its boards show one ad)
    // (the word's pixels are the diodes: its grid's origin is the run's end snapped to a cell's edge of the diodes'
    // grid, whose diodes sit on whole pitches of `a` and `y`, so a cell is one diode, never half ink and half field)
    let mirrored = (b.axis == 0 && b.sign < 0.0) || (b.axis == 1 && b.sign > 0.0);
    let edge = |x: f32, k: f32| ((x / PITCH).round() + k) * PITCH;
    let u = if mirrored { edge(b.run[1], 0.5) - a } else { a - edge(b.run[0], -0.5) };
    let run_px = ((b.run[1] - b.run[0]) / PITCH) as i32;
    let rows = ((SCREEN[1] - SCREEN[0]) / PITCH) as i32;
    let (ww, wh) = word.pixels();
    // the mark before the word: a disc or a bar as tall as the capitals, a gap of a few diodes
    let cap_px = (super::stadium_text::BOARD_CAP_M / PITCH).round() as i32;
    let mark_px = if sp.mark > 0 { cap_px + 8 } else { 0 };
    let unit = ww + mark_px;
    // copies every period (at least 6 m), as many as the run holds, centred in it
    let period = (unit + (2.0 / PITCH) as i32).max((6.0 / PITCH) as i32);
    let copies = (run_px / period).max(1);
    let start = (run_px - copies * period) / 2 + (period - unit) / 2;
    let j0 = (rows - wh) / 2;
    // the ink's share over a box of `f` metres round the screen's point (x, v): the word's coverage table (its pixels
    // are the diodes) and the mark's outline, in the copy under the point
    let ink = |x: f32, v: f32, f: f32, g: f32| -> f32 {
        let xp = x / PITCH - start as f32;
        let k = (xp / period as f32).floor();
        if k < 0.0 || k >= copies as f32 {
            return 0.0;
        }
        let cx = (xp - k * period as f32) * PITCH;
        let vy = v - j0 as f32 * PITCH;
        let (h, hv) = (0.5 * f.max(PITCH), 0.5 * g.max(PITCH));
        let mut s = word.cover_box(cx - mark_px as f32 * PITCH - h, vy - hv, cx - mark_px as f32 * PITCH + h, vy + hv);
        if sp.mark > 0 {
            let r = 0.5 * cap_px as f32 * PITCH;
            let (mx, my) = (cx - r, vy - (wh as f32 * 0.5) * PITCH + 0.06 * r);
            let d = match sp.mark {
                1 => (mx * mx + my * my).sqrt() - r,
                _ => (mx.abs() - 0.3 * r).max(my.abs() - r),
            };
            s = s.max(((h.max(hv) - d) / (2.0 * h.max(hv))).clamp(0.0, 1.0));
        }
        s
    };
    let v = y - edge(SCREEN[0], -0.5);
    // below a diode's pitch the screen shows each diode's own value (the cell under the point); past it the mean over
    // the footprint
    let kp = smooth(1.5 * PITCH, 0.5 * PITCH, fp.max(fq));
    let cell = |x: f32| ((x / PITCH).floor() + 0.5) * PITCH;
    let share = kp * ink(cell(u), cell(v), PITCH, PITCH) + (1.0 - kp) * ink(u, v, fp, fq);
    // a soft sheen down the field (the ad's graphic: lighter along its top), the ink flat
    let sheen = 1.0 + 0.12 * (v / (SCREEN[1] - SCREEN[0]) - 0.5);
    let content = [0, 1, 2].map(|c| sp.field[c] * sheen * (1.0 - share) + sp.ink[c] * share);
    // the diodes: each pixel's cluster a square 0.62 of its cell each way, the louvre's shade between the rows; their
    // share of the footprint exactly (a periodic pulse box-filtered: the building kit's `pulse`), its mean the screen's;
    // each way faded to its mean once a texel spans a third of the pitch that way (sampled under three times a pitch,
    // the box-filtered grid beats with the map's texels in broad moire bands)
    const FILL: f32 = 0.62;
    let grid = |x: f32, f: f32| 1.0 + smooth(0.33 * PITCH, 0.2 * PITCH, f) * (pulse(x, -0.5 * FILL * PITCH, 0.5 * FILL * PITCH, PITCH, f) / FILL - 1.0);
    let dots = grid(a, fp) * grid(y, fq);
    let k = screen * dots;
    let dark = [0.03, 0.03, 0.035];
    ([0, 1, 2].map(|c| housing[c] + (dark[c] - housing[c]) * screen), content.map(|c| c * k))
}

fn make_boards(seed: u32) -> Vec<Board> {
    use super::stadium_text::SPONSORS;
    // (each ad its sponsor, by its hash, never the one before it on the same side)
    let mut last = usize::MAX;
    let mut sponsor = |ad: i32| {
        let mut k = (h3(ad, 2, 0, seed) * SPONSORS.len() as f32) as usize % SPONSORS.len();
        if k == last {
            k = (k + 1 + (h3(ad, 3, 0, seed) * (SPONSORS.len() - 1) as f32) as usize) % SPONSORS.len();
        }
        last = k;
        k
    };
    let mut ad_of = (i32::MIN, 0usize);
    let mut out = Vec::new();
    let mut n = 0;
    for side in [-1.0f32, 1.0] {
        let mut z = -BOARD_RUN[0];
        while z < BOARD_RUN[0] {
            let sl = [6.0, 8.0, 10.0][(h3(n, 1, 0, seed) * 3.0) as usize % 3];
            if (z + sl / 2.0).abs() < 6.5 && side > 0.0 {
                z += sl;
                n += 1;
                continue;
            }
            let ad = n / 3;
            if ad_of.0 != ad {
                ad_of = (ad, sponsor(ad));
            }
            let k = ad_of.1;
            let col = [0, 1, 2].map(|c| SPONSORS[k].field[c] * 0.85 + SPONSORS[k].ink[c] * 0.15);
            out.push(Board { axis: 0, sign: side, at: PITCH_HALF[0] + super::pitch::RUN_OFF_M[1], a: z + 0.03, b: z + sl - 0.03, col, kind: k as u32, seed: n as u32, run: [0.0; 2], free: [true; 2], cube: [[0.0; 3]; 6] });
            z += sl;
            n += 1;
        }
    }
    for side in [-1.0f32, 1.0] {
        let mut x = -BOARD_RUN[1];
        while x < BOARD_RUN[1] - 1.0 {
            // (the last of a row ends 4 m inside the corner: a board run on past the touchline's line stood across
            // the corner, where an eye by the corner flag stood against its plane and saw it edge on as a thin dark
            // stair-stepped line under its feet)
            let sl = [6.0f32, 8.0][(h3(n, 1, 0, seed) * 2.0) as usize % 2].min(BOARD_RUN[1] - x);
            let ad = n / 3;
            if ad_of.0 != ad {
                ad_of = (ad, sponsor(ad));
            }
            let k = ad_of.1;
            let col = [0, 1, 2].map(|c| SPONSORS[k].field[c] * 0.85 + SPONSORS[k].ink[c] * 0.15);
            out.push(Board { axis: 1, sign: side, at: PITCH_HALF[1] + super::pitch::RUN_OFF_M[0], a: x + 0.03, b: x + sl - 0.03, col, kind: k as u32, seed: n as u32, run: [0.0; 2], free: [true; 2], cube: [[0.0; 3]; 6] });
            x += sl;
            n += 1;
        }
    }
    // each run's extent: the boards side by side that show one ad (a run broken by the gap at the halfway line is two)
    let mut runs: Vec<[f32; 2]> = Vec::with_capacity(out.len());
    let mut first = 0;
    for i in 0..=out.len() {
        let breaks = i == out.len() || {
            let (p, b) = (&out[i.saturating_sub(1)], &out[i]);
            i > 0 && (p.axis != b.axis || p.sign != b.sign || p.seed / 3 != b.seed / 3 || b.a - p.b > 0.1)
        };
        if breaks && i > first {
            let run = [out[first].a, out[i - 1].b];
            runs.extend(std::iter::repeat_n(run, i - first));
            first = i;
        }
    }
    for (b, run) in out.iter_mut().zip(runs) {
        b.run = run;
    }
    // (in order along each side: a board's neighbours are the ones before and after it)
    for i in 0..out.len() {
        let joins = |j: usize, end: f32| {
            let (p, b) = (&out[j], &out[i]);
            p.axis == b.axis && p.sign == b.sign && ((p.b - end).abs() < 0.1 || (p.a - end).abs() < 0.1)
        };
        let before = i > 0 && joins(i - 1, out[i].a);
        let after = i + 1 < out.len() && joins(i + 1, out[i].b);
        out[i].free = [!before, !after];
    }
    out
}

/// One stand from its spec: the rake and its rows with their seats into the tables, the vomitories, the banners,
/// the building or towers, the roof with its lamps, the light grid's frame (its cubes are made later).
#[allow(clippy::too_many_arguments)]
fn build_stand(si: usize, spec: &StandSpec, seed: u32, roofed: bool, rows: &mut Vec<Row>, seats: &mut Vec<Seat>, lamps: &mut Vec<Lamp>, edge_heads: &mut Vec<([f32; 3], usize, f32)>) -> Stand {
    let sseed = seed.wrapping_mul(100).wrapping_add(si as u32);
    let hs = |a: i32, b: i32| h3(a, b, si as i32, sseed);
    let ew = spec.axis;
    let eu = [ew[1], -ew[0]];
    let (u0, u1) = (-spec.len / 2.0, spec.len / 2.0);
    let len = u1 - u0;
    // gangways: evenly spaced but not perfectly (+-0.6 m)
    let ng = (len / spec.gang).floor() as usize;
    let gang: Vec<f32> = (0..ng)
        .map(|k| {
            let lo = u0 + (len - (ng as f32 - 1.0) * spec.gang) / 2.0;
            lo + k as f32 * spec.gang + (hs(k as i32, 1) - 0.5) * 1.2
        })
        .collect();
    let nblocks = ng + 1;
    let mut edges = vec![u0];
    edges.extend(gang.iter().copied());
    edges.push(u1);
    // the front wall's banners, segment by segment
    let mut banners = Vec::new();
    let mut su = u0;
    let mut k = 0;
    while su < u1 - 0.1 {
        let sl = (6.0 + 8.0 * hs(k, 2)).min(u1 - su);
        let kind = hs(k, 3);
        let col = match spec.scheme {
            1 | 3 => if kind < 0.65 { [0.62, 0.64, 0.62] } else if kind < 0.85 { [0.05, 0.36, 0.12] } else { [0.55, 0.53, 0.50] },
            0 => if kind < 0.5 { [0.05, 0.10, 0.06] } else if kind < 0.8 { [0.55, 0.56, 0.55] } else { [0.04, 0.18, 0.45] },
            _ => if kind < 0.5 { [0.08, 0.09, 0.10] } else if kind < 0.8 { [0.6, 0.6, 0.6] } else { [0.45, 0.06, 0.05] },
        };
        banners.push(Banner { u0: su, u1: su + sl, col, seed: (hs(k, 4) * 1000.0) as u32 });
        su += sl;
        k += 1;
    }
    let roof_edge = if roofed { spec.roof[0] } else { 1.0e9 };
    // the roof's props on its front girder (the roof's own ribs, below): no seat is fitted where a prop stands, its
    // shell and its sitter's knees and back clear of the column (0.17 m in radius)
    let props_u: Vec<f32> = if roofed && spec.props > 0 {
        let (nb, rib0) = roof_ribs(u0, len);
        (0..=nb).filter(|k| k % spec.props == 0).map(|k| rib0 + k as f32 * ROOF_BAY_M).collect()
    } else {
        Vec::new()
    };
    let w_g = spec.roof[0] + GIRDER_IN_M;
    let (mut w, mut y) = (spec.fw, 1.9f32);
    let mut tiers = Vec::new();
    let mut voms = Vec::new();
    let first_seat = seats.len();
    let row_start = rows.len();
    for (ti, &(nrows, depth, rise, gw, gh, boxes)) in spec.tiers.iter().enumerate() {
        let mut gap = None;
        if ti > 0 {
            gap = Some((y, w));
            w += gw;
            y += gh;
        }
        let tier = Tier { w0: w, y0: y, rows: nrows, depth, rise, gap, boxes, row0: rows.len() };
        // vomitories: in a long tier, in every second block, a tunnel's mouth through five rows; seeded
        let mut tv = Vec::new();
        if nrows >= 12 && nblocks >= 3 {
            for bi in 1..nblocks - 1 {
                if (bi + si) % 2 == 0 || hs(bi as i32 * 7 + ti as i32, 91) < 0.2 {
                    continue;
                }
                let vu = 0.5 * (edges[bi] + edges[bi + 1]) + (hs(bi as i32, 92) - 0.5) * 2.0;
                let r0 = (nrows as f32 * 0.30) as usize + if hs(bi as i32, 93) < 0.5 { 0 } else { 1 };
                tv.push(Vom { tier: ti, u: vu, r0, r1: r0 + 4 });
            }
        }
        for r in 0..nrows {
            let (wr, yr) = (tier.w(r), tier.y(r));
            let dy = (hs(r as i32, 94 + ti as i32) - 0.5) * 0.02;
            let row_id = rows.len();
            let first = seats.len();
            for bi in 0..nblocks {
                let a = edges[bi] + if bi > 0 { AISLE_M / 2.0 } else { 0.4 };
                let b = edges[bi + 1] - if bi + 1 < nblocks { AISLE_M / 2.0 } else { 0.4 };
                let ns = ((b - a) / 0.5).floor() as usize;
                for ks in 0..ns {
                    let uu = a + (ks as f32 + 0.5) * (b - a) / ns as f32;
                    if tv.iter().any(|v| r > v.r0 && r <= v.r1 && (uu - v.u).abs() < VOM_HALF_M + 0.1) {
                        continue;
                    }
                    let dw = w_g - (wr + 0.40);
                    if dw > -0.62 && dw < 0.50 && props_u.iter().any(|&pu| (uu - pu).abs() < 0.45) {
                        continue;
                    }
                    let col = seat_colour(spec.scheme, bi, nblocks, r, nrows, ti);
                    let (sw, sy) = (wr + 0.40, yr + dy);
                    let c = [uu * eu[0] + sw * ew[0], sy, uu * eu[1] + sw * ew[1]];
                    let zone: i8 = match spec.scheme {
                        2 if ti == 0 && (bi as f32 - (nblocks as f32 - 1.0) / 2.0).abs() <= 1.0 => 1,
                        3 if ti == 0 && bi == 0 => 2,
                        3 if ti == 0 && bi == 1 => -1,
                        0 if (bi as f32 - (nblocks as f32 - 1.0) / 2.0).abs() >= 1.5 => 3,
                        _ => 0,
                    };
                    seats.push(Seat { u: uu, c, col, tipup: spec.scheme <= 1, cond: 0, row: row_id as u32, stand: si as u8, tier: ti as u8, block: bi as u16, row_in_tier: r as u16, rows_in_tier: nrows as u16, zone });
                }
            }
            let n = seats.len() - first;
            let p = [wr * 0.0 + (wr + 0.40) * ew[0], yr + dy, (wr + 0.40) * ew[1]];
            let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for s in &seats[first..] {
                for k in 0..3 {
                    lo[k] = lo[k].min(s.c[k]);
                    hi[k] = hi[k].max(s.c[k]);
                }
            }
            let lo = [lo[0] - 0.85, lo[1] - 0.05, lo[2] - 0.85];
            let hi = [hi[0] + 0.85, hi[1] + 2.5, hi[2] + 0.85];
            rows.push(Row { p, eu, ew, w: wr + 0.40, first, n, lo, hi });
        }
        voms.extend(tv);
        let (tw, ty) = tier.top();
        w = tw;
        y = ty;
        tiers.push(tier);
    }
    // the seats' state: blocks of different ages, the sun's share in front of the roof's edge, a patch field over u
    // and the rows, seat by seat a spread; a few renewed in full colour, missing, broken, an odd colour; dust under
    // the roof, rain-washed in the open
    let phase: [f32; 4] = [0, 1, 2, 3].map(|k| hs(k, 70) * 6.28);
    for (i, s) in seats[first_seat..].iter_mut().enumerate() {
        let k = (first_seat + i) as i32;
        let bkey = (s.block as i32 + s.tier as i32 * 16) % 64;
        let age = hs(bkey, 71);
        let r1 = hs(bkey, 72);
        let mut fade = if age < 0.18 { 0.03 + 0.06 * r1 } else if age < 0.80 { 0.16 + 0.18 * r1 } else { 0.38 + 0.22 * r1 };
        let rr = s.row_in_tier as f32;
        let field = (s.u / 7.0 + phase[0]).sin() * (rr / 3.3 + phase[1]).sin() * 0.5 + (s.u / 17.0 + rr / 6.0 + phase[2]).sin() * 0.35 + (s.u / 3.1 + rr * 0.9 + phase[3]).sin() * 0.15;
        fade += 0.10 * field;
        let w_seat = s.c[0] * ew[0] + s.c[2] * ew[1];
        let under = if w_seat > roof_edge - 1.0 { 1.0 } else { 0.0 };
        fade += (1.0 - under) * (0.12 + 0.10 * (1.0 - rr / (s.rows_in_tier as f32).max(1.0)));
        fade += (hs(k, 73) - 0.5) * 0.17 + spec.aged;
        let mut fade = fade.clamp(0.0, 0.85);
        let state = hs(k, 74);
        if state < 0.035 {
            fade = 0.05 * hs(k, 75);
        } else if state < 0.047 {
            s.cond = 1;
        } else if state < 0.055 {
            s.cond = 2;
        } else if state < 0.070 {
            s.col = ODD_COLOURS[(hs(k, 76) * 6.0) as usize % 6];
        }
        let c = s.col;
        let mean = (c[0] + c[1] + c[2]) / 3.0;
        let chalk = c.map(|v| 0.40 + 0.38 * (v - mean) + 0.15 * mean);
        let past = [0, 1, 2].map(|j| c[j] * (1.0 - fade) + chalk[j] * fade);
        let dust = (0.10 + 0.18 * under + 0.10 * (field * 0.5 + 0.5) + (hs(k, 77) - 0.5) * 0.17 + 0.5 * spec.aged).clamp(0.0, 0.6);
        let v = 0.86 + 0.14 * hs(k, 78);
        s.col = past.map(|x| (x * (1.0 - dust) + dust * 0.20) * v);
    }
    let (top_w, top_y) = tiers.last().map_or((w, y), Tier::top);
    let building = spec.building.then(|| {
        let wb = top_w + 1.4;
        // the back wall up under the roof's sheet (a low stand's: one storey), with no roof a storey over the walkway;
        // the press box on the walkway before it, its glass up to 0.3 m under the wall's top (it stood 3.6 m over the
        // top row, 2.6 m high, under a roof 23.6 m high; under a low roof it is a glazed box on the walkway)
        let top = if roofed {
            let [w_e, y_e, w_b, y_b] = spec.roof;
            let span = ((w_b - w_e).powi(2) + (y_b - y_e).powi(2)).sqrt();
            Section::new(w_e, y_e, w_b, y_b, ROOF_RISE * span).y_at(wb) - 0.35
        } else {
            top_y + 3.4
        };
        let press_y = top_y + 0.3;
        Building { wb, yb: top_y, top, u0: u0 + 6.0, u1: u1 - 6.0, uc: 0.5 * (u0 + u1), press_y, press_h: (top - 0.6 - press_y).clamp(0.5, 2.6) }
    });
    // the roof: the hangar's section swept along the stand
    let roof = roofed.then(|| {
        let [w_e, y_e, w_b, y_b] = spec.roof;
        let span = ((w_b - w_e).powi(2) + (y_b - y_e).powi(2)).sqrt();
        let sec = Section::new(w_e, y_e, w_b, y_b, ROOF_RISE * span);
        let bay = ROOF_BAY_M;
        let (nb, rib0) = roof_ribs(u0, len);
        let props = spec.props;
        // (the ribs a tenth and a bit of the span deep: 1.1 m over a low stand's 9 m; they were 1.5 m for every span)
        let (d0, top) = ((0.12 * span).clamp(0.6, 1.5), 0.30f32);
        let d1 = d0;
        let pitch = sec.length() / ((sec.length() / d0).round()).max(1.0);
        let w_g = w_e + GIRDER_IN_M;
        let g_top = sec.y_at(w_g) - 0.02;
        let (g_depth, g_chord) = (1.3f32, 0.09f32);
        // the lamps: battens in the bays, 0.8 m under the sheet, aimed back at the stand as a stand's lighting is (at
        // the spectators' faces, the seats' backs and the back wall, all of which face the pitch: tilted toward the
        // pitch, as they were, their light fell on the seats' rear sides and the painted wall behind the top row took
        // a quarter of what it takes now); the row near the edge under the front girder (seen from the pitch, as in
        // Mezokovesd); a row in every bay at a quarter, half and three quarters of the depth (Krakow's seats are lit
        // about a stop and a half under the pitch by them)
        let nl = {
            let (a, b) = (-1.0f32, 0.45f32);
            let l = (a * a + b * b).sqrt();
            [b / l, a / l]
        };
        let mut lamp_rows = Vec::new();
        let mut idx = Vec::new();
        for (row_k, (fs, every)) in [(0.07f32, 1usize), (0.30, 1), (0.55, 1), (0.80, 1)].into_iter().enumerate() {
            let s = fs * sec.length();
            let (wv, mut yv) = sec.point(s, 0.8);
            if s < 4.0 {
                yv = yv.min(g_top - g_depth - 2.0 * g_chord - 0.30);
            }
            let mut list = Vec::new();
            for k in 0..nb {
                let tu = rib0 + (k as f32 + 0.5) * bay;
                if tu < u0 + 2.0 || tu > u1 - 2.0 || (k + row_k) % every != 0 {
                    continue;
                }
                let li = lamps.len();
                let hk = |j: i32| h3(k as i32, row_k as i32 * 10 + j, si as i32, seed);
                let n3 = [nl[0] * ew[0], nl[1], nl[0] * ew[1]];
                let c = [tu * eu[0] + wv * ew[0], yv, tu * eu[1] + wv * ew[1]];
                lamps.push(Lamp {
                    pos: [c[0] + n3[0] * 0.004, c[1] + n3[1] * 0.004, c[2] + n3[2] * 0.004],
                    n: n3,
                    half: [0.725, 0.055],
                    flux: 10000.0 * (0.9 + 0.2 * hk(98)),
                    // (a closed housing: a little of its light up onto the sheet)
                    up: 0.03,
                    colour: kelvin_rgb(4100.0 + 300.0 * (hk(99) - 0.5)),
                    on: hk(97) >= 0.06,
                });
                list.push((tu, li));
                idx.push(li);
            }
            lamp_rows.push(LampRow { w: wv, y: yv, n: nl, lamps: list });
        }
        // the roof-edge floodlights' heads (when that layout is chosen): a row on the fascia's top
        let sp = 1.75;
        let nh = ((len - 4.0) / sp).floor() as usize;
        for k in 0..nh {
            let lu = 0.5 * (u0 + u1) + (k as f32 - (nh as f32 - 1.0) / 2.0) * sp + (hs(k as i32, 95) - 0.5) * 0.1;
            let (hw, hy) = (w_e - 0.2, y_e + FASCIA_M[1] + 0.95);
            edge_heads.push(([lu * eu[0] + hw * ew[0], hy, lu * eu[1] + hw * ew[1]], si, lu));
        }
        let ns = ((sec.length() / 1.5).ceil() as usize + 1).max(2);
        let du = bay / 2.0;
        let nu = ((len / du).ceil() as usize + 1).max(2);
        let nodes = CubeGrid { origin: [u0, 0.0, 0.0], step: [du, sec.length() / (ns - 1) as f32, 1.0], n: [nu, ns, 1], cubes: Vec::new() };
        let y_lo = (0..=20).map(|i| sec.point(sec.length() * i as f32 / 20.0, top + d0 + 0.3).1).fold(f32::INFINITY, f32::min).min(g_top - g_depth - 0.5) - 0.5;
        let y_hi = (0..=20).map(|i| sec.point(sec.length() * i as f32 / 20.0, 0.0).1).fold(f32::NEG_INFINITY, f32::max) + 0.3;
        let scoreboard = spec.scoreboard.then(|| (0.5 * (u0 + u1), sec.y_at(w_e + 3.0) - 6.0));
        Roof {
            u0,
            u1,
            w_b,
            y_b,
            rib0,
            bay,
            ribs: nb + 1,
            top,
            d0,
            d1,
            chord: 0.09,
            // (the web's angles about 8 cm, as Krakow's)
            web: 0.04,
            slab: 0.08,
            pitch,
            props,
            w_g,
            g_top,
            g_depth,
            g_chord,
            lamp_rows,
            nodes,
            lamps: idx,
            y_lo,
            y_hi,
            steel: [0.07, 0.07, 0.075],
            purlin: 1.6,
            seed: si as u32 * 31 + 7,
            scoreboard,
            sec,
        }
    });
    let tower = spec.tower.map(|(albedo, brick)| {
        let w1 = if roofed { spec.roof[2] } else { top_w + 0.4 };
        let h = if roofed { spec.roof[1] - 1.2 } else { top_y + 1.6 };
        Tower { w0: spec.fw + 0.5, w1, h, brick, albedo }
    });
    // the stand's box (u, w, y) and its light grid's frame
    let w_max = [top_w + 0.6, building.as_ref().map_or(0.0, |b| b.wb + 0.1), roof.as_ref().map_or(0.0, |r| r.w_b + 0.5), tower.as_ref().map_or(0.0, |t| t.w1)].into_iter().fold(0.0f32, f32::max);
    let y_max = [top_y + 2.6, building.as_ref().map_or(0.0, |b| b.top), roof.as_ref().map_or(0.0, |r| r.y_hi), tower.as_ref().map_or(0.0, |t| t.h)].into_iter().fold(0.0f32, f32::max);
    // (past the ends by the corner towers)
    let ends = if tower.is_some() { TOWER_M + 0.3 } else { 0.9 };
    let lo = [u0 - ends, spec.fw - 1.0, 0.0];
    let hi = [u1 + ends, w_max + 0.5, y_max + 0.5];
    let step = [2.65f32, 2.0, 2.0];
    let n = [0, 1, 2].map(|k| ((hi[k] - lo[k]) / step[k]).ceil() as usize + 1);
    let grid = CubeGrid { origin: lo, step, n, cubes: Vec::new() };
    // the back cladding's paint by block: the block's top row's colour, a painted steel's (a little darker and duller
    // than the seats' plastic)
    let panels: Vec<[f32; 3]> = (0..nblocks)
        .map(|bi| {
            let nt = spec.tiers.len();
            let nr = spec.tiers[nt - 1].0;
            let c = seat_colour(spec.scheme, bi, nblocks, nr - 1, nr, nt - 1);
            let m = (c[0] + c[1] + c[2]) / 3.0;
            c.map(|v| (m + (v - m) * 0.85) * 0.80)
        })
        .collect();
    Stand { ew, eu, u0, u1, fw: spec.fw, fh: 1.9, tiers, gang, voms, building, tower, roof, banners, panels, lo, hi, grid, rows: row_start..rows.len(), seed: sseed }
}

/// The light reaching the ground at `p` (stadium frame) under the roof over the bowl `shape` (irradiance, per channel):
/// 64 cosine-weighted looks over the sky's hemisphere, each meeting a stand (its box: the stand under its roof, lit by
/// the vault and sending a quarter of its glazing's light back), the vault's glazing (its mean light) or a wall, or
/// leaving through an open corner to the sky (`sky`, the open sky's light on level ground less the sun's; low looks
/// see half of it: the ground and the town round the ground). Once per node of a bake's 2 m grid.
fn daylight_looks(p: [f32; 3], shape: &super::stadium_vault::VaultShape, stands: &[Stand], sky: [f32; 3]) -> [f32; 3] {
    const N: usize = 64;
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let mut e = [0.0f32; 3];
    for i in 0..N {
        let u = (i as f32 + 0.5) / N as f32;
        let r = u.sqrt();
        let a = i as f32 * golden;
        let v = [r * a.cos(), (1.0 - u).sqrt(), r * a.sin()];
        let k = if stands.iter().any(|st| slab(st.local(p), st.local(v), st.lo, st.hi, 1.0e4).is_some()) {
            shape.e.map(|x| 0.25 * x)
        } else {
            match shape.meets(p, v) {
                Some(share) => shape.e.map(|x| share * x),
                None => sky.map(|x| if v[1] < 0.2 { 0.5 * x } else { x }),
            }
        };
        for ch in 0..3 {
            e[ch] += k[ch] / N as f32;
        }
    }
    e
}

/// Four corner masts in the diagonals, 46 m, each a headframe of 6 x 8 fittings tilted 18 degrees to the pitch (a
/// few missing), aimed over the pitch; a cluster per quarter of a headframe, its four corners its representatives.
fn corner_masts(seed: u32, fittings: &mut Vec<Fitting>, reps: &mut Vec<Vec<usize>>, masts: &mut Vec<Mast>) {
    let (rows, cols) = (6usize, 8usize);
    for (k, (sx, sz)) in [(1.0f32, -1.0f32), (-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
        let base = [sx * 57.0, 0.0, sz * 64.0];
        let l = (base[0] * base[0] + base[2] * base[2]).sqrt();
        let to_c = [-base[0] / l, 0.0, -base[2] / l];
        let eu = super::stadium_light::cross([0.0, 1.0, 0.0], to_c);
        let tilt = 18f32.to_radians();
        let ev = [tilt.sin() * to_c[0], tilt.cos(), tilt.sin() * to_c[2]];
        let (fw, fh) = (cols as f32 * 1.25, rows as f32 * 1.15);
        let top = [base[0], 46.0, base[2]];
        let ctr = [top[0] + to_c[0] * 1.2, top[1] + fh / 2.0 - 0.5, top[2] + to_c[2] * 1.2];
        let mut heads = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                if h3(k as i32, (r * cols + c) as i32, 1, seed) < 0.03 {
                    continue;
                }
                let x = -fw / 2.0 + (c as f32 + 0.5) * fw / cols as f32;
                let y = -fh / 2.0 + (r as f32 + 0.5) * fh / rows as f32;
                let p = [0, 1, 2].map(|i| ctr[i] + eu[i] * x + ev[i] * y + to_c[i] * 0.45);
                heads.push((p, r, c, x));
            }
        }
        let first = fittings.len();
        // (the headframe's face: across its rows and up it, toward the pitch)
        let n = super::stadium_light::cross(eu, ev);
        let n = if n[0] * to_c[0] + n[2] * to_c[2] > 0.0 { n } else { [-n[0], -n[1], -n[2]] };
        let mut cells = vec![None; rows * cols];
        for (i, h) in heads.iter().enumerate() {
            cells[h.1 * cols + h.2] = Some(first + i);
        }
        masts.push(Mast { base: [base[0], base[2]], top: ctr[1] - fh / 2.0, ctr, eu, ev, n, size: [fw, fh], grid: [cols, rows], cells, cubes: [[[0.0; 3]; 6]; 6] });
        aim(seed, k as u32, &heads.iter().map(|h| (h.0, h.3)).collect::<Vec<_>>(), Some(AimLimit::Centre(MAST_AIM_MAX_DEG)), fittings, |i| {
            let (_, r, c, _) = heads[i];
            (k * 4 + (r >= rows / 2) as usize * 2 + (c >= cols / 2) as usize) as u16
        });
        for q in 0..4 {
            let cl = (k * 4 + q) as u16;
            let mine: Vec<usize> = (first..fittings.len()).filter(|&i| fittings[i].cluster == cl).collect();
            let corner = |pick: &dyn Fn(usize, usize) -> bool| mine.iter().copied().find(|&i| {
                let (_, r, c, _) = heads[i - first];
                pick(r, c)
            });
            let (r0, r1) = if q / 2 == 0 { (0, rows / 2 - 1) } else { (rows / 2, rows - 1) };
            let (c0, c1) = if q % 2 == 0 { (0, cols / 2 - 1) } else { (cols / 2, cols - 1) };
            let mut set: Vec<usize> = [(r0, c0), (r0, c1), (r1, c0), (r1, c1)].iter().filter_map(|&(rr, cc)| corner(&|r, c| r == rr && c == cc)).collect();
            if set.is_empty() {
                set.extend(mine.first().copied());
            }
            reps.push(set);
        }
    }
}

/// The roof-edge rows (Krakow's layout): the heads on each roof's fascia, a cluster per dozen; each roof's row of
/// heads for drawing them (`edge_rows`).
fn roof_edge(seed: u32, heads: &[([f32; 3], usize, f32)], stands: &[Stand], fittings: &mut Vec<Fitting>, reps: &mut Vec<Vec<usize>>, edge_rows: &mut Vec<EdgeRow>) {
    for (si, st) in stands.iter().enumerate() {
        let mine: Vec<([f32; 3], f32)> = heads.iter().filter(|h| h.1 == si).map(|h| (h.0, h.2)).collect();
        if mine.is_empty() {
            continue;
        }
        let first = fittings.len();
        let base_cl = reps.len();
        aim(seed, si as u32 + 20, &mine, Some(AimLimit::Head(MAST_AIM_MAX_DEG)), fittings, |i| (base_cl + i / 12) as u16);
        // (aim keeps the heads' order: head i is fitting first + i)
        let q = st.local(mine[0].0);
        let mut row: Vec<(f32, usize)> = mine.iter().enumerate().map(|(i, h)| (st.local(h.0)[0], first + i)).collect();
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        edge_rows.push(EdgeRow { stand: si, w: q[1], y: q[2], heads: row });
        let n = fittings.len() - first;
        for c in 0..n.div_ceil(12) {
            let a = first + c * 12;
            let b = (a + 11).min(first + n - 1);
            reps.push(vec![a, (a + b) / 2, b]);
        }
    }
}

/// The catwalks' heads under a roof over the bowl (`Vault::hung_heads`), drawn as a roof's edge row is (`edge_rows`),
/// a cluster per dozen. A catwalk high over the pitch reaches all of it within the aim's limit from its middle, as a
/// mast does, so its heads are aimed as a mast's are (`AimLimit::Centre`), in groups of `HUNG_GROUP` along it, each
/// dealing its own shuffle of the pitch's grid: one shuffle per catwalk left some of the grid's points unaimed (a
/// catwalk's heads fewer than its grid's points) and the pitch lit in lumps, from 36 to 359 lux-units where the four
/// masts' eight shuffles light it from 181 to 263.
fn hung(seed: u32, heads: &[([f32; 3], usize, f32)], stands: &[Stand], fittings: &mut Vec<Fitting>, reps: &mut Vec<Vec<usize>>, edge_rows: &mut Vec<EdgeRow>) {
    for (si, st) in stands.iter().enumerate() {
        let mut mine: Vec<([f32; 3], f32)> = heads.iter().filter(|h| h.1 == si).map(|h| (h.0, h.2)).collect();
        if mine.is_empty() {
            continue;
        }
        mine.sort_by(|a, b| a.1.total_cmp(&b.1));
        let first = fittings.len();
        for (gi, group) in mine.chunks(HUNG_GROUP).enumerate() {
            let (base_cl, f0) = (reps.len(), fittings.len());
            aim(seed, 40 + si as u32 * 16 + gi as u32, group, Some(AimLimit::Centre(MAST_AIM_MAX_DEG)), fittings, |i| (base_cl + i / 12) as u16);
            let n = fittings.len() - f0;
            for c in 0..n.div_ceil(12) {
                let a = f0 + c * 12;
                let b = (a + 11).min(f0 + n - 1);
                reps.push(vec![a, (a + b) / 2, b]);
            }
        }
        // (a throw of 30 to 60 m takes a wider beam than a mast's 46 m to 120 m: the same flux in `HUNG_BEAM_DEG`)
        for f in &mut fittings[first..] {
            let k = HUNG_BEAM_DEG / 13.0;
            f.i0 /= k * k;
            f.inv_s2 /= k * k;
            f.inv_v2 /= k * k;
        }
        // (aim keeps the heads' order: head i is fitting first + i)
        let q = st.local(mine[0].0);
        let row: Vec<(f32, usize)> = mine.iter().enumerate().map(|(i, h)| (st.local(h.0)[0], first + i)).collect();
        edge_rows.push(EdgeRow { stand: si, w: q[1], y: q[2], heads: row });
    }
}

/// How many of a catwalk's heads are aimed together (`hung`): a quarter of a catwalk; and their beam (a mast's 13
/// degrees, `aim`, widened for the shorter throw; its seeded spread kept).
const HUNG_GROUP: usize = 17;
const HUNG_BEAM_DEG: f32 = 22.0;

/// The most a floodlight is aimed from the vertical, degrees. Glare guides keep a floodlight's aim within 65 to 70
/// degrees of the vertical; across that band the pitch under the corner masts is most even at 67 (min / mean 0.83,
/// min / max 0.71; without a limit 0.54 and 0.45, the beams' illuminance summed over the pitch), and the far mast's
/// beams no longer reach the far corner, where its light came at the eye on the corner flag from 9 degrees off its
/// peak and its glow was a round ball in the mist. A low roof's edge row holds to the same: its heads light the near
/// part of the pitch, the stands round it the rest.
const MAST_AIM_MAX_DEG: f32 = 67.0;

/// How far from the vertical a set of heads may aim (`aim`), degrees: measured at their centre (a mast's compact
/// headframe), or at each head (a roof's edge row, a hundred metres long: from its middle a head at its end would
/// still aim 80 degrees from the vertical across the pitch).
#[derive(Clone, Copy, Debug)]
enum AimLimit {
    Centre(f32),
    Head(f32),
}

/// The floods' light on the blades of the floor's planes, where the GPU draws the sward blade by blade, over that on
/// the far model's turf. The planes' albedo is the blades' own colour: by day the sward's shade of a light from above
/// is their key term, but the floods multiplied that albedo with none, so at night the drawn turf stood 1.31 to 1.37
/// times the far model's over the same ground (4 to 13 m from the corner flag, the same night baked with and without
/// the planes; by day 0.96 to 1.06), a third of a stop over the turf round it and over the photograph's. The far
/// model's turf has its shade in its albedo (`pitch`'s TURF_SHADE, measured on the references), so the planes' blades
/// take its share; the paint and the wear laid over them take the floods whole, as on the far model
/// (`FloorFar::near_blades`). A fitted share, not the canopy's own: it does not follow the view's rise of the sward
/// (1.37 near, 1.31 farther) or its length.
pub(crate) const PLANES_FLOOD_SHADE: f32 = 0.75;

/// Fittings at `heads` (their position and their place along the frame), aimed at a shuffled grid over the pitch
/// (no point past `max_aim` degrees from the vertical at the heads' centre or at each head, when given and some point
/// is inside it), sorted along the frame against the grid so the beams barely cross; flux 95 klm, beam 13 degrees,
/// 5600 K, each with a seeded spread.
fn aim(seed: u32, group: u32, heads: &[([f32; 3], f32)], max_aim: Option<AimLimit>, fittings: &mut Vec<Fitting>, cluster: impl Fn(usize) -> u16) {
    let n = heads.len();
    if n == 0 {
        return;
    }
    let (pl, pw) = (105.0f32, 68.0f32);
    let g = ((n as f32 * 1.6).sqrt()).ceil();
    let spread = |count: usize, half: f32| -> Vec<f32> {
        let count = count.max(2);
        (0..count)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / (count - 1) as f32;
                half * (a * 0.8).sin() / (std::f32::consts::FRAC_PI_2 * 0.8).sin()
            })
            .collect()
    };
    let xs = spread((g * pw / pl * 1.3).round() as usize, pw / 2.0 - 0.5);
    let zs = spread((g / 1.3).round() as usize + 1, pl / 2.0 - 0.5);
    let mut aims: Vec<(f32, [f32; 2])> = xs.iter().flat_map(|&x| zs.iter().map(move |&z| [x, z])).enumerate().map(|(i, a)| (h3(i as i32, group as i32, 5, seed), a)).collect();
    if let Some(AimLimit::Centre(deg)) = max_aim {
        let c = [0, 1, 2].map(|k| heads.iter().map(|h| h.0[k]).sum::<f32>() / n as f32);
        let reach = c[1] * deg.to_radians().tan();
        let inside: Vec<(f32, [f32; 2])> = aims.iter().copied().filter(|(_, a)| (a[0] - c[0]).hypot(a[1] - c[2]) <= reach).collect();
        if !inside.is_empty() {
            aims = inside;
        }
    }
    aims.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| heads[a].1.total_cmp(&heads[b].1));
    let mut made: Vec<Option<Fitting>> = vec![None; n];
    let mut near: Vec<usize> = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let mut a = aims[k % aims.len()].1;
        if let Some(AimLimit::Head(deg)) = max_aim {
            // (the shuffled points within this head's own reach, the k-th of them: the row's heads still spread over
            // all they can reach)
            let p = heads[i].0;
            let reach = p[1] * deg.to_radians().tan();
            near.clear();
            near.extend((0..aims.len()).filter(|&j| (aims[j].1[0] - p[0]).hypot(aims[j].1[1] - p[2]) <= reach));
            if !near.is_empty() {
                a = aims[near[k % near.len()]].1;
            }
        }
        let jx = (h3(i as i32, group as i32, 6, seed) - 0.5) * 3.0;
        let jz = (h3(i as i32, group as i32, 7, seed) - 0.5) * 3.0;
        let p = heads[i].0;
        let v = [a[0] + jx - p[0], -p[1], a[1] + jz - p[2]];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let d = [v[0] / l, v[1] / l, v[2] / l];
        let up = [-d[1] * d[0], 1.0 - d[1] * d[1], -d[1] * d[2]];
        let ul = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt().max(1.0e-6);
        let sigma = 13f32.to_radians() * (0.85 + 0.3 * h3(i as i32, group as i32, 8, seed));
        let kelvin = 5600.0 + (h3(i as i32, group as i32, 9, seed) - 0.5) * 400.0;
        let flux = 95_000.0;
        made[i] = Some(Fitting {
            pos: p,
            aim: d,
            up: [up[0] / ul, up[1] / ul, up[2] / ul],
            i0: flux / (std::f32::consts::PI * sigma * sigma),
            inv_s2: 1.0 / (sigma * sigma),
            inv_v2: 1.0 / (0.45 * sigma).powi(2),
            colour: kelvin_rgb(kelvin),
            cluster: cluster(i),
        });
    }
    fittings.extend(made.into_iter().flatten());
}
