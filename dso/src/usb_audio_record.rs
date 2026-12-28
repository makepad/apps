//! Hands one long record from the thread that owns the front end to the probe of the generator's
//! test tone.
#![forbid(unsafe_code)]
use crate::usb_audio::{Fault, RecordRequest};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

enum RecordState {
    Idle,
    Asked(RecordRequest),
    Taken,
    Ready(Result<Vec<u16>, Fault>),
}
/// The place of one long record. Both sides look at it between their own work.
pub struct RecordSlot {
    /// Spares the acquisition the lock while nobody asks.
    asked: AtomicBool,
    state: Mutex<RecordState>,
}
pub static RECORDS: RecordSlot = RecordSlot::new();
impl RecordSlot {
    pub const fn new() -> Self {
        Self { asked: AtomicBool::new(false), state: Mutex::new(RecordState::Idle) }
    }
    fn state(&self) -> std::sync::MutexGuard<'_, RecordState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn ask(&self, request: Option<RecordRequest>) {
        *self.state() = request.map_or(RecordState::Idle, RecordState::Asked);
        self.asked.store(request.is_some(), Ordering::Release);
    }
    pub fn answer(&self) -> Option<Result<Vec<u16>, Fault>> {
        let mut state = self.state();
        match std::mem::replace(&mut *state, RecordState::Idle) {
            RecordState::Ready(record) => Some(record),
            other => {
                *state = other;
                None
            }
        }
    }
    /// The request, for the one thread that can fulfil it.
    pub fn take(&self) -> Option<RecordRequest> {
        if !self.asked.swap(false, Ordering::Acquire) {
            return None;
        }
        let mut state = self.state();
        let RecordState::Asked(request) = *state else { return None };
        *state = RecordState::Taken;
        Some(request)
    }
    pub fn put(&self, record: Result<Vec<u16>, Fault>) {
        let mut state = self.state();
        // Nobody waits any more when the probe was stopped meanwhile.
        if matches!(*state, RecordState::Taken) {
            *state = RecordState::Ready(record);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_goes_once_from_the_acquisition_to_the_probe() {
        let slot = RecordSlot::new();
        let request = RecordRequest { channel: 1, rate: 10_000, points: 4, volts: 1. };
        assert_eq!(slot.take(), None);
        slot.ask(Some(request));
        assert_eq!((slot.take(), slot.take()), (Some(request), None));
        assert!(slot.answer().is_none());
        slot.put(Ok(vec![1, 2]));
        assert_eq!((slot.answer(), slot.answer()), (Some(Ok(vec![1, 2])), None));
        slot.ask(Some(request));
        slot.take();
        slot.ask(None);
        slot.put(Err(Fault::ShortRecord));
        assert_eq!(slot.answer(), None);
    }
}
