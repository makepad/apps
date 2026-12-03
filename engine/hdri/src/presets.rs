//! Built-in presets: seven skies, seven cloud types, three weathers and the studio set-ups, as plain `HdriParams`.
//!
//! The first six studios hang their lights against the gradient backdrop. The next five stand
//! them in a room (`StudioParams::room`, room.rs) after the photographed studio HDRIs the owner
//! collected (a white cyc, a small studio in black drapes, a wooden daylight studio, a neon set,
//! a grey cyc with umbrellas), with the lights as their real modifiers (modifier.rs's templates).
//! The last five are rooms for cars: an automotive photo studio, a showroom under a hexagon LED
//! ceiling, a detailing studio under another, a road tunnel and a corridor of LED portals, their
//! lights largely pattern lights placed in 3D (pattern.rs, space.rs).
//!
//! Each preset starts from `HdriParams::default()` and sets only what makes its look, so fields
//! added later (all `Option`s) keep their defaults. Every value sits inside its documented range,
//! so a preset passes `clamp()` unchanged; a test pins that.
//!
//! Sky presets:
//! - "Clear noon" runs on Time mode, so the date and place controls show something real.
//! - The rest use a Manual sun, which pins the sun height the look depends on. Their clock and
//!   date are still set to a matching time, for anything that reads them.
//! - The weathers (the weather lane, 2026-11-09, after Physical Weather FX's named situations: names, not its
//!   numbers) are combinations of the weather kinds and the cloud layers, on the plain ground as every sky preset:
//!   after rain, overcast and wet, heavy rain, a misty winter morning and a snowy sunny day. Each kind's own cloud layer is added as its pick in the app
//!   adds it (`add_weather_clouds`), and a weather that rains breaks the water's mirror (`rain_on_water`).
//! - The five of 2026-11-14 show what no preset showed before: a lake at sunset, sand dunes, the skyline's city at
//!   dusk, the aurora and the Milky Way, each with its ground where it has one (as Country road brings its road).
//! - The stadium at night stands on a football pitch's grass by a corner flag under the floodlights, in its bowl
//!   (stadium.rs), the place at its best: the scene the stadium was built for and judged by.
//!
//! Studio azimuths assume the camera looks north (−Z, the engine's forward and the centre column
//! of the engine's equirect). Lights on the camera side therefore sit near azimuth 180, and rims
//! and back lights near 0.
//!
//! Levels are in the model's scene units (atmosphere.rs, "Radiance scale"): a clear noon zenith
//! is about half a unit (0.4-0.6) and a white wall in the noon sun about 5.3. A light at EV e
//! has radiance 2^e at luminance 1, so a key at EV 4 is 16. The backdrops stay well below that, so
//! the lights read as lights.
//!
//! These are not the engine's `ibl::EnvPreset`s (studio, softbox, sunset, overcast, night, neon,
//! gradient), which stay as they are; two names overlap and that is intended.

use makepad_draw::{vec3f, Vec3f};

use super::modifier::apply_template;
use super::pattern::{fit_face, hold_face, lattice_m, natural_size_m};
use super::shaped::box_x_sign;
use super::space::{follow_face, template_beam, to_3d};
use super::room::Room;
use super::{office_storey_m, RoomOffice};
use super::studio::light_frame;
use super::{add_weather_clouds, az_el_from_dir, AltocumulusParams, AuroraParams, BlackHoleParams, BuildingsParams, CirrostratusParams, CloudGenus, CloudLayerParams, CloudStackParams, CumulonimbusParams, CumulusParams, FloorParams, GasGiantParams, GlowParams, GoboParams, HdriParams, LightParams, LightPollutionParams, MilkyWayParams, ModifierKind, ModifierParams, NebulaParams, PatternParams, PatternSvg, RingParams, RockyMoonParams, RoomBays, RoomColumns, RoomHut, RoomParams, RoomPlant, RoomSides, ROOM_HUT_DOOR_M, ROOM_ROOF_DEFAULT_M, ScrimParams, SkyBodyParams, SkylineParams, SpaceCloudParams, SpaceNebulaParams, SpaceParams, StadiumParams, StarGrainParams, StarParams, StormBaseParams, StratocumulusParams, StratusParams, StrokeParams, WeatherParams, WorldParams};

pub const PRESET_NAMES: [&str; 89] = [
    "Clear noon",
    "Golden hour",
    "Sunset",
    "Overcast",
    "Blue hour",
    "Moonlit night",
    "Starry night",
    "Stratocumulus low sun",
    "Stratocumulus high sun",
    "Altocumulus",
    "Cumulus",
    "Stratus",
    "Cirrus",
    "Cirrostratus",
    "After rain",
    "Overcast and wet",
    "Heavy rain",
    "Misty winter morning",
    "Snowy sunny day",
    "After the shower",
    "Thunderstorm",
    "Three-point",
    "Top softbox",
    "Rim pair",
    "Overcast dome",
    "Ring light",
    "Product table",
    "White cyc",
    "Small dark studio",
    "Wooden daylight",
    "Neon studio",
    "Umbrella cyc",
    "Car studio",
    "Car showroom",
    "Hexagon studio",
    "Road tunnel",
    "Bridge",
    "Bridge at night",
    "LED portal",
    "Open boxes",
    "Umbrellas",
    "Open loft",
    "Factory hall",
    "Parking garage",
    "Hangar",
    "Hangar at night",
    "Rooftop at dusk",
    "Rooftop",
    "Rooftop in the clouds",
    "Rooftop car park at dusk",
    "Country road",
    "Runway",
    "Runway at night",
    "Runway approach at night",
    "Runway at dusk",
    "Bounce cards",
    "Fluorescent banks",
    "LED kit",
    "Backlit scrim",
    "Lighting kit",
    "Evening lake",
    "Desert dunes",
    "City at dusk",
    "City at night",
    "Northern lights",
    "Milky Way",
    "Ringed giant over a moon",
    "Inside a nebula",
    "Red dwarf",
    "Black hole",
    "Tropical beach",
    "Stadium at night",
    "Cathedral",
    "Yacht aft deck",
    "Yacht aft deck at blue hour",
    "Yacht aft deck at night",
    "Yacht foredeck",
    "Yacht foredeck at blue hour",
    "Yacht foredeck at night",
    "Cubicle office",
    "Server room",
    "Server room at night",
    "Desert oasis",
    "Summit with ruin",
    "Mountain ranges",
    "Round tunnel",
    "Arch bridge",
    "Arch bridge at night",
    "Above the clouds",
];

/// A built-in preset by name, or None for an unknown name. Case, surrounding space, and '-'
/// versus '_' versus ' ' do not matter, so "three_point" and "THREE POINT" both find "Three-point".
pub fn preset(name: &str) -> Option<HdriParams> {
    let wanted = normalise(name);
    let canonical = PRESET_NAMES.iter().copied().find(|known| normalise(known) == wanted)?;
    Some(match canonical {
        "Clear noon" => clear_noon(),
        "Golden hour" => golden_hour(),
        "Sunset" => sunset(),
        "Overcast" => overcast(),
        "Blue hour" => blue_hour(),
        "Moonlit night" => moonlit_night(),
        "Starry night" => starry_night(),
        "Stratocumulus low sun" => stratocumulus_low_sun(),
        "Stratocumulus high sun" => stratocumulus_high_sun(),
        "Altocumulus" => altocumulus(),
        "Cumulus" => cumulus(),
        "Stratus" => stratus(),
        "Cirrus" => cirrus(),
        "Cirrostratus" => cirrostratus(),
        "After rain" => after_rain(),
        "Overcast and wet" => overcast_and_wet(),
        "Heavy rain" => heavy_rain(),
        "Misty winter morning" => misty_winter_morning(),
        "Snowy sunny day" => snowy_sunny_day(),
        "After the shower" => after_the_shower(),
        "Thunderstorm" => thunderstorm(),
        "Three-point" => three_point(),
        "Top softbox" => top_softbox(),
        "Rim pair" => rim_pair(),
        "Overcast dome" => overcast_dome(),
        "Ring light" => ring_light(),
        "Product table" => product_table(),
        "White cyc" => white_cyc(),
        "Small dark studio" => small_dark_studio(),
        "Wooden daylight" => wooden_daylight(),
        "Neon studio" => neon_studio(),
        "Umbrella cyc" => umbrella_cyc(),
        "Car studio" => car_studio(),
        "Car showroom" => car_showroom(),
        "Hexagon studio" => hexagon_studio(),
        "Road tunnel" => road_tunnel(),
        "Bridge" => bridge(),
        "Bridge at night" => bridge_at_night(),
        "LED portal" => led_portal(),
        "Open boxes" => open_boxes(),
        "Umbrellas" => umbrellas(),
        "Open loft" => open_loft(),
        "Factory hall" => factory_hall(),
        "Parking garage" => parking_garage(),
        "Hangar" => hangar(),
        "Hangar at night" => hangar_at_night(),
        "Rooftop at dusk" => rooftop_at_dusk(),
        "Rooftop" => rooftop(),
        "Rooftop in the clouds" => rooftop_in_the_clouds(),
        "Rooftop car park at dusk" => rooftop_car_park_at_dusk(),
        "Country road" => country_road(),
        "Runway" => runway(),
        "Runway at night" => runway_at_night(),
        "Runway approach at night" => runway_approach_at_night(),
        "Runway at dusk" => runway_at_dusk(),
        "Bounce cards" => bounce_cards(),
        "Fluorescent banks" => fluorescent_banks(),
        "LED kit" => led_kit(),
        "Backlit scrim" => backlit_scrim(),
        "Lighting kit" => lighting_kit(),
        "Evening lake" => evening_lake(),
        "Desert dunes" => desert_dunes(),
        "City at dusk" => city_at_dusk(),
        "City at night" => city_at_night(),
        "Northern lights" => northern_lights(),
        "Milky Way" => milky_way(),
        "Ringed giant over a moon" => ringed_giant_over_a_moon(),
        "Inside a nebula" => inside_a_nebula(),
        "Red dwarf" => red_dwarf(),
        "Black hole" => black_hole(),
        "Tropical beach" => tropical_beach(),
        "Stadium at night" => stadium_at_night(),
        "Cathedral" => cathedral(),
        "Yacht aft deck" => yacht_aft_deck(),
        "Yacht aft deck at blue hour" => yacht_aft_deck_blue_hour(),
        "Yacht aft deck at night" => yacht_aft_deck_at_night(),
        "Yacht foredeck" => yacht_foredeck(),
        "Yacht foredeck at blue hour" => yacht_foredeck_blue_hour(),
        "Yacht foredeck at night" => yacht_foredeck_at_night(),
        "Cubicle office" => cubicle_office(),
        "Server room" => server_room(),
        "Server room at night" => server_room_at_night(),
        "Desert oasis" => desert_oasis(),
        "Summit with ruin" => summit_with_ruin(),
        "Mountain ranges" => mountain_ranges(),
        "Round tunnel" => round_tunnel(),
        "Arch bridge" => arch_bridge(),
        "Arch bridge at night" => arch_bridge_at_night(),
        "Above the clouds" => above_the_clouds(),
        _ => return None,
    })
}

/// The baked ranges' preset (the RANGES lane): the eye on the proof's summit over the
/// eroded ranges by day. Its ranges are baked from the seed by the app the first time it is shown, and cached there
/// (the app's `ranges_bake`); a map baked without them (a Scene3D `@hdri_mountain_ranges`, a CPU bake) draws the
/// Mountain's own valley under the same sky.
pub const MOUNTAIN_RANGES: &str = "Mountain ranges";

/// The baked ranges seen from the proof's summit (round 8's state, his "Yes, all of it"): the eye 2901.7 m over the
/// sea, the sun 53.2 degrees up at azimuth 150 (render21's), a clear sky in round 2's air: the proof's haze at the eye
/// (ROUND2_HAZE) and its isotropic multiple scattering in the haze alone (ROUND2_HAZE_MULTIPLE_SCATTERING); the air's
/// own multiple scattering stays the calibrated one's.
fn mountain_ranges() -> HdriParams {
    // (the clock, for Time mode: 21 April at 10:48 puts the sun where the manual sun is, at 45 degrees north)
    let mut p = sky(7, 53.2, 150.0, 4, 21, 10.8);
    p.sky.atmosphere.haze = ROUND2_HAZE;
    p.sky.atmosphere.haze_multiple_scattering = Some(ROUND2_HAZE_MULTIPLE_SCATTERING);
    p.sky.atmosphere.viewer_height_m = Some(2901.7);
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    p.floor = Some(FloorParams { kind: "mountain".to_string(), seed: 7, ranges: Some(true), ..FloorParams::default() });
    p
}

/// Round 2's haze (the proof's Mie extinction 2.6e-5 /m at the sea over a 2.2 km scale height) as dense as the proof's
/// at the eye's height (2.9 km: 7.0e-6 /m) in the engine's 1.2 km profile, where the views cross it.
const ROUND2_HAZE: f32 = 1.34;
/// Round 2's isotropic multiple scattering (x2.4 of a scattering's share over 4 pi, the sun's light at the scattering
/// point; render21 MS_M) in the haze, measured on the proof's side-lit and front-lit windows (face 240/-4 and
/// 324.4/-5.9) in units of the sun at the eye: at 2.4 they take 0.84 and 0.92 of the proof's light, at this 0.91 and
/// 0.95, their blue/green within 4 % of the proof's. The proof gives the air (Rayleigh) the same isotropic share of the
/// sun's light, which the engine's air (its multiple scattering the sky's light, scattered on) does not have: the haze
/// carries that light here.
const ROUND2_HAZE_MULTIPLE_SCATTERING: f32 = 3.0;

fn normalise(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if c == '-' || c == '_' { ' ' } else { c.to_ascii_lowercase() })
        .collect()
}

/// An office (office/, `RoomParams::office`) of `kind` and `seed` on the 11th floor (the owner's words of 2026-11-18:
/// "vanaf de 11e etage", 37.2 m over the street), its camera 1.6 m up at `offset_x` and `offset_z` (the office's
/// harness's standing eye in that kind's room), its windows looking out at the outside of `p`.
fn office_room(kind: &str, seed: u32, offset_x: f32, offset_z: f32) -> RoomParams {
    let office = RoomOffice { kind: kind.to_string(), seed, ..RoomOffice::default() };
    let size = office.size();
    RoomParams {
        width_m: size.x,
        depth_m: size.z,
        height_m: size.y,
        camera_height_m: 1.6,
        offset_x,
        offset_z,
        stands: false,
        roof_m: Some(office_storey_m(OFFICE_PRESET_STOREY)),
        office: Some(office),
        ..RoomParams::default()
    }
}

/// The storey the office presets stand on (`office_room`).
const OFFICE_PRESET_STOREY: f32 = 11.0;

/// The sky preset `p` round the office `room`: a studio of that room and no lights of its own (the office's lamps are
/// its own), the scene's ground left to the skyline's strip under the city (as a roof's, `on_roof`), the city
/// City at dusk's where `p` has none.
fn in_office(mut p: HdriParams, room: RoomParams) -> HdriParams {
    p.mode = "studio".to_string();
    p.lights.clear();
    p.studio.room = Some(room);
    p.floor = None;
    if p.skyline.is_none() {
        p.skyline = city_at_dusk().skyline;
    }
    p
}

/// A room of cubicles after his Oficina (the office lane's best-of candidate: Cubicles, seed 1, its troffers on, on an
/// overcast day): L workstations on spine screens under louvre troffers in a tile ceiling, the city through its
/// windows under the Overcast sky late in the afternoon (the sun 7 degrees up behind the deck: its sky about 8 000
/// lux, the dull overcast the office was judged under, where the Overcast preset's 40 degrees give some 25 000 and the
/// windows' light, three times the lamps', turned the walls blue-grey). The camera at the harness's standing eye by
/// a cluster.
fn cubicle_office() -> HdriParams {
    let mut p = overcast();
    p.sky.sun.elevation_deg = 7.0;
    in_office(p, office_room("cubicles", 1, -0.3316, -0.2273))
}

/// A server room with its battens on at dusk (the office lane's best-of candidate: the server kind, seed 0): rows of
/// black racks with their status lights, the battens over the aisles lit, the open dark ceiling (the owner's words of
/// 2026-11-25), blackout blinds shut over City at dusk. The camera in the first cold aisle, as the harness stands it.
fn server_room() -> HdriParams {
    let mut room = office_room("server", 0, -0.283, 0.2188);
    if let Some(office) = room.office.as_mut() {
        office.lamps = Some(1.0);
    }
    in_office(city_at_dusk(), room)
}

/// The server room at night (the office lane's third candidate, passed beside the first dark room's photograph): its
/// lamps off, lit by the racks' status lights in the photographs' colours and the blue LED strip low along the walls,
/// black overhead under its open dark ceiling, the glossy raised floor streaked with the lights; its blackout blinds
/// shut over City at night.
fn server_room_at_night() -> HdriParams {
    in_office(city_at_night(), office_room("server", 0, -0.283, 0.2188))
}

/// A roof 40 m over the street (2026-11-18, the rooftop plan's stage 1): a 40 x 40 m room with its ceiling open to the
/// sky and its walls a parapet 1.1 m high of cast concrete, the camera 1.6 m up, 4 m east and 8 m south of the roof's
/// middle (the nearest parapet 12 m off: its top 2.4 degrees under the horizon, so the street below never shows), its
/// floor `floor_material` of colour `floor` with standing water `puddles`. The scene outside is the skyline's city
/// (City at dusk's) round the roof, seen over the parapet; no ground is drawn outside it (the strip keeps its own
/// ground under the city; where the near buildings let a look through to it, it lies where the roof's eye sees it at
/// that distance, `Buildings::seat`: the owner's rule that the roof's height moves the horizon and the ground and not
/// the skyline's perspective), and the sky, its fog and the air below the horizon are seen from the roof's eye.
fn roof(floor: [f32; 3], floor_material: &str, puddles: f32) -> RoomParams {
    RoomParams {
        width_m: 40.0,
        depth_m: 40.0,
        height_m: 4.0,
        camera_height_m: 1.6,
        offset_x: 0.1,
        offset_z: -0.2,
        floor,
        wall: [0.36, 0.36, 0.34],
        ceiling: [0.3, 0.3, 0.3],
        floor_gloss: 0.05,
        floor_roughness: 0.5,
        stands: false,
        sides: Some(RoomSides { ceiling: Some(true), ..RoomSides::default() }),
        floor_material: Some(floor_material.to_string()),
        wall_material: Some("form_concrete".to_string()),
        wear: Some(0.5),
        puddles: Some(puddles),
        parapet_m: Some(1.1),
        roof_m: Some(ROOM_ROOF_DEFAULT_M),
        parapet_wall_m: Some(ROOF_PARAPET_WALL_M),
        ..RoomParams::default()
    }
}

/// A roof's parapet (`roof`): cast concrete this thick under its precast coping (`RoomParams::parapet_wall_m`).
const ROOF_PARAPET_WALL_M: f32 = 0.25;
/// A roof's floodlights (`floodlight`): a mast's height to the head's middle over the roof, the head's face (m), how
/// bright it is (EV) and its colour, its broad beam (halving 47 degrees off its axis), and its bloom. The colour is the
/// owner's rooftop_night's floods' own, read off their mirror images in its wet deck (the columns' cores, where the
/// lamp's light alone is seen): 5100 K and above the Planckian locus by 0.013 (red 1.02 and blue 0.61 of its green
/// against the display's white, as a camera on daylight white sees them; a camera balanced at the lamps would show
/// them white), a metal halide's or a cheap LED's green cast. 4850 K with the tint -0.3 is that light (the tint takes
/// red and blue alike, so it moves the colour up the locus as well as off it: 5000 K with -0.4 was 5270 K at 0.018,
/// red 0.92 of its green, and lit the deck, the parapet and the plant a green cream). The masts are his: his floods
/// stand 4 to 10 degrees up, the one beside his stair head 5.5 degrees up some 47 m off with its mirror image 9 degrees
/// down (his eye 1.4 to 1.5 m up, read off his parapet's foot and top), a head about 6 m over his deck; on 9 m masts
/// ours stood 10 to 12 degrees up and their columns' brightest stood 14 to 17 degrees down, nearer the camera.
const FLOOD_HEAD_M: f32 = 6.0;
const FLOOD_FACE_M: [f32; 2] = [0.5, 0.38];
const FLOOD_EV: f32 = 13.5;
const FLOOD_KELVIN: f32 = 4850.0;
const FLOOD_TINT: f32 = -0.3;
const FLOOD_BEAM: f32 = 0.5;
const FLOOD_GLOW: GlowParams = GlowParams { strength: 0.00025, reach_deg: 0.55 };

/// A floodlight head's face (`floodlight`): twelve LED lenses in four columns and three rows on its dark front, each
/// a round lens over its square reflector cell.
fn flood_svg() -> String {
    let [w, h] = FLOOD_FACE_M.map(|v| (v * 1000.0).round() as i32);
    let mut body = format!("<rect width=\"{w}\" height=\"{h}\" fill=\"#000000\"/>");
    let (cols, rows, rim) = (4, 3, 30);
    let (cw, ch) = ((w - 2 * rim) / cols, (h - 2 * rim) / rows);
    for j in 0..rows {
        for i in 0..cols {
            let (cx, cy) = (rim + i * cw + cw / 2, rim + j * ch + ch / 2);
            let r = cw.min(ch) * 2 / 5;
            body.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#3a3a3a\"/>", cx - cw / 2 + 6, cy - ch / 2 + 6, cw - 12, ch - 12));
            body.push_str(&format!("<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"#ffffff\"/>"));
        }
    }
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">{body}</svg>")
}

/// A floodlight on its mast at a roof's edge: the head (`flood_svg`, its cast body the room draws behind it) with its
/// middle at `head_m` (from the camera), aimed down at the roof's floor at `aim_m`, on the mast the room stands under
/// a light so high on a roof (`RoomParams` with an open ceiling: room.rs MAST_FROM_M). A wide flood's beam, a little
/// bloom round the head.
fn floodlight(name: &str, head_m: [f32; 3], aim_m: [f32; 3], svg: &PatternSvg) -> LightParams {
    let at = |v: [f32; 3]| vec3f(v[0], v[1], v[2]);
    let front = (at(aim_m) - at(head_m)).normalize();
    let up = (vec3f(0.0, 1.0, 0.0) - front * front.y).normalize();
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(head_m, front, up);
    let [width_m, height_m] = FLOOD_FACE_M;
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: FLOOD_EV,
        kelvin: FLOOD_KELVIN,
        tint: FLOOD_TINT,
        stand: Some(true),
        space: Some(SpaceParams { position_m: head_m, yaw_deg, pitch_deg, roll_deg, width_m, height_m, beam: FLOOD_BEAM }),
        pattern: Some(PatternParams { source: "svg".to_string(), svg: svg.clone(), look: 1.0, housing: Some(0.35), ..PatternParams::default() }),
        glow: Some(FLOOD_GLOW),
        ..LightParams::default()
    };
    hold_face(&mut light);
    follow_face(&mut light);
    light
}

/// The lamp over a hut's door (`RoomHut::door_foot`): a small bulkhead's warm face 0.3 x 0.12 m, 25 cm over the
/// door's head and 8 cm off the wall, looking down and a little out at the floor before the door; `room` the room it
/// stands in (its middle, from the camera).
fn door_lamp(name: &str, room: &RoomParams, hut: &RoomHut, svg: &PatternSvg) -> LightParams {
    let (min, max) = Room::bounds(room);
    let mid = (min + max) * 0.5;
    let ([east, north], [out_e, out_n]) = hut.door_foot();
    let out = vec3f(out_e, 0.0, -out_n);
    let head = vec3f(mid.x + east, min.y + ROOM_HUT_DOOR_M[1] + 0.25, mid.z - north) + out * 0.08;
    let front = (out * 0.3 - vec3f(0.0, 1.0, 0.0)).normalize();
    let up = (vec3f(0.0, 1.0, 0.0) - front * front.y).normalize();
    let head_m = [head.x, head.y, head.z];
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(head_m, front, up);
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: 5.0,
        kelvin: 3200.0,
        stand: Some(false),
        space: Some(SpaceParams { position_m: head_m, yaw_deg, pitch_deg, roll_deg, width_m: 0.3, height_m: 0.12, beam: 0.45 }),
        pattern: Some(PatternParams { source: "svg".to_string(), svg: svg.clone(), look: 1.0, housing: Some(0.3), ..PatternParams::default() }),
        glow: Some(GlowParams { strength: 0.015, reach_deg: 0.4 }),
        ..LightParams::default()
    };
    hold_face(&mut light);
    follow_face(&mut light);
    light
}

/// A bulkhead lamp's face (`door_lamp`): an opal lens in a dark rim.
fn bulkhead_svg() -> String {
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"300mm\" height=\"120mm\" viewBox=\"0 0 300 120\"><rect width=\"300\" height=\"120\" fill=\"#000000\"/><rect x=\"25\" y=\"22\" width=\"250\" height=\"76\" rx=\"30\" fill=\"#ffffff\"/></svg>".to_string()
}

/// A piece of a roof's plant (`RoomPlant`): `kind` at (`east_m`, `north_m`) from the roof's middle facing `facing`.
fn plant(kind: &str, east_m: f32, north_m: f32, facing: &str, count: u32, length_m: f32, seed: u32) -> RoomPlant {
    RoomPlant { kind: kind.to_string(), east_m, north_m, facing: facing.to_string(), count, length_m, seed }
}

/// City at dusk's sky and skyline over a roof (`roof`): the studio's room is the roof, the scene outside it the city.
fn on_roof(mut p: HdriParams, room: RoomParams) -> HdriParams {
    p.mode = "studio".to_string();
    p.lights.clear();
    p.studio.room = Some(room);
    p.floor = None;
    p.skyline = city_at_dusk().skyline;
    p
}

