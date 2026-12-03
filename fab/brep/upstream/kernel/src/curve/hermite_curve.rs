//! Cubic Hermite curves: a cubic on `[0, 1]` from two end points and their first
//! derivatives, used inside the numerical algorithms (marching, fillets).
//!
//! Upstream: `source/SMLib/inc/SmHermiteCurve.h`, `source/SMLib/src/SmHermiteCurve.cpp`.
//!
//! | Rust                                       | Upstream                                         |
//! |--------------------------------------------|--------------------------------------------------|
//! | [`HermiteCurve`]                           | `SmHermiteCurve`                                 |
//! | [`HermiteCurve::new`]                      | `SmHermiteCurve(SmPoint3d, SmVector3d, SmPoint3d, SmVector3d, ULONG)` |
//! | [`HermiteCurve::from_2d`]                  | `SmHermiteCurve(SmPoint2d, SmVector2d, SmPoint2d, SmVector2d, ULONG)` |
//! | [`HermiteCurve::empty`], `Default`         | `SmHermiteCurve(ULONG lDim = 3)`                 |
//! | `Drop` (implicit)                          | `SmHermiteCurve::~SmHermiteCurve`                |
//! | [`HermiteCurve::approx_eq`]                | `SmHermiteCurve::operator==`                     |
//! | [`HermiteCurve::calculate_continuities`]   | `SmHermiteCurve::CalculateContinuities`          |
//! | [`HermiteCurve::calculate_bounding_box`]   | `SmHermiteCurve::CalculateBoundingBox`           |
//! | [`HermiteCurve::chord_height`]             | `SmHermiteCurve::ComputeChordHeight`             |
//! | [`HermiteCurve::bezier_points`]            | `SmHermiteCurve::GetBezierPoints`                |
//! | [`HermiteCurve::natural_interval`]         | `SmHermiteCurve::GetNaturalInterval`             |
//! | [`HermiteCurve::knots`]                    | `SmHermiteCurve::GetKnots`                       |
//! | [`HermiteCurve::evaluate`]                 | `SmHermiteCurve::Evaluate`                       |
//! | [`HermiteCurve::evaluate_point`]           | `SmHermiteCurve::EvaluatePoint`                  |
//! | [`HermiteCurve::read_from_db`]             | `SmHermiteCurve::ReadFromDB`                     |
//! | [`HermiteCurve::write_to_db`]              | `SmHermiteCurve::WriteToDB`                      |
//! | [`HermiteCurve::TYPE`], [`HermiteCurve::type_code`], [`HermiteCurve::type_string`], [`HermiteCurve::class_string`] | `GetType`, `GetTypeString`, `GetClassString` (`SM_COMMON`) |
//! | [`HermiteCurve::is_kind_of`]               | `SmHermiteCurve::IsKindOf`                       |
//!
//! Deviations:
//! - **Curve base.** `SmHermiteCurve` derives from `SmCurve` (units `curve.curve_*`).
//!   The only base state the class uses is the image-space dimension, kept here as
//!   [`HermiteCurve::dim`] (the base constructor `SmCurve(ULONG)` sets it; its
//!   `Notify` call has no context to reach). `SmCurve::operator==` (same type, same
//!   dimension) is the dimension test in [`HermiteCurve::approx_eq`], the type test
//!   being the Rust type. [`HermiteCurve::is_kind_of`] adds `SmHermiteCurve_TYPE` to
//!   `SmCurve::IsKindOf` ([`crate::curve::curve::p2::is_kind_of`]). As a
//!   [`crate::curve::curve::Curve`] kind the class gets the `SmCurve` base defaults.
//! - Out-params become return values; arguments upstream marks `NotUsed`
//!   (`CalculateContinuities`' angle tolerance, `CalculateBoundingBox`'s interval
//!   and expand flag, `Evaluate`'s `bFromLeft`) are dropped. `CalculateBoundingBox`
//!   keeps its optional in/out boxes as `Option<&mut _>`: the pseudo box keeps its
//!   previous intervals when a basis is set, so its prior state matters.
//! - `Evaluate` returns `num_derivs + 1` vectors. Upstream zeroes derivatives
//!   `4..num_derivs` (exclusive) and leaves entry `num_derivs` (for
//!   `num_derivs >= 4`) as the caller had it; the port returns zero there too
//!   (WR-26).
//! - `ReadFromDB` always builds a new curve (upstream's "fill the curve passed in"
//!   branch and its `IsKindOf` check have no counterpart; its type, dimension,
//!   context and version arguments are unused upstream and dropped). The new curve
//!   has dimension 3 and uninitialised members ([`Vec3::UNDEF`], the
//!   `SmVector3d` member initialisers), so an ASCII value whose extraction is
//!   skipped stays `SM_UNDEF_DOUBLE`. A short binary read is an
//!   error (upstream: undefined values, see `topology::database_io`).
//! - `WriteToDB` is not in the plan's unit list (the write side has no unit); it is
//!   ported here, next to its reader, for `topology::geometry_write`. Its version
//!   argument is unused upstream and kept for the dispatcher.
//! - `CalculateBoundingBox` ignores a failure of `MakeUnitOrthoVectors`, as upstream
//!   (a chord whose squared length overflows); upstream then passes an uninitialised
//!   second axis and a zero third axis to `SetBasis`, which fails on the zero
//!   determinant, so the port leaves the pseudo box's basis unchanged.
//! - The offset constructor, `ComputeAngleSpannedInDegrees`,
//!   `GetBSplineControlPolygon`, `AssertValid`, `GetMemoryUsed`,
//!   `GetRootCurve` and `Dump` are not part of this unit.

