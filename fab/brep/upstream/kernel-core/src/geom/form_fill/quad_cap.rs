//! Exact directed side normalization and compatible tensor preparation for quad caps.
//! Joins retain the preceding endpoint within the existing 1e-9 source tolerance;
//! bottom/top own tolerated tensor corner joins. No side is sampled or refitted.
use super::rechart::Tensor;
use crate::error::nurbs::NurbsFailure;
use crate::geom::spline_space::{embed, Space};
use crate::{Result, SolidError, Vec3};
const OP: &str = "geom::form_fill::quad_cap";

/// Maximum number of source curve pieces across the four directed sides.
pub const MAX_PIECES: usize = 64;
/// Maximum control count along each cap axis.
pub const MAX_AXIS_CONTROLS: usize = 256;
const JOIN_MM: f64 = super::CORNER_JOIN_MM;
const MAX_DEGREE: usize = solidcore_nurbs::plan::MAX_SPLINE_DEGREE;

/// One exact source curve on its share of a directed unit rim side.
#[derive(Clone, Copy)]
pub struct Piece<'a> {
    /// Its increasing share of this side, preserving caller ownership.
    pub range: [f64; 2],
    /// Polynomial degree of this piece.
    pub degree: usize,
    /// Its own clamped knots, on [0,1].
    pub knots: &'a [f64],
    /// Positive homogeneous controls.
    pub controls: &'a [[f64; 4]],
}
/// A certified cap support. The planar variant carries only a reference for
/// its four exact boundary curves and must be realised as a trimmed plane.
pub enum CapSupport<T> {
    /// A regular tensor chart, including certified boundary poles.
    Tensor(T),
    /// A simple planar rim whose interior uses the native plane chart.
    PlanarRim(T),
}

