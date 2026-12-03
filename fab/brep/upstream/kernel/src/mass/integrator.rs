//! Adaptive Cash–Karp integration for curve lengths and geometric properties.
//!
//! Upstream: `source/SMLib/inc/SmIntegrator.h`, `source/SMLib/src/SmIntegrator.cpp`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`integrate`], [`integrate_with_kernel`] | `SmIntegrator::IntegrateIt`, `SmODEEval` |
//! | [`OdeIntegrator`] | `SmODEIntegrator` |
//! | [`OdeIntegrator::integrate`] | `RungeKuttaODEIntegrate` |
//! | [`OdeIntegrator::step`] | `RungeKutta5thOrderStep`, `RungeKuttaCashKarpAdvance` |
//!
//! Deviations: closures replace evaluator subclasses; component arrays are zero-based;
//! out-parameters become return values. Like upstream, integration starts at zero
//! regardless of the initial values (except its early return). Scalar integration
//! propagates failures from [`OdeIntegrator::integrate`] (WR-94), where upstream returns
//! zero with success; intervals shorter than `EFF_ZERO` still return zero without
//! evaluating. Algorithm
//! selection is ignored upstream. Disabled Romberg/Simpson and Bulirsch–Stoer paths
//! are not exposed. No recursion; dimensions are bounded at 4096, steps at 1,000,000,
//! and rejected step retries at 1024 to bound malformed caller input. Infinite error
//! scales/accuracy and unused initial values retain their upstream behavior. The step
//! arrays (`ytemp`, `ak2`..`ak6`, `yerr`) are kept across the steps of one integration
//! instead of allocated per step; they are zeroed or overwritten as the fresh ones
//! were, so the values are the same. Not upstream: [`OdeOptions::rate`] holds each step to its
//! share of the whole range, not to the integral so far, so the steps' errors together stay
//! within the accuracy (the curve length; `plan/findings/curve.curve_p5--curve-length-global-error-moves-cases-2026-11-08.md`).

use crate::error::mass::MassFailure;
use crate::geom::tol::are_same;
use crate::math::det;
use crate::math::{EFF_ZERO, EFF_ZERO_SQ};
use crate::{Kernel, Result, SolidError};

const OP: &str = "mass::integrator";
/// The operation an ODE integration's `SM_ERR` names when its step control fails: the
/// step underflows, or the steps or retries run out (not upstream: upstream's status is
/// `SM_ERR` for every failure; the code is the same, the name says which).
pub(crate) const OP_STEP_CONTROL: &str = "mass::integrator::step_control";
/// The operation an ODE integration's `SM_ERR` names when the integrand is not finite.
pub(crate) const OP_INTEGRAND: &str = "mass::integrator::integrand";

/// The integration's step control failing ([`MassFailure::StepControl`], `SM_ERR`).
fn step_control_failed() -> SolidError {
    SolidError::mass(OP_STEP_CONTROL, MassFailure::StepControl)
}

/// The integrand not being finite ([`MassFailure::Integrand`], `SM_ERR`).
fn integrand_failed() -> SolidError {
    SolidError::mass(OP_INTEGRAND, MassFailure::Integrand)
}
/// A step's refusal of an accuracy below its error's rounding: its step control cannot
/// meet it.
const UNACHIEVABLE: &str = "unachievable accuracy";
const MAX_COMPONENTS: usize = 4096;
const MAX_STEPS: u32 = 1_000_000;
const MAX_RETRIES: u32 = 1024;

