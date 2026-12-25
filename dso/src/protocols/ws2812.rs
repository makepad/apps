//! WS2812 and compatible LED strips: one colour per pixel after each reset.
use super::*;

const DIN: usize = 0;
const ORDER: usize = 0;
const SPEED: usize = 1;
const GRB: u32 = 0;
const RGB: u32 = 1;
const GRBW: u32 = 2;
pub const SPEC: Spec = Spec {
    name: "WS2812",
    aliases: &["NeoPixel", "SK6812", "WS2811"],
    category: "LED & Motor",
    pins: &[pin("DIN", 0)],
    params: &[
        choice("order", GRB, &[(GRB, "GRB"), (RGB, "RGB"), (GRBW, "GRBW"), (3, "RGBW")]),
        choice("khz", 800, &[(800, "800 kHz"), (400, "400 kHz")]),
    ],
    lanes: &[],
    decode,
};

/// A low this long latches the colours. Strips differ from 50 µs upward.
const LATCH: f64 = 45e-6;
/// Longer than the pause of any sender between two bits.
const QUIET: f64 = 5e-6;

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    // Between the longest zero and the shortest one, and past the longest one.
    let (one, longest) = if params[SPEED] == 800 { (0.5e-6, 1.6e-6) } else { (0.85e-6, 3.2e-6) };
    if bus.dt * 2.5 > one {
        return Err("WS2812 needs at least 5 MS/s, or 3 MS/s at 400 kHz".into());
    }
    let order = params[ORDER];
    let width = if order >= GRBW { 32 } else { 24 };
    let (mut ready, mut pixel, mut bits, mut word, mut first, mut last, mut wrong) = (false, 0, 0u8, 0u64, 0, 0, false);
    for p in bus.pulses(DIN) {
        let time = p.len() as f64 * bus.dt;
        if !p.high {
            // A record rarely shows the whole reset before its first pixel.
            ready |= p.start == 0 && time >= QUIET;
            if time < LATCH {
                continue;
            }
            if bits != 0 {
                out.push(Event::new(first, last, Kind::Partial).error("incomplete pixel"));
            }
            if pixel != 0 || bits != 0 {
                out.push(Event::new(p.start, p.end.min(bus.len() - 1), Kind::Reset));
            }
            (ready, pixel, bits, word, wrong) = (true, 0, 0, 0, false);
            continue;
        }
        if !ready || !p.whole {
            continue;
        }
        if bits == 0 {
            first = p.start;
        }
        last = p.end;
        word = word << 1 | u64::from(time > one);
        wrong |= time > longest;
        bits += 1;
        if bits == width {
            let white = width == 32;
            let (color, w) = if white { (word >> 8, word & 0xFF) } else { (word, 0) };
            let rgb = match order {
                GRB | GRBW => (color & 0xFF00) << 8 | color >> 8 & 0xFF00 | color & 0xFF,
                _ => color,
            };
            let value = if white { rgb << 8 | w } else { rgb };
            out.push(Event::new(first, last, Kind::Color).value(value, width).detail(Detail::Pixel(pixel)).error_if(wrong, "pulse width"));
            pixel += 1;
            (bits, word, wrong) = (0, 0, false);
        }
    }
    if bits != 0 {
        out.push(Event::new(first, bus.len() - 1, Kind::Partial).error("capture ended"));
    }
    Ok(())
}
