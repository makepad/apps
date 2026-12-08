//! Counters of the mesh tracer's work, for the harnesses' measurements (`--features trace-counters`): per kind of ray
//! (the eye's looks, the key's rays, the bounce rays, the key rays from a bounce's hit, the mirrored looks, the rest)
//! how many rays, top-level nodes, instances entered, bottom-level nodes and triangles each took, and phase timers.
//! Without the feature every call here is empty and inlined away: the app pays nothing.
//!
//! Each thread counts in its own block (no shared cache line on the hot path); a read sums the blocks.

/// The kinds a ray is counted as.
pub const EYE: usize = 0;
pub const KEY: usize = 1;
pub const BOUNCE: usize = 2;
pub const BOUNCE_KEY: usize = 3;
pub const MIRROR: usize = 4;
pub const OTHER: usize = 5;
pub const KINDS: usize = 6;
pub const KIND_NAMES: [&str; KINDS] = ["eye", "key", "bounce", "bounce_key", "mirror", "other"];

/// What is counted, per kind.
pub const RAYS: usize = 0;
/// Top-level nodes popped and box-tested (`MeshScene::visit`).
pub const TOP_NODES: usize = 1;
/// Instances handed out of a top-level leaf (`visit`'s callback calls).
pub const TOP_ITEMS: usize = 2;
/// Instance boxes tested in a list walk (`MeshScene::among`, `transmit_among`).
pub const LIST_BOXES: usize = 3;
/// Instances entered: the ray turned into its frame and cast down its own hierarchy (`cast_instance`).
pub const ENTERED: usize = 4;
/// Bottom-level nodes popped and box-tested (`cast_in`).
pub const BOTTOM_NODES: usize = 5;
/// Triangles tested in a bottom-level leaf.
pub const TRIS: usize = 6;
/// Sun-map reads standing for an instance (`SunMaps::kept_along` in `passed`).
pub const SUN_READS: usize = 7;
/// Leaf-grid marches (`LeafGrid::depth` in `passed`, `volume`).
pub const GRID_MARCHES: usize = 8;
/// Triangles tested from a tile's laid list (the eye's raster path, `Tracer::tile`).
pub const LAID_TRIS: usize = 9;
/// Rectangles asked whether they hold a texel (`Part::holds` in `Tracer::tile`).
pub const PART_TESTS: usize = 10;
/// Instances asked whether their triangles come within a texel's cone (`instance_within_cone`).
pub const CONE_TESTS: usize = 11;
/// Hits shaded (`Tracer::shade` calls).
pub const SHADED: usize = 12;
/// Rays that found a blocker (any-hit) or a hit (nearest).
pub const HITS: usize = 13;
/// Looks a triangle laid in its instance's frame was weighed for (tested or passed by its bound), eye only.
pub const OWN_LOOKS: usize = 14;
/// Eye looks cast down their framed instances as before (a hit on an edge), and the rests' casts.
pub const FALLBACKS: usize = 15;
pub const REST_CASTS: usize = 16;
pub const WHATS: usize = 17;
pub const WHAT_NAMES: [&str; WHATS] = ["rays", "top_nodes", "top_items", "list_boxes", "entered", "bottom_nodes", "tris", "sun_reads", "grid_marches", "laid_tris", "part_tests", "cone_tests", "shaded", "hits", "own_looks", "fallbacks", "rest_casts"];

#[cfg(feature = "trace-counters")]
mod on {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    pub struct Block(pub [AtomicU64; KINDS * WHATS]);

    static BLOCKS: Mutex<Vec<Arc<Block>>> = Mutex::new(Vec::new());

    thread_local! {
        static MINE: Arc<Block> = {
            let b = Arc::new(Block(std::array::from_fn(|_| AtomicU64::new(0))));
            BLOCKS.lock().unwrap().push(b.clone());
            b
        };
        static KIND: Cell<usize> = const { Cell::new(OTHER) };
    }

    #[inline(always)]
    pub fn add(what: usize, n: u64) {
        let k = KIND.with(|k| k.get());
        MINE.with(|b| b.0[k * WHATS + what].fetch_add(n, Ordering::Relaxed));
    }

    #[inline(always)]
    pub fn set_kind(kind: usize) -> usize {
        KIND.with(|k| k.replace(kind))
    }

    pub fn read() -> [[u64; WHATS]; KINDS] {
        let mut out = [[0u64; WHATS]; KINDS];
        for b in BLOCKS.lock().unwrap().iter() {
            for k in 0..KINDS {
                for w in 0..WHATS {
                    out[k][w] += b.0[k * WHATS + w].load(Ordering::Relaxed);
                }
            }
        }
        out
    }

    pub fn reset() {
        for b in BLOCKS.lock().unwrap().iter() {
            for c in b.0.iter() {
                c.store(0, Ordering::Relaxed);
            }
        }
    }

    pub static MARKS: std::sync::OnceLock<Box<[std::sync::atomic::AtomicU8]>> = std::sync::OnceLock::new();

    #[inline(always)]
    pub fn mark(i: usize) {
        if let Some(marks) = MARKS.get() {
            let k = KIND.with(|k| k.get());
            if let Some(m) = marks.get(i) {
                m.fetch_or(1 << k, Ordering::Relaxed);
            }
        }
    }

