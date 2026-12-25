//! DHO front-panel MCU wire protocol documented in OOS v0.1.14 docs/protocols/frontpanel.md.
use super::{Request, SyncSender};
use makepad_widgets::SignalToUI;
use std::time::{Duration, Instant};

fn crc7(command: u8, data: u8) -> u8 {
    let mut crc = 0u8;
    for byte in [command, data] {
        for bit in (0..8).rev() {
            let feedback = ((crc >> 6) ^ (byte >> bit)) & 1;
            crc = ((crc << 1) & 0x7f) ^ if feedback == 1 { 0x09 } else { 0 };
        }
    }
    crc
}

fn key(code: u8) -> Option<(&'static str, i8)> {
    let knob = match code & 0xf0 {
        0x80 => "horizontal_offset", 0x90 => "vertical_offset",
        0xa0 => "multi2", 0xb0 => "multi1", 0xc0 => "time_div",
        0xd0 => "volts_div", 0xe0 => "trigger_level", _ => "",
    };
    if !knob.is_empty() {
        return Some((knob, match code & 0x0f { 10 => 1, 11 => -1, 12 => 0, _ => return None }));
    }
    let name = match code {
        0 => "release", 1 => "reference", 2 => "logic", 3 => "generator",
        4 => "horizontal_menu", 5 => "navigate", 6 => "forward", 7 => "play", 8 => "back",
        9 => "trigger_slope", 10 => "force", 11 => "clear", 12 => "run_stop", 13 => "auto",
        14 => "single", 15 => "measure", 16 => "cursor", 17 => "default", 18 => "analyse",
        19 => "touch_lock", 20 => "quick", 21 => "channel1", 22 => "channel2",
        23 => "channel3", 24 => "channel4", 25 => "math", 26 => "trigger_menu", 27 => "power",
        _ => return None,
    };
    Some((name, if code == 0 { 0 } else { 1 }))
}

