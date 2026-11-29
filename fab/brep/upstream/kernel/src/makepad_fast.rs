//! Per-kernel shortcuts for Fast modelling. A new kernel uses Exact.

use crate::kernel::Kernel;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Proofs the kernel may skip when modelling a part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shortcuts {
    pub line_certification: bool,
    pub trim_carry: bool,
    pub seam_reach: bool,
    pub trim_image: bool,
}

impl Shortcuts {
    pub const EXACT: Self = Self {
        line_certification: false,
        trim_carry: false,
        seam_reach: false,
        trim_image: false,
    };
    pub const FAST: Self = Self {
        line_certification: true,
        trim_carry: true,
        seam_reach: true,
        trim_image: true,
    };
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Gate {
    LineCertification = 0,
    TrimCarry = 1,
    SeamReach = 2,
    TrimImage = 3,
}

/// The flags and how often each gate fired. Shared with the cache kernels of one operation.
#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    shortcuts: Shortcuts,
    hits: Arc<[AtomicU64; 4]>,
}

pub(crate) fn skips(k: &Kernel, g: Gate) -> bool {
    let state = &k.caches.fast;
    let skip = match g {
        Gate::LineCertification => state.shortcuts.line_certification,
        Gate::TrimCarry => state.shortcuts.trim_carry,
        Gate::SeamReach => state.shortcuts.seam_reach,
        Gate::TrimImage => state.shortcuts.trim_image,
    };
    if skip {
        state.hits[g as usize].fetch_add(1, Ordering::Relaxed);
    }
    skip
}

/// Sets the flags and starts a fresh set of counters.
pub fn set_shortcuts(k: &mut Kernel, s: Shortcuts) {
    k.caches.fast = State { shortcuts: s, ..State::default() };
}

/// Returns the flags for this kernel.
pub fn shortcuts(k: &Kernel) -> Shortcuts {
    k.caches.fast.shortcuts
}

/// Returns the counts in line certification, trim carry, seam reach and trim image order.
pub fn hits(k: &Kernel) -> [u64; 4] {
    std::array::from_fn(|i| k.caches.fast.hits[i].load(Ordering::Relaxed))
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0008.