use crate::curve::curve::p2::HERMITE_CURVE_TYPE;
use crate::error::Result;
use crate::geom::assert_array::ObjectKey;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent3d::Extent3d;
use crate::geom::geom_utility::p1::segment_point_distance;
use crate::geom::geom_utility::p2::ContinuityType;
use crate::geom::polar_box::PolarBox;
use crate::geom::pseudo_box::PseudoBox;
use crate::geom::tol::{context_zone_tol_3d, is_zero, SmallTopoType};
use crate::geom::vector2d::{Point2, Vec2};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::{max2, EFF_ZERO, EFF_ZERO_SQ};
use crate::nurbs::b_spline_curve::p1::BSplineCurve;
use crate::nurbs::crv_basic::Curve as NurbCurve;
use crate::nurbs::math::{gamma, CPoint, NOW};
use crate::topology::database_io::{DatabaseReader, DatabaseWriter, FileType};

/// Bound the distance of an entire cubic Bezier from its finite endpoint segment.
/// The convex hull property puts every curve point within the larger distance of
/// the two inner controls to the segment. Unlike distance to the infinite line,
/// this also bounds overshoot and cubics whose endpoints coincide.
/// Coordinates must be finite and small enough for segment distance arithmetic.
#[must_use]
pub fn cubic_chord_bound([a, c, d, b]: [Point3; 4]) -> f64 {
    let (c_distance, _) = segment_point_distance(a, b, c);
    let (d_distance, _) = segment_point_distance(a, b, d);
    max2(c_distance, d_distance)
}

/// What a cubic Bezier curve on `[0, 1]`, the curve a profile cubic is built as, stands as in
/// the model ([`classify_cubic`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CubicStanding {
    /// The whole curve lies within the model's zone tolerance of the segment between its ends:
    /// the model cannot tell it from that segment.
    Chord,
    /// A curve that passes the B-spline curve check.
    Curve,
    /// A curve the B-spline curve check refuses (a speed or a radius of curvature below its
    /// tolerance, for example), which no body could keep.
    Refused,
}

/// [`CubicStanding`] of the cubic Bezier curve through `points` on `[0, 1]`: its chord where
/// [`cubic_chord_bound`] is at most the model's zone tolerance (the kernel's absolute linear
/// tolerance, [`ZONE_TOL_3D`](crate::geom::tol::ZONE_TOL_3D) unless the session sets another),
/// else the verdict of [`BSplineCurve::assert_valid`] on the curve.
///
/// # Errors
///
/// Those of building the curve and of its check's analyses.
pub fn classify_cubic(k: &Kernel, points: [Point3; 4]) -> Result<CubicStanding> {
    if cubic_chord_bound(points) <= context_zone_tol_3d(k, None, SmallTopoType::NormalSize) {
        return Ok(CubicStanding::Chord);
    }
    let poles = points
        .iter()
        .map(|p| CPoint::new(p.x, p.y, p.z, NOW))
        .collect();
    let nurb = NurbCurve::new(poles, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])?;
    let curve = BSplineCurve::from_nurb(nurb, 3, false);
    Ok(if curve.assert_valid(k, None, false, ObjectKey(0))? {
        CubicStanding::Curve
    } else {
        CubicStanding::Refused
    })
}

