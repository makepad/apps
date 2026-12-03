//! Clamped spline operators and deterministic confluent interpolation.
//!
//! Piegl and Tiller, The NURBS Book §§2, 5.2, 5.5 and 9.2. Ordered LU
//! reduction and first-maximum pivot ownership retain the authoring operator's
//! arithmetic. Basis evaluation and Boehm insertion reuse the existing evaluator.
//!
//! [`Monotone`] is a monotone piecewise cubic through increasing data, for reparameterising
//! curves (the curve-network surface's, [`crate::nurbs::network`]): Fritsch and Carlson,
//! "Monotone piecewise cubic interpolation", SIAM J. Numer. Anal. 17 (1980), with the weighted
//! harmonic-mean slopes of Fritsch and Butland (1984).
use crate::error::nurbs::NurbsFailure;
use crate::eval::pcurve::find_span;
use crate::eval::plan::basis::{local_basis_array, Side};
use crate::math::Vec3;
use crate::{Result, SolidError};

/// Most basis functions in a densely factored interpolation space.
pub const MAX_SPACE_DIMENSION: usize = 2048;
const MAX_SPLINE_DEGREE: usize = crate::eval::plan::MAX_SPLINE_DEGREE;

const OP: &str = "geom::spline_space";
fn refuse<T>(reason: NurbsFailure) -> Result<T> {
    Err(SolidError::nurbs(OP, reason))
}
fn filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>> {
    if count > MAX_SPACE_DIMENSION * MAX_SPACE_DIMENSION {
        return refuse(NurbsFailure::Storage);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| SolidError::nurbs(OP, NurbsFailure::Memory))?;
    out.resize(count, value);
    Ok(out)
}
fn checked_swap<T: Copy>(values: &mut [T], a: usize, b: usize) -> Result<()> {
    let x = *values
        .get(a)
        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
    let y = *values
        .get(b)
        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
    *values
        .get_mut(a)
        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? = y;
    *values
        .get_mut(b)
        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? = x;
    Ok(())
}

/// Values on which the factored linear operator acts, without changing reduction order.
pub trait Linear: Copy {
    /// Additive identity.
    fn zero() -> Self;
    /// Ordered sum.
    #[must_use]
    fn plus(self, other: Self) -> Self;
    /// Ordered scalar product.
    #[must_use]
    fn times(self, scalar: f64) -> Self;
    /// Four raw components for shared homogeneous knot insertion.
    fn to_h(self) -> [f64; 4];
    /// Recover the linear value from homogeneous components.
    fn from_h(value: [f64; 4]) -> Self;
    /// Whether all components are finite.
    fn finite(self) -> bool;
}
impl Linear for [f64; 4] {
    fn zero() -> Self {
        [0.0; 4]
    }
    fn plus(self, other: Self) -> Self {
        let [a, b, c, d] = self;
        let [e, f, g, h] = other;
        [a + e, b + f, c + g, d + h]
    }
    fn times(self, scalar: f64) -> Self {
        self.map(|x| x * scalar)
    }
    fn to_h(self) -> [f64; 4] {
        self
    }
    fn from_h(value: [f64; 4]) -> Self {
        value
    }
    fn finite(self) -> bool {
        self.into_iter().all(f64::is_finite)
    }
}

/// Numbers carried by the spline space, as its raw components `[x, 0, 0, 0]`.
impl Linear for f64 {
    fn zero() -> Self {
        0.0
    }
    fn plus(self, other: Self) -> Self {
        self + other
    }
    fn times(self, scalar: f64) -> Self {
        self * scalar
    }
    fn to_h(self) -> [f64; 4] {
        [self, 0.0, 0.0, 0.0]
    }
    fn from_h([x, ..]: [f64; 4]) -> Self {
        x
    }
    fn finite(self) -> bool {
        self.is_finite()
    }
}