/// Controls of `SmODEIntegrator::RungeKuttaODEIntegrate`.
#[derive(Debug, Clone, Copy)]
pub struct OdeOptions<'a> {
    /// Relative error tolerance (`eps`).
    pub accuracy: f64,
    /// Magnitude of the first step; its sign follows the interval.
    pub initial_step: f64,
    /// Smallest accepted next step (`hmin`, upstream compares against its sign).
    pub minimum_step: f64,
    /// Optional lower bounds for each component's error scale.
    pub scale: Option<&'a [f64]>,
    /// The derivative reads only `x`, never `y`: the integration is a quadrature. Each
    /// step's error is then also estimated from the fifth divided difference of its six
    /// samples ([`quadrature_estimate`]), not only from the embedded fourth-order solution;
    /// the step is accepted on the larger.
    pub quadrature: bool,
    /// Optional bounds, one per component, on the absolute rounding error of each
    /// derivative sample (the evaluator's, from its data). With them a step whose
    /// estimate is above the accuracy but within its own rounding is accepted, its error
    /// owed to a final check against the integral: within the accuracy, or the
    /// integration is refused as unachievable ([`estimate_rounding`]). `None` (the
    /// rounding is not known): upstream's step control.
    pub rounding: Option<&'a [f64]>,
    /// The integral's size per unit of `x` over the whole range it is part of, when
    /// known (`r >= 0`). Each step of `h` is then held to the accuracy relative to its
    /// share of the range, `|h| r`, plus its own increment `|y_(k+1) - y_k|` (error per
    /// unit step), instead of upstream's scale `|y| + |h y'|`, the integral so far, and
    /// the owed errors to the accuracy relative to `r |x2 - x1| + |y|`. Against the
    /// integral so far, each of `N` steps may err by the accuracy relative to nearly all
    /// of it, and together by up to `N` times the accuracy; against their shares, the
    /// steps' errors add up to at most the accuracy times `r |x2 - x1| + ∫ |y'|`, over
    /// the whole range `r` was measured on at most twice the integral when `r` is a lower
    /// bound on its mean and the integrand is non-negative, as a curve's speed is
    /// ([`integrate_rounded_with_kernel`]). A lower bound in `scale` still floors each
    /// step's scale.
    pub rate: Option<f64>,
}

/// Accepted full-size and reduced steps (`nok`, `nbad`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepCounts {
    /// Accepted without shrinking the requested step.
    pub good: u32,
    /// Accepted after shrinking it.
    pub reduced: u32,
}

/// One accepted adaptive step.
#[derive(Debug, Clone, PartialEq)]
pub struct OdeStep {
    /// New component values.
    pub values: Vec<f64>,
    /// New independent variable.
    pub x: f64,
    /// Step actually taken.
    pub taken: f64,
    /// Proposed next step.
    pub next: f64,
}

/// Local integrator configuration; it contains no shared or global state.
#[derive(Debug, Clone, Copy)]
pub struct OdeIntegrator {
    max_steps: u32,
    tiny: f64,
}

impl Default for OdeIntegrator {
    fn default() -> Self {
        Self {
            max_steps: 10_000,
            tiny: EFF_ZERO_SQ,
        }
    }
}

impl OdeIntegrator {
    /// Constructor parameters of `SmODEIntegrator` (default: 10000, `EFF_ZERO_SQ`).
    pub fn new(max_steps: u32, tiny: f64) -> Result<Self> {
        if max_steps > MAX_STEPS || !tiny.is_finite() {
            return Err(SolidError::invalid_input(
                OP,
                "invalid step budget or tiny value",
            ));
        }
        Ok(Self { max_steps, tiny })
    }

