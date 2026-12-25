//! DMX512 lighting: a break, a mark, a start code and up to 512 values at 250 kbaud.
use super::*;

const DMX: usize = 0;
const IDLE: usize = 0;
pub const SPEC: Spec = Spec {
    name: "DMX512",
    aliases: &["DMX", "RDM"],
    category: "LED & Motor",
    pins: &[pin("DMX", 0)],
    params: &[uart::IDLE_PARAM],
    lanes: &[],
    decode,
};

const BAUD: u32 = 250_000;
const SLOTS: u32 = 512;
/// The shortest break and mark after it that a receiver must accept.
const BREAK: f64 = 88e-6;
const MARK: f64 = 8e-6;

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let period = period(bus, BAUD, 3., "DMX512 needs at least 750 kS/s")?;
    let serial = [BAUD, 8, 0, 4, params[IDLE], 0];
    // Each end of a pulse can be a sample off.
    let seconds = |from: usize, to: usize| (to - from) as f64 * bus.dt;
    let short = |time: f64, least: f64| time + 2. * bus.dt < least;
    // Where the break ended, until the start code. Then the number of values so far.
    let (mut released, mut slot) = (None, None::<u32>);
    for e in uart::characters(bus, DMX, serial, period) {
        match e.kind {
            Kind::Break => {
                let time = seconds(e.start, e.end);
                let cut = e.end == bus.len() - 1;
                let error = if cut { "capture ended" } else if short(time, BREAK) { "short break" } else { "" };
                out.push(e.detail(Detail::Duration(time)).error(error));
                (released, slot) = (Some(e.end), None);
            }
            Kind::Data => {
                if let Some(at) = released.take() {
                    let time = seconds(at, e.start);
                    out.push(Event::new(at, e.start, Kind::Sync).detail(Detail::Duration(time)).error_if(short(time, MARK), "short mark"));
                    let name = match e.value {
                        Some(0x00) => "Dimmer",
                        Some(0x17) => "Text",
                        Some(0xCC) => "RDM",
                        Some(0xCF) => "System information",
                        _ => "Alternate",
                    };
                    out.push(Event { kind: Kind::Command, ..e }.detail(Detail::Text(name)));
                    slot = Some(0);
                } else if let Some(n) = &mut slot {
                    // Without a break there is no telling which value a character is.
                    *n += 1;
                    let error = if *n > SLOTS && e.error.is_empty() { "more than 512 slots" } else { e.error };
                    out.push(e.detail(Detail::Slot(*n)).error(error));
                }
            }
            _ if released.is_some() || slot.is_some() => out.push(e),
            _ => {}
        }
    }
    Ok(())
}
