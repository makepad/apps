//! A procedural office interior (plan hdri-office), reached through its harness (`examples/office_look.rs`) and in
//! the app as a studio's room of an office kind (`RoomParams::office`, `app.rs`).
//!
//! Three kinds, by seed, after the owner's three scenes (their construction and fittings, never their files):
//! an open floor with a curtain wall, glazed meeting rooms and a café (Ofis), a room of cubicle workstations under a
//! tile ceiling with troffers (Oficina), bench desks under pendants with a glass meeting room and shelving
//! (office.blend). Each is a used office: things a little out of line, chairs turned, some clutter. A fourth kind,
//! chosen rather than drawn by the seed, is the open floor's room as a server room: rows of racks, its lamps dimmed
//! or off, lit by the racks' status lights.
//!
//! - `scene.rs`: the shape. The shell is exact planes; the windows are the room engine's styled windows set into the
//!   north wall; the furniture is exact primitives (rounded boxes, cylinders, capsules, bent shells, panes) gathered
//!   into things and held in a floor grid walked by DDA.
//! - `stuff.rs`: what stands in the room, from a few general pieces (a frame wall, a desk, a chair, a fitting, a
//!   shelf, a plant, a rack) placed by one layout of zones from the room's size and the seed.
//! - `server.rs`: a rack's door faces and their status lights, which keep their light at any size; each row's
//!   faces light the room as lamps of their lights' summed light.
//! - `material.rs`: what each surface is made of, band-limited by the texel's footprint.
//! - `light.rs`: the office's own light. The panels, the fittings and the windows (each as much of its glass as its
//!   reveal lets a point see) are area lights by their exact form factor, times their visibility: eight beams to
//!   points of the light (a row or grid of identical lights one bundle of them), covered smoothly by the
//!   furniture's silhouettes in closed form (a pane passes its tint);
//!   the sun is the same over its disc; the bounce comes from probes; contact from a small sky read the same way;
//!   edges get four more rays.
//!
//! The camera is anywhere in the room: the room's frame has its floor at y 0, x east (0 at the west wall), z south
//! (0 at the north wall, where the windows are), as the map's frame does (north is -z).

pub mod app;
pub mod light;
pub mod material;
pub mod outside;
pub mod scene;
pub mod server;
pub mod stuff;

use makepad_draw::*;

use crate::patterns::smooth;

pub use light::{Light, Only};
pub use outside::Outside;
pub use scene::{Floor, Scene};

/// The office's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An open floor: a curtain wall, flush LED panels, round columns, glazed meeting rooms on aluminium frames, a
    /// wood-floored café of tables and shell chairs, a cluster of desks on carpet tile (after Ofis).
    Open,
    /// A room of L workstations on a spine screen (fabric screens with a glass strip), louvre troffers in a tile
    /// ceiling, a bulkhead with slot grilles and downlights, pedestals, low cupboards, a tiled floor (after Oficina).
    Cubicles,
    /// Bench desks with screens and desk lamps under pendants on rods, ceiling beams with grilles, a meeting room
    /// behind smoked glass, a shelving wall, timber slats, plants (after office.blend).
    Bench,
    /// The open floor's room full of server racks in rows (the owner's words of 2026-11-18), its lamps dimmed or off,
    /// lit by the racks' own status lights (`Racks`) and an LED strip low along the walls.
    Server,
}

impl Kind {
    /// The office kind a seed gives (the server room is chosen, not drawn).
    pub fn of(seed: u32) -> Kind {
        [Kind::Open, Kind::Cubicles, Kind::Bench][(seed % 3) as usize]
    }

    /// Its room: x (west to east), y (floor to ceiling), z (north to south), metres.
    pub fn size(self) -> Vec3f {
        match self {
            Kind::Open => vec3f(18.0, 2.7, 13.0),
            // the open floor's room under an open ceiling: the slab 3.2 m up, the battens and the trays hung at the
            // tile ceiling's height under it
            Kind::Server => vec3f(18.0, 3.2, 13.0),
            Kind::Cubicles => vec3f(9.5, 2.63, 7.7),
            Kind::Bench => vec3f(14.0, 2.8, 10.0),
        }
    }
}