/// A roof at dusk (the owner's rooftop_night): City at dusk's city round a car park's roof 60 m square, the sun 2.85
/// degrees under the horizon in the west-northwest lighting a thin veil of ice cloud from under it (Cirrostratus,
/// Milkiness 0.3, Silver lining 0.3) pink and purple over the blue, a deck of matte concrete pavers on pedestals after
/// rain, darker wet patches over its hollows. Three floodlights on 6 m masts at the far parapets (north, east and west,
/// 36 to 43 m off, 6 to 7 degrees up; each aimed 10 m in; none the key) throw soft broad pools on the deck, their
/// columns only in the wet patches; a stair head clad in grey-beige painted sheet stands 31 m off in the
/// north-west, its steel door toward the camera under a warm bulkhead lamp, a louvre high in its east face. The room
/// stands 12 m high, so the masts and their heads stand inside it.
fn rooftop_at_dusk() -> HdriParams {
    let mut room = roof([0.22, 0.22, 0.21], "pavers", 0.28);
    (room.width_m, room.depth_m, room.height_m) = (DUSK_ROOF_M, DUSK_ROOF_M, 12.0);
    // (the dry pavers are matte, as the car park's dry concrete is (`rooftop_car_park_at_dusk`): concrete pavers are a
    // rough diffuse surface, the CUReT database fitting its concrete samples with the Oren-Nayar model, a diffuse one
    // with no specular term. The floor's sheen is a mirror image blurred by a lobe narrow across at a graze, so at 0.23
    // it drew each flood's column down the dry pavers 60 to 100 times the sky 10 to 30 degrees up, which dry concrete
    // does not have (the owner: "still to specular"); only the wet patches mirror, their film's rim fading in over the
    // roughness 0.37, rough enough that a column on the wet deck fades out toward the camera, as his do)
    (room.floor_gloss, room.floor_roughness) = (0.0, 0.37);
    let hut = RoomHut { east_m: -11.0, north_m: 13.5, width_m: 3.2, depth_m: 3.6, height_m: 3.0, door: "south".to_string(), louvre: "east".to_string(), cladding: Some([0.4, 0.4, 0.35]) };
    room.huts = Some(vec![hut.clone()]);
    // the roof's plant: six condensers on a rack along the east parapet blowing in, a packaged unit on its beams by the
    // stair head with a duct from it to the hut, vents near the camera, a mast with its drums by the west parapet, a
    // tank on its stand to the north-east
    room.plant = Some(vec![
        plant("condensers", 28.5, -5.0, "west", 6, 1.0, 3),
        plant("packaged_unit", -3.0, 9.0, "east", 2, 1.0, 5),
        plant("duct", -5.3, 9.6, "west", 1, 2.8, 7),
        plant("vents", 1.0, -3.0, "south", 3, 1.0, 11),
        plant("mast", -25.0, -2.0, "west", 4, 8.5, 13),
        plant("tank", 16.0, 15.0, "south", 1, 3.0, 17),
    ]);
    let (min, max) = Room::bounds(&room);
    let head = FLOOD_HEAD_M + min.y;
    let flood = PatternSvg::new(flood_svg());
    // each head over its parapet's inner face, aimed 10 m in at the floor
    let floods = [
        ("Floodlight north", [-11.1, head, min.z + 0.6], [-10.0, min.y, min.z + 10.0]),
        ("Floodlight east", [max.x - 0.6, head, -30.0], [max.x - 10.0, min.y, -28.0]),
        ("Floodlight west", [min.x + 0.6, head, 4.1], [min.x + 10.0, min.y, 3.0]),
    ];
    // (no key: three small floods, none of them the scene's one light)
    let mut lights: Vec<LightParams> = floods.iter().map(|&(name, at, aim)| floodlight(name, at, aim, &flood)).collect();
    lights.push(door_lamp("Door lamp", &room, &hut, &PatternSvg::new(bulkhead_svg())));
    let mut p = city_at_dusk();
    // (2.85 degrees down, the veil's forward lobe a third of its own: at 2.5 down under the whole lobe the veil's
    // glow over the sun's setting point stood 30 to 45 times the deck, hot orange, and the wet patches toward it
    // mirrored it as salmon, where a photographed dusk's brightest band stands under 3 times its deck. Now 9 to 11
    // times, the sky 30-60 degrees up red 0.75 of its blue)
    p.sky.sun.elevation_deg = -2.85;
    let mut p = with_layer(p, CloudGenus::Cirrostratus, 1.0);
    for layer in p.sky.cloud_stack.iter_mut().flat_map(|stack| stack.layers.iter_mut()).filter(|layer| layer.genus() == Some(CloudGenus::Cirrostratus)) {
        layer.cirrostratus.get_or_insert_with(CirrostratusParams::default).milkiness = 0.3;
        layer.lining = Some(0.3);
    }
    let mut p = on_roof(p, room);
    p.buildings = Some(dusk_town());
    // The night unit: a room that looks out has its lamps lifted by the night's adaptation as its sky is
    // (`night::adaptation_ev`: 1.42 EV with the sun 2.85 degrees down), so the floods and the door lamp are set that
    // much under the levels they stand at in the map's unit (FLOOD_EV, the door lamp's 5 EV).
    let lift = super::night::adaptation_ev_at(p.sky.sun.elevation_deg);
    for light in &mut lights {
        light.intensity_ev -= lift;
    }
    p.lights = lights;
    p
}

/// The top deck of a car park at dusk (after a photographed car park roof at dusk): Rooftop at dusk's sky, city,
/// floodlights and stair head, on in-situ concrete power floated (bays 6 m square at sealed joints, hairline cracks,
/// patched repairs) after rain, its wet patches lying longest round the drains. Aisles 6.5 m wide run north and south,
/// the camera's 1 m west of its middle, with rows of stalls 2.5 m wide and 5 m deep either side in white lines, the
/// rows back to back on a shared line; an arrow in each aisle every 24 m (the aisles one way in turn), a cast iron
/// grate in each aisle every 16 m; years of cars: the tyres' rubber along the aisles and in arcs into the stalls, the
/// lines worn where the tyres cross their ends, oil under about a third of the stalls. The stair head stands in the
/// north-west corner, clear of the bays.
fn rooftop_car_park_at_dusk() -> HdriParams {
    let mut p = rooftop_at_dusk();
    let Some(room) = p.studio.room.as_mut() else { return p };
    (room.floor, room.floor_material) = ([0.19, 0.19, 0.18], Some("deck_concrete".to_string()));
    room.wear = Some(0.6);
    // (dry weathered concrete is matte: no sheen of its own, its wet patches the only glossy ones (their film keeps its
    // near mirror, its rim fading in over the roughness 0.45). Measured concrete is a rough diffuse surface: the CUReT
    // database (Dana, van Ginneken, Nayar, Koenderink 1999) fits its three concrete samples (45, 49, 50: Concrete_a, b,
    // c) with the Oren-Nayar model, a diffuse one with no specular term (op.dat: rho 0.67, 0.64, 0.73; facets of 34, 18
    // and 26 degrees' slope, sigma 0.60, 0.31, 0.46). The floor's sheen is a mirror image blurred by a lobe narrow
    // across at a graze (a wet film's), so any share of it drew a flood's column on the dry deck (at 0.1 and 0.45 35 to
    // 60 times the sky 10 to 30 degrees up, a bar 3 to 4.4 degrees across) that dry concrete does not have: none here)
    (room.floor_gloss, room.floor_roughness) = (0.0, 0.45);
    room.plant = None;
    room.bays = Some(RoomBays { offset_m: 5.0, ..RoomBays::default() });
    let hut = RoomHut { east_m: -25.5, north_m: 24.0, width_m: 3.6, depth_m: 4.2, height_m: 3.0, door: "south".to_string(), louvre: "east".to_string(), cladding: Some([0.4, 0.4, 0.35]) };
    room.huts = Some(vec![hut.clone()]);
    let room = room.clone();
    if let Some(lamp) = p.lights.iter_mut().find(|l| l.name == "Door lamp") {
        // (at the dusk roof's level, set under the night's adaptation as its floods are)
        let intensity_ev = lamp.intensity_ev;
        *lamp = LightParams { intensity_ev, ..door_lamp("Door lamp", &room, &hut, &PatternSvg::new(bulkhead_svg())) };
    }
    p
}

/// Rooftop at dusk's roof, a car park's, this many metres square (the room's widest): its far parapets' floodlights
/// stand 36 to 43 m off, as the owner's rooftop_night's do (4 to 10 degrees up), so they are small and their columns
/// long.
const DUSK_ROOF_M: f32 = 60.0;

/// A roof by day after rain (the owner's castel_st_angelo_roof and rooftop_day): an October afternoon at 45 degrees
/// north, the sun 35 degrees up in the south-southwest behind a grey sheet 3 km up, under it soft rounded heaps of
/// cumulus (the Cumulus' kept look, cu3: 1.2 to 2.4 km at its own Size 1.5 km) filling most of the sky, their sides
/// lit by the light through the sheet (Brightness 0.7), the sheet's own pale grey in the gaps; over the same city (no
/// mountains round a city roof), on a terrace of travertine slabs laid in courses: a wet sheen over the whole
/// terrace, darker wet patches over its hollows and water standing in the stone's pits. Its gaps stay under 1 at EV
/// 0 but round the sun.
fn rooftop() -> HdriParams {
    let mut p = sky(48, 35.0, 205.0, 10, 10, 13.0);
    p.sky.atmosphere.haze = 1.0;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let p = with_layer(p, CloudGenus::Cumulus, 0.85);
    let mut p = with_layer(p, CloudGenus::Stratus, 1.0);
    for layer in p.sky.cloud_stack.iter_mut().flat_map(|stack| stack.layers.iter_mut()) {
        match layer.genus() {
            Some(CloudGenus::Cumulus) => {
                layer.cumulus.get_or_insert_with(CumulusParams::default).tops_m = 2400.0;
                layer.brightness = Some(0.7);
            }
            Some(CloudGenus::Stratus) => {
                let sheet = layer.stratus.get_or_insert_with(StratusParams::default);
                // (no mottling: its fine mottles drew a grain at 4x in the gaps)
                (sheet.base_m, sheet.density, sheet.mottling) = (3000.0, 0.8, 0.0);
            }
            _ => {}
        }
    }
    let mut room = roof([0.32, 0.28, 0.22], "stone_slabs", 0.3);
    (room.floor_gloss, room.floor_roughness) = (0.25, 0.3);
    // (12 m high under its open ceiling, as the dusk roof: the mast stands inside it)
    room.height_m = 12.0;
    // the terrace's plant: five condensers on a rack along the south parapet blowing north, a packaged unit with a duct
    // run from it, vents, and a mast by the north-west parapet
    room.plant = Some(vec![
        plant("condensers", 6.0, -18.6, "north", 5, 1.0, 23),
        plant("packaged_unit", -6.0, -14.5, "south", 1, 1.0, 29),
        plant("duct", -6.0, -11.4, "north", 1, 4.0, 31),
        plant("vents", 14.0, -9.0, "south", 2, 1.0, 37),
        plant("mast", -15.5, 15.5, "north", 3, 8.5, 41),
    ]);
    let mut p = on_roof(p, room);
    p.buildings = Some(near_buildings());
    if let Some(skyline) = p.skyline.as_mut() {
        skyline.settings.insert("mt_w".to_string(), 0.0);
    }
    p
}

/// The near buildings round a roof (buildings/mod.rs, drawn from the roof's eye between its outside and the skyline,
/// which stays the far city): the kit's defaults, a mixed district of mid-rise blocks, its neighbours standing against
/// the roof's walls at about its height and the city's own heights past them.
fn near_buildings() -> BuildingsParams {
    BuildingsParams::default()
}

/// The town round the dusk roofs (the owner's rooftop_night: an open car park roof over a low town, its lights and the
/// sky open over it): the car park stands alone on its block, car parks and gardens at its foot, the kit's mixed
/// district round it at three storeys, so nothing rises past the parapet and the sky stands open down to the far city.
/// Standing alone, the kit reaches as far as the eye sees the ground over the parapet (`NearCity::reach`, some 4.6 km
/// from this roof): over the coping the eye looks down onto the town's roofs, streets and lamps out to the horizon.
fn dusk_town() -> BuildingsParams {
    BuildingsParams { height: 3.0, stands_alone: Some(true), ..BuildingsParams::default() }
}

/// A roof in the clouds (the owner's wish: in mist or a low cloud a roof is almost literally in the clouds): a November
/// morning at 45 degrees north, the roof standing in the top of a fog whose top lies 12 m over the eye (fog 0.9, some
/// 85 m of sight), a low Stratus 220 m up over it (Density 0.28) and the sun 26 degrees up in the south-southeast a
/// bright patch through both. Past some 80 m everything level is white; the deck, the parapet and the stair head are
/// veiled by their own distance; wisps drift across the roof; the city's tall towers stand out of the fog only where
/// a look over it reaches them, and their tops go softly into the deck. The deck of concrete pavers wet with the fog's
/// dew (each paver its own dampness, damp longest along its joints, the joints dark), a few wet patches in its lows;
/// the stair head as at dusk. Its fog is about 2.5 at EV 0: it is seen at EV -1.5 to -2.
fn rooftop_in_the_clouds() -> HdriParams {
    let mut p = sky(49, 26.0, 160.0, 11, 8, 10.5);
    p.sky.atmosphere.haze = 1.0;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let mut p = with_layer(p, CloudGenus::Stratus, 1.0);
    for layer in p.sky.cloud_stack.iter_mut().flat_map(|stack| stack.layers.iter_mut()).filter(|layer| layer.genus() == Some(CloudGenus::Stratus)) {
        let deck = layer.stratus.get_or_insert_with(StratusParams::default);
        (deck.base_m, deck.density) = (220.0, 0.28);
    }
    if let Some(stack) = p.sky.cloud_stack.as_mut() {
        stack.city_into_deck = Some(true);
    }
    p.sky.weather = Some(WeatherParams { kind: "fog".to_string(), fog: 0.9, fog_top_m: Some(12.0), fog_wisps: Some(0.8), ..WeatherParams::default() });
    // (a fogged morning's deck: the fog's dew over it all, each paver its own dampness and its joints dark, older
    // than the dusk roof's, and only a few of the last night's wet patches in its lows)
    let mut room = roof([0.24, 0.24, 0.23], "pavers", 0.15);
    (room.floor_gloss, room.floor_roughness) = (0.3, 0.3);
    (room.dew, room.wear) = (Some(0.85), Some(0.7));
    room.huts = Some(vec![RoomHut { east_m: -11.0, north_m: 13.5, width_m: 3.2, depth_m: 3.6, height_m: 3.0, door: "south".to_string(), louvre: "east".to_string(), cladding: None }]);
    let mut p = on_roof(p, room);
    if let Some(skyline) = p.skyline.as_mut() {
        skyline.settings.insert("mt_w".to_string(), 0.0);
    }
    p
}

/// A roof over the clouds (the rooftop plan's stages 4 and 5): a tower's top 200 m over the street, its deck 30 m square,
/// on a clear autumn morning at 45 degrees north with the sun 10 degrees up in the east-southeast, a sea of fog whose
/// top lies 50 m under the eye (the fog of Rooftop in the clouds seen from above: `WeatherParams::fog_top_m` under the
/// eye) lit by the low sun, and the downtown towers round it standing out of it, each going into it where its walls
/// meet the top (the near buildings, drawn from the roof's eye and veiled over their own distance). The skyline's
/// strip is not drawn: from its street eye it would stand a whole city on the sea's horizon. A helipad on the deck
/// (plant "helipad"), a stair head by the north-west parapet; the camera stands 1.5 m from the south parapet, so the
/// sea shows over it from the horizon to 18 degrees down.
fn above_the_clouds() -> HdriParams {
    let mut p = sky(50, 10.0, 115.0, 10, 15, 8.0);
    // (the air over a fog's inversion is clean: the haze stays under it with the fog)
    p.sky.atmosphere.haze = 0.4;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    p.sky.weather = Some(WeatherParams { kind: "fog".to_string(), fog: 0.9, fog_top_m: Some(-50.0), ..WeatherParams::default() });
    let mut room = roof([0.3, 0.3, 0.29], "pavers", 0.0);
    (room.width_m, room.depth_m) = (30.0, 30.0);
    // (1.5 m from the south parapet: an eye half a metre over it sees the sea from the horizon to 18 degrees down)
    room.offset_z = -0.45;
    room.roof_m = Some(200.0);
    room.huts = Some(vec![RoomHut { east_m: -10.0, north_m: 11.0, width_m: 3.2, depth_m: 3.6, height_m: 3.0, door: "south".to_string(), louvre: "east".to_string(), cladding: None }]);
    room.plant = Some(vec![plant("helipad", 1.0, 3.0, "north", 5, 16.0, 7)]);
    let mut p = on_roof(p, room);
    p.buildings = Some(BuildingsParams { district: "downtown".to_string(), height: 12.0, stands_alone: Some(true), ..BuildingsParams::default() });
    p.skyline = None;
    p
}

/// A Sky-mode starting point with a manual sun. `month`, `day` and `hour` are set to a time that
/// matches the sun at 45°N, so switching to Time mode lands somewhere sensible.
fn sky(seed: u32, elevation_deg: f32, azimuth_deg: f32, month: u32, day: u32, hour: f32) -> HdriParams {
    let mut p = HdriParams {
        mode: "sky".to_string(),
        seed,
        ..Default::default()
    };
    let sun = &mut p.sky.sun;
    sun.mode = "manual".to_string();
    sun.elevation_deg = elevation_deg;
    sun.azimuth_deg = azimuth_deg;
    sun.year = 2026;
    sun.month = month;
    sun.day = day;
    sun.hour = hour;
    sun.tz_offset = 0.0;
    sun.latitude = 45.0;
    sun.longitude = 0.0;
    p
}

/// Midsummer noon at 45°N on the prime meridian: the sun about 68° up, due south, in air a little
/// clearer than the default, with a trace of cirrus for texture.
fn clear_noon() -> HdriParams {
    let mut p = sky(1, 68.4, 180.0, 6, 21, 12.0);
    p.sky.sun.mode = "time".to_string();
    p.sky.atmosphere.haze = 0.8;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.15;
    p
}

/// A summer evening with the sun 6° up in the west-northwest: long warm light, a little evening
/// haze, scattered cumulus, and cirrus to catch the colour.
fn golden_hour() -> HdriParams {
    let mut p = sky(2, 6.0, 295.0, 6, 21, 19.0);
    p.sky.atmosphere.haze = 1.5;
    p.sky.sun_disc.softness = 0.25;
    p.sky.clouds.coverage = 0.15;
    p.sky.clouds.sharpness = 0.6;
    p.sky.clouds.scale = 1.2;
    p.sky.clouds.altitude_m = 3000.0;
    p.sky.clouds.cirrus = 0.35;
    p
}

/// The sun on the horizon: heavy haze reddens it, and broken cloud and cirrus light up from below.
fn sunset() -> HdriParams {
    let mut p = sky(3, 0.8, 302.0, 6, 21, 19.7);
    p.sky.atmosphere.haze = 2.2;
    p.sky.sun_disc.softness = 0.3;
    p.sky.clouds.coverage = 0.3;
    p.sky.clouds.sharpness = 0.55;
    p.sky.clouds.scale = 1.5;
    p.sky.clouds.altitude_m = 2500.0;
    p.sky.clouds.cirrus = 0.5;
    p
}

/// A full, soft, low cloud deck with the sun somewhere behind it: even light over dim, damp ground.
fn overcast() -> HdriParams {
    let mut p = sky(7, 40.0, 160.0, 3, 13, 11.1);
    p.sky.atmosphere.haze = 3.0;
    p.sky.atmosphere.ground_color = [0.12, 0.13, 0.11];
    p.sky.clouds.coverage = 1.0;
    p.sky.clouds.sharpness = 0.1;
    p.sky.clouds.scale = 1.5;
    p.sky.clouds.altitude_m = 1500.0;
    p.sky.clouds.cirrus = 0.0;
    p
}

/// Civil twilight, with the sun 5° below the horizon: the deep blue after sunset, the first
/// stars, and no moon.
fn blue_hour() -> HdriParams {
    let mut p = sky(4, -5.0, 308.0, 6, 21, 20.3);
    p.sky.atmosphere.haze = 1.2;
    p.sky.clouds.coverage = 0.1;
    p.sky.clouds.cirrus = 0.2;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 0.25;
    night.star_brightness = 0.6;
    night.glow_strength = 1.0;
    p
}

/// A winter evening with the sun 30° under the west-northwest horizon and the moon 30° up
/// opposite it, in the east-southeast. Sitting opposite the sun is what makes the moon nearly
/// full. Moonlight washes out the faint stars, so the star field is sparse, and a few thin clouds
/// catch the moon.
fn moonlit_night() -> HdriParams {
    let mut p = sky(5, -30.0, 285.0, 2, 19, 20.3);
    p.sky.atmosphere.haze = 1.0;
    p.sky.clouds.coverage = 0.2;
    p.sky.clouds.sharpness = 0.5;
    p.sky.clouds.altitude_m = 2500.0;
    let night = &mut p.sky.night;
    night.moon = true;
    night.moon_elevation_deg = 30.0;
    night.moon_azimuth_deg = 105.0;
    night.moon_size_deg = 0.52;
    night.moon_brightness = 1.5;
    night.stars = 0.35;
    night.star_brightness = 0.8;
    night.glow_strength = 0.8;
    p
}

/// A dark, dry, moonless winter night far from town: dense bright stars and a faint airglow.
fn starry_night() -> HdriParams {
    let mut p = sky(6, -50.0, 330.0, 2, 26, 22.9);
    p.sky.atmosphere.haze = 0.6;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 1.0;
    night.star_brightness = 2.0;
    night.glow_strength = 1.5;
    p
}


/// One cloud type alone in the sky (2026-11-07): Clear noon's air (haze 0.8, the haze the kept
/// looks were matched at) with no older 2D cloud, a manual sun in the east-southeast at
/// `elevation_deg`, and one layer of `genus` at its defaults, `cover` its share of the sky (None:
/// the type's own), then `rows` sets the rows that make the look. The clock is set to a time that
/// puts the sun there at 45°N.
fn cloud_sky(seed: u32, genus: CloudGenus, elevation_deg: f32, month: u32, day: u32, hour: f32, cover: Option<f32>, rows: impl FnOnce(&mut CloudLayerParams)) -> HdriParams {
    let mut p = sky(seed, elevation_deg, 124.0, month, day, hour);
    p.sky.atmosphere.haze = 0.8;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let mut layer = CloudLayerParams::new(genus, &[], seed);
    if cover.is_some() {
        layer.cover = cover;
    }
    rows(&mut layer);
    p.sky.cloud_stack = Some(CloudStackParams { cover: 1.0, layers: vec![layer], ..CloudStackParams::default() });
    p
}

/// The Stratocumulus' low-sun look (the look runner's round 50): the turbulence deck (Billows
/// under 0.5) 600 m deep, warm light raking its underside.
fn stratocumulus_low_sun() -> HdriParams {
    cloud_sky(31, CloudGenus::Stratocumulus, 8.0, 2, 1, 8.3, Some(0.85), |l| {
        let b = l.stratocumulus.get_or_insert_with(StratocumulusParams::default);
        b.tops_m = 1800.0;
        b.billows = 0.2;
    })
}

/// The Stratocumulus' high-sun look (round 22): the cell deck (Billows 0.5), its rounded lumps
/// with dark crevices between.
fn stratocumulus_high_sun() -> HdriParams {
    cloud_sky(32, CloudGenus::Stratocumulus, 40.0, 9, 1, 9.3, Some(0.8), |l| {
        l.stratocumulus.get_or_insert_with(StratocumulusParams::default).tops_m = 1500.0;
    })
}

/// The Altocumulus' kept look (ac2): small rounded cloudlets in rows at 3.5 km, sunlit edges.
fn altocumulus() -> HdriParams {
    cloud_sky(33, CloudGenus::Altocumulus, 30.0, 9, 22, 8.8, Some(0.42), |l| {
        l.altocumulus.get_or_insert_with(AltocumulusParams::default).base_m = 3500.0;
    })
}

/// The Cumulus' kept look (cu3): separate heaps at Size 1.5 km, white on the sunny sides.
fn cumulus() -> HdriParams {
    cloud_sky(34, CloudGenus::Cumulus, 45.0, 8, 22, 9.6, Some(0.1), |l| {
        l.cumulus.get_or_insert_with(CumulusParams::default).tops_m = 2400.0;
    })
}

/// A closed Stratus sheet (its new-layer Cover), the sun's glow through it.
fn stratus() -> HdriParams {
    cloud_sky(35, CloudGenus::Stratus, 35.0, 4, 1, 9.2, None, |_| {})
}

/// Cirrus: wind-combed streaks with hooked ends, high up.
fn cirrus() -> HdriParams {
    cloud_sky(37, CloudGenus::Cirrus, 35.0, 4, 1, 9.2, Some(0.35), |_| {})
}

/// Cirrostratus: a thin milky veil of ice over the blue.
fn cirrostratus() -> HdriParams {
    cloud_sky(38, CloudGenus::Cirrostratus, 35.0, 4, 1, 9.2, Some(0.9), |_| {})
}

/// A weather over a Manual sky (the weather lane, 2026-11-09): `weather`'s kind adds its own cloud layer as a pick in the
/// app adds it (`add_weather_clouds`, onto the sky without older clouds), then the weather is written. Like every sky
/// preset it brings no floor: its wet ground, puddles and snow lie on the plain ground, or on a floor added after.
fn weathered(mut p: HdriParams, weather: WeatherParams) -> HdriParams {
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    add_weather_clouds(&mut p, weather.kind());
    p.sky.weather = Some(weather);
    p
}

/// One more cloud layer of `genus` at Cover `cover` over the ones `p` has.
fn with_layer(mut p: HdriParams, genus: CloudGenus, cover: f32) -> HdriParams {
    let seed = p.seed;
    let stack = p.sky.cloud_stack.get_or_insert_with(|| CloudStackParams { cover: 1.0, ..CloudStackParams::default() });
    let mut layer = CloudLayerParams::new(genus, &stack.layers, seed);
    layer.cover = Some(cover);
    stack.layers.push(layer);
    p
}

/// After the rain (Weather FX's "after rain, clearing"): the sun back out at 28 degrees in the afternoon over ground
/// still wet, its hollows holding calm puddles that mirror the clearing sky; the air washed clear (haze 0.6) and a few
/// cumulus left.
fn after_rain() -> HdriParams {
    let p = weathered(sky(41, 28.0, 230.0, 10, 1, 14.65), WeatherParams { wet_ground: 0.6, ..WeatherParams::default() });
    let mut p = with_layer(p, CloudGenus::Cumulus, 0.3);
    p.sky.atmosphere.haze = 0.6;
    p
}

/// Overcast and wet, no rain (Weather FX's "overcast, wet, no rain"): the Overcast kind's grey deck over ground that
/// rained a while ago, its puddles mirroring the deck.
fn overcast_and_wet() -> HdriParams {
    weathered(sky(42, 30.0, 200.0, 2, 15, 13.4), WeatherParams { kind: "overcast".to_string(), wet_ground: 0.7, ..WeatherParams::default() })
}

/// Heavy rain (Weather FX's "heavy rain, misty"): the Rain kind at its heaviest (10.7 mm/h) with a mist, its puddles
/// broken by the rain into a sheen (`rain_on_water`).
fn heavy_rain() -> HdriParams {
    weathered(sky(43, 22.0, 200.0, 11, 22, 13.1), WeatherParams { kind: "rain".to_string(), rain: 1.0, fog: 0.25, rain_on_water: Some(true), ..WeatherParams::default() })
}

/// A misty winter morning (Weather FX's "misty winter morning"): snow on the ground and a mist over it, the sun just up
/// in the south-east, warm through the mist toward it and grey away.
fn misty_winter_morning() -> HdriParams {
    let mut p = weathered(sky(44, 3.0, 125.0, 12, 1, 7.7), WeatherParams { fog: 0.4, snow: true, ..WeatherParams::default() });
    p.sky.atmosphere.haze = 1.2;
    p
}

/// A snowy sunny day (Weather FX's "winter snowy sunny day"): fresh snow under a clear winter sky, the sun 19 degrees
/// up before noon, a few small cumulus.
fn snowy_sunny_day() -> HdriParams {
    let p = weathered(sky(45, 19.0, 160.0, 12, 22, 10.6), WeatherParams { snow: true, ..WeatherParams::default() });
    let mut p = with_layer(p, CloudGenus::Cumulus, 0.12);
    p.sky.atmosphere.haze = 0.7;
    p
}

/// After the shower: the shower that passed is a wide Cumulonimbus whose near edge stands over the viewer, 9 km off to
/// its middle and 18 km across, opposite a morning sun 15 degrees up; its dark base, 2.2 km up, fills the sky over the
/// bow as in photos of showers, its rain falls under the whole base to the ground, the wind carrying it away from the
/// sun, and the whole primary bow stands in that grey curtain from foot to foot with its secondary faint above it; the
/// sky toward the sun clear with a few cumulus, the ground still wet with calm puddles that mirror the bow (no rain falls
/// here any more). A full arc needs that: at a sun of 15 the bow's feet stand about 40 degrees to either side of the
/// antisolar point, so the rain must reach that far at its distance (round 3's storm, 9 km off and 10 km wide, held only
/// the bow's crest, and the white tower over it read nothing like the photos). Its anvil is small (an anvil reaching
/// over the viewer toward the sun read as a hairy disc).
fn after_the_shower() -> HdriParams {
    let p = weathered(sky(34, 15.0, 90.0, 4, 17, 6.71), WeatherParams { wet_ground: 0.8, ..WeatherParams::default() });
    let p = with_layer(p, CloudGenus::Cumulus, 0.1);
    let mut p = with_layer(p, CloudGenus::Cumulonimbus, 1.0);
    if let Some(layer) = p.sky.cloud_stack.as_mut().and_then(|stack| stack.layers.iter_mut().find(|l| l.genus() == Some(CloudGenus::Cumulus))) {
        layer.cumulus.get_or_insert_with(CumulusParams::default).tops_m = 2400.0;
    }
    if let Some(layer) = p.sky.cloud_stack.as_mut().and_then(|stack| stack.layers.last_mut()) {
        layer.wind_deg = Some(270.0);
        let storm = layer.cumulonimbus.get_or_insert_with(CumulonimbusParams::default);
        (storm.azimuth_deg, storm.distance_km, storm.tower_km, storm.base_m, storm.tops_m, storm.anvil, storm.rain_shaft) = (270.0, 9.0, 18.0, 2200.0, 11_000.0, 0.15, 1.0);
    }
    p.sky.atmosphere.haze = 0.8;
    p
}