/// One piece of a cubic Bezier curve on `[0, 1]` ([`cubic_pieces`]): the cubic Bezier curve
/// through `points` on `[0, 1]` and what it stands as ([`classify_cubic`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicPiece {
    /// Its four control points.
    pub points: [Point3; 4],
    /// What it stands as in the model.
    pub standing: CubicStanding,
}

/// The two halves of the cubic Bezier curve through `points`, split at parameter 1/2 by de
/// Casteljau's construction: together they are the same curve, each again a cubic Bezier
/// curve on `[0, 1]`.
fn halve_cubic([a, b, c, d]: [Point3; 4]) -> ([Point3; 4], [Point3; 4]) {
    let ab = 0.5 * (a + b);
    let bc = 0.5 * (b + c);
    let cd = 0.5 * (c + d);
    let abc = 0.5 * (ab + bc);
    let bcd = 0.5 * (bc + cd);
    let mid = 0.5 * (abc + bcd);
    ([a, ab, abc, mid], [mid, bcd, cd, d])
}

/// Whether the cubic Bezier curve through `points` runs forward along its chord all the way:
/// the projections of its control points on the chord direction strictly increase from start to
/// end. Its derivative along the chord is then a quadratic whose Bernstein coefficients (the
/// steps between those projections) are all positive, so the curve never stops or turns back,
/// and the next piece cannot fold back over it.
fn runs_along_chord([a, b, c, d]: [Point3; 4]) -> bool {
    let along = d - a;
    let (pb, pc, pd) = ((b - a).dot(along), (c - a).dot(along), (d - a).dot(along));
    0.0 < pb && pb < pc && pc < pd
}

/// The cubic Bezier curve through `points` on `[0, 1]` as pieces the model can keep, in order
/// from its start: the whole curve when [`classify_cubic`] does not refuse it. A curve the
/// B-spline curve check refuses (#16190: a bend whose radius is below the check's tolerance,
/// which is relative to the curve's own size) is split exactly at parameter 1/2, and each refused
/// half again, until every piece is either a curve the check passes or lies within the zone
/// tolerance of its chord ([`CubicStanding::Chord`]). The pieces are the same curve, except that
/// a chord piece is its chord, as the model cannot tell them apart.
///
/// The whole curve is returned as [`CubicStanding::Refused`] when no such split exists: when a
/// chord piece has its ends within the zone tolerance of each other (a point, which cannot be an
/// edge: a curve refused at a zero-speed end keeps a refused piece there at every split down to
/// that size), when a chord piece does not run forward along its chord ([`runs_along_chord`]: a
/// curve that stops and turns back would become lines folded over each other), or when a piece
/// would be split more often than a parameter on `[0, 1]` resolves
/// (`f64::MANTISSA_DIGITS` halvings).
///
/// # Errors
///
/// Those of [`classify_cubic`] on the curve or a piece.
pub fn cubic_pieces(k: &Kernel, points: [Point3; 4]) -> Result<Vec<CubicPiece>> {
    let standing = classify_cubic(k, points)?;
    let whole = vec![CubicPiece { points, standing }];
    if standing != CubicStanding::Refused {
        return Ok(whole);
    }
    let zone = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
    let mut pieces = Vec::new();
    // The pieces still to classify, with their number of halvings; the next one last.
    let (first, second) = halve_cubic(points);
    let mut pending = vec![(second, 1u32), (first, 1u32)];
    while let Some((piece, depth)) = pending.pop() {
        let standing = classify_cubic(k, piece)?;
        let [start, _, _, end] = piece;
        match standing {
            CubicStanding::Refused => {
                if depth >= f64::MANTISSA_DIGITS {
                    return Ok(whole);
                }
                let (first, second) = halve_cubic(piece);
                pending.push((second, depth + 1));
                pending.push((first, depth + 1));
            }
            CubicStanding::Chord if (end - start).length() <= zone || !runs_along_chord(piece) => {
                return Ok(whole)
            }
            CubicStanding::Chord | CubicStanding::Curve => pieces.push(CubicPiece {
                points: piece,
                standing,
            }),
        }
    }
    Ok(pieces)
}

