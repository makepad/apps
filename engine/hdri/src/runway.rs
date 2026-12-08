//! A Road laid as an airport's runway (`FloorParams::markings_style`): where its pavement ends, and its paint's and
//! its tyres' rubber's share at a ground point over a footprint, for the far model (`FloorModel::sample`) and the
//! hand-over's measure. The near relief draws the same marks on the graphics card (makepad-floor's Road, `rw_marks`
//! and `rw_rubber`), piece for piece as here, so the planes and the far ground meet with the same paint.
//!
//! The paint is ICAO's pattern A for a precision runway, read from the nearer end in the frame of a pilot landing
//! there (s across, + to the pilot's left; d past that threshold): side stripes, threshold bars, the number in
//! stencil numerals (the parking deck's bars, `room_marks`), the centre line, the touchdown zone's bars and the aiming
//! point. Each mark is a box whose share of the footprint is exact (a box filter), so a mark far off is its mean.
//!
//! Cost per far lookup on the runway: one end test and, inside the first 1100 m of either end, a few dozen box
//! products; the digits only inside their own 7.5 x 24 m box. A road pays nothing.
//!
//! Its lights (`RunwayLights`) are rows of small lights standing just over the ground: the edge rows, the centre row,
//! the touchdown zone's barrettes, the bars across both ends and their wing bars, PAPI, the approach lights before the
//! threshold, the parallel taxiway's blue edge and green centre lights, and what stands round the airport at night seen
//! only as its lights
//! (the apron's floodlights, the masts' red lights, the town's street lamps and lit windows). What stands there with a
//! face is an upright panel (`Panel`): the lit signs beside the runway and its links, the terminal's lit front (its
//! glazing and its floodlit cladding, `terminal_light`) over its paved apron (`Runway::apron`), the hangars and their
//! lit doors, the tower and its cab, the town's buildings;
//! the town climbs a hill beyond the runway's far end (`Hill`), so its lights spread up a slope instead of lying in
//! one row of texels along the horizon. A table by bearing (`Bearings`) gives each look the rows and panels it can
//! meet. Each row is solved as a row along the look
//! (`RunwayLights::seen`): the look finds the place along the row nearest to it, and the lights there are drawn as
//! round points (a core a texel across and a little bloom, their light kept at any distance); where the lights stand
//! closer together than the texel the row is drawn as a line at its lights' mean, so it runs on to the horizon at its
//! true brightness without sparkle, however many lights it holds. The edge lights throw a pool of light on the ground
//! at their feet, the approach lights on the grass in front of them, and the lights set into the pavement a short wedge
//! along their beams (`RunwayLights::pools`), and wet
//! ground mirrors every light as a streak drawn out toward the eye (`RunwayLights::mirrored`).
use makepad_draw::*;

use super::params::{FloorParams, RUNWAY_LENGTH_M, RUNWAY_PAD_M};

/// The stencil numerals' bars (units in a 60 x 100 box, y from the glyph's top: the end away from the threshold): top,
/// top right, bottom right, bottom, bottom left, top left, middle (`room_marks`' `BARS`).
const BARS: [[f32; 4]; 7] = [
    [3.0, 0.0, 57.0, 13.0],
    [47.0, 16.0, 60.0, 47.0],
    [47.0, 53.0, 60.0, 84.0],
    [3.0, 87.0, 57.0, 100.0],
    [0.0, 53.0, 13.0, 84.0],
    [0.0, 16.0, 13.0, 47.0],
    [16.0, 43.5, 44.0, 56.5],
];
/// Each glyph's bars as bits (bar i the bit 2^i): the digits 0 to 9, then L, C and R (R's slanted leg apart), and for
/// the lit signs a dash and A.
const MASKS: [u32; 15] = [63, 6, 91, 79, 102, 109, 125, 7, 127, 111, 56, 57, 115, 64, 119];
const DASH: u8 = 13;
const LETTER_A: u8 = 14;
/// A glyph's box, metres: 3 across, 9 long (a unit across and along).
const GLYPH_X: f32 = 0.05;
const GLYPH_Y: f32 = 0.09;

/// A runway's layout as the far model reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Runway {
    /// How far past the threshold the viewer stands (m), the pavement's half width (m), its number and its letter (0
    /// none, 1 L, 2 C, 3 R), and whether it is painted.
    threshold: f32,
    half: f32,
    number: f32,
    letter: f32,
    pub painted: bool,
}

/// The share of a window w wide about x that lies in [a, b] (the GPU's `boxc`).
fn boxc(x: f32, a: f32, b: f32, w: f32) -> f32 {
    let h = 0.5 * w.max(0.00001);
    ((b.min(x + h) - a.max(x - h)) / (2.0 * h)).clamp(0.0, 1.0)
}