/// The ceiling's fittings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitting {
    /// Square 600 mm LED panels flush in the ceiling.
    Panels,
    /// Square louvre troffers (three tubes behind cross blades) in a tile ceiling.
    Troffers,
    /// Fluorescent battens hung under the ceiling, as the Parking garage's (presets.rs `batten_row`).
    Battens,
}

/// How the room is lit, every kind alike: the ceiling's fittings (their kind, how far apart each way, their face's
/// luminance as a 600 mm panel's, the share switched off), the colour temperature and a dimmer of all the room's
/// lamps, and an LED strip low along the walls.
#[derive(Clone, Copy, Debug)]
pub struct Lights {
    pub fitting: Fitting,
    /// Metres between fittings, along the rows and across them (a batten's row at least 1.85 m a fitting).
    pub spacing: f32,
    /// A panel's face, cd/m²; a batten's tube is as much brighter as gives a panel's light.
    pub nits: f32,
    /// The share of the fittings left off, 0..1 (which ones is the seed's).
    pub off: f32,
    /// The lamps' colour temperature (K, drawn at `white_at`). The camera holds an office's usual white, BALANCE_K,
    /// while the lamps' light dominates the room's, as a photographer's fixed white does (`white_for`), so the lamps
    /// show their colour: 3000 K lamps and what they light read warm, 5000 K cool, BALANCE_K neutral.
    pub kelvin: f32,
    /// The lamps' colour beside their temperature, as a camera balanced at BALANCE_K shows a lamp at BALANCE_K
    /// (multiplied in; white for a plain lamp): Ofis's emitters are (1, 1, 0.7), a warm yellow white, as his picture
    /// shows them.
    pub color: Vec3f,
    /// All the room's lamps (fittings, downlights, pendants, desk lamps) times this; 0 is all off.
    pub dim: f32,
    /// The LED strip's face, cd/m² (0: none; the dimmer leaves it, so it can light a room whose lamps are off), and
    /// its colour (luminance 1) as the picture shows it (a coloured light is set as it should look, not through the
    /// camera's white).
    pub strip: f32,
    pub strip_color: Vec3f,
}

/// An office's usual lamps' colour temperature (K): the kinds' lamps, the white the outside comes in at for the first
/// build (`Office::build`), where `white_at` leaves Planck's colour, and the camera's white while the lamps light the
/// room (`white_for`; a lamp-lit office's white wall reads r/g 1.03, b/g 0.85 in the real `unfinished_office_night`
/// HDRI), whatever the lamps' own colour temperature (`Lights::kelvin`). Every white light is drawn as one
/// camera sees it: a lamp at its colour temperature, and the daylight and a monitor, which are the display's own
/// white, through `camera_white` (the coloured lights, the LED strip's and the racks', are set as the picture shows
/// them) (the lamps were balanced at 5000 K while the daylight was left at the display's white, so a 4000 K lamp's
/// light came out r/g 1.21, b/g 0.73 and the white walls beige).
pub const BALANCE_K: f32 = 4000.0;

/// The colour temperature the camera's white nears where the daylight lights the room. Its white there is the
/// display's own (D65), which the generator's sky is drawn in, so the city through the glass reads as it is (neutral in
/// a photograph of an office by day) and the lamps a little warm (`white_at`: Planck's 6500 K lies a little toward
/// magenta of D65, so as its white the sky and the street came out 6 % green).
pub const DAYLIGHT_K: f32 = 6500.0;

/// What a camera balanced for the light `white` (luminance 1, `white_for`) makes of the display's white (the
/// generator's sky and sun, a monitor's screen), at luminance 1.
pub fn camera_white(white: Vec3f) -> Vec3f {
    let t = vec3f(1.0 / white.x, 1.0 / white.y, 1.0 / white.z);
    t / outside::lum(t)
}

/// A white light of colour temperature `kelvin` as the display shows it (luminance 1): Planck's colour at and under
/// BALANCE_K, the display's own white (D65, which no colour temperature reaches exactly) at DAYLIGHT_K, and between
/// them Planck's with its green-magenta offset from the display's white taken out as the mired nears DAYLIGHT_K's
/// (over it, a cool white the display's side of Planck). The lamps are drawn at this white and the camera balances
/// for one (`white_for`), so a lamp at the camera's white shows exactly its colour (`Lights::color`).
pub fn white_at(kelvin: f32) -> Vec3f {
    let kelvin = kelvin.max(crate::KELVIN_RANGE.0).min(crate::KELVIN_RANGE.1);
    let k = crate::studio::kelvin_to_rgb(kelvin);
    let f = (1.0 / BALANCE_K - 1.0 / kelvin) / (1.0 / BALANCE_K - 1.0 / DAYLIGHT_K);
    if !(f > 0.0) {
        return k;
    }
    let (d, f) = (crate::studio::kelvin_to_rgb(DAYLIGHT_K), f.min(1.0));
    let t = vec3f(k.x / d.x.powf(f), k.y / d.y.powf(f), k.z / d.z.powf(f));
    t / outside::lum(t)
}

