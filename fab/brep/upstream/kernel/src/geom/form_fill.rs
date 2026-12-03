//! Compatible rational boundary rows blended into a bounded Coons tensor net.
//! Boundary rows are used without fitting; bottom/top controls own tolerated corner joins.
use crate::error::nurbs::NurbsFailure;
use crate::{Result, SolidError, Vec3};

pub mod basis;
pub mod linkage;
pub mod quad_cap;
pub mod rechart;
pub mod regularity;

const OP: &str = "geom::form_fill::coons";
const MAX_POINTS: usize = 1 << 20;
const CORNER_JOIN_MM: f64 = 1e-9;
const CORNER_WEIGHT_ULPS: f64 = 256.0 * f64::EPSILON;

/// Scale the fairing weight by the tolerance relative to the extent of all
/// control and guide points. With no guide constraints, use ordinary fairing.
pub fn guide_regularization(
    controls: impl Iterator<Item = Vec3>,
    mut guides: impl Iterator<Item = Vec3>,
    tolerance: f64,
) -> f64 {
    const UNCONSTRAINED: f64 = 1e-7;
    let Some(first) = guides.next() else {
        return UNCONSTRAINED;
    };
    let mut extent = crate::geom::extent3d::Extent3d::from_point(first);
    for point in controls.chain(guides) {
        extent.add_point(point);
    }
    UNCONSTRAINED.min(0.01 * tolerance / extent.min().distance(extent.max()).max(tolerance))
}

/// Cartesian net plus its separately retained positive weights.
pub struct CoonsNet {
    /// U-varying-fastest Cartesian controls.
    pub points: Vec<Vec3>,
    /// Positive homogeneous weights.
    pub weights: Vec<f64>,
    /// Whether any weight differs from one.
    pub rational: bool,
}

fn bad(reason: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation: OP,
        reason,
    }
}

fn reserved<T>(count: usize) -> Result<Vec<T>> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(count)
        .map_err(|_| SolidError::nurbs(OP, NurbsFailure::Memory))?;
    Ok(output)
}

fn greville(degree: usize, knots: &[f64]) -> Result<Vec<f64>> {
    let count = basis::validate_space(degree, knots)?;
    if knots.first() != Some(&0.0) || knots.last() != Some(&1.0) {
        return Err(bad(
            "Coons knot domains must be normalized to the unit interval",
        ));
    }
    let mut stations = reserved(count)?;
    for i in 0..count {
        let row = knots
            .get(i + 1..=i + degree)
            .ok_or_else(|| bad("incomplete Coons knot support"))?;
        let value = row.iter().sum::<f64>() / degree as f64;
        if !value.is_finite() {
            return Err(bad("nonfinite Coons station"));
        }
        stations.push(value);
    }
    Ok(stations)
}

fn blend(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    let mut output = [0.; 4];
    for (out, (a, b)) in output.iter_mut().zip(a.into_iter().zip(b)) {
        *out = a * (1. - t) + b * t;
    }
    output
}

fn compatible_corner(a: [f64; 4], b: [f64; 4]) -> bool {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    Vec3::new(ax / aw, ay / aw, az / aw).distance(Vec3::new(bx / bw, by / bw, bz / bw))
        <= CORNER_JOIN_MM
        && (aw - bw).abs() <= CORNER_WEIGHT_ULPS * aw.max(bw)
}

/// Blend bottom, top, left, right rows running with their normalized parameters.
/// Both knot domains must be [0,1], and every supplied homogeneous control must
/// have a finite Cartesian projection and a weight greater than `f64::MIN_POSITIVE`.
/// Paired corner positions may differ by at most 1e-9 model units, with relative
/// weight disagreement at most `256*f64::EPSILON`. Bottom/top own such corner joins,
/// preserving the existing directed fill policy; larger disagreements are refused.
pub fn coons(degree: [usize; 2], knots: [&[f64]; 2], sides: [&[[f64; 4]]; 4]) -> Result<CoonsNet> {
    let [ku, kv] = knots;
    let [pu, pv] = degree;
    let u = greville(pu, ku)?;
    let v = greville(pv, kv)?;
    let [bottom, top, left, right] = sides;
    if [bottom.len(), top.len()] != [u.len(); 2]
        || [left.len(), right.len()] != [v.len(); 2]
        || sides.iter().any(|row| {
            row.iter().any(|&[x, y, z, w]| {
                ![x, y, z, w].into_iter().all(f64::is_finite)
                    || w <= f64::MIN_POSITIVE
                    || ![x / w, y / w, z / w].into_iter().all(f64::is_finite)
            })
        })
    {
        return Err(bad("Coons rows do not match their knot spaces"));
    }
    let count = u
        .len()
        .checked_mul(v.len())
        .filter(|&n| n <= MAX_POINTS)
        .ok_or_else(|| bad("Coons tensor exceeds its control budget"))?;
    let [p00, p10, p01, p11] = [
        *bottom.first().ok_or_else(|| bad("empty Coons side"))?,
        *bottom.last().ok_or_else(|| bad("empty Coons side"))?,
        *top.first().ok_or_else(|| bad("empty Coons side"))?,
        *top.last().ok_or_else(|| bad("empty Coons side"))?,
    ];
    let corners = [
        (p00, left.first()),
        (p10, right.first()),
        (p01, left.last()),
        (p11, right.last()),
    ];
    if corners.into_iter().any(|(owned, supplied)| {
        supplied.is_none_or(|&supplied| !compatible_corner(owned, supplied))
    }) {
        return Err(bad(
            "Coons corner positions or homogeneous weights disagree",
        ));
    }
    let mut points = reserved(count)?;
    let mut weights = reserved(count)?;
    for (j, &y) in v.iter().enumerate() {
        let d0 = *left.get(j).ok_or_else(|| bad("incomplete Coons side"))?;
        let d1 = *right.get(j).ok_or_else(|| bad("incomplete Coons side"))?;
        for (i, &x) in u.iter().enumerate() {
            let c0 = *bottom.get(i).ok_or_else(|| bad("incomplete Coons side"))?;
            let c1 = *top.get(i).ok_or_else(|| bad("incomplete Coons side"))?;
            let homogeneous = if j == 0 {
                c0
            } else if j + 1 == v.len() {
                c1
            } else if i == 0 {
                d0
            } else if i + 1 == u.len() {
                d1
            } else {
                let a = blend(c0, c1, y);
                let b = blend(d0, d1, x);
                let c = blend(blend(p00, p10, x), blend(p01, p11, x), y);
                let mut output = [0.; 4];
                for (out, ((a, b), c)) in output.iter_mut().zip(a.into_iter().zip(b).zip(c)) {
                    *out = a + b - c;
                }
                output
            };
            let [x, y, z, w] = homogeneous;
            let point = Vec3::new(x / w, y / w, z / w);
            if !homogeneous.iter().all(|x| x.is_finite())
                || w <= f64::MIN_POSITIVE
                || !point.to_array().into_iter().all(f64::is_finite)
            {
                return Err(bad("a rational Coons patch needs positive finite weights"));
            }
            points.push(point);
            weights.push(w);
        }
    }
    let rational = weights.iter().any(|&w| w != 1.);
    Ok(CoonsNet {
        points,
        weights,
        rational,
    })
}

#[cfg(test)]
#[path = "form_fill_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
