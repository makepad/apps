//! The profiling hooks used by the synced importers.
#![forbid(unsafe_code)]

pub fn span(_category: &'static str, _name: &'static str) {}

pub fn scope<T>(_category: &'static str, _name: &'static str, run: impl FnOnce() -> T) -> T {
    run()
}