/// The daylight's weight in the camera's white for a room whose light is `day` daylight (0..1, the rest its lamps';
/// `Light::daylight_share`). A photographer balances for the light that dominates the frame: an office's lamp white
/// until the daylight is the larger share (under 45 %), the display's white only once the daylight clearly dominates
/// (70 % on), smoothly between. So a lamp-lit room by day stays neutral and its windows read a little blue, as
/// interiors photographed under their lamps do; a room that is mostly daylight goes to the display's white.
fn day_weight(day: f32) -> f32 {
    smooth(0.45, 0.7, day)
}

/// The light the camera is balanced for (luminance 1) in a room whose light is `day` daylight: BALANCE_K's white
/// (`white_at`) while the lamps' light dominates, whatever the lamps' own colour temperature (a photographer's fixed
/// white, so the lamps show theirs), the display's own white once the daylight clearly does (`day_weight`), between
/// them the white at the colour temperature `balance_for` gives.
pub fn white_for(day: f32) -> Vec3f {
    let w = day_weight(day);
    if w >= 1.0 {
        return vec3f(1.0, 1.0, 1.0);
    }
    white_at(balance_for(day))
}

/// The camera's colour temperature for a room whose light is `day` daylight: BALANCE_K while the lamps dominate,
/// DAYLIGHT_K once the daylight clearly does (`day_weight`), between them a mix in mired, a colour temperature's even
/// steps.
pub fn balance_for(day: f32) -> f32 {
    let w = day_weight(day);
    if w <= 0.0 {
        return BALANCE_K;
    }
    1.0 / ((1.0 - w) / BALANCE_K + w / DAYLIGHT_K)
}

impl Lights {
    /// A kind's lights as its scene has them, at BALANCE_K: Ofis's panels on a loose 3 m grid in his emitters' warm
    /// (1, 1, 0.7), Oficina's troffers and panels between the beams for the bench room; all on, no strip. The server
    /// room's battens hang over its aisles, switched off, and a blue LED strip low along its walls washes the floor.
    pub fn of(kind: Kind) -> Lights {
        let (fitting, nits) = match kind {
            Kind::Cubicles => (Fitting::Troffers, 4400.0),
            Kind::Server => (Fitting::Battens, 3200.0),
            _ => (Fitting::Panels, 3200.0),
        };
        // Ofis's lamps: his emitters' (1, 1, 0.7) is the colour his picture shows of his lamp-lit room; the camera
        // holds BALANCE_K while the lamps dominate, so a lamp at BALANCE_K in his colour shows exactly it (by day, as
        // the camera's white moves toward the display's, it shows as that light would)
        let color = if kind == Kind::Open { vec3f(1.0, 1.0, 0.7) } else { vec3f(1.0, 1.0, 1.0) };
        let l = Lights { fitting, spacing: 3.0, nits, off: 0.0, kelvin: BALANCE_K, color, dim: 1.0, strip: 0.0, strip_color: vec3f(1.0, 1.0, 1.0) };
        if kind != Kind::Server {
            return l;
        }
        // the strip as the first dark room's blue pools on its floor (8 s at f/3.5 and ISO 1600): their colour, and
        // their brightest 0.014-0.025 cd/m² where the light falls on the floor, as a strip of this face 0.12 m up the
        // wall facing down gives a light grey floor along it (half that 0.1 m out, a twentieth 0.3 m out)
        let blue = vec3f(0.15, 0.19, 1.0);
        Lights { spacing: 2.4, dim: 0.0, strip: STRIP_NITS, strip_color: blue / outside::lum(blue), ..l }
    }

