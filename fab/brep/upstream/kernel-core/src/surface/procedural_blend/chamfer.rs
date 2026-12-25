//! A chamfer's sizes as its definition keeps them (#2486): two distances, a distance and an
//! angle, or a chord, with the wedge angle they were converted at. A chamfer is the section
//! generator's order 0, the straight chord between the feet of a point that stands off the
//! two supports by the offsets `r_1`, `r_2` (the ball's offsets); the sizes say what those
//! offsets were asked as.
//!
//! In the plane square to the edge, the supports meet at the wedge angle `alpha` (the angle
//! between the two setback rays, `0 < alpha < pi`). A point at signed distance `r_1` off support
//! 1 and `r_2` off support 2 has its feet at the setbacks
//!
//! `d_1 = (r_2 + r_1 cos alpha) / sin alpha`, `d_2 = (r_1 + r_2 cos alpha) / sin alpha`
//!
//! from the edge, along supports 1 and 2, so `r_1 = (d_2 - d_1 cos alpha) / sin alpha` and
//! `r_2 = (d_1 - d_2 cos alpha) / sin alpha`. Positive offsets point into the wedge.
//! The normals at two valid feet can meet outside an acute wedge. The chord still joins
//! the two setback rays inside the wedge. A distance `d` along support 1 and
//! the chamfer's angle `theta` to it set `d_2 = d sin theta / sin(alpha + theta)` (the
//! triangle of the edge and the two feet), `alpha + theta < pi`; a chord `c` has equal
//! setbacks `d = c / (2 sin(alpha / 2))`.
//!
//! Between planes `alpha` is the planes' angle, and the sizes hold all along the edge.
//! Elsewhere they hold where the wedge was measured: the offsets, not the setbacks, are
//! what the definition keeps along the edge. Edges of one size on a tangent chain are one
//! chamfer, so one pair of offsets, and their rails meet where the edges run on into each
//! other: its wedge is that of its edges between planes, on which the sizes then hold all
//! along. Without one it is the narrowest of its edges' wedges, whose offsets are the
//! smallest. On a closed chain each edge's wedge is taken where it is narrowest along the
//! edge, found by the same enclosures (`blend::chamfer_side::narrowest_wedge_station`, to
//! within its search's gap; the middle where the faces cannot be enclosed), not at its
//! middle, which its vertices place, and a closed face's seam places those (#25530): a
//! setback is then nowhere much past its size. An open chain's edges are still measured at
//! their middles, as before #25530 (its narrowest is a separate change), so a setback can
//! run well past its size where the wedge narrows (about 4 times on the tangent bore of
//! `fillets/14283-chamfer-tangent-bore-edges`). Unequal sizes can fold at it, so it
//! moves up to the least wedge at which the smallest setback keeps a thousand edge tolerances
//! at the chain's widest wedge, bounded from above by enclosures of the faces' normals along
//! each edge (`blend::chamfer_side::widest_wedge_bound`), not by samples. The sizes drift. A rim whose wedge runs from 63.4 to
//! 116.6 degrees, asked 1 and 2, is measured at 86.4 and has setbacks from 0.01 to 1.95 and
//! from 1.73 to 2.61. Setbacks that hold at every station are another definition, a record
//! kind not built yet (`record::ChamferKindRecord::Setbacks`, its station in
//! `blend::fillet_section::setback_station`). Edges between planes of different wedges have
//! no one pair. A chain of equal setbacks uses the local wedge on the intervening curved
//! supports: if the signed unit normals at the feet have dot product q, the common offset is
//! d sqrt((1 + q) / (1 - q)). One of a distance and an angle keeps both at every station
//! there too ([`HeldAngle`]): the setback along the other support then follows the wedge.
//!
//! Not upstream (solidcore's, #2486). Deviations: none. No recursion.

use crate::error::{Result, SolidError};
use crate::math::det;
use crate::math::PI;

const OP: &str = "surface::procedural_blend::chamfer";

/// How a chamfer's size was asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChamferSize {
    /// The setbacks from the edge along supports 1 and 2 (equal distances: the same twice).
    Distances([f64; 2]),
    /// The setback from the edge along support 1, and the angle (radians) between the
    /// chamfer and support 1.
    DistanceAngle {
        /// The setback along support 1.
        distance: f64,
        /// The chamfer's angle to support 1, `0 < angle < pi - wedge`.
        angle: f64,
    },
    /// The chord between the rails (equal setbacks; `SmApiChamferFillet`'s distance).
    Chord(f64),
}