struct Curve {
    space: Space,
    points: Vec<[f64; 4]>,
}
fn bad(reason: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation: OP,
        reason,
    }
}
fn invalid<T>(reason: &'static str) -> Result<T> {
    Err(bad(reason))
}
fn project([x, y, z, w]: [f64; 4]) -> Option<Vec3> {
    let point = Vec3::new(x / w, y / w, z / w);
    ([x, y, z, w].into_iter().all(f64::is_finite)
        && w > f64::MIN_POSITIVE
        && point.to_array().into_iter().all(f64::is_finite))
    .then_some(point)
}
fn join(a: [f64; 4], b: [f64; 4], weights: bool) -> bool {
    if weights {
        return super::compatible_corner(a, b);
    }
    project(a)
        .zip(project(b))
        .is_some_and(|(a, b)| a.distance(b) <= JOIN_MM)
}
fn valid(row: &[[f64; 4]]) -> bool {
    row.iter().all(|&p| project(p).is_some())
}
fn interior(space: &Space) -> Vec<(f64, usize)> {
    let [a, b] = space.domain();
    let mut output: Vec<(f64, usize)> = Vec::new();
    for &k in space.knots().iter().filter(|k| **k > a && **k < b) {
        match output.last_mut() {
            Some((old, count)) if *old == k => *count += 1,
            _ => output.push((k, 1)),
        }
    }
    output
}
fn compatible(a: &Curve, b: &Curve) -> Result<(Space, [Vec<[f64; 4]>; 2])> {
    let degree = a.space.degree().max(b.space.degree());
    let mut breaks: Vec<(f64, usize)> = Vec::new();
    for row in [a, b] {
        // Keep the previous refusal: general spline degree elevation is not
        // part of this migration; only polynomial lower-degree rows elevate.
        if row.space.degree() != degree && row.space.count() != row.space.degree() + 1 {
            return invalid("quad cap opposite sides have incompatible spline degrees");
        }
        for (knot, multiplicity) in interior(&row.space) {
            if let Some((_, count)) = breaks.iter_mut().find(|(k, _)| *k == knot) {
                *count = (*count).max(multiplicity);
            } else {
                breaks.push((knot, multiplicity));
            }
        }
    }
    if breaks
        .iter()
        .try_fold(degree + 1, |n, (_, count)| n.checked_add(*count))
        .is_none_or(|n| n > MAX_AXIS_CONTROLS)
    {
        return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
    }
    breaks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut knots = Vec::new();
    knots.extend(std::iter::repeat_n(0.0, degree + 1));
    for (knot, count) in breaks {
        knots.extend(std::iter::repeat_n(knot, count));
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    let target = Space::new(degree, knots)?;
    let a = embed(&a.space, &a.points, &target)?;
    let b = embed(&b.space, &b.points, &target)?;
    Ok((target, [a, b]))
}
/// Normalize four ordered source sides, embed their exact curves in compatible
/// spaces, blend and qualify the resulting positive rational tensor. Side order
/// remains bottom/right/top/left along the rim; internal reversal changes only
/// the two tensor-positive side representations, never source ownership.
pub fn construct(sides: [&[Piece<'_>]; 4]) -> Result<Tensor> {
    match support(sides)? {
        CapSupport::Tensor(tensor) => Ok(tensor),
        CapSupport::PlanarRim(_) => invalid("quad cap has no conservative regularity certificate"),
    }
}

/// Choose a tensor chart or a plane bounded by the same four exact edges.
pub fn support(sides: [&[Piece<'_>]; 4]) -> Result<CapSupport<Tensor>> {
    if sides
        .iter()
        .any(|side| side.is_empty() || side.len() > MAX_PIECES)
        || sides.iter().map(|side| side.len()).sum::<usize>() > MAX_PIECES
    {
        return invalid("quad cap needs four complete bounded sides");
    }
    let mut curves = Vec::new();
    let mut first = None;
    let mut previous = None;
    for (index, side) in sides.into_iter().enumerate() {
        let degree = side.iter().map(|piece| piece.degree).max().unwrap_or(0);
        if !(1..=MAX_DEGREE).contains(&degree) {
            return invalid("invalid quad cap curve degree");
        }
        let mut knots = Vec::new();
        knots.extend(std::iter::repeat_n(0.0, degree + 1));
        let mut points = Vec::new();
        let mut end = 0.0;
        for (piece, curve) in side.iter().enumerate() {
            let [a, b] = curve.range;
            if a != end
                || !(a < b && b <= 1.0)
                || curve.degree > degree
                || curve.controls.len() > MAX_AXIS_CONTROLS
                || curve.knots.len() != curve.controls.len() + curve.degree + 1
            {
                return invalid("quad cap curve pieces must partition a bounded unit side");
            }
            let space = Space::new(curve.degree, curve.knots.to_vec())?;
            if space.domain() != [0.0, 1.0] {
                return invalid("quad cap piece has a non-unit curve domain");
            }
            let mut row = curve.controls.to_vec();
            if !valid(&row) {
                return invalid("quad cap curve needs positive finite homogeneous controls");
            }
            let start = *row.first().ok_or_else(|| bad("empty quad cap curve"))?;
            if previous.is_some_and(|old| !join(old, start, false)) {
                return invalid("quad cap boundary pieces do not meet");
            }
            let scale = previous.map_or(1.0, |old: [f64; 4]| old[3]) / start[3];
            for point in &mut row {
                *point = point.map(|x| x * scale);
            }
            if !valid(&row) {
                return invalid("quad cap weights cannot be normalized");
            }
            first = first.or_else(|| row.first().copied());
            previous = row.last().copied();
            let space = if curve.degree == degree {
                space
            } else {
                let raised = Space::polynomial(degree, 0.0, 1.0)?;
                row = embed(&space, &row, &raised)?;
                raised
            };
            if points.len().saturating_add(row.len()) > MAX_AXIS_CONTROLS + usize::from(piece > 0) {
                return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
            }
            let inside = space
                .knots()
                .get(degree + 1..space.count())
                .ok_or_else(|| bad("quad cap interior knot range"))?;
            knots.extend(inside.iter().map(|&k| a + (b - a) * k));
            knots.extend(std::iter::repeat_n(
                b,
                degree + usize::from(piece + 1 == side.len()),
            ));
            points.extend(row.into_iter().skip(usize::from(piece > 0)));
            end = b;
        }
        if end != 1.0 {
            return invalid("quad cap boundary side is incomplete");
        }
        if index >= 2 {
            knots = knots.into_iter().rev().map(|k| 1.0 - k).collect();
            points.reverse();
        }
        curves.push(Curve {
            space: Space::new(degree, knots)?,
            points,
        });
    }
    if !first.zip(previous).is_some_and(|(a, b)| join(a, b, true)) {
        return invalid("quad cap boundary positions or weights do not close");
    }
    let [bottom, right, top, left]: [Curve; 4] =
        curves.try_into().map_err(|_| bad("quad cap side count"))?;
    let (u, [bottom, top]) = compatible(&bottom, &top)?;
    let (v, [left, right]) = compatible(&left, &right)?;
    let net = super::coons(
        [u.degree(), v.degree()],
        [u.knots(), v.knots()],
        [&bottom, &top, &left, &right],
    )?;
    // Preserve the old Patch::surface projection/weight round trip exactly;
    // changing that rounding during an ownership migration would alter geometry.
    let controls = net
        .points
        .into_iter()
        .zip(net.weights)
        .map(|(point, w)| [point.x * w, point.y * w, point.z * w, w])
        .collect::<Vec<_>>();
    if !valid(&controls) {
        return invalid("quad cap has invalid homogeneous tensor controls");
    }
    let degree = [u.degree(), v.degree()];
    let count = [u.count(), v.count()];
    let knots = [u.knots().to_vec(), v.knots().to_vec()];
    let tensor = Tensor {
        degree,
        knots,
        controls,
    };
    if super::regularity::certify(
        degree,
        [&tensor.knots[0], &tensor.knots[1]],
        count,
        &tensor.controls,
    )? {
        Ok(CapSupport::Tensor(tensor))
    } else if simple_planar_rim(&tensor, count) {
        Ok(CapSupport::PlanarRim(tensor))
    } else {
        invalid("quad cap has no conservative regularity certificate")
    }
}

// A positive-weight side stays inside its control hull. Each side advances
// along its chord and stays in its own open angular sector about the centre.
// This proves the four trimmed curves form one simple wire even if a Coons
// chart for its interior folds at a nearly tangent corner.
fn simple_planar_rim(tensor: &Tensor, count: [usize; 2]) -> bool {
    use crate::eval::{planar_tensor::PlanarTensor, uv, EvalSurface, SurfaceEval};
    let surface = EvalSurface::nurbs(
        tensor.degree,
        tensor.knots.clone(),
        count,
        tensor.controls.clone(),
    );
    let domain = uv::domain(&surface);
    let surface = SurfaceEval::Eval(surface, domain);
    let Some(plane) = PlanarTensor::of(&surface, [[0.0, 1.0]; 2]) else {
        return false;
    };
    let [nu, nv] = count;
    let n = tensor.controls.len();
    let row = |side, i| match side {
        0 => i,
        1 => (i + 1) * nu - 1,
        2 => n - 1 - i,
        _ => (nv - 1 - i) * nu,
    };
    let xy = |i: usize| {
        let &[x, y, z, w] = tensor.controls.get(i)?;
        let p = Vec3::new(x / w, y / w, z / w) - plane.origin;
        Some([p.dot(plane.u), p.dot(plane.v)])
    };
    let [Some(a), Some(b), Some(c), Some(d)] = [0, 1, 2, 3].map(|side| xy(row(side, 0))) else {
        return false;
    };
    let corners = [a, b, c, d];
    let center = corners
        .iter()
        .fold([0.0; 2], |[x, y], p| [x + p[0] * 0.25, y + p[1] * 0.25]);
    let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let scale = corners
        .iter()
        .flat_map(|&p| sub(p, center))
        .map(f64::abs)
        .fold(0.0, f64::max);
    let margin = 128.0 * f64::EPSILON * scale * scale;
    corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .enumerate()
        .all(|(side, (&start, &end))| {
            let len = if side % 2 == 0 { nu } else { nv };
            let (a, b) = (sub(start, center), sub(end, center));
            let chord = sub(end, start);
            cross(a, b) > margin
                && (1..len).all(|i| {
                    let (Some(p), Some(previous)) = (xy(row(side, i)), xy(row(side, i - 1))) else {
                        return false;
                    };
                    let radial = sub(p, center);
                    let step = sub(p, previous);
                    step[0] * chord[0] + step[1] * chord[1] > margin
                        && (i == len - 1
                            || (cross(a, radial) > margin && cross(radial, b) > margin))
                })
        })
}

#[cfg(test)]
#[path = "quad_cap_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