    /// The settings in their ranges: fittings at least a ceiling tile (0.6 m) apart, the faces, the dimmer and the
    /// strip not negative, the share off 0..1, the colour temperature in `KELVIN_RANGE`, the lamps' colour 0..1 each
    /// (`Settings::lamp` keeps its hue), the strip's colour not negative. (max and min, not clamp: a NaN setting comes out at its floor.)
    pub fn clamped(self) -> Lights {
        let c = |v: Vec3f| vec3f(v.x.max(0.0).min(1.0), v.y.max(0.0).min(1.0), v.z.max(0.0).min(1.0));
        let p = |v: Vec3f| vec3f(v.x.max(0.0), v.y.max(0.0), v.z.max(0.0));
        Lights {
            spacing: self.spacing.max(0.6),
            nits: self.nits.max(0.0),
            off: self.off.max(0.0).min(1.0),
            kelvin: self.kelvin.max(crate::KELVIN_RANGE.0).min(crate::KELVIN_RANGE.1),
            color: c(self.color),
            dim: self.dim.max(0.0),
            strip: self.strip.max(0.0),
            strip_color: p(self.strip_color),
            ..self
        }
    }
}

/// The server racks' status lights, set as the night skyline sets its windows' lights (a share lit, each light by its
/// own hash): how many a server shows by its ear (a switch shows a row of port lights), the share of servers dark, the
/// share of a lit server's lights lit, the share of those blinking and the moment shown, the lights' colours (as the
/// picture shows them, each as bright as its lights are against the others) and how much of each, and a light's face
/// (cd/m², of a light of luminance 1).
#[derive(Clone, Copy, Debug)]
pub struct Racks {
    pub per_unit: u32,
    /// The share of servers (and switches) whose lights are all dark: off, or idle.
    pub dark: f32,
    pub lit: f32,
    pub blink: f32,
    /// Seconds: a blinking light is on for the first half of its own period (0.3-1 s) from its own phase.
    pub time: f32,
    /// The lights' colours as the picture shows them (each of the luminance its lights have against a light of
    /// luminance 1) and the share of each (any scale; summed to one).
    /// A server's lights take one colour of these by the shares, now and then a light another (server.rs `SAME`), so
    /// they come in groups as in the photographs: a server all green, one all blue, a cluster of red.
    pub colors: [Vec3f; 6],
    pub mix: [f32; 6],
    pub nits: f32,
    /// The racks' powder coats (albedo, the owner's words of 2026-11-18: "Maak er maar parameter van"): the main coat
    /// and a second, the share of rows in the second, and the share of racks in a row of the other one.
    pub coat: Vec3f,
    pub coat2: Vec3f,
    pub rows2: f32,
    pub odd: f32,
}

impl Default for Racks {
    /// The dark server rooms' photographs (the run's references, measured by their exposures: 4 s at f/4.5 and ISO 800;
    /// 25 s at f/4 and ISO 400; 8 s at f/3.5 and ISO 1600): the lights' colours as each light's ring outside its core
    /// shows them, the mix as counted over the lights (yellow-green the most, then blue, green, red, amber, a few
    /// white), each as bright against the yellow-green as its ring and its clipped core are (a blue light a third of
    /// one, its rings 0.2-0.6 and its cores a third the size: the same light in luminance would light the room blue,
    /// where the photographs' room takes the yellow-green), three a server by its ear and on some fronts one by each drive bay, a quarter of the servers dark, 70 %
    /// of a lit one's lights lit and a third of them blinking; and a light's face a dim light-pipe indicator's 200 cd/m²
    /// (about 4 mcd head on): their cores clip at the photographs' exposures, the frame's median and 99th percentile
    /// and the floor's mirrored streaks there agree with it within a few times. (The cores keep a pale colour where a
    /// light this far over the clip would be white in a plain clip: the camera's own highlight colour; the ring round
    /// them carries the hue.) Black racks, as Pleiades 2's, now and then one light grey (RAL 7035).
    fn default() -> Racks {
        let n = |c: Vec3f, l: f32| c * (l / outside::lum(c));
        let colors = [
            n(vec3f(0.63, 1.0, 0.07), 1.0),
            n(vec3f(0.34, 1.0, 0.07), 0.5),
            n(vec3f(0.08, 0.1, 1.0), 0.35),
            n(vec3f(1.0, 0.45, 0.08), 0.6),
            n(vec3f(1.0, 0.15, 0.02), 0.5),
            n(vec3f(0.85, 0.98, 0.88), 1.0),
        ];
        let (coat, coat2) = (vec3f(0.022, 0.022, 0.024), vec3f(0.55, 0.56, 0.56));
        Racks { per_unit: 3, dark: 0.25, lit: 0.7, blink: 0.3, time: 0.0, colors, mix: [0.6, 0.1, 0.16, 0.05, 0.06, 0.03], nits: NIGHT_NITS, coat, coat2, rows2: 0.0, odd: 0.08 }
    }
}

