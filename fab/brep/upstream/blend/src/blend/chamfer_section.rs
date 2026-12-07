//! A chamfer's offsets on faces that bend in the section: the offsets `r_1`, `r_2`
//! whose point has its feet at the asked setbacks, each the straight line from the edge to its
//! foot on the face's own curve, in the plane square to the edge.
//!
//! [`ChamferDefinition::offsets`](crate::surface::procedural_blend::chamfer::ChamferDefinition)
//! reads the sizes on two straight sections, so a face that bends in the plane square to the
//! edge (a sphere meeting a cylinder, a cylinder meeting a plane along its axis) puts the
//! feet of those offsets at the wrong distances. Here each support is the circle of its normal
//! curvature at the edge, which is the section itself only where the section is a circle or a
//! line (the caller decides that from the faces' kinds), a setback is the straight distance from
//! the edge to its foot on it (a chord of the circle: the foot is `2 asin(kappa d / 2) / kappa`
//! of arc round from the edge), as a drawing dimensions it, and an angle is the angle between the chamfer's line and the tangent of the face the
//! distance is on at that distance's foot. The feet are `F_i = C_i(d_i)` with the offsets'
//! point `P = F_i + r_i m_i(d_i)`, `m_i` the circle's normal towards its centre; two
//! equations for two offsets, solved exactly.
//!
//! Sizes with no chamfer on that section (an angle's line that misses the other face, distances
//! whose feet leave the wedge, a chord longer than the faces allow, offsets whose setbacks on the
//! straight section fold at the wedge) are not an error: [`Section::NoChamfer`] says so, and
//! the caller measures the size on the straight section instead.
//!
//! Not upstream (solidcore's). Deviations: none. No recursion.

use crate::error::{Result, SolidError};
use crate::math::det;
use crate::surface::procedural_blend::chamfer::ChamferSize;

const OP: &str = "blend::chamfer_section";

/// A support's curvature in the section below which the face counts as straight there.
pub(crate) const STRAIGHT: f64 = 1e-12;

type V = [f64; 2];

/// Why a setback has no foot: the face's circle is not that far across.
const LONGER_THAN_ACROSS: &str = "a setback is longer than the face's curve is across";

fn invalid(why: &'static str) -> SolidError {
    SolidError::invalid_input(OP, why)
}

/// What the exact section gives for a chamfer's sizes ([`offsets`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Section {
    /// The offsets `r_1`, `r_2` of the chamfer, the first along support 1.
    Fits([f64; 2]),
    /// No chamfer of these sizes on the section, and why.
    NoChamfer(&'static str),
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: V, b: V) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale(a: V, s: f64) -> V {
    [a[0] * s, a[1] * s]
}

/// One support in the section plane: the edge at the origin, `t` the unit direction into the
/// face, `m` the unit direction towards the other face, `kappa` how far the face bends
/// towards `m` (1/length, negative away from it).
#[derive(Clone, Copy)]
struct Support {
    t: V,
    m: V,
    kappa: f64,
}

impl Support {
    /// The point at arc length `s` along the face from the edge.
    fn point(&self, s: f64) -> V {
        let k = self.kappa;
        let (along, towards) = if k.abs() < STRAIGHT {
            (s, 0.5 * k * s * s)
        } else {
            // 1 - cos(ks) as 2 sin^2(ks / 2): no cancellation for a small bend
            let half = det::sin(0.5 * k * s);
            (det::sin(k * s) / k, 2.0 * half * half / k)
        };
        add(scale(self.t, along), scale(self.m, towards))
    }

    /// The face's unit tangent at arc length `s`, pointing away from the edge.
    fn tangent(&self, s: f64) -> V {
        let a = self.kappa * s;
        add(scale(self.t, det::cos(a)), scale(self.m, det::sin(a)))
    }

    /// The face's unit normal towards its centre of curvature (towards `m` for a straight
    /// face) at arc length `s`.
    fn inward(&self, s: f64) -> V {
        let a = self.kappa * s;
        add(scale(self.m, det::cos(a)), scale(self.t, -det::sin(a)))
    }