fn decode(buf: &mut Vec<u8>, mut emit: impl FnMut(&'static str, i8)) {
    let mut pos = 0;
    while pos + 5 <= buf.len() {
        let p = &buf[pos..pos + 5];
        if p[0] != 0xfa || p[4] != 0xaf || crc7(p[1], p[2]) != p[3] {
            pos += 1;
            continue;
        }
        if !(p[1] == 6 && p[2] & 0x70 != 0) {
            if let Some((name, delta)) = key(p[2]) { emit(name, delta); }
        }
        pos += 5;
    }
    buf.drain(..pos);
}

const CHANNEL_KEYS: [&str; 4] = ["channel1", "channel2", "channel3", "channel4"];
const CHORD_WINDOW: Duration = Duration::from_millis(650);

// The MCU gives the channel number on press and one anonymous zero on release.
// Two distinct channel presses before that zero can be recognized as a chord.
// The timeout keeps a single key usable even if the release is lost.
#[derive(Default)]
struct PanelKeys {
    pending: Option<(usize, Instant)>,
    consumed: u8,
    last_button: Option<&'static str>,
}

impl PanelKeys {
    fn single(&mut self, emit: &mut impl FnMut(&'static str, i8)) {
        if let Some((first, _)) = self.pending.take() {
            self.consumed = 1 << first;
            emit(CHANNEL_KEYS[first], 1);
        }
    }

    fn event(&mut self, name: &'static str, delta: i8, now: Instant, emit: &mut impl FnMut(&'static str, i8)) {
        if self.pending.is_some_and(|(_, until)| now >= until) {
            self.single(emit);
        }
        if let Some(channel) = CHANNEL_KEYS.iter().position(|key| *key == name) {
            if let Some((first, _)) = self.pending {
                if channel != first {
                    self.pending = None;
                    self.consumed = (1 << first) | (1 << channel);
                    // Decimal digits preserve press order for the primary channel.
                    emit("channel_pair", ((first + 1) * 10 + channel + 1) as i8);
                }
            } else if self.consumed.count_ones() < 2 && self.consumed & (1 << channel) == 0 {
                self.pending = Some((channel, now + CHORD_WINDOW));
            }
            return;
        }
        self.single(emit); // Preserve ordering when a knob or another function follows CH.
        if name == "release" {
            self.consumed = 0;
            self.last_button = None;
        } else if !matches!(name, "horizontal_offset" | "vertical_offset" | "multi1" | "multi2" | "time_div" | "volts_div" | "trigger_level") {
            if self.last_button == Some(name) { return; }
            self.last_button = Some(name);
        }
        emit(name, delta);
    }
}

/// How long the panel's reader may sleep: for good, unless a held key waits for its chord.
#[cfg(any(makepad_os, test))]
fn sleep_ms(pending: Option<(usize, Instant)>, now: Instant) -> u32 {
    pending.map_or(u32::MAX, |(_, until)| {
        until.saturating_duration_since(now).as_nanos().div_ceil(1_000_000).min(u32::MAX as u128) as u32
    })
}

// A held single must resolve when the UART is silent. Poll only while one is
// pending; the ordinary reader otherwise sleeps in read() as before.
#[cfg(not(makepad_os))]
fn readable_until(file: &std::fs::File, until: Instant) -> std::io::Result<bool> {
    use std::{io, os::fd::AsRawFd};
    #[repr(C)]
    struct PollFd { fd: i32, events: i16, revents: i16 }
    #[cfg(target_os = "macos")]
    type Nfds = u32;
    #[cfg(not(target_os = "macos"))]
    type Nfds = usize;
    unsafe extern "C" { fn poll(fds: *mut PollFd, count: Nfds, timeout: i32) -> i32; }
    let mut fd = PollFd { fd: file.as_raw_fd(), events: 1, revents: 0 };
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() { return Ok(false); }
        let ms = remaining.as_nanos().div_ceil(1_000_000) as i32;
        let result = unsafe { poll(&mut fd, 1, ms) };
        if result >= 0 { return Ok(result > 0); }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted { return Err(error); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_channel_press_release_pairs_emit_one_press_each() {
        let mut buf = Vec::new();
        let mut events = Vec::new();
        for data in [0x15, 0, 0x16, 0, 0x17, 0, 0x18, 0, 0x15, 0] {
            for byte in [0xfa, 3, data, crc7(3, data), 0xaf] {
                buf.push(byte);
                decode(&mut buf, |key, delta| { if delta == 1 { events.push(key); } });
            }
        }
        assert_eq!(events, ["channel1", "channel2", "channel3", "channel4", "channel1"]);
    }

    struct Wire {
        start: Instant,
        bytes: Vec<u8>,
        keys: PanelKeys,
        events: Vec<(&'static str, i8)>,
    }

    impl Wire {
        fn new() -> Self {
            Self { start: Instant::now(), bytes: Vec::new(), keys: PanelKeys::default(), events: Vec::new() }
        }
        fn bytes(&mut self, ms: u64, packet: &[u8]) {
            let now = self.start + Duration::from_millis(ms);
            for byte in packet {
                self.bytes.push(*byte);
                decode(&mut self.bytes, |k, d| self.keys.event(k, d, now, &mut |k, d| self.events.push((k, d))));
            }
        }
        fn key(&mut self, ms: u64, cmd: u8, data: u8) {
            self.bytes(ms, &[0xfa, cmd, data, crc7(cmd, data), 0xaf]);
        }
    }

    #[test]
    fn overlapping_channel_presses_emit_one_ordered_pair_without_toggling_either() {
        let mut wire = Wire::new();
        // Fragmented realistic packets with different command bytes; independent CRC-7/MMC vectors.
        wire.bytes(0, &[0xfa, 2, 0x17, 0x30, 0xaf]); // CH3 down
        wire.bytes(12, &[0xfa, 2, 0x17, 0x30, 0xaf]); // same key reported again
        wire.bytes(18, &[0xfa, 2, 0x16, 0x7f, 0xaf]); // bad CRC
        wire.key(27, 6, 0x16); // irrelevant MCU motor report
        wire.bytes(42, &[0xfa, 5, 0x15, 0x13, 0xaf]); // CH1 down before either release
        wire.key(53, 3, 0x15);
        wire.key(60, 1, 0x18); // third key cannot change another channel
        wire.bytes(95, &[0xfa, 1, 0, 0x0b, 0xaf, 0xfa, 3, 0, 0x1d, 0xaf]);
        assert_eq!(wire.events, [("channel_pair", 31), ("release", 0), ("release", 0)]);
    }

    #[test]
    fn released_singles_and_expired_hold_toggle_each_channel_once() {
        let mut wire = Wire::new();
        wire.key(0, 2, 0x15);
        wire.key(18, 3, 0);
        wire.key(20, 3, 0x16);
        wire.key(45, 2, 0);
        wire.key(70, 4, 0x18);
        wire.key(800, 1, 0x18); // deadline elapsed, duplicate held key
        wire.key(845, 5, 0);
        assert_eq!(wire.events, [("channel1", 1), ("release", 0), ("channel2", 1), ("release", 0),
                                 ("channel4", 1), ("release", 0)]);
    }

    #[test]
    fn the_reader_sleeps_for_good_unless_a_held_key_waits_for_its_chord() {
        let mut wire = Wire::new();
        assert_eq!(sleep_ms(wire.keys.pending, wire.start), u32::MAX);
        wire.key(0, 2, 0x15);
        assert_eq!(sleep_ms(wire.keys.pending, wire.start), 650);
        assert_eq!(sleep_ms(wire.keys.pending, wire.start + Duration::from_micros(649_500)), 1, "never early");
        assert_eq!(sleep_ms(wire.keys.pending, wire.start + Duration::from_millis(700)), 0);
        wire.key(20, 3, 0);
        assert_eq!(sleep_ms(wire.keys.pending, wire.start), u32::MAX);
    }

    #[test]
    fn horizontal_menu_toggles_once_per_press_and_preserves_knob_and_trigger_menu() {
        let mut wire = Wire::new();
        wire.key(0, 4, 0x15);
        wire.key(30, 1, 0xda); // immediately resolve the CH key before the scale operation
        wire.bytes(45, &[0xfa, 4, 0x04, 0x08, 0xaf]);
        wire.key(50, 3, 0x04); // held
        wire.key(90, 1, 0);
        wire.key(150, 2, 0x04);
        wire.key(180, 1, 0);
        wire.bytes(210, &[0xfa, 3, 0x1a, 0x5e, 0xaf]);
        assert_eq!(wire.events, [("channel1", 1), ("volts_div", 1), ("horizontal_menu", 1),
                                 ("release", 0), ("horizontal_menu", 1), ("release", 0), ("trigger_menu", 1)]);
    }

    #[test]
    fn routine_keys_turns_and_pushes_follow_the_dho_data_byte() {
        let mut w = Wire::new();
        for (index, code) in [2, 5, 6, 7, 8, 11, 13, 16, 17, 19, 20, 25].into_iter().enumerate() {
            w.key(index as u64, 2, code); w.key(index as u64, 3, code); w.key(index as u64, 1, 0);
        }
        for code in [0x8c, 0x9c, 0xac, 0xbc, 0xcc, 0xdc, 0xec, 0xca, 0xca, 0xcb] { w.key(52, 3, code); }
        w.events.retain(|e| e.0 != "release");
        assert_eq!(w.events, [("logic",1),("navigate",1),("forward",1),("play",1),("back",1),("clear",1),
            ("auto",1),("cursor",1),("default",1),("touch_lock",1),("quick",1),("math",1),
            ("horizontal_offset",0),("vertical_offset",0),("multi2",0),("multi1",0),("time_div",0),("volts_div",0),
            ("trigger_level",0),("time_div",1),("time_div",1),("time_div",-1)]);
    }

    #[test]
    fn confirmed_single_slope_and_stop_are_visible_without_a_waveform() {
        use crate::capture::{Channel, TriggerSettings, TriggerSlope, TriggerSource, TriggerStatus, TriggerSweep};
        let armed = TriggerSettings {status: TriggerStatus::Waiting, sweep: TriggerSweep::Single,
            slope: TriggerSlope::Either, source: TriggerSource::Channel(Channel::Ch1), level_volts: 0.};
        let enabled = [true,false,true,false];
        assert_eq!(light_banks(enabled, Some(armed), None, true, true), [3, 0xd7, 0]);
        let stopped = TriggerSettings {status: TriggerStatus::Stopped, slope: TriggerSlope::Falling, ..armed};
        assert_eq!(light_banks(enabled, Some(stopped), Some(true), false, false), [0, 0x15, 2]);
        assert_eq!(light_banks(enabled, None, Some(true), false, false), [0, 0x14, 1]);
    }

}

#[cfg(makepad_os)]
extern "C" {
    fn __mkp_dho900_panel_read(out: *mut u8, cap: usize) -> isize;
    fn __mkp_dho900_panel_wait(timeout_ms: u32) -> i32;
    fn __mkp_dho900_panel_write(data: *const u8, len: usize) -> isize;
}

#[cfg(makepad_os)]
pub(super) fn start(send: SyncSender<Request>) {
    std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(80);
        let mut bytes = [0u8; 64];
        let mut keys = PanelKeys::default();
        let mut emit = |name, delta| {
            if name != "release" { eprintln!("DSO front panel: {name} {delta}"); }
            if send.send(Request::Panel { code: name, delta }).is_ok() { SignalToUI::set_ui_signal(); }
        };
        // Refused once another run of the app has the panel, and for good.
        while unsafe { __mkp_dho900_panel_wait(sleep_ms(keys.pending, Instant::now())) } >= 0 {
            let n = unsafe { __mkp_dho900_panel_read(bytes.as_mut_ptr(), bytes.len()) };
            if n > 0 {
                buf.extend_from_slice(&bytes[..(n as usize).min(bytes.len())]);
                decode(&mut buf, |name, delta| keys.event(name, delta, Instant::now(), &mut emit));
            } else if keys.pending.is_some_and(|(_, until)| Instant::now() >= until) {
                keys.single(&mut emit);
            }
        }
    });
}

#[cfg(not(makepad_os))]
pub(super) fn start(send: SyncSender<Request>) {
    let Some(port) = std::env::var_os("MAKEPAD_DSO_PANEL") else { return };
    std::thread::spawn(move || {
        use std::io::Read;
        let mut input = match std::fs::File::open(&port) {
            Ok(port) => port, Err(e) => { eprintln!("DSO front panel {port:?}: {e}"); return; }
        };
        let mut buf = Vec::with_capacity(80);
        let mut bytes = [0;64];
        let mut keys = PanelKeys::default();
        let mut emit = |name, delta| {
            if name != "release" { eprintln!("DSO front panel: {name} {delta}"); }
            if send.send(Request::Panel { code: name, delta }).is_ok() { SignalToUI::set_ui_signal(); }
        };
        loop {
            if let Some((_, until)) = keys.pending {
                match readable_until(&input, until) {
                    Ok(false) => { keys.single(&mut emit); continue; }
                    Ok(true) => {}
                    Err(e) => { eprintln!("DSO front panel poll: {e}"); break; }
                }
            }
            let n = match input.read(&mut bytes) {
                Ok(0) => break, Ok(n) => n, Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => { eprintln!("DSO front panel read: {e}"); break; }
            };
            buf.extend_from_slice(&bytes[..n]);
            decode(&mut buf, |name, delta| keys.event(name, delta, Instant::now(), &mut emit));
        }
        keys.single(&mut emit);
    });
}

// DHO924S hardware LED bit numbers from OOS hal::dho::panel (three banks,
// the least-significant bank first). A running Single sweep uses both
// SINGLE lamps together. A stopped sweep always uses the red STOP lamp.
#[cfg(any(target_os = "linux", test))]
fn light_banks(enabled: [bool; 4], trigger: Option<crate::capture::TriggerSettings>,
               fallback_running: Option<bool>, touch: bool, logic: bool) -> [u8; 3] {
    use crate::capture::{TriggerSlope, TriggerStatus, TriggerSweep};
    let mut banks = [u8::from(touch) | (u8::from(logic) << 1), 0, 0];
    for (i, on) in enabled.into_iter().enumerate() {
        if on { banks[1] |= 1 << (i + 2); }
    }
    if let Some(t) = trigger {
        banks[1] |= match t.slope { TriggerSlope::Rising => 2, TriggerSlope::Falling => 1, TriggerSlope::Either => 3 };
    }
    match trigger.map(|t| t.status != TriggerStatus::Stopped).or(fallback_running) {
        Some(true) if trigger.is_some_and(|t| t.sweep == TriggerSweep::Single) => banks[1] |= 0xc0,
        Some(true) => banks[2] = 1,
        Some(false) => banks[2] = 2,
        None => {}
    }
    banks
}

#[cfg(all(target_os = "linux", makepad_os))]
pub(super) fn update_lights(cx: &makepad_widgets::Cx) {
    use std::sync::Mutex;
    static PREV: Mutex<Option<[u8; 3]>> = Mutex::new(None);
    let Some(state) = cx.get_global_ref::<crate::Instrument>() else { return; };
    let snapshot = state.snapshot.as_deref();
    let banks = light_banks(snapshot.and_then(|s| s.channel_enabled).unwrap_or([false; 4]),
        snapshot.and_then(|s| s.trigger), snapshot.and_then(|s| s.frame.as_ref()).map(|f| f.running),
        state.touch_locked, state.logic_enabled().unwrap_or(false));
    let Ok(mut prev) = PREV.try_lock() else { return };
    if *prev == Some(banks) { return; }
    let mut bytes = [0u8; 15];
    let mut length = 0;
    for (i, data) in banks.into_iter().enumerate() {
        if prev.is_some_and(|p| p[i] == data) { continue; }
        let command = (i + 1) as u8;
        bytes[length..length + 5].copy_from_slice(&[0xfa, command, data, crc7(command, data), 0xaf]);
        length += 5;
    }
    if length > 0 && unsafe { __mkp_dho900_panel_write(bytes.as_ptr(), length) } > 0 {
        *prev = Some(banks);
    }
}

#[cfg(all(target_os = "linux", not(makepad_os)))]
pub(super) fn update_lights(cx: &makepad_widgets::Cx) {
    use std::{fs::{File, OpenOptions}, io::Write, os::unix::fs::OpenOptionsExt, sync::{Mutex, OnceLock}};

    struct Lights {
        port: File,
        previous: Option<[u8; 3]>,
    }
    static LIGHTS: OnceLock<Option<Mutex<Lights>>> = OnceLock::new();
    let Some(lights) = LIGHTS.get_or_init(|| {
        let path = std::env::var_os("MAKEPAD_DSO_LEDS")?;
        // Linux O_NOCTTY | O_NONBLOCK: panel writes must not stall a render turn.
        let port = match OpenOptions::new().write(true).custom_flags(0x100 | 0x800).open(path) {
            Ok(port) => port,
            Err(error) => { eprintln!("DSO front-panel lights: {error}"); return None; }
        };
        Some(Mutex::new(Lights { port, previous: None }))
    }) else { return };
    let Some(state) = cx.get_global_ref::<crate::Instrument>() else { return; };
    let snapshot = state.snapshot.as_deref();
    let banks = light_banks(snapshot.and_then(|s| s.channel_enabled).unwrap_or([false; 4]),
        snapshot.and_then(|s| s.trigger), snapshot.and_then(|s| s.frame.as_ref()).map(|f| f.running),
        state.touch_locked, state.logic_enabled().unwrap_or(false));
    let Ok(mut lights) = lights.try_lock() else { return };
    if lights.previous == Some(banks) { return; }
    let mut bytes = [0; 15];
    let mut length = 0;
    for (i, data) in banks.into_iter().enumerate() {
        if lights.previous.is_some_and(|previous| previous[i] == data) { continue; }
        let command = (i + 1) as u8;
        bytes[length..length + 5].copy_from_slice(&[0xfa, command, data, crc7(command, data), 0xaf]);
        length += 5;
    }
    if lights.port.write_all(&bytes[..length]).is_ok() { lights.previous = Some(banks); }
}
