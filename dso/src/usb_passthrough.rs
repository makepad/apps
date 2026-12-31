//! USB passthrough: a device on the front port, forwarded to the host on the rear one. Which
//! device goes, the log of what crosses, and the packets that trigger the scope. No drawing.
#![forbid(unsafe_code)]
use crate::{
    capture::{Frame, LogicTrace},
    host::Instant,
    usb_decode::{class_name, endpoint, list, Decoded, Decoder, Kind},
    usb_sync::{ns_at, now_ns, Stamps, TriggerClock, Window},
    Instrument,
};
use makepad_os_dwc3_gadget::{
    gadget::Error,
    port::{FrontDeviceInfo, GadgetLink, PassthroughLink, PortStatus, Protection, EBUSY, ENODEV},
    telemetry::{BusEventV2, Counters, Direction, TriggerRule, TriggerStatus, FLAG_PASSTHROUGH, FLAG_TRIGGER_MATCH},
};
use std::{
    collections::{BTreeSet, VecDeque},
    fmt::{self, Display},
    sync::Arc,
    time::Duration,
};

pub struct Packet {
    pub event: BusEventV2,
    pub kind: Kind,
    pub decoded: Decoded,
}
impl Packet {
    pub fn triggered(&self) -> bool {
        self.event.flags & FLAG_TRIGGER_MATCH != 0
    }
}

/// What the log shows; `None` is everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub kind: Option<Kind>,
    pub endpoint: Option<u8>,
}
impl Filter {
    pub fn takes(&self, p: &Packet) -> bool {
        self.kind.is_none_or(|k| k == p.kind) && self.endpoint.is_none_or(|ep| p.kind != Kind::Bus && ep == endpoint(&p.event))
    }
}

/// Which packets trigger the scope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsbTrigger {
    #[default]
    Off,
    Setup,
    Out,
    In,
    Stall,
    Custom,
}
impl UsbTrigger {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Setup => "Any SETUP",
            Self::Out => "Any OUT",
            Self::In => "Any IN",
            Self::Stall => "STALL",
            Self::Custom => "Custom",
        }
    }
}
/// The packet of a custom trigger: its endpoint, and one byte of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Custom {
    pub endpoint: Option<u8>,
    pub offset: u16,
    pub byte: Option<u8>,
}
pub fn trigger_rule(trigger: UsbTrigger, custom: Custom) -> TriggerRule {
    let any = TriggerRule { enabled: true, dir_mask: 0b111, ep_filter: TriggerRule::ANY_EP, ..Default::default() };
    // A STALL passes every direction. It carries no data, so asking for one byte, whatever its
    // value, leaves it out. Zero-length packets go with it.
    let some = |dir: Direction| TriggerRule { dir_mask: 1 << dir as u8, match_len: 1, ..any };
    match trigger {
        UsbTrigger::Off => TriggerRule::default(),
        UsbTrigger::Setup => some(Direction::Setup),
        UsbTrigger::Out => some(Direction::Out),
        UsbTrigger::In => some(Direction::In),
        UsbTrigger::Stall => TriggerRule { only_stall: true, ..any },
        UsbTrigger::Custom => {
            let mut rule = TriggerRule { ep_filter: custom.endpoint.unwrap_or(TriggerRule::ANY_EP), match_offset: custom.offset, ..any };
            if let Some(byte) = custom.byte {
                rule.match_len = 1;
                (rule.match_bytes[0], rule.match_mask[0]) = (byte, 0xff);
            }
            rule
        }
    }
}

/// Why the system keeps a device for itself, as its badge says it.
pub fn protection(p: Protection) -> Option<&'static str> {
    match p {
        Protection::None => None,
        Protection::Wifi => Some("Wi-Fi · Protected"),
        Protection::OsStore => Some("OS Store · Protected"),
        Protection::UplinkNet => Some("Ethernet · Protected"),
        Protection::Hub => Some("Hub · Protected"),
    }
}
/// `Front P1 · Hub P2`: the port, then the port of each hub on the way.
pub fn route(d: &FrontDeviceInfo) -> impl Display + '_ {
    fmt::from_fn(|f| {
        write!(f, "Front P{}", d.root_port)?;
        (0..u32::from(d.depth.min(5))).try_for_each(|i| write!(f, " · Hub P{}", d.route >> (4 * i) & 15))
    })
}
pub fn speed(d: &FrontDeviceInfo) -> &'static str {
    ["?", "FS 12M", "LS 1.5M", "HS 480M", "SS 5G", "SS 10G"].get(usize::from(d.speed)).copied().unwrap_or("?")
}
/// What the device is for. The drivers bound to a composite one say more than its class.
pub fn classes(d: &FrontDeviceInfo) -> impl Display + '_ {
    use makepad_os_core::abi::*;
    let bound = [
        (USB_BOUND_HID, "HID"), (USB_BOUND_MSC, "Storage"), (USB_BOUND_AUDIO, "Audio"), (USB_BOUND_MIDI, "MIDI"),
        (USB_BOUND_VIDEO, "Video"), (USB_BOUND_SERIAL, "Serial"), (USB_BOUND_NET, "Network"),
    ].into_iter().filter(|b| d.bound & b.0 != 0).map(|b| b.1);
    list(bound, ", ", class_name(d.class, d.subclass))
}