    /// Integrates into `initial`. The evaluator reads/writes zero-based components.
    /// Initial values are preserved on failure and on the upstream early return;
    /// a nontrivial successful integration replaces them with the integral from zero.
    pub fn integrate<F>(
        &self,
        initial: &mut [f64],
        x1: f64,
        x2: f64,
        options: OdeOptions<'_>,
        mut evaluate: F,
    ) -> Result<StepCounts>
    where
        F: FnMut(f64, &[f64], &mut [f64]) -> Result<()>,
    {
        // Upstream never reads initial values unless it returns before integrating.
        if initial.len() > MAX_COMPONENTS {
            return Err(SolidError::invalid_input(OP, "too many components"));
        }
        if are_same(x1, x2) || are_same(options.initial_step, EFF_ZERO) {
            return Ok(StepCounts::default());
        }
        if ![x1, x2, options.initial_step, options.minimum_step]
            .iter()
            .all(|v| v.is_finite())
            || options.accuracy.is_nan()
            || options.rate.is_some_and(|r| !(r.is_finite() && r >= 0.0))
        {
            return Err(SolidError::invalid_input(
                OP,
                "non-finite integration control",
            ));
        }
        if let Some(scale) = options.scale {
            validate_scale(scale)?;
            if scale.len() != initial.len() {
                return Err(SolidError::invalid_input(OP, "scale dimension mismatch"));
            }
        }
        if let Some(rounding) = options.rounding {
            validate_rounding(rounding, initial.len())?;
        }
        let mut y = vec![0.0; initial.len()];
        let mut dydx = y.clone();
        let mut scale = y.clone();
        let mut x = x1;
        let mut h = if x2 - x1 >= 0.0 {
            options.initial_step.abs()
        } else {
            -options.initial_step.abs()
        };
        let mut counts = StepCounts::default();
        // the step arrays, kept across the steps (sized by the first step)
        let mut scratch = CashKarpScratch::default();
        // per component, the errors of the steps accepted through the rounding floor
        let mut debt = vec![0.0; initial.len()];
        for _ in 0..self.max_steps {
            evaluate(x, &y, &mut dydx)?;
            finite(&dydx)?;
            for (i, s) in scale.iter_mut().enumerate() {
                // (with `rate`, the step's share of the range and its own increment are
                // added to this floor in `step_in`, for the step it takes)
                *s = if options.rate.is_some() {
                    self.tiny
                } else {
                    at(&y, i)?.abs() + (at(&dydx, i)? * h).abs() + self.tiny
                };
                if let Some(lower) = options.scale {
                    *s = s.max(at(lower, i)?);
                }
            }
            // the step's end: `x2` itself for the final step, so the last node is the
            // interval's end exactly (`x + (x2 - x)` can round past it)
            let mut end = x + h;
            if (end - x2) * (end - x1) > 0.0 {
                h = x2 - x;
                end = x2;
            }
            let step = Self::step_in(
                &y,
                &dydx,
                x,
                h,
                end,
                options.accuracy,
                &mut scale,
                &mut evaluate,
                &mut scratch,
                StepControl {
                    quadrature: options.quadrature,
                    rounding: options.rounding,
                    rate: options.rate,
                },
            )
            .map_err(|e| match e {
                e if matches!(
                    e.mass_failure(),
                    Some(MassFailure::StepControl | MassFailure::Integrand)
                ) =>
                {
                    e
                }
                // the step control cannot meet the accuracy (upstream: SM_ERR, as below)
                SolidError::InvalidInput {
                    reason: UNACHIEVABLE,
                    ..
                } => step_control_failed(),
                e => SolidError::nurbs_routine(OP)(e),
            })?;
            if step.taken == h {
                counts.good += 1;
            } else {
                counts.reduced += 1;
            }
            x = step.x;
            for (total, owed) in debt.iter_mut().zip(&scratch.debt) {
                *total += owed;
            }
            // the step's values (`scratch.temp`, which the next step overwrites)
            core::mem::swap(&mut y, &mut scratch.temp);
            if (x - x2) * (x2 - x1) >= 0.0 {
                // The steps accepted through the rounding floor: their errors, together,
                // within the accuracy relative to the integral (with `rate`, plus the
                // range's share; or its scale's lower bound), or the accuracy is below what
                // the integrand resolves.
                for (i, owed) in debt.iter().enumerate() {
                    let mut size = at(&y, i)?.abs();
                    if let Some(rate) = options.rate {
                        size += rate * (x2 - x1).abs();
                    }
                    if let Some(lower) = options.scale {
                        size = size.max(at(lower, i)?);
                    }
                    if *owed > options.accuracy * size {
                        return Err(step_control_failed());
                    }
                }
                initial.copy_from_slice(&y);
                return Ok(counts);
            }
            if step.next.abs() <= options.minimum_step {
                return Err(step_control_failed());
            }
            h = step.next;
        }
        Err(step_control_failed())
    }

    /// `RungeKutta5thOrderStep`; also applies the upstream in-place scale floor.
    pub fn step<F>(
        &self,
        y: &[f64],
        dydx: &[f64],
        x: f64,
        htry: f64,
        accuracy: f64,
        scale: &mut [f64],
        mut evaluate: F,
    ) -> Result<OdeStep>
    where
        F: FnMut(f64, &[f64], &mut [f64]) -> Result<()>,
    {
        let mut scratch = CashKarpScratch::default();
        let step = Self::step_in(
            y,
            dydx,
            x,
            htry,
            x + htry,
            accuracy,
            scale,
            &mut evaluate,
            &mut scratch,
            StepControl {
                quadrature: false,
                rounding: None,
                rate: None,
            },
        )?;
        Ok(OdeStep {
            values: core::mem::take(&mut scratch.temp),
            x: step.x,
            taken: step.taken,
            next: step.next,
        })
    }

