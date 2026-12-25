
    std::thread_local! {
        static SHELL_SIGNS_CERTIFIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn count_shell_sign() {
        SHELL_SIGNS_CERTIFIED.with(|c| c.set(c.get().saturating_add(1)));
    }

    pub(crate) fn shell_signs_certified() -> usize {
        SHELL_SIGNS_CERTIFIED.with(std::cell::Cell::get)
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