/// The device asked for, and how far it got.
struct Forward {
    dev_id: u32,
    since: Instant,
    /// The port confirmed it.
    active: bool,
    /// The error the port still showed from before.
    old_error: Option<Error>,
    base: Counters,
}

pub struct Passthrough {
    /// The mode is on.
    pub active: bool,
    /// The port can forward; false on a system image from before it.
    pub able: bool,
    simulated: bool,
    pub devices: Vec<FrontDeviceInfo>,
    listed: Option<Instant>,
    forward: Option<Forward>,
    /// The forwarded device left the front port.
    pub unplugged: bool,
    /// The devices already seen, while the next one plugged in is to be forwarded.
    auto: Option<BTreeSet<u32>>,
    pub note: String,

    pub log: VecDeque<Packet>,
    /// The newest event read, once there is one.
    seen: Option<u32>,
    pub lost: u32,
    pub stalls: u32,
    pub paused: bool,
    pub filter: Filter,
    pub endpoints: BTreeSet<u8>,
    decoder: Decoder,
    /// The storage of the events read last.
    events: Vec<BusEventV2>,
    pub selected: Option<u32>,
    /// The log is to bring the selected packet into view.
    pub reveal: bool,

    /// Packets on the scope's time axis.
    pub sync: bool,
    pub trigger: UsbTrigger,
    pub custom: Custom,
    pub trigger_status: TriggerStatus,
    stamps: Stamps,
    /// The last frame's number.
    newest: u64,
    /// The newest match of a simulated trigger.
    matched: Option<TriggerClock>,
    /// The record that selecting a packet brought back.
    pinned: Option<u64>,
    /// The newest logic captures, and the one that has the selected packet.
    logic: VecDeque<Arc<LogicTrace>>,
    held_logic: Option<Arc<LogicTrace>>,
    /// Counts what the panel and the log show.
    pub revision: u64,
}
impl Default for Passthrough {
    fn default() -> Self {
        Self {
            active: false, able: true, simulated: false, devices: Vec::new(), listed: None, forward: None, unplugged: false,
            auto: None, note: String::new(), log: VecDeque::new(), seen: None, lost: 0, stalls: 0, paused: false,
            filter: Filter::default(), endpoints: BTreeSet::new(), decoder: Decoder::default(), events: Vec::new(), selected: None, reveal: false,
            sync: true, trigger: UsbTrigger::Off, custom: Custom::default(), trigger_status: Default::default(),
            stamps: Stamps::default(), newest: 0, matched: None, pinned: None, logic: VecDeque::new(), held_logic: None, revision: 0,
        }
    }
}
impl Passthrough {
    const PACKETS: usize = 4096;
    /// The logic captures kept to go back to, in samples; the newest one always is.
    const LOGIC_WORDS: usize = 8 << 20;
    const LIST_EVERY: Duration = Duration::from_millis(250);
    /// An error the port still shows after this long is about the new request.
    const OLD_ERROR: Duration = Duration::from_millis(500);

    pub fn enter(&mut self, able: bool, simulated: bool, sequence: u32) {
        (self.active, self.able, self.simulated) = (true, able, simulated);
        // What the other modes did is not missing from this log.
        self.seen = Some(sequence);
        self.listed = None;
        self.revision += 1;
    }
    /// Give the device back and let the scope's own trigger work alone.
    pub fn leave(&mut self, port: &mut dyn GadgetLink) {
        if !self.active {
            return;
        }
        self.stop(port);
        self.set_trigger(port, UsbTrigger::Off);
        self.auto = None;
        self.active = false;
    }
    /// The device that is forwarded or about to be.
    pub fn forwarding(&self) -> Option<u32> {
        self.forward.as_ref().map(|f| f.dev_id)
    }
    pub fn auto(&self) -> bool {
        self.auto.is_some()
    }
    pub fn set_auto(&mut self, on: bool) {
        // Everything plugged in now stays where it is.
        self.auto = on.then(|| self.devices.iter().map(|d| d.dev_id).collect());
        self.listed = None;
        self.revision += 1;
    }
    /// Bytes and packets since the forwarding began.
    pub fn counters(&self, status: &PortStatus) -> Counters {
        let (now, base) = (status.counters, self.forward.as_ref().map(|f| f.base).unwrap_or_default());
        Counters {
            tx_bytes: now.tx_bytes.saturating_sub(base.tx_bytes),
            rx_bytes: now.rx_bytes.saturating_sub(base.rx_bytes),
            tx_packets: now.tx_packets.wrapping_sub(base.tx_packets),
            rx_packets: now.rx_packets.wrapping_sub(base.rx_packets),
            setup_count: now.setup_count.wrapping_sub(base.setup_count),
        }
    }

