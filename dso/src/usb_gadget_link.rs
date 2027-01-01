//! The machine's own USB device port and its audio hub, where the resident image offers them.
use makepad_os_dwc3_gadget::{
    audio_monitor::{MonitorLink, HUB_STREAMS, HUB_DEVICES, HUB_READ, HUB_STATUS},
    port::{GadgetLink, EINVAL, OP_VERSION},
};

type Call = unsafe extern "C" fn(u32, u32, *mut u8, usize) -> i64;

/// The resident image's function of this name. Looked up, so the scope also runs on an image
/// from before it.
///
/// # Safety
/// The image registers `name` only for a function of the type `Call`.
#[cfg(makepad_os)]
unsafe fn resident(name: &std::ffi::CStr) -> Option<Call> {
    extern "C" {
        fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    // SAFETY: dlsym takes any handle on MakepadOS and a C string.
    let entry = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
    // SAFETY: a found entry is a function of this type, as the caller promises.
    (!entry.is_null()).then(|| unsafe { std::mem::transmute::<*mut std::ffi::c_void, Call>(entry) })
}

pub struct HardwareLink {
    call: Call,
    version: i64,
}

impl HardwareLink {
    /// The version from which the port forwards a front device and dates its events.
    const FORWARDS: i64 = 2;

    #[cfg(makepad_os)]
    pub fn find() -> Option<Self> {
        // SAFETY: relax_host's usb_gadget_bridge registers the name for a function that keeps to its buffer.
        unsafe { Self::open(resident(c"mkp_usb_gadget_call")?) }
    }
    #[cfg(not(makepad_os))]
    pub fn find() -> Option<Self> {
        None
    }
    /// Every version keeps the operations before it, so an older port still is each device.
    ///
    /// # Safety
    /// `call` reads and writes at most the given length at its pointer and keeps no pointer.
    #[cfg(any(makepad_os, test))]
    pub(crate) unsafe fn open(call: Call) -> Option<Self> {
        let mut link = Self { call, version: 0 };
        link.version = link.call(OP_VERSION, 0, &mut []);
        (link.version >= 1).then_some(link)
    }
    pub fn forwards(&self) -> bool {
        self.version >= Self::FORWARDS
    }
}
impl GadgetLink for HardwareLink {
    fn call(&mut self, op: u32, arg: u32, data: &mut [u8]) -> i64 {
        // SAFETY: `open` was given a callee that reads and writes at most `len` bytes at `data`, and keeps no pointer.
        let n = unsafe { (self.call)(op, arg, data.as_mut_ptr(), data.len()) };
        if n > data.len() as i64 && op != OP_VERSION { EINVAL } else { n }
    }
}

/// The hub of the USB audio streams. Copies call the same hub.
#[derive(Clone, Copy)]
pub struct HardwareAudio {
    call: Call,
}
impl HardwareAudio {
    #[cfg(makepad_os)]
    pub fn find() -> Option<Self> {
        // SAFETY: relax_host's dho900_audio_monitor registers the name for a function that keeps to its buffer.
        unsafe { Self::open(resident(c"mkp_usb_audio_call")?) }
    }
    #[cfg(not(makepad_os))]
    pub fn find() -> Option<Self> {
        None
    }
    /// # Safety
    /// As for [`HardwareLink::open`], from any thread.
    #[cfg(any(makepad_os, test))]
    pub(crate) unsafe fn open(call: Call) -> Option<Self> {
        let mut link = Self { call };
        (link.audio_call(makepad_os_dwc3_gadget::audio_monitor::HUB_VERSION, 0, &mut []) >= 1).then_some(link)
    }
}
impl MonitorLink for HardwareAudio {
    fn audio_call(&mut self, op: u32, arg: u32, data: &mut [u8]) -> i64 {
        // SAFETY: `open` was given a callee that reads and writes at most `len` bytes at `data`, and keeps no pointer.
        let n = unsafe { (self.call)(op, arg, data.as_mut_ptr(), data.len()) };
        let bytes = matches!(op, HUB_STREAMS | HUB_READ | HUB_DEVICES | HUB_STATUS);
        if bytes && n > data.len() as i64 { EINVAL } else { n }
    }
}

/// A port from before the front one, answered by the simulated host.
#[cfg(test)]
pub(crate) mod old_port {
    use super::*;
    use makepad_os_dwc3_gadget::simulator::Simulator;
    use std::cell::RefCell;

    thread_local!(static HOST: RefCell<Simulator> = RefCell::default());

    unsafe extern "C" fn call(op: u32, arg: u32, data: *mut u8, len: usize) -> i64 {
        // SAFETY: the caller owns `len` bytes at `data`; a dangling pointer comes with no length.
        let data = unsafe { std::slice::from_raw_parts_mut(data, len) };
        match op {
            OP_VERSION => 1,
            1..=6 => HOST.with(|host| host.borrow_mut().call(op, arg, data)),
            _ => EINVAL,
        }
    }
    pub fn link() -> HardwareLink {
        // SAFETY: `call` keeps to the buffer it is given.
        unsafe { HardwareLink::open(call) }.unwrap()
    }
    pub fn tick() {
        HOST.with(|host| host.borrow_mut().tick(16)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_audio_sim::{Clock, SimHub, MIC};
    use makepad_os_dwc3_gadget::audio_monitor::{AudioDevice, MonitorRequest, HUB_VERSION};
    use std::cell::RefCell;

    thread_local!(static HUB: RefCell<SimHub> = RefCell::new(SimHub::new(Clock::System)));

    unsafe extern "C" fn hub(op: u32, arg: u32, data: *mut u8, len: usize) -> i64 {
        // SAFETY: the caller owns `len` bytes at `data`; a dangling pointer comes with no length.
        let data = unsafe { std::slice::from_raw_parts_mut(data, len) };
        HUB.with(|hub| hub.borrow_mut().audio_call(op, arg, data))
    }
    unsafe extern "C" fn liar(op: u32, _: u32, _: *mut u8, len: usize) -> i64 {
        if op == HUB_VERSION { 1 } else { len as i64 + 1 }
    }
    unsafe extern "C" fn silent(_: u32, _: u32, _: *mut u8, _: usize) -> i64 {
        EINVAL
    }
    #[test]
    fn the_audio_hub_answers_across_its_c_interface() {
        // SAFETY: each callee keeps to the buffer it is given.
        let (mut audio, mut liar, silent) = unsafe { (HardwareAudio::open(hub).unwrap(), HardwareAudio::open(liar).unwrap(), HardwareAudio::open(silent)) };
        let mut devices = [AudioDevice::default(); 4];
        assert_eq!((audio.devices(&mut devices), devices[0].name()), (3, "Measurement Mic"));
        let stream = audio.capture(MIC, 48_000) as u32;
        let request = MonitorRequest { stream, vpp_mv: 500, shared_core: true, ..Default::default() };
        assert_eq!(audio.monitor(request), 0);
        assert_eq!(audio.monitor_status().unwrap().request, request);
        assert_eq!((audio.stop_monitor(), audio.stop_capture(MIC)), (0, 0));
        // A count past the buffer is no count, and a hub without a version is none.
        assert_eq!((liar.devices(&mut devices), silent.is_none()), (0, true));
    }
}