impl ChamferSize {
    /// The larger of the two setbacks these sizes give at a right wedge (module docs:
    /// `d_2 = d tan theta` for a distance and an angle, `c / sqrt 2` for a chord): how far the
    /// chamfer reaches from its edge where the supports meet square. An angle the right wedge
    /// does not take (`theta >= pi / 2`) reaches its distance.
    pub fn right_wedge_reach(&self) -> f64 {
        match *self {
            Self::Distances([a, b]) => a.max(b),
            Self::DistanceAngle { distance, angle } if angle < PI / 2.0 => {
                distance.max(distance * det::tan(angle))
            }
            Self::DistanceAngle { distance, .. } => distance,
            Self::Chord(c) => c / std::f64::consts::SQRT_2,
        }
    }
}

/// A distance along one support and the chamfer's angle to it, held at every station.
///
/// With the tangent planes' wedge `w` (`p` the dot of the inward unit normals at the feet, so
/// `cos w = -p` and `sin w = s = sqrt(1 - p^2)`) the other setback is
/// `d sin theta / sin(w + theta)`, and [`ChamferDefinition::station_offsets`]' formulas reduce
/// to
///
/// `r = d (s sin theta + p cos theta) / D` on the distance's support,
/// `r = d cos theta / D` on the other, `D = sin(w + theta) = s cos theta - p sin theta`.
///
/// The second is positive below `theta = pi / 2`. The first is positive only past
/// `w + theta = pi / 2`: at it the chamfer is square to the other support, so the normals at the
/// feet meet on the distance's support, and below it they meet behind that support. The chamfer
/// is the same finite chord all along, so its offset there is 0, then negative (away from the
/// other support).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldAngle {
    /// The setback along the support the angle is measured from.
    pub distance: f64,
    /// The chamfer's angle to that support, radians.
    pub angle: f64,
    /// Whether that support is support 2.
    pub second: bool,
}

impl HeldAngle {
    /// The two offsets (supports 1 and 2) at a station whose inward unit normals have the dot
    /// `p`, and their derivatives with respect to `p`: `d / (s D^2)` on the distance's support
    /// and `d cos theta (sin theta + p cos theta / s) / D^2` on the other.
    ///
    /// # Errors
    ///
    /// `InvalidInput` where the normals are parallel, the angle does not fit in the wedge or
    /// is not below a right one.
    pub fn station_offsets(self, p: f64) -> Result<([f64; 2], [f64; 2])> {
        let (sin, cos) = det::sin_cos(self.angle);
        let d = self.distance;
        let q = 1.0 - p * p;
        let s = q.sqrt();
        let across = s * cos - p * sin;
        let own = d * (s * sin + p * cos) / across;
        let other = d * cos / across;
        let d_own = d / (s * across * across);
        let d_other = d * cos * (sin + p * cos / s) / (across * across);
        let fits = q > 0.0 && across > 0.0 && other > 0.0;
        if !(fits && [own, other, d_own, d_other].iter().all(|v| v.is_finite())) {
            return Err(SolidError::invalid_input(
                OP,
                "a station's distance and angle have offsets only where the chamfer meets both tangent planes",
            ));
        }
        Ok(if self.second {
            ([other, own], [d_other, d_own])
        } else {
            ([own, other], [d_own, d_other])
        })
    }
}

/// A station's two offsets as one positive radius and each support's signed multiple of it
/// ([`StationSize::scale`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationScale {
    /// The offset that is positive at every station.
    pub radius: f64,
    /// Its derivative with respect to the inward unit normals' dot.
    pub d_radius: f64,
    /// Each support's offset over the radius, one of them 1.
    pub weights: [f64; 2],
    /// Their derivatives with respect to that dot.
    pub d_weights: [f64; 2],
}

/// What a chamfer holds at every station, where its offsets follow the local wedge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StationSize {
    /// The setbacks along supports 1 and 2.
    Setbacks([f64; 2]),
    /// A setback and the angle to its support.
    Angle(HeldAngle),
}

impl StationSize {
    /// The offsets at a station whose inward unit normals have the dot `p`, and their
    /// derivatives with respect to `p`.
    ///
    /// # Errors
    ///
    /// Those of [`ChamferDefinition::station_offsets`] and [`HeldAngle::station_offsets`].
    pub fn offsets(self, p: f64) -> Result<([f64; 2], [f64; 2])> {
        match self {
            Self::Setbacks(d) => ChamferDefinition::station_offsets(d, p),
            Self::Angle(held) => held.station_offsets(p),
        }
    }