    /// [`OdeIntegrator::step`] into `scratch`: the new values are left in
    /// `scratch.temp`, so the steps of one integration allocate nothing. `end` is the
    /// end of a step of `htry` (the step's last node, exactly; a smaller retry ends at
    /// `x + h`). `control` as [`OdeOptions::quadrature`], [`OdeOptions::rounding`] and
    /// [`OdeOptions::rate`]: a step whose estimate is above the accuracy but within its
    /// own rounding is accepted, its error owed (`scratch.debt`, [`estimate_rounding`]).
    #[allow(clippy::too_many_arguments)] // `step`'s arguments plus the scratch arrays
    fn step_in<F>(
        y: &[f64],
        dydx: &[f64],
        x: f64,
        htry: f64,
        end: f64,
        accuracy: f64,
        scale: &mut [f64],
        evaluate: &mut F,
        scratch: &mut CashKarpScratch,
        control: StepControl<'_>,
    ) -> Result<StepEnd>
    where
        F: FnMut(f64, &[f64], &mut [f64]) -> Result<()>,
    {
        validate(y)?;
        validate(dydx)?;
        validate_scale(scale)?;
        if y.len() != dydx.len()
            || y.len() != scale.len()
            || ![x, htry, end].iter().all(|v| v.is_finite())
            || accuracy.is_nan()
        {
            return Err(SolidError::invalid_input(
                OP,
                "invalid step controls or dimensions",
            ));
        }
        let StepControl {
            quadrature,
            rounding,
            rate,
        } = control;
        // (`y.len()` is bounded by `validate` above)
        scratch.resize(y.len());
        let mut h = htry;
        for _ in 0..MAX_RETRIES {
            let step_end = if h == htry { end } else { x + h };
            cash_karp(y, dydx, x, h, step_end, evaluate, scratch)?;
            // Per component: the larger estimate relative to its error scale, and relative
            // to the scale floored at the estimate's rounding `E` (`estimate_rounding`);
            // the step is controlled on the floored ratio. A component accepted only
            // through the floor owes its step's error, at most `2 E` (the estimate is
            // within `E` of the exact samples' and at most `E` itself), to the
            // integration's final check ([`OdeIntegrator::integrate`]).
            let mut errmax: f64 = 0.0;
            let mut embedded_max: f64 = 0.0;
            for i in 0..y.len() {
                let s = scale
                    .get_mut(i)
                    .ok_or_else(|| SolidError::invalid_input(OP, "component missing"))?;
                if s.abs() < EFF_ZERO {
                    *s = EFF_ZERO;
                }
                // this try's share of the range and its own increment
                let s = if let Some(rate) = rate {
                    s.max(h.abs() * rate + (at(&scratch.temp, i)? - at(y, i)?).abs())
                } else {
                    *s
                };
                let embedded = at(&scratch.errors, i)?;
                let samples = step_samples(dydx, scratch, i)?;
                let delta = sample_rounding(accuracy, rounding, i)?;
                let rounding_of = |weights| {
                    delta.map_or(0.0, |delta| estimate_rounding(weights, h, delta, samples))
                };
                let embedded_rounding = rounding_of(EMBEDDED_ERROR_WEIGHTS);
                let mut raw = (embedded / s).abs();
                let mut ratio = (embedded / floored(s, embedded_rounding / accuracy)).abs();
                embedded_max = embedded_max.max(ratio);
                let mut bound = embedded_rounding;
                if quadrature {
                    let estimate = quadrature_estimate(h, samples)?;
                    let rounding = rounding_of(QUADRATURE_ERROR_WEIGHTS);
                    raw = raw.max((estimate / s).abs());
                    ratio = ratio.max((estimate / floored(s, rounding / accuracy)).abs());
                    bound = bound.max(rounding);
                }
                errmax = errmax.max(ratio);
                if let Some(debt) = scratch.debt.get_mut(i) {
                    *debt = if raw > accuracy { 2.0 * bound } else { 0.0 };
                }
            }
            if accuracy <= embedded_max * EFF_ZERO {
                return Err(SolidError::invalid_input(OP, UNACHIEVABLE));
            }
            // (the guard above reads the embedded estimate alone: a coarse step's larger
            // fifth-order estimate asks for a smaller step, not for a lower accuracy)
            errmax /= accuracy;
            if errmax <= 1.0 {
                let next = if errmax > 1.89e-4 {
                    0.9 * h * det::powf(errmax, -0.2)
                } else {
                    5.0 * h
                };
                return Ok(StepEnd {
                    x: step_end,
                    taken: h,
                    next,
                });
            }
            let htemp = 0.9 * h * det::powf(errmax, -0.25);
            h = if h >= 0.0 {
                htemp.max(0.1 * h)
            } else {
                htemp.min(0.1 * h)
            };
            if !h.is_finite() || are_same(x + h, x) {
                return Err(step_control_failed());
            }
        }
        Err(step_control_failed())
    }
}

/// How [`OdeIntegrator::step_in`] controls a step: [`OdeOptions::quadrature`],
/// [`OdeOptions::rounding`] and [`OdeOptions::rate`].
#[derive(Clone, Copy)]
struct StepControl<'a> {
    quadrature: bool,
    rounding: Option<&'a [f64]>,
    rate: Option<f64>,
}

