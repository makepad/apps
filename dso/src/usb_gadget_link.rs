//! The machine's own USB device port, where the resident image offers it.
use makepad_os_dwc3_gadget::port::{GadgetLink, EINVAL, OP_VERSION};

type Call = unsafe extern "C" fn(u32, u32, *mut u8, usize) -> i64;

pub struct HardwareLink(Call);

impl HardwareLink {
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
        let mut link = Self(unsafe { std::mem::transmute::<*mut std::ffi::c_void, Call>(entry) });
        (link.call(OP_VERSION, 0, &mut []) >= makepad_os_dwc3_gadget::port::PORT_VERSION).then_some(link)
    }
    #[cfg(not(makepad_os))]
    pub fn find() -> Option<Self> {
        None
    }
}
impl GadgetLink for HardwareLink {
    fn call(&mut self, op: u32, arg: u32, data: &mut [u8]) -> i64 {
        // SAFETY: the callee reads and writes at most `len` bytes at `data`, and keeps no pointer.
        let n = unsafe { (self.0)(op, arg, data.as_mut_ptr(), data.len()) };
        if n > data.len() as i64 && op != OP_VERSION { EINVAL } else { n }
    }
}
