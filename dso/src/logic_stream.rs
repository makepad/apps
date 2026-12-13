//! Negotiated DSO4 logic record. Analog acquisitions continue as unchanged DSO3 records.
use crate::capture::{LogicSnapshot, LogicTrace, MAX_LOGIC_WORDS};
use std::{io::{self, Read, Write}, sync::Arc};

const HEADER: usize = 64;
const MAX_STATUS: usize = 512;
fn invalid() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "Invalid DSO4 digital acquisition") }
#[cfg_attr(makepad_os, allow(dead_code))]
fn wire(v: Option<bool>) -> u8 { match v { None => 0, Some(false) => 1, Some(true) => 2 } }
fn flag(v: u8) -> io::Result<Option<bool>> { match v { 0 => Ok(None), 1 => Ok(Some(false)), 2 => Ok(Some(true)), _ => Err(invalid()) } }

#[cfg_attr(makepad_os, allow(dead_code))]
pub(super) fn write(out: &mut impl Write, s: &LogicSnapshot) -> io::Result<()> {
    let count = s.trace.as_ref().map_or(0, |t| t.words.len());
    if count > MAX_LOGIC_WORDS { return Err(invalid()); }
    // Diagnostic text may contain an OS message; truncate only at a UTF-8 boundary.
    let message = &s.status[..s.status.floor_char_boundary(s.status.len().min(MAX_STATUS))];
    let mut h = [0u8; HEADER];
    h[..4].copy_from_slice(b"DSO4");
    h[4..8].copy_from_slice(&((HEADER+message.len()+count*2) as u32).to_le_bytes());
    if let Some(trace) = &s.trace {
        h[8..16].copy_from_slice(&trace.hardware_frames.to_le_bytes());
        h[24..32].copy_from_slice(&trace.x_increment.to_le_bytes());
        h[32..40].copy_from_slice(&trace.x_origin.to_le_bytes());
    }
    h[16..20].copy_from_slice(&(count as u32).to_le_bytes());
    h[20..22].copy_from_slice(&s.lines.to_le_bytes());
    h[22] = wire(s.enabled); h[23] = wire(s.probe);
    if let Some([a,b]) = s.thresholds {
        h[40..48].copy_from_slice(&a.to_le_bytes()); h[48..56].copy_from_slice(&b.to_le_bytes());
        h[58] = 1;
    }
    h[56..58].copy_from_slice(&(message.len() as u16).to_le_bytes());
    out.write_all(&h)?; out.write_all(message.as_bytes())?;
    if let Some(trace) = &s.trace {
        let mut bytes = [0; 16*1024];
        for part in trace.words.chunks(bytes.len()/2) {
            for (&word, pair) in part.iter().zip(bytes.chunks_exact_mut(2)) { pair.copy_from_slice(&word.to_le_bytes()); }
            out.write_all(&bytes[..part.len()*2])?;
        }
    }
    Ok(())
}

// Caller consumed the four-byte magic.
pub(crate) fn read(r: &mut impl Read) -> io::Result<LogicSnapshot> {
    let mut h = [0; HEADER]; r.read_exact(&mut h[4..])?;
    let u32at = |i| u32::from_le_bytes(h[i..i+4].try_into().unwrap()) as usize;
    let u64at = |i| u64::from_le_bytes(h[i..i+8].try_into().unwrap());
    let f64at = |i| f64::from_bits(u64at(i));
    let count = u32at(16);
    let msg_len = u16::from_le_bytes(h[56..58].try_into().unwrap()) as usize;
    if count > MAX_LOGIC_WORDS || msg_len > MAX_STATUS || u32at(4) != HEADER + count*2 + msg_len ||
       h[58] > 1 || h[59..].iter().any(|&v| v != 0) { return Err(invalid()); }
    let enabled = flag(h[22])?; let probe = flag(h[23])?;
    let lines = u16::from_le_bytes(h[20..22].try_into().unwrap());
    let thresholds = (h[58] == 1).then(|| [f64at(40), f64at(48)]);
    if thresholds.is_some_and(|v| v.iter().any(|x| !(-15.0..=15.0).contains(x))) { return Err(invalid()); }
    let mut message = vec![0;msg_len]; r.read_exact(&mut message)?;
    let status = String::from_utf8(message).map_err(|_| invalid())?;
    let trace = if count == 0 { None } else {
        let x_increment = f64at(24); let x_origin = f64at(32);
        if enabled != Some(true) || probe == Some(false) || !(x_increment > 0.0 && x_increment.is_finite() && x_origin.is_finite()) { return Err(invalid()); }
        let mut words = Vec::with_capacity(count);
        let mut bytes = [0;16*1024];
        while words.len() < count {
            let n = (count - words.len()).min(bytes.len()/2)*2;
            r.read_exact(&mut bytes[..n])?;
            words.extend(bytes[..n].chunks_exact(2).map(|p| u16::from_le_bytes([p[0],p[1]])));
        }
        Some(Arc::new(LogicTrace { hardware_frames: u64at(8), words, x_origin, x_increment }))
    };
    Ok(LogicSnapshot { enabled, probe, lines, thresholds, status, trace })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digital_dump_preserves_times_signed_thresholds_high_bits_and_rejects_length_corruption() {
        let snapshot = LogicSnapshot { enabled: Some(true), probe: Some(true), lines: 0xc003,
            thresholds: Some([-1.8, 3.3]), status: "Acquired".into(),
            trace: Some(Arc::new(LogicTrace { words: vec![0, 1, 0x8000, 0xffff], hardware_frames: 981, x_increment: 2e-8, x_origin: -4e-8 })) };
        let mut packet = Vec::new(); write(&mut packet, &snapshot).unwrap();
        assert_eq!(&packet[0..4], b"DSO4");
        let readback = read(&mut &packet[4..]).unwrap();
        assert_eq!((readback.probe, readback.lines, readback.thresholds), (Some(true), 0xc003, Some([-1.8,3.3])));
        let t = readback.trace.unwrap(); assert_eq!(t.words, [0,1,32768,65535]);
        assert_eq!((t.hardware_frames, t.x_increment,t.x_origin), (981,2e-8,-4e-8));
        assert!(read(&mut &packet[4..packet.len()-1]).is_err());
        packet[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&mut &packet[4..]).is_err());
        packet.clear(); write(&mut packet, &LogicSnapshot::default()).unwrap();
        let waiting = read(&mut &packet[4..]).unwrap();
        assert!(waiting.enabled.is_none() && waiting.probe.is_none() && waiting.thresholds.is_none() && waiting.trace.is_none());
    }
}