/// Thunderstorm (the storm lane's goal, judged beside the cedar_bridge photograph): a storm coming in by day. The storm
/// base's separate dark cells (900 m up, 2.7 km deep, Size 9 km) hang over half the sky with blue between them, a thin
/// broken veil of Stratus at 4 km over them with soft holes, lit through it by the sky above; a Cumulonimbus 20 km off
/// in the north-north-west (its middle at 340) stands behind the storm base, its rain falling in a soft grey shaft.
/// The sun 27 degrees up in the north-west (an August afternoon at 35 S, the clock that puts it there), the air hazy
/// (1.5), the grass wet with a sheen toward the bright sky, a tree line and wooded hills before far mountains round the
/// horizon. The storm lane's last round gave its bases the light the veil passes down (1f1010e35).
fn thunderstorm() -> HdriParams {
    let mut p = sky(77, 27.0, 307.0, 8, 26, 15.1);
    p.sky.sun.latitude = -35.0;
    p.sky.atmosphere.haze = 1.5;
    p.sky.atmosphere.viewer_height_m = Some(2.0);
    p.sky.weather = Some(WeatherParams { wet_ground: 0.7, seed: 7, rain_on_water: Some(true), ..WeatherParams::default() });
    let layer = |genus: CloudGenus, seed: u32, cover: f32, wind_deg: Option<f32>| CloudLayerParams { genus: genus.as_str().to_string(), seed, cover: Some(cover), wind_deg, ..CloudLayerParams::default() };
    let base = CloudLayerParams { stormbase: Some(StormBaseParams::default()), ..layer(CloudGenus::StormBase, 1002, 0.5, Some(200.0)) };
    let storm = CloudLayerParams {
        cumulonimbus: Some(CumulonimbusParams {
            base_m: 1500.0,
            tops_m: 6000.0,
            azimuth_deg: 340.0,
            distance_km: 20.0,
            tower_km: 20.0,
            anvil: 0.0,
            anvil_m: 2500.0,
            overshoot: 0.0,
            lean_deg: 0.0,
            puffiness: 0.7,
            darkness: 0.5,
            rain_shaft: 0.5,
            mammatus: 0.0,
            density: 1.0,
        }),
        ..layer(CloudGenus::Cumulonimbus, 1000, 1.0, Some(180.0))
    };
    let veil = CloudLayerParams {
        stratus: Some(StratusParams { base_m: 4000.0, size_km: 30.0, density: 0.5, mottling: 0.5, streaks: 0.0, ragged_edges: 0.0 }),
        ..layer(CloudGenus::Stratus, 1074, 0.88, None)
    };
    p.sky.cloud_stack = Some(CloudStackParams { cover: 1.0, layers: vec![base, storm, veil], ..CloudStackParams::default() });
    p.floor = Some(FloorParams { tint: [0.55, 0.55, 0.55], dryness: 0.55, ..FloorParams::default() });
    let settings = [
        ("land", 1.0), ("size", 1.6), ("sea_d", 0.0), ("mt_h", 0.08), ("mt_w", 0.6), ("mt_rug", 0.4), ("ct_h", 0.4), ("ct_d", 0.6), ("ct_w", 0.35), ("ct_r", 0.6), ("tr_d", 0.9), ("tr_h", 0.045),
        ("tr_con", 0.0), ("tr_w", 0.8), ("pr_turb", 0.0), ("pr_crane", 0.4), ("pr_pyl", 0.3), ("pr_church", 0.2), ("pr_town", 0.7), ("pr_ind", 0.0), ("pr_fair", 0.0), ("pr_coast", 0.0), ("pr_lake", 0.0), ("pr_far", 0.0),
        ("haze", 0.15),
    ];
    p.skyline = Some(SkylineParams { on: true, seed: 21, turn_deg: 0.0, lights_by_day: 0.0, settings: settings.iter().map(|(key, value)| (key.to_string(), *value)).collect() });
    p
}

/// A Studio-mode starting point: the backdrop gradient (linear radiance) and its light list.
fn studio(seed: u32, top: [f32; 3], horizon: [f32; 3], floor: [f32; 3], horizon_softness: f32, lights: Vec<LightParams>) -> HdriParams {
    let mut p = HdriParams {
        mode: "studio".to_string(),
        seed,
        ..Default::default()
    };
    p.studio.top = top;
    p.studio.horizon = horizon;
    p.studio.floor = floor;
    p.studio.horizon_softness = horizon_softness;
    p.lights = lights;
    p
}

/// One light: its shape, placement and size in degrees, level in EV, and colour temperature.
/// Everything else starts from `LightParams::default()`.
#[allow(clippy::too_many_arguments)]
fn light(name: &str, shape: &str, azimuth_deg: f32, elevation_deg: f32, width_deg: f32, height_deg: f32, intensity_ev: f32, kelvin: f32) -> LightParams {
    LightParams {
        name: name.to_string(),
        shape: shape.to_string(),
        azimuth_deg,
        elevation_deg,
        width_deg,
        height_deg,
        intensity_ev,
        kelvin,
        ..LightParams::default()
    }
}

/// Edge and falloff: corner rounding (rect only), edge softness and the centre hotspot.
fn look(mut light: LightParams, corner: f32, softness: f32, hotspot: f32) -> LightParams {
    light.corner = corner;
    light.softness = softness;
    light.hotspot = hotspot;
    light
}

/// Marks the light the engine uses as its sun.
fn as_key(mut light: LightParams) -> LightParams {
    light.key = true;
    light
}

/// Classic portrait lighting on a dark grey set:
/// - a large key 45° to camera right and 30° up;
/// - a broad fill low on the left, 2.5 stops under the key (about 3.4:1 once its larger area is
///   counted);
/// - a narrow strip rim behind the subject.
fn three_point() -> HdriParams {
    studio(8, [0.02, 0.02, 0.022], [0.05, 0.05, 0.05], [0.03, 0.03, 0.03], 0.3, vec![
        as_key(look(light("Key", "rect", 135.0, 30.0, 40.0, 30.0, 4.0, 5600.0), 0.15, 0.3, 0.2)),
        look(light("Fill", "rect", 230.0, 15.0, 50.0, 40.0, 1.5, 5600.0), 0.25, 0.6, 0.0),
        look(light("Rim", "rect", 20.0, 25.0, 8.0, 50.0, 4.0, 6500.0), 0.1, 0.2, 0.1),
    ])
}

/// Product lighting:
/// - a big softbox overhead, tipped toward the camera;
/// - a low white bounce card in front;
/// - a thin kicker strip behind on the left for an edge highlight.
fn top_softbox() -> HdriParams {
    studio(9, [0.03, 0.03, 0.03], [0.12, 0.12, 0.12], [0.08, 0.08, 0.08], 0.25, vec![
        as_key(look(light("Top softbox", "rect", 180.0, 75.0, 70.0, 45.0, 3.5, 5500.0), 0.1, 0.35, 0.15)),
        look(light("Bounce card", "rect", 180.0, 5.0, 70.0, 15.0, -0.5, 5500.0), 0.3, 0.8, 0.0),
        look(light("Kicker", "rect", 300.0, 20.0, 6.0, 45.0, 2.5, 6500.0), 0.1, 0.2, 0.0),
    ])
}

/// Two tall strips behind the subject, 40° either side, carve both edges out of a near-black set.
/// A soft frontal fill, 5.5 stops down, keeps the face from going to black.
fn rim_pair() -> HdriParams {
    studio(10, [0.005, 0.005, 0.006], [0.015, 0.015, 0.015], [0.01, 0.01, 0.01], 0.2, vec![
        as_key(look(light("Rim left", "rect", 320.0, 15.0, 10.0, 70.0, 4.5, 6500.0), 0.1, 0.25, 0.1)),
        look(light("Rim right", "rect", 40.0, 15.0, 10.0, 70.0, 4.5, 6500.0), 0.1, 0.25, 0.1),
        look(light("Front fill", "rect", 180.0, 10.0, 40.0, 30.0, -1.0, 5600.0), 0.3, 0.8, 0.0),
    ])
}

/// A huge diffuse dome overhead and two broad side panels on a pale backdrop: the shadowless,
/// even light of a light tent or a bright cloudy day.
fn overcast_dome() -> HdriParams {
    studio(11, [0.8, 0.82, 0.85], [0.6, 0.6, 0.6], [0.2, 0.19, 0.18], 0.6, vec![
        as_key(look(light("Dome", "disc", 0.0, 85.0, 110.0, 110.0, 0.5, 7000.0), 0.0, 1.0, 0.0)),
        look(light("Side east", "rect", 90.0, 20.0, 80.0, 50.0, -1.5, 6500.0), 0.5, 1.0, 0.0),
        look(light("Side west", "rect", 270.0, 20.0, 80.0, 50.0, -2.0, 6500.0), 0.5, 1.0, 0.0),
    ])
}

/// A beauty ring light on the camera axis (the dark centre is where the lens looks through), with
/// a warm soft wash on the background behind the subject.
fn ring_light() -> HdriParams {
    let mut ring = as_key(look(light("Ring", "ring", 180.0, 0.0, 24.0, 24.0, 4.5, 5600.0), 0.0, 0.15, 0.0));
    ring.inner = 0.75;
    studio(12, [0.04, 0.04, 0.045], [0.1, 0.1, 0.1], [0.06, 0.06, 0.06], 0.2, vec![
        ring,
        look(light("Background", "rect", 0.0, 10.0, 70.0, 30.0, -0.5, 3200.0), 0.2, 0.9, 0.0),
    ])
}

/// Product photography for small metal and plastic objects on a table: a dark set keeps
/// gaps between the lights dark, so metal reflects both bright shapes and dark breaks.
/// - "Key": a broad softbox 70° beside the camera and 52° up models plastic faces and gives
///   metal a broad, bright reflection;
/// - "Overhead scrim": flat tops mirror the far side at the camera's elevation, a top-down
///   view mirrors the zenith; the cloth's glow is graded, so a wide flat shield shows a
///   gradient, not a flat white;
/// - "Strip left" and "Strip right": tall, low strips about 100° either side of the camera
///   draw edge lines down cans, pins and lead flanks;
/// - "Bounce card": a dim, broad card low in front lifts plastic faces and gives metal a
///   soft frontal reflection without filling the dark gaps.
fn product_table() -> HdriParams {
    from_studio_scene(makepad_hdri_studio::presets::product_table())
}

fn from_studio_scene(p: makepad_hdri_studio::StudioSceneParams) -> HdriParams {
    let lights = p.lights.into_iter().map(|l| LightParams {
        enabled: l.enabled, name: l.name, shape: l.shape.as_str().into(),
        corner: l.corner, inner: l.inner, azimuth_deg: l.azimuth_deg, elevation_deg: l.elevation_deg,
        width_deg: l.width_deg, height_deg: l.height_deg, roll_deg: l.roll_deg, softness: l.softness, hotspot: l.hotspot,
        intensity_ev: l.intensity_ev, kelvin: l.kelvin, tint: l.tint, blend: l.blend.as_str().into(),
        key: l.key, rgb: l.rgb, scrim: l.scrim, ..Default::default()
    }).collect();
    let mut scene = studio(p.seed, p.studio.top, p.studio.horizon, p.studio.floor, p.studio.horizon_softness, lights);
    scene.intensity_ev = p.intensity_ev;
    scene.rotation_deg = p.rotation_deg;
    scene.white_balance_k = p.white_balance_k;
    scene
}

/// A studio in a room: the gradient stays as it was (the room replaces it), the lights stand in it.
fn in_room(seed: u32, room: RoomParams, lights: Vec<LightParams>) -> HdriParams {
    let mut p = studio(seed, [0.05; 3], [0.2; 3], [0.1; 3], 0.2, lights);
    p.studio.room = Some(room);
    p
}

/// One studio light of `kind` (`apply_template`) at its place and level.
fn kit(name: &str, kind: ModifierKind, azimuth_deg: f32, elevation_deg: f32, intensity_ev: f32) -> LightParams {
    let mut light = LightParams { name: name.to_string(), azimuth_deg, elevation_deg, ..LightParams::default() };
    apply_template(&mut light, kind);
    light.intensity_ev = intensity_ev;
    light
}

fn sized(mut light: LightParams, width_deg: f32, height_deg: f32) -> LightParams {
    light.width_deg = width_deg;
    light.height_deg = height_deg;
    light
}

fn warmth(mut light: LightParams, kelvin: f32) -> LightParams {
    light.kelvin = kelvin;
    light
}

/// A white cyc rounded into every wall and the corners, under a dark ceiling: an octabox key, a
/// softbox fill on the other side and a strip behind the camera (white_studio, kontrast).
fn white_cyc() -> HdriParams {
    let room = RoomParams {
        width_m: 12.0,
        depth_m: 11.0,
        height_m: 5.5,
        cove_m: 1.8,
        cove_walls: "all".to_string(),
        floor: [0.78; 3],
        wall: [0.8; 3],
        ceiling: [0.05; 3],
        floor_gloss: 0.1,
        floor_roughness: 0.5,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    in_room(13, room, vec![
        as_key(warmth(kit("Octabox", ModifierKind::Octabox, 35.0, 14.0, 5.5), 6000.0)),
        warmth(kit("Softbox", ModifierKind::Softbox, 300.0, 12.0, 4.0), 6000.0),
        warmth(kit("Strip", ModifierKind::Strip, 200.0, 6.0, 4.5), 6000.0),
    ])
}

/// A small studio hung in black drapes round a white cyc floor and back wall, a pipe grid under
/// the ceiling: two bare fresnels either side of the set and a beauty dish hung high (studio_small).
fn small_dark_studio() -> HdriParams {
    let room = RoomParams {
        width_m: 6.5,
        depth_m: 6.0,
        height_m: 3.4,
        camera_height_m: 1.5,
        offset_z: 0.1,
        cove_m: 1.0,
        cove_walls: "back".to_string(),
        floor: [0.8; 3],
        wall: [0.025, 0.025, 0.03],
        ceiling: [0.04, 0.04, 0.045],
        floor_gloss: 0.15,
        floor_roughness: 0.35,
        ceiling_grid: true,
        grid_spacing_m: 1.2,
        floor_material: Some("epoxy".to_string()),
        wear: Some(0.15),
        ..RoomParams::default()
    };
    in_room(14, room, vec![
        as_key(warmth(kit("Fresnel left", ModifierKind::Fresnel, 320.0, 4.0, 10.0), 5600.0)),
        warmth(kit("Fresnel right", ModifierKind::Fresnel, 40.0, 4.0, 10.0), 5600.0),
        kit("Beauty dish", ModifierKind::BeautyDish, 120.0, 38.0, 7.5),
    ])
}

/// A wooden studio with a grey vinyl floor and a truss under its ceiling, daylight through a row
/// of windows behind the camera: a softbox and a strip on stands (wooden_studio, ferndale).
fn wooden_daylight() -> HdriParams {
    let room = RoomParams {
        width_m: 11.0,
        depth_m: 9.0,
        height_m: 4.2,
        cove_m: 1.5,
        cove_walls: "back".to_string(),
        floor: [0.17, 0.17, 0.19],
        wall: [0.5, 0.31, 0.16],
        ceiling: [0.55, 0.36, 0.2],
        floor_gloss: 0.35,
        floor_roughness: 0.25,
        ceiling_grid: true,
        grid_spacing_m: 2.0,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("planks".to_string()),
        wear: Some(0.2),
        ..RoomParams::default()
    };
    let mut windows = sized(kit("Windows", ModifierKind::Window, 180.0, 8.0, 0.0), 70.0, 40.0);
    windows.gobo = Some(GoboParams { kind: "window".to_string(), panes_x: 6, panes_y: 3, fill_sky: true, ..GoboParams::default() });
    let mut p = in_room(15, room, vec![
        as_key(sized(kit("Softbox", ModifierKind::Softbox, 30.0, 8.0, 5.0), 22.0, 30.0)),
        kit("Strip", ModifierKind::Strip, 300.0, 8.0, 4.5),
        windows,
    ]);
    // The sky the windows look out at.
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 30.0;
    p.sky.sun.azimuth_deg = 200.0;
    p.sky.clouds.coverage = 0.4;
    p
}

/// A dark set on a glossy wooden floor: a zigzag of neon running from red to blue, a window
/// through half-shut blinds and a warm softbox (neon_photostudio).
fn neon_studio() -> HdriParams {
    let room = RoomParams {
        width_m: 9.0,
        depth_m: 8.0,
        height_m: 4.0,
        camera_height_m: 1.5,
        floor: [0.22, 0.09, 0.035],
        wall: [0.04, 0.04, 0.045],
        ceiling: [0.6, 0.6, 0.58],
        floor_gloss: 0.9,
        floor_roughness: 0.08,
        stands: false,
        floor_material: Some("planks".to_string()),
        wear: Some(0.2),
        ..RoomParams::default()
    };
    let neon = LightParams {
        name: "Neon".to_string(),
        shape: "stroke".to_string(),
        azimuth_deg: 0.0,
        elevation_deg: 8.0,
        softness: 0.3,
        intensity_ev: 5.5,
        // Neon's own saturated red and argon blue (the tube clips white at
        // the room's exposure, its glow keeps the colour), and a little glow
        // round it (owner, 2026-11-07).
        rgb: Some([1.0, 0.012, 0.02]),
        stroke: Some(StrokeParams {
            points: vec![[350.0, 0.0], [354.0, 22.0], [358.0, 2.0], [2.0, 20.0], [6.0, 0.0], [10.0, 24.0], [14.0, 4.0]],
            curviness: 0.0,
            width_deg: 0.8,
            closed: false,
            profile: Vec::new(),
            end_kelvin: None,
            end_rgb: Some([0.04, 0.1, 1.0]),
        }),
        glow: Some(GlowParams { strength: 0.1, reach_deg: 0.6 }),
        ..LightParams::default()
    };
    let mut window = sized(kit("Window", ModifierKind::Window, 75.0, 10.0, 0.5), 34.0, 34.0);
    window.gobo = Some(GoboParams { kind: "blinds".to_string(), slats: 18, tilt_deg: 40.0, fill_sky: true, ..GoboParams::default() });
    let mut p = in_room(16, room, vec![neon, window, as_key(warmth(kit("Softbox", ModifierKind::Softbox, 300.0, 12.0, 2.5), 4500.0))]);
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 20.0;
    p.sky.sun.azimuth_deg = 100.0;
    p.sky.clouds.coverage = 0.8;
    p
}

/// A grey cyc on the back wall: a big white shoot-through umbrella, a silver umbrella beside it
/// and a strip behind the camera (studio_kominka).
fn umbrella_cyc() -> HdriParams {
    let room = RoomParams {
        width_m: 10.0,
        depth_m: 12.0,
        height_m: 4.6,
        offset_z: 0.15,
        cove_m: 1.6,
        cove_walls: "back".to_string(),
        floor: [0.62, 0.62, 0.64],
        wall: [0.64, 0.64, 0.66],
        ceiling: [0.6, 0.6, 0.62],
        floor_gloss: 0.05,
        floor_roughness: 0.6,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.15),
        ..RoomParams::default()
    };
    in_room(17, room, vec![
        as_key(sized(kit("Umbrella", ModifierKind::Umbrella, 40.0, 16.0, 5.0), 34.0, 34.0)),
        sized(kit("Silver umbrella", ModifierKind::SilverUmbrella, 75.0, 18.0, 4.0), 22.0, 22.0),
        kit("Strip", ModifierKind::Strip, 300.0, 6.0, 3.0),
    ])
}

