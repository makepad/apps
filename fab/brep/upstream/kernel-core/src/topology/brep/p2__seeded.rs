
    use std::cell::Cell;

    thread_local! {
        static CALLS: Cell<u64> = const { Cell::new(0) };
        static ENTITIES: Cell<u64> = const { Cell::new(0) };
    }

    pub(crate) fn note(entities: usize) {
        CALLS.with(|c| c.set(c.get() + 1));
        ENTITIES.with(|c| c.set(c.get() + entities as u64));
    }

    /// The calls and the entities this thread visited since the last [`take`].
    pub(crate) fn take() -> (u64, u64) {
        (
            CALLS.with(|c| c.replace(0)),
            ENTITIES.with(|c| c.replace(0)),
        )
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