/// The share of a window w wide about x (in periods) in the pulse 0..d of each period (the GPU's `pulsec`).
fn pulsec(x: f32, d: f32, w: f32) -> f32 {
    let h = 0.5 * w.max(0.00001);
    let (x0, x1) = (x - h, x + h);
    let f = |x: f32| x.floor() * d + (x - x.floor()).min(d);
    (f(x1) - f(x0)) / (2.0 * h)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Runway {
    /// The runway `floor` (clamped) is laid as, None for a road; `half` the pavement's half width.
    pub fn of(floor: &FloorParams, half: f32) -> Option<Runway> {
        let [threshold, code] = floor.runway_ask()?;
        let letter = (code / 40.0).floor();
        Some(Runway { threshold, half, number: code - 40.0 * letter, letter, painted: floor.markings })
    }

    /// As the GPU's ask takes it (`FloorParams::runway_ask`).
    pub fn ask(&self) -> [f32; 2] {
        [self.threshold, self.number + 40.0 * self.letter]
    }

    /// How far past the pavement's ends (the outer edges of its paved areas before the thresholds, RUNWAY_PAD_M) the
    /// ground point `u` metres along the road lies (less than 0 on it).
    pub fn end(&self, u: f32) -> f32 {
        let u0 = -self.threshold;
        (u0 - RUNWAY_PAD_M - u).max(u - (u0 + RUNWAY_LENGTH_M + RUNWAY_PAD_M))
    }

    /// The ground point (`v` across the road, + left; `u` along it) in the nearer end's frame: across (+ to the left
    /// of a pilot landing there), past that threshold, the number there and its letter.
    fn frame(&self, v: f32, u: f32) -> (f32, f32, f32, f32) {
        let u0 = -self.threshold;
        let d = u - u0;
        if d <= 0.5 * RUNWAY_LENGTH_M {
            return (v, d, self.number, self.letter);
        }
        let letter = match self.letter as u32 {
            1 => 3.0,
            3 => 1.0,
            l => l as f32,
        };
        let number = self.number + 18.0 - if self.number >= 18.5 { 36.0 } else { 0.0 };
        (-v, u0 + RUNWAY_LENGTH_M - u, number, letter)
    }

    /// The paint's lateral scale on a runway under 45 m wide.
    fn fit(&self) -> f32 {
        (self.half / 22.5).min(1.0)
    }

    /// The share of the footprint (ws across, wd along) at (s, d) glyph `g` paints, its box's left edge (to the pilot)
    /// at s0 and its top at d1.
    fn glyph(s: f32, d: f32, ws: f32, wd: f32, g: usize, s0: f32, d1: f32) -> f32 {
        let mut p = 0.0;
        for (i, b) in BARS.iter().enumerate() {
            if MASKS[g] >> i & 1 == 1 {
                p += boxc(s, s0 - b[2] * GLYPH_X, s0 - b[0] * GLYPH_X, ws) * boxc(d, d1 - b[3] * GLYPH_Y, d1 - b[1] * GLYPH_Y, wd);
            }
        }
        if g == 12 {
            // R's leg, slanted: its span across where the footprint's middle is
            let gy = ((d1 - d) / GLYPH_Y).clamp(56.5, 100.0);
            let x0 = 28.0 + (gy - 56.5) * 0.44;
            p += boxc(s, s0 - (x0 + 13.0) * GLYPH_X, s0 - x0 * GLYPH_X, ws) * boxc(d, d1 - 100.0 * GLYPH_Y, d1 - 56.5 * GLYPH_Y, wd);
        }
        p.min(1.0)
    }

    /// The paint's share of the footprint `wx` across the road and `wa` along it at (v, u): the GPU's `rw_marks`, mark
    /// for mark (their sizes and places are told there).
    pub fn marks(&self, v: f32, u: f32, wx: f32, wa: f32) -> f32 {
        let (s, d, number, letter) = self.frame(v, u);
        let a = s.abs();
        if d < -wa {
            return 0.0;
        }
        let (hw, k) = (self.half, self.fit());
        let sw = if hw < 15.0 { 0.45 } else { 0.9 };
        let mut p = boxc(a, hw - sw, hw, wx);
        if d < 36.0 + wa {
            let n = if hw >= 30.0 { 16.0 } else if hw >= 22.5 { 12.0 } else if hw >= 15.0 { 8.0 } else if hw >= 11.5 { 6.0 } else { 4.0 };
            let bw = (hw - 3.0) / n;
            p += pulsec((a - bw) / (2.0 * bw), 0.5, wx / (2.0 * bw)) * boxc(a, bw, n * bw, wx) * boxc(d, 6.0, 36.0, wa);
        }
        let top = if letter > 0.5 { 72.0 } else { 57.0 };
        if a < 3.75 + wx && d > 48.0 - wa && d < top + wa {
            let tens = (number / 10.0).floor();
            p += Runway::glyph(s, d, wx, wa, tens as usize, 3.75, top) + Runway::glyph(s, d, wx, wa, (number - 10.0 * tens) as usize, -0.75, top);
            if letter > 0.5 {
                p += Runway::glyph(s, d, wx, wa, 9 + letter as usize, 1.5, 57.0);
            }
        }
        let cw = if hw >= 22.5 { 0.9 } else { 0.45 };
        let c0 = top + 12.0;
        p += boxc(s, -0.5 * cw, 0.5 * cw, wx) * pulsec((d - c0) / 50.0, 0.6, wa / 50.0) * boxc(d, c0, 100000.0, wa);
        let i0 = 9.0 * k;
        if d > 150.0 - wa && d < 1072.5 + wa {
            for j in 0..6 {
                let jj = j as f32;
                let d0 = 150.0 * (jj + 1.0) + if j >= 2 { 150.0 } else { 0.0 };
                let nb = (3.0 - (0.5 * jj).floor()).min(((hw - 1.5 - i0 - 1.8) / 3.3).floor() + 1.0);
                if nb > 0.5 {
                    p += pulsec((a - i0) / 3.3, 1.8 / 3.3, wx / 3.3) * boxc(a, i0, i0 + 3.3 * (nb - 1.0) + 1.8, wx) * boxc(d, d0, d0 + 22.5, wa);
                }
            }
            p += boxc(a, i0, (i0 + 8.4).min(hw - 1.5), wx) * boxc(d, 400.0, 450.0, wa);
        }
        p.min(1.0)
    }

    /// The terminal's apron's share of the footprint `wx` across the road and `wa` along it at (v, u): the paved
    /// stands in front of the terminal, under its floodlights (APRON_DEPTH_M deep from the terminal's front toward
    /// the runway, APRON_PAST_M past its ends), drawn with the terminal at night (`apron_shown`).
    pub fn apron(&self, v: f32, u: f32, wx: f32, wa: f32) -> f32 {
        let d = u + self.threshold;
        boxc(v, TERMINAL_OFF_M - APRON_DEPTH_M, TERMINAL_OFF_M, wx) * boxc(d, TERMINAL_AT_M - APRON_PAST_M, TERMINAL_AT_M + TERMINAL_M + APRON_PAST_M, wa)
    }

    /// The tyres' rubber at (v, u), 0..1, without its streaks (their mean is 1): the GPU's `rw_rubber`.
    pub fn rubber(&self, v: f32, u: f32) -> f32 {
        let (s, d, _, _) = self.frame(v, u);
        let a = s.abs() / self.fit();
        smoothstep(0.8, 2.5, a) * (1.0 - smoothstep(6.5, 9.5, a)) * smoothstep(150.0, 330.0, d) * (1.0 - smoothstep(650.0, 1050.0, d))
    }
}

/// The edge lights: one every 30 m down both sides from threshold to threshold (as the owner's pictures show them; the
/// standard allows up to 60 m), 1 m off the pavement's edge.
const EDGE_STEP_M: f32 = 30.0;
const EDGE_OFF_M: f32 = 1.0;
/// An edge light's main beam: aimed along the runway both ways (toward the aircraft coming in from either end), toed in
/// toward the centre line by EDGE_TOE and raised by EDGE_RISE (radians, 3.5 degrees each), falling to half its peak
/// EDGE_HALF_H to either side and EDGE_HALF_V up or down (5.5 and 3.5 degrees), its peak EDGE_MAIN times the light the
/// fitting sends all round over it (the fitting's intensity). So from the centre line the near lights, seen far off
/// their beam, show their all-round light, and from about 150 m on the lights shine at the eye with their main beam.
/// As the FAA's AC 150/5345-46E sets an elevated edge light (table 2, L-862): its main beam covers -2 to 9 degrees
/// across (toed in 3.5) and 0 to 7 up, its 10 % curve -2.5 to 9.5 up (the Gaussian's 6.4), its mean over that
/// ellipse 10 000 cd (white); and it sends EDGE_ALL_ROUND_CD all round (note (c): at least 50 cd at every bearing up to
/// 15 degrees up). Its all-round light was a twelfth of the main beam's 10 000 cd, 833 cd poured round its foot: a
/// broad bright flood on the grass and the pavement round every edge light where the owner's first picture shows a
/// small pool; the main beam's lower skirt lays its light in a strip along the row in front of and behind each light.
const EDGE_CD: f32 = 10_000.0;
const EDGE_ALL_ROUND_CD: f32 = 50.0;
const EDGE_MAIN: f32 = EDGE_CD / MAIN_MEAN / EDGE_ALL_ROUND_CD - 1.0;
const EDGE_TOE: f32 = 0.061;
const EDGE_RISE: f32 = 0.061;
const EDGE_HALF_H: f32 = 0.096;
const EDGE_HALF_V: f32 = 0.061;
const EDGE_AIM: Aim = Aim { main: EDGE_MAIN, toe: EDGE_TOE, rise: EDGE_RISE, half_h: EDGE_HALF_H, half_v: EDGE_HALF_V, power: 2.0, spill: 1.0, one_way: false };
/// The lights' intensities (the fittings' `intensity`, `floor::LAMP_INTENSITY`'s unit) per candela, in the night's own
/// frame: a light of I cd lays I lx on a face a metre off, the engine's unit of irradiance is about 6303 lx (night.rs,
/// `cd_m2_per_engine_unit`), and the night's sky and everything it lights are lifted by the night's full adaptation
/// (2^10 once the sun is 12 degrees down, `night::adaptation`), so the lights stand to the night's sky, its glow and
/// the ground it lights as they do out there (under a sky not yet fully adapted, at dusk, they are that much dimmer
/// against it: `RunwayLights::frame`). Each kind stands to the others as ICAO's Annex 14 sets them (each its main
/// beam's mean, as remembered): an edge light's main beam is 10 000 cd (a precision runway 45 m wide), its all-round
/// light EDGE_ALL_ROUND_CD; the approach lights
/// 20 000 cd, the threshold's and its wing bars' 10 000 cd, the touchdown zone's 5 000 cd, the centre row's 2 500 cd
/// (lights 15 m apart), the end's 2 500 cd, PAPI's white 15 000 cd. A coloured light is its white lamp behind a filter
/// that passes a share of it: red 0.15, yellow 0.4 (the centre row's red, the edge rows' yellow, PAPI's red); a
/// taxiway's blue edge light a few candela all round, its green centre light 100 cd.
/// (The adaptation is night.rs's own NIGHT_ADAPTATION_EV, so a retuned night moves the lights with its sky; 6303 is
/// `cd_m2_per_engine_unit`, which night.rs's tests hold to within 0.5 %.)
/// What stands round the airport is laid in the same frame, each its candela times CANDELA (the town's street lamps,
/// STREET_CD; its windows, their glass's luminance times its area, WINDOW_CD_M2; the terminal's glazing, its
/// luminance TERMINAL_CD_M2; the apron's floodlights, FLOOD_CD and FLOOD_POOL_CD; the hangars', the tower's and the
/// town's signs, HANGAR_WINDOW_CD_M2 and the rest; the runway's signs, SIGN_*), so all of it stands to the runway's rows
/// as out there. (Only the faint back spill of a light seen from behind is still in engine units: 0.05, about 0.3 cd.)
const CANDELA: f32 = (1u32 << super::night::NIGHT_ADAPTATION_EV as u32) as f32 / 6303.0;
/// A street lamp toward an eye kilometres off and about level with it: its lantern cuts its light off above about 70
/// degrees from straight down, and a semi-cut-off one of 10 000 to 20 000 lm lets out 25 to 50 cd per 1000 lm level
/// with it (250 to 1000 cd), a full cut-off one next to nothing: STREET_CD times 0.4 to 1.6, 100 to 400 cd.
const STREET_CD: f32 = 250.0;
/// A lit window's glass seen from outside at night: a room lit from inside, 20 to 60 cd/m2 through the glass (a home's
/// or an office's), a window's 2.6 m2 of it; the terminal's tall glazing over its lit halls, 40 cd/m2.
const WINDOW_CD_M2: [f32; 2] = [20.0, 60.0];
const WINDOW_M2: f32 = 2.6;
const TERMINAL_CD_M2: f32 = 40.0;
/// The hangars' and the tower's lit windows (their glass's mean over the walls' window grid, cd/m2), the hangars'
/// lit insides through their open doors (the bigger hangar's, the smaller's), the tower's cab and the town's lit
/// signs: as they were set by eye before the night's frame changed, now written in it.
const HANGAR_WINDOW_CD_M2: f32 = 12.3;
const HANGAR_INSIDE_CD_M2: [f32; 2] = [9.2, 4.9];
const CAB_CD_M2: f32 = 3.7;
const TOWN_SIGN_CD_M2: f32 = 18.5;
/// An apron's floodlight mast (six to twelve 2 kW floods FLOOD_H_M up, aimed down at the stands): toward an eye far off and
/// about level with it what their cut-off lets out sideways, FLOOD_CD; on the apron under it the light that lays ICAO's
/// 20 lx and more on the stands, as a lamp's pool of FLOOD_POOL_CD lays it (2 pi FLOOD_POOL_CD lumens on the ground:
/// about 25 lx on the 100 m round the mast, 40 lx at its brightest, 25 m from its foot).
const FLOOD_CD: f32 = 40_000.0;
const FLOOD_H_M: f32 = 30.0;
const FLOOD_POOL_CD: f32 = 125_000.0;
const RED_PASS: f32 = 0.15;
const YELLOW_PASS: f32 = 0.4;
/// An approach light's main beam (a sealed beam lamp aimed out along the approach, toward the aircraft coming in), as
/// ICAO's isocandela figure for the approach centre line's and crossbar's lights sets it (Annex 14, appendix 2, figure
/// A2-1, as remembered): the main beam's ellipse 10 degrees to either side and 5.5 up or down round its axis, its 50 %
/// curve 14 and 6.5, its 10 % curve 15 and 8.5; the main beam covering 0 to 11 degrees up within 315 m of the
/// threshold, 0.5 to 11.5 out to 475 m, 1.5 to 12.5 out to 640 m and 2.5 to 13.5 beyond (APPROACH_RISE: the axis in
/// the middle of each). So the beam falls off under its axis far faster than a Gaussian does, as (angle over its half
/// angle) to the fourth power (through the 50 % curve, 13 % at the 10 % curve up and down; to either side the same,
/// which keeps it over the 10 % curve without a cliff at its edge; a power of 4.5 would go through both curves, at two
/// powf a lookup where the fourth power is two products): a few degrees under
/// level, where its lower skirt meets the grass in front of it, it sends a tenth of its peak, and under that next to
/// nothing (a Gaussian half at 7 degrees sent a third of its peak 9 degrees under its axis and a tenth 13 degrees
/// under it: the grass in front of each barrette took two to four times the twilight, where the owner's second picture
/// shows it a little lit). Its peak is this many times the little it sends all round (seen from its sides and back);
/// a sealed lamp's housing sends nothing of that down round its own foot (spill 0): it lights the grass only through its
/// beam's lower skirt (its all-round light poured round its foot, a metre under its lens, as a bare lamp's laid fifty
/// to a hundred and seventy times the twilight in a thin bright line along each barrette).
const APPROACH_MAIN: f32 = 40.0;
const APPROACH_HALF_H: f32 = 0.244;
const APPROACH_HALF_V: f32 = 0.113;
const APPROACH_POWER: f32 = 4.0;
const APPROACH_RISE: [(f32, f32); 4] = [(315.0, 0.096), (475.0, 0.105), (640.0, 0.122), (f32::INFINITY, 0.140)];
/// The approach light's beam `out` metres before the threshold (APPROACH_RISE's band there).
fn approach_aim(out: f32) -> Aim {
    let rise = APPROACH_RISE.iter().find(|(to, _)| out <= *to).map_or(APPROACH_RISE[3].1, |b| b.1);
    Aim { main: APPROACH_MAIN, toe: 0.0, rise, half_h: APPROACH_HALF_H, half_v: APPROACH_HALF_V, power: APPROACH_POWER, spill: 0.0, one_way: true }
}
/// A threshold wing bar light's beam, an elevated threshold light's (the AC's table 2, L-862E green): its main beam
/// covers -2 to 9 degrees across (toed in 3.5 toward the centre line, 5.5 to either side) and 1 to 10 up (raised 5.5,
/// 4.5 up or down), out along the approach only; its mean over that ellipse the wing bar's 10 000 cd (ICAO's), over
/// EDGE_ALL_ROUND_CD (`wing`); a sealed lamp that sends nothing round its foot and falls off under its beam as the
/// approach lamps do (APPROACH_POWER, its mean over the ellipse then MAIN_MEAN_4 of its peak). As a Gaussian its lower
/// skirt still sent 1.4 % of its peak 5.7 degrees under level: 2 lx on the grass 3 to 5 m in front of each light (the
/// approach lamp's wider beam that stood there in round 8 laid 0.2 at 3 m, 1.9 at 5 m), a green patch at both ends of
/// the bar seen from the approach at the owner's EV 4.8, where his first picture shows none; now 0.01 to 0.04 lx from
/// 7 to 20 m.
const WING_AIM: Aim = Aim { main: EDGE_CD / MAIN_MEAN_4 / EDGE_ALL_ROUND_CD - 1.0, toe: 0.061, rise: 0.096, half_h: 0.096, half_v: 0.0785, power: APPROACH_POWER, spill: 0.0, one_way: true };
/// A main beam's mean over its ellipse for a beam falling off as the angle over its half angle to the fourth power
/// (`main_beam`), its half at the ellipse's edge: the mean of 2^-(x^4 + y^4) over the unit disc (MAIN_MEAN for a
/// Gaussian).
const MAIN_MEAN_4: f32 = 0.8517;
/// The last 600 m before the end a pilot rolls toward, the edge lights show yellow (the caution zone).
const CAUTION_M: f32 = 600.0;
/// The centre row: one light every 15 m; from 900 m before the end every other one red, the last 300 m all red.
const CENTRE_STEP_M: f32 = 15.0;
const CENTRE_ALTERNATE_M: f32 = 900.0;
const CENTRE_RED_M: f32 = 300.0;
/// The bars across both ends: a light every 3 m at most across the pavement.
const BAR_STEP_M: f32 = 3.0;
/// The approach lights before the threshold, ICAO's precision approach lighting with barrettes (Annex 14, the category
/// I system), as the owner's airport has them: a barrette of five lights 1.05 m apart every 30 m out to 900 m (set
/// into the pavement over its paved area, on stalks beyond), and one crossbar 30 m long 300 m before the threshold,
/// its lights 1.5 m apart from 4.5 m either side of the centre line out to its ends 15 m off it (his second picture:
/// seven lamps either side of a gap three of their spacings wide, the eighth just past his frame).
const APPROACH_STEP_M: f32 = 30.0;
const APPROACH_M: f32 = 900.0;
const BARRETTE_M: f32 = 1.05;
const CROSSBAR_AT_M: f32 = 300.0;
const CROSSBAR_IN_M: f32 = 4.5;
const CROSSBAR_STEP_M: f32 = 1.5;
const CROSSBAR_LIGHTS: u32 = 8;
/// The parallel taxiway to the runway's left: its centre this far from the runway's (ICAO's for an instrument
/// runway), 23 m wide, blue edge lights every 60 m down both its sides, and the links to the runway near both ends
/// and every 1000 m between, their sides lit every 30 m.
const TAXIWAY_OFF_M: f32 = 182.5;
const TAXIWAY_HALF_M: f32 = 11.5;
const TAXIWAY_STEP_M: f32 = 60.0;
const TAXIWAY_LINK_STEP_M: f32 = 30.0;
const TAXIWAY_LINKS_M: [f32; 4] = [60.0, 1000.0, 2000.0, RUNWAY_LENGTH_M - 60.0];
/// The town round the airport: its streets' lamps all round the horizon, from 1.8 to 9 km out (as many near as far
/// in each octave of distance), each street 120 to 820 m long with a lamp every 22 to 42 m, on the
/// level ground the floor lies on (the skyline's strip hides the lamps it stands nearer than: `RunwayLights::seen`);
/// none on the airfield (within 450 m of the runway's line from 1 km before it to 1 km past it). The terminal: a lit
/// front 600 m long (`terminal_light`), 520 m to the runway's left from 800 m past the threshold, and five 30 m
/// floodlight masts on its apron 100 m in front of it.
const TOWN_STREETS: u32 = 260;
const TOWN_NEAR_M: f32 = 1800.0;
const TOWN_FAR_M: f32 = 9000.0;
const TERMINAL_OFF_M: f32 = 520.0;
const TERMINAL_AT_M: f32 = 800.0;
const TERMINAL_M: f32 = 600.0;
/// The terminal's front: its height, its concourse's glazing (from and to, metres over its foot), its bays' mean
/// brightness (`terminal_light`: seven in eight 0.55 to 1.3, one in eight 0.12), and its apron's floodlights: how many
/// masts along it and how far in front of it they stand.
const TERMINAL_H_M: f32 = 18.0;
const TERMINAL_GLAZING_M: [f32; 2] = [5.0, 12.5];
const TERMINAL_BAY_MEAN: f32 = 0.88 * 0.925 + 0.12 * 0.12;
const TERMINAL_FLOODS: u32 = 5;
const TERMINAL_FLOODS_FRONT_M: f32 = 100.0;
const TOWN_BUILDINGS: u32 = 220;
/// The terminal's apron: its depth from the terminal's front toward the runway (its floodlights 100 m out, their pools
/// about 100 m round), how far it runs past the terminal's ends, and its concrete's albedo (a pale apron's, about
/// 0.3; the runway's asphalt is darker). It comes in with the panels as the lamps come on (`apron_shown`): by day the
/// airfield is the plain one.
const APRON_DEPTH_M: f32 = 190.0;
const APRON_PAST_M: f32 = 40.0;
pub(crate) const APRON_ALBEDO: [f32; 3] = [0.31, 0.30, 0.28];
/// How much of the apron is drawn at a lamps' lit `lit` (0..1): as the panels come in (PANELS_LIT).
pub(crate) fn apron_shown(lit: f32) -> f32 {
    smoothstep(0.0, PANELS_LIT, lit)
}
/// The hill beyond the runway's far end: 35 degrees either side of the runway's line, rising from 3.2 km out to its
/// height (`FloorParams::runway_hill`, 200 m) at 6.5 km and level beyond; this share of the town stands on its face, out
/// to its crest (on level land, at 0, where it stands there, behind the skyline's trees).
const HILL_HALF: f32 = 0.6;
const HILL_R0_M: f32 = 3200.0;
const HILL_R1_M: f32 = 6500.0;
const HILL_FAR_M: f32 = 15000.0;
/// The hill's foot stands at least this far past the runway's far end.
const HILL_CLEAR_M: f32 = 250.0;
/// The panels and the hill come in over dusk until the lamps are lit this much (`panels_seen`).
const PANELS_LIT: f32 = 0.05;
const TOWN_ON_HILL: f32 = 0.5;
const TOWN_HILL_FAR_M: f32 = 6500.0;
/// The tower stands this far past the threshold and to the runway's left, behind the terminal's end.
const TOWER_AT_M: f32 = 1500.0;
const TOWER_OFF_M: f32 = 700.0;
/// The touchdown zone's barrettes: the innermost light this far off the centre line, a barrette every 30 m to 900 m.
const TOUCHDOWN_IN_M: f32 = 9.0;
const TOUCHDOWN_STEP_M: f32 = 30.0;
const TOUCHDOWN_M: f32 = 900.0;
/// PAPI's units: this far past the threshold (beside the aiming point), the nearest this far off the edge, 9 m apart.
const PAPI_AT_M: f32 = 380.0;
const PAPI_OFF_M: f32 = 15.0;
const PAPI_STEP_M: f32 = 9.0;
/// A lit sign's bottom over the ground on its legs, and its faces' radiance at night in the night's frame (a white
/// legend 100 cd/m2, yellow 50, a red ground 15, a black ground what its panel leaks, 0.12).
const SIGN_BASE_M: f32 = 0.4;
const SIGN_WHITE: f32 = 100.0 * CANDELA;
const SIGN_YELLOW: f32 = 50.0 * CANDELA;
const SIGN_RED: f32 = 15.0 * CANDELA;
const SIGN_BLACK: f32 = 0.12 * CANDELA;
const SIGN_NEAR_M: f32 = 300.0;

/// A fixed hash of (i, k) to 0..1, for the town's streets.
fn hash(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77) ^ 0x2545_F491;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / 16_777_216.0
}
/// A stalk's radius, metres, and the albedos of a stalk's paint and of a lens by day.
const STALK_R_M: f32 = 0.025;
const STALK_ALBEDO: f32 = 0.3;
const LENS_ALBEDO: f32 = 0.2;
/// The edge lights' pool on the ground: the light their lens, at its own height over the ground, throws on the
/// ground round its foot (its all-round light, EDGE_ALL_ROUND_CD, at grazing incidence a few metres off; its main
/// beam's lower skirt in a strip along the row), worked out to POOL_REACH_M off the row (2.5
/// times a high light's height) and faded out from POOL_FADE_M (1.5 times its height; a cut would show as a straight
/// edge).
/// A row's lights summed along it light the ground off the row as the square of the distance falls, once that is past
/// their spacing (3 h / (step l^2) for lights `step` apart, h over the ground): the edge rows light the whole pavement
/// between them and the grass beyond (on a 45 m runway's centre line about a quarter of what they put 12 m off the
/// row), so a row's pool is worked out to ROW_REACH_M off it, faded out from ROW_FADE_M (where it is a sixteenth and
/// a sixty-fourth of its light 12 m off); a single light's as above.
const POOL_FADE_M: f32 = 12.0;
const POOL_REACH_M: f32 = 20.0;
const ROW_FADE_M: f32 = 48.0;
const ROW_REACH_M: f32 = 96.0;
/// A lit lens's image: what a lens finer than the texel sends is spread round its place as a round core (about a
/// texel across, falling off as a hyperbolic secant: CORE_TAIL; anti-aliased over the texel, its light kept at any
/// distance) and its bloom: this share
/// of its light in a soft round halo, (1 + r^2 / r0^2)^-3 with r0 BLOOM_R (a texel at least), faded out from BLOOM_IN
/// to BLOOM_OUT r0: the glow a camera's lens and the night air lay round a bright light. Its wing falls off as r^-6, as
/// a camera's does: a third of a degree off a light its glare is a few times weaker than the eye's (the CIE's
/// 10 E / theta^2); a wing falling as r^-4 laid several times that there, and a runway's rows at their real intensities
/// summed it into a clipped slab a degree tall round the vanishing point, where they are a bright line with its glow.
/// A lens tens of thousands of times brighter than the night round it then clips as a disc a few texels across and
/// falls off through every level in round rings round it, so it reads as a round glowing point with its colour at its
/// edge at the exposure a night
/// photograph takes (where the lit paint near the lights reads and the lights clip), never as a square of texels; a far
/// light is a fainter, smaller point. No spikes, no rings: a light's own glow. Where a row's lights fuse into a line its
/// bloom stays each light's own (`seen`), so the rows piling up toward the vanishing point run on as thin bright lines:
/// the line keeps its cores' share (1 - BLOOM) of the row's light and the bloom of the light nearest the look, and drops
/// the rest of the fused lights' blooms (at most BLOOM of the row's light, where hundreds stand to a texel).
/// On a map where BLOOM_TEXELS texels are under BLOOM_R (over about 3140 wide: a 4096 map's glow is 0.13 degrees) r0 is
/// BLOOM_TEXELS texels: there a far row's lights fused into a line stand a few texels apart across it, and a glow 0.17
/// degrees round each summed the rows round the vanishing point into a clipped band where the map can draw them as the
/// thin bright lines they are; a point's light is kept. From 8192 wide on (BLOOM_FINEST, the 8K map's texel) it stays the 8K
/// map's 0.067 degrees, so every finer map has the 8K map's look.
const BLOOM: f32 = 0.015;
const BLOOM_R: f32 = 0.003;
const BLOOM_TEXELS: f32 = 1.5;
const BLOOM_FINEST: f32 = std::f32::consts::TAU / 8192.0;
const BLOOM_IN: f32 = 4.0;
const BLOOM_OUT: f32 = 8.0;
/// The core's width, as a share of the texel (its standard deviation; the lens's own radius adds to it), where a row's
/// points give way to its line and along the line's ends.
const CORE_SIGMA: f32 = 0.5;
/// The core's fall-off: sech(beta / s) round a point (its sum along a row across the row's line, `line_profile`), s
/// this share of the texel (with the lens's radius: s = CORE_TAIL (alpha^2 + texel^2)^0.5), about the width a
/// biweight 1.25 texels round has, but its log falls by no more than 1 / s a radian however far under its peak, as a
/// camera's image of a point does (to CORE_IN s, then `core_cut`). A light
/// a hundred to ten thousand times over the clip then clips where its core falls through the clip, and that place
/// moves smoothly with the light's place in the texel, also once a view magnifies the map (bilinearly, in the linear
/// map): a compact core fell from a thousand times the clip to nothing within its last hundredth, so such a light
/// clipped in whole texels (squares of 2 x 2 texels where it stood at a texel's corner) and a fused row's line in
/// whole rows of texels, its edges stepping a texel wherever it crossed one. The brighter a light, the wider its
/// clipped disc (by s for each factor e), as in a photograph; under the clip it is the same small round point.
const CORE_TAIL: f32 = 0.3;
/// 1 / the integral of sech(r) r dr from 0 on (twice Catalan's constant), for the round core's norm.
const SECH_DISC: f32 = 1.0 / 1.831_931_2;
/// The round core gives way between CORE_IN and CORE_OUT times its s (`core_cut`), so a look that takes a row's
/// lights within CORE_OUT s of it (where they draw only their cores) holds all a light sends it: cut off where its
/// window ended, a light 1e5 over the clip stepped by about a clip's level (1e-5 of its peak) as the window moved.
const CORE_IN: f32 = 9.0;
const CORE_OUT: f32 = 12.0;
fn core_cut(x: f32) -> f32 {
    1.0 - smoothstep(CORE_IN, CORE_OUT, x)
}
/// The round core summed along a row of them, `u` (in its s) off their line: the integral of sech(r) core_cut(r) along
/// the line, r = (v^2 + u^2)^0.5, from a table of LINE_N places over 0 to CORE_OUT made once. A fused row's line is
/// drawn across with it, so its clipped width is its points' where they give way to it: the line's sech(u) of one
/// dimension fell off as the points' sum does only near the line (at ten s the sum is 2.2 times it), and the clipped
/// edge of a row 1e3 to 1e4 over the clip moved by about a quarter of a texel where the row fused.
const LINE_N: usize = 385;
fn line_profile(u: f32) -> f32 {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..LINE_N)
            .map(|j| {
                let u = CORE_OUT * j as f32 / (LINE_N - 1) as f32;
                let v1 = (CORE_OUT * CORE_OUT - u * u).max(0.0).sqrt();
                let n = 4000;
                let dv = v1 as f64 / n as f64;
                let mut sum = 0.0f64;
                for i in 0..=n {
                    let v = (dv * i as f64) as f32;
                    let r = (v * v + u * u).sqrt();
                    let f = (sech(r) * core_cut(r)) as f64;
                    sum += if i == 0 || i == n { 0.5 * f } else { f };
                }
                (2.0 * sum * dv) as f32
            })
            .collect()
    });
    let x = (u.abs() / CORE_OUT * (LINE_N - 1) as f32).min((LINE_N - 1) as f32);
    let j = (x as usize).min(LINE_N - 2);
    table[j] + (table[j + 1] - table[j]) * (x - j as f32)
}
/// sech(x) (|x| large: 0).
fn sech(x: f32) -> f32 {
    let e = (-x.abs()).exp();
    2.0 * e / (1.0 + e * e)
}
/// The share of sech(x / s) / (pi s) over (-inf, x]: 2 / pi atan(e^(x / s)).
fn sech_cdf(x: f32, s: f32) -> f32 {
    std::f32::consts::FRAC_2_PI * (x / s).clamp(-80.0, 80.0).exp().atan()
}
/// A light set into the pavement shines low along the runway: its intensity falls off as a Gaussian of the angle down
/// to it from level, this wide (radians, about 7 degrees), to a floor of what its prisms spill upward.
const INSET_BEAM: f32 = 0.12;
const INSET_SPILL: f32 = 0.02;
/// Its fitting's top, flush with the pavement, this far round its prisms: the pavement its light reaches starts there.
const INSET_RIM_M: f32 = 0.15;
/// What of its light goes down onto the pavement: its prisms' window stands a few millimetres over the pavement
/// (INSET_WINDOW_M) and its beam is cut off under level by the fitting's own rim, so the light falls as a Gaussian of
/// the angle down from level this wide (radians, 2 degrees): the pavement is lit within a metre or two past the
/// fitting, brightest at its rim, falling off as the cube of the distance.
const INSET_DOWN: f32 = 0.035;
/// The damp film streaks a row's lights only where its nearest light's peak intensity over the square of its distance
/// is this or more (an edge light's about 0.014 all round and 278 times that at its main beam's peak, the taxiway's
/// 4.7e-4, a floodlight's about 1e-2; the town's street lamps and the town's windows, kilometres off, 2e-5 or less:
/// only a puddle's still water mirrors them, and the lit panels: `panels_mirrored`).
const FILM_LEAST: f32 = 1.7e-4;
/// The wet mirror (`mirrored`) takes a row as its lights' mean over the stretch whose mirror can reach the look once
/// MIRROR_MEAN lights stand in it (blended in over the three before): the stretch is bounded at MIRROR_SPREADS of the
/// facets' spreads either way (past five the facets turn a 270 000th of the light of their peak), so that many lights
/// stand closer than one spread and their streaks sum as the mean does; but the MIRROR_NEAR lights nearest the ground
/// point are each reflected, as there the light changes faster than the spacing; the rest's mean is taken at
/// MIRROR_SAMPLES places, about one and a quarter spreads apart.
const MIRROR_MEAN: f32 = 8.0;
const MIRROR_SAMPLES: usize = 8;
const MIRROR_SPREADS: f32 = 5.0;
const MIRROR_NEAR: i64 = 2;
/// What an inset light (`stalk` false) sends toward an eye whose look meets it `down` (sine) below level; 1 for a light
/// on a stalk.
fn beam(stalk: bool, down: f32) -> f32 {
    if stalk {
        return 1.0;
    }
    let phi = down.clamp(-1.0, 1.0).asin() / INSET_BEAM;
    INSET_SPILL + (1.0 - INSET_SPILL) * (-phi * phi).exp()
}

/// What an inset light sends `down` (sine) under level onto the pavement, per unit of its intensity (INSET_DOWN): the
/// light the dry pavement takes (`wedge`) and the light its mirror in wet pavement takes (`RunwayLights::mirrored`).
fn inset_down(down: f32) -> f32 {
    let a = down.clamp(-1.0, 1.0).asin() / INSET_DOWN;
    (-a * a).exp()
}

/// A light's main beam over its all-round light: its peak `main` times the all-round light, aimed along its row's axis
/// (both ways, or `one_way` along it only), toed in toward the centre line by `toe` and raised by `rise` (radians),
/// falling to half its peak `half_h` to either side and `half_v` up or down, as the angle over that to the `power` (2:
/// a Gaussian); and the share of its all-round light that falls on the ground round its foot (`spill`: 1 for a lens
/// that shines all round, 0 for a sealed beam lamp whose housing sends nothing down).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aim {
    main: f32,
    toe: f32,
    rise: f32,
    half_h: f32,
    half_v: f32,
    power: f32,
    spill: f32,
    one_way: bool,
}

/// A main beam (`aim`) along a direction `along` metres along its axis, `inward` toward the centre line and `up`: its
/// fall-off round the beam's axis (`Aim::power`), toed in and raised, 1 on the axis (0 behind a beam that shines one
/// way).
fn main_beam(along: f32, inward: f32, up: f32, aim: &Aim) -> f32 {
    if aim.one_way && !(along > 0.0) {
        return 0.0;
    }
    let h = inward.atan2(along.abs()) - aim.toe;
    let v = up.atan2((along * along + inward * inward).sqrt()) - aim.rise;
    let (h2, v2) = ((h / aim.half_h) * (h / aim.half_h), (v / aim.half_v) * (v / aim.half_v));
    if aim.power == 2.0 {
        return (-std::f32::consts::LN_2 * (h2 + v2)).exp();
    }
    if aim.power == 4.0 {
        return (-std::f32::consts::LN_2 * (h2 * h2 + v2 * v2)).exp();
    }
    (-std::f32::consts::LN_2 * (h2.powf(0.5 * aim.power) + v2.powf(0.5 * aim.power))).exp()
}