    /// Forward a device, or stop when it is the one that goes. False when it is refused.
    pub fn toggle(&mut self, port: &mut dyn GadgetLink, status: &PortStatus, dev_id: u32) -> bool {
        if self.forwarding() == Some(dev_id) {
            self.stop(port);
            return true;
        }
        self.revision += 1;
        let Some(device) = self.devices.iter().find(|d| d.dev_id == dev_id) else { return false };
        if let Some(why) = protection(device.protected) {
            self.note = format!("{} stays with the scope: {why}", device.name());
            return false;
        }
        let answer = port.forward(dev_id);
        if answer != 0 {
            self.note = match answer {
                EBUSY => "The system protects this device".into(),
                ENODEV => "The device is gone".into(),
                code => format!("The port refused the device ({code})"),
            };
            self.listed = None;
            return false;
        }
        self.note.clear();
        self.unplugged = false;
        self.stalls = 0;
        self.endpoints.clear();
        self.filter.endpoint = None;
        self.forward = Some(Forward { dev_id, since: Instant::now(), active: false, old_error: status.error, base: status.counters });
        true
    }
    pub fn stop(&mut self, port: &mut dyn GadgetLink) {
        if self.forward.take().is_some() {
            port.stop_forwarding();
            self.listed = None;
        }
        self.unplugged = false;
        self.revision += 1;
    }

    /// Once per frame while the mode is on.
    pub fn service(&mut self, port: &mut dyn GadgetLink, status: &PortStatus, now: Instant) {
        if !self.active || !self.able {
            return;
        }
        self.follow(status);
        if self.listed.is_none_or(|at| now.saturating_duration_since(at) >= Self::LIST_EVERY) {
            self.listed = Some(now);
            let devices = port.front_devices();
            if devices != self.devices {
                self.devices = devices;
                self.revision += 1;
            }
            if let Some(dev_id) = self.next_plugged() {
                self.toggle(port, status, dev_id);
            }
        }
        if !self.paused && self.seen != Some(status.sequence) {
            let mut events = std::mem::take(&mut self.events);
            events.clear();
            port.timed_events(self.seen.unwrap_or(0), &mut events);
            self.record(&events);
            self.events = events;
        }
        if self.trigger != UsbTrigger::Off {
            if let Some(t) = port.trigger() {
                if t.seq != self.trigger_status.seq && self.simulated {
                    self.matched = TriggerClock::new(now_ns(), t.ns);
                }
                self.trigger_status = t;
            }
        }
    }
    /// What the port made of the request.
    fn follow(&mut self, status: &PortStatus) {
        let Some(f) = &mut self.forward else { return };
        if status.passthrough == f.dev_id {
            if !std::mem::replace(&mut f.active, true) {
                self.revision += 1;
            }
            return;
        }
        let failed = status.error.filter(|e| f.old_error != Some(*e) || f.since.elapsed() > Self::OLD_ERROR);
        if f.active || failed.is_some() {
            self.unplugged = f.active && status.error.is_none();
            self.note = match failed {
                Some(Error::Busy) => "The device is in use and could not be taken".into(),
                Some(e) => format!("Forwarding ended: {e:?}"),
                None => "The front device was unplugged".into(),
            };
            (self.forward, self.listed) = (None, None);
            self.revision += 1;
        }
    }
    /// The first device plugged in since the last look that may go, if none goes now.
    fn next_plugged(&mut self) -> Option<u32> {
        let known = self.auto.as_mut()?;
        known.retain(|id| self.devices.iter().any(|d| d.dev_id == *id));
        // A device that came while another went, or that is protected, counts as seen too.
        let new: Vec<_> = self.devices.iter().filter(|d| known.insert(d.dev_id)).collect();
        new.into_iter().find(|d| d.protected == Protection::None && self.forward.is_none()).map(|d| d.dev_id)
    }
    fn record(&mut self, events: &[BusEventV2]) {
        for &event in events {
            let missed = self.seen.map_or(0, |seen| event.seq.wrapping_sub(seen).wrapping_sub(1));
            self.seen = Some(event.seq);
            if missed != 0 {
                self.lost = self.lost.saturating_add(missed);
                self.decoder.gap();
            }
            if event.flags & FLAG_PASSTHROUGH == 0 {
                continue;
            }
            // The oldest packet of a full log leaves its storage to this one.
            let oldest = if self.log.len() == Self::PACKETS { self.log.pop_front() } else { None };
            let mut decoded = oldest.map_or_else(Decoded::default, |p| p.decoded);
            self.decoder.decode(&event, &mut decoded);
            let packet = Packet { decoded, kind: Kind::of(&event), event };
            if packet.kind == Kind::Stall {
                self.stalls += 1;
            }
            if packet.kind != Kind::Bus {
                self.endpoints.insert(endpoint(&event));
            }
            self.log.push_back(packet);
            self.revision += 1;
        }
    }