    /// The arc length along the face to the point the straight distance `d` from the edge (a
    /// chord `d` of its circle), or `None` where the circle is not `d` across (`|kappa| d > 2`).
    fn arc_at(&self, d: f64) -> Option<f64> {
        let k = self.kappa;
        if k.abs() < STRAIGHT {
            return Some(d);
        }
        let half = 0.5 * k * d;
        // at the diameter itself `half` may round a few ulps past 1
        (half.abs() <= 1.0 + 4.0 * f64::EPSILON).then(|| 2.0 * det::asin(half.clamp(-1.0, 1.0)) / k)
    }

    /// The arc length of the point `p` on the face's circle (from the edge), or `None` where
    /// it falls behind the edge.
    fn arc_of(&self, p: V) -> Option<f64> {
        let k = self.kappa;
        let (x, y) = (dot(p, self.t), dot(p, self.m));
        let s = if k.abs() < STRAIGHT {
            x
        } else {
            det::atan2(k * x, 1.0 - k * y) / k
        };
        (s.is_finite() && s > 0.0).then_some(s)
    }
}

/// The two supports of a wedge `wedge` between them, whose faces bend towards the other face by
/// `kappa`.
fn supports(wedge: f64, kappa: [f64; 2]) -> [Support; 2] {
    let (s, c) = det::sin_cos(wedge);
    [
        Support {
            t: [1.0, 0.0],
            m: [0.0, 1.0],
            kappa: kappa[0],
        },
        Support {
            t: [c, s],
            m: [s, -c],
            kappa: kappa[1],
        },
    ]
}

/// The offsets of the point that stands off `a` and `b` at the feet `fa`, `fb` (arc lengths),
/// at a wedge whose sine and cosine are `sin_cos`.
fn offsets_at(a: &Support, b: &Support, fa: f64, fb: f64, sin_cos: (f64, f64)) -> Section {
    let (ma, mb) = (a.inward(fa), b.inward(fb));
    // r_a m_a - r_b m_b = F_b - F_a
    let rhs = sub(b.point(fb), a.point(fa));
    let det = cross(ma, scale(mb, -1.0));
    if !(det.is_finite() && det.abs() > 1e-12) {
        return Section::NoChamfer("the chamfer's normals at its feet are parallel");
    }
    let ra = cross(rhs, scale(mb, -1.0)) / det;
    let rb = cross(ma, rhs) / det;
    if !(ra.is_finite() && rb.is_finite() && ra > 0.0 && rb > 0.0) {
        return Section::NoChamfer(
            "the chamfer's distances fold on the faces' curves: its feet leave the wedge",
        );
    }
    // The offsets are held as the setbacks on the straight section that give them
    // (`ChamferDefinition::of_offsets`): `(r_b + r_a cos w) / sin w` and `(r_a + r_b cos w) /
    // sin w`. Past a right angle one of them can fall to 0 or below, and no chamfer of the
    // edge's kind holds those offsets.
    let (s, c) = sin_cos;
    let held = [(rb + ra * c) / s, (ra + rb * c) / s];
    if !held.iter().all(|d| d.is_finite() && *d > 0.0) {
        return Section::NoChamfer(
            "the chamfer's offsets put a setback on the straight section behind the edge",
        );
    }
    Section::Fits([ra, rb])
}

/// The arc length along `b` where the ray from `from` along the unit `dir` meets it first.
fn ray_meets(b: &Support, from: V, dir: V) -> Option<f64> {
    let k = b.kappa;
    if k.abs() < STRAIGHT {
        let denom = cross(dir, b.t);
        if denom.abs() < 1e-14 {
            return None;
        }
        let lambda = -cross(from, b.t) / denom;
        return (lambda > 0.0)
            .then(|| b.arc_of(add(from, scale(dir, lambda))))
            .flatten();
    }
    let centre = scale(b.m, 1.0 / k);
    let radius = 1.0 / k.abs();
    let w = sub(from, centre);
    let half = dot(dir, w);
    let disc = half * half - (dot(w, w) - radius * radius);
    if disc.is_nan() || disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let mut hits: Vec<f64> = [-half - root, -half + root]
        .into_iter()
        .filter(|l| *l > 1e-14)
        .collect();
    hits.sort_by(f64::total_cmp);
    hits.into_iter()
        .find_map(|l| b.arc_of(add(from, scale(dir, l))))
}