/// The ground an edge row lights with its main beam as well as its all-round light (`RunwayLights::pools`): for each
/// place l off the row (toward the centre line positive) the light its lights throw there summed along the row, over
/// that of their all-round light alone, its lenses `h` over the ground and the beam's peak `main` times the all-round
/// light. A lens's all-round light lights the ground as 3/2 h r^2 / R^5 (r along the ground, R to the lens), its main
/// beam as main g h / R^3 (g the beam's Gaussian toward the ground point, `main_beam`): from the foot out to a few
/// metres the ground lies far under the beam's axis, and from 10 m on along the row (the ground a degree or two down)
/// its lower skirt adds two or three times the all-round light.
/// A beam that shines one way lights a place in a row's middle from the lights on one side of it only: there the ratio
/// is half of one plus the both-ways ratio.
#[derive(Clone, Debug)]
struct AimSums {
    h: f32,
    aim: Aim,
    ratio: Vec<f32>,
}
/// (to ROW_REACH_M either side, as far as a row's pool reaches, half a metre apart: the beam's lower skirt turns
/// toward its axis as the place moves off the row, so the ratio keeps rising out there)
const AIM_L1: f32 = ROW_REACH_M;
const AIM_N: usize = 4 * ROW_REACH_M as usize + 1;
const AIM_S: usize = 240;
const AIM_S0: f32 = 0.01;
const AIM_S1: f32 = 3000.0;

impl AimSums {
    fn new(h: f32, aim: Aim) -> AimSums {
        let main = aim.main;
        let ratio = (0..AIM_N)
            .map(|j| {
                let l = AIM_L1 * (2.0 * j as f32 / (AIM_N - 1) as f32 - 1.0);
                // both sums over s in the logarithm (f s d ln s), from AIM_S0 to AIM_S1 metres along (the beam is the
                // same both ways along)
                let f = |s: f32| -> (f64, f64) {
                    let r2 = s * s + l * l;
                    let big = r2 + h * h;
                    let inv = h / (big * big * big.sqrt());
                    let g = main_beam(s, l, -h, &aim);
                    ((r2 * inv) as f64, ((r2 + main * g * big / 1.5) * inv) as f64)
                };
                // (from the foot to AIM_S0 as at AIM_S0)
                let first = f(AIM_S0);
                let mut prev = (first.0 * AIM_S0 as f64, first.1 * AIM_S0 as f64);
                let (mut all, mut aimed) = prev;
                let step = (AIM_S1 / AIM_S0).ln() / (AIM_S - 1) as f32;
                for i in 1..AIM_S {
                    let s = AIM_S0 * (step * i as f32).exp();
                    let (a, b) = f(s);
                    let next = (a * s as f64, b * s as f64);
                    all += 0.5 * (prev.0 + next.0) * step as f64;
                    aimed += 0.5 * (prev.1 + next.1) * step as f64;
                    prev = next;
                }
                let r = if all > 0.0 { (aimed / all) as f32 } else { 1.0 };
                if aim.one_way { 0.5 * (1.0 + r) } else { r }
            })
            .collect();
        AimSums { h, aim, ratio }
    }

    /// The ratio at l off the row (signed, toward the centre line positive), held at the table's ends.
    fn at(&self, l: f32) -> f32 {
        let x = ((l / AIM_L1 + 1.0) * 0.5 * (AIM_N - 1) as f32).clamp(0.0, (AIM_N - 1) as f32);
        let j = (x.floor() as usize).min(AIM_N - 2);
        self.ratio[j] + (self.ratio[j + 1] - self.ratio[j]) * (x - j as f32)
    }
}

/// A row of lights on stalks, their lenses `h` over level ground and `step` apart from 0 to `span` along it: their
/// pools (3/2 h r^2 / (r^2 + h^2)^2.5 each, r off its foot) summed along the row as its lights smeared along it one a
/// step, from half a step before its first to half a step past its last, at `t` along the row with `big` = l^2 + h^2
/// (l off it), meant over a footprint `w` along it. So a short bar's light falls off as its few lights' (n / l^3), a
/// long row's as its line's (3 h / (step l^2)), and a row's ends and the seam between two rows fade over about l,
/// as their lights' do, not at a cut. Worked through the pool's integral and the integral of that, in f64 (their
/// differences over a footprint of centimetres at kilometres along).
fn row_pools(t: f32, big: f32, h: f32, step: f32, span: f32, w: f32) -> f32 {
    let (big, h2) = (big as f64, (h * h) as f64);
    // the integral along of the integral along of a pool: 3/2 h (sqrt(q) / L - h^2 (2 sqrt(q) - L / sqrt(q)) / (3 L^2)),
    // q = s^2 + L, L = l^2 + h^2 (the 3/2 h outside)
    let g = |s: f64| {
        let r = (s * s + big).sqrt();
        r / big - h2 * (2.0 * r - big / r) / (3.0 * big * big)
    };
    let w = (w as f64).max(1.0e-4);
    let (a, b) = ((t - span - 0.5 * step) as f64, (t + 0.5 * step) as f64);
    let sum = (g(b + 0.5 * w) - g(b - 0.5 * w)) - (g(a + 0.5 * w) - g(a - 0.5 * w));
    (1.5 * h as f64 * sum / (w * step as f64)).max(0.0) as f32
}

/// A light set into the pavement's light on it per unit of its intensity, `s` metres along its row from it and `l` off
/// the row, its prisms' window `h` over the pavement (`RunwayLights::pools`): its intensity toward the pavement point (the
/// Gaussian of the angle down, INSET_DOWN) times h / r^3 (grazing incidence), within its beam's Gaussian across the row,
/// as wide as the fitting's window at the fitting and widening by INSET_BEAM a metre on; from the fitting's rim on
/// (INSET_RIM_M): over its own top, behind and round its window, its light does not fall. (Held flat over the top at
/// the rim's value, a window 3 mm up lit the top with what it lays at the rim, 0.64 of its intensity per square metre,
/// 3 100 lx under the threshold's green: a clipped disc at every inset light's foot, the hottest pavement of its pool,
/// where a window 3 cm up had left it dark.)
fn wedge(s: f32, l: f32, h: f32) -> f32 {
    if s.abs() < INSET_RIM_M {
        return 0.0;
    }
    let tk = s.abs();
    let r2 = tk * tk + l * l;
    let r = r2.sqrt();
    let w = l / (tk * INSET_BEAM + INSET_RIM_M);
    h * inset_down((h / r).min(1.0)) * (-w * w).exp() / (r2 * r)
}

/// A light set into the pavement's light summed along its row (`wedge` over s, its prisms `h` over the pavement):
/// from the fitting out to s (`cum`, at WEDGE_S places of s: 0, the fitting's rim, then evenly in the logarithm out to
/// WEDGE_S1 metres) and both ways all along (`along`), at WEDGE_N places l off the row (0, then evenly in the
/// logarithm from WEDGE_L0 to WEDGE_L1 metres), and that summed again across from the row out to l (`across`). A
/// footprint's mean along and across then keeps the light the patch it spans takes, at any size of map, and a row's
/// mean is its lights' own (`RunwayLights::pools`).
#[derive(Clone, Debug)]
struct WedgeSums {
    h: f32,
    cum: Vec<f32>,
    along: Vec<f32>,
    across: Vec<f32>,
}
const WEDGE_N: usize = 97;
const WEDGE_L0: f32 = 0.002;
const WEDGE_L1: f32 = 40.0;
const WEDGE_S: usize = 194;
const WEDGE_S1: f32 = 2000.0;
/// A light set into the pavement's wedge reaches this far off its row, faded out from INSET_FADE_M: beyond, its light
/// falls off as 1 / l^2 and holds about a two-hundredth of what it throws on the pavement.
const INSET_REACH_M: f32 = 4.0;
/// A lone light set into the pavement (a bar's, `bar_pool`) lights it this far along its beam: there its wedge holds a
/// seventeen-hundredth of what it lays 5 m on, far under the light the edge rows lay there; faded out over its last
/// quarter. Across its beam it reaches LONE_WEDGE_WIDTHS of its wedge's width there (`wedge`: a Gaussian, e^-9 at
/// three), faded from two: a row's INSET_REACH_M cut a bar light's wedge, 2.5 m wide at 20 m and 5 m at 40 m, at about
/// half its light along straight lines, parallel strips where it fans.
const LONE_INSET_REACH_M: f32 = 60.0;
const LONE_WEDGE_WIDTHS: f32 = 3.0;
const INSET_FADE_M: f32 = 2.0;

impl WedgeSums {
    fn l_place(j: usize) -> f32 {
        if j == 0 { 0.0 } else { WEDGE_L0 * (WEDGE_L1 / WEDGE_L0).powf((j - 1) as f32 / (WEDGE_N - 2) as f32) }
    }

    fn s_place(i: usize) -> f32 {
        if i == 0 { 0.0 } else { INSET_RIM_M * (WEDGE_S1 / INSET_RIM_M).powf((i - 1) as f32 / (WEDGE_S - 2) as f32) }
    }

    fn new(h: f32) -> WedgeSums {
        let mut cum = vec![0.0f32; WEDGE_N * WEDGE_S];
        let mut along = vec![0.0f32; WEDGE_N];
        for j in 0..WEDGE_N {
            let l = WedgeSums::l_place(j);
            // nothing over the fitting's top, then the trapezoids in the logarithm of s (f s d ln s) from its rim
            let mut sum = 0.0f64;
            let mut prev = (INSET_RIM_M * wedge(INSET_RIM_M, l, h)) as f64;
            for i in 2..WEDGE_S {
                let s = WedgeSums::s_place(i);
                let f = (s * wedge(s, l, h)) as f64;
                sum += 0.5 * (prev + f) * (s as f64 / WedgeSums::s_place(i - 1) as f64).ln();
                cum[j * WEDGE_S + i] = sum as f32;
                prev = f;
            }
            along[j] = (2.0 * sum) as f32;
        }
        let mut across = vec![0.0f32; WEDGE_N];
        let mut sum = 0.0f64;
        for j in 1..WEDGE_N {
            sum += 0.5 * (along[j - 1] + along[j]) as f64 * (WedgeSums::l_place(j) - WedgeSums::l_place(j - 1)) as f64;
            across[j] = sum as f32;
        }
        WedgeSums { h, cum, along, across }
    }

    /// The place l (0 or more) as an index into the table and the share toward the next; None past its end.
    fn l_index(l: f32) -> Option<(usize, f32)> {
        if l < WEDGE_L0 {
            return Some((0, l / WEDGE_L0));
        }
        let x = 1.0 + (l / WEDGE_L0).ln() / (WEDGE_L1 / WEDGE_L0).ln() * (WEDGE_N - 2) as f32;
        if !(x < (WEDGE_N - 1) as f32) {
            return None;
        }
        let j = x.floor();
        Some((j as usize, x - j))
    }

    /// The light summed along the row at l off it (past the table, falling off as 1 / l^2).
    fn along(&self, l: f32) -> f32 {
        let l = l.abs();
        match WedgeSums::l_index(l) {
            Some((j, f)) => self.along[j] + (self.along[j + 1] - self.along[j]) * f,
            None => self.along[WEDGE_N - 1] * (WEDGE_L1 / l) * (WEDGE_L1 / l),
        }
    }

    /// That summed across from the row out to l (signed, as l).
    fn across(&self, l: f32) -> f32 {
        let a = l.abs();
        let sum = match WedgeSums::l_index(a) {
            Some((j, f)) => self.across[j] + (self.across[j + 1] - self.across[j]) * f,
            None => self.across[WEDGE_N - 1] + self.along[WEDGE_N - 1] * WEDGE_L1 * (1.0 - WEDGE_L1 / a),
        };
        sum.copysign(l)
    }

    /// The light summed along the row, its mean over a footprint `w` wide across it about l off it: over a strip
    /// clear of the row by its own width (where it is smooth) a three-place mean, else the sum across's difference.
    fn mean(&self, l: f32, w: f32) -> f32 {
        let l = l.abs();
        if !(w > 1.0e-6) {
            return self.along(l);
        }
        if w < 0.5 * l {
            return (self.along(l - 0.5 * w) + 4.0 * self.along(l) + self.along(l + 0.5 * w)) / 6.0;
        }
        (self.across(l + 0.5 * w) - self.across(l - 0.5 * w)) / w
    }

    /// The light summed along from the fitting out to s (0 or more) at l off the row.
    fn cum(&self, s: f32, l: f32) -> f32 {
        let (i, fs) = if s < INSET_RIM_M {
            (0, s / INSET_RIM_M)
        } else {
            let x = 1.0 + (s / INSET_RIM_M).ln() / (WEDGE_S1 / INSET_RIM_M).ln() * (WEDGE_S - 2) as f32;
            if x < (WEDGE_S - 1) as f32 { (x.floor() as usize, x - x.floor()) } else { (WEDGE_S - 2, 1.0) }
        };
        let row = |j: usize| {
            let c = &self.cum[j * WEDGE_S..(j + 1) * WEDGE_S];
            c[i] + (c[i + 1] - c[i]) * fs
        };
        match WedgeSums::l_index(l.abs()) {
            Some((j, fl)) => row(j) + (row(j + 1) - row(j)) * fl,
            None => row(WEDGE_N - 1) * (WEDGE_L1 / l) * (WEDGE_L1 / l),
        }
    }

    /// The light summed along from the far end of the dark side to x (s along the side the light shines to) of a light
    /// shining one way only: its wedge on that side from its fitting's rim on (none over its top).
    fn one_way(&self, x: f32, l: f32) -> f32 {
        if x >= INSET_RIM_M { self.cum(x, l) } else { 0.0 }
    }

    /// One light's wedge (shining both ways, or one way `facing`, -1 or 1 along the row) at s from it and l off the
    /// row, its mean over a footprint `wa` long along the row: where the footprint is short and clear of the fitting
    /// (where the wedge is smooth), a three-place mean, else the sum along's difference.
    fn box_along(&self, s: f32, l: f32, wa: f32, facing: f32) -> f32 {
        let point = |s: f32| wedge(s, l, self.h) * if facing == 0.0 { 1.0 } else { smoothstep(-INSET_RIM_M, INSET_RIM_M, s * facing) };
        if !(wa > 1.0e-4) {
            return point(s);
        }
        if s.abs() - 0.5 * wa > INSET_RIM_M && wa < 0.5 * s.abs() {
            return (point(s - 0.5 * wa) + 4.0 * point(s) + point(s + 0.5 * wa)) / 6.0;
        }
        let (s0, s1) = (s - 0.5 * wa, s + 0.5 * wa);
        let sum = if facing == 0.0 {
            self.cum(s1.abs(), l).copysign(s1) - self.cum(s0.abs(), l).copysign(s0)
        } else if facing > 0.0 {
            self.one_way(s1, l) - self.one_way(s0, l)
        } else {
            self.one_way(-s0, l) - self.one_way(-s1, l)
        };
        sum / wa
    }
}

/// What a kind of runway light is: its colour (luminance 1), its intensity toward the viewer (radiant intensity per
/// unit of its colour's luminance, `floor::LAMP_INTENSITY`'s unit), its lens's radius and its centre's height over the
/// ground (metres), whether it stands on a stalk (else it is set into the pavement), the intensity it throws down on
/// the ground round it (0: none), whether its fitting is drawn (a far street lamp or window is only its light) and,
/// for a light set into the pavement that shines one way only, which way along its row (-1 or 1; 0 both ways); a light
/// on a stalk with a main beam over its all-round light, that beam (`Aim`: along its row both ways, or one way
/// against it, out along the approach). A light set into the pavement sends its light onto the pavement from its
/// prisms' window, `window` metres over it (INSET_WINDOW_M), at `under` times its intensity (`under_level`, from its
/// main beam's vertical coverage); a light on a stalk from its lens (`window` its height, `under` 1).
#[derive(Clone, Copy, Debug)]
struct Fitting {
    colour: Vec3f,
    intensity: f32,
    lens: f32,
    height: f32,
    stalk: bool,
    pool: f32,
    shown: bool,
    facing: f32,
    aim: Option<Aim>,
    window: f32,
    under: f32,
}

/// How high a light set into the pavement stands over it is its fixture's style (the FAA's Advisory Circular
/// 150/5345-46E, Specification for Runway and Taxiway Light Fixtures, 2016, 1.2.4): Style 3 at most a quarter inch
/// (6.35 mm), Style 2 to half an inch (12.7 mm), any type in either; Style 1 to an inch (25.4 mm), allowed only for the
/// higher-intensity types (the inset runway edge, threshold/end and approach lights, L-850C, D and E). Its prisms'
/// window stands about half its height over the pavement, and what it sends just under level onto the pavement leaves
/// from there and lays I h / d^3 there, d metres on (a ray from that height meets the pavement d on at h / d radians
/// under level): the far pool grows with the window's height, the light under level being the same. A chosen height
/// within those classes: every kind low profile, Style 3 (the class open to every type, the threshold's and the end's
/// L-850D among them), its window INSET_WINDOW_M. The threshold's bar as a 12-inch fitting of Style 2 (its window
/// 6 mm up) laid twice its light 1 to 10 m on (29 lx a metre on, 0.24 at 5 m against 15 and 0.12) and drew its green
/// fans on the pad seen from the approach at the owner's EV 4.8 longer, where his first picture shows none. A
/// lens 3 cm up, as the lights were drawn, laid ten times this light on the pavement in front of each light: the
/// threshold's green wedges across the pad and their wet cones reaching the eye.
const INSET_WINDOW_M: f32 = 0.003;
/// A main beam's mean over its ellipse (the AC's minimum average intensity is taken over it, and every point of it is
/// at least half that), for a beam falling off as a Gaussian with its half at the ellipse's edge: (1 - 1/2) / ln 2 of
/// its peak.
const MAIN_MEAN: f32 = 0.5 / std::f32::consts::LN_2;
/// A light set into the pavement's intensity just under level over its main beam's mean (the AC's table 1): its main
/// beam covers `v0` to `v1` degrees up (the threshold's green 1 to 10, the end's red 0.2 to 4.7, the centre line's
/// 0.2 to 9, the touchdown zone's 2 to 9, an approach light's 1 to 9, a taxiway centre light's 1 to 10), its 50 %
/// there and its peak in the middle, so level lies (v0 + v1) / (v1 - v0) of its half height under its peak.
fn under_level(v0: f32, v1: f32) -> f32 {
    let x = (v0 + v1) / (v1 - v0);
    (-std::f32::consts::LN_2 * x * x).exp() / MAIN_MEAN
}

/// Aviation colours, linear, each scaled to luminance 1 where it is used: a filtered lamp as a camera's three channels
/// take it, chosen against the owner's night pictures (the hue of his green, red and amber rings), not ICAO's
/// chromaticities (Annex 14, appendix 1, as remembered: red x 0.68 y 0.32, yellow a deep amber x 0.575 y 0.395, green
/// x 0.2 y 0.55, blue x 0.15 y 0.09; the constants here sit at red 0.584/0.343, green 0.285/0.474, amber 0.489/0.422,
/// blue 0.189/0.161): a filter's colour is a band, not a line, so its light falls a little in the other two channels
/// too (a tenth of the green's in red, a quarter in blue; a sixteenth of the red's in green). So a light far over the
/// clip clips white at its core, its colour in its halo where it falls back under the clip (the owner's pictures:
/// white cores in green, red and amber rings), where a colour with nothing in a channel stayed saturated at any
/// brightness and a green with a fifth in blue clipped cyan.
const AVIATION_RED: [f32; 3] = [1.0, 0.06, 0.03];
const AVIATION_GREEN: [f32; 3] = [0.12, 1.0, 0.28];
const AVIATION_YELLOW: [f32; 3] = [1.0, 0.36, 0.04];
const AVIATION_BLUE: [f32; 3] = [0.06, 0.22, 1.0];

fn lum1(c: [f32; 3]) -> Vec3f {
    let c = vec3f(c[0], c[1], c[2]);
    c * (1.0 / (0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z))
}

