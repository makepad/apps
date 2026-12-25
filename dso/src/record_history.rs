//! A navigator for complete simultaneously published analog acquisition records.
//! The ring owns references to the original calibrated frames, never sample copies.
use crate::capture::{Frame, Snapshot};
use std::{collections::VecDeque, sync::Arc};

pub type Frames = [Option<Arc<Frame>>; 4];
// Includes frame allocations, reserved sample capacity and the record container.
// The 1 GiB board keeps at most 8 MiB / 128 distinct acquisitions here.
const RECORD_HISTORY_BYTES: usize = 8 << 20;
const RECORD_HISTORY_COUNT: usize = 128;

struct Record {
    hardware: u64,
    frames: Frames,
    mask: [bool; 4],
    bytes: usize,
}

#[derive(Default)]
pub struct RecordHistory {
    session: Option<crate::host::Instant>,
    records: VecDeque<Record>,
    bytes: usize,
    selected: Option<u64>,
    last_hardware: Option<u64>,
}

impl RecordHistory {
    pub fn observe(&mut self, s: &Snapshot, session: Option<crate::host::Instant>) {
        if self.session != session { *self = Self { session, ..Default::default() }; }
        let Some(mask) = s.channel_enabled else {
            *self = Self { session, ..Default::default() };
            return;
        };
        let Some(first) = s.acquired_frames().iter().flatten().next() else { return; };
        if session.is_some_and(|start| first.received_at < start) { return; }
        if !s.frames.iter().zip(mask).all(|(f, enabled)| match f {
            Some(f) => enabled && !f.samples.is_empty() && f.hardware_frames == first.hardware_frames,
            None => !enabled,
        }) { return; }
        let id = first.hardware_frames;
        if self.last_hardware == Some(id) { return; }
        if self.last_hardware.is_some_and(|prev| id < prev) { *self = Self { session, ..Default::default() }; }
        self.last_hardware = Some(id);
        let bytes = s.frames.iter().flatten().fold(std::mem::size_of::<Record>(), |total,f|
            total.saturating_add(std::mem::size_of::<Frame>() + 2 * std::mem::size_of::<usize>())
                .saturating_add(f.samples.capacity().saturating_mul(std::mem::size_of::<f32>()))
                .saturating_add(f.phase_raw.as_ref().map_or(0, |r| r.samples.capacity().saturating_mul(std::mem::size_of::<f32>()))));
        self.retain(Record { hardware: id, mask, frames: s.frames.clone(), bytes }, RECORD_HISTORY_BYTES, RECORD_HISTORY_COUNT);
    }

    fn retain(&mut self, record: Record, budget: usize, limit: usize) {
        if record.bytes > budget { return; }
        while self.bytes + record.bytes > budget || self.records.len() >= limit {
            // Preserve the selected record while acquisitions keep arriving.
            let index = usize::from(self.selected.is_some() && self.records.front().map(|r| r.hardware) == self.selected);
            let Some(removed) = self.records.remove(index) else { return; };
            self.bytes -= removed.bytes;
        }
        self.bytes += record.bytes;
        self.records.push_back(record);
    }

    pub fn clear(&mut self) {
        // A duplicate SCPI transfer of the just-cleared STOP sample must not restore it.
        let last_hardware = self.last_hardware;
        *self = Self { last_hardware, session: self.session, ..Default::default() };
    }

    pub fn selected(&self) -> Option<u64> { self.selected }

    pub fn select_shared(&mut self, id: Option<u64>) { self.selected = id; }

    /// Go back to the newest record with a frame that `takes` accepts.
    pub fn select_where(&mut self, takes: impl Fn(&Frame) -> bool) -> Option<u64> {
        let found = self.records.iter().rev().find(|r| r.frames.iter().flatten().next().is_some_and(|f| takes(f)))?.hardware;
        self.selected = Some(found);
        self.selected
    }

    pub fn channel_at(&self, id: u64, channel: crate::Channel) -> Option<Arc<Frame>> {
        self.records.iter().find(|r| r.hardware == id)?.frames[channel.index()].clone()
    }

    pub fn current(&self) -> Option<(u64, &Frames, [bool;4])> {
        let id = self.selected?;
        self.records.iter().find(|r| r.hardware == id).map(|r| (id, &r.frames, r.mask))
    }

