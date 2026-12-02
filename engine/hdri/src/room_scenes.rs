//! The knobs of the places a studio's room is built as (`scene_params`): an office (`RoomParams::office`), a hangar
//! (an arched room), a roof (a room standing over the street), a parking garage (a room with columns) and a road
//! tunnel or bridge (a room standing on a road). Each reads and writes the room's own fields (`RoomParams`) and, for its lamps, the `enabled` of the
//! preset's lights by their names; a knob whose thing the room lacks (a roof without floodlights) does not show.

use crate::params::{
    office_storey, office_storey_m, FloorKind, RoomOffice, RoomParams, RoomPlant, RoomWindow, OFFICE_FITTING_NAMES, OFFICE_LAMPS_RANGE, OFFICE_STOREY_RANGE, OFFICE_STRIP_RANGE, ROOM_DEW_RANGE, ROOM_PARAPET_RANGE, ROOM_PUDDLES_RANGE, ROOM_ROOF_DEFAULT_M, ROOM_ROOF_RANGE,
    ROOM_UNEVEN_RANGE, ROOM_WEAR_DEFAULT, ROOM_WEAR_RANGE,
};
use crate::scene_params::{always, group_on, group_shows, number, room, room_mut, set_group, Knob, Scene, SceneParam};

/// A knob over one of the room's own Option numbers whose None is its default (0 for water and dew, ROOM_WEAR_DEFAULT):
/// the default writes None.
macro_rules! room_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:expr, $precision:literal, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: always,
            get: |p| room(p).and_then(|r| r.$field).unwrap_or($default),
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    r.$field = v;
                }
            },
        }
    };
}

/// A toggle over a group of the map's lights by their names' starts.
macro_rules! lamps {
    ($key:literal, $label:literal, $tip:literal, $prefixes:expr) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: Knob::Toggle { default: true },
            shows: |p| group_shows(p, $prefixes),
            get: |p| group_on(p, $prefixes),
            set: |p, v| set_group(p, $prefixes, v),
        }
    };
}

const WEAR: SceneParam = room_number!(
    "wear",
    "Wear",
    "How worn the room's materials are: grime along the floor's seams, stains, oil, peeling paint. 0 = new",
    ROOM_WEAR_RANGE,
    0.01,
    ROOM_WEAR_DEFAULT,
    2,
    wear
);

const EXIT_SIGNS: SceneParam = lamps!("exit_signs", "Exit signs on", "The lit exit signs over the ways out", &["Exit sign"]);

/// The office of the room (`RoomParams::office`) and its kind's lights (office/mod.rs `Lights::of`), which its knobs
/// read where the office keeps its kind's own.
fn office(p: &crate::params::HdriParams) -> Option<(&RoomOffice, crate::office::Lights)> {
    let o = room(p)?.office.as_ref()?;
    Some((o, crate::office::Lights::of(o.kind())))
}

fn office_mut(p: &mut crate::params::HdriParams) -> Option<&mut RoomOffice> {
    room_mut(p)?.office.as_mut()
}

/// A knob over one of the office's numbers: read as the office keeps it or, where it keeps its kind's, as the kind
/// has it (`$kind`); written as the value set (its knob's default for None).
macro_rules! office_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:expr, $precision:literal, $field:ident, |$o:ident, $l:ident| $kind:expr) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: always,
            get: |p| office(p).map_or($default, |($o, $l)| $o.$field.unwrap_or($kind)),
            set: |p, v| {
                if let Some(o) = office_mut(p) {
                    o.$field = Some(v.unwrap_or($default));
                }
            },
        }
    };
}

/// The storey an office presets stand on and its knob's default (`RoomParams::roof_m`: its floor over the street).
const OFFICE_STOREY_DEFAULT: f32 = 11.0;

