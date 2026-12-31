//! Fab's diagnostic lines: timings and state changes that tests, agents and profiling read, and
//! that say nothing to a person who runs the app. Failures are logged with `log!`, never here.

use makepad_widgets_core::makepad_platform::{makepad_error_log::trace_enabled, remote};

/// Whether diagnostic lines are written: in an instance launched for a test or an agent
/// (`--remote`, `MAKEPAD_REMOTE=1`), or with the trace topic `fab` on (`MAKEPAD_TRACE=fab`, or
/// the remote command `trace topics=fab` in a running app).
pub fn on() -> bool {
    trace_enabled("fab") || remote::requested()
}

/// `log!` for a diagnostic line, formatted only while [`on`].
#[macro_export]
macro_rules! diag {
    ($($t:tt)*) => {
        if $crate::diag::on() {
            $crate::makepad_widgets_core::makepad_platform::makepad_error_log::log!($($t)*);
        }
    };
}