/// Points carried by the spline space, as its raw components `[x, y, z, 0]`.
impl Linear for Vec3 {
    fn zero() -> Self {
        Vec3::ZERO
    }
    fn plus(self, other: Self) -> Self {
        self + other
    }
    fn times(self, scalar: f64) -> Self {
        self * scalar
    }
    fn to_h(self) -> [f64; 4] {
        [self.x, self.y, self.z, 0.0]
    }
    fn from_h([x, y, z, _]: [f64; 4]) -> Self {
        Vec3::new(x, y, z)
    }
    fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// A clamped B-spline space: a degree and a knot vector whose first and last `degree + 1` knots
/// are the domain's ends, interior knots repeated at most `degree` times (the space's splines
/// are continuous).
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    degree: usize,
    knots: Vec<f64>,
}

impl Space {
    /// Validate the bounded clamped knot space.
    pub fn new(degree: usize, knots: Vec<f64>) -> Result<Space> {
        if !(1..=MAX_SPLINE_DEGREE).contains(&degree) {
            return Err(SolidError::nurbs(OP, NurbsFailure::Degree));
        }
        let n = knots
            .len()
            .checked_sub(degree + 1)
            .filter(|&n| n > degree)
            .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Knots))?;
        if n > MAX_SPACE_DIMENSION {
            return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
        }
        let mut work = 16_384;
        crate::eval::ray_spline::Axis::validate(&knots, n, &mut work)
            .map_err(|_| SolidError::nurbs(OP, NurbsFailure::Knots))?;
        Ok(Self { degree, knots })
    }

    /// Polynomials of `degree` on `[a, b]` (one Bézier piece).
    pub fn polynomial(degree: usize, a: f64, b: f64) -> Result<Space> {
        if !(1..=MAX_SPLINE_DEGREE).contains(&degree) {
            return Err(SolidError::nurbs(OP, NurbsFailure::Degree));
        }
        let mut knots = filled(degree + 1, a)?;
        knots.extend(std::iter::repeat_n(b, degree + 1));
        Space::new(degree, knots)
    }

    /// Splines of `degree` with a simple knot at every interior break: `breaks` increase
    /// strictly, the first and last are the domain's ends.
    pub fn with_breaks(degree: usize, breaks: &[f64]) -> Result<Space> {
        let (Some(&a), Some(&b)) = (breaks.first(), breaks.last()) else {
            return refuse(NurbsFailure::Input);
        };
        if breaks.len() > MAX_SPACE_DIMENSION {
            return refuse(NurbsFailure::Storage);
        }
        if breaks.windows(2).any(|w| !matches!(w,[a,b] if a < b)) {
            return refuse(NurbsFailure::Input);
        }
        if !(1..=MAX_SPLINE_DEGREE).contains(&degree) {
            return Err(SolidError::nurbs(OP, NurbsFailure::Degree));
        }
        let mut knots = filled(degree + 1, a)?;
        knots.extend(
            breaks
                .iter()
                .skip(1)
                .take(breaks.len().saturating_sub(2))
                .copied(),
        );
        knots.extend(std::iter::repeat_n(b, degree + 1));
        Space::new(degree, knots)
    }

    /// Polynomial degree.
    pub fn degree(&self) -> usize {
        self.degree
    }

    /// Complete immutable clamped knot vector.
    pub fn knots(&self) -> &[f64] {
        &self.knots
    }

    /// The number of basis functions (control points of a spline in the space).
    pub fn count(&self) -> usize {
        self.knots.len() - self.degree - 1
    }

    /// The domain `[a, b]`.
    pub fn domain(&self) -> [f64; 2] {
        [
            self.knots.first().copied().unwrap_or(f64::NAN),
            self.knots.last().copied().unwrap_or(f64::NAN),
        ]
    }

    /// The `der`-th derivatives at `t` (clamped to the domain) of the basis functions that do not
    /// vanish there: the index of the first one and their values.
    pub fn basis(&self, t: f64, der: usize) -> Result<(usize, Vec<f64>)> {
        let [a, b] = self.domain();
        if !t.is_finite() {
            return refuse(NurbsFailure::Parameter);
        }
        let t = t.max(a).min(b);
        let (p, n) = (self.degree, self.count());
        let span = find_span(&self.knots, p, n, t)
            .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Knots))?;
        let side = if t >= b { Side::Left } else { Side::Right };
        let first = span - p;
        let values = (first..=span).map(|i| {
            self.knots.get(i..i + p + 2).map_or(0.0, |k| {
                local_basis_array(k, t, side, der.min(MAX_SPLINE_DEGREE))
                    .get(der)
                    .copied()
                    .unwrap_or(0.0)
            })
        });
        Ok((first, values.collect()))
    }

    /// [`Space::basis`] from the left of `t`: at an interior knot, the derivatives of the
    /// polynomial piece that ends there (elsewhere the same as from the right).
    pub fn basis_left(&self, t: f64, der: usize) -> Result<(usize, Vec<f64>)> {
        let [a, b] = self.domain();
        if !t.is_finite() {
            return refuse(NurbsFailure::Parameter);
        }
        let t = t.max(a).min(b);
        if t <= a {
            return self.basis(t, der);
        }
        let p = self.degree;
        // The span [k_s, k_{s+1}) with k_s < t ≤ k_{s+1}.
        let below = self.knots.partition_point(|&x| x < t);
        let span = below
            .checked_sub(1)
            .filter(|s| *s >= p)
            .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Knots))?;
        let first = span - p;
        let values = (first..=span).map(|i| {
            self.knots.get(i..i + p + 2).map_or(0.0, |k| {
                local_basis_array(k, t, Side::Left, der.min(MAX_SPLINE_DEGREE))
                    .get(der)
                    .copied()
                    .unwrap_or(0.0)
            })
        });
        Ok((first, values.collect()))
    }

    /// The `der`-th derivative at `t` of the spline with control values `ctrl`.
    pub fn eval<T: Linear>(&self, ctrl: &[T], t: f64, der: usize) -> Result<T> {
        self.eval_mapped(ctrl, t, der, |v| v.to_h()).map(T::from_h)
    }

    /// Evaluate only local controls through a representation callback, without copying a net.
    pub fn eval_mapped<C>(
        &self,
        ctrl: &[C],
        t: f64,
        der: usize,
        value: impl Fn(&C) -> [f64; 4],
    ) -> Result<[f64; 4]> {
        if ctrl.len() != self.count() {
            return refuse(NurbsFailure::CurveDefinition);
        }
        let (first, values) = self.basis(t, der)?;
        let result = values
            .iter()
            .zip(ctrl.iter().skip(first))
            .fold(<[f64; 4] as Linear>::zero(), |sum, (n, c)| {
                sum.plus(value(c).times(*n))
            });
        if !Linear::finite(result) {
            return refuse(NurbsFailure::Numerical);
        }
        Ok(result)
    }

    /// The splines of this space with `breaks` added as simple knots (those already knots are
    /// left as they are). The result contains this space.
    pub fn refined(&self, breaks: &[f64]) -> Result<Space> {
        let [a, b] = self.domain();
        if breaks.len() > MAX_SPACE_DIMENSION {
            return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
        }
        let mut knots = self.knots.clone();
        for &x in breaks {
            if x > a && x < b && !knots.contains(&x) {
                knots.push(x);
            }
        }
        knots.sort_by(f64::total_cmp);
        Space::new(self.degree, knots)
    }
}