/// A cubic Hermite curve on `[0, 1]` (`SmHermiteCurve`):
///
/// ```text
/// H(t) = (2t³ - 3t² + 1) P1 + (t³ - 2t² + t) D1 + (-2t³ + 3t²) P2 + (t³ - t²) D2
///      = P1 + t (D1 + t (C + t D))           (power basis)
/// ```
#[derive(Debug, Clone, Copy)]
pub struct HermiteCurve {
    /// Image-space dimension (`SmCurve::m_lDim`).
    dim: u64,
    /// Initial point (`m_vP1`).
    p1: Point3,
    /// Initial derivative (`m_vD1`).
    d1: Vec3,
    /// Final point (`m_vP2`).
    p2: Point3,
    /// Final derivative (`m_vD2`).
    d2: Vec3,
    /// `C` of the power basis (`m_vC`).
    c: Vec3,
    /// `D` of the power basis (`m_vD`).
    d: Vec3,
}

/// `SmHermiteCurve()`: [`HermiteCurve::empty`] of dimension 3.
impl Default for HermiteCurve {
    fn default() -> Self {
        Self::empty(3)
    }
}

impl HermiteCurve {
    /// `SmHermiteCurve_TYPE` (`CURV_BASE_TYPE + 34`).
    pub const TYPE: i64 = HERMITE_CURVE_TYPE;

    /// The curve from `p1` with derivative `d1` to `p2` with derivative `d2`, of
    /// image dimension `dim` (upstream default 3).
    #[must_use]
    pub fn new(p1: Point3, d1: Vec3, p2: Point3, d2: Vec3, dim: u64) -> Self {
        // Store C and D of power form
        let c = -3.0 * p1 - 2.0 * d1 + 3.0 * p2 - d2;
        let d = 2.0 * p1 + d1 - 2.0 * p2 + d2;
        Self {
            dim,
            p1,
            d1,
            p2,
            d2,
            c,
            d,
        }
    }

    /// The curve of 2D points and derivatives (`z = 0`), of image dimension `dim`
    /// (upstream default 2).
    #[must_use]
    pub fn from_2d(p1: Point2, d1: Vec2, p2: Point2, d2: Vec2, dim: u64) -> Self {
        Self::new(
            Vec3::from(p1),
            Vec3::from(d1),
            Vec3::from(p2),
            Vec3::from(d2),
            dim,
        )
    }

    /// The empty curve built for reading (`SmHermiteCurve(ULONG lDim)`): every
    /// vector uninitialised ([`Vec3::UNDEF`]).
    #[must_use]
    pub const fn empty(dim: u64) -> Self {
        Self {
            dim,
            p1: Vec3::UNDEF,
            d1: Vec3::UNDEF,
            p2: Vec3::UNDEF,
            d2: Vec3::UNDEF,
            c: Vec3::UNDEF,
            d: Vec3::UNDEF,
        }
    }

    /// Image-space dimension (`GetDim`).
    #[must_use]
    pub const fn dim(&self) -> u64 {
        self.dim
    }

    /// Initial point.
    #[must_use]
    pub const fn start_point(&self) -> Point3 {
        self.p1
    }

    /// Initial first derivative.
    #[must_use]
    pub const fn start_derivative(&self) -> Vec3 {
        self.d1
    }

    /// Final point.
    #[must_use]
    pub const fn end_point(&self) -> Point3 {
        self.p2
    }

    /// Final first derivative.
    #[must_use]
    pub const fn end_derivative(&self) -> Vec3 {
        self.d2
    }