/// An automotive photo studio: a white cyc rounded into every wall under a dark ceiling, a scrim
/// as long as the car hung over it (the long highlight down a bonnet and roof), a tall strip
/// low on either side for the flanks, a large softbox behind the camera for the front and the
/// cyc, and a light grey floor with some sheen.
fn car_studio() -> HdriParams {
    let room = RoomParams {
        width_m: 14.0,
        depth_m: 16.0,
        height_m: 6.0,
        cove_m: 2.0,
        cove_walls: "all".to_string(),
        floor: [0.7; 3],
        wall: [0.9; 3],
        ceiling: [0.03; 3],
        floor_gloss: 0.3,
        floor_roughness: 0.35,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    let overhead = LightParams {
        name: "Overhead scrim".to_string(),
        shape: "scrim".to_string(),
        azimuth_deg: 0.0,
        elevation_deg: 70.0,
        width_deg: 80.0,
        height_deg: 45.0,
        intensity_ev: 5.5,
        kelvin: 6500.0,
        scrim: Some(ScrimParams { source_size: 0.8, frame: 0.02 }),
        ..LightParams::default()
    };
    in_room(18, room, vec![
        as_key(overhead),
        warmth(sized(kit("Strip left", ModifierKind::Strip, 270.0, 15.0, 7.0), 8.0, 50.0), 6500.0),
        warmth(sized(kit("Strip right", ModifierKind::Strip, 90.0, 15.0, 7.0), 8.0, 50.0), 6500.0),
        warmth(sized(kit("Softbox behind", ModifierKind::Softbox, 180.0, 20.0, 7.0), 60.0, 30.0), 6500.0),
    ])
}

/// A modern car showroom (the detailing studios' hexagon ceilings): a hall in dark greys whose
/// ceiling over the car is a honeycomb of LED tubes in a frame, its joints dark connectors, so a
/// body and its glass mirror the grid; upright LED bars down the west wall and across the back;
/// a glass wall of daylight down the east side; and a dark polished floor that mirrors it all.
fn car_showroom() -> HdriParams {
    let room = RoomParams {
        width_m: 16.0,
        depth_m: 24.0,
        height_m: 4.8,
        floor: [0.03, 0.03, 0.033],
        wall: [0.4, 0.4, 0.41],
        ceiling: [0.3, 0.3, 0.31],
        floor_gloss: 0.9,
        floor_roughness: 0.02,
        stands: false,
        floor_material: Some("polished_concrete".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    let (camera, half_x, half_z) = (room.camera_height_m, 0.5 * room.width_m, 0.5 * room.depth_m);
    let honeycomb = PatternParams {
        cell_m: 0.9,
        tube_m: 0.06,
        rows: 12,
        columns: 11,
        mount_dim: 1.0,
        corner_dim: 1.0,
        ..PatternParams::default()
    };
    // (a little north of straight up: a face right overhead would sit on the pole of its frame)
    let over = [0.0, room.height_m - camera - 0.15, -0.3];
    let border = on_ceiling(pattern_light("Ceiling frame", frame_around(&honeycomb, 0.15), 7.0), over);
    let mut ceiling = on_ceiling(pattern_light("Hexagon ceiling", honeycomb, 7.0), over);
    ceiling.key = true;
    let bars = PatternParams {
        source: "bars".to_string(),
        cell_m: 3.0,
        tube_m: 0.06,
        rows: 1,
        columns: 18,
        gap_m: 0.95,
        mount_dim: 1.0,
        corner_dim: 1.0,
        ..PatternParams::default()
    };
    let west = on_wall(pattern_light("West wall bars", bars.clone(), 6.5), [0.05 - half_x, 2.1 - camera, 0.0]);
    let back = on_wall(pattern_light("Back wall bars", PatternParams { columns: 12, ..bars }, 6.5), [0.0, 2.1 - camera, 0.05 - half_z]);
    let mut glass = kit("Glass wall", ModifierKind::Window, 90.0, 0.0, 2.0);
    glass.gobo = Some(GoboParams { kind: "window".to_string(), panes_x: 8, panes_y: 2, fill_sky: true, ..GoboParams::default() });
    glass.space = Some(SpaceParams { width_m: 20.0, height_m: 3.8, beam: template_beam(ModifierKind::Window), ..SpaceParams::default() });
    let glass = on_wall(glass, [half_x - 0.05, 2.0 - camera, 0.0]);
    let mut p = in_room(19, room, vec![ceiling, border, west, back, glass]);
    // The day outside the glass.
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 35.0;
    p.sky.sun.azimuth_deg = 120.0;
    p.sky.clouds.coverage = 0.3;
    p
}

/// A car detailing studio: a light grey cyc rounded into every wall under a mid grey ceiling, a
/// large honeycomb of LED tubes hung over the car in a rectangular border (the highlights over a
/// roof, bonnet and glass), a smaller honeycomb on the back wall, rows of upright LED bars on the
/// other three walls (a car's flanks see lights whichever way it stands), and a mid grey satin
/// floor that mirrors them softly.
fn hexagon_studio() -> HdriParams {
    let room = RoomParams {
        width_m: 10.0,
        depth_m: 12.0,
        height_m: 4.2,
        cove_m: 0.5,
        cove_walls: "all".to_string(),
        floor: [0.3, 0.3, 0.31],
        wall: [0.85, 0.85, 0.87],
        ceiling: [0.45; 3],
        floor_gloss: 0.45,
        floor_roughness: 0.12,
        stands: false,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    // Hung 15 cm under the ceiling, a little north of straight overhead (off the pole of its frame).
    let above = room.height_m - room.camera_height_m - 0.15;
    let honeycomb = PatternParams { cell_m: 1.2, tube_m: 0.05, rows: 5, columns: 9, corner_dim: 1.0, ..PatternParams::default() };
    let [w, h] = lattice_m(&honeycomb);
    // One frame round the honeycomb, its tubes on the honeycomb's outer edges (frames without a
    // gap: one frame).
    let border_cell = 0.1;
    let border = PatternParams {
        source: "frames".to_string(),
        cell_m: border_cell,
        tube_m: honeycomb.tube_m,
        columns: (w / border_cell).round() as u32,
        rows: (h / border_cell).round() as u32,
        gap_m: 0.0,
        corner_dim: 1.0,
        ..PatternParams::default()
    };
    let wall_honeycomb = PatternParams { cell_m: 0.75, tube_m: 0.04, rows: 3, columns: 11, corner_dim: 1.0, ..PatternParams::default() };
    // Upright bars from knee height to above the doors, low enough for a car's flanks to mirror,
    // wide enough to read in them from across the room, and along most of each wall, so a car
    // turned any way finds them in its flanks.
    let bars = PatternParams { source: "bars".to_string(), cell_m: 2.2, tube_m: 0.1, rows: 1, columns: 11, gap_m: 0.8, ..PatternParams::default() };
    let side_bars = PatternParams { columns: 13, ..bars.clone() };
    // On the walls, 2 cm off them.
    let side = 0.5 * room.width_m - 0.02;
    let back = 0.5 * room.depth_m - 0.02;
    let mut ceiling = flat_pattern("Hexagon ceiling", honeycomb, [0.0, above, -0.2], true, 8.0);
    ceiling.key = true;
    in_room(20, room, vec![
        ceiling,
        flat_pattern("Hexagon border", border, [0.0, above, -0.2], true, 8.0),
        flat_pattern("Hexagon wall", wall_honeycomb, [0.0, 0.7, -back], false, 7.5),
        flat_pattern("Bars east", side_bars.clone(), [side, 0.1, 0.0], false, 7.0),
        flat_pattern("Bars west", side_bars, [-side, 0.1, 0.0], false, 7.0),
        flat_pattern("Bars south", bars, [0.0, 0.1, back], false, 7.0),
    ])
}

/// A pattern light whose face lies flat at `centre_m` (metres from the camera: x east, y up, z
/// south), at the pattern's natural size: facing straight down when `down`, else upright and
/// facing the camera across the level, which lies flat on a wall when the face's middle is
/// straight out from the camera along the wall's normal (x 0 on the north and south walls, z 0 on
/// the east and west). Either way the face, which starts out facing the camera, is pitched by its
/// middle's elevation. LED tubes at 6500 K, without a stand.
fn flat_pattern(name: &str, pattern: PatternParams, centre_m: [f32; 3], down: bool, intensity_ev: f32) -> LightParams {
    let [x, y, z] = centre_m;
    let elevation_deg = y.atan2(x.hypot(z)).to_degrees();
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev,
        kelvin: 6500.0,
        stand: Some(false),
        pattern: Some(pattern),
        space: Some(SpaceParams {
            position_m: centre_m,
            pitch_deg: if down { elevation_deg - 90.0 } else { elevation_deg },
            ..SpaceParams::default()
        }),
        ..LightParams::default()
    };
    fit_face(&mut light);
    follow_face(&mut light);
    light
}

/// A road tunnel, 60 m of it, 11 m wide and 6.5 m high, with the camera at a car's height on the
/// middle line of a two-lane road, as on a road closed for a shoot: dark asphalt with white edge
/// lines and dashes, a raised walk either side, light tiled walls under a dark sooty ceiling, a row
/// of white LED fittings along the ceiling over each edge of the road, tilted a little toward the
/// road, a green emergency exit sign on each wall, and both ends open on a bright day, far brighter
/// than the tunnel, as a real one is by day. The rows run the tunnel's length, so their fittings
/// close up and shrink toward each mouth and lie as dotted streaks of light along a car's flanks,
/// shoulders and glass.
///
/// A hybrid (2026-11-05): both ends and the floor stand open, so the tunnel stands on the scene's
/// ground, a two-lane Road (the ground's own, running on out of both mouths) with the tunnel's
/// concrete beside it, and the outside is the scene's outdoor one. A steel guardrail runs along both
/// edges of the road, through the tunnel and on out of both mouths. The walls' cast panels are not
/// all true: about one in four sits a few millimetres back or proud, leans or stands a touch askew.
fn road_tunnel() -> HdriParams {
    let (width, height, lane) = (11.0, 6.5, 3.75);
    let room = RoomParams {
        width_m: width,
        depth_m: 60.0,
        height_m: height,
        camera_height_m: 1.2,
        floor: [0.32, 0.32, 0.31],
        wall: [0.52, 0.54, 0.56],
        ceiling: [0.06, 0.06, 0.06],
        floor_gloss: 0.1,
        floor_roughness: 0.5,
        stands: false,
        sides: Some(RoomSides { north: true, south: true, floor: true, ..RoomSides::default() }),
        wall_material: Some("form_concrete".to_string()),
        ceiling_material: Some("form_concrete".to_string()),
        wear: Some(0.5),
        uneven_panels: Some(1.0),
        ..RoomParams::default()
    };
    let mut ground = road_ground(lane, "room", room.floor);
    ground.guardrail = Some("both".to_string());
    // From the camera: the rows over the road's edges, 0.3 m under the ceiling.
    let y = height - room.camera_height_m - 0.3;
    let west = tunnel_lights("Lights west", [-lane, y, 0.0], 1.0);
    let mut east = tunnel_lights("Lights east", [lane, y, 0.0], -1.0);
    east.key = true;
    let mut p = in_room(20, room, [west, east].into_iter().chain(tunnel_exit_signs(width)).collect());
    p.floor = Some(ground);
    // The day outside both mouths: the sun high in the south-southeast.
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 40.0;
    p.sky.sun.azimuth_deg = 160.0;
    p.sky.clouds.coverage = 0.3;
    p
}

/// A bridge seen from under it (2026-11-05): a very short tunnel, 12 m of grey concrete deck 5.5 m
/// over a two-lane country road, 16 m between its abutments, the camera at a car's height on the
/// road's middle line. Both ends and the floor stand open: the ground's road runs on out of both
/// sides of the bridge, grass beside it, under the scene's own day (a high sun, a few clouds). Two
/// short rows of LED fittings under the deck over the road's edges (the east one the key), dim
/// against the day through its ends and off the road.
fn bridge() -> HdriParams {
    let room = RoomParams {
        width_m: 16.0,
        depth_m: 12.0,
        height_m: 5.5,
        camera_height_m: 1.2,
        floor: [0.32, 0.32, 0.31],
        wall: [0.42, 0.41, 0.39],
        ceiling: [0.30, 0.30, 0.29],
        floor_gloss: 0.05,
        floor_roughness: 0.6,
        stands: false,
        sides: Some(RoomSides { north: true, south: true, floor: true, ..RoomSides::default() }),
        wall_material: Some("form_concrete".to_string()),
        ceiling_material: Some("form_concrete".to_string()),
        wear: Some(0.4),
        ..RoomParams::default()
    };
    let ground = road_ground(3.5, "grass", room.floor);
    // Two short rows under the deck over the road's edges, as the tunnel's (straight over the camera a row lay at the
    // map's pole, where its texels sample it worst).
    let y = room.height_m - room.camera_height_m - 0.2;
    let mut west = lights_row("Underpass lights west", [-3.5, y, 0.0], 1.0, 10.0);
    let mut east = lights_row("Underpass lights east", [3.5, y, 0.0], -1.0, 10.0);
    (west.intensity_ev, east.intensity_ev) = (3.5, 3.5);
    east.key = true;
    let mut p = in_room(21, room, vec![west, east]);
    p.floor = Some(ground);
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 45.0;
    p.sky.sun.azimuth_deg = 200.0;
    p.sky.clouds.coverage = 0.35;
    p
}

/// The Bridge after dark (2026-11-07): the same underpass under a moonlit night, the sun 25
/// degrees under the west-northwest horizon and a bright moon low in the east-southeast, the
/// road bending to the right 40 m past the north mouth (a 120 m radius), and a steel guardrail along both
/// edges of the road, under the bridge and on along the bend. The bridge's own rows under the deck stand at
/// 6.5 EV in the map (dim against the day in the Bridge), set to -3.5 EV since a room's lamps are lifted by
/// the night's adaptation (`night::adaptation_ev`, 10 EV with the sun 25 degrees down).
fn bridge_at_night() -> HdriParams {
    by_night(bridge())
}

/// A bridge by day (`bridge`, `arch_bridge`) after dark, as `bridge_at_night` says: its rows set where the night's
/// adaptation lifts them to, the sun under the horizon, a bright moon low in the east-southeast, the road bending
/// right past the north mouth with street lamps along it, and the guardrail along both edges.
fn by_night(mut p: HdriParams) -> HdriParams {
    for light in &mut p.lights {
        light.intensity_ev = -3.5;
    }
    p.sky.sun.elevation_deg = -25.0;
    p.sky.sun.azimuth_deg = 285.0;
    p.sky.clouds.coverage = 0.15;
    let night = &mut p.sky.night;
    night.moon = true;
    night.moon_elevation_deg = 25.0;
    night.moon_azimuth_deg = 110.0;
    night.moon_size_deg = 0.52;
    night.moon_brightness = 1.5;
    night.stars = 0.35;
    night.star_brightness = 0.8;
    night.glow_strength = 0.8;
    if let Some(ground) = p.floor.as_mut() {
        ground.curve = Some("right".to_string());
        ground.curve_radius_m = Some(120.0);
        ground.curve_start_m = Some(40.0);
        ground.guardrail = Some("both".to_string());
    }
    p
}

/// A tunnel's two exit signs over the refuge doors (`road_tunnel`, `round_tunnel`), on the walls of a tunnel `width`
/// wide, their faces a box's depth off them.
fn tunnel_exit_signs(width: f32) -> [LightParams; 2] {
    let (west_wall, east_wall) = (0.06 - 0.5 * width, 0.5 * width - 0.06);
    let here = PatternSvg::new(exit_svg(false));
    [
        exit_sign("Exit sign west", [west_wall, 1.3, -18.0], vec3f(1.0, 0.0, 0.0), &here),
        exit_sign("Exit sign east", [east_wall, 1.3, 14.0], vec3f(-1.0, 0.0, 0.0), &here),
    ]
}

/// Two rows of linear fittings (`fittings_row`: each `fitting`'s diffuser length, width and gap to the next) `length_m`
/// long along an arched room's vault (`section`) over `x` metres either side of its middle, the camera `camera_m`
/// over the floor: each fitting's face `standoff_m` in from the lining along its normal there and turned `turn` of the
/// way from facing straight down to facing along that normal (1: across the tube, its housing against the curve; less:
/// more down, so its light falls on the lining under it). West row first; the east one is the key.
#[allow(clippy::too_many_arguments)]
fn vault_rows(names: [&str; 2], section: &crate::arch::ArchSection, x: f32, camera_m: f32, standoff_m: f32, length_m: f32, fitting: (f32, f32, f32), turn: f32) -> [LightParams; 2] {
    use makepad_draw::vec2f;
    let row = |name: &str, x: f32| {
        let on = vec2f(x, section.roof(x));
        let n = section.normal_at(on);
        let at = [on.x + n.x * standoff_m, on.y + n.y * standoff_m - camera_m, 0.0];
        fittings_row(name, at, (n.x.signum(), turn * n.x.abs().atan2(-n.y)), length_m, fitting)
    };
    let mut east = row(names[1], x);
    east.key = true;
    [row(names[0], -x), east]
}

/// A round tunnel (2026-11-29; his words of 2026-11-14 on the arched room: "we kunnen ook nog een ronde brug en tunnel
/// toevoegen op deze manier"): the Road tunnel's 60 m of two-lane road under an arched lining in place of its box. An
/// arched room (`RoomArch`) 11 m across, its vault nearly a half circle (crown 7.8 m) on 2.35 m walls, as a mined
/// tunnel's horseshoe; both ends and the floor stand open on the scene's Road (its own, on out of both mouths) with
/// the guardrail along both edges. The lining is cast concrete, light low on the walls, sootier up the vault, its
/// panels running round the arc, about one in four out of true. Two rows of the tunnel's lights follow the vault over
/// the lanes, each fitting against the lining and turned across the tube (`vault_rows`), the exit signs stand
/// on the walls, and both mouths open on the Road tunnel's bright day.
fn round_tunnel() -> HdriParams {
    use super::RoomArch;
    let (width, wall, crown, lane, camera) = (11.0, 2.35, 7.8, 3.75, 1.2);
    let room = RoomParams {
        width_m: width,
        depth_m: 60.0,
        height_m: crown,
        camera_height_m: camera,
        floor: [0.32, 0.32, 0.31],
        wall: [0.52, 0.54, 0.56],
        ceiling: [0.12, 0.12, 0.12],
        floor_gloss: 0.1,
        floor_roughness: 0.5,
        stands: false,
        sides: Some(RoomSides { north: true, south: true, floor: true, ..RoomSides::default() }),
        wall_material: Some("form_concrete".to_string()),
        ceiling_material: Some("form_concrete".to_string()),
        wear: Some(0.5),
        uneven_panels: Some(1.0),
        arch: Some(RoomArch { wall_m: wall, ..RoomArch::default() }),
        ..RoomParams::default()
    };
    let mut ground = road_ground(lane, "room", room.floor);
    ground.guardrail = Some("both".to_string());
    let section = crate::arch::ArchSection::new(width, wall, crown);
    // (over the lanes' middles, where the vault's normal stands about as far off the vertical as the Road tunnel's
    // fittings are tilted: they light the road, the vault over them falls dark as a real tunnel's does)
    let rows = vault_rows(["Lights west", "Lights east"], &section, 0.6 * lane, camera, 0.3, 58.0, TUNNEL_FITTING, 1.0);
    let mut p = in_room(30, room, rows.into_iter().chain(tunnel_exit_signs(width)).collect());
    p.floor = Some(ground);
    // the Road tunnel's day outside both mouths: the sun high in the south-southeast
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 40.0;
    p.sky.sun.azimuth_deg = 160.0;
    p.sky.clouds.coverage = 0.3;
    p
}

/// An arch bridge seen from under it (2026-11-29; his words of 2026-11-14 on the arched room: "we kunnen ook nog een
/// ronde brug en tunnel toevoegen op deze manier"): a brick barrel vault 18 m deep over the Bridge's two-lane country
/// road, a segmental arch 12 m across springing from 2 m brick abutments, its crown 5 m over the road (an arched room,
/// `RoomArch`), the camera at a car's height on the road's middle line. Both ends and the floor stand open: the
/// ground's road runs on out of both sides, grass beside it, under the Bridge's day (a high sun, a few clouds). Two
/// rows of the underpass's fittings, one every 4 m, along the barrel's haunches over the road's edges (`vault_rows`;
/// the east one the key), dim against the day.
fn arch_bridge() -> HdriParams {
    use super::RoomArch;
    let (width, wall, crown, lane, camera) = (12.0, 2.0, 5.0, 3.5, 1.2);
    let room = RoomParams {
        width_m: width,
        // (as deep as a railway embankment's arch: birbeck_street_underpass's two mouths, seen from inside it, are 57
        // and 80 degrees across, which puts them 0.9 and 0.6 of its span away, a barrel 1.5 spans long; 18 m at this
        // span. At 8 m the barrel was a band between two mouths that filled the view.)
        depth_m: 18.0,
        height_m: crown,
        camera_height_m: camera,
        floor: [0.32, 0.32, 0.31],
        wall: [0.36, 0.21, 0.15],
        ceiling: [0.3, 0.19, 0.14],
        floor_gloss: 0.05,
        floor_roughness: 0.6,
        stands: false,
        sides: Some(RoomSides { north: true, south: true, floor: true, ..RoomSides::default() }),
        wall_material: Some("brick".to_string()),
        ceiling_material: Some("brick".to_string()),
        // (an old barrel's wear: soot, leaks, lime bloom, washed joints, spalls; `room_material::barrel_brick`, where
        // a room's brick would keep remnants of plaster instead)
        wear: Some(0.6),
        arch: Some(RoomArch { wall_m: wall, ..RoomArch::default() }),
        ..RoomParams::default()
    };
    let ground = road_ground(lane, "grass", room.floor);
    let section = crate::arch::ArchSection::new(width, wall, crown);
    // (the length of the barrel less a metre at each mouth, a fitting every 4 m as birbeck's: lit along its length by
    // night, its light falling off on the brick between them; each face along the lining's normal, its housing against
    // the curve: turned further down, 0.4 of the way, the crown 3.5 m across lay behind the faces' plane and fell
    // black by night)
    let mut rows = vault_rows(["Underpass lights west", "Underpass lights east"], &section, lane, camera, 0.2, 16.0, ARCH_FITTING, 1.0);
    for row in &mut rows {
        row.intensity_ev = 3.5;
    }
    let mut p = in_room(31, room, rows.into());
    p.floor = Some(ground);
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 45.0;
    p.sky.sun.azimuth_deg = 200.0;
    p.sky.clouds.coverage = 0.35;
    p
}

/// The Arch bridge after dark (2026-11-29): the Bridge at night's night (`by_night`) under the brick arch.
fn arch_bridge_at_night() -> HdriParams {
    by_night(arch_bridge())
}

/// A hangar's round high-bays' beam (`SpaceParams::beam`): half power 56 degrees off the axis (k 1.19), a wide
/// reflector's, as a hall lit evenly is (round 5, M1): with the layout below the floor's uniformity (minimum over mean)
/// over its working area (the floor 2 m in from the walls) is 0.57, where round 4's narrow cones (half power 18
/// degrees) left a dark floor between their pools and the last 12 m unlit.
const HIGH_BAY_BEAM: f32 = 0.4;
/// How many rows of high-bays a hangar's width holds (round 5, M1): rows from the hall's own section, a third of the
/// width apart and half that from the walls, so the spacing across (9.3 m in the 28 m hall) stays within 1.5 times
/// the mounting height (about 7 to 8.4 m), as a hall's lighting is laid out.
const HIGH_BAY_ROWS: usize = 3;
/// How far in from each end wall a hangar's end high-bays hang (one at each end of every row, behind the door's head
/// girder and before the closed end; no rib stands there, so each hangs on a drop pipe from the vault), metres: with
/// the rows' first and last ribs 6 m from the ends, the floor by the open door and in the closed end's corners fell to
/// a fifth of the mean (U0 0.29 over the floor 2 m in from the walls, measured on a matte floor at 2048); these bring
/// it to a maintenance hangar's (U0 0.57).
const HIGH_BAY_END_M: f32 = 1.5;
/// A hangar's high-bays' bloom (`LightParams::glow`, read by a round fitting's face, pattern.rs `RoundFaces`): a
/// little halo round each lamp, three thousandths of its light within about half a degree. The lamp is some 10^5
/// times the map's median: a tenth (0.1) laid a clipped halo three texels round it at a photograph's exposure, and a
/// hundredth (0.01) still a clipped glow two thirds as wide as the bell's mouth (about 2500 times the median between
/// the lamp and the reflector's lit wall), where a night photograph's fitting shows a small bright source with a soft
/// glow round it (Commons ER-2 in hangar night); at 0.003 the clipped part stays round the lamp.
const HIGH_BAY_GLOW: GlowParams = GlowParams { strength: 0.003, reach_deg: 0.1 };
/// A hangar's high-bay as a pattern's bar (`fittings_row`): its lamp's lit face a disc HIGH_BAY_FACE_M across (the
/// reflector seen from under it, pattern.rs `round_emit`, in a bell 0.55 m across its rim: DOME_RIM_TUBES), its bar
/// twice that long so the tube's clamp (at most half the bar) holds it, and the gap to the next one at its row's pitch.
const HIGH_BAY_FACE_M: f32 = 0.44;
const HIGH_BAY_BAR_M: f32 = 2.0 * HIGH_BAY_FACE_M + 0.02;
/// What a hangar's high-bay's light is set over its face's (EV), so each lamp puts out what round 3's did (about
/// 22 klm, a 250 W metal halide's): the face's emission over its disc is 0.095 m^2 at the light's 1 (`round_emit`),
/// where round 3's 0.51 x 0.17 m opening (0.08 m^2) was lit only along the middle of its 0.34 m line (an LED tube's end
/// caps keep a tenth over 0.75 of a tube from each end, pattern.rs LED_CAP_*): about 0.021 m^2, -2.2 EV; and a face's
/// flux is 2 / (k + 2) of a diffuse one's (Room::with_lights), so the wide beam (k 1.19) puts out 5.08 times what
/// round 4's narrow one (k 14.2) did from the same face: 2.34 EV less keeps the lamp's light.
const HIGH_BAY_FACE_EV: f32 = -2.2 - 2.344;
/// How far a hangar's high-bay's light (the bell's mouth) hangs under the vault over it, 4.5 m from the middle: its
/// rib's inner chord 1.48 m down, a stem of 0.44 m from it (his: about four fifths of the bell's width) and the bell
/// 0.48 m tall (pattern.rs DOME_HEIGHT). The stem hangs from the rib only where the bell stands under one (within
/// room.rs RIB_SLAB of it along the hall: `Steel::rib_over`) and its top under the chord (this drop at least the
/// chord's 1.48 m and the bell's 0.48): else its drop pipe runs up to the vault as a box room's fitting's does.
const HIGH_BAY_DROP_M: f32 = 2.4;
/// A hangar's high-bays' enamelled bells outside (`PatternParams::housing_color`): his ochre, measured at 4x beside
/// their white enamel inside under the same light (r/g 1.5 and b/g 0.56 of the enamel's, as light as it).
const HIGH_BAY_OCHRE: [f32; 3] = [0.6, 0.4, 0.22];

/// A hangar by day (2026-11-16), after the owner's hangar_interior: an arched steel hangar 28 m across and 42 m long,
/// a low vault (crown 10.5 m) on 7.8 m walls (`RoomArch`), the camera at a person's height 11.5 m in from the door.
/// Deep pale cream lattice arches every 6 m (1.2 m deep over the vault, lattice columns up the walls, a deep haunch at
/// each springing) carry lattice ties along the crown and both eaves, fly braces up to every other purlin with struts
/// along the hall at their feet, and a column in the middle of every wall bay; rust-brown purlins run along the vault
/// under grey-beige corrugated steel (girts along the walls), warm milky skylights stand in every other bay each side,
/// staggered, and the north end is nearly all door: a 24 x 6.6 m opening under a lattice head girder between two jamb
/// columns, its sliding leaves stacked either side against the end, the end clad over it. It stands on its apron (the
/// scene's ground: a plaza's concrete slabs) and looks out under a bright day to a tree line and a low town (the
/// skyline's) on flat land. The floor inside is its own sealed, worn concrete with a soft sheen that mirrors the door,
/// fine grime and scuffs in it. A translucent eave strip runs along both walls' tops with a row of bright dots. Three
/// rows of round high-bays laid out as a hall's lighting is (a third of the width apart, one under every rib and one
/// near each end wall), ochre enamelled conical caps with pale skirts on short stems from the ribs, as his, are low by
/// day: the door and the skylights light it.
fn hangar() -> HdriParams {
    use super::{RoomArch, RoomSkylights, RoomWindow};
    let (width, depth, crown, wall, camera) = (28.0, 42.0, 10.5, 7.8, 1.6);
    // the arch's rib bay, which the high-bays' rows follow
    let bay = 6.0;
    // the camera 11.5 m in from the door (north) and a little west of the middle
    // (off the slab's joints, so none runs from under the camera to the horizon)
    let (north, west) = (11.5, 0.6);
    let door = RoomWindow { wall: "north".to_string(), sill_m: 0.0, width_m: 24.0, height_m: 6.6, panes_x: 1, panes_y: 1, frame_m: 0.0, depth_m: Some(0.0), glass: Some(0.0), ..RoomWindow::default() };
    let room = RoomParams {
        width_m: width,
        depth_m: depth,
        height_m: crown,
        camera_height_m: camera,
        offset_x: west / width,
        offset_z: (0.5 * depth - north) / depth,
        // (his hangar's dirty slab and weathered cladding: against the door's sky, the apron and the skylights that
        // light them, his floor, vault and walls stood 1.2 to 1.4 EV under ours, which sent back about twice his)
        floor: [0.115, 0.11, 0.1],
        wall: [0.11, 0.103, 0.087],
        ceiling: [0.11, 0.106, 0.096],
        floor_gloss: 0.35,
        floor_roughness: 0.6,
        stands: false,
        sides: Some(RoomSides { floor: true, ..RoomSides::default() }),
        windows: Some(vec![door]),
        floor_material: Some("polished_concrete".to_string()),
        wall_material: Some("corrugated".to_string()),
        ceiling_material: Some("corrugated".to_string()),
        wear: Some(0.55),
        arch: Some(RoomArch {
            wall_m: wall,
            rib_bay_m: Some(bay),
            rib_depth_m: Some(1.2),
            rib_color: Some([0.44, 0.4, 0.31]),
            purlin_m: Some(1.5),
            purlin_color: Some([0.144, 0.084, 0.048]),
            // (old yellowed sheets: his panels stand 0.5 EV under the sky through his door, where new ones passing 0.7 of
            // the sun's and the sky's light stood 1.8 EV over ours)
            skylights: Some(RoomSkylights { at: 0.6, along_m: 3.6, round_m: 2.6, glass: 0.15, tint: [1.0, 0.86, 0.55] }),
            girder_m: Some(1.2),
            slab_joint_m: Some(6.0),
        }),
        ..RoomParams::default()
    };
    // three rows of round high-bays a third of the width apart (HIGH_BAY_ROWS), each an ochre enamelled bell on a short
    // stem from the inner chord of every rib between the end walls (the arch's rib bay; round fittings:
    // PatternParams::round), throwing its light down in a wide beam (half power 56 degrees off its axis: HIGH_BAY_BEAM),
    // so the floor is lit evenly end to end with a soft pool under each, as a hall's lighting is laid out (round 5, M1)
    let section = crate::arch::ArchSection::new(width, wall, crown);
    let names = ["High-bays west", "High-bays middle", "High-bays east"];
    let ends = [["High-bays west, by the door", "High-bays west, by the end wall"], ["High-bays middle, by the door", "High-bays middle, by the end wall"], ["High-bays east, by the door", "High-bays east, by the end wall"]];
    let high_bays = |name: &str, at: [f32; 3], count: f32, pitch: f32| {
        // (each lamp a reflector's lit face 0.44 m across in a bell 0.55 m across its rim, as his: pattern.rs
        // DOME_RIM_TUBES, generate_svg, round_emit, room.rs ray_to_bell)
        let bar = (HIGH_BAY_BAR_M, HIGH_BAY_FACE_M, pitch - HIGH_BAY_BAR_M);
        let mut row = fittings_row(name, at, (0.0, 0.0), count * pitch, bar);
        // (low by day; held to the light's range, -10 EV at the least, 0.54 EV over the -10.54 that would keep round 4's
        // day light with the wide beam's face 2.34 EV under round 4's: the day's lamps put out 0.54 EV more than round 4's)
        row.intensity_ev = (-6.0 + HIGH_BAY_FACE_EV).max(-10.0);
        row.glow = Some(HIGH_BAY_GLOW);
        if let Some(space) = row.space.as_mut() {
            space.beam = HIGH_BAY_BEAM;
        }
        if let Some(pattern) = row.pattern.as_mut() {
            pattern.round = Some(true);
            pattern.housing_color = Some(HIGH_BAY_OCHRE);
        }
        row
    };
    let line = |i: usize| {
        let x = width * ((i as f32 + 0.5) / HIGH_BAY_ROWS as f32 - 0.5);
        (x + west, section.roof(x) - HIGH_BAY_DROP_M - camera)
    };
    // the rows under the ribs, then each row's two end lamps, HIGH_BAY_END_M in from each end wall, each a light of
    // its own (one fitting on a small face: a face spanning the whole hall for two lamps would be looked up over most
    // of the sky)
    // (one under every rib between the end walls: the hall's depth over its rib bay, less the two ends; each row laid
    // over half a bay more than its lamps' pitches, so `fittings_row`'s floor() counts them however the fitting and
    // its gap round, centred, so each stands under its rib)
    let ribs = (depth / bay).round() - 1.0;
    let mut rows: Vec<LightParams> = (0..HIGH_BAY_ROWS).map(|i| {
        let (x, y) = line(i);
        high_bays(names[i], [x, y, 0.5 * depth - north], ribs + 0.5, bay)
    }).collect();
    for i in 0..HIGH_BAY_ROWS {
        let (x, y) = line(i);
        for (name, z) in ends[i].iter().zip([HIGH_BAY_END_M, depth - HIGH_BAY_END_M]) {
            rows.push(high_bays(name, [x, y, z - north], 1.5, HIGH_BAY_BAR_M + 0.1));
        }
    }
    let mut p = in_room(29, room, rows);
    // (the west row the key, as since round 2, when the east row seen from beside it measured 0.4 % over what the map
    // without it lacks and the west within 0.05 %; prepare_tests holds a round fitting's key to 1 %)
    p.lights[0].key = true;
    // (the sun high in the east: the apron before the door in full sun, as on his map, the hangar's shadow off to the
    // west; a few clouds, none over the apron, which lights the vault through the door)
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 50.0;
    p.sky.sun.azimuth_deg = 95.0;
    p.sky.clouds.coverage = 0.2;
    // (a summer haze, as his sky's paler blue near the horizon: b/g 1.39 where a clear one's is 1.8)
    p.sky.atmosphere.haze = 2.5;
    // it stands on its apron, weathered brownish concrete slabs with sealed joints (0.9 EV under the sky as his, where
    // the plaza's pale concrete stood level with it), and past it on flat land a tree line with a low town (the
    // skyline's trees and town; no mountains, no towers, no other props), the tree line near past the door as his: the
    // strip's viewer stands off its middle toward the door (off 0.6, off_dir 0.5, its north), so the trees there stand
    // 2.5 times nearer, round crowns up to about 5 degrees in thinner clumps, the town's low roofs among them
    p.floor = Some(FloorParams { kind: "plaza".to_string(), seed: 29, tint: [0.72, 0.59, 0.53], pattern: "concrete".to_string(), tile_m: 5.0, joints: Some("open".to_string()), wear: 0.4, ..FloorParams::default() });
    let props = ["pr_pyl", "pr_turb", "pr_crane", "pr_ind", "pr_church", "pr_lamp", "pr_bridge", "pr_fair", "pr_refl", "pr_ripple", "pr_mast", "pr_far", "pr_farm", "pr_coast", "pr_lake"];
    let land = [
        ("land", 1.0), ("sea_d", 0.0), ("horizon", 0.9), ("mt_h", 0.02), ("mt_w", 0.0), ("ct_w", 0.0), ("tr_w", 0.75), ("tr_c", 0.5), ("tr_h", 0.08), ("tr_d", 0.5), ("tr_con", 0.1), ("pr_town", 0.8), ("vfov", 12.0),
        ("off", 0.6), ("off_dir", 0.5),
    ];
    p.skyline = Some(SkylineParams {
        on: true,
        seed: 3,
        turn_deg: 0.0,
        lights_by_day: 0.0,
        settings: props.iter().map(|key| (key.to_string(), 0.0)).chain(land.iter().map(|(key, value)| (key.to_string(), *value))).collect(),
    });
    p
}

/// The Hangar after dark (2026-11-16): the same hangar, the sun 20 degrees under the horizon and a half moon low in
/// the east, its three rows of round high-bays on (5700 K, the camera balanced at them), lighting the whole floor
/// evenly with a soft pool under each, the skylights dark and the door open onto the night.
/// The high-bays are set 10 EV under the hangar lane's 19.5 + HIGH_BAY_FACE_EV: a room's lamps are lifted by the
/// night's adaptation as its window sky is (`night::adaptation_ev`, 10 EV with the sun 20 degrees down), so they
/// stand where the lane set them in the map's unit.
fn hangar_at_night() -> HdriParams {
    let mut p = hangar();
    // A high-bay of about 22 klm (a 250 W metal halide's: its reflector's lit face 0.44 m across in its 0.55 m bell,
    // set HIGH_BAY_FACE_EV under the light so it puts out what round 3's did), 24 of them in their wide beams, lay
    // about 330 lx on the floor (direct, as a cos^k beam's sum gives it; EN 12464-1 asks 500 lx of a repair hangar),
    // even to a uniformity (minimum over mean) of 0.57 over the floor 2 m in from the walls, 0.39 at 1 m (measured
    // on a matte floor at 2048; EN 12464-1's repair hangars 0.6, the owner's 0.4 to 0.6). The night's own light (the
    // moonlit sky, the ground and the moon) is exposed up by night::adaptation (10 EV with the sun 12 degrees down)
    // and the lights are not, so a lamp is set 10 EV over its own brightness against the sky to keep the real ratio:
    // the moonlit sky through the door 11.9 stops under the floor's median (round 4's narrow pools: 10.5).
    for light in &mut p.lights {
        (light.intensity_ev, light.kelvin) = (9.5 + HIGH_BAY_FACE_EV, 5700.0);
    }
    // The camera balanced at the lamps, as a night photograph lit by them is: the floor under them neutral, the
    // moonlit sky through the door bluer.
    p.white_balance_k = Some(5700.0);
    p.sky.sun.elevation_deg = -20.0;
    p.sky.sun.azimuth_deg = 300.0;
    p.sky.clouds.coverage = 0.2;
    let night = &mut p.sky.night;
    night.moon = true;
    night.moon_elevation_deg = 20.0;
    night.moon_azimuth_deg = 100.0;
    night.moon_brightness = 1.0;
    night.stars = 0.4;
    p
}

/// The ground a road tunnel or a bridge stands on: a two-lane Road, `lane_m` a lane, its lines
/// painted, a little worn, `beside` (`ROAD_BESIDE_NAMES`) along it (a room's: `room_floor`).
fn road_ground(lane_m: f32, beside: &str, room_floor: [f32; 3]) -> FloorParams {
    FloorParams {
        kind: "road".to_string(),
        lanes: 2,
        lane_width_m: Some(lane_m),
        wear: 0.2,
        markings: true,
        beside: Some(beside.to_string()),
        beside_color: Some(room_floor),
        ..FloorParams::default()
    }
}

/// One row of tunnel lights along the tunnel (north to south), its middle at `middle_m`: a pattern
/// light of one column of bars, each a tunnel luminaire (2026-11-10): a 1.3 m frosted diffuser 0.18 m
/// wide, square at its ends, in a long, narrow grey housing about 1.5 x 0.3 m (`PatternParams::housing`,
/// drawn and lit by the room), one every 1.8 m, the row as long as the tunnel less a metre at each
/// mouth. Its face lies along the row and looks down, tilted 25 degrees toward the road's middle
/// (`toward` +1 to the east, -1 to the west); diffuse, so the far fittings still glow as they turn
/// edge-on.
fn tunnel_lights(name: &str, middle_m: [f32; 3], toward: f32) -> LightParams {
    lights_row(name, middle_m, toward, 58.0)
}

/// A row of tunnel lights (`tunnel_lights`) `length_m` long: as many fittings as fit.
fn lights_row(name: &str, middle_m: [f32; 3], toward: f32, length_m: f32) -> LightParams {
    fittings_row(name, middle_m, (toward, 25f32.to_radians()), length_m, TUNNEL_FITTING)
}

/// A tunnel luminaire (`tunnel_lights`) as `fittings_row` takes it: its diffuser's length and width and the gap to
/// the next, metres.
const TUNNEL_FITTING: (f32, f32, f32) = (1.3, 0.18, 0.5);
/// An arch bridge's fitting (`arch_bridge`): the tunnel's luminaire, one every 4 m (birbeck_street_underpass's).
const ARCH_FITTING: (f32, f32, f32) = (1.2, 0.18, 2.8);

/// A row of linear fittings along the room (north to south) `length_m` long, its middle at `middle_m`: each
/// `fitting` = (its diffuser's length, its width, the gap to the next), in its housing (`lights_row`'s), as many as
/// fit; its face looks down, tilted by `tilt` (radians) toward the east (`toward` +1) or the west (-1).
fn fittings_row(name: &str, middle_m: [f32; 3], (toward, tilt): (f32, f32), length_m: f32, (fitting, tube, between): (f32, f32, f32)) -> LightParams {
    let fittings = (length_m / (fitting + between)).floor().max(1.0) as u32;
    let pattern = PatternParams {
        source: "bars".to_string(),
        cell_m: fitting,
        tube_m: tube,
        rows: fittings,
        columns: 1,
        gap_m: between,
        look: 1.0,
        mount_spacing_m: 0.0,
        mount_dim: 0.5,
        corner_dim: 0.0,
        housing: Some(0.5),
        ..PatternParams::default()
    };
    let [width_m, height_m] = natural_size_m(&pattern).unwrap_or([0.5, length_m]);
    let front = vec3f(toward * tilt.sin(), -tilt.cos(), 0.0);
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(middle_m, front, vec3f(0.0, 0.0, -1.0));
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: 5.5,
        kelvin: 5000.0,
        stand: Some(false),
        space: Some(SpaceParams { position_m: middle_m, yaw_deg, pitch_deg, roll_deg, width_m, height_m, beam: 0.0 }),
        pattern: Some(pattern),
        ..LightParams::default()
    };
    // As clamp() holds a pattern light: its face at the pattern's aspect, its 2D placement on it.
    hold_face(&mut light);
    follow_face(&mut light);
    light
}

/// An emergency exit sign's face, metres, and how bright its white is (EV): a lit box's diffuser, a few EV under
/// the tubes that light the room.
const EXIT_SIGN_M: [f32; 2] = [0.6, 0.3];
const EXIT_SIGN_EV: f32 = 1.0;

/// An emergency exit sign's picture, drawn here from plain shapes: a safety-green field with a white figure running
/// into a white door frame and a white arrow beside it, up (straight on) or down (here). Fills only (a stroke would
/// be drawn as a tube).
fn exit_svg(arrow_up: bool) -> String {
    let [w, h] = EXIT_SIGN_M.map(|v| (v * 1000.0).round() as i32);
    let mut body = format!("<rect width=\"{w}\" height=\"{h}\" fill=\"#00954a\"/>");
    let white = |body: &mut String, shape: String| body.push_str(&shape.replace("/>", " fill=\"#ffffff\"/>"));
    // the door: a white frame open at the bottom
    white(&mut body, "<rect x=\"440\" y=\"36\" width=\"124\" height=\"228\"/>".to_string());
    body.push_str("<rect x=\"460\" y=\"56\" width=\"84\" height=\"208\" fill=\"#00954a\"/>");
    // the figure: a head and limbs as thick segments with round joints, running right into the door
    white(&mut body, "<circle cx=\"412\" cy=\"62\" r=\"23\"/>".to_string());
    let limbs: [(&[(f32, f32)], f32); 5] = [
        (&[(390.0, 100.0), (352.0, 166.0)], 21.0),
        (&[(390.0, 102.0), (420.0, 136.0), (452.0, 124.0)], 12.0),
        (&[(384.0, 104.0), (344.0, 118.0), (318.0, 98.0)], 12.0),
        (&[(352.0, 166.0), (398.0, 200.0), (404.0, 252.0), (428.0, 256.0)], 15.0),
        (&[(352.0, 166.0), (314.0, 212.0), (264.0, 222.0)], 15.0),
    ];
    for (points, r) in limbs {
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let len = (bx - ax).hypot(by - ay);
            let (nx, ny) = (-(by - ay) / len * r, (bx - ax) / len * r);
            white(&mut body, format!("<polygon points=\"{} {} {} {} {} {} {} {}\"/>", ax + nx, ay + ny, bx + nx, by + ny, bx - nx, by - ny, ax - nx, ay - ny));
        }
        for &(x, y) in points {
            white(&mut body, format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\"/>"));
        }
    }
    // the arrow: a shaft and a head, pointing up or down
    let (tip, base, end) = if arrow_up { (46, 128, 254) } else { (254, 172, 46) };
    let (y0, y1) = (base.min(end), base.max(end));
    white(&mut body, format!("<rect x=\"92\" y=\"{y0}\" width=\"36\" height=\"{}\"/>", y1 - y0));
    white(&mut body, format!("<polygon points=\"110 {tip} 180 {base} 40 {base}\"/>"));
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">{body}</svg>")
}

