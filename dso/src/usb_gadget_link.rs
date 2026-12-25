//! The machine's own USB device port, where the resident image offers it.
use makepad_os_dwc3_gadget::port::{GadgetLink, EINVAL, OP_VERSION};

type Call = unsafe extern "C" fn(u32, u32, *mut u8, usize) -> i64;

pub struct HardwareLink {
    call: Call,
    version: i64,
}

impl HardwareLink {
    /// The version from which the port forwards a front device and dates its events.
    const FORWARDS: i64 = 2;

    /// Looked up by name, so the scope also runs on an image from before the port.
    #[cfg(makepad_os)]
    pub fn find() -> Option<Self> {
        extern "C" {
            fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        }
        // SAFETY: dlsym takes any handle on MakepadOS and a C string.
        let entry = unsafe { dlsym(std::ptr::null_mut(), c"mkp_usb_gadget_call".as_ptr()) };
        if entry.is_null() {
            return None;
        }
        // SAFETY: this name is registered only for a function of this type (jit_host's usb_gadget_bridge).
        unsafe { Self::open(std::mem::transmute::<*mut std::ffi::c_void, Call>(entry)) }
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