pub const OFFICE: Scene = Scene {
    key: "office",
    label: "Office",
    applies: |p| office(p).is_some(),
    params: &[
        SceneParam {
            key: "storey",
            label: "Storey",
            tip: "The floor the office is on: 0 = on the street, behind a row of trees and the building across; 11 = 37 m up, over the city. Moves the horizon and the ground below, not the city's own look",
            knob: number(OFFICE_STOREY_RANGE, 1.0, OFFICE_STOREY_DEFAULT, 0),
            shows: always,
            get: |p| room(p).map_or(OFFICE_STOREY_DEFAULT, |r| r.roof_m.map_or(0.0, office_storey)),
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    let storey = v.unwrap_or(OFFICE_STOREY_DEFAULT);
                    r.roof_m = (storey >= 0.5).then(|| office_storey_m(storey));
                }
            },
        },
        office_number!(
            "blinds",
            "Blinds down",
            "How far every window's blind is down over its glass: 0 = all up, 1 = shut (a server room's are blackout blinds, shut)",
            (0.0, 1.0),
            0.05,
            0.0,
            2,
            blinds,
            |o, _l| if o.kind() == crate::office::Kind::Server { 1.0 } else { 0.0 }
        ),
        SceneParam {
            key: "ceiling",
            label: "Ceiling lights",
            tip: "The ceiling's fittings: square LED panels flush in the ceiling, louvre troffers in a tile ceiling, or fluorescent battens hung under it",
            knob: Knob::Choice { names: OFFICE_FITTING_NAMES, labels: &["Panels", "Troffers", "Battens"], default: 0 },
            shows: always,
            get: |p| {
                office(p).map_or(0.0, |(o, l)| {
                    let kind = [crate::office::Fitting::Panels, crate::office::Fitting::Troffers, crate::office::Fitting::Battens].iter().position(|f| *f == l.fitting).unwrap_or(0);
                    o.fitting.as_deref().and_then(|f| OFFICE_FITTING_NAMES.iter().position(|n| *n == f)).unwrap_or(kind) as f32
                })
            },
            set: |p, v| {
                if let Some(o) = office_mut(p) {
                    let i = (v.unwrap_or(0.0).round().max(0.0) as usize).min(OFFICE_FITTING_NAMES.len() - 1);
                    o.fitting = Some(OFFICE_FITTING_NAMES[i].to_string());
                }
            },
        },
        office_number!("lamps", "Lamps", "All the room's lamps (ceiling fittings, downlights, pendants, desk lamps): 1 = as built, 0 = off", OFFICE_LAMPS_RANGE, 0.05, 1.0, 2, lamps, |_o, l| l.dim),
        office_number!("lamps_off", "Fittings off", "The share of the ceiling's fittings switched off, which ones by the seed: 0 = all on", (0.0, 1.0), 0.05, 0.0, 2, lamps_off, |_o, l| l.off),
        office_number!("kelvin", "Lamp colour (K)", "The lamps' colour temperature in kelvin: 3000 = warm, 4000 = an office's usual white, 5000 = cool", (2700.0, 6500.0), 50.0, 4000.0, 0, kelvin, |_o, l| l.kelvin),
        office_number!("strip", "LED strip (cd/m²)", "The LED strip low along the walls, how bright its face is: 0 = none (a server room's is a blue strip washing the floor)", OFFICE_STRIP_RANGE, 0.05, 0.0, 2, strip, |_o, l| l.strip),
    ],
};

/// The hangar's door: its widest real window standing on the floor (the preset's north door, 24 x 6.6 m).
fn door(room: &RoomParams) -> Option<&RoomWindow> {
    room.real_windows().iter().filter(|w| w.sill_m == 0.0).max_by(|a, b| a.width_m.total_cmp(&b.width_m))
}

fn door_mut(room: &mut RoomParams) -> Option<&mut RoomWindow> {
    room.windows.as_mut()?.iter_mut().filter(|w| w.sill_m == 0.0).max_by(|a, b| a.width_m.total_cmp(&b.width_m))
}

const DOOR_DEFAULT_M: f32 = 6.6;

pub const HANGAR: Scene = Scene {
    key: "hangar",
    label: "Hangar",
    // (an arched room on a road is a round tunnel or an arch bridge: the tunnel's scene)
    applies: |p| room(p).is_some_and(|r| r.arch.is_some()) && !(TUNNEL.applies)(p),
    params: &[
        SceneParam {
            key: "door",
            label: "Door open (m)",
            tip: "How far the big door stands open, in metres up from the floor: 6.6 = wide open, 0.2 = shut but for a slit",
            knob: number((0.2, 7.6), 0.1, DOOR_DEFAULT_M, 1),
            shows: |p| room(p).and_then(door).is_some(),
            get: |p| room(p).and_then(door).map_or(DOOR_DEFAULT_M, |w| w.height_m),
            set: |p, v| {
                if let Some(w) = room_mut(p).and_then(door_mut) {
                    w.height_m = v.unwrap_or(DOOR_DEFAULT_M);
                }
            },
        },
        lamps!("lamps", "High-bays on", "The rows of round high-bay lamps under the vault (dim by day, a cool white at night)", &["High-bays"]),
        WEAR,
    ],
};

