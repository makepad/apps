//! MDIO, the management bus of Ethernet PHYs, in clause 22 and clause 45 frames.
use super::*;

const MDC: usize = 0;
const MDIO: usize = 1;
const PREAMBLE: usize = 0;
pub const SPEC: Spec = Spec {
    name: "MDIO",
    aliases: &["SMI", "MIIM"],
    category: "Embedded",
    pins: &[pin("MDC", 0), pin("MDIO", 1)],
    params: &[choice("preamble", 32, &[(32, "Full preamble"), (1, "Short preamble")])],
    lanes: &[],
    decode,
};

fn register(number: u64) -> &'static str {
    match number {
        0 => "Control",
        1 => "Status",
        2 => "PHY ID 1",
        3 => "PHY ID 2",
        4 => "Advertisement",
        5 => "Partner ability",
        6 => "Expansion",
        9 => "1000BASE-T control",
        10 => "1000BASE-T status",
        13 => "MMD control",
        14 => "MMD data",
        15 => "Extended status",
        _ => "register",
    }
}
fn device(number: u64) -> &'static str {
    match number {
        1 => "PMA/PMD",
        2 => "WIS",
        3 => "PCS",
        4 => "PHY XS",
        5 => "DTE XS",
        6 => "TC",
        7 => "Auto-negotiation",
        30 | 31 => "Vendor",
        _ => "device",
    }
}

/// Reads one bit per rising clock, high bit first.
struct Clock<'a> {
    bus: &'a SampledBus,
    at: usize,
}
impl Clock<'_> {
    fn bit(&mut self) -> Option<bool> {
        self.at = self.bus.next_edge(MDC, self.at + 1, true)?;
        // The PHY changes the line on this very edge, so the bit is the level before it.
        Some(self.bus.high(MDIO, self.at - 1))
    }
    fn field(&mut self, bits: u8, kind: Kind) -> Option<Event> {
        let mut value = u64::from(self.bit()?);
        let first = self.at;
        for _ in 1..bits {
            value = value << 1 | u64::from(self.bit()?);
        }
        Some(Event::new(first, self.at, kind).value(value, bits))
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let mut clock = Clock { bus, at: 0 };
    let (mut ones, mut first) = (0, 0);
    while let Some(bit) = clock.bit() {
        if bit {
            if ones == 0 {
                first = clock.at;
            }
            ones += 1;
            continue;
        }
        if std::mem::take(&mut ones) < params[PREAMBLE] {
            continue;
        }
        let start = clock.at;
        out.push(Event::new(first, start - 1, Kind::Sync).detail(Detail::Text("preamble")));
        if frame(&mut clock, out).is_none() {
            out.push(Event::new(start, bus.len() - 1, Kind::Partial).error("capture ended"));
            break;
        }
    }
    // An unfinished frame is reported from its start, before the fields it did show.
    out.sort();
    Ok(())
}

/// The frame whose first start bit was just read. None when the record ends first.
fn frame(clock: &mut Clock, out: &mut DecodeResult) -> Option<()> {
    let start = clock.at;
    let clause_22 = clock.bit()?;
    let name = if clause_22 { "Clause 22" } else { "Clause 45" };
    out.push(Event::new(start, clock.at, Kind::Start).detail(Detail::Text(name)));
    let operation = clock.field(2, Kind::Command)?;
    let (name, read) = match (clause_22, operation.value) {
        (true, Some(2)) => ("read", true),
        (_, Some(1)) => ("write", false),
        (false, Some(0)) => ("address", false),
        (false, Some(3)) => ("read", true),
        (false, _) => ("post-read", true),
        _ => {
            out.push(operation.error("invalid operation"));
            return Some(());
        }
    };
    out.push(operation.detail(Detail::Text(name)));
    let phy = clock.field(5, Kind::Id)?;
    out.push(phy.detail(Detail::Text(if clause_22 { "PHY" } else { "port" })));
    let target = clock.field(5, Kind::Control)?;
    let number = target.value.unwrap_or(0);
    out.push(target.detail(Detail::Text(if clause_22 { register(number) } else { device(number) })));
    // The station drives a one and a zero. For a read it lets go, and the PHY pulls the second bit low.
    let turn = clock.field(2, Kind::Acknowledge)?;
    let answered = turn.value.is_some_and(|v| v & 1 == 0);
    out.push(if read {
        turn.ack(answered).error_if(!answered, "no response")
    } else {
        turn.error_if(turn.value != Some(2), "turnaround")
    });
    out.push(clock.field(16, Kind::Data)?);
    Some(())
}