/// The kinds, as the owner's night pictures show them and ICAO sets their colours and intensities (CANDELA): warm edge
/// lights each with a pool on the ground, the last stretch yellow; a white centre row, red toward the end; green and
/// red bars; bright warm approach lights on stalks.
fn edge() -> Fitting {
    let intensity = EDGE_ALL_ROUND_CD * CANDELA;
    Fitting { colour: super::studio::kelvin_to_rgb(2400.0), intensity, lens: 0.06, height: 0.35, stalk: true, pool: intensity, shown: true, facing: 0.0, aim: Some(EDGE_AIM), window: 0.35, under: 1.0 }
}
fn edge_caution() -> Fitting {
    let f = edge();
    Fitting { colour: lum1(AVIATION_YELLOW), intensity: f.intensity * YELLOW_PASS, pool: f.pool * YELLOW_PASS, ..f }
}
/// (a light set into the pavement lights it only in a narrow wedge along its beam, from its fitting's rim on, and
/// that within a few metres: `RunwayLights::pools`)
fn centre_white() -> Fitting {
    let (intensity, under) = (2500.0 * CANDELA, under_level(0.2, 9.0));
    Fitting { colour: super::studio::kelvin_to_rgb(4000.0), intensity, lens: 0.025, height: 0.02, stalk: false, pool: intensity * under, shown: true, facing: 0.0, aim: None, window: INSET_WINDOW_M, under }
}
fn centre_red() -> Fitting {
    let f = centre_white();
    let intensity = 2500.0 * CANDELA * RED_PASS;
    Fitting { colour: lum1(AVIATION_RED), intensity, pool: intensity * f.under, ..f }
}
/// A bar across an end: the threshold's green toward the approach (10 000 cd), the runway end's red toward the runway
/// (2 500 cd). The intensities are ICAO's (Annex 14, as the owner's airport has them), the beams' coverage the AC's:
/// its table 1 asks a US threshold/end light (L-850D) for 3 300 cd of green and an elevated one (L-862E, table 2)
/// for 3 200, a third of ICAO's 10 000.
fn bar(green: bool) -> Fitting {
    let intensity = if green { 10_000.0 } else { 2500.0 } * CANDELA;
    let under = if green { under_level(1.0, 10.0) } else { under_level(0.2, 4.7) };
    Fitting { colour: lum1(if green { AVIATION_GREEN } else { AVIATION_RED }), intensity, lens: 0.03, height: 0.03, stalk: false, pool: 0.0, shown: true, facing: 0.0, aim: None, window: INSET_WINDOW_M, under }
}
/// A touchdown zone light: set into the pavement, white, shining toward the aircraft coming in to land (twice a
/// centre light's intensity; back along the runway, -1 along its rows); from behind its fitting's dark top.
fn touchdown(front: bool) -> Fitting {
    let (intensity, under) = (if front { 5000.0 * CANDELA } else { 0.0 }, under_level(2.0, 9.0));
    Fitting { colour: super::studio::kelvin_to_rgb(4000.0), intensity, lens: 0.025, height: 0.02, stalk: false, pool: intensity * under, shown: true, facing: -1.0, aim: None, window: INSET_WINDOW_M, under }
}
/// A threshold wing bar's light: green on a short stalk, toward the aircraft coming in, its main beam WING_AIM over
/// EDGE_ALL_ROUND_CD all round, seen, mirrored and lighting the grass in front of it through that one beam (seen far
/// off its beam, from the runway beside it, as its all-round light); from behind a faint spill.
fn wing(front: bool) -> Fitting {
    let (intensity, aim) = if front { (EDGE_ALL_ROUND_CD * CANDELA, Some(WING_AIM)) } else { (0.05, None) };
    Fitting { colour: lum1(AVIATION_GREEN), intensity, lens: 0.04, height: 0.3, stalk: true, pool: if front { intensity } else { 0.0 }, shown: true, facing: 0.0, aim, window: 0.3, under: 1.0 }
}
/// A bar's light (`bar`) on the ground: what it sends just under level (`Fitting::under`) thrown out across the bar
/// along the runway toward `toward` (-1 or 1: the side whose colour it shows), as a light set into the pavement lights
/// it (`wedge`, from its window), nothing of it seen.
fn bar_pool(f: &Fitting, toward: f32) -> Fitting {
    Fitting { intensity: 0.0, shown: false, pool: f.intensity * f.under, facing: toward, ..*f }
}
/// A PAPI unit's two lamps behind one lens on its box (0.9 m up): white seen from above its setting angle, red (the
/// white through a red filter) from below; toward the aircraft coming in, from behind its back's faint spill (its
/// housing still stands there).
fn papi(white: bool, front: bool) -> Fitting {
    let (colour, intensity) = if white { (super::studio::kelvin_to_rgb(5500.0), 15_000.0 * CANDELA) } else { (lum1(AVIATION_RED), 15_000.0 * CANDELA * RED_PASS) };
    Fitting { colour, intensity: if front { intensity } else { 0.05 }, lens: 0.12, height: 0.9, stalk: true, pool: 0.0, shown: true, facing: 0.0, aim: None, window: 0.9, under: 1.0 }
}
/// An obstruction light: steady red all round on a roof's or a short mast's top (ICAO's low-intensity type B, 32 cd),
/// on a mast taller than 45 m a medium-intensity one (type C, 2 000 cd).
fn obstruction(height: f32) -> Fitting {
    let intensity = if height > 45.0 { 2000.0 } else { 32.0 } * CANDELA;
    Fitting { colour: lum1(AVIATION_RED), intensity, lens: 0.1, height, stalk: true, pool: 0.0, shown: false, facing: 0.0, aim: None, window: height, under: 1.0 }
}
/// A taxiway's edge light: a small blue globe on a stalk, far fainter than the runway's, shining all round (a few
/// candela).
fn taxiway() -> Fitting {
    Fitting { colour: lum1(AVIATION_BLUE), intensity: 5.0 * CANDELA, lens: 0.04, height: 0.3, stalk: true, pool: 0.0, shown: true, facing: 0.0, aim: None, window: 0.3, under: 1.0 }
}
/// A helipad's perimeter light (room_marks.rs `Helipad`, a roof's plant item "helipad"): a green globe on a short
/// stalk round the touchdown area's edge, shining all round and up from about level, its base taking what would go
/// steeply down, so it lays no pool on the deck (as a taxiway's edge globe; the owner's night reference, a night
/// landing's green ring, shows none round any light, where the stalk's pool laid some 9 lx a metre off). HELIPAD_CD is chosen
/// against the owner's night reference (a night landing's green ring: points clearly brighter than the lit deck, far
/// under the white floods), the order of a taxiway centre light's green; its lens and stalk are the caged globes on
/// short stalks of a tower's roof pad (NordStar's, by day).
fn helipad() -> Fitting {
    let intensity = HELIPAD_CD * CANDELA;
    Fitting { colour: lum1(AVIATION_GREEN), intensity, lens: HELIPAD_LENS_M, height: HELIPAD_LIGHT_M, stalk: true, pool: 0.0, shown: true, facing: 0.0, aim: None, window: HELIPAD_LIGHT_M, under: 1.0 }
}
/// A helipad's perimeter light: its intensity all round (cd), its globe's radius and its centre's height over the deck
/// (m), and how far outside the painted edge it stands (m).
const HELIPAD_CD: f32 = 30.0;
const HELIPAD_LENS_M: f32 = 0.06;
pub(crate) const HELIPAD_LIGHT_M: f32 = 0.35;
const HELIPAD_OUT_M: f32 = 0.4;
/// A taxiway's centre light: green, set into its pavement, shining both ways along it (100 cd: the AC's L-852D).
fn taxiway_centre() -> Fitting {
    let (intensity, under) = (100.0 * CANDELA, under_level(1.0, 10.0));
    Fitting { colour: lum1(AVIATION_GREEN), intensity, lens: 0.025, height: 0.02, stalk: false, pool: intensity * under, shown: true, facing: 0.0, aim: None, window: INSET_WINDOW_M, under }
}
/// What stands round the airport at night, seen only as its lights: a town's street lamps (sodium, white, a few
/// coloured) and the apron's floodlights on their masts.
fn street(colour: Vec3f, intensity: f32) -> Fitting {
    Fitting { colour, intensity, lens: 0.25, height: 8.0, stalk: true, pool: 0.0, shown: false, facing: 0.0, aim: None, window: 8.0, under: 1.0 }
}
/// (it throws its pool on the apron under it)
fn flood() -> Fitting {
    Fitting { colour: super::studio::kelvin_to_rgb(4500.0), intensity: FLOOD_CD * CANDELA, lens: 0.6, height: FLOOD_H_M, stalk: true, pool: FLOOD_POOL_CD * CANDELA, shown: false, facing: 0.0, aim: None, window: FLOOD_H_M, under: 1.0 }
}
/// An approach light `out` metres before the threshold (20 000 cd in its main beam, `approach_aim`, out along the
/// approach): toward the aircraft coming in it lights the grass in front of it; seen from behind only its back's faint
/// spill.
fn approach(front: bool, out: f32) -> Fitting {
    let all_round = 20_000.0 * CANDELA / (1.0 + APPROACH_MAIN);
    let (intensity, aim) = if front { (all_round, Some(approach_aim(out))) } else { (0.05, None) };
    Fitting { colour: super::studio::kelvin_to_rgb(3000.0), intensity, lens: 0.07, height: 0.6, stalk: true, pool: if front { intensity } else { 0.0 }, shown: true, facing: 0.0, aim, window: 0.6, under: 1.0 }
}
/// An approach light on the paved area before the threshold (RUNWAY_PAD_M): set into the pavement, as bright, shining
/// out along the approach (-1 along its rows) and lighting the pavement in front of it as a light set into it does;
/// from behind its fitting's dark top.
fn approach_inset(front: bool) -> Fitting {
    let (intensity, under) = (if front { 20_000.0 * CANDELA } else { 0.0 }, under_level(1.0, 9.0));
    Fitting { colour: super::studio::kelvin_to_rgb(3000.0), intensity, lens: 0.03, height: 0.03, stalk: false, pool: intensity * under, shown: true, facing: -1.0, aim: None, window: INSET_WINDOW_M, under }
}

/// One row of equal lights in a straight line (metres from the viewer, the ground at -eye): `count` lights `step` apart
/// from `p0` along the level unit `a`. The plane through the eye and the row is kept for the look's solve: its unit
/// normal `n`, the unit `b` in it across the row (toward the row), the row's distance from the eye in it `c` and p0's
/// place along `a`; how far off that plane, as an angle, anything of the row is drawn (`reach`, from the row's nearest
/// light, not its endless line); its length `span` and its ends' places as angles along it seen from the eye.
#[derive(Clone, Copy, Debug)]
struct LightRow {
    p0: Vec3f,
    a: Vec3f,
    step: f32,
    count: u32,
    /// The lens's radiance (its colour times its intensity over its area) and its pool's intensity in its colour.
    glow: Vec3f,
    pool: Vec3f,
    /// A light set into the pavement: how far under its lens's centre its prisms' window stands, from which it sends
    /// its light onto the pavement, and what it sends just under level over its intensity (`Fitting::window`,
    /// `Fitting::under`); 0 and 1 for a light on a stalk.
    drop: f32,
    under: f32,
    lens: f32,
    stalk: bool,
    shown: bool,
    n: Vec3f,
    b: Vec3f,
    c: f32,
    pa: f32,
    reach: f32,
    span: f32,
    ends: [f32; 2],
    /// The elevation (tangent) the highest of its lenses' glow reaches seen from the eye, and the lowest its stalks'
    /// feet reach (a row standing far off lies in a thin band round the horizon).
    top: f32,
    low: f32,
    /// How far off the row its pool reaches on the ground and where it starts to fade (a high light's pool is wider;
    /// a single light's measured from its foot), its lights' facing (`Fitting::facing`) and, set into the pavement,
    /// its sums' place in `RunwayLights::wedges`.
    pool_reach: f32,
    pool_fade: f32,
    facing: f32,
    wedge: usize,
    /// Its nearest light's peak intensity (its main beam's, where it has one: an approach light's beam is aimed at a
    /// viewer before it) over the square of its distance from the eye (the damp film's cull, `mirrored`).
    near_e: f32,
    /// The bearings it spans seen from the eye: the level unit through their middle, and the half span (radians) widened
    /// by the most anything of it stands off level, with its cosine and sine (infinite: a row passing by the eye's foot
    /// spans every bearing).
    az: [f32; 2],
    az_half: f32,
    az_cs: [f32; 2],
    /// A main beam's peak over the row's all-round light (0: none; the edge rows', EDGE_MAIN) and the beam (`Aim`), and
    /// the level unit from the row toward the line along it through the eye's foot (the centre line), which its beam is
    /// toed in toward (on that line, a unit across it); with a main beam and a pool, its sums' place in
    /// `RunwayLights::aims`.
    main: f32,
    beam: Aim,
    inward: Vec3f,
    aim: usize,
}

impl LightRow {
    fn new(p0: Vec3f, a: Vec3f, step: f32, count: u32, f: Fitting, gain: f32) -> LightRow {
        // (a row whose line runs through the eye takes the plane through it a millimetre under the eye: any plane
        // holding the line would do, and the lights are drawn from their own places)
        let n = Vec3f::cross(p0, a);
        let n = if n.length() > 1.0e-6 { n } else { Vec3f::cross(p0 - vec3f(0.0, 1.0e-3, 0.0), a) }.normalize();
        let b = Vec3f::cross(n, a);
        let c = p0.dot(b);
        let pa = p0.dot(a);
        let span = (count.max(1) - 1) as f32 * step;
        // the row's light nearest the eye: nothing of the row is nearer, so its angles are the largest
        let near = p0 + a * (-pa).clamp(0.0, span);
        let level = (near.x * near.x + near.z * near.z).sqrt().max(1.0e-3);
        // the stalk hangs its height under the lens; a lens's glow reaches four of its radii
        let reach = (f.height + f.lens).max(4.0 * f.lens) / near.length().max(1.0e-3);
        let along = |t: f32| ((pa + t) / c.abs().max(1.0e-12)).atan();
        let near_d = near.length().max(1.0e-3);
        // the bearings of its ends and the shorter arc between them (a segment that does not pass the eye's foot spans
        // less than half a turn); anything of it stands off level by at most its lens's glow over it and its stalk's
        // foot under it at the nearest light's distance, and a look that far off the arc's bearings misses it by more
        // than that turn less that height
        let end = p0 + a * span;
        let (l0, l1) = ((p0.x * p0.x + p0.z * p0.z).sqrt(), (end.x * end.x + end.z * end.z).sqrt());
        let (mut az, mut az_half) = ([1.0, 0.0], f32::INFINITY);
        if level > 1.0 && l0 > 1.0e-3 && l1 > 1.0e-3 {
            let (u0, u1) = ([p0.x / l0, p0.z / l0], [end.x / l1, end.z / l1]);
            let mid = [u0[0] + u1[0], u0[1] + u1[1]];
            let m = (mid[0] * mid[0] + mid[1] * mid[1]).sqrt();
            if m > 1.0e-4 {
                az = [mid[0] / m, mid[1] / m];
                let off = ((p0.y.abs() + f.height + 4.0 * f.lens) / level).atan();
                az_half = 0.5 * (u0[0] * u1[0] + u0[1] * u1[1]).clamp(-1.0, 1.0).acos() + off;
            }
        }
        LightRow {
            p0,
            a,
            step,
            count,
            glow: f.colour * (gain * f.intensity / (std::f32::consts::PI * f.lens * f.lens)),
            pool: f.colour * (gain * f.pool),
            drop: (f.height - f.window).max(0.0),
            under: f.under,
            lens: f.lens,
            stalk: f.stalk,
            shown: f.shown,
            n,
            b,
            c,
            pa,
            reach,
            span,
            ends: [along(-0.5 * step), along(span + 0.5 * step)],
            top: (p0.y + 4.0 * f.lens).max(0.0) / level,
            low: (p0.y - f.height).min(0.0) / level,
            // (a lone light with a main beam, an approach crossbar's, lights the ground out along its beam's lower
            // skirt as far as a row does: its skirt nears the ground as the place moves out, so 20 m on it still lays
            // a quarter of its light 12 m on, and a cut there drew a straight edge across the approach)
            // (a lone light set into the pavement that shines one way, a bar's: its wedge widens along its beam out to
            // LONE_INSET_REACH_M, and is faded where it stands at its own width, `pools`)
            pool_reach: match (f.stalk, count, f.aim.is_some()) {
                (false, 1, _) if f.facing != 0.0 => LONE_WEDGE_WIDTHS * (LONE_INSET_REACH_M * INSET_BEAM + INSET_RIM_M),
                (false, _, _) => INSET_REACH_M,
                (true, 1, false) => POOL_REACH_M.max(6.0 * f.height),
                _ => ROW_REACH_M.max(2.5 * f.height),
            },
            pool_fade: match (f.stalk, count, f.aim.is_some()) {
                (false, _, _) => INSET_FADE_M,
                (true, 1, false) => POOL_FADE_M.max(4.0 * f.height),
                _ => ROW_FADE_M.max(1.5 * f.height),
            },
            facing: f.facing,
            wedge: 0,
            near_e: f.intensity * (1.0 + f.aim.map_or(0.0, |aim| aim.main)) / (near_d * near_d),
            az,
            az_half,
            az_cs: [az_half.cos(), az_half.sin()],
            main: f.aim.map_or(0.0, |aim| aim.main),
            beam: f.aim.unwrap_or(EDGE_AIM),
            inward: {
                let off = vec3f(p0.x, 0.0, p0.z) - vec3f(a.x, 0.0, a.z) * (p0.x * a.x + p0.z * a.z);
                if off.length() > 1.0e-3 { off * (-1.0 / off.length()) } else { vec3f(a.z, 0.0, -a.x) }
            },
            aim: 0,
        }
    }

    /// The share of its main beam's light a light of the row sends along `w` (from the light) over its all-round light:
    /// 1 without a main beam; else 1 and the main beam's Gaussian round its axis, toed in and raised (`Aim`): along the
    /// row both ways, or one way against it (out along the approach).
    fn aimed(&self, w: Vec3f) -> f32 {
        if self.main == 0.0 {
            return 1.0;
        }
        let along = w.x * self.a.x + w.z * self.a.z;
        let along = if self.beam.one_way { -along } else { along };
        1.0 + self.main * main_beam(along, w.x * self.inward.x + w.z * self.inward.z, w.y, &self.beam)
    }
}

/// What an upright panel's face shows (`Panel`): a lit sign, its ground's and its legend's radiance and the legend's
/// glyphs on its front and on its back (`MASKS`' index, NO_GLYPH for none: a sign of no glyphs is a lit opening, a
/// hangar's door or the tower's cab); or a wall at night, its albedo and its windows (their radiance where lit, the
/// storeys' height and the bays' width they stand in, the share of them lit and the seed that picks which).
#[derive(Clone, Copy, Debug)]
enum Face {
    Sign { ground: Vec3f, ink: Vec3f, front: [u8; 5], back: [u8; 5] },
    Wall { albedo: f32, window: Vec3f, storey: f32, bay: f32, lit: f32, seed: u32 },
    /// The terminal's airside front (`terminal_light`): its cladding's albedo, its lit glass's radiance and the
    /// apron's floodlights' pool intensity (their colour, the runway's gain in), which light the cladding.
    Terminal { albedo: f32, glass: Vec3f, floods: Vec3f },
}
const NO_GLYPH: u8 = 255;
/// A sign's legend stands this share of its face's height; its glyphs (60 by 100 units) 20 units apart.
const LEGEND_H: f32 = 0.6;
const GLYPH_ADVANCE: f32 = 80.0;
/// A window fills this share of its bay across (from 0.2) and of its storey up (from 0.35).
const WINDOW_W: f32 = 0.6;
const WINDOW_H: f32 = 0.5;

/// An upright rectangle standing round the runway at night: a lit sign on its legs, the terminal's front, a hangar's
/// wall and its open lit door, the tower's shaft and its cab, a town's building. Its face's middle `c` (metres from
/// the eye), the level unit `x` along it (to the right seen from its front), its front's level normal `n`, its half
/// width and half height; from behind it shows its back (a sign's own legend, a wall the same). A `far` one is hidden
/// where the skyline's strip stands nearer (`behind`). Its bearings and its band of elevation as a row's.
#[derive(Clone, Copy, Debug)]
struct Panel {
    c: Vec3f,
    x: Vec3f,
    n: Vec3f,
    half_w: f32,
    half_h: f32,
    face: Face,
    far: bool,
    top: f32,
    low: f32,
    /// One over its nearest level distance from the eye's foot.
    inv_level: f32,
    az: [f32; 2],
    az_half: f32,
    az_cs: [f32; 2],
}

impl Panel {
    /// A panel `w` wide and `h` high whose foot's middle stands at `foot` (from the eye, on the ground), its bottom
    /// `base` over the ground, its front looking along the level `facing`.
    fn new(foot: Vec3f, facing: Vec3f, w: f32, h: f32, base: f32, face: Face, far: bool) -> Panel {
        let n = vec3f(facing.x, 0.0, facing.z).normalize();
        let x = vec3f(n.z, 0.0, -n.x);
        let c = foot + vec3f(0.0, base + 0.5 * h, 0.0);
        // its bearings: its two ends' and the shorter arc between, widened by its height over its nearest end
        let (e0, e1) = (foot - x * (0.5 * w), foot + x * (0.5 * w));
        let (l0, l1) = ((e0.x * e0.x + e0.z * e0.z).sqrt().max(1.0e-3), (e1.x * e1.x + e1.z * e1.z).sqrt().max(1.0e-3));
        let level = l0.min(l1).min((foot.x * foot.x + foot.z * foot.z).sqrt()).max(1.0e-3);
        let (u0, u1) = ([e0.x / l0, e0.z / l0], [e1.x / l1, e1.z / l1]);
        let mid = [u0[0] + u1[0], u0[1] + u1[1]];
        let m = (mid[0] * mid[0] + mid[1] * mid[1]).sqrt();
        let (az, az_half) = if m > 1.0e-4 && level > 1.0 {
            ([mid[0] / m, mid[1] / m], 0.5 * (u0[0] * u1[0] + u0[1] * u1[1]).clamp(-1.0, 1.0).acos() + ((base + h - foot.y.min(0.0)) / level).atan())
        } else {
            ([1.0, 0.0], f32::INFINITY)
        };
        Panel {
            c,
            x,
            n,
            half_w: 0.5 * w,
            half_h: 0.5 * h,
            face,
            far,
            top: (foot.y + base + h).max(0.0) / level,
            low: (foot.y + base).min(0.0) / level,
            inv_level: 1.0 / level,
            az,
            az_half,
            az_cs: [az_half.cos(), az_half.sin()],
        }
    }