/// Whether a plant item is a helipad (room_plant.rs `is_helipad`).
fn is_helipad(item: &RoomPlant) -> bool {
    crate::room_plant::is_helipad(item)
}

/// A helipad for the roof `r` (the Rooftop place's "Helipad" toggle): a square HELIPAD_SIDE_M on a side (less on a
/// small roof, down to 10 m), clear of the roof's plant and its stair heads and of the camera, as near the camera as
/// that leaves it (its near edge some 4 m off), the H's legs along the look from the camera; its perimeter lights about
/// 3 m apart. On a roof with no clear place the roof's middle.
fn helipad_for(r: &RoomParams) -> RoomPlant {
    const HELIPAD_SIDE_M: f32 = 18.0;
    let (w, d) = (r.width_m, r.depth_m);
    let camera = (r.offset_x * w, r.offset_z * d);
    let mut side = HELIPAD_SIDE_M.min(0.5 * w.min(d)).max(10.0);
    let mut best: Option<(f32, f32, f32)> = None;
    while best.is_none() && side >= 10.0 {
        let h = 0.5 * side;
        // (clear of each plant item's place by 3 m and each hut's box by 1 m, and the camera 2 m outside the square)
        let clear = |e: f32, n: f32| {
            let off = |x: f32, y: f32, m: f32| (x - e).abs() > h + m || (y - n).abs() > h + m;
            off(camera.0, camera.1, 2.0)
                && r.plant.iter().flatten().filter(|i| !is_helipad(i)).all(|i| off(i.east_m, i.north_m, 3.0))
                && r.huts.iter().flatten().all(|hut| (hut.east_m - e).abs() > h + 0.5 * hut.width_m + 1.0 || (hut.north_m - n).abs() > h + 0.5 * hut.depth_m + 1.0)
        };
        let want = h + 4.0;
        let (ne, nn) = (((0.5 * w - h - 1.0) / 1.0).floor() as i32, ((0.5 * d - h - 1.0) / 1.0).floor() as i32);
        for i in -ne..=ne {
            for j in -nn..=nn {
                let (e, n) = (i as f32, j as f32);
                if !clear(e, n) {
                    continue;
                }
                let gap = ((e - camera.0).hypot(n - camera.1) - want).abs();
                if best.is_none_or(|b| gap < b.2) {
                    best = Some((e, n, gap));
                }
            }
        }
        if best.is_none() {
            side -= 2.0;
        }
    }
    let side = side.max(10.0);
    let (east_m, north_m) = best.map_or((0.0, 0.0), |b| (b.0, b.1));
    let (de, dn) = (east_m - camera.0, north_m - camera.1);
    let facing = if dn.abs() >= de.abs() { if dn >= 0.0 { "north" } else { "south" } } else if de >= 0.0 { "east" } else { "west" };
    RoomPlant { kind: "helipad".to_string(), east_m, north_m, facing: facing.to_string(), count: (side / 3.0).ceil() as u32, length_m: side, seed: 1 }
}