/// A lit emergency exit luminaire: the exit picture (`exit_svg`) in a slim pale box, dark round its face, its middle
/// at `middle_m`, facing along `front` (level). On a wall its box reaches the wall; hung free under a ceiling it hangs
/// from wires (the room's, as every free fitting's body). Its green field and white figure light what is near it.
fn exit_sign(name: &str, middle_m: [f32; 3], front: Vec3f, svg: &PatternSvg) -> LightParams {
    // (+ 0: a face straight ahead turns by -0, which a saved file writes as "-0" and reads back as 0)
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(middle_m, front, vec3f(0.0, 1.0, 0.0));
    let (yaw_deg, pitch_deg, roll_deg) = (yaw_deg + 0.0, pitch_deg + 0.0, roll_deg + 0.0);
    let [width_m, height_m] = EXIT_SIGN_M;
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: EXIT_SIGN_EV,
        kelvin: 6500.0,
        stand: Some(false),
        space: Some(SpaceParams { position_m: middle_m, yaw_deg, pitch_deg, roll_deg, width_m, height_m, beam: 0.0 }),
        pattern: Some(PatternParams { source: "svg".to_string(), svg: svg.clone(), look: 1.0, housing: Some(0.75), ..PatternParams::default() }),
        ..LightParams::default()
    };
    hold_face(&mut light);
    follow_face(&mut light);
    light
}

/// The yaw, pitch and roll (`SpaceParams`) that turn a face whose middle stands at `position_m`
/// so that its front looks along `front` and its up axis runs along `up` (unit, at right angles):
/// `space::space_frame` worked backwards. The roll stands the face's up axis where the yaw (about
/// it) and then the pitch can bring the front round; of its two ways, the one that keeps the pitch
/// within 90 degrees.
fn face_turn(position_m: [f32; 3], front: Vec3f, up: Vec3f) -> (f32, f32, f32) {
    let [x, y, z] = position_m;
    let center = vec3f(x, y, z).normalize();
    let toward_camera = -center;
    let (azimuth_deg, elevation_deg) = az_el_from_dir(center);
    let flat = light_frame(azimuth_deg, elevation_deg, 0.0);
    let sx = box_x_sign();
    // The face's right as space_frame turns it before its sign: right x up is the face's back.
    let right = Vec3f::cross(front, up).normalize() * sx;
    for way in [1.0, -1.0] {
        let rolled_up = Vec3f::cross(toward_camera, right).normalize() * way;
        let roll_deg = rolled_up.dot(flat.right).atan2(rolled_up.dot(flat.up)).to_degrees();
        let base = light_frame(azimuth_deg, elevation_deg, roll_deg);
        let seen_right = base.right * sx;
        let yaw = (-right.dot(toward_camera)).atan2(right.dot(seen_right));
        let yawed = toward_camera * yaw.cos() + seen_right * yaw.sin();
        if front.dot(yawed) >= 0.0 {
            let pitch = front.dot(base.up).atan2(front.dot(yawed));
            return (yaw.to_degrees(), pitch.to_degrees(), roll_deg);
        }
    }
    (0.0, 0.0, 0.0)
}

/// A pattern light (shape "pattern") of `pattern`'s LED tubes at its natural size, white at
/// 6000 K. `on_ceiling` or `on_wall` hangs it.
fn pattern_light(name: &str, pattern: PatternParams, intensity_ev: f32) -> LightParams {
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev,
        kelvin: 6000.0,
        pattern: Some(pattern),
        space: Some(SpaceParams::default()),
        ..LightParams::default()
    };
    fit_face(&mut light);
    light
}

/// One rectangular frame of LED tube as wide as `pattern`'s tubes round `pattern` at its natural
/// size, about `margin_m` clear of it on every side, its corners dark connectors. Its sides are
/// whole frame cells, each as long as two and a half tube widths (a frame's tube is at most
/// half its cell).
fn frame_around(pattern: &PatternParams, margin_m: f32) -> PatternParams {
    let [w, h] = natural_size_m(pattern).unwrap_or([pattern.cell_m; 2]);
    let step = 2.5 * pattern.tube_m;
    let cells = |side: f32| ((side + 2.0 * margin_m) / step).round() as u32;
    PatternParams {
        source: "frames".to_string(),
        cell_m: step,
        tube_m: pattern.tube_m,
        rows: cells(h),
        columns: cells(w),
        gap_m: 0.0,
        mount_dim: 1.0,
        corner_dim: 1.0,
        ..PatternParams::default()
    }
}

/// Hangs `light`'s face level under the ceiling, its middle at `position_m` (x east, y up from the
/// camera, z south), facing down: pitched from facing the camera by its elevation less 90 degrees
/// (`space::space_frame`), its width running east to west, its height north to south.
fn on_ceiling(light: LightParams, position_m: [f32; 3]) -> LightParams {
    let [x, y, z] = position_m;
    placed(light, position_m, y.atan2(x.hypot(z)).to_degrees() - 90.0)
}

/// Stands `light`'s face upright on a wall, its middle at `position_m`, square to the camera
/// across the floor (straight east or west of it, or north or south): pitched by its elevation,
/// its width running along the wall.
fn on_wall(light: LightParams, position_m: [f32; 3]) -> LightParams {
    let [x, y, z] = position_m;
    placed(light, position_m, y.atan2(x.hypot(z)).to_degrees())
}

/// Moves `light`'s face (it has one) to `position_m` with `pitch_deg`, and its 2D placement with it
/// (`space::follow_face`), as clamp() would.
fn placed(mut light: LightParams, position_m: [f32; 3], pitch_deg: f32) -> LightParams {
    if let Some(space) = light.space.as_mut() {
        space.position_m = position_m;
        space.pitch_deg = pitch_deg;
    }
    follow_face(&mut light);
    light
}

/// A corridor of LED portals the car drives through (the LED tunnels of detailing bays): frames of
/// LED tube across a long dark room, open at the floor and their top corners cut off, standing every
/// PORTAL_STEP_M ahead of the camera and behind it and facing along the corridor, over a black
/// polished floor that mirrors them. Cool white. The key is the first frame ahead clear of a car at
/// the camera (3 m north): the nearer ones stand round the camera, with no one direction to light
/// from. Its 40 portals bake in about 1.1 s at 1K and 6 s at 4K (the app's bake, 16 threads; 16
/// portals 1.2 m apart took 3.3 s at 4K).
fn led_portal() -> HdriParams {
    let room = RoomParams {
        width_m: 6.0,
        depth_m: 32.0,
        height_m: 3.8,
        camera_height_m: 1.4,
        floor: [0.025, 0.025, 0.03],
        wall: [0.14, 0.14, 0.15],
        ceiling: [0.06; 3],
        floor_gloss: 0.9,
        floor_roughness: 0.03,
        stands: false,
        floor_material: Some("epoxy".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    let svg = PatternSvg::new(portal_svg());
    let z_m: Vec<f32> = (0..PORTAL_COUNT).map(|i| PORTAL_STEP_M * (i as f32 + 0.5 - 0.5 * PORTAL_COUNT as f32)).collect();
    let mut lights: Vec<LightParams> =
        z_m.iter().enumerate().map(|(i, &z)| portal(&format!("Portal {}", i + 1), z, -room.camera_height_m, &svg)).collect();
    let key = z_m.iter().rposition(|&z| z < -2.5).unwrap_or(0);
    lights[key].key = true;
    in_room(20, room, lights)
}

/// The LED portals along the corridor (`led_portal`): this many, one every PORTAL_STEP_M metres,
/// the camera between the middle two, so the last stand 14.6 m off, 1.4 m short of the end walls.
/// The detailing bays' portal tunnels stand their frames this close, the corridor reading as one
/// ribbed tube.
const PORTAL_COUNT: usize = 40;
const PORTAL_STEP_M: f32 = 0.75;

/// An LED portal's face, metres: 5 m between its legs' tubes and 3.2 m to the top of its frame,
/// with a border of two tube widths at its top and sides (`portal_svg`).
const PORTAL_FACE_M: [f32; 2] = [5.4, 3.4];

/// An LED portal's drawing, millimetres: a 10 cm tube up from the floor (the face's bottom edge),
/// 2.4 m up each side, cut across the top corners at 45 degrees and along the top. The bends are
/// its connectors, which `PatternParams::corner_dim` dims. The legs run on past the face's bottom
/// edge by the border, into the floor: an LED tube's open end is its dark end cap (7.5 cm at a
/// tenth of its light), which ending at the floor drew as a grey band with its mirror image a
/// dark one between each leg and its reflection; under the floor the face cuts it off, so a leg
/// runs straight into its reflection.
fn portal_svg() -> String {
    let [w, h] = PORTAL_FACE_M.map(|v| (v * 1000.0).round() as i32);
    let (margin, shoulder, chamfer) = (200, 2400, 800);
    let (left, right, top, foot) = (margin, w - margin, margin, h + margin);
    let knee = h - shoulder;
    let d = format!("M{left} {foot} L{left} {knee} L{} {top} L{} {top} L{right} {knee} L{right} {foot}", left + chamfer, right - chamfer);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\
<path d=\"{d}\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"100\" stroke-linecap=\"butt\" stroke-linejoin=\"miter\"/></svg>"
    )
}

/// One LED portal (`led_portal`) `z_m` south of the camera, standing on the floor `floor_y_m`
/// below it, square to the corridor whichever side of the camera it stands: facing the camera
/// would lean the face toward the eye by its middle's elevation, so it is pitched back by as much.
fn portal(name: &str, z_m: f32, floor_y_m: f32, svg: &PatternSvg) -> LightParams {
    let [width_m, height_m] = PORTAL_FACE_M;
    let y = floor_y_m + 0.5 * height_m;
    let pitch_deg = y.atan2(z_m.abs()).to_degrees();
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: 6.5,
        kelvin: 6500.0,
        space: Some(SpaceParams { position_m: [0.0, y, z_m], yaw_deg: 0.0, pitch_deg, roll_deg: 0.0, width_m, height_m, beam: 0.0 }),
        pattern: Some(PatternParams { source: "svg".to_string(), svg: svg.clone(), look: 1.0, corner_dim: 0.6, ..PatternParams::default() }),
        ..LightParams::default()
    };
    // The face's height and the light's flat placement as clamp() holds them.
    hold_face(&mut light);
    follow_face(&mut light);
    light
}


/// One studio light of `kind` with its modifier's `baffle` set (modifier.rs: a softbox's 0.7 the
/// inner baffle alone, 1 the open box; an umbrella's 0 the parabolic with its front diffuser, 0.6
/// the white bounce).
fn baffled(mut light: LightParams, baffle: f32) -> LightParams {
    if let Some(modifier) = light.modifier.as_mut() {
        modifier.baffle = baffle;
    }
    light
}

/// The studio lights' cloth boxes up close (2026-11-07), large in front of the camera on a grey
/// cyc under a dark ceiling: an open softbox (its bare tube, crumpled silver walls and flat back
/// panel round the ring, the key), an open octabox beside it and an inner-baffle softbox (the lining's
/// folded walls round its hot core) to the east.
fn open_boxes() -> HdriParams {
    let room = RoomParams {
        width_m: 11.0,
        depth_m: 11.0,
        height_m: 4.8,
        cove_m: 1.5,
        cove_walls: "back".to_string(),
        floor: [0.3, 0.3, 0.31],
        wall: [0.34, 0.34, 0.35],
        ceiling: [0.04; 3],
        floor_gloss: 0.15,
        floor_roughness: 0.45,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    in_room(24, room, vec![
        as_key(baffled(sized(kit("Open softbox", ModifierKind::Softbox, 335.0, 12.0, 5.0), 34.0, 26.0), 1.0)),
        baffled(sized(kit("Open octabox", ModifierKind::Octabox, 25.0, 14.0, 5.0), 34.0, 34.0), 1.0),
        baffled(sized(kit("Inner baffle softbox", ModifierKind::Softbox, 80.0, 10.0, 4.5), 30.0, 22.0), 0.7),
    ])
}

/// The studio lights' umbrellas up close (2026-11-07), large in front of the camera on a grey cyc:
/// a white shoot-through umbrella (its ribs to the hem's corners as metal rods, the folds the rib
/// tips pull), a shallow silver umbrella (its ring, spokes, stretchers and stitched seams into the
/// hub) and a parabolic with its front diffuser stretched over the rib tips, to the east.
fn umbrellas() -> HdriParams {
    let room = RoomParams {
        width_m: 11.0,
        depth_m: 11.0,
        height_m: 4.8,
        cove_m: 1.5,
        cove_walls: "back".to_string(),
        floor: [0.42, 0.42, 0.44],
        wall: [0.46, 0.46, 0.48],
        ceiling: [0.05; 3],
        floor_gloss: 0.08,
        floor_roughness: 0.55,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    };
    in_room(25, room, vec![
        as_key(sized(kit("White umbrella", ModifierKind::Umbrella, 335.0, 14.0, 5.0), 38.0, 38.0)),
        sized(kit("Silver umbrella", ModifierKind::SilverUmbrella, 25.0, 14.0, 4.5), 34.0, 34.0),
        baffled(sized(kit("Parabolic", ModifierKind::Umbrella, 80.0, 12.0, 4.5), 34.0, 34.0), 0.0),
    ])
}


/// A hybrid studio (2026-11-07): a pale loft whose east wall stands open to the outside and whose
/// back wall has two tall sash windows in black classical surrounds (pilasters, brackets, a cornice
/// cap, a sill and a panelled apron, after the apartment facade kit), with a panelled door under a
/// transom in the west wall, the windows and the door one building's set (`RoomWindow::with_kit`,
/// Victorian, one seed): the scene's own day (a sun in the south-west, a few clouds, the skyline and
/// the ground) seen through the windows and lighting the room through them, with one softbox as the key.
fn open_loft() -> HdriParams {
    use super::{RoomWindow, WindowKit};
    let set = 11;
    let window = |along_m: f32| RoomWindow { wall: "north".to_string(), along_m, sill_m: 0.85, width_m: 1.5, height_m: 2.3, ..RoomWindow::default() }.with_kit(WindowKit::Victorian, set, false);
    let door = RoomWindow { wall: "west".to_string(), along_m: 0.0, width_m: 1.05, height_m: 2.65, ..RoomWindow::default() }.with_kit(WindowKit::Victorian, set, true);
    let room = RoomParams {
        width_m: 12.0,
        depth_m: 10.0,
        height_m: 4.0,
        floor: [0.36, 0.27, 0.18],
        wall: [0.72, 0.71, 0.68],
        ceiling: [0.7, 0.7, 0.68],
        floor_gloss: 0.3,
        floor_roughness: 0.3,
        sides: Some(RoomSides { east: true, ..RoomSides::default() }),
        windows: Some(vec![window(-2.6), window(2.6), door]),
        floor_material: Some("herringbone".to_string()),
        wall_material: Some("plaster".to_string()),
        ceiling_material: Some("plaster".to_string()),
        wear: Some(0.35),
        ..RoomParams::default()
    };
    let mut p = in_room(27, room, vec![as_key(sized(kit("Softbox", ModifierKind::Softbox, 300.0, 10.0, 4.0), 22.0, 28.0))]);
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 35.0;
    p.sky.sun.azimuth_deg = 140.0;
    p.sky.clouds.coverage = 0.3;
    p
}

/// The eye's height over a yacht's aft deck (his cathedral rule, 2026-11-21: "op 1,6 m ooghoogte") and the deck's
/// over the water (yacht/mod.rs DECK_Z): the floor's eye over the sea.
const YACHT_EYE_M: f32 = 1.6;

/// A yacht's aft deck at sea (plan hdri-yacht, his words 2026-11-25: "the yacht was meant to be merged ofcourse!"):
/// the viewer stands 1.6 m over the teak of a motoryacht's aft deck (the BlendSwap 21605 Motoryacht's, CC0: a
/// subdivision cage of what the eye sees, yacht/mod.rs), the blue U sofa before them and the open sea behind the stern
/// (north at no turn), the wake running from the transom: the Kelvin waves of a hull under way at 9 m/s (17.5 kn) and
/// the foam band, thinning from 60 m and gone by 220 m (yacht/wake.rs); the cabin, its door, the ladder and the
/// flybridge's overhang behind the viewer, the bow toward the south. The sea is the Lake as open water under the
/// Beach's ocean spectrum for a 7 m/s wind (`FloorParams::open_sea`). The sun 27 degrees up off the port beam on an
/// April morning (its clock's sun, 45 degrees north), clear of the flybridge (behind it the map would hide the key
/// its light comes from), in clear maritime air.
pub fn yacht_aft_deck() -> HdriParams {
    let mut p = sky(71, 27.1, 100.6, 4, 21, 7.75);
    p.sky.atmosphere.haze = 0.6;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::DECK_Z);
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.1;
    p.floor = Some(yacht_sea(71));
    p
}

/// The aft deck's sea and deck: open water all round with the wake behind, the deck round the eye.
pub(crate) fn yacht_sea(seed: u32) -> FloorParams {
    FloorParams {
        kind: "lake".to_string(),
        seed,
        shore: 0.0,
        far_shore_m: 5000.0,
        eye_m: YACHT_EYE_M + super::yacht::DECK_Z,
        open_sea: Some(super::OpenSeaParams {
            wind_ms: 7.0,
            wind_from_deg: 200.0,
            wake: Some(super::WakeParams { heading_deg: 180.0, speed_ms: 9.0, beam_m: 6.6, length_m: 18.0, stern_m: 2.6 }),
        }),
        props: Some(super::PropsParams { items: vec![super::PropItem { shape: "yacht aft deck".to_string(), north_m: 0.0, ..super::PropItem::default() }] }),
        ..FloorParams::default()
    }
}

/// The aft deck at blue hour: the same deck under Blue hour's sky (the sun 5 degrees down), the two downlights under the
/// flybridge's overhang and the LED strip inside the bulwark over the teak lit (yacht/lights.rs).
pub fn yacht_aft_deck_blue_hour() -> HdriParams {
    let mut p = blue_hour();
    p.seed = 72;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::DECK_Z);
    p.floor = Some(yacht_sea(72));
    p
}

/// The aft deck at night: a moonlit night at sea, stars, a faint moon off the port beam, clear of the flybridge; the
/// downlights, the four spots on the flybridge's rail aimed at the sofa and the LED strip lit (yacht/lights.rs).
pub fn yacht_aft_deck_at_night() -> HdriParams {
    let mut p = moonlit_night();
    p.seed = 73;
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::DECK_Z);
    p.sky.clouds.coverage = 0.0;
    let night = &mut p.sky.night;
    night.moon_elevation_deg = 30.0;
    night.moon_azimuth_deg = 105.0;
    night.moon_brightness = 0.6;
    p.floor = Some(yacht_sea(73));
    p
}

