//! A thread-local observer for cooperative cancellation polls.

use std::{cell::Cell, marker::PhantomData, rc::Rc};

thread_local! {
    static OBSERVER: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Restores the previous observer on the thread that installed it.
#[must_use]
pub struct ObserverGuard {
    previous: Option<fn()>,
    thread: PhantomData<Rc<()>>,
}

impl Drop for ObserverGuard {
    fn drop(&mut self) {
        OBSERVER.with(|observer| observer.set(self.previous));
    }
}

/// Installs a callback to run once before each cancellation poll on this thread.
pub fn set_poll_observer(f: fn()) -> ObserverGuard {
    ObserverGuard {
        previous: OBSERVER.with(|observer| observer.replace(Some(f))),
        thread: PhantomData,
    }
}

#[inline]
pub(crate) fn observe_poll() {
    if let Some(f) = OBSERVER.with(Cell::get) {
        f();
    }
}

#[cfg(test)]
#[test]
fn poll_observer_runs_once_per_public_poll() {
    use crate::{geom::context::ProofWork, kernel::CancelToken};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let ordinary = CancelToken::new();
    let joined = ordinary.either(&CancelToken::new());
    let observed = joined.observation_only(&ProofWork::new(4096)).unwrap();
    let _observer = set_poll_observer(|| {
        CALLS.fetch_add(1, Ordering::Relaxed);
    });
    for (kind, token) in [("ordinary", ordinary), ("joined", joined), ("observed", observed)] {
        assert!(!token.is_cancelled());
        assert_eq!(CALLS.swap(0, Ordering::Relaxed), 1, "{kind} is_cancelled");
        token.check("observer test").unwrap();
        assert_eq!(CALLS.swap(0, Ordering::Relaxed), 1, "{kind} check");
    }
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0001.