/// The chord between the feet of equal setbacks `d` (straight distances from the edge), or
/// `None` where a face's circle is not `d` across.
fn chord_at(a: &Support, b: &Support, d: f64) -> Option<f64> {
    let v = sub(b.point(b.arc_at(d)?), a.point(a.arc_at(d)?));
    Some(dot(v, v).sqrt())
}

/// The offsets of a chamfer of `size` between supports of wedge `wedge` (radians, in
/// `(0, pi)`) that bend towards the other face by `kappa` (1/length, per support), the first
/// size along support 1.
///
/// [`Section::NoChamfer`] where the sizes do not fit (an angle's line misses the other face, a
/// chord longer than the faces allow) or fold (an offset not positive, a setback on the straight
/// section not positive).
///
/// # Errors
///
/// `InvalidInput` for a wedge outside `(0, pi)` or a size that is not finite and positive.
pub(crate) fn offsets(wedge: f64, kappa: [f64; 2], size: ChamferSize) -> Result<Section> {
    if !(wedge.is_finite() && wedge > 0.0 && wedge < crate::math::PI) {
        return Err(invalid("the wedge is between 0 and pi"));
    }
    let [a, b] = supports(wedge, kappa);
    let (fa, fb) = match size {
        ChamferSize::Distances([da, db]) => match (a.arc_at(da), b.arc_at(db)) {
            (Some(fa), Some(fb)) => (fa, fb),
            _ => return Ok(Section::NoChamfer(LONGER_THAN_ACROSS)),
        },
        ChamferSize::DistanceAngle { distance, angle } => {
            let Some(fa) = a.arc_at(distance) else {
                return Ok(Section::NoChamfer(LONGER_THAN_ACROSS));
            };
            let from = a.point(fa);
            let toward_edge = scale(a.tangent(fa), -det::cos(angle));
            let up = scale(a.inward(fa), det::sin(angle));
            let dir = add(toward_edge, up);
            let Some(db) = ray_meets(&b, from, dir) else {
                return Ok(Section::NoChamfer(
                    "the chamfer's line does not meet the other face",
                ));
            };
            (fa, db)
        }
        ChamferSize::Chord(c) => {
            // the chord grows from nothing with the equal setbacks: bracket, then bisect
            // no setback passes a curved face's diameter, 2 / |kappa|
            let across = [a.kappa, b.kappa]
                .iter()
                .filter(|k| k.abs() >= STRAIGHT)
                .map(|k| 2.0 / k.abs())
                .fold(f64::INFINITY, f64::min);
            let mut hi = (c / (2.0 * det::sin(0.5 * wedge))).min(across);
            let mut grown = 0;
            loop {
                match chord_at(&a, &b, hi) {
                    Some(x) if x >= c => break,
                    Some(_) if hi < across && grown < 60 && (2.0 * hi).is_finite() => {
                        hi = (2.0 * hi).min(across);
                        grown += 1;
                    }
                    _ => {
                        return Ok(Section::NoChamfer(
                            "the chamfer's chord does not fit the faces",
                        ));
                    }
                }
            }
            let mut lo = 0.0;
            for _ in 0..200 {
                let mid = 0.5 * (lo + hi);
                // up to `hi` every setback has its feet, and the chord grows with it there
                if chord_at(&a, &b, mid).is_some_and(|x| x < c) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let d = 0.5 * (lo + hi);
            match (a.arc_at(d), b.arc_at(d)) {
                (Some(fa), Some(fb)) => (fa, fb),
                _ => return Ok(Section::NoChamfer(LONGER_THAN_ACROSS)),
            }
        }
    };
    if !(fa.is_finite() && fb.is_finite() && fa > 0.0 && fb > 0.0) {
        return Err(invalid("the chamfer's setbacks are positive"));
    }
    Ok(offsets_at(&a, &b, fa, fb, det::sin_cos(wedge)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "chamfer_section_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