    /// The support (0 or 1) whose offset is positive wherever the size fits, the radius of
    /// [`Self::scale`]: support 1's for setbacks, the one the angle is not measured from for a
    /// distance and an angle ([`HeldAngle`]).
    #[must_use]
    pub const fn radius_support(self) -> usize {
        match self {
            Self::Angle(HeldAngle { second: false, .. }) => 1,
            _ => 0,
        }
    }

    /// [`Self::offsets`] as multiples of the offset of [`Self::radius_support`]. For a distance
    /// and an angle the other one's multiple is `s tan theta + p`, its derivative
    /// `1 - p tan theta / s`.
    ///
    /// # Errors
    ///
    /// Those of [`Self::offsets`].
    pub fn scale(self, p: f64) -> Result<StationScale> {
        let ([r1, r2], [d1, d2]) = self.offsets(p)?;
        Ok(match self {
            Self::Setbacks([a, b]) => {
                let den = b + p * a;
                StationScale {
                    radius: r1,
                    d_radius: d1,
                    weights: [1.0, (a + p * b) / den],
                    d_weights: [0.0, (b * b - a * a) / (den * den)],
                }
            }
            Self::Angle(held) => {
                let (sin, cos) = det::sin_cos(held.angle);
                let (tan, s) = (sin / cos, (1.0 - p * p).sqrt());
                let (w, dw) = (s * tan + p, 1.0 - p * tan / s);
                if held.second {
                    StationScale {
                        radius: r1,
                        d_radius: d1,
                        weights: [1.0, w],
                        d_weights: [0.0, dw],
                    }
                } else {
                    StationScale {
                        radius: r2,
                        d_radius: d2,
                        weights: [w, 1.0],
                        d_weights: [dw, 0.0],
                    }
                }
            }
        })
    }

    /// Whether both offsets are the same at every station (equal setbacks).
    #[must_use]
    pub fn one_offset(self) -> bool {
        matches!(self, Self::Setbacks([a, b]) if a == b)
    }
}

/// What of a chamfer's size its offsets preserve along the edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// The offsets themselves: the size holds where the wedge was measured.
    Offsets,
    /// The two setbacks, at every station.
    Setbacks,
    /// The distance and the angle, at every station; `second`: from support 2.
    Angle { second: bool },
}

/// A chamfer's sizes and the wedge angle they were converted to offsets at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChamferDefinition {
    /// The sizes as asked.
    pub size: ChamferSize,
    /// The angle between the supports at the edge, inside the wedge the chamfer cuts
    /// across, `0 < wedge < pi`.
    pub wedge: f64,
    /// Whether the two offsets follow the local wedge to preserve the size on the supports.
    held: Held,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

impl ChamferDefinition {
    /// Not upstream (#20158): writes every field of this chamfer definition into `d`.
    pub(crate) fn content(&self, d: &mut crate::geom::content::Digest) {
        let Self { size, wedge, held } = self;
        match size {
            ChamferSize::Distances([a, b]) => {
                d.tag(1);
                d.f64(*a);
                d.f64(*b);
            }
            ChamferSize::DistanceAngle { distance, angle } => {
                d.tag(2);
                d.f64(*distance);
                d.f64(*angle);
            }
            ChamferSize::Chord(c) => {
                d.tag(3);
                d.f64(*c);
            }
        }
        d.f64(*wedge);
        d.bool(*held != Held::Offsets);
        if let Held::Angle { second } = held {
            d.bool(*second);
        }
    }

    /// The sizes at the wedge `wedge`, checked: every size finite and positive, the wedge
    /// and the angle inside their ranges.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a size that is not finite and positive, a wedge outside
    /// `(0, pi)`, or an angle outside `(0, pi - wedge)`.
    pub fn new(size: ChamferSize, wedge: f64) -> Result<Self> {
        let definition = Self {
            size,
            wedge,
            held: Held::Offsets,
        };
        definition.validate()?;
        Ok(definition)
    }

    /// Check the public size and wedge against the kind of chamfer being stored.
    pub(super) fn validate(&self) -> Result<()> {
        let wedge = self.wedge;
        if !(wedge.is_finite() && wedge > 0.0 && wedge < PI) {
            return Err(SolidError::invalid_input(
                OP,
                "a chamfer's wedge angle is between 0 and pi",
            ));
        }
        let sizes_ok = match self.size {
            ChamferSize::Distances([a, b]) => positive(a) && positive(b),
            ChamferSize::DistanceAngle { distance, angle } => {
                positive(distance) && positive(angle) && angle + wedge < PI
            }
            ChamferSize::Chord(c) => positive(c),
        };
        if !sizes_ok {
            return Err(SolidError::invalid_input(
                OP,
                "a chamfer's sizes are finite and positive, its angle less than pi less the wedge's",
            ));
        }
        let held_ok = match self.held {
            Held::Offsets => true,
            Held::Setbacks => matches!(self.size, ChamferSize::Distances(_)),
            Held::Angle { .. } => matches!(self.size, ChamferSize::DistanceAngle { .. }),
        };
        if !held_ok {
            return Err(SolidError::invalid_input(
                OP,
                "a local wedge needs two positive setbacks, or a distance and an angle",
            ));
        }
        Ok(())
    }