fn at(values: &[f64], i: usize) -> Result<f64> {
    values
        .get(i)
        .copied()
        .ok_or_else(|| SolidError::invalid_input(OP, "component missing"))
}
fn finite(values: &[f64]) -> Result<()> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(integrand_failed())
    }
}
fn validate_scale(scale: &[f64]) -> Result<()> {
    if scale.len() > MAX_COMPONENTS || scale.iter().any(|v| v.is_nan()) {
        return Err(SolidError::invalid_input(OP, "invalid error scale"));
    }
    Ok(())
}

fn validate_rounding(rounding: &[f64], n: usize) -> Result<()> {
    if rounding.len() != n || rounding.iter().any(|v| !(v.is_finite() && *v >= 0.0)) {
        return Err(SolidError::invalid_input(OP, "invalid rounding bounds"));
    }
    Ok(())
}

fn validate(values: &[f64]) -> Result<()> {
    if values.len() > MAX_COMPONENTS {
        return Err(SolidError::invalid_input(OP, "too many components"));
    }
    finite(values)
}

/// The accepted step of [`OdeIntegrator::step_in`] (its values are in the scratch).
struct StepEnd {
    x: f64,
    taken: f64,
    next: f64,
}

/// The arrays of one Cash–Karp step (`RungeKuttaCashKarpAdvance`'s `ytemp`, `ak2` to
/// `ak6` and `yerr`), kept across the steps of one integration. Each step overwrites
/// `temp` and `errors` entirely and zeroes `ak2` to `ak6` before their evaluation, as
/// the fresh zeroed arrays it used to allocate per step.
#[derive(Default)]
struct CashKarpScratch {
    temp: Vec<f64>,
    ak2: Vec<f64>,
    ak3: Vec<f64>,
    ak4: Vec<f64>,
    ak5: Vec<f64>,
    ak6: Vec<f64>,
    errors: Vec<f64>,
    /// Per component, the error a step accepted through the rounding floor may carry
    /// beyond its scale (`2 E`, [`OdeIntegrator::step_in`]); zero otherwise.
    debt: Vec<f64>,
}

impl CashKarpScratch {
    /// Sizes every array to `n` components (the caller bounds `n`).
    fn resize(&mut self, n: usize) {
        for v in [
            &mut self.temp,
            &mut self.ak2,
            &mut self.ak3,
            &mut self.ak4,
            &mut self.ak5,
            &mut self.ak6,
            &mut self.errors,
            &mut self.debt,
        ] {
            v.resize(n, 0.0);
        }
    }
}

/// One Cash–Karp step into `s`: the fifth-order values in `s.temp`, the error
/// estimates in `s.errors`. `s` is sized to `y.len()`. The step's last node (`c = 1`)
/// is `end`, exactly, and every node lies between `x` and `end`: `x + c h` rounded can
/// land an ulp past the end (`-0.1 + 0.4` is `0.30000000000000004`), where an integrand
/// whose end is a knot would read the span beyond it.
fn cash_karp<F>(
    y: &[f64],
    dydx: &[f64],
    x: f64,
    h: f64,
    end: f64,
    evaluate: &mut F,
    s: &mut CashKarpScratch,
) -> Result<()>
where
    F: FnMut(f64, &[f64], &mut [f64]) -> Result<()>,
{
    let CashKarpScratch {
        temp,
        ak2,
        ak3,
        ak4,
        ak5,
        ak6,
        errors: _,
        debt: _,
    } = s;
    // (`max` then `min`: no panic; `x` and `end` are ordered as the step's direction)
    let node = |c: f64| {
        let t = x + c * h;
        if h >= 0.0 {
            t.max(x).min(end)
        } else {
            t.min(x).max(end)
        }
    };
    // (zeroed for each evaluation, as the fresh arrays upstream's step allocates; an
    // evaluator may leave components unwritten)
    for ak in [&mut *ak2, &mut *ak3, &mut *ak4, &mut *ak5, &mut *ak6] {
        ak.fill(0.0);
    }
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)? + 0.2 * h * at(dydx, i)?;
    }
    evaluate(node(0.2), temp, ak2)?;
    finite(ak2)?;
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)? + h * ((3.0 / 40.0) * at(dydx, i)? + (9.0 / 40.0) * at(ak2, i)?);
    }
    evaluate(node(0.3), temp, ak3)?;
    finite(ak3)?;
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)? + h * (0.3 * at(dydx, i)? - 0.9 * at(ak2, i)? + 1.2 * at(ak3, i)?);
    }
    evaluate(node(0.6), temp, ak4)?;
    finite(ak4)?;
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)?
            + h * ((-11.0 / 54.0) * at(dydx, i)?
                + 2.5 * at(ak2, i)?
                + (-70.0 / 27.0) * at(ak3, i)?
                + (35.0 / 27.0) * at(ak4, i)?);
    }
    evaluate(end, temp, ak5)?;
    finite(ak5)?;
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)?
            + h * ((1631.0 / 55296.0) * at(dydx, i)?
                + (175.0 / 512.0) * at(ak2, i)?
                + (575.0 / 13824.0) * at(ak3, i)?
                + (44275.0 / 110592.0) * at(ak4, i)?
                + (253.0 / 4096.0) * at(ak5, i)?);
    }
    evaluate(node(0.875), temp, ak6)?;
    finite(ak6)?;
    for (i, t) in temp.iter_mut().enumerate() {
        *t = at(y, i)?
            + h * ((37.0 / 378.0) * at(dydx, i)?
                + (250.0 / 621.0) * at(ak3, i)?
                + (125.0 / 594.0) * at(ak4, i)?
                + (512.0 / 1771.0) * at(ak6, i)?);
    }
    finite(temp)?;
    for i in 0..y.len() {
        let estimate = weighted(EMBEDDED_ERROR_WEIGHTS, h, step_samples(dydx, s, i)?);
        let e = s
            .errors
            .get_mut(i)
            .ok_or_else(|| SolidError::invalid_input(OP, "component missing"))?;
        *e = estimate;
    }
    finite(&s.errors)?;
    Ok(())
}