    /// `C` and `D` of the power basis `P1 + t (D1 + t (C + t D))`.
    #[must_use]
    pub const fn power_basis(&self) -> (Vec3, Vec3) {
        (self.c, self.d)
    }

    /// Upstream's tolerant equality (`operator==`): the same curve object, or equal
    /// dimensions and every defining vector equal under [`Vec3::approx_eq`].
    #[must_use]
    pub fn approx_eq(&self, other: &Self) -> bool {
        // low work
        if std::ptr::eq(self, other) {
            return true;
        }

        // first check the base (SmCurve::operator==: same type, same dimension)
        if self.dim != other.dim {
            return false;
        }

        // check equivalence of these objects
        self.p1.approx_eq(other.p1)
            && self.d1.approx_eq(other.d1)
            && self.p2.approx_eq(other.p2)
            && self.d2.approx_eq(other.d2)
            && self.c.approx_eq(other.c)
            && self.d.approx_eq(other.d)
    }

    /// Minimum continuity of the curve and the continuity at each of its two unique
    /// knots (`CalculateContinuities`): `CInfinity` and `[Discontinuous;
    /// 2]`.
    #[must_use]
    pub fn calculate_continuities(&self) -> (ContinuityType, Vec<ContinuityType>) {
        (
            ContinuityType::CInfinity,
            vec![ContinuityType::Discontinuous, ContinuityType::Discontinuous],
        )
    }

    /// Bounding boxes of the Bezier control polygon (`CalculateBoundingBox`; never
    /// expanded).
    ///
    /// `normal_box` is replaced by the axis-aligned box of the four control points.
    /// `pseudo_box` gets the basis "chord, then start derivative" (reset to the
    /// default box when the chord is zero) and grows its intervals to contain the
    /// points. `polar_box` is reset and given the three polygon legs.
    ///
    /// # Errors
    ///
    /// None (kept fallible for the callers).
    pub fn calculate_bounding_box(
        &self,
        normal_box: Option<&mut Extent3d>,
        mut pseudo_box: Option<&mut PseudoBox>,
        polar_box: Option<&mut PolarBox>,
    ) -> Result<()> {
        // Compute Bezier polygon for Hermite and use points to compute bounding
        // boxes.
        let pnts = self.bezier_points();
        let [p0, p1, p2, p3] = pnts;

        // Compute the basis vectors of the PseudoBox using the control polygon
        if let Some(pb) = pseudo_box.as_deref_mut() {
            let v1 = p3 - p0;

            // Note pseudoBox principle direction is set from beg to end points.
            // 2nd axis is selected by the begin point tangent.
            // When the curve is closed the pseudo box gets default directions
            if is_zero(v1.length_squared()) {
                // use default basis vectors
                *pb = PseudoBox::new();
            } else {
                // Upstream ignores both statuses. `MakeUnitOrthoVectors` only fails here
                // when the chord unitizes to the zero vector (its squared length
                // overflows): it then leaves `sBasis2` uninitialised and `sBasis3` the
                // zero vector, so `SetBasis` sees a zero determinant, fails, and the box
                // keeps its basis.
                if let Ok([b1, b2, b3]) = v1.make_unit_ortho_vectors(Some(self.d1)) {
                    let _ = pb.set_basis(b1, b2, b3);
                }
            }
        }

        // load the bounding boxes
        if let Some(nb) = normal_box {
            *nb = Extent3d::from_point(p0);
            nb.add_point(p1);
            nb.add_point(p2);
            nb.add_point(p3);
        }
        if let Some(pb) = pseudo_box {
            for p in pnts {
                pb.add_point(p);
            }
        }
        if let Some(pb) = polar_box {
            pb.reset();
            pb.add_vector(p1 - p0, None);
            pb.add_vector(p2 - p1, None);
            pb.add_vector(p3 - p2, None);
        }
        Ok(())
    }