    /// Hold the setbacks in the tangent planes at every pair of support feet (the first
    /// along support 1, the second along support 2). The stored wedge describes the reference
    /// section for reporting the sizes.
    pub fn at_every_station(mut self) -> Result<Self> {
        self.held = Held::Setbacks;
        self.validate()?;
        Ok(self)
    }

    /// Hold the distance and the angle in the tangent planes at every pair of support feet,
    /// both measured from support 1, or from support 2 where `second`. The stored wedge
    /// describes the reference section for reporting the sizes. No record or database code
    /// keeps such a definition: a face built by it is its certified net.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a size of another kind.
    pub fn angle_at_every_station(mut self, second: bool) -> Result<Self> {
        self.held = Held::Angle { second };
        self.validate()?;
        Ok(self)
    }

    /// The chamfer this one is where the supports' wedge is `wedge` all along, by a definition
    /// a record keeps.
    ///
    /// # Errors
    ///
    /// Those of [`Self::new`].
    pub fn at_wedge(self, wedge: f64) -> Result<Self> {
        match self.held {
            Held::Offsets => Self::new(self.size, wedge),
            Held::Setbacks => Self::new(self.size, wedge)?.at_every_station(),
            Held::Angle { second } => {
                let there = Self::new(self.size, wedge)?.angle_at_every_station(second)?;
                Self::new(ChamferSize::Distances(there.setbacks()), wedge)
            }
        }
    }

    /// What the chamfer holds at every station, `None` where it keeps its offsets.
    #[must_use]
    pub fn station_size(self) -> Option<StationSize> {
        match (self.held, self.size) {
            (Held::Setbacks, ChamferSize::Distances(d)) => Some(StationSize::Setbacks(d)),
            (Held::Angle { second }, ChamferSize::DistanceAngle { distance, angle }) => {
                Some(StationSize::Angle(HeldAngle {
                    distance,
                    angle,
                    second,
                }))
            }
            _ => None,
        }
    }

    /// The setback that fixes the rolling radius at each station, if specified and the same
    /// on both supports.
    #[must_use]
    pub fn constant_setback(self) -> Option<f64> {
        match self.size {
            ChamferSize::Distances([a, b]) if self.held == Held::Setbacks && a == b => Some(a),
            _ => None,
        }
    }

    /// The setbacks held at each station (along supports 1 and 2), if specified: equal ones as
    /// [`Self::constant_setback`], or two that differ.
    #[must_use]
    pub fn station_setbacks(self) -> Option<[f64; 2]> {
        match self.size {
            ChamferSize::Distances(d) if self.held == Held::Setbacks => Some(d),
            _ => None,
        }
    }

