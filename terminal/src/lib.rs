//! terminal: terminal emulator for Makepad. See Cargo.toml for provenance.

#[cfg(not(makepad_os))]
pub mod pty;
#[cfg(any(makepad_os, test))]
mod native_shell;
#[cfg(any(makepad_os, test))]
pub mod vm_pty;
pub mod session;
pub use makepad_term as term;
mod instruments;
mod scifi_fx;
pub mod scifi_theme;
mod telemetry;
pub mod widget;
