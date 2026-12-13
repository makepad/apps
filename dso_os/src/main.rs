//! Direct bare-metal MakepadOS ARM64 boot image for `makepad-dso` on the Rigol DHO924S.
#![no_main]

use makepad_os_jit_host::KernelPalTable;

/// Static ELF entry called directly by the MakepadOS RK3399 kernel with its `KernelPalTable`.
///
/// # Safety
/// Called once by the kernel on the image's first thread.
#[no_mangle]
pub unsafe extern "C" fn _start(pal: *const KernelPalTable) -> ! {
    makepad_os_jit_host::boot_static_app(pal, makepad_dso::app_main)
}