    pub fn toggle(&mut self) -> bool {
        if self.selected.take().is_some() { return true; }
        self.selected = self.records.back().map(|r| r.hardware);
        self.selected.is_some()
    }

    pub fn step(&mut self, delta: i32) -> bool {
        if delta == 0 || self.records.is_empty() { return false; }
        let latest = self.records.len()-1;
        let at = self.selected.and_then(|id| self.records.iter().position(|r| r.hardware == id));
        if at.is_none() && delta > 0 { return false; }
        let to = (at.unwrap_or(latest) as i64 + i64::from(delta)).max(0) as usize;
        let next = self.records.get(to).map(|r| r.hardware);
        let changed = next != self.selected;
        self.selected = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{Channel, Coupling, InputSetup, TriggerStatus};

    fn sample(id: u64) -> Snapshot {
        let mask = [true, true, false, false];
        let frame = |channel| Arc::new(Frame { timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: None, sequence: id, hardware_frames:id, channel, channel_enabled:mask,
            samples: vec![id as f32;32], dc_volts: 1., mean_volts: 1., rms_volts: 1., min_volts: 1., max_volts: 1.,
            clipped:false, x_increment:0.001, adc_sample_rate_hz:1000., x_origin:0.,
            volts_per_div:1., offset_volts:0., seconds_per_div:0.01, delay_seconds:0., coupling:Coupling::DC,
            trigger_status:TriggerStatus::Stopped, trigger:None, running:false, trigger_level:0.,
            source_elapsed_ns: None, trigger_clock: None, received_at:crate::host::Instant::now(), transfer_fps:0., hardware_fps:0. });
        let a = frame(Channel::Ch1);
        Snapshot { setup:InputSetup::default(), ethernet_ip:None, trigger:None, status:String::new(),
            frame:Some(a.clone()), frames:[Some(a),Some(frame(Channel::Ch2)),None,None],
            active_channel:Some(Channel::Ch1),channel_enabled:Some(mask) }
    }

    #[test]
    fn back_and_forward_visit_only_complete_unique_acquisitions_and_clear_rejects_stopped_duplicates() {
        let mut history = RecordHistory::default();
        let old = sample(84); history.observe(&old, None); history.observe(&old, None);
        let mut partial = sample(85); partial.frames[1] = None; history.observe(&partial, None);
        let mut mixed = sample(86); mixed.frames[1] = old.frames[1].clone(); history.observe(&mixed, None);
        history.observe(&sample(90), None);
        assert_eq!(history.records.len(),2);
        assert!(history.step(-1));
        let (id,frames,mask) = history.current().unwrap();
        assert_eq!(id,84); assert_eq!(mask,[true,true,false,false]);
        assert!(Arc::ptr_eq(old.frames[0].as_ref().unwrap(),frames[0].as_ref().unwrap()));
        assert!(history.step(1)); assert_eq!(history.current().unwrap().0,90);
        assert!(history.step(1)); assert!(history.current().is_none());
        history.clear(); history.observe(&sample(90), None); assert!(!history.toggle());
        history.observe(&sample(91), None); assert!(history.toggle());
        let mut gap = sample(92); gap.channel_enabled = None; history.observe(&gap, None);
        assert!(history.current().is_none()); assert!(history.records.is_empty());
        history.observe(&sample(1), None); assert!(history.toggle()); assert_eq!(history.current().unwrap().0,1);
    }

    #[test]
    fn selected_record_stays_pinned_under_count_and_byte_pressure() {
        let mut h = RecordHistory::default();
        let record = |id, bytes| Record { hardware: id, frames: Default::default(), mask:[false;4], bytes };
        h.retain(record(10,4),10,3); assert!(h.toggle());
        for id in 11..80 { h.retain(record(id,3),10,3); }
        h.retain(record(100,12),10,3);
        assert_eq!(h.bytes,10);
        assert_eq!(h.records.iter().map(|r| r.hardware).collect::<Vec<_>>(), [10,78,79]);
        assert_eq!(h.current().unwrap().0,10); assert!(h.step(1)); assert_eq!(h.current().unwrap().0,78);
    }
}