    /// What the look `d` from `o` (metres from the eye) meets of the panel for a lookup `tau` radians wide: its
    /// distance along the look, its share of the texel (a box over the texel's footprint on the face), the light its
    /// face sends there, its face's albedo for the night's light on it and the normal of the side seen. None if it
    /// misses.
    fn meet(&self, o: Vec3f, d: Vec3f, tau: f32) -> Option<(f32, f32, Vec3f, f32, Vec3f)> {
        let dn = d.dot(self.n);
        if dn.abs() < 1.0e-5 {
            return None;
        }
        let c = self.c - o;
        let t = c.dot(self.n) / dn;
        if !(t > 0.0) {
            return None;
        }
        let rel = d * t - c;
        let front = dn < 0.0;
        // (seen from behind, its back's legend reads from the back)
        let lx = if front { rel.dot(self.x) } else { -rel.dot(self.x) };
        let ly = rel.y;
        let (fx, fy) = (t * tau / dn.abs().max(0.05), t * tau);
        let cover = boxc(lx, -self.half_w, self.half_w, fx) * boxc(ly, -self.half_h, self.half_h, fy);
        if !(cover > 0.0) {
            return None;
        }
        let side = if front { self.n } else { -self.n };
        match self.face {
            Face::Sign { ground, ink, front: f, back: b } => {
                let glyphs = if front { f } else { b };
                let count = glyphs.iter().filter(|&&g| g != NO_GLYPH).count();
                let mut share = 0.0;
                if count > 0 {
                    // the legend centred on the face, LEGEND_H of its height, in glyph units
                    let unit = LEGEND_H * 2.0 * self.half_h / 100.0;
                    let x0 = -0.5 * (count as f32 * GLYPH_ADVANCE - 20.0) * unit;
                    let (gy, ux, uy) = ((LEGEND_H * self.half_h - ly) / unit, fx / unit, fy / unit);
                    for (i, &g) in glyphs.iter().filter(|&&g| g != NO_GLYPH).enumerate() {
                        let gx = (lx - x0) / unit - GLYPH_ADVANCE * i as f32;
                        if gx > -ux && gx < 60.0 + ux {
                            share += legend(g as usize, gx, gy, ux, uy);
                        }
                    }
                }
                let share = share.min(1.0);
                Some((t, cover, ground * (1.0 - share) + ink * share, 0.0, side))
            }
            Face::Wall { albedo, window, storey, bay, lit, seed } => {
                // the windows in their bays and storeys (counted from the face's left and its bottom): where the
                // footprint is finer than a bay, the window under the look lit or dark by its hash; where coarser, their
                // mean, with a blend between
                let (u, v) = ((lx + self.half_w) / bay, (ly + self.half_h) / storey);
                let (wu, wv) = (fx / bay, fy / storey);
                let share = pulsec(u - 0.2, WINDOW_W, wu) * pulsec(v - 0.35, WINDOW_H, wv);
                let own = if hash(u.floor() as i32 as u32 ^ seed, v.floor() as i32 as u32 ^ seed.rotate_left(13)) < lit { 1.0 } else { 0.0 };
                let on = own + (lit - own) * smoothstep(0.5, 1.5, wu.max(wv));
                Some((t, cover, window * (share * on), albedo * (1.0 - share), side))
            }
            Face::Terminal { albedo, glass, floods } => {
                if !front {
                    return Some((t, cover, Vec3f::default(), albedo, side));
                }
                let (share, light, lit) = terminal_light(lx + self.half_w, ly + self.half_h, fx, fy);
                Some((t, cover, glass * light + floods * (albedo * (1.0 - share) * lit), albedo * (1.0 - share), side))
            }
        }
    }
}

/// The terminal's airside front (TERMINAL_M long, TERMINAL_H_M high) at `x` metres from its left end and `y` over its
/// foot, for a footprint `fx` along it and `fy` up: its glass's share there, the glass's light (in units of its lit
/// glazing's radiance) and the floodlights' light on its cladding (per unit of their pool intensity and of the
/// cladding's albedo: the irradiance over pi).
///
/// A window model filtered by the footprint, as a working terminal shows its apron at night: the departures concourse
/// a curtain wall of glass over its lit halls from TERMINAL_GLAZING_M[0] to [1] m (mullions every 1.5 m, 0.88 of it
/// glass across; transoms every 2.5 m, 0.94 up), each 9 m bay of it a little brighter or dimmer than the next (its
/// halls' lighting and what stands inside) and about one in eight dim (a closed gate); under it the apron level's
/// cladding with a lit service door or window in about a third of its 6 m bays, at 0.6 of the hall's light; over it
/// the roof's dark fascia. Each mullion, transom, door and bay is box-filtered over the footprint (a bay's own
/// brightness gives way to the mean of all bays as the footprint reaches across it), so from a kilometre the front is
/// a smooth lit band with its edges where they fall in the texel, never rows of points or a stepped band.
/// The floodlights (five masts TERMINAL_FLOODS_FRONT_M in front of it, `flood`'s height, each a lamp's pool of
/// `pool` intensity over the ground's half space, as they light the apron) light the front's cladding by the cosine
/// of their light on it: about 10 to 25 lx, its cladding 1 to 3 cd/m2, so its front reads as a lit face.
fn terminal_light(x: f32, y: f32, fx: f32, fy: f32) -> (f32, f32, f32) {
    let [g0, g1] = TERMINAL_GLAZING_M;
    let band = boxc(y, g0, g1, fy);
    let mut share = 0.0;
    let mut light = 0.0;
    if band > 0.0 {
        let glass = pulsec(x / 1.5 - 0.06, 0.88, fx / 1.5) * pulsec((y - g0) / 2.5 - 0.03, 0.94, fy / 2.5) * band;
        let k = (x / 9.0).floor().max(0.0) as u32;
        let own = if hash(k, 41) < 0.12 { 0.12 } else { 0.55 + 0.75 * hash(k, 42) };
        let bright = own + (TERMINAL_BAY_MEAN - own) * smoothstep(0.5, 1.5, fx / 9.0);
        share += glass;
        light += glass * bright;
    }
    let low = boxc(y, 0.3, 3.8, fy);
    if low > 0.0 {
        let k = (x / 6.0).floor().max(0.0) as u32;
        let own = if hash(k, 43) < 0.35 { 1.0 } else { 0.0 };
        let on = own + (0.35 - own) * smoothstep(0.5, 1.5, fx / 6.0);
        let door = pulsec(x / 6.0 - 0.25, 0.5, fx / 6.0) * low;
        share += door * on;
        light += door * on * 0.6;
    }
    // the floodlights' irradiance on the front (its normal toward them) over pi
    let mut lit = 0.0;
    let (d, h) = (TERMINAL_FLOODS_FRONT_M, FLOOD_H_M - y);
    for j in 0..TERMINAL_FLOODS {
        let along = x - TERMINAL_M * (j as f32 + 0.5) / TERMINAL_FLOODS as f32;
        let r2 = along * along + d * d + h * h;
        lit += d / (r2 * r2.sqrt());
    }
    (share.min(1.0), light, lit * (1.0 / std::f32::consts::PI))
}

/// The share of a footprint (`ux` by `uy` glyph units) at (x, y) units in a 60 by 100 glyph (x from its left, y from
/// its top) that glyph `g`'s bars paint.
fn legend(g: usize, x: f32, y: f32, ux: f32, uy: f32) -> f32 {
    let mut p = 0.0;
    for (i, b) in BARS.iter().enumerate() {
        if MASKS[g] >> i & 1 == 1 {
            p += boxc(x, b[0], b[2], ux) * boxc(y, b[1], b[3], uy);
        }
    }
    p.min(1.0)
}

/// The rising ground the town climbs beyond the runway's far end: a sector of bearings `half` radians either side
/// of the level unit `dir` (its edges rolling down over HILL_EDGE), rising from `r0` to `r1` metres out to `height`
/// (a smoothstep) and level beyond to `far`; dark ground under the night's light. The town's streets and buildings
/// in it stand on it, and it hides what lies behind its crest.
#[derive(Clone, Copy, Debug)]
struct Hill {
    dir: [f32; 2],
    half: f32,
    r0: f32,
    r1: f32,
    far: f32,
    height: f32,
}
const HILL_EDGE: f32 = 0.25;
const HILL_ALBEDO: f32 = 0.1;

impl Hill {
    /// Its share at the level point (x, z) from the eye's foot by bearing (1 inside the sector, 0 outside it).
    fn sector(&self, x: f32, z: f32) -> f32 {
        let l = (x * x + z * z).sqrt().max(1.0e-6);
        let off = ((x * self.dir[0] + z * self.dir[1]) / l).clamp(-1.0, 1.0).acos();
        1.0 - smoothstep(self.half, self.half + HILL_EDGE, off)
    }

    /// The ground's height over the level at `r` metres out on a bearing of share `k`, and its rise per metre.
    fn rise(&self, r: f32, k: f32) -> (f32, f32) {
        let t = ((r - self.r0) / (self.r1 - self.r0)).clamp(0.0, 1.0);
        let slope = if t > 0.0 && t < 1.0 { 6.0 * t * (1.0 - t) / (self.r1 - self.r0) } else { 0.0 };
        (self.height * k * t * t * (3.0 - 2.0 * t), self.height * k * slope)
    }

    /// The ground's height at the level point (x, z).
    fn at(&self, x: f32, z: f32) -> f32 {
        self.rise((x * x + z * z).sqrt(), self.sector(x, z)).0
    }

    /// What the look `d` from an eye `eye` metres over the level ground (under it for a mirror's image of the eye)
    /// meets of it for a lookup `tau` radians wide: its distance along the look, its share of the texel (its crest's
    /// edge soft over the texel) and its normal there. None if it misses.
    fn meet(&self, d: Vec3f, tau: f32, eye: f32) -> Option<(f32, f32, Vec3f)> {
        let lev = (d.x * d.x + d.z * d.z).sqrt();
        // (on level land there is none: the ground out there is the floor's)
        if !(lev > 1.0e-6) || !(self.height > 0.0) {
            return None;
        }
        let k = self.sector(d.x, d.z);
        if !(k > 0.0) {
            return None;
        }
        let tan_e = d.y / lev;
        // (a look meeting the level ground short of its foot meets the floor, not it)
        if tan_e < -eye / self.r0 - tau {
            return None;
        }
        // out along the bearing in even steps of the logarithm of the distance: the first place the look passes under
        // the ground (refined between the two steps), and the crest (the highest the ground stands seen from the eye)
        const STEPS: usize = 40;
        let ratio = (self.far / self.r0).ln() / STEPS as f32;
        let above = |r: f32| r * tan_e - (self.rise(r, k).0 - eye);
        let (mut crest, mut crest_r, mut hit) = (f32::NEG_INFINITY, self.r0, None);
        let mut prev = self.r0;
        for i in 0..=STEPS {
            let r = self.r0 * (ratio * i as f32).exp();
            let g = (self.rise(r, k).0 - eye) / r;
            if g > crest {
                (crest, crest_r) = (g, r);
            }
            if hit.is_none() && above(r) <= 0.0 {
                let (mut lo, mut hi) = (prev, r);
                for _ in 0..8 {
                    let mid = 0.5 * (lo + hi);
                    if above(mid) <= 0.0 { hi = mid } else { lo = mid }
                }
                hit = Some(hi);
            }
            prev = r;
        }
        let cover = smoothstep(-tau, tau, crest - tan_e);
        if !(cover > 0.0) {
            return None;
        }
        let r = hit.unwrap_or(crest_r);
        let slope = self.rise(r, k).1;
        let n = vec3f(-slope * d.x / lev, 1.0, -slope * d.z / lev).normalize();
        Some((r / lev, cover, n))
    }
}

/// The rows or panels a look can meet, by its bearing: a table built once of BEARING_BINS bins round the horizon, each
/// listing those whose bearings (their span widened by BEARING_MARGIN) overlap it, and those that span every bearing
/// (the runway's own rows, which pass the eye's foot). A look whose own reach (its glow and texel) is within the margin
/// tests only its bin's and the everywhere ones; a wider one (a small map) tests them all.
#[derive(Clone, Debug, Default)]
struct Bearings {
    bins: Vec<Vec<u32>>,
    everywhere: Vec<u32>,
    all: Vec<u32>,
}
const BEARING_BINS: usize = 360;
const BEARING_MARGIN: f32 = 0.12;

impl Bearings {
    /// The table for items of bearing unit `az` (x, z) and half span `half` (radians, infinite: every bearing).
    fn new(items: impl Iterator<Item = ([f32; 2], f32)>) -> Bearings {
        let mut table = Bearings { bins: vec![Vec::new(); BEARING_BINS], everywhere: Vec::new(), all: Vec::new() };
        let width = std::f32::consts::TAU / BEARING_BINS as f32;
        for (i, (az, half)) in items.enumerate() {
            table.all.push(i as u32);
            let reach = half + BEARING_MARGIN;
            if !(reach < 1.0) {
                table.everywhere.push(i as u32);
                continue;
            }
            let centre = az[1].atan2(az[0]);
            let (b0, b1) = (((centre - reach) / width).floor() as i32, ((centre + reach) / width).floor() as i32);
            for b in b0..=b1 {
                table.bins[b.rem_euclid(BEARING_BINS as i32) as usize].push(i as u32);
            }
        }
        table
    }

    /// The items to test for a level look (x, z) whose reach is `margin` radians, in two lists (all of them where
    /// the reach is wider than the margin or the look is straight up or down).
    fn near(&self, x: f32, z: f32, margin: f32) -> (&[u32], &[u32]) {
        if margin > BEARING_MARGIN || !(x * x + z * z > 1.0e-12) {
            return (&self.all, &[]);
        }
        let b = (z.atan2(x) / (std::f32::consts::TAU / BEARING_BINS as f32)).floor() as i32;
        (&self.bins[b.rem_euclid(BEARING_BINS as i32) as usize], &self.everywhere)
    }
}

/// The panels a look meets, nearest first (`RunwayLights::panels_seen`): each one's distance, its share of the texel,
/// its face's shaded colour and its own light over that share. The HITS nearest are kept in order; any further one
/// (a crowd of far buildings in one texel of a small map) is laid behind them all.
#[derive(Clone, Copy, Debug)]
struct Hits {
    t: [f32; HITS],
    cover: [f32; HITS],
    colour: [Vec3f; HITS],
    light: [Vec3f; HITS],
    n: usize,
    rest: LightsSeen,
    /// What the ones laid behind them all leave, once laid (`lay`).
    rest_kept: f32,
}
const HITS: usize = 8;

impl Default for Hits {
    fn default() -> Hits {
        Hits { t: [f32::INFINITY; HITS], cover: [0.0; HITS], colour: [Vec3f::default(); HITS], light: [Vec3f::default(); HITS], n: 0, rest: LightsSeen::default(), rest_kept: 1.0 }
    }
}

impl Hits {
    fn add(&mut self, t: f32, cover: f32, colour: Vec3f, light: Vec3f) {
        let mut i = self.n;
        if i == HITS {
            // (full: the farthest of the list or this one goes behind them all)
            if t >= self.t[HITS - 1] {
                self.rest_add(cover, colour, light);
                return;
            }
            self.rest_add(self.cover[HITS - 1], self.colour[HITS - 1], self.light[HITS - 1]);
            i = HITS - 1;
        } else {
            self.n += 1;
        }
        while i > 0 && self.t[i - 1] > t {
            (self.t[i], self.cover[i], self.colour[i], self.light[i]) = (self.t[i - 1], self.cover[i - 1], self.colour[i - 1], self.light[i - 1]);
            i -= 1;
        }
        (self.t[i], self.cover[i], self.colour[i], self.light[i]) = (t, cover, colour, light);
    }

    fn rest_add(&mut self, cover: f32, colour: Vec3f, light: Vec3f) {
        self.rest.cover += cover;
        self.rest.colour += colour;
        self.rest.light += light;
    }

    /// Lays them over `seen` nearest first, each scaled by what the nearer ones leave; gives the distance past which
    /// the ones beyond the list stand (infinite: none).
    fn lay(&mut self, seen: &mut LightsSeen) -> f32 {
        let mut keep = 1.0;
        for i in 0..self.n {
            seen.cover += self.cover[i] * keep;
            seen.colour += self.colour[i] * keep;
            seen.light += self.light[i] * keep;
            keep *= 1.0 - self.cover[i];
        }
        if self.rest.cover > 0.0 {
            // (their own covers summed, held to the texel: they hide one another only on the whole)
            let k = keep / self.rest.cover.max(1.0);
            seen.cover += self.rest.cover * k;
            seen.colour += self.rest.colour * k;
            seen.light += self.rest.light * k;
            self.rest_kept = 1.0 - self.rest.cover.min(1.0);
            return self.t[HITS - 1];
        }
        f32::INFINITY
    }

    /// What the panels nearer than `dist` leave of the texel.
    fn kept(&self, dist: f32) -> f32 {
        let mut keep = 1.0;
        for i in 0..self.n {
            if self.t[i] < dist {
                keep *= 1.0 - self.cover[i];
            }
        }
        keep
    }
}

/// What the runway's lights cover of a lookup (`RunwayLights::seen`): the light the lenses and their glow send along
/// it, the share of the texel the fittings hide (stalks and lenses) and the fittings' own shaded colour over that share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightsSeen {
    pub light: Vec3f,
    pub cover: f32,
    pub colour: Vec3f,
}

/// A runway's lights (`FloorParams::runway_lights`) as rows (`LightRow`), laid once for the viewer: the colour each
/// light shows is the one it shows toward the viewer's side (an edge light yellow over the last 600 m before the end
/// the viewer looks toward, a bar across an end green seen from outside the runway and red from on it, an approach
/// light bright from the approach and faint from behind).
#[derive(Clone, Debug)]
pub struct RunwayLights {
    rows: Vec<LightRow>,
    /// The rows that throw a pool on the ground (the edge rows, the lights set into the pavement, the apron's
    /// floodlights and the lit signs), and the sums of the pavement lights' wedges, one for each height of prism.
    pooling: Vec<usize>,
    wedges: Vec<WedgeSums>,
    /// The sums of the main beam's light on the ground, one for each height and peak of the rows with a main beam.
    aims: Vec<AimSums>,
    /// The rows bright enough at the eye for the damp film to streak (`mirrored`, FILM_LEAST), and the highest of
    /// their lenses over the ground (m).
    film: Vec<u32>,
    film_h: f32,
    /// What stands round the runway at night as upright panels (the signs, the terminal, the hangars, the tower and
    /// the town's buildings).
    panels: Vec<Panel>,
    /// The hill the town climbs.
    hill: Hill,
    /// Which rows and panels a look can meet by its bearing (`Bearings`).
    row_bins: Bearings,
    panel_bins: Bearings,
    eye: f32,
    /// The highest elevation (sine) anything of the lights reaches, over the texel's own reach.
    top: f32,
    /// The share of the night's full adaptation the sky is lifted by (`set_frame`): 1 at night; at dusk, when the sky
    /// and what it lights are lifted less, the lights stand that much dimmer against them (their light, its pools and
    /// its mirror; CANDELA is laid in the night's frame).
    frame: f32,
}

