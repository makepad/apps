
    use std::cell::Cell;

    /// What a test forces; the default forces nothing.
    #[derive(Clone, Copy, Default)]
    pub(super) struct SeamFaults {
        /// Mark the face's internal seams for replacement and the face as needing completion.
        pub(super) force_redundant: bool,
        /// The deleting attempt reports that it inserted no seam.
        pub(super) first_inserts_nothing: bool,
        /// The retained-seam attempt fails with a cancellation once it has edited the body.
        pub(super) retained_cancelled: bool,
    }

    thread_local! {
        pub(super) static FAULTS: Cell<SeamFaults> = const {
            Cell::new(SeamFaults {
                force_redundant: false,
                first_inserts_nothing: false,
                retained_cancelled: false,
            })
        };
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
