//! Per-kernel shortcuts for Fast modelling. A new kernel uses Exact.

use crate::curve::curve::{Curve, CurveKind};
use crate::geom::extent3d::Extent3d;
use crate::kernel::Kernel;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Proofs the kernel may skip when modelling a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcuts {
    pub line_certification: bool,
    pub trim_carry: bool,
    pub seam_reach: bool,
    pub trim_image: bool,
    pub blend_certification: bool,
    /// Minimum 3D trim span for the trim-image shortcut, in zone tolerances.
    pub trim_floor: u32,
}

impl Shortcuts {
    pub const EXACT: Self = Self {
        line_certification: false,
        trim_carry: false,
        seam_reach: false,
        trim_image: false,
        blend_certification: false,
        trim_floor: 10_000,
    };
    pub const FAST: Self = Self {
        line_certification: true,
        trim_carry: true,
        seam_reach: true,
        trim_image: true,
        blend_certification: true,
        trim_floor: Self::EXACT.trim_floor,
    };
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self::EXACT
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Gate {
    LineCertification = 0,
    TrimCarry = 1,
    SeamReach = 2,
    TrimImage = 3,
    BlendCertification = 4,
}

/// The flags and how often each gate fired. Shared with the cache kernels of one operation.
#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    shortcuts: Shortcuts,
    hits: Arc<[AtomicU64; 5]>,
}

pub(crate) fn skips(k: &Kernel, g: Gate) -> bool {
    let state = &k.caches.fast;
    let skip = match g {
        Gate::LineCertification => state.shortcuts.line_certification,
        Gate::TrimCarry => state.shortcuts.trim_carry,
        Gate::SeamReach => state.shortcuts.seam_reach,
        Gate::TrimImage => state.shortcuts.trim_image,
        Gate::BlendCertification => state.shortcuts.blend_certification,
    };
    if skip {
        state.hits[g as usize].fetch_add(1, Ordering::Relaxed);
    }
    skip
}

/// The endpoints' 3D box lies inside the trim's box. Include the midpoint when
/// the ends alone do not establish the span (in particular on a closed edge).
/// For procedural curves or unavailable points, keep the proof.
pub(crate) fn trim_spans_floor(k: &Kernel, curve: &Curve, [lo, hi]: [f64; 2]) -> bool {
    let floor = k.caches.fast.shortcuts.trim_floor;
    if floor == 0 {
        return true;
    }
    if !matches!(
        curve.kind(),
        CurveKind::Line(_) | CurveKind::BSpline(_) | CurveKind::Hermite(_)
            | CurveKind::Ellipse(_) | CurveKind::Hyperbola(_) | CurveKind::Parabola(_)
            | CurveKind::Conic(_)
    ) {
        return false;
    }
    let threshold = f64::from(floor) * k.tolerances.zone_tol_3d;
    let point = |t| curve.evaluate_point(k, t).ok().filter(|p| !p.is_undef());
    let (Some(a), Some(b)) = (point(lo), point(hi)) else { return false };
    let mut bounds = Extent3d::from_points(a, b);
    if bounds.max_length() >= threshold {
        return true;
    }
    let Some(mid) = point(lo.midpoint(hi)) else { return false };
    bounds.add_point(mid);
    bounds.max_length() >= threshold
}

/// Sets the flags and starts a fresh set of counters.
pub fn set_shortcuts(k: &mut Kernel, s: Shortcuts) {
    k.caches.fast = State { shortcuts: s, ..State::default() };
}

/// Returns the flags for this kernel.
pub fn shortcuts(k: &Kernel) -> Shortcuts {
    k.caches.fast.shortcuts
}

/// Counts in line certification, trim carry, seam reach and trim image order.
pub fn hits(k: &Kernel) -> [u64; 4] {
    std::array::from_fn(|i| k.caches.fast.hits[i].load(Ordering::Relaxed))
}

/// Count of blend span certifications answered by the Fast numerical check.
pub fn blend_certification_hits(k: &Kernel) -> u64 {
    k.caches.fast.hits[Gate::BlendCertification as usize].load(Ordering::Relaxed)
}
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0008, patch 0016.