impl RunwayLights {
    /// The lights of the runway `runway` laid along the level unit `along` (x, z) through the viewer's foot, its
    /// pavement `half` wide each way, the eye `eye` over the ground; `floor` gives the brightness. None when the
    /// floor's runway lights are off.
    pub fn new(runway: &Runway, floor: &FloorParams, along: [f32; 2], half: f32, eye: f32) -> Option<RunwayLights> {
        if !floor.runway_lights() {
            return None;
        }
        let gain = 2.0f32.powf(floor.runway_lights_ev());
        let a = vec3f(along[0], 0.0, along[1]);
        // (the left of the heading, as `RoadPath::left_of` turns it)
        let left = vec3f(along[1], 0.0, -along[0]);
        let at = |u: f32, v: f32, f: &Fitting| a * u + left * v + vec3f(0.0, f.height - eye, 0.0);
        let (u0, u1) = (-runway.threshold, -runway.threshold + RUNWAY_LENGTH_M);
        let mut rows = Vec::new();
        // lights at u0 + step k for k in ks, each its kind by its place: runs of one kind in a row
        let mut along_rows = |v: f32, step: f32, ks: std::ops::RangeInclusive<i32>, kind: &dyn Fn(i32, f32) -> (u32, Fitting)| {
            let mut kinds: Vec<(u32, Vec<i32>, Fitting)> = Vec::new();
            for k in ks {
                let (id, f) = kind(k, u0 + step * k as f32);
                match kinds.iter_mut().find(|(i, _, _)| *i == id) {
                    Some((_, list, _)) => list.push(k),
                    None => kinds.push((id, vec![k], f)),
                }
            }
            // each kind's lights in runs of one spacing (every other one red is a run two steps apart)
            for (_, list, f) in kinds {
                let mut i = 0;
                while i < list.len() {
                    let gap = if i + 1 < list.len() { list[i + 1] - list[i] } else { 1 };
                    let mut j = i + 1;
                    while j < list.len() && list[j] - list[j - 1] == gap {
                        j += 1;
                    }
                    // (a light turned away whose fitting shows nothing is no row)
                    if f.intensity > 0.0 || f.shown {
                        rows.push(LightRow::new(at(u0 + step * list[i] as f32, v, &f), a, step * gap as f32, (j - i) as u32, f, gain));
                    }
                    i = j;
                }
            }
        };
        // the edge rows: yellow over the last 600 m before the end the viewer looks toward
        let edges = (RUNWAY_LENGTH_M / EDGE_STEP_M).round() as i32;
        for side in [1.0, -1.0] {
            along_rows(side * (half + EDGE_OFF_M), EDGE_STEP_M, 0..=edges, &|_, u| {
                let to_end = if u > 0.0 { u1 - u } else { u - u0 };
                if to_end < CAUTION_M { (1, edge_caution()) } else { (0, edge()) }
            });
        }
        // the centre row: white, every other one red from 900 m before the end, all red the last 300 m
        let centres = (RUNWAY_LENGTH_M / CENTRE_STEP_M).round() as i32;
        along_rows(0.0, CENTRE_STEP_M, 1..=centres - 1, &|k, u| {
            let to_end = if u > 0.0 { u1 - u } else { u - u0 };
            if to_end < CENTRE_RED_M || (to_end < CENTRE_ALTERNATE_M && k % 2 == 0) { (1, centre_red()) } else { (0, centre_white()) }
        });
        // the approach: barrettes of five every 30 m out to 900 m before the threshold, bright toward the viewer
        // standing on the approach side of them (their beams raised by their band, APPROACH_RISE: a row each); set into
        // the pavement over its paved area
        let out = (APPROACH_M / APPROACH_STEP_M).round() as i32;
        for j in -2..=2 {
            along_rows(BARRETTE_M * j as f32, APPROACH_STEP_M, -out..=-1, &|k, u| {
                let out_m = -(k as f32) * APPROACH_STEP_M;
                let inset = out_m <= RUNWAY_PAD_M;
                let band = APPROACH_RISE.iter().position(|(to, _)| out_m <= *to).unwrap_or(APPROACH_RISE.len() - 1) as u32;
                match (inset, u > 0.0) {
                    (false, true) => (10 + band, approach(true, out_m)),
                    (false, false) => (1, approach(false, out_m)),
                    (true, front) => (if front { 2 } else { 3 }, approach_inset(front)),
                }
            });
        }
        // the touchdown zone: barrettes of three a light 1.5 m apart either side of the centre line, the innermost 9 m
        // off it, every 30 m from 60 to 900 m past the threshold, bright toward the viewer standing nearer the threshold
        for side in [1.0, -1.0] {
            for j in 0..3 {
                along_rows(side * (TOUCHDOWN_IN_M + 1.5 * j as f32), TOUCHDOWN_STEP_M, 2..=(TOUCHDOWN_M / TOUCHDOWN_STEP_M) as i32, &|_, u| {
                    if u > 0.0 { (0, touchdown(true)) } else { (1, touchdown(false)) }
                });
            }
        }
        // the bars across the ends (green seen from outside the runway, red from on it) and the approach's crossbar
        let lights = (2.0 * half / BAR_STEP_M).ceil().max(1.0) as u32 + 1;
        let across = (2.0 * half) / (lights - 1) as f32;
        // (each end with the way out of the runway there along it: its green shines that way, its red back along it)
        for (u, inside, out) in [(u0, u0 < 0.0, -1.0), (u1, u1 > 0.0, 1.0)] {
            let f = bar(!inside);
            rows.push(LightRow::new(at(u, -half, &f), left, across, lights, f, gain));
            // its light on the ground: each of its lights, set into the pavement, shines out across the bar toward the
            // side whose colour it shows (the viewer's: the threshold's green out along the approach, the end's red
            // back along the runway) and lights the pavement and the grass there as a light set into the pavement
            // does, in a wedge along its beam from its fitting's rim on (`wedge`; it is the bar's axis that lies across
            // the beams): a row of its own along the runway, seen only as that light (`bar_pool`)
            // (toward the side whose colour it shows, as `bar(!inside)` picks the colour: a viewer standing on the
            // threshold itself sees its green, and its green's light falls out along the approach, not on the runway)
            let pool = bar_pool(&f, if inside { -out } else { out });
            for k in 0..lights {
                rows.push(LightRow::new(at(u, -half + across * k as f32, &pool), a, 1.0, 1, pool, gain));
            }
        }
        {
            let u = u0 - CROSSBAR_AT_M;
            let f = approach(u > 0.0, CROSSBAR_AT_M);
            for side in [1.0, -1.0] {
                if f.aim.is_some() {
                    // (toward the aircraft coming in each light is its own row along the approach: a row's main beam
                    // shines along its own axis, and a crossbar's lights shine out along the approach, across the bar)
                    for k in 0..CROSSBAR_LIGHTS {
                        rows.push(LightRow::new(at(u, side * (CROSSBAR_IN_M + CROSSBAR_STEP_M * k as f32), &f), a, CROSSBAR_STEP_M, 1, f, gain));
                    }
                } else {
                    rows.push(LightRow::new(at(u, side * CROSSBAR_IN_M, &f), left * side, CROSSBAR_STEP_M, CROSSBAR_LIGHTS, f, gain));
                }
            }
        }
        // the threshold's wing bars: five green lights 2.5 m apart out from 3 m past either edge, toward the approach;
        // toward it each is its own row along the approach's axis, as a crossbar's light is (its main beam shines along
        // its row's axis): seen, mirrored and lighting the grass in front of it through that one beam (`wing`); from
        // behind, a row across
        for side in [1.0, -1.0] {
            let f = wing(u0 > 0.0);
            if f.aim.is_some() {
                for k in 0..5 {
                    rows.push(LightRow::new(at(u0, side * (half + 3.0 + 2.5 * k as f32), &f), a, 1.0, 1, f, gain));
                }
            } else {
                rows.push(LightRow::new(at(u0, side * (half + 3.0), &f), left * side, 2.5, 5, f, gain));
            }
        }
        // PAPI: four units 9 m apart on the left from 15 m off the edge, beside the aiming point; the unit nearest the
        // runway set at 3.5 degrees, each further one a third of a degree lower: white seen from above its setting,
        // red from below (from an eye on the runway all four are red)
        for j in 0..4 {
            let v = half + PAPI_OFF_M + PAPI_STEP_M * j as f32;
            let p = at(u0 + PAPI_AT_M, v, &papi(false, true));
            let rise = (-p.y).atan2((p.x * p.x + p.z * p.z).sqrt()).to_degrees();
            let f = papi(rise > 3.5 - j as f32 / 3.0, u0 + PAPI_AT_M > 0.0);
            if f.intensity > 0.0 || f.shown {
                rows.push(LightRow::new(p, a, 1.0, 1, f, gain));
            }
        }
        // the parallel taxiway's edges and its links' sides, blue
        let f = taxiway();
        let taxi = (RUNWAY_LENGTH_M / TAXIWAY_STEP_M).round() as u32 + 1;
        for v in [TAXIWAY_OFF_M - TAXIWAY_HALF_M, TAXIWAY_OFF_M + TAXIWAY_HALF_M] {
            rows.push(LightRow::new(at(u0, v, &f), a, TAXIWAY_STEP_M, taxi, f, gain));
        }
        let (v0, v1) = (half + 15.0, TAXIWAY_OFF_M - TAXIWAY_HALF_M);
        let link = ((v1 - v0) / TAXIWAY_LINK_STEP_M).floor() as u32 + 1;
        for d in TAXIWAY_LINKS_M {
            for side in [-TAXIWAY_HALF_M, TAXIWAY_HALF_M] {
                rows.push(LightRow::new(at(u0 + d + side, v0, &f), left, TAXIWAY_LINK_STEP_M, link, f, gain));
            }
        }
        // and their centre lines, green: every 30 m down the taxiway, every 15 m along each link from the runway's edge
        let f = taxiway_centre();
        rows.push(LightRow::new(at(u0, TAXIWAY_OFF_M, &f), a, 30.0, (RUNWAY_LENGTH_M / 30.0).round() as u32 + 1, f, gain));
        let (c0, c1) = (half + 3.0, TAXIWAY_OFF_M - 15.0);
        for d in TAXIWAY_LINKS_M {
            rows.push(LightRow::new(at(u0 + d, c0, &f), left, 15.0, ((c1 - c0) / 15.0).floor() as u32 + 1, f, gain));
        }
        // the signs beside the runway and its links, the terminal, its apron's floodlights, the hangars, the tower and
        // the town's streets and buildings, at their own heights
        let level = |u: f32, v: f32, h: f32| a * u + left * v + vec3f(0.0, h - eye, 0.0);
        let ground = |u: f32, v: f32| level(u, v, 0.0);
        let mut panels = Vec::new();
        let white = |r: f32| Vec3f::all(1.0) * r;
        // a lit sign's light on the ground round it: a light at its middle as bright as its face's mean over its area,
        // pooling as a lens on a stalk does (`pools`); a sign further off than SIGN_NEAR_M is hidden where the skyline's
        // strip stands nearer, as the town is
        let mut sign = |rows: &mut Vec<LightRow>, foot: Vec3f, facing: Vec3f, w: f32, h: f32, face: Face| {
            panels.push(Panel::new(foot, facing, w, h, SIGN_BASE_M, face, foot.x.hypot(foot.z) > SIGN_NEAR_M));
            if let Face::Sign { ground, ink, .. } = face {
                let mean = ground * 0.8 + ink * 0.2;
                let f = Fitting { colour: Vec3f::all(1.0), intensity: 0.0, lens: 0.1, height: SIGN_BASE_M + 0.5 * h, stalk: true, pool: 0.0, shown: false, facing: 0.0, aim: None, window: SIGN_BASE_M + 0.5 * h, under: 1.0 };
                let mut row = LightRow::new(foot + vec3f(0.0, f.height, 0.0), a, 1.0, 1, f, gain);
                row.pool = mean * (gain * w * h);
                rows.push(row);
            }
        };
        // the distance remaining markers: every 1000 feet down both sides, 15 m off the edges, white numerals on black
        // (the thousands of feet left toward the end each side faces)
        let feet = 304.8;
        for k in 1..=(RUNWAY_LENGTH_M / feet) as i32 {
            let u = u1 - feet * k as f32;
            let back = ((u - u0) / feet).floor().clamp(0.0, 9.0) as u8;
            let face = Face::Sign {
                ground: white(SIGN_BLACK),
                ink: white(SIGN_WHITE),
                front: [k.min(9) as u8, NO_GLYPH, NO_GLYPH, NO_GLYPH, NO_GLYPH],
                back: [if back > 0 { back } else { NO_GLYPH }, NO_GLYPH, NO_GLYPH, NO_GLYPH, NO_GLYPH],
            };
            for side in [1.0, -1.0] {
                sign(&mut rows, ground(u, side * (half + 15.0)), -a, 1.4, 1.2, face);
            }
        }
        // at each link to the taxiway: its location sign beside the runway (a yellow A and its number on black) and the
        // runway's holding sign where the link meets the taxiway (both ends' numbers, white on red)
        let near = runway.number.round().clamp(1.0, 36.0) as u32;
        let far_end = (near + 18 - 1) % 36 + 1;
        let digits = |n: u32| [(n / 10) as u8, (n % 10) as u8];
        for (i, d) in TAXIWAY_LINKS_M.iter().enumerate() {
            let face = Face::Sign {
                ground: white(SIGN_BLACK),
                ink: lum1(AVIATION_YELLOW) * SIGN_YELLOW,
                front: [LETTER_A, (i as u8 + 1).min(9), NO_GLYPH, NO_GLYPH, NO_GLYPH],
                back: [NO_GLYPH; 5],
            };
            sign(&mut rows, ground(u0 + d - 25.0, half + 12.0), -a, 1.6, 0.9, face);
            let (n0, n1) = (digits(near), digits(far_end));
            let face = Face::Sign {
                ground: lum1(AVIATION_RED) * SIGN_RED,
                ink: white(SIGN_WHITE),
                front: [n1[0], n1[1], DASH, n0[0], n0[1]],
                back: [n0[0], n0[1], DASH, n1[0], n1[1]],
            };
            sign(&mut rows, ground(u0 + d - TAXIWAY_HALF_M - 6.0, TAXIWAY_OFF_M - TAXIWAY_HALF_M - 35.0), left, 2.4, 1.0, face);
        }
        // the terminal: a long low front facing the runway across its apron, its concourse's glazing and its cladding
        // as one lit face (`terminal_light`: a window model filtered by the footprint, its glass TERMINAL_CD_M2 and its
        // cladding lit by the apron's floodlights), seen from its back as its dark mass; hidden, as the town is, where
        // the skyline's strip stands nearer (its front treeline 500 m out, makepad_skyline's NEAR_RISE_M)
        let warm = super::studio::kelvin_to_rgb(3500.0);
        let front = ground(u0 + TERMINAL_AT_M + 0.5 * TERMINAL_M, TERMINAL_OFF_M);
        let f = flood();
        let face = Face::Terminal { albedo: 0.35, glass: warm * (gain * TERMINAL_CD_M2 * CANDELA), floods: f.colour * (gain * f.pool) };
        panels.push(Panel::new(front, -left, TERMINAL_M, TERMINAL_H_M, 0.0, face, true));
        for j in 0..TERMINAL_FLOODS {
            let u = u0 + TERMINAL_AT_M + TERMINAL_M * (j as f32 + 0.5) / TERMINAL_FLOODS as f32;
            rows.push(LightRow::new(level(u, TERMINAL_OFF_M - TERMINAL_FLOODS_FRONT_M, f.height), a, 1.0, 1, f, gain));
            let f = obstruction(f.height + 1.5);
            rows.push(LightRow::new(level(u, TERMINAL_OFF_M - TERMINAL_FLOODS_FRONT_M, f.height), a, 1.0, 1, f, gain));
        }
        // two hangars, their great doors open on their lit insides, and the tower: its shaft, its lit cab and the red
        // light on its roof
        for (u, v, w, h, door, lightness) in [(1700.0, 650.0, 90.0, 22.0, [50.0, 16.0], HANGAR_INSIDE_CD_M2[0]), (2400.0, -820.0, 70.0, 18.0, [40.0, 12.0], HANGAR_INSIDE_CD_M2[1])] {
            let facing = if v > 0.0 { -left } else { left };
            panels.push(Panel::new(ground(u0 + u, v), facing, w, h, 0.0, Face::Wall { albedo: 0.35, window: warm * (gain * HANGAR_WINDOW_CD_M2 * CANDELA), storey: 5.5, bay: 6.0, lit: 0.1, seed: v as i32 as u32 }, true));
            let inside = Face::Sign { ground: super::studio::kelvin_to_rgb(3200.0) * (gain * lightness * CANDELA), ink: Vec3f::default(), front: [NO_GLYPH; 5], back: [NO_GLYPH; 5] };
            panels.push(Panel::new(ground(u0 + u, v) + facing * 0.5, facing, door[0], door[1], 0.0, inside, true));
        }
        let (tu, tv) = (u0 + TOWER_AT_M, TOWER_OFF_M);
        panels.push(Panel::new(ground(tu, tv), -left, 7.0, 36.0, 0.0, Face::Wall { albedo: 0.4, window: warm * (gain * HANGAR_WINDOW_CD_M2 * CANDELA), storey: 3.5, bay: 3.5, lit: 0.2, seed: 5 }, true));
        let cab = Face::Sign { ground: super::studio::kelvin_to_rgb(4200.0) * (gain * CAB_CD_M2 * CANDELA), ink: Vec3f::default(), front: [NO_GLYPH; 5], back: [NO_GLYPH; 5] };
        panels.push(Panel::new(ground(tu, tv) - left * 0.5, -left, 12.0, 4.5, 36.0, cab, true));
        let f = obstruction(42.0);
        rows.push(LightRow::new(level(tu, tv, f.height), a, 1.0, 1, f, gain));
        // the town: most of it climbing the hill beyond the runway's far end (its foot at least HILL_CLEAR_M past that
        // end, wherever the viewer stands), its streets there running along the slope at every depth, the rest on the
        // level ground all round
        let shift = (u1 + HILL_CLEAR_M - HILL_R0_M).max(0.0);
        let (r0, r1) = (HILL_R0_M + shift, HILL_R1_M + shift);
        let hill = Hill { dir: [a.x, a.z], half: HILL_HALF, r0, r1, far: HILL_FAR_M + shift, height: floor.runway_hill() };
        let place = |i: u32, k: u32| -> (f32, f32, f32) {
            if hash(i, k + 8) < TOWN_ON_HILL {
                let bearing = HILL_HALF * (2.0 * hash(i, k) - 1.0);
                let r = r0 + (TOWN_HILL_FAR_M - HILL_R0_M) * hash(i, k + 1).powf(0.8);
                (r * bearing.cos(), r * bearing.sin(), bearing + std::f32::consts::FRAC_PI_2 + 0.5 * (hash(i, k + 2) - 0.5))
            } else {
                // (none on the level ground behind the hill's crest, which hides it)
                let bearing = std::f32::consts::TAU * hash(i, k);
                let r = TOWN_NEAR_M * (TOWN_FAR_M / TOWN_NEAR_M).powf(hash(i, k + 1));
                let r = if r > r1 && bearing.cos() > (HILL_HALF + HILL_EDGE).cos() { r1 * hash(i, k + 90) } else { r };
                (r * bearing.cos(), r * bearing.sin(), std::f32::consts::TAU * hash(i, k + 2))
            }
        };
        let rises = |u: f32, v: f32| {
            let p = ground(u, v);
            hill.at(p.x, p.z)
        };
        // radio masts far off, red lights at two heights (on the hill where they stand on it)
        for (u, v, h) in [(-2500.0, 1900.0, 80.0), (5200.0, -2600.0, 120.0), (900.0, -4100.0, 60.0)] {
            for k in [0.5, 1.0] {
                let f = obstruction(h * k);
                rows.push(LightRow::new(level(u0 + u, v, f.height + rises(u0 + u, v)), a, 1.0, 1, f, gain));
            }
        }
        let tints = [[1.0, 0.18, 0.12], [0.25, 1.0, 0.45], [0.35, 0.55, 1.0], [1.0, 0.3, 0.8]];
        for i in 0..TOWN_STREETS {
            let (u, v, turn) = place(i, 1);
            if v.abs() < 450.0 && u > u0 - 1000.0 && u < u1 + 1000.0 {
                continue;
            }
            let along = a * turn.cos() + left * turn.sin();
            let length = 120.0 + 700.0 * hash(i, 4) * hash(i, 4);
            let step = 22.0 + 20.0 * hash(i, 5);
            let c = hash(i, 6);
            let colour = if c < 0.6 {
                super::studio::kelvin_to_rgb(2000.0)
            } else if c < 0.93 {
                super::studio::kelvin_to_rgb(4200.0)
            } else {
                lum1(tints[(hash(i, 8) * 4.0) as usize % 4])
            };
            // (a street lamp's fitting cuts its light off above about 70 degrees from straight down: toward an eye
            // kilometres off, level with it, it sends a little of its light down the street, STREET_CD)
            let f = street(colour, STREET_CD * CANDELA * (0.4 + 1.2 * hash(i, 7)));
            let start = level(u, v, f.height + rises(u, v)) - along * (0.5 * length);
            rows.push(LightRow::new(start, along, step, (length / step) as u32 + 1, f, gain));
        }
        // the town's buildings among its streets: blocks of two to ten storeys and a few towers, their fronts turned
        // roughly toward the airport, a share of their windows lit; on a few roofs a coloured sign
        for i in 0..TOWN_BUILDINGS {
            let (u, v, _) = place(i, 21);
            if v.abs() < 450.0 && u > u0 - 1000.0 && u < u1 + 1000.0 {
                continue;
            }
            let foot = level(u, v, rises(u, v));
            let toward = vec3f(-foot.x, 0.0, -foot.z).normalize();
            let turn = 0.8 * (hash(i, 23) - 0.5);
            let facing = toward * turn.cos() + vec3f(toward.z, 0.0, -toward.x) * turn.sin();
            let tall = hash(i, 24);
            let h = if tall > 0.93 { 40.0 + 50.0 * hash(i, 25) } else { 7.0 + 25.0 * tall * tall };
            let w = 15.0 + 50.0 * hash(i, 26);
            // (a far building is its dark mass against the sky's glow and a few runs of lit windows on its front, each
            // window a point of light: drawn as a lit face it would be a block of texels)
            panels.push(Panel::new(foot, facing, w, h, 0.0, Face::Wall { albedo: 0.2, window: Vec3f::default(), storey: 3.2, bay: 3.6, lit: 0.0, seed: i }, true));
            let right = vec3f(facing.z, 0.0, -facing.x);
            let f = Fitting { colour: super::studio::kelvin_to_rgb(2700.0 + 1800.0 * hash(i, 27)), intensity: (WINDOW_CD_M2[0] + (WINDOW_CD_M2[1] - WINDOW_CD_M2[0]) * hash(i, 28)) * WINDOW_M2 * CANDELA, lens: 0.6, height: 0.0, stalk: true, pool: 0.0, shown: false, facing: 0.0, aim: None, window: 0.0, under: 1.0 };
            let floors = (h / 3.2).floor().max(1.0);
            let bays = (w / 3.6).floor().max(1.0);
            for j in 0..1 + (floors * 0.3) as u32 {
                let floor = (floors * hash(i, 40 + j)).floor();
                let run = (1.0 + (bays * 0.3).min(5.0) * hash(i, 50 + j)).floor();
                let first = ((bays - run) * hash(i, 60 + j)).floor().max(0.0);
                let p = foot + facing * 0.2 + right * (-0.5 * w + 3.6 * (first + 0.5)) + vec3f(0.0, 3.2 * floor + 1.8, 0.0);
                rows.push(LightRow::new(p, right, 3.6, run as u32, f, gain));
            }
            if hash(i, 30) < 0.1 {
                let colour = lum1(tints[(hash(i, 31) * 4.0) as usize % 4]) * (gain * TOWN_SIGN_CD_M2 * CANDELA);
                let face = Face::Sign { ground: colour, ink: Vec3f::default(), front: [NO_GLYPH; 5], back: [NO_GLYPH; 5] };
                panels.push(Panel::new(foot + facing * 0.3, facing, 0.5 * w, 2.5, h, face, true));
            }
        }
        // the highest anything reaches: a lens near the eye with its glow, a panel's top (held to 1: past the zenith
        // nothing is)
        let top = rows.iter().map(|r| r.top).chain(panels.iter().map(|p| p.top)).fold(0.0, f32::max).min(1.0);
        let pooling: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].pool != Vec3f::default()).collect();
        let mut wedges: Vec<WedgeSums> = Vec::new();
        let mut aims: Vec<AimSums> = Vec::new();
        for &i in &pooling {
            if rows[i].stalk && rows[i].main > 0.0 {
                let (h, beam) = ((rows[i].p0.y + eye).max(0.05), rows[i].beam);
                rows[i].aim = match aims.iter().position(|s| s.h == h && s.aim == beam) {
                    Some(j) => j,
                    None => {
                        aims.push(AimSums::new(h, beam));
                        aims.len() - 1
                    }
                };
            }
            if !rows[i].stalk {
                let h = (rows[i].p0.y + eye - rows[i].drop).max(0.001);
                rows[i].wedge = match wedges.iter().position(|w| w.h == h) {
                    Some(j) => j,
                    None => {
                        wedges.push(WedgeSums::new(h));
                        wedges.len() - 1
                    }
                };
            }
        }
        let film: Vec<u32> = (0..rows.len() as u32).filter(|&i| rows[i as usize].near_e >= FILM_LEAST && rows[i as usize].glow != Vec3f::default()).collect();
        let film_h = film.iter().map(|&i| rows[i as usize].p0.y + eye).fold(0.0f32, f32::max);
        let top = top.max(hill.height / hill.r1);
        let row_bins = Bearings::new(rows.iter().map(|r| (r.az, r.az_half)));
        let panel_bins = Bearings::new(panels.iter().map(|p| (p.az, p.az_half)));
        Some(RunwayLights { rows, pooling, wedges, aims, film, film_h, panels, hill, row_bins, panel_bins, eye, top, frame: 1.0 })
    }

    /// A helipad's ring of perimeter lights (`helipad`, plant kind "helipad"): `count` green lights a side round the
    /// square of side `side` metres centred on the deck point `centre` (metres from the viewer, the deck `eye` under
    /// it), its sides along the level unit `along` and across it, each light HELIPAD_OUT_M outside the painted edge, one
    /// at each corner. The runway's rows (`LightRow`), seen, pooled and mirrored as the runway's are; no panels, no hill.
    /// The brightness as the runway's (`gain` 1: CANDELA, the night's frame, `set_frame`).
    pub fn helipad(centre: Vec3f, along: Vec3f, side: f32, count: u32, eye: f32) -> RunwayLights {
        let f = helipad();
        let a = vec3f(along.x, 0.0, along.z).normalize();
        let s = vec3f(-a.z, 0.0, a.x);
        let h = 0.5 * side + HELIPAD_OUT_M;
        let n = count.max(1);
        let step = 2.0 * h / n as f32;
        let base = vec3f(centre.x, centre.y + f.height, centre.z);
        // round the square: from each corner along its side, the next corner its next side's first light
        let corners = [(a * -h + s * -h, a), (a * h + s * -h, s), (a * h + s * h, a * -1.0), (a * -h + s * h, s * -1.0)];
        let rows: Vec<LightRow> = corners.iter().map(|&(c, dir)| LightRow::new(base + c, dir, step, n, f, 1.0)).collect();
        let top = rows.iter().map(|r| r.top).fold(0.0, f32::max).min(1.0);
        // (only the rows that lay a pool, as `new` keeps them: a perimeter light lays none, `helipad`)
        let pooling: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].pool != Vec3f::default()).collect();
        let film: Vec<u32> = (0..rows.len() as u32).filter(|&i| rows[i as usize].near_e >= FILM_LEAST).collect();
        let film_h = film.iter().map(|&i| rows[i as usize].p0.y + eye).fold(0.0f32, f32::max);
        let row_bins = Bearings::new(rows.iter().map(|r| (r.az, r.az_half)));
        let panel_bins = Bearings::new(std::iter::empty());
        let hill = Hill { dir: [1.0, 0.0], half: 0.0, r0: 1.0, r1: 2.0, far: 3.0, height: 0.0 };
        RunwayLights { rows, pooling, wedges: Vec::new(), aims: Vec::new(), film, film_h, panels: Vec::new(), hill, row_bins, panel_bins, eye, top, frame: 1.0 }
    }

    /// The lights against a sky lifted by `frame` (0 to 1) of the night's full adaptation (`frame`); 1 as laid.
    pub fn set_frame(&mut self, frame: f32) {
        self.frame = if frame.is_finite() { frame.clamp(0.0, 1.0) } else { 1.0 };
    }

    /// The lights along `d` (unit, from the viewer) for a lookup `texel` radians wide, lit `lit` (0 by day, 1 after
    /// dusk), each lens's glow in the night air `halo` of its radiance where the glow's shape is 1 (the street lamps'
    /// `lamp_halo`, the same shape), the night air's visibility `visibility` metres; `fitting(n)` is the light on a
    /// fitting's face of normal n per unit of its albedo. Per row, the look's nearest place along it (in the plane
    /// through the eye and the row) gives the lights there: where they stand further apart than the core the ones whose
    /// bloom reaches the look are drawn as their image (BLOOM: a round core and a little bloom, the lens's light kept),
    /// with their stalks and, by day, their lenses; where closer, the row is a line whose cores' light is the lights'
    /// mean over their spacing along the look, spread across as a core is, and whose bloom is the nearest light's own
    /// (the other fused lights' blooms, under BLOOM of the row's light, are dropped), with a blend between.
    /// A row the look passes further from than it draws, by its plane or by its bearings, costs a few products; by day
    /// the rows whose fittings are not drawn (the town's, the floodlights') cost nothing.
    /// The lights that stand far off seen only as their light (`Fitting::shown` false: the town, the
    /// floodlights) keep `behind(distance)` of it: what the skyline's strip in front of them and the weather leave.
    pub fn seen(&self, d: Vec3f, texel: f32, lit: f32, halo: f32, visibility: f32, fitting: &dyn Fn(Vec3f) -> Vec3f, behind: &dyn Fn(f32) -> f32) -> LightsSeen {
        let mut seen = LightsSeen::default();
        let tau = texel.max(1.0e-6);
        let shine = lit * self.frame;
        // the bloom's radius and how far it reaches (by day there is none: only the fittings, within their own size)
        let r0 = BLOOM_R.min(BLOOM_TEXELS * tau.max(BLOOM_FINEST)).max(0.8 * tau);
        let glow = if lit > 0.0 { BLOOM_OUT * r0 } else { 0.0 };
        let margin = glow + 2.0 * tau;
        if d.y > self.top + margin {
            return seen;
        }
        // the look's bearing, and the margin's turn for the rows' bearing test
        let lev = (d.x * d.x + d.z * d.z).sqrt();
        let (mc, ms) = (margin.cos(), margin.sin());
        let el = d.y.clamp(-1.0, 1.0).asin();
        // a lens's image per unit of its light (radiance times its solid angle) at `beta` from it, `alpha` its angular
        // radius: its core (a disc where the lens is wider than the texel, a round sech a texel across where finer:
        // CORE_TAIL) and its bloom; and the same summed across a row of them (a line), at `beta` off the line
        let fade = |beta: f32| 1.0 - smoothstep(BLOOM_IN * r0, BLOOM_OUT * r0, beta);
        let sc = |alpha: f32| CORE_TAIL * (alpha * alpha + tau * tau).sqrt();
        let image = |beta: f32, alpha: f32| -> [f32; 2] {
            let s = sc(alpha);
            let bump = sech(beta / s) * core_cut(beta / s) * SECH_DISC / (std::f32::consts::TAU * s * s);
            let disc = (1.0 - smoothstep(alpha - 0.5 * tau, alpha + 0.5 * tau, beta)) / (std::f32::consts::PI * alpha * alpha);
            let core = bump + (disc - bump) * smoothstep(0.5 * tau, tau, alpha);
            let q = 1.0 + beta * beta / (r0 * r0);
            [(1.0 - BLOOM) * core, 2.0 * BLOOM * fade(beta) / (std::f32::consts::PI * r0 * r0 * q * q * q)]
        };
        // (the core alone, its points' summed along the line: a line's bloom is its nearest light's, `image`)
        let across = |beta: f32, alpha: f32| -> f32 {
            let s = sc(alpha);
            (1.0 - BLOOM) * SECH_DISC * line_profile(beta / s) / (std::f32::consts::TAU * s)
        };
        // the panels and the hill standing round the runway at night (none by day), nearest first: the lights standing
        // behind them keep what the nearer ones leave
        let mut hits = Hits::default();
        if lit > 0.0 {
            seen = self.panels_seen(0.0, 0.0, d, tau, lit, visibility, fitting, behind, &mut hits);
        }
        let hidden = |dist: f32| hits.kept(dist);
        let (bin, every) = self.row_bins.near(d.x, d.z, margin);
        for row in bin.iter().chain(every).map(|&i| &self.rows[i as usize]) {
            if (!(lit > 0.0) && !row.shown) || row.glow == Vec3f::default() {
                continue;
            }
            // (a look under the row's feet or over its glow, by more than the glow, misses it)
            if d.y < (row.low - margin) * lev {
                continue;
            }
            let s = d.dot(row.n);
            if s.abs() > row.reach + margin {
                continue;
            }
            // (a look turned further from the row's bearings than they span, its height and the glow, misses it)
            if row.az_half + margin < std::f32::consts::PI && lev > 1.0e-6 && d.x * row.az[0] + d.z * row.az[1] < lev * (row.az_cs[0] * mc - row.az_cs[1] * ms) {
                continue;
            }
            let (da, db) = (d.dot(row.a), d.dot(row.b));
            if !(db * row.c > 0.0) {
                continue;
            }
            // the place along the row the look passes nearest (metres from its first light), its distance and how fast
            // the look turns along the row there (radians a metre)
            let t = (row.c * da / db - row.pa).clamp(-1.0e6, 1.0e6);
            let dist = ((row.pa + t) * (row.pa + t) + row.c * row.c).sqrt();
            let rate = row.c.abs() / (dist * dist);
            let alpha = row.lens / dist;
            let size = 2.0 * (0.25 * alpha * alpha + CORE_SIGMA * CORE_SIGMA * tau * tau).sqrt();
            let spacing = row.step * rate;
            let line = if row.count > 1 { 1.0 - smoothstep(0.5, 0.9, spacing / size) } else { 0.0 };
            // (where the lights stand closer than the bloom's radius the row's bloom is its line's (its nearest light's)
            // and its points draw only their cores, so on a large map, where the bloom spans dozens of a far row's
            // lights still drawn as points, a look takes a few of them)
            let bline = if row.count > 1 && lit > 0.0 { line.max(1.0 - smoothstep(0.5, 1.0, spacing / r0)) } else { line };
            if bline > 0.0 && lit > 0.0 {
                // the lights smeared along the row: each lens's light (its radiance times its solid angle) one every
                // `spacing` radians, within the row's ends (as angles along the row, over the texel), spread across
                // the line as a point's core is spread round it (`across`, the core summed along the line), so the
                // row keeps its light where its points merge into the line and runs on as a thin line, whatever the
                // texels' rows it crosses
                let beta = s.abs().min(1.0).asin();
                let along = ((row.pa + t) / row.c.abs()).atan();
                // (the row's ends softened as its line is across, so a row shorter than the texel is a round point)
                let se = sc(alpha);
                let ends = sech_cdf(row.ends[1] - along, se) - sech_cdf(row.ends[0] - along, se);
                let core = across(beta, alpha);
                let lens = std::f32::consts::PI * alpha * alpha;
                let per = lens / spacing.max(1.0e-12);
                let kept = if row.shown { 1.0 } else { behind(dist) };
                // the bloom is each light's own, never the fused row's sum: the look takes the bloom of the light
                // nearest it along the row (at its distance off the line, or off the row's end past it, so the row's
                // ends are round). A camera's glow round a far row whose lights stand hundreds to a texel would sum
                // them into a band thousands of times over the clip and as wide as the bloom; each light's own
                // glow is as faint as it is small, so the far rows run to the vanishing point as the thin bright
                // lines their cores draw. Where the lights stand a bloom's radius apart the points' own blooms sum to
                // about this, so the line takes over from the points (`bline`) unseen; the light the line's bloom
                // no longer sums is under BLOOM of the row's (its cores keep the rest in their texels).
                let out = (row.ends[0] - along).max(along - row.ends[1]).max(0.0);
                let [_, bloom] = image((beta * beta + out * out).sqrt(), alpha);
                let profile = per * core * ends * line + lens * bloom * bline;
                let at = row.p0 + row.a * t.clamp(0.0, row.span);
                let aim = beam(row.stalk, -row.p0.y / dist) * row.aimed(at * (-1.0 / at.length().max(1.0e-3)));
                seen.light += row.glow * (profile * shine * kept * hidden(dist) * aim * (-dist / visibility).exp());
            }
            if line >= 1.0 {
                continue;
            }
            let (each, bloomed) = (1.0 - line, 1.0 - bline);
            let k0 = if row.count == 1 { 0 } else { (t / row.step).round() as i64 };
            let last = row.count as i64 - 1;
            // the lights whose bloom reaches the look (three either side at least; the points give way to the line
            // before they stand closer than half the core, so this stays a few dozen at most); where the bloom is the
            // line's, those whose core, glow in the air, lens or stalk reaches it
            let reach = if bloomed > 0.0 { BLOOM_OUT * r0 } else { CORE_OUT * sc(alpha) + 4.0 * alpha + row.reach + tau };
            let m = ((reach / spacing.max(1.0e-12)).ceil() as i64 + 1).max(3);
            for k in (k0 - m).max(0)..=(k0 + m).min(last) {
                let p = row.p0 + row.a * (k as f32 * row.step);
                let dist = p.length().max(1.0e-3);
                let alpha = (row.lens / dist).atan();
                // (the angle from the chord, exact to the float's last place near 0, where the core lies)
                let beta = 2.0 * (0.5 * (d - p * (1.0 / dist)).length()).min(1.0).asin();
                let draw = alpha.max(0.56 * tau);
                let cov = (1.0 - smoothstep(draw - 0.5 * tau, draw + 0.5 * tau, beta)) * (alpha / draw) * (alpha / draw);
                if lit > 0.0 && beta < (BLOOM_OUT * r0).max(alpha + tau) {
                    // the lens's image (its core and bloom) and its glow in the night air round it (gone by four radii)
                    let shape = (1.0 / (1.0 + (beta / alpha) * (beta / alpha))).powi(2) * (1.0 - smoothstep(2.0 * alpha, 4.0 * alpha, beta));
                    let [core, bloom] = image(beta, alpha);
                    let lens = std::f32::consts::PI * alpha * alpha * (core * each + bloom * bloomed);
                    let kept = if row.shown { 1.0 } else { behind(dist) } * hidden(dist);
                    let aim = beam(row.stalk, -p.y / dist) * row.aimed(p * (-1.0 / dist));
                    seen.light += row.glow * ((lens + shape * halo * (1.0 - cov) * each) * shine * kept * aim * (-dist / visibility).exp());
                }
                if !row.stalk || !row.shown {
                    continue;
                }
                // a lens on a stalk hides what lies behind it, lit as the fittings are by day
                if cov > 0.0 {
                    seen.cover += cov * each;
                    seen.colour += fitting(-d) * (LENS_ALBEDO * cov * each);
                }
                // the stalk: a vertical bar from the ground to the lens, its width across the look and its height
                let flat = (p.x * p.x + p.z * p.z).sqrt().max(1.0e-3);
                let (hx, hz) = (p.x / flat, p.z / flat);
                let width = STALK_R_M / dist;
                if width < tau / 64.0 || d.x * hx + d.z * hz <= 0.0 {
                    continue;
                }
                let off = d.x * hz - d.z * hx;
                let (bottom, top) = ((-self.eye / flat).atan(), ((p.y - row.lens) / flat).atan());
                let share = boxc(off, -width, width, tau) * boxc(el, bottom, top, tau);
                if share > 0.0 {
                    seen.cover += share * each;
                    seen.colour += fitting(vec3f(-hx, 0.0, -hz)) * (STALK_ALBEDO * share * each);
                }
            }
        }
        // fittings standing one behind another: the nearer hide the farther, so together they cover the texel once
        if seen.cover > 1.0 {
            seen.colour = seen.colour * (1.0 / seen.cover);
            seen.cover = 1.0;
        }
        seen
    }

    /// The panels and the hill the look `d` meets for a lookup `tau` radians wide, lit `lit`, from an eye `below` metres
    /// under the viewer's (0, or twice the eye's height for still water's mirror, which shows the scene as seen from
    /// the eye's image under the ground: then only what the look meets `past` metres along it, out of the ground).
    /// Each panel the look meets covers its share of the texel, its face lit by the night's light (`fitting`) and its
    /// signs, doors and windows sending their own; they are laid nearest first, each keeping what the nearer ones leave
    /// of the texel (`Hits`), and the hill under them all (its town's lights stand on its face, so it hides none of
    /// them: what stood behind its crest was never placed). They come in over the last of dusk as the lamps come on.
    #[allow(clippy::too_many_arguments)]
    fn panels_seen(&self, below: f32, past: f32, d: Vec3f, tau: f32, lit: f32, visibility: f32, fitting: &dyn Fn(Vec3f) -> Vec3f, behind: &dyn Fn(f32) -> f32, hits: &mut Hits) -> LightsSeen {
        let mut seen = LightsSeen::default();
        let shown = smoothstep(0.0, PANELS_LIT, lit);
        let lev = (d.x * d.x + d.z * d.z).sqrt();
        let o = vec3f(0.0, -below, 0.0);
        let (pc, ps) = ((2.0 * tau).cos(), (2.0 * tau).sin());
        let (bin, every) = self.panel_bins.near(d.x, d.z, 2.0 * tau);
        for panel in bin.iter().chain(every).map(|&i| &self.panels[i as usize]) {
            // (its band of elevation seen from the eye, lifted by the eye's drop over its distance)
            let lift = below * panel.inv_level;
            if d.y > (panel.top + lift) * lev + 2.0 * tau || d.y < (panel.low + lift) * lev - 2.0 * tau {
                continue;
            }
            if panel.az_half < std::f32::consts::PI && d.x * panel.az[0] + d.z * panel.az[1] < lev * (panel.az_cs[0] * pc - panel.az_cs[1] * ps) {
                continue;
            }
            let Some((t, cover, light, albedo, side)) = panel.meet(o, d, tau) else { continue };
            if !(t > past) {
                continue;
            }
            let cover = (cover * shown * if panel.far { behind(t) } else { 1.0 }).min(1.0);
            if cover > 0.0 {
                hits.add(t, cover, fitting(side) * (albedo * cover), light * (cover * lit * self.frame * (-t / visibility).exp()));
            }
        }
        let rest = hits.lay(&mut seen);
        if d.y < (self.top + below / self.hill.r0) * lev {
            if let Some((t, cover, n)) = self.hill.meet(d, tau, self.eye - below) {
                if t > past {
                    let cover = cover * shown * behind(t) * hits.kept(t) * if t > rest { hits.rest_kept } else { 1.0 };
                    seen.cover += cover;
                    seen.colour += fitting(n) * (HILL_ALBEDO * cover);
                }
            }
        }
        seen
    }

    /// The panels and the hill mirrored by still water at the ground point along `d` (unit, below the horizon, from
    /// the eye; `panels_seen` from the eye's image under the ground along the mirrored look), for a lookup `texel`
    /// radians wide: what they cover of the mirrored sky, their faces' shaded colour over that and their own light,
    /// the mirror's Fresnel left to the caller. Nothing by day or above the horizon.
    #[allow(clippy::too_many_arguments)]
    pub fn panels_mirrored(&self, d: Vec3f, texel: f32, lit: f32, visibility: f32, fitting: &dyn Fn(Vec3f) -> Vec3f, behind: &dyn Fn(f32) -> f32) -> LightsSeen {
        if !(lit > 0.0) || !(d.y < 0.0) || self.panels.is_empty() {
            return LightsSeen::default();
        }
        let up = vec3f(d.x, -d.y, d.z);
        let mut hits = Hits::default();
        self.panels_seen(2.0 * self.eye, self.eye / -d.y, up, texel.max(1.0e-6), lit, visibility, fitting, behind, &mut hits)
    }

    /// The lights' light on the ground point `p` (metres from the viewer) of normal `n`, per unit of their being lit;
    /// the footprint `foot` metres along the level look `look` (unit, x and z) and `side` across it. A light set into
    /// the pavement lights a narrow wedge along its row (below). Each light on a stalk (an edge light, a floodlight, a
    /// lit sign's face) pools as its lens, h over the ground, lights level ground through its beam (3/2 h r^2 / (r^2 + h^2)^2.5 at r
    /// off its foot: dark right under the fitting, brightest a lens's height or so off it, then falling off as the
    /// cube of the distance): the nearest three summed where the footprint along the row is finer than the lights'
    /// spacing, the row's mean where coarser (that summed along the row over a step), with a blend between. Each
    /// light's pool is spread along the row over the footprint there (its sum along the row kept), so the pools do not
    /// sparkle where a texel is wider than a pool but finer than their spacing. Faded out between the row's own
    /// `pool_fade` and `pool_reach` off it (a single light's from its foot, both widened by the footprint); a row
    /// further off costs a few products.
    pub fn pools(&self, p: Vec3f, n: Vec3f, look: [f32; 2], foot: f32, side: f32) -> Vec3f {
        let mut e = Vec3f::default();
        let up = n.y.max(0.0);
        for &i in &self.pooling {
            let row = &self.rows[i];
            let (rx, rz) = (p.x - row.p0.x, p.z - row.p0.z);
            let t = rx * row.a.x + rz * row.a.z;
            let l = (rx * row.a.z - rz * row.a.x).abs();
            // (a lone light that shines one way and lights the ground only so, a bar's or a wing bar's, sends nothing
            // behind it, a lone light set into the pavement nothing past LONE_INSET_REACH_M along its beam, and a sealed
            // beam lamp nothing more than 45 degrees off its beam's axis: three times its half angle to the side, where
            // its fourth power has put it under e^-50; the footprint at most foot + side either way)
            if row.count == 1 {
                // (how far out along its beam the place stands: a sealed lamp's shines against its axis, `aimed`)
                let ahead = if row.stalk { -t } else { t * row.facing };
                let reach = foot + side;
                let lone_inset = !row.stalk && row.facing != 0.0;
                let sealed = row.stalk && row.main > 0.0 && row.beam.one_way && row.beam.spill == 0.0;
                if (lone_inset || sealed) && ahead < -(INSET_RIM_M + reach) {
                    continue;
                }
                if (lone_inset && ahead > LONE_INSET_REACH_M + reach) || (sealed && l > ahead + 2.0 * reach) {
                    continue;
                }
                // (and a lone light set into the pavement nothing past LONE_WEDGE_WIDTHS of its wedge's width there,
                // where its fade below ends: its wedge is a fan, not the 22 m strip its pool_reach bounds)
                if lone_inset && l > LONE_WEDGE_WIDTHS * ((ahead + reach).max(INSET_RIM_M) * INSET_BEAM + INSET_RIM_M) + reach {
                    continue;
                }
            }
            // the footprint along the row and across it
            let (along, off) = ((row.a.x * look[0] + row.a.z * look[1]).abs(), (row.a.x * look[1] - row.a.z * look[0]).abs());
            let wa = along * foot + off * side;
            let wl = off * foot + along * side;
            // (the reach and the fade widened with the footprint across, so a far pool keeps its light to its edge; a
            // single light on a stalk's measured from its foot, so its pool fades round; a light set into the pavement's
            // wedge runs out along its beam by itself)
            // (a row of lights on stalks from its nearest light's reach, half a step past its ends: its pool fades
            // round its ends as its lights' do; a row set into the pavement from its line, its wedges reaching out
            // along it past its ends)
            let off = match (row.stalk, row.count) {
                (false, _) => l,
                (true, 1) => t.hypot(l),
                _ => (-0.5 * row.step - t).max(t - row.span - 0.5 * row.step).max(0.0).hypot(l),
            };
            if off > row.pool_reach + wl {
                continue;
            }
            if !row.stalk {
                // a light set into the pavement: its prisms h over it shine level and up along the row, and the beam's
                // lower skirt lights the pavement in a wedge along the row from the fitting's rim on (`wedge`; one way
                // only for a light that shines one way). Each light whose wedge reaches the place as its mean over
                // the footprint along (`WedgeSums::box_along`); where the footprint is coarser than the spacing the
                // row's mean, its lights' light summed along over the spacing, with a blend between. Across, the
                // footprint's mean of that sum, so a far texel keeps the light of the strip it spans and the forms
                // agree.
                let sums = &self.wedges[row.wedge];
                let mean = sums.mean(l, wl);
                let line = if row.count > 1 { smoothstep(0.3 * row.step, row.step, wa) } else { 0.0 };
                let mut sum = 0.0;
                if line > 0.0 {
                    let half = if row.facing != 0.0 { 0.5 } else { 1.0 };
                    sum += mean * half / row.step * boxc(t, -0.5 * row.step, row.span + 0.5 * row.step, wa) * line;
                }
                if line < 1.0 {
                    // (the footprint's mean across the wedge itself as across its sum; the lights whose wedges reach
                    // this far off the row: a wedge lights the pavement l off its row about l / INSET_BEAM on; a lone
                    // light's whatever its place, LONE_INSET_REACH_M on)
                    let across = mean / sums.along(l).max(1.0e-30);
                    let k0 = if row.count == 1 { 0 } else { (t / row.step).round() as i64 };
                    let m = 1 + (l.min(INSET_REACH_M) / (INSET_BEAM * row.step) - 1.0).max(0.0).ceil() as i64;
                    for k in (k0 - m).max(0)..=(k0 + m).min(row.count as i64 - 1) {
                        sum += sums.box_along(t - k as f32 * row.step, l, wa, row.facing) * across * (1.0 - line);
                    }
                }
                let fade = if row.count == 1 && row.facing != 0.0 {
                    // (a lone one's at its wedge's width where the place stands along its beam, and out along it)
                    let ahead = t * row.facing;
                    let width = ahead.max(INSET_RIM_M) * INSET_BEAM + INSET_RIM_M;
                    (1.0 - smoothstep((LONE_WEDGE_WIDTHS - 1.0) * width + 0.5 * wl, LONE_WEDGE_WIDTHS * width + wl, l))
                        * (1.0 - smoothstep(0.75 * LONE_INSET_REACH_M, LONE_INSET_REACH_M + wa, ahead))
                } else {
                    1.0 - smoothstep(row.pool_fade + 0.5 * wl, row.pool_reach + wl, l)
                };
                e += row.pool * (sum * up * fade);
                continue;
            }
            let fade = 1.0 - smoothstep(row.pool_fade + 0.5 * wl, row.pool_reach + wl, off);
            // the lens's height over the ground, widened by the footprint across the row: the pool's light summed over
            // the ground is the same whatever h, so a pool finer than the texel keeps its light and is spread over the
            // texel instead of sparkling
            let h = (row.p0.y + self.eye).max(0.05).hypot(0.5 * wl);
            let h2 = h * h;
            let l2 = l * l + h2;
            // a light's beam over the ground: the cosine squared of the angle down to the ground point from level (its
            // lens shines out level and its fitting's body shades its own foot), 3/2 of it to keep the light it
            // throws down: h (r^2) / (r^2 + h^2)^2.5 * 3/2 at r off its foot, summed along an endless row
            // 3/2 h (2 / L - 4 h^2 / (3 L^2)) over each step, L = l^2 + h^2 (`row_pools` for a row's own length)
            let swath = |w: f32| 3.0 / w - 2.0 * h2 / (w * w);
            // (the row's mean where the footprint along it spans a spacing, or where the place stands a spacing or
            // more off it: there the light varies along the row over its distance, far more than the spacing, and
            // the three nearest lights would hold a fraction of it; the row's mean over its own length, `row_pools`,
            // so past its ends it falls off as its last lights' light does)
            let line = if row.count > 1 { smoothstep(0.3 * row.step, row.step, wa).max(smoothstep(0.5 * row.step, row.step, l)) } else { 0.0 };
            if line > 0.0 {
                // (an edge row's main beam adds its lower skirt's light: the row's sums with it over without, at the
                // place off the row toward the centre line, `AimSums`; a sealed beam lamp's all-round light falls on
                // none of it, `Aim::spill`)
                let aimed = if row.main > 0.0 { self.aims[row.aim].at(rx * row.inward.x + rz * row.inward.z) - (1.0 - row.beam.spill) } else { 1.0 };
                let mean = row_pools(t, l2, h, row.step, row.span, wa) * up * aimed;
                e += row.pool * (mean * line * fade);
            }
            if line < 1.0 {
                // each light's pool spread along the row over the footprint (w2 for l^2 + h^2), its sum along the row
                // kept; an edge light's main beam adds main g h / R^3 to its 3/2 h r^2 / R^5 (its pool is its
                // intensity; the latter its `Aim::spill`'s share), g toward the ground point from the lens
                let w2 = l2 + 0.25 * wa * wa;
                // (the nearest lights within the row: past its ends its last ones, and a lone light whatever its axis)
                let k0 = ((t / row.step).round() as i64).clamp(0, row.count as i64 - 1);
                let mut sum = 0.0;
                for k in (k0 - 1).max(0)..=(k0 + 1).min(row.count as i64 - 1) {
                    let tk = t - k as f32 * row.step;
                    let r2 = tk * tk + w2;
                    let beam = if row.main > 0.0 { (row.aimed(p - (row.p0 + row.a * (k as f32 * row.step))) - 1.0) * r2 / 1.5 } else { 0.0 };
                    sum += (row.beam.spill * (r2 - h2) + beam) / (r2 * r2 * r2.sqrt());
                }
                e += row.pool * (1.5 * h * swath(l2) / swath(w2) * up * sum * (1.0 - line) * fade);
            }
        }
        e * self.frame
    }

    /// The lights mirrored by wet level ground at the ground point `x` (metres from the eye) toward the eye: each light
    /// reflected by water's facets whose slopes have the variance `s2` per axis (the damp film's, or nearly none in a
    /// puddle), the facets' Fresnel at `f0` (1: the Fresnel left to the caller), lit `lit`, faded by the night air's
    /// visibility `visibility` metres over the light's path; a lookup `texel` radians wide.
    /// It is the analytic glare the wet road's sun and moon make (`floor::glitter`, Cox and Munk's facets with Smith's
    /// masking), for lights standing just over the ground: at a grazing look a light's mirror image is drawn out
    /// toward the eye into a long streak, as tall as the facets' spread and only as wide as the spread times the
    /// look's and the light's small heights. So the spread across is widened to the texel (its light kept), and the
    /// streak is never finer than the lookup. Per row the lights whose mirror can reach the look are those near the
    /// look's upright plane and at the height on the row the facets can turn toward the eye, both linear bounds on the
    /// place along the row: the few there are each reflected, and where a dozen or more are the MIRROR_NEAR lights
    /// nearest past the ground point are each reflected and the rest taken as their mean over what is left of that
    /// stretch (MIRROR_MEAN; sampled evenly in the inverse of the distance where that changes much).
    /// The rows seen only as their light (`Fitting::shown` false) keep `behind(distance)` of it (`seen`'s, along the
    /// mirrored look); the damp film streaks only the rows bright enough at the eye to show (FILM_LEAST).
    #[allow(clippy::too_many_arguments)]
    pub fn mirrored(&self, x: Vec3f, s2: f32, texel: f32, f0: f32, lit: f32, visibility: f32, behind: &dyn Fn(f32) -> f32) -> Vec3f {
        let mut out = Vec3f::default();
        let dist_x = x.length();
        let level = (x.x * x.x + x.z * x.z).sqrt();
        if !(lit > 0.0) || !(x.y < 0.0) || !(level > 1.0e-3) {
            return out;
        }
        let v = x * (-1.0 / dist_x);
        let dh = vec3f(x.x / level, 0.0, x.z / level);
        let q = vec3f(dh.z, 0.0, -dh.x);
        // the eye's elevation seen from the ground point (tangent); the facets' spread is the damp film's, the same over
        // the whole pavement: a wet runway is one thin film, its streaks long and even, broken only where the paint
        // under it is (rough patches of film and swells of the pavement under it, blots metres across, drew a
        // camouflage of lit and dark patches over the whole runway)
        let ev = self.eye / level;
        let eye = self.eye.max(1.0e-3);
        let sig = s2.max(0.0).sqrt();
        let masked = |c: f32| 2.0 / (1.0 + (1.0 + 2.0 * s2 * (1.0 - c * c).max(0.0) / (c * c)).sqrt());
        // one light of `row` at p (from the eye) of intensity `inten` (colour): its mirrored radiance at x
        let one = |p: Vec3f, inten: Vec3f, row: &LightRow| -> Vec3f {
            let (lens, stalk) = (row.lens, row.stalk);
            let r = p - x;
            let dl = r.length();
            if !(dl > 1.0e-3) {
                return Vec3f::default();
            }
            let l = r * (1.0 / dl);
            let hs = v + l;
            if !(hs.y > 0.0 && l.y > 0.0) {
                return Vec3f::default();
            }
            let (sx, sz) = (hs.dot(dh) / hs.y, hs.dot(q) / hs.y);
            let lift = v.y + l.y;
            // the texel as slopes, through the eye (so the streak is never finer than the texel, its light kept):
            // across, a look turned by the texel moves the light off its upright plane by the texel times the light's
            // distance from the eye; along, a look tilted by the texel moves the ground point, and the slope that
            // mirrors the light turns by half the texel times (1 + the light's height x the ground point's distance^2
            // over (its distance from the ground point^2 x the eye's height))
            let rl = (r.x * r.x + r.z * r.z).sqrt().max(1.0e-3);
            let jx = 0.5 * (1.0 + (p.y + self.eye).max(0.0) * level * level / (rl * rl * eye));
            let s2z = s2 + (0.6 * texel * p.length() / (dl * lift.max(1.0e-6))).powi(2) + 0.125 * (lens / dl).powi(2);
            let s2a = s2 + (0.5 * texel * jx).powi(2) + 0.125 * (lens / dl).powi(2);
            let e = 0.5 * (sx * sx / s2a + sz * sz / s2z);
            if e > 32.0 {
                return Vec3f::default();
            }
            let p_slope = (-e).exp() / (std::f32::consts::TAU * (s2a * s2z).sqrt());
            let h = hs.normalize();
            let (ch, cv) = (h.y, v.y);
            let vh = v.dot(h).clamp(0.0, 1.0);
            let fresnel = f0 + (1.0 - f0) * (1.0 - vh).powi(5);
            // (a light set into the pavement sends onto it what its main beam sends just under level from its window
            // and its fitting's rim lets under level, as the dry pavement takes it: `Fitting::under`, `inset_down`)
            let down = if stalk { 1.0 } else { row.under * inset_down(l.y) };
            let e_in = inten * (down * row.aimed(l * -1.0) / (dl * dl));
            e_in * (fresnel * p_slope * masked(cv) * masked(l.y) / (4.0 * cv * ch * ch * ch * ch) * (-(dl + dist_x) / visibility).exp())
        };
        // (still water mirrors only the lights within a few texels of the look's upright plane: the table by bearing
        // gives those; the damp film's facets reach further round: a light the bounds below let through stands within
        // kz (the eye's height + its own) / level + 3 texels of the look's bearing, so far off the eye's foot the table
        // gives those too, and nearer it tests every row bright enough to streak it)
        let (bin, every) = if s2 > 0.0 {
            let reach = (MIRROR_SPREADS * sig) * (self.eye + self.film_h) / level + 3.0 * texel;
            if reach < BEARING_MARGIN { self.row_bins.near(dh.x, dh.z, reach) } else { (&self.film[..], &[][..]) }
        } else {
            self.row_bins.near(dh.x, dh.z, 6.0 * texel)
        };
        for row in bin.iter().chain(every).map(|&i| &self.rows[i as usize]) {
            // (the town's street lamps and windows, kilometres off, would streak the damp film at a
            // hundredth of the runway's lights or less: only a puddle's still water mirrors them, a few lights a row)
            if (s2 > 0.0 && row.near_e < FILM_LEAST) || row.glow == Vec3f::default() {
                continue;
            }
            let inten = row.glow * (std::f32::consts::PI * row.lens * row.lens);
            // (a light set into the pavement mirrored from its prisms' window, where its light onto the pavement
            // leaves: `LightRow::drop` under its lens's centre)
            let p0 = row.p0 - vec3f(0.0, row.drop, 0.0);
            let hrow = p0.y + self.eye;
            // the light at t along the row: off the look's upright plane g0 + g1 t, on along the look l0 + l1 t
            let w = p0 - x;
            let (g0, g1, l0, l1) = (w.dot(q), row.a.dot(q), w.dot(dh), row.a.dot(dh));
            // the bounds, each a + b t > 0: on past the ground point; across, within MIRROR_SPREADS spreads of the
            // facets (and the texel's width at the light's distance from the eye) of the plane; its elevation from the
            // ground point within as many spreads along of the eye's (the look's height over the slopes it needs; the
            // texel's spread there as at the mirror point)
            let kz = MIRROR_SPREADS * sig;
            let jm = 0.5 * (1.0 + eye / hrow.max(0.01));
            let kx = 2.0 * MIRROR_SPREADS * (s2 + (0.5 * texel * jm).powi(2)).sqrt();
            let (mut lo, mut hi) = (-0.5 * row.step, row.span + 0.5 * row.step);
            let mut fits = true;
            for (a, b) in [
                (l0 - 0.05, l1),
                (kz * (ev * l0 + hrow) + 3.0 * texel * (l0 + level) - g0, kz * ev * l1 + 3.0 * texel * l1 - g1),
                (kz * (ev * l0 + hrow) + 3.0 * texel * (l0 + level) + g0, kz * ev * l1 + 3.0 * texel * l1 + g1),
                (kx * l0 - (ev * l0 - hrow), kx * l1 - ev * l1),
                (kx * l0 + (ev * l0 - hrow), kx * l1 + ev * l1),
            ] {
                if b > 1.0e-9 {
                    lo = lo.max(-a / b);
                } else if b < -1.0e-9 {
                    hi = hi.min(-a / b);
                } else if !(a > 0.0) {
                    fits = false;
                }
            }
            if !fits || !(hi > lo) {
                continue;
            }
            // (a far row's light kept over its path by the mirror, at the stretch's middle)
            let kept = if row.shown { 1.0 } else { behind(dist_x + (p0 + row.a * (0.5 * (lo + hi)) - x).length()) };
            if !(kept > 0.0) {
                continue;
            }
            let inten = inten * kept;
            let k0 = (lo / row.step).ceil().max(0.0) as i64;
            let k1 = ((hi / row.step).floor() as i64).min(row.count as i64 - 1);
            let n = (k1 - k0 + 1).max(0);
            let mean = smoothstep(MIRROR_MEAN - 3.0, MIRROR_MEAN, n as f32);
            if mean < 1.0 {
                for k in k0..=k1 {
                    out += one(p0 + row.a * (k as f32 * row.step), inten, row) * (1.0 - mean);
                }
            }
            if mean > 0.0 {
                // the MIRROR_NEAR lights nearest past the ground point each reflected (their light falls off fastest
                // there, as the square of their distance, and their streak is sharpest near them: a mean would spread
                // it over the stretch), and the rest as their mean over what is left of [lo, hi]: MIRROR_SAMPLES
                // places, even in t, or even in 1 / distance where that changes more than twice over the stretch
                let near = MIRROR_NEAR.min(n);
                let (ka, kb, lo, hi) = if l1 >= 0.0 {
                    (k0, k0 + near - 1, lo.max((k0 + near) as f32 * row.step - 0.5 * row.step), hi)
                } else {
                    (k1 - near + 1, k1, lo, hi.min((k1 - near) as f32 * row.step + 0.5 * row.step))
                };
                for k in ka..=kb {
                    out += one(p0 + row.a * (k as f32 * row.step), inten, row) * mean;
                }
                if hi > lo {
                    const SAMPLES: usize = MIRROR_SAMPLES;
                    let (da, db) = (l0 + l1 * lo, l0 + l1 * hi);
                    let inverse = da.max(db) > 2.0 * da.min(db) && da.min(db) > 0.0;
                    let mut sum = Vec3f::default();
                    for j in 0..SAMPLES {
                        let f = (j as f32 + 0.5) / SAMPLES as f32;
                        let (t, dt) = if inverse {
                            let (ua, ub) = (1.0 / da, 1.0 / db);
                            let u = ua + (ub - ua) * f;
                            ((1.0 / u - l0) / l1, ((ub - ua) / (u * u * l1)).abs() / SAMPLES as f32)
                        } else {
                            (lo + (hi - lo) * f, (hi - lo) / SAMPLES as f32)
                        };
                        sum += one(p0 + row.a * t, inten, row) * dt;
                    }
                    out += sum * (mean / row.step);
                }
            }
        }
        out * (lit * self.frame)
    }
}

