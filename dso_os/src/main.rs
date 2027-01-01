//! Direct bare-metal MakepadOS ARM64 boot image for `makepad-dso` on the Rigol DHO924S.
#![no_main]

use makepad_os_relax_host::KernelPalTable;

/// Static ELF entry called directly by the MakepadOS RK3399 kernel with its `KernelPalTable`.
///
/// # Safety
/// Called once by the kernel on the image's first thread.
#[no_mangle]
pub unsafe extern "C" fn _start(pal: *const KernelPalTable) -> ! {
    makepad_os_relax_host::boot_static_app(pal, makepad_dso::app_main)
}

// The JIT host's encoder bridge is not in a static image, and `makepad-platform`'s video encoder
// asks for one through these. The answers are the bridge's own for a board without an encoder.

/// Returns 0: no hardware encoder, so nothing is written through the pointers.
#[no_mangle]
extern "C" fn mkp_hwenc_caps(_kind: *mut u32, _kbps: *mut u32, _flags: *mut u32, _name: *mut u8, _name_cap: usize) -> i32 {
    0
}

/// Returns 0: no surface to encode from.
#[no_mangle]
extern "C" fn mkp_hwenc_surface_size(_hevc: u32) -> u64 {
    0
}

#[no_mangle]
extern "C" fn mkp_hwenc_surface_idle() {}
