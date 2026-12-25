//! Quadrature encoders: direction, position, speed and index pulses.
use super::*;

const A: usize = 0;
const B: usize = 1;
const Z: usize = 2;
const COUNT: usize = 0;
const PULSES: usize = 1;
const DIRECTION: usize = 2;
const INDEX: usize = 3;
pub const SPEC: Spec = Spec {
    name: "Quadrature",
    aliases: &["encoder", "QEI"],
    category: "LED & Motor",
    pins: &[pin("A", 0), pin("B", 1), optional("Z", PinSource::Unassigned)],
    params: &[
        choice("count", 4, &[(4, "x4 counts"), (2, "x2 counts"), (1, "x1 counts")]),
        // Cycles of A in one turn.
        number("pulses", 24, &[1, 12, 20, 24, 100, 360, 500, 600, 1000, 1024, 2048, 2500, 4096], (1, 1_000_000), "pulses/turn"),
        choice("direction", 0, &[(0, "A first is CW"), (1, "B first is CW")]),
        choice("index", 0, &[(0, "Z resets count"), (1, "Z keeps count")]),
    ],
    lanes: &["Steps", "Index"],
    decode,
};

/// The place in the cycle that A leads: neither, A, both, B.
fn quarter(levels: u16) -> u16 {
    let (a, b) = (levels >> A & 1, levels >> B & 1);
    b << 1 | a ^ b
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let per_turn = params[PULSES] as f32 * params[COUNT] as f32;
    let (mut count, mut indexes) = (0i32, 0u32);
    // The latest counted step and its direction.
    let mut last = None::<(usize, bool)>;
    for (j, p) in bus.levels.windows(2).enumerate() {
        let i = j + 1;
        let (old, new) = (quarter(p[0]), quarter(p[1]));
        let turned = new.wrapping_sub(old) & 3;
        if turned == 2 {
            // Both lines at once: a step went missing and its direction is unknown.
            out.push(Event::new(i, i, Kind::Error).error("invalid transition"));
            last = None;
        } else if turned != 0 {
            let counted = match params[COUNT] {
                4 => true,
                2 => (p[0] ^ p[1]) >> A & 1 != 0,
                _ => old.max(new) == 1,
            };
            if counted {
                let clockwise = (turned == 1) == (params[DIRECTION] == 0);
                count = count.wrapping_add(if clockwise { 1 } else { -1 });
                // The time since a step the other way says nothing about speed.
                let since = last.replace((i, clockwise)).filter(|l| l.1 == clockwise).map(|l| l.0);
                let steps_per_s = since.map_or(0., |s| (1. / ((i - s) as f64 * bus.dt)) as f32);
                let detail = Detail::Step { clockwise, count, steps_per_s, rpm: steps_per_s * 60. / per_turn };
                out.push(Event::new(since.unwrap_or(i), i, Kind::Step).detail(detail));
            }
        }
        if bus.has(Z) && p[0] >> Z & 1 == 0 && p[1] >> Z & 1 != 0 {
            indexes += 1;
            let end = bus.next_change(Z, i + 1).unwrap_or(bus.len() - 1);
            out.push(Event::new(i, end, Kind::Index).detail(Detail::Index { number: indexes, count }).lane(1));
            if params[INDEX] == 0 {
                count = 0;
            }
        }
    }
    // A step is known at its end, after an index inside it.
    out.sort();
    Ok(())
}
