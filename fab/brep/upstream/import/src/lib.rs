//! Translators for CAD exchange files used by Fab's exact-model worker.
#![forbid(unsafe_code)]

mod iges_in;
/// SolidCraft keeps this in its kernel interface crate, which Fab does not take.
pub mod watch {
    //! Progress and cooperative cancellation for long kernel work (reading a large STEP file) run
    //! off the window thread. The caller installs a [`Watch`] around the work with [`watching`];
    //! the work reports how far it is and stops at its next check once the watch says so. Work
    //! that nobody watches runs as before.

    use std::cell::RefCell;
    use std::sync::Arc;

    /// Someone waiting for long work: told how far it is, and able to stop it.
    pub trait Watch: Send + Sync {
        /// Stop at the next check.
        fn cancelled(&self) -> bool;
        /// `done` of `total` units of the current step (`stage`, such as "reading" or "converting").
        fn progress(&self, stage: &'static str, done: usize, total: usize);
    }

    thread_local! {
        static CURRENT: RefCell<Option<Arc<dyn Watch>>> = const { RefCell::new(None) };
    }

    /// Run `f` with `watch` seeing the kernel work it does on this thread.
    pub fn watching<R>(watch: Arc<dyn Watch>, f: impl FnOnce() -> R) -> R {
        scoped(Some(watch), f)
    }

    /// Run `f` with `watch` installed (or cleared when `None`), restoring the previous watch on exit.
    pub(crate) fn scoped<R>(watch: Option<Arc<dyn Watch>>, f: impl FnOnce() -> R) -> R {
        let previous = CURRENT.with(|c| c.replace(watch));
        struct Restore(Option<Option<Arc<dyn Watch>>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                if let Some(previous) = self.0.take() {
                    CURRENT.with(|c| *c.borrow_mut() = previous);
                }
            }
        }
        let _restore = Restore(Some(previous));
        f()
    }

    /// The watch over this thread's work, to hand to the worker threads it starts.
    pub fn current() -> Option<Arc<dyn Watch>> {
        CURRENT.with(|c| c.borrow().clone())
    }

    /// Whether the watch over this thread's work asked it to stop.
    pub fn cancelled() -> bool {
        CURRENT.with(|c| c.borrow().as_ref().is_some_and(|w| w.cancelled()))
    }

    /// The error long work returns when its watch cancelled it.
    pub(crate) fn cancelled_error(what: &str) -> crate::KernelError {
        crate::KernelError::Failed(format!("{what} cancelled"))
    }
}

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