    /// Position and the first `num_derivs` derivatives at `param`
    /// (`Evaluate`); derivatives above the third are zero.
    ///
    /// With `non_zero_tangents`, a first derivative shorter than
    /// `1.1 * EFF_ZERO * (1 + max |coordinate of the position|)` is replaced by the
    /// second derivative scaled to that length (negated in the upper half of the
    /// domain), when the second derivative is longer than that.
    ///
    /// # Errors
    /// Returns invalid input when the derivative order exceeds the curve evaluation bound.
    pub fn evaluate(
        &self,
        param: f64,
        num_derivs: usize,
        non_zero_tangents: bool,
    ) -> Result<Vec<Vec3>> {
        crate::curve::check_eval_derivs(num_derivs, "curve::hermite_curve::evaluate")?;
        // Derivatives above the third stay zero.
        let mut out = vec![Vec3::ZERO; num_derivs.saturating_add(1)];

        // Compute a, b, c, d of power basis - note we speeded this
        // up by computing these and storing them
        let a = self.p1;
        let b = self.d1;
        let c = self.c;
        let d = self.d;

        let u = param;

        // Compute position
        if let Some(o) = out.get_mut(0) {
            *o = a + u * (b + u * (c + u * d));
        }
        if let Some(o) = out.get_mut(1) {
            *o = b + u * (2.0 * c + 3.0 * u * d);
        }
        if let Some(o) = out.get_mut(2) {
            *o = 2.0 * c + 6.0 * u * d;
        }
        if let Some(o) = out.get_mut(3) {
            *o = 6.0 * d;
        }

        // When asked, try to find a direction for zero-length first derivatives
        // based on the 2nd derivative value
        // (This is the same trick as is used for surface evaluations.)
        if non_zero_tangents {
            let pos = out.first().copied().unwrap_or_default();
            let scaled_zero = EFF_ZERO * (1.0 + pos.max_dimension());
            let new_len = 1.1 * scaled_zero;

            // see if the 1st order derivative is smaller than new_len (this gives a
            // continuous modified function)
            let tangent = out.get(1).copied();
            if let Some(tangent) = tangent {
                if tangent.length_squared() < new_len * new_len {
                    // make sure 2nd order derivatives are available
                    if num_derivs < 2 {
                        // recurse so the next section sets the 1st derivative
                        let vals = self.evaluate(param, 2, true)?;

                        // save the 1st derivative
                        if let (Some(o), Some(v)) = (out.get_mut(1), vals.get(1)) {
                            *o = *v;
                        }
                    } else {
                        // fix the zero 1st derivative function here
                        let second = out.get(2).copied().unwrap_or_default();
                        let len = second.length();
                        if len > new_len {
                            let mut fixed = (new_len / len) * second;

                            // If we're at the 'top' of the domain, i.e., the 'good'
                            // parameter is entering a singularity instead of leaving
                            // it, then the degenerate derivative is shrinking, so its
                            // change (the 2nd derivative) is in the opposite direction
                            // of the derivative.
                            if param > self.natural_interval().mid() {
                                fixed *= -1.0;
                            }
                            if let Some(o) = out.get_mut(1) {
                                *o = fixed;
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// The point at `param` (`EvaluatePoint`).
    #[must_use]
    pub fn evaluate_point(&self, param: f64) -> Point3 {
        let a = self.p1;
        let b = self.d1;
        let c = self.c;
        let d = self.d;
        let u = param;
        a + u * (b + u * (c + u * d))
    }

    /// Not upstream: the error bound of each coordinate of [`Self::evaluate_point`] at
    /// `param`. Each coordinate is a Horner evaluation of a cubic (six roundings), off by
    /// at most `γ_6 (|a| + |u| |b| + u^2 |c| + |u|^3 |d|)` (Higham, Horner's rule); with
    /// `|.|` the largest coordinate, widened to `γ_8` for the bound's own roundings.
    /// `None` for numbers not finite.
    #[must_use]
    pub(crate) fn point_error(&self, param: f64) -> Option<f64> {
        let size = |v: Vec3| v.x.abs().max(v.y.abs()).max(v.z.abs());
        let u = param.abs();
        let e = gamma(8)
            * (size(self.p1) + u * (size(self.d1) + u * (size(self.c) + u * size(self.d))));
        e.is_finite().then_some(e)
    }

    /// Not upstream: an upper bound on the speed `|H'(t)|` for `t` in `interval`, from the
    /// power basis (no sampling). `H' = q(t) = D1 + 2 C t + 3 D t^2` is a quadratic: on
    /// `[lo, hi]` its Bernstein coefficients are `q(lo)`, `q(lo) + (hi - lo) q'(lo) / 2`
    /// and `q(hi)` (`q' = 2 C + 6 D t`), and `q` lies in their convex hull, so the largest
    /// norm bounds `|H'|`. Rounding: each coefficient is a short sum of products (at most
    /// twelve roundings per coordinate), so it is within `γ_12` of the sum of its terms'
    /// magnitudes, `T = |D1| + 2 |C| M + 3 |D| M^2 + (hi - lo) (|C| + 3 |D| M)` with `M =
    /// max(|lo|, |hi|)`; a norm is within `√3 < 2` times a coordinate's error, so `2 γ_12
    /// T` is added. `None` for numbers not finite.
    #[must_use]
    pub(crate) fn speed_bound(&self, interval: &Extent1d) -> Option<f64> {
        let (lo, hi) = (interval.min(), interval.max());
        let q = |t: f64| self.d1 + 2.0 * t * self.c + 3.0 * t * t * self.d;
        let dq = |t: f64| 2.0 * self.c + 6.0 * t * self.d;
        let b0 = q(lo);
        let b1 = b0 + 0.5 * (hi - lo) * dq(lo);
        let b2 = q(hi);
        let m = lo.abs().max(hi.abs());
        let (c, d) = (self.c.length(), self.d.length());
        let terms =
            self.d1.length() + 2.0 * c * m + 3.0 * d * m * m + (hi - lo) * (c + 3.0 * d * m);
        let b = b0.length().max(b1.length()).max(b2.length()) + 2.0 * gamma(12) * terms;
        (b.is_finite() && lo <= hi).then_some(b * (1.0 + gamma(4)))
    }

    /// Not upstream: an upper bound on the acceleration `|H''(t)|` for `t` in `interval`,
    /// from the power basis (no sampling). `H'' = 2 C + 6 D t` is affine in `t`, so its
    /// norm is largest at an end of `interval` (a norm is convex). Rounding: each
    /// coordinate is a sum of two products (three roundings), within `γ_3 (2 |C| + 6 |D|
    /// M)` with `M = max(|lo|, |hi|)`; a norm is within `√3 < 2` times a coordinate's
    /// error, and the norm's own rounding is covered by widening by `1 + γ_4`. `None` for
    /// numbers not finite.
    #[must_use]
    pub(crate) fn accel_bound(&self, interval: &Extent1d) -> Option<f64> {
        let (lo, hi) = (interval.min(), interval.max());
        let a = |t: f64| 2.0 * self.c + 6.0 * t * self.d;
        let m = lo.abs().max(hi.abs());
        let slack = 2.0 * gamma(3) * (2.0 * self.c.length() + 6.0 * self.d.length() * m);
        let b = (a(lo).length().max(a(hi).length()) * (1.0 + gamma(4)) + slack) * (1.0 + gamma(4));
        (b.is_finite() && lo <= hi).then_some(b)
    }

    /// Largest distance from the chord to the inner Bezier control points, or the
    /// control polygon length for a closed curve (`ComputeChordHeight`).
    #[must_use]
    pub fn chord_height(&self) -> f64 {
        let pnt1 = self.p1 + self.d1 / 3.0;
        let pnt2 = self.p2 - self.d2 / 3.0;
        if self.p1.distance_squared(self.p2) < EFF_ZERO_SQ {
            self.p1.distance(pnt1) + pnt1.distance(pnt2) + pnt2.distance(self.p2)
        } else {
            cubic_chord_bound([self.p1, pnt1, pnt2, self.p2])
        }
    }

    /// The four Bezier control points of the curve (`GetBezierPoints`).
    #[must_use]
    pub fn bezier_points(&self) -> [Point3; 4] {
        [
            self.p1,
            self.p1 + self.d1 / 3.0,
            self.p2 - self.d2 / 3.0,
            self.p2,
        ]
    }

    /// `[0, 1]` (`GetNaturalInterval`).
    #[must_use]
    pub fn natural_interval(&self) -> Extent1d {
        Extent1d::from_min_max(0.0, 1.0)
    }

    /// The unique knots of the equivalent cubic B-spline and their multiplicities
    /// (`GetKnots`): `0` and `1`, each of multiplicity 3, keeping only those inside
    /// `interval` when one is given.
    #[must_use]
    pub fn knots(&self, interval: Option<&Extent1d>) -> (Vec<f64>, Vec<u64>) {
        let mut knots = Vec::new();
        let mut mults = Vec::new();
        let ivl = self.natural_interval();

        // interval start
        if interval.is_none_or(|i| i.contains_value(ivl.min(), 0.0)) {
            knots.push(ivl.min());
            mults.push(3);
        }

        // interval end
        if interval.is_none_or(|i| i.contains_value(ivl.max(), 0.0)) {
            knots.push(ivl.max());
            mults.push(3);
        }
        (knots, mults)
    }

    /// Reads a curve written by `WriteToDB` (`ReadFromDB`): points, derivatives and
    /// the power basis, three doubles each (one line each in ASCII files).
    ///
    /// # Errors
    ///
    /// A failed binary read.
    pub fn read_from_db(db: &mut DatabaseReader) -> Result<Self> {
        // init output object
        let mut h = Self::empty(3);
        if db.file_type() == FileType::Ascii {
            for v in [
                &mut h.p1, &mut h.d1, &mut h.p2, &mut h.d2, &mut h.c, &mut h.d,
            ] {
                if let Some(s) = db.in_stream_mut() {
                    for coord in [&mut v.x, &mut v.y, &mut v.z] {
                        if let Some(x) = s.extract_double() {
                            *coord = x;
                        }
                    }
                }
                db.go_to_next_line();
            }
        } else {
            for v in [
                &mut h.p1, &mut h.d1, &mut h.p2, &mut h.d2, &mut h.c, &mut h.d,
            ] {
                v.x = db.read_double()?;
                v.y = db.read_double()?;
                v.z = db.read_double()?;
            }
        }
        Ok(h)
    }

    /// Writes the curve (`WriteToDB`): points, derivatives and the power basis, three
    /// doubles each (one labelled line each in ASCII files). `version` is unused, as
    /// upstream.
    ///
    /// # Errors
    ///
    /// None (upstream's `WriteDouble` statuses cannot fail on the in-memory writer).
    pub fn write_to_db(&self, db: &mut DatabaseWriter, version: u64) -> Result<()> {
        let _ = version;
        let rows = [
            (self.p1, " SmHermiteCurve Initial point        \n"),
            (self.d1, " SmHermiteCurve Initial direction    \n"),
            (self.p2, " SmHermiteCurve Final point          \n"),
            (self.d2, " SmHermiteCurve Final direction      \n"),
            (self.c, " SmHermiteCurve C of power basis eqn \n"),
            (self.d, " SmHermiteCurve D of power basis eqn \n"),
        ];
        if db.file_type() == FileType::Ascii {
            for (v, label) in rows {
                db.out_reals(&[v.x, v.y, v.z]).out_str(label);
            }
        } else {
            for (v, _) in rows {
                db.write_doubles(&[v.x, v.y, v.z]);
            }
        }
        // all done
        Ok(())
    }

    /// `SmHermiteCurve_TYPE` (`GetType`).
    #[must_use]
    pub const fn type_code(&self) -> i64 {
        Self::TYPE
    }

    /// `"SmHermiteCurve_TYPE"` (`GetTypeString`).
    #[must_use]
    pub const fn type_string(&self) -> &'static str {
        "SmHermiteCurve_TYPE"
    }

    /// `"SmHermiteCurve"` (`GetClassString`).
    #[must_use]
    pub const fn class_string(&self) -> &'static str {
        "SmHermiteCurve"
    }

    /// True for `SmHermiteCurve_TYPE` and its base types (`IsKindOf`).
    ///
    /// # Errors
    ///
    /// None (kept fallible for callers written against the unported base).
    pub fn is_kind_of(&self, t: i64) -> Result<bool> {
        Ok(t == Self::TYPE || crate::curve::curve::p2::is_kind_of(t))
    }
}

#[cfg(test)]
#[path = "hermite_curve_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
