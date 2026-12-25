//! The vendored libm (0.2.16, the version upstream pins). It gives the same bits on every platform.
#![no_std]
#![forbid(unsafe_code)]
pub use libm::*;