/// The server room's LED strip's face (cd/m², `Lights::of`).
pub const STRIP_NITS: f32 = 0.7;

/// A status light's face (cd/m², `Racks::default`).
pub const NIGHT_NITS: f32 = 200.0;

impl Racks {
    /// The settings in their ranges: shares 0..1, coats 0..0.9, colours and the lights' face not negative, the
    /// moment finite, as many lights a server as fit side by side by its ear (3 mm each over 0.42 m).
    pub fn clamped(self) -> Racks {
        // (max and min, not clamp: a NaN setting comes out 0)
        let c = |v: Vec3f| vec3f(v.x.max(0.0).min(0.9), v.y.max(0.0).min(0.9), v.z.max(0.0).min(0.9));
        let p = |v: Vec3f| vec3f(v.x.max(0.0), v.y.max(0.0), v.z.max(0.0));
        let s = |v: f32| v.max(0.0).min(1.0);
        Racks {
            per_unit: self.per_unit.min(141),
            dark: s(self.dark),
            lit: s(self.lit),
            blink: s(self.blink),
            time: if self.time.is_finite() { self.time } else { 0.0 },
            colors: self.colors.map(p),
            mix: self.mix.map(|m| m.max(0.0)),
            nits: self.nits.max(0.0),
            coat: c(self.coat),
            coat2: c(self.coat2),
            rows2: s(self.rows2),
            odd: s(self.odd),
        }
    }

    /// The colour of the share `t` (0..1) through the mix (the first colour where the mix is all zero).
    pub fn pick(&self, t: f32) -> Vec3f {
        let sum: f32 = self.mix.iter().sum();
        let mut at = t * sum;
        for (c, &m) in self.colors.iter().zip(&self.mix) {
            if at < m {
                return *c;
            }
            at -= m;
        }
        self.colors[if sum > 0.0 { self.mix.iter().rposition(|&m| m > 0.0).unwrap_or(0) } else { 0 }]
    }

    /// A light's expected radiance per unit of its face, over the hash: its colour by the mix, its server lit, it
    /// lit, blinking.
    pub fn mean(&self) -> Vec3f {
        let sum: f32 = self.mix.iter().sum();
        let c = if sum > 0.0 { self.colors.iter().zip(&self.mix).fold(Vec3f::default(), |a, (c, &m)| a + *c * m) / sum } else { self.colors[0] };
        c * ((1.0 - self.dark) * self.lit * (1.0 - 0.5 * self.blink))
    }
}

/// A kind's finishes: its main floor (its kind, colour, a checker's second colour and square), the glazed
/// partitions' frames (their colour, a post's width; the rails follow it), the moulded chairs' shell colour (the
/// café's and the meeting rooms'), and the walls' and the ceiling's paint (albedo; a tile ceiling's tiles take its
/// colour). The open floor's are Ofis's: a light grey and white checker (his floor's two tones 0.545 and 0.248, mean
/// 0.40; its squares 0.22-0.25 m in his renders at his cameras), white frames 0.1 m wide, white shells, and his walls'
/// and ceiling's mid grey (his `Sutun` paint: the grey of a normalised noise, 0.5 about, against our white plaster's
/// 0.73-0.79: a room in white paint takes about twice the bounce on its ceiling). The desks' laminate (their tops,
/// returns and pedestals): a light warm grey, 0.61, within Haworth's HPL light greys (Platinum 0.57, Beige 0.63,
/// Phantom Pearl 0.64). The cubicles' are Oficina's colours: his `WhiteWood` desks (1, 0.918, 0.6) at 0.61, his walls'
/// (1, 1, 0.93) at 0.74 (his render's values, within EN 12464-1's office walls 0.5-0.8; his room's cream is theirs and
/// their bounce: his lamps are white), and his floor tiles' cream-green (0.93, 1, 0.61) at 0.40. The floors are at the
/// light end of EN 12464-1's office floors (0.2-0.4): the cubicles' vinyl tile 0.40 and the bench room's polished
/// concrete 0.35 (his render's tile at 0.69 and our concrete at 0.5 were over it and read as pale bands from across the
/// street). The server room's raised floor stays at 0.6, over that range on purpose: measured from Meanwhile's light
/// grey tile. Its ceiling is open (the owner's words of 2026-11-25, "Yes, dark ceiling"), as in Meanwhile and Pleiades
/// 2: the slab, its beams and the ducts in a black paint (`OPEN_CEILING`).
#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub floor: Floor,
    pub floor_rgb: Vec3f,
    pub floor_rgb2: Vec3f,
    pub cell: f32,
    pub frame_rgb: Vec3f,
    pub frame_w: f32,
    pub shell_rgb: Vec3f,
    pub wall_rgb: Vec3f,
    pub ceiling_rgb: Vec3f,
    pub desk_rgb: Vec3f,
}