    pub fn clear(&mut self) {
        self.log.clear();
        (self.lost, self.stalls, self.selected) = (0, 0, None);
        self.revision += 1;
    }
    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.reveal = self.selected.is_some();
        self.revision += 1;
    }
    /// The endpoint after `now` among those seen, then any.
    pub fn next_endpoint(&self, now: Option<u8>) -> Option<u8> {
        self.endpoints.iter().copied().find(|&ep| now.is_none_or(|now| ep > now))
    }
    pub fn packet(&self, seq: u32) -> Option<&Packet> {
        let first = self.log.front()?.event.seq;
        // Other modes' events leave holes, so the place is searched for.
        let at = self.log.partition_point(|p| p.event.seq.wrapping_sub(first) < seq.wrapping_sub(first));
        self.log.get(at).filter(|p| p.event.seq == seq)
    }
    pub fn selection(&self) -> Option<&Packet> {
        self.packet(self.selected?)
    }

    pub fn set_trigger(&mut self, port: &mut dyn GadgetLink, trigger: UsbTrigger) {
        self.trigger = trigger;
        self.matched = None;
        self.revision += 1;
        if !self.able {
            return;
        }
        let armed = trigger != UsbTrigger::Off;
        let mut answer = port.set_trigger(trigger_rule(trigger, self.custom));
        // Matches from before are not of this rule.
        self.trigger_status = port.trigger().unwrap_or_default();
        if !self.simulated && answer == 0 {
            answer = i64::from(crate::capture::set_usb_trigger(armed));
        }
        if armed && answer != 0 {
            self.note = format!("The scope cannot trigger on USB packets ({answer})");
        }
    }
    /// Note when a capture came in. A frame of the scope's own hardware has its trigger time;
    /// for a simulated port the capture's arrival stands for it, or the packet it waited for.
    pub fn observe(&mut self, frame: &Frame) {
        // The numbers start again with a new source.
        if frame.hardware_frames < self.newest {
            self.stamps.clear();
            self.logic.clear();
        }
        self.newest = frame.hardware_frames;
        self.stamp(frame.hardware_frames, frame.received_at);
    }
    pub fn observe_logic(&mut self, trace: &Arc<LogicTrace>) {
        if !self.active || self.logic.back().is_some_and(|t| t.hardware_frames == trace.hardware_frames) {
            return;
        }
        self.stamp(trace.hardware_frames, Instant::now());
        self.logic.push_back(trace.clone());
        let mut words: usize = self.logic.iter().map(|t| t.words.len()).sum();
        while words > Self::LOGIC_WORDS && self.logic.len() > 1 {
            words -= self.logic.pop_front().map_or(0, |t| t.words.len());
        }
    }
    /// The logic capture of a record, or else the newest with a packet between its ends.
    fn logic_with(&self, record: Option<u64>, ns: u64) -> Option<Arc<LogicTrace>> {
        let has = |t: &LogicTrace| self.stamps.get(t.hardware_frames)
            .is_some_and(|c| Window { from: t.x_origin, span: t.words.len() as f64 * t.x_increment }.contains(c.time_of(ns)));
        self.logic.iter().find(|t| Some(t.hardware_frames) == record).or_else(|| self.logic.iter().rev().find(|t| has(t))).cloned()
    }
    fn stamp(&mut self, capture: u64, at: Instant) {
        if self.active && self.simulated {
            let matched = self.matched;
            self.stamps.note(capture, || matched.unwrap_or_else(|| TriggerClock { trigger_ns: ns_at(at), usb_ns: None }));
        }
    }
    pub fn clock_of(&self, frame: &Frame) -> Option<TriggerClock> {
        if self.simulated { self.stamps.get(frame.hardware_frames) } else { frame.trigger_clock }
    }
}

/// One packet on the scope's time axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub seq: u32,
    /// Seconds from the trigger.
    pub t: f64,
    pub kind: Kind,
    pub endpoint: u8,
}
/// What the synced strip of a pane shows.
pub struct Strip {
    pub window: Window,
    pub marks: Vec<Mark>,
    pub selected: Option<Mark>,
    pub skew: Option<f64>,
    pub armed: bool,
    pub simulated: bool,
    /// The capture has no time to place packets by.
    pub undated: bool,
}
impl Passthrough {
    /// The strip takes the storage of `marks`, which stays there when there is no strip.
    pub fn strip(&self, clock: Option<TriggerClock>, window: Window, marks: &mut Vec<Mark>) -> Option<Strip> {
        if !self.sync || !self.active && self.log.is_empty() {
            return None;
        }
        let mark = |clock: TriggerClock, p: &Packet| Mark { seq: p.event.seq, t: clock.time_of(p.event.t_ns), kind: p.kind, endpoint: endpoint(&p.event) };
        marks.clear();
        if let Some(c) = clock {
            marks.extend(self.log.range(window.overlap(c, &self.log, |p| p.event.t_ns)).map(|p| mark(c, p)));
        }
        let selected = clock.zip(self.selection()).map(|(c, p)| mark(c, p));
        // Out of the mode the strip stays only where the capture still has packets.
        (self.active || !marks.is_empty()).then(|| Strip {
            window, marks: std::mem::take(marks), selected, skew: clock.and_then(|c| c.skew()), armed: self.trigger != UsbTrigger::Off,
            simulated: self.simulated, undated: clock.is_none(),
        })
    }
}

