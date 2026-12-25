//! Modbus RTU: UART characters in frames that a silence of 3.5 characters separates.
use super::*;

const SERIAL_BAUD: usize = 0;
const PARITY: usize = 1;
const STOPS: usize = 2;
const IDLE: usize = 3;
pub const SPEC: Spec = Spec {
    name: "Modbus RTU",
    aliases: &["Modbus"],
    category: "Serial",
    pins: &[pin("TX", 0), optional("RX", PinSource::Unassigned)],
    params: &[number("baud", 0, uart::RATES, (1, 10_000_000), "baud"), uart::PARITY_PARAM, uart::STOP_PARAM, uart::IDLE_PARAM],
    lanes: &["TX", "RX"],
    decode,
};

fn function(code: u8) -> &'static str {
    match code {
        0x01 => "Read coils",
        0x02 => "Read discrete inputs",
        0x03 => "Read holding registers",
        0x04 => "Read input registers",
        0x05 => "Write single coil",
        0x06 => "Write single register",
        0x07 => "Read exception status",
        0x08 => "Diagnostics",
        0x0B => "Get event counter",
        0x0C => "Get event log",
        0x0F => "Write multiple coils",
        0x10 => "Write multiple registers",
        0x11 => "Report server ID",
        0x16 => "Mask write register",
        0x17 => "Read/write registers",
        0x2B => "Encapsulated transport",
        _ => "function",
    }
}
fn exception(code: u8) -> &'static str {
    match code {
        1 => "illegal function",
        2 => "illegal data address",
        3 => "illegal data value",
        4 => "device failure",
        5 => "acknowledge",
        6 => "device busy",
        8 => "memory parity error",
        10 => "gateway path unavailable",
        11 => "gateway target silent",
        _ => "exception",
    }
}

/// A payload as named fields of one or two bytes, then items of equal size.
type Layout = (&'static [(usize, &'static str)], usize);
fn layout(code: u8, payload: &[u8], response: bool) -> Layout {
    match code {
        0x01..=0x04 if response => (&[(1, "byte count")], if code >= 3 { 2 } else { 1 }),
        0x01..=0x04 => (&[(2, "start address"), (2, "quantity")], 1),
        0x05 | 0x06 => (&[(2, "address"), (2, "value")], 1),
        0x0F | 0x10 if payload.len() > 4 => (&[(2, "start address"), (2, "quantity"), (1, "byte count")], if code == 0x10 { 2 } else { 1 }),
        0x0F | 0x10 => (&[(2, "start address"), (2, "quantity")], 1),
        _ => (&[], 1),
    }
}

struct Line<'a> {
    out: &'a mut DecodeResult,
    lane: u8,
    frame: Vec<Event>,
    /// The device and function of the read request that a response may follow.
    asked: Option<(u8, u8)>,
}
impl Line<'_> {
    fn field(&self, bytes: &[Event], kind: Kind, value: u64) -> Event {
        let error = bytes.iter().map(|b| b.error).find(|e| !e.is_empty()).unwrap_or("");
        Event::new(bytes[0].start, bytes[bytes.len() - 1].end, kind).value(value, 8 * bytes.len() as u8).lane(self.lane).error(error)
    }
    /// `cut` says why the record may not hold the whole frame, if so.
    fn finish(&mut self, cut: Option<&'static str>) {
        let frame = std::mem::take(&mut self.frame);
        if frame.is_empty() {
            return;
        }
        let bytes: Vec<u8> = frame.iter().map(|e| e.value.unwrap_or(0) as u8).collect();
        let whole = Event::new(frame[0].start, frame[frame.len() - 1].end, Kind::Partial).lane(self.lane);
        if bytes.len() < 4 {
            return self.out.push(whole.error(cut.unwrap_or("short frame")));
        }
        let (body, crc) = bytes.split_at(bytes.len() - 2);
        let sent = u16::from_le_bytes([crc[0], crc[1]]);
        let good = body.iter().fold(0xFFFF, |c, b| crc16_reflected(c, *b)) == sent;
        if let Some(cut) = cut.filter(|_| !good) {
            return self.out.push(whole.error(cut));
        }
        let (device, code, payload) = (body[0], body[1], &body[2..]);
        let e = self.field(&frame[..1], Kind::Id, device.into());
        self.out.push(e.text_if(device == 0, "broadcast"));
        let failed = code & 0x80 != 0;
        let e = self.field(&frame[1..2], Kind::Command, code.into()).detail(Detail::Text(function(code & 0x7F)));
        self.out.push(e.error_if(failed, "exception"));
        // Three bytes of coils after their count look like a request. The order of frames tells.
        let counted = payload.first().is_some_and(|n| usize::from(*n) + 1 == payload.len());
        let response = counted && (payload.len() != 4 || self.asked == Some((device, code)));
        self.asked = (!response).then_some((device, code));
        let (fields, item) = if failed { (&[][..], 1) } else { layout(code, payload, response) };
        let mut fields = fields.iter();
        let mut at = 0;
        while at < payload.len() {
            let (size, name) = fields.next().map_or((item, ""), |f| *f);
            let size = size.min(payload.len() - at);
            let value = payload[at..at + size].iter().fold(0, |v, b| v << 8 | u64::from(*b));
            let e = self.field(&frame[2 + at..2 + at + size], if name.is_empty() { Kind::Data } else { Kind::Control }, value);
            self.out.push(e.text_if(!name.is_empty(), name).text_if(failed, exception(payload[at])));
            at += size;
        }
        let e = self.field(&frame[bytes.len() - 2..], Kind::Crc, sent.into());
        self.out.push(e.error_if(!good, "CRC-16"));
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    // The settings of `uart::SPEC`, with the eight data bits that RTU always has.
    let serial = [params[SERIAL_BAUD], 8, params[PARITY], params[STOPS], params[IDLE], 0];
    let lines = uart::lines(bus);
    let Some(period) = uart::bit_period(bus, &lines, &serial, out)? else { return Ok(()) };
    let character = 9. + f64::from(u8::from(params[PARITY] != 0)) + f64::from(params[STOPS]) / 2.;
    // A character is seen until the middle of its last stop bit. One more half bit allows for clocks.
    let silence = ((3.5 * character - 1.) * period + 0.5 * period) as usize;
    let lanes = lines.into_iter().map(|pin| {
        let mut lane = DecodeResult::default();
        let mut line = Line { out: &mut lane, lane: pin as u8, frame: Vec::new(), asked: None };
        let mut last = 0;
        // A record that begins inside a frame shows no silence before it.
        let mut cut = Some("capture began inside");
        for e in uart::characters(bus, pin, serial, period) {
            if e.start - last >= silence {
                line.finish(cut);
                cut = None;
            }
            last = e.end;
            if e.kind == Kind::Data {
                line.frame.push(e);
            } else {
                line.finish(cut.or((e.kind == Kind::Partial).then_some("capture ended")));
                line.out.push(e);
            }
        }
        line.finish(cut.or((bus.len() - last < silence).then_some("capture ended")));
        lane
    });
    out.merge(lanes.collect::<Vec<_>>());
    Ok(())
}