/// An open ceiling's black paint (albedo): a black emulsion's light reflectance is 3-5 % (Sherwin-Williams Tricorn
/// Black LRV 3, Benjamin Moore Black LRV 5).
pub const OPEN_CEILING: Vec3f = Vec3f { x: 0.05, y: 0.05, z: 0.052 };

impl Finish {
    pub fn of(kind: Kind) -> Finish {
        let alu = vec3f(0.55, 0.56, 0.57);
        let f = |floor, floor_rgb, wall_rgb| Finish { floor, floor_rgb, floor_rgb2: floor_rgb, cell: 0.6, frame_rgb: alu, frame_w: 0.04, shell_rgb: vec3f(0.78, 0.78, 0.76), wall_rgb, ceiling_rgb: material::CEILING, desk_rgb: vec3f(0.62, 0.61, 0.58) };
        match kind {
            Kind::Open => Finish {
                floor_rgb2: vec3f(0.25, 0.25, 0.25),
                cell: 0.25,
                frame_rgb: vec3f(0.8, 0.8, 0.79),
                frame_w: 0.1,
                shell_rgb: vec3f(0.82, 0.82, 0.8),
                ceiling_rgb: vec3f(0.5, 0.5, 0.5),
                ..f(Floor::Checker, vec3f(0.55, 0.55, 0.54), vec3f(0.5, 0.5, 0.5))
            },
            Kind::Cubicles => Finish { desk_rgb: vec3f(0.67, 0.615, 0.4), ..f(Floor::Tile, vec3f(0.389, 0.418, 0.255), vec3f(0.744, 0.744, 0.693)) },
            Kind::Bench => f(Floor::Concrete, vec3f(0.35, 0.35, 0.343), vec3f(0.8, 0.8, 0.78)),
            Kind::Server => Finish { ceiling_rgb: OPEN_CEILING, ..f(Floor::Raised, vec3f(0.6, 0.6, 0.58), vec3f(0.74, 0.74, 0.72)) },
        }
    }

    /// The settings in their ranges: colours 0..0.9, a square 0.05 m or more, a post 0.02-0.3 m.
    pub fn clamped(self) -> Finish {
        let c = |v: Vec3f| vec3f(v.x.clamp(0.0, 0.9), v.y.clamp(0.0, 0.9), v.z.clamp(0.0, 0.9));
        Finish {
            floor_rgb: c(self.floor_rgb),
            floor_rgb2: c(self.floor_rgb2),
            cell: self.cell.max(0.05),
            frame_rgb: c(self.frame_rgb),
            frame_w: self.frame_w.clamp(0.02, 0.3),
            shell_rgb: c(self.shell_rgb),
            wall_rgb: c(self.wall_rgb),
            ceiling_rgb: c(self.ceiling_rgb),
            desk_rgb: c(self.desk_rgb),
            ..self
        }
    }
}

