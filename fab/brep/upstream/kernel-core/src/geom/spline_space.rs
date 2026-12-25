//! Clamped spline operators and deterministic confluent interpolation, moved to
//! [`solidcore_nurbs::spline_space`]. The kernel keeps its types as thin wrappers so that their errors
//! stay the kernel's: each [`Refusal`] becomes the [`NurbsFailure`] of the same name under
//! operation `geom::spline_space`, as before. `Debug` prints the moved type, so it reads as it
//! did. Points ([`Vec3`]) are carried here.
use crate::error::nurbs::NurbsFailure;
use crate::math::Vec3;
use crate::{Result, SolidError};
use solidcore_nurbs::spline_space as moved;

pub use solidcore_nurbs::spline_space::{
    contract, Cond, Linear, Refusal, MAX_END_FACTOR, MAX_SPACE_DIMENSION,
};

/// The operation its failures name.
pub(crate) const OP: &str = "geom::spline_space";

/// The kernel's error for a spline-space refusal.
pub fn error(reason: Refusal) -> SolidError {
    SolidError::nurbs(
        OP,
        match reason {
            Refusal::CurveDefinition => NurbsFailure::CurveDefinition,
            Refusal::Degree => NurbsFailure::Degree,
            Refusal::Index => NurbsFailure::Index,
            Refusal::Input => NurbsFailure::Input,
            Refusal::Knots => NurbsFailure::Knots,
            Refusal::Memory => NurbsFailure::Memory,
            Refusal::Numerical => NurbsFailure::Numerical,
            Refusal::Parameter => NurbsFailure::Parameter,
            Refusal::Singular => NurbsFailure::Singular,
            Refusal::Storage => NurbsFailure::Storage,
        },
    )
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

/// A clamped B-spline space ([`moved::Space`]).
#[derive(Clone, PartialEq)]
pub struct Space(moved::Space);

impl std::fmt::Debug for Space {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Space {
    /// Validate the bounded clamped knot space.
    pub fn new(degree: usize, knots: Vec<f64>) -> Result<Space> {
        moved::Space::new(degree, knots).map(Space).map_err(error)
    }

    /// Polynomials of `degree` on `[a, b]` (one Bézier piece).
    pub fn polynomial(degree: usize, a: f64, b: f64) -> Result<Space> {
        moved::Space::polynomial(degree, a, b)
            .map(Space)
            .map_err(error)
    }

    /// Splines of `degree` with a simple knot at every interior break.
    pub fn with_breaks(degree: usize, breaks: &[f64]) -> Result<Space> {
        moved::Space::with_breaks(degree, breaks)
            .map(Space)
            .map_err(error)
    }

    /// Polynomial degree.
    pub fn degree(&self) -> usize {
        self.0.degree()
    }

    /// Complete immutable clamped knot vector.
    pub fn knots(&self) -> &[f64] {
        self.0.knots()
    }

    /// The number of basis functions (control points of a spline in the space).
    pub fn count(&self) -> usize {
        self.0.count()
    }

    /// The domain `[a, b]`.
    pub fn domain(&self) -> [f64; 2] {
        self.0.domain()
    }

    /// [`moved::Space::basis`].
    pub fn basis(&self, t: f64, der: usize) -> Result<(usize, Vec<f64>)> {
        self.0.basis(t, der).map_err(error)
    }

    /// [`moved::Space::basis_left`].
    pub fn basis_left(&self, t: f64, der: usize) -> Result<(usize, Vec<f64>)> {
        self.0.basis_left(t, der).map_err(error)
    }

    /// The `der`-th derivative at `t` of the spline with control values `ctrl`.
    pub fn eval<T: Linear>(&self, ctrl: &[T], t: f64, der: usize) -> Result<T> {
        self.0.eval(ctrl, t, der).map_err(error)
    }

    /// Evaluate only local controls through a representation callback, without copying a net.
    pub fn eval_mapped<C>(
        &self,
        ctrl: &[C],
        t: f64,
        der: usize,
        value: impl Fn(&C) -> [f64; 4],
    ) -> Result<[f64; 4]> {
        self.0.eval_mapped(ctrl, t, der, value).map_err(error)
    }

    /// The splines of this space with `breaks` added as simple knots.
    pub fn refined(&self, breaks: &[f64]) -> Result<Space> {
        self.0.refined(breaks).map(Space).map_err(error)
    }
}

/// Interpolation in a space ([`moved::Interpolant`]). It keeps its space as a kernel [`Space`]
/// too, so [`Interpolant::space`] lends one.
#[derive(Clone)]
pub struct Interpolant {
    space: Space,
    operator: moved::Interpolant,
}

impl std::fmt::Debug for Interpolant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.operator.fmt(f)
    }
}