/// A yacht's foredeck at sea (plan hdri-yacht): the viewer stands 1.6 m over the coach roof of a superyacht some 55 m
/// long, over its round deck hatch (yacht/fore.rs: rebuilt in code from the measurements of the owner's own
/// shape reference, nothing of its mesh in it), looking forward over the roof falling to the bow lounge sunk into its
/// front (a U bench of blue cushions round a white table), the teak bow well with its anchor gear, the bulwark and its
/// stainless rail raking forward at the bow and the open sea; the sun pads, the skylights and the wheelhouse's raked
/// windscreen behind. The yacht runs north at
/// 9 m/s, its wake far behind the wheelhouse; the sea is the Lake as open water under the Beach's ocean spectrum for a
/// 7 m/s wind. The sun 29 degrees up on the starboard bow's beam on a June morning (its clock's sun, 45 degrees north:
/// the prototype's sun further ahead is never that high there), in clear maritime air.
///
/// The sun stands clear of the cirrus (2026-11-27, his "Fix those first": under seed 74 a cirrus band crossed 3 to 12
/// degrees from the sun, its ice lit by the forward peak into white wings round it): the sky's seed 81 lays the bands
/// 40 degrees and more away. The air a little cleaner (haze 0.4, 0.6 before) so the glow round the sun is a soft halo
/// rather than a wide white disc: its sky 5 to 8 degrees off the sun 2.7 where it was 3.5, 8 to 12 off 1.7 where 2.3.
pub fn yacht_foredeck() -> HdriParams {
    let mut p = sky(81, 29.0, 84.9, 6, 21, 7.25);
    p.sky.atmosphere.haze = 0.4;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::fore::ROOF_Y);
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.1;
    p.floor = Some(yacht_fore_sea(74));
    p
}

/// The foredeck's sea and deck: open water all round, the wake far astern, the foredeck round the eye.
pub(crate) fn yacht_fore_sea(seed: u32) -> FloorParams {
    FloorParams {
        kind: "lake".to_string(),
        seed,
        shore: 0.0,
        far_shore_m: 5000.0,
        eye_m: YACHT_EYE_M + super::yacht::fore::ROOF_Y,
        open_sea: Some(super::OpenSeaParams {
            wind_ms: 7.0,
            wind_from_deg: 20.0,
            wake: Some(super::WakeParams { heading_deg: 0.0, speed_ms: 9.0, beam_m: 12.5, length_m: 55.0, stern_m: 49.4 }),
        }),
        props: Some(super::PropsParams { items: vec![super::PropItem { shape: "yacht foredeck".to_string(), north_m: 0.0, ..super::PropItem::default() }] }),
        ..FloorParams::default()
    }
}

/// The foredeck at blue hour (his words: tea lights in glass on a white table at blue hour): Blue hour's sky, the sun 6
/// degrees down behind the port bow, the LED strip at the bulwark's foot lit all round the bow (yacht/lights.rs), and
/// on the lounge's white table the candle light's "Table with tea lights" arrangement standing on the yacht's own table
/// (mount "floor": the table is the yacht's): six tea lights in clear glass. The candles are this preset's dressing,
/// not the yacht's (his rule, 2026-11-18): the day's foredeck carries none.
/// The roof lamps on the wheelhouse's brow light the foredeck ahead (his words, 2026-11-18: "tevens kunnen er ook
/// lampen van het dak op het voordek schijnen"; the Yacht place's Roof lamps), and the lamps under the hull light the
/// sea round it.
pub fn yacht_foredeck_blue_hour() -> HdriParams {
    let mut p = blue_hour();
    p.seed = 75;
    p.sky.sun.elevation_deg = -6.0;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::fore::ROOF_Y);
    p.sky.clouds.coverage = 0.0;
    p.floor = Some(FloorParams { yacht: Some(super::YachtParams { roof_lamps: Some(true), ..super::YachtParams::default() }), ..yacht_fore_sea(75) });
    p.lights = vec![yacht_tea_lights(75)];
    let _ = p.clamp();
    p
}

/// The foredeck at night: Moonlit night's sky over the sea, the moon abaft the starboard beam, the LED strip, the roof
/// lamps, the lamps under the hull and the tea lights on the table as at blue hour.
pub fn yacht_foredeck_at_night() -> HdriParams {
    let mut p = moonlit_night();
    p.seed = 76;
    p.sky.atmosphere.viewer_height_m = Some(YACHT_EYE_M + super::yacht::fore::ROOF_Y);
    p.sky.clouds.coverage = 0.0;
    let night = &mut p.sky.night;
    night.moon_elevation_deg = 28.0;
    night.moon_azimuth_deg = 115.0;
    night.moon_brightness = 0.8;
    p.floor = Some(FloorParams { yacht: Some(super::YachtParams { roof_lamps: Some(true), ..super::YachtParams::default() }), ..yacht_fore_sea(76) });
    p.lights = vec![yacht_tea_lights(76)];
    let _ = p.clamp();
    p
}

/// The candle light "Table with tea lights" stood on the foredeck's own table (its top's middle, from the eye): the
/// arrangement's six tea lights in clear votives scattered over the top, on the yacht's table (mount "floor").
fn yacht_tea_lights(seed: u32) -> LightParams {
    let mut light = LightParams::default();
    apply_template(&mut light, super::ModifierKind::Candle);
    let mut candle = super::CandleParams::arrangement("Table with tea lights").unwrap_or_default();
    candle.mount = "floor".to_string();
    candle.spread_m = 0.38;
    candle.seed = seed;
    if let Some(m) = light.modifier.as_mut() {
        m.candle = Some(candle);
    }
    let top = super::yacht::fore::TABLE_TOP_Y - (YACHT_EYE_M + super::yacht::fore::ROOF_Y);
    light.space = Some(super::SpaceParams { position_m: [0.0, top, -super::yacht::fore::TABLE_F], ..super::SpaceParams::default() });
    light
}

/// The cathedral's best-of view (plan hdri-cathedral; his words, 2026-11-21: "ja, op 1,6 m ooghoogte"): a gothic nave
/// of six bays round the camera (`StudioParams::cathedral`), the eye 1.6 m over its floor on its axis three metres in
/// from the west end, looking down the nave to the great east window, the morning sun 28 degrees up behind the
/// clerestory and ahead down the nave so its beams cross the air, its haze warm with the glass's light (nave.rs
/// `GLASS_HAZE`). Listed (his words, 2026-11-25: "dus de nevel bijkleuren ... dus daarna pushen"). It brings no
/// lights: the cathedral is its base and the sun through its glass its light.
pub fn cathedral() -> HdriParams {
    let mut p = HdriParams { mode: "studio".to_string(), ..HdriParams::default() };
    p.lights.clear();
    p.studio.cathedral = Some(super::CathedralParams::default());
    // the great east window in the map's middle
    p.rotation_deg = -90.0;
    p
}

/// A factory hall by day (2026-11-07), after the factory facade kit: a large hall of pale painted
/// brick under a dark roof, tall steel windows of many panes with segmental heads on concrete sills
/// under lintels in its north and east walls, and in its west wall flush steel double doors and a
/// roller shutter under its coil box, all one building's set (`RoomWindow::with_kit`, Factory, one
/// seed). A morning sun in the south-east falls in through the east windows in long patches of
/// their panes on the concrete floor; one softbox high over the floor is the key.
fn factory_hall() -> HdriParams {
    use super::{RoomWindow, WindowKit};
    let set = 7;
    let window = |wall: &str, along_m: f32| RoomWindow { wall: wall.to_string(), along_m, sill_m: 1.3, width_m: 2.8, height_m: 4.4, depth_m: Some(0.35), ..RoomWindow::default() }.with_kit(WindowKit::Factory, set, false);
    let mut windows: Vec<RoomWindow> = [-7.5, -2.5, 2.5, 7.5].iter().map(|&a| window("north", a)).collect();
    windows.extend([-10.0, -5.0, 0.0, 5.0, 10.0].iter().map(|&a| window("east", a)));
    let door = |along_m: f32, width_m: f32, height_m: f32, leaf: &str| {
        RoomWindow { wall: "west".to_string(), along_m, width_m, height_m, depth_m: Some(0.35), leaf: Some(leaf.to_string()), frame_m: 0.06, ..RoomWindow::default() }.with_kit(WindowKit::Factory, set, true)
    };
    windows.push(door(-6.0, 2.0, 2.3, "flush"));
    windows.push(door(4.0, 4.6, 4.4, "shutter"));
    let room = RoomParams {
        width_m: 24.0,
        depth_m: 30.0,
        height_m: 9.0,
        floor: [0.3, 0.29, 0.27],
        wall: [0.62, 0.6, 0.56],
        ceiling: [0.22, 0.22, 0.23],
        floor_gloss: 0.15,
        floor_roughness: 0.5,
        stands: false,
        windows: Some(windows),
        floor_material: Some("polished_concrete".to_string()),
        wall_material: Some("painted_brick".to_string()),
        ceiling_material: Some("form_concrete".to_string()),
        wear: Some(0.45),
        ..RoomParams::default()
    };
    let mut p = in_room(28, room, vec![as_key(sized(kit("Softbox", ModifierKind::Softbox, 200.0, 55.0, 3.0), 20.0, 20.0))]);
    p.sky.sun.mode = "manual".to_string();
    p.sky.sun.elevation_deg = 32.0;
    p.sky.sun.azimuth_deg = 120.0;
    p.sky.clouds.coverage = 0.25;
    p
}

/// An underground parking deck (2026-11-13), after the owner's garage reference: a closed concrete deck 40 x 48 m
/// and 3.3 m high, the camera at a car's height in the aisle through its middle. Square columns stand on 8 m
/// bays with a painted olive band round their feet and along the walls, beams hang over the column lines
/// (`RoomColumns`), and the worn, ground concrete floor stands half under puddles that mirror the lights. Five
/// rows of cold fluorescent battens hang across the deck between the beams (the one just south of the camera the
/// key: no column stands between the camera and any of it) and an amber lamp is lit on the north wall. Eight lit
/// emergency exit signs (`exit_sign`) show the way out: on the walls at the ends of the two lanes through the camera
/// and hung on wires over those lanes. Each column carries its bay number in stencil numerals over the band, and the
/// walls the level's mark, P-2 (`RoomColumns::level`).
fn parking_garage() -> HdriParams {
    let (width, depth, height, camera) = (40.0, 48.0, 3.3, 1.2);
    // the room 2 m south of the camera: the beams across it then lie at 6 and 14 m south, 2, 10 and 18 m north,
    // and the battens between them, none straight overhead
    let south = 2.0;
    let room = RoomParams {
        width_m: width,
        depth_m: depth,
        height_m: height,
        camera_height_m: camera,
        offset_z: south / depth,
        // (worn dry concrete, as light as the parking_garage photographs' floor: round 4b, stains and tyre marks dark
        // on it, and its bounce lighting what hangs under the slab)
        floor: [0.35, 0.35, 0.34],
        wall: [0.5, 0.5, 0.48],
        ceiling: [0.42, 0.42, 0.41],
        floor_gloss: 0.35,
        floor_roughness: 0.3,
        stands: false,
        floor_material: Some("polished_concrete".to_string()),
        wall_material: Some("form_concrete".to_string()),
        ceiling_material: Some("form_concrete".to_string()),
        wear: Some(0.7),
        columns: Some(RoomColumns { bay_x_m: 8.0, bay_z_m: 8.0, size_m: 0.6, beam_m: 0.45, band_m: 1.1, band: [0.19, 0.26, 0.16], level: Some(-2) }),
        puddles: Some(0.45),
        ..RoomParams::default()
    };
    // From the camera: the battens' faces 0.55 m under the ceiling (a hand under the beams), mid-bay.
    let y = height - camera - 0.55;
    let rows = [-14.0f32, -6.0, 2.0, 10.0, 18.0];
    let mut lights: Vec<LightParams> = rows.iter().enumerate().map(|(i, &z)| batten_row(&format!("Battens {}", i + 1), [0.0, y, z], width - 4.0)).collect();
    lights[2].key = true;
    // a bare tube shines up as well as down: each row's light on the ceiling and the beams over it, in eight
    // stretches a row (the ceiling is half a metre over them: each stretch lights it where it hangs)
    let stretch = (width - 4.0) / 8.0;
    for (i, &z) in rows.iter().enumerate() {
        lights.extend((0..8).map(|k| batten_uplight(&format!("Battens {} up {}", i + 1, k + 1), [(k as f32 - 3.5) * stretch, y + 0.06, z], stretch)));
    }
    let north_wall = south - 0.5 * depth + 0.03;
    lights.push(warning_lamp("Warning lamp", [6.0, 2.2 - camera, north_wall]));
    // The exit signs: one over each way out at the ends of the two lanes through the camera (on the walls, their
    // faces a box's depth off them, 2.2 m up, the arrow down: here), and over the lanes on the way there (hung, 2.3 m
    // up, facing the camera, the arrow up: straight on), each where no batten row stands behind it as the camera sees
    // it (a light does not hide the lights behind it).
    let [_, sign_h] = EXIT_SIGN_M;
    let (wall_y, hung_y) = (2.2 + 0.5 * sign_h - camera, 2.3 + 0.5 * sign_h - camera);
    let (here, on) = (PatternSvg::new(exit_svg(false)), PatternSvg::new(exit_svg(true)));
    let (north, south_wall, west) = (south - 0.5 * depth + 0.06, south + 0.5 * depth - 0.06, 0.06 - 0.5 * width);
    let lane_z = 3.5;
    let signs = [
        ("Exit sign north", [0.0, wall_y, north], vec3f(0.0, 0.0, 1.0), &here),
        ("Exit sign south", [0.0, wall_y, south_wall], vec3f(0.0, 0.0, -1.0), &here),
        ("Exit sign east", [-west, wall_y, lane_z], vec3f(-1.0, 0.0, 0.0), &here),
        ("Exit sign west", [west, wall_y, lane_z], vec3f(1.0, 0.0, 0.0), &here),
        ("Exit sign lane north", [0.0, hung_y, -8.0], vec3f(0.0, 0.0, 1.0), &on),
        ("Exit sign lane south", [0.0, hung_y, 12.0], vec3f(0.0, 0.0, -1.0), &on),
        ("Exit sign lane east", [10.0, hung_y, lane_z], vec3f(-1.0, 0.0, 0.0), &on),
        ("Exit sign lane west", [-10.0, hung_y, lane_z], vec3f(1.0, 0.0, 0.0), &on),
    ];
    lights.extend(signs.into_iter().map(|(name, at, front, svg)| exit_sign(name, at, front, svg)));
    in_room(31, room, lights)
}

/// A row of fluorescent battens across a parking deck (east to west), its middle at `middle_m` and `length_m`
/// long: a pattern light of one column of bars, each a 1.5 m tube 0.07 m wide in a narrow grey housing
/// (`PatternParams::housing`, drawn and lit by the room), one every 1.85 m, cold white, its face along the row and
/// looking straight down; diffuse, so the far tubes still glow as they turn edge-on.
fn batten_row(name: &str, middle_m: [f32; 3], length_m: f32) -> LightParams {
    let (fitting, between) = (1.5, 0.35);
    let fittings = (length_m / (fitting + between)).floor().max(1.0) as u32;
    let pattern = PatternParams {
        source: "bars".to_string(),
        cell_m: fitting,
        tube_m: 0.07,
        rows: fittings,
        columns: 1,
        gap_m: between,
        look: 1.0,
        mount_spacing_m: 0.0,
        mount_dim: 0.5,
        corner_dim: 0.0,
        housing: Some(0.5),
        ..PatternParams::default()
    };
    let [width_m, height_m] = natural_size_m(&pattern).unwrap_or([0.3, length_m]);
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(middle_m, vec3f(0.0, -1.0, 0.0), vec3f(1.0, 0.0, 0.0));
    let mut light = LightParams {
        name: name.to_string(),
        shape: "pattern".to_string(),
        intensity_ev: 4.5,
        kelvin: 7500.0,
        stand: Some(false),
        space: Some(SpaceParams { position_m: middle_m, yaw_deg, pitch_deg, roll_deg, width_m, height_m, beam: 0.0 }),
        pattern: Some(pattern),
        ..LightParams::default()
    };
    hold_face(&mut light);
    follow_face(&mut light);
    light
}

/// What a row of battens (`batten_row`) sends up past its housings: a face as long as the row and as wide as a
/// fitting, just over it and looking straight up, at about a third of the tubes' light. It lights the ceiling and
/// the beams; from below (the camera, the floor's mirror) its back is seen, which draws nothing.
fn batten_uplight(name: &str, middle_m: [f32; 3], length_m: f32) -> LightParams {
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(middle_m, vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0));
    let mut light = LightParams {
        name: name.to_string(),
        shape: "rect".to_string(),
        softness: 0.0,
        intensity_ev: 0.7,
        kelvin: 7500.0,
        stand: Some(false),
        space: Some(SpaceParams { position_m: middle_m, yaw_deg, pitch_deg, roll_deg, width_m: 0.28, height_m: length_m, beam: 0.0 }),
        ..LightParams::default()
    };
    follow_face(&mut light);
    light
}

/// A lit amber warning lamp, 0.25 x 0.3 m, flat on the north wall with its middle at `middle_m`, facing south.
fn warning_lamp(name: &str, middle_m: [f32; 3]) -> LightParams {
    let (yaw_deg, pitch_deg, roll_deg) = face_turn(middle_m, vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0));
    let mut light = LightParams {
        name: name.to_string(),
        shape: "rect".to_string(),
        softness: 0.25,
        intensity_ev: 3.0,
        rgb: Some([1.0, 0.42, 0.08]),
        stand: Some(false),
        space: Some(SpaceParams { position_m: middle_m, yaw_deg, pitch_deg, roll_deg, width_m: 0.25, height_m: 0.3, beam: 0.0 }),
        ..LightParams::default()
    };
    follow_face(&mut light);
    light
}

/// A country road in the late afternoon (2026-11-13), the first sky preset that brings the ground: two lanes of
/// asphalt at a third of their wear running north and bending left far ahead, grass beside them with the verge's
/// tufts standing up out of the thatch, and a W-beam guardrail on both sides. The sun stands 14 degrees up in the
/// west-south-west, across the road, so the west rail's shadow lies as a soft band over the asphalt, the crack
/// grooves, the patch steps and the big stones of the aggregate shade their far sides, and the rail's crests and the
/// posts' zinc catch the light. A few fair-weather cumulus for the sky.
fn country_road() -> HdriParams {
    let mut p = with_layer(sky(46, 14.0, 248.0, 10, 5, 16.1), CloudGenus::Cumulus, 0.2);
    p.sky.atmosphere.haze = 0.9;
    p.floor = Some(FloorParams {
        kind: "road".to_string(),
        seed: 46,
        detail_m: 40.0,
        lanes: 2,
        lane_width_m: Some(3.25),
        wear: 0.35,
        markings: true,
        beside: Some("grass".to_string()),
        curve: Some("left".to_string()),
        curve_radius_m: Some(300.0),
        curve_start_m: Some(80.0),
        guardrail: Some("both".to_string()),
        ..FloorParams::default()
    });
    p
}

/// Runway (2026-11-14): standing on the centre line of a 45 m runway 70 m past its threshold, on an October afternoon
/// with the sun 29.5 degrees up in the south-west, ahead and to the left down the runway (27: it runs west). Behind lie
/// the threshold bars and the 27 (upside down from here, as it reads to a pilot landing), ahead the centre line and
/// the touchdown zone's bars and rubber toward the horizon. The asphalt is an old airfield's as at Broumov (the owner's
/// map): cracked (Wear 0.55) and weathered (Weathering 1: pale rounded flecks in drifts, bare stretches, stretches of
/// other ages, pale repairs, a darker band where the wheels pass, its cracks sealed, its paint worn to faint grey
/// ghosts), a grey of about 0.07; mown autumn grass beside it (Dryness 0.45 under the field's own olive tint) running
/// to a far tree line of autumn broadleaves 500 m off behind the viewer and to the sides, with low wooded hills just
/// showing over it (no town, no props; the skyline's ranges are summits, so they are kept low rather than stand as
/// pale cones); broken cumulus 1.2 to 2.7 km up, the Cumulus preset's kept look (its own Density) at Size 4 km, a
/// few big masses with flat grey bases over the field as at Broumov (at its own 1.5 km many small heaps), their tops
/// sunlit and their bases lit by little of the sky (Sky light 0.25), over half the sky (Cover 0.55), the sun behind
/// the edge of one of them (seed 105), blue between them in clear air (haze 0.3), seen from the eye's height so the
/// far field keeps its green to the horizon. The near reach is 100 m, so the runway's paint is drawn as relief out
/// to 200 m and the far field starts that far off. Its paint at Weathering 1 is a faint ghost (an old airfield's
/// marks are mostly gone) and its grass mown short, right up to the pavement's edge.
fn runway() -> HdriParams {
    let mut p = with_layer(sky(71, 29.5, 218.8, 10, 12, 14.0), CloudGenus::Cumulus, 0.55);
    if let Some(layer) = p.sky.cloud_stack.as_mut().and_then(|stack| stack.layers.last_mut()) {
        layer.seed = 105;
        (layer.brightness, layer.sky_light) = (Some(1.0), Some(0.25));
        let cumulus = layer.cumulus.get_or_insert_with(CumulusParams::default);
        (cumulus.size_km, cumulus.tops_m) = (4.0, 2700.0);
    }
    p.sky.atmosphere.haze = 0.3;
    p.sky.atmosphere.viewer_height_m = Some(1.7);
    let props = ["pr_pyl", "pr_turb", "pr_crane", "pr_ind", "pr_church", "pr_town", "pr_lamp", "pr_bridge", "pr_fair", "pr_refl", "pr_ripple", "pr_mast", "pr_far", "pr_farm", "pr_coast", "pr_lake"];
    let land = [
        ("land", 1.0), ("sea_d", 0.0), ("horizon", 0.9), ("vfov", 20.0), ("haze", 0.0), ("mt_h", 0.02), ("mt_w", 0.9), ("mt_c", 0.6), ("mt_rug", 0.0), ("treeline", 0.3),
        ("ct_w", 0.0), ("tr_w", 0.6), ("tr_c", 0.82), ("tr_h", 0.02), ("tr_d", 0.6), ("tr_con", 0.1), ("autumn", 0.4), ("off", 0.0), ("off_dir", 0.82),
    ];
    p.skyline = Some(SkylineParams {
        on: true,
        seed: 5,
        turn_deg: 0.0,
        lights_by_day: 0.0,
        settings: props.iter().map(|key| (key.to_string(), 0.0)).chain(land.iter().map(|(key, value)| (key.to_string(), *value))).collect(),
    });
    p.floor = Some(FloorParams {
        kind: "road".to_string(),
        seed: 7,
        tint: [0.69, 0.69, 0.72],
        detail_m: 100.0,
        heading_deg: 270.0,
        wear: 0.55,
        dryness: 0.45,
        field_tint: Some([0.24, 0.2, 0.33]),
        markings: true,
        beside: Some("grass".to_string()),
        markings_style: Some("runway".to_string()),
        runway_width_m: Some(45.0),
        runway_number: Some(27),
        runway_threshold_m: Some(70.0),
        weathering: Some(1.0),
        overgrowth: Some(0.8),
        ..FloorParams::default()
    });
    p
}

/// Runway at night (2026-11-14): the Runway an October evening at eight, the sun 28.7 degrees down and no moon: a dark
/// night as the owner's pictures show it, judged at a night photograph's exposure (about EV 0.5, Auto off), where the
/// lights clip and the pavement and its paint show only where the runway's own lights fall on them or the paint
/// mirrors the lights ahead at the grazing look (`FloorModel::runway_sheen`); no clouds, a few
/// stars, a city's glow a low band over the horizon, highest in the west beyond the runway's end (light pollution of a
/// city of 600 000 100 km off: its glow 7 degrees up is under the owner's first picture's black sky there, where a
/// city 25 km off raised a brown dome to 30 degrees at his exposure), the sky dark above, and on flat land the
/// skyline's far villages. The viewer stands ON the runway (the owner's "just stand on the runway", 2026-11-25: the
/// runway's best-of), on its centre line 12 m past the threshold, on the threshold's bars, at the eye's 1.7 m (the
/// owner's choice): ahead the centre line and the edge rows run away to the far city's glow, the number and the
/// touchdown zone's blocks catching the lights standing beyond them; behind, 12 m off, the bar across the threshold
/// (seen from on the runway it shows its red, the runway end's: its green shines out along the approach only), the
/// green wing bars' backs either side and the approach lights beyond. The lights are
/// ICAO's colours and intensities (runway.rs, in the night's frame: Lights 0 EV): warm white edge rows every 30 m each
/// with its pool, the last 600 m amber; the touchdown zone's white barrettes; the centre row white, then red and
/// white, then red toward the end; PAPI's four red lights beside the aiming point; the red bar across the far end; the
/// parallel taxiway's blue edge and green centre lights to the left, the lit signs beside the runway and at its links;
/// the terminal's lit front (its concourse's glazing and its floodlit cladding) over its paved apron, the apron's
/// floodlights, two hangars with their doors open
/// and lit, the tower's cab; the town's street lamps and buildings climbing a hill beyond the runway's end and on the
/// level ground all round, the masts' red lights. As the owner's night pictures (a big lit airport's runway with its
/// paint whole, not the day's old airfield), without their lenses' spikes. With Wet ground (the weather's) every light
/// is mirrored in the wet pavement's one thin film as a long streak, and in the water standing in the touchdown
/// zone's worn wheel paths, under rain too; that still water also mirrors the terminal's front, the hangars' lit doors, the town's buildings and the
/// hill.
fn runway_at_night() -> HdriParams {
    let mut p = runway();
    (p.sky.sun.elevation_deg, p.sky.sun.azimuth_deg, p.sky.sun.hour) = (-28.7, 289.4, 20.0);
    p.sky.cloud_stack = None;
    p.sky.atmosphere.haze = 0.6;
    if let Some(floor) = p.floor.as_mut() {
        (floor.tint, floor.dryness, floor.field_tint, floor.weathering) = ([0.85, 0.85, 0.88], 0.2, None, None);
        floor.runway_lights_ev = None;
        floor.runway_threshold_m = Some(12.0);
    }
    let night = &mut p.sky.night;
    night.moon = false;
    (night.stars, night.star_brightness) = (0.4, 1.0);
    night.light_pollution = Some(LightPollutionParams { strength: 6.0, azimuth_deg: 270.0, distance_km: 100.0, lamps: 0.35, ..Default::default() });
    if let Some(skyline) = p.skyline.as_mut() {
        // flat land, a few trees, the far villages' lights (the town round the airport is the runway's own)
        skyline.turn_deg = -90.0;
        for (key, value) in [
            ("mt_h", 0.02), ("mt_w", 0.0), ("tr_w", 0.3), ("pr_far", 1.0), ("lights", 10.0), ("temp", 2300.0), ("haze", 0.3),
            ("vfov", 32.0), ("mt_rug", 0.5), ("treeline", 0.05), ("tr_c", 0.3), ("tr_h", 0.035), ("tr_d", 0.6), ("tr_con", 0.3), ("autumn", 0.5), ("off", 0.0),
            ("off_dir", 0.55),
        ] {
            skyline.settings.insert(key.to_string(), value);
        }
    }
    p
}

/// The eye `eye` metres over the ground for the floor and for the sky (the horizon's dip and the air over the ground
/// below it), both set here by the preset: a roof's eye is carried to the sky at build time where the sky names no
/// height of its own (`RoomParams::roof_eye`), a floor's is not, so the Floor entry's eye moves the ground and the
/// runway's lights but leaves the sky's horizon where the preset set it. The skyline keeps its own eye.
fn raised_eye(p: &mut HdriParams, eye: f32) {
    p.sky.atmosphere.viewer_height_m = Some(eye);
    if let Some(floor) = p.floor.as_mut() {
        floor.eye_m = eye;
    }
}

/// Runway approach at night (2026-11-20, the owner's "Yes, add them"): Runway at night seen as the owner's first
/// picture shows a runway, from 25 m over the extended centre line 50 m before the threshold (over the paved area 10 m
/// in from its outer edge, the approach lights' barrettes under the eye and just behind it: over the edge itself, its
/// straight end ran under the eye, and the map's lower half was asphalt to one side of a straight line through the
/// nadir and lawn to the other, a hard-edged rectangle of grass cut into the asphalt in the 360), looking down the runway: the threshold's bars across the
/// whole width (a 60 m runway: sixteen), the number, the touchdown zone's blocks in pairs and the dashed centre line,
/// the edge rows converging, each light a point with its pool, the centre row's white points, the taxiway's blue and
/// green off to the left and the terminal and the town beyond. Judged about 7.7 degrees down with 60 degrees across.
fn runway_approach_at_night() -> HdriParams {
    let mut p = runway_at_night();
    raised_eye(&mut p, 25.0);
    if let Some(floor) = p.floor.as_mut() {
        floor.runway_width_m = Some(60.0);
        floor.runway_threshold_m = Some(-50.0);
    }
    p
}