/// A condition on a spline: the value (`der` = 0) or a derivative at `t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cond {
    /// Condition parameter.
    pub t: f64,
    /// Derivative order.
    pub der: usize,
}

/// Interpolation in a space: the spline whose values and derivatives at the conditions are given
/// (as many conditions as the space has basis functions). The system is factored once; each
/// [`Interpolant::fit`] solves it for new data, so one interpolant serves many curves and the
/// rows of a surface alike (the operator is linear).
#[derive(Clone, Debug)]
pub struct Interpolant {
    space: Space,
    conds: Vec<Cond>,
    lu: Lu,
}

impl Interpolant {
    /// Factor a determined confluent interpolation system.
    pub fn new(space: Space, conds: Vec<Cond>) -> Result<Interpolant> {
        let n = space.count();
        if conds.len() != n {
            return refuse(NurbsFailure::CurveDefinition);
        }
        let mut a = filled(n * n, 0.0)?;
        for (r, c) in conds.iter().enumerate() {
            let (first, values) = space.basis(c.t, c.der)?;
            for (k, v) in values.iter().enumerate() {
                if let Some(x) = a.get_mut(r * n + first + k) {
                    *x = *v;
                }
            }
        }
        let lu = Lu::new(n, a)?;
        Ok(Interpolant { space, conds, lu })
    }

