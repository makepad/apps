
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ENTITIES: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn note(entities: usize) {
        CALLS.fetch_add(1, Relaxed);
        ENTITIES.fetch_add(entities as u64, Relaxed);
    }

    /// The calls and the entities they visited since the last [`take`].
    pub(crate) fn take() -> (u64, u64) {
        (CALLS.swap(0, Relaxed), ENTITIES.swap(0, Relaxed))
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