/// Component `i`'s six samples of the step in `s`, in node order: the derivative at the
/// step's start, then `ak2` to `ak6`.
fn step_samples(dydx: &[f64], s: &CashKarpScratch, i: usize) -> Result<[f64; 6]> {
    Ok([
        at(dydx, i)?,
        at(&s.ak2, i)?,
        at(&s.ak3, i)?,
        at(&s.ak4, i)?,
        at(&s.ak5, i)?,
        at(&s.ak6, i)?,
    ])
}

/// `h sum_j w_j g_j`: a step's estimate of weights `weights` on its samples `samples`
/// ([`step_samples`]), summed in node order. The embedded estimate, the quadrature
/// estimate and their rounding bound ([`estimate_rounding`]) are each one.
fn weighted(weights: [f64; 6], h: f64, samples: [f64; 6]) -> f64 {
    let sum: f64 = weights.iter().zip(samples).map(|(w, g)| w * g).sum();
    h * sum
}

/// The weights of the embedded error estimate (fifth- minus fourth-order Cash–Karp
/// weights) on the samples in order: the derivative at the step's start, then `ak2` to
/// `ak6`.
const EMBEDDED_ERROR_WEIGHTS: [f64; 6] = [
    (37.0 / 378.0) - (2825.0 / 27648.0),
    0.0,
    (250.0 / 621.0) - (18575.0 / 48384.0),
    (125.0 / 594.0) - (13525.0 / 55296.0),
    -277.0 / 14336.0,
    (512.0 / 1771.0) - 0.25,
];
/// The weights of the quadrature estimate on the same samples: `(-1/960)` times the
/// fifth divided difference ([`quadrature_estimate`]).
const QUADRATURE_ERROR_WEIGHTS: [f64; 6] = [
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[0],
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[1],
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[2],
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[3],
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[4],
    FIFTH_ORDER_ERROR_ON_S5 * DIVIDED_DIFFERENCE_5[5],
];

/// `gamma_n = n u / (1 - n u)`, `u = 2^-53` the unit roundoff: the bound on the relative
/// error of `n` successive roundings (Higham, "Accuracy and Stability of Numerical
/// Algorithms", 2nd ed., Lemma 3.1).
#[must_use]
pub fn gamma(n: u32) -> f64 {
    let nu = f64::from(n) * (f64::EPSILON / 2.0);
    nu / (1.0 - nu)
}