    /// Interpolation by a single polynomial piece of the lowest degree that meets `conds` (degree
    /// one less than their number, at least one: a lone value is held constant), on `[a, b]`;
    /// with more than four conditions, a cubic spline whose interior knots average the
    /// conditions' parameters (taken as a sequence with one entry per condition, NURBS Book eq.
    /// 9.8 applied to that confluent sequence, which keeps every basis function's support over
    /// the condition it is matched with).
    pub fn lowest(conds: Vec<Cond>, a: f64, b: f64) -> Result<Interpolant> {
        let mut conds = conds;
        if conds.len() > MAX_SPACE_DIMENSION {
            return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
        }
        if conds.iter().any(|c| !c.t.is_finite() || c.t < a || c.t > b) {
            return refuse(NurbsFailure::Parameter);
        }
        if conds.len() == 1 {
            let c = conds
                .first()
                .copied()
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Input))?;
            // A constant: the value and a zero slope (the caller supplies zero data for it).
            conds.push(Cond { t: c.t, der: 1 });
        }
        let k = conds.len();
        if k <= 4 {
            return Interpolant::new(Space::polynomial(k.saturating_sub(1).max(1), a, b)?, conds);
        }
        let mut tau: Vec<f64> = conds.iter().map(|c| c.t).collect();
        tau.sort_by(f64::total_cmp);
        let mut breaks = vec![a];
        for j in 1..k - 3 {
            breaks.push(
                (tau.get(j)
                    .copied()
                    .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Parameter))?
                    + tau
                        .get(j + 1)
                        .copied()
                        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Parameter))?
                    + tau
                        .get(j + 2)
                        .copied()
                        .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Parameter))?)
                    / 3.0,
            );
        }
        breaks.push(b);
        if breaks.windows(2).any(|w| !matches!(w,[a,b] if a < b)) {
            return refuse(NurbsFailure::Parameter);
        }
        Interpolant::new(Space::with_breaks(3, &breaks)?, conds)
    }

    /// The complete cubic spline interpolant of a space with simple knots at `breaks`: values at
    /// the breaks and first derivatives at both ends of the domain (NURBS Book §9.2.2, end
    /// derivatives given). `space` must have as many basis functions as there are breaks and two
    /// more, as a cubic space with those breaks does.
    pub fn complete(space: Space, breaks: &[f64]) -> Result<Interpolant> {
        let [a, b] = space.domain();
        let mut conds: Vec<Cond> = breaks.iter().map(|&t| Cond { t, der: 0 }).collect();
        conds.push(Cond { t: a, der: 1 });
        conds.push(Cond { t: b, der: 1 });
        Interpolant::new(space, conds)
    }

    /// Space retained by the factored interpolation operator.
    pub fn space(&self) -> &Space {
        &self.space
    }

    /// Ordered interpolation conditions.
    pub fn conds(&self) -> &[Cond] {
        &self.conds
    }

    /// The control values of the spline meeting the conditions with `data` (one per condition).
    pub fn fit<T: Linear>(&self, data: &[T]) -> Result<Vec<T>> {
        if data.len() != self.conds.len() {
            return refuse(NurbsFailure::CurveDefinition);
        }
        let out = self.lu.solve(data)?;
        if out.iter().any(|x| !x.finite()) {
            return refuse(NurbsFailure::Numerical);
        }
        Ok(out)
    }
}