    static PHASES: Mutex<Vec<(String, f64)>> = Mutex::new(Vec::new());

    pub fn phase(name: &str, seconds: f64) {
        PHASES.lock().unwrap().push((name.to_string(), seconds));
    }

    pub fn phases() -> Vec<(String, f64)> {
        std::mem::take(&mut *PHASES.lock().unwrap())
    }
}

/// Counts `n` of `what` for the calling thread's current kind.
#[inline(always)]
pub fn add(_what: usize, _n: u64) {
    #[cfg(feature = "trace-counters")]
    on::add(_what, _n);
}

/// Sets the calling thread's kind; the kind it had.
#[inline(always)]
pub fn set_kind(_kind: usize) -> usize {
    #[cfg(feature = "trace-counters")]
    return on::set_kind(_kind);
    #[cfg(not(feature = "trace-counters"))]
    OTHER
}

/// The counters summed over the threads (all zero without the feature).
pub fn read() -> [[u64; WHATS]; KINDS] {
    #[cfg(feature = "trace-counters")]
    return on::read();
    #[cfg(not(feature = "trace-counters"))]
    [[0; WHATS]; KINDS]
}

/// Sets every counter to zero.
pub fn reset() {
    #[cfg(feature = "trace-counters")]
    on::reset();
}

/// Marks instance `i` as one a ray of the calling thread's kind met (seen by the eye, blocking a key ray, met by a
/// bounce...): bit `kind` of its mark, once `track_instances` was called (nothing without the feature).
#[inline(always)]
pub fn mark(_i: usize) {
    #[cfg(feature = "trace-counters")]
    on::mark(_i);
}

/// Starts marking the instances of a scene of `n` (the first call sets the size; later calls are ignored).
pub fn track_instances(_n: usize) {
    #[cfg(feature = "trace-counters")]
    let _ = on::MARKS.set((0.._n).map(|_| std::sync::atomic::AtomicU8::new(0)).collect());
}

/// The instances' marks (empty without the feature or before `track_instances`).
pub fn marks() -> Vec<u8> {
    #[cfg(feature = "trace-counters")]
    return on::MARKS.get().map_or(Vec::new(), |m| m.iter().map(|a| a.load(std::sync::atomic::Ordering::Relaxed)).collect());
    #[cfg(not(feature = "trace-counters"))]
    Vec::new()
}

/// Whether the counters are compiled in.
pub const ON: bool = cfg!(feature = "trace-counters");

/// A phase's time, kept for the harness (nothing without the feature).
#[inline(always)]
pub fn phase(_name: &str, _seconds: f64) {
    #[cfg(feature = "trace-counters")]
    on::phase(_name, _seconds);
}

/// The phases kept since the last call.
pub fn phases() -> Vec<(String, f64)> {
    #[cfg(feature = "trace-counters")]
    return on::phases();
    #[cfg(not(feature = "trace-counters"))]
    Vec::new()
}

/// A timer that keeps its phase when dropped (only with the feature: `Instant::now` is not called without it).
pub struct Phase {
    #[cfg(feature = "trace-counters")]
    name: &'static str,
    #[cfg(feature = "trace-counters")]
    start: std::time::Instant,
}

#[inline(always)]
pub fn timer(_name: &'static str) -> Phase {
    Phase {
        #[cfg(feature = "trace-counters")]
        name: _name,
        #[cfg(feature = "trace-counters")]
        start: std::time::Instant::now(),
    }
}

impl Drop for Phase {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(feature = "trace-counters")]
        on::phase(self.name, self.start.elapsed().as_secs_f64());
    }
}


/// The check of the eye's framed instances (mesh_pass.rs, SUMMIT_CHECK_FRAMED): each look's hit cast as before
/// (`was`) against the hit from the triangles laid in their frame (`now`), counted by how they differ: the same, the
/// same t on another triangle, another t, one of them none. The first few that differ are printed.
#[cfg(feature = "trace-counters")]
pub fn framed_check(was: Option<super::mesh_scene::MeshHit>, now: Option<super::mesh_scene::MeshHit>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    let k = match (was, now) {
        (None, None) => 0,
        (Some(a), Some(b)) if a == b => 0,
        (Some(a), Some(b)) if a.t == b.t => 1,
        (Some(_), Some(_)) => 2,
        (Some(_), None) => 3,
        (None, Some(_)) => 4,
    };
    let n = COUNTS[k].fetch_add(1, Ordering::Relaxed);
    if k != 0 && n < 6 {
        eprintln!("framed check: kind {k}: was {was:?} now {now:?}");
    }
    if k == 0 && n % 50_000_000 == 0 {
        eprintln!("framed check so far: {:?}", COUNTS.iter().map(|c| c.load(Ordering::Relaxed)).collect::<Vec<_>>());
    }
}

/// The harness's eye-only measurement (SUMMIT_EYE_ONLY, with the feature): the hits are found as always and not
/// shaded, so a pass's time is its looks' alone. Always false without the feature.
#[inline(always)]
pub fn eye_only() -> bool {
    #[cfg(feature = "trace-counters")]
    {
        static EYE_ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        return *EYE_ONLY.get_or_init(|| std::env::var("SUMMIT_EYE_ONLY").is_ok());
    }
    #[cfg(not(feature = "trace-counters"))]
    false
}