/// Runway at dusk (2026-11-20, the owner's "Yes, add them"): the owner's second picture: an October evening's blue
/// hour, the sun 6 degrees under the west-south-west horizon behind the viewer (measured against his picture from 4 to
/// 11 degrees down: deeper, this sky's low east grows browner, not bluer (blue over red there 1.6 at 6 degrees, 1.1 at
/// 7, 0.7 at 8; his 7.8 as shot, about 3 to 5 at a daylight balance: his 3 000 K lamps' halos show 0.24 to 0.41), and
/// the approach lights' pools on the grass in front of the barrettes outgrow his 1.5 to 2 times the twilight there (1.8
/// at 6 degrees, 4 at 7, 10 at 8; 1.4 at 5.5)), no moon, no clouds, the sky a twilight blue
/// to the horizon over the day's tree line and low wooded hills (Runway's skyline: here they stand ahead and hide the
/// town's lights on the level land round a lowland airfield, Hill 0), a few stars; a runway 09 (it runs east, away from
/// the sunset) seen from where the owner stood: 5 m over the approach's centre line 580 m before its threshold (from
/// his picture's geometry: its barrettes 30 m apart stand 70, 100, 130 m off at their lights' spacings, its crossbar,
/// 300 m before the threshold, about 270 m off, and the 45 m runway's threshold 1460 of his 2000 pixels across: a
/// 6.3 degree telephoto), along the approach lights' barrettes and their crossbar converging on the green threshold
/// bar and its wing bars, the runway's paint and its edge rows beyond, the grass either side lit by the twilight. The
/// runway as at night (its paint whole, its lights ICAO's), the lights under a sky lifted 5 EV less than the night's
/// as dim against it as out there (`RunwayLights::frame`): so seen with the night's camera (the night's EV 0.5 here
/// is EV 5.5) the sky is a twilight blue and the lights clip as at night.
fn runway_at_dusk() -> HdriParams {
    let mut p = runway();
    (p.sky.sun.elevation_deg, p.sky.sun.azimuth_deg, p.sky.sun.hour) = (-6.0, 265.5, 17.85);
    p.sky.cloud_stack = None;
    p.sky.atmosphere.haze = 0.6;
    raised_eye(&mut p, 5.0);
    if let Some(floor) = p.floor.as_mut() {
        (floor.tint, floor.dryness, floor.field_tint, floor.weathering) = ([0.85, 0.85, 0.88], 0.2, None, None);
        floor.heading_deg = 90.0;
        floor.runway_number = Some(9);
        floor.runway_threshold_m = Some(-580.0);
        floor.runway_hill_m = Some(0.0);
    }
    let night = &mut p.sky.night;
    night.moon = false;
    (night.stars, night.star_brightness) = (0.4, 1.0);
    if let Some(skyline) = p.skyline.as_mut() {
        // the tree line all round and dense, in front of the town's lamps on the level ground behind it
        for (key, value) in [("tr_w", 1.0), ("tr_d", 0.9), ("tr_h", 0.02), ("treeline", 0.3)] {
            skyline.settings.insert(key.to_string(), value);
        }
    }
    p
}

/// A calm lake on an August evening (2026-11-14), open water all round and a low far shore 400 m off as a dark line on
/// the horizon. The sun stands 2.7 degrees up in the west-north-west, low enough to turn the light gold, and a clear
/// gap lets it lay its glitter path across the ripples; the clouds are high (cirrus at 9 km, a thin altocumulus deck
/// at 4 km with cells of 800 m) because a cumulus layer would stand in front of a sun this low. The air is clear
/// (haze 0.6) and the viewer stands at the eye's height, so the far shore keeps its own colour instead of the haze's.
fn evening_lake() -> HdriParams {
    let p = with_layer(sky(49, 2.7, 289.2, 8, 10, 18.88), CloudGenus::Cirrus, 0.3);
    let mut p = with_layer(p, CloudGenus::Altocumulus, 0.2);
    if let Some(layer) = p.sky.cloud_stack.as_mut().and_then(|stack| stack.layers.last_mut()) {
        layer.altocumulus.get_or_insert_with(AltocumulusParams::default).cell_m = 800.0;
    }
    p.sky.atmosphere.haze = 0.6;
    p.sky.atmosphere.viewer_height_m = Some(1.7);
    p.sky.sun_disc.softness = 0.25;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    p.floor = Some(FloorParams {
        kind: "lake".to_string(),
        far_shore_m: 400.0,
        shore: 0.0,
        ..FloorParams::default()
    });
    p
}

/// Desert dunes: a sand sea on a winter morning, the viewer on a dune's crest. The sun stands 15.8 degrees up in the
/// south-south-east, upwind of seed 61's slip faces, so the 32-degree faces fall into deep shade toward the sun and the
/// wind ripples throw their lee shadows across the near sand. Desert dust at haze 1.8 pales the sky toward the horizon
/// and keeps the antisolar horizon and the sun-facing sand under clipping; the sand is tinted to 0.72 (a dune sand's
/// albedo, not a beach's), and a thin streak of cirrus low in the north.
fn desert_dunes() -> HdriParams {
    let mut p = with_layer(sky(62, 15.8, 149.8, 12, 15, 9.8), CloudGenus::Cirrus, 0.15);
    p.sky.atmosphere.haze = 1.8;
    p.sky.atmosphere.aerosol = Some("desert".to_string());
    p.floor = Some(FloorParams {
        kind: "sand".to_string(),
        seed: 61,
        tint: [0.72, 0.72, 0.72],
        ripples: 0.5,
        dunes: 0.8,
        ..FloorParams::default()
    });
    p
}

/// A city at dusk (2026-11-14): a late-July evening with the sun 4.6 degrees under the north-west horizon, the
/// skyline's city across a calm lake in front of the last warm band, every window and street lamp lit (Intensity 10,
/// Lit windows 1: by twilight they must stand against a sky still far brighter than night) and mirrored in the water,
/// the towers taller, denser and nearer than the default town; a few mountains, a bridge and a factory round the rest
/// of the shore, a town glow toward the city and no moon. The lake reaches all round (shore 0). The town's light is a
/// 2020s city's (2026-11-20, was seven tenths sodium): a tenth sodium, the rest white LED at 3500 K.
fn city_at_dusk() -> HdriParams {
    let mut p = sky(47, -4.6, 303.7, 7, 25, 20.0);
    p.sky.atmosphere.haze = 1.2;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 0.4;
    night.star_brightness = 2.0;
    night.light_pollution = Some(LightPollutionParams { strength: 10.0, azimuth_deg: 320.0, distance_km: 8.0, ..Default::default() });
    let settings = [("ct_h", 1.6), ("ct_d", 0.85), ("ct_r", 0.5), ("ct_w", 0.35), ("size", 1.3), ("mt_w", 0.25), ("win_d", 1.0), ("lights", 10.0), ("glow", 1.0)];
    p.skyline = Some(SkylineParams {
        on: true,
        seed: 12,
        turn_deg: -50.0,
        lights_by_day: 0.0,
        settings: settings.iter().map(|(key, value)| (key.to_string(), *value)).collect(),
    });
    p.floor = Some(FloorParams { kind: "lake".to_string(), shore: 0.0, ..FloorParams::default() });
    p
}

/// A tropical island's beach in the late morning (2026-11-15, after the island proof): the viewer on the dry coral sand
/// 6 m up from the lagoon's edge, the sea toward the north-west and the island behind, the beach curving away both
/// ways; trade-wind cumulus in clear maritime air, the Cumulus preset's kept look (the cloud look runner's cu3: 1.2 to
/// 2.4 km up, its own Size 1.5 km, as Runway and Rooftop take it) over 0.15 of the sky: separate heaps over the blue,
/// fewer and smaller toward the horizon (at Size 0.8 km from 600 m over 0.22 the far heaps piled into a grey band that
/// the lagoon mirrored, and the near ones stood overhead as soft smudges), at Brightness 1.8: under this high sun the
/// heaps are seen from their sunlit side, 40 to 118 degrees round from the sun, where the volume's light (its three
/// octaves of forward-led phase) gives their brightest faces 0.42 to 0.65 of a white card square to the sun, so at the
/// grey card's exposure they stood no brighter than the sunlit coral sand (0.75 against 0.67-0.74) and read dull grey;
/// thick cumulus faces lit square on are about 0.8 to 0.9 of it. The sun 40 degrees up in the east, mid-morning, falls
/// on the beach from over the land, 146 degrees round from the sea; its clock a March morning on a Maldivian atoll
/// (4.2 N, 73.5 E), 08:56, where it stands there then (40.0 degrees up, 96.4 round). (It stood at 55.7, as in the proof;
/// judged beside Mondello's churned sand under its 25 degree sun, the 40 degree sun shades every hollow of the trodden
/// beach as Mondello's does, where the high sun flattened them, and lights the sand 0.77 times as much against the sky
/// the lagoon mirrors: the lagoon from standing 0.35 of the sand's light at 1-2 degrees down under the high sun,
/// 0.42-0.45 under this one; Mondello's sea 0.57.) The trade wind at 6 m/s over the sea (a ruffled lagoon, the swell
/// breaking on the reef). The viewer stands at the eye's height, so the sea is seen through the air over its own
/// distance: the reef's breakers and the ocean's deep blue line under the horizon keep their own colour (without it the
/// ground blends into the horizon's haze over its last 3 degrees, and the far lagoon, the reef and the ocean came out
/// haze-white). On the beach's land side (2026-11-26, his words: "i want to be on the beach seeing the palms on one
/// side, but the sea on the other") stand the mesh carrier's coconut palms, its coastal bush and the strand's litter
/// (`floor.props`), laid out as the island proof laid them and rolled onto the island's curved shore
/// (`BeachShore::rolled`): a dozen palms on the open sand 6 to 15 m up the beach from the eye, leaning out over it,
/// fourteen 2 to 11 m into the bush and fourteen more behind them, the bush's front 2 m inside the vegetation line (the
/// eye stands 11 m short of it) along 220 m of the shore, round the island's curve both ways; the fresh wrack line's
/// driftwood, fronds and husks 2.2 m down the beach and the older line a few metres up, husks under the crowns. The sea
/// is the other way.
fn tropical_beach() -> HdriParams {
    let mut p = with_layer(sky(63, 40.0, 96.4, 3, 15, 8.94), CloudGenus::Cumulus, 0.15);
    let sun = &mut p.sky.sun;
    (sun.latitude, sun.longitude, sun.tz_offset) = (4.2, 73.5, 5.0);
    if let Some(layer) = p.sky.cloud_stack.as_mut().and_then(|stack| stack.layers.last_mut()) {
        layer.cumulus.get_or_insert_with(CumulusParams::default).tops_m = 2400.0;
        layer.brightness = Some(1.8);
    }
    p.sky.atmosphere.haze = 0.6;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(1.7);
    p.floor = Some(FloorParams {
        kind: "beach".to_string(),
        seed: 7,
        beach_water_m: Some(6.0),
        beach_heading_deg: Some(310.0),
        beach_width_m: Some(17.0),
        beach_wrack: Some(0.5),
        beach_wind_ms: Some(6.0),
        // (each line along the shore, 140 degrees round so its front faces the sea at 310; metres up the beach from the
        // eye s at (0.766 s, -0.643 s) east and north)
        props: Some(super::PropsParams {
            items: vec![
                prop("palms", 4.6, -3.9, 140.0, 3, 70.0, Some(12)),
                prop("palms", 10.0, -8.4, 140.0, 11, 200.0, Some(14)),
                prop("palms", 16.9, -14.1, 140.0, 17, 220.0, Some(14)),
                prop("bush", 10.0, -8.4, 140.0, 5, 220.0, None),
                prop("beach litter", -1.7, 1.4, 140.0, 7, 100.0, Some(60)),
            ],
        }),
        ..FloorParams::default()
    });
    p
}

/// A line of the mesh carrier's things on the ground (`floor.props`): `shape` (PROP_SHAPE_NAMES) along `length` metres
/// through the point `east` and `north` metres from the eye, turned `turn` degrees (its front faces the side the line's
/// way turns right to), of `seed`, `count` of them where the shape takes a count.
fn prop(shape: &str, east: f32, north: f32, turn: f32, seed: u32, length: f32, count: Option<u32>) -> super::PropItem {
    super::PropItem { shape: shape.to_string(), east_m: east, north_m: north, turn_deg: Some(turn), seed: Some(seed), length_m: Some(length), count, ..super::PropItem::default() }
}

/// A desert oasis (2026-11-26, his decision of 2026-11-25: "it looks good enough to be a dessert oase", made a preset as
/// it looks, with no further work on its look): the mesh carrier's palm test ground as it stood at the integration, two
/// groups of coconut palms, the coastal bush between them and the strand's litter on Desert dunes' sand laid flat (Dunes
/// 0) and paled to 0.8, the eye 1.7 m over it; the sun 55 degrees up in the south-west in clear maritime air (haze 0.6)
/// with scattered low cumulus over 0.22 of the sky (600 m to 1.5 km, Size 0.8 km). The sun is manual; its clock (which
/// the map does not read) is set where that sun stands.
fn desert_oasis() -> HdriParams {
    let mut p = desert_dunes();
    p.rotation_deg = 0.0;
    (p.sky.sun.elevation_deg, p.sky.sun.azimuth_deg) = (55.0, 240.0);
    // (its clock where the sun stands so: a mid-September afternoon at 23 N on the prime meridian, 13:54)
    let sun = &mut p.sky.sun;
    (sun.month, sun.day, sun.hour, sun.latitude) = (9, 15, 13.9, 23.0);
    p.sky.atmosphere.haze = 0.6;
    p.sky.atmosphere.aerosol = Some("maritime".to_string());
    p.sky.atmosphere.viewer_height_m = Some(1.7);
    let stack = p.sky.cloud_stack.get_or_insert_with(|| CloudStackParams { cover: 1.0, ..CloudStackParams::default() });
    stack.layers.clear();
    let mut layer = CloudLayerParams::new(CloudGenus::Cumulus, &[], p.seed);
    layer.name = "Cumulus 1".to_string();
    layer.seed = 5040563;
    layer.cover = Some(0.22);
    let cumulus = layer.cumulus.get_or_insert_with(CumulusParams::default);
    (cumulus.base_m, cumulus.tops_m, cumulus.size_km) = (600.0, 1500.0, 0.8);
    stack.layers.push(layer);
    if let Some(floor) = p.floor.as_mut() {
        floor.dunes = 0.0;
        floor.tint = [0.8, 0.8, 0.8];
        floor.eye_m = 1.7;
        floor.props = Some(super::PropsParams {
            items: vec![
                prop("palms", -10.0, 0.0, 0.0, 3, 70.0, Some(12)),
                prop("palms", -25.0, 0.0, 0.0, 11, 120.0, Some(10)),
                prop("bush", -13.0, 0.0, 0.0, 5, 120.0, None),
                prop("beach litter", 4.0, 0.0, 0.0, 7, 60.0, None),
            ],
        });
    }
    p
}

/// The summit with the ruin (lane SUMMIT, his go of 2026-11-28: "ja ga verdomme aan de slag ermee"; the stones proof at
/// the bar 2026-11-18, his "Zo laten" on its light): a broad bedrock top 2400 m up with a roofless chapel ruin north
/// of the viewer, loose stone, tussocks, dwarf shrubs and old snow in its hollows (the prop "summit ruin", summit/mod.rs:
/// the ground round the viewer is the summit's mesh, the Mountain kind's floor the flank and the valley past it); a
/// clear high sun 35 degrees up in the south-east (130), as the proof's (measured inside pizzo_pernice and alps_field:
/// sun to sky 4.1; here 2.66 to 0.53-0.61 on a level white card), a few small humilis low over the ranges (0.7 km over
/// the top, a cover of 0.01) and thin cirrus fibres; the valley's ranges below the horizon (the Mountain kind at a 1.4 km
/// drop, rugged, snow on its high slopes, its rock darkened to the summit's grey-brown) and the skyline's ranges past
/// them (no town, trees or props: dry late-summer slopes, snow above 1200 m and the high ones white, in haze), the strip
/// standing on the valley's floor (`Env::strip_look`). The
/// engine's map stands 1.68 EV over the proof's light scale: the proof's sheets are this map seen at -2.43 EV. The sun is manual; its clock (which
/// the map does not read) is a mid-September morning at 46 N where that sun stands.
fn summit_with_ruin() -> HdriParams {
    let mut p = sky(83, 35.0, 130.0, 9, 16, 9.35);
    p.sky.sun.latitude = 46.0;
    p.sky.atmosphere.haze = 0.55;
    p.sky.atmosphere.viewer_height_m = Some(1.7);
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let stack = p.sky.cloud_stack.get_or_insert_with(|| CloudStackParams { cover: 1.0, ..CloudStackParams::default() });
    stack.layers.clear();
    let mut humilis = CloudLayerParams::new(CloudGenus::Cumulus, &[], 83);
    humilis.name = "Cumulus humilis".to_string();
    humilis.species = Some("humilis".to_string());
    humilis.seed = 8301;
    humilis.cover = Some(0.01);
    let cumulus = humilis.cumulus.get_or_insert_with(CumulusParams::default);
    (cumulus.base_m, cumulus.tops_m, cumulus.size_km) = (700.0, 950.0, 0.6);
    stack.layers.push(humilis);
    let mut cirrus = CloudLayerParams::new(CloudGenus::Cirrus, &[], 83);
    cirrus.name = "Cirrus".to_string();
    cirrus.seed = 8302;
    cirrus.cover = Some(0.15);
    stack.layers.push(cirrus);
    let off = ["ct_w", "tr_w", "treeline", "pr_pyl", "pr_turb", "pr_crane", "pr_ind", "pr_church", "pr_town", "pr_lamp", "pr_bridge", "pr_fair", "pr_refl", "pr_ripple", "pr_mast", "pr_far", "pr_farm", "pr_coast", "pr_lake", "sea_d"];
    let ranges = [
        ("land", 1.0), ("horizon", 0.9), ("mt_h", 0.127), ("mt_w", 1.0), ("mt_c", 0.5), ("mt_rug", 1.0), ("snow_line", 1200.0),
        ("dryness", 0.85), ("autumn", 0.6), ("winter", 0.3), ("near_rise", 4000.0), ("haze", 0.4),
    ];
    p.skyline = Some(SkylineParams {
        on: true,
        seed: 5,
        turn_deg: 0.0,
        lights_by_day: 0.0,
        settings: off.iter().map(|key| (key.to_string(), 0.0)).chain(ranges.iter().map(|(key, value)| (key.to_string(), *value))).collect(),
    });
    p.floor = Some(FloorParams {
        kind: "mountain".to_string(),
        seed: 83,
        // (the Mountain kind's own summit stands under the summit's mesh: the eye is 1.7 m over the mesh's rock, and
        // the kind's crown and its stones well under it, so they never show through)
        eye_m: 5.0,
        drop_m: 1400.0,
        ruggedness: 1.0,
        snow_line: 0.6,
        tint: [0.42, 0.38, 0.36],
        props: Some(super::PropsParams { items: vec![prop("summit ruin", 0.0, 0.0, 0.0, 83, 2.0, None)] }),
        ..FloorParams::default()
    });
    p
}

/// The city at night (2026-11-22, the owner's lane B1: the city at night at its best): City at dusk's place two hours
/// later, at ten in the evening with the sun 19 degrees down, the viewer on its lake's shore 3 km from the centre of a
/// city of 1.6 million in 4 km (inside it: its sky lit all round, brightest low over the towers, 0.036 cd/m2 at the
/// zenith where a dense city's clear sky measures 0.03 to 0.07). Half the skyline's windows are lit (Lit windows 0.5:
/// offices at night, where the dusk lights them all to stand against its sky) at Intensity 10 (a lit window 10 to 27
/// cd/m2, real ones 10 to 50), mirrored in the water, the walls lit by the city; a clear sky with few stars and no moon.
/// Its town's light is a 2020s city's, as City at dusk's.
fn city_at_night() -> HdriParams {
    let dusk = city_at_dusk();
    let mut p = sky(47, -19.1, 328.5, 7, 25, 22.0);
    p.sky.atmosphere = dusk.sky.atmosphere;
    p.sky.night = dusk.sky.night;
    p.sky.night.light_pollution = Some(LightPollutionParams { strength: 16.0, azimuth_deg: 320.0, distance_km: 3.0, radius_km: Some(4.0), ..Default::default() });
    p.skyline = dusk.skyline.map(|mut skyline| {
        skyline.settings.insert("win_d".to_string(), 0.5);
        skyline
    });
    p.floor = dusk.floor;
    p
}

/// A mid-January night on a snow field: a strong rayed aurora arc (Strength 7, about 350 kR) across the whole
/// northern sky, its lower border 16 degrees up, green with faint violet tops (a little of the red and nitrogen
/// lines over the classic mix), and a second, dimmer arc under it. A waning gibbous moon 18 degrees up in the
/// south-southeast, kept at 0.75 so the aurora stays the brightest thing in the north, is the key: it lights the
/// snow and its footprints and thins the stars. Reads as a night photograph at view EV 6, as Starry night does.
fn northern_lights() -> HdriParams {
    let mut p = sky(61, -62.0, 323.5, 1, 15, 23.0);
    p.sky.atmosphere.haze = 0.6;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = true;
    night.moon_elevation_deg = 18.0;
    night.moon_azimuth_deg = 165.0;
    night.moon_size_deg = 0.52;
    night.moon_brightness = 0.75;
    night.stars = 0.6;
    night.star_brightness = 1.2;
    night.glow_strength = 1.5;
    night.aurora = Some(AuroraParams {
        strength: 7.0,
        color: "custom".to_string(),
        mix: [1.0, 0.06, 0.06],
        direction_deg: 0.0,
        height_deg: 16.0,
        width_deg: 180.0,
        folds: 0.3,
        rays: 0.8,
        seed: 7,
        ..AuroraParams::default()
    });
    p.floor = Some(FloorParams {
        kind: "snow".to_string(),
        seed: 61,
        ..FloorParams::default()
    });
    p
}

/// A moonless late-July night far from town (2026-11-14): at 22 h the sun is 19 degrees down, past astronomical
/// twilight, and the Milky Way's core stands on the meridian due south (turn 116), lifted 12 degrees (a sky as from
/// about 33 degrees north) so the bulge and the Great Rift clear the horizon glow. Dense stars, a stronger airglow, and
/// the nebulas at Realism 0.45, between the eye and a short exposure. The viewer stands on a jetty in open, still water
/// (shore 0, ripples 0.05) with a low bank 400 m off, so the band mirrors in the lake all round. Judged at +7 EV.
fn milky_way() -> HdriParams {
    let mut p = sky(6, -19.4, 328.4, 7, 25, 22.0);
    p.sky.atmosphere.haze = 0.6;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 1.0;
    night.star_brightness = 2.0;
    night.glow_strength = 2.0;
    night.milky_way = Some(MilkyWayParams {
        tilt_deg: -12.0,
        dust: 0.6,
        ..MilkyWayParams::default()
    });
    night.nebulas = Some(NebulaParams {
        amount: 0.8,
        realism: 0.45,
        ..NebulaParams::default()
    });
    p.floor = Some(FloorParams {
        kind: "lake".to_string(),
        seed: 7,
        far_shore_m: 400.0,
        lake_ripples: 0.05,
        shore: 0.0,
        ..FloorParams::default()
    });
    p
}

/// A ringed gas giant rising over an airless moon (plan hdri-space, scene 1): open space, so the sky is black with the
/// stars and the dense star grain drawn beside the sun; the sun a Sun-like star 1.5 degrees across 25 degrees up
/// behind the viewer's right (an October morning's at 45 N), the key, with its little bloom; a Saturn-style giant 35
/// degrees across, its pole tilted toward the viewer's left, 24 degrees up due north, gibbous, its rings open about 20
/// degrees, the giant's shadow across them behind it and theirs on its cloud tops; the ground the Moon floor's grey
/// dust with craters of every size and rocks, hills standing over its near horizon, lit by the star alone.
fn ringed_giant_over_a_moon() -> HdriParams {
    let mut p = sky(11, 25.0, 130.0, 10, 11, 8.85);
    p.sky.open_space = Some(true);
    p.sky.sun_disc.size_deg = 1.5;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 1.0;
    night.glow_strength = 0.0;
    night.star_grain = Some(StarGrainParams::default());
    // (the star where the manual sun stands: it is the sun)
    let sun = SkyBodyParams {
        kind: "star".to_string(),
        azimuth_deg: 130.0,
        elevation_deg: 25.0,
        size_deg: 1.5,
        pole_elevation_deg: 80.0,
        seed: 4,
        giant: None,
        star: Some(StarParams::default()),
        ..SkyBodyParams::default()
    };
    let giant = SkyBodyParams {
        azimuth_deg: 0.0,
        elevation_deg: 24.0,
        size_deg: 35.0,
        pole_azimuth_deg: 200.0,
        pole_elevation_deg: 43.0,
        seed: 11,
        giant: Some(GasGiantParams { style: "saturn".to_string(), rings: Some(RingParams::default()), ..GasGiantParams::default() }),
        ..SkyBodyParams::default()
    };
    // the small moon up to the giant's left, nearer than the giant (its light on the moon's night side)
    let moon = SkyBodyParams {
        kind: "rocky moon".to_string(),
        azimuth_deg: 327.0,
        elevation_deg: 38.0,
        size_deg: 3.2,
        pole_elevation_deg: 80.0,
        seed: 5,
        order: 1.0,
        giant: None,
        rocky: Some(RockyMoonParams::default()),
        distance: Some(0.3),
        ..SkyBodyParams::default()
    };
    p.sky.bodies = Some(vec![sun, giant, moon]);
    // the deep sky: the star field's band and rifts, faint violet clouds behind the giant two stops under their own
    // level, and a few galaxies
    night.space_nebula = Some(SpaceNebulaParams { level_ev: -2.0, galaxies: 24.0, seed: 3, clouds: vec![whole_sky_nebula()], ..SpaceNebulaParams::default() });
    p.floor = Some(FloorParams {
        kind: "moon".to_string(),
        // (a broad massif standing beyond the plain left of the giant, 6 to 7 degrees high 18 km off, the rings' foot
        // open under the giant, massifs of 5 to 12 degrees all round the rest of the horizon)
        seed: 177,
        ..FloorParams::default()
    });
    p
}

/// The whole-sky nebula of the space presets: clouds of about 19 degrees filling a little under half the sky round 30
/// hot stars, a third of them curled, the near dust in front and a fine grain in the glow.
fn whole_sky_nebula() -> SpaceCloudParams {
    SpaceCloudParams { seed: 5, radius_deg: 19.0, cover: 0.45, dust: 0.6, stars: 30.0, swirl: 2.5, glitter: 0.5, ..SpaceCloudParams::default() }
}