/// The ten divisions a frame is shown over.
pub fn window_of(frame: &Frame, zoom: bool) -> Window {
    let div = frame.seconds_per_div * if zoom { 0.25 } else { 1. };
    Window { from: frame.delay_seconds - 5. * div, span: 10. * div }
}

impl Instrument {
    pub(super) fn usb_strip(&self, frame: Option<&Frame>, window: Window, marks: &mut Vec<Mark>) -> Option<Strip> {
        let usb = &self.usb_gadget.passthrough;
        usb.strip(frame.and_then(|f| usb.clock_of(f)), window, marks)
    }
    /// The logic capture held for the selected packet, as long as the traces show its record.
    pub(super) fn usb_held_logic(&self) -> Option<&Arc<LogicTrace>> {
        let usb = &self.usb_gadget.passthrough;
        usb.held_logic.as_ref().filter(|_| self.record_history.selected() == usb.pinned)
    }
    /// The logic lanes come from their own record: its trigger, or else the shown frame's.
    pub(super) fn usb_logic_strip(&self, capture: u64, window: Window, marks: &mut Vec<Mark>) -> Option<Strip> {
        let usb = &self.usb_gadget.passthrough;
        let frames = self.display_frames();
        let clock = usb.stamps.get(capture).filter(|_| usb.simulated)
            .or_else(|| frames.iter().flatten().next().and_then(|f| usb.clock_of(f)));
        usb.strip(clock, window, marks)
    }
    /// The newest shown frame's packet-to-trigger time.
    pub(super) fn usb_skew(&self) -> Option<f64> {
        let frames = self.display_frames();
        let frame = frames.iter().flatten().next()?;
        self.usb_gadget.passthrough.clock_of(frame)?.skew()
    }
    /// Select a packet, or let go of the selected one. The scope goes back to the capture that
    /// has it on screen, where it still keeps one.
    pub(super) fn select_usb_packet(&mut self, seq: u32, reveal: bool) {
        let zoom = self.wave_zoom;
        let usb = &mut self.usb_gadget.passthrough;
        let on = usb.selected != Some(seq);
        usb.selected = on.then_some(seq);
        usb.reveal = reveal && on;
        if usb.reveal && usb.selection().is_some_and(|p| !usb.filter.takes(p)) {
            usb.filter = Filter::default();
        }
        usb.revision += 1;
        usb.held_logic = None;
        if usb.pinned.take().is_some_and(|id| self.record_history.selected() == Some(id)) {
            self.record_history.select_shared(None);
        }
        let usb = &self.usb_gadget.passthrough;
        // A record the user went back to stays.
        if usb.sync && self.record_history.selected().is_none() {
            if let Some(ns) = usb.selection().map(|p| p.event.t_ns) {
                let pinned = self.record_history.select_where(|f| usb.clock_of(f).is_some_and(|c| window_of(f, zoom).contains(c.time_of(ns))));
                let held = (pinned.is_some() || self.snapshot.as_ref().is_none_or(|s| s.frame.is_none())).then(|| usb.logic_with(pinned, ns)).flatten();
                let usb = &mut self.usb_gadget.passthrough;
                (usb.pinned, usb.held_logic) = (pinned, held);
            }
        }
        self.dirty = true;
    }
    pub(super) fn clear_usb_packets(&mut self) {
        if let Some(seq) = self.usb_gadget.passthrough.selected {
            self.select_usb_packet(seq, false);
        }
        self.usb_gadget.passthrough.clear();
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_decode::test_event;
    use makepad_os_dwc3_gadget::{front_sim::*, simulator::Simulator, telemetry::Note};

    struct Rig {
        sim: Simulator,
        usb: Passthrough,
        status: PortStatus,
        now: Instant,
    }
    impl Rig {
        fn new() -> Self {
            let mut sim = Simulator::default();
            sim.set_clock(now_ns);
            let mut usb = Passthrough::default();
            usb.enter(true, true, 0);
            let mut rig = Self { sim, usb, status: Default::default(), now: Instant::now() };
            rig.run(1);
            rig
        }
        fn run(&mut self, frames: usize) {
            for _ in 0..frames {
                self.sim.tick(16).unwrap();
                self.now += Duration::from_millis(300);
                self.status = self.sim.status().unwrap();
                self.usb.service(&mut self.sim, &self.status, self.now);
            }
        }
        fn toggle(&mut self, dev_id: u32) -> bool {
            self.usb.toggle(&mut self.sim, &self.status, dev_id)
        }
    }

    #[test]
    fn protected_devices_are_refused_and_the_other_goes_to_the_host() {
        let mut rig = Rig::new();
        assert_eq!(rig.usb.devices.len(), 3);
        for (id, why) in [(SIM_WIFI, "Wi-Fi · Protected"), (SIM_STORE, "OS Store · Protected")] {
            let device = *rig.usb.devices.iter().find(|d| d.dev_id == id).unwrap();
            assert_eq!(protection(device.protected), Some(why));
            assert!(!rig.toggle(id) && rig.usb.note.contains(why));
            rig.run(2);
            assert_eq!((rig.usb.forwarding(), rig.status.passthrough), (None, 0));
        }
        assert_eq!(protection(Protection::UplinkNet), Some("Ethernet · Protected"));
        assert!(rig.toggle(SIM_DUT));
        rig.run(4);
        assert_eq!((rig.status.passthrough, rig.status.configured()), (SIM_DUT, true));
        let said = |usb: &Passthrough, text: &str| usb.log.iter().any(|p| p.decoded.text.contains(text));
        assert!(said(&rig.usb, "GET_DESCRIPTOR(Device)") && said(&rig.usb, "Device 1209:0001") && said(&rig.usb, "4 interface(s)"));
        rig.run(200);
        for text in ["Serial  hello\\r\\n", "Vendor  55 AA 01 02", "Keyboard: A", "Keyboard: all keys up"] {
            assert!(said(&rig.usb, text), "{text}");
        }
        assert!(rig.usb.log.iter().zip(rig.usb.log.iter().skip(1)).all(|(a, b)| a.event.t_ns <= b.event.t_ns));
        assert_eq!((rig.usb.lost, rig.usb.counters(&rig.status).setup_count > 5), (0, true));
        assert!(rig.toggle(SIM_DUT), "the same button stops it");
        rig.run(2);
        assert_eq!((rig.usb.forwarding(), rig.status.passthrough, rig.usb.unplugged), (None, 0, false));
    }
    #[test]
    fn auto_forward_takes_only_what_is_plugged_in_afterwards() {
        let mut rig = Rig::new();
        rig.usb.set_auto(true);
        rig.run(3);
        assert_eq!(rig.usb.forwarding(), None, "the devices already there stay");
        rig.sim.front.plug(SIM_STORE, false);
        rig.sim.front.plug(SIM_DUT, false);
        rig.run(2);
        rig.sim.front.plug(SIM_STORE, true);
        rig.run(2);
        assert_eq!(rig.usb.forwarding(), None, "a protected one never goes");
        rig.sim.front.plug(SIM_DUT, true);
        rig.run(3);
        assert_eq!(rig.status.passthrough, SIM_DUT);
        rig.sim.front.plug(SIM_DUT, false);
        rig.run(3);
        assert!(rig.usb.unplugged && rig.usb.forwarding().is_none());
        assert_eq!(rig.usb.log.back().unwrap().event.note, Note::FrontUnplugged);
        rig.sim.front.plug(SIM_DUT, true);
        rig.run(3);
        assert!(rig.usb.forwarding() == Some(SIM_DUT) && !rig.usb.unplugged);
    }
    #[test]
    fn leaving_gives_the_device_and_the_trigger_back() {
        let mut rig = Rig::new();
        rig.usb.set_auto(true);
        rig.usb.set_trigger(&mut rig.sim, UsbTrigger::In);
        rig.toggle(SIM_DUT);
        rig.run(3);
        assert!(rig.sim.trigger().unwrap().armed);
        rig.usb.leave(&mut rig.sim);
        rig.run(2);
        assert_eq!((rig.status.passthrough, rig.sim.trigger().unwrap().armed, rig.usb.auto()), (0, false, false));
        assert_eq!(rig.usb.trigger, UsbTrigger::Off);
    }
    #[test]
    fn trigger_rules_take_their_packets_and_no_others() {
        let on = |t, custom, dir, ep, stalled, data: &[u8]| trigger_rule(t, custom).matches(dir, ep, stalled, data);
        use Direction::*;
        let c = Custom::default();
        assert!(on(UsbTrigger::Setup, c, Setup, 0, false, &[0; 8]) && !on(UsbTrigger::Setup, c, In, 0, false, &[1]));
        assert!(on(UsbTrigger::Out, c, Out, 3, false, &[1]) && !on(UsbTrigger::Out, c, Setup, 0, false, &[0; 8]));
        assert!(on(UsbTrigger::In, c, In, 0x81, false, &[1]) && !on(UsbTrigger::In, c, Out, 3, false, &[1]));
        for t in [UsbTrigger::Setup, UsbTrigger::Out, UsbTrigger::In] {
            assert!(!on(t, c, Bus, 0, true, &[]), "{t:?} is no STALL");
        }
        assert!(on(UsbTrigger::Stall, c, Bus, 0x81, true, &[]) && !on(UsbTrigger::Stall, c, In, 0x81, false, &[1]));
        let c = Custom { endpoint: Some(0x83), offset: 1, byte: Some(0x65) };
        assert!(on(UsbTrigger::Custom, c, In, 0x83, false, b"hello") && !on(UsbTrigger::Custom, c, In, 0x81, false, b"hello"));
        assert!(!on(UsbTrigger::Custom, c, In, 0x83, false, b"Hallo") && !on(UsbTrigger::Custom, c, In, 0x83, false, b"h"));
        assert!(!on(UsbTrigger::Off, c, In, 0x83, false, b"hello"));
    }
    #[test]
    fn a_simulated_trigger_puts_its_packet_at_the_capture() {
        let mut rig = Rig::new();
        rig.usb.observe(&crate::plot::test_waveform(1));
        let free = rig.usb.stamps.get(1).unwrap();
        assert_eq!(free.usb_ns, None);
        rig.usb.set_trigger(&mut rig.sim, UsbTrigger::Setup);
        rig.toggle(SIM_DUT);
        rig.run(2);
        assert!(rig.usb.trigger_status.seq > 5);
        rig.usb.observe(&crate::plot::test_waveform(2));
        let clock = rig.usb.stamps.get(2).unwrap();
        let last = rig.usb.log.iter().rev().find(|p| p.kind == Kind::Setup).unwrap();
        assert_eq!(clock.usb_ns, Some(last.event.t_ns));
        assert!(last.triggered());
        let skew = clock.skew().unwrap();
        assert!(skew >= 0. && (clock.time_of(last.event.t_ns) + skew).abs() < 1e-9);
        // The strip has it at that time, and the selected packet as its cursor.
        rig.usb.selected = Some(last.event.seq);
        let strip = rig.usb.strip(Some(clock), Window { from: -10., span: 20. }, &mut Vec::new()).unwrap();
        assert_eq!((strip.marks.len(), strip.skew), (rig.usb.log.len(), Some(skew)));
        assert!((strip.selected.unwrap().t + skew).abs() < 1e-9);
        let empty = rig.usb.strip(Some(clock), Window { from: 100., span: 1. }, &mut Vec::new()).unwrap();
        assert!(empty.marks.is_empty() && empty.selected.is_some());
        rig.usb.sync = false;
        assert!(rig.usb.strip(Some(clock), strip.window, &mut Vec::new()).is_none());
    }
    #[test]
    fn the_log_filters_counts_what_it_missed_and_finds_packets() {
        let mut usb = Passthrough::default();
        usb.enter(true, true, 4);
        let e = |seq, dir, ep, note, data: &[u8]| test_event(seq, u64::from(seq) * 1000, dir, ep, note, data);
        usb.record(&[
            e(5, Direction::Setup, 0, Note::Setup, &[0x80, 6, 0, 1, 0, 0, 18, 0]),
            e(6, Direction::Bus, 0x81, Note::Stall, &[]),
            BusEventV2 { flags: 0, ..e(7, Direction::In, 0x81, Note::Data, &[1]) },
            e(8, Direction::In, 0x81, Note::Data, &[1]),
            e(12, Direction::Out, 3, Note::Data, &[1]),
        ]);
        assert_eq!((usb.log.len(), usb.lost, usb.stalls), (4, 3, 1));
        assert_eq!(usb.packet(8).unwrap().kind, Kind::In);
        assert!(usb.packet(7).is_none() && usb.packet(4).is_none() && usb.packet(99).is_none());
        let shown = |usb: &Passthrough| usb.log.iter().filter(|p| usb.filter.takes(p)).map(|p| p.event.seq).collect::<Vec<_>>();
        usb.set_filter(Filter { kind: Some(Kind::Stall), endpoint: None });
        assert_eq!(shown(&usb), [6]);
        usb.set_filter(Filter { kind: None, endpoint: Some(0x81) });
        assert_eq!(shown(&usb), [6, 8]);
        assert_eq!([None, Some(0), Some(3), Some(0x81)].map(|ep| usb.next_endpoint(ep)), [Some(0), Some(3), Some(0x81), None]);
        for seq in 13..5000 {
            let events = [e(seq, Direction::In, 0x81, Note::Data, &[1])];
            let made = crate::test_alloc::measured(|| usb.record(&events));
            assert!(made == 0 || seq < 4200, "a full log reuses its packets");
        }
        assert_eq!((usb.log.len(), usb.log.back().unwrap().event.seq), (Passthrough::PACKETS, 4999));
        usb.clear();
        assert!(usb.log.is_empty() && usb.lost == 0);
    }
    #[test]
    fn a_device_says_where_it_is_and_what_it_does() {
        let mut d = *Rig::new().usb.devices.iter().find(|d| d.dev_id == SIM_DUT).unwrap();
        assert_eq!((route(&d).to_string().as_str(), speed(&d), classes(&d).to_string().as_str()), ("Front P1 · Hub P2", "HS 480M", "HID, Serial"));
        (d.depth, d.speed, d.bound, d.class) = (0, 2, 0, 0xff);
        assert_eq!((route(&d).to_string().as_str(), speed(&d), classes(&d).to_string().as_str()), ("Front P1", "LS 1.5M", "Vendor"));
        (d.depth, d.route) = (2, 0x43);
        assert_eq!(route(&d).to_string(), "Front P1 · Hub P3 · Hub P4");
    }
    #[test]
    fn logic_captures_of_other_records_are_found_by_their_time() {
        let mut usb = Passthrough::default();
        usb.enter(true, true, 0);
        for (id, ns) in [(1, 1_000_000_000), (2, 2_000_000_000)] {
            usb.matched = TriggerClock::new(ns, 0);
            usb.observe_logic(&Arc::new(LogicTrace { words: vec![0; 100], x_increment: 1e-3, x_origin: -0.05, hardware_frames: id }));
        }
        let found = |ns| usb.logic_with(Some(9), ns).map(|t| t.hardware_frames);
        assert_eq!([1_010_000_000, 1_500_000_000, 1_960_000_000].map(found), [Some(1), None, Some(2)]);
        // The newest one stays, however long it is.
        usb.observe_logic(&Arc::new(LogicTrace { words: vec![0; Passthrough::LOGIC_WORDS + 1], x_increment: 1e-3, x_origin: 0., hardware_frames: 3 }));
        assert_eq!((usb.logic.len(), usb.logic[0].hardware_frames), (1, 3));
    }
    #[test]
    fn a_selected_packet_brings_its_capture_back_and_lets_it_go() {
        use crate::capture::{InputSetup, Snapshot};
        let mut s = Instrument::default();
        s.usb_gadget.passthrough.enter(true, false, 0);
        let take = |s: &mut Instrument, id: u64, trigger_ns: u64| {
            let mut frame = crate::plot::test_waveform(id);
            frame.channel = crate::Channel::Ch1;
            frame.trigger_clock = TriggerClock::new(trigger_ns, 0);
            let frame = Arc::new(frame);
            s.accept_snapshot(Arc::new(Snapshot { setup: InputSetup::default(), ethernet_ip: None, trigger: None, status: String::new(),
                frame: Some(frame.clone()), frames: [Some(frame), None, None, None], active_channel: Some(crate::Channel::Ch1),
                channel_enabled: Some([true, false, false, false]) }));
        };
        const SECOND: u64 = 1_000_000_000;
        for id in 1..=3 {
            take(&mut s, id, id * SECOND);
            s.usb_gadget.passthrough.observe_logic(&Arc::new(LogicTrace { words: vec![0; 100], x_increment: 1e-3, x_origin: -0.05, hardware_frames: id }));
        }
        let held = |s: &Instrument| s.usb_held_logic().map(|t| t.hardware_frames);
        let event = |seq, t_ns| test_event(seq, t_ns, Direction::In, 0x81, Note::Data, &[1]);
        s.usb_gadget.passthrough.record(&[event(1, 2 * SECOND + 1_000_000), event(2, 9 * SECOND)]);
        s.select_usb_packet(1, true);
        assert_eq!(s.record_history.selected(), Some(2), "the second capture has the packet");
        assert_eq!(held(&s), Some(2), "the logic lanes go back with it");
        let frame = s.display_frames()[0].clone().unwrap();
        let strip = s.usb_strip(Some(&frame), window_of(&frame, false), &mut Vec::new()).unwrap();
        assert_eq!((strip.marks.len(), strip.selected.unwrap().seq), (1, 1));
        assert!((strip.selected.unwrap().t - 1e-3).abs() < 1e-12);
        take(&mut s, 4, 4 * SECOND);
        assert_eq!(s.record_history.selected(), Some(2));
        s.select_usb_packet(2, false);
        assert_eq!(s.record_history.selected(), None, "no capture has this one");
        assert_eq!(held(&s), None);
        s.select_usb_packet(1, false);
        s.select_usb_packet(1, false);
        assert_eq!((s.usb_gadget.passthrough.selected, s.record_history.selected()), (None, None));
        // Selecting from the scope shows a packet that the filter hid.
        s.usb_gadget.passthrough.set_filter(Filter { kind: Some(Kind::Stall), endpoint: None });
        s.select_usb_packet(1, true);
        assert_eq!(s.usb_gadget.passthrough.filter, Filter::default());
        s.clear_usb_packets();
        assert_eq!((s.record_history.selected(), s.usb_gadget.passthrough.log.len()), (None, 0));
    }
}