impl Interpolant {
    fn held(operator: moved::Interpolant) -> Interpolant {
        Interpolant {
            space: Space(operator.space().clone()),
            operator,
        }
    }

    /// Factor a determined confluent interpolation system.
    pub fn new(space: Space, conds: Vec<Cond>) -> Result<Interpolant> {
        moved::Interpolant::new(space.0, conds)
            .map(Interpolant::held)
            .map_err(error)
    }

    /// [`moved::Interpolant::lowest`].
    pub fn lowest(conds: Vec<Cond>, a: f64, b: f64) -> Result<Interpolant> {
        moved::Interpolant::lowest(conds, a, b)
            .map(Interpolant::held)
            .map_err(error)
    }

    /// [`moved::Interpolant::periodic`].
    pub fn periodic(space: Space, nodes: Vec<f64>) -> Result<Interpolant> {
        moved::Interpolant::periodic(space.0, nodes)
            .map(Interpolant::held)
            .map_err(error)
    }

    /// [`moved::Interpolant::complete`].
    pub fn complete(space: Space, breaks: &[f64]) -> Result<Interpolant> {
        moved::Interpolant::complete(space.0, breaks)
            .map(Interpolant::held)
            .map_err(error)
    }

    /// Space retained by the factored interpolation operator.
    pub fn space(&self) -> &Space {
        &self.space
    }

    /// Ordered interpolation conditions.
    pub fn conds(&self) -> &[Cond] {
        self.operator.conds()
    }

    /// The control values of the spline meeting the conditions with `data` (one per condition).
    pub fn fit<T: Linear>(&self, data: &[T]) -> Result<Vec<T>> {
        self.operator.fit(data).map_err(error)
    }
}

/// [`moved::embed`].
pub fn embed<T: Linear>(from: &Space, ctrl: &[T], to: &Space) -> Result<Vec<T>> {
    moved::embed(&from.0, ctrl, &to.0).map_err(error)
}

/// [`moved::tensor_fit`].
pub fn tensor_fit<T: Linear>(
    along: &Interpolant,
    across: &Interpolant,
    f: impl FnMut(usize, usize) -> T,
) -> Result<Vec<Vec<T>>> {
    moved::tensor_fit(&along.operator, &across.operator, f).map_err(error)
}

/// A monotone piecewise cubic Hermite function through increasing data ([`moved::Monotone`]).
#[derive(Clone, PartialEq)]
pub struct Monotone(moved::Monotone);

impl std::fmt::Debug for Monotone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Monotone {
    /// The monotone cubic through `(x, y)` ([`moved::Monotone::new`]).
    ///
    /// # Errors
    ///
    /// [`NurbsFailure::Input`] or [`NurbsFailure::Numerical`], as there.
    pub fn new(x: Vec<f64>, y: Vec<f64>) -> Result<Monotone> {
        moved::Monotone::new(x, y).map(Monotone).map_err(error)
    }

    /// [`moved::Monotone::with_end_factors`].
    ///
    /// # Errors
    ///
    /// [`NurbsFailure::Input`] or [`NurbsFailure::Numerical`], as there.
    pub fn with_end_factors(x: Vec<f64>, y: Vec<f64>, factors: [f64; 2]) -> Result<Monotone> {
        moved::Monotone::with_end_factors(x, y, factors)
            .map(Monotone)
            .map_err(error)
    }

    /// The value and the first two derivatives at `t` (clamped to the points' range).
    pub fn eval(&self, t: f64) -> [f64; 3] {
        self.0.eval(t)
    }
}

#[cfg(test)]
#[path = "spline_space_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