/// Inside a nebula (plan hdri-space, scene 2): open space with no ground, the whole sky a nebula seen from inside (its
/// far haze, gas round hot stars, near dust), an emission cloud with its dust lane low in the north-west, a wall of
/// pillars under the north-east horizon pointing up at its star, a blue reflection cloud round a few bright stars high
/// in the south-west, and forty galaxies behind; a blue-white star 2.5 degrees across 19 degrees up in the south-south-
/// east is the key (a December morning's sun at 45 N), a Jupiter-style giant 6 degrees across stands over the pillars,
/// nearly full, and a rocky moon 3.5 degrees across beside the star shows a thin crescent.
fn inside_a_nebula() -> HdriParams {
    let mut p = sky(12, 19.05, 160.1, 12, 21, 10.6);
    p.sky.open_space = Some(true);
    p.sky.sun_disc.size_deg = 2.5;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    // (not the night's moon, which lets the stars and the clouds through its dark side: the rocky moon body below)
    night.moon = false;
    night.stars = 1.0;
    night.glow_strength = 0.0;
    night.star_grain = Some(StarGrainParams::default());
    let cloud = |kind: &str, azimuth_deg: f32, elevation_deg: f32, radius_deg: f32, roll_deg: f32, seed: u32| SpaceCloudParams {
        kind: kind.to_string(),
        azimuth_deg,
        elevation_deg,
        radius_deg,
        roll_deg,
        seed,
        ..SpaceCloudParams::default()
    };
    night.space_nebula = Some(SpaceNebulaParams {
        clouds: vec![
            whole_sky_nebula(),
            SpaceCloudParams { dust: 1.0, ..cloud("emission", 320.0, 12.0, 30.0, 15.0, 1) },
            SpaceCloudParams { stars: 4.0, ..cloud("pillars", 42.0, -8.0, 20.0, 348.0, 3) },
            SpaceCloudParams { stars: 5.0, brightness: 3.0, ..cloud("reflection", 205.0, 32.0, 11.0, 0.0, 2) },
        ],
        ..SpaceNebulaParams::default()
    });
    // (the star where the manual sun stands: it is the sun)
    let sun = SkyBodyParams {
        kind: "star".to_string(),
        azimuth_deg: 160.1,
        elevation_deg: 19.05,
        size_deg: 2.5,
        pole_elevation_deg: 80.0,
        seed: 6,
        giant: None,
        star: Some(StarParams { kelvin: 9500.0, ..StarParams::default() }),
        ..SkyBodyParams::default()
    };
    let giant = SkyBodyParams {
        azimuth_deg: 30.0,
        elevation_deg: 10.0,
        size_deg: 6.0,
        pole_azimuth_deg: 200.0,
        pole_elevation_deg: 70.0,
        seed: 7,
        order: 1.0,
        giant: Some(GasGiantParams::default()),
        ..SkyBodyParams::default()
    };
    // a rocky moon beside the star, a thin crescent, nearer than the giant
    let moon = SkyBodyParams {
        kind: "rocky moon".to_string(),
        azimuth_deg: 97.0,
        elevation_deg: 28.0,
        size_deg: 3.5,
        pole_elevation_deg: 75.0,
        seed: 8,
        order: 2.0,
        giant: None,
        rocky: Some(RockyMoonParams::default()),
        distance: Some(0.5),
        ..SkyBodyParams::default()
    };
    p.sky.bodies = Some(vec![sun, giant, moon]);
    p
}

/// Red dwarf (plan hdri-space, scene 3): open space with no ground; a red dwarf 3000 K and 18 degrees across with its
/// starspots low in the east-north-east is the key at its real light (a June morning's sun at 45 N), so the scene is
/// lit orange-red; its earthlike world 44 degrees across stands just under the horizon to the north-north-east, a fat
/// crescent (its day side under the red light, the glint on its sea, its thin air's rim), and a small rocky moon in
/// front of it, nearer, lit as a crescent too with the world's light on its night side. The star field and faint
/// violet clouds three stops under their own level lie behind.
fn red_dwarf() -> HdriParams {
    let mut p = sky(13, 18.2, 75.23, 6, 11, 6.2);
    p.sky.open_space = Some(true);
    p.sky.sun_disc.size_deg = 18.0;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 1.0;
    night.glow_strength = 0.0;
    night.star_grain = Some(StarGrainParams::default());
    night.space_nebula = Some(SpaceNebulaParams { level_ev: -3.0, galaxies: 20.0, seed: 9, clouds: vec![whole_sky_nebula()], ..SpaceNebulaParams::default() });
    // (the star where the manual sun stands: it is the sun)
    let sun = SkyBodyParams {
        kind: "star".to_string(),
        azimuth_deg: 75.23,
        elevation_deg: 18.2,
        size_deg: 18.0,
        pole_azimuth_deg: 70.0,
        pole_elevation_deg: 78.0,
        seed: 12,
        giant: None,
        star: Some(StarParams { kelvin: 3000.0, spots: 1.5, ..StarParams::default() }),
        ..SkyBodyParams::default()
    };
    let world = SkyBodyParams {
        kind: "earthlike world".to_string(),
        azimuth_deg: 18.0,
        elevation_deg: -4.0,
        size_deg: 44.0,
        pole_azimuth_deg: 160.0,
        pole_elevation_deg: 68.0,
        spin_deg: 40.0,
        seed: 21,
        order: 1.0,
        giant: None,
        world: Some(WorldParams { land: 0.35, ..WorldParams::default() }),
        ..SkyBodyParams::default()
    };
    let moon = SkyBodyParams {
        kind: "rocky moon".to_string(),
        azimuth_deg: 4.0,
        elevation_deg: 31.0,
        size_deg: 2.8,
        pole_elevation_deg: 80.0,
        seed: 14,
        order: 2.0,
        giant: None,
        rocky: Some(RockyMoonParams { albedo: 0.14, ..RockyMoonParams::default() }),
        distance: Some(0.4),
        ..SkyBodyParams::default()
    };
    p.sky.bodies = Some(vec![sun, world, moon]);
    p
}

/// Black hole (plan hdri-space, the owner's wish of 2026-11-15: "de ruimte kan dus ook gewoon zonder vloer zijn"):
/// floating in open space with no ground and no planet. A black hole whose shadow is 10 degrees across (a viewer some
/// 30 of its Schwarzschild radii away) stands 6 degrees up in the north, its thin hot disk out to 14 radii seen nearly
/// edge-on, brighter where its gas comes toward the viewer, its far side bent up over the shadow and its underside under
/// it, the photon ring round the shadow; the star field, a faint whole-sky nebula and galaxies behind it are bent round it
/// (stars drawn out into arcs, an Einstein ring, a second image of the sky squeezed against the shadow). A small white
/// star low in the south-south-east is the key (a December morning's sun at 45 N).
fn black_hole() -> HdriParams {
    let mut p = sky(14, 19.05, 160.1, 12, 21, 10.6);
    p.sky.open_space = Some(true);
    p.sky.sun_disc.size_deg = 1.0;
    p.sky.clouds.coverage = 0.0;
    p.sky.clouds.cirrus = 0.0;
    let night = &mut p.sky.night;
    night.moon = false;
    night.stars = 1.0;
    night.glow_strength = 0.0;
    night.star_grain = Some(StarGrainParams::default());
    night.space_nebula = Some(SpaceNebulaParams { level_ev: -2.0, galaxies: 60.0, seed: 15, clouds: vec![whole_sky_nebula()], ..SpaceNebulaParams::default() });
    // (the star where the manual sun stands: it is the sun)
    let sun = SkyBodyParams {
        kind: "star".to_string(),
        azimuth_deg: 160.1,
        elevation_deg: 19.05,
        size_deg: 1.0,
        seed: 16,
        giant: None,
        star: Some(StarParams::default()),
        ..SkyBodyParams::default()
    };
    let hole = SkyBodyParams {
        kind: "black hole".to_string(),
        azimuth_deg: 0.0,
        elevation_deg: 6.0,
        size_deg: 10.0,
        seed: 17,
        giant: None,
        hole: Some(BlackHoleParams::default()),
        ..SkyBodyParams::default()
    };
    p.sky.bodies = Some(vec![sun, hole]);
    p
}

/// `light` as a small 3D model (space.rs `to_3d`: placed where its 2D direction and size put it in `room`), its
/// face turned `yaw_deg` toward the camera's right (past 90 the camera sees its back), as the preset's room draws it
/// (light_model.rs): its housing, its stand and what hangs behind its face.
fn modelled(mut light: LightParams, room: &RoomParams, yaw_deg: f32) -> LightParams {
    to_3d(&mut light, Some(room));
    if let Some(space) = light.space.as_mut() {
        space.yaw_deg = yaw_deg;
    }
    follow_face(&mut light);
    light
}

/// `light` with its modifier changed by `f`.
fn modified(mut light: LightParams, f: impl FnOnce(&mut ModifierParams)) -> LightParams {
    if let Some(modifier) = light.modifier.as_mut() {
        f(modifier);
    }
    light
}

/// `light` with `shape`.
fn shaped(mut light: LightParams, shape: &str) -> LightParams {
    light.shape = shape.to_string();
    light
}

/// The grey cyc the close-up kit presets stand in (Open boxes, Umbrellas): a rounded back wall under a dark ceiling.
fn kit_cyc(floor: [f32; 3], wall: [f32; 3]) -> RoomParams {
    RoomParams {
        width_m: 11.0,
        depth_m: 11.0,
        height_m: 4.8,
        cove_m: 1.5,
        cove_walls: "back".to_string(),
        floor,
        wall,
        ceiling: [0.05; 3],
        floor_gloss: 0.08,
        floor_roughness: 0.55,
        floor_material: Some("epoxy".to_string()),
        wall_material: Some("plaster".to_string()),
        wear: Some(0.1),
        ..RoomParams::default()
    }
}

/// The reflectors up close (2026-11-13), as small 3D models on their holder arms, the cards turned a little so their
/// holders show: a white collapsible reflector facing the camera, lit from its upper left (the key: a broad satin gloss over an
/// even cloth), a round silver card pulled taut (long tension folds from uneven pull points, the source's image
/// spread along them, 11 degrees off level) and a round gold card pulled the other way (-18 degrees), to the east.
fn bounce_cards() -> HdriParams {
    let room = kit_cyc([0.4, 0.4, 0.42], [0.44, 0.44, 0.46]);
    let white = modified(sized(kit("White reflector", ModifierKind::Reflector, 335.0, 12.0, 2.8), 30.0, 40.0), |m| {
        m.across = Some(-0.35);
        m.plate = 0.25;
    });
    let silver = modified(shaped(sized(kit("Silver card", ModifierKind::Reflector, 22.0, 10.0, 2.4), 34.0, 34.0), "disc"), |m| {
        m.ribs = 1;
        m.pull = Some(1.0);
        m.pull_angle = Some(11.0);
        m.across = Some(0.3);
        m.plate = 0.3;
    });
    let gold = modified(shaped(sized(kit("Gold card", ModifierKind::Reflector, 76.0, 9.0, 2.2), 32.0, 32.0), "disc"), |m| {
        m.ribs = 2;
        m.pull = Some(1.0);
        m.pull_angle = Some(-18.0);
        m.across = Some(-0.25);
        m.plate = 0.35;
    });
    // (the white reflector faces the camera: a turned reflector's satin glow moves with the view, and the key's light is
    // read off its flat face; the cards turn to show their holders)
    let lights = vec![as_key(modelled(white, &room, 0.0)), modelled(silver, &room, -22.0), modelled(gold, &room, 30.0)];
    in_room(32, room, lights)
}

/// Fluorescent banks up close (2026-11-13), four-tube fittings as small 3D models (their housings, end caps,
/// ballasts and yokes) turned a little toward the camera's right: a bare bank in a polished trough (the key), one
/// behind an aluminium troffer louvre of four specular cells, one behind a forty-cell plastic egg-crate and, to the
/// west, one behind a prismatic vapour-tight cover gone dirty, water stains creeping in from every edge and
/// tinting its light brown.
fn fluorescent_banks() -> HdriParams {
    let room = kit_cyc([0.36, 0.36, 0.37], [0.4, 0.4, 0.41]);
    let bank = |name: &str, azimuth_deg: f32, elevation_deg: f32, cover: Option<f32>| {
        modified(sized(kit(name, ModifierKind::Fluorescent, azimuth_deg, elevation_deg, 4.6), 30.0, 9.0), |m| m.diffusion = cover)
    };
    let lights = vec![
        as_key(modelled(bank("Bare bank", 338.0, 14.0, None), &room, 16.0)),
        modelled(bank("Troffer louvre", 20.0, 14.0, Some(0.04)), &room, 16.0),
        modelled(bank("Egg-crate", 66.0, 12.0, Some(0.4)), &room, 24.0),
        modelled(bank("Dirty prismatic cover", 290.0, 12.0, Some(0.7)), &room, -24.0),
    ];
    in_room(33, room, lights)
}

/// The LED lights up close (2026-11-13), as small 3D models: a bicolour LED panel, its diodes under a soft diffuser
/// (the key), a panel under a thick diffuser that blurs its lattice into soft square tiles, a nude COB in its
/// dimpled reflector, a single-chip head (its separate dies in a screwed holder, three rolled-lip rings of light in
/// a near-black reflector) to the west, and a ring light behind a thick diffuser (each diode a soft round glow on
/// evenly lit plastic) high behind the camera.
fn led_kit() -> HdriParams {
    let room = kit_cyc([0.34, 0.34, 0.36], [0.38, 0.38, 0.4]);
    let panel = modified(sized(kit("Bicolour panel", ModifierKind::LedPanel, 336.0, 14.0, 4.6), 26.0, 17.0), |m| {
        m.ribs = 24;
        m.baffle = 0.55;
        m.plate = 0.5;
    });
    let tiles = modified(sized(kit("LED tiles", ModifierKind::LedPanel, 22.0, 14.0, 3.8), 24.0, 16.0), |m| {
        m.ribs = 16;
        m.baffle = 0.6;
        m.diffusion = Some(0.6);
    });
    let cob = modified(shaped(sized(kit("Nude COB", ModifierKind::LedPanel, 70.0, 10.0, 4.2), 18.0, 18.0), "disc"), |m| {
        m.ribs = 0;
        m.plate = 0.3;
        m.baffle = 0.2;
        m.rim = 0.06;
    });
    let chip = modified(shaped(sized(kit("Single-chip head", ModifierKind::LedPanel, 290.0, 10.0, 4.2), 18.0, 18.0), "disc"), |m| {
        m.ribs = 0;
        m.plate = 0.3;
        m.diffusion = Some(0.5);
        m.rim = 0.06;
    });
    let ring = modified(sized(kit("Ring light", ModifierKind::RingLight, 180.0, 24.0, 4.0), 20.0, 20.0), |m| {
        m.diffusion = Some(0.6);
        m.ribs = 48;
    });
    let lights = vec![
        as_key(modelled(panel, &room, 18.0)),
        modelled(tiles, &room, -18.0),
        modelled(cob, &room, 28.0),
        modelled(chip, &room, -28.0),
        modelled(ring, &room, 0.0),
    ];
    in_room(34, room, lights)
}

/// A scrim lit from behind (2026-11-13): a big gradient backdrop behind the subject, its round lamp low in its
/// middle and set well back so the glow spreads, aimed a little up, a second lamp off to the right, the scrim's
/// long soft creases from a pinch near its middle lit by the lamp; a white beauty dish (its matte white bowl, the
/// plate on its three rods, bare) as the key from the camera's right, and a clear-glass reflector spot bulb (its
/// C-shaped filament mirrored in the silvered bowl) low on the left as an accent. All three as small 3D models.
fn backlit_scrim() -> HdriParams {
    let room = kit_cyc([0.2, 0.2, 0.21], [0.22, 0.22, 0.23]);
    let scrim = modified(sized(kit("Backlit scrim", ModifierKind::Gradient, 0.0, 12.0, 3.0), 44.0, 40.0), |m| {
        m.ribs = 1;
        m.across = Some(0.0);
        m.plate = 0.25;
        m.diffusion = Some(0.4);
        m.baffle = 0.35;
        m.aim = Some(0.15);
        m.fill = Some(0.4);
        m.fill_across = Some(0.55);
        m.creases = Some(0.8);
        m.rim = 0.03;
    });
    let dish = modified(sized(kit("White beauty dish", ModifierKind::BeautyDish, 150.0, 26.0, 4.8), 18.0, 18.0), |m| {
        m.diffusion = Some(0.8);
        m.baffle = 0.0;
    });
    let bulb = modified(sized(kit("Spot bulb", ModifierKind::Bulb, 236.0, 8.0, 3.6), 5.0, 5.0), |m| {
        m.ribs = 1;
        m.plate = 0.3;
    });
    let lights = vec![modelled(scrim, &room, 0.0), as_key(modelled(dish, &room, -12.0)), modelled(bulb, &room, 20.0)];
    in_room(35, room, lights)
}

/// A lighting kit on its stands (2026-11-13), the studio lights as small 3D models seen from the side and from
/// behind, round the camera on a grey cyc: a white umbrella turned well to the right (its ribs, stretchers, shaft
/// and strobe head), a softbox on the left turned the other way (the key), a fresnel spot seen from behind (its
/// barrel, cooling fins, focus knob and yoke) to the east, a strip box edge-on to the west, an octabox behind the
/// camera and a silver umbrella's black back high on the camera's left.
fn lighting_kit() -> HdriParams {
    let room = kit_cyc([0.38, 0.38, 0.4], [0.42, 0.42, 0.44]);
    let lights = vec![
        modelled(sized(kit("White umbrella", ModifierKind::Umbrella, 28.0, 12.0, 4.6), 34.0, 34.0), &room, 62.0),
        as_key(modelled(sized(kit("Softbox", ModifierKind::Softbox, 330.0, 14.0, 5.0), 30.0, 22.0), &room, -48.0)),
        modelled(sized(kit("Fresnel", ModifierKind::Fresnel, 78.0, 16.0, 4.6), 9.0, 9.0), &room, 150.0),
        modelled(sized(kit("Strip", ModifierKind::Strip, 282.0, 12.0, 4.4), 8.0, 32.0), &room, -80.0),
        modelled(sized(kit("Octabox", ModifierKind::Octabox, 178.0, 20.0, 4.4), 30.0, 30.0), &room, 25.0),
        modelled(sized(kit("Silver umbrella", ModifierKind::SilverUmbrella, 215.0, 30.0, 4.2), 28.0, 28.0), &room, 125.0),
    ];
    in_room(36, room, lights)
}

/// A football ground at night from the grass by a corner flag, as the stadium's bar was photographed: the near
/// corner mast's floodlights a compact glowing mass in a damp, slightly misty night air that glows faintly over the
/// bowl, the masts' light on a mown, worn, olive autumn pitch with its lines and mowing bands, the stands round it
/// roofed and four fifths full, an overcast black sky. The sun far down (no key: the floods are the light), the eye
/// a standing 1.7 m on the corner, the pitch along the look.
fn stadium_at_night() -> HdriParams {
    let mut p = sky(7, -25.0, 269.0, 11, 14, 18.92);
    p.sky.atmosphere.haze = 3.0;
    p.sky.atmosphere.ground_color = [0.12, 0.13, 0.11];
    p.sky.clouds.coverage = 0.85;
    p.sky.clouds.sharpness = 0.1;
    p.sky.clouds.scale = 1.5;
    p.sky.clouds.altitude_m = 1500.0;
    p.sky.night.moon = false;
    p.floor = Some(FloorParams {
        kind: "grass".to_string(),
        seed: 7,
        tint: [0.9, 0.72, 0.45],
        detail_m: 60.0,
        eye_m: 1.7,
        grass_length_m: 0.03,
        dryness: 0.45,
        wind: 0.2,
        wear: 0.35,
        mow_stripes: Some(0.75),
        stripe_width_m: Some(5.5),
        stripes_crossed: Some(true),
        pitch_marks: Some("football".to_string()),
        pitch_wear: Some(0.6),
        pitch_centre_m: Some([-57.46, -33.4]),
        pitch_heading_deg: Some(90.0),
        ..FloorParams::default()
    });
    p.stadium = Some(StadiumParams {
        on: true,
        seed: Some(7),
        occupancy: Some(0.8),
        roof: Some("hangar".to_string()),
        floods: Some("corner_masts".to_string()),
        lit: Some(1.0),
        mist: Some(0.5),
        ..StadiumParams::default()
    });
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atmosphere::sun_direction;
    use crate::{LightShape, Mode, SunMode, LIGHT_LIMIT};

    const SKY: [&str; 45] = [
        "Clear noon",
        "Golden hour",
        "Sunset",
        "Overcast",
        "Blue hour",
        "Moonlit night",
        "Starry night",
        "Stratocumulus low sun",
        "Stratocumulus high sun",
        "Altocumulus",
        "Cumulus",
        "Stratus",
        "Cirrus",
        "Cirrostratus",
        "After rain",
        "Overcast and wet",
        "Heavy rain",
        "Misty winter morning",
        "Snowy sunny day",
        "After the shower", "Thunderstorm", "Country road", "Runway", "Runway at night", "Runway approach at night", "Runway at dusk",
        "Evening lake",
        "Desert dunes",
        "City at dusk",
        "City at night",
        "Northern lights",
        "Milky Way",
        "Ringed giant over a moon",
        "Inside a nebula",
        "Red dwarf",
        "Black hole",
        "Tropical beach",
        "Stadium at night",
        "Yacht aft deck",
        "Yacht aft deck at blue hour",
        "Yacht aft deck at night",
        "Yacht foredeck",
        "Desert oasis",
        "Summit with ruin",
        "Mountain ranges",
    ];
    /// Sky presets dressed with candle lights (his rule, 2026-11-18: candles are a scene's dressing): the yacht's
    /// foredeck at blue hour and at night, its tea lights on the lounge's table.
    const SKY_DRESSED: [&str; 2] = ["Yacht foredeck at blue hour", "Yacht foredeck at night"];
    const STUDIO: [&str; 38] = [
        "Three-point",
        "Top softbox",
        "Rim pair",
        "Overcast dome",
        "Ring light",
        "Product table",
        "White cyc",
        "Small dark studio",
        "Wooden daylight",
        "Neon studio",
        "Umbrella cyc",
        "Car studio",
        "Car showroom",
        "Hexagon studio",
        "Road tunnel",
        "Bridge",
        "Bridge at night",
        "LED portal",
        "Open boxes",
        "Umbrellas",
        "Open loft",
        "Factory hall",
        "Parking garage",
        "Hangar",
        "Hangar at night",
        "Rooftop at dusk",
        "Rooftop",
        "Rooftop in the clouds",
        "Rooftop car park at dusk",
        "Bounce cards", "Fluorescent banks", "LED kit", "Backlit scrim", "Lighting kit",
        "Round tunnel", "Arch bridge", "Arch bridge at night",
        "Above the clouds",
    ];
    /// Studio presets whose base is their light: no lights of their own (the cathedral's sun through its glass).
    const BASES: [&str; 1] = ["Cathedral"];
    /// Studio presets whose base is an office (`RoomParams::office`): no lights of their own (the office's lamps).
    const OFFICES: [&str; 3] = ["Cubicle office", "Server room", "Server room at night"];

    /// The sun's elevation as the model computes it, in Time mode (NOAA) or Manual mode alike.
    fn sun_elevation(p: &HdriParams) -> f32 {
        sun_direction(&p.sky.sun).y.clamp(-1.0, 1.0).asin().to_degrees()
    }

    #[test]
    fn every_name_resolves_case_insensitively() {
        for name in PRESET_NAMES {
            assert!(preset(name).is_some(), "{name}");
            assert_eq!(preset(&name.to_uppercase()), preset(name), "{name}");
            assert_eq!(preset(&name.to_lowercase()), preset(name), "{name}");
            assert_eq!(preset(&format!("  {name} ")), preset(name), "{name}");
        }
        assert_eq!(preset("three_point"), preset("Three-point"));
        assert_eq!(preset("RING-LIGHT"), preset("Ring light"));
        assert!(preset("Nowhere").is_none());
        assert!(preset("").is_none());
    }

    #[test]
    fn presets_are_already_clamped() {
        for name in PRESET_NAMES {
            let original = preset(name).unwrap();
            let mut clamped = original.clone();
            let changed = clamped.clamp();
            assert!(changed.is_empty(), "{name} changed under clamp: {changed:?}");
            assert_eq!(clamped, original, "{name}");
        }
    }

    #[test]
    fn presets_round_trip_through_json() {
        for name in PRESET_NAMES {
            let p = preset(name).unwrap();
            let back = HdriParams::from_json(&p.to_json()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(back, p, "{name}");
        }
    }

    #[test]
    fn sky_presets_are_sky_and_studio_presets_are_studio() {
        assert_eq!(SKY.len() + SKY_DRESSED.len() + STUDIO.len() + BASES.len() + OFFICES.len(), PRESET_NAMES.len());
        for name in SKY_DRESSED {
            let p = preset(name).unwrap();
            assert_eq!(p.mode(), Mode::Sky, "{name}");
            assert!(!p.lights.is_empty() && p.lights.iter().all(|l| l.modifier.as_ref().is_some_and(|m| m.candle.is_some())), "{name}: only candle lights dress a sky preset");
        }
        for name in SKY {
            let p = preset(name).unwrap();
            assert_eq!(p.mode(), Mode::Sky, "{name}");
            assert!(p.lights.is_empty(), "{name}");
        }
        for name in STUDIO {
            let p = preset(name).unwrap();
            assert_eq!(p.mode(), Mode::Studio, "{name}");
            // (a roof has no key: by day it is lit by its sky alone, at dusk by three small floods, none of them the
            // scene's one light)
            if p.studio.room.as_ref().is_some_and(|room| room.open_ceiling()) {
                assert!(p.lights.iter().all(|l| !l.key && l.enabled), "{name}");
                continue;
            }
            assert!((1..=LIGHT_LIMIT).contains(&p.lights.len()), "{name}: {} lights", p.lights.len());
            assert_eq!(p.lights.iter().filter(|l| l.key).count(), 1, "{name} needs exactly one key light");
            assert!(p.lights.iter().all(|l| l.enabled), "{name}");
        }
        for name in BASES {
            let p = preset(name).unwrap();
            assert_eq!(p.mode(), Mode::Studio, "{name}");
            assert!(p.lights.is_empty() && p.studio.cathedral.is_some(), "{name}");
        }
        for name in OFFICES {
            let p = preset(name).unwrap();
            assert_eq!(p.mode(), Mode::Studio, "{name}");
            assert!(p.lights.is_empty() && p.studio.room.as_ref().is_some_and(|room| room.office.is_some()) && p.is_hybrid(), "{name}");
        }
        let ring = preset("Ring light").unwrap();
        assert_eq!(ring.lights[0].shape(), LightShape::Ring);
        assert!(ring.lights[0].key);
    }

    #[test]
    fn the_sun_sits_where_each_sky_preset_says() {
        let el = |name: &str| sun_elevation(&preset(name).unwrap());
        assert!(el("Clear noon") > 60.0, "Clear noon: {}", el("Clear noon"));
        assert!((3.0..10.0).contains(&el("Golden hour")), "Golden hour: {}", el("Golden hour"));
        assert!((-1.0..3.0).contains(&el("Sunset")), "Sunset: {}", el("Sunset"));
        assert!((-6.0..-3.0).contains(&el("Blue hour")), "Blue hour: {}", el("Blue hour"));
        for name in ["Moonlit night", "Starry night"] {
            assert!(el(name) < -6.0, "{name}: the sun is at {}", el(name));
        }
        let moonlit = preset("Moonlit night").unwrap();
        assert!(moonlit.sky.night.moon && moonlit.sky.night.moon_elevation_deg > 0.0);
        assert!(!preset("Starry night").unwrap().sky.night.moon);
    }

    #[test]
    fn a_manual_sky_presets_clock_puts_the_sun_where_the_manual_sun_is() {
        let mut manual_presets = 0;
        let mut off = Vec::new();
        for name in SKY {
            let manual = preset(name).unwrap();
            if manual.sky.sun.mode() != SunMode::Manual {
                continue;
            }
            manual_presets += 1;
            let mut timed = manual.clone();
            timed.sky.sun.mode = "time".to_string();
            let (a, b) = (sun_direction(&manual.sky.sun), sun_direction(&timed.sky.sun));
            let angle = a.dot(b).clamp(-1.0, 1.0).acos().to_degrees();
            if angle >= 2.5 {
                off.push(format!("{name} ({angle:.1} deg)"));
            }
        }
        // (29 since Black hole, a manual sky preset like the rest: its sun follows its star; 33 with the four runways, 34 with Tropical beach, 35 with Stadium at night, 36 with City at night, 40 with the
        // yacht's aft deck by day, at blue hour and at night and its foredeck by day, 41 with Desert oasis, 42 with Thunderstorm, 43 with Summit with ruin, 44 with Mountain ranges)
        assert_eq!(manual_presets, 44, "every sky preset but Clear noon is Manual");
        assert!(off.is_empty(), "Time mode puts the sun away from the manual sun in: {}", off.join(", "));
    }

    #[test]
    fn presets_are_all_different() {
        let jsons: Vec<String> = PRESET_NAMES.iter().map(|n| preset(n).unwrap().to_json()).collect();
        for i in 0..jsons.len() {
            for j in i + 1..jsons.len() {
                assert_ne!(jsons[i], jsons[j], "{} equals {}", PRESET_NAMES[i], PRESET_NAMES[j]);
            }
        }
    }
}