/// Not upstream: the bound on the rounding error of a step's error estimate
/// `h sum_j w_j g_j` (weights `weights`, [`EMBEDDED_ERROR_WEIGHTS`] or
/// [`QUADRATURE_ERROR_WEIGHTS`]) on the samples `samples` ([`step_samples`]), from the
/// bound `delta` on the absolute rounding error of each sample ([`OdeOptions::rounding`]):
///
/// `E = (1 + gamma_16) |h| sum_j |w_j| (delta + gamma_11 |g_j|)`, `g_j` the computed samples.
///
/// Each computed sample is `g_j` with `|g_j - g*_j| <= delta + gamma_3 |g*_j|` against
/// the exact `g*_j` (the caller's absolute part, plus up to three roundings relative to
/// the sample, as a Euclidean norm takes), so `gamma_3 |g*_j| <= gamma_4 (|g_j| + delta)`.
/// The estimate ([`weighted`]: six products, five additions and the product with `h`)
/// rounds by at most `gamma_7 |h| sum_j |w_j g_j|` (Higham, eq. 3.5), and
/// `gamma_4 + gamma_7 <= gamma_11`. That bound, `|h| sum_j |w_j| ((1 + gamma_4) delta +
/// gamma_11 |g_j|)`, is itself evaluated in at most ten roundings of non-negative terms:
/// the factor `1 + gamma_16` covers them and the `gamma_4` on `delta`.
/// The computed estimate is then within `E` of the estimate of the exact samples:
/// an estimate at or below `E` cannot be told from zero.
///
/// A step's error scale `s` is floored at `E / accuracy`: a step whose estimate is
/// above `accuracy * s` but within `E` cannot be told from one of zero estimate, and no
/// smaller step resolves it where `s` vanishes with the step (the integral's start at a
/// zero of the integrand: `s = |h g(x)|`). Such a step is accepted, and its error, at
/// most `2 E` (the exact samples' estimate is within `E` of the computed one, at most
/// `E`), is owed: the integration returns its value only when the owed errors of its
/// steps sum within `accuracy` relative to the integral, and is refused as unachievable
/// (`SM_ERR`, [`OP_STEP_CONTROL`]) otherwise. So the floor never loosens the accuracy
/// asked: where the integrand's rounding is below it, as for a speed evaluated in
/// difference form ([`crate::nurbs::b_spline_curve::speed::SpanSpeed`]), it only
/// accepts steps at a zero of the integrand; where its rounding is above it, the
/// integration is refused.
fn estimate_rounding(weights: [f64; 6], h: f64, delta: f64, samples: [f64; 6]) -> f64 {
    let relative = gamma(11);
    (1.0 + gamma(16))
        * weighted(
            weights.map(f64::abs),
            h.abs(),
            samples.map(|g| delta + relative * g.abs()),
        )
}

/// The error scale `s` floored at `floor` when there is one (a zero floor leaves `s`
/// as upstream's, also a negative one a caller's lower bound gave).
fn floored(s: f64, floor: f64) -> f64 {
    if floor > 0.0 {
        s.max(floor)
    } else {
        s
    }
}

/// The bound `delta` on the rounding of component `i`'s samples
/// ([`OdeOptions::rounding`]); `None` without sample rounding bounds (the integrand's
/// rounding is then not known, and the step control is upstream's: no floor) and at a
/// non-positive accuracy, which the step refuses as unachievable.
fn sample_rounding(accuracy: f64, rounding: Option<&[f64]>, i: usize) -> Result<Option<f64>> {
    match rounding {
        Some(rounding) if accuracy > 0.0 => at(rounding, i).map(Some),
        _ => Ok(None),
    }
}

/// The weights of the fifth divided difference on the Cash–Karp nodes `0, 1/5, 3/10, 3/5,
/// 1, 7/8` (in that order: the derivative at the step's start, then `ak2` to `ak6`):
/// `1 / prod_{j != i} (c_i - c_j)`.
const DIVIDED_DIFFERENCE_5: [f64; 6] = [
    -2000.0 / 63.0,
    6250.0 / 27.0,
    -400_000.0 / 1449.0,
    12500.0 / 99.0,
    250.0 / 7.0,
    -4_096_000.0 / 47817.0,
];
/// The error of the fifth-order Cash–Karp weights on `s^5` over `[0, 1]`:
/// `37/378 (3/10)^5 + 250/621 (3/5)^5 + 125/594 + 512/1771 (7/8)^5 - 1/6`.
const FIFTH_ORDER_ERROR_ON_S5: f64 = -1.0 / 960.0;

/// Not upstream: the error of a quadrature step's fifth-order value from its samples
/// `samples` ([`step_samples`]).
///
/// For a derivative of `x` alone, a Cash–Karp step is a quadrature rule on six samples
/// of `g(s) = f(x + s h)`: the fifth-order value integrates polynomials of degree 4
/// exactly, and its error is `h (-1/960) g^(5)(xi) / 120 = h (-1/960) g[c_0..c_5]` to
/// leading order, the fifth divided difference of the six samples. The embedded
/// estimate is the difference of the fourth- and fifth-order values, a rule that is
/// zero on cubics and so measures `g^(4)` only: where `g^(4)` changes sign within the
/// step it can vanish while the step's error does not. On a step of half a quarter
/// circle's trim it read 3.1e-5 where the step was off by 3.5e-3. The divided
/// difference measures `g^(5)`; the step is accepted on the larger of the two, which
/// misses only where both vanish together. (A pair of null rules of consecutive
/// degrees: Berntsen and Espelid, "Error estimation in automatic quadrature routines",
/// ACM TOMS 17 (1991).)
fn quadrature_estimate(h: f64, samples: [f64; 6]) -> Result<f64> {
    let error = weighted(QUADRATURE_ERROR_WEIGHTS, h, samples);
    if error.is_finite() {
        Ok(error)
    } else {
        Err(integrand_failed())
    }
}

