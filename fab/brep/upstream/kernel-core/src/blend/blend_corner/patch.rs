//! A corner patch's helpers: the foot of a point on a surface, a Bernstein product and a
//! rational span. The tight corner's spec builds its patch with them.

use crate::error::blend::BlendFailure;
use crate::error::{Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::{Point2, Point3, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::knots::Side;
use crate::surface::surface::Surface;

/// The operation an exact mitre curve's failures name.
pub const OP_EXACT: &str = "blend::blend_corner::exact_mitre_curve";

/// A defect of `op` where something the kernel built or just checked is missing (`why`),
/// with the `SM_ERR_NULL_POINTER` status of the `NER` it replaces.
#[track_caller]
pub fn missing_defect(op: &'static str, why: &'static str) -> SolidError {
    Failure::new(op, BlendFailure::Defect { why })
        .with_status(SM_ERR_NULL_POINTER)
        .into_error()
}

/// The foot's normal equations at `uv`: `S` and its first partials there, `r = point - S`,
/// `[a b; b c] = [Su·Su Su·Sv; Su·Sv Sv·Sv]` and `(ru, rv) = (Su·r, Sv·r)`.
struct FootEquations {
    a: f64,
    b: f64,
    c: f64,
    ru: f64,
    rv: f64,
    su: Vec3,
    sv: Vec3,
    residual_3d: f64,
    coord_scale: f64,
}

impl FootEquations {
    fn at(k: &Kernel, surface: &Surface, point: Point3, uv: Point2) -> Result<Self> {
        let flags = EvaluateFlags {
            u_side: Side::Left,
            v_side: Side::Left,
            only_upper_half: true,
            non_zero_tangents: false,
        };
        let d = surface.evaluate(k, uv, 1, 1, flags)?;
        let at = |i: usize, j: usize| {
            d.get(i).and_then(|row| row.get(j)).copied().ok_or_else(|| {
                missing_defect(
                    OP_EXACT,
                    "the surface's evaluation to first order returned fewer derivatives than asked",
                )
            })
        };
        let s_pt = at(0, 0)?;
        let r = point - s_pt;
        let su = at(1, 0)?;
        let sv = at(0, 1)?;
        Ok(Self {
            a: su.dot(su),
            b: su.dot(sv),
            c: sv.dot(sv),
            ru: su.dot(r),
            rv: sv.dot(r),
            su,
            sv,
            residual_3d: r.length(),
            coord_scale: point.max_dimension().max(s_pt.max_dimension()),
        })
    }

    /// The Newton step; `None` where the equations are singular. A determinant past
    /// `EFF_ZERO a c` makes `a c > b^2 >= 0`, so `a` and `c` are positive.
    fn step(&self) -> Option<(f64, f64)> {
        let Self {
            a, b, c, ru, rv, ..
        } = *self;
        let det = a * c - b * b;
        if det <= EFF_ZERO * a * c {
            return None;
        }
        Some(((c * ru - b * rv) / det, (a * rv - b * ru) / det))
    }

    /// The step from `uv`, a point of `domain`, towards the point of the surface over
    /// `domain` nearest `point`. A parameter at a side of `domain` where the distance falls
    /// outward (`ru > 0` at the upper side, `< 0` at the lower: `ru` is minus the
    /// distance's half-squared gradient) is held, and the other takes its own Newton step,
    /// `rv / c` or `ru / a`; both held is the corner, no step. `None` where the equations
    /// are singular.
    fn held_step(&self, uv: Point2, domain: &Extent2d) -> Option<(f64, f64)> {
        let full = self.step()?;
        let (lo, hi) = (domain.min(), domain.max());
        let out = |x: f64, g: f64, lo: f64, hi: f64| (x <= lo && g < 0.0) || (x >= hi && g > 0.0);
        Some(
            match (
                out(uv.x, self.ru, lo.x, hi.x),
                out(uv.y, self.rv, lo.y, hi.y),
            ) {
                (false, false) => full,
                (true, false) => (0.0, self.rv / self.c),
                (false, true) => (self.ru / self.a, 0.0),
                (true, true) => (0.0, 0.0),
            },
        )
    }
}

/// One Newton step of the foot's normal equations at `uv`: the change of `uv` towards the
/// point of `surface` nearest `point`. On a surface affine in its parameters (a plane's) the
/// step from any `uv` lands on the foot, also where the foot is past the surface's box.
/// `None` where the normal equations are singular.
pub fn foot_step(
    k: &Kernel,
    surface: &Surface,
    point: Point3,
    uv: Point2,
) -> Result<Option<(f64, f64)>> {
    Ok(FootEquations::at(k, surface, point, uv)?.step())
}

/// `sm_FootOnSurface`: the point of `surface` nearest `point` (on it), from the guess
/// `uv`: Newton on the foot's normal equations, to rounding. `None` where it does not
/// converge in 40 steps (or the normal equations are singular).
///
/// Deviation (#29960): where the surface's evaluation clamps its parameters into a
/// domain ([`Surface::evaluation_domain`]), the iterate is held in that domain, starting
/// with the guess, and the foot is the nearest point of the surface over it
/// ([`FootEquations::held_step`]). Past the domain the evaluation gives the point and
/// partials on its side, so upstream's step there stays the same from one iterate to the
/// next and never comes down to rounding: a point a rounding past a side or corner of the
/// domain, such as a section's end on a round, had no foot. A step the domain cuts short
/// never ends the search while it moves the iterate. Inside the domain the steps, and when
/// they stop, are upstream's.
///
/// An iterate that stays where it is ends the search (#30357, #27669): every later one is the same.
/// It is the foot. Only a side cuts such a step, say `v`'s, with `u`'s below its rounding. A
/// side whose distance falls outward is held and takes no step, so there the distance does
/// not fall outward while the step `dv` goes outward. From `b du + c dv = rv` with `rv` zero or
/// inward, `c |dv| <= |b du|`: the step is the other parameter's rounding. Both cannot be cut:
/// `du ru + dv rv` is the equations' positive form of the step, and neither term would be.
pub fn foot_on_surface(
    k: &Kernel,
    surface: &Surface,
    point: Point3,
    mut uv: Point2,
) -> Result<Option<Point2>> {
    let domain = surface.evaluation_domain(k)?;
    if let Some(d) = &domain {
        uv = d.clamp_point(uv);
    }
    let mut prev_step_3d: Option<f64> = None;
    for _ in 0..40 {
        let equations = FootEquations::at(k, surface, point, uv)?;
        let step = match &domain {
            Some(d) => equations.held_step(uv, d),
            None => equations.step(),
        };
        let Some((du, dv)) = step else {
            return Ok(None);
        };
        let free = Point2::new(uv.x + du, uv.y + dv);
        let next = domain.as_ref().map_or(free, |d| d.clamp_point(free));
        if next == uv {
            return Ok(Some(uv));
        }
        // On a small surface far from the origin, 3D evaluation rounding (~eps * coord_scale)
        // maps to a parameter step (~eps * coord_scale / min(|Su|, |Sv|)) larger than 4 * EFF_ZERO.
        // Require the 3D residual itself (`|point - S(uv)|`) to lie within that rounding floor:
        // by the triangle inequality, any true nearest point `p*` satisfies
        // `|S(uv) - p*| <= |S(uv) - point| + |point - p*| <= 2 * residual_3d <= 2 * floor_3d`,
        // bounding the distance to the foot directly and preventing early exit on off-surface
        // queries (such as near a cylinder's axis) where Gauss-Newton steps are small far from
        // the foot.
        let step_3d = (equations.su * du + equations.sv * dv).length();
        let floor_3d = 64.0 * f64::EPSILON * equations.coord_scale;
        if next == free
            && equations.residual_3d <= floor_3d
            && step_3d <= floor_3d
            && prev_step_3d.is_some_and(|prev| step_3d >= 0.5 * prev)
        {
            return Ok(Some(uv));
        }
        uv = next;
        // a step the domain cut short ends on a side the held step has not been taken from:
        // the next iterate takes it (the cut is no measure of how near the foot is)
        if next == free && du.abs() + dv.abs() <= 4.0 * EFF_ZERO * (1.0 + uv.x.abs() + uv.y.abs()) {
            return Ok(Some(uv));
        }
        prev_step_3d = if next == free { Some(step_3d) } else { None };
    }
    Ok(None)
}

/// `sm_BernsteinProduct21`: the product of two polynomials in Bernstein form on [0, 1], of
/// degrees 2 (`q`) and 1 (`l`): the cubic's Bernstein coefficients.
pub fn bernstein_product_21(q: [f64; 3], l: [f64; 2]) -> [f64; 4] {
    [
        q[0] * l[0],
        (q[0] * l[1] + 2.0 * q[1] * l[0]) / 3.0,
        (2.0 * q[1] * l[1] + q[2] * l[0]) / 3.0,
        q[2] * l[1],
    ]
}

/// A rational B-spline of one span (`SmBSplineCurve::CreateCanonical`, end
/// multiplicities `degree + 1` on `knots`).
pub fn rational_span(
    dim: u64,
    degree: usize,
    points: &[Point3],
    weights: &[f64],
    form: BSplineCurveForm,
    knots: [f64; 2],
) -> Result<BSplineCurve> {
    BSplineCurve::create_canonical(&CanonicalData {
        dim,
        degree,
        control_points: points,
        form,
        knot_multiplicities: &[degree + 1, degree + 1],
        knots: &knots,
        knot_type: KnotType::Unspecified,
        weights: Some(weights),
        trim: None,
    })
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