/// Ordered dense LU with partial pivoting; ties retain the first row.
#[derive(Clone, Debug)]
struct Lu {
    n: usize,
    a: Vec<f64>,
    piv: Vec<usize>,
}
impl Lu {
    fn new(n: usize, mut a: Vec<f64>) -> Result<Self> {
        if n > MAX_SPACE_DIMENSION {
            return Err(SolidError::nurbs(OP, NurbsFailure::Storage));
        }
        if n == 0 || n.checked_mul(n) != Some(a.len()) {
            return refuse(NurbsFailure::CurveDefinition);
        }
        if a.iter().any(|x| !x.is_finite()) {
            return refuse(NurbsFailure::Numerical);
        }
        let scale = a.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
        if scale <= 0.0 || !scale.is_finite() {
            return refuse(NurbsFailure::Singular);
        }
        let mut piv = filled(n, 0usize)?;
        for k in 0..n {
            let (mut best, mut big) = (k, 0.0);
            for r in k..n {
                let x = a
                    .get(r * n + k)
                    .copied()
                    .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?
                    .abs();
                if x > big {
                    (best, big) = (r, x);
                }
            }
            if !big.is_finite() || big <= scale * 1e-13 {
                return refuse(NurbsFailure::Singular);
            }
            *piv.get_mut(k)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? = best;
            if best != k {
                for c in 0..n {
                    checked_swap(&mut a, k * n + c, best * n + c)?;
                }
            }
            let d = *a
                .get(k * n + k)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            for r in k + 1..n {
                let f = *a
                    .get(r * n + k)
                    .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?
                    / d;
                *a.get_mut(r * n + k)
                    .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? = f;
                if f != 0.0 {
                    for c in k + 1..n {
                        let upper = *a
                            .get(k * n + c)
                            .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
                        *a.get_mut(r * n + c)
                            .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? -=
                            f * upper;
                    }
                }
            }
        }
        Ok(Self { n, a, piv })
    }
    fn solve<T: Linear>(&self, b: &[T]) -> Result<Vec<T>> {
        let n = self.n;
        if b.len() != n {
            return refuse(NurbsFailure::CurveDefinition);
        }
        if b.iter().any(|x| !x.finite()) {
            return refuse(NurbsFailure::Numerical);
        }
        let mut x = filled(n, T::zero())?;
        for (out, value) in x.iter_mut().zip(b) {
            *out = *value;
        }
        for (k, &p) in self.piv.iter().enumerate() {
            checked_swap(&mut x, k, p)?;
        }
        for r in 0..n {
            let row = self
                .a
                .get(r * n..r * n + r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let prefix = x
                .get(..r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let initial = *x
                .get(r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let acc = row
                .iter()
                .zip(prefix)
                .fold(initial, |acc, (l, xc)| acc.plus(xc.times(-l)));
            *x.get_mut(r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? = acc;
        }
        for r in (0..n).rev() {
            let row = self
                .a
                .get(r * n + r + 1..(r + 1) * n)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let suffix = x
                .get(r + 1..)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let initial = *x
                .get(r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            let acc = row
                .iter()
                .zip(suffix)
                .fold(initial, |acc, (u, xc)| acc.plus(xc.times(-u)));
            let diagonal = *self
                .a
                .get(r * n + r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))?;
            *x.get_mut(r)
                .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))? =
                acc.times(1.0 / diagonal);
        }
        Ok(x)
    }
}

/// The control values in `to` of the spline with control values `ctrl` in `from`, which `to`
/// contains: the same domain, a degree at least as high, and every knot of `from` among those of
/// `to` (with a polynomial `from` when the degree rises). Exact: Bézier degree elevation (NURBS
/// Book §5.5) to the target degree, then Boehm knot insertion (§5.2) of the knots `to` adds.
pub fn embed<T: Linear>(from: &Space, ctrl: &[T], to: &Space) -> Result<Vec<T>> {
    if ctrl.len() != from.count() {
        return refuse(NurbsFailure::CurveDefinition);
    }
    let ([a0, b0], [a1, b1]) = (from.domain(), to.domain());
    if a0 != a1 || b0 != b1 {
        return refuse(NurbsFailure::Knots);
    }
    let mut p = from.degree();
    let mut knots = from.knots().to_vec();
    let mut pts: Vec<T> = ctrl.to_vec();
    if p > to.degree() {
        return refuse(NurbsFailure::Knots);
    }
    if p < to.degree() {
        if from.count() != p + 1 {
            return Err(SolidError::nurbs(OP, NurbsFailure::Degree));
        }
        while p < to.degree() {
            pts = elevate_bezier(&pts);
            p += 1;
        }
        knots = filled(p + 1, a0)?;
        knots.extend(std::iter::repeat_n(b0, p + 1));
    }
    // The knots `to` adds: a merge of the two sorted vectors.
    let target = to.knots();
    let mut missing = Vec::new();
    let mut j = 0;
    for &x in target {
        match knots.get(j) {
            Some(&k) if k == x => j += 1,
            Some(&k) if k < x => return refuse(NurbsFailure::Knots),
            _ => missing.push(x),
        }
    }
    if j != knots.len() {
        return refuse(NurbsFailure::Knots);
    }
    let mut h: Vec<[f64; 4]> = pts.iter().map(|x| x.to_h()).collect();
    for x in missing {
        (knots, h) = crate::eval::pcurve::insert_guide_knot(p, &knots, &h, x)
            .map_err(|_| SolidError::nurbs(OP, NurbsFailure::Knots))?;
    }
    if knots.as_slice() != target {
        return refuse(NurbsFailure::Knots);
    }
    if h.iter().flatten().any(|x| !x.is_finite()) {
        return refuse(NurbsFailure::Numerical);
    }
    Ok(h.into_iter().map(T::from_h).collect())
}

/// The tensor-product interpolant of the data `f(k, l)`, condition `k` of `along` and condition
/// `l` of `across`: `along` applied to each column of data (fixed `l`), then `across` to each
/// row of the control values found (fixed control index along). The net is `net[a][b]`, `a`
/// along and `b` across. Interpolation is linear in the data, so the order of the two steps
/// does not change the net (up to rounding).
pub fn tensor_fit<T: Linear>(
    along: &Interpolant,
    across: &Interpolant,
    mut f: impl FnMut(usize, usize) -> T,
) -> Result<Vec<Vec<T>>> {
    let (ns, nt) = (along.conds().len(), across.conds().len());
    let mut cols: Vec<Vec<T>> = Vec::new();
    for l in 0..nt {
        let data: Vec<T> = (0..ns).map(|k| f(k, l)).collect();
        cols.push(along.fit(&data)?);
    }
    let mut net = Vec::new();
    for a in 0..along.space().count() {
        let data = cols
            .iter()
            .map(|c| {
                c.get(a)
                    .copied()
                    .ok_or_else(|| SolidError::nurbs(OP, NurbsFailure::Index))
            })
            .collect::<Result<Vec<T>>>()?;
        net.push(across.fit(&data)?);
    }
    Ok(net)
}

/// A tensor-product net evaluated from precomputed basis functions: `Σ N_k M_l net[i + k][j +
/// l]` for `n = (i, N)` along and `m = (j, M)` across, as [`Space::basis`] returns them (values
/// or derivatives). Entries outside the net count as zero.
pub fn contract<T: Linear>(net: &[Vec<T>], n: &(usize, Vec<f64>), m: &(usize, Vec<f64>)) -> T {
    let mut sum = T::zero();
    for (k, nk) in n.1.iter().enumerate() {
        let Some(col) = net.get(n.0 + k) else {
            continue;
        };
        for (l, ml) in m.1.iter().enumerate() {
            if let Some(p) = col.get(m.0 + l) {
                sum = sum.plus(p.times(nk * ml));
            }
        }
    }
    sum
}

/// A Bézier piece's control values one degree higher, the same polynomial (NURBS Book eq. 5.36):
/// `Qᵢ = (i/(p+1))·Pᵢ₋₁ + (1 − i/(p+1))·Pᵢ`.
fn elevate_bezier<T: Linear>(pts: &[T]) -> Vec<T> {
    let p = pts.len().saturating_sub(1);
    let at = |i: usize| pts.get(i).copied().unwrap_or_else(T::zero);
    (0..=p + 1)
        .map(|i| {
            let a = i as f64 / (p + 1) as f64;
            let prev = if i == 0 {
                T::zero()
            } else {
                at(i - 1).times(a)
            };
            prev.plus(at(i).times(1.0 - a))
        })
        .collect()
}

/// A monotone piecewise cubic Hermite function through `(x_k, y_k)`, both strictly increasing
/// (Fritsch and Carlson): slopes are the weighted harmonic means of the neighbouring secants
/// (Fritsch and Butland), the secant at the ends. Its slope is positive everywhere, and through
/// two points it is the straight line.
#[derive(Clone, Debug, PartialEq)]
pub struct Monotone {
    x: Vec<f64>,
    y: Vec<f64>,
    m: Vec<f64>,
}

impl Monotone {
    /// The monotone cubic through `(x, y)`.
    ///
    /// # Errors
    ///
    /// [`NurbsFailure::Input`] for fewer than two points, counts that differ, or values that
    /// are not finite or do not increase strictly; [`NurbsFailure::Numerical`] for points so
    /// close together that a slope is not a finite number.
    pub fn new(x: Vec<f64>, y: Vec<f64>) -> Result<Monotone> {
        let n = x.len();
        if n < 2 || y.len() != n {
            return refuse(NurbsFailure::Input);
        }
        let increasing = |v: &[f64]| {
            v.iter().all(|t| t.is_finite()) && v.windows(2).all(|w| matches!(w, [a, b] if a < b))
        };
        if !increasing(&x) || !increasing(&y) {
            return refuse(NurbsFailure::Input);
        }
        let h: Vec<f64> = x
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some(b - a),
                _ => None,
            })
            .collect();
        let d: Vec<f64> = y
            .windows(2)
            .zip(&h)
            .filter_map(|(w, h)| match w {
                [a, b] => Some((b - a) / h),
                _ => None,
            })
            .collect();
        let mut m = Vec::new();
        m.push(d.first().copied().unwrap_or(0.0));
        for ((hh, dd), _) in h.windows(2).zip(d.windows(2)).zip(1..n - 1) {
            if let ([h0, h1], [d0, d1]) = (hh, dd) {
                let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
                m.push((w1 + w2) / (w1 / d0 + w2 / d1));
            }
        }
        m.push(d.last().copied().unwrap_or(0.0));
        // Finite points can still give a secant that overflows (a rise over a width below
        // the smallest normal number), and then no slope is a number.
        if !h.iter().chain(&d).chain(&m).all(|c| c.is_finite()) {
            return refuse(NurbsFailure::Numerical);
        }
        Ok(Monotone { x, y, m })
    }