    /// The offsets of the setbacks `[d1, d2]` (along supports 1 and 2) at a station whose
    /// inward unit normals have the dot `p`, and their derivatives with respect to `p`. The
    /// normals' angle is the supplement of the tangent planes' wedge `w` (`cos w = -p`,
    /// `sin w = sqrt(1 - p^2)`), and [`Self::of_offsets`] inverted gives
    /// `r1 = (d2 + p d1) / sqrt(1 - p^2)`, `r2 = (d1 + p d2) / sqrt(1 - p^2)`, so
    /// `dr1/dp = r2 / (1 - p^2)` and `dr2/dp = r1 / (1 - p^2)`. Equal setbacks give
    /// `r = d tan(w / 2)` on both.
    ///
    /// # Errors
    ///
    /// `InvalidInput` where the normals are parallel (`|p| >= 1`: the tangent planes meet
    /// in no line, or are one plane) or an offset is not positive.
    pub fn station_offsets(setbacks: [f64; 2], p: f64) -> Result<([f64; 2], [f64; 2])> {
        let [d1, d2] = setbacks;
        let q = 1.0 - p * p;
        let s = q.sqrt();
        let r = [(d2 + p * d1) / s, (d1 + p * d2) / s];
        let dr = [r[1] / q, r[0] / q];
        if !(q > 0.0 && r.iter().chain(&dr).all(|v| v.is_finite()) && r[0] > 0.0 && r[1] > 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "a station's setbacks have positive offsets only where its tangent planes meet in a line",
            ));
        }
        Ok((r, dr))
    }

    /// The sizes of the chamfer of `offsets` at `wedge`: its two setbacks.
    ///
    /// # Errors
    ///
    /// Those of [`Self::new`] (an offset that is not positive gives a setback that may
    /// not be).
    pub fn of_offsets(offsets: [f64; 2], wedge: f64) -> Result<Self> {
        let [r1, r2] = offsets;
        let (s, c) = det::sin_cos(wedge);
        Self::new(
            ChamferSize::Distances([(r2 + r1 * c) / s, (r1 + r2 * c) / s]),
            wedge,
        )
    }

    /// The setbacks from the edge along supports 1 and 2.
    #[must_use]
    pub fn setbacks(&self) -> [f64; 2] {
        match self.size {
            ChamferSize::Distances(d) => d,
            ChamferSize::DistanceAngle { distance, angle } => {
                let other = distance * det::sin(angle) / det::sin(self.wedge + angle);
                if self.held == (Held::Angle { second: true }) {
                    [other, distance]
                } else {
                    [distance, other]
                }
            }
            ChamferSize::Chord(c) => {
                let d = c / (2.0 * det::sin(0.5 * self.wedge));
                [d, d]
            }
        }
    }

    /// The signed normal offsets to the intersection of the normals at the two feet.
    /// Each offset is positive towards the other support's setback ray.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for invalid sizes or a wedge outside `(0, pi)`, a computed setback
    /// that underflows to zero, or a conversion that overflows.
    pub fn offsets(&self) -> Result<[f64; 2]> {
        self.validate()?;
        let [d1, d2] = self.setbacks();
        let (s, c) = det::sin_cos(self.wedge);
        let r = [(d2 - d1 * c) / s, (d1 - d2 * c) / s];
        if !(positive(d1) && positive(d2) && r[0].is_finite() && r[1].is_finite()) {
            return Err(SolidError::invalid_input(
                OP,
                "the chamfer needs finite offsets and positive finite setbacks",
            ));
        }
        Ok(r)
    }

    /// Whether the two radius lengths match this chamfer at its reference wedge.
    /// The tracer carries the direction towards the centre separately from its radius lengths.
    #[must_use]
    pub fn holds(&self, lengths: [f64; 2]) -> bool {
        let Ok(r) = self.offsets() else {
            return false;
        };
        lengths.iter().all(|&b| b >= 0.0) && self.matches_offsets(r.map(f64::abs), lengths)
    }

    /// Retain the radius lengths the tracer actually used and sign them in the reference wedge.
    pub(crate) fn signed_lengths(&self, lengths: [f64; 2]) -> Result<[f64; 2]> {
        let [a, b] = self.offsets()?;
        Ok([lengths[0].copysign(a), lengths[1].copysign(b)])
    }

    /// A stored constant-offset chord records which side of each setback ray the centre was on.
    pub(crate) fn holds_signed(&self, offsets: [f64; 2]) -> bool {
        let Ok(reference) = self.offsets() else {
            return false;
        };
        reference
            .iter()
            .zip(offsets)
            .all(|(&a, b)| a.signum() == b.signum() || (a == 0.0 && b == 0.0))
            && self.matches_offsets(reference, offsets)
    }

    pub(super) fn matches_offsets(&self, reference: [f64; 2], measured: [f64; 2]) -> bool {
        let [d1, d2] = self.setbacks();
        // The conversion rounds several operations on the setbacks, then divides by sin(wedge).
        let room = (64.0 * f64::EPSILON * d1 + 64.0 * f64::EPSILON * d2) / det::sin(self.wedge);
        reference
            .iter()
            .zip(measured)
            .all(|(&a, b)| b.is_finite() && (a - b).abs() <= room)
    }

    /// The chamfer scaled by `factor` (a uniform scale): its lengths scale, its angles
    /// stay.
    #[must_use]
    pub fn scaled(&self, factor: f64) -> Self {
        let size = match self.size {
            ChamferSize::Distances([a, b]) => ChamferSize::Distances([a * factor, b * factor]),
            ChamferSize::DistanceAngle { distance, angle } => ChamferSize::DistanceAngle {
                distance: distance * factor,
                angle,
            },
            ChamferSize::Chord(c) => ChamferSize::Chord(c * factor),
        };
        Self {
            size,
            wedge: self.wedge,
            held: self.held,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "chamfer_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
