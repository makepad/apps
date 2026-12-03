//! Conservative ray proof for one trim-clear, material rational Bézier tile.
//!
//! The supplied coefficient intervals enclose the authoritative tile. No
//! inference from sampled positions or display geometry enters an answer.

use crate::geom::certified::next_up;

/// Maximum degree in either direction of a certified tile.
pub const MAX_DEGREE: usize = 16;
const MAX_DEPTH: usize = 24;
const REFINEMENTS: usize = 8;
const REFINEMENT_WIDTH: f64 = 1e-12;

/// A certified outcome for a forward ray on a rational tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RayProof {
    /// The tile contains no hit in the requested depth range.
    Miss,
    /// Exactly one transverse hit. UV is in the input tile's unit square.
    /// Depth is t in `origin + t * direction`, even for a non-unit direction.
    Unique {
        /// Parameter intervals on the tile.
        uv: [[f64; 2]; 2],
        /// The ray parameter interval enclosing the hit.
        depth: [f64; 2],
    },
    /// The available bounds could not settle the query.
    Unresolved,
}

/// A refusal to evaluate a ray or tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    /// Invalid tile controls or degrees.
    InvalidTile,
    /// Invalid ray coordinates or depth range.
    InvalidRay,
    /// The shared work budget was exhausted.
    WorkExhausted,
    /// The required bounded allocation failed.
    Allocation,
}

type Result<T> = std::result::Result<T, ProofError>;

/// An outward enclosure of a scalar quantity.
#[derive(Clone, Copy, Debug, Default)]
#[must_use]
pub struct Interval {
    /// Lower enclosure endpoint.
    pub lo: f64,
    /// Upper enclosure endpoint.
    pub hi: f64,
}

impl Interval {
    /// Exactly zero.
    pub const ZERO: Self = Self::point(0.0);
    const WHOLE: Self = Self {
        lo: f64::NEG_INFINITY,
        hi: f64::INFINITY,
    };
    /// The closed unit interval.
    pub const UNIT: Self = Self { lo: 0.0, hi: 1.0 };
    const CENTERED: Self = Self { lo: -0.5, hi: 0.5 };

    /// A singleton with the supplied value as both endpoints.
    pub const fn point(value: f64) -> Self {
        Self {
            lo: value,
            hi: value,
        }
    }

    fn rounded(lo: f64, hi: f64) -> Self {
        if lo.is_finite() && hi.is_finite() && lo <= hi {
            Self {
                lo: -next_up(-lo),
                hi: next_up(hi),
            }
        } else {
            Self::WHOLE
        }
    }

    /// Whether both endpoints are finite and ordered.
    pub fn is_finite(self) -> bool {
        self.lo.is_finite() && self.hi.is_finite() && self.lo <= self.hi
    }

    fn is_zero(self) -> bool {
        self.lo == 0.0 && self.hi == 0.0
    }

    fn contains_zero(self) -> bool {
        self.lo <= 0.0 && self.hi >= 0.0
    }