    /// The value and the first two derivatives at `t` (clamped to the points' range).
    pub fn eval(&self, t: f64) -> [f64; 3] {
        let n = self.x.len();
        let (Some(&lo), Some(&hi)) = (self.x.first(), self.x.last()) else {
            return [0.0; 3];
        };
        // held to [lo, hi], a NaN left one (an if-chain: the panic-site check reads named
        // bounds of `clamp` as unproven)
        let t = if t < lo {
            lo
        } else if t > hi {
            hi
        } else {
            t
        };
        let k = self
            .x
            .partition_point(|x| *x <= t)
            .saturating_sub(1)
            .min(n.saturating_sub(2));
        let g = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
        let (x0, x1, y0, y1, m0, m1) = (
            g(&self.x, k),
            g(&self.x, k + 1),
            g(&self.y, k),
            g(&self.y, k + 1),
            g(&self.m, k),
            g(&self.m, k + 1),
        );
        let h = x1 - x0;
        let s = (t - x0) / h;
        let (s2, s3) = (s * s, s * s * s);
        let value = (2.0 * s3 - 3.0 * s2 + 1.0) * y0
            + (s3 - 2.0 * s2 + s) * h * m0
            + (-2.0 * s3 + 3.0 * s2) * y1
            + (s3 - s2) * h * m1;
        let d1 = ((6.0 * s2 - 6.0 * s) * y0
            + (3.0 * s2 - 4.0 * s + 1.0) * h * m0
            + (-6.0 * s2 + 6.0 * s) * y1
            + (3.0 * s2 - 2.0 * s) * h * m1)
            / h;
        let d2 = ((12.0 * s - 6.0) * y0
            + (6.0 * s - 4.0) * h * m0
            + (-12.0 * s + 6.0) * y1
            + (6.0 * s - 2.0) * h * m1)
            / (h * h);
        [value, d1, d2]
    }
}

#[cfg(test)]
#[path = "spline_space_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
