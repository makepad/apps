//! Translators for CAD exchange files used by Fab's exact-model worker.
#![forbid(unsafe_code)]

mod iges_in;
pub mod watch;

pub use iges_in::iges_native_system;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Debug)]
enum KernelError {
    Invalid(String),
    Failed(String),
    Internal(String),
}

impl fmt::Display for KernelError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) | Self::Failed(message) | Self::Internal(message) => out.write_str(message),
        }
    }
}

type Result<T> = std::result::Result<T, KernelError>;

fn guard<T>(what: &str, translate: impl FnOnce() -> Result<T>) -> Result<T> {
    if watch::cancelled() {
        return Err(watch::cancelled_error(what));
    }
    catch_unwind(AssertUnwindSafe(translate)).unwrap_or_else(|panic| {
        let message = panic.downcast_ref::<String>().map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("unknown panic");
        Err(KernelError::Internal(format!("{what}: {message}")))
    })
}

/// Translate IGES into STEP text and return any warnings from the reader.
pub fn iges_to_step(text: &str) -> std::result::Result<(String, Vec<String>), String> {
    iges_in::set_max_bytes(usize::MAX);
    iges_in::iges_to_step(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_refusal_cannot_fire() {
        let _ = iges_to_step("");
        assert_eq!(iges_in::max_bytes(), usize::MAX);
    }

    #[test]
    fn a_panic_in_the_translator_is_an_error() {
        let result = guard::<()>("IGES import", || panic!("bad curve"));
        assert!(matches!(result, Err(KernelError::Internal(message)) if message == "IGES import: bad curve"));
    }
}
