//! A kernel case's expected measure, a volume or an area (`expected.json`'s `volume_mm3` and
//! `area_mm2`), and the rule a measured value meets it by. SolidCraft's kernel rig
//! (`solidcraft-cli kernel-cases`) and solidcore's replay of its corpus
//! (`solidcore-ops/tests/kernel_cases.rs`) both grade with [`ExpectedMeasure::admits`], so a case
//! passes or fails on the same rule in either.

use serde::{Deserialize, Serialize};

/// The relative tolerance a measure is graded with when a case states none (`tolerance.rel`).
pub const DEFAULT_REL: f64 = 1e-3;

/// The relative accuracy SolidCraft's rig and solidcore's replay measure a volume or an area at:
/// the finest the kernel's integration takes (SMLib's mass properties and solidcore-ops'
/// `Body::mass_properties` clamp below it).
pub const MEASURE_ACCURACY: f64 = 1e-8;

/// What a case expects of a measure: a value, or an inclusive range `[min, max]` where analysis
/// only bounds it (a cut removes at most its tool's volume). Written in a case as a number or a
/// two-number list.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExpectedMeasure {
    /// The value, graded within a relative tolerance.
    Value(f64),
    /// The least and the greatest value, both included, not widened by the tolerance.
    Range([f64; 2]),
}

impl ExpectedMeasure {
    /// Whether `got`, measured at the relative accuracy `accuracy`, meets this at the relative
    /// tolerance `rel`: within `rel + accuracy` times the expected value's size, taken as at least
    /// 1 so that a value near 0 (a sheet's volume) is graded to `rel + accuracy` itself; or inside
    /// the range, its ends included. The result's true measure is within `rel` of the value, and
    /// the measurement within `accuracy` of the true measure, so `got` is within their sum: a
    /// tolerance as fine as the measurement still admits an exact result. A `got` that is not
    /// finite meets nothing, and a range whose ends are out of order holds nothing.
    #[must_use]
    pub fn admits(self, got: f64, rel: f64, accuracy: f64) -> bool {
        if !got.is_finite() {
            return false;
        }
        match self {
            Self::Value(want) => (got - want).abs() <= (rel + accuracy) * want.abs().max(1.0),
            Self::Range([lo, hi]) => lo <= got && got <= hi,
        }
    }
}

#[cfg(test)]
#[path = "expected_measure_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