/// What an office is made from.
#[derive(Clone, Debug)]
pub struct Settings {
    pub seed: u32,
    pub kind: Kind,
    pub size: Vec3f,
    pub lights: Lights,
    /// The server room's racks' lights (the other kinds have none).
    pub racks: Racks,
    /// The floor, the partitions' frames, the chairs' shells.
    pub finish: Finish,
    /// The light the camera is balanced for (`white_for`), worked out by `Office::build` from the daylight's share of
    /// the room's light (not a setting).
    white: Vec3f,
    /// The windows' roller blinds: each window's own by the seed (None: up, or down over part of its upper half), or
    /// every one down over this share of its glass (0 up, 1 shut). A server room's are shut: it is kept from daylight.
    pub blinds: Option<f32>,
    /// Whether the blinds are blackout blinds, passing no light (the server room's: kept from the daylight and, at
    /// night, from the city's glow), or roller blinds whose fabric lets `BLIND_PASS` through and glows with it.
    pub blackout: bool,
    /// The outside's radiance unit per cd/m² (outside.rs `Outside::per_nit`): the lamps' faces are set in cd/m².
    pub per_nit: f32,
    /// A lit monitor's white, in the outside's units.
    pub monitor: Vec3f,
    /// The terms of the light drawn (`Only::ALL` for the look).
    pub only: Only,
}

impl Settings {
    /// An office of `kind`; a monitor's white 140 cd/m², the display's white as the camera sees it.
    pub fn new(kind: Kind, seed: u32, per_nit: f32) -> Settings {
        let monitor = vec3f(0.92, 0.97, 1.08) * camera_white(crate::studio::kelvin_to_rgb(BALANCE_K)) * (140.0 * per_nit);
        let blinds = (kind == Kind::Server).then_some(1.0);
        let blackout = kind == Kind::Server;
        Settings { seed, kind, size: kind.size(), lights: Lights::of(kind), racks: Racks::default(), finish: Finish::of(kind), white: crate::studio::kelvin_to_rgb(BALANCE_K), blinds, blackout, per_nit, monitor, only: Only::ALL }
    }

    /// A lamp's face of `nits` cd/m² at the lights' colour temperature as the camera sees it, in their colour, dimmed
    /// as they are (a colour of no luminance is taken as white).
    pub fn lamp(&self, nits: f32) -> Vec3f {
        let l = self.lights.clamped();
        let k = white_at(l.kelvin) / self.white;
        let t = if outside::lum(k * l.color) <= 1.0e-6 { k } else { k * l.color };
        t / outside::lum(t) * (nits * l.dim * self.per_nit)
    }
}

/// An office built and lit, ready for lookups from any thread: its shape, its light, the daylight's share of the
/// room's light and the colour temperature its camera was balanced at for it (K; 6500 its white the display's).
pub struct Office {
    pub scene: Scene,
    pub light: Light,
    pub daylight: f32,
    pub balance: f32,
}

impl Office {
    /// Builds the office under `outside` (as a camera balanced at BALANCE_K sees it, `s.per_nit` its unit); `run`
    /// spreads the work over the workers (as for `Env::bake_par`). The camera's white follows the room's light
    /// (`balance_for`): where the daylight has a share, the outside and the white lamps are drawn again for the white
    /// it gives, before the windows' grid and the probes (the coloured lights stay as the picture shows them).
    pub fn build(s: &Settings, outside: Outside, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Office {
        let scene = stuff::build(s);
        let mut light = Light::lamps(&scene, s, outside);
        // the meter reads every term, so the camera's white is the same whatever terms are drawn
        light.only = Only::ALL;
        let daylight = light.daylight_share(&scene, run);
        light.only = s.only;
        let (balance, white) = (balance_for(daylight), white_for(daylight));
        let (scene, mut light) = if white == s.white {
            (scene, light)
        } else {
            let mut outside = light.outside;
            let gain = camera_white(white) / camera_white(s.white);
            let unit = outside.balance(gain);
            let s = Settings { white, per_nit: s.per_nit * unit, monitor: s.monitor * gain * unit, ..s.clone() };
            let scene = stuff::build(&s);
            let light = Light::lamps(&scene, &s, outside);
            (scene, light)
        };
        light.fill(&scene, run);
        Office { scene, light, daylight, balance }
    }

    /// The radiance a texel sees from `o`: `d` its centre direction, `sub` four directions on a rotated grid inside
    /// it (used where the centre ray falls on an edge), `pix` its angular size (radians).
    pub fn texel(&self, o: Vec3f, d: Vec3f, sub: &[Vec3f; 4], pix: f32) -> light::Texel {
        self.light.texel(&self.scene, o, d, sub, pix)
    }
}
