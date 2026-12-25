//! ARM Serial Wire Debug: line resets, requests, acknowledgements and data.
use super::*;

const CLK: usize = 0;
const DIO: usize = 1;
const TURN: usize = 0;
pub const SPEC: Spec = Spec {
    name: "SWD",
    aliases: &[],
    category: "Debug",
    pins: &[pin("SWCLK", 0), pin("SWDIO", 1)],
    params: &[choice("turnaround", 1, &[(1, "1 turn clock"), (2, "2 turn clocks"), (3, "3 turn clocks"), (4, "4 turn clocks")])],
    lanes: &[],
    decode,
};

const RESET_CLOCKS: usize = 50;
/// Sent low bit first after a line reset, this selects SWD on a port that also speaks JTAG.
const JTAG_TO_SWD: u64 = 0xE79E;

pub fn register(access_port: bool, read: bool, address: u8) -> &'static str {
    match (access_port, read, address) {
        (true, ..) => "",
        (_, true, 0x0) => "DPIDR",
        (_, false, 0x0) => "ABORT",
        (_, _, 0x4) => "CTRL/STAT",
        (_, true, 0x8) => "RESEND",
        (_, false, 0x8) => "SELECT",
        (_, true, _) => "RDBUFF",
        (_, false, _) => "TARGETSEL",
    }
}

/// Reads one bit per rising clock. A copy looks ahead.
#[derive(Clone, Copy)]
struct Clock<'a> {
    bus: &'a SampledBus,
    from: usize,
    /// The latest rising edge.
    at: usize,
}
impl Clock<'_> {
    fn next(&mut self) -> Option<bool> {
        self.at = self.bus.next_edge(CLK, self.from, true)?;
        self.from = self.at + 1;
        // The target may change the line on this very edge, so the bit is the level before it.
        Some(self.bus.high(DIO, self.at - 1))
    }
    fn skip(&mut self, clocks: u32) -> Option<()> {
        (0..clocks).try_for_each(|_| self.next().map(|_| ()))
    }
    /// Low bit first, with the edges of the first and last bit.
    fn word(&mut self, bits: u32) -> Option<(u64, usize, usize)> {
        let mut value = u64::from(self.next()?);
        let first = self.at;
        for n in 1..bits {
            value |= u64::from(self.next()?) << n;
        }
        Some((value, first, self.at))
    }
}

/// How a transfer left the line.
enum Transfer {
    Done,
    /// Not a transfer, or one after which the next request cannot be placed.
    Lost,
    CaptureEnded,
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let mut clock = Clock { bus, from: 1, at: 0 };
    // Without a reset or a complete transfer first, only a request that checks out in full counts.
    let mut synced = false;
    loop {
        let before = clock;
        let Some(bit) = clock.next() else { break };
        if !bit {
            continue;
        }
        let start = clock.at;
        let mut request = before;
        let header = request.word(8);
        // Stop bit low, park bit high.
        if let Some((header, ..)) = header.filter(|(h, ..)| h & 0xC0 == 0x80) {
            let mut events = Vec::with_capacity(3);
            let result = transfer(&mut request, header as u8, start, params[TURN], synced, &mut events);
            match result {
                Transfer::CaptureEnded if synced => {
                    events.into_iter().for_each(|e| out.push(e));
                    out.push(Event::new(request.at, bus.len() - 1, Kind::Partial).error("capture ended"));
                    return Ok(());
                }
                Transfer::Done => {
                    events.into_iter().for_each(|e| out.push(e));
                    clock = request;
                    synced = true;
                }
                _ => {
                    if synced {
                        events.into_iter().for_each(|e| out.push(e));
                        clock = request;
                    }
                    synced = false;
                }
            }
            continue;
        }
        let (mut ones, mut end, mut after) = (0, start, before);
        loop {
            let mut next = after;
            if next.next() != Some(true) {
                break;
            }
            ones += 1;
            end = next.at;
            after = next;
        }
        if ones >= RESET_CLOCKS {
            out.push(Event::new(start, end, Kind::Reset).detail(Detail::Text("line reset")));
            synced = true;
            clock = after;
            let mut select = after;
            if let Some((JTAG_TO_SWD, first, last)) = select.word(16) {
                out.push(Event::new(first, last, Kind::Sync).value(JTAG_TO_SWD, 16).detail(Detail::Text("JTAG to SWD")));
                clock = select;
            }
        } else if header.is_none() {
            if synced {
                out.push(Event::new(start, bus.len() - 1, Kind::Partial).error("capture ended"));
            }
            break;
        } else if synced {
            out.push(Event::new(start, end, Kind::Error).error("bad request"));
            synced = false;
        }
    }
    Ok(())
}

fn transfer(clock: &mut Clock, header: u8, start: usize, turn: u32, synced: bool, events: &mut Vec<Event>) -> Transfer {
    let (access_port, read) = (header & 2 != 0, header & 4 != 0);
    let address = (header >> 3 & 3) << 2;
    let good = (header >> 1 & 0xF).count_ones() % 2 == u32::from(header >> 5 & 1);
    let request = Event::new(start, clock.at, Kind::Request).value(header.into(), 8).detail(Detail::Swd { access_port, read, address });
    events.push(request.error_if(!good, "parity"));
    if !good {
        return Transfer::Lost;
    }
    let Some((ack, first, last)) = clock.skip(turn).and_then(|()| clock.word(3)) else { return Transfer::CaptureEnded };
    // No target drives the acknowledgement of a TARGETSEL write, but its data follows.
    let select = !access_port && !read && address == 0xC && ack == 7;
    let (name, error) = match ack {
        1 => ("OK", ""),
        2 => ("WAIT", "WAIT"),
        4 => ("FAULT", "FAULT"),
        7 if select => ("not driven", ""),
        7 => ("", "no response"),
        _ => ("", "invalid acknowledgement"),
    };
    let e = Event::new(first, last, Kind::Acknowledge).value(ack, 3).error(error);
    let e = e.text_if(ack == 1 || select, name);
    events.push(if select { e } else { e.ack(ack == 1) });
    if ack != 1 && !select {
        // The line turns back to the host, unless the record ends there.
        let _ = clock.skip(turn);
        return if matches!(ack, 2 | 4 | 7) && synced { Transfer::Done } else { Transfer::Lost };
    }
    if !read && clock.skip(turn).is_none() {
        return Transfer::CaptureEnded;
    }
    let Some((word, first, last)) = clock.word(33) else { return Transfer::CaptureEnded };
    let data = word & 0xFFFF_FFFF;
    let good = data.count_ones() % 2 == (word >> 32) as u32;
    events.push(Event::new(first, last, Kind::Data).value(data, 32).error_if(!good, "parity"));
    if read {
        let _ = clock.skip(turn);
    }
    if good || synced { Transfer::Done } else { Transfer::Lost }
}