    /// An enclosure of all sums.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Self) -> Self {
        if self.is_zero() {
            other
        } else if other.is_zero() {
            self
        } else {
            Self::rounded(self.lo + other.lo, self.hi + other.hi)
        }
    }

    fn neg(self) -> Self {
        Self {
            lo: -self.hi,
            hi: -self.lo,
        }
    }

    /// An enclosure of all differences.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Self) -> Self {
        if self.is_finite() && self.lo == self.hi && self.lo == other.lo && self.lo == other.hi {
            Self::ZERO
        } else {
            self.add(other.neg())
        }
    }

    fn products(values: [f64; 4]) -> Self {
        if values.iter().any(|value| !value.is_finite()) {
            return Self::WHOLE;
        }
        Self::rounded(
            values.into_iter().fold(f64::INFINITY, f64::min),
            values.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    /// An enclosure of all products.
    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, other: Self) -> Self {
        if !self.is_finite() || !other.is_finite() {
            Self::WHOLE
        } else if self.is_zero() || other.is_zero() {
            Self::ZERO
        } else {
            Self::products([
                self.lo * other.lo,
                self.lo * other.hi,
                self.hi * other.lo,
                self.hi * other.hi,
            ])
        }
    }

    /// An enclosure after multiplication by a scalar.
    pub fn scale(self, factor: f64) -> Self {
        if factor == 1.0 {
            self
        } else if factor == -1.0 {
            self.neg()
        } else {
            self.mul(Self::point(factor))
        }
    }

    /// An enclosure of all quotients, unbounded when the divisor contains zero.
    #[allow(clippy::should_implement_trait)]
    pub fn div(self, other: Self) -> Self {
        if !self.is_finite() || !other.is_finite() || other.contains_zero() {
            Self::WHOLE
        } else if other.lo == 1.0 && other.hi == 1.0 {
            self
        } else if other.lo == -1.0 && other.hi == -1.0 {
            self.neg()
        } else if self.is_zero() {
            Self::ZERO
        } else {
            Self::products([
                self.lo / other.lo,
                self.lo / other.hi,
                self.hi / other.lo,
                self.hi / other.hi,
            ])
        }
    }

    /// The smallest interval covering both enclosures.
    pub fn hull(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    /// The overlap, when the intervals have a point in common.
    pub fn intersect(self, other: Self) -> Option<Self> {
        let result = Self {
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        };
        (result.lo <= result.hi).then_some(result)
    }

    /// The midpoint, calculated without overflow for finite endpoints.
    pub fn midpoint(self) -> f64 {
        self.lo * 0.5 + self.hi * 0.5
    }

    /// The endpoints, from low to high.
    pub fn pair(self) -> [f64; 2] {
        [self.lo, self.hi]
    }
}

/// Four homogeneous coefficient enclosures. A ray query uses two line
/// equations, a depth numerator and its denominator in these slots.
pub type Control = [Interval; 4];
type Matrix = [[Interval; 2]; 2];

type I = Interval;

/// Outward ray bounds for the viewport depth planes and a strictly visible
/// interval for qualifying a returned hit. The matrix is column-major.
pub struct ClipDepth {
    outer: [f64; 2],
    inner: [f64; 2],
}

impl ClipDepth {
    /// Enclose the clipped viewport ray.
    pub fn from_projection(
        matrix: [[f64; 4]; 4],
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> Option<Self> {
        if matrix
            .iter()
            .flatten()
            .copied()
            .chain(origin)
            .chain(direction)
            .any(|v| !v.is_finite())
        {
            return None;
        }
        let project = |row: usize| -> Option<[I; 2]> {
            let [x, y, z, w] = matrix;
            let column = [*x.get(row)?, *y.get(row)?, *z.get(row)?, *w.get(row)?];
            let c = origin
                .into_iter()
                .zip(column)
                .fold(I::point(column[3]), |sum, (p, coefficient)| {
                    sum.add(I::point(coefficient).scale(p))
                });
            let d = direction
                .into_iter()
                .zip(column)
                .fold(I::ZERO, |sum, (d, coefficient)| {
                    sum.add(I::point(coefficient).scale(d))
                });
            Some([c, d])
        };
        let [z, dz] = project(2)?;
        let [w, dw] = project(3)?;
        let mut outer = [0.0_f64, f64::MAX];
        let mut inner = outer;
        // The renderer uses 0 <= z <= w. Also keep the positive homogeneous
        // denominator required by the viewport's screen projection.
        for [c, d] in [[z, dz], [w.sub(z), dw.sub(dz)], [w.sub(I::point(1e-9)), dw]] {
            if !c.is_finite() || !d.is_finite() {
                return None;
            }
            if d.lo == 0.0 && d.hi == 0.0 && c.lo > 0.0 {
                continue;
            }
            let t = I::ZERO.sub(c).div(d);
            if !t.is_finite() {
                return None;
            }
            if d.lo > 0.0 {
                outer[0] = outer[0].max(t.lo);
                inner[0] = inner[0].max(t.hi);
            } else if d.hi < 0.0 {
                outer[1] = outer[1].min(t.hi);
                inner[1] = inner[1].min(t.lo);
            } else {
                return None;
            }
        }
        if outer[1] == f64::MAX || inner[0] >= inner[1] {
            return None;
        }
        // The requested screen ray should remain strictly inside the side
        // planes. At a rounded viewport edge, leave the press unresolved.
        let t = I {
            lo: inner[0],
            hi: inner[1],
        };
        for [side, slope] in [project(0)?, project(1)?] {
            if w.sub(side).add(dw.sub(slope).mul(t)).lo <= 0.0
                || w.add(side).add(dw.add(slope).mul(t)).lo <= 0.0
            {
                return None;
            }
        }
        Some(Self { outer, inner })
    }

    /// The outer depth range for candidate discovery.
    pub fn range(&self) -> [f64; 2] {
        self.outer
    }

    /// Whether the hit depth is strictly inside the clip planes.
    pub fn contains(&self, depth: [f64; 2]) -> bool {
        self.inner[0] < depth[0] && depth[0] <= depth[1] && depth[1] < self.inner[1]
    }
}

/// Intersect an enclosed box with a ray's parameter range using outward intervals.
pub fn ray_bounds(
    bounds: [I; 3],
    origin: [f64; 3],
    direction: [f64; 3],
    mut depth: I,
) -> Option<I> {
    for ((bound, origin), direction) in bounds.into_iter().zip(origin).zip(direction) {
        if direction == 0.0 {
            if origin < bound.lo || bound.hi < origin {
                return None;
            }
        } else {
            let slab = bound.sub(I::point(origin)).div(I::point(direction));
            depth = depth.intersect(slab)?;
        }
    }
    Some(depth)
}

/// Whether the forward ray can meet the coordinate bounds of a triangle.
pub fn ray_meets_triangle_bounds(
    [a, b, c]: [[f64; 3]; 3],
    origin: [f64; 3],
    direction: [f64; 3],
) -> bool {
    let bounds = zip(zip(a, b, |a, b| [a, b]), c, |[a, b], c| I {
        lo: a.min(b).min(c),
        hi: a.max(b).max(c),
    });
    ray_bounds(
        bounds,
        origin,
        direction,
        I {
            lo: 0.0,
            hi: f64::INFINITY,
        },
    )
    .is_some()
}

/// Charge work to the remaining shared budget.
pub fn spend(work: &mut usize, cost: usize) -> Result<()> {
    *work = work.checked_sub(cost).ok_or(ProofError::WorkExhausted)?;
    Ok(())
}

/// Reserve and initialize a bounded net of zero coefficients.
pub fn allocate(count: usize) -> Result<Vec<Control>> {
    let mut controls = Vec::new();
    controls
        .try_reserve_exact(count)
        .map_err(|_| ProofError::Allocation)?;
    controls.resize(count, [Interval::ZERO; 4]);
    Ok(controls)
}

/// Prove the ray intersection with a single bounded trim-clear material tile.
/// `controls` is `[x*w, y*w, z*w, w]` in row-major order, U varying fastest.
/// Boundary roots and tangencies may be unresolved. No incomplete search is a miss.
#[cfg(test)]
pub fn prove(
    degree: [usize; 2],
    controls: &[[f64; 4]],
    origin: [f64; 3],
    direction: [f64; 3],
    ray_parameter: [f64; 2],
    work: &mut usize,
) -> Result<RayProof> {
    prove_with(
        degree,
        controls.iter().map(|p| p.map(Interval::point)),
        origin,
        direction,
        ray_parameter,
        work,
    )
}

/// Prove a ray hit using outward enclosures of the homogeneous controls.
pub fn prove_enclosed(
    degree: [usize; 2],
    controls: &[Control],
    origin: [f64; 3],
    direction: [f64; 3],
    ray_parameter: [f64; 2],
    work: &mut usize,
) -> Result<RayProof> {
    prove_with(
        degree,
        controls.iter().copied(),
        origin,
        direction,
        ray_parameter,
        work,
    )
}

fn prove_with(
    degree: [usize; 2],
    controls: impl ExactSizeIterator<Item = Control>,
    origin: [f64; 3],
    direction: [f64; 3],
    ray_parameter: [f64; 2],
    work: &mut usize,
) -> Result<RayProof> {
    if degree.iter().any(|&n| !(1..=MAX_DEGREE).contains(&n)) {
        return Err(ProofError::InvalidTile);
    }
    let size = degree.map(|n| n + 1);
    if controls.len() != size[0] * size[1] {
        return Err(ProofError::InvalidTile);
    }
    let (axis, dominant) = direction
        .into_iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .ok_or(ProofError::InvalidRay)?;
    if origin
        .into_iter()
        .chain(direction)
        .chain(ray_parameter)
        .any(|v| !v.is_finite())
        || dominant == 0.0
        || ray_parameter[0] < 0.0
        || ray_parameter[0] > ray_parameter[1]
    {
        return Err(ProofError::InvalidRay);
    }

    spend(work, 17 * controls.len())?;
    let mut net = allocate(controls.len())?;
    let other = [(axis + 1) % 3, (axis + 2) % 3];
    for (output, p) in net.iter_mut().zip(controls) {
        if p[3].lo < f64::MIN_POSITIVE || p.iter().any(|v| !v.is_finite()) {
            return Err(ProofError::InvalidTile);
        }
        let [x, y, z, w] = p;
        let xyz = [x, y, z];
        let shifted = zip(xyz, origin, |coordinate, offset| {
            coordinate.sub(w.scale(offset))
        });
        // d_k * (P_i - O_i) - d_i * (P_k - O_k) = 0, with exact f64
        // ray coefficients interpreted as reals. No rounded perpendicular basis.
        let z = *shifted.get(axis).ok_or(ProofError::InvalidRay)?;
        let equation = |i: usize| -> Result<Interval> {
            let x = *shifted.get(i).ok_or(ProofError::InvalidRay)?;
            let dx = *direction.get(i).ok_or(ProofError::InvalidRay)?;
            Ok(x.scale(dominant).sub(z.scale(dx)))
        };
        let [i, j] = other;
        *output = [equation(i)?, equation(j)?, z, w.scale(dominant)];
    }
    let query = Search {
        size,
        segment: Interval {
            lo: ray_parameter[0],
            hi: ray_parameter[1],
        },
    };
    query.visit(&net, [Interval::UNIT; 2], 0, work)
}

/// Split a Bézier curve into its two halves by enclosed de Casteljau steps.
pub fn halve_curve(controls: &[Control], work: &mut usize) -> Result<[Vec<Control>; 2]> {
    if !(2..=MAX_DEGREE + 1).contains(&controls.len()) {
        return Err(ProofError::InvalidTile);
    }
    Search {
        size: [controls.len(), 1],
        segment: Interval::UNIT,
    }
    .split(controls, 0, work)
}

struct Search {
    size: [usize; 2],
    segment: Interval,
}

impl Search {
    fn visit(
        &self,
        net: &[Control],
        uv: [Interval; 2],
        depth: usize,
        work: &mut usize,
    ) -> Result<RayProof> {
        spend(work, 6 * net.len())?;
        let [a, b, ..] = net
            .iter()
            .copied()
            .reduce(|a, b| zip(a, b, Interval::hull))
            .ok_or(ProofError::InvalidTile)?;
        let t = net
            .iter()
            .map(|p| p[2].div(p[3]))
            .reduce(Interval::hull)
            .unwrap_or(Interval::WHOLE);
        // Each equation is polynomial. The rational depth is a convex combination
        // of control quotients because every denominator has the same sign.
        if !a.contains_zero() || !b.contains_zero() || t.intersect(self.segment).is_none() {
            return Ok(RayProof::Miss);
        }
        if !a.is_finite() || !b.is_finite() || !t.is_finite() || a.is_zero() || b.is_zero() {
            return Ok(RayProof::Unresolved);
        }

        match self.root(net, work)? {
            Root::Empty => return Ok(RayProof::Miss),
            Root::Unique(local) => {
                let p = self.evaluate(net, local, work)?;
                // Both the full control hull and restricted evaluation enclose
                // the root depth. Intersect the two, preserving inconclusiveness.
                let Some(depth) = t.intersect(p[2].div(p[3])) else {
                    return Ok(RayProof::Unresolved);
                };
                if depth.intersect(self.segment).is_none() {
                    return Ok(RayProof::Miss);
                }
                if self.segment.lo < depth.lo && depth.hi < self.segment.hi {
                    let uv = zip(uv, local, |span, bound| {
                        // The domain endpoints are exact dyadics up to MAX_DEPTH.
                        Interval::point(span.lo)
                            .add(bound.scale(span.hi - span.lo))
                            .pair()
                    });
                    return Ok(RayProof::Unique {
                        uv,
                        depth: depth.pair(),
                    });
                }
                return Ok(RayProof::Unresolved);
            }
            Root::Unknown => {}
        }
        if depth >= MAX_DEPTH {
            return Ok(RayProof::Unresolved);
        }

        let axis = depth % 2;
        let [left, right] = self.split(net, axis, work)?;
        let midpoint = uv.get(axis).ok_or(ProofError::InvalidTile)?.midpoint();
        let mut left_uv = uv;
        let mut right_uv = uv;
        left_uv.get_mut(axis).ok_or(ProofError::InvalidTile)?.hi = midpoint;
        right_uv.get_mut(axis).ok_or(ProofError::InvalidTile)?.lo = midpoint;
        let first = self.visit(&left, left_uv, depth + 1, work)?;
        if first == RayProof::Unresolved {
            return Ok(first);
        }
        let second = self.visit(&right, right_uv, depth + 1, work)?;
        // Closed children cover the parent. A witness is strictly interior to
        // its proving box, so two witnesses cannot be a duplicated seam root.
        Ok(match (first, second) {
            (RayProof::Miss, proof) | (proof, RayProof::Miss) => proof,
            _ => RayProof::Unresolved,
        })
    }

    fn evaluate(&self, net: &[Control], uv: [Interval; 2], work: &mut usize) -> Result<Control> {
        let [nu, nv] = self.size;
        let mut rows = [[Interval::ZERO; 4]; MAX_DEGREE + 1];
        for (out, row) in rows.iter_mut().zip(net.chunks_exact(nu)) {
            *out = curve_value(row, uv[0], work)?;
        }
        curve_value(rows.get(..nv).ok_or(ProofError::InvalidTile)?, uv[1], work)
    }

    fn derivative_bounds(&self, net: &[Control], work: &mut usize) -> Result<Matrix> {
        let [nu, _] = self.size;
        spend(work, 12 * net.len())?;
        let mut bounds = [[None; 2]; 2];
        for (axis, count) in self.size.into_iter().enumerate() {
            let stride = if axis == 0 { 1 } else { nu };
            let degree = (count - 1) as f64;
            for (i, p) in net.iter().enumerate() {
                let index = if axis == 0 { i % nu } else { i / nu };
                if index + 1 >= count {
                    continue;
                }
                let Some(next) = net.get(i + stride) else {
                    return Err(ProofError::InvalidTile);
                };
                for (row, (a, b)) in bounds.iter_mut().zip(p.iter().zip(next)) {
                    let delta = b.sub(*a).scale(degree);
                    let slot = row.get_mut(axis).ok_or(ProofError::InvalidTile)?;
                    *slot = Some(slot.map_or(delta, |hull: Interval| hull.hull(delta)));
                }
            }
        }
        Ok(bounds.map(|row| row.map(|range| range.unwrap_or(Interval::WHOLE))))
    }

    fn derivative_on(
        &self,
        net: &[Control],
        uv: [Interval; 2],
        work: &mut usize,
    ) -> Result<Matrix> {
        let [nu, nv] = self.size;
        spend(work, 8 * net.len())?;
        let mut partials = [[Interval::ZERO; 2]; 2];
        for (axis, (partial, count)) in partials.iter_mut().zip(self.size).enumerate() {
            let stride = if axis == 0 { 1 } else { nu };
            let columns = nu - usize::from(axis == 0);
            let rows = nv - usize::from(axis == 1);
            let degree = (count - 1) as f64;
            let mut column = [[Interval::ZERO; 4]; MAX_DEGREE + 1];
            for (v, out) in column.iter_mut().enumerate().take(rows) {
                let mut row = [[Interval::ZERO; 4]; MAX_DEGREE + 1];
                for (u, dst) in row.iter_mut().enumerate().take(columns) {
                    let i = v * nu + u;
                    let (Some(a), Some(b)) = (net.get(i), net.get(i + stride)) else {
                        return Err(ProofError::InvalidTile);
                    };
                    for (dst, (a, b)) in dst.iter_mut().zip(a.iter().zip(b)).take(2) {
                        *dst = b.sub(*a).scale(degree);
                    }
                }
                *out = curve_value(
                    row.get(..columns).ok_or(ProofError::InvalidTile)?,
                    uv[0],
                    work,
                )?;
            }
            let value = curve_value(
                column.get(..rows).ok_or(ProofError::InvalidTile)?,
                uv[1],
                work,
            )?;
            *partial = [value[0], value[1]];
        }
        let [[du_a, du_b], [dv_a, dv_b]] = partials;
        Ok([[du_a, dv_a], [du_b, dv_b]])
    }

    fn root(&self, net: &[Control], work: &mut usize) -> Result<Root> {
        let derivative = self.derivative_bounds(net, work)?;
        let Some(preconditioner) = approximate_inverse(derivative) else {
            return Ok(Root::Unknown);
        };
        let value = self.evaluate(net, [Interval::point(0.5); 2], work)?;
        spend(work, 32)?;
        let first_map = FixedPoint::new(preconditioner, derivative, value, [0.5; 2]);
        let first = first_map.image([Interval::CENTERED; 2]);
        if first
            .iter()
            .any(|part| part.intersect(Interval::UNIT).is_none())
        {
            // Every root is a fixed point even when the map is not a contraction.
            return Ok(Root::Empty);
        }
        if !first_map.contracts() || first.iter().any(|part| !(0.0 < part.lo && part.hi < 1.0)) {
            return Ok(Root::Unknown);
        }

        // A strict self-map and ||I - B J||_infinity < 1 give a unique fixed
        // point. They also imply that B and every J in the box are nonsingular.
        let mut enclosure = first;
        for _ in 0..REFINEMENTS {
            if enclosure.iter().all(|i| i.hi - i.lo <= REFINEMENT_WIDTH) {
                break;
            }
            let center = enclosure.map(|i| i.midpoint().clamp(i.lo, i.hi));
            let value = self.evaluate(net, center.map(Interval::point), work)?;
            let local_derivative = self.derivative_on(net, enclosure, work)?;
            spend(work, 32)?;
            let local_inverse = approximate_inverse(local_derivative).unwrap_or(preconditioner);
            let local_map = FixedPoint::new(local_inverse, local_derivative, value, center);
            let delta = zip(enclosure, center, |interval, c| {
                interval.sub(Interval::point(c))
            });
            let first_next = first_map.image(enclosure.map(|i| i.sub(Interval::point(0.5))));
            let local_next = local_map.image(delta);
            let (Some(u), Some(v)) = (
                first_next[0].intersect(local_next[0]),
                first_next[1].intersect(local_next[1]),
            ) else {
                return Ok(Root::Unknown);
            };
            let next = [u, v];
            let (Some(u), Some(v)) = (
                enclosure[0].intersect(next[0]),
                enclosure[1].intersect(next[1]),
            ) else {
                return Ok(Root::Unknown);
            };
            if [u.pair(), v.pair()] == enclosure.map(Interval::pair) {
                break;
            }
            enclosure = [u, v];
        }
        Ok(Root::Unique(enclosure))
    }

    fn split(&self, net: &[Control], axis: usize, work: &mut usize) -> Result<[Vec<Control>; 2]> {
        let count = *self.size.get(axis).ok_or(ProofError::InvalidTile)?;
        let lines = *self.size.get(1 - axis).ok_or(ProofError::InvalidTile)?;
        spend(work, 8 * lines * count * count)?;
        let mut left = allocate(net.len())?;
        let mut right = allocate(net.len())?;
        let [nu, _] = self.size;
        for line in 0..lines {
            let index = |i| {
                if axis == 0 {
                    line * nu + i
                } else {
                    i * nu + line
                }
            };
            let mut row = [[Interval::ZERO; 4]; MAX_DEGREE + 1];
            for (i, value) in row.iter_mut().enumerate().take(count) {
                *value = *net.get(index(i)).ok_or(ProofError::InvalidTile)?;
            }
            *left.get_mut(index(0)).ok_or(ProofError::InvalidTile)? = row[0];
            *right
                .get_mut(index(count - 1))
                .ok_or(ProofError::InvalidTile)? =
                *row.get(count - 1).ok_or(ProofError::InvalidTile)?;
            for level in 1..count {
                let n = count - level;
                blend(
                    row.get_mut(..=n).ok_or(ProofError::InvalidTile)?,
                    Interval::point(0.5),
                );
                *left.get_mut(index(level)).ok_or(ProofError::InvalidTile)? = row[0];
                *right.get_mut(index(n - 1)).ok_or(ProofError::InvalidTile)? =
                    *row.get(n - 1).ok_or(ProofError::InvalidTile)?;
            }
        }
        Ok([left, right])
    }
}

fn approximate_inverse(derivative: Matrix) -> Option<[[f64; 2]; 2]> {
    let [[a, b], [c, d]] = derivative.map(|row| row.map(Interval::midpoint));
    let det = a * d - b * c;
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    let inverse = [[d / det, -b / det], [-c / det, a / det]];
    inverse
        .iter()
        .flatten()
        .all(|x| x.is_finite())
        .then_some(inverse)
}

struct FixedPoint {
    offset: [Interval; 2],
    error: Matrix,
}

impl FixedPoint {
    fn new(b: [[f64; 2]; 2], derivative: Matrix, value: Control, center: [f64; 2]) -> Self {
        let offset = zip(center, b, |center, [a, b]| {
            Interval::point(center).sub(value[0].scale(a).add(value[1].scale(b)))
        });
        let [[dxdu, dxdv], [dydu, dydv]] = derivative;
        let [[a, b], [c, d]] = b;
        let error = [
            [
                Interval::point(1.0).sub(dxdu.scale(a).add(dydu.scale(b))),
                Interval::ZERO.sub(dxdv.scale(a).add(dydv.scale(b))),
            ],
            [
                Interval::ZERO.sub(dxdu.scale(c).add(dydu.scale(d))),
                Interval::point(1.0).sub(dxdv.scale(c).add(dydv.scale(d))),
            ],
        ];
        Self { offset, error }
    }

    fn image(&self, delta: [Interval; 2]) -> [Interval; 2] {
        zip(self.offset, self.error, |offset, [a, b]| {
            offset.add(a.mul(delta[0]).add(b.mul(delta[1])))
        })
    }

    fn contracts(&self) -> bool {
        self.error.iter().all(|row| {
            let [a, b] = row.map(|i| i.lo.abs().max(i.hi.abs()));
            next_up(a + b) < 1.0
        })
    }
}

enum Root {
    Empty,
    Unique([Interval; 2]),
    Unknown,
}

fn blend(row: &mut [Control], t: Interval) {
    let low = Interval::point(t.lo);
    let high = Interval::point(t.hi);
    let low_complement = Interval::point(1.0).sub(low);
    let high_complement = Interval::point(1.0).sub(high);
    for i in 1..row.len() {
        let Some(&b) = row.get(i) else { break };
        let Some(a) = row.get_mut(i - 1) else { break };
        *a = zip(*a, b, |a, b| {
            let first = a.mul(low_complement).add(b.mul(low));
            if t.lo == t.hi {
                return first;
            }
            // For every pair of coefficients, the affine blend stays between
            // its values at the two parameter endpoints. Using the endpoints
            // also retains the dependency between t and its complement.
            first.hull(a.mul(high_complement).add(b.mul(high)))
        });
    }
}

fn zip<A, B, C, const N: usize>(a: [A; N], b: [B; N], mut combine: impl FnMut(A, B) -> C) -> [C; N]
where
    B: Default,
{
    let mut b = b.into_iter();
    a.map(|a| combine(a, b.next().unwrap_or_default()))
}

/// Enclose a Bézier curve evaluated over a parameter interval.
pub fn curve_value(controls: &[Control], t: Interval, work: &mut usize) -> Result<Control> {
    if !(1..=MAX_DEGREE + 1).contains(&controls.len()) || !t.is_finite() {
        return Err(ProofError::InvalidTile);
    }
    let endpoints = if t.lo == t.hi { 1 } else { 2 };
    spend(
        work,
        16 * endpoints * controls.len() * controls.len().saturating_sub(1),
    )?;
    let mut values = [[Interval::ZERO; 4]; MAX_DEGREE + 1];
    let row = values
        .get_mut(..controls.len())
        .ok_or(ProofError::InvalidTile)?;
    row.copy_from_slice(controls);
    for n in (2..=row.len()).rev() {
        blend(row.get_mut(..n).ok_or(ProofError::InvalidTile)?, t);
    }
    Ok(row.first().copied().unwrap_or([Interval::WHOLE; 4]))
}

#[cfg(test)]
#[path = "ray_tensor_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
