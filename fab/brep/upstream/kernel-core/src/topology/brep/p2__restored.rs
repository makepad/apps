
    use std::cell::Cell;

    thread_local! {
        static CALLS: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn note() {
        CALLS.with(|c| c.set(c.get() + 1));
    }

    /// The calls on this thread since the last [`take`].
    pub(crate) fn take() -> u64 {
        CALLS.with(|c| c.replace(0))
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