pub const ROOFTOP: Scene = Scene {
    key: "rooftop",
    label: "Rooftop",
    applies: |p| room(p).is_some_and(|r| r.roof_m.is_some() && !r.open_floor() && r.office.is_none()),
    params: &[
        room_number!(
            "wet",
            "Wet patches",
            "Standing water on the deck after rain: its hollows fill from the lowest up, mirroring the sky and the lights. 0 = a dry deck",
            ROOM_PUDDLES_RANGE,
            0.01,
            0.0,
            2,
            puddles
        ),
        room_number!(
            "dew",
            "Dew",
            "A fog's or a clear night's dew over the whole deck: damp and darker with a faint sheen, longest along the joints. 0 = dry",
            ROOM_DEW_RANGE,
            0.01,
            0.0,
            2,
            dew
        ),
        lamps!("floods", "Floodlights on", "The floodlights on their masts at the parapets", &["Floodlight"]),
        lamps!("door_lamp", "Door lamp on", "The warm bulkhead lamp over the stair head's door", &["Door lamp"]),
        SceneParam {
            key: "helipad",
            label: "Helipad",
            tip: "A helipad on the deck: the white border, circle and H, and a ring of green lights lit from dusk",
            knob: Knob::Toggle { default: false },
            shows: always,
            get: |p| if room(p).is_some_and(|r| r.plant.iter().flatten().any(is_helipad)) { 1.0 } else { 0.0 },
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    let on = v.is_some_and(|v| v >= 0.5);
                    let has = r.plant.iter().flatten().any(is_helipad);
                    if on && !has {
                        let pad = helipad_for(r);
                        r.plant.get_or_insert_with(Vec::new).push(pad);
                    } else if !on && has {
                        if let Some(items) = r.plant.as_mut() {
                            items.retain(|i| !is_helipad(i));
                        }
                        if r.plant.as_ref().is_some_and(|items| items.is_empty()) {
                            r.plant = None;
                        }
                    }
                }
            },
        },
        SceneParam {
            key: "parapet",
            label: "Parapet (m)",
            tip: "How high the parapet round the roof stands over the deck, in metres: 0 = an open edge",
            knob: number(ROOM_PARAPET_RANGE, 0.05, 1.1, 2),
            shows: |p| room(p).is_some_and(|r| r.parapet_m.is_some()),
            get: |p| room(p).and_then(|r| r.parapet_m).unwrap_or(1.1),
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    r.parapet_m = Some(v.unwrap_or(1.1));
                }
            },
        },
        SceneParam {
            key: "height",
            label: "Roof height (m)",
            tip: "How high the roof stands over the street, in metres: the city's streets and its fog lie this far below",
            knob: number(ROOM_ROOF_RANGE, 1.0, ROOM_ROOF_DEFAULT_M, 0),
            shows: always,
            get: |p| room(p).and_then(|r| r.roof_m).unwrap_or(ROOM_ROOF_DEFAULT_M),
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    r.roof_m = Some(v.unwrap_or(ROOM_ROOF_DEFAULT_M));
                }
            },
        },
        SceneParam {
            key: "tyre_marks",
            label: "Tyre marks and oil",
            tip: "A car park's years of cars: the tyres' rubber along the aisles and into the stalls, oil under the stalls. 0 = a new deck",
            knob: number((0.0, 1.0), 0.01, 0.6, 2),
            shows: |p| room(p).is_some_and(|r| r.bays.is_some()),
            get: |p| room(p).and_then(|r| r.bays.as_ref()).map_or(0.6, |b| b.used),
            set: |p, v| {
                if let Some(b) = room_mut(p).and_then(|r| r.bays.as_mut()) {
                    b.used = v.unwrap_or(0.6);
                }
            },
        },
        WEAR,
    ],
};

pub const GARAGE: Scene = Scene {
    key: "garage",
    label: "Parking garage",
    applies: |p| room(p).is_some_and(|r| r.columns.is_some()),
    params: &[
        room_number!(
            "puddles",
            "Puddles",
            "Standing water on the floor: the slab's hollows fill from the lowest up and mirror the lamps. 0 = a dry floor",
            ROOM_PUDDLES_RANGE,
            0.01,
            0.0,
            2,
            puddles
        ),
        lamps!("lamps", "Lamps on", "The rows of fluorescent battens under the ceiling", &["Battens"]),
        lamps!("warning", "Warning lamp on", "The orange warning lamp on the wall", &["Warning lamp"]),
        EXIT_SIGNS,
        room_number!(
            "uneven",
            "Uneven panels",
            "How many of the walls' cast concrete panels sit out of true by a few millimetres. 0 = every panel flush",
            ROOM_UNEVEN_RANGE,
            0.01,
            0.0,
            2,
            uneven_panels
        ),
        WEAR,
    ],
};

pub const TUNNEL: Scene = Scene {
    key: "tunnel",
    label: "Tunnel / bridge",
    applies: |p| room(p).is_some_and(|r| r.open_floor()) && p.floor.as_ref().is_some_and(|f| f.on && f.kind() == FloorKind::Road),
    params: &[
        lamps!("lights", "Lights on", "The rows of lamps along the tunnel's or the underpass's ceiling", &["Lights ", "Underpass lights"]),
        EXIT_SIGNS,
        room_number!(
            "uneven",
            "Uneven panels",
            "How many of the walls' cast concrete panels sit out of true by a few millimetres. 0 = every panel flush",
            ROOM_UNEVEN_RANGE,
            0.01,
            0.0,
            2,
            uneven_panels
        ),
        WEAR,
    ],
};
