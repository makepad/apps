//! How exactly a drawn curve stands for its source: the accuracy a drawing or section carries
//! with each curve, as data. Scaling it with a view is ops' (`solidcore_ops::hlr::scaled`).

use serde::{Deserialize, Serialize};

/// How exactly a drawn curve stands for its source.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveAccuracy {
    /// An analytic representation without fitting; not a certificate about the source or
    /// topology.
    Analytic,
    /// A producer-established bound, not merely a requested fitting tolerance.
    Bounded {
        /// The bound (mm).
        max_deviation_mm: f64,
    },
    /// A deviation measured at samples only, with no bound between them. Zero remains sampled.
    Sampled {
        /// The largest deviation measured (mm).
        max_sample_deviation_mm: f64,
    },
}

#[cfg(test)]
#[path = "accuracy_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, T1.