/// `SmIntegrator::IntegrateIt`. Intervals shorter than `EFF_ZERO` return zero without
/// evaluating the function.
///
/// Any error of [`OdeIntegrator::integrate`] (an evaluator error, non-finite derivative
/// or control, unachievable accuracy, step underflow below `minimum_step`, or exceeding
/// `max_steps`) is returned (WR-94): upstream returns `0.0` with success instead.
///
/// Not upstream: each step is accepted on the larger of the embedded estimate and the
/// fifth divided difference of its samples ([`OdeOptions::quadrature`]); upstream reads
/// the embedded estimate alone, which vanishes where `g''''` changes sign.
pub fn integrate<F>(a: f64, b: f64, accuracy: f64, evaluate: F) -> Result<f64>
where
    F: FnMut(f64) -> Result<f64>,
{
    integrate_scalar(a, b, accuracy, None, None, evaluate)
}

/// [`integrate`] that checks `k`'s cancellation as it evaluates.
pub fn integrate_with_kernel<F>(
    k: &Kernel,
    a: f64,
    b: f64,
    accuracy: f64,
    evaluate: F,
) -> Result<f64>
where
    F: FnMut(f64) -> Result<f64>,
{
    integrate_rounded_with_kernel(k, a, b, accuracy, None, None, evaluate)
}

/// [`integrate_with_kernel`] for an integrand whose samples are each within `rounding`
/// of its exact value, when that is known ([`OdeOptions::rounding`]): its value is within
/// the accuracy by the step control's estimates, or, where the accuracy asks for less
/// than the integrand resolves, the integration is refused as unachievable (`SM_ERR`,
/// [`OP_STEP_CONTROL`]). With
/// `rate`, the integral's size per unit of `x` over the whole range `[a, b]` is part of
/// ([`OdeOptions::rate`]), each step is held to its share of that range plus its own
/// increment, so the steps of every piece of the range err together by at most the
/// accuracy times `rate` × the range plus the integral; `None`: upstream's error scale.
pub fn integrate_rounded_with_kernel<F>(
    k: &Kernel,
    a: f64,
    b: f64,
    accuracy: f64,
    rounding: Option<f64>,
    rate: Option<f64>,
    mut evaluate: F,
) -> Result<f64>
where
    F: FnMut(f64) -> Result<f64>,
{
    k.check_cancelled(OP)?;
    let mut eval_calls = 0u64;
    integrate_scalar(a, b, accuracy, rounding, rate, |t| {
        eval_calls += 1;
        if (eval_calls & 63) == 1 {
            k.check_cancelled(OP)?;
        }
        evaluate(t)
    })
}

/// [`integrate`] with the samples' rounding bound `rounding` and the integral's
/// size per unit of `x` `rate` ([`OdeOptions::rate`]), when known.
fn integrate_scalar<F>(
    a: f64,
    b: f64,
    accuracy: f64,
    rounding: Option<f64>,
    rate: Option<f64>,
    mut evaluate: F,
) -> Result<f64>
where
    F: FnMut(f64) -> Result<f64>,
{
    if (a - b).abs() < EFF_ZERO {
        return Ok(0.0);
    }
    let mut y = [0.0];
    let options = OdeOptions {
        accuracy,
        initial_step: (b - a) / 10.0,
        minimum_step: (b - a) / 100000000.0,
        scale: None,
        // `evaluate` reads `t` alone: the steps are accepted on the quadrature estimate
        quadrature: true,
        rounding: rounding.as_ref().map(core::slice::from_ref),
        rate,
    };
    OdeIntegrator::default().integrate(&mut y, a, b, options, |t, _, dy| {
        let value = evaluate(t)?;
        if let Some(d) = dy.first_mut() {
            *d = value;
        }
        Ok(())
    })?;
    Ok(y.into_iter().next().unwrap_or(0.0))
}

// Precise geometric and mass properties built on the integrator (documented by its
// inner docs, whose links resolve in the module itself).
pub mod properties;

#[cfg(test)]
#[path = "integrator_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
