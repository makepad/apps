//! A proved bound on how far a curve lies from a face's surface, over the whole curve (not
//! upstream, tangency-labs/solidcraft#16508): what a construction that fits a surface to its
//! input curves records as its edges' tolerance, so the B-rep states its real construction
//! error (a sampled distance is a lower estimate of the largest one,
//! `docs/validity-and-tolerances.md` section 8).
//!
//! The curve `C(t)` is a B-spline, the surface `S` a NURBS net, and `W(t)` a B-spline of
//! parameters `(u, v, 0)` on that net, a correspondence chosen only to be close to the nearest
//! point (it is built through the nearest points of the curve's own samples). Whatever `W` is,
//! `dist(C(t), S) <= |g(t)|` for `g = C - S(W)`, because `S(W(t))` is a point of `S`. On a
//! piece `[a, b]` of the curve, `g` is within `h^2 / 8 * sup |g''|` of the chord between its two
//! end values (`h = b - a`), so
//!
//! `max over [a, b] of dist(C, S) <= max(|g(a)|, |g(b)|) + h^2 / 8 * sup |g''|`.
//!
//! The end values and `sup |g''|` are enclosed in outward-rounded interval arithmetic: the
//! curve's and `W`'s derivatives over the piece ([`curve_derivs_over`]), the surface's partials
//! over the box `W` sweeps there (`NetSurface::partials`, which cuts the box at the knot lines
//! it crosses, each part on its own polynomial piece, and refuses one crossed where the surface
//! is not continuous enough for the order asked). Because
//! `C` and `S(W)` nearly coincide, `g''` is small and the second term shrinks with the fourth
//! power of the piece, so the pieces are bisected until it no longer matters. A piece whose box
//! crosses a knot line the surface is only C^0 across (a patch corner the curve ends on) has no
//! second derivative to bound; there `g` is Lipschitz, and the piece is bounded by its larger
//! end value plus `h * sup |g'|` over the one-sided partials, bisected the same way.
//!
//! A surface that is not a NURBS net (or an analytic surface's exact net), a net whose
//! parameters are not the surface's, a box past the net's end where the surface does not
//! continue, and a piece the bisection cannot close all give `None`: the gap is then not
//! enclosed.

use crate::math::det;
use cad_geom::interval::{next_down, next_up};
use core::cell::{Cell, RefCell};
use std::collections::{btree_map::Entry, BTreeMap, VecDeque};
use std::sync::Arc;

use crate::blend::fillet_section::certificate::{
    below_continuity, curve_derivs_over, curve_derivs_over_about, curve_derivs_over_centred,
    knot_cuts, partials_hull, past_one_low_line, EndContinuation, NurbsCurve,
};
use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::offset_box::{
    offset_and_base_partials_over_piece, offset_and_base_partials_over_piece_shifted,
    pw_is_far_from_origin,
};
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::{
    as_b_spline, knot, nurbs_partials, span, Nurbs, Partials,
};
use crate::curve::curve::Curve;
use crate::curve::line::Line;
use crate::geom::certificates::{lock as certificates, Certificate, Rigor};
use crate::geom::nurbs_enclosure::{
    nurbs_partials_over_piece, partials_over_piece_memo, MiddleMemo, Shift,
};
use crate::kernel::Kernel;
use crate::math::Point2;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::surface::surface::trim_row_gap::{
    bezier_chain, end_row, minus, norm_upper, point_of, psi_shift, row_lipschitz,
    row_piece_trim_gap_bound, swapped_uv,
};
use crate::surface::surface::Surface;
use crate::{Result, SolidError};

mod cone_residual;
pub(crate) mod polynomial_pieces;
mod screw_cylinder_section;

/// A direction's knot samples (parameter, spacing, span index) and its slack.
/// A direction's pieces of a box, its overshoot, and the part past a knot line taken as an
/// overshoot with the span the surface truly has there (`NetSurface::partials`).
type KnotSamples = (Vec<(f64, f64, usize)>, f64, Option<(f64, f64, usize)>);

const OP: &str = "query::curve_surface_gap";

/// The most pieces the bisection may make before the gap is called not enclosed.
pub(crate) const MAX_PIECES: usize = 1 << 15;
/// The deepest bisection of one piece.
const MAX_DEPTH: u32 = 30;

#[cfg(test)]
std::thread_local! {
    /// A test's lower depth limit for [`bisected_surface_gap_bound`] ([`with_depth_cap`]).
    static DEPTH_CAP: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The deepest bisection of one piece in [`bisected_surface_gap_bound`]: [`MAX_DEPTH`], or a
/// test's cap ([`with_depth_cap`]), which stops a bisection open as the budget would.
fn surface_bisection_depth() -> u32 {
    #[cfg(test)]
    if let Some(cap) = DEPTH_CAP.with(Cell::get) {
        return cap;
    }
    MAX_DEPTH
}

/// `f` run with [`bisected_surface_gap_bound`]'s pieces stopped at depth `cap` (a test forcing
/// the stop that [`MAX_DEPTH`] and [`MAX_PIECES`] make on real input).
#[cfg(test)]
pub(crate) fn with_depth_cap<T>(cap: u32, f: impl FnOnce() -> T) -> T {
    DEPTH_CAP.with(|c| c.set(Some(cap)));
    let out = f();
    DEPTH_CAP.with(|c| c.set(None));
    out
}
/// A piece is closed once its second-order term is at most this fraction of its end values.
pub(crate) const CLOSE_RELATIVE: f64 = 1.0e-3;
/// ... or at most this absolute amount, whatever the caller's floor: below any tolerance a
/// model carries.
const CLOSE_ABSOLUTE: f64 = 1.0e-13;
/// Points of the curve the correspondence `W` passes through (their nearest points on the
/// surface): only how close `W` stays to the nearest point, so how tight the bound is, depends
/// on it, never whether it holds.
const CORRESPONDENCE_POINTS: usize = 257;
/// Pieces the bisection starts from.
const FIRST_PIECES: usize = 32;
/// The most pieces the identity-correspondence fast path in [`bound_trim_pair`] may spend
/// before falling back to [`reparametrisation`]: two full halvings of [`FIRST_PIECES`]
/// (`32 + 64 + 128 = 224`) fit within `256`.
const IDENTITY_FAST_PIECES: usize = 256;
/// Outcome of a certified trim-image gap bound ([`MovedTrimPair::bound_before`],
/// [`MovedTrimPair::bound_after`]): distinguishes a budget-stopped bisection whose evaluated
/// endpoints stayed within `enough` from a gap proved past `over` or structurally unenclosed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TrimBoundOutcome {
    /// A proved finite upper bound at most `over`.
    Proved(f64),
    /// Proved to exceed `over`.
    ExceedsOver,
    /// Stopped by the caller's piece `budget` while every evaluated endpoint stayed within
    /// `enough`: the true gap may still lie within `over`.
    BudgetStopped,
    /// Not enclosed (not due to the piece `budget`).
    Unproved,
}

impl TrimBoundOutcome {
    /// The outcome as the kernel's certificates keep it ([`crate::geom::certificates`]): a proved
    /// bound as itself (never negative), the other outcomes as `-1`, `-2` and `-3`.
    fn to_certificate(self) -> f64 {
        match self {
            Self::Proved(bound) => bound,
            Self::ExceedsOver => -1.0,
            Self::BudgetStopped => -2.0,
            Self::Unproved => -3.0,
        }
    }

    /// The outcome [`Self::to_certificate`] kept as `value`.
    #[allow(clippy::float_cmp)] // the three codes are exact
    fn from_certificate(value: f64) -> Self {
        if value == -1.0 {
            Self::ExceedsOver
        } else if value == -2.0 {
            Self::BudgetStopped
        } else if value == -3.0 {
            Self::Unproved
        } else {
            Self::Proved(value)
        }
    }
}

/// Returns packed evaluation flags when `(surface, curve, uv)` all evaluate directly from the
/// exact NURBS data carried in [`TrimPair`], so [`bound_trim_pair`] depends on nothing outside
/// [`trim_bound_key`].
fn pure_nurbs_flags(surface: &Surface, curve: &Curve, uv: &Curve) -> Option<u64> {
    use crate::curve::curve::CurveKind;
    use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
    use crate::surface::surface::SurfaceKind;

    let s_base = match surface.kind() {
        SurfaceKind::BSpline(s) => s,
        SurfaceKind::BallPatch(s) => s.net(),
        SurfaceKind::Sphere(s) => s.base().base(),
        SurfaceKind::Torus(s) => s.base().base(),
        SurfaceKind::SurfOfRevolution(s) => s.base(),
        SurfaceKind::SurfOfExtrusion(s) => s.base(),
        _ => return None,
    };
    s_base.gw_nurb()?;
    let curve_oob = |c: &Curve| match c.kind() {
        CurveKind::BSpline(b) => Some(b.is_out_of_bounds_enabled()),
        CurveKind::Ellipse(e) => Some(e.base().is_out_of_bounds_enabled()),
        CurveKind::Hyperbola(h) => Some(h.base().is_out_of_bounds_enabled()),
        CurveKind::Parabola(p) => Some(p.base().is_out_of_bounds_enabled()),
        _ => None,
    };
    let c_oob = curve_oob(curve)?;
    let w_oob = curve_oob(uv)?;
    let s_poly = s_base.form() == BSplineSurfaceForm::Polynomial;
    Some(
        u64::from(s_base.is_out_of_bounds_enabled())
            | (u64::from(c_oob) << 1)
            | (u64::from(w_oob) << 2)
            | (u64::from(s_poly) << 3),
    )
}

/// The most trim bounds a [`CopyTrimMemo`] keeps; the oldest goes first.
const TRIM_MEMO_CAPACITY: usize = 4096;
/// The largest trim pair (stored `f64` values across curve, trim and net) kept in a
/// [`CopyTrimMemo`].
const TRIM_MEMO_MAX_FLOATS: usize = 8192;
/// The most retained key bytes a [`CopyTrimMemo`] holds across all entries (16 MiB);
/// the oldest entry is evicted first whenever an insert would pass this budget.
const TRIM_MEMO_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Pre-hash the exact face-copy inputs for a fast ordered lookup. The words break ties.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CopyTrimKey {
    hash: u64,
    bits: Vec<u64>,
}

impl CopyTrimKey {
    fn from_words(bits: Vec<u64>) -> Self {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for &word in &bits {
            hash ^= word;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self { hash, bits }
    }

    /// Approximate heap and inline bytes retained by this key.
    fn retained_bytes(&self) -> usize {
        size_of::<Self>().saturating_add(self.bits.capacity().saturating_mul(size_of::<u64>()))
    }
}

/// Exact face-copy bounds. Share each key between lookup and insertion order, and evict
/// the oldest to bound both key bytes and entry count.
#[derive(Debug, Default)]
pub(crate) struct CopyTrimMemo {
    bounds: BTreeMap<Arc<CopyTrimKey>, Option<f64>>,
    order: VecDeque<Arc<CopyTrimKey>>,
    retained_bytes: usize,
}

impl CopyTrimMemo {
    /// The exact outcome previously computed for `key`, if any.
    fn get(&self, key: &CopyTrimKey) -> Option<Option<f64>> {
        self.bounds.get(key).copied()
    }

    /// Number of cached trim outcomes (tests).
    #[cfg(test)]
    fn len(&self) -> usize {
        self.bounds.len()
    }

    /// Records `outcome` for `key`, storing the key once and evicting the oldest entries past
    /// [`TRIM_MEMO_CAPACITY`] or [`TRIM_MEMO_MAX_BYTES`].
    fn insert(&mut self, key: CopyTrimKey, outcome: Option<f64>) {
        if let Some(existing) = self.bounds.get_mut(&key) {
            *existing = outcome;
            return;
        }
        let entry_bytes = key.retained_bytes();
        if entry_bytes > TRIM_MEMO_MAX_BYTES {
            return;
        }
        while self.order.len() >= TRIM_MEMO_CAPACITY
            || self.retained_bytes.saturating_add(entry_bytes) > TRIM_MEMO_MAX_BYTES
        {
            match self.order.pop_front() {
                Some(old) => {
                    if self.bounds.remove(&old).is_some() {
                        self.retained_bytes =
                            self.retained_bytes.saturating_sub(old.retained_bytes());
                    }
                }
                None => break,
            }
        }
        let key = Arc::new(key);
        self.retained_bytes = self.retained_bytes.saturating_add(entry_bytes);
        self.order.push_back(Arc::clone(&key));
        self.bounds.insert(key, outcome);
    }
}

/// Not upstream: the entry state used by the face-copy trim evaluator. Only key surfaces
/// with a built net, so a hit never skips an observable lazy fill. Its point probes use
/// ordinary evaluation; the mass integrator's simple-first-derivative mode is not read.
fn copy_trim_flags<'a>(
    surface: &'a Surface,
    curve: &BSplineCurve,
    uv: &BSplineCurve,
) -> Option<(&'a crate::nurbs::b_spline_surface::BSplineSurface, u64)> {
    use crate::surface::surface::SurfaceKind;
    let base = match surface.kind() {
        SurfaceKind::BSpline(s) => s,
        SurfaceKind::BallPatch(s) => s.net(),
        SurfaceKind::Plane(s) => s.base(),
        SurfaceKind::Cone(s) => s.rev().base(),
        SurfaceKind::Sphere(s) => s.base().base(),
        SurfaceKind::Torus(s) => s.base().base(),
        SurfaceKind::SurfOfRevolution(s) => s.base(),
        SurfaceKind::SurfOfExtrusion(s) => s.base(),
        _ => return None,
    };
    let flags = u64::from(base.is_out_of_bounds_enabled())
        | (u64::from(curve.is_out_of_bounds_enabled()) << 1)
        | (u64::from(uv.is_out_of_bounds_enabled()) << 2)
        | (u64::from(surface.has_made_nurb()) << 3);
    Some((base, flags))
}

/// The complete words consumed by a face-copy bound. Analytic lines, planes and cones
/// also evaluate from their formulas. A cone's polar converter evaluates its own ellipse.
fn copy_trim_key(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    fit: f64,
    floor: f64,
    gates: [f64; 2],
    budget: Option<usize>,
) -> Option<CopyTrimKey> {
    use crate::curve::curve::CurveKind;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::nurbs::math::CPoint;
    use crate::surface::surface::SurfaceKind;

    fn points(bits: &mut Vec<u64>, pts: &[CPoint]) {
        for p in pts {
            bits.extend([p.x, p.y, p.z, p.w].map(f64::to_bits));
        }
    }
    fn reserve(bits: &mut Vec<u64>, words: usize) -> Option<()> {
        if bits.len().checked_add(words)? > TRIM_MEMO_MAX_FLOATS {
            return None;
        }
        bits.try_reserve(words).ok()
    }
    fn spline(bits: &mut Vec<u64>, b: &BSplineCurve) -> Option<()> {
        let c = b.gw_nurb()?;
        reserve(
            bits,
            c.cpts()
                .len()
                .checked_mul(4)?
                .checked_add(c.knots().len())?,
        )?;
        bits.extend([
            b.dim(),
            b.form() as u64,
            b.knot_type() as u64,
            c.degree() as u64,
            c.knots().len() as u64,
            c.cpts().len() as u64,
        ]);
        bits.extend(c.knots().iter().map(|v| v.to_bits()));
        points(bits, c.cpts());
        Some(())
    }
    fn frame(bits: &mut Vec<u64>, p: &Axis2Placement) {
        for v in [p.origin(), p.x_axis(), p.y_axis()] {
            bits.extend([v.x, v.y, v.z].map(f64::to_bits));
        }
    }
    fn domain(bits: &mut Vec<u64>, d: Extent2d) {
        bits.extend([d.min().x, d.min().y, d.max().x, d.max().y].map(f64::to_bits));
    }

    let c = curve.b_spline_base()?;
    let w = uv.b_spline_base()?;
    let (base, flags) = copy_trim_flags(surface, c, w)?;
    let net = base.gw_nurb()?;
    let mut bits = vec![
        surface.type_code() as u64,
        flags,
        u64::from(surface.net_is_fitted()),
        fit.to_bits(),
        floor.to_bits(),
        range[0].to_bits(),
        range[1].to_bits(),
        gates[0].to_bits(),
        gates[1].to_bits(),
        u64::from(budget.is_some()),
        budget.unwrap_or_default() as u64,
        k.tolerances.zone_tol_3d.to_bits(),
    ];
    for (curve, b) in [(curve, c), (uv, w)] {
        bits.push(curve.type_code() as u64);
        if let CurveKind::Line(l) = curve.kind() {
            for v in [l.line_point(), l.line_vector()] {
                bits.extend([v.x, v.y, v.z].map(f64::to_bits));
            }
            bits.extend(
                [
                    l.line_scale(),
                    l.step_interval().min(),
                    l.step_interval().max(),
                ]
                .map(f64::to_bits),
            );
            bits.push(u64::from(l.inside_out()));
            // A line can construct its degree-one net from these analytic data and its dimension.
            bits.extend([
                b.dim(),
                b.form() as u64,
                b.knot_type() as u64,
                u64::from(b.gw_nurb().is_some()),
            ]);
            if b.gw_nurb().is_none() {
                continue;
            }
        }
        spline(&mut bits, b)?;
    }
    let (p, q) = net.degrees();
    let (n, m, _, _) = net.array_sizes();
    let floats = (n + 1)
        .checked_mul(m + 1)?
        .checked_mul(4)?
        .checked_add(net.u_knots().len())?
        .checked_add(net.v_knots().len())?;
    reserve(&mut bits, floats)?;
    bits.extend([
        p as u64,
        q as u64,
        n as u64,
        m as u64,
        base.form() as u64,
        base.knot_type() as u64,
        net.u_knots().len() as u64,
        net.v_knots().len() as u64,
    ]);
    bits.extend(
        net.u_knots()
            .iter()
            .chain(net.v_knots())
            .map(|v| v.to_bits()),
    );
    for row in net.rows() {
        points(&mut bits, row);
    }
    match surface.kind() {
        SurfaceKind::Plane(s) => {
            frame(&mut bits, s.position());
            domain(&mut bits, s.step_uv_domain());
            bits.extend([s.uv_scale().x, s.uv_scale().y].map(f64::to_bits));
        }
        SurfaceKind::Cone(s) => {
            let r = s.rev();
            frame(&mut bits, &r.position);
            domain(&mut bits, r.anal_uv_domain);
            bits.extend([
                s.base_radius.to_bits(),
                s.semi_angle_deg.to_bits(),
                u64::from(s.inside_out),
                u64::from(r.swap_uv),
                u64::from(r.is_bounded().ok()?),
                u64::from(r.polar.has_curve),
            ]);
            let circle = r.polar_curve()?;
            frame(&mut bits, &circle.position);
            bits.extend(
                [
                    circle.anal_domain.min(),
                    circle.anal_domain.max(),
                    circle.radius_x,
                    circle.radius_y,
                ]
                .map(f64::to_bits),
            );
            bits.extend([
                u64::from(circle.inside_out),
                u64::from(circle.base.is_out_of_bounds_enabled()),
            ]);
            spline(&mut bits, &circle.base)?;
            for data in [&r.polar.natural_knots, &r.polar.angles] {
                reserve(&mut bits, data.len())?;
                bits.push(data.len() as u64);
                bits.extend(data.iter().map(|v| v.to_bits()));
            }
        }
        SurfaceKind::SurfOfExtrusion(s) => bits.push(u64::from(s.swap_uv())),
        _ => {}
    }
    Some(CopyTrimKey::from_words(bits))
}

/// What decides how a [`bound_trim_pair`] call evaluates its surface, curve and trim, besides
/// the [`TrimPair`] data its key holds bit for bit ([`trim_bound_key`]).
#[derive(Clone, Copy)]
enum PairEvaluation {
    /// All three evaluate from the pair's own NURBS data, with these flags
    /// ([`pure_nurbs_flags`], below `2^4`).
    Nurbs(u64),
    /// Not upstream (#22596): the content digests ([`crate::geom::content`]) of the surface,
    /// the curve and the trim, for a pair whose surface or curves evaluate from more than
    /// that data (a cone's or a cylinder's analytic definition): the bound evaluates them
    /// when it fits its reparametrisation ([`reparametrisation`]), and two pairs with equal
    /// data and equal digests evaluate alike bit for bit.
    Content([crate::geom::content::ContentId; 3]),
}

impl PairEvaluation {
    /// The pair's evaluation as [`trim_bound_key`] keys it: [`pure_nurbs_flags`] where they
    /// apply, otherwise the three content digests, `None` where one has none (the bound is
    /// then not kept).
    fn of(surface: &Surface, curve: &Curve, uv: &Curve) -> Option<Self> {
        if let Some(flags) = pure_nurbs_flags(surface, curve, uv) {
            return Some(Self::Nurbs(flags));
        }
        Some(Self::Content([
            surface.content_id()?,
            curve.content_id()?,
            uv.content_id()?,
        ]))
    }
}

/// The key a [`bound_trim_pair`] call over `range` with net-to-surface residual `residual` is
/// kept under in the kernel's certificates ([`crate::geom::certificates::Proof::TrimImageGap`]):
/// the digest of every bit the bound reads (the pair's data, the bound's parameters, how the
/// parameters correspond, and the evaluation's flags or digests; the net by its digest,
/// [`TrimPair::net_digest`]). `end_row` is whether the surface may take the end-row proof
/// ([`trim_on_exact_end_row`]): the net is the one [`Nurbs::of`] gives, with nearby knots
/// grouped, so two surfaces whose stored knots group alike share it, and only the one stored
/// with the net's own knots takes that proof. `None` for a net carrying a cone apex, a failed
/// fallible reservation, or a kernel that keeps no memo.
#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
fn trim_bound_key(
    k: &Kernel,
    correspondence: Correspondence,
    pair: &TrimPair,
    [r0, r1]: [f64; 2],
    residual: f64,
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
    collapse_unproved: bool,
    any_within_enough: bool,
    leap: bool,
    verdict: bool,
    end_row: bool,
    evaluation: PairEvaluation,
) -> Option<crate::geom::content::ContentId> {
    if pair.net.ends.apex.is_some() {
        return None;
    }
    let cn = &pair.cn;
    let wn = &pair.wn;
    let floats =
        cn.u.len()
            .checked_add(cn.pw.len())?
            .checked_add(wn.u.len())?
            .checked_add(wn.pw.len())?;
    // (the digests' words, and a flag bit above the NURBS flags' four that tells the two kinds
    // of key apart)
    let (eval_flags, digests) = match evaluation {
        PairEvaluation::Nurbs(flags) => (flags, None),
        PairEvaluation::Content(ids) => (1 << 4, Some(ids)),
    };
    let mut header = if pair.net.offset.is_some() { 21 } else { 19 };
    if digests.is_some() {
        header += 6;
    }
    let cap = floats.checked_add(header)?;
    let mut bits = Vec::new();
    bits.try_reserve_exact(cap).ok()?;
    let flags = u64::from(pair.net.ends.u)
        | (u64::from(pair.net.ends.v) << 1)
        | (u64::from(pair.net.offset.is_some()) << 2)
        | (u64::from(budget.is_some()) << 3)
        | (u64::from(collapse_unproved) << 4)
        | (u64::from(any_within_enough) << 5)
        | (u64::from(correspondence == Correspondence::SameParameter) << 6)
        | (eval_flags << 7)
        | (u64::from(leap) << 12)
        | (u64::from(verdict) << 13)
        | (u64::from(end_row) << 14);
    bits.extend([
        r0.to_bits(),
        r1.to_bits(),
        pair.c_slack.to_bits(),
        residual.to_bits(),
        floor.to_bits(),
        enough.to_bits(),
        over.to_bits(),
        u64::try_from(budget.unwrap_or(0)).ok()?,
        flags,
    ]);
    if let Some(off) = pair.net.offset {
        bits.extend([off.lo.to_bits(), off.hi.to_bits()]);
    }
    if let Some(ids) = digests {
        for id in ids {
            // (a `u128` as its low and high words: the casts keep each half's bits)
            bits.extend([id as u64, (id >> 64) as u64]);
        }
    }
    let push_curve = |bits: &mut Vec<u64>, c: &NurbsCurve| -> Option<()> {
        bits.extend([
            u64::try_from(c.p).ok()?,
            u64::try_from(c.n).ok()?,
            u64::try_from(c.u.len()).ok()?,
            u64::try_from(c.pw.len()).ok()?,
        ]);
        bits.extend(c.u.iter().copied().map(f64::to_bits));
        bits.extend(c.pw.iter().copied().map(f64::to_bits));
        Some(())
    };
    push_curve(&mut bits, cn)?;
    push_curve(&mut bits, wn)?;
    // (the net by its digest, every word of it, made once per surface: a helix trim's flank
    // net holds every turn, and each trim on it wrote all of them)
    let net_id = pair.net_digest?;
    bits.extend([net_id as u64, (net_id >> 64) as u64]);
    crate::geom::certificates::key(
        k,
        crate::geom::certificates::Proof::TrimImageGap,
        false,
        |d| {
            for &word in &bits {
                d.u64(word);
            }
            Some(())
        },
    )
}

/// The digest of every word of `net` (its degrees, counts, knots and homogeneous control
/// points, bit for bit) that [`trim_bound_key`] keys a bound by.
fn net_digest(net: &Nurbs) -> crate::geom::content::ContentId {
    let mut d = crate::geom::content::Digest::new();
    d.tag(0x7E7D);
    d.usize(net.p);
    d.usize(net.q);
    d.usize(net.nu);
    d.usize(net.nv);
    d.f64s(&net.u);
    d.f64s(&net.v);
    d.f64s(&net.pw);
    d.finish()
}

/// The identity reparametrisation `ψ(s) = s` over `[r0, r1]` (degree 1, two control points,
/// no interior knots).
fn identity_psi([r0, r1]: [f64; 2]) -> NurbsCurve {
    NurbsCurve {
        p: 1,
        n: 2,
        u: vec![r0, r0, r1, r1],
        pw: vec![r0, 0.0, 0.0, 1.0, r1, 0.0, 0.0, 1.0],
    }
}

/// Whether `psi` is the identity over its domain `[lo, hi]`: of degree 1 with two control
/// points of weight 1 whose values are `lo` and `hi` ([`identity_psi`]). Then
/// `ψ(s) = ((hi - s) lo + (s - lo) hi) / (hi - lo) = s` exactly, whatever built it.
fn is_identity(psi: &NurbsCurve) -> bool {
    let (&[lo, lo_again, hi_again, hi], &[first, _, _, w0, last, _, _, w1]) =
        (psi.u.as_slice(), psi.pw.as_slice())
    else {
        return false;
    };
    psi.p == 1
        && psi.n == 2
        && lo == lo_again
        && hi_again == hi
        && lo < hi
        && first == lo
        && last == hi
        && w0 == 1.0
        && w1 == 1.0
}

fn is_far_from_origin(net: &Nurbs) -> bool {
    pw_is_far_from_origin(&net.pw)
}

fn curve_is_far_from_origin(cn: &NurbsCurve) -> bool {
    pw_is_far_from_origin(&cn.pw)
}

fn curve_derivs_for_gap(cn: &NurbsCurve, s: Ivl, ld: usize) -> Result<Vec<V3<Ivl>>> {
    if curve_is_far_from_origin(cn) {
        curve_derivs_over_centred(cn, s, ld, None)
    } else {
        curve_derivs_over(cn, s, ld, None)
    }
}

/// A surface prepared for enclosure: its net and the directions it continues past the net.
///
/// With `offset` the surface is the offset `Q = S + d (S_u x S_v) / |S_u x S_v|` of the net
/// `S` by `d` ([`NetSurface::of_exact`]): its partials are enclosed from the net's one order
/// higher ([`offset_and_base_partials_over_piece`]).
///
/// `memo` keeps the net's point derivatives at the middles of the boxes enclosed
/// ([`MiddleMemo`]): the seam bound encloses many boxes about one middle (a piece's gap, its
/// foot bound, its cones and its children's ends), and an enclosure through the memo is the
/// one computed afresh, bit for bit.
///
/// With `def` (#20432, [`NetSurface::of_definition_offset`]) the surface is the offset of a
/// blend that evaluates by its definition: the base's partials come from the definition
/// ([`DefinitionBase`]), and `net` is the blend's net, which only names the pieces and seeds
/// the definition's stations.
pub(crate) struct NetSurface<'d> {
    net: Nurbs,
    ends: EndContinuation,
    offset: Option<Ivl>,
    far_from_origin: bool,
    memo: Box<MiddleMemo>,
    def: Option<Box<DefinitionBase<'d>>>,
}

/// Not upstream (#20432): a blend's definition as the base of an offset [`NetSurface`]: the
/// kernel its stations are solved on and the face it is enclosed through
/// ([`crate::blend::fillet_section::definition_box::GnDefFace`], which keeps the stations it
/// solves).
pub(crate) struct DefinitionBase<'d> {
    k: &'d Kernel,
    face: RefCell<crate::blend::fillet_section::definition_box::GnDefFace<'d>>,
}

/// Not upstream: a [`NetSurface`]'s data for [`Ahead`]'s workers, without its memo (which
/// is the caller's thread's alone). Taken on the caller's thread before the workers start
/// ([`NetCopies::prime`]); each worker builds its own net from it once, its memo empty: an
/// enclosure through a memo is the one worked out afresh, bit for bit ([`NetSurface`]).
struct NetCopies {
    seed: std::sync::OnceLock<NetSeed>,
}

/// [`NetCopies`]'s data, with a number no other seed has (a worker's net is kept by it).
struct NetSeed {
    id: u64,
    net: Nurbs,
    ends: EndContinuation,
    offset: Option<Ivl>,
    far_from_origin: bool,
}

#[cfg(not(target_arch = "wasm32"))]
std::thread_local! {
    /// The net a worker built last ([`NetCopies::with`]), by its seed's number.
    static WORKER_NET: Cell<Option<(u64, NetSurface<'static>)>> =
        const { Cell::new(None) };
}

impl NetCopies {
    fn new() -> Self {
        Self {
            seed: std::sync::OnceLock::new(),
        }
    }

    /// Takes `net`'s data for the workers; none for a surface enclosed from a blend's definition
    /// (its stations are solved on the caller's kernel), whose pieces stay on the caller's thread.
    fn prime(&self, net: &NetSurface<'_>) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if net.def.is_some() {
            return;
        }
        let _ = self.seed.get_or_init(|| NetSeed {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            net: net.net.clone(),
            ends: net.ends,
            offset: net.offset,
            far_from_origin: net.far_from_origin,
        });
    }

    /// `f` on this worker's net; `None` before [`NetCopies::prime`] (and in the browser
    /// build, which has no workers).
    fn with<T>(&self, f: impl FnOnce(&NetSurface<'_>) -> T) -> Option<T> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = f;
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let seed = self.seed.get()?;
            let net = match WORKER_NET.with(Cell::take) {
                Some((id, net)) if id == seed.id => net,
                _ => NetSurface {
                    net: seed.net.clone(),
                    ends: seed.ends,
                    offset: seed.offset,
                    far_from_origin: seed.far_from_origin,
                    memo: Box::default(),
                    def: None,
                },
            };
            let answer = f(&net);
            WORKER_NET.with(|w| w.set(Some((seed.id, net))));
            Some(answer)
        }
    }
}

impl<'d> NetSurface<'d> {
    /// The net of `surface`, or `None` when it has none (an offset, a step surface, a surface
    /// in a volume, a curve-bounded one) or its net's parameters are not the surface's: the
    /// net and the surface must give one point at the parameters `probe`.
    ///
    /// The bounds built on it take the net as the surface. That holds by construction for
    /// the kinds [`as_b_spline`] returns whose evaluation is their own net (a B-spline
    /// surface, and the analytic kinds through their exact base B-spline); the probe checks
    /// the agreement only at `probe` (to `1e-9` relative), so it catches a parameterisation
    /// mismatch but is no proof of agreement between the probes. A procedural blend's net
    /// only approximates its definition, by which it evaluates: not exact by construction
    /// (`query::seam_bound` refuses it). A cone (or cylinder) evaluates by its formula, not
    /// its net: the plane, structured-trim and bisection bounds count the distance between
    /// the two over the net's box ([`net_to_surface_bound`]), so its net is not continued past
    /// its ends, and so do [`curve_face_gap_bound`], the kept-trim cover's
    /// `trim_distance_bound`, [`curve_uv_gap_bound`], [`curve_uv_gap_lower_bound`] and
    /// [`curve_piece_gap_bound`] ([`cone_net_offset`]).
    pub(crate) fn of(k: &Kernel, surface: &Surface, probe: &[Point2]) -> Result<Option<Self>> {
        let Some(bs) = as_b_spline(k, surface)? else {
            return Ok(None);
        };
        let Ok(net) = Nurbs::of(&bs) else {
            return Ok(None);
        };
        // A cone's (or cylinder's) net is bounded against the cone only over its own box
        // (`cone_residual`): a box run past its end is refused, not continued.
        let ends = EndContinuation::of(surface);
        let cone = matches!(
            surface.kind(),
            crate::surface::surface::SurfaceKind::Cone(_)
        );
        let ends = if cone || ends.apex.is_some() {
            EndContinuation::default()
        } else {
            ends
        };
        let far_from_origin = is_far_from_origin(&net);
        Self {
            net,
            ends,
            offset: None,
            far_from_origin,
            memo: Box::default(),
            def: None,
        }
        .probed(k, surface, probe)
    }

    /// Not upstream (#18219): [`Self::of`] for a surface with an exact net
    /// ([`exact_nurbs_surface`]), and for an offset surface of such a surface by a distance
    /// `d`: the net of its base with the offset `Q = S + d (S_u x S_v) / |S_u x S_v|`, as the
    /// offset surface evaluates (`EvaluatePlainOrSimple`), its partials enclosed from the
    /// base's ([`offset_and_base_partials_over_piece`]). `None` for any other surface, and for
    /// an offset that may evaluate otherwise than by that formula: one whose base is an offset
    /// itself or a surface without an exact net, one that extends its base past the base's
    /// domain or holds an extension of it (there the surface is the extension's offset, not
    /// the net's continued), or one whose net and evaluation disagree at `probe`. Where the
    /// base's first partials are too small for the evaluation to take them as they are (a
    /// pole it steps off), [`Self::partials`] refuses the box.
    ///
    /// The offset continues past its net's ends in no direction: a box past them is bounded
    /// with the slack of the offset's first partials ([`Self::partials`]).
    pub(crate) fn of_exact(
        k: &Kernel,
        surface: &Surface,
        probe: &[Point2],
    ) -> Result<Option<Self>> {
        use crate::surface::surface::exact_pieces::exact_nurbs_surface;
        use crate::surface::surface::SurfaceKind;

        let SurfaceKind::OffsetSurface(off) = surface.kind() else {
            if exact_nurbs_surface(k, surface)?.is_none() {
                return Ok(None);
            }
            return Self::of(k, surface, probe);
        };
        let base = off.base_surface();
        if matches!(base.kind(), SurfaceKind::OffsetSurface(_))
            || off.allow_extension()
            || off.with_extended_base_surface(|e| e.is_some())
        {
            return Ok(None);
        }
        let d = off.offset_distance();
        if !d.is_finite() {
            return Ok(None);
        }
        match Self::offset_of_exact(k, base, d)? {
            Some(net) => net.probed(k, surface, probe),
            None => Ok(None),
        }
    }

    /// The net of `base` offset by `d`, for a base with an exact net.
    fn offset_of_exact(k: &Kernel, base: &Surface, d: f64) -> Result<Option<Self>> {
        use crate::surface::surface::exact_pieces::exact_nurbs_surface;

        let Some(bs) = exact_nurbs_surface(k, base)? else {
            return Ok(None);
        };
        let Ok(net) = Nurbs::of(&bs) else {
            return Ok(None);
        };
        let far_from_origin = is_far_from_origin(&net);
        Ok(Some(Self {
            net,
            ends: EndContinuation::default(),
            offset: Some(Ivl::from(d)),
            far_from_origin,
            memo: Box::default(),
            def: None,
        }))
    }

    /// Not upstream (#20432): the offset `Q = S + d (S_u x S_v) / |S_u x S_v|` of a blend `S`
    /// that evaluates by its definition, for the bisection of [`curve_surface_gap_bound_within`]:
    /// a chamfer's chord or a ball's circle between NURBS faces
    /// ([`crate::blend::fillet_section::definition_box::definition_enclosable_chord_or_arc`]).
    /// [`Self::of_exact`] refuses such an offset, its base having no exact net: the blend's net
    /// only approximates its definition, by a bound on positions that says nothing of its
    /// normals, which the offset's points move with. Here the base's partials are the
    /// definition's own, enclosed over each box
    /// ([`crate::blend::fillet_section::definition_box::definition_partials_naive`]), so the
    /// enclosure is of the surface the offset evaluates. `None` for any other surface, for an
    /// offset that may evaluate otherwise than by that formula (as [`Self::of_exact`]), for a
    /// blend whose net answers its evaluations on `k` (a [`crate::surface::procedural_blend::NetScope`]
    /// at or past its bound: the surface is then the net's offset, not the definition's), and
    /// where the net and the surface disagree at `probe`.
    ///
    /// The definition is enclosed only inside its blend's net's domain, never continued past it,
    /// and to the first order across the boxes a bound takes ([`Self::partials`]).
    pub(crate) fn of_definition_offset(
        k: &'d Kernel,
        surface: &'d Surface,
        probe: &[Point2],
    ) -> Result<Option<Self>> {
        use crate::blend::fillet_section::definition_box::{
            definition_enclosable_chord_or_arc, gn_chord_or_arc_face_of,
        };
        use crate::surface::surface::SurfaceKind;

        let SurfaceKind::OffsetSurface(off) = surface.kind() else {
            return Ok(None);
        };
        let base = off.base_surface();
        let SurfaceKind::ProceduralBlend(blend) = base.kind() else {
            return Ok(None);
        };
        if off.allow_extension()
            || off.with_extended_base_surface(|e| e.is_some())
            || blend.net_answers(k)
            || !definition_enclosable_chord_or_arc(base)
        {
            return Ok(None);
        }
        let d = off.offset_distance();
        if !d.is_finite() || d == 0.0 {
            return Ok(None);
        }
        let face = match gn_chord_or_arc_face_of(k, base) {
            Ok(face) => face,
            Err(e) if e.is_cancelled() => return Err(e),
            Err(_) => return Ok(None),
        };
        let Ok(net) = Nurbs::of(blend.net()) else {
            return Ok(None);
        };
        let far_from_origin = is_far_from_origin(&net);
        Self {
            net,
            ends: EndContinuation::default(),
            offset: Some(Ivl::from(d)),
            far_from_origin,
            memo: Box::default(),
            def: Some(Box::new(DefinitionBase {
                k,
                face: RefCell::new(face),
            })),
        }
        .probed(k, surface, probe)
    }

    /// The offset's partials up to order `lk` over the box `[a0, a1] x [b0, b1]` from the
    /// definition's up to `lk + 1` ([`offset_of_base`]), with the base's, as
    /// [`offset_and_base_partials_over_piece`] gives a net's; `(ku, kv)` the blend's net's piece
    /// whose middle station seeds the definition's feet. Any failure but a cancellation is a
    /// refusal of the box (`Unsupported`), which a bisection takes as a box to cut, never as a
    /// failure of the bound's caller.
    #[allow(clippy::too_many_arguments)]
    fn definition_offset_partials(
        &self,
        def: &DefinitionBase<'_>,
        ku: usize,
        kv: usize,
        a0: f64,
        a1: f64,
        b0: f64,
        b1: f64,
        lk: usize,
    ) -> Result<(Partials<Ivl>, Partials<Ivl>)> {
        use crate::blend::fillet_section::definition_box::definition_partials_naive;
        use crate::blend::fillet_section::offset_box::offset_of_base;
        let refused = || SolidError::Unsupported {
            operation: OP,
            reason: "an offset's box its blend's definition does not enclose",
        };
        let Some(d) = self.offset else {
            return Err(refused());
        };
        let Ok(mut face) = def.face.try_borrow_mut() else {
            return Err(refused());
        };
        let b = match definition_partials_naive(
            def.k,
            &mut face,
            &self.net,
            ku,
            kv,
            a0,
            a1,
            b0,
            b1,
            lk + 1,
        ) {
            Ok(b) => b,
            Err(e) if e.is_cancelled() => return Err(e),
            Err(_) => return Err(refused()),
        };
        Ok((offset_of_base(&b, d, lk), b))
    }

    /// `self` where its point and `surface`'s agree at every parameter of `probe` (to `1e-9`
    /// relative), else `None` ([`Self::of`]).
    fn probed(self, k: &Kernel, surface: &Surface, probe: &[Point2]) -> Result<Option<Self>> {
        Ok(self.agrees(k, surface, probe)?.then_some(self))
    }

    /// Whether this net's point and `surface`'s agree at every parameter of `probe` (to `1e-9`
    /// relative).
    fn agrees(&self, k: &Kernel, surface: &Surface, probe: &[Point2]) -> Result<bool> {
        for &uv in probe {
            let Some(on_net) = self.point(uv) else {
                return Ok(false);
            };
            let flags = crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags {
                u_side: crate::nurbs::knots::Side::Left,
                v_side: crate::nurbs::knots::Side::Left,
                only_upper_half: true,
                non_zero_tangents: true,
            };
            let Some(on_surface) = crate::error::ignored(surface.evaluate(k, uv, 0, 0, flags))?
                .and_then(|d| d.into_iter().next().and_then(|row| row.into_iter().next()))
            else {
                return Ok(false);
            };
            let scale = 1.0 + on_surface.x.abs() + on_surface.y.abs() + on_surface.z.abs();
            if on_net.distance(on_surface) > 1.0e-9 * scale {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Not upstream (#18166): the net moved by `-t` ([`translated_pw`]), with the slack no
    /// moved control point is farther than from the exact moved one. The continuations are
    /// directions only ([`Self::of`] keeps no apex), so they move unchanged. `None` for an
    /// offset (#18219): the slack bounds how far each moved point of the net is from its exact
    /// place, not how far the moved net's normals turn, which the offset's points move with.
    fn translated(&self, t: [f64; 3]) -> Option<(Self, f64)> {
        if self.offset.is_some() {
            return None;
        }
        let (pw, slack) = translated_pw(&self.net.pw, t)?;
        let net = Nurbs {
            pw,
            ..self.net.clone()
        };
        let far_from_origin = is_far_from_origin(&net);
        Some((
            Self {
                net,
                ends: self.ends,
                offset: None,
                far_from_origin,
                memo: Box::default(),
                def: None,
            },
            slack,
        ))
    }

    /// The knot lines strictly inside `u x v` across which the surface is not C^1 (a knot of
    /// the net of multiplicity at least the degree; for an offset, which is one order less
    /// continuous than its net, at least the degree less one, and at least one): the `u`
    /// values, then the `v` values, each sorted and once. A box cut at them has each part's
    /// second partials enclosed by [`Self::partials`].
    pub(crate) fn low_lines(&self, u: Ivl, v: Ivl) -> (Vec<f64>, Vec<f64>) {
        let n = &self.net;
        let lowered = self.offset.is_some();
        let lines = |knots: &[f64], p: usize, lo: f64, hi: f64| {
            let p = if lowered {
                p.saturating_sub(1).max(1)
            } else {
                p
            };
            let mut out: Vec<f64> = Vec::new();
            for &x in knots {
                if x > lo && x < hi && out.last() != Some(&x) {
                    let m = knots.iter().filter(|&&y| y == x).count();
                    if m >= p {
                        out.push(x);
                    }
                }
            }
            out.sort_by(f64::total_cmp);
            out.dedup();
            out
        };
        (lines(&n.u, n.p, u.lo, u.hi), lines(&n.v, n.q, v.lo, v.hi))
    }

    /// The net's domain: `([u_lo, u_hi], [v_lo, v_hi])`.
    pub(crate) fn domain(&self) -> (Ivl, Ivl) {
        let n = &self.net;
        (
            Ivl::new(knot(&n.u, n.p as isize), knot(&n.u, n.nu as isize)),
            Ivl::new(knot(&n.v, n.q as isize), knot(&n.v, n.nv as isize)),
        )
    }

    /// The net's sides collapsed to a point: those whose clamped row/column of control
    /// points represents one 3D point identically in real arithmetic (coordinate equality on
    /// equal weights, exact projective proportionality `x_i * w_0 == x_0 * w_i` across
    /// varying weights via [`crate::nurbs::srf_basic::clamped_collapsed_side_cpoint`] with
    /// [`crate::nurbs::srf_basic::CollapseBound::ExactReal`]), so `S(s, t_e) == A` and
    /// `S_s(s, t_e) == 0` identically all along the side. Each is `(across_u, at_max,
    /// apex)`: `across_u` for a side at constant u (the first or last column), `at_max`
    /// for the last row or column, and the outward-rounded interval enclosure of `A`. Only
    /// an end whose knots are clamped (the first or last `degree + 1` equal) is a side.
    /// None for an offset: its normal is not defined at its net's collapsed side.
    pub(crate) fn collapsed_sides(&self) -> Vec<(bool, bool, V3<Ivl>)> {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::{clamped_collapsed_side_cpoint, CollapseBound};

        if self.offset.is_some() {
            return Vec::new();
        }
        let n = &self.net;
        let (Some(lu), Some(lv)) = (n.nu.checked_sub(1), n.nv.checked_sub(1)) else {
            return Vec::new();
        };
        let at = |i: usize, j: usize| -> Option<CPoint> {
            let k = (i.checked_mul(n.nv)?.checked_add(j)?).checked_mul(4)?;
            let s = n.pw.get(k..k.checked_add(4)?)?;
            Some(CPoint::new(*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?))
        };
        let mut out = Vec::new();
        let sides: [(bool, bool, &[f64], usize, usize); 4] = [
            (true, false, &n.u, n.p, n.nv),
            (true, true, &n.u, n.p, n.nv),
            (false, false, &n.v, n.q, n.nu),
            (false, true, &n.v, n.q, n.nu),
        ];
        for (across_u, at_max, knots, deg, count) in sides {
            let Some(first) = clamped_collapsed_side_cpoint(
                knots,
                deg,
                at_max,
                None,
                count,
                |idx| match (across_u, at_max) {
                    (true, false) => at(0, idx),
                    (true, true) => at(lu, idx),
                    (false, false) => at(idx, 0),
                    (false, true) => at(idx, lv),
                },
                true,
                CollapseBound::ExactReal,
            ) else {
                continue;
            };
            let w = Ivl::from(first.w);
            let apex = V3 {
                x: Ivl::from(first.x) / w,
                y: Ivl::from(first.y) / w,
                z: Ivl::from(first.z) / w,
            };
            if apex.x.lo.is_finite()
                && apex.x.hi.is_finite()
                && apex.y.lo.is_finite()
                && apex.y.hi.is_finite()
                && apex.z.lo.is_finite()
                && apex.z.hi.is_finite()
            {
                out.push((across_u, at_max, apex));
            }
        }
        out
    }

    /// The net's point at `uv` (double arithmetic, a sanity probe only); an offset's, the
    /// middle of its enclosure there.
    fn point(&self, uv: Point2) -> Option<crate::math::Vec3> {
        let n = &self.net;
        let ku = span(&n.u, n.p, n.nu, uv.x);
        let kv = span(&n.v, n.q, n.nv, uv.y);
        let v = match self.offset {
            None => nurbs_partials(n, ku, kv, uv.x, uv.y, 0).at(0, 0),
            Some(d) => {
                let (q, _) = match &self.def {
                    Some(def) => self
                        .definition_offset_partials(def, ku, kv, uv.x, uv.x, uv.y, uv.y, 0)
                        .ok()?,
                    None => {
                        offset_and_base_partials_over_piece(n, d, ku, kv, uv.x, uv.x, uv.y, uv.y, 0)
                            .ok()?
                    }
                };
                let q = q.at(0, 0);
                V3 {
                    x: 0.5 * (q.x.lo + q.x.hi),
                    y: 0.5 * (q.y.lo + q.y.hi),
                    z: 0.5 * (q.z.lo + q.z.hi),
                }
            }
        };
        let v = crate::math::Vec3::new(v.x, v.y, v.z);
        (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
    }

    /// The partials up to order `lk` of the surface on the polynomial piece `(ku, kv)` of the
    /// net over `[a0, a1] x [b0, b1]`: the net's, or an offset's from the net's
    /// ([`offset_and_base_partials_over_piece`]). An offset's box is refused where a first
    /// partial of the net is not proved larger than a thousand times the size below which
    /// the offset surface's evaluation steps off it as a pole (`10 EFF_ZERO (1 + |S|)`,
    /// `EvaluatePlainOrSimple`) and evaluates otherwise than by the offset's formula: the
    /// margin covers that evaluation's own rounding of the partial, which is relative to the
    /// net's size, many orders below it.
    #[allow(clippy::too_many_arguments)]
    fn piece_partials(
        &self,
        ku: usize,
        kv: usize,
        a0: f64,
        a1: f64,
        b0: f64,
        b1: f64,
        lk: usize,
        centre: bool,
        about: Option<[f64; 3]>,
    ) -> Result<Partials<Ivl>> {
        let n = &self.net;
        let shift = if let Some(o) = about {
            Shift::ControlAbout(o)
        } else if centre && !(a0 == a1 && b0 == b1) {
            Shift::Middle
        } else {
            Shift::None
        };
        // (an offset of exactly zero is its base, and evaluates as it, with no step-off)
        let Some(d) = self.offset.filter(|d| !(d.lo == 0.0 && d.hi == 0.0)) else {
            return partials_over_piece_memo(
                n,
                ku,
                kv,
                a0,
                a1,
                b0,
                b1,
                lk,
                None,
                shift,
                Some(&*self.memo),
            );
        };
        if let Some(def) = &self.def {
            // (the definition's partials are of `S` itself, not of `S - about`: the point is
            // moved after, and the pole test reads it as it is)
            let (mut q, s) = self.definition_offset_partials(def, ku, kv, a0, a1, b0, b1, lk)?;
            Self::clear_of_poles(&s, s.at(0, 0))?;
            if let Some(o) = about {
                let p = q.at(0, 0);
                q.set(
                    0,
                    0,
                    V3 {
                        x: p.x - Ivl::from(o[0]),
                        y: p.y - Ivl::from(o[1]),
                        z: p.z - Ivl::from(o[2]),
                    },
                );
            }
            return Ok(q);
        }
        let (q, s) =
            offset_and_base_partials_over_piece_shifted(n, d, ku, kv, a0, a1, b0, b1, lk, shift)?;
        let p = match about {
            Some(o) => {
                let rel = s.at(0, 0);
                V3 {
                    x: rel.x + Ivl::from(o[0]),
                    y: rel.y + Ivl::from(o[1]),
                    z: rel.z + Ivl::from(o[2]),
                }
            }
            None => s.at(0, 0),
        };
        Self::clear_of_poles(&s, p)?;
        Ok(q)
    }

    /// Refuses an offset's box where the base's first partials `S_u`, `S_v` (in `s`, the base
    /// at `p`) are not proved larger than a thousand times the size below which the offset
    /// surface's evaluation steps off them as a pole, or their cross product than a thousand
    /// times `EFF_ZERO` ([`Self::piece_partials`]).
    fn clear_of_poles(s: &Partials<Ivl>, p: V3<Ivl>) -> Result<()> {
        let size = Ivl::from(p.x.mag().max(p.y.mag()).max(p.z.mag()));
        let pole = (Ivl::from(1.0) + size) * Ivl::from(10.0 * crate::math::EFF_ZERO * 1.0e3);
        let clear = |v: V3<Ivl>| norm_lower(v).is_some_and(|l| l > pole.hi);
        // (the evaluation also steps off where `|S_u x S_v| < EFF_ZERO`)
        let (su, sv) = (s.at(1, 0), s.at(0, 1));
        let normal = V3 {
            x: su.y * sv.z - su.z * sv.y,
            y: su.z * sv.x - su.x * sv.z,
            z: su.x * sv.y - su.y * sv.x,
        };
        let flat = Ivl::from(crate::math::EFF_ZERO * 1.0e3);
        let crossing = norm_lower(normal).is_some_and(|l| l > flat.hi);
        if !(clear(su) && clear(sv) && crossing) {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "an offset's box where its base's first partials may be a pole's",
            });
        }
        Ok(())
    }

    /// The surface's partials up to order `lk` over the box `w[0]` sweeps, with the slack the
    /// box's overshoot past the net needs (zero for a box inside it).
    ///
    /// The surface in the box is the net's polynomial pieces, the end span's polynomial
    /// continued past an end of the net: a surface that is a line in that direction continues
    /// (a plane, a cylinder's generator), and it is then the surface itself. Elsewhere only
    /// rounding overshoots a net's end (a seam on the face's boundary, its parameters a ulp
    /// out): the continued polynomial `S~` differs from the surface at the clamped point by at
    /// most the first partials' size times the overshoot, which is the slack, added to the
    /// bound: `dist(C, S) <= |C - S~(W)| + |S~(W) - S(clamp W)|`.
    pub(crate) fn partials(
        &self,
        w: &[V3<Ivl>],
        lk: usize,
        continuity: usize,
    ) -> Result<(Partials<Ivl>, f64)> {
        self.partials_with(w, lk, continuity, false)
    }

    /// [`NetSurface::partials`] of `S − about`, shifting the net's control points before
    /// summing the basis products so a point enclosure far from the origin does not incur
    /// `O(|P| * eps)` rounding bloat.
    pub(crate) fn partials_about(
        &self,
        w: &[V3<Ivl>],
        lk: usize,
        continuity: usize,
        about: [f64; 3],
    ) -> Result<(Partials<Ivl>, f64)> {
        self.partials_across(w, lk, continuity, false, false, Some(about))
    }

    fn partials_with(
        &self,
        w: &[V3<Ivl>],
        lk: usize,
        continuity: usize,
        centre: bool,
    ) -> Result<(Partials<Ivl>, f64)> {
        self.partials_across(w, lk, continuity, centre, false, None)
    }

    /// [`NetSurface::partials`] to the second order of a plain net (not an offset) over a
    /// box that crosses one knot line below `C^1` by a sliver: on the other side's
    /// polynomial `S~` continued over the sliver, as an offset's box across such a line is
    /// enclosed ([`past_one_low_line`]), with twice the net's jump `sup |S - S~|` there in
    /// the slack. The net is continuous across the line, so `S - S~` is zero on it and at
    /// most the sliver's width times the two sides' first partials' difference off it
    /// ([`NetSurface::continuous_jump`]): however long the box runs along the line, the
    /// slack is of the size of the sliver.
    ///
    /// A trim along a face's boundary that is a join of its net (the line where a shell
    /// extended a round's net past its end, tangency-labs/solidcraft#25065) crosses the
    /// join by rounding in every piece of its bound's bisection. [`NetSurface::partials`]
    /// refuses such a box at the second order, and the first-order bound its callers then
    /// take (`h sup |g'|`, the two sides' partials hulled) closes a piece only once it is
    /// short enough for the hull's width: 26,430 pieces for one trim 7.6e-7 from its edge
    /// at a tolerance of 4e-5.
    ///
    /// # Errors
    ///
    /// `Unsupported` for an offset (its own boxes take this path already), and those of
    /// [`NetSurface::partials`] for every other box.
    fn partials_along_line(&self, w: &[V3<Ivl>], centre: bool) -> Result<(Partials<Ivl>, f64)> {
        if self.offset.is_some() {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "an offset's box across a knot line is enclosed as it stands",
            });
        }
        self.partials_across(w, 2, 1, centre, true, None)
    }

    /// [`NetSurface::partials`]; with `along`, a plain net's box may cross one knot line
    /// below the continuity asked for by a sliver ([`NetSurface::partials_along_line`]).
    fn partials_across(
        &self,
        w: &[V3<Ivl>],
        lk: usize,
        continuity: usize,
        centre: bool,
        along: bool,
        about: Option<[f64; 3]>,
    ) -> Result<(Partials<Ivl>, f64)> {
        let refused = |reason| SolidError::Unsupported {
            operation: OP,
            reason,
        };
        let Some(w0) = w.first() else {
            return Err(refused("no parameter box"));
        };
        let n = &self.net;
        // (an offset is one order less continuous than its net: its partials up to an order
        // need the net's one higher. Point values (`lk` 0) need none: the hull of each
        // piece's values encloses the surface's however its pieces meet)
        let lift = usize::from(self.offset.is_some() && lk >= 1);
        // (#20432) An offset of a blend's definition is enclosed from the definition over each
        // part: the blend's net's knot lines are not the surface's and cut the box only into
        // parts. The definition is as smooth as its faces and its leader, so a bound that
        // needs the surface C^1 across the box (the second-order term) is refused for it, and
        // the first-order (Lipschitz) form needs the offset continuous, so its base C^1:
        // the faces' knot lines are refused below C^2 by the definition's enclosure itself
        // (`FEET_BOX_CONTINUITY`, for the base's second partials), and the leader's here
        // below C^2, the definition being one order less smooth in `s` than its leader.
        if let Some(def) = &self.def {
            if lk >= 1 && continuity >= 1 {
                return Err(refused(
                    "a definition's box takes only the first-order bound",
                ));
            }
            if lk >= 1 {
                let Ok(face) = def.face.try_borrow() else {
                    return Err(refused("a definition's face in use"));
                };
                let smooth = crate::blend::fillet_section::definition_box::leader_continuous_over(
                    &face,
                    n,
                    [w0.x.lo, w0.x.hi, w0.y.lo, w0.y.hi],
                    2,
                )
                .unwrap_or(false);
                if !smooth {
                    return Err(refused(
                        "a definition's box across its leader's knot below C^2",
                    ));
                }
            }
        }
        let by_definition = self.def.is_some();
        let dir = |knots: &[f64],
                   p: usize,
                   count: usize,
                   lo: f64,
                   hi: f64,
                   continues: bool|
         -> Result<KnotSamples> {
            let (d0, d1) = (knot(knots, p as isize), knot(knots, count as isize));
            if !(lo <= hi && lo.is_finite() && hi.is_finite()) {
                return Err(refused("an unordered parameter box"));
            }
            let slack_range = 0.05 * (d1 - d0).abs();
            let over = (d0 - lo).max(hi - d1).max(0.0);
            let continues = continues && p == 1;
            if over > 0.0 && !continues && over > slack_range {
                return Err(refused("a box past the net's end"));
            }
            let mut out = Vec::new();
            // (a part past an end runs on to the end, so the way back to the clamped point is
            // inside the box the first partials are enclosed over)
            if lo < d0 {
                out.push((lo, d0, span(knots, p, count, d0)));
            }
            let (a, b) = (lo.max(d0), hi.min(d1));
            let mut line_over = 0.0_f64;
            let mut past = None;
            let need = if by_definition { 0 } else { continuity + lift };
            if a <= b {
                match knot_cuts(knots, p, count, a, b, need) {
                    Ok(cuts) => out.extend(cuts),
                    // (an offset's net's joins below the continuity asked for are the
                    // extension's, which a trim along the face's boundary crosses by
                    // rounding; a plain net's box is refused, and its caller takes a lower
                    // order, unless it asks for the box along the line, `along`)
                    Err(e) if lift > 0 || along => {
                        let (cuts, sliver, lower) =
                            past_one_low_line(knots, p, count, a, b, need, slack_range).ok_or(e)?;
                        // (a part past the net's end next to the short part would continue
                        // the short side's polynomial while the short part continues the
                        // kept side's: the continued surface would jump at the end)
                        if (lower && lo < d0) || (!lower && hi > d1) {
                            return Err(refused(
                                "a part past a knot line next to a part past the net's end",
                            ));
                        }
                        // the short part, on the span the surface truly has there
                        let short = if lower { cuts.first() } else { cuts.last() }
                            .map(|c| (c.0, c.1, span(knots, p, count, c.0)));
                        past = Some(short.ok_or_else(|| refused("no part past a knot line"))?);
                        out.extend(cuts);
                        line_over = sliver;
                    }
                    Err(e) => return Err(e),
                }
            }
            // An offset's box ending on an inner knot line (`knot_cuts` cuts only at lines
            // strictly inside it): the surface's value at that end is the next span's (the
            // evaluator takes the span a knot starts), which differs from the last part's
            // where the base is not C^1 there (#20544 review). Point values (`lk` 0) take the
            // end on the next span into the hull. With partials, the box is the last part's
            // polynomial `S~` up to the end, and the end itself a part past the line of width
            // zero: its jump `|S - S~|` there is added to the slack as for one
            // (`past_one_low_line`), where the line is below the continuity asked for.
            // (A box's lower end on a knot line is already the next span's: its part starts
            // there.)
            if self.offset.is_some()
                && !by_definition
                && a < b
                && b == hi
                && hi < d1
                && knots.contains(&hi)
            {
                let next = span(knots, p, count, hi);
                if let Some(&(_, _, last)) = out.last().filter(|c| c.2 != next) {
                    if lift == 0 {
                        out.push((hi, hi, next));
                    } else if below_continuity(knots, p, hi, need) {
                        if past.is_some() {
                            return Err(refused(
                                "a box past a knot line and ending on another below its continuity",
                            ));
                        }
                        out.push((hi, hi, last));
                        past = Some((hi, hi, next));
                    }
                }
            }
            if hi > d1 {
                out.push((d1, hi, span(knots, p, count, d1)));
            }
            Ok((
                out,
                (if continues { 0.0 } else { over }).max(line_over),
                past,
            ))
        };
        let (us, over_u, past_u) = dir(&n.u, n.p, n.nu, w0.x.lo, w0.x.hi, self.ends.u)?;
        let (vs, over_v, past_v) = dir(&n.v, n.q, n.nv, w0.y.lo, w0.y.hi, self.ends.v)?;
        if past_u.is_some() && past_v.is_some() {
            return Err(refused("a box past knot lines in both directions"));
        }
        // (a definition is not continued past its blend's net, and has no parts past a line)
        if by_definition && (over_u > 0.0 || over_v > 0.0 || past_u.is_some() || past_v.is_some()) {
            return Err(refused("a definition's box past its net's end"));
        }
        let mut out: Option<Partials<Ivl>> = None;
        for &(a0, a1, ku) in &us {
            for &(b0, b1, kv) in &vs {
                let p = self.piece_partials(ku, kv, a0, a1, b0, b1, lk, centre, about)?;
                out = Some(match out {
                    None => p,
                    Some(h) => partials_hull(h, &p, lk),
                });
            }
        }
        let Some(out) = out else {
            return Err(refused("no piece encloses the box"));
        };
        // (the point values of an end are of the continued polynomial itself; only a span's
        // bound needs the slack, and it has the first partials)
        let mut slack = 0.0_f64;
        if lk >= 1 && (over_u > 0.0 || over_v > 0.0) {
            slack = Self::slack(&out, over_u, over_v)?;
        }
        // A part past a knot line (`past_one_low_line`) is enclosed on the kept side's
        // polynomial `S~` continued, while point values (`lk` 0, the pieces' ends) are the
        // surface's own `S`. Along a piece, with `J = sup |S - S~|` over that part (for an
        // offset across a join where its base is not C^1, the offset's jump there),
        // `g = C - S(W)` is `g~ - e`, `g~ = C - S~(W)` and `e = S(W) - S~(W)`, `|e| <= J`
        // (0 off the part). The term bounds `g~` against its ends' chord `ℓ~`, and
        // `ℓ~ = ℓ + ℓe` (the chords of `g` and of `e`), so
        // `|g(t)| <= |ℓ(t)| + |g~(t) - ℓ~(t)| + |e(t) - ℓe(t)| <= ends + term + 2 J`,
        // `|ℓ(t)|` at most the ends' gap and `|e - ℓe|` at most `J + J` (the Lipschitz and
        // corner paths alike: `|g(t)| <= |g(a)| + |g~(t) - g~(a)| + |e(t)| + |e(a)|`). That
        // is the gap to the image point `S(W(t))` itself, on the face's own sheet, as
        // `trim_image_gap_bound` promises, so `2 J` is added (#18219 review; one `J` bounds
        // only the distance to the surface's closure, which may be the kept side's sheet).
        if lk >= 1 {
            let mut jump = 0.0_f64;
            // (a mean-value form about the part's middle `m`: `S - S~` over the part lies in
            // `(S - S~)(m) + (S_u - S~_u)(u - m_u) + (S_v - S~_v)(v - m_v)`, each side one
            // polynomial piece over the part, so the jump itself is not widened by the
            // part's width in the other direction)
            let mut gap = |ku: usize, kv: usize, kt: usize, across_u: bool, a: [f64; 4]| {
                // (#23139: from the net's control points where its pieces are polynomials,
                // which does not grow with the part's length along the line)
                if let Some(from_net) = self.net_jump([ku, kv], kt, across_u, a)? {
                    jump = jump.max(from_net);
                    return Ok(());
                }
                // (a plain net that is continuous across the line: from the part's width)
                if let Some(across) = self.continuous_jump([ku, kv], kt, across_u, a, centre)? {
                    jump = jump.max(across);
                    return Ok(());
                }
                let (tu, tv) = if across_u { (kt, kv) } else { (ku, kt) };
                let mid = |lo: f64, hi: f64| (lo + 0.5 * (hi - lo)).max(lo).min(hi);
                let (mu, mv) = (mid(a[0], a[1]), mid(a[2], a[3]));
                let own_m = self
                    .piece_partials(tu, tv, mu, mu, mv, mv, 0, false, about)?
                    .at(0, 0);
                let cont_m = self
                    .piece_partials(ku, kv, mu, mu, mv, mv, 0, false, about)?
                    .at(0, 0);
                let own = self.piece_partials(tu, tv, a[0], a[1], a[2], a[3], 1, centre, about)?;
                let cont = self.piece_partials(ku, kv, a[0], a[1], a[2], a[3], 1, centre, about)?;
                let du = Ivl::new(a[0], a[1]) - Ivl::from(mu);
                let dv = Ivl::new(a[2], a[3]) - Ivl::from(mv);
                let (ou, ov, cu, cv) = (own.at(1, 0), own.at(0, 1), cont.at(1, 0), cont.at(0, 1));
                let d = V3 {
                    x: own_m.x - cont_m.x + (ou.x - cu.x) * du + (ov.x - cv.x) * dv,
                    y: own_m.y - cont_m.y + (ou.y - cu.y) * du + (ov.y - cv.y) * dv,
                    z: own_m.z - cont_m.z + (ou.z - cu.z) * du + (ov.z - cv.z) * dv,
                };
                let Some(g) = norm_upper(d) else {
                    return Err(refused("a part past a knot line is not enclosed"));
                };
                jump = jump.max(g);
                Ok(())
            };
            if let Some((s0, s1, kt)) = past_u {
                for &(a0, a1, ku) in us.iter().filter(|c| c.0 == s0 && c.1 == s1) {
                    for &(b0, b1, kv) in &vs {
                        gap(ku, kv, kt, true, [a0, a1, b0, b1])?;
                    }
                }
            }
            if let Some((s0, s1, kt)) = past_v {
                for &(b0, b1, kv) in vs.iter().filter(|c| c.0 == s0 && c.1 == s1) {
                    for &(a0, a1, ku) in &us {
                        gap(ku, kv, kt, false, [a0, a1, b0, b1])?;
                    }
                }
            }
            // (only with a part past a knot line: the rounded sum would make a slack of
            // exactly 0, which callers take as none, a subnormal)
            if jump > 0.0 {
                slack = (Ivl::from(slack) + Ivl::from(2.0) * Ivl::from(jump)).hi;
            }
        }
        Ok((out, slack))
    }

    /// Not upstream (#23139): `sup |S - S~|` over the part `[a0, a1] x [b0, b1]` past a knot
    /// line, from the net's control points: `S` the surface on the part's own span (`kt`
    /// across the line, the other direction's span as `kept`'s) and `S~` the polynomial of
    /// the spans `kept` continued over it. `None` where this bound does not apply (the
    /// caller then encloses the two sides apart): a weight other than 1 among the control
    /// points of either piece, a line where the net itself is not continuous, a part that
    /// does not touch the line or runs past its span in the other direction, or a normal
    /// not proved away from zero.
    ///
    /// With `t` the parameter across the line `t = x`, `r` the one along it, and `P`, `P~`
    /// the net's two polynomials, `D = P - P~` is zero on the line (a knot of multiplicity at
    /// most the degree: both pieces end on the same row of control points there). Its
    /// derivative across the line there is the jump of the net's own, `E(r) = P_t - P~_t`: a
    /// B-spline in `r` on the net's basis whose control points are
    /// `q (R[j+1] - R[j]) / (x[j+q+1] - x[j+1]) - q (R[j] - R[j-1]) / (x[j+q] - x[j])`, `R[j]`
    /// the row on the line, so `|E| <= e`, the largest of those over the columns of the
    /// part's span (the basis is non-negative and sums to 1 there); `e = 0` below full
    /// multiplicity, where the net is `C^1`. Over a part of width `s`:
    /// `|D_t| <= e + s sup |D_tt|`, `|D_r| <= s sup |D_rt|` and `|D| <= s sup |D_t|`, the
    /// second partials each at most the two pieces' own bounds added. That is the net's jump.
    /// An offset's is `D + d (n - n~)`, and for the normals `N = P_r x P_t`,
    /// `N - N~ = D_r x P_t + P~_r x D_t` and `|n - n~| <= 2 |N - N~| / |N~|`
    /// (`a/|a| - b/|b| = (a - b)/|b| + a (|b| - |a|) / (|a| |b|)`, each term at most
    /// `|a - b| / |b|`).
    ///
    /// A net that is smooth across the line (a loft through sections of Bézier pieces: a
    /// knot of full multiplicity at every joint of a section that is `C^2` there) has an
    /// `e` of the size of its control points' rounding, whatever the part's length along
    /// the line. The two sides enclosed apart differ by their enclosures' widths, which
    /// grow with that length, and held a trim along such a line open at every depth
    /// (#23139: 45,000 pieces a trim, each bisection ending at [`MAX_PIECES`]).
    fn net_jump(
        &self,
        kept: [usize; 2],
        kt: usize,
        across_u: bool,
        a: [f64; 4],
    ) -> Result<Option<f64>> {
        let n = &self.net;
        let [ku, kv] = kept;
        // (`t` across the line, `r` along it)
        let (knots_t, q, count_t, k_kept, knots_r, p, count_r, k_r) = if across_u {
            (&n.u, n.p, n.nu, ku, &n.v, n.q, n.nv, kv)
        } else {
            (&n.v, n.q, n.nv, kv, &n.u, n.p, n.nu, ku)
        };
        let ([r0, r1], [t0, t1]) = if across_u {
            ([a[2], a[3]], [a[0], a[1]])
        } else {
            ([a[0], a[1]], [a[2], a[3]])
        };
        if kt == k_kept || k_r < p || k_r >= count_r || kt < q || kt >= count_t {
            return Ok(None);
        }
        // the line: the own span's end towards the kept one
        let x = if kt > k_kept {
            knot(knots_t, kt as isize)
        } else {
            knot(knots_t, kt as isize + 1)
        };
        if !(t0 <= x && x <= t1 && t0.is_finite() && t1.is_finite()) {
            return Ok(None);
        }
        // (the columns of the part's span carry it only inside that span)
        if !(knot(knots_r, k_r as isize) <= r0 && r1 <= knot(knots_r, k_r as isize + 1)) {
            return Ok(None);
        }
        let Some(first) = knots_t.iter().position(|&y| y == x) else {
            return Ok(None);
        };
        let m = knots_t.iter().filter(|&&y| y == x).count();
        if m > q || first == 0 {
            return Ok(None);
        }
        // the control point of column `i` (along the line) and row `j` (across it)
        let point = |i: usize, j: usize| -> Option<V3<Ivl>> {
            let at = if across_u {
                j.checked_mul(n.nv)?.checked_add(i)?
            } else {
                i.checked_mul(n.nv)?.checked_add(j)?
            };
            let c = n.pw.get(at.checked_mul(4)?..)?;
            let (&x, &y, &z, &w) = (c.first()?, c.get(1)?, c.get(2)?, c.get(3)?);
            (w == 1.0).then_some(V3 {
                x: Ivl::from(x),
                y: Ivl::from(y),
                z: Ivl::from(z),
            })
        };
        // (every control point of either piece is a plain point: the pieces are polynomials)
        let (rows_lo, rows_hi) = (kt.min(k_kept) - q, kt.max(k_kept));
        for i in (k_r - p)..=k_r {
            for j in rows_lo..=rows_hi {
                if point(i, j).is_none() {
                    return Ok(None);
                }
            }
        }
        let mut e = 0.0_f64;
        if m == q {
            // (the row on the line: the knots `first .. first + q` are the line's)
            let j = first - 1;
            if j == 0 || j + 1 >= count_t {
                return Ok(None);
            }
            let above = Ivl::from(knot(knots_t, (j + q + 1) as isize))
                - Ivl::from(knot(knots_t, (j + 1) as isize));
            let below =
                Ivl::from(knot(knots_t, (j + q) as isize)) - Ivl::from(knot(knots_t, j as isize));
            if !(above.lo > 0.0 && below.lo > 0.0) {
                return Ok(None);
            }
            let deg = Ivl::from(q as f64);
            for i in (k_r - p)..=k_r {
                let (Some(lower), Some(on), Some(upper)) =
                    (point(i, j - 1), point(i, j), point(i, j + 1))
                else {
                    return Ok(None);
                };
                let d = minus(
                    scaled(minus(upper, on), deg / above),
                    scaled(minus(on, lower), deg / below),
                );
                let Some(size) = norm_upper(d) else {
                    return Ok(None);
                };
                e = e.max(size);
            }
        }
        let (tu, tv) = if across_u { (kt, kv) } else { (ku, kt) };
        // (an offset's own side is its formula's only away from a pole: refused there as
        // the two sides enclosed apart are)
        self.piece_partials(tu, tv, a[0], a[1], a[2], a[3], 0, false, None)?;
        let own = nurbs_partials_over_piece(n, tu, tv, a[0], a[1], a[2], a[3], 2)?;
        let cont = nurbs_partials_over_piece(n, ku, kv, a[0], a[1], a[2], a[3], 2)?;
        // (a partial of order `i` along the line and `j` across it)
        let at = |part: &Partials<Ivl>, i: usize, j: usize| {
            if across_u {
                part.at(j, i)
            } else {
                part.at(i, j)
            }
        };
        let size = |v: V3<Ivl>| norm_upper(v).map(Ivl::from);
        let (Some(own_tt), Some(cont_tt), Some(own_rt), Some(cont_rt), Some(own_t), Some(cont_r)) = (
            size(at(&own, 0, 2)),
            size(at(&cont, 0, 2)),
            size(at(&own, 1, 1)),
            size(at(&cont, 1, 1)),
            size(at(&own, 0, 1)),
            size(at(&cont, 1, 0)),
        ) else {
            return Ok(None);
        };
        let width = (Ivl::from(t1) - Ivl::from(x))
            .mag()
            .max((Ivl::from(x) - Ivl::from(t0)).mag());
        let s = Ivl::from(width);
        let d_t = Ivl::from(e) + s * (own_tt + cont_tt);
        let d_r = s * (own_rt + cont_rt);
        let mut jump = s * d_t;
        if let Some(d) = self.offset.filter(|d| !(d.lo == 0.0 && d.hi == 0.0)) {
            let Some(normal) = norm_lower(cross(at(&cont, 1, 0), at(&cont, 0, 1))) else {
                return Ok(None);
            };
            // (`norm_lower` gives a finite value)
            if normal <= 0.0 {
                return Ok(None);
            }
            let turned = d_r * own_t + cont_r * d_t;
            jump = jump + Ivl::from(d.mag()) * Ivl::from(2.0) * turned / Ivl::from(normal);
        }
        Ok(jump.hi.is_finite().then_some(jump.hi))
    }

    /// Not upstream (tangency-labs/solidcraft#25065): `sup |S - S~|` over the part
    /// `[a0, a1] x [b0, b1]` past a knot line of a plain net (not an offset) that is
    /// continuous across it, `S` and `S~` as in [`NetSurface::net_jump`]. `None` where it
    /// does not apply (the caller then encloses the two sides apart): an offset, a line
    /// with more knots than the degree (the net itself jumps there), or a part that does
    /// not reach from the line, between the kept span and its own.
    ///
    /// With `t` across the line `t = x` and `r` along it, `D = S - S~` is zero on the line:
    /// at a knot of multiplicity at most the degree the two pieces end on the same row of
    /// control points, weights included, so they are one curve there. For every `r`, by the
    /// mean value theorem in `t` alone, each component of `D(r, t)` is `(t - x)` times that
    /// component of `D_t(r, xi)`, `xi` between `x` and `t`, so in the part; hence
    /// `|D| <= s sup |S_t - S~_t|` over the part, `s` its width across the line. The two
    /// first partials are enclosed apart, so their difference is at most their sizes
    /// added, whatever the net's weights; the bound is of the size of `s` however long the
    /// part runs along the line. The two sides enclosed about the part's middle differ by
    /// their enclosures' widths, which grow with that length (2.3 times its square on a
    /// round's net of degree 6, 8e-5 for a part 6e-3 long and 2e-11 wide).
    fn continuous_jump(
        &self,
        kept: [usize; 2],
        kt: usize,
        across_u: bool,
        a: [f64; 4],
        centre: bool,
    ) -> Result<Option<f64>> {
        if self.offset.is_some() {
            return Ok(None);
        }
        let n = &self.net;
        let [ku, kv] = kept;
        let (knots_t, q, count_t, k_kept) = if across_u {
            (&n.u, n.p, n.nu, ku)
        } else {
            (&n.v, n.q, n.nv, kv)
        };
        let [t0, t1] = if across_u { [a[0], a[1]] } else { [a[2], a[3]] };
        if kt == k_kept || kt < q || kt >= count_t || k_kept < q || k_kept >= count_t {
            return Ok(None);
        }
        // the line: the own span's end towards the kept one, where the kept span ends too
        let (x, kept_end) = if kt > k_kept {
            (
                knot(knots_t, kt as isize),
                knot(knots_t, k_kept as isize + 1),
            )
        } else {
            (
                knot(knots_t, kt as isize + 1),
                knot(knots_t, k_kept as isize),
            )
        };
        if !(x == kept_end && t0 <= x && x <= t1 && t0.is_finite() && t1.is_finite()) {
            return Ok(None);
        }
        if knots_t.iter().filter(|&&y| y == x).count() > q {
            return Ok(None);
        }
        let (tu, tv) = if across_u { (kt, kv) } else { (ku, kt) };
        let own = self.piece_partials(tu, tv, a[0], a[1], a[2], a[3], 1, centre, None)?;
        let cont = self.piece_partials(ku, kv, a[0], a[1], a[2], a[3], 1, centre, None)?;
        let (own_t, cont_t) = if across_u {
            (own.at(1, 0), cont.at(1, 0))
        } else {
            (own.at(0, 1), cont.at(0, 1))
        };
        let Some(d_t) = norm_upper(minus(own_t, cont_t)) else {
            return Ok(None);
        };
        let width = (Ivl::from(t1) - Ivl::from(x))
            .mag()
            .max((Ivl::from(x) - Ivl::from(t0)).mag());
        let jump = (Ivl::from(width) * Ivl::from(d_t)).hi;
        Ok(jump.is_finite().then_some(jump))
    }

    fn slack(p: &Partials<Ivl>, over_u: f64, over_v: f64) -> Result<f64> {
        let (Some(su), Some(sv)) = (norm_upper(p.at(1, 0)), norm_upper(p.at(0, 1))) else {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "the surface's first partials are not enclosed",
            });
        };
        Ok((Ivl::from(su) * Ivl::from(over_u) + Ivl::from(sv) * Ivl::from(over_v)).hi)
    }
}

/// `sqrt(x^2 + y^2 + z^2)` of an enclosure, a lower bound (each component's least
/// magnitude); `None` unless finite.
fn norm_lower(v: V3<Ivl>) -> Option<f64> {
    let sq = |a: Ivl| {
        let m = if a.lo > 0.0 {
            a.lo
        } else if a.hi < 0.0 {
            -a.hi
        } else {
            0.0
        };
        let m = Ivl::from(m);
        m * m
    };
    let s = sq(v.x) + sq(v.y) + sq(v.z);
    let lo = s.sqrt().lo.max(0.0);
    (v.x.is_finite() && v.y.is_finite() && v.z.is_finite() && lo.is_finite()).then_some(lo)
}

fn scaled(v: V3<Ivl>, a: Ivl) -> V3<Ivl> {
    V3 {
        x: v.x * a,
        y: v.y * a,
        z: v.z * a,
    }
}

fn plus(a: V3<Ivl>, b: V3<Ivl>) -> V3<Ivl> {
    V3 {
        x: a.x + b.x,
        y: a.y + b.y,
        z: a.z + b.z,
    }
}

/// A cut that keeps at least this share of its piece's slack has stopped shrinking it: the
/// slack is the overshoot of the piece's UV box past its net's end, which a shorter piece
/// halves while the box is wider than the trim's own overshoot, and keeps once it is not
/// ([`PieceBound::closes`]).
const SLACK_KEPT: f64 = 0.75;

/// The bound of one piece of a bisection: its end values, its second-order term, the
/// surface's slack past its net, and the term with the slack added (`h² / 8 sup |g''| +
/// slack`, rounded up), the piece's bound being the end values plus the last.
#[derive(Clone, Copy)]
struct PieceBound {
    ends: f64,
    term: f64,
    slack: f64,
    with_slack: f64,
}

impl PieceBound {
    /// A piece of no slack (`with_slack` the term itself).
    fn exact(ends: f64, term: f64) -> Self {
        Self {
            ends,
            term,
            slack: 0.0,
            with_slack: term,
        }
    }

    /// `term` (an enclosure, rounded up here) with `slack` added.
    fn with(ends: f64, term: Ivl, slack: f64) -> Option<Self> {
        let b = Self {
            ends,
            term: term.hi,
            slack,
            with_slack: (term + Ivl::from(slack)).hi,
        };
        (b.term.is_finite() && b.with_slack.is_finite()).then_some(b)
    }

    /// Whether the piece closes: its second term with the slack is at most a `relative` of
    /// its end values or `floor`; or its second term alone is and the cut that made it kept
    /// at least [`SLACK_KEPT`] of its parent's slack `parent` (infinite for a first piece):
    /// cutting it further would leave the slack as it is, so a piece held open by it would be
    /// cut down to [`MAX_DEPTH`] all along its stretch and spend the [`MAX_PIECES`] the other
    /// pieces need (#18166, `single_face_fillet1019_8`: a trim running past its surface's
    /// net, the slack 1.3e-6, held the bound at 0.098 for a gap of 2.2e-4). Closing decides
    /// only how tight the bound is, never whether it holds.
    fn closes(&self, parent: f64, relative: f64, floor: f64) -> bool {
        let at_most = (relative * self.ends).max(floor).max(CLOSE_ABSOLUTE);
        self.with_slack <= at_most
            || (self.term <= at_most && self.slack > 0.0 && self.slack >= SLACK_KEPT * parent)
    }
}

/// The bound of one piece as `(end values, second-order term with the slack)`: the gap over
/// `[a, b]` is at most their sum ([`piece`]).
///
/// # Errors
///
/// Those of [`piece`].
pub(crate) fn piece_bound(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    s: &NetSurface,
    a: f64,
    b: f64,
) -> Result<Option<(f64, f64)>> {
    Ok(piece(cn, wn, s, a, b)?.map(|p| (p.ends, p.with_slack)))
}

/// The bound of one piece ([`second_term`]).
fn piece(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    s: &NetSurface,
    a: f64,
    b: f64,
) -> Result<Option<PieceBound>> {
    piece_with_ends(cn, wn, s, a, b, &mut std::collections::HashMap::new())
}

/// The distance, rounded up, between the curve's point at `t` and the surface's at the
/// correspondence's: a piece's end value. `None` where either is not enclosed.
fn end_value(cn: &NurbsCurve, wn: &NurbsCurve, s: &NetSurface, t: f64) -> Result<Option<f64>> {
    let at = Ivl::from(t);
    let c = curve_derivs_over(cn, at, 0, None)?;
    let w = curve_derivs_over(wn, at, 0, None)?;
    let (Some(c0), Some(_)) = (c.first().copied(), w.first()) else {
        return Ok(None);
    };
    let surf = s.partials(&w, 0, 0)?.0.at(0, 0);
    Ok(norm_upper(minus(c0, surf)))
}

/// [`piece`], the end values taken from `ends` (the value at a parameter, by its bits) where
/// the piece before or after this one has evaluated it, and kept there: a bisection cuts a
/// piece at its middle, and the two halves, like two pieces side by side, evaluate the same
/// end value at the parameter they share, which is the same number each time.
fn piece_with_ends(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    s: &NetSurface,
    a: f64,
    b: f64,
    ends: &mut std::collections::HashMap<u64, Option<f64>>,
) -> Result<Option<PieceBound>> {
    let mut largest = 0.0_f64;
    for t in [a, b] {
        let g = if let Some(g) = ends.get(&t.to_bits()) {
            *g
        } else {
            let g = end_value(cn, wn, s, t)?;
            ends.insert(t.to_bits(), g);
            g
        };
        let Some(g) = g else {
            return Ok(None);
        };
        largest = largest.max(g);
    }
    let span = Ivl::new(a, b);
    let cd = curve_derivs_over(cn, span, 2, None)?;
    let wd = uv_derivs_over(wn, span, 2)?;
    let (Some(c1), Some(c2)) = (cd.get(1), cd.get(2)) else {
        return Ok(None);
    };
    let h = Ivl::from(b) - Ivl::from(a);
    let term = second_term(s, &wd, *c1, *c2, h, false)?;
    Ok(term.and_then(|(term, slack)| PieceBound::with(largest, term, slack)))
}

/// `ψ`'s value and derivatives up to `ld` over `t`, its value clamped to `range`: `ψ` is a
/// non-rational B-spline whose control values lie in `range` ([`reparametrisation`]), so by the
/// convex hull property its values do as well. `None` when they are not enclosed.
fn psi_over(psi: &NurbsCurve, t: Ivl, ld: usize, [lo, hi]: [f64; 2]) -> Result<Option<Vec<Ivl>>> {
    let mut out: Vec<Ivl> = curve_derivs_over(psi, t, ld, None)?
        .iter()
        .map(|d| d.x)
        .collect();
    let Some(r) = out.first_mut() else {
        return Ok(None);
    };
    let (a, b) = (r.lo.max(lo), r.hi.min(hi));
    if !(a <= b && out.iter().all(|d| d.is_finite())) {
        return Ok(None);
    }
    if let Some(r) = out.first_mut() {
        *r = Ivl::new(a, b);
    }
    Ok(Some(out))
}

/// Not upstream (#22037): a UV curve's value and derivatives up to `ld` over `s`, each
/// enclosed both as [`curve_derivs_over`] gives it and about the curve's point at the middle
/// of `s` ([`curve_derivs_over_about`], that point added back to the value), and the two
/// intersected: each holds the curve's, so their intersection does.
///
/// The value is the box the surface's partials are enclosed over, and its overshoot past the
/// net's end is the slack the bisection adds ([`NetSurface::partials`]). Enclosed from the
/// origin, a rational curve's quotient by its weight widens the box by the weights' change
/// times the curve's distance from the origin, to first order in the piece: a circle trim
/// tangent to its patch's side runs past it by about `0.76 h` at `(0, -10)` (`cylinder.smb`'s
/// cap, a piece `h = 1.9e-3` long past by `1.4e-3`), so the slack shrank only as fast as the
/// pieces, and the bisection ran out of pieces about each tangency with the bound at `0.097`.
/// About the middle the quotient carries the curve's distance from that point instead, of the
/// order of the piece: the box is within a second-order term of the curve's range, and its
/// overshoot past a side the curve is tangent to is of the order of `h^2` (#22037).
fn uv_derivs_over(wn: &NurbsCurve, s: Ivl, ld: usize) -> Result<Vec<V3<Ivl>>> {
    let plain = curve_derivs_over(wn, s, ld, None)?;
    if s.lo >= s.hi {
        return Ok(plain);
    }
    let middle = curve_derivs_over(wn, Ivl::from(s.mid()), 0, None)?;
    let Some(c) = middle.first().map(|p| [p.x.mid(), p.y.mid(), p.z.mid()]) else {
        return Ok(plain);
    };
    if !c.iter().all(|x| x.is_finite()) {
        return Ok(plain);
    }
    let about = curve_derivs_over_about(wn, s, ld, None, c)?;
    let meet = |a: Ivl, b: Ivl| {
        let m = Ivl::new(a.lo.max(b.lo), a.hi.min(b.hi));
        // (each holds the curve's: they meet, but where either is not finite, or not an
        // interval, the one from the origin stands)
        if a.is_finite() && b.is_finite() && m.lo <= m.hi {
            m
        } else {
            a
        }
    };
    let [cx, cy, cz] = c;
    Ok(plain
        .iter()
        .zip(&about)
        .enumerate()
        .map(|(d, (p, q))| {
            let q = if d == 0 {
                V3 {
                    x: q.x + Ivl::from(cx),
                    y: q.y + Ivl::from(cy),
                    z: q.z + Ivl::from(cz),
                }
            } else {
                *q
            };
            V3 {
                x: meet(p.x, q.x),
                y: meet(p.y, q.y),
                z: meet(p.z, q.z),
            }
        })
        .collect())
}

/// The curve, the trim and the reparametrisation [`trim_image_gap_bound`] compares, with
/// the knots each may have a corner at ([`kinks`]) and those each may jump at ([`jumps`]).
struct Sides<'a> {
    curve: &'a NurbsCurve,
    trim: &'a NurbsCurve,
    psi: &'a NurbsCurve,
    curve_kinks: Vec<f64>,
    trim_kinks: Vec<f64>,
    curve_jumps: Vec<f64>,
    trim_jumps: Vec<f64>,
    range: [f64; 2],
}

/// The enclosure of the gap at one trim parameter.
fn reparametrised_endpoint(sides: &Sides<'_>, s: &NetSurface, t: f64) -> Result<Option<f64>> {
    let Some(r) = psi_over(sides.psi, Ivl::from(t), 0, sides.range)? else {
        return Ok(None);
    };
    let Some(&r0) = r.first() else {
        return Ok(None);
    };
    gap_at(sides, s, r0, t)
}

/// The enclosure of the gap at the trim parameter `t`, the curve taken over `at`: the
/// enclosure of `ψ(t)` ([`reparametrised_endpoint`]), or one parameter of the curve alone.
fn gap_at(sides: &Sides<'_>, s: &NetSurface, at: Ivl, t: f64) -> Result<Option<f64>> {
    let c = curve_derivs_over(sides.curve, at, 0, None)?;
    let w = curve_derivs_over(sides.trim, Ivl::from(t), 0, None)?;
    let (Some(c0), Some(_)) = (c.first().copied(), w.first()) else {
        return Ok(None);
    };
    let surf = s.partials(&w, 0, 0)?.0.at(0, 0);
    Ok(norm_upper(minus(c0, surf)))
}

/// Not upstream: how many equal pieces of the range [`gap_shown_past`] looks at the ends of:
/// each end of the bisection's first pieces ([`FIRST_PIECES`]) is one.
const SHOWN_PAST_PIECES: usize = 4 * FIRST_PIECES;

/// Not upstream: how many equal pieces of each knot span of the trim, and of the curve with its
/// knots taken as trim parameters, inside the range [`gap_shown_past`] looks at the ends of
/// besides: a fitted trim's gap swings once or twice a span. Only where the parameters are
/// looked at changes; each one still gives a proved lower bound.
const SHOWN_PAST_SPAN_PIECES: usize = 4;

/// Not upstream: the most parameters [`gap_shown_past`] looks at (the spans' pieces are left
/// out past it).
const SHOWN_PAST_MOST: usize = 4096;

/// Not upstream: whether the gap at one of the parameters looked at, rounded down, and `slack`
/// with it, is past `over`: the ends of [`SHOWN_PAST_PIECES`] equal pieces of the range, then
/// of [`SHOWN_PAST_SPAN_PIECES`] equal pieces of each knot span of the trim and of the curve.
/// Every bound of the gap over the range is then past `over` too. A parameter whose gap is not
/// enclosed, or whose evaluation fails, shows nothing. The kernel's cancel token is polled
/// before each parameter.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn gap_shown_past(
    k: &Kernel,
    sides: &Sides<'_>,
    s: &NetSurface,
    slack: f64,
    over: f64,
) -> Result<bool> {
    let [lo, hi] = sides.range;
    let mut ts: Vec<f64> = (0..=SHOWN_PAST_PIECES)
        .map(|j| {
            if j == SHOWN_PAST_PIECES {
                hi
            } else {
                lo + (hi - lo) * (j as f64) / (SHOWN_PAST_PIECES as f64)
            }
        })
        .collect();
    for knots in [&sides.trim.u, &sides.curve.u] {
        let mut breaks = vec![lo];
        breaks.extend(knots.iter().copied().filter(|&x| lo < x && x < hi));
        breaks.push(hi);
        breaks.dedup();
        if ts.len() + breaks.len() * SHOWN_PAST_SPAN_PIECES > SHOWN_PAST_MOST {
            continue;
        }
        for w in breaks.windows(2) {
            let &[a, b] = w else {
                continue;
            };
            ts.extend(
                (1..SHOWN_PAST_SPAN_PIECES)
                    .map(|j| a + (b - a) * (j as f64) / (SHOWN_PAST_SPAN_PIECES as f64)),
            );
        }
    }
    let at_least = |t: f64| -> Result<Option<f64>> {
        let Some(r) = psi_over(sides.psi, Ivl::from(t), 0, sides.range)? else {
            return Ok(None);
        };
        let Some(&at) = r.first() else {
            return Ok(None);
        };
        let c = curve_derivs_over(sides.curve, at, 0, None)?;
        let w = curve_derivs_over(sides.trim, Ivl::from(t), 0, None)?;
        let (Some(c0), Some(_)) = (c.first().copied(), w.first()) else {
            return Ok(None);
        };
        Ok(norm_lower(minus(c0, s.partials(&w, 0, 0)?.0.at(0, 0))))
    };
    for t in ts {
        k.check_cancelled(OP)?;
        let g = match at_least(t) {
            Ok(g) => g,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => None,
        };
        if g.is_some_and(|g| (Ivl::from(g) + Ivl::from(slack)).lo > over) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// How far the curve `cn` jumps at its knot `y` ([`jumps`]), rounded up: from its points
/// over the last units in the last place before `y`, which are the span's that ends there
/// and hold that span's limit at `y` (an interval that ends on a knot is the span it lies
/// in, [`curve_derivs_over`]), to its point at `y`, the span's that starts there. `None`
/// when it is not enclosed.
fn jump_size(cn: &NurbsCurve, y: f64) -> Result<Option<f64>> {
    step_at_knot(cn, y, 0)
}

/// How far the curve `cn`'s first derivative steps at its knot `y` ([`kinks`]), rounded up:
/// [`jump_size`] of `C'`, the one-sided derivatives taken as that takes the one-sided
/// points. A joint of two spans that is smooth in fact (a curve cut into Bézier pieces)
/// steps by the rounding of its control points only.
fn turn_size(cn: &NurbsCurve, y: f64) -> Result<Option<f64>> {
    step_at_knot(cn, y, 1)
}

/// The size, rounded up, of the step of the curve `cn`'s derivative of order `d` at its
/// knot `y`: from its enclosure over the last units in the last place before `y` (the
/// span's that ends there, which holds that span's limit at `y`) to its value at `y` (the
/// span's that starts there). `None` when it is not enclosed.
fn step_at_knot(cn: &NurbsCurve, y: f64, d: usize) -> Result<Option<f64>> {
    let before = y - (y.abs() * f64::EPSILON).max(f64::MIN_POSITIVE);
    if !(before.is_finite() && before < y) {
        return Ok(None);
    }
    let after = curve_derivs_over(cn, Ivl::from(y), d, None)?;
    let limit = curve_derivs_over(cn, Ivl::new(before, y), d, None)?;
    let (Some(&after), Some(&limit)) = (after.get(d), limit.get(d)) else {
        return Ok(None);
    };
    Ok(norm_upper(minus(after, limit)))
}

/// The times `ψ` may cross one parameter of the curve in the piece `[a, b]`, `p1` its
/// derivative there: once where it does not turn there (the identity, or `ψ'` of one
/// sign), else as often as a polynomial of its degree may on each of its spans the piece
/// meets.
fn crossings(sides: &Sides<'_>, [a, b]: [f64; 2], p1: Ivl) -> usize {
    if is_identity(sides.psi) || p1.lo >= 0.0 || p1.hi <= 0.0 {
        return 1;
    }
    let knots = sides
        .psi
        .u
        .chunk_by(|x, y| x == y)
        .filter(|run| run.first().is_some_and(|&x| a < x && x < b))
        .count();
    sides.psi.p.max(1).saturating_mul(knots + 1)
}

/// The end values and the first-order term of a piece `[a, b]` that `g` jumps in
/// ([`piece_reparametrised`], which has the argument): `ends` and `term` are what the
/// piece's two ends and its slope give, `r0` the range `ψ` sweeps over the piece and `p1`
/// its derivative there. They come back as they are where `g` jumps once at most in the
/// piece. For more, the gap at each jump whose parameter is known joins the end values,
/// and the size of each jump of the curve that `ψ` crosses at a parameter nothing gives
/// joins the term, once more than the times `ψ` may cross it. `None` when one of them is
/// not enclosed.
fn across_jumps(
    sides: &Sides<'_>,
    s: &NetSurface,
    [a, b]: [f64; 2],
    [r0, p1]: [Ivl; 2],
    (mut ends, mut term): (f64, Ivl),
    mut endpoint: impl FnMut(f64) -> Result<Option<f64>>,
) -> Result<Option<(f64, Ivl)>> {
    let identity = is_identity(sides.psi);
    let of_trim: Vec<f64> = sides
        .trim_jumps
        .iter()
        .copied()
        .filter(|&x| a <= x && x <= b)
        .collect();
    let of_curve: Vec<f64> = sides
        .curve_jumps
        .iter()
        .copied()
        .filter(|&y| r0.lo <= y && y <= r0.hi)
        .collect();
    let crossings = crossings(sides, [a, b], p1);
    if of_trim.len() + crossings.saturating_mul(of_curve.len()) < 2 {
        return Ok(Some((ends, term)));
    }
    for &x in of_trim.iter().filter(|&&x| a < x && x < b) {
        let Some(g) = endpoint(x)? else {
            return Ok(None);
        };
        ends = ends.max(g);
    }
    for &y in &of_curve {
        if !identity {
            let Some(size) = jump_size(sides.curve, y)? else {
                return Ok(None);
            };
            term = term + Ivl::from(crossings as f64 + 1.0) * Ivl::from(size);
        } else if y < b {
            let Some(g) = gap_at(sides, s, Ivl::from(y), y)? else {
                return Ok(None);
            };
            ends = ends.max(g);
        }
    }
    Ok(Some((ends, term)))
}

/// A split adds one new endpoint. The original endpoints are also used by its children, and
/// neighbouring pieces share an endpoint. The rounded enclosure depends only on the parameter
/// bits and the geometry and correspondence fixed for this cache.
fn cached_trim_endpoint(
    bounds: &mut BTreeMap<u64, f64>,
    t: f64,
    evaluate: impl FnOnce() -> Result<Option<f64>>,
) -> Result<Option<f64>> {
    match bounds.entry(t.to_bits()) {
        Entry::Occupied(entry) => Ok(Some(*entry.get())),
        Entry::Vacant(entry) => {
            let bound = evaluate()?;
            if let Some(value) = bound {
                entry.insert(value);
            }
            Ok(bound)
        }
    }
}

/// The bound of one piece `[a, b]` of the trim's parameter `s` of `g = C(ψ(s)) - S(W(s))`:
/// `(end values, second-order term)`, with `(C o ψ)' = C'(ψ) ψ'` and
/// `(C o ψ)'' = C''(ψ) ψ'^2 + C'(ψ) ψ''`, `C`'s derivatives enclosed over the range `ψ` sweeps.
/// Where the trim has a knot inside the piece, or `ψ` sweeps over one of the curve's, that it
/// may not be C^1 across, `g` is only Lipschitz there: the term is `h sup |g'|`, with the
/// one-sided derivatives hulled (as for a C^0 knot line of the surface).
///
/// Where `ψ` is the identity ([`is_identity`]: the gap at equal parameters, and the identity
/// tried before a fitted `ψ`), the range it sweeps over the piece is the piece itself, and
/// its derivatives are 1 and 0. They are taken so, not from `ψ`'s evaluation, whose
/// enclosure of the range is a few units in the last place wider at either end: that
/// enclosure ran past a knot the piece ends on, so a piece that ends on a corner of the
/// curve was bounded as one across it, to the first order, and so were the halves of it
/// that end there, at every depth (tangency-labs/solidcraft#25065: a tenth of the pieces
/// of one shell's trim bounds).
///
/// A piece that ends on a corner the curve is continuous at (a knot of multiplicity its
/// degree) has none inside it, and the second-order term holds for it. The term bounds
/// `|g - ℓ|` (`ℓ` the chord of the end values) by `h² / 8 sup |g''|` where `g` is C^1 on
/// the closed piece and `g''` is bounded on the open parts between its knots, and both are
/// asked of `g` on `[a, b]` alone. There the curve is, up to the corner and at it, the
/// polynomial of the span that ends on it, and its derivatives at the corner are that
/// span's, the one-sided ones. They are the ones enclosed: [`curve_derivs_over`] over an
/// interval that ends on a knot takes the span the interval lies in and not the next one's
/// end point, and over one that starts on a knot the span that starts there. (The trim's
/// side is taken so too, and so are [`certified_gap`]'s pieces, which are cut at the
/// corners.)
///
/// A knot the curve or the trim may jump at (of multiplicity above its degree, [`jumps`])
/// is no such corner. The value at it is the span's that starts there, so a piece that
/// ends on it has there an end value of the far side: the chord of its end values says
/// nothing of the piece, and the second-order term proves nothing. (A trim that covers
/// less of the way than its curve up to such a knot and jumps to its place at it has no
/// gap at the knot and none in its second derivative.) Such a knot counts on a piece's end
/// as it does inside it, for the trim and, under either `ψ`, for the curve, and the piece
/// takes the first-order term, which holds for one such knot: each side of the jump is
/// reached from the piece's end on that side, `|g(s)| <= |g(end)| + h sup |g'|`.
///
/// More than one jump in a piece leaves a stretch between two of them that neither end of
/// the piece reaches: `g` is continuous along a stretch, with the slope enclosed, and not
/// across a jump. (A trim that jumps away from its curve and back inside one piece has no
/// gap at either end of it and no slope.) [`across_jumps`] counts the jumps in the piece,
/// the trim's in it and the curve's in the range `ψ` sweeps, each of the curve's as often
/// as `ψ` may cross it there: once under the identity and where `ψ'` keeps one sign over
/// the piece, and else at most `ψ`'s degree times on each of its spans the piece meets.
/// For two or more:
///
/// - A jump at a known parameter starts a stretch with the value `g` has at it, the far
///   side's, so that value joins the end values and each stretch is reached from its own
///   start, the piece's or such a jump: `|g(s)| <= |g(start)| + h sup |g'|`. The trim's
///   jumps are at their knots, and `endpoint` there takes the trim at the knot itself.
///   Under the identity the curve's are at theirs, and the curve is taken at the knot
///   alone ([`gap_at`]): `endpoint`'s enclosure of `ψ` at it is a few units in the last
///   place wide and may end on the knot, which is the span before the jump. A jump of the
///   curve on the piece's end `b` starts no stretch of this piece but the next one's
///   first (at the range's end the curve is the one before the jump, as `ψ`'s clamped
///   enclosure has it). These are values of `g`, as the two ends' are.
/// - Under a fitted `ψ` nothing gives the parameter where it crosses a jump of the curve.
///   `g` changes there by the curve's jump ([`jump_size`]) and by nothing else, so from
///   the last known start before `s` the bound above holds with the sizes of the curve's
///   jumps crossed between the two added, each as often as `ψ` may cross it; and once
///   more, for a start that `ψ` takes to such a knot exactly, where its enclosure may end
///   on the knot and give the curve's point before the jump. That sum joins the term and
///   not the end values: it is no value of `g`, and it holds the piece open until a cut
///   parts the jumps, where the bound is the one of a single jump again.
///
/// A fitted `ψ` has no such range: its control values are rounded, it takes a corner's
/// parameter at no piece's end, and only its enclosure says what the piece sweeps. A corner
/// inside the enclosure, were it only by the enclosure's rounding, is taken as crossed: the
/// first-order term holds either way.
///
/// The first-order term falls only with the piece's length, so a piece across a corner of
/// the curve is cut until that term closes it, and so is each half that still holds the
/// corner. Where the corner is a joint that is smooth in fact, the second-order term with
/// the joint's own step added ([`across_joints`]) is far smaller. It is tried where the
/// first-order bound is above `enough`, the bound the caller needs, and taken only where it
/// is at most `enough`: a piece then closes where it would have been cut, with a bound the
/// caller accepts as it is, and every other piece is bounded as before.
fn piece_reparametrised(
    sides: &Sides<'_>,
    s: &NetSurface,
    a: f64,
    b: f64,
    centre: bool,
    endpoint: impl FnMut(f64) -> Result<Option<f64>>,
) -> Result<Option<PieceBound>> {
    piece_reparametrised_within(sides, s, a, b, centre, f64::NEG_INFINITY, endpoint)
}

/// [`piece_reparametrised`] for a caller that needs a bound of at most `enough`
/// ([`bisect_core`] closes such a piece as it stands).
fn piece_reparametrised_within(
    sides: &Sides<'_>,
    s: &NetSurface,
    a: f64,
    b: f64,
    centre: bool,
    enough: f64,
    mut endpoint: impl FnMut(f64) -> Result<Option<f64>>,
) -> Result<Option<PieceBound>> {
    let Sides {
        curve: cn,
        trim: wn,
        psi,
        range,
        ..
    } = *sides;
    let mut ends = 0.0_f64;
    for t in [a, b] {
        let Some(g) = endpoint(t)? else {
            return Ok(None);
        };
        ends = ends.max(g);
    }
    let span = Ivl::new(a, b);
    // (`ψ`'s range and first two derivatives over the piece)
    let (r0, p1, p2) = if is_identity(psi) {
        (span, Ivl::from(1.0), Ivl::from(0.0))
    } else {
        let Some(r) = psi_over(psi, span, 2, range)? else {
            return Ok(None);
        };
        let (Some(&r0), Some(&p1), Some(&p2)) = (r.first(), r.get(1), r.get(2)) else {
            return Ok(None);
        };
        (r0, p1, p2)
    };
    let cd = if centre {
        curve_derivs_for_gap(cn, r0, 2)?
    } else {
        curve_derivs_over(cn, r0, 2, None)?
    };
    let wd = uv_derivs_over(wn, span, 2)?;
    let (Some(c1), Some(c2), Some(w1)) = (cd.get(1), cd.get(2), wd.get(1)) else {
        return Ok(None);
    };
    let cp = scaled(*c1, p1);
    let h = Ivl::from(b) - Ivl::from(a);
    let surf_centre = centre && s.far_from_origin;
    let corner = sides.trim_kinks.iter().any(|&x| a < x && x < b)
        || sides.curve_kinks.iter().any(|&x| r0.lo < x && x < r0.hi)
        || sides.trim_jumps.iter().any(|&x| a <= x && x <= b)
        || sides.curve_jumps.iter().any(|&x| r0.lo <= x && x <= r0.hi);
    if corner {
        let (p, slack) = s.partials_with(&wd, 1, 0, surf_centre)?;
        let sw = plus(scaled(p.at(1, 0), w1.x), scaled(p.at(0, 1), w1.y));
        let Some(m) = norm_upper(minus(cp, sw)) else {
            return Ok(None);
        };
        let first_order = (ends, h * Ivl::from(m));
        let Some((first_ends, term)) =
            across_jumps(sides, s, [a, b], [r0, p1], first_order, endpoint)?
        else {
            return Ok(None);
        };
        let first = PieceBound::with(first_ends, term, slack);
        let within = |p: &PieceBound| (Ivl::from(p.ends) + Ivl::from(p.with_slack)).hi <= enough;
        if ends <= enough && !first.as_ref().is_some_and(within) {
            let cpp = plus(scaled(*c2, p1 * p1), scaled(*c1, p2));
            let second = across_joints(sides, s, [a, b], [r0, p1], &wd, cpp, surf_centre)?;
            let second = second.and_then(|(term, slack)| PieceBound::with(ends, term, slack));
            if second.as_ref().is_some_and(within) {
                return Ok(second);
            }
        }
        return Ok(first);
    }
    let cpp = plus(scaled(*c2, p1 * p1), scaled(*c1, p2));
    let term = second_term(s, &wd, cp, cpp, h, surf_centre)?;
    Ok(term.and_then(|(term, slack)| PieceBound::with(ends, term, slack)))
}

/// The second-order term, with the surface's slack, of a piece `[a, b]` that holds corners
/// of the curve and no other ([`piece_reparametrised`]): `h² / 8 sup |g''| + h / 4 Σ |e_i|`,
/// the `e_i` the steps of `g'` at the corners. `r0` is the range `ψ` sweeps over the piece
/// and `p1` its derivative there, `wd` the trim's derivatives, `cpp` the second of `C o ψ`
/// with `C`'s hulled over the spans `r0` meets. `None` where the piece has a
/// corner of the trim, a jump of either, or a knot line the surface is not C¹ across, or
/// the term is not enclosed.
///
/// `g` is continuous on the piece, and C¹ apart from the parameters `s_i` where `ψ` crosses
/// a corner `y` of the curve: the trim has no corner inside the piece, `ψ` has none at all
/// ([`bound_trim_pair`] refuses one that has), the surface is C¹ over the trim's box, and
/// the curve is continuous at a corner. Between those parameters `g'` is Lipschitz with
/// `g''` in the enclosure `cpp - (S o W)''` where it exists (the spans' second derivatives
/// hulled, as the second-order term has them). With `ℓ` the chord of the end values,
/// `d = g - ℓ` vanishes at both ends, has `d'' = g''`, and `d'` steps by `e_i` at `s_i`, so
///
/// `d(t) = -∫ G(t, s) g''(s) ds - Σ G(t, s_i) e_i`,
///
/// with `G(t, s) = (min(t, s) - a)(b - max(t, s)) / h` the Green's function of `-d''` with
/// zero ends: `0 <= G <= h / 4` and `∫ G(t, s) ds = (t - a)(b - t) / 2 <= h² / 8`. Hence
/// `|g| <= |ℓ| + h² / 8 sup |g''| + h / 4 Σ |e_i|`, and `|ℓ|` is at most the larger end
/// value.
///
/// At `s_i` the step is `e_i = (C'(y+) - C'(y-)) ψ'(s_i)`: `S o W` and `ψ` are C¹ there.
/// Its size is at most the curve's own step ([`turn_size`]) times the largest `|ψ'|` over
/// the piece. Each corner in `r0` is counted as often as `ψ` may cross it
/// ([`crossings`]); where `ψ` only touches it, or stays on it, `ψ' = 0` there and `g'` does
/// not step. A corner that is in `r0` by the enclosure's rounding alone is counted too,
/// which only adds to the bound.
fn across_joints(
    sides: &Sides<'_>,
    s: &NetSurface,
    [a, b]: [f64; 2],
    [r0, p1]: [Ivl; 2],
    wd: &[V3<Ivl>],
    cpp: V3<Ivl>,
    centre: bool,
) -> Result<Option<(Ivl, f64)>> {
    if sides.trim_kinks.iter().any(|&x| a < x && x < b)
        || sides.trim_jumps.iter().any(|&x| a <= x && x <= b)
        || sides.curve_jumps.iter().any(|&y| r0.lo <= y && y <= r0.hi)
    {
        return Ok(None);
    }
    let mut steps = Ivl::from(0.0);
    for &y in sides
        .curve_kinks
        .iter()
        .filter(|&&y| r0.lo < y && y < r0.hi)
    {
        let Some(size) = turn_size(sides.curve, y)? else {
            return Ok(None);
        };
        steps = steps + Ivl::from(size);
    }
    let speed = p1.lo.abs().max(p1.hi.abs());
    let times = crossings(sides, [a, b], p1) as f64;
    let h = Ivl::from(b) - Ivl::from(a);
    let partials = match s.partials_with(wd, 2, 1, centre) {
        Ok(p) => p,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    let Some((second, slack)) = second_order_term(partials, wd, cpp, h) else {
        return Ok(None);
    };
    let joints = h * Ivl::from(0.25) * Ivl::from(times) * Ivl::from(speed) * steps;
    Ok(Some((second + joints, slack)))
}

/// `h² / 8 sup |c2 - (S o W)''|` with the surface's slack, where the surface is C¹ across
/// every knot line the trim's box crosses and `p` are its partials there:
/// `(S o W)'' = S_uu u'^2 + 2 S_uv u'v' + S_vv v'^2 + S_u u'' + S_v v''`. `None` when it is
/// not enclosed.
fn second_order_term(
    (p, slack): (Partials<Ivl>, f64),
    wd: &[V3<Ivl>],
    c2: V3<Ivl>,
    h: Ivl,
) -> Option<(Ivl, f64)> {
    let (w1, w2) = (wd.get(1)?, wd.get(2)?);
    let (u1, v1) = (w1.x, w1.y);
    let (u2, v2) = (w2.x, w2.y);
    let mut swpp = scaled(p.at(2, 0), u1 * u1);
    swpp = plus(swpp, scaled(p.at(1, 1), Ivl::from(2.0) * u1 * v1));
    swpp = plus(swpp, scaled(p.at(0, 2), v1 * v1));
    swpp = plus(swpp, scaled(p.at(1, 0), u2));
    swpp = plus(swpp, scaled(p.at(0, 1), v2));
    norm_upper(minus(c2, swpp)).map(|m| (h * h * Ivl::from(m) * Ivl::from(0.125), slack))
}

/// The second-order term of a piece of length `h` of `g = C~ - S(W)`, where `wd` are `W`'s
/// derivatives over the piece and `c1`, `c2` the first two derivatives of the curve side `C~`
/// there: `h^2 / 8 * sup |g''|`, or `h * sup |g'|` across a knot line the surface is only C^0
/// across (or, where that is smaller, the second order on one side's polynomial continued
/// over the box's sliver past the line, [`NetSurface::partials_along_line`]), enclosed; and
/// apart from it the surface's slack past its net (the box's overshoot past the net's end
/// times the first partials, [`NetSurface::partials`]). `None` when it is not enclosed.
fn second_term(
    s: &NetSurface,
    wd: &[V3<Ivl>],
    c1: V3<Ivl>,
    c2: V3<Ivl>,
    h: Ivl,
    centre: bool,
) -> Result<Option<(Ivl, f64)>> {
    let (Some(w1), Some(_)) = (wd.get(1), wd.get(2)) else {
        return Ok(None);
    };
    let (u1, v1) = (w1.x, w1.y);
    // The second order, where the surface is C^1 across every knot line the box crosses
    let second_order = |p: (Partials<Ivl>, f64)| second_order_term(p, wd, c2, h);
    let term = match s.partials_with(wd, 2, 1, centre) {
        Ok(p) => {
            let Some(term) = second_order(p) else {
                return Ok(None);
            };
            term
        }
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        // a knot line the surface is only C^0 across (a patch corner the curve ends on):
        // g is Lipschitz there, |g(t) - g(a)| <= h sup |g'| with the one-sided partials hulled
        Err(_) => {
            let (p, slack) = s.partials_with(wd, 1, 0, centre)?;
            let sw = plus(scaled(p.at(1, 0), u1), scaled(p.at(0, 1), v1));
            let Some(m) = norm_upper(minus(c1, sw)) else {
                return Ok(None);
            };
            let lipschitz = h * Ivl::from(m);
            // A trim along the line crosses it by a sliver in every piece, and the hull of
            // the two sides' partials is as wide as the piece is long, so that term falls
            // only with the square of the piece's length, at the size of the curve's own
            // second derivative. On the other side's polynomial continued over the sliver
            // the piece is C^2 (`NetSurface::partials_along_line`). Both bounds hold, and
            // the smaller is taken. The slack reported stays the Lipschitz bound's (the
            // box's overshoot past the net's end, which `PieceBound::closes` reads as what
            // a cut may leave as it is); what the bound along the line has above it, the
            // sliver's, is counted in the term. So a piece's term is never larger than
            // before and its slack is the same: a piece closes by the rule it closed by
            // before, or earlier.
            let along = match s.partials_along_line(wd, centre) {
                Ok(p) => second_order(p).map(|(term, along_slack)| {
                    term + Ivl::from((Ivl::from(along_slack) - Ivl::from(slack)).hi.max(0.0))
                }),
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Err(_) => None,
            };
            match along {
                Some(along) if along.hi < lipschitz.hi => (along, slack),
                _ => (lipschitz, slack),
            }
        }
    };
    Ok(Some(term))
}

/// A proved upper bound on the distance from the curve `curve` to the surface `surface`
/// over its parameters `[lo, hi]` (within its domain), where `uv` is a B-spline of parameters `(u, v, 0)` (the correspondence
/// `W`, on the curve's own parameter). A piece closes once its second term is at most a
/// thousandth of its end values or `floor` (the caller's scale: a hundredth of the gap it
/// expects, below which an excess in the bound changes nothing; a nearest point is found only
/// to some 1e-8 of a parameter, which the bound carries as well). A piece that cannot be cut
/// further is bounded as it stands, so the result is a bound however the pieces ended; `None`
/// when some piece has no bound at all.
///
/// The first pieces are also cut at every [`kinks`] of `C` and of `W` inside `[lo, hi]`:
/// the second-order term bounds `|g − ℓ|` (`ℓ` the chord of the end values) by `h² / 8 sup
/// |g''|` only where `g` is C¹, and the spans' second derivatives, hulled over a piece,
/// know nothing of a jump in the first (a corner of `C` between two pieces' ends would be
/// missed). No piece then has a corner of either inside it: it ends on the corner instead.
///
/// # Errors
///
/// Cancellation (polled at every piece), and the unported statuses of the evaluations.
fn certified_gap(
    k: &Kernel,
    curve: &BSplineCurve,
    uv: &BSplineCurve,
    surface: &NetSurface,
    range: [f64; 2],
    first_pieces: usize,
    floor: f64,
) -> Result<Option<f64>> {
    certified_gap_within(
        k,
        curve,
        uv,
        surface,
        range,
        first_pieces,
        floor,
        f64::NEG_INFINITY,
        None,
    )
}

/// [`certified_gap`] for a caller that only needs the bound where it is above `enough`: a piece
/// whose bound is at most `enough` closes as it stands ([`bisect`]), so the bound is `None`
/// where [`certified_gap`]'s is (but for the pieces it did not cut), at most `enough` where
/// every piece's is, and otherwise the bound of the pieces as they closed. An `enough` of
/// `f64::NEG_INFINITY` is [`certified_gap`].
///
/// With `unbounded`, the flag is set when some piece the bisection evaluated had no bound (and
/// was cut further): the caller can tell a bound from pieces that all had one.
#[allow(clippy::too_many_arguments)]
fn certified_gap_within(
    k: &Kernel,
    curve: &BSplineCurve,
    uv: &BSplineCurve,
    surface: &NetSurface,
    [lo, hi]: [f64; 2],
    first_pieces: usize,
    floor: f64,
    enough: f64,
    unbounded: Option<&Cell<bool>>,
) -> Result<Option<f64>> {
    let (Ok(cn), Ok(wn)) = (NurbsCurve::of(curve), NurbsCurve::of(uv)) else {
        return Ok(None);
    };
    let (Some(&d0), Some(&d1)) = (cn.u.get(cn.p), cn.u.get(cn.n)) else {
        return Ok(None);
    };
    if !(lo.is_finite() && hi.is_finite() && d0 <= lo && lo < hi && hi <= d1) {
        return Ok(None);
    }
    let mut corners = kinks(&cn, lo, hi);
    corners.extend(kinks(&wn, lo, hi));
    corners.sort_by(f64::total_cmp);
    corners.dedup();
    // (the end value at a parameter, which the pieces on either side of it both evaluate)
    let mut ends: std::collections::HashMap<u64, Option<f64>> = std::collections::HashMap::new();
    bisect(
        [lo, hi],
        first_pieces,
        &corners,
        CLOSE_RELATIVE,
        floor,
        [enough, f64::INFINITY],
        None,
        |a, b| {
            k.check_cancelled(OP)?;
            let bound = piece_with_ends(&cn, &wn, surface, a, b, &mut ends);
            if let Some(flag) = unbounded {
                if !matches!(bound, Ok(Some(_))) {
                    flag.set(true);
                }
            }
            bound
        },
    )
}

/// The bisection of `[lo, hi]` that bounds a gap `max |g|` from `piece`'s [`PieceBound`] of
/// each piece (the piece's bound its end values plus its second term with the slack): a piece
/// closes as [`PieceBound::closes`] says (its second term small against its end values or
/// `floor`, and its slack too unless the cut that made it no longer shrank it), and one that
/// cannot be cut further is bounded as it stands. `None` when some piece has no bound at all. Once a closed piece's bound is above
/// `over`, so is the whole bound, and the bisection stops there with an infinite bound (an
/// `over` of `f64::INFINITY` never stops it): the pieces before it are cut exactly as without
/// it, so the comparison of the bound with `over` is the same.
///
/// A piece whose bound is at most `enough` closes as it stands (an `enough` of
/// `f64::NEG_INFINITY` never closes one): for a caller that only asks whether the bound is at
/// most `enough`, the pieces cut further would only tighten what already answers it.
///
/// The first pieces are also cut at every point of `corners` (sorted, distinct) inside
/// `(lo, hi)`, so no first piece has one inside it ([`certified_gap`] passes the curves'
/// [`kinks`]).
///
/// `budget` is the most pieces the bisection may make while it may still show the bound at most
/// `enough`, [`MAX_PIECES`] when `None`. Without one a piece left open when the pieces run out
/// is bounded as it stands, as one cut to the deepest; with one, the gap is then not enclosed
/// (`None`): a caller that only acts on a bound at most a few times its tolerance can afford
/// neither the whole budget nor the looser bound for a gap just within `enough`, which only
/// fine pieces close below it.
///
/// With a budget, the pieces already proved are not cut further. Every end value a piece
/// evaluates is part of the bound of a piece that closes, and no cut lowers it (a cut piece's
/// halves evaluate the same ends), so the bound is at least the largest end value `seen` so far:
/// - a piece whose bound is at most `seen` closes as it stands, since cutting it cannot lower
///   the bound, and closing it keeps the bound's value;
/// - once `seen` is above `over`, so is the bound: it is infinite at once;
/// - once `seen` is above `enough`, the bound is not at most `enough` whatever the cuts, and
///   the pieces still open bound a gap the caller acts on: they get the whole [`MAX_PIECES`],
///   not the budget, which only stops the search for a bound at most `enough`. The pieces the
///   budget stopped before (whatever the order the pieces were reached in) are set aside, and
///   cut on once the other pieces are done if `seen` is then above `enough`; if it is not,
///   the gap is not enclosed.
fn bisect(
    range: [f64; 2],
    first_pieces: usize,
    corners: &[f64],
    relative: f64,
    floor: f64,
    limits: [f64; 2],
    budget: Option<usize>,
    piece: impl FnMut(f64, f64) -> Result<Option<PieceBound>>,
) -> Result<Option<f64>> {
    bisect_with_ends(
        range,
        first_pieces,
        corners,
        relative,
        floor,
        limits,
        budget,
        piece,
        None,
    )
}

/// Outcome of [`bisect_core`], distinguishing a budget-stopped run whose evaluated endpoints
/// stayed within `enough` from an unenclosed gap or one proved past `over`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BisectOutcome {
    /// A proved finite bound at most `over`.
    Proved(f64),
    /// Proved to exceed `over`.
    ExceedsOver,
    /// Stopped by the piece `budget` while every evaluated endpoint stayed at most `enough`.
    BudgetStopped,
    /// Not enclosed (not due to the piece `budget`).
    Unproved,
}

/// Not upstream (#19889): [`bisect`], with `ends` (where given) the end value at a parameter
/// that `piece` takes as the end value there: `Some(g)` where `piece` evaluates `g` there
/// (its piece's end values are then the largest of its two and `0`), `None` (or an error
/// other than a cancellation) where it bounds no piece ending there.
///
/// With `ends`, a budget, `over` infinite and `enough` at least `0`, the bisection stops at
/// once with no bound (`None`) where [`bisect`] is sure to: once the budget stops a piece
/// while the bound may still be at most `enough`, no piece is cut further until the largest
/// end value `seen` is above `enough` (each piece still on the stack is bounded or set aside
/// as it stands); where no end value of those pieces is above `enough`, `seen` stays at most
/// `enough`, the pieces set aside stay so, and the gap is not enclosed whatever the pieces'
/// bounds (`over` infinite: no bound stops it first). Only the end values are evaluated for
/// that, not the pieces' second terms: a trim the budget stops on pieces cut at every knot of
/// its reparametrisation (thousands of first pieces) evaluates one piece, not all (the
/// `crashes/2992` union bounds 510 such cut passes, 666k pieces, 50 s of its 58 s). Where an
/// end value is above `enough`, the bisection goes on as [`bisect`]'s.
///
/// # Errors
///
/// Those of `piece`, and a cancellation from `ends`.
fn bisect_with_ends(
    range: [f64; 2],
    first_pieces: usize,
    corners: &[f64],
    relative: f64,
    floor: f64,
    limits: [f64; 2],
    budget: Option<usize>,
    piece: impl FnMut(f64, f64) -> Result<Option<PieceBound>>,
    ends: Option<&mut dyn FnMut(f64) -> Result<Option<f64>>>,
) -> Result<Option<f64>> {
    let (outcome, _) = bisect_core(
        range,
        first_pieces,
        corners,
        relative,
        floor,
        limits,
        budget,
        false,
        false,
        piece,
        ends,
    )?;
    Ok(match outcome {
        BisectOutcome::Proved(bound) => Some(bound),
        BisectOutcome::ExceedsOver => Some(f64::INFINITY),
        BisectOutcome::BudgetStopped | BisectOutcome::Unproved => None,
    })
}

/// [`bisect_with_ends`], with `collapse_unproved` allowing the endpoint look-ahead
/// ([`look_ends`]) even when `over` is finite: a caller that only needs to distinguish
/// `Proved`, `ExceedsOver`, and `BudgetStopped`/`Unproved` does not need to evaluate second
/// partials on every remaining piece once the budget has parked a piece and no remaining
/// endpoint exceeds `enough`. Returns the outcome together with the number of pieces popped.
///
/// With `leap`, a piece that does not close is cut into as many as [`LEAP_LEVELS`] levels of
/// halves at once, as many as its second term says it needs: the term of a piece whose
/// second derivative is enclosed over the piece falls about with the cube of its length (the
/// square of the length times the enclosure's width, which grows with the length), so the
/// halves `j` levels down have a term about `8^-j` of it, and the levels between are not
/// bounded. Where that guess is short, the halves are cut on as without it. The halves are
/// the ones the bisection would reach, so their end values are the same numbers; the bound,
/// the largest over other pieces, is a bound all the same but not the same number: only for a
/// caller that takes every bound at most `enough` alike.
#[allow(clippy::too_many_arguments)]
fn bisect_core(
    range: [f64; 2],
    first_pieces: usize,
    corners: &[f64],
    relative: f64,
    floor: f64,
    limits: [f64; 2],
    budget: Option<usize>,
    collapse_unproved: bool,
    leap: bool,
    piece: impl FnMut(f64, f64) -> Result<Option<PieceBound>>,
    ends: Option<&mut dyn FnMut(f64) -> Result<Option<f64>>>,
) -> Result<(BisectOutcome, u64)> {
    bisect_core_with(
        range,
        first_pieces,
        corners,
        relative,
        floor,
        limits,
        budget,
        collapse_unproved,
        leap,
        piece,
        ends,
        None,
    )
}

/// [`bisect_core`], with `ahead` (where given) working pieces out on worker threads before
/// the bisection reaches them ([`Ahead`]): the bisection takes each piece's bound from there
/// where it was worked out, and is otherwise [`bisect_core`]'s, step for step.
#[allow(clippy::too_many_arguments)]
fn bisect_core_with(
    [lo, hi]: [f64; 2],
    first_pieces: usize,
    corners: &[f64],
    relative: f64,
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
    collapse_unproved: bool,
    leap: bool,
    mut piece: impl FnMut(f64, f64) -> Result<Option<PieceBound>>,
    mut ends: Option<&mut dyn FnMut(f64) -> Result<Option<f64>>>,
    mut ahead: Option<&mut Ahead<'_>>,
) -> Result<(BisectOutcome, u64)> {
    if !(lo.is_finite() && hi.is_finite() && lo < hi) || first_pieces == 0 {
        return Ok((BisectOutcome::Unproved, 0));
    }
    let f = |j: usize| {
        if j == first_pieces {
            hi
        } else {
            lo + (hi - lo) * (j as f64) / (first_pieces as f64)
        }
    };
    // (each piece with its parent's slack, infinite for a first piece)
    let mut stack: Vec<(f64, f64, u32, f64)> = Vec::new();
    for i in 0..first_pieces {
        let (mut a, b) = (f(i), f(i + 1));
        let start = a;
        for &x in corners.iter().filter(|&&x| start < x && x < b) {
            stack.push((a, x, 0, f64::INFINITY));
            a = x;
        }
        stack.push((a, b, 0, f64::INFINITY));
    }
    stack.reverse();
    let mut worst = 0.0_f64;
    let mut made = stack.len();
    let mut evaluated = 0_u64;
    // (the largest end value evaluated, with a budget: the bound is at least it)
    let mut seen = f64::NEG_INFINITY;
    // (the open pieces the budget stopped, in the order they were reached)
    let mut parked: Vec<(f64, f64, u32, f64)> = Vec::new();
    // (whether the end values of the pieces left were looked at, once the budget first stopped
    // a piece: [`bisect_with_ends`])
    let mut ends_looked = ends.is_none()
        || (!collapse_unproved && over != f64::INFINITY)
        || enough.is_nan()
        || enough < 0.0;
    loop {
        while let Some((a, b, depth, parent)) = stack.pop() {
            evaluated = evaluated.saturating_add(1);
            let mid = 0.5 * (a + b);
            let bottom = depth >= MAX_DEPTH || !(a < mid && mid < b);
            // (the budget holds while the bound may still be at most `enough`; a piece that
            // cannot be cut further is bounded as it is: the bound holds whether or not the
            // second term has shrunk, closing only makes it tight)
            let out_of = |seen: f64| {
                let capped = budget.filter(|_| seen <= enough);
                (capped.is_some(), made + 2 > capped.unwrap_or(MAX_PIECES))
            };
            let mut slack = f64::INFINITY;
            let mut levels = 1_u32;
            let got = match ahead.as_deref_mut() {
                Some(ahead) => ahead.take(a, b, depth, &stack, &mut piece),
                None => piece(a, b),
            };
            match got {
                Ok(Some(p)) => {
                    let bound = (Ivl::from(p.ends) + Ivl::from(p.with_slack)).hi;
                    if p.ends > over {
                        return Ok((BisectOutcome::ExceedsOver, evaluated));
                    }
                    if budget.is_some() {
                        seen = seen.max(p.ends);
                    }
                    let (capped, out_of_pieces) = out_of(seen);
                    let proved = budget.is_some() && bound <= seen;
                    let closed = bound <= enough || proved || p.closes(parent, relative, floor);
                    // (an open piece the budget stopped is not bounded as it stands)
                    if !closed && capped && out_of_pieces {
                        parked.push((a, b, depth, parent));
                        if !ends_looked {
                            ends_looked = true;
                            if let Some(end) = ends.as_mut() {
                                match look_ends(&stack, &mut **end, enough, over)? {
                                    EndsLook::AllWithin => {
                                        return Ok((BisectOutcome::BudgetStopped, evaluated));
                                    }
                                    EndsLook::ExceedsOver => {
                                        return Ok((BisectOutcome::ExceedsOver, evaluated));
                                    }
                                    EndsLook::ExceedsEnough => {}
                                }
                            }
                        }
                        continue;
                    }
                    if bottom || out_of_pieces || closed {
                        if bound > over {
                            return Ok((BisectOutcome::ExceedsOver, evaluated));
                        }
                        worst = worst.max(bound);
                        continue;
                    }
                    slack = p.slack;
                    if leap {
                        levels = leap_levels(p.term, enough - p.ends - p.slack);
                    }
                }
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                // a box past the net, on a knot line of too low a continuity: a smaller piece
                // may clear it; at the bottom the gap is not enclosed
                Ok(None) | Err(_) => {
                    let (capped, out_of_pieces) = out_of(seen);
                    if capped && out_of_pieces {
                        parked.push((a, b, depth, parent));
                        if !ends_looked {
                            ends_looked = true;
                            if let Some(end) = ends.as_mut() {
                                match look_ends(&stack, &mut **end, enough, over)? {
                                    EndsLook::AllWithin => {
                                        return Ok((BisectOutcome::BudgetStopped, evaluated));
                                    }
                                    EndsLook::ExceedsOver => {
                                        return Ok((BisectOutcome::ExceedsOver, evaluated));
                                    }
                                    EndsLook::ExceedsEnough => {}
                                }
                            }
                        }
                        continue;
                    }
                    if bottom || out_of_pieces {
                        return Ok((BisectOutcome::Unproved, evaluated));
                    }
                }
            }
            // (a leap: halves `levels` down at once, while the depth, the budget and the
            // halving allow; one level as before otherwise)
            if levels > 1 {
                let cap = budget
                    .filter(|_| seen <= enough)
                    .unwrap_or(MAX_PIECES)
                    .min(MAX_PIECES);
                let mut halves = vec![(a, mid), (mid, b)];
                let mut down = 1_u32;
                while down < levels && depth + down < MAX_DEPTH && made + 2 * halves.len() <= cap {
                    let mut next = Vec::new();
                    for &(x, y) in &halves {
                        let m = 0.5 * (x + y);
                        if !(x < m && m < y) {
                            break;
                        }
                        next.push((x, m));
                        next.push((m, y));
                    }
                    if next.len() != 2 * halves.len() {
                        break;
                    }
                    halves = next;
                    down += 1;
                }
                made += halves.len();
                for &(x, y) in halves.iter().rev() {
                    stack.push((x, y, depth + down, slack));
                }
                continue;
            }
            made += 2;
            stack.push((mid, b, depth + 1, slack));
            stack.push((a, mid, depth + 1, slack));
        }
        // (a gap the budget stopped while it may still be at most `enough` is not enclosed;
        // past `enough`, the stopped pieces are cut on without it)
        if parked.is_empty() {
            break;
        }
        if seen <= enough {
            return Ok((BisectOutcome::BudgetStopped, evaluated));
        }
        parked.reverse();
        stack.append(&mut parked);
    }
    let outcome = if worst.is_finite() {
        BisectOutcome::Proved(worst)
    } else {
        BisectOutcome::Unproved
    };
    Ok((outcome, evaluated))
}

/// Not upstream: the pieces [`bisect_core_with`] reaches next, worked out ahead on worker
/// threads beside each other ([`crate::beside::work_beside`]). A piece's bound is a function
/// of its two ends alone (its end values and its second term, from the pair's data), so the
/// bound a worker works out is the one the bisection would work out itself, bit for bit: the
/// bisection takes it in its own order, decides every cut, close, park and stop as before,
/// and counts the piece as before. Pieces worked out ahead that the bisection never reaches
/// (it stops early, or a piece closes whose halves were worked out) are dropped.
///
/// The pieces worked out together are the one the bisection needs now, those next on its
/// stack not yet worked out, and, while that is fewer than [`ahead_least`], the halves of
/// those (the pieces it reaches next where they do not close). Halves are only a guess: they
/// are added while at least a third of those worked out so far were taken, as a bisection
/// that closes most of its pieces would only wait for halves it throws away. The first
/// [`AHEAD_AFTER`] pieces are worked out one after another: most bisections end within them,
/// and there handing pieces to the workers costs more than it saves.
pub(crate) struct Ahead<'a> {
    k: &'a Kernel,
    /// A piece's bound on a worker's kernel (the cancel poll included); `None` where the
    /// worker could not work it out (the bisection then works it out itself).
    piece: &'a AheadPiece<'a>,
    /// Made ready before the workers start (their copies of the net).
    prime: &'a dyn Fn(),
    /// Bounds worked out ahead, by the piece's ends' bits, with the work each counted.
    #[allow(clippy::type_complexity)]
    ready: std::collections::HashMap<
        (u64, u64),
        (Option<Result<Option<PieceBound>>>, crate::kernel::Counted),
    >,
    /// Whether pieces are worked out ahead: `None` while the first pieces are worked out
    /// one after another ([`Ahead::serial`] of them so far).
    on: Option<bool>,
    /// The pieces worked out one after another before `on` is decided.
    serial: usize,
    /// The halves worked out ahead (by their ends' bits) that the bisection has not taken
    /// yet, and how many halves were worked out ahead and taken so far.
    guessed: std::collections::HashSet<(u64, u64)>,
    guesses: usize,
    guessed_taken: usize,
}

/// [`Ahead`]'s bound of a piece on a worker's kernel.
type AheadPiece<'p> = dyn Fn(&Kernel, f64, f64) -> Option<Result<Option<PieceBound>>> + Sync + 'p;

/// The fewest pieces [`Ahead`] works out together where the stack holds fewer (halves added):
/// one piece for each of the side-by-side workers, so a batch is one round of them
/// ([`crate::beside::one_round`]), at most [`AHEAD_MOST`].
fn ahead_least() -> usize {
    crate::beside::one_round().min(AHEAD_MOST)
}

/// The most pieces [`Ahead`] works out together.
const AHEAD_MOST: usize = 64;

/// The pieces a bisection works out one after another before [`Ahead`] works pieces out
/// beside it.
const AHEAD_AFTER: usize = 32;

impl<'a> Ahead<'a> {
    fn new(k: &'a Kernel, piece: &'a AheadPiece<'a>, prime: &'a dyn Fn()) -> Self {
        Self {
            k,
            piece,
            prime,
            ready: std::collections::HashMap::new(),
            // (nothing is worked out beside each other here: no net copies, no lists)
            on: crate::beside::declines(k).then_some(false),
            serial: 0,
            guessed: std::collections::HashSet::new(),
            guesses: 0,
            guessed_taken: 0,
        }
    }

    /// The bound of the piece `[a, b]` at `depth`: worked out ahead, or by `piece` itself
    /// (which polls the cancel token, as the kernel's poll here does for a piece worked out
    /// ahead).
    fn take(
        &mut self,
        a: f64,
        b: f64,
        depth: u32,
        stack: &[(f64, f64, u32, f64)],
        piece: &mut impl FnMut(f64, f64) -> Result<Option<PieceBound>>,
    ) -> Result<Option<PieceBound>> {
        if let Some(found) = self.taken(a, b) {
            return found;
        }
        match self.on {
            Some(true) => {}
            Some(false) => return piece(a, b),
            None if self.serial < AHEAD_AFTER => {
                self.serial += 1;
                return piece(a, b);
            }
            None => self.on = Some(true),
        }
        let key = |x: f64, y: f64| (x.to_bits(), y.to_bits());
        let mut batch = vec![(a, b, depth)];
        for &(x, y, d, _) in stack.iter().rev() {
            if batch.len() >= AHEAD_MOST {
                break;
            }
            if !self.ready.contains_key(&key(x, y)) {
                batch.push((x, y, d));
            }
        }
        let needed = batch.len();
        let mut next = 0;
        // (halves only while at least a third of the halves worked out ahead were taken:
        // where the bisection closes most pieces, their halves are work thrown away that it
        // waits for)
        let least = ahead_least();
        let guess = self.guesses < least || 3 * self.guessed_taken >= self.guesses;
        while guess && batch.len() < least {
            let Some(&(x, y, d)) = batch.get(next) else {
                break;
            };
            next += 1;
            let m = 0.5 * (x + y);
            if d < MAX_DEPTH && x < m && m < y {
                batch.push((x, m, d + 1));
                batch.push((m, y, d + 1));
            }
        }
        (self.prime)();
        let piece_on = self.piece;
        let made = crate::beside::work_beside(self.k, batch.len(), |wk, j| {
            let &(x, y, _) = batch.get(j)?;
            piece_on(wk, x, y)
        });
        let Some(made) = made else {
            self.on = Some(false);
            return piece(a, b);
        };
        for (j, (&(x, y, _), answer)) in batch.iter().zip(made).enumerate() {
            if j >= needed {
                self.guesses += 1;
                self.guessed.insert(key(x, y));
            }
            self.ready.insert(key(x, y), answer);
        }
        self.taken(a, b).unwrap_or_else(|| piece(a, b))
    }

    /// The bound of `[a, b]` worked out ahead, its work added to the kernel's counts, after
    /// the kernel's cancel poll.
    fn taken(&mut self, a: f64, b: f64) -> Option<Result<Option<PieceBound>>> {
        let (bound, counted) = self.ready.remove(&(a.to_bits(), b.to_bits()))?;
        if self.guessed.remove(&(a.to_bits(), b.to_bits())) {
            self.guessed_taken += 1;
        }
        let bound = bound?;
        if let Err(e) = self.k.check_cancelled(OP) {
            return Some(Err(e));
        }
        self.k.work_counters.add_counted(&counted);
        Some(bound)
    }
}

/// Not upstream: the pieces on [`bisected_surface_gap_bound`]'s stack worked out ahead on
/// worker threads beside each other ([`crate::beside::work_beside`]), as [`Ahead`] does for
/// [`bisect_core_with`]. A piece's bound ([`surface_piece`]) is a function of its two ends and
/// their nearest points alone, read from the curve and the net (no kernel, no counts), and a
/// worker reads its own copy of the net ([`NetCopies`]), whose memo gives the enclosure worked
/// out afresh: so a bound worked out ahead is the one the bisection would work out itself, bit
/// for bit. The bisection takes them in its own order and decides every cut and close as before.
/// A piece's halves are not guessed: their ends' nearest points are dropped by the bisection
/// when it cuts the piece. The first [`AHEAD_AFTER`] pieces are worked out one after another,
/// as most bisections end within them.
struct StackAhead {
    /// Bounds worked out ahead, by the piece's ends and their nearest points' bits.
    ready: std::collections::HashMap<[u64; 6], Result<Option<PieceBound>>>,
    /// Whether pieces are worked out ahead (not where [`crate::beside::work_beside`]
    /// declines).
    on: bool,
    /// The pieces worked out one after another so far.
    serial: usize,
}

/// A piece of [`StackAhead`]: its ends and their nearest points.
type StackPiece = (f64, f64, [Point2; 2]);

/// [`StackAhead`]'s bound of a piece against a net (the caller's, or a worker's copy).
type StackPieceOn<'p> =
    dyn Fn(&NetSurface, f64, f64, [Point2; 2]) -> Result<Option<PieceBound>> + Sync + 'p;

impl StackAhead {
    fn new(k: &Kernel) -> Self {
        Self {
            ready: std::collections::HashMap::new(),
            on: !crate::beside::declines(k),
            serial: 0,
        }
    }

    fn key((a, b, [wa, wb]): StackPiece) -> [u64; 6] {
        [a, b, wa.x, wa.y, wb.x, wb.y].map(f64::to_bits)
    }

    /// The bound of `piece` against `net`: worked out ahead, or by `piece_on` itself. With it,
    /// the pieces next on `stack` (top last) not worked out yet, at most [`AHEAD_MOST`].
    fn take(
        &mut self,
        k: &Kernel,
        piece: StackPiece,
        stack: &[(f64, f64, [Point2; 2], u32, f64)],
        net: &NetSurface,
        copies: &NetCopies,
        piece_on: &StackPieceOn<'_>,
    ) -> Result<Option<PieceBound>> {
        let (a, b, ends) = piece;
        if let Some(found) = self.ready.remove(&Self::key(piece)) {
            #[cfg(test)]
            STACK_AHEAD_TAKEN.with(|t| t.set(t.get() + 1));
            return found;
        }
        if !self.on || self.serial < AHEAD_AFTER {
            self.serial += 1;
            return piece_on(net, a, b, ends);
        }
        let mut batch = vec![piece];
        for &(x, y, e, _, _) in stack.iter().rev() {
            if batch.len() >= AHEAD_MOST {
                break;
            }
            if !self.ready.contains_key(&Self::key((x, y, e))) {
                batch.push((x, y, e));
            }
        }
        if batch.len() < 2 {
            return piece_on(net, a, b, ends);
        }
        copies.prime(net);
        // (`surface_piece` reads no kernel: the workers' counts are empty)
        let made = crate::beside::work_beside(k, batch.len(), |_, j| {
            let &(x, y, e) = batch.get(j)?;
            copies.with(|net| piece_on(net, x, y, e))
        });
        let Some(made) = made else {
            self.on = false;
            return piece_on(net, a, b, ends);
        };
        for (&p, (answer, _)) in batch.iter().zip(made) {
            if let Some(answer) = answer {
                self.ready.insert(Self::key(p), answer);
            }
        }
        self.ready
            .remove(&Self::key(piece))
            .unwrap_or_else(|| piece_on(net, a, b, ends))
    }
}

#[cfg(test)]
std::thread_local! {
    /// The pieces [`StackAhead`] took worked out ahead, on this thread.
    static STACK_AHEAD_TAKEN: Cell<usize> = const { Cell::new(0) };
}

/// The most levels of halves [`bisect_core`] cuts a piece into at once with `leap` (16
/// pieces).
const LEAP_LEVELS: u32 = 4;

/// The levels of halves a piece whose second term is `term` needs for each to close under
/// `room` (the cutoff less its end values and its slack, which no cut shrinks), the term taken
/// to fall eight times a level ([`bisect_core`]'s `leap`): at least 1, at most
/// [`LEAP_LEVELS`]; 1 where `room` is not positive (the end values and the slack are at the
/// cutoff: the halves are looked at one level down, as without the leap).
fn leap_levels(term: f64, room: f64) -> u32 {
    if !(room > 0.0 && term.is_finite()) {
        return 1;
    }
    let mut levels = 1;
    let mut left = term / 8.0;
    while left > room && levels < LEAP_LEVELS {
        left /= 8.0;
        levels += 1;
    }
    levels
}

/// Not upstream (#19889): `end` for the look at the end values of [`bisect_with_ends`],
/// polling the kernel's cancel token before each value, cached or not, as the pieces it
/// stands in for poll before each piece: a cancellation that arrives during the look
/// cancels the bound instead of letting it finish as "not within".
fn polled_end<'a>(
    k: &'a Kernel,
    mut end: impl FnMut(f64) -> Result<Option<f64>> + 'a,
) -> impl FnMut(f64) -> Result<Option<f64>> + 'a {
    move |t| {
        k.check_cancelled(OP)?;
        end(t)
    }
}

/// Outcome of scanning the remaining stack endpoints in [`bisect_core`].
enum EndsLook {
    /// No endpoint exceeded `enough`.
    AllWithin,
    /// At least one endpoint exceeded `enough`, none exceeded `over` yet.
    ExceedsEnough,
    /// At least one endpoint exceeded `over`.
    ExceedsOver,
}

/// Not upstream (#19889): scans the end values `end` gives at the ends of the pieces `stack`
/// against `enough` and `over` ([`bisect_core`]).
///
/// # Errors
///
/// A cancellation from `end` (any other error is no end value, as `piece` takes it).
fn look_ends<'a>(
    stack: &[(f64, f64, u32, f64)],
    end: &mut (dyn FnMut(f64) -> Result<Option<f64>> + 'a),
    enough: f64,
    over: f64,
) -> Result<EndsLook> {
    for &(a, b, ..) in stack {
        for t in [a, b] {
            match end(t) {
                Ok(Some(g)) if g > over => return Ok(EndsLook::ExceedsOver),
                Ok(Some(g)) if g > enough => return Ok(EndsLook::ExceedsEnough),
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Ok(_) | Err(_) => {}
            }
        }
    }
    Ok(EndsLook::AllWithin)
}

/// The parameters strictly inside `(lo, hi)` where the curve `cn` may not be C¹: its
/// interior knots of multiplicity at least its degree (a span's polynomial meets the next
/// only in its value there), in increasing order.
fn kinks(cn: &NurbsCurve, lo: f64, hi: f64) -> Vec<f64> {
    repeated_knots(cn, lo, hi, cn.p.max(1))
}

/// The parameters strictly inside `(lo, hi)` where the curve `cn` may not be C²: its interior
/// knots of multiplicity at least its degree less one (at a knot of multiplicity `m` a curve of
/// degree `p` is C^(p−m), *The NURBS Book* P3.2), [`kinks`] among them, in increasing order.
fn bends(cn: &NurbsCurve, lo: f64, hi: f64) -> Vec<f64> {
    repeated_knots(cn, lo, hi, cn.p.saturating_sub(1).max(1))
}

/// The interior knots of `cn` strictly inside `(lo, hi)` of multiplicity `least` or more, in
/// increasing order.
fn repeated_knots(cn: &NurbsCurve, lo: f64, hi: f64, least: usize) -> Vec<f64> {
    let Some(knots) = cn.u.get(cn.p..=cn.n) else {
        return Vec::new();
    };
    knots
        .chunk_by(|a, b| a == b)
        .filter(|run| run.len() >= least)
        .filter_map(|run| run.first().copied())
        .filter(|&x| lo < x && x < hi)
        .collect()
}

/// The parameters in `[lo, hi]` where the curve `cn` may jump: the knots of its domain of
/// multiplicity above its degree (the span that ends there and the one that starts there
/// share no control point, so not even the value), in increasing order. An end of the
/// domain, clamped, is one knot of the domain and not among them.
fn jumps(cn: &NurbsCurve, lo: f64, hi: f64) -> Vec<f64> {
    let Some(knots) = cn.u.get(cn.p..=cn.n) else {
        return Vec::new();
    };
    knots
        .chunk_by(|a, b| a == b)
        .filter(|run| run.len() > cn.p.max(1))
        .filter_map(|run| run.first().copied())
        .filter(|&x| lo <= x && x <= hi)
        .collect()
}

/// A proved upper bound on `sup |C(t) − S(W(t))|` over `t` in `range`, for the 3D curve
/// `curve` (`C`), a B-spline `uv` of parameters `(u, v, 0)` on the same parameter (`W`: a
/// UV curve or trim of `C` on the surface), and `surface` (`S`): how far the curve strays
/// from the surface's image of its UV curve — the bound [`certified_gap`] encloses on the
/// surface's net, plus, for a cone (or cylinder), the distance from the net to the point the
/// formula gives over `W`'s box ([`cone_net_offset`], rounded up), so the bound is on the
/// surface and not only its net (not upstream, tangency-labs/solidcraft#18166, #21600). For
/// a surface kept as the net of a definition (a blend's or a sweep's), `S` is the net: the
/// caller adds the net's own bound. `floor` is the caller's scale, as for
/// [`curve_face_gap_bound`].
///
/// `None` when the gap is not enclosed: an empty, unordered or not finite `range`, a
/// surface that is not a NURBS net or whose net's parameters are not the surface's
/// ([`NetSurface::of`], probed at `W`'s ends and middle), a `W` that cannot be evaluated,
/// or a piece the bisection cannot bound.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn curve_uv_gap_bound(
    k: &Kernel,
    curve: &BSplineCurve,
    uv: &BSplineCurve,
    surface: &Surface,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let mut probe = Vec::new();
    for t in [lo, 0.5 * (lo + hi), hi] {
        let Ok(w) = uv.evaluate_point(t) else {
            return Ok(None);
        };
        probe.push(Point2::new(w.x, w.y));
    }
    let surface = surface.clone_for_evaluation()?;
    let Some(net) = NetSurface::of(k, &surface, &probe)? else {
        return Ok(None);
    };
    // (#21600 review: the bound is on the net's image; a cone's distance off its net added)
    let Some(off) = cone_net_offset(k, &surface, &net, Some(uv))? else {
        return Ok(None);
    };
    let gap = certified_gap(k, curve, uv, &net, range, FIRST_PIECES, floor)?;
    Ok(gap.and_then(|g| plus_net_offset(g, off)))
}

/// A proved lower bound on `|C(t) − S(W(t))|` at the one parameter `t`, for the curves and
/// surface of [`curve_uv_gap_bound`]: the same enclosures of `C(t)`, `W(t)` and the net's
/// point over the box `W(t)` encloses, every rounding included, and the norm's lower end,
/// less, for a cone (or cylinder), the distance from the net to the formula over that box
/// ([`cone_net_offset`], rounded down). It bounds the supremum [`curve_uv_gap_bound`]
/// encloses of the surface from below (not upstream, tangency-labs/solidcraft#18195, #21600,
/// a witness for ranking two gaps).
///
/// `None` when the gap at `t` is not enclosed: `t` outside either curve's domain or not
/// finite, a surface that is not a NURBS net or whose net's parameters are not the
/// surface's (probed at `W(t)`), or a box `W(t)` too far past the net's end. A box past the
/// end by rounding has the continued polynomial's slack taken off.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn curve_uv_gap_lower_bound(
    k: &Kernel,
    curve: &BSplineCurve,
    uv: &BSplineCurve,
    surface: &Surface,
    t: f64,
) -> Result<Option<f64>> {
    // (the homogeneous points as stored, so the curves enclosed are the ones evaluated: a
    // rebuild from the Euclidean points rounds a rational point's `x w`)
    let (Some(cn), Some(wn)) = (
        polynomial_pieces::stored_nurbs(curve),
        polynomial_pieces::stored_nurbs(uv),
    ) else {
        return Ok(None);
    };
    let inside = |n: &NurbsCurve| matches!((n.u.get(n.p), n.u.get(n.n)), (Some(&d0), Some(&d1)) if d0 <= t && t <= d1);
    if !(t.is_finite() && inside(&cn) && inside(&wn)) {
        return Ok(None);
    }
    let Ok(w) = uv.evaluate_point(t) else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    let Some(net) = NetSurface::of(k, &surface, &[Point2::new(w.x, w.y)])? else {
        return Ok(None);
    };
    let at = Ivl::from(t);
    let c = curve_derivs_over(&cn, at, 0, None)?;
    let w = curve_derivs_over(&wn, at, 0, None)?;
    let Some(c0) = c.first().copied() else {
        return Ok(None);
    };
    // a box past the net's end (rounding of a parameter on the boundary) is the continued
    // polynomial `S~` there: `|C - S(clamp W)| >= |C - S~(W)| - slack`, the slack of
    // [`NetSurface::partials`] bounding `|S~(W) - S(clamp W)|`
    let (surf, slack) = match net.partials(&w, 1, 0) {
        Ok((p, slack)) => (p.at(0, 0), slack),
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    // (#21600 review: the bound is on the net's image; a cone's distance off its net taken off)
    let Some(off) = cone_net_offset(k, &surface, &net, Some(uv))? else {
        return Ok(None);
    };
    let lower = norm_lower(minus(c0, surf)).map(|d| (Ivl::from(d) - Ivl::from(slack)).lo.max(0.0));
    Ok(lower.and_then(|d| minus_net_offset(d, off)))
}

/// A proved upper bound on the distance from every point of `curve` over its parameters
/// `range` to the surface of face `face` over that surface's parameter box: no point of the
/// curve there is farther from the surface. `floor` is the caller's scale (a hundredth of the
/// tolerance the bound is held to, below which a tighter bound changes nothing). Where an end
/// of the curve lies on a side of the surface collapsed to a point, the bound is the smaller of
/// those over the correspondence as dropped and with that end slid back ([`slid_ends`]).
///
/// `None` when the gap is not enclosed: a face without a surface or whose surface is not a
/// NURBS net ([`NetSurface::of`]), a curve point the surface cannot be dropped from, an empty
/// or unordered `range` or one past the curve's domain, or a piece of the curve the bisection
/// cannot bound.
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling face; the kernel's unported and cancelled statuses.
pub fn curve_face_gap_bound(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    curve_face_gap_bound_capped(k, brep, face, curve, range, floor, None)
}

/// [`curve_face_gap_bound`] for a curve on a face that may be closed round, as a tube's rim:
/// the same bound, but with every nearest point read on one side of the seam
/// ([`on_one_side_of_the_seam`]) before the correspondence is drawn through them.
///
/// A piece of such a curve that ends at the seam, or a hair past it, has points whose nearest
/// point is at either end of the closed parameter; a correspondence through a point at each end
/// runs round the whole face between them, and [`curve_face_gap_bound`] then answers the tube's
/// width. Here a piece that runs `h` past the seam is bounded by its distance from the face plus
/// at most `h`.
///
/// On a closed face the curve is also bounded in parts, cut where it may not be C² ([`bends`]),
/// and the largest bound is the answer. The nearest point's parameter runs at the curve's own
/// pace, so it bends where the curve's parameter does (a circle's at each quarter turn, between
/// the arcs its rational form is made of), and one cubic through points either side cuts that
/// corner: about 1e-5 of the radius for a whole circle's 257 points. That is no distance from
/// the face, only a poorer witness along it, but it grows with the ring, and past a radius of
/// 1 m it was more than a tube's sides are allowed (tangency-labs/solidcraft#35147 review).
///
/// On a face that is not closed the answer is [`curve_face_gap_bound`]'s exactly.
///
/// (A curve that runs on across the seam is still a caller's to cut there: its points past the
/// seam are all read at it.)
///
/// # Errors
///
/// As [`curve_face_gap_bound`].
pub fn curve_closed_face_gap_bound(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let rec = brep.face(face)?;
    let Some(surface) = rec.surface.as_ref() else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    let domain = &rec.uv_domain;
    let mut cuts = vec![lo];
    if let Ok(cn) = NurbsCurve::of(curve) {
        let bends = bends(&cn, lo, hi);
        if !bends.is_empty() && is_closed_round(k, &surface, domain)? {
            // a part too short for its points to be told apart has no bound, and what a cubic
            // misses beside a bend that near an end is as short
            let whole = match (cn.u.get(cn.p), cn.u.get(cn.n)) {
                (Some(a), Some(b)) => b - a,
                _ => hi - lo,
            };
            let margin = BEND_MARGIN * whole;
            for t in bends {
                if cuts.last().is_some_and(|last| t - last > margin) && hi - t > margin {
                    cuts.push(t);
                }
            }
        }
    }
    cuts.push(hi);
    let mut worst = 0.0_f64;
    for w in cuts.windows(2) {
        let &[a, b] = w else {
            continue;
        };
        let part = [a, b];
        let Some((params, mut uvs)) = correspondence_samples(k, &surface, domain, curve, part)?
        else {
            return Ok(None);
        };
        on_one_side_of_the_seam(k, &surface, domain, &mut uvs)?;
        let gap = gap_over_samples_or_slid(k, &surface, curve, &params, &uvs, part, floor)?;
        let Some(gap) = gap else {
            return Ok(None);
        };
        worst = worst.max(gap);
    }
    Ok(Some(worst))
}

/// How near an end of the range (a fraction of the curve's whole parameter) a bend may be and
/// not cut it in [`curve_closed_face_gap_bound`].
const BEND_MARGIN: f64 = 1.0e-9;

/// Whether `surface` closes on itself over `domain` in either parameter.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn is_closed_round(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
) -> Result<bool> {
    use crate::nurbs::b_spline_surface::SurfParamType;
    for param in [SurfParamType::U, SurfParamType::V] {
        if crate::error::ignored(surface.is_closed(k, domain, param, None, false))?
            .is_some_and(|(closed, _)| closed)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// [`curve_face_gap_bound`] for a caller that takes the bound only through a maximum with `cap`
/// (a width the caller needs for other reasons). `None` is the bound exactly. With a `cap`
/// the answer is `None` where [`curve_face_gap_bound`]'s is and the same bound where that is
/// above `cap`; otherwise it is a bound at most `cap`, not always the smallest one, so the
/// maximum with `cap` is the same either way. It is found in less work, in three steps:
///
/// - A bound at most half of `cap` over the correspondence, the bisection closing each piece
///   as soon as its own bound is at most that ([`certified_gap_within`]), the slid
///   correspondence ([`slid_ends`]) first. It answers only where every piece the bisection
///   evaluated had a bound: a piece with none (cut further, so that [`curve_face_gap_bound`]
///   could end on `None` below it) sends the call on to the exact steps. The halves of a
///   piece that closed are not evaluated, which is the margin: they lie in the box the piece
///   was bounded over, so a failure there would be a failure to evaluate inside a box the
///   piece already enclosed: not proved, and not met by the fixtures or the tests. The bound [`curve_face_gap_bound`] cuts the pieces
///   to is under the gap by no more than the closing rule leaves (a thousandth of the end
///   values and `floor`, a hundredth of the tolerance `cap` is under) and the pieces it
///   closes at are inside the ones this closes, so a bound at most half of `cap` is far from
///   the one that is above it.
/// - Else the bound over the slid correspondence, as [`curve_face_gap_bound`]'s, and where
///   that is at most `cap` it is the answer: the smaller of the two bounds is no larger.
/// - Else both bounds, as [`curve_face_gap_bound`]'s.
///
/// # Errors
///
/// As [`curve_face_gap_bound`].
pub fn curve_face_gap_bound_capped(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    cap: Option<f64>,
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let rec = brep.face(face)?;
    let Some(surface) = rec.surface.as_ref() else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    let Some((params, uvs)) = correspondence_samples(k, &surface, &rec.uv_domain, curve, range)?
    else {
        return Ok(None);
    };
    let bound_over =
        |uvs: &[Point2]| gap_over_samples(k, &surface, curve, &params, uvs, range, floor);
    let Some(cap) = cap else {
        return gap_over_samples_or_slid(k, &surface, curve, &params, &uvs, range, floor);
    };
    let slid = slid_ends(k, &surface, &uvs, floor)?;
    let enough = 0.5 * cap;
    if enough.is_finite() && enough > 0.0 {
        for uvs in slid.iter().chain(std::iter::once(&uvs)) {
            let unbounded = Cell::new(false);
            let g = gap_over_samples_within(
                k,
                &surface,
                curve,
                &params,
                uvs,
                range,
                floor,
                enough,
                Some(&unbounded),
            )?;
            // (a piece with no bound, cut further, may be one the bound below it would not
            // enclose either: only a bisection whose pieces all had one answers)
            if let Some(g) = g.filter(|g| *g <= enough && !unbounded.get()) {
                return Ok(Some(g));
            }
        }
    }
    let Some(slid) = slid else {
        return bound_over(&uvs);
    };
    // (on a face with a collapsed side the bound over the ends as dropped is often the looser
    // by orders of magnitude and the costlier: the slid one first)
    let other = bound_over(&slid)?;
    if let Some(g) = other.filter(|g| *g <= cap) {
        return Ok(Some(g));
    }
    let gap = bound_over(&uvs)?;
    Ok(match (gap, other) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    })
}

/// The samples along each side of a face's domain that [`curve_face_side_gap_bound`] starts its
/// search for a nearest point from.
const SIDE_SAMPLES: usize = 1025;

/// Golden-section steps [`curve_face_side_gap_bound`] takes between a nearest sample's
/// neighbours: past the resolution of a distance's flat minimum.
const SIDE_STEPS: usize = 40;

/// An upper bound on the distance from `curve` over `range` to one side of the domain of `face`'s
/// surface: the side (`u` or `v` at either end of the face's domain) nearest the curve, each
/// curve point corresponding to its nearest point along that side. For a curve the surface was
/// built to run along.
///
/// The side is part of the surface, so the bound holds for [`curve_face_gap_bound`]'s question
/// too. That one takes the nearest point anywhere on the face: where the face turns back and
/// passes by its own side, the nearest points jump between the side and the other sheet, the
/// curve through them runs across the face in between, and the bound is far larger than the
/// gap. `None` where the bound is not enclosed.
///
/// # Errors
///
/// As [`curve_face_gap_bound`].
pub fn curve_face_side_gap_bound(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    const GOLDEN: f64 = 0.618_033_988_749_894_8;
    use crate::curve::curve::Curve;
    use crate::error::ignored;

    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let rec = brep.face(face)?;
    let Some(surface) = rec.surface.as_ref() else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    let domain = &rec.uv_domain;
    let (min, max) = (domain.min(), domain.max());
    if !(min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite()) {
        return Ok(None);
    }
    let params = correspondence_params(range);
    let evaluated = Curve::from(curve.clone_exact());
    let mut points = Vec::new();
    for &t in &params {
        k.check_cancelled(OP)?;
        let Some(p) =
            ignored(evaluated.evaluate(k, t, 0, true, false))?.and_then(|d| d.into_iter().next())
        else {
            return Ok(None);
        };
        points.push(p);
    }
    // each side from one corner of the domain to another
    let sides = [
        (min, Point2::new(max.x, min.y)),
        (Point2::new(min.x, max.y), max),
        (min, Point2::new(min.x, max.y)),
        (Point2::new(max.x, min.y), max),
    ];
    let along = |(a, b): (Point2, Point2), s: f64| {
        Point2::new(a.x + (b.x - a.x) * s, a.y + (b.y - a.y) * s)
    };
    let step = 1.0 / ((SIDE_SAMPLES - 1) as f64);
    // the side whose samples come nearest the curve's ends and points between them
    let mut best: Option<(f64, (Point2, Point2), Vec<crate::math::Point3>)> = None;
    for side in sides {
        k.check_cancelled(OP)?;
        let mut samples = Vec::new();
        for i in 0..SIDE_SAMPLES {
            let Some(q) = ignored(surface.evaluate_point(k, along(side, i as f64 * step)))? else {
                return Ok(None);
            };
            samples.push(q);
        }
        let far = points
            .iter()
            .step_by(32)
            .map(|&p| {
                samples
                    .iter()
                    .map(|&q| (q - p).length())
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max);
        if best.as_ref().is_none_or(|(d, ..)| far < *d) {
            best = Some((far, side, samples));
        }
    }
    let Some((_, side, samples)) = best else {
        return Ok(None);
    };
    let mut uvs = Vec::new();
    for &p in &points {
        k.check_cancelled(OP)?;
        let (mut at, mut near) = (0.0, f64::INFINITY);
        for (i, &q) in samples.iter().enumerate() {
            let d = (q - p).length();
            if d < near {
                (at, near) = (i as f64 * step, d);
            }
        }
        let distance = |s: f64| -> Result<Option<f64>> {
            Ok(ignored(surface.evaluate_point(k, along(side, s)))?.map(|q| (q - p).length()))
        };
        let (mut a, mut b) = ((at - step).max(0.0), (at + step).min(1.0));
        for _ in 0..SIDE_STEPS {
            let (c, d) = (b - GOLDEN * (b - a), a + GOLDEN * (b - a));
            let (Some(at_c), Some(at_d)) = (distance(c)?, distance(d)?) else {
                return Ok(None);
            };
            if at_c < at_d {
                b = d;
            } else {
                a = c;
            }
        }
        // (an end of the side is the nearest sample itself, which the search only nears)
        let found = 0.5 * (a + b);
        if distance(found)?.is_some_and(|d| d < near) {
            at = found;
        }
        uvs.push(along(side, at));
    }
    on_one_side_of_the_seam(k, &surface, domain, &mut uvs)?;
    gap_over_samples(k, &surface, curve, &params, &uvs, range, floor)
}

/// [`curve_face_gap_bound`]'s bound over the correspondence through the samples `uvs` at the
/// curve parameters `params` ([`correspondence`]); `None` where the surface has no net for
/// them, the interpolation fails or the gap is not enclosed.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn gap_over_samples(
    k: &Kernel,
    surface: &Surface,
    curve: &BSplineCurve,
    params: &[f64],
    uvs: &[Point2],
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    gap_over_samples_within(
        k,
        surface,
        curve,
        params,
        uvs,
        range,
        floor,
        f64::NEG_INFINITY,
        None,
    )
}

/// [`gap_over_samples`] over the samples as given and, where an end lies on a collapsed side,
/// with that end slid back to its neighbour's parameter: either correspondence is a witness,
/// so the smaller bound holds ([`slid_ends`]).
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn gap_over_samples_or_slid(
    k: &Kernel,
    surface: &Surface,
    curve: &BSplineCurve,
    params: &[f64],
    uvs: &[Point2],
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    let gap = gap_over_samples(k, surface, curve, params, uvs, range, floor)?;
    let Some(slid) = slid_ends(k, surface, uvs, floor)? else {
        return Ok(gap);
    };
    let other = gap_over_samples(k, surface, curve, params, &slid, range, floor)?;
    Ok(match (gap, other) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    })
}

/// [`gap_over_samples`] with the bisection closing a piece whose bound is at most `enough`
/// ([`certified_gap_within`], which sets `unbounded` when a piece it evaluated had no bound).
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
#[allow(clippy::too_many_arguments)]
fn gap_over_samples_within(
    k: &Kernel,
    surface: &Surface,
    curve: &BSplineCurve,
    params: &[f64],
    uvs: &[Point2],
    range: [f64; 2],
    floor: f64,
    enough: f64,
    unbounded: Option<&Cell<bool>>,
) -> Result<Option<f64>> {
    let Some(net) = NetSurface::of(k, surface, uvs)? else {
        return Ok(None);
    };
    let Some(correspondence) = interpolated_correspondence(params, uvs) else {
        return Ok(None);
    };
    // (#20643 review: the bound is on the net's image; a cone's distance off its net added)
    let Some(off) = cone_net_offset(k, surface, &net, Some(&correspondence))? else {
        return Ok(None);
    };
    let gap = certified_gap_within(
        k,
        curve,
        &correspondence,
        &net,
        range,
        FIRST_PIECES,
        floor,
        enough,
        unbounded,
    )?;
    Ok(gap.and_then(|g| plus_net_offset(g, off)))
}

/// Outward-rounded upper bound on the distance from `point` to the surface of `face`,
/// witnessed at `uv_hint` clamped into the face's `uv_domain`.
///
/// For any parameter `(u, v)` inside the face's surface domain, `dist(point, S_face) <=
/// |point - S_face(u, v)|`. Here `S_face(u, v)` is enclosed by the surface's NURBS net
/// (`NetSurface::of` or `NetSurface::of_exact`) plus any continuation slack and cone/cylinder
/// net-to-surface residual (`cone_net_residual_within`). Returns `None` when the inputs are
/// non-finite, the face has no surface or defined domain, or the surface cannot be enclosed.
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling face; the kernel's unported and cancelled statuses.
pub fn point_face_gap_bound(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    point: crate::math::Point3,
    uv_hint: Point2,
) -> Result<Option<f64>> {
    k.check_cancelled(OP)?;
    if !(point.x.is_finite()
        && point.y.is_finite()
        && point.z.is_finite()
        && uv_hint.x.is_finite()
        && uv_hint.y.is_finite())
    {
        return Ok(None);
    }
    let rec = brep.face(face)?;
    let (u_dom, v_dom) = (rec.uv_domain.u_interval(), rec.uv_domain.v_interval());
    let (u0, u1) = (u_dom.min(), u_dom.max());
    let (v0, v1) = (v_dom.min(), v_dom.max());
    if !(u0.is_finite()
        && u1.is_finite()
        && v0.is_finite()
        && v1.is_finite()
        && u0 <= u1
        && v0 <= v1)
    {
        return Ok(None);
    }
    let Some(surface) = rec.surface.as_ref() else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    let uv_dom = Point2::new(uv_hint.x.max(u0).min(u1), uv_hint.y.max(v0).min(v1));
    let mut net = match NetSurface::of(k, &surface, &[uv_dom])? {
        Some(n) => n,
        None => match NetSurface::of_exact(k, &surface, &[uv_dom])? {
            Some(n) => n,
            None => return Ok(None),
        },
    };
    let (nu, nv) = net.domain();
    let mut uv = uv_dom;
    let in_net = nu.lo <= uv.x && uv.x <= nu.hi && nv.lo <= uv.y && uv.y <= nv.hi;
    if !in_net {
        let (iu0, iu1) = (u0.max(nu.lo), u1.min(nu.hi));
        let (iv0, iv1) = (v0.max(nv.lo), v1.min(nv.hi));
        if iu0 <= iu1 && iv0 <= iv1 {
            uv = Point2::new(uv.x.max(iu0).min(iu1), uv.y.max(iv0).min(iv1));
            let Some(reprobed) = net.probed(k, &surface, &[uv])? else {
                return Ok(None);
            };
            net = reprobed;
        }
    }
    let (nu, nv) = net.domain();
    let outside_net = !(nu.lo <= uv.x && uv.x <= nu.hi && nv.lo <= uv.y && uv.y <= nv.hi);
    let lk = usize::from(outside_net);
    let box_uv = [V3 {
        x: Ivl::from(uv.x),
        y: Ivl::from(uv.y),
        z: Ivl::from(0.0),
    }];
    let (partials, slack) = match net.partials_about(&box_uv, lk, 0, [point.x, point.y, point.z]) {
        Ok(res) => res,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    if !slack.is_finite() {
        return Ok(None);
    }
    let diff = partials.at(0, 0);
    let Some(dist) = norm_upper(diff) else {
        return Ok(None);
    };
    let base = if slack > 0.0 {
        (Ivl::from(dist) + Ivl::from(slack)).hi
    } else {
        dist
    };
    if !base.is_finite() {
        return Ok(None);
    }
    let off = if net.offset.is_none() {
        let box_opt = Some([[uv.x, uv.x], [uv.y, uv.y]]);
        let Some(o) = net_to_surface_bound_within(k, &surface, &net.net, box_opt)? else {
            return Ok(None);
        };
        o
    } else {
        0.0
    };
    Ok(plus_net_offset(base, off))
}

/// Not upstream (#20643, #21600): the distance from the net `net` of a cone (or cylinder)
/// `surface` to the point the cone evaluates ([`net_to_surface_bound`]), for a bound taken on
/// a net [`NetSurface::of`] gives to hold for the surface; `0` for any other surface (whose
/// net is its evaluation, or whose caller adds the net's own bound), and for an offset's net
/// ([`bisection_residual`] bounds those). `uv` is the UV curve whose box the trim's image
/// lies over ([`uv_box`]), so the seam's tear counts only where the trim reaches it; `None`
/// takes the whole net (for a caller holding no UV curve, as [`curve_piece_gap_bound`] has
/// only the two ends). `None` where a cone's is not enclosed.
///
/// # Errors
///
/// The kernel's cancelled status.
pub(super) fn cone_net_offset(
    k: &Kernel,
    surface: &Surface,
    net: &NetSurface,
    uv: Option<&BSplineCurve>,
) -> Result<Option<f64>> {
    use crate::surface::surface::SurfaceKind;
    match surface.kind() {
        SurfaceKind::Cone(c) if net.offset.is_none() => {
            cone_residual::cone_net_residual_within(k, c, &net.net, uv.and_then(uv_box))
        }
        _ => Ok(Some(0.0)),
    }
}

/// Not upstream (#20643): a box `[[u0, u1], [v0, v1]]` holding every point of the UV curve
/// `uv`: the hull of its control points (each point of a NURB with positive weights is a
/// convex combination of them), each coordinate's quotient by its weight enclosed outward and
/// the box padded by `2^-40` of its largest coordinate (plus `2^-1000`) for the rounding of
/// the curve's evaluation. `None` (no box: the residual is then taken over the whole net)
/// where a control point is not finite or a weight is not positive.
fn uv_box(uv: &BSplineCurve) -> Option<[[f64; 2]; 2]> {
    nurbs_uv_box(&polynomial_pieces::stored_nurbs(uv)?)
}

/// [`uv_box`] of a UV curve's homogeneous data `n` (`(x w, y w, z w, w)` per control point).
fn nurbs_uv_box(n: &NurbsCurve) -> Option<[[f64; 2]; 2]> {
    let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for c in n.pw.chunks_exact(4) {
        let (&x, &y, &w) = (c.first()?, c.get(1)?, c.get(3)?);
        if !(x.is_finite() && y.is_finite() && w.is_finite() && w > 0.0) {
            return None;
        }
        for ([lo, hi], a) in b.iter_mut().zip([x, y]) {
            let q = Ivl::from(a) / Ivl::from(w);
            *lo = lo.min(q.lo);
            *hi = hi.max(q.hi);
        }
    }
    let big = b.iter().flatten().fold(0.0_f64, |m, x| m.max(x.abs()));
    let pad =
        (Ivl::from(big) * Ivl::from(det::powi(2f64, -40)) + Ivl::from(det::powi(2f64, -1000))).hi;
    for [lo, hi] in &mut b {
        *lo = (Ivl::from(*lo) - Ivl::from(pad)).lo;
        *hi = (Ivl::from(*hi) + Ivl::from(pad)).hi;
    }
    b.iter().flatten().all(|x| x.is_finite()).then_some(b)
}

/// Not upstream (#20643): `bound` plus `off` ([`cone_net_offset`]) rounded up, `bound` as it
/// is for an `off` of `0` (an interval sum rounds outward, so adding `0` would move it an
/// ulp); `None` where it is not finite.
pub(super) fn plus_net_offset(bound: f64, off: f64) -> Option<f64> {
    let b = if off > 0.0 {
        (Ivl::from(bound) + Ivl::from(off)).hi
    } else {
        bound
    };
    b.is_finite().then_some(b)
}

/// Not upstream (#21600): `bound` less `off` ([`cone_net_offset`]) rounded down, at `0` where
/// it would go under (a distance is not negative), and `bound` as it is for an `off` of `0`
/// (an interval difference rounds outward, so taking `0` off would move it an ulp); `None`
/// where it is not finite.
pub(super) fn minus_net_offset(bound: f64, off: f64) -> Option<f64> {
    let b = if off > 0.0 {
        (Ivl::from(bound) - Ivl::from(off)).lo.max(0.0)
    } else {
        bound
    };
    b.is_finite().then_some(b)
}

/// Not upstream (#18166): a proved upper bound on the distance from every point of `curve`
/// over its parameters `range` to the surface of face `face` over that surface's parameter
/// box, as [`curve_face_gap_bound`], but one that tends to the largest distance itself as the
/// pieces shrink. [`curve_face_gap_bound`] matches the curve to the surface by one fixed
/// correspondence through the nearest points of [`CORRESPONDENCE_POINTS`] samples, so its
/// bound stops at that correspondence's own error between the samples (a curve lying in a
/// plane face, 3e-14 from it, was bounded at 4.9e-5: `primitive.api_primitives` gen0083).
/// Here every piece's two ends are matched to their own nearest points on the surface, and
/// the piece to the straight map between them in the surface's parameters ([`surface_piece`]):
/// each end value is then the end's distance to the surface, a cut drops the curve's point at
/// the cut afresh, and the second-order term shrinks with the piece.
///
/// A piece whose bound is at most `enough` closes as it stands, and so does one within the
/// largest end value `seen` so far (the bound is at least that, and no cut lowers it but by
/// rounding: the halves keep their ends' nearest points). While `seen` is at most `enough` a
/// piece above it is cut until it closes below `enough`, at [`CLOSE_ABSOLUTE`] or at the
/// bottom, so a gap just within `enough` is shown within it; once `seen` is above `enough`
/// the pieces close at a thousandth of their end values or `floor`, as
/// [`curve_face_gap_bound`]'s. Once `seen` is above `over`, so is the bound: it is infinite at
/// once. An `enough` of `f64::NEG_INFINITY` and an `over` of `f64::INFINITY` give the bound to
/// the tightness `floor` asks.
///
/// Each nearest point is a witness only (`dist(C(t), S) <= |C(t) - S(w)|` for any `w` in the
/// parameter box): where the surface's point is not dropped at a cut, the straight map's
/// middle stands for it, and the bound holds either way.
///
/// On a face whose surface is a plane (its net bilinear, [`plane_gap_bound`]) the curve's
/// control points bound the gap at once (#20373): where that bound is at most `enough` (and
/// `over`) it is the answer, and no piece is cut. Otherwise the bisection runs as without it.
///
/// `None` when the gap is not enclosed: as [`curve_face_gap_bound`], and where the nearest
/// point of one of the first pieces' ends is not found.
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling face; the kernel's unported and cancelled statuses.
pub fn curve_face_gap_bound_within(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    within: [f64; 2],
) -> Result<Option<f64>> {
    Ok(curve_face_gap_bound_within_counted(k, brep, face, curve, range, floor, within)?.0)
}

/// [`curve_face_gap_bound_within`] with the number of pieces its bisection bounded (none
/// where the plane bound answers).
///
/// # Errors
///
/// Those of [`curve_face_gap_bound_within`].
pub fn curve_face_gap_bound_within_counted(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
) -> Result<(Option<f64>, usize)> {
    let [lo, hi] = range;
    // (only where the bisection would bound the gap: a valid range and floor, inside the
    // curve's domain)
    let valid = lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0;
    if valid && enough.is_finite() {
        // (a cancelled run stops here, as the bisection would: no bound under a cancel)
        k.check_cancelled(OP)?;
        let rec = brep.face(face)?;
        if let (Some(surface), Ok(cn)) = (rec.surface.as_ref(), NurbsCurve::of(curve)) {
            let inside = matches!(
                (cn.u.get(cn.p), cn.u.get(cn.n)),
                (Some(&d0), Some(&d1)) if d0 <= lo && hi <= d1
            );
            if inside {
                let surface = surface.clone_for_evaluation()?;
                if let Some(g) = plane_face_gap_bound(k, &surface, &cn, range)? {
                    if g <= enough && g <= over {
                        return Ok((Some(g), 0));
                    }
                }
            }
        }
    }
    let pieces = Cell::new(0_usize);
    let gap = bisected_face_gap_bound(k, brep, face, curve, range, floor, [enough, over], &pieces)?;
    Ok((gap, pieces.get()))
}

/// Encloses a retained cubic screw rail's gap to the extended cylinder.
fn cubic_rail_cylinder_gap(
    k: &Kernel,
    cone: &crate::surface::cone::Cone,
    curve: &BSplineCurve,
) -> Result<Option<f64>> {
    let interval = curve.natural_interval();
    let Ok(curve) = NurbsCurve::of(curve) else {
        return Ok(None);
    };
    cone_residual::cone_curve_gap_bound(k, cone, &curve, [interval.min(), interval.max()])
}

/// Not upstream (tangency-labs/solidcraft#21215 review): [`curve_face_gap_bound_within`]
/// against a surface held by no face, `surface` with its nearest points dropped in `domain`
/// (a face's surface as extended past its boundary, which no B-rep face carries yet): the
/// same plane bound first, then the same bisection, with the same meaning of `floor`,
/// `enough` and `over`. `None` where the gap is not enclosed, as there, and also where the
/// bisection's depth or piece budget stops a piece open with its loose bound past `over` while
/// no end value is (there [`curve_face_gap_bound_within`] says infinite): infinite only where an
/// end value, or a piece closed tight, is past `over`. With `exact_offset`
/// (tangency-labs/solidcraft#29124), an offset of a surface with an exact net, which
/// [`NetSurface::of`] does not take, is bounded through that net ([`NetSurface::of_exact`]).
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
#[allow(clippy::too_many_arguments)]
pub fn curve_surface_gap_bound_within(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    exact_offset: bool,
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    let valid = lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0;
    if !valid {
        return Ok(None);
    }
    k.check_cancelled(OP)?;
    let surface = surface.clone_for_evaluation()?;
    if enough.is_finite() {
        if let Ok(cn) = NurbsCurve::of(curve) {
            let inside = matches!(
                (cn.u.get(cn.p), cn.u.get(cn.n)),
                (Some(&d0), Some(&d1)) if d0 <= lo && hi <= d1
            );
            if inside {
                if let Some(g) = plane_face_gap_bound(k, &surface, &cn, range)? {
                    if g <= enough && g <= over {
                        return Ok(Some(g));
                    }
                }
            }
        }
    }
    let pieces = Cell::new(0_usize);
    bisected_surface_gap_bound(
        k,
        &surface,
        domain,
        curve,
        range,
        floor,
        [enough, over],
        &pieces,
        exact_offset,
        true,
    )
}

/// Not upstream (#37063): whether every point of the short `curve` lies within `tol` of the offset
/// surface `surface`, shown by covering it: the curve is cut into pieces shorter than a quarter
/// of `tol`, and each piece's enclosure lies within `tol` of one enclosed point of the surface,
/// at the parameters nearest the piece's middle or a neighbouring piece's.
///
/// It proves less than [`curve_surface_gap_bound_within`] (no bound tighter than about a piece),
/// but asks less of the surface. A point of an offset is its base's point moved along its base's
/// normal wherever that one point is, so the surface may be carried past its base's domain by an
/// extension of its own, where [`NetSurface::of_exact`] takes no one net for both, and may run to
/// a point, where a normal is lost and no box of parameters is enclosed: a corner patch between
/// three rounds is both.
///
/// `false` where it is not shown: for any other surface, a base or extension without an exact
/// net, and a curve of more than [`MAX_COVER_PIECES`] pieces.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn offset_surface_points_cover_curve(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    curve: &BSplineCurve,
    tol: f64,
) -> Result<bool> {
    use crate::error::ignored;
    use crate::surface::surface::p4::NoObject;
    use crate::surface::surface::p5::DropPointOptions;
    use crate::surface::surface::SurfaceKind;

    let surface = surface.clone_for_evaluation()?;
    let SurfaceKind::OffsetSurface(off) = surface.kind() else {
        return Ok(false);
    };
    let base = off.base_surface();
    if matches!(base.kind(), SurfaceKind::OffsetSurface(_)) || !(tol.is_finite() && tol > 0.0) {
        return Ok(false);
    }
    let d = off.offset_distance();
    let base_net = NetSurface::offset_of_exact(k, base, d)?;
    let extended = off.with_extended_base_surface(|e| -> Result<_> {
        let Some(e) = e else { return Ok(None) };
        Ok(NetSurface::offset_of_exact(k, e, d)?.zip(Some(e.natural_uv_domain_with_nurb(k)?)))
    })?;
    let base_domain = base.natural_uv_domain_with_nurb(k)?;
    // (the net the offset evaluates by at `uv`: its base's inside the base's domain, else its
    // extension's inside that one's)
    let net_at = |uv: Point2| {
        if base_domain.contains_point(uv, 0.0) {
            return base_net.as_ref();
        }
        let (net, over) = extended.as_ref()?;
        over.contains_point(uv, 0.0).then_some(net)
    };
    let Ok(cn) = NurbsCurve::of(curve) else {
        return Ok(false);
    };
    let (Some(&lo), Some(&hi)) = (cn.u.get(cn.p), cn.u.get(cn.n)) else {
        return Ok(false);
    };
    let speed = ignored(curve_derivs_over(&cn, Ivl::new(lo, hi), 1, None))?;
    let Some(length) = speed
        .and_then(|c| c.get(1).copied())
        .and_then(norm_upper)
        .map(|v| v * (hi - lo))
    else {
        return Ok(false);
    };
    let pieces = (4.0 * length / tol).ceil().max(1.0);
    if !pieces.is_finite() || pieces > MAX_COVER_PIECES {
        return Ok(false);
    }
    let count = pieces as usize;
    let at = |i: usize| {
        if i == count {
            hi
        } else {
            lo + (hi - lo) * (i as f64 / pieces)
        }
    };
    // (an enclosed point of the surface near the middle of each piece, where there is one)
    let mut near: Vec<Option<V3<Ivl>>> = Vec::new();
    let mut guess = None;
    for i in 0..count {
        k.check_cancelled(OP)?;
        let point = curve.evaluate_point(0.5 * (at(i) + at(i + 1)))?;
        let opts = DropPointOptions {
            guess_uv: guess,
            ..DropPointOptions::default()
        };
        let foot = ignored(surface.drop_point::<NoObject>(k, point, domain, &opts))?
            .filter(|d| d.success)
            .map(|d| d.result_uv);
        guess = foot.or(guess);
        let Some((uv, net)) = foot.and_then(|uv| Some((uv, net_at(uv)?))) else {
            near.push(None);
            continue;
        };
        if !net.agrees(k, &surface, &[uv])? {
            return Ok(false);
        }
        let w = V3 {
            x: Ivl::from(uv.x),
            y: Ivl::from(uv.y),
            z: Ivl::from(0.0),
        };
        near.push(match net.partials(&[w], 0, 0) {
            Ok((p, _)) => Some(p.at(0, 0)),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            // a point where the normal is lost: a neighbouring piece's stands for it
            Err(_) => None,
        });
    }
    for i in 0..count {
        let piece = ignored(curve_derivs_over(&cn, Ivl::new(at(i), at(i + 1)), 0, None))?;
        let Some(piece) = piece.and_then(|c| c.first().copied()) else {
            return Ok(false);
        };
        let covered = [Some(i), i.checked_sub(1), i.checked_add(1)]
            .into_iter()
            .flatten()
            .filter_map(|j| near.get(j).copied().flatten())
            .any(|q| norm_upper(minus(piece, q)).is_some_and(|far| far <= tol));
        if !covered {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The most pieces [`offset_surface_points_cover_curve`] covers a curve by.
const MAX_COVER_PIECES: f64 = 1024.0;

/// Not upstream (#20373): [`plane_gap_bound`] of the curve data `cn` over `range` against the
/// net of `surface`, for a plane or a B-spline surface (whose net is the surface, as
/// [`NetSurface::of`] takes it) whose net agrees with the surface at its four corners. `None`
/// for other kinds, a net that is not bilinear, and where [`plane_gap_bound`] gives none. A cone
/// or cylinder takes [`cone_residual::cone_curve_gap_bound`] instead (its STEP domain for the
/// box).
///
/// It bounds the distance to the surface over its whole parameter box (the net's), not over
/// the face's `uv_domain`. That is sound: it is the quantity [`curve_face_gap_bound_within`]
/// bounds, whose bisection takes each nearest point as a witness anywhere in the box
/// (`dist(C(t), S) <= |C(t) - S(w)|` for any `w` there), so a bound over the box is an upper
/// bound on that same distance; the face's extent within the surface is its trims', which the
/// trim bounds cover ([`trim_image_gap_bound_within`]).
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn plane_face_gap_bound(
    k: &Kernel,
    surface: &Surface,
    cn: &NurbsCurve,
    range: [f64; 2],
) -> Result<Option<f64>> {
    use crate::surface::surface::SurfaceKind;
    // (not upstream, tangency-labs/solidcraft#23213: a cone's or cylinder's in closed form)
    if let SurfaceKind::Cone(cone) = surface.kind() {
        return cone_residual::cone_curve_gap_bound(k, cone, cn, range);
    }
    if !matches!(
        surface.kind(),
        SurfaceKind::Plane(_) | SurfaceKind::BSpline(_)
    ) {
        return Ok(None);
    }
    let Some(net) = NetSurface::of(k, surface, &[])? else {
        return Ok(None);
    };
    let (u, v) = net.domain();
    let corners = [
        Point2::new(u.lo, v.lo),
        Point2::new(u.hi, v.lo),
        Point2::new(u.lo, v.hi),
        Point2::new(u.hi, v.hi),
    ];
    let Some(net) = NetSurface::of(k, surface, &corners)? else {
        return Ok(None);
    };
    // (the bound is on the distance to the net: the net's own distance to the surface added)
    let (Some(g), Some(off)) = (
        plane_gap_bound(cn, &net.net, range),
        net_to_surface_bound(k, surface, &net.net)?,
    ) else {
        return Ok(None);
    };
    let bound = (Ivl::from(g) + Ivl::from(off)).hi;
    Ok(bound.is_finite().then_some(bound))
}

/// Not upstream (#20373): an upper bound on the distance from each point of the net `net`
/// (the net [`NetSurface::of`] takes for `surface`) over its parameter box to `surface` at the
/// same parameters, for a bound taken on the net ([`plane_gap_bound`],
/// [`structured_trim_gap_bound`]) to hold for the surface: `0` for a surface that evaluates by
/// that net (a B-spline, a ball patch, a sphere, a torus, a surface of revolution or of
/// extrusion: [`Surface::evaluate`] and `as_b_spline` take the same net); for a plane, which
/// evaluates by its analytic formula `O + u s_u X + v s_v Y`, the largest distance at the
/// net's four corners, each held exactly and enclosed within a few ulps
/// ([`exact_corner_offset`]; in outward-rounded interval arithmetic where that gives none). The net bilinear
/// (degree 1 by 1, two by two points of one weight, clamped knots: [`bilinear_net`]), the
/// difference of net and plane is bilinear in `(u, v)` over the box, so each of its values is
/// a convex combination of its corner values and its length is at most the largest corner
/// length. A cone (and cylinder) evaluates its point by its STEP formula at the parameters
/// converted from its net's (#20643): the distance from its net to that point over the whole
/// net is enclosed in closed form ([`cone_residual::cone_net_residual`]: the net's distance to
/// the cone's axis and height against the formula's, the polar conversion's angle against the
/// net's, and the rounding of the evaluation). `None` for any other
/// surface, any other net of a plane, and a plane whose box is not inside its analytic domain
/// while it clamps its parameters there (the plane then not affine over the box).
/// `Err` only for a cancelled kernel (the cone's enclosure polls it per piece).
fn net_to_surface_bound(k: &Kernel, surface: &Surface, net: &Nurbs) -> Result<Option<f64>> {
    net_to_surface_bound_within(k, surface, net, None)
}

/// [`net_to_surface_bound`] over the net's parameters in `window` (`[[u0, u1], [v0, v1]]`,
/// the whole net where `None`): a cone's residual taken over that box only
/// ([`cone_residual::cone_net_residual_within`]), every other surface's as over the whole net
/// (#20643: a trim's image lies over the box of its UV curve, [`nurbs_uv_box`], so the seam's
/// tear of a full-turn cone counts only for a trim that reaches the seam).
fn net_to_surface_bound_within(
    k: &Kernel,
    surface: &Surface,
    net: &Nurbs,
    window: Option<[[f64; 2]; 2]>,
) -> Result<Option<f64>> {
    use crate::surface::surface::SurfaceKind;
    Ok(match surface.kind() {
        SurfaceKind::BSpline(_)
        | SurfaceKind::BallPatch(_)
        | SurfaceKind::Sphere(_)
        | SurfaceKind::Torus(_)
        | SurfaceKind::SurfOfRevolution(_)
        | SurfaceKind::SurfOfExtrusion(_) => Some(0.0),
        SurfaceKind::Cone(c) => return cone_residual::cone_net_residual_within(k, c, net, window),
        SurfaceKind::Plane(plane) => plane_net_to_surface_bound(plane, net),
        _ => None,
    })
}

/// [`net_to_surface_bound`] of a plane: the largest distance at the net's four corners.
fn plane_net_to_surface_bound(plane: &crate::surface::plane::Plane, net: &Nurbs) -> Option<f64> {
    bilinear_net(net)?;
    let (&u0, &u1, &v0, &v1) = (net.u.get(1)?, net.u.get(2)?, net.v.get(1)?, net.v.get(2)?);
    let ivl3 = |p: crate::math::Vec3| V3 {
        x: Ivl::from(p.x),
        y: Ivl::from(p.y),
        z: Ivl::from(p.z),
    };
    let position = plane.position();
    let (o, x, y) = (
        ivl3(position.origin()),
        ivl3(position.x_axis()),
        ivl3(position.y_axis()),
    );
    let scale = plane.uv_scale();
    let mut worst = 0.0_f64;
    // (the net's control points: u-major, `P_ij` at `(i nv + j) 4`)
    for (i, u) in [u0, u1].into_iter().enumerate() {
        for (j, v) in [v0, v1].into_iter().enumerate() {
            if !plane.is_out_of_bounds_enabled()
                && !plane
                    .step_uv_domain()
                    .contains_point(Point2::new(u, v), 0.0)
            {
                return None;
            }
            let s = net.pw.get(4 * (2 * i + j)..4 * (2 * i + j) + 4)?;
            let p = [*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?];
            let exact = exact_corner_offset(p, position, [u, v], [scale.x, scale.y]);
            let corner = if let Some(d) = exact {
                d
            } else {
                let on_net = point_of(p)?;
                let on_plane = plus(
                    o,
                    plus(
                        scaled(x, Ivl::from(u) * Ivl::from(scale.x)),
                        scaled(y, Ivl::from(v) * Ivl::from(scale.y)),
                    ),
                );
                minus(on_net, on_plane)
            };
            worst = worst.max(norm_upper(corner)?);
        }
    }
    worst.is_finite().then_some(worst)
}

/// Not upstream (#20373 review r4): the difference `P - (O + (u s_u) X + (v s_v) Y)` of a net
/// corner `P` of unit weight (`p`, homogeneous) from the plane `position` at the corner's
/// parameters, each coordinate held exactly as an expansion ([`crate::geom::expansion`]: the
/// products `u s_u`, their products with the axes and the sums are error-free) and enclosed by
/// summing its components outward, least significant first, so that the enclosure is within a
/// few ulps of the exact coordinate (an interval evaluation of the formula widens by an ulp of
/// the corner's size at each step: at `|u| = 1.2e6` about `2e-9`, 12 to 21 times the distance).
/// `None` for another weight and where an expansion product is out of range (then the caller
/// encloses the formula in intervals).
fn exact_corner_offset(
    p: [f64; 4],
    position: &crate::geom::axis2_placement::Axis2Placement,
    [u, v]: [f64; 2],
    [su, sv]: [f64; 2],
) -> Option<V3<Ivl>> {
    use crate::geom::expansion::{product, scale, sub};
    let [px, py, pz, w] = p;
    if w != 1.0 || !(px.is_finite() && py.is_finite() && pz.is_finite()) {
        return None;
    }
    let (o, x, y) = (position.origin(), position.x_axis(), position.y_axis());
    let (us, vs) = (product(u, su)?, product(v, sv)?);
    let coordinate = |pk: f64, ok: f64, xk: f64, yk: f64| -> Option<Ivl> {
        let d = sub(&sub(&sub(&[pk], &[ok]), &scale(&us, xk)?), &scale(&vs, yk)?);
        let mut parts = d.iter().copied();
        let first = Ivl::from(parts.next().unwrap_or(0.0));
        let sum = parts.fold(first, |acc, c| acc + Ivl::from(c));
        sum.is_finite().then_some(sum)
    };
    Some(V3 {
        x: coordinate(px, o.x, x.x, y.x)?,
        y: coordinate(py, o.y, x.y, y.y)?,
        z: coordinate(pz, o.z, x.z, y.z)?,
    })
}

/// Not upstream (#20373 review r4): the net's own distance to the surface the bisections
/// ([`trim_image_gap_bound_within`], [`curve_face_gap_bound_within`]) add to the bound they
/// take on `net`: [`net_to_surface_bound`] of `surface`, and for an offset (whose net is its
/// base's, moved by the offset along the net's normals) `0` where the base evaluates by that
/// net; `None` where it is not enclosed (the bisection then gives no bound): a surface or
/// net [`net_to_surface_bound`] does not bound, and an offset of a base whose net is off it
/// (the offset's normals are then the base's, not the net's, which no residual of points
/// bounds). `window` limits a cone's residual to the net's parameters in that box
/// ([`net_to_surface_bound_within`]: a trim's UV box, [`nurbs_uv_box`]); the whole net where
/// `None`.
fn bisection_residual(
    k: &Kernel,
    surface: &Surface,
    net: &NetSurface,
    window: Option<[[f64; 2]; 2]>,
) -> Result<Option<f64>> {
    use crate::surface::surface::SurfaceKind;
    // (#20432: an offset enclosed from its blend's definition, which the offset evaluates by
    // ([`NetSurface::of_definition_offset`]), is enclosed as the surface itself)
    if net.def.is_some() {
        return Ok(Some(0.0));
    }
    Ok(match (net.offset, surface.kind()) {
        (None, _) => return net_to_surface_bound_within(k, surface, &net.net, window),
        (Some(_), SurfaceKind::OffsetSurface(off)) => {
            let base_surface = off.base_surface();
            if matches!(base_surface.kind(), SurfaceKind::Cone(_)) {
                // (#20643 review) An offset of a cone evaluates its point (`point_with`) as the
                // cone's point plus the distance along the normal of the net's first
                // partials, and the cone's point is its formula's (`Cone::evaluate_rows`),
                // the partials its net's: the offset is off the net's offset by exactly the
                // base's distance off its net, at any distance. (The step to the formula's
                // normal where `|S_u × S_v|² < EFF_ZERO_SQ` is never reached on a box
                // [`NetSurface::partials`] bounds: it refuses one whose cross product may be
                // under `1e3 EFF_ZERO`.) Not counted here, as for every offset base: the
                // rounding of that step's normal and of its product with the distance.
                return net_to_surface_bound_within(k, base_surface, &net.net, window);
            }
            match net_to_surface_bound(k, base_surface, &net.net)? {
                Some(base) => (base == 0.0).then_some(0.0),
                None => None,
            }
        }
        (Some(_), _) => None,
    })
}

/// Not upstream (#20373): a proved bound on the distance from every point of the curve `cn`
/// over `range` to the net `net` over its parameter box, for a net of degree 1 by 1 with two by
/// two control points of one positive weight: the bilinear `S(a, b) = P00 + a E1 + b E2 + a b T`
/// over `a, b` in `[0, 1]` (`E1 = P10 - P00`, `E2 = P01 - P00`, `T` the twist `P11 - P10 - P01 +
/// P00`; a plane's net has `T` zero up to the rounding of its corners).
///
/// A rational curve of positive weights is at each parameter a convex combination of the
/// control points whose basis functions do not vanish there: over `range`, of those `P_i`
/// whose knot span `[u_i, u_{i+p+1}]` meets it. The orthogonal projection onto the plane
/// through `P00` spanned by `E1, E2` is affine, so the projection `F(t)` of the curve's point
/// `C(t)` has the same convex combination of the control points' projections' parameters
/// `(a_i, b_i)`, and lies in `[0, 1]^2` when each of those does. `S(a(t), b(t))` is then a
/// point of the net over its box, and
///
/// `dist(C(t), S) <= |C(t) - F(t)| + |a b| |T| <= max_i |N . (P_i - P00)| / |N| + |T|`
///
/// (`N = E1 x E2`; `|N . (C - P00)|` is the convex combination of the control points' values,
/// at most the largest). Every quantity is enclosed in outward-rounded interval arithmetic
/// from the stored homogeneous data (the points `P = (x w, y w, z w) / w`), so the bound counts
/// the rounding; the parameters `(a_i, b_i)` are `((d x E2) . N, (E1 x d) . N) / |N|^2` for
/// `d = P_i - P00`.
///
/// `None` (the caller bisects instead) for any other net, an empty, unordered or not finite
/// `range`, a weight of the curve's that is not positive or not finite, a degenerate net (`|N|^2`
/// not positive), a projected control point not inside the box, or a bound that is not finite.
pub(crate) fn plane_gap_bound(cn: &NurbsCurve, net: &Nurbs, [lo, hi]: [f64; 2]) -> Option<f64> {
    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return None;
    }
    let ([p00, e1, e2], twist) = bilinear_net(net)?;
    let normal = cross(e1, e2);
    let nn = dot(normal, normal);
    if !nn.is_positive() {
        return None;
    }
    let length = nn.sqrt();
    let inside = |x: Ivl| x.lo >= 0.0 && x.hi <= 1.0;
    let mut worst = 0.0_f64;
    let mut any = false;
    for i in 0..cn.n {
        let (Some(&a), Some(&b)) = (cn.u.get(i), cn.u.get(i + cn.p + 1)) else {
            return None;
        };
        // (only control points whose basis function may not vanish somewhere in `range`)
        if !(a <= hi && b >= lo) {
            continue;
        }
        let s = cn.pw.get(4 * i..4 * i + 4)?;
        let q = point_of([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?])?;
        let d = minus(q, p00);
        let alpha = dot(cross(d, e2), normal) / nn;
        let beta = dot(cross(e1, d), normal) / nn;
        if !(inside(alpha) && inside(beta)) {
            return None;
        }
        let height = Ivl::from(dot(normal, d).mag()) / length;
        if !height.is_finite() {
            return None;
        }
        worst = worst.max(height.hi);
        any = true;
    }
    let bound = (Ivl::from(worst) + Ivl::from(twist)).hi;
    (any && bound.is_finite()).then_some(bound)
}

/// Not upstream (#20373): a proved bound on the trim image gap of [`trim_image_gap_bound_within`]
/// (`max |C(ψ(s)) - S(W(s))|` over `range` for a continuous `ψ` of `range` onto itself with
/// its ends fixed) of the curve data `cn` against the trim data `wn` on the net `net`, where
/// the image `S(W)` is, up to a plane net's twist, a curve with the same rational structure as
/// the curve: then each of its points is the same convex combination of its control points
/// `D_i` as the curve's corresponding point is of the curve's `C_i`, and the gap is at most
/// `max_i |C_i - D_i|`. Two cases, each with every weight positive:
///
/// - **A trim on a plane with the curve's knots and weights** (bit for bit): the net bilinear
///   as [`plane_gap_bound`] takes it, `S(a, b) = F(a, b) + a b T` with `F` affine. `F(W)` is
///   the rational curve with control points `F(q_i)` and the trim's weights, the curve's, over
///   the curve's knots, so `C(t) - F(W(t)) = Σ R_i(t) (C_i - F(q_i))` with `R_i >= 0`
///   summing to 1, and `|a b T| <= |T|` where every `q_i` (the trim's points in the net's box
///   fractions) is in `[0, 1]^2`, so the trim is (convex hull). `ψ` is the identity; only
///   the control points whose span meets `range` count.
/// - **A trim of degree 1 along the whole `u` side of a net of degree 1 in `v`** (or along the
///   `v` side of a net of degree 1 in `u`, taken on the net with `u` and `v` swapped,
///   `swapped_uv`: an extrude's side as the stitch's orientation leaves it, #20373): `W(s)` runs
///   from `(u_a, v)` to `(u_b, v)` at a constant `v` (the trim's weights 1, so `u(s)` is linear
///   and the `v` exact), `[u_a, u_b]` within the net's `u` domain `[u_0, u_1]` in either
///   direction (one running from `u_1`'s end compared with the row backwards), and `range`
///   the whole domain of both the trim and the curve. Where `[u_a, u_b]` falls short of `[u_0, u_1]`
///   the bound adds the row's speed times the shortfall (`row_lipschitz`). The net's row at `v` has control points `D_i = (1 - β)
///   P_i0 + β P_i1` (`β` the fraction of `v` in the net's `v` domain), weights `w_i0 = w_i1`,
///   those of the curve (bit for bit), and the curve's degree and number of points. Both
///   knot vectors clamped, with every interior knot of multiplicity the degree, each is a
///   chain of rational Bézier segments, the `j`-th of the row's and the curve's with the same
///   weights; `ψ` takes `s` to the curve's parameter at the same fraction of the `j`-th
///   segment as `u(s)` is of the row's (continuous and increasing, its ends fixed), and each
///   segment's points are the same Bernstein combination of their control points.
/// - **A trim that is its curve taken back through the net** (#22930): the curve and the
///   trim chains of rational Bézier segments over the same range, on a net of rational
///   Bézier patches; the net's patch composed with each segment of the trim is a rational
///   polynomial, and its difference with the curve's segment is bounded by its Bernstein
///   coefficients ([`composed_trim_gap_bound`]). `ψ` is the identity, so the bound is also
///   one at equal parameters.
///
/// Every quantity is enclosed in outward-rounded interval arithmetic from the stored data, so
/// the bound counts the rounding. `None` (the caller bisects) for any other structure.
/// (On a kernel that is never cancelled, so its only error does not arise.)
#[cfg(test)]
pub(crate) fn structured_trim_gap_bound(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    range: [f64; 2],
) -> Option<f64> {
    structured_trim_gap_bound_as(&Kernel::default(), cn, wn, net, range, false)
        .ok()
        .flatten()
}

/// [`structured_trim_gap_bound`], or with `same_parameter` (#22034) a bound on the gap at
/// equal parameters, `max |C(s) - S(W(s))|` over `range` (the gap
/// [`trim_same_parameter_gap_bound_within`] bounds): the first case's `ψ` is the identity, so
/// its bound is that gap's already; the second case adds how far its `ψ` moves the curve's
/// parameter ([`iso_row_gap_bound`]).
///
/// # Errors
///
/// The kernel's cancelled status (the third case polls it on each span).
fn structured_trim_gap_bound_as(
    k: &Kernel,
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    [lo, hi]: [f64; 2],
    same_parameter: bool,
) -> Result<Option<f64>> {
    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return Ok(None);
    }
    if cn.pw.len() != 4 * cn.n || wn.pw.len() != 4 * wn.n {
        return Ok(None);
    }
    // (a plane net: the curve's own structure; where that does not apply, the iso case below
    // may)
    if let Some(bound) = bilinear_trim_gap_bound(cn, wn, net, [lo, hi]) {
        return Ok(Some(bound));
    }
    // (an iso line along the `u` side of a net of degree 1 in `v`, or along a linear
    // ruling of one of degree 1 in `v`, or along the `v` side / ruling of one of degree 1
    // in `u`: the same line on the net with `u` and `v` swapped; at equal parameters also
    // one along the net's first or last row or column, whatever its degree across it,
    // [`end_row`])
    if net.q == 1 || same_parameter {
        if let Some(bound) = iso_row_gap_bound(cn, wn, net, [lo, hi], same_parameter) {
            return Ok(Some(bound));
        }
        if net.q == 1 {
            if let Some(bound) = iso_ruling_gap_bound(cn, wn, net, [lo, hi]) {
                return Ok(Some(bound));
            }
        }
    }
    if net.p == 1 || same_parameter {
        if let Some((swapped, sw)) = swapped_uv(k, net, wn)? {
            if let Some(bound) = iso_row_gap_bound(cn, &sw, &swapped, [lo, hi], same_parameter) {
                return Ok(Some(bound));
            }
            if swapped.q == 1 {
                if let Some(bound) = iso_ruling_gap_bound(cn, &sw, &swapped, [lo, hi]) {
                    return Ok(Some(bound));
                }
            }
        }
    }
    // (#22930: a trim that is its curve taken back through the net, a Bézier chain over the
    // curve's range, at equal parameters, so for either question)
    composed_trim_gap_bound(k, cn, wn, net, [lo, hi])
}

/// Not upstream (#20373): an enclosure `(lo, hi)` of the exact product `a w`: the rounded
/// product twice where it is exact, the outward-rounded interval product otherwise. The
/// product `r = fl(a w)` is exact where `a` is zero, or where the fused residual
/// `fma(a, w, -r)` (the exact `a w - r` rounded once) is zero and the residual cannot have
/// rounded to zero: with `|r| >= 2^-969` the exact product's lowest bit is at least
/// `2^-1074`, the smallest subnormal, so the residual is representable and the fused one is
/// it. Below that (`|r|` in `[2^-970, 2^-969)` has a lowest bit down to `2^-1075`) a
/// residual of `2^-1075` ties to the even `0` (#20373 review r4: `a = w 2^971 = 2 - 2^-52`,
/// `r = (2 - 2^-51) 2^-970`, `a w - r = 2^-1075`, the fused residual `0`).
fn product_enclosure(a: f64, w: f64) -> (f64, f64) {
    let r = a * w;
    let exact = a == 0.0
        || (r.is_finite()
            && r.abs() >= 2.0 * f64::MIN_POSITIVE / f64::EPSILON
            && a.mul_add(w, -r) == 0.0);
    if exact {
        (r, r)
    } else {
        let enclosed = Ivl::from(a) * Ivl::from(w);
        (enclosed.lo, enclosed.hi)
    }
}

/// The first case of [`structured_trim_gap_bound`]: a trim on a bilinear net with the curve's
/// knots and weights. Every trim point `q_i = (x_i, y_i) / w_i` must lie in the net's box
/// `[u_0, u_1] x [v_0, v_1]` (the convex hull, so `|a b T| <= |T|`); that is decided from the
/// stored data, `u_0 w_i <= x_i <= u_1 w_i` (and so in `v`, `w_i > 0`): exactly for `w_i = 1`
/// and for a product that rounds to itself (a zero factor, or a zero fused residual),
/// otherwise with the product enclosed (outward-rounded, so a point is taken as inside only
/// where it is). A point on the box's edge (an extrude's side, whose trims run along its net's
/// edges: #20373) is inside; an enclosure of its fraction `(x_i / w_i - u_0) / (u_1 - u_0)`
/// rounds past `[0, 1]`, so the fractions only enclose `F(q_i)`. `None` where it does not apply.
fn bilinear_trim_gap_bound(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    [lo, hi]: [f64; 2],
) -> Option<f64> {
    let point = |pw: &[f64], i: usize| -> Option<(V3<Ivl>, f64)> {
        let s = pw.get(4 * i..4 * i + 4)?;
        let [x, y, z, w] = [*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?];
        Some((point_of([x, y, z, w])?, w))
    };
    {
        let (corners, twist) = bilinear_net(net)?;
        if !(wn.p == cn.p && wn.n == cn.n && wn.u == cn.u) {
            return None;
        }
        let [p00, e1, e2] = corners;
        let (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) =
            (net.u.first(), net.u.last(), net.v.first(), net.v.last())
        else {
            return None;
        };
        let (du, dv) = (Ivl::from(u1) - Ivl::from(u0), Ivl::from(v1) - Ivl::from(v0));
        if !(du.is_positive() && dv.is_positive()) {
            return None;
        }
        // (`x / w` in `[a, b]` for `w > 0`, from the stored `x` and `w`: `a w <= x <= b w`,
        // each product compared exactly where it rounds to itself, enclosed otherwise)
        let within = |x: f64, w: f64, a: f64, b: f64| {
            if !(w > 0.0 && w.is_finite()) {
                return false;
            }
            if w == 1.0 {
                return a <= x && x <= b;
            }
            product_enclosure(a, w).1 <= x && x <= product_enclosure(b, w).0
        };
        let mut worst = 0.0_f64;
        let mut any = false;
        for i in 0..cn.n {
            let (Some(&a), Some(&b)) = (cn.u.get(i), cn.u.get(i + cn.p + 1)) else {
                return None;
            };
            let (c, wc) = point(&cn.pw, i)?;
            let (q, wq) = point(&wn.pw, i)?;
            if wc.to_bits() != wq.to_bits() {
                return None;
            }
            // (every point of the trim: the hull's, so the twist term is at most `|T|`)
            let s = wn.pw.get(4 * i..4 * i + 2)?;
            if !(within(*s.first()?, wq, u0, u1) && within(*s.get(1)?, wq, v0, v1)) {
                return None;
            }
            let alpha = (q.x - Ivl::from(u0)) / du;
            let beta = (q.y - Ivl::from(v0)) / dv;
            if !(a <= hi && b >= lo) {
                continue;
            }
            let f = plus(plus(p00, scaled(e1, alpha)), scaled(e2, beta));
            worst = worst.max(norm_upper(minus(c, f))?);
            any = true;
        }
        let bound = (Ivl::from(worst) + Ivl::from(twist)).hi;
        (any && bound.is_finite()).then_some(bound)
    }
}

/// The second case of [`structured_trim_gap_bound`]: a trim of degree 1 along the `u` side of
/// the net `net`, of degree 1 in `v`.
///
/// With `same_parameter` (#22034), a bound at equal parameters instead:
/// `|C(s) - S(W(s))| <= |C(s) - C(ψ(s))| + |C(ψ(s)) - S(W(s))|`, the second term the bound
/// above. `τ(u(s))` (the trim's `u` mapped linearly onto the whole side, as the slip below
/// takes it) is linear in `s`, from one end of the side at `lo` to the other at `hi`, and `ψ`
/// maps each row segment's fraction linearly onto the curve segment's, so `s - ψ(s)` is linear
/// over each segment and largest in size at one of their ends: at the curve's knot `t_j`,
/// `ψ(s_j) = t_j` for the `s_j` at which `τ(u(s))` reaches the row's knot facing it
/// ([`psi_shift`]). With `L` a bound on the curve's speed ([`row_lipschitz`] of the curve's
/// own points), the first term is at most `L max_j |s_j - t_j|`.
fn iso_row_gap_bound(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    [lo, hi]: [f64; 2],
    same_parameter: bool,
) -> Option<f64> {
    let point = |pw: &[f64], i: usize| -> Option<(V3<Ivl>, f64)> {
        let s = pw.get(4 * i..4 * i + 4)?;
        let [x, y, z, w] = [*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?];
        Some((point_of([x, y, z, w])?, w))
    };
    if cn.pw.len() != 4 * cn.n || wn.pw.len() != 4 * wn.n {
        return None;
    }
    // (at equal parameters, a trim along the net's first or last row is taken whatever the
    // net's degree in `v` ([`end_row`]); the bound of [`structured_trim_gap_bound`] keeps
    // the nets of degree 1 in `v` it always took, so the bounds it gives are unchanged)
    let two_rows = net.q == 1 && net.nv == 2;
    if !(wn.p == 1 && wn.n == 2 && net.p == cn.p && net.nu == cn.n && (two_rows || same_parameter))
    {
        return None;
    }
    if net.pw.len() != 4 * net.nu * net.nv {
        return None;
    }
    let ends =
        |k: &[f64], p: usize, n: usize| -> Option<[f64; 2]> { Some([*k.get(p)?, *k.get(n)?]) };
    if ends(&wn.u, wn.p, wn.n)? != [lo, hi] {
        return None;
    }
    // (the curve's points and knots over `[lo, hi]`: its own where its domain is `[lo, hi]`,
    // and at equal parameters a line's piece over `[lo, hi]` of a longer domain, [`line_piece`])
    let (curve, knots) = if ends(&cn.u, cn.p, cn.n)? == [lo, hi] {
        let points = (0..cn.n)
            .map(|i| point(&cn.pw, i))
            .collect::<Option<Vec<_>>>()?;
        (points, cn.u.clone())
    } else if same_parameter {
        line_piece(cn, [lo, hi])?
    } else {
        return None;
    };
    let raw = |i: usize| -> Option<[f64; 4]> {
        let s = wn.pw.get(4 * i..4 * i + 4)?;
        Some([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?])
    };
    let ([u_a, v_a, _, w_a], [u_b, v_b, _, w_b]) = (raw(0)?, raw(1)?);
    let (Some(&nu0), Some(&nu1), Some(&nv0), Some(&nv1)) =
        (net.u.first(), net.u.last(), net.v.first(), net.v.last())
    else {
        return None;
    };
    // (a trim running against the side's `u`, from `u_1`'s end to `u_0`'s, runs the row
    // backwards: the curve's `i`-th point then faces the row's `n - 1 - i`-th, the row's
    // segments taken in the reverse order)
    let rev = u_a > u_b;
    let (u_lo, u_hi) = if rev { (u_b, u_a) } else { (u_a, u_b) };
    if !(w_a == 1.0 && w_b == 1.0 && nu0 <= u_lo && u_lo < u_hi && u_hi <= nu1) {
        return None;
    }
    // (at equal parameters, a trim along the row at about the row's own parameter, on a curve
    // with the row's knots: `S(W(s))` is the row at `s` but for how far the trim's parameter
    // and its `v` stand off it, which the row's speed and the net's spread across its rows
    // bound, so no Bézier chain is needed ([`row_parameter_shift`]); taken only where the
    // chains are not, so the bounds the chains give stay as they were)
    let chains = bezier_chain(&knots, cn.p, cn.n) && bezier_chain(&net.u, net.p, net.nu);
    let own_parameter = if chains || !same_parameter {
        None
    } else {
        row_parameter_shift(&knots, &net.u, [lo, hi], [u_a, u_b], rev)
    };
    // (a trim whose `v` drifts along it: only on a net of two rows, whose `v` is linear)
    let drift = v_a != v_b;
    if !((chains && !drift) || own_parameter.is_some_and(|_| !drift || two_rows)) {
        return None;
    }
    let mut worst = 0.0_f64;
    let row = if two_rows {
        let clamped_v = matches!(net.v.as_slice(), [a, b, c, d] if a == b && b < c && c == d);
        if !(clamped_v && nv0 <= v_a && v_a <= nv1 && nv0 <= v_b && v_b <= nv1) {
            return None;
        }
        // (`nv0 <= v_a <= nv1` exactly, so the true `beta` is in `[0, 1]` as well as in the
        // enclosure, whose outward rounding can pass an end by an ulp: the trim at the side's
        // top, `v_a == nv1`, encloses `beta` as `[1 - ulp, 1 + ulp]`)
        let beta = (Ivl::from(v_a) - Ivl::from(nv0)) / (Ivl::from(nv1) - Ivl::from(nv0));
        let beta = Ivl::new(beta.lo.max(0.0), beta.hi.min(1.0));
        if beta.lo.is_nan() || beta.hi.is_nan() || beta.lo > beta.hi {
            return None;
        }
        let one_less = Ivl::from(1.0) - beta;
        let mut row = Vec::new();
        for j in 0..net.nu {
            let (p0, w0) = point(&net.pw, 2 * j)?;
            let (p1, w1) = point(&net.pw, 2 * j + 1)?;
            if w0.to_bits() != w1.to_bits() {
                return None;
            }
            row.push((plus(scaled(p0, one_less), scaled(p1, beta)), w0));
        }
        row
    } else {
        end_row(net, v_a)?
            .into_iter()
            .map(|i| point(&net.pw, i))
            .collect::<Option<Vec<_>>>()?
    };
    for (i, &(c, wc)) in curve.iter().enumerate() {
        let &(d, w) = row.get(if rev { cn.n.checked_sub(1 + i)? } else { i })?;
        if w.to_bits() != wc.to_bits() {
            return None;
        }
        worst = worst.max(norm_upper(minus(c, d))?);
    }
    // (a trim whose ends fall short of the side's, by `slip` in `u` at most, an ulp in the
    // extrudes of #20373: its image is the row over `[u_a, u_b]`, and the row at `u` is
    // within `L |u - τ(u)| <= L slip` of the row at `τ(u)`, `τ` the linear map of
    // `[u_a, u_b]` onto the whole side keeping its direction, which the bound above holds
    // for)
    if let Some(shift) = own_parameter {
        // (about the row's own parameter: the row at the trim's `u(s)` is within the row's
        // speed times `shift` of the row at `s` (or `lo + hi - s`), the point the curve's is
        // compared with above; `ψ` is the identity)
        if shift > 0.0 {
            let speed = spline_speed(&row, &net.u, net.p)?;
            worst = (Ivl::from(worst) + Ivl::from(speed) * Ivl::from(shift)).hi;
        }
        // (a `v` that drifts from `v_a` to `v_b`: on two rows of equal weights the net at `v` is
        // `(1 - β) R_0 + β R_1` at every `u`, so moving `β` moves the point by `|Δβ|` times
        // `|R_1 - R_0| = |Σ R_j (P_j1 - P_j0)| <= max_j |P_j1 - P_j0|`)
        if drift {
            let mut spread = 0.0_f64;
            for j in 0..net.nu {
                let (p0, _) = point(&net.pw, 2 * j)?;
                let (p1, _) = point(&net.pw, 2 * j + 1)?;
                spread = spread.max(norm_upper(minus(p1, p0))?);
            }
            let moved =
                ((Ivl::from(v_b) - Ivl::from(v_a)) / (Ivl::from(nv1) - Ivl::from(nv0))).mag();
            worst = (Ivl::from(worst) + Ivl::from(spread) * Ivl::from(moved)).hi;
        }
        return worst.is_finite().then_some(worst);
    }
    let slip = (Ivl::from(u_lo) - Ivl::from(nu0))
        .hi
        .max((Ivl::from(nu1) - Ivl::from(u_hi)).hi);
    if slip > 0.0 {
        let lip = row_lipschitz(&row, &net.u, net.p)?;
        worst = (Ivl::from(worst) + Ivl::from(lip) * Ivl::from(slip)).hi;
    }
    if same_parameter {
        let shift = psi_shift(&knots, &net.u, [nu0, nu1], [lo, hi], rev)?;
        if shift > 0.0 {
            let lip = row_lipschitz(&curve, &knots, cn.p)?;
            worst = (Ivl::from(worst) + Ivl::from(lip) * Ivl::from(shift)).hi;
        }
    }
    worst.is_finite().then_some(worst)
}

/// A degree-one trim on an end row of a net with its original knots.
/// `Nurbs::of` can group nearby knots. A row proof uses the stored basis, so that grouped
/// net cannot stand in for the surface even if their probe points nearly agree.
fn trim_on_exact_end_row(
    k: &Kernel,
    surface: &Surface,
    wn: &NurbsCurve,
    net: &Nurbs,
) -> Result<bool> {
    let [u0, v0, _, w0, u1, v1, _, w1] = wn.pw.as_slice() else {
        return Ok(false);
    };
    let at_end = |a: &f64, b: &f64, knots: &[f64]| {
        a == b && (knots.first() == Some(a) || knots.last() == Some(a))
    };
    let on_end =
        wn.p == 1 && *w0 == 1.0 && *w1 == 1.0 && (at_end(v0, v1, &net.v) || at_end(u0, u1, &net.u));
    if !on_end {
        return Ok(false);
    }
    // (an error making the stored spline is no reason to fail the bound: the pair goes on to
    // the existing bisection as on main, and only a cancellation passes up)
    let spline = match crate::surface::surface::exact_pieces::exact_nurbs_surface(k, surface) {
        Ok(spline) => spline,
        Err(e) if e.is_cancelled() => return Err(e),
        Err(_) => return Ok(false),
    };
    Ok(spline
        .as_deref()
        .and_then(|surface| surface.gw_nurb())
        .is_some_and(|stored| {
            stored.u_knots() == net.u.as_slice() && stored.v_knots() == net.v.as_slice()
        }))
}

/// An upper bound on the speed `|r'|` of the polynomial B-spline with the control points `row`
/// (every weight 1) of degree `p` over the knots `k`, whatever the knots' multiplicities, for
/// [`iso_row_gap_bound`]: `r'` is the B-spline of degree `p - 1` with the control points
/// `Q_i = p (D_(i+1) - D_i) / (k_(i+p+1) - k_(i+1))` (a span of zero length gives none), so
/// `|r'| <= max_i |Q_i|` (its basis is non-negative and sums to 1). `None` for a weight other
/// than 1, data not of that shape or a bound that is not finite.
fn spline_speed(row: &[(V3<Ivl>, f64)], k: &[f64], p: usize) -> Option<f64> {
    if p == 0 || k.len() != row.len().checked_add(p + 1)? {
        return None;
    }
    if row.iter().any(|&(_, w)| w.to_bits() != 1.0_f64.to_bits()) {
        return None;
    }
    let mut most = 0.0_f64;
    for (i, pair) in row.windows(2).enumerate() {
        let (Some(&(d0, _)), Some(&(d1, _))) = (pair.first(), pair.get(1)) else {
            return None;
        };
        let span = Ivl::from(*k.get(i + p + 1)?) - Ivl::from(*k.get(i + 1)?);
        if span.hi <= 0.0 {
            continue;
        }
        if !span.is_positive() {
            return None;
        }
        let q = Ivl::from(p as f64) * Ivl::from(norm_upper(minus(d1, d0))?) / span;
        most = most.max(q.hi);
    }
    most.is_finite().then_some(most)
}

/// How far the degree-1 trim from `u_a` to `u_b` over `[lo, hi]` (weights 1) stands off a
/// row of knots `row` at the row's own parameter, on a curve of knots `curve`, for
/// [`iso_row_gap_bound`] at equal parameters: a proved bound on `|u(s) - τ(s)|` over `[lo, hi]`,
/// with `τ(s) = s` where the two knot vectors are equal bit for bit, or `τ(s) = lo + hi - s` for
/// a trim running the row backwards (`rev`) where the curve's knots are the row's reflected,
/// `c_j = lo + hi - r_(m - j)`, each computed exactly. `0` where the trim's ends are `τ`'s,
/// bit for bit. `None` for knots that do not match, or a `u` that leaves `[lo, hi]`.
///
/// The trim's `u` is `((hi - s) u_a + (s - lo) u_b) / (hi - lo)` and `τ` is affine, so
/// `u(s) - τ(s)` is affine and largest in size at an end: the bound is the larger of the two
/// ends' offsets. The row at `τ(s)` is a B-spline in `s` on the curve's own knots (the row
/// reflected: its points reversed), of the curve's degree and number of points, so
/// `C(s) - S(u(s), v) = Σ R_i(s) (C_i - D_i) + (R(τ(s)) - R(u(s)))` with the basis `R_i >= 0`
/// summing to 1 where the weights agree (bit for bit, as the caller checks): at most
/// `max_i |C_i - D_i|` plus the row's speed times this bound, whatever the knots'
/// multiplicities. A loft's rails (cubic, C2 through its sections) are rows of their walls'
/// nets on the nets' own knots, no Bézier chain, and the trims a boolean drops onto them stand
/// about 1e-10 off: a joined circular pattern of a lofted pleat bisected every copy of such a
/// trim each union carries down to just under its tolerance (30 to 50 ms each, 4.5e-6 proved of
/// a gap under 1e-13).
fn row_parameter_shift(
    curve: &[f64],
    row: &[f64],
    [lo, hi]: [f64; 2],
    [u_a, u_b]: [f64; 2],
    rev: bool,
) -> Option<f64> {
    if curve.len() != row.len() || lo.partial_cmp(&hi) != Some(std::cmp::Ordering::Less) {
        return None;
    }
    let bits = |a: f64, b: f64| a.to_bits() == b.to_bits();
    let (u_lo, u_hi) = if rev { (u_b, u_a) } else { (u_a, u_b) };
    if !(lo <= u_lo && u_hi <= hi) {
        return None;
    }
    let matched = if rev {
        // `a + b` where it is exact (the rounding error of the sum, Knuth's two-sum, is zero)
        let exact_sum = |a: f64, b: f64| -> Option<f64> {
            let s = a + b;
            let bb = s - a;
            let err = (a - (s - bb)) + (b - bb);
            (s.is_finite() && err == 0.0).then_some(s)
        };
        let ends = exact_sum(lo, hi)?;
        curve
            .iter()
            .zip(row.iter().rev())
            .all(|(&c, &r)| exact_sum(ends, -r).is_some_and(|m| bits(m, c)))
    } else {
        curve.iter().zip(row).all(|(&c, &r)| bits(c, r))
    };
    if !matched {
        return None;
    }
    // (`τ(lo)` and `τ(hi)`: the row's ends, in the trim's direction)
    let (t_a, t_b) = if rev { (hi, lo) } else { (lo, hi) };
    if bits(u_a, t_a) && bits(u_b, t_b) {
        return Some(0.0);
    }
    let off = |a: f64, b: f64| (Ivl::from(a) - Ivl::from(b)).mag();
    let shift = off(u_a, t_a).max(off(u_b, t_b));
    shift.is_finite().then_some(shift)
}

/// An analytic bound for a degree-1 trim along a constant-`u` ruling of a net of degree 1
/// in `v` (`net.q == 1`, `net.nv == 2`, equal weights along `v`) paired with a degree-1 3D
/// curve (e.g. cylinder, cone, or linear extrusion seam/tangency edges). Because the two `v`
/// rows share weights `w(i, 0) == w(i, 1)`, the rational denominator `W(u)` is independent of
/// `v`, so `S(u_a, v)` is affine in `v`; both `C(s)` and `S(W(s))` are affine in `s` on
/// `[lo, hi]`, and by convexity of the Euclidean norm
/// `|C(s) - S(W(s))| <= max(|C(lo) - S(u_a, v(lo))|, |C(hi) - S(u_a, v(hi))|)`.
#[allow(clippy::float_cmp)] // exact bit equality of clamped knots, unit weights, constant u
fn iso_ruling_gap_bound(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    [lo, hi]: [f64; 2],
) -> Option<f64> {
    if !(cn.p == 1 && cn.n == 2 && wn.p == 1 && wn.n == 2 && net.q == 1 && net.nv == 2) {
        return None;
    }
    if net.p == 0 || net.nu == 0 || net.u.len() != net.nu + net.p + 1 {
        return None;
    }
    if cn.pw.len() != 8 || wn.pw.len() != 8 || net.pw.len() != 4 * net.nu * 2 {
        return None;
    }
    let clamped_containing = |k: &[f64]| -> Option<[f64; 2]> {
        match k {
            [a, b, c, d] if *a == *b && *c == *d && *a <= lo && hi <= *d && *a < *d => {
                Some([*a, *d])
            }
            _ => None,
        }
    };
    let [c_lo, c_hi] = clamped_containing(&cn.u)?;
    let [w_lo, w_hi] = clamped_containing(&wn.u)?;
    let clamped_v = matches!(net.v.as_slice(), [a, b, c, d] if a == b && b < c && c == d);
    if !clamped_v {
        return None;
    }
    let (&nu0, &nu1, &nv0, &nv1) = (
        net.u.get(net.p)?,
        net.u.get(net.nu)?,
        net.v.first()?,
        net.v.last()?,
    );
    let raw = |pw: &[f64], i: usize| -> Option<[f64; 4]> {
        let s = pw.get(4 * i..4 * i + 4)?;
        Some([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?])
    };
    let (c0_raw, c1_raw) = (raw(&cn.pw, 0)?, raw(&cn.pw, 1)?);
    let ([_, _, _, w_c0], [_, _, _, w_c1]) = (c0_raw, c1_raw);
    let ([u_a, v_a, _, w_a], [u_b, v_b, _, w_b]) = (raw(&wn.pw, 0)?, raw(&wn.pw, 1)?);
    if !(w_c0 == 1.0 && w_c1 == 1.0 && w_a == 1.0 && w_b == 1.0) {
        return None;
    }
    if !(u_a == u_b
        && nu0 <= u_a
        && u_a <= nu1
        && nv0 <= v_a
        && v_a <= nv1
        && nv0 <= v_b
        && v_b <= nv1)
    {
        return None;
    }
    // Equal weights along `v` guarantee `S(u_a, v)` is affine in `v`.
    let mut row0_pw = Vec::new();
    let _ = row0_pw.try_reserve(4 * net.nu);
    let mut row1_pw = Vec::new();
    let _ = row1_pw.try_reserve(4 * net.nu);
    for i in 0..net.nu {
        let p0 = net.pw.get(4 * (2 * i)..4 * (2 * i) + 4)?;
        let p1 = net.pw.get(4 * (2 * i + 1)..4 * (2 * i + 1) + 4)?;
        let (&w0, &w1) = (p0.get(3)?, p1.get(3)?);
        if !(w0.is_finite() && w0 > 0.0 && w0.to_bits() == w1.to_bits()) {
            return None;
        }
        row0_pw.extend_from_slice(p0);
        row1_pw.extend_from_slice(p1);
    }
    let row0 = NurbsCurve {
        p: net.p,
        n: net.nu,
        u: net.u.clone(),
        pw: row0_pw,
    };
    let row1 = NurbsCurve {
        p: net.p,
        n: net.nu,
        u: net.u.clone(),
        pw: row1_pw,
    };
    let at_u = Ivl::from(u_a);
    let s0 = *curve_derivs_over(&row0, at_u, 0, None).ok()?.first()?;
    let s1 = *curve_derivs_over(&row1, at_u, 0, None).ok()?.first()?;
    let dv = Ivl::from(nv1) - Ivl::from(nv0);
    if !dv.is_positive() {
        return None;
    }
    let frac = |s: f64, a: f64, b: f64| -> Option<Ivl> {
        if s == a {
            return Some(Ivl::from(0.0));
        }
        if s == b {
            return Some(Ivl::from(1.0));
        }
        let span = Ivl::from(b) - Ivl::from(a);
        if !span.is_positive() {
            return None;
        }
        let t = (Ivl::from(s) - Ivl::from(a)) / span;
        let t = Ivl::new(t.lo.max(0.0), t.hi.min(1.0));
        (!t.lo.is_nan() && !t.hi.is_nan() && t.lo <= t.hi).then_some(t)
    };
    let lerp_v3 = |p0: V3<Ivl>, p1: V3<Ivl>, t: Ivl| {
        let one_less = Ivl::from(1.0) - t;
        plus(scaled(p0, one_less), scaled(p1, t))
    };
    let lerp_ivl = |a: f64, b: f64, t: Ivl| {
        let one_less = Ivl::from(1.0) - t;
        one_less * Ivl::from(a) + t * Ivl::from(b)
    };
    let blend = |v: Ivl| -> Option<V3<Ivl>> {
        let b = (v - Ivl::from(nv0)) / dv;
        let b = Ivl::new(b.lo.max(0.0), b.hi.min(1.0));
        if b.lo.is_nan() || b.hi.is_nan() || b.lo > b.hi {
            return None;
        }
        Some(lerp_v3(s0, s1, b))
    };
    let (v_lo, v_hi) = if [w_lo, w_hi] == [lo, hi] {
        (Ivl::from(v_a), Ivl::from(v_b))
    } else {
        (
            lerp_ivl(v_a, v_b, frac(lo, w_lo, w_hi)?),
            lerp_ivl(v_a, v_b, frac(hi, w_lo, w_hi)?),
        )
    };
    let sa = blend(v_lo)?;
    let sb = blend(v_hi)?;
    let (c0_pt, c1_pt) = (point_of(c0_raw)?, point_of(c1_raw)?);
    let (ca, cb) = if [c_lo, c_hi] == [lo, hi] {
        (c0_pt, c1_pt)
    } else {
        (
            lerp_v3(c0_pt, c1_pt, frac(lo, c_lo, c_hi)?),
            lerp_v3(c0_pt, c1_pt, frac(hi, c_lo, c_hi)?),
        )
    };
    let d0 = norm_upper(minus(ca, sa))?;
    let d1 = norm_upper(minus(cb, sb))?;
    let worst = d0.max(d1);
    worst.is_finite().then_some(worst)
}

/// A curve's control points (enclosed) with their weights, and its knots.
type WeightedPiece = (Vec<(V3<Ivl>, f64)>, Vec<f64>);

/// Not upstream (#22034): the piece over `[lo, hi]` of the curve `cn` of degree 1 with two
/// control points of one positive weight (a line's data, whose domain may be far longer than
/// the edge's interval), as its two control points, enclosed, with that weight, and its knots
/// `[lo, lo, hi, hi]`. With equal weights the curve is affine in its parameter,
/// `C(t) = P_0 + (t - a) / (b - a) (P_1 - P_0)` over its domain `[a, b]`, so the piece is the
/// curve of degree 1 from `C(lo)` to `C(hi)` over `[lo, hi]`, at the same parameters. `None`
/// for any other curve, or `[lo, hi]` not within its domain.
fn line_piece(cn: &NurbsCurve, [lo, hi]: [f64; 2]) -> Option<WeightedPiece> {
    if !(cn.p == 1 && cn.n == 2 && cn.pw.len() == 8) {
        return None;
    }
    let (Some(&a), Some(&b)) = (cn.u.get(1), cn.u.get(2)) else {
        return None;
    };
    if !(a < b && a <= lo && lo < hi && hi <= b) {
        return None;
    }
    let at = |i: usize| -> Option<(V3<Ivl>, f64)> {
        let s = cn.pw.get(4 * i..4 * i + 4)?;
        let w = *s.get(3)?;
        Some((point_of([*s.first()?, *s.get(1)?, *s.get(2)?, w])?, w))
    };
    let ((p0, w0), (p1, w1)) = (at(0)?, at(1)?);
    if w0.to_bits() != w1.to_bits() {
        return None;
    }
    let span = Ivl::from(b) - Ivl::from(a);
    let on = |t: f64| {
        plus(
            p0,
            scaled(minus(p1, p0), (Ivl::from(t) - Ivl::from(a)) / span),
        )
    };
    Some((vec![(on(lo), w0), (on(hi), w0)], vec![lo, lo, hi, hi]))
}

/// The corner `P00`, the sides `E1 = P10 - P00`, `E2 = P01 - P00` and an upper bound on the
/// twist `|P11 - P10 - P01 + P00|` of a net of degree 1 by 1 with two by two control points of
/// one positive weight over clamped knots, enclosed; `None` for any other net.
fn bilinear_net(net: &Nurbs) -> Option<([V3<Ivl>; 3], f64)> {
    if !(net.p == 1 && net.q == 1 && net.nu == 2 && net.nv == 2 && net.pw.len() == 16) {
        return None;
    }
    let clamped = |k: &[f64]| matches!(k, [a, b, c, d] if a == b && b < c && c == d);
    if !(clamped(&net.u) && clamped(&net.v)) {
        return None;
    }
    // (the net's control points: u-major, `P_ij` at `(i nv + j) 4`)
    let corner = |i: usize| -> Option<(V3<Ivl>, f64)> {
        let s = net.pw.get(4 * i..4 * i + 4)?;
        let [x, y, z, w] = [*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?];
        Some((point_of([x, y, z, w])?, w))
    };
    let (p00, w00) = corner(0)?;
    let (p01, w01) = corner(1)?;
    let (p10, w10) = corner(2)?;
    let (p11, w11) = corner(3)?;
    if !(w00 == w01 && w00 == w10 && w00 == w11) {
        return None;
    }
    let twist = plus(minus(minus(p11, p10), p01), p00);
    Some(([p00, minus(p10, p00), minus(p01, p00)], norm_upper(twist)?))
}

/// Not upstream (#22930): the largest degree of the difference [`composed_trim_gap_bound`]
/// composes (its work grows with the square of it).
const COMPOSED_MAX_DEGREE: usize = 32;

/// Not upstream (#22930): the third case of [`structured_trim_gap_bound_as`], a bound at equal
/// parameters, `max |C(s) - S(W(s))|` over `range` (with `ψ` the identity, also one of the
/// trim image gap), for a curve and a trim that are chains of rational Bézier segments over
/// the same range ([`bezier_chain`]), on a net that is a chain of rational Bézier patches in
/// both directions, every weight positive. A screw sweep's path on its cylinder piece is one:
/// its trim is the path taken back through the cylinder's net exactly, some 1e-13 from it,
/// where the bisection bounds it under 1e-5 only after some 3000 pieces.
///
/// The bound is taken span by span over the union of the curve's and the trim's breakpoints
/// (#24801: a boolean's trim on a bore's cylinder has 110 segments against its edge curve's
/// 39), each span's part of the curve's segment and of the trim's cut out over it
/// ([`bezier_part`]). On the span `[t_j, t_j+1]` (`s` its fraction), let the trim be
/// `W = (U, V) / Ω` and the patch it lies in `[u_a, u_b] x [v_a, v_b]`, of degrees `p` and
/// `q`, with control points `P_ik` and weights `w_ik`. With `A = U - u_a Ω`, `B = u_b Ω - U`,
/// `E = V - v_a Ω` and `F = v_b Ω - V` (polynomials of the trim's degree `r`), the patch's
/// basis at `W` is `b_ik / ((u_b - u_a)^p (v_b - v_a)^q Ω^(p+q))`, `b_ik = C(p, i) A^i B^(p-i)
/// C(q, k) E^k F^(q-k)`. The common factor cancels, so `S(W) = H / H_w`, `H = Σ w_ik P_ik
/// b_ik`, `H_w = Σ w_ik b_ik`: polynomials of degree `r (p + q)`, in Bernstein form from
/// products of Bernstein forms. With the curve's segment `X / X_w` of degree `d`, `C - S(W) =
/// G / D`, `G = X H_w - H X_w` and `D = X_w H_w`, of degree `d + r (p + q)`. The Bernstein
/// basis is non-negative with sum 1, so `|G| <= max_m |G_m|` and `D >= min_m D_m` over their
/// coefficients, and the gap is at most `max_m |G_m| / min_m D_m` where that minimum is
/// positive. Every coefficient is enclosed in outward-rounded interval arithmetic from the
/// stored data, every point first moved by the segment's first point of the curve (which
/// changes no difference, and keeps the sums small far from the origin).
///
/// The trim's control points must lie in one patch, so that its segment does (convex hull).
/// Where they pass the patch's knots by a rounding (the trim's ends sit on the knots), the
/// segment is bounded for the trim scaled into the patch about its middle `m`,
/// `W~ = m + λ (W - m)` with `λ < 1` (the same weights), plus
/// `|S(W) - S(W~)| <= L_u |u - u~| + L_v |v - v~|`, where `|u - u~| <= (1 - λ) max |u_i - m|`:
/// `u~` lies between `u` and `m`, so the move runs through the spans from the trim's hull to
/// the patch's; the net is continuous across its knots, and `L_u`, `L_v` bound its speed over
/// those patches ([`patch_speeds`]). Only a hull within the patch's neighbours is moved, so
/// that the speeds are taken over a few patches. A trim may pass the net's first or last knot
/// by a rounding only ([`COMPOSED_CUT_PAST`] of the end span; a boolean's trim on a bore's
/// cylinder passes it by an ulp). Its clamped point `W^` lies between `W` and `W~` in the end
/// span, so `|S(W^) - S(W~)| <= L_u |u - u~|` with the end patch's speed; past the end the
/// evaluation runs the end span's polynomial on (`S~`), and `sup |S~(W) - S(W^)|` over the
/// trim's hull is added ([`past_end_slack`], the slack the bisection adds for the same box,
/// [`NetSurface::partials`]), so the bound holds for the point run on and for the clamped one.
/// Further past, a trim is not bounded.
///
/// `Ok(None)` (the caller bisects) for any other structure, a degree past
/// [`COMPOSED_MAX_DEGREE`], or a bound not enclosed.
///
/// # Errors
///
/// The kernel's cancelled status, polled on each span.
fn composed_trim_gap_bound(
    k: &Kernel,
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    range: [f64; 2],
) -> Result<Option<f64>> {
    composed_trim_gap_bound_with(k, cn, wn, net, range, None)
}

/// Not upstream (#17740): how far [`composed_piece_bound`] refines the ratio `G / D` of
/// each piece ([`refined_ratio_bound`]): until the bound is at most `target`, or within `floor`
/// of the largest gap the pieces' ends show, or after `pieces` pieces.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Refine {
    /// The bound below which no piece is cut further.
    pub(crate) target: f64,
    /// How far above the largest end value a bound may stay.
    pub(crate) floor: f64,
    /// The most pieces one piece of the composition is cut into.
    pub(crate) pieces: usize,
}

/// [`composed_trim_gap_bound`], with `refine` each piece's ratio cut down
/// ([`refined_ratio_bound`]); `None` is [`composed_trim_gap_bound`] bit for bit.
///
/// # Errors
///
/// The kernel's cancelled status, polled on each span.
pub(crate) fn composed_trim_gap_bound_with(
    k: &Kernel,
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    range: [f64; 2],
    refine: Option<Refine>,
) -> Result<Option<f64>> {
    let Some((chains, knots)) = composed_inputs(cn, wn, net, range, refine.is_some()) else {
        return Ok(None);
    };
    // (whether each is a Bézier chain, whose segments are its own points, exactly; else
    // [`composed_inputs`] took it clamped, and each span's segment is worked out when the span
    // comes, [`bezier_segment`])
    let curves = [
        (cn, bezier_chain(&cn.u, cn.p, cn.n)),
        (wn, bezier_chain(&wn.u, wn.p, wn.n)),
    ];
    let [curve, trim] = &chains;
    let [lo, hi] = range;
    let same_ends = curve.first() == trim.first() && curve.last() == trim.last();
    let mut breaks: Vec<f64> = curve.iter().chain(trim).copied().collect();
    // (for unequal outer domains, which both cover `range`, and on the near path (#17740),
    // the spans are cut to `[lo, hi]`; for equal ones, the spans meeting `range` are kept)
    if refine.is_some() || !same_ends {
        breaks.retain(|&x| lo < x && x < hi);
        breaks.extend([lo, hi]);
    }
    breaks.sort_by(f64::total_cmp);
    breaks.dedup();
    let mut worst = 0.0_f64;
    let mut any = false;
    for ends in breaks.windows(2) {
        let &[a, b] = ends else {
            return Ok(None);
        };
        // (only the spans that meet `range`: after a cut, every one)
        if !(a < hi && lo < b) {
            continue;
        }
        k.check_cancelled(OP)?;
        let Some(bound) = composed_segment_bound(net, &knots, &chains, curves, [a, b], refine)
        else {
            return Ok(None);
        };
        worst = worst.max(bound);
        any = true;
    }
    Ok((any && worst.is_finite()).then_some(worst))
}

/// Two lists of distinct breakpoints: a curve's and a trim's, or a net's knots in `u` and `v`.
type BreakpointPair = [Vec<f64>; 2];

/// The structure [`composed_trim_gap_bound`] asks of its data: the curve's breakpoints and
/// the trim's, sharing endpoints or both covering `[lo, hi]`, and the net's distinct knots in
/// `u` and `v`, or `None` where it does not apply. With `any_spline` (#17740) a curve or a
/// trim that is not a chain of Bézier segments is taken too ([`clamped`], [`bezier_segment`]
/// works out its segments), and both must cover `[lo, hi]`.
fn composed_inputs(
    cn: &NurbsCurve,
    wn: &NurbsCurve,
    net: &Nurbs,
    [lo, hi]: [f64; 2],
    any_spline: bool,
) -> Option<(BreakpointPair, BreakpointPair)> {
    let degree =
        wn.p.checked_mul(net.p.checked_add(net.q)?)?
            .checked_add(cn.p)?;
    if degree > COMPOSED_MAX_DEGREE || !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return None;
    }
    if cn.pw.len() != 4 * cn.n
        || wn.pw.len() != 4 * wn.n
        || net.pw.len() != 4 * net.nu.checked_mul(net.nv)?
    {
        return None;
    }
    let chain =
        |c: &NurbsCurve| bezier_chain(&c.u, c.p, c.n) || (any_spline && clamped(&c.u, c.p, c.n));
    if !(chain(cn)
        && chain(wn)
        && bezier_chain(&net.u, net.p, net.nu)
        && bezier_chain(&net.v, net.q, net.nv))
    {
        return None;
    }
    let (curve, trim) = (distinct_knots(&cn.u), distinct_knots(&wn.u));
    // (#17740: with `any_spline`, each must cover `[lo, hi]`: an edge on part of its arc's
    // NURBS, whose trim runs over the edge's range only; the spans are then cut to the range,
    // [`composed_trim_gap_bound_with`])
    let covers =
        |b: &[f64]| matches!((b.first(), b.last()), (Some(&d0), Some(&d1)) if d0 <= lo && hi <= d1);
    let covered = covers(&curve) && covers(&trim);
    let same_ends = curve.first() == trim.first() && curve.last() == trim.last();
    if !(covered || (same_ends && !any_spline)) {
        return None;
    }
    let positive = |pw: &[f64]| {
        pw.chunks_exact(4)
            .all(|c| c.iter().all(|x| x.is_finite()) && c.get(3).is_some_and(|&w| w > 0.0))
    };
    if !(positive(&cn.pw) && positive(&wn.pw) && positive(&net.pw)) {
        return None;
    }
    Some((
        [curve, trim],
        [distinct_knots(&net.u), distinct_knots(&net.v)],
    ))
}

/// Not upstream (#17740): whether the knots `u` of a curve of degree `p` with `n` points are
/// clamped, finite and non-decreasing, with every interior knot of multiplicity at most `p`:
/// the curve is continuous, and each span with `u_k < u_(k+1)` is one Bézier segment set by
/// the points `k - p ..= k` ([`bezier_segment`]).
fn clamped(u: &[f64], p: usize, n: usize) -> bool {
    if p == 0 || n <= p || n.checked_add(p).and_then(|m| m.checked_add(1)) != Some(u.len()) {
        return false;
    }
    let mut runs: Vec<(f64, usize)> = Vec::new();
    for &x in u {
        if !x.is_finite() {
            return false;
        }
        match runs.last_mut() {
            Some((y, m)) if *y == x => *m += 1,
            Some((y, _)) if *y > x => return false,
            _ => runs.push((x, 1)),
        }
    }
    let Some((&(_, first), rest)) = runs.split_first() else {
        return false;
    };
    let Some((&(_, last), interior)) = rest.split_last() else {
        return false;
    };
    first == p + 1 && last == p + 1 && interior.iter().all(|&(_, m)| m <= p)
}

/// Not upstream (#17740): the Bézier segment of a curve over its knot span that starts at the
/// distinct knot `a`, as enclosures of its homogeneous points. The curve is a Bézier chain
/// (`chain`), whose segment is its own points, exactly, or else [`clamped`] (the caller
/// checks it once). The span `[a, b]` is `[u_k, u_(k+1)]` with `k` the last knot at `a`, and
/// its segment's `m`-th point is the curve's blossom at `p - m` copies of `a` and `m` of `b`
/// (Piegl and Tiller, The NURBS Book, 5.2: the points knot insertion gives), worked out from
/// the span's `p + 1` points by de Boor's recursion with the `r`-th argument at its `r`-th
/// level. Each step is `α d_i + (1 - α) d_(i-1)` with `α = (t - u_i) / (u_(i+p+1-r) - u_i)`
/// in `[0, 1]` (`t` in the span), enclosed, cut to `[0, 1]` and the result cut to the hull of
/// its two points, so each point is a convex combination of enclosures and is enclosed, and a
/// coordinate the points share (a weight of 1) stays exact. Taken span by span, no rounding
/// carries from one segment to the next: knot insertion along the curve (A5.6) hands each
/// segment's points on to the next, and on a trim of a thousand segments their enclosures grow
/// past what [`fit_in_span`] keeps clear of a knot; and only the spans the bound visits are
/// worked out, after its cancel check. `None` for data not of that shape, or an enclosure not
/// finite.
fn bezier_segment(c: &NurbsCurve, chain: bool, a: f64) -> Option<Vec<[Ivl; 4]>> {
    let (p, n, u) = (c.p, c.n, &c.u);
    let point = |i: usize| -> Option<[Ivl; 4]> {
        let s = c.pw.get(4 * i..4 * i + 4)?;
        Some([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?].map(Ivl::from))
    };
    let knot = |i: usize| u.get(i).copied();
    let k = u.partition_point(|&x| x <= a).checked_sub(1)?;
    let b = knot(k + 1)?;
    if !(p <= k && k < n && knot(k)? == a && a < b) {
        return None;
    }
    let first = k - p;
    if chain {
        return (first..=k).map(point).collect();
    }
    // (`α x + (1 - α) y`, each coordinate cut to the hull of the two)
    let blend = |x: [Ivl; 4], y: [Ivl; 4], t: Ivl| -> [Ivl; 4] {
        let rest = Ivl::from(1.0) - t;
        let mut out = x;
        for ((z, x), y) in out.iter_mut().zip(x).zip(y) {
            let s = t * x + rest * y;
            *z = Ivl {
                lo: s.lo.max(x.lo.min(y.lo)),
                hi: s.hi.min(x.hi.max(y.hi)),
            };
        }
        out
    };
    let mut segment = Vec::new();
    for m in 0..=p {
        let mut d: Vec<[Ivl; 4]> = (first..=k).map(point).collect::<Option<_>>()?;
        for r in 1..=p {
            let t = Ivl::from(if r <= p - m { a } else { b });
            for i in (r..=p).rev() {
                let (lo, hi) = (knot(first + i)?, knot(k + 1 + i - r)?);
                let den = Ivl::from(hi) - Ivl::from(lo);
                if !den.is_positive() {
                    return None;
                }
                let al = (t - Ivl::from(lo)) / den;
                let al = Ivl::new(al.lo.max(0.0), al.hi.min(1.0));
                *d.get_mut(i)? = blend(*d.get(i)?, *d.get(i - 1)?, al);
            }
        }
        segment.push(*d.get(p)?);
    }
    segment
        .iter()
        .all(|x| {
            x.iter()
                .all(|c| c.lo.is_finite() && c.hi.is_finite() && c.lo <= c.hi)
        })
        .then_some(segment)
}

/// The distinct values of the (non-decreasing) knots `k`.
fn distinct_knots(k: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for &x in k {
        if out.last() != Some(&x) {
            out.push(x);
        }
    }
    out
}

/// [`composed_trim_gap_bound`] on the span `[a, b]` of the union of the curve's and the trim's
/// breakpoints `chains`, `knots` the net's distinct knots in `u` and `v`: the parts of the
/// curve's segment and of the trim's over it ([`bezier_part`]), each segment worked out from
/// its curve and whether that is a Bézier chain ([`bezier_segment`]).
///
/// A trim part that crosses a knot line of the net (a trim running round a cylinder
/// crosses its quarter lines) is first cut where it crosses, and the curve's part at the
/// same parameter ([`split_bezier`]), so that each piece lies in one patch: scaling the whole
/// part into one patch instead adds the net's speed times the scaling's move, which for a
/// part well past the knot is far above any tolerance (about 0.2 for the trims of a ring
/// of bores in a drum, whose gap is 5e-6, so each was bisected instead). At most
/// [`COMPOSED_MAX_CUTS`] cuts per span; a piece left across a knot is scaled into its patch
/// as before.
fn composed_segment_bound(
    net: &Nurbs,
    knots: &[Vec<f64>; 2],
    [curve, trim]: &[Vec<f64>; 2],
    [(cn, c_chain), (wn, w_chain)]: [(&NurbsCurve, bool); 2],
    [a, b]: [f64; 2],
    refine: Option<Refine>,
) -> Option<f64> {
    // (the segment of a chain on the breakpoints `breaks` that holds the span: the last one
    // that starts at or below `a`, the union holding every breakpoint of both)
    let segment = |breaks: &[f64]| -> Option<[f64; 2]> {
        let j = breaks.partition_point(|&x| x <= a).checked_sub(1)?;
        Some([*breaks.get(j)?, *breaks.get(j + 1)?])
    };
    let (c_span, w_span) = (segment(curve)?, segment(trim)?);
    // (the curve's segment, homogeneous, and the trim's, `(U, V, Ω)`)
    let cw = bezier_segment(cn, c_chain, c_span[0])?;
    let tw: Vec<[Ivl; 3]> = bezier_segment(wn, w_chain, w_span[0])?
        .iter()
        .map(|&[x, y, _, w]| [x, y, w])
        .collect();
    // (the reference point: the curve segment's first point, for every piece of it: a chain's
    // own point, else a point of its enclosure; any point will do, the move changes no
    // difference)
    let [rx, ry, rz, rw] = cw.first()?.map(|c| c.lo);
    let reference = [rx / rw, ry / rw, rz / rw].map(Ivl::from);
    let cw = bezier_part(&cw, c_span, [a, b])?;
    let tw = bezier_part(&tw, w_span, [a, b])?;
    let mut cuts = COMPOSED_MAX_CUTS;
    composed_piece_bound(&cw, tw, net, knots, reference, &mut cuts, refine)
}

/// Not upstream (#24801): for [`composed_segment_bound`], the part over the parameters
/// `[a, b]` of the Bézier segment `pts` (homogeneous, enclosed) over `[t0, t1]`, as
/// enclosures of the exact points of that part over `[0, 1]`: cut at `b`'s fraction of
/// `[t0, t1]`, then at `a`'s fraction of `[t0, b]` ([`split_bezier`]). The fractions are
/// enclosed, not rounded: one breakpoint has different fractions on the curve's segment and
/// on the trim's, so parts cut at rounded fractions would not run over the same parameters.
/// `None` unless `t0 <= a < b <= t1`.
fn bezier_part<const N: usize>(
    pts: &[[Ivl; N]],
    [t0, t1]: [f64; 2],
    [a, b]: [f64; 2],
) -> Option<Vec<[Ivl; N]>> {
    if !(t0 <= a && a < b && b <= t1) {
        return None;
    }
    let fraction =
        |x: f64, end: f64| (Ivl::from(x) - Ivl::from(t0)) / (Ivl::from(end) - Ivl::from(t0));
    let mut part = pts.to_vec();
    if b < t1 {
        part = split_bezier(&part, fraction(b, t1)).0;
    }
    if t0 < a {
        part = split_bezier(&part, fraction(a, b)).1;
    }
    Some(part)
}

/// Not upstream: the most cuts [`composed_segment_bound`] makes in one span.
const COMPOSED_MAX_CUTS: usize = 16;

/// Not upstream: how far (a share of the span) a trim piece's hull may pass the span it lies
/// in before [`composed_piece_bound`] cuts it rather than scale it into the span: the hull of
/// a piece cut at a knot passes it by a few roundings. Also how far (a share of the end span)
/// a hull may pass the net's first or last knot before [`fit_in_span`] refuses it: a boolean's
/// trim on its net's end passes it by an ulp (1e-16 to 1e-15 of the net's range on a bore's
/// cylinder). The bound holds at any distance, the run past the end counted by
/// [`past_end_slack`]; the share only keeps a hull that leaves the face refused, as the
/// bisection refuses one past a share of its net.
const COMPOSED_CUT_PAST: f64 = 1.0e-10;

/// [`composed_segment_bound`] on one piece of a segment: the curve's homogeneous points `cw`
/// and the trim's `tw` (enclosures of the exact points), cut where the trim crosses a knot
/// line of the net while `cuts` lasts, each part bounded and the larger bound kept.
/// With `refine` the ratio `G / D` is cut down ([`refined_ratio_bound`]).
fn composed_piece_bound(
    cw: &[[Ivl; 4]],
    mut tw: Vec<[Ivl; 3]>,
    net: &Nurbs,
    knots: &[Vec<f64>; 2],
    reference: [Ivl; 3],
    cuts: &mut usize,
    refine: Option<Refine>,
) -> Option<f64> {
    if *cuts > 0 {
        if let Some(s) = knot_crossing(&tw, knots) {
            *cuts -= 1;
            let (c0, c1) = split_bezier(cw, s);
            let (t0, t1) = split_bezier(&tw, s);
            // (where a part is not bounded, the piece is bounded uncut, as without the cut)
            if let Some(b0) = composed_piece_bound(&c0, t0, net, knots, reference, cuts, refine) {
                if let Some(b1) = composed_piece_bound(&c1, t1, net, knots, reference, cuts, refine)
                {
                    return Some(b0.max(b1));
                }
            }
        }
    }
    let (p, q) = (net.p, net.q);
    let homogeneous = |pw: &[f64], i: usize| -> Option<[f64; 4]> {
        let s = pw.get(4 * i..4 * i + 4)?;
        Some([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?])
    };
    let r = tw.len().checked_sub(1)?;
    let [ku, kv] = knots;
    // (#24801: taken before the points are scaled, on the hull as it stands)
    let past = past_end_slack(&tw, net, knots)?;
    let (a, u_reach, u_shift) = fit_in_span(&mut tw, 0, ku)?;
    let (b, v_reach, v_shift) = fit_in_span(&mut tw, 1, kv)?;
    let moved = if u_shift > 0.0 || v_shift > 0.0 {
        let (lu, lv) = patch_speeds(net, knots, u_reach, v_reach)?;
        (Ivl::from(lu) * Ivl::from(u_shift) + Ivl::from(lv) * Ivl::from(v_shift)).hi
    } else {
        0.0
    };
    let (ua, ub) = (Ivl::from(*ku.get(a)?), Ivl::from(*ku.get(a + 1)?));
    let (va, vb) = (Ivl::from(*kv.get(b)?), Ivl::from(*kv.get(b + 1)?));
    // (`A`, `B`, `E` and `F` of [`composed_trim_gap_bound`])
    let (mut ea, mut eb, mut ee, mut ef) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &[u, v, w] in &tw {
        ea.push(u - ua * w);
        eb.push(ub * w - u);
        ee.push(v - va * w);
        ef.push(vb * w - v);
    }
    let (pa, pb) = (bernstein_powers(&ea, p)?, bernstein_powers(&eb, p)?);
    let (pe, pf) = (bernstein_powers(&ee, q)?, bernstein_powers(&ef, q)?);
    let moved_point = |h: [Ivl; 4]| -> [Ivl; 4] {
        let w = h[3];
        [
            h[0] - reference[0] * w,
            h[1] - reference[1] * w,
            h[2] - reference[2] * w,
            w,
        ]
    };
    let composed = r.checked_mul(p + q)?;
    let mut h = vec![vec![Ivl::from(0.0); composed + 1]; 4];
    // The v polynomials depend only on k. Reuse exactly the same interval
    // coefficients for each u basis product on this knot cell.
    let mut v_polynomials = Vec::new();
    v_polynomials.try_reserve_exact(q.checked_add(1)?).ok()?;
    for k in 0..=q {
        v_polynomials.push(bernstein_product(pe.get(k)?, pf.get(q - k)?)?);
    }
    for i in 0..=p {
        let bu = bernstein_product(pa.get(i)?, pb.get(p - i)?)?;
        let cu = Ivl::from(binomial(p, i)?);
        for (k, bv) in v_polynomials.iter().enumerate() {
            let c = cu * Ivl::from(binomial(q, k)?);
            let basis = bernstein_product(&bu, bv)?;
            let at = (a * p + i).checked_mul(net.nv)?.checked_add(b * q + k)?;
            let point = moved_point(homogeneous(&net.pw, at)?.map(Ivl::from));
            for (hd, &coord) in h.iter_mut().zip(point.iter()) {
                let coord = coord * c;
                for (slot, &x) in hd.iter_mut().zip(basis.iter()) {
                    *slot = *slot + coord * x;
                }
            }
        }
    }
    let mut x: Vec<Vec<Ivl>> = (0..4).map(|_| Vec::new()).collect();
    for &h in cw {
        let point = moved_point(h);
        for (xd, &coord) in x.iter_mut().zip(point.iter()) {
            xd.push(coord);
        }
    }
    let (hw, xw) = (h.get(3)?, x.get(3)?);
    let mut g: Vec<Vec<Ivl>> = Vec::with_capacity(3);
    for dim in 0..3 {
        let left = bernstein_product(x.get(dim)?, hw)?;
        let right = bernstein_product(h.get(dim)?, xw)?;
        g.push(
            left.iter()
                .zip(right.iter())
                .map(|(&l, &r)| l - r)
                .collect(),
        );
    }
    let den = bernstein_product(xw, hw)?;
    let ratio = if let Some(refine) = refine {
        // (the moves are added to the ratio's bound: its own target is what they leave)
        let target = (Ivl::from(refine.target) - Ivl::from(moved) - Ivl::from(past)).lo;
        refined_ratio_bound(&g, &den, Refine { target, ..refine })?
    } else {
        let least = den.iter().map(|c| c.lo).fold(f64::INFINITY, f64::min);
        if !(least > 0.0 && least.is_finite()) {
            return None;
        }
        let (gx, gy, gz) = (g.first()?, g.get(1)?, g.get(2)?);
        let mut most = 0.0_f64;
        for ((&x, &y), &z) in gx.iter().zip(gy.iter()).zip(gz.iter()) {
            most = most.max(norm_upper(V3 { x, y, z })?);
        }
        (Ivl::from(most) / Ivl::from(least)).hi
    };
    let bound = (Ivl::from(ratio) + Ivl::from(moved) + Ivl::from(past)).hi;
    bound.is_finite().then_some(bound)
}

/// Not upstream (#17740): a bound on `max |G(σ)| / D(σ)` over `σ` in `[0, 1]`, for the
/// polynomials `G` (three coordinates) and `D` in Bernstein form (enclosed coefficients, `D`
/// positive), refined where [`composed_piece_bound`]'s bound `max_m |G_m| / min_m D_m` is
/// loose. The bound of a part of `[0, 1]` is that ratio over the part's coefficients (de
/// Casteljau at the part's middle, [`split_bezier`], each coefficient a convex combination of
/// the ones before, enclosed); the part with the largest bound is cut in two until that bound
/// is at most `refine.target`, or, once the largest value at an end of a part is past the
/// target (the end coefficients are the polynomials' values there: `|G_0| / D_0` is the ratio
/// at the part's start, a lower bound on its largest value), within `refine.floor` of that
/// value, or `refine.pieces` parts are made. The answer is the largest bound of the parts, so
/// it holds over `[0, 1]` whichever stop ends it: the Bernstein basis of each part is
/// non-negative with sum 1 over that part, so there `|G| <= max_m |G_m|` and
/// `D >= min_m D_m`. A coefficient's bound closes on the polynomial's range with the square of
/// the part's length, so a few cuts bring the bound to the largest gap where the bound over
/// `[0, 1]` overshoots it many times. A part whose `D` coefficients do not all show positive
/// is cut like any other (its bound is infinite); `None` if one is left at the end or a bound
/// is not finite.
fn refined_ratio_bound(g: &[Vec<Ivl>], den: &[Ivl], refine: Refine) -> Option<f64> {
    let (gx, gy, gz) = (g.first()?, g.get(1)?, g.get(2)?);
    if !(gx.len() == den.len() && gy.len() == den.len() && gz.len() == den.len()) {
        return None;
    }
    let first: Vec<[Ivl; 4]> = (0..den.len())
        .map(|m| Some([*gx.get(m)?, *gy.get(m)?, *gz.get(m)?, *den.get(m)?]))
        .collect::<Option<_>>()?;
    // (a part's bound, and the larger of the ratios at its two ends)
    let measure = |c: &[[Ivl; 4]]| -> Option<(f64, f64)> {
        let least = c.iter().map(|x| x[3].lo).fold(f64::INFINITY, f64::min);
        let mut most = 0.0_f64;
        for x in c {
            most = most.max(norm_upper(V3 {
                x: x[0],
                y: x[1],
                z: x[2],
            })?);
        }
        let upper = if least > 0.0 && least.is_finite() {
            (Ivl::from(most) / Ivl::from(least)).hi
        } else {
            f64::INFINITY
        };
        let mut lower = 0.0_f64;
        for x in [c.first()?, c.last()?] {
            let d = x[3].hi;
            if d > 0.0 && d.is_finite() {
                let size = norm_lower(V3 {
                    x: x[0],
                    y: x[1],
                    z: x[2],
                })?;
                lower = lower.max((Ivl::from(size) / Ivl::from(d)).lo);
            }
        }
        Some((upper, lower))
    };
    let (upper, mut lower) = measure(&first)?;
    let mut parts: Vec<(Vec<[Ivl; 4]>, f64)> = vec![(first, upper)];
    loop {
        let (at, worst) = parts
            .iter()
            .enumerate()
            .map(|(i, (_, b))| (i, *b))
            .fold((0, f64::NEG_INFINITY), |a, b| if b.1 > a.1 { b } else { a });
        // (within `floor` of a gap shown past the target: no cut decides more)
        let close = worst.is_finite()
            && lower > refine.target
            && (Ivl::from(worst) - Ivl::from(lower)).hi <= refine.floor;
        if worst <= refine.target || close || parts.len() >= refine.pieces {
            break;
        }
        // (the worst part's left half takes its place, its right half goes last)
        let slot = parts.get_mut(at)?;
        let (left, right) = split_bezier(&slot.0, 0.5);
        let (left_bound, left_lower) = measure(&left)?;
        let (right_bound, right_lower) = measure(&right)?;
        lower = lower.max(left_lower).max(right_lower);
        *slot = (left, left_bound);
        parts.push((right, right_bound));
    }
    let worst = parts.iter().map(|(_, b)| *b).fold(0.0_f64, f64::max);
    worst.is_finite().then_some(worst)
}

/// Not upstream (#24801): for [`composed_piece_bound`], how far the surface at a trim point
/// past the net's end can be from the surface at the clamped point, over the hull of the trim
/// piece's points `tw`: 0 for a hull in the net. Past the end, the evaluation runs the end
/// span's polynomial on (`S~`), while the bisection reads the surface at the clamped point
/// `W^` with a slack ([`NetSurface::partials`]); the composed bound with the move into the
/// span is one on `|C - S(W^)|`, and with this slack, `sup |S~(W) - S(W^)|` from the first
/// partials of `S~` enclosed over the hull, it is one on `|C - S~(W)|` too, whichever reading
/// a caller takes. `None` where the hull is not enclosed (a weight running to zero past the
/// end: no bound).
fn past_end_slack(tw: &[[Ivl; 3]], net: &Nurbs, [ku, kv]: &[Vec<f64>; 2]) -> Option<f64> {
    let hull = |c: usize| -> Option<Ivl> {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for t in tw {
            let x = coordinate(*t.get(c)?, *t.get(2)?);
            lo = lo.min(x.lo);
            hi = hi.max(x.hi);
        }
        (lo.is_finite() && hi.is_finite() && lo <= hi).then(|| Ivl::new(lo, hi))
    };
    let (u, v) = (hull(0)?, hull(1)?);
    let inside =
        |x: Ivl, k: &[f64]| -> Option<bool> { Some(*k.first()? <= x.lo && x.hi <= *k.last()?) };
    if inside(u, ku)? && inside(v, kv)? {
        return Some(0.0);
    }
    let surface = NetSurface {
        net: net.clone(),
        ends: EndContinuation::default(),
        offset: None,
        far_from_origin: is_far_from_origin(net),
        memo: Box::default(),
        def: None,
    };
    let w = V3 {
        x: u,
        y: v,
        z: Ivl::from(0.0),
    };
    let (_, slack) = surface.partials(&[w], 1, 0).ok()?;
    slack.is_finite().then_some(slack)
}

/// Not upstream: for [`composed_piece_bound`], the parameter in `(0, 1)` at which to cut a
/// trim piece (homogeneous `(U, V, Ω)` points `tw`) whose hull passes the span of the net's
/// distinct knots `knots` it mostly lies in by more than [`COMPOSED_CUT_PAST`] of that span,
/// in `u` first, then in `v`: where the piece's coordinate meets the knot it passes, found by
/// bisection on the points' midpoints, or the middle where its ends do not straddle the knot.
/// Any cut is sound (each part is bounded as it is); this one leaves the parts on either side
/// of the knot. `None` where the hull passes no knot by that much.
fn knot_crossing(tw: &[[Ivl; 3]], knots: &[Vec<f64>; 2]) -> Option<f64> {
    for (c, k) in knots.iter().enumerate() {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for t in tw {
            let x = coordinate(*t.get(c)?, *t.get(2)?);
            lo = lo.min(x.lo);
            hi = hi.max(x.hi);
        }
        if !(lo.is_finite() && hi.is_finite()) {
            return None;
        }
        let spans = k.len().checked_sub(1)?;
        let middle = 0.5 * lo + 0.5 * hi;
        let a = k
            .get(..spans)?
            .partition_point(|&x| x <= middle)
            .saturating_sub(1);
        let (ka, kb) = (*k.get(a)?, *k.get(a + 1)?);
        let slack = COMPOSED_CUT_PAST * (kb - ka);
        let knot = if lo < ka - slack {
            ka
        } else if hi > kb + slack {
            kb
        } else {
            continue;
        };
        // (the coordinate at `s` on the points' midpoints, by de Casteljau)
        let at = |s: f64| -> Option<f64> {
            let mut pts: Vec<[f64; 2]> = tw
                .iter()
                .map(|t| Some([t.get(c)?.mid(), t.get(2)?.mid()]))
                .collect::<Option<_>>()?;
            for level in 1..pts.len() {
                for i in 0..pts.len() - level {
                    let (x0, x1) = (*pts.get(i)?, *pts.get(i + 1)?);
                    *pts.get_mut(i)? = [
                        (1.0 - s).mul_add(x0[0], s * x1[0]),
                        (1.0 - s).mul_add(x0[1], s * x1[1]),
                    ];
                }
            }
            let [x, w] = *pts.first()?;
            Some(x / w - knot)
        };
        let (f0, f1) = (at(0.0)?, at(1.0)?);
        let mut s = 0.5;
        if f0.is_finite() && f1.is_finite() && (f0 < 0.0) != (f1 < 0.0) {
            let (mut a0, mut a1) = (0.0_f64, 1.0_f64);
            for _ in 0..60 {
                let m = 0.5 * (a0 + a1);
                if (at(m)? < 0.0) == (f0 < 0.0) {
                    a0 = m;
                } else {
                    a1 = m;
                }
            }
            s = 0.5 * (a0 + a1);
        }
        return (s > 0.0 && s < 1.0).then_some(s);
    }
    None
}

/// Not upstream: the Bézier points `pts` (homogeneous, enclosed) cut at `s` in `(0, 1)` by de
/// Casteljau, as enclosures of the exact points of the two parts, each over `[0, 1]`: the part
/// over `[0, s]`, then the part over `[s, 1]`. `s` is an enclosure of the exact cut parameter
/// ([`bezier_part`]'s fractions) or that parameter itself. Each new coordinate
/// `x0 + s (x1 - x0)` is a convex combination of the two it comes from, so its enclosure is
/// cut to their hull: a coordinate the points share stays exact (a trim along its net's end
/// row stays on it).
fn split_bezier<const N: usize>(
    pts: &[[Ivl; N]],
    s: impl Into<Ivl>,
) -> (Vec<[Ivl; N]>, Vec<[Ivl; N]>) {
    let t = s.into();
    let mut work: Vec<[Ivl; N]> = pts.to_vec();
    let n = work.len();
    let mut left = Vec::new();
    let mut right = Vec::new();
    for level in 0..n {
        left.extend(work.first().copied());
        right.extend(work.get(n - 1 - level).copied());
        for i in 0..n - 1 - level {
            if let (Some(&x0), Some(&x1)) = (work.get(i), work.get(i + 1)) {
                if let Some(slot) = work.get_mut(i) {
                    *slot = core::array::from_fn(|c| {
                        let (a, b) = (x0.get(c).copied(), x1.get(c).copied());
                        let (Some(a), Some(b)) = (a, b) else {
                            return Ivl::from(f64::NAN);
                        };
                        let x = a + t * (b - a);
                        Ivl {
                            lo: x.lo.max(a.lo.min(b.lo)),
                            hi: x.hi.min(a.hi.max(b.hi)),
                        }
                    });
                }
            }
        }
    }
    right.reverse();
    (left, right)
}

/// The share of a span [`fit_in_span`] keeps clear at each end: a few thousand roundings, so
/// the scaled points' enclosures lie inside, and a move of at most this share of the span
/// added to the bound.
const FIT_MARGIN: f64 = 1.0e-12;

/// For [`composed_segment_bound`]: the span of the distinct knots `k` the trim segment's
/// coordinate `c` (0 for `u`, 1 for `v`) lies in, the first and last span its control points
/// reach, and how far at most they were moved into it (0 where they lie in it). Points past it
/// are scaled into it about its middle `m`, `x~ = m + λ (x - m)` in each homogeneous point
/// (`λ` rounded down, the result checked in the span), which moves each point of the segment
/// by `(1 - λ) |x - m|`, at most `(1 - λ) max_i |x_i - m|`, through the spans between the
/// points and the span. A point past the net's end by at most [`COMPOSED_CUT_PAST`] of the end
/// span is scaled the same way; its clamped point is no further from its scaled point than
/// itself, within the end span (the rest of its move, past the end, is
/// [`past_end_slack`]'s). `None` further past the
/// net's ends, where the points reach past the span's neighbours (the move would run through
/// spans whose speed is not taken), or where the scaled points are not shown in the span.
fn fit_in_span(tw: &mut [[Ivl; 3]], c: usize, k: &[f64]) -> Option<(usize, [usize; 2], f64)> {
    let (&first, &last) = (k.first()?, k.last()?);
    let spans = k.len().checked_sub(1)?;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for t in tw.iter() {
        let x = coordinate(*t.get(c)?, *t.get(2)?);
        lo = lo.min(x.lo);
        hi = hi.max(x.hi);
    }
    // (#24801: past the net's ends only by a rounding, [`COMPOSED_CUT_PAST`] of the end span;
    // the ends themselves always, where that share is under a rounding of a knot)
    let first_span = Ivl::from(*k.get(1)?) - Ivl::from(first);
    let last_span = Ivl::from(last) - Ivl::from(*k.get(spans.checked_sub(1)?)?);
    let floor = (Ivl::from(first) - Ivl::from(COMPOSED_CUT_PAST) * first_span)
        .hi
        .min(first);
    let ceiling = (Ivl::from(last) + Ivl::from(COMPOSED_CUT_PAST) * last_span)
        .lo
        .max(last);
    if !(floor <= lo && hi <= ceiling) {
        return None;
    }
    let middle = 0.5 * (lo + hi);
    // (the last span that starts at or below the middle: the knots are distinct and ascending;
    // the first span for a hull wholly a rounding below the net's first knot)
    let a = k
        .get(..spans)?
        .partition_point(|&x| x <= middle)
        .saturating_sub(1);
    let (ka, kb) = (*k.get(a)?, *k.get(a + 1)?);
    // (a point past the net's end moves within the end span, from the net's end inwards)
    let reach = [
        if lo < ka && a > 0 { a - 1 } else { a },
        if hi > kb && a + 1 < spans { a + 1 } else { a },
    ];
    // (every point moves between where it is and the span, so the hull must lie in the spans
    // `reach` names, whose speeds bound the move, or past the net's end next to them)
    if lo.max(first) < *k.get(reach[0])? || hi.min(last) > *k.get(reach[1] + 1)? {
        return None;
    }
    if ka <= lo && hi <= kb {
        return Some((a, reach, 0.0));
    }
    let m = Ivl::from(0.5 * ka + 0.5 * kb);
    let mut far = 0.0_f64;
    for t in tw.iter() {
        far = far.max((coordinate(*t.get(c)?, *t.get(2)?) - m).mag());
    }
    // (the scaled points are aimed a little inside the span, [`FIT_MARGIN`] of its size, so
    // that their enclosures, a few roundings wide, are shown in it)
    let half = (m - Ivl::from(ka)).lo.min((Ivl::from(kb) - m).lo);
    let aim = (Ivl::from(half) - Ivl::from(FIT_MARGIN) * Ivl::from(half)).lo;
    let lambda = (Ivl::from(aim) / Ivl::from(far)).lo;
    if !(lambda > 0.0 && lambda < 1.0) {
        return None;
    }
    let lambda = Ivl::from(lambda);
    for t in tw.iter_mut() {
        let w = *t.get(2)?;
        let x = t.get_mut(c)?;
        *x = m * w + lambda * (*x - m * w);
        let at = coordinate(*x, w);
        if !(ka <= at.lo && at.hi <= kb) {
            return None;
        }
    }
    let shift = ((Ivl::from(1.0) - lambda) * Ivl::from(far)).hi;
    shift.is_finite().then_some((a, reach, shift))
}

/// The coordinate `x / w` of a homogeneous point, enclosed: `x` itself for a weight of exactly 1
/// (an interval quotient would widen it by a rounding, and a point on the net's end would seem
/// past it).
fn coordinate(x: Ivl, w: Ivl) -> Ivl {
    if w.lo == 1.0 && w.hi == 1.0 {
        x
    } else {
        x / w
    }
}

/// Upper bounds `(L_u, L_v)` on the speed of the net `net` along `u` and along `v` over the
/// patches of the spans `u_reach` by `v_reach` (first and last, of the distinct `knots`). Each
/// iso curve of a rational Bézier patch has points that are its own averaged (weights between
/// the patch's least and largest), so its speed is at most `2 p w_max diam / (h w_min)`, as
/// [`row_lipschitz`] bounds a row's; the net is continuous across its knots, so the largest
/// over the patches bounds it across them.
fn patch_speeds(
    net: &Nurbs,
    [ku, kv]: &[Vec<f64>; 2],
    u_reach: [usize; 2],
    v_reach: [usize; 2],
) -> Option<(f64, f64)> {
    let (p, q) = (net.p, net.q);
    let (mut lu, mut lv) = (0.0_f64, 0.0_f64);
    for a in u_reach[0]..=u_reach[1] {
        for b in v_reach[0]..=v_reach[1] {
            let mut points: Vec<V3<Ivl>> = Vec::new();
            let (mut w_max, mut w_min) = (0.0_f64, f64::INFINITY);
            for i in 0..=p {
                for k in 0..=q {
                    let at = 4 * (a * p + i).checked_mul(net.nv)?.checked_add(b * q + k)?;
                    let s = net.pw.get(at..at + 4)?;
                    let w = *s.get(3)?;
                    points.push(point_of([*s.first()?, *s.get(1)?, *s.get(2)?, w])?);
                    w_max = w_max.max(w);
                    w_min = w_min.min(w);
                }
            }
            if w_min.is_nan() || w_min <= 0.0 {
                return None;
            }
            let mut diam = 0.0_f64;
            for x in &points {
                for y in &points {
                    diam = diam.max(norm_upper(minus(*x, *y))?);
                }
            }
            let hu = Ivl::from(*ku.get(a + 1)?) - Ivl::from(*ku.get(a)?);
            let hv = Ivl::from(*kv.get(b + 1)?) - Ivl::from(*kv.get(b)?);
            if !(hu.is_positive() && hv.is_positive()) {
                return None;
            }
            let ratio = Ivl::from(w_max) * Ivl::from(diam) / Ivl::from(w_min);
            lu = lu.max((Ivl::from(2.0 * p as f64) * ratio / hu).hi);
            lv = lv.max((Ivl::from(2.0 * q as f64) * ratio / hv).hi);
        }
    }
    (lu.is_finite() && lv.is_finite()).then_some((lu, lv))
}

/// Pascal's triangle up to [`COMPOSED_MAX_DEGREE`] (0 past each row's end), made once. Each
/// `C(n, k)` is the product `Π_{i=1..k} (n - k + i) / i` in integers: after `i` factors it is
/// `C(n - k + i, i)`, so each division is exact, and the largest value before one,
/// `i C(n - k + i, i)`, is at most `32 C(32, 16)`, far below `2^53` (each is exact as an `f64`).
static BINOMIALS: std::sync::LazyLock<[[f64; COMPOSED_MAX_DEGREE + 1]; COMPOSED_MAX_DEGREE + 1]> =
    std::sync::LazyLock::new(|| {
        core::array::from_fn(|n| {
            core::array::from_fn(|k| {
                if k > n {
                    return 0.0;
                }
                (1..=k).fold(1_u64, |c, i| c * (n - k + i) as u64 / i as u64) as f64
            })
        })
    });

/// `C(n, k)`, exactly; `None` past [`COMPOSED_MAX_DEGREE`] or for `k > n`.
fn binomial(n: usize, k: usize) -> Option<f64> {
    if k > n {
        return None;
    }
    BINOMIALS.get(n)?.get(k).copied()
}

/// The Bernstein coefficients over `[0, 1]` of the product of two polynomials given by
/// theirs, enclosed: `c_m = Σ_{i+k=m} C(a, i) C(b, k) / C(a + b, m) x_i y_k`.
pub(super) fn bernstein_product(x: &[Ivl], y: &[Ivl]) -> Option<Vec<Ivl>> {
    let (a, b) = (x.len().checked_sub(1)?, y.len().checked_sub(1)?);
    let degree = a.checked_add(b)?;
    if degree > COMPOSED_MAX_DEGREE {
        return None;
    }
    let mut out = vec![Ivl::from(0.0); degree + 1];
    for (i, &xi) in x.iter().enumerate() {
        let ci = binomial(a, i)?;
        for (k, &yk) in y.iter().enumerate() {
            let denominator = binomial(degree, i + k)?;
            // Each positive integer product is at most its denominator by
            // Vandermonde's identity. All these integers are below 2^53,
            // so the multiplication is exact. Enclose the rounded quotient.
            let numerator = ci * binomial(b, k)?;
            let c = if numerator == denominator {
                Ivl::from(1.0)
            } else {
                let fraction = numerator / denominator;
                Ivl::new(next_down(fraction), next_up(fraction))
            };
            let slot = out.get_mut(i + k)?;
            *slot = *slot + c * xi * yk;
        }
    }
    Some(out)
}

/// The Bernstein coefficients of `x^0, ..., x^n` for the polynomial with coefficients `x`
/// (`x^0` the constant 1, of degree 0).
fn bernstein_powers(x: &[Ivl], n: usize) -> Option<Vec<Vec<Ivl>>> {
    let mut out = vec![vec![Ivl::from(1.0)]];
    for _ in 0..n {
        let next = bernstein_product(out.last()?, x)?;
        out.push(next);
    }
    Some(out)
}

fn dot(a: V3<Ivl>, b: V3<Ivl>) -> Ivl {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn cross(a: V3<Ivl>, b: V3<Ivl>) -> V3<Ivl> {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

/// The bisection of [`curve_face_gap_bound_within`], counting in `pieces` the pieces it
/// bounds.
///
/// # Errors
///
/// Those of [`curve_face_gap_bound_within`].
fn bisected_face_gap_bound(
    k: &Kernel,
    brep: &crate::topology::Brep,
    face: crate::topology::FaceId,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    pieces: &Cell<usize>,
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let rec = brep.face(face)?;
    let Some(surface) = rec.surface.as_ref() else {
        return Ok(None);
    };
    let surface = surface.clone_for_evaluation()?;
    bisected_surface_gap_bound(
        k,
        &surface,
        &rec.uv_domain,
        curve,
        range,
        floor,
        [enough, over],
        pieces,
        false,
        false,
    )
}

/// The bisection of [`bisected_face_gap_bound`] against `surface` (a copy for evaluation)
/// with its nearest points dropped in `domain`; with `exact_offset`, through
/// [`NetSurface::of_exact`] where [`NetSurface::of`] gives no net. With `stopped_unenclosed`, a
/// piece the depth or piece budget stops open with its bound past `over` (no end value past it)
/// gives `None`, not infinite ([`curve_surface_gap_bound_within`]).
///
/// # Errors
///
/// Those of [`curve_face_gap_bound_within`] but for the face lookup.
#[allow(clippy::too_many_arguments)]
fn bisected_surface_gap_bound(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    curve: &BSplineCurve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    pieces: &Cell<usize>,
    exact_offset: bool,
    stopped_unenclosed: bool,
) -> Result<Option<f64>> {
    use crate::error::ignored;
    use crate::surface::surface::p4::NoObject;
    use crate::surface::surface::p5::DropPointOptions;

    let [lo, hi] = range;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    let Ok(cn) = NurbsCurve::of(curve) else {
        return Ok(None);
    };
    let (Some(&d0), Some(&d1)) = (cn.u.get(cn.p), cn.u.get(cn.n)) else {
        return Ok(None);
    };
    if !(d0 <= lo && hi <= d1) {
        return Ok(None);
    }
    let evaluated = Curve::from(curve.clone_exact());
    // (the nearest point of the curve's point at `t`, from `guess`; `None` where it is not found)
    let drop_at = |t: f64, guess: Option<Point2>| -> Result<Option<Point2>> {
        let Some(point) =
            ignored(evaluated.evaluate(k, t, 0, true, false))?.and_then(|d| d.into_iter().next())
        else {
            return Ok(None);
        };
        let opts = DropPointOptions {
            guess_uv: guess,
            ..DropPointOptions::default()
        };
        let drop = ignored(surface.drop_point::<NoObject>(k, point, domain, &opts))?;
        Ok(drop.filter(|d| d.success).map(|d| d.result_uv))
    };
    // (not upstream, tangency-labs/solidcraft#23213) a straight curve on a ruled net is bounded
    // by one piece between its ends' nearest points first, as the plane bound is taken first
    // ([`ruled_line_gap_bound`]): taken where it is within `enough`, else the bisection below
    // (only where the caller asks whether it is within a finite `enough`, as for the plane bound)
    if enough.is_finite() && line_on_ruled_net(k, surface, &cn, lo, hi)? {
        if let (Some(a), Some(b)) = (drop_at(lo, None)?, drop_at(hi, None)?) {
            if let Some(g) = ruled_line_gap_bound(k, surface, &cn, [lo, hi], [a, b])? {
                if g <= enough && g <= over {
                    pieces.set(pieces.get() + 1);
                    return Ok(Some(g));
                }
            }
        }
    }
    // The first pieces' ends: equally spaced, and every kink of the curve, so no first piece
    // has a corner inside it ([`certified_gap`]); their nearest points are followed from the
    // middle out to each end, each drop started from its neighbour's ([`correspondence`]).
    let mut cuts: Vec<f64> = (0..=FIRST_PIECES)
        .map(|j| {
            if j == FIRST_PIECES {
                hi
            } else {
                lo + (hi - lo) * (j as f64) / (FIRST_PIECES as f64)
            }
        })
        .collect();
    cuts.extend(kinks(&cn, lo, hi));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let n = cuts.len();
    let mid = n / 2;
    let mut feet: Vec<Option<Point2>> = vec![None; n];
    let order = (mid..n)
        .map(|i| (i, (i > mid).then(|| i - 1)))
        .chain((0..mid).rev().map(|i| (i, Some(i + 1))));
    for (i, from) in order {
        let Some(&t) = cuts.get(i) else {
            return Ok(None);
        };
        let guess = from.and_then(|j| feet.get(j).copied().flatten());
        let Some(uv) = drop_at(t, guess)? else {
            return Ok(None);
        };
        if let Some(slot) = feet.get_mut(i) {
            *slot = Some(uv);
        }
    }
    let feet: Vec<Point2> = feet.into_iter().flatten().collect();
    let feet_box = uv_window(&feet);
    // (tangency-labs/solidcraft#29124) an offset of a surface with an exact net is bounded
    // through that net, as [`point_face_gap_bound`] bounds a point against it
    let net = match NetSurface::of(k, surface, &feet)? {
        Some(net) => Some(net),
        None if exact_offset => match NetSurface::of_exact(k, surface, &feet)? {
            Some(net) => Some(net),
            // (#20432) an offset of a chamfer or a round evaluated by its definition
            None => NetSurface::of_definition_offset(k, surface, &feet)?,
        },
        None => None,
    };
    let Some(net) = net else {
        return Ok(None);
    };
    // (the bound of the curve data `cn` against the net `net`, with the pieces closing at
    // `enough`; infinite past `over_limit`, paired with the UV box of all endpoints visited)
    let run = |cn: &NurbsCurve,
               net: &NetSurface,
               enough: f64,
               over_limit: f64,
               centre: bool|
     -> Result<Option<(f64, Option<UvBox>)>> {
        // (each piece with its ends' nearest points, its depth and its parent's slack, infinite
        // for a first piece)
        let mut stack: Vec<(f64, f64, [Point2; 2], u32, f64)> = Vec::new();
        let mut used_box: Option<UvBox> = feet_box;
        for (ts, ws) in cuts.windows(2).zip(feet.windows(2)) {
            if let ([a, b], [wa, wb]) = (ts, ws) {
                stack.push((*a, *b, [*wa, *wb], 0, f64::INFINITY));
                uv_box_add(&mut used_box, *wa);
                uv_box_add(&mut used_box, *wb);
            }
        }
        stack.reverse();
        let mut worst = 0.0_f64;
        let mut made = stack.len();
        let mut seen = f64::NEG_INFINITY;
        // (the pieces on the stack worked out ahead beside each other, on copies of the net:
        // the same bounds, bit for bit, [`StackAhead`])
        let copies = NetCopies::new();
        let mut ahead = StackAhead::new(k);
        let piece_on = |net: &NetSurface, a: f64, b: f64, ends: [Point2; 2]| {
            surface_piece(cn, [a, b], net, ends, a, b, centre)
        };
        while let Some((a, b, ends, depth, parent)) = stack.pop() {
            k.check_cancelled(OP)?;
            let mid = 0.5 * (a + b);
            let last = depth >= surface_bisection_depth()
                || !(a < mid && mid < b)
                || made + 2 > MAX_PIECES;
            let mut slack = f64::INFINITY;
            pieces.set(pieces.get() + 1);
            match ahead.take(k, (a, b, ends), &stack, net, &copies, &piece_on) {
                Ok(Some(p)) => {
                    let bound = (Ivl::from(p.ends) + Ivl::from(p.with_slack)).hi;
                    seen = seen.max(p.ends);
                    if seen > over_limit {
                        return Ok(Some((f64::INFINITY, used_box)));
                    }
                    // (while the bound may still be at most `enough`, a piece above it is cut on)
                    let (relative, at_least) = if seen <= enough {
                        (0.0, 0.0)
                    } else {
                        (CLOSE_RELATIVE, floor)
                    };
                    let closed =
                        bound <= enough || bound <= seen || p.closes(parent, relative, at_least);
                    if last || closed {
                        if bound > over_limit {
                            // a piece the depth or piece budget stopped open, no end value
                            // past `over_limit`: its bound is loose, not the gap's; with
                            // `stopped_unenclosed` the gap is not enclosed rather than shown
                            // past `over`
                            if stopped_unenclosed && !closed {
                                return Ok(None);
                            }
                            return Ok(Some((f64::INFINITY, used_box)));
                        }
                        worst = worst.max(bound);
                        continue;
                    }
                    slack = p.slack;
                }
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                // a box past the net, on a knot line of too low a continuity: a smaller piece may
                // clear it; at the bottom the gap is not enclosed
                Ok(None) | Err(_) => {
                    if last {
                        return Ok(None);
                    }
                }
            }
            let [wa, wb] = ends;
            let straight = Point2::new(0.5 * (wa.x + wb.x), 0.5 * (wa.y + wb.y));
            let wm = drop_at(mid, Some(straight))?.unwrap_or(straight);
            uv_box_add(&mut used_box, wm);
            made += 2;
            stack.push((mid, b, [wm, wb], depth + 1, slack));
            stack.push((a, mid, [wa, wm], depth + 1, slack));
        }
        Ok(worst.is_finite().then_some((worst, used_box)))
    };
    // (#20373 review r4: the pieces bound the net's image; the net's own distance to the
    // surface ([`bisection_residual`]) is taken off `enough` and added to the bound, rounded
    // up, so a bound past the net's is not taken for the surface's. Limit a cone's residual to
    // the UV box the pieces actually visit, recomputed if intermediate drops widen it.)
    let Some(to_surface) = bisection_residual(k, surface, &net, feet_box)? else {
        return Ok(None);
    };
    let with_surface_residual = |b: f64, used_box: Option<UvBox>| -> Result<Option<f64>> {
        if b == f64::INFINITY {
            return Ok(Some(f64::INFINITY));
        }
        let res = if used_box == feet_box {
            to_surface
        } else {
            let Some(r) = bisection_residual(k, surface, &net, used_box)? else {
                return Ok(None);
            };
            r
        };
        if res == 0.0 {
            return Ok(Some(if b > over || !b.is_finite() {
                f64::INFINITY
            } else {
                b
            }));
        }
        let bound = (Ivl::from(b) + Ivl::from(res)).hi;
        Ok(Some(if bound > over || !bound.is_finite() {
            f64::INFINITY
        } else {
            bound
        }))
    };
    let net_enough = if to_surface > 0.0 {
        (Ivl::from(enough) - Ivl::from(to_surface)).lo
    } else {
        enough
    };
    let net_over = if to_surface > 0.0 {
        (Ivl::from(over) - Ivl::from(to_surface)).lo
    } else {
        over
    };
    // (#22467: when the caller only needs to prove the gap is within a finite `enough` and the
    // pair is far from the origin, try a centred pass capped at `target` first so exact
    // far-origin curves close without exhausting `MAX_PIECES` before `recentred_retry`. Any
    // curve whose true gap exceeds `enough` aborts on the endpoint check and falls through to
    // the uncentred pass, keeping exact raised tolerances bit-exact.)
    let target = net_enough.min(net_over);
    if net_enough.is_finite()
        && target > 0.0
        && (net.far_from_origin || curve_is_far_from_origin(&cn))
    {
        if let Some((b, used_box)) = run(&cn, &net, net_enough, target, true)? {
            if b.is_finite() && b <= target {
                if let Some(bound) = with_surface_residual(b, used_box)? {
                    if bound.is_finite() && bound <= enough && bound <= over {
                        return Ok(Some(bound));
                    }
                }
            }
        }
    }
    let first = match run(&cn, &net, net_enough, over, false)? {
        Some((b, used_box)) => with_surface_residual(b, used_box)?,
        None => None,
    };
    if first.is_some_and(|g| g <= enough) {
        return Ok(first);
    }
    recentred_retry(first, [enough, over], &cn, &net, |cn, net, moved_enough| {
        let moved_net_enough = if to_surface > 0.0 {
            (Ivl::from(moved_enough) - Ivl::from(to_surface)).lo
        } else {
            moved_enough
        };
        let Some((b, used_box)) = run(cn, net, moved_net_enough, over, false)? else {
            return Ok(None);
        };
        with_surface_residual(b, used_box)
    })
}

/// Not upstream (tangency-labs/solidcraft#23213): whether `cn` over `[lo, hi]` is one
/// polynomial span (no knot inside the range) and straight there ([`straight_over`]: a line,
/// of whatever degree its B-spline has) and `surface`'s net is of
/// degree 1 in `u` or in `v`: a ruled net, each of whose iso lines in that direction is a
/// straight segment (a plane's, a cylinder's or a cone's rulings, an extrusion's). There
/// [`bisected_surface_gap_bound`] first takes the one piece between the curve's ends
/// ([`ruled_line_gap_bound`]). Only whether that is tried depends on it, never the bound's
/// soundness: `dist(C, S) <= |C - S(W)|` for any `W`.
///
/// For a line lying along a ruling, its ends' nearest points `(u, v0)` and `(u, v1)` are on
/// that ruling and the straight map between them runs along it: `S(W)` is then the ruling
/// itself (the net's points along a degree-1 direction are affine in its parameter where the
/// two rows' weights agree), `g = C - S(W)` is linear where the line's parameter is (its
/// control points evenly spaced, as a line's B-spline has them), its second derivative
/// vanishes up to rounding, and the one piece is bounded by its ends. The bisection's start
/// (thirty-two pieces, each end's nearest point dropped) costs thirty-three drops and as many
/// piece bounds on an edge whose bound already holds from its two ends.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn line_on_ruled_net(
    k: &Kernel,
    surface: &Surface,
    cn: &NurbsCurve,
    lo: f64,
    hi: f64,
) -> Result<bool> {
    // (one polynomial span only: no knot strictly inside the range, of any multiplicity, since
    // across one the curve's derivatives may jump, which the one piece's second-order term does
    // not see; such a curve is bisected as before)
    if cn.u.iter().any(|&x| lo < x && x < hi) || !straight_over(cn, lo, hi) {
        return Ok(false);
    }
    Ok(NetSurface::of(k, surface, &[])?.is_some_and(|s| s.net.p == 1 || s.net.q == 1))
}

/// Not upstream (tangency-labs/solidcraft#23213): the bound of the one piece `range` of the
/// curve data `cn` against `surface`'s net, matched to it by the straight map between the
/// nearest points `feet` of its ends ([`surface_piece`]: the larger end value plus the
/// second-order term), with the net's own distance to the surface added
/// ([`bisection_residual`]), rounded up: the bisection's bound of that piece, so proved as it
/// is. For a straight curve along a ruling of a ruled net ([`line_on_ruled_net`]) the second
/// term vanishes up to rounding and the bound is the ends'. `None` where the net or a piece
/// enclosure is not had.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn ruled_line_gap_bound(
    k: &Kernel,
    surface: &Surface,
    cn: &NurbsCurve,
    range: [f64; 2],
    feet: [Point2; 2],
) -> Result<Option<f64>> {
    let [lo, hi] = range;
    let Some(net) = NetSurface::of(k, surface, &feet)? else {
        return Ok(None);
    };
    let piece = match surface_piece(cn, range, &net, feet, lo, hi, true) {
        Ok(Some(p)) => p,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Ok(None) | Err(_) => return Ok(None),
    };
    let Some(to_surface) = bisection_residual(k, surface, &net, uv_window(&feet))? else {
        return Ok(None);
    };
    let bound = (Ivl::from(piece.ends) + Ivl::from(piece.with_slack) + Ivl::from(to_surface)).hi;
    Ok(bound.is_finite().then_some(bound))
}

/// 2D UV axis-aligned window `[[u_min, u_max], [v_min, v_max]]`.
type UvBox = [[f64; 2]; 2];

/// UV bounding box of `pts` (`None` if empty or no coordinates are finite).
fn uv_window(pts: &[Point2]) -> Option<UvBox> {
    let mut window = None;
    for &pt in pts {
        uv_box_add(&mut window, pt);
    }
    window
}

/// Widens the 2D UV bounding box `window` to include finite `pt`.
fn uv_box_add(window: &mut Option<UvBox>, pt: Point2) {
    if !(pt.x.is_finite() && pt.y.is_finite()) {
        return;
    }
    *window = Some(match *window {
        Some([[u0, u1], [v0, v1]]) => [[u0.min(pt.x), u1.max(pt.x)], [v0.min(pt.y), v1.max(pt.y)]],
        None => [[pt.x, pt.x], [pt.y, pt.y]],
    });
}

/// Not upstream (tangency-labs/solidcraft#23213): whether the control points of `cn` whose
/// basis functions may not vanish in `[lo, hi]` have one weight and lie on the line through
/// the first and the last of them, each within `1e-9` of that segment's length (the relative
/// scale [`NetSurface::of`] probes to): the curve is then that line there. A choice of the
/// bisection's first pieces only ([`line_on_ruled_net`]), so a rounding either way costs time,
/// never the bound.
fn straight_over(cn: &NurbsCurve, lo: f64, hi: f64) -> bool {
    let mut points: Vec<[f64; 4]> = Vec::new();
    for i in 0..cn.n {
        let (Some(&a), Some(&b)) = (cn.u.get(i), cn.u.get(i + cn.p + 1)) else {
            return false;
        };
        if !(a <= hi && b >= lo) {
            continue;
        }
        let Some(s) = cn.pw.get(4 * i..4 * i + 4) else {
            return false;
        };
        let (Some(&x), Some(&y), Some(&z), Some(&w)) = (s.first(), s.get(1), s.get(2), s.get(3))
        else {
            return false;
        };
        points.push([x, y, z, w]);
    }
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return false;
    };
    let w = first[3];
    if !(w.is_finite() && w > 0.0) || points.iter().any(|q| q[3] != w) {
        return false;
    }
    let at = |q: [f64; 4]| crate::math::Vec3::new(q[0] / w, q[1] / w, q[2] / w);
    let (a, b) = (at(first), at(last));
    let along = b - a;
    let length = along.length();
    if !(length.is_finite() && length > 0.0) {
        return false;
    }
    points
        .iter()
        .all(|&q| (at(q) - a).cross(along).length() <= 1e-9 * length * length)
}

/// The correspondence `W` of `curve` over `[lo, hi]` on `surface` (module docs): a cubic
/// B-spline of parameters `(u, v, 0)` on the curve's own parameter, through the nearest points
/// in `domain` of [`CORRESPONDENCE_POINTS`] equally spaced points of the curve
/// ([`correspondence_samples`]), with the surface's net. `None` where a nearest point is not
/// found or the surface has no net whose parameters are the surface's ([`NetSurface::of`]).
///
/// # Errors
///
/// The kernel's unported and cancelled statuses; those of the curve's evaluation.
pub(crate) fn correspondence(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    curve: &BSplineCurve,
    range: [f64; 2],
) -> Result<Option<(NetSurface<'static>, BSplineCurve)>> {
    let Some((params, uvs)) = correspondence_samples(k, surface, domain, curve, range)? else {
        return Ok(None);
    };
    let Some(net) = NetSurface::of(k, surface, &uvs)? else {
        return Ok(None);
    };
    Ok(interpolated_correspondence(&params, &uvs).map(|w| (net, w)))
}

/// The cubic B-spline of parameters `(u, v, 0)` through `uvs` at the curve parameters
/// `params` (a correspondence, [`correspondence`]); `None` where the interpolation fails.
fn interpolated_correspondence(params: &[f64], uvs: &[Point2]) -> Option<BSplineCurve> {
    use crate::nurbs::crv_fit::p1::ParamMethod;
    let flat: Vec<crate::math::Vec3> = uvs
        .iter()
        .map(|uv| crate::math::Vec3::new(uv.x, uv.y, 0.0))
        .collect();
    BSplineCurve::interpolate_points(
        &flat,
        Some(params),
        3,
        None,
        None,
        false,
        ParamMethod::ChordLength,
    )
    .ok()
}

/// The [`CORRESPONDENCE_POINTS`] equally spaced parameters of `[lo, hi]`.
fn correspondence_params([lo, hi]: [f64; 2]) -> Vec<f64> {
    (0..CORRESPONDENCE_POINTS)
        .map(|i| {
            if i + 1 == CORRESPONDENCE_POINTS {
                hi
            } else {
                lo + (hi - lo) * (i as f64) / ((CORRESPONDENCE_POINTS - 1) as f64)
            }
        })
        .collect()
}

/// The [`CORRESPONDENCE_POINTS`] equally spaced parameters of `curve` over `[lo, hi]` and the
/// parameters in `domain` of their nearest points on `surface`; `None` where a nearest point is
/// not found.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses; those of the curve's evaluation.
fn correspondence_samples(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    curve: &BSplineCurve,
    [lo, hi]: [f64; 2],
) -> Result<Option<(Vec<f64>, Vec<Point2>)>> {
    use crate::curve::curve::Curve;
    use crate::error::ignored;
    use crate::surface::surface::p4::NoObject;
    use crate::surface::surface::p5::DropPointOptions;

    let evaluated = Curve::from(curve.clone_exact());
    let params = correspondence_params([lo, hi]);
    // The nearest points are followed from the middle of the curve out to each end, each drop
    // started from its neighbour's: an end on a side of the net collapsed to one point (the apex
    // of a loft between curves that meet there) has every parameter of that side for its nearest
    // point, and a drop with nothing to start from takes any of them, so `W` would jump there
    // and run past the net. Continued from its neighbour it mostly takes the neighbour's, though
    // not always: the drop at such an end can still leave the neighbour's parameter.
    // [`curve_face_gap_bound`] then also bounds over the end slid back to it ([`slid_ends`]);
    // `seam_bound`, the other user of [`correspondence`], takes the samples as dropped. The
    // bound holds for any `W`, only whether the bisection closes depends on this.
    let n = params.len();
    let mid = n / 2;
    let order: Vec<(usize, Option<usize>)> = (mid..n)
        .map(|i| (i, (i > mid).then(|| i - 1)))
        .chain((0..mid).rev().map(|i| (i, Some(i + 1))))
        .collect();
    let mut found: Vec<Option<Point2>> = vec![None; n];
    for (i, from) in order {
        let Some(&t) = params.get(i) else {
            return Ok(None);
        };
        let guess = from.and_then(|j| found.get(j).copied().flatten());
        let Some(point) =
            ignored(evaluated.evaluate(k, t, 0, true, false))?.and_then(|d| d.into_iter().next())
        else {
            return Ok(None);
        };
        let opts = DropPointOptions {
            guess_uv: guess,
            ..DropPointOptions::default()
        };
        let Some(drop) = ignored(surface.drop_point::<NoObject>(k, point, domain, &opts))? else {
            return Ok(None);
        };
        if !drop.success {
            return Ok(None);
        }
        if let Some(slot) = found.get_mut(i) {
            *slot = Some(drop.result_uv);
        }
    }
    let uvs: Vec<Point2> = found.into_iter().flatten().collect();
    Ok(Some((params, uvs)))
}

/// Puts the correspondence samples `uvs` of a curve piece on one side of the seam of a closed
/// `surface`. The two ends of a closed parameter are one curve of the surface, so the points of
/// a piece that runs a hair past the seam drop at the other end of the parameter from the rest
/// (and one at the seam may drop at either); a cubic through neighbours read at opposite ends
/// runs across the whole parameter between them.
///
/// Followed out both ways from the sample farthest from the seam (the one whose side is surest),
/// a sample more than half the parameter's range from its neighbour is across the seam from it,
/// and is moved to the end of the range its neighbour is nearer: the seam itself, on the
/// neighbour's side. (Neighbouring samples on the same side are never that far apart: a piece
/// round the whole face steps by 1/256 of it.) Any correspondence inside the domain is a
/// witness, so the bound over the moved samples holds whatever was moved.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn on_one_side_of_the_seam(
    k: &Kernel,
    surface: &Surface,
    domain: &crate::geom::extent2d::Extent2d,
    uvs: &mut [Point2],
) -> Result<()> {
    use crate::nurbs::b_spline_surface::SurfParamType;
    let (min, max) = (domain.min(), domain.max());
    for (param, lo, hi) in [
        (SurfParamType::U, min.x, max.x),
        (SurfParamType::V, min.y, max.y),
    ] {
        let along = |uv: &Point2| {
            if param == SurfParamType::U {
                uv.x
            } else {
                uv.y
            }
        };
        let half = 0.5 * (hi - lo);
        let jumps = |w: &[Point2]| matches!(w, [a, b] if (along(a) - along(b)).abs() > half);
        if !uvs.windows(2).any(jumps)
            || !crate::error::ignored(surface.is_closed(k, domain, param, None, false))?
                .is_some_and(|(closed, _)| closed)
        {
            continue;
        }
        let from_seam = |uv: &Point2| (along(uv) - lo).min(hi - along(uv));
        let surest = uvs
            .iter()
            .enumerate()
            .max_by(|a, b| from_seam(a.1).total_cmp(&from_seam(b.1)))
            .map_or(0, |(i, _)| i);
        let follow = |uvs: &mut dyn Iterator<Item = &mut Point2>| {
            let mut last: Option<f64> = None;
            for uv in uvs {
                let mut at = along(uv);
                if let Some(l) = last.filter(|l| (at - l).abs() > half) {
                    at = if l - lo < hi - l { lo } else { hi };
                    if param == SurfParamType::U {
                        uv.x = at;
                    } else {
                        uv.y = at;
                    }
                }
                last = Some(at);
            }
        };
        follow(&mut uvs.iter_mut().skip(surest));
        follow(&mut uvs.iter_mut().take(surest + 1).rev());
    }
    Ok(())
}

/// The correspondence samples `uvs` with each end slid back to its neighbour's parameter where
/// the surface moves by at most `floor` between the end's own parameters and the slid ones;
/// `None` where no end slides. An end on a side of the net collapsed to one point (the apex of
/// a loft between curves that meet there) has every parameter of that side for its nearest
/// point. A drop there can take another one than its neighbour's, and the cubic through the
/// samples then swings across the net between the last two: a line lying on its surface to
/// 1e-12, a side of a Boundary Surface triangle 6000 wide whose other side is collapsed, was
/// bounded at 11.6. The end slid keeps one of its own parameters and takes its neighbour's
/// other one. Any correspondence inside the net's box is a witness, so a bound over the slid
/// samples holds as well, and the caller keeps the smaller of the two; `floor` (the caller's
/// scale) only picks the ends worth that second bound: those where the surface stays put, as
/// on a collapsed side. ([`NetSurface::collapsed_sides`] names only a side whose control
/// points are one point exactly; a fitted net, a Gordon surface's sum of three, need not be.)
/// An end the surface cannot be evaluated at does not slide.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
fn slid_ends(
    k: &Kernel,
    surface: &Surface,
    uvs: &[Point2],
    floor: f64,
) -> Result<Option<Vec<Point2>>> {
    use crate::error::ignored;
    let n = uvs.len();
    if n < 2 {
        return Ok(None);
    }
    let mut slid = uvs.to_vec();
    let mut any = false;
    for (end, next) in [(0, 1), (n - 1, n - 2)] {
        let (Some(&r), Some(&g)) = (uvs.get(end), uvs.get(next)) else {
            return Ok(None);
        };
        let Some(at) = ignored(surface.evaluate_point(k, r))? else {
            continue;
        };
        // along v at the end's own u (a side at constant u), else along u at its own v
        for c in [Point2::new(r.x, g.y), Point2::new(g.x, r.y)] {
            if c == r {
                continue;
            }
            let Some(p) = ignored(surface.evaluate_point(k, c))? else {
                continue;
            };
            if (p - at).length() <= floor {
                if let Some(slot) = slid.get_mut(end) {
                    *slot = c;
                }
                any = true;
                break;
            }
        }
    }
    Ok(any.then_some(slid))
}

// ---- a curve piece against a point, a surface or a curve ------------------------------------

/// What [`curve_piece_gap_bound`] bounds a curve piece's distance to: a point, a surface
/// with the parameters of its points that correspond to the piece's two ends, or a curve
/// with the parameters of those points.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PieceTarget<'a> {
    /// A fixed point.
    Point(crate::math::Point3),
    /// A surface and its parameters at the points matching the piece's first and last end.
    Surface(&'a Surface, [Point2; 2]),
    /// A curve and its parameters at the points matching the piece's first and last end.
    Curve(&'a Curve, [f64; 2]),
}

/// The NURBS data a curve evaluates over `[lo, hi]`, with the error bound of its points
/// against the curve's own: the B-spline a B-spline, ellipse, circle, hyperbola or parabola
/// evaluates (no error: it is that B-spline), and for a line the segment between its two
/// computed end points, within the bound of [`Line::segment_gap_over`] of the line at equal
/// parameters. `None` for other kinds, a NURB that is not
/// well formed, and a range outside the curve's domain.
fn piece_nurbs(curve: &Curve, [lo, hi]: [f64; 2]) -> Option<(NurbsCurve, f64)> {
    use crate::curve::curve::p2::CurveKind;
    let (cn, err) = match curve.kind() {
        CurveKind::Line(l) => {
            let ([p0, p1], err) =
                l.segment_gap_over(&crate::geom::extent1d::Extent1d::from_min_max(lo, hi))?;
            (
                NurbsCurve {
                    p: 1,
                    n: 2,
                    u: vec![lo, lo, hi, hi],
                    pw: vec![p0.x, p0.y, p0.z, 1.0, p1.x, p1.y, p1.z, 1.0],
                },
                err,
            )
        }
        CurveKind::BSpline(_)
        | CurveKind::Ellipse(_)
        | CurveKind::Hyperbola(_)
        | CurveKind::Parabola(_) => (NurbsCurve::of(curve.b_spline_base()?).ok()?, 0.0),
        _ => return None,
    };
    let (d0, d1) = (*cn.u.get(cn.p)?, *cn.u.get(cn.n)?);
    (lo.is_finite() && hi.is_finite() && d0 <= lo && lo <= hi && hi <= d1 && err.is_finite())
        .then_some((cn, err))
}

/// The distinct knots of `cn` strictly inside `(lo, hi)`, in order.
fn interior_knots(cn: &NurbsCurve, lo: f64, hi: f64) -> Vec<f64> {
    let mut out: Vec<f64> = cn.u.iter().copied().filter(|&u| lo < u && u < hi).collect();
    out.dedup();
    out
}

/// The target of one piece, prepared: its NURBS data, the parameter map from the piece's
/// curve parameter and the error bound of its points.
enum Prepared {
    Point(V3<Ivl>),
    Surface(NetSurface<'static>, [Point2; 2]),
    Curve(NurbsCurve, [f64; 2]),
}

/// `w(t)` of the straight map from `[lo, hi]` onto `[w0, w1]`, enclosed for every `t` in `t`.
fn along(t: Ivl, [lo, hi]: [f64; 2], [w0, w1]: [f64; 2]) -> Ivl {
    let slope = (Ivl::from(w1) - Ivl::from(w0)) / (Ivl::from(hi) - Ivl::from(lo));
    Ivl::from(w0) + (t - Ivl::from(lo)) * slope
}

/// [`along`]'s slope, enclosed.
fn slope([lo, hi]: [f64; 2], [w0, w1]: [f64; 2]) -> Ivl {
    (Ivl::from(w1) - Ivl::from(w0)) / (Ivl::from(hi) - Ivl::from(lo))
}

/// `x` cut to `[a, b]` (both ends of `x` past it become its ends): the map's exact values lie
/// between its exact ends, which lie in `[a, b]`, so cutting the enclosure keeps them.
fn clamp_ivl(x: Ivl, a: f64, b: f64) -> Ivl {
    let (lo, hi) = (a.min(b), a.max(b));
    Ivl::new(x.lo.max(lo).min(hi), x.hi.min(hi).max(lo))
}

/// The bound of one piece `[a, b]` of the curve against the surface `s`, matched to it by the
/// straight map from `range` onto `[w0, w1]` ([`target_piece`]'s surface target): the larger
/// end value plus `h^2 / 8 sup |g''|` with the surface's slack past its net, or the Lipschitz
/// form `h sup |g'|` where the box crosses a knot line the surface is only C^0 across. `None`
/// when some enclosure is not finite.
fn surface_piece(
    cn: &NurbsCurve,
    range: [f64; 2],
    s: &NetSurface,
    [w0, w1]: [Point2; 2],
    a: f64,
    b: f64,
    centre: bool,
) -> Result<Option<PieceBound>> {
    let mut ends = 0.0_f64;
    for t in [a, b] {
        let at = Ivl::from(t);
        let Some(c0) = curve_derivs_over(cn, at, 0, None)?.first().copied() else {
            return Ok(None);
        };
        let w = V3 {
            x: clamp_ivl(along(at, range, [w0.x, w1.x]), w0.x, w1.x),
            y: clamp_ivl(along(at, range, [w0.y, w1.y]), w0.y, w1.y),
            z: Ivl::from(0.0),
        };
        let q = s.partials(&[w], 0, 0)?.0.at(0, 0);
        let Some(g) = norm_upper(minus(c0, q)) else {
            return Ok(None);
        };
        ends = ends.max(g);
    }
    let span = Ivl::new(a, b);
    let h = Ivl::from(b) - Ivl::from(a);
    let cd = if centre {
        curve_derivs_for_gap(cn, span, 2)?
    } else {
        curve_derivs_over(cn, span, 2, None)?
    };
    let (Some(c1), Some(c2)) = (cd.get(1).copied(), cd.get(2).copied()) else {
        return Ok(None);
    };
    let (u1, v1) = (slope(range, [w0.x, w1.x]), slope(range, [w0.y, w1.y]));
    let w = V3 {
        x: clamp_ivl(along(span, range, [w0.x, w1.x]), w0.x, w1.x),
        y: clamp_ivl(along(span, range, [w0.y, w1.y]), w0.y, w1.y),
        z: Ivl::from(0.0),
    };
    let surf_centre = centre && s.far_from_origin;
    // (S o w)'' = S_uu u'^2 + 2 S_uv u'v' + S_vv v'^2 where the surface is C^1
    // across every knot line the box crosses; else g is Lipschitz, with the
    // one-sided first partials hulled
    let term = match s.partials_with(&[w], 2, 1, surf_centre) {
        Ok((p, slack)) => {
            let mut swpp = scaled(p.at(2, 0), u1 * u1);
            swpp = plus(swpp, scaled(p.at(1, 1), Ivl::from(2.0) * u1 * v1));
            swpp = plus(swpp, scaled(p.at(0, 2), v1 * v1));
            let Some(m) = norm_upper(minus(c2, swpp)) else {
                return Ok(None);
            };
            (h * h * Ivl::from(m) * Ivl::from(0.125), slack)
        }
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => {
            let (p, slack) = s.partials_with(&[w], 1, 0, surf_centre)?;
            let sw = plus(scaled(p.at(1, 0), u1), scaled(p.at(0, 1), v1));
            let Some(m) = norm_upper(minus(c1, sw)) else {
                return Ok(None);
            };
            (h * Ivl::from(m), slack)
        }
    };
    Ok(PieceBound::with(ends, term.0, term.1))
}

/// The bound of one piece `[a, b]` of the curve against the target (a surface's with its slack
/// past its net, as [`second_term`]), `None` when some enclosure is not finite (module docs; the same chord bound as [`piece`] with the straight map in place of the
/// correspondence `W`). A target curve whose
/// knot lies inside the piece's image, or a surface only C^0 across a knot line the box
/// crosses, is bounded by the Lipschitz form, `h sup |g'|`.
fn target_piece(
    cn: &NurbsCurve,
    range: [f64; 2],
    target: &Prepared,
    a: f64,
    b: f64,
) -> Result<Option<PieceBound>> {
    if let Prepared::Surface(s, w) = target {
        return surface_piece(cn, range, s, *w, a, b, true);
    }
    let mut ends = 0.0_f64;
    for t in [a, b] {
        let at = Ivl::from(t);
        let Some(c0) = curve_derivs_over(cn, at, 0, None)?.first().copied() else {
            return Ok(None);
        };
        let q = match target {
            Prepared::Point(p) => *p,
            // (bounded by `surface_piece` above)
            Prepared::Surface(..) => return Ok(None),
            Prepared::Curve(dn, [s0, s1]) => {
                let s = clamp_ivl(along(at, range, [*s0, *s1]), *s0, *s1);
                let Some(d0) = curve_derivs_over(dn, s, 0, None)?.first().copied() else {
                    return Ok(None);
                };
                d0
            }
        };
        let Some(g) = norm_upper(minus(c0, q)) else {
            return Ok(None);
        };
        ends = ends.max(g);
    }
    let span = Ivl::new(a, b);
    let h = Ivl::from(b) - Ivl::from(a);
    let cd = curve_derivs_over(cn, span, 2, None)?;
    let (Some(c1), Some(c2)) = (cd.get(1).copied(), cd.get(2).copied()) else {
        return Ok(None);
    };
    // (g', g'') of g = c - target(w), the map straight (w'' = 0); `None` for the second
    // where it is not defined over the piece
    let (g1, g2) = match target {
        Prepared::Point(_) => (c1, Some(c2)),
        // (bounded by `surface_piece` above)
        Prepared::Surface(..) => return Ok(None),
        Prepared::Curve(dn, [s0, s1]) => {
            let w1 = slope(range, [*s0, *s1]);
            let s = clamp_ivl(along(span, range, [*s0, *s1]), *s0, *s1);
            let dd = curve_derivs_over(dn, s, 2, None)?;
            let (Some(d1), Some(d2)) = (dd.get(1).copied(), dd.get(2).copied()) else {
                return Ok(None);
            };
            // a knot of the target inside the image: its derivatives are hulled over two
            // pieces, the second-order bound needs one
            let kinked = !interior_knots(dn, s.lo, s.hi).is_empty();
            let g1 = minus(c1, scaled(d1, w1));
            let g2 = (!kinked).then(|| minus(c2, scaled(d2, w1 * w1)));
            (g1, g2)
        }
    };
    let term = if let Some(gpp) = g2 {
        let Some(m) = norm_upper(gpp) else {
            return Ok(None);
        };
        (h * h * Ivl::from(m) * Ivl::from(0.125)).hi
    } else {
        let Some(m) = norm_upper(g1) else {
            return Ok(None);
        };
        (h * Ivl::from(m)).hi
    };
    Ok(term.is_finite().then(|| PieceBound::exact(ends, term)))
}

/// Not upstream (WR-410): a proved upper bound on the distance from every point of `curve`
/// between its parameters `t[0]` and `t[1]` (either order) to `target`: no point of that
/// piece is farther from the target. A surface or curve target is matched to the piece by
/// the straight map from `t` onto its own parameters at the two ends (a witness only:
/// `dist(c(t), S) <= |c(t) - S(w(t))|` for any `w`, so the map decides how tight the bound
/// is, never whether it holds), and the bound is that of [`certified_gap`]'s module docs: the
/// larger end value plus `h^2 / 8 sup |g''|` per piece, the pieces cut at the curve's knots
/// and bisected, every value enclosed in outward-rounded intervals. Bisection stops once the
/// bound passes `limit` (it is then returned) or closes below `floor`. Against a cone (or
/// cylinder) the piece is bounded to the target's net, and the distance from the whole net to
/// the formula ([`cone_net_offset`], rounded up) is added, so the bound is the surface's
/// (#21600).
///
/// `None` when no bound is made: a curve kind without NURBS data ([`piece_nurbs`]), a range
/// or target range outside its curve's domain, a surface without a net matching it at the
/// two parameters (`NetSurface::of`), or a piece the bisection cannot bound.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub(crate) fn curve_piece_gap_bound(
    k: &Kernel,
    curve: &Curve,
    t: [f64; 2],
    target: PieceTarget<'_>,
    floor: f64,
    limit: f64,
) -> Result<Option<f64>> {
    let [t0, t1] = t;
    if !(t0.is_finite() && t1.is_finite() && t0 != t1 && floor >= 0.0) {
        return Ok(None);
    }
    // the piece runs from lo to hi; the target's ends follow it
    let (lo, hi, flip) = if t0 < t1 {
        (t0, t1, false)
    } else {
        (t1, t0, true)
    };
    let Some((cn, err)) = piece_nurbs(curve, [lo, hi]) else {
        return Ok(None);
    };
    let (prepared, target_err, net_off) = match target {
        PieceTarget::Point(p) => {
            let p = V3 {
                x: Ivl::from(p.x),
                y: Ivl::from(p.y),
                z: Ivl::from(p.z),
            };
            (Prepared::Point(p), 0.0, 0.0)
        }
        PieceTarget::Surface(s, [w0, w1]) => {
            let ends = if flip { [w1, w0] } else { [w0, w1] };
            let Some(net) = NetSurface::of(k, s, &ends)? else {
                return Ok(None);
            };
            // (#21600 review: the bound is to the net's image; a cone's distance off its net
            // over the whole net added, the two ends giving no box to hold the trim in)
            let Some(off) = cone_net_offset(k, s, &net, None)? else {
                return Ok(None);
            };
            (Prepared::Surface(net, ends), 0.0, off)
        }
        PieceTarget::Curve(c, [s0, s1]) => {
            let ends = if flip { [s1, s0] } else { [s0, s1] };
            let Some((dn, derr)) = piece_nurbs(c, [ends[0].min(ends[1]), ends[0].max(ends[1])])
            else {
                return Ok(None);
            };
            (Prepared::Curve(dn, ends), derr, 0.0)
        }
    };
    let range = [lo, hi];
    let mut cuts = vec![lo];
    cuts.extend(interior_knots(&cn, lo, hi));
    cuts.push(hi);
    // (each piece with its parent's slack, infinite for a first piece)
    let mut stack: Vec<(f64, f64, u32, f64)> = cuts
        .windows(2)
        .rev()
        .filter_map(|w| match *w {
            [a, b] => Some((a, b, 0, f64::INFINITY)),
            _ => None,
        })
        .collect();
    // (a target's own rounding first, then a cone's residual, each rounded up; a target that
    // adds neither gives the bound it gave before)
    let Some(extra) = plus_net_offset(err + target_err, net_off) else {
        return Ok(None);
    };
    let mut worst = 0.0_f64;
    let mut made = stack.len();
    while let Some((a, b, depth, parent)) = stack.pop() {
        let mid = 0.5 * (a + b);
        let last = depth >= MAX_DEPTH || !(a < mid && mid < b) || made + 2 > MAX_PIECES;
        let mut slack = f64::INFINITY;
        match target_piece(&cn, range, &prepared, a, b) {
            Ok(Some(p)) => {
                let bound = (Ivl::from(p.ends) + Ivl::from(p.with_slack) + Ivl::from(extra)).hi;
                if !bound.is_finite() {
                    return Ok(None);
                }
                // (past the limit at an end: no cut can bring it back)
                if (Ivl::from(p.ends) + Ivl::from(extra)).hi > limit {
                    return Ok(Some(bound));
                }
                if last || p.closes(parent, CLOSE_RELATIVE, floor) {
                    worst = worst.max(bound);
                    continue;
                }
                slack = p.slack;
            }
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Ok(None) | Err(_) => {
                if last {
                    return Ok(None);
                }
            }
        }
        made += 2;
        stack.push((mid, b, depth + 1, slack));
        stack.push((a, mid, depth + 1, slack));
    }
    Ok(worst.is_finite().then_some(worst))
}

/// Points of a UV trim at which its surface's net is checked to give the surface's point
/// ([`NetSurface::of`]): a sanity probe that the net is parameterised as the surface, never
/// part of the bound.
const TRIM_PROBES: usize = 9;

/// The exact NURBS data of `c` as the kernel evaluates it, with the rounding by which its
/// points can differ from that data's: a B-spline or an ellipse is its NURB (the kernel
/// evaluates it there, so the slack is zero); a line is evaluated analytically, `P + s V`,
/// and its NURB is the segment through its two control points, the slack how far the two can
/// be apart ([`line_nurb_slack`]).
/// `None` for any other kind, or data that is not a valid NURBS net.
fn exact_curve_data(c: &Curve, is_2d: bool) -> Result<Option<(NurbsCurve, f64)>> {
    use crate::curve::curve::CurveKind;
    use crate::surface::surface::exact_pieces::exact_nurbs_curve_data;
    let line_base;
    let (bs, line) = match c.kind() {
        CurveKind::BSpline(bs) => (bs, None),
        CurveKind::Ellipse(e) => (e.base(), None),
        CurveKind::Line(l) => {
            line_base = l.base_with_nurb()?;
            (&*line_base, Some(l))
        }
        _ => return Ok(None),
    };
    let Ok((cn, _, _, _, _)) = exact_nurbs_curve_data(bs, is_2d) else {
        return Ok(None);
    };
    let Some(l) = line else {
        return Ok(Some((cn, 0.0)));
    };
    Ok(line_nurb_slack(l, &cn, is_2d).map(|slack| (cn, slack)))
}

/// A bound `L` with `|S(p) - S(q)| <= L d` for the plane `s` and UV points `p`, `q` within `d`
/// of each other in each coordinate, both within `d` of the segment between the UV points
/// `ends` (a UV line's NURB): `None` unless `s` is a plane whose NURB is a polynomial bilinear
/// patch. Over its domain `[u0, u1] x [v0, v1]` with corners `P_ij`, `S_u` at the `v` fraction
/// `β` is `((1 - β)(P_10 - P_00) + β (P_11 - P_01)) / (u1 - u0)`, whose norm is convex in `β`,
/// so over any `β` range it is at most the larger of its values at the range's ends; the range
/// taken is the segment's box widened by `d`, joined with `[0, 1]`. Likewise `S_v`, and
/// `|S(p) - S(q)| <= (max |S_u| + max |S_v|) d`. A difference of two floats rounds by at most
/// `ε` of itself, a quotient, product or square root likewise; each is covered by a factor
/// `1 + 16 ε` (and an absolute `8 ε` of the box's coordinates for its fractions).
///
/// Not upstream (#18166): it carries a UV line's evaluation slack ([`line_evaluation_slack`])
/// to the plane, for a trim that is a line.
#[must_use]
pub fn plane_uv_lipschitz(s: &Surface, ends: &[crate::nurbs::math::CPoint], d: f64) -> Option<f64> {
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::surface::SurfaceKind;
    let SurfaceKind::Plane(plane) = s.kind() else {
        return None;
    };
    let base = plane.base_with_nurb().ok()?;
    let net = base.gw_nurb()?;
    let [u0, _, _, u1] = <[f64; 4]>::try_from(net.u_knots()).ok()?;
    let [v0, _, _, v1] = <[f64; 4]>::try_from(net.v_knots()).ok()?;
    let rows = net.cpts();
    if net.degrees() != (1, 1)
        || !(u1 > u0 && v1 > v0)
        || rows.len() != 2
        || rows.iter().any(|r| r.len() != 2)
    {
        return None;
    }
    let polynomial = |c: &CPoint| c.w == NOW || c.w == 1.0;
    let pt = |i: usize, j: usize| -> Option<[f64; 3]> {
        let c = rows.get(i)?.get(j)?;
        polynomial(c).then_some([c.x, c.y, c.z])
    };
    let (p00, p10, p01, p11) = (pt(0, 0)?, pt(1, 0)?, pt(0, 1)?, pt(1, 1)?);
    let grow = 1.0 + 16.0 * f64::EPSILON;
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for c in ends {
        if !polynomial(c) {
            return None;
        }
        for ((l, h), x) in lo.iter_mut().zip(hi.iter_mut()).zip([c.x, c.y]) {
            *l = l.min(x - d);
            *h = h.max(x + d);
        }
    }
    // the fraction of `x` in `[a, b]`, moved out by its rounding (`lower` toward -inf)
    let frac = |x: f64, a: f64, b: f64, lower: bool| {
        let r = (x - a) / (b - a);
        let e = (r.abs() * 16.0 + (x.abs() + a.abs()) / (b - a) * 8.0) * f64::EPSILON;
        if lower {
            (r - e).min(0.0)
        } else {
            (r + e).max(1.0)
        }
    };
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    // `|(1 - t) a + t b|` rounded up: each term within `(|a| + |b|)(1 + |t|) 4 ε` of exact
    let norm_at = |a: [f64; 3], b: [f64; 3], t: f64| {
        let [a0, a1, a2] = a;
        let [b0, b1, b2] = b;
        let v = [
            (1.0 - t) * a0 + t * b0,
            (1.0 - t) * a1 + t * b1,
            (1.0 - t) * a2 + t * b2,
        ];
        let m = a.iter().chain(&b).fold(0.0_f64, |m, x| m.max(x.abs()));
        ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
            + m * (1.0 + t.abs()) * 16.0 * f64::EPSILON)
            * grow
    };
    let su = |t: f64| norm_at(sub(p10, p00), sub(p11, p01), t) * grow;
    let sv = |t: f64| norm_at(sub(p01, p00), sub(p11, p10), t) * grow;
    let (b_lo, b_hi) = (frac(lo[1], v0, v1, true), frac(hi[1], v0, v1, false));
    let (a_lo, a_hi) = (frac(lo[0], u0, u1, true), frac(hi[0], u0, u1, false));
    let lu = su(b_lo).max(su(b_hi)) / ((u1 - u0) / grow);
    let lv = sv(a_lo).max(sv(a_hi)) / ((v1 - v0) / grow);
    let l = (lu + lv) * grow;
    l.is_finite().then_some(l)
}

/// A bound on `|S(p) - S(q)|` for the surface `s` and UV points `p`, `q` within `d` of each
/// other in each coordinate, both within `d` of the segment between the UV points `ends` (a UV
/// line's NURB, so `d` its [`line_evaluation_slack`]): what a UV line's analytic evaluation
/// adds to the bound [`trim_image_gap_bound`] gives for its NURB. On a plane it is
/// [`plane_uv_lipschitz`] times `d`. On another surface with an exact net
/// ([`NetSurface::of_exact`], probed at `ends`), the net's first partials are enclosed in
/// interval arithmetic over the segment's box widened by `d` ([`NetSurface::partials`]),
/// which holds `p`, `q` and the segment between them: the net is continuous and piecewise
/// polynomial there, so `|S~(p) - S~(q)| <= (sup |S_u| + sup |S_v|) d` along that segment,
/// `S~` the net with its end spans continued past the net. Where the box overshoots the net
/// (a seam on the domain's boundary, its parameters a rounding out), the surface is taken at
/// the clamped point as the gap bound takes it, within the partials' slack of `S~` at each of
/// `p` and `q`: twice the slack is added. `None` for a surface without an exact net, `ends`
/// that are not polynomial points, a box the partials refuse, or numbers not finite.
///
/// Not upstream (#18923): the WR-450 certificate of the UV lines a copied analytic face keeps.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn uv_line_slack_on_surface(
    k: &Kernel,
    s: &Surface,
    ends: &[crate::nurbs::math::CPoint],
    d: f64,
) -> Result<Option<f64>> {
    use crate::nurbs::math::NOW;
    use crate::surface::surface::SurfaceKind;
    if matches!(s.kind(), SurfaceKind::Plane(_)) {
        return Ok(plane_uv_lipschitz(s, ends, d)
            .map(|l| l * d * (1.0 + 4.0 * f64::EPSILON))
            .filter(|x| x.is_finite()));
    }
    if !(d.is_finite() && d >= 0.0) || ends.is_empty() {
        return Ok(None);
    }
    let mut u = Ivl::new(f64::INFINITY, f64::NEG_INFINITY);
    let mut v = u;
    let mut probes = Vec::new();
    for c in ends {
        if !(c.w == NOW || c.w == 1.0) || !(c.x.is_finite() && c.y.is_finite()) {
            return Ok(None);
        }
        let du = Ivl::from(c.x) - Ivl::from(d);
        let dv = Ivl::from(c.y) - Ivl::from(d);
        let eu = Ivl::from(c.x) + Ivl::from(d);
        let ev = Ivl::from(c.y) + Ivl::from(d);
        u = Ivl::new(u.lo.min(du.lo), u.hi.max(eu.hi));
        v = Ivl::new(v.lo.min(dv.lo), v.hi.max(ev.hi));
        probes.push(Point2::new(c.x, c.y));
    }
    let Some(net) = NetSurface::of_exact(k, s, &probes)? else {
        return Ok(None);
    };
    let w = V3 {
        x: u,
        y: v,
        z: Ivl::from(0.0),
    };
    let Ok((p, slack)) = net.partials(&[w], 1, 0) else {
        return Ok(None);
    };
    let (Some(su), Some(sv)) = (norm_upper(p.at(1, 0)), norm_upper(p.at(0, 1))) else {
        return Ok(None);
    };
    let bound =
        ((Ivl::from(su) + Ivl::from(sv)) * Ivl::from(d) + Ivl::from(2.0) * Ivl::from(slack)).hi;
    Ok(bound.is_finite().then_some(bound))
}

/// Not upstream: [`line_nurb_slack`] of the line `l` and its NURB (made on a copy when it has
/// none), a UV line when `is_2d`: how far its analytic point can be from its NURB's exact point
/// at the same parameter. `None` where that NURB's data is not two control points of weight
/// one, or a number is not finite.
#[must_use]
pub fn line_evaluation_slack(l: &Line, is_2d: bool) -> Option<f64> {
    use crate::surface::surface::exact_pieces::exact_nurbs_curve_data;
    let base = l.base_with_nurb().ok()?;
    let (cn, _, _, _, _) = exact_nurbs_curve_data(&base, is_2d).ok()?;
    line_nurb_slack(l, &cn, is_2d)
}

/// Not upstream: a bound on the distance between a line's analytic point (`P + s scale V`,
/// [`Line::evaluate_point`]) at a NURB parameter `t` of the domain of `cn`, the line's NURB
/// data (two control points `Q_0`, `Q_1` of weight one), and the exact point of that NURB at
/// `t`. With `E(t)` the line's exact point (affine in `t`): the analytic point is within
/// `e(t)` ([`Curve::point_error_bound`]) of `E(t)` in each coordinate, and `e` grows with `|s|`,
/// affine in `t`, so it is at most its larger value at the domain's ends `t_0`, `t_1`. Each
/// `Q_i` is within `|Q_i - A(t_i)| + e(t_i)` of `E(t_i)` in each coordinate (`A` the analytic
/// point, the difference measured and rounded up), so the NURB's point, the blend of the `Q_i`
/// by `1 - λ` and `λ` with `E` affine, is within the larger of those of `E(t)`. The sum of the
/// two, per coordinate, times `√3` for the distance, rounded up. Unlike a bound in the size of
/// the NURB's own points, this holds for a piece of a line far from its point `P`, and for a
/// NURB that is not the line's (the difference is counted). `None` for data of another shape or
/// numbers not finite.
fn line_nurb_slack(l: &Line, cn: &NurbsCurve, is_2d: bool) -> Option<f64> {
    if cn.p != 1 || cn.n != 2 {
        return None;
    }
    let (t0, t1) = (*cn.u.get(1)?, *cn.u.get(2)?);
    let up = |x: f64| x * (1.0 + 4.0 * f64::EPSILON);
    let dims = if is_2d { 2 } else { 3 };
    let mut e_max = 0.0_f64;
    let mut q_max = 0.0_f64;
    for (i, t) in [t0, t1].into_iter().enumerate() {
        let q = cn.pw.get(4 * i..4 * i + 4)?;
        if q.get(3) != Some(&1.0) {
            return None;
        }
        let e = l.point_error(t)?;
        let a = l.evaluate_point(t);
        let off = [a.x, a.y, a.z]
            .iter()
            .zip(q)
            .take(dims)
            .fold(0.0_f64, |m, (a, q)| m.max(up((a - q).abs())));
        e_max = e_max.max(e);
        q_max = q_max.max(up(off + e));
    }
    let slack = up(up(e_max + q_max) * up(3.0_f64.sqrt()));
    slack.is_finite().then_some(slack)
}

/// Newton steps toward the nearest curve parameter of each trim image point ([`reparametrisation`]):
/// only how tight the bound is depends on them, never whether it holds.
const NEAREST_STEPS: usize = 6;
/// The most points `ψ` passes through, and the deepest it halves a gap between two of them
/// ([`reparametrisation`]).
const PSI_MAX_POINTS: usize = 4097;
const PSI_MAX_DEPTH: u32 = 16;
/// The narrowest gap between two points of `ψ` that halving makes: a piece of the bisection
/// this many halvings above its deepest ([`MAX_DEPTH`]), so a steep stretch of `ψ` spans
/// pieces the bisection can still split (`ψ` steep over a narrower gap leaves its second-order
/// term large in the deepest piece that holds it).
const PSI_MIN_GAP_LEVELS: u32 = 10;
/// The pieces each knot span of the curve and of the trim is cut into for `ψ`'s first points.
const PSI_PER_SPAN: usize = 4;

/// The curve parameter near `guess` (within `[lo, hi]`) of the curve point nearest `target`,
/// by a few Newton steps, with the curve's speed there; the guess itself where a step fails.
/// The parameter returned is the one of the steps' points (the guess included) nearest
/// `target`: where the curve is slow, a step can overshoot to a far stretch of it, and a
/// point of `ψ` there pulls `C(ψ)` off the image (#18166, `brep_mirror` `mat0094`).
fn nearest_param(
    k: &Kernel,
    curve: &Curve,
    target: crate::math::Point3,
    guess: f64,
    [lo, hi]: [f64; 2],
) -> Result<(f64, f64)> {
    use crate::error::ignored;
    let mut t = guess;
    // (parameter, distance, speed) of the nearest point so far
    let mut best = (guess, f64::INFINITY, 0.0);
    for step in 0..=NEAREST_STEPS {
        let Some(d) = ignored(curve.evaluate(k, t, 1, true, false))? else {
            break;
        };
        let (Some(&c0), Some(&c1)) = (d.first(), d.get(1)) else {
            break;
        };
        let den = c1.dot(c1);
        let dist = c0.distance(target);
        if dist < best.1 {
            best = (t, dist, den.sqrt());
        }
        let next = t + (target - c0).dot(c1) / den;
        if step == NEAREST_STEPS || !(den > 0.0 && next.is_finite()) {
            break;
        }
        t = next.max(lo).min(hi);
    }
    Ok((best.0, best.2))
}

/// The reparametrisation `ψ` of the curve onto the trim's parameter `s` over `range`: the C^1
/// cubic [`hermite_psi`] through points `(s_i, t_i)`, `t_i` the parameter of the curve point
/// nearest the trim image at `s_i` (a few Newton steps), `ψ(lo) = lo` and `ψ(hi) = hi`. The
/// points are uniform and cut each span between the `knots` (the curve's and the trim's) into
/// [`PSI_PER_SPAN`], and a gap between
/// two is halved where the nearest parameter at its middle is off their mean by more than
/// `refine` along the curve (a trim image that runs ahead or behind the curve over a short
/// stretch), up to [`PSI_MAX_POINTS`] and [`PSI_MAX_DEPTH`]. The built `ψ` is then checked at
/// each gap's middle and refined where `C(ψ)` there is farther from the image than at both of
/// the gap's ends by more than `refine`, in at most [`PSI_MAX_DEPTH`] rounds. Neither halves a
/// gap below twice the piece of [`PSI_MIN_GAP_LEVELS`]: where the nearest parameter jumps (the
/// trim's image leaves one stretch of the curve for another, #18166 `feature_executive`
/// `single_face_fillet1019_8`), halving would chase the jump down to a gap a few units in the
/// last place wide, and `ψ`'s steep step there would hold the bound at 15. Any `ψ` gives a
/// bound; this one keeps `C(ψ(s))` near the image point at `s`, so the bound measures the
/// distance between the two curves, not how far apart their common parameters slip. `None`
/// when it cannot be built.
fn reparametrisation(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    [lo, hi]: [f64; 2],
    knots: &[f64],
    refine: f64,
) -> Result<Option<NurbsCurve>> {
    use crate::error::ignored;

    let image = |si: f64| -> Result<Option<crate::math::Point3>> {
        let Some(w) = ignored(uv.evaluate_point(k, si))? else {
            return Ok(None);
        };
        ignored(surface.evaluate_point(k, Point2::new(w.x, w.y)))
    };
    // the first points: uniform, and each knot span of the trim and of the curve (on the
    // curve's parameter, close to the trim's) cut into a few, where the image can turn
    let uniform = CORRESPONDENCE_POINTS - 1;
    let mut breaks: Vec<f64> = vec![lo];
    breaks.extend(knots.iter().copied().filter(|&x| lo < x && x < hi));
    breaks.push(hi);
    breaks.sort_by(f64::total_cmp);
    breaks.dedup();
    let mut at: Vec<f64> = (0..uniform)
        .map(|i| lo + (hi - lo) * (i as f64) / (uniform as f64))
        .collect();
    if (breaks.len() - 1) * PSI_PER_SPAN + uniform < PSI_MAX_POINTS {
        for w in breaks.windows(2) {
            if let [a, b] = w {
                at.extend(
                    (0..PSI_PER_SPAN).map(|j| a + (b - a) * (j as f64) / (PSI_PER_SPAN as f64)),
                );
            }
        }
    }
    at.push(hi);
    at.retain(|&x| lo <= x && x <= hi);
    at.sort_by(f64::total_cmp);
    // (a knot at a uniform point, rounded apart by a few units in the last place: two points
    // that close, each with its own nearest parameter, would make `ψ` all but vertical there;
    // the ends stay `lo` and `hi`)
    at.dedup_by(|x, prev| *x - *prev <= 4.0 * f64::EPSILON * x.abs().max(prev.abs()));
    if let Some(last) = at.last_mut() {
        *last = hi;
    }
    if at.len() < 2 {
        at = vec![lo, hi];
    }
    let n = at.len();
    // the narrowest gap halving makes: a bisection piece `PSI_MIN_GAP_LEVELS` above its deepest
    let min_gap =
        (hi - lo) / (FIRST_PIECES as f64) / f64::from(1_u32 << (MAX_DEPTH - PSI_MIN_GAP_LEVELS));
    let mut first: Vec<(f64, f64)> = Vec::new();
    for (i, &si) in at.iter().enumerate() {
        k.check_cancelled(OP)?;
        let Some(p) = image(si)? else {
            return Ok(None);
        };
        let t = if i == 0 {
            lo
        } else if i + 1 == n {
            hi
        } else {
            nearest_param(k, curve, p, si, [lo, hi])?.0
        };
        first.push((si, t));
    }
    let mut points: Vec<(f64, f64)> = first.iter().take(1).copied().collect();
    let mut count = n;
    for pair in first.windows(2) {
        let [a, b] = pair else {
            return Ok(None);
        };
        let mut stack = vec![(*a, *b, 0_u32)];
        while let Some((a, b, depth)) = stack.pop() {
            let m = 0.5 * (a.0 + b.0);
            if depth < PSI_MAX_DEPTH
                && count < PSI_MAX_POINTS
                && b.0 - a.0 >= 2.0 * min_gap
                && a.0 < m
                && m < b.0
            {
                k.check_cancelled(OP)?;
                let guess = 0.5 * (a.1 + b.1);
                let Some(p) = image(m)? else {
                    return Ok(None);
                };
                let (tm, speed) = nearest_param(k, curve, p, guess, [lo, hi])?;
                if (tm - guess).abs() * speed > refine {
                    count += 1;
                    stack.push(((m, tm), b, depth + 1));
                    stack.push((a, (m, tm), depth + 1));
                    continue;
                }
            }
            points.push(b);
        }
    }
    // The halving above compares the nearest parameter at a gap's middle with the mean of its
    // ends, but `ψ` is a cubic whose slopes come from the neighbouring points: a gap whose ends
    // are on the correspondence can still bow off it (a slope set to zero where the points turn
    // back over a sub-micron knot span leaves the next gap lagging by 4/27 of its width, #18166).
    // So the built `ψ` is checked at each gap's middle: where `C(ψ)` there is farther from the
    // image than at both of the gap's ends by more than `refine`, it bows the gap's `g` above
    // what its end values show, and the nearest point found from `ψ` is added. The test is on
    // the distance, not the parameter: where the parameter is off but the distance is not (the
    // last gap, where `ψ(hi) = hi` holds `ψ` to the curve's end while the image's nearest point
    // is short of it), a point would only make `ψ` steeper and its second-order term larger.
    // `ψ` is rebuilt until no middle bows, in at most [`PSI_MAX_DEPTH`] rounds.
    let Some(mut psi) = hermite_psi(&points, [lo, hi]) else {
        return Ok(None);
    };
    // |C(ψ(s)) - S(W(s))| in double arithmetic (only steering), with `ψ(s)` and the image point
    // (`ψ(s)` by `psi_at`, not enclosed: a reparametrisation's checks are a thousand of these
    // per trim, and only which points it gets, never whether its bound holds, depends on them)
    let off = |psi: &NurbsCurve, si: f64| -> Result<Option<(f64, f64, crate::math::Point3)>> {
        let Some(at) = psi_at(psi, si, [lo, hi]) else {
            return Ok(None);
        };
        let (Some(p), Some(c)) = (image(si)?, ignored(curve.evaluate_point(k, at))?) else {
            return Ok(None);
        };
        Ok(Some((c.distance(p), at, p)))
    };
    // (each gap's piece of `ψ` depends only on a few points around it, so a round checks only
    // the gaps a point added in the round before can have changed (`dirty`): the others have
    // the same piece, bit for bit, and did not bow; and a point's own distance, which two
    // gaps share, is found once a round (`ends`))
    let mut dirty = vec![true; points.len().saturating_sub(1)];
    for _ in 0..PSI_MAX_DEPTH {
        let mut extra: Vec<(f64, f64)> = Vec::new();
        let mut ends: Vec<Option<f64>> = vec![None; points.len()];
        let mut end_off = |psi: &NurbsCurve, i: usize, s: f64| -> Result<Option<f64>> {
            if let Some(&Some(d)) = ends.get(i) {
                return Ok(Some(d));
            }
            let d = off(psi, s)?.map(|x| x.0);
            if let (Some(slot), Some(d)) = (ends.get_mut(i), d) {
                *slot = Some(d);
            }
            Ok(d)
        };
        for (i, pair) in points.windows(2).enumerate() {
            let [a, b] = pair else {
                return Ok(None);
            };
            let m = 0.5 * (a.0 + b.0);
            if !(b.0 - a.0 >= 2.0 * min_gap && a.0 < m && m < b.0) {
                continue;
            }
            if count >= PSI_MAX_POINTS {
                break;
            }
            if dirty.get(i) != Some(&true) {
                continue;
            }
            k.check_cancelled(OP)?;
            let (Some(da), Some(db), Some((dm, at, p))) = (
                end_off(&psi, i, a.0)?,
                end_off(&psi, i + 1, b.0)?,
                off(&psi, m)?,
            ) else {
                return Ok(None);
            };
            // (refined only where the middle is farther than both ends by `refine`; a NaN
            // anywhere is no reason to)
            if dm.partial_cmp(&(da.max(db) + refine)) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let (tm, _) = nearest_param(k, curve, p, at, [lo, hi])?;
            count += 1;
            extra.push((m, tm));
        }
        if extra.is_empty() {
            break;
        }
        // (points added, flagged, merged in order: each extra point lies inside its own gap)
        let mut merged: Vec<((f64, f64), bool)> = points.iter().map(|&x| (x, false)).collect();
        merged.extend(extra.into_iter().map(|x| (x, true)));
        merged.sort_by(|x, y| x.0 .0.total_cmp(&y.0 .0));
        points = merged.iter().map(|x| x.0).collect();
        // gap `i` (points `i`, `i + 1`) is checked again where a point from `i - 3` to `i + 4`
        // is new: its piece's control values come from the pieces either side of it, whose
        // slopes reach one point further (`i - 2` to `i + 3`), and an end's distance may be
        // taken on the piece before it
        dirty = (0..points.len().saturating_sub(1))
            .map(|i| {
                merged
                    .get(i.saturating_sub(3)..(i + 5).min(merged.len()))
                    .is_some_and(|w| w.iter().any(|x| x.1))
            })
            .collect();
        let Some(rebuilt) = hermite_psi(&points, [lo, hi]) else {
            return Ok(None);
        };
        psi = rebuilt;
    }
    Ok(Some(psi))
}

/// The C^1 piecewise cubic through `points` (`(s_i, t_i)`, `s` increasing from `lo` to `hi`)
/// with Fritsch-Butland slopes (no overshoot where the `t_i` are monotone), as a non-rational
/// B-spline with double interior knots: its control values are the inner Bezier points of each
/// piece, clamped into `[lo, hi]`, its first `lo` and its last `hi`. The double knots make the
/// B-spline C^1 whatever its control values are; the values only decide how close it stays to
/// the points. `None` for fewer than two points or `s` not increasing.
fn hermite_psi(points: &[(f64, f64)], [lo, hi]: [f64; 2]) -> Option<NurbsCurve> {
    let pieces = points.len().saturating_sub(1);
    if pieces == 0 || points.windows(2).any(|w| !matches!(w, [a, b] if a.0 < b.0)) {
        return None;
    }
    let slope = |i: usize| -> f64 {
        match (points.get(i), points.get(i + 1)) {
            (Some(a), Some(b)) => (b.1 - a.1) / (b.0 - a.0),
            _ => 0.0,
        }
    };
    let width = |i: usize| -> f64 {
        match (points.get(i), points.get(i + 1)) {
            (Some(a), Some(b)) => b.0 - a.0,
            _ => 0.0,
        }
    };
    let tangent = |i: usize| -> f64 {
        if i == 0 {
            return slope(0);
        }
        if i == pieces {
            return slope(pieces - 1);
        }
        let (d0, d1) = (slope(i - 1), slope(i));
        if d0 * d1 <= 0.0 {
            return 0.0;
        }
        let (h0, h1) = (width(i - 1), width(i));
        let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w1 + w2) / (w1 / d0 + w2 / d1)
    };
    let mut u = vec![lo; 4];
    let mut pw = vec![lo, 0.0, 0.0, 1.0];
    for i in 0..pieces {
        let (Some(a), Some(b)) = (points.get(i), points.get(i + 1)) else {
            return None;
        };
        let h = b.0 - a.0;
        let inner = [a.1 + h * tangent(i) / 3.0, b.1 - h * tangent(i + 1) / 3.0];
        for x in inner {
            if !x.is_finite() {
                return None;
            }
            pw.extend([x.max(lo).min(hi), 0.0, 0.0, 1.0]);
        }
        if i + 1 < pieces {
            u.extend([b.0, b.0]);
        }
    }
    pw.extend([hi, 0.0, 0.0, 1.0]);
    u.extend([hi; 4]);
    let n = pw.len() / 4;
    if u.len() != n + 4 {
        return None;
    }
    Some(NurbsCurve { p: 3, n, u, pw })
}

/// `ψ(s)` of a reparametrisation [`hermite_psi`] built, in double arithmetic (de Boor's
/// algorithm on its non-rational control values), clamped to `[lo, hi]`: the steering value of
/// [`reparametrisation`]'s checks, not an enclosure. `None` outside `ψ`'s domain or where the
/// value is not finite.
fn psi_at(psi: &NurbsCurve, s: f64, [lo, hi]: [f64; 2]) -> Option<f64> {
    let p = psi.p;
    let (&d0, &d1) = (psi.u.get(p)?, psi.u.get(psi.n)?);
    if !(d0 <= s && s <= d1) {
        return None;
    }
    // the span `[u_k, u_k+1)` holding `s` (the last non-empty one at the domain's end)
    let span = psi.u.get(p..psi.n)?;
    let k = p + span.partition_point(|&x| x <= s).saturating_sub(1);
    let mut d: Vec<f64> = (0..=p)
        .map(|j| psi.pw.get(4 * (k + j - p)).copied())
        .collect::<Option<_>>()?;
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = k + j - p;
            let (&ui, &uip) = (psi.u.get(i)?, psi.u.get(i + p + 1 - r)?);
            let den = uip - ui;
            let a = if den > 0.0 { (s - ui) / den } else { 0.0 };
            let (&prev, &cur) = (d.get(j - 1)?, d.get(j)?);
            *d.get_mut(j)? = (1.0 - a) * prev + a * cur;
        }
    }
    let at = *d.get(p)?;
    at.is_finite().then(|| at.max(lo).min(hi))
}

/// A proved upper bound on the distance between the curve `curve` (`C`, an edge's curve) over
/// its parameters `range` (`[lo, hi]`) and the image `S(W)` of the UV trim `uv` (`W`, on the
/// same parameters) on `surface` (`S`), in both directions: every point of the image is within
/// the bound of the curve and every point of the curve within it of the image (their Hausdorff
/// distance), so within it of the surface: what an edge's tolerance must cover for that trim.
/// `floor` is the caller's scale (below it a tighter bound changes nothing, as for
/// [`curve_face_gap_bound`]).
///
/// The two curves are compared through a reparametrisation `ψ` of `[lo, hi]` onto itself
/// ([`reparametrisation`]), continuous with `ψ(lo) = lo` and `ψ(hi) = hi`: for each `s`,
/// `dist(S(W(s)), C) <= |C(ψ(s)) - S(W(s))|`, and since `ψ` takes every value of `[lo, hi]`,
/// every `C(t)` is `C(ψ(s))` for some `s`, within the same of the image. The same-parameter
/// gap `|C(t) - S(W(t))|` would bound it too, but it also counts how far the two parameters
/// slip along the curve, which follows the fit's tolerance rather than the geometry.
/// `max |C(ψ) - S(W)|` is enclosed as [`certified_gap`] encloses its gap, with the chain rule
/// for `C o ψ`: the surface's exact NURBS net (an analytic surface's, or the B-spline's own),
/// the curve's, the trim's and `ψ`'s NURBS data, every coefficient in rounded interval
/// arithmetic, plus the rounding of a line's analytic evaluation ([`exact_curve_data`]).
///
/// An offset surface of a surface with an exact net is enclosed as the offset of that net
/// ([`NetSurface::of_exact`]): the trims a thickening or a shell refits while its faces are
/// still offsets are bounded as on any other face (#18219).
///
/// `None` when the bound is not enclosed: a surface without an exact net
/// ([`NetSurface::of_exact`]: a procedural blend or sweep, a step surface, an offset of
/// another kind ...) or whose net is not parameterised as the surface, a curve or trim of another kind than a B-spline,
/// an ellipse or a line, an empty or unordered `range`
/// or one past either curve's domain, a piece of the trim whose box runs past the net, or a
/// piece the bisection cannot bound.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn trim_image_gap_bound(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    trim_image_gap_bound_up_to(k, surface, curve, uv, range, floor, f64::INFINITY)
}

/// [`trim_image_gap_bound`] for a caller that only asks whether the bound is above `over`: the
/// same bound where it is at most `over`, and `Some(f64::INFINITY)` as soon as a piece shows it
/// is above it, without bounding the rest. Every piece before that one is cut exactly as in
/// [`trim_image_gap_bound`], so the answer to that question is the same.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn trim_image_gap_bound_up_to(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    over: f64,
) -> Result<Option<f64>> {
    trim_image_gap_bound_within(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [f64::NEG_INFINITY, over],
        None,
    )
}

/// The exact data [`trim_image_gap_bound_within`] bounds a trim pair from: the curve's data
/// and its slack, the trim's (exactly evaluated), and the surface's net at the trim.
struct TrimPair {
    cn: NurbsCurve,
    c_slack: f64,
    wn: NurbsCurve,
    net: NetSurface<'static>,
    /// The digest of `net`'s net ([`net_digest`]), kept on the surface the net is read from
    /// ([`Surface::exact_net_digest`]); `None` for a kernel that keeps no memo.
    net_digest: Option<crate::geom::content::ContentId>,
    /// For a pair moved onto the grid ([`TrimPair::on_grid`]): the net's distance to the
    /// surface of the pair it was moved from ([`bisection_residual`]), which the moved net no
    /// longer lies on. `None` for a pair read from its surface and curves.
    grid_residual: Option<f64>,
}

impl TrimPair {
    /// The data of `curve` over `range` against `surface` through the UV trim `uv`; `None`
    /// where `range` is not a finite interval within both curves' domains, the surface has no
    /// exact net ([`NetSurface::of_exact`]: its own, or an offset's base's), a curve no exact
    /// data, or the trim is not evaluated exactly.
    ///
    /// # Errors
    ///
    /// The kernel's unported and cancelled statuses.
    fn of(
        k: &Kernel,
        surface: &Surface,
        curve: &Curve,
        uv: &Curve,
        [lo, hi]: [f64; 2],
    ) -> Result<Option<Self>> {
        use crate::error::ignored;

        if !(lo.is_finite() && hi.is_finite() && lo < hi) {
            return Ok(None);
        }
        k.check_cancelled(OP)?;
        let (Some((cn, c_slack)), Some((wn, w_slack))) =
            (exact_curve_data(curve, false)?, exact_curve_data(uv, true)?)
        else {
            return Ok(None);
        };
        // A trim's own rounding (a line's) moves its parameters, not a point: no bound follows from
        // it, so only an exactly evaluated trim is enclosed.
        if w_slack != 0.0 {
            return Ok(None);
        }
        let within = |n: &NurbsCurve| match (n.u.get(n.p), n.u.get(n.n)) {
            (Some(&d0), Some(&d1)) => d0 <= lo && hi <= d1,
            _ => false,
        };
        if !(within(&cn) && within(&wn)) {
            return Ok(None);
        }
        let mut probes = Vec::new();
        for i in 0..TRIM_PROBES {
            let t = if i + 1 == TRIM_PROBES {
                hi
            } else {
                lo + (hi - lo) * (i as f64) / ((TRIM_PROBES - 1) as f64)
            };
            let Some(p) = ignored(uv.evaluate_point(k, t))? else {
                return Ok(None);
            };
            probes.push(Point2::new(p.x, p.y));
        }
        let Some(net) = NetSurface::of_exact(k, surface, &probes)? else {
            return Ok(None);
        };
        // (the net is the exact net of `surface`, or of an offset's base: the digest is kept
        // on that surface, which reads the same net bits on every call, so the digest of the
        // net read now is the one kept)
        let net_digest = k.memoize_curve_caches.then(|| {
            let owner = match surface.kind() {
                crate::surface::surface::SurfaceKind::OffsetSurface(off) => off.base_surface(),
                _ => surface,
            };
            owner.exact_net_digest(|| net_digest(&net.net))
        });
        Ok(Some(Self {
            cn,
            c_slack,
            wn,
            net,
            net_digest,
            grid_residual: None,
        }))
    }

    /// Not upstream (#29348): this pair moved by minus its curve's first control point and
    /// rounded onto a grid of step `g`, a power of two set by `enough`
    /// ([`trim_grid_step`]), as [`bound_trim_pair`] bounds a same-parameter pair before it
    /// bisects it. The moved pair's slack is `2 g`, and its residual is `residual`, the
    /// net's distance to the surface before the move.
    ///
    /// Why a bound of the moved pair bounds this one: the moved data has this data's degrees,
    /// knots and weights, and the trim is this trim, so at each parameter both share one
    /// rational basis, non-negative with sum `1` for positive weights. A point of the moved
    /// data is then within the largest control point distance (`δc` for the curve, `δs` for
    /// the net, enclosed by [`moved_points_room`] against the translation) of this data's point
    /// moved, and the trim lies within the net's knots ([`trim_within_knots`]), so the net is
    /// evaluated by that basis and not continued past its ends. A translation keeps distances,
    /// so at every parameter `|c(t) - n(w(t))| <= |c'(t) - n'(w(t))| + δc + δs`. The curve lies
    /// within its slack of its data and the surface within `residual` of the net, so the moved
    /// pair's bisection, which adds its slack `2 g >= δc + δs + slack` and `residual`, bounds
    /// this pair's gap. This is [`moved_pair_data`]'s argument, with the move a translation.
    /// For a fitted pair the bisection bounds `|c'(t) - n'(w(ψ(t)))|` over a correspondence `ψ`
    /// it fits on the moved data; the inequality holds at `w(ψ(t))` as at `w(t)` (the trim
    /// and its basis are this pair's), and the gap as sets is at most the distance under any
    /// correspondence, so the moved pair's bound bounds this pair's gap as sets too.
    ///
    /// The grid makes the moved pair's data the same, bit for bit, for each translated copy of
    /// one pair: a translation rounds each control point by an ulp, far below `g`, so the
    /// copies' points land on the same grid points (unless one lies within that rounding of a
    /// grid line), and the moved pair's key ([`trim_bound_key`]) finds the bound an earlier
    /// copy proved. The moved pair depends only on this pair's data, so the bound is the same
    /// whether it was kept or not, and the move is made whether or not the kernel keeps a memo:
    /// the memo changes the work, never the bound.
    ///
    /// `None` for a moved pair, an offset's net or a cone apex's, a trim not within the net's
    /// knots, an `enough` that sets no step, and data whose move is not finite or rounds by
    /// more than `2 g` with the slack.
    fn on_grid(&self, enough: f64, residual: f64) -> Option<Self> {
        if self.grid_residual.is_some()
            || self.net.offset.is_some()
            || self.net.ends.apex.is_some()
            || !trim_within_knots(&self.wn, &self.net.net)
        {
            return None;
        }
        let g = trim_grid_step(enough)?;
        let &[x, y, z, w] = self.cn.pw.get(..4)? else {
            return None;
        };
        if !(w.is_finite() && w > 0.0) {
            return None;
        }
        let origin = [x / w, y / w, z / w];
        let onto = |pw: &[f64]| -> Option<Vec<f64>> {
            let mut out = Vec::new();
            out.try_reserve_exact(pw.len()).ok()?;
            for q in pw.chunks_exact(4) {
                let &[x, y, z, w] = q else {
                    return None;
                };
                if !(w.is_finite() && w > 0.0) {
                    return None;
                }
                for (c, o) in [x, y, z].into_iter().zip(origin) {
                    // (`g` is a power of two, so dividing and multiplying by it is exact; the
                    // product by a weight other than `1` rounds, and `moved_points_room`
                    // below counts it with the rest)
                    let moved = ((c / w - o) / g).round() * g * w;
                    if !moved.is_finite() {
                        return None;
                    }
                    out.push(moved);
                }
                out.push(w);
            }
            (out.len() == pw.len()).then_some(out)
        };
        let cn = NurbsCurve {
            pw: onto(&self.cn.pw)?,
            ..self.cn.clone()
        };
        let net = Nurbs {
            pw: onto(&self.net.net.pw)?,
            ..self.net.net.clone()
        };
        let [ox, oy, oz] = origin;
        let m = [
            [1.0, 0.0, 0.0, -ox],
            [0.0, 1.0, 0.0, -oy],
            [0.0, 0.0, 1.0, -oz],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let points = net.nu.checked_mul(net.nv)?;
        let dc = moved_points_room(&self.cn.pw, &cn.pw, self.cn.n, m)?;
        let ds = moved_points_room(&self.net.net.pw, &net.pw, points, m)?;
        let slack = 2.0 * g;
        let room = Ivl::from(dc) + Ivl::from(ds) + Ivl::from(self.c_slack);
        // (a NaN room is not within the slack either)
        if room
            .hi
            .partial_cmp(&slack)
            .is_none_or(std::cmp::Ordering::is_gt)
        {
            return None;
        }
        let far_from_origin = is_far_from_origin(&net);
        let net_digest = Some(net_digest(&net));
        Some(Self {
            cn,
            c_slack: slack,
            wn: self.wn.clone(),
            net: NetSurface {
                net,
                ends: self.net.ends,
                offset: None,
                far_from_origin,
                memo: Box::default(),
                def: None,
            },
            net_digest,
            grid_residual: Some(residual),
        })
    }
}

/// The surface and curve of a pair moved onto the grid ([`TrimPair::on_grid`]): its net and
/// its curve data as a B-spline surface and curve, for the correspondence a fitted pair's
/// bisection takes ([`reparametrisation`]); `None` where the data make none.
fn grid_geometry(pair: &TrimPair) -> Option<(Surface, Curve)> {
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    let point = |q: &[f64]| match *q {
        [x, y, z, w] => Some(CPoint::new(x, y, z, w)),
        _ => None,
    };
    let net = &pair.net.net;
    let mut rows = Vec::new();
    for i in 0..net.nu {
        let mut row = Vec::new();
        for j in 0..net.nv {
            let at = i.checked_mul(net.nv)?.checked_add(j)?.checked_mul(4)?;
            row.push(point(net.pw.get(at..at.checked_add(4)?)?)?);
        }
        rows.push(row);
    }
    let surface = NurbSurface::new(rows, net.p, net.q, net.u.clone(), net.v.clone()).ok()?;
    let cn = &pair.cn;
    let points = cn
        .pw
        .chunks_exact(4)
        .map(point)
        .collect::<Option<Vec<_>>>()?;
    let curve = NurbCurve::new(points, cn.p, cn.u.clone()).ok()?;
    Some((
        Surface::from(BSplineSurface::from_nurb(surface, false)),
        Curve::from(BSplineCurve::from_nurb(curve, 3, false)),
    ))
}

/// Not upstream (#29348): the grid step [`TrimPair::on_grid`] rounds a pair onto for a bound
/// asked within `enough`: the largest power of two at most `enough / 2^14`, so the moved
/// pair's slack `2 g` is at most `enough / 8192`; `None` for an `enough` that is not a positive
/// normal float or a step that is not one.
fn trim_grid_step(enough: f64) -> Option<f64> {
    let scaled = enough * TRIM_GRID_FRACTION;
    if !(enough.is_normal() && enough > 0.0 && scaled.is_normal()) {
        return None;
    }
    // (the sign and the exponent alone: the largest power of two at most `scaled`)
    Some(f64::from_bits(scaled.to_bits() & 0xFFF0_0000_0000_0000))
}

/// [`trim_grid_step`]'s fraction of `enough`.
const TRIM_GRID_FRACTION: f64 = 1.0 / 16384.0;

/// Not upstream (#20373): [`structured_trim_gap_bound`] of a pair, the curve's slack added;
/// `None` where it does not apply or is not finite, and for an offset surface's pair (its
/// net is its base's, not the surface's: [`NetSurface::of_exact`]). `off` gives the net's own
/// distance to the surface ([`net_to_surface_bound`]), taken only where the structured bound
/// applies; `same_parameter` bounds the gap at equal parameters
/// ([`structured_trim_gap_bound_as`], #22034).
fn structured_pair_bound(
    k: &Kernel,
    cn: &NurbsCurve,
    c_slack: f64,
    wn: &NurbsCurve,
    net: &NetSurface,
    range: [f64; 2],
    same_parameter: bool,
    off: impl FnOnce() -> Result<Option<f64>>,
) -> Result<Option<f64>> {
    // (an offset's net is its base's, not the surface: no structured bound)
    if net.offset.is_some() {
        return Ok(None);
    }
    let Some(g) = structured_trim_gap_bound_as(k, cn, wn, &net.net, range, same_parameter)? else {
        return Ok(None);
    };
    // (the bound is on the net's image: the net's own distance to the surface added)
    let Some(off) = off()? else {
        return Ok(None);
    };
    Ok(net_bound_on_surface(g, c_slack, off))
}

/// `g`, a bound on a pair's gap to the image on its net, as a bound on its gap to the image
/// on the surface: the curve's slack `c_slack` and the net's own distance `off` to the
/// surface ([`net_to_surface_bound`], [`bisection_residual`]) added. `None` where the sum is
/// not finite.
fn net_bound_on_surface(g: f64, c_slack: f64, off: f64) -> Option<f64> {
    let mut bound = Ivl::from(g) + Ivl::from(c_slack);
    if off > 0.0 {
        bound = bound + Ivl::from(off);
    }
    let bound = bound.hi;
    bound.is_finite().then_some(bound)
}

/// Not upstream (#22273): [`row_piece_trim_gap_bound`] of a pair at equal parameters, with the
/// curve's slack and the net's distance to the surface added as [`structured_pair_bound`] adds
/// them; `Ok(None)` where it does not apply or is not finite, and for an offset surface's
/// pair.
///
/// # Errors
///
/// The kernel's cancelled status.
fn row_piece_pair_bound(
    k: &Kernel,
    to_surface: f64,
    cn: &NurbsCurve,
    c_slack: f64,
    wn: &NurbsCurve,
    net: &NetSurface,
    range: [f64; 2],
) -> Result<Option<f64>> {
    // (an offset's net is its base's, not the surface: no structured bound)
    if net.offset.is_some() {
        return Ok(None);
    }
    let Some(g) = row_piece_trim_gap_bound(k, cn, wn, &net.net, range)? else {
        return Ok(None);
    };
    Ok(net_bound_on_surface(g, c_slack, to_surface))
}

/// Not upstream (#20373): the bound [`trim_image_gap_bound_within`] takes at once for a trim
/// whose image has the curve's own structure ([`structured_trim_gap_bound`], the curve's slack
/// added), whatever the fit: `None` where the pair has no such structure.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn structured_trim_image_gap_bound(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
) -> Result<Option<f64>> {
    let Some(p) = TrimPair::of(k, surface, curve, uv, range)? else {
        return Ok(None);
    };
    structured_pair_bound(k, &p.cn, p.c_slack, &p.wn, &p.net, range, false, || {
        net_to_surface_bound_within(k, surface, &p.net.net, nurbs_uv_box(&p.wn))
    })
}

/// Not upstream (#19910): how much farther the image of a UV trim on its surface can lie from
/// its curve after a move than `‖A‖` times the distance [`trim_image_gap_bound_within`] proves
/// before it, where `A x = L x + o` is the affine map of `m` ([`Axis2Placement::matrix`]
/// layout, `L` its upper 3x3 block, `o` its last column) and `‖A‖` is
/// [`affine_linear_norm_upper`] of `m`. `before` and `after` are `(surface, curve, trim)` of
/// the pair before and after the move, both over `range`.
///
/// The bound is `δc + δs + slack + residual`, rounded up:
/// - `δc` is the largest distance from a control point of the curve's data after the move to
///   `A` of the matching one before (enclosed), and `δs` the same for the surface's net;
/// - `slack` is the curve's own slack after the move and `residual` its net's distance to the
///   surface ([`bisection_residual`]).
///
/// Why it holds: the data before and after have the same degrees, knots and weights (checked
/// bit for bit), so at every parameter they share their rational basis, which is non-negative
/// with sum `1` for positive weights. A point of the data after the move is then within the
/// largest control point distance of `A` of the point before (`A` is affine). The trims are
/// the same data and lie within the net's knot range (their control points do), so the net is
/// evaluated by that basis and not continued past its ends. For any correspondence `t -> w(t)`,
/// `|c1(t) - n1(w)| <= δc + ‖A‖ |c0(t) - n0(w)| + δs` and the curve and surface after the
/// move are within `slack` and `residual` of their data. The proof before bounds
/// `|c0(t) - n0(w)|` for its correspondence by its bound, whose other terms are not negative.
///
/// `None` where the pair has no exact data before or after ([`TrimPair::of`]), the data's
/// structure differs, a weight is not positive, the trim changed, the net is an offset's or
/// the trim is not within its knots, or a term is not finite.
///
/// [`Axis2Placement::matrix`]: crate::geom::axis2_placement::Axis2Placement::matrix
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
#[cfg(test)]
pub(crate) fn moved_pair_room(
    k: &Kernel,
    before: (&Surface, &Curve, &Curve),
    after: (&Surface, &Curve, &Curve),
    range: [f64; 2],
    m: [[f64; 4]; 4],
) -> Result<Option<f64>> {
    Ok(moved_pair_data(k, before, after, range, m)?.map(|p| p.room))
}

/// Not upstream (#22467): the extracted before/after exact data and rounding room of a rigid
/// move's trim pair ([`moved_pair_data`]), so `cover_moved_edge` builds each [`TrimPair`]
/// once and reuses the extracted data for any pre-move or direct post-move bound it runs.
pub(crate) struct MovedTrimPair {
    room: f64,
    range: [f64; 2],
    before: TrimPair,
    after: TrimPair,
}

impl MovedTrimPair {
    /// The rounding room `δc + δs + slack + residual` of [`moved_pair_data`].
    pub(crate) const fn room(&self) -> f64 {
        self.room
    }

    /// Bounds the pair before the move using its already-extracted [`TrimPair`]. With a piece
    /// `budget`, enables endpoint short-circuiting (`collapse_unproved`), returning
    /// [`TrimBoundOutcome::BudgetStopped`] if the cap stops the bisection while all evaluated
    /// endpoints stay within `limits[0]`. `any_within_enough` is true only when the caller
    /// treats every proved bound at most `limits[0]` identically (allowing the same-parameter
    /// structured and identity-correspondence fast paths).
    pub(crate) fn bound_before(
        &self,
        k: &Kernel,
        surface: &Surface,
        curve: &Curve,
        uv: &Curve,
        floor: f64,
        limits: [f64; 2],
        budget: Option<usize>,
        any_within_enough: bool,
    ) -> Result<TrimBoundOutcome> {
        if !(floor.is_finite() && floor >= 0.0) {
            return Ok(TrimBoundOutcome::Unproved);
        }
        bound_trim_pair(
            k,
            surface,
            curve,
            uv,
            self.range,
            floor,
            limits,
            budget,
            Correspondence::Fitted,
            budget.is_some(),
            any_within_enough,
            false,
            true,
            true,
            &self.before,
        )
    }

    /// Bounds the pair after the move using its already-extracted [`TrimPair`].
    pub(crate) fn bound_after(
        &self,
        k: &Kernel,
        surface: &Surface,
        curve: &Curve,
        uv: &Curve,
        floor: f64,
        limits: [f64; 2],
        budget: Option<usize>,
        any_within_enough: bool,
    ) -> Result<TrimBoundOutcome> {
        if !(floor.is_finite() && floor >= 0.0) {
            return Ok(TrimBoundOutcome::Unproved);
        }
        bound_trim_pair(
            k,
            surface,
            curve,
            uv,
            self.range,
            floor,
            limits,
            budget,
            Correspondence::Fitted,
            budget.is_some(),
            any_within_enough,
            false,
            true,
            false,
            &self.after,
        )
    }
}

/// Extracts the before/after [`TrimPair`]s and rounding room of a move for reuse in
/// `cover_moved_edge` ([`MovedTrimPair`]).
pub(crate) fn moved_pair_data(
    k: &Kernel,
    before: (&Surface, &Curve, &Curve),
    after: (&Surface, &Curve, &Curve),
    range: [f64; 2],
    m: [[f64; 4]; 4],
) -> Result<Option<MovedTrimPair>> {
    let (s0, c0, w0) = before;
    let (s1, c1, w1) = after;
    let Some(p0) = TrimPair::of(k, s0, c0, w0, range)? else {
        return Ok(None);
    };
    let Some(p1) = TrimPair::of(k, s1, c1, w1, range)? else {
        return Ok(None);
    };
    if p0.wn != p1.wn || p0.net.offset.is_some() || p1.net.offset.is_some() {
        return Ok(None);
    }
    let (a0, a1) = (&p0.cn, &p1.cn);
    if a0.p != a1.p || a0.n != a1.n || a0.u != a1.u {
        return Ok(None);
    }
    let (n0, n1) = (&p0.net.net, &p1.net.net);
    if n0.p != n1.p || n0.q != n1.q || n0.nu != n1.nu || n0.nv != n1.nv || n0.u != n1.u {
        return Ok(None);
    }
    if n0.v != n1.v || !trim_within_knots(&p1.wn, n1) {
        return Ok(None);
    }
    let Some(count) = n0.nu.checked_mul(n0.nv) else {
        return Ok(None);
    };
    let (Some(dc), Some(ds)) = (
        moved_points_room(&a0.pw, &a1.pw, a0.n, m),
        moved_points_room(&n0.pw, &n1.pw, count, m),
    ) else {
        return Ok(None);
    };
    // (#20643: the cone residual windowed to the trim's UV box, as the trim-image bound takes it)
    let Some(residual) = bisection_residual(k, s1, &p1.net, nurbs_uv_box(&p1.wn))? else {
        return Ok(None);
    };
    let room = Ivl::from(dc) + Ivl::from(ds) + Ivl::from(p1.c_slack) + Ivl::from(residual);
    if !room.hi.is_finite() {
        return Ok(None);
    }
    Ok(Some(MovedTrimPair {
        room: room.hi,
        range,
        before: p0,
        after: p1,
    }))
}

/// Not upstream (#19910): an upper bound on the spectral norm of the upper 3x3 block `L` of
/// `m` ([`moved_pair_data`]): `‖L‖² = λmax(LᵀL) <= 1 + ‖LᵀL - I‖`, and the spectral norm of
/// the symmetric `LᵀL - I` is at most its Frobenius norm, enclosed. `None` unless finite.
pub(crate) fn affine_linear_norm_upper(m: [[f64; 4]; 4]) -> Option<f64> {
    let [[a, b, c, _], [d, e, f, _], [g, h, i, _], _] = m;
    let col = |x: f64, y: f64, z: f64| V3 {
        x: Ivl::from(x),
        y: Ivl::from(y),
        z: Ivl::from(z),
    };
    let (x, y, z) = (col(a, d, g), col(b, e, h), col(c, f, i));
    let one = Ivl::from(1.0);
    let sq = |v: Ivl| {
        let m = Ivl::from(v.mag());
        m * m
    };
    let diagonal = sq(dot(x, x) - one) + sq(dot(y, y) - one) + sq(dot(z, z) - one);
    let off = sq(dot(x, y)) + sq(dot(x, z)) + sq(dot(y, z));
    let frobenius = (diagonal + Ivl::from(2.0) * off).sqrt();
    let norm = (one + Ivl::from(frobenius.hi)).sqrt().hi;
    norm.is_finite().then_some(norm)
}

/// The largest distance from a homogeneous control point of `after` to the affine map of `m`
/// ([`moved_pair_data`]) of the matching one of `before`, enclosed; `None` unless both hold
/// `count` points with equal positive weights and every distance is finite.
fn moved_points_room(before: &[f64], after: &[f64], count: usize, m: [[f64; 4]; 4]) -> Option<f64> {
    let [r0, r1, r2, _] = m;
    let row = |r: [f64; 4], p: V3<Ivl>| {
        let [a, b, c, o] = r;
        Ivl::from(a) * p.x + Ivl::from(b) * p.y + Ivl::from(c) * p.z + Ivl::from(o)
    };
    if before.len() != count.checked_mul(4)? || after.len() != before.len() {
        return None;
    }
    let mut worst = 0.0_f64;
    for (q0, q1) in before.chunks_exact(4).zip(after.chunks_exact(4)) {
        let (&[x0, y0, z0, w0], &[x1, y1, z1, w1]) = (q0, q1) else {
            return None;
        };
        // (the same weights give the same rational basis before and after)
        if w0.to_bits() != w1.to_bits() {
            return None;
        }
        let p0 = point_of([x0, y0, z0, w0])?;
        let p1 = point_of([x1, y1, z1, w1])?;
        let moved = V3 {
            x: row(r0, p0),
            y: row(r1, p0),
            z: row(r2, p0),
        };
        worst = worst.max(norm_upper(minus(p1, moved))?);
    }
    Some(worst)
}

/// Whether every control point of the trim data `wn` lies within the knot range of `net` in
/// `u` and `v` (enclosed), so the trim's image is evaluated within the net's knots
/// ([`moved_pair_data`]).
fn trim_within_knots(wn: &NurbsCurve, net: &Nurbs) -> bool {
    let (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) = (
        net.u.get(net.p),
        net.u.get(net.nu),
        net.v.get(net.q),
        net.v.get(net.nv),
    ) else {
        return false;
    };
    // (`lo <= x / w <= hi` for a positive weight `w` is `lo w <= x <= hi w`, decided exactly: a
    // trim on the net's edge, as a sphere's seam trims are, lies on it, where an enclosed
    // quotient may round past it)
    let within = |x: f64, w: f64, lo: f64, hi: f64| {
        use crate::geom::expansion::{product, sign, sub};
        let (Some(l), Some(h)) = (product(lo, w), product(hi, w)) else {
            return false;
        };
        sign(&sub(&[x], &l)) >= 0 && sign(&sub(&h, &[x])) >= 0
    };
    wn.pw.chunks_exact(4).all(|q| {
        let &[x, y, _, w] = q else {
            return false;
        };
        [x, y, w, u0, u1, v0, v1].iter().all(|c| c.is_finite())
            && w > 0.0
            && within(x, w, u0, u1)
            && within(y, w, v0, v1)
    })
}

/// [`trim_image_gap_bound_up_to`] for a caller that also takes any bound at most `enough` as
/// it comes: a piece whose bound (with the curve's slack) is at most `enough` is not cut
/// further. The bound is still a proved bound, but where it is at most `enough` it may be any
/// value up to `enough` rather than the tightest the bisection reaches; whether it is at most
/// `enough` is answered as by [`trim_image_gap_bound_up_to`] wherever that one stays within its
/// piece budget (pruned pieces leave the budget to the others, which can only tighten it).
/// An `enough` of `f64::NEG_INFINITY` is [`trim_image_gap_bound_up_to`].
///
/// `budget` caps the bisection's pieces as for [`bisect`]: `None` is the whole budget, with a
/// piece still open at its end bounded as it stands; with a cap, which holds only while the
/// bound may still be at most `enough`, a gap the cap stops is not enclosed, and pieces within
/// the largest end value close as they stand.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn trim_image_gap_bound_within(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
) -> Result<Option<f64>> {
    // (makepad patch 0012) Keep the fitted trim-image proof on small trims.
    use crate::makepad_fast::{shortcuts, skips, trim_spans_floor, Gate};
    if shortcuts(k).trim_image && trim_spans_floor(k, curve, range) && skips(k, Gate::TrimImage) {
        return Ok(None);
    }
    trim_gap_bound_with(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [enough, over],
        budget,
        Correspondence::Fitted,
        false,
        false,
        false,
    )
}

/// [`trim_image_gap_bound_within`] for internal callers that treat every proved bound at most
/// `enough` identically (such as [`crate::topology::edgeuse::p3::trim_deviation_bound`]): when
/// `enough > 0.0`, enables same-parameter structured proofs (`end_row` / `row_piece_pair_bound`,
/// closing `BallPatch` and iso-curve trims without bisection) and the budgeted identity
/// correspondence before fitting a dense Hermite `ψ`. When `enough <= 0.0`, matches
/// [`trim_image_gap_bound_within`] bit for bit. With `leap`, near the origin too a pass capped
/// at the target runs first and leaps ([`bisect_core`]): its bound is a different number at
/// most `enough`, so only for a caller that never reads such a bound's value (one raising a
/// tolerance only past `enough`), not one that lowers a raise to it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn trim_image_gap_bound_within_any(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
    leap: bool,
) -> Result<Option<f64>> {
    // (makepad patch 0012) Keep the fitted trim-image proof on small trims.
    use crate::makepad_fast::{shortcuts, skips, trim_spans_floor, Gate};
    if shortcuts(k).trim_image && trim_spans_floor(k, curve, range) && skips(k, Gate::TrimImage) {
        return Ok(None);
    }
    trim_gap_bound_with(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [enough, over],
        budget,
        Correspondence::Fitted,
        enough.is_finite() && enough > 0.0,
        leap,
        false,
    )
}

/// Not upstream: whether the trim's image is proved within `tol` of the curve, for a caller
/// that asks nothing else of the bound. It is `matches!(b, Some(b) if b <= tol)` for the `b` of
/// [`trim_image_gap_bound_within_any`] with `[tol; 2]` and no budget, without bisecting a trim
/// whose image lies past `tol` at a parameter ([`gap_shown_past`]): no bound of it is within
/// `tol`.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub(crate) fn trim_image_gap_within(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    tol: f64,
) -> Result<bool> {
    // (makepad patch 0012) Keep the fitted trim-image proof on small trims.
    use crate::makepad_fast::{shortcuts, skips, trim_spans_floor, Gate};
    if shortcuts(k).trim_image && trim_spans_floor(k, curve, range) && skips(k, Gate::TrimImage) {
        return Ok(false);
    }
    let bound = trim_gap_bound_with(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [tol, tol],
        None,
        Correspondence::Fitted,
        tol.is_finite() && tol > 0.0,
        false,
        true,
    )?;
    Ok(bound.is_some_and(|b| b <= tol))
}

/// Not upstream (WR-450, #18923): a proved upper bound on the same-parameter gap
/// `sup |C(t) - S(W(t))|` over `t` in `range`, for the curve `curve` (`C`), its UV trim `uv`
/// (`W`) and `surface` (`S`): how far the trim's image at each parameter is from the curve's
/// point at that same parameter. It is [`trim_image_gap_bound_within`]'s bisection with `ψ`
/// the identity (degree 1 from `(lo, lo)` to `(hi, hi)`, its evaluation enclosed as any `ψ`'s),
/// so it also counts how far the two parameters slip along the curve: the bound for a trim
/// that is to stand where the edge's parameter pairs it with its other trims (both faces'
/// trims evaluated at one edge parameter, as a volume enclosure's strips and a vertex's
/// sectors take them), which a Hausdorff bound does not give (fillet1019's corner round
/// extended for a defeature: a trim within 4.2e-4 of its edge as a curve, 5.9e-3 from it at
/// equal parameters). The gap it bounds is at least the trim's distance from the curve as a
/// set, which [`trim_image_gap_bound_within`] bounds (the two computed bounds need not be
/// ordered). As there, a trim whose image has the curve's own structure is bounded by the
/// control points at once where that bound is at most `enough` (#22034), here at equal
/// parameters (`structured_trim_gap_bound_as`). `floor`,
/// `enough`, `over` and `budget` mean what they mean there. `None` only where the pair has no
/// exact data (a surface with no exact net at the trim, a curve without exact data, a UV
/// line, whose rounding moves its parameters, a range outside either curve's domain) or the
/// floor is not finite; a pair with exact data whose gap it does not enclose (a net whose
/// own distance from the surface is not enclosed among them, a bisection that does not
/// enclose a piece, or a slack that is not finite) gets `Some(f64::INFINITY)`, since nothing
/// proves that gap.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn trim_same_parameter_gap_bound_within(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
) -> Result<Option<f64>> {
    trim_gap_bound_with(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [enough, over],
        budget,
        Correspondence::SameParameter,
        false,
        false,
        false,
    )
}

/// Not upstream: [`trim_same_parameter_gap_bound_within`] for the face-copy trim gate, on an
/// owner-free evaluation copy, memoized in `Caches::trim_copy_bounds` by its exact inputs and
/// entry evaluation flags ([`copy_trim_key`]). The primary kernel carries completed bounds
/// across its Booleans. A hit polls cancellation once; only `Ok` outcomes are kept. Off when
/// [`Kernel::memoize_curve_caches`] is false; clearing the memo changes no result, only speed.
pub(crate) fn copy_trim_gap_bound(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    fit: f64,
    floor: f64,
    gates: [f64; 2],
    budget: Option<usize>,
) -> Result<Option<f64>> {
    let key = if k.memoize_curve_caches {
        copy_trim_key(k, surface, curve, uv, range, fit, floor, gates, budget)
    } else {
        None
    };
    if let Some(key) = key.as_ref() {
        if let Some(bound) = k.caches.trim_copy_bounds.borrow().get(key) {
            k.check_cancelled(OP)?;
            return Ok(bound);
        }
    }
    let bound =
        trim_same_parameter_gap_bound_within(k, surface, curve, uv, range, floor, gates, budget)?;
    if let Some(key) = key {
        k.caches.trim_copy_bounds.borrow_mut().insert(key, bound);
    }
    Ok(bound)
}

/// Not upstream (#17740): the most parts [`refined_ratio_bound`] cuts one piece of
/// [`trim_same_parameter_gap_bound_near`]'s composition into.
const NEAR_RATIO_PIECES: usize = 64;

/// Not upstream (#17740): [`trim_same_parameter_gap_bound_within`] for a caller that takes a
/// proved bound within `floor` of the gap as readily as the tightest one: first the composed
/// bound ([`composed_trim_gap_bound`], a curve and a trim that are chains of rational Bézier
/// segments on a net of rational Bézier patches, as an arc and its trim on a turned part's
/// cylinder, cone or plane are), each piece's ratio refined ([`refined_ratio_bound`]) down to
/// `enough` or to within `floor` of the largest gap its parts' ends show, the curve's slack
/// and the net's distance to the surface added as [`structured_pair_bound`] adds them. Where
/// that bound is at most `enough` it is the answer, as [`trim_same_parameter_gap_bound_within`]
/// takes any bound at most `enough`; elsewhere (no such structure, or a bound past `enough`,
/// which need not be within `floor` of the gap) the answer is
/// [`trim_same_parameter_gap_bound_within`]'s, without a piece budget.
/// The composed bound costs a few polynomial products per piece, where the bisection
/// evaluates the pair's derivatives on hundreds of pieces for a gap near `enough`.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn trim_same_parameter_gap_bound_near(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
) -> Result<Option<f64>> {
    if floor.is_finite() && floor >= 0.0 && enough.is_finite() && !over.is_nan() {
        if let Some(pair) = TrimPair::of(k, surface, curve, uv, range)? {
            if pair.net.offset.is_none() {
                if let Some(off) =
                    bisection_residual(k, surface, &pair.net, nurbs_uv_box(&pair.wn))?
                {
                    let mut target = Ivl::from(enough) - Ivl::from(pair.c_slack);
                    if off > 0.0 {
                        target = target - Ivl::from(off);
                    }
                    let refine = Refine {
                        target: target.lo,
                        floor,
                        pieces: NEAR_RATIO_PIECES,
                    };
                    let composed = composed_trim_gap_bound_with(
                        k,
                        &pair.cn,
                        &pair.wn,
                        &pair.net.net,
                        range,
                        Some(refine),
                    )?;
                    if let Some(bound) =
                        composed.and_then(|g| net_bound_on_surface(g, pair.c_slack, off))
                    {
                        if bound <= enough {
                            return Ok(Some(bound));
                        }
                    }
                }
            }
        }
    }
    trim_same_parameter_gap_bound_within(k, surface, curve, uv, range, floor, [enough, over], None)
}

/// How [`trim_gap_bound_with`] pairs the curve's parameter with the trim's.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Correspondence {
    /// The fitted reparametrisation [`reparametrisation`] (a Hausdorff bound: the parameters
    /// may slip along the curve), with the structured bound tried as well, and the identity
    /// for a pair of degree 1.
    Fitted,
    /// The identity: the gap at equal parameters.
    SameParameter,
}

/// Endpoint enclosure of an affine curve `E(t)` over `[lo, hi]` together with a
/// per-coordinate upper bound `eval_err` on `|E_comp(t) - E(t)|` valid for all `t` in `[lo, hi]`.
#[derive(Clone, Copy)]
pub(super) struct AffineCurveEndpoints {
    pub(super) exact: [V3<Ivl>; 2],
    pub(super) eval_err: [f64; 3],
}

/// Outward-rounded endpoint enclosure of a bounded analytic [`Line`] over `[lo, hi]`.
///
/// On a bounded line with nonzero NURB length, the exact analytic point `E(t) = P + s_exact(t) *
/// scale * V` is strictly affine in `t`. At each endpoint `t_i`, `point_coordinate_errors(t_i)`
/// bounds `|evaluate_point(t_i)_k - E_k(t_i)|`, and for every `t` in `[lo, hi]` the computed STEP
/// parameter satisfies `|s(t)| <= (m + 2 d_m) / (1 - alpha)` where `m = max(|s(lo)|, |s(hi)|)`,
/// `d_m = max(ds(lo), ds(hi))`, and `alpha = gamma_8 * (1 + gamma_2)`. Hence every coordinate's
/// evaluation error over `[lo, hi]` is bounded by `(1 + 32 * EPSILON) * max(e_lo[k], e_hi[k])`.
fn affine_line_endpoints(
    l: &Line,
    [lo, hi]: [f64; 2],
    is_2d: bool,
) -> Option<AffineCurveEndpoints> {
    if !(lo.is_finite() && hi.is_finite() && lo < hi && l.is_bounded()) {
        return None;
    }
    let dom = l.natural_interval();
    let dom_len = dom.length();
    if !(dom.min().is_finite()
        && dom.max().is_finite()
        && dom.min() < dom.max()
        && dom_len.is_finite()
        && !crate::geom::tol::is_zero(dom_len)
        && dom.min() <= lo
        && hi <= dom.max())
    {
        return None;
    }
    let anal = l.canonical_unit().domain;
    if !(anal.min().is_finite()
        && anal.max().is_finite()
        && anal.length().is_finite()
        && anal.length() >= 0.0)
    {
        return None;
    }
    let q0 = l.evaluate_point(lo);
    let q1 = l.evaluate_point(hi);
    let mut e0 = l.point_coordinate_errors(lo)?;
    let mut e1 = l.point_coordinate_errors(hi)?;
    if !(q0.x.is_finite()
        && q0.y.is_finite()
        && q0.z.is_finite()
        && q1.x.is_finite()
        && q1.y.is_finite()
        && q1.z.is_finite()
        && e0.iter().all(|&e| e.is_finite() && e >= 0.0)
        && e1.iter().all(|&e| e.is_finite() && e >= 0.0))
    {
        return None;
    }
    if is_2d {
        e0[2] = 0.0;
        e1[2] = 0.0;
    }
    let z0 = if is_2d { 0.0 } else { q0.z };
    let z1 = if is_2d { 0.0 } else { q1.z };
    let end_box = |p: [f64; 3], e: [f64; 3]| -> Option<V3<Ivl>> {
        let v = V3 {
            x: Ivl::from(p[0]) + Ivl::new(-e[0], e[0]),
            y: Ivl::from(p[1]) + Ivl::new(-e[1], e[1]),
            z: Ivl::from(p[2]) + Ivl::new(-e[2], e[2]),
        };
        (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
    };
    let exact = [
        end_box([q0.x, q0.y, z0], e0)?,
        end_box([q1.x, q1.y, z1], e1)?,
    ];
    let grow = Ivl::from(1.0 + 32.0 * f64::EPSILON);
    let bound_err = |a: f64, b: f64| -> Option<f64> {
        let m = a.max(b);
        if m == 0.0 {
            return Some(0.0);
        }
        let hi_err = (Ivl::from(m) * grow).hi;
        (hi_err.is_finite() && hi_err >= 0.0).then_some(hi_err)
    };
    let eval_err = [
        bound_err(e0[0], e1[0])?,
        bound_err(e0[1], e1[1])?,
        bound_err(e0[2], e1[2])?,
    ];
    Some(AffineCurveEndpoints { exact, eval_err })
}

/// Outward-rounded endpoint enclosure of a clamped 2-control-point degree-1 polynomial
/// [`BSplineCurve`] over `[lo, hi]`.
fn affine_bspline_endpoints(
    bs: &BSplineCurve,
    [lo, hi]: [f64; 2],
    is_2d: bool,
) -> Option<AffineCurveEndpoints> {
    use crate::nurbs::math::{NOW, NOZ};

    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return None;
    }
    let nurb = bs.gw_nurb()?;
    if nurb.degree() != 1 {
        return None;
    }
    let [c0, c1] = nurb.cpts() else {
        return None;
    };
    let [k0, k0b, k1a, k1] = *nurb.knots() else {
        return None;
    };
    if !(k0.is_finite()
        && k1.is_finite()
        && k0 == k0b
        && k1a == k1
        && k0 < k1
        && k0 <= lo
        && hi <= k1)
    {
        return None;
    }
    // Reject knot spans whose interior basis denominator can fall at or below `EFF_ZERO_SQ`
    // (`basis_eval_into` rejects those spans even when endpoints return control points directly).
    let knot_scale = k0.abs().max(k1.abs());
    let min_den = (Ivl::from(crate::math::EFF_ZERO_SQ)
        + Ivl::from(4.0 * f64::EPSILON) * Ivl::from(knot_scale))
    .hi;
    let den = Ivl::from(k1) - Ivl::from(k0);
    if !(min_den.is_finite() && den.lo > min_den && den.hi.is_finite()) {
        return None;
    }
    let rational = nurb.is_rational();
    let extract = |cp: &crate::nurbs::math::CPoint| -> Option<[f64; 3]> {
        if (cp.w != NOW) != rational || (rational && cp.w != 1.0) {
            return None;
        }
        let z = if is_2d || cp.z == NOZ { 0.0 } else { cp.z };
        (cp.x.is_finite() && cp.y.is_finite() && z.is_finite()).then_some([cp.x, cp.y, z])
    };
    let p0 = extract(c0)?;
    let p1 = extract(c1)?;
    let eval_at = |t: f64| -> Option<V3<Ivl>> {
        if t == k0 {
            return Some(V3 {
                x: Ivl::from(p0[0]),
                y: Ivl::from(p0[1]),
                z: Ivl::from(p0[2]),
            });
        }
        if t == k1 {
            return Some(V3 {
                x: Ivl::from(p1[0]),
                y: Ivl::from(p1[1]),
                z: Ivl::from(p1[2]),
            });
        }
        let w0 = (Ivl::from(k1) - Ivl::from(t)) / den;
        let w1 = (Ivl::from(t) - Ivl::from(k0)) / den;
        let lerp = |a: f64, b: f64| {
            if a == b {
                Ivl::from(a)
            } else {
                w0 * Ivl::from(a) + w1 * Ivl::from(b)
            }
        };
        let v = V3 {
            x: lerp(p0[0], p1[0]),
            y: lerp(p0[1], p1[1]),
            z: lerp(p0[2], p1[2]),
        };
        (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
    };
    // Per-coordinate rounding bound for degree-1 `crv_eval` (`basis_eval_into` + linear
    // combination):
    // - non-rational: `n0, n1` have relative error <= gamma(4), weighted sum adds <= gamma(2),
    //   total <= gamma(6) * max(|p0_i|, |p1_i|) < 4 * eps * max(|p0_i|, |p1_i|).
    // - rational (`w == 1`): dividing by `fl(n0 + n1)` adds <= gamma(6), total <= gamma(13) <
    //   8 * eps * max(|p0_i|, |p1_i|).
    // Encloses interior rounding (including large-offset and opposite-sign cancellation) while
    // keeping exact endpoint enclosures separate and far-from-origin bounds tight.
    let err_factor = if rational {
        8.0 * f64::EPSILON
    } else {
        4.0 * f64::EPSILON
    };
    let coord_err = |a: f64, b: f64| -> Option<f64> {
        let m = a.abs().max(b.abs());
        if m == 0.0 {
            return Some(0.0);
        }
        let e = (Ivl::from(err_factor) * Ivl::from(m) + Ivl::from(f64::MIN_POSITIVE)).hi;
        (e.is_finite() && e >= 0.0).then_some(e)
    };
    let eval_err = [
        coord_err(p0[0], p1[0])?,
        coord_err(p0[1], p1[1])?,
        if is_2d { 0.0 } else { coord_err(p0[2], p1[2])? },
    ];
    Some(AffineCurveEndpoints {
        exact: [eval_at(lo)?, eval_at(hi)?],
        eval_err,
    })
}

/// Outward-rounded endpoint enclosure of an affine [`Curve`] (bounded [`Line`] or clamped
/// 2-point degree-1 polynomial [`BSplineCurve`]) over `[lo, hi]`.
fn affine_curve_endpoints(
    curve: &Curve,
    range: [f64; 2],
    is_2d: bool,
) -> Option<AffineCurveEndpoints> {
    use crate::curve::curve::CurveKind;
    match curve.kind() {
        CurveKind::Line(l) => affine_line_endpoints(l, range, is_2d),
        CurveKind::BSpline(bs) => affine_bspline_endpoints(bs, range, is_2d),
        _ => None,
    }
}

/// Certified same-parameter (and therefore Hausdorff) gap bound `sup_{t in [lo, hi]}
/// |C_comp(t) - S_exact(W_comp(t))|` for a [`SurfaceKind::Plane`] and affine `C`, `W`.
///
/// Because `S(u, v) = O + (u s_u) X + (v s_v) Y` is affine whenever `W_comp(t)` stays inside
/// the plane's analytic domain (or out-of-bounds evaluation is enabled), the difference
/// `C_comp(t) - S(W_comp(t))` is a convex combination of its two endpoint boxes, so its
/// Euclidean norm is bounded by the larger endpoint norm upper bound. Uses a zero-allocation
/// interval pass first and refines with [`exact_corner_offset`] only when the plain bound
/// exceeds `target` (e.g. far from the origin).
fn plane_affine_gap_from_endpoints(
    surface: &Surface,
    c: AffineCurveEndpoints,
    w: AffineCurveEndpoints,
    target: f64,
) -> Option<f64> {
    use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
    use crate::surface::surface::SurfaceKind;

    let SurfaceKind::Plane(plane) = surface.kind() else {
        return None;
    };
    if surface.procedural_sweep().is_some() || plane.base().form() == BSplineSurfaceForm::Polynomial
    {
        return None;
    }
    let dom = plane.step_uv_domain();
    let (dom_min, dom_max) = (dom.min(), dom.max());
    if !(dom_min.x.is_finite()
        && dom_max.x.is_finite()
        && dom_min.y.is_finite()
        && dom_max.y.is_finite()
        && dom_min.x < dom_max.x
        && dom_min.y < dom_max.y)
    {
        return None;
    }
    let pos = plane.position();
    let (orig, x_ax, y_ax) = (pos.origin(), pos.x_axis(), pos.y_axis());
    let scale = plane.uv_scale();
    if !([
        orig.x, orig.y, orig.z, x_ax.x, x_ax.y, x_ax.z, y_ax.x, y_ax.y, y_ax.z, scale.x, scale.y,
    ]
    .iter()
    .all(|v| v.is_finite()))
    {
        return None;
    }
    let mut wu_err = Ivl::new(-w.eval_err[0], w.eval_err[0]);
    let mut wv_err = Ivl::new(-w.eval_err[1], w.eval_err[1]);
    let mut u_comp = [w.exact[0].x + wu_err, w.exact[1].x + wu_err];
    let mut v_comp = [w.exact[0].y + wv_err, w.exact[1].y + wv_err];
    if !(u_comp[0].is_finite()
        && u_comp[1].is_finite()
        && v_comp[0].is_finite()
        && v_comp[1].is_finite())
    {
        return None;
    }
    if !plane.is_out_of_bounds_enabled() {
        // Reject trims that genuinely leave the clamping domain while enclosing tiny boundary
        // rounding overshoot (e.g. a side-wall edge lying right on `dom_min`/`dom_max` whose
        // `±w.eval_err` pokes ~1e-15 past `dom`): by convexity of `W_comp(t)`, clamping into
        // `[dom_min, dom_max]` shifts `(u, v)` by at most `(clamp_u, clamp_v)` everywhere on
        // `[lo, hi]`, so widening `wu_err`/`wv_err` by `±clamp_u`/`±clamp_v` rigorously
        // encloses `S_exact(clamp(W_comp(t), dom))`.
        let u_slack = 1.0e-9 * (1.0 + dom_min.x.abs().max(dom_max.x.abs()));
        let v_slack = 1.0e-9 * (1.0 + dom_min.y.abs().max(dom_max.y.abs()));
        for end in &w.exact {
            if end.x.hi < dom_min.x - u_slack
                || end.x.lo > dom_max.x + u_slack
                || end.y.hi < dom_min.y - v_slack
                || end.y.lo > dom_max.y + v_slack
            {
                return None;
            }
        }
        let overshoot = |ivl: Ivl, lo: f64, hi: f64| -> Option<f64> {
            let below = if ivl.lo < lo {
                (Ivl::from(lo) - Ivl::from(ivl.lo)).hi
            } else {
                0.0
            };
            let above = if ivl.hi > hi {
                (Ivl::from(ivl.hi) - Ivl::from(hi)).hi
            } else {
                0.0
            };
            let over = below.max(above);
            (over.is_finite() && over >= 0.0).then_some(over)
        };
        let clamp_u = overshoot(u_comp[0], dom_min.x, dom_max.x)?
            .max(overshoot(u_comp[1], dom_min.x, dom_max.x)?);
        let clamp_v = overshoot(v_comp[0], dom_min.y, dom_max.y)?
            .max(overshoot(v_comp[1], dom_min.y, dom_max.y)?);
        if clamp_u > 0.0 {
            wu_err = wu_err + Ivl::new(-clamp_u, clamp_u);
            u_comp = [w.exact[0].x + wu_err, w.exact[1].x + wu_err];
        }
        if clamp_v > 0.0 {
            wv_err = wv_err + Ivl::new(-clamp_v, clamp_v);
            v_comp = [w.exact[0].y + wv_err, w.exact[1].y + wv_err];
        }
        if !(wu_err.is_finite()
            && wv_err.is_finite()
            && u_comp[0].is_finite()
            && u_comp[1].is_finite()
            && v_comp[0].is_finite()
            && v_comp[1].is_finite())
        {
            return None;
        }
    }
    let ivl3 = |v: crate::math::Vec3| V3 {
        x: Ivl::from(v.x),
        y: Ivl::from(v.y),
        z: Ivl::from(v.z),
    };
    let (o, x, y) = (ivl3(orig), ivl3(x_ax), ivl3(y_ax));
    let (sx, sy) = (Ivl::from(scale.x), Ivl::from(scale.y));
    let c_err_box = V3 {
        x: Ivl::new(-c.eval_err[0], c.eval_err[0]),
        y: Ivl::new(-c.eval_err[1], c.eval_err[1]),
        z: Ivl::new(-c.eval_err[2], c.eval_err[2]),
    };

    // Fast zero-allocation interval pass.
    let fast_end = |c_ex: V3<Ivl>, u: Ivl, v: Ivl| -> Option<f64> {
        let c_comp = plus(c_ex, c_err_box);
        let on_plane = plus(o, plus(scaled(x, u * sx), scaled(y, v * sy)));
        norm_upper(minus(c_comp, on_plane))
    };
    let fast_bound = match (
        fast_end(c.exact[0], u_comp[0], v_comp[0]),
        fast_end(c.exact[1], u_comp[1], v_comp[1]),
    ) {
        (Some(d0), Some(d1)) => {
            let b = d0.max(d1);
            b.is_finite().then_some(b)
        }
        _ => None,
    };
    if let Some(b) = fast_bound {
        if b <= target {
            return Some(b);
        }
    }

    // Centered exact-expansion pass for far-from-origin coordinates where plain intervals widen.
    let mid = |a: Ivl| -> f64 {
        if a.lo == a.hi {
            a.lo
        } else {
            let m = 0.5 * a.lo + 0.5 * a.hi;
            if m.is_finite() {
                m
            } else {
                a.lo
            }
        }
    };
    let exact_end = |c_ex: V3<Ivl>, w_ex: V3<Ivl>| -> Option<f64> {
        let cm = [mid(c_ex.x), mid(c_ex.y), mid(c_ex.z)];
        let wm = [mid(w_ex.x), mid(w_ex.y)];
        let base = exact_corner_offset([cm[0], cm[1], cm[2], 1.0], pos, wm, [scale.x, scale.y])?;
        let dc = plus(
            minus(
                c_ex,
                V3 {
                    x: Ivl::from(cm[0]),
                    y: Ivl::from(cm[1]),
                    z: Ivl::from(cm[2]),
                },
            ),
            c_err_box,
        );
        let du = (w_ex.x - Ivl::from(wm[0])) + wu_err;
        let dv = (w_ex.y - Ivl::from(wm[1])) + wv_err;
        let diff = minus(plus(base, dc), plus(scaled(x, du * sx), scaled(y, dv * sy)));
        norm_upper(diff)
    };
    let exact_bound = match (
        exact_end(c.exact[0], w.exact[0]),
        exact_end(c.exact[1], w.exact[1]),
    ) {
        (Some(d0), Some(d1)) => {
            let b = d0.max(d1);
            b.is_finite().then_some(b)
        }
        _ => None,
    };
    match (fast_bound, exact_bound) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Certified gap bound `sup_{t in range} |C(t) - S(W(t))|` for an analytic `surface`
/// ([`SurfaceKind::Plane`] with affine `C`, `W`, or [`SurfaceKind::Cone`] along a constant-sweep
/// end-snap ruling with affine `C`, `W`), without building a [`NetSurface`] or [`TrimPair`].
pub(crate) fn analytic_affine_trim_gap_bound(
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    target: f64,
) -> Option<f64> {
    use crate::surface::surface::SurfaceKind;
    match surface.kind() {
        SurfaceKind::Plane(_) => {
            let c = affine_curve_endpoints(curve, range, false)?;
            let w = affine_curve_endpoints(uv, range, true)?;
            plane_affine_gap_from_endpoints(surface, c, w, target)
        }
        SurfaceKind::Cone(_) => {
            let c = affine_curve_endpoints(curve, range, false)?;
            let w = affine_curve_endpoints(uv, range, true)?;
            cone_residual::cone_ruling_affine_gap_from_endpoints(surface, c, w)
        }
        _ => None,
    }
}

/// Certified gap bound `sup_{t in range} |C(t) - S(W(t))|` for a planar `surface` with affine
/// 3D `curve` and affine 2D `uv` trim, without building a [`NetSurface`] or [`TrimPair`].
/// `None` whenever the surface is not a plane, either curve is not affine over `range`, or a
/// clamping plane's analytic domain does not enclose the trim's UV box.
pub(crate) fn plane_affine_trim_gap_bound(
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    target: f64,
) -> Option<f64> {
    if !matches!(
        surface.kind(),
        crate::surface::surface::SurfaceKind::Plane(_)
    ) {
        return None;
    }
    let c = affine_curve_endpoints(curve, range, false)?;
    let w = affine_curve_endpoints(uv, range, true)?;
    plane_affine_gap_from_endpoints(surface, c, w, target)
}

/// [`plane_affine_trim_gap_bound`] specialised for a UV [`Line`] trim (`line_trim_bound` /
/// `raised_trim_bound`), avoiding `Line::base_with_nurb`, `plane_uv_lipschitz` and
/// `TrimPair::of`.
pub(crate) fn plane_affine_line_trim_gap_bound(
    surface: &Surface,
    curve: &Curve,
    uv: &Line,
    range: [f64; 2],
    target: f64,
) -> Option<f64> {
    if !matches!(
        surface.kind(),
        crate::surface::surface::SurfaceKind::Plane(_)
    ) {
        return None;
    }
    let c = affine_curve_endpoints(curve, range, false)?;
    let w = affine_line_endpoints(uv, range, true)?;
    plane_affine_gap_from_endpoints(surface, c, w, target)
}

/// [`trim_image_gap_bound_within`] for `cover_moved_edge`'s structure-changed fallback so its
/// bisection pieces are counted in [`crate::kernel::WorkCounters::move_trim_bisection_pieces`].
/// Both fallback call sites treat every proved bound at most `enough` identically (covered /
/// no raise) and lift a piece `budget` to [`MAX_PIECES`] automatically whenever an evaluated
/// endpoint exceeds `enough`.
pub(crate) fn trim_image_gap_bound_for_move(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
) -> Result<Option<f64>> {
    if !(floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    if enough.is_finite()
        && enough >= 0.0
        && matches!(uv.kind(), crate::curve::curve::CurveKind::BSpline(_))
    {
        if let Some(bound) =
            plane_affine_trim_gap_bound(surface, curve, uv, range, enough.min(over))
        {
            if bound <= enough && bound <= over {
                k.check_cancelled(OP)?;
                return Ok(Some(bound));
            }
        }
    }
    let Some(pair) = TrimPair::of(k, surface, curve, uv, range)? else {
        return Ok(None);
    };
    let outcome = bound_trim_pair(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [enough, over],
        budget,
        Correspondence::Fitted,
        budget.is_some(),
        true,
        false,
        true,
        false,
        &pair,
    )?;
    Ok(match outcome {
        TrimBoundOutcome::Proved(bound) => Some(bound),
        TrimBoundOutcome::ExceedsOver => Some(f64::INFINITY),
        TrimBoundOutcome::BudgetStopped | TrimBoundOutcome::Unproved => None,
    })
}

/// The bound of [`trim_image_gap_bound_within`] (`Correspondence::Fitted`) or
/// [`trim_same_parameter_gap_bound_within`] (`Correspondence::SameParameter`).
#[allow(clippy::too_many_arguments)]
fn trim_gap_bound_with(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
    correspondence: Correspondence,
    any_within_enough: bool,
    leap: bool,
    verdict: bool,
) -> Result<Option<f64>> {
    let fitted = correspondence == Correspondence::Fitted;
    if !(floor.is_finite() && floor >= 0.0) {
        return Ok(None);
    }
    // Use the cone-ruling affine shortcut only for `SameParameter` checks (boolean carry,
    // cusp healing, seam shift verification), not for `Fitted` checks (`keep_trim_covered`,
    // `cover_moved_edge`). On a tiny-radius cylinder far from the origin (e.g. r = 1e-4 at
    // scale 1000), `cone_net_residual_within` is much looser than the end-snap ruling bound;
    // proving an unedited ruling via the ruling shortcut while a slightly nudged edited trim
    // falls back to `cone_net_residual_within` would cause `keep_trim_covered` to raise the
    // edge tolerance past the cylinder's width. Planes have zero net-to-surface residual
    // everywhere, so `plane_affine_trim_gap_bound` has no such cliff.
    if enough.is_finite()
        && enough >= 0.0
        && matches!(uv.kind(), crate::curve::curve::CurveKind::BSpline(_))
    {
        let target = enough.min(over);
        let fast = if !fitted {
            analytic_affine_trim_gap_bound(surface, curve, uv, range, target)
        } else if any_within_enough {
            plane_affine_trim_gap_bound(surface, curve, uv, range, target)
        } else {
            None
        };
        if let Some(bound) = fast {
            if bound <= enough && bound <= over {
                k.check_cancelled(OP)?;
                return Ok(Some(bound));
            }
        }
    }
    let Some(pair) = TrimPair::of(k, surface, curve, uv, range)? else {
        return Ok(None);
    };
    let outcome = bound_trim_pair(
        k,
        surface,
        curve,
        uv,
        range,
        floor,
        [enough, over],
        budget,
        correspondence,
        false,
        any_within_enough,
        leap,
        false,
        verdict,
        &pair,
    )?;
    let bound = match outcome {
        TrimBoundOutcome::Proved(bound) => Some(bound),
        TrimBoundOutcome::ExceedsOver => Some(f64::INFINITY),
        TrimBoundOutcome::BudgetStopped | TrimBoundOutcome::Unproved => None,
    };
    // (a same-parameter bound is asked of a pair with exact data: one it does not enclose is
    // not proved within any bound, which `Some(INFINITY)` tells from a pair with none)
    Ok(if fitted {
        bound
    } else {
        Some(bound.unwrap_or(f64::INFINITY))
    })
}

/// [`trim_gap_bound_with`] once the pair's exact data are made: `collapse_unproved` forwards
/// to [`bisect_core`], `any_within_enough` enables fast proofs (`structured_pair_bound` at equal
/// parameters and identity-correspondence bisection) that are only valid when the caller treats
/// every proved bound at most `enough` identically, `leap` lets a pass capped at the target run
/// near the origin too, leaping ([`trim_image_gap_bound_within_any`]), `count_move_pieces`
/// adds evaluated pieces to [`crate::kernel::WorkCounters::move_trim_bisection_pieces`], and
/// `verdict` tells that the caller only asks whether a bound is at most `over`
/// ([`trim_image_gap_within`]): a pair that cannot have one is then `ExceedsOver`, where the
/// bisection may call it not enclosed.
#[allow(clippy::fn_params_excessive_bools)]
fn bound_trim_pair(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
    [enough, over]: [f64; 2],
    budget: Option<usize>,
    correspondence: Correspondence,
    collapse_unproved: bool,
    any_within_enough: bool,
    leap: bool,
    count_move_pieces: bool,
    verdict: bool,
    pair: &TrimPair,
) -> Result<TrimBoundOutcome> {
    let fitted = correspondence == Correspondence::Fitted;
    let cn = &pair.cn;
    let c_slack = pair.c_slack;
    let wn = &pair.wn;
    let net = &pair.net;
    // (#20373: a trim whose image has the curve's own structure is bounded by their control
    // points at once, the curve's slack added ([`structured_pair_bound`]); where that is
    // at most `enough` (and `over`) it is the answer, otherwise the bisection runs as without
    // it. Its second case pairs the parameters by a map of its own, so at equal parameters it
    // also counts how far that map moves them (#22034: a join of many patterned copies
    // bisected each exact copy of a trim a boolean carries, for every union, down to just
    // under its tolerance)
    // (#20373 review r4: the bisection bounds the net's image; the net's own distance to the
    // surface ([`bisection_residual`]) is added to the curve's slack, so a bound past the
    // net's is not taken for the surface's; a net it does not enclose is not bounded. Taken
    // once, before the structured bound, which adds the same distance: #20643)
    // (a pair moved onto the grid carries the residual of the pair it was moved from: its net
    // is not on `surface`)
    let to_surface = if let Some(residual) = pair.grid_residual {
        residual
    } else {
        let Some(r) = bisection_residual(k, surface, net, nurbs_uv_box(wn))? else {
            return Ok(TrimBoundOutcome::Unproved);
        };
        r
    };
    // (#22467: pure exact-input memoisation of `bound_trim_pair` for move pairs. Every input
    // that affects the outcome is encoded in `memo_key`, the pair's data bit for bit and, for
    // a surface or curve evaluated from more than that data, its content digest, so clearing
    // `k.caches` or turning off `k.memoize_curve_caches` never changes any result. #22596:
    // looked up before the structured bounds and keeping their answers too, since a boolean
    // far from the origin moves the whole body there and back, and each move asked again for
    // every trim of every earlier hole: a countersink's cone rims were bisected on both moves
    // of each later boolean, and every other trim's structured bound was worked out again.
    // A bound read back runs no bisection and counts none.)
    // A sweep's boundary row may have the edge's own parameter and simple interior knots.
    // Use the same proof near the origin for the stitch's leaping cover and the capped
    // verdict queries. Keep the existing fitted answer for uncapped callers that compare
    // the sizes of bounds within the cutoff, such as ranking a refitted trim. Whether the
    // surface may take that proof is worked out before the memo is read and is part of its
    // key: a surface whose stored knots [`Nurbs::of`] groups shares its net with the one
    // stored with the grouped knots, and does not read back that surface's end-row proof.
    let far = fitted && any_within_enough && (net.far_from_origin || curve_is_far_from_origin(cn));
    let end_row = enough.is_finite()
        && fitted
        && any_within_enough
        && !far
        && (leap || verdict || enough == over)
        && trim_on_exact_end_row(k, surface, wn, &net.net)?;
    let memo_key = if k.memoize_curve_caches {
        PairEvaluation::of(surface, curve, uv).and_then(|evaluation| {
            trim_bound_key(
                k,
                correspondence,
                pair,
                range,
                to_surface,
                floor,
                [enough, over],
                budget,
                collapse_unproved,
                any_within_enough,
                leap,
                verdict,
                end_row,
                evaluation,
            )
        })
    } else {
        None
    };
    // (the bound proves whatever "Certify geometry" says: kept as proved)
    if let Some(key) = memo_key {
        let cached = certificates(k).get(key, Rigor::Proved);
        if let Some(cached) = cached {
            k.check_cancelled(OP)?;
            return Ok(TrimBoundOutcome::from_certificate(cached));
        }
    }
    let finish = |memo_key: Option<crate::geom::content::ContentId>, outcome: TrimBoundOutcome| {
        if let Some(key) = memo_key {
            certificates(k).keep(
                key,
                Certificate {
                    value: outcome.to_certificate(),
                    rigor: Rigor::Proved,
                },
            );
        }
        Ok(outcome)
    };
    if enough.is_finite() {
        let meets = |bound: f64| bound <= enough && bound <= over;
        let structured = structured_pair_bound(k, cn, c_slack, wn, net, range, !fitted, || {
            Ok(Some(to_surface))
        })?;
        if let Some(bound) = structured {
            if meets(bound) {
                return finish(memo_key, TrimBoundOutcome::Proved(bound));
            }
        }
        // (#22467: a same-parameter structured bound also bounds the Hausdorff distance and
        // covers end rows/columns of higher-degree nets such as ball patches and spheres as
        // well as sub-interval lines; only used when the caller treats all bounds <= `enough`
        // identically so exact bound values for other callers stay bit-for-bit unchanged.)
        // (the end row's proof where `end_row` above allows it)
        let cover_end_row = end_row && structured.is_none();
        if far || cover_end_row {
            if cover_end_row {
                k.check_cancelled(OP)?;
            }
            // (main takes this bound near the origin only for the end row, and an error there
            // goes on to the row piece's bound and the bisection as on main; a cancellation,
            // and every error of the far-from-origin bound main already took, passes up)
            let bound = match structured_pair_bound(k, cn, c_slack, wn, net, range, true, || {
                Ok(Some(to_surface))
            }) {
                Ok(bound) => bound,
                Err(e) if cover_end_row && !e.is_cancelled() => None,
                Err(e) => return Err(e),
            };
            if cover_end_row {
                k.check_cancelled(OP)?;
            }
            if let Some(bound) = bound {
                if meets(bound) {
                    return finish(memo_key, TrimBoundOutcome::Proved(bound));
                }
            }
        }
        // (#22273, #22820: where those cases give no bound or one above the cutoffs, a trim
        // along a piece of a row is bounded on that piece ([`row_piece_pair_bound`], the same
        // slack and residual added): a full row's check of a trim along a piece of it compares
        // the piece's ends with the row's. The smaller of the two certified bounds (`structured`
        // includes #23142's ruling bound) is the answer where it meets the cutoffs. The piece's
        // bound is at equal parameters, and it is a certified bound on the gap as sets too:
        // that gap is taken over the reparametrisations `ψ`, and the identity is one of them
        // where the curve and the trim share `range`, as the piece's bound asks. So it is taken
        // for a fitted trim as for one at equal parameters, whatever `any_within_enough`
        // (#22820 took it for a fitted trim only where that is set, and the stitch cover does
        // not set it, so it bisected every flank trim). For a fitted trim it can be tighter
        // than the bound bisection stops at (`topology.brep_mirror` mat0019, mat0032 and
        // mat0049's edge 42, through the mirror's move cover, which sets `any_within_enough`
        // since #22820). A screw sweep's joined flank holds such a trim, along half a turn of
        // its row, for each cylinder piece beside it, and each was bisected down to just under
        // its tolerance without it: stress corpus S0252, a modelled M100x6 thread, 22 turns)
        if let Some(piece) = row_piece_pair_bound(k, to_surface, cn, c_slack, wn, net, range)? {
            let bound = structured.map_or(piece, |s| s.min(piece));
            if meets(bound) {
                return finish(memo_key, TrimBoundOutcome::Proved(bound));
            }
        }
    }
    // (#29348: a same-parameter pair is bisected moved onto the grid first
    // ([`TrimPair::on_grid`]), so a translated copy of a pair proved before reads the earlier
    // proof back from the moved pair's key. A Join of a moved copy proves each trim the copy
    // carries, and each copy's exact bits are new. The moved pair's bound is taken where it
    // is within `enough` and `over`; elsewhere this pair is bisected as before. Both depend
    // only on this pair's data. A fitted pair is moved the same way: the moved pair's
    // bisection bounds `|c'(t) - n'(w(ψ(t)))|` for the correspondence `ψ` it fits, and any
    // correspondence bounds the gap as sets, so the same `ψ` with [`TrimPair::on_grid`]'s
    // pointwise argument bounds this pair's. A screw sweep's turns are translated copies whose
    // flank trims the stitch fits, and each turn bisected its own: a fine thread's 21 turns.)
    if enough.is_finite() {
        if let Some(moved) = pair.on_grid(enough, to_surface) {
            let outcome = bound_trim_pair(
                k,
                surface,
                curve,
                uv,
                range,
                floor,
                [enough, over],
                budget,
                correspondence,
                collapse_unproved,
                any_within_enough,
                leap,
                count_move_pieces,
                verdict,
                &moved,
            )?;
            if let TrimBoundOutcome::Proved(bound) = outcome {
                if bound <= enough && bound <= over {
                    return finish(memo_key, outcome);
                }
            }
        }
    }
    if fitted {
        k.work_counters.add_fitted_trim_bisection();
    } else {
        k.work_counters.add_same_parameter_bisection();
    }
    // (only a positive residual is added: an interval sum rounds outward, so adding `0`
    // would move the slack an ulp)
    let c_slack = if to_surface > 0.0 {
        (Ivl::from(c_slack) + Ivl::from(to_surface)).hi
    } else {
        c_slack
    };
    if !c_slack.is_finite() {
        return finish(memo_key, TrimBoundOutcome::Unproved);
    }
    let [r0, r1] = range;
    let curve_kinks = kinks(cn, r0, r1);
    let trim_kinks = kinks(wn, r0, r1);
    let curve_jumps = jumps(cn, r0, r1);
    let trim_jumps = jumps(wn, r0, r1);
    // (#22467: for a caller that accepts any proved bound at most `enough`, try the identity
    // correspondence `ψ(s) = s` first within a small piece budget before fitting a dense
    // Hermite `ψ`. Most UV trims are parameterised on their edge's parameter and close in a
    // few dozen pieces without hundreds of Newton projections or knot cuts. Any correspondence
    // gives a proved upper bound; if the identity does not prove `bound <= enough.min(over)`
    // within the budget, fall through to [`reparametrisation`] unchanged.)
    let target = enough.min(over);
    let id_budget = budget.map_or(IDENTITY_FAST_PIECES, |b| b.min(IDENTITY_FAST_PIECES));
    if fitted
        && any_within_enough
        && enough.is_finite()
        && target > c_slack
        && id_budget >= FIRST_PIECES
        && (net.far_from_origin || curve_is_far_from_origin(cn))
    {
        let enough_gap = (Ivl::from(target) - Ivl::from(c_slack)).lo;
        if enough_gap > 0.0 {
            let id = identity_psi(range);
            let sides = Sides {
                curve: cn,
                trim: wn,
                psi: &id,
                curve_kinks: curve_kinks.clone(),
                trim_kinks: trim_kinks.clone(),
                curve_jumps: curve_jumps.clone(),
                trim_jumps: trim_jumps.clone(),
                range,
            };
            let cache = RefCell::new(BTreeMap::new());
            let end = |t: f64| {
                let mut cache = cache.borrow_mut();
                cached_trim_endpoint(&mut cache, t, || reparametrised_endpoint(&sides, net, t))
            };
            let (id_outcome, evaluated) = {
                let mut look = polled_end(k, end);
                bisect_core(
                    range,
                    FIRST_PIECES,
                    &[],
                    CLOSE_RELATIVE,
                    floor,
                    [enough_gap, enough_gap],
                    Some(id_budget),
                    true,
                    false,
                    |a, b| {
                        k.check_cancelled(OP)?;
                        piece_reparametrised_within(&sides, net, a, b, true, enough_gap, end)
                    },
                    Some(&mut look),
                )?
            };
            k.work_counters.add_trim_bisection_pieces(evaluated);
            if count_move_pieces {
                k.work_counters.add_move_trim_bisection_pieces(evaluated);
            }
            match id_outcome {
                BisectOutcome::Proved(gap) => {
                    let bound = (Ivl::from(gap) + Ivl::from(c_slack)).hi;
                    if bound.is_finite() && bound <= enough && bound <= over {
                        return finish(memo_key, TrimBoundOutcome::Proved(bound));
                    }
                }
                // (#22820: when the caller collapses budget-stopped runs whose endpoints all
                // stayed within `enough` (`enough <= over`, so `enough_gap` matches `run`'s),
                // every evaluated endpoint of `|C(t) - S(W(t))|` — an upper bound on the
                // Hausdorff distance at `t` — stayed within `enough`: skip fitting a dense
                // Hermite `ψ` just to hit `BudgetStopped` again on a pole or C^0 knot row.)
                BisectOutcome::BudgetStopped
                    if collapse_unproved && budget.is_some() && enough <= over =>
                {
                    return finish(memo_key, TrimBoundOutcome::BudgetStopped);
                }
                BisectOutcome::ExceedsOver
                | BisectOutcome::BudgetStopped
                | BisectOutcome::Unproved => {}
            }
        }
    }
    let psi = if fitted {
        let knots: Vec<f64> = cn.u.iter().chain(wn.u.iter()).copied().collect();
        // (a pair moved onto the grid fits its correspondence on its own data, so the bound
        // depends on the moved pair alone, as its memo key does: each translated copy then has
        // the bound the first copy proved, kept or not)
        let found = match pair.grid_residual.map(|_| grid_geometry(pair)) {
            Some(Some((moved_surface, moved_curve))) => {
                reparametrisation(k, &moved_surface, &moved_curve, uv, range, &knots, floor)?
            }
            Some(None) => None,
            None => reparametrisation(k, surface, curve, uv, range, &knots, floor)?,
        };
        let Some(psi) = found else {
            return finish(memo_key, TrimBoundOutcome::Unproved);
        };
        psi
    } else {
        identity_psi(range)
    };
    if !kinks(&psi, r0, r1).is_empty() {
        return finish(memo_key, TrimBoundOutcome::Unproved);
    }
    // (every bound below is at least the gap at any one parameter, `ψ` the same: one seen past
    // `over` there has none within it. Two curves of degree 1 have another `ψ` tried below)
    if verdict && !(fitted && cn.p == 1 && wn.p == 1) {
        let sides = Sides {
            curve: cn,
            trim: wn,
            psi: &psi,
            curve_kinks: curve_kinks.clone(),
            trim_kinks: trim_kinks.clone(),
            curve_jumps: curve_jumps.clone(),
            trim_jumps: trim_jumps.clone(),
            range,
        };
        if gap_shown_past(k, &sides, net, c_slack, over)? {
            return finish(memo_key, TrimBoundOutcome::ExceedsOver);
        }
    }
    // (solidcore#3578: every bound below is the bisection's gap, at least 0, plus `c_slack`,
    // rounded up, and the outcome is `ExceedsOver` for one past `over`. Where `c_slack` alone,
    // the curve's slack and the net's own distance to its surface, is past `over`, no gap
    // brings the bound within it, and what is left to tell is whether the gap is enclosed at
    // all (`Unproved` where it is not). The bisection below tells it only after cutting
    // pieces that cannot close at `enough` (its cutoff, `enough` less `c_slack`, is below
    // zero), then again at the knot cuts and recentred: tens of thousands of pieces for each
    // trim of a cylinder read from STEP whose net's seam tears past its edges' tolerance, on
    // every rigid move of every copy. Here the pieces close as soon as they are enclosed,
    // with no cutoff on their bounds, so a gap enclosed on every piece is `ExceedsOver` after
    // the first pieces; one that is not is left to the bisection below, as before.)
    if c_slack > over {
        let sides = Sides {
            curve: cn,
            trim: wn,
            psi: &psi,
            curve_kinks: curve_kinks.clone(),
            trim_kinks: trim_kinks.clone(),
            curve_jumps: curve_jumps.clone(),
            trim_jumps: trim_jumps.clone(),
            range,
        };
        let cache = RefCell::new(BTreeMap::new());
        let end = |t: f64| {
            let mut cache = cache.borrow_mut();
            cached_trim_endpoint(&mut cache, t, || reparametrised_endpoint(&sides, net, t))
        };
        let (enclosed, evaluated) = bisect_core(
            range,
            FIRST_PIECES,
            &[],
            CLOSE_RELATIVE,
            floor,
            [f64::INFINITY, f64::INFINITY],
            None,
            false,
            false,
            |a, b| {
                k.check_cancelled(OP)?;
                piece_reparametrised(&sides, net, a, b, false, end)
            },
            None,
        )?;
        k.work_counters.add_trim_bisection_pieces(evaluated);
        if count_move_pieces {
            k.work_counters.add_move_trim_bisection_pieces(evaluated);
        }
        if matches!(enclosed, BisectOutcome::Proved(_)) {
            return finish(memo_key, TrimBoundOutcome::ExceedsOver);
        }
    }
    let budget_stopped = Cell::new(false);
    // (the bound of the curve data `cn` against the net `net` through the reparametrisation
    // `psi`, the curve's slack added, with the pieces closing at `enough`)
    let run = |psi: &NurbsCurve,
               cn: &NurbsCurve,
               net: &NetSurface,
               enough: f64,
               over_limit: f64,
               cuts: &[f64],
               collapse: bool,
               centre: bool,
               leap: bool,
               endpoints: &mut BTreeMap<u64, f64>|
     -> Result<Option<f64>> {
        let sides = Sides {
            curve: cn,
            trim: wn,
            psi,
            curve_kinks: curve_kinks.clone(),
            trim_kinks: trim_kinks.clone(),
            curve_jumps: curve_jumps.clone(),
            trim_jumps: trim_jumps.clone(),
            range,
        };
        // (the bound adds the curve's slack, at least 0, to the gap: a gap above `over` is
        // enough; a piece across a corner is bounded to first order by
        // `piece_reparametrised`, so the first pieces need no cut there)
        // (a gap at most `enough` less the curve's slack, rounded down, has a bound at most
        // `enough`: the sum's exact value is at most `enough`, so rounding it up stays there)
        let enough_gap = (Ivl::from(enough) - Ivl::from(c_slack)).lo;
        // (the pieces and the look at the end values share the cache: the same values either
        // way, [`bisect_with_ends`])
        let cache = RefCell::new(core::mem::take(endpoints));
        let end = |t: f64| {
            let mut cache = cache.borrow_mut();
            cached_trim_endpoint(&mut cache, t, || reparametrised_endpoint(&sides, net, t))
        };
        // (the workers' pieces read copies of the net, its memo a cache of their own: an
        // enclosure through the memo is the one worked out afresh, [`NetSurface`])
        let copies = NetCopies::new();
        let prime = || copies.prime(net);
        let beside_piece = |wk: &Kernel, a: f64, b: f64| {
            if let Err(e) = wk.check_cancelled(OP) {
                return Some(Err(e));
            }
            copies.with(|net| {
                piece_reparametrised_within(&sides, net, a, b, centre, enough_gap, |t| {
                    reparametrised_endpoint(&sides, net, t)
                })
            })
        };
        let mut ahead = Ahead::new(k, &beside_piece, &prime);
        let bisect_result = {
            let mut look = polled_end(k, end);
            bisect_core_with(
                range,
                FIRST_PIECES,
                cuts,
                CLOSE_RELATIVE,
                floor,
                [enough_gap, over_limit],
                budget,
                collapse,
                leap,
                |a, b| {
                    k.check_cancelled(OP)?;
                    piece_reparametrised_within(&sides, net, a, b, centre, enough_gap, end)
                },
                Some(&mut look),
                Some(&mut ahead),
            )
        };
        *endpoints = cache.into_inner();
        let (outcome, evaluated) = bisect_result?;
        k.work_counters.add_trim_bisection_pieces(evaluated);
        if count_move_pieces {
            k.work_counters.add_move_trim_bisection_pieces(evaluated);
        }
        let gap = match outcome {
            BisectOutcome::Proved(gap) => gap,
            BisectOutcome::ExceedsOver => return Ok(Some(f64::INFINITY)),
            BisectOutcome::BudgetStopped => {
                budget_stopped.set(true);
                return Ok(None);
            }
            BisectOutcome::Unproved => return Ok(None),
        };
        let bound = (Ivl::from(gap) + Ivl::from(c_slack)).hi;
        Ok(bound.is_finite().then_some(bound))
    };
    // Where the bound is above `enough` (or not enclosed), the first pieces are cut again at
    // every interior knot of `ψ` and the smaller bound kept: `ψ` is a C^1 cubic spline whose
    // second derivative jumps at its knots, and where its refinement chased a steep step in the
    // correspondence down to spans far narrower than the bisection's deepest piece, a piece
    // across those spans has a second-order term as large as the steepest span's, which no
    // halving shrinks (#18166: `topology.brep_local_operation` fc0000, bounds 0.43 and 8.7e-3
    // from one piece at depth 30, for trims 1.2e-6 and 1.2e-7 from their edges by dense
    // samples). Pieces within one span of `ψ` each have a cubic's bounded second derivative.
    // (The cuts are `ψ`'s distinct interior knots: one per interpolated point, so at most
    // [`PSI_MAX_POINTS`]. The first pieces are then at most [`FIRST_PIECES`] plus the cuts,
    // and no piece is cut further past [`MAX_PIECES`]: the work stays bounded.)
    let with_psi = |psi: &NurbsCurve| -> Result<Option<f64>> {
        let mut endpoints = BTreeMap::new();
        // (#22467: when the caller treats every proved bound at most `enough` identically, try a
        // pass capped at `target` first, centred where the pair is far from the origin, so
        // exact far-origin trims close without exhausting `MAX_PIECES` before
        // `recentred_retry`. Any trim whose true gap exceeds `enough` aborts immediately on the
        // endpoint check and falls through to the uncentred pass, keeping exact raised
        // tolerances bit-exact. With `leap`, near the origin the pass runs too and leaps
        // ([`bisect_core`]): its bound only has to be at most `enough`, so the levels a piece's
        // term says it will not close at are not bounded. A screw sweep's flank trims over
        // their last half turn, 7e-6 off their edges against `1e-5`, closed three levels under
        // the first pieces everywhere: 532 pieces each before. Only `cover_raised_trims` asks
        // for it, which reads no bound at most `enough`; `trim_raise_distance` lowers a raise
        // to such a bound, so there the near pass does not run (`topology.brep_mirror`'s
        // endcaps kept 7.4537e-3 that way, not the leap's 7.4463e-3). The far pass is as it
        // was.)
        if any_within_enough && enough.is_finite() && target > c_slack {
            let target_gap = (Ivl::from(target) - Ivl::from(c_slack)).lo;
            let far = net.far_from_origin || curve_is_far_from_origin(cn);
            if target_gap > 0.0 && (far || leap) {
                if let Some(g) = run(
                    psi,
                    cn,
                    net,
                    enough,
                    target_gap,
                    &[],
                    false,
                    far,
                    leap && !far,
                    &mut endpoints,
                )? {
                    if g.is_finite() && g <= enough && g <= over {
                        return Ok(Some(g));
                    }
                }
                budget_stopped.set(false);
            }
        }
        let mut first = run(
            psi,
            cn,
            net,
            enough,
            over,
            &[],
            collapse_unproved,
            false,
            false,
            &mut endpoints,
        )?;
        // (#22820: when `collapse_unproved` is enabled and `first` stopped on the piece budget
        // with every evaluated endpoint within `enough`, do not spend thousands of knot cuts or
        // a recentred retry — whose `enough - slack` can also lift the piece cap — on a trim the
        // caller already treats as covered.)
        if collapse_unproved && first.is_none() && budget_stopped.get() {
            return Ok(None);
        }
        let mut cuts: Vec<f64> = Vec::new();
        if !first.is_some_and(|g| g <= enough) {
            cuts = psi
                .u
                .iter()
                .copied()
                .filter(|&x| r0 < x && x < r1)
                .collect();
            cuts.dedup();
            if !cuts.is_empty() {
                if let Some(g) = run(
                    psi,
                    cn,
                    net,
                    enough,
                    over,
                    &cuts,
                    collapse_unproved,
                    false,
                    false,
                    &mut endpoints,
                )? {
                    first = Some(first.map_or(g, |b| b.min(g)));
                }
            }
        }
        drop(endpoints);
        recentred_retry(first, [enough, over], cn, net, |cn, net, enough| {
            // Translation rounds the points in the enclosure, so it gets its own cache.
            run(
                psi,
                cn,
                net,
                enough,
                over,
                &cuts,
                collapse_unproved,
                false,
                false,
                &mut BTreeMap::new(),
            )
        })
    };
    let mut bound = with_psi(&psi)?;
    // Any reparametrisation gives a bound. A line's against a trim of degree 1 corresponds
    // by their common parameter as it stands (on a plane, the image is the line itself), and
    // the fitted `psi` only adds its own steps, each as long as the curve's speed makes it:
    // `primitive.api_primitives` gen1108, a line 5.5e8 long bounded at 1.4e-3 and 1e4 against
    // its trims, 1e-7 by samples. The identity is tried there too, the smaller bound kept.
    if fitted && cn.p == 1 && wn.p == 1 && !bound.is_some_and(|g| g <= enough) {
        if let Some(identity) = hermite_psi(&[(r0, r0), (r1, r1)], range) {
            if let Some(g) = with_psi(&identity)? {
                bound = Some(bound.map_or(g, |b| b.min(g)));
            }
        }
    }
    // (the cutoff applies to the bound returned, the curve's slack included: a gap at most
    // `over` whose slack takes it past `over` is above it too)
    let outcome = match bound {
        Some(b) if b.is_finite() && b <= over => TrimBoundOutcome::Proved(b),
        Some(_) => TrimBoundOutcome::ExceedsOver,
        None if budget_stopped.get() => TrimBoundOutcome::BudgetStopped,
        None => TrimBoundOutcome::Unproved,
    };
    finish(memo_key, outcome)
}

/// Not upstream (WR-450, #18923): [`trim_image_gap_bound`] for an edge curve that is a curve
/// on a surface, `C(r) = S_c(W_c(r))` (`CrvOnSurf`: its UV curve `W_c` on its own surface
/// `S_c`, as it evaluates), against the trim `uv` (`W`) on `surface` (`S`). The same
/// reparametrised bisection: for each piece `[a, b]` of the trim's parameter `s`, the gap
/// `g = C(ψ(s)) - S(W(s))` is at most its end values plus `h^2 / 8 sup |g''|` (or `h sup |g'|`
/// where either side may not be C^1 inside the piece), with the curve side's derivatives
/// lifted by the chain rule from `W_c`'s NURBS data (enclosed over the range `ψ` sweeps) and
/// `S_c`'s exact net's partials over the box `W_c` sweeps there ([`NetSurface::partials`]):
/// `C' = S_u u' + S_v v'`, `C'' = S_uu u'^2 + 2 S_uv u'v' + S_vv v'^2 + S_u u'' + S_v v''`.
/// Each net's slack past its end is added to the piece (and to its end values), and each
/// net's own distance to its surface ([`bisection_residual`]) to the bound. Every
/// coefficient is in outward-rounded interval arithmetic.
///
/// `None` when it is not enclosed: `curve` not a curve on a surface, either UV curve without
/// exact data (or one evaluated with rounding, a UV line's), a surface without an exact net,
/// a range past either UV curve's domain or not finite, or a piece the bisection cannot
/// bound. The work is [`bisect`]'s, bounded by [`MAX_PIECES`].
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn crv_on_surf_trim_gap_bound(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    range: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    use crate::curve::curve::CurveKind;
    use crate::error::ignored;

    let CurveKind::CrvOnSurf(cos) = curve.kind() else {
        return Ok(None);
    };
    let [lo, hi] = range;
    if !(floor.is_finite() && floor >= 0.0 && lo.is_finite() && hi.is_finite() && lo < hi) {
        return Ok(None);
    }
    k.check_cancelled(OP)?;
    let (Some((wc, wc_slack)), Some((wn, w_slack))) = (
        exact_curve_data(cos.uv_curve(), true)?,
        exact_curve_data(uv, true)?,
    ) else {
        return Ok(None);
    };
    // (the trim exact; the curve's UV curve exact, or a UV line enclosed as its NURB with
    // its analytic evaluation's slack, `wc_slack` apart in UV, carried to `S_c`)
    if w_slack != 0.0 {
        return Ok(None);
    }
    let line_slack = if wc_slack == 0.0 {
        0.0
    } else {
        let CurveKind::Line(l) = cos.uv_curve().kind() else {
            return Ok(None);
        };
        let nurb = l.base_with_nurb()?;
        let Ok(ends) = nurb.control_points() else {
            return Ok(None);
        };
        match uv_line_slack_on_surface(k, cos.surface(), ends, wc_slack)? {
            Some(x) => x,
            None => return Ok(None),
        }
    };
    let within = |n: &NurbsCurve| match (n.u.get(n.p), n.u.get(n.n)) {
        (Some(&d0), Some(&d1)) => d0 <= lo && hi <= d1,
        _ => false,
    };
    if !(within(&wc) && within(&wn)) {
        return Ok(None);
    }
    let probes = |c: &Curve| -> Result<Option<Vec<Point2>>> {
        let mut out = Vec::new();
        for i in 0..TRIM_PROBES {
            let t = if i + 1 == TRIM_PROBES {
                hi
            } else {
                lo + (hi - lo) * (i as f64) / ((TRIM_PROBES - 1) as f64)
            };
            let Some(p) = ignored(c.evaluate_point(k, t))? else {
                return Ok(None);
            };
            out.push(Point2::new(p.x, p.y));
        }
        Ok(Some(out))
    };
    let (Some(face_probes), Some(curve_probes)) = (probes(uv)?, probes(cos.uv_curve())?) else {
        return Ok(None);
    };
    let (Some(face_net), Some(curve_net)) = (
        NetSurface::of_exact(k, surface, &face_probes)?,
        NetSurface::of_exact(k, cos.surface(), &curve_probes)?,
    ) else {
        return Ok(None);
    };
    let (Some(r_face), Some(r_curve)) = (
        bisection_residual(k, surface, &face_net, None)?,
        bisection_residual(k, cos.surface(), &curve_net, None)?,
    ) else {
        return Ok(None);
    };
    let residual = (Ivl::from(r_face) + Ivl::from(r_curve)).hi;
    if !residual.is_finite() {
        return Ok(None);
    }
    let knots: Vec<f64> = wc.u.iter().chain(wn.u.iter()).copied().collect();
    let Some(psi) = reparametrisation(k, surface, curve, uv, range, &knots, floor)? else {
        return Ok(None);
    };
    if !kinks(&psi, lo, hi).is_empty() {
        return Ok(None);
    }
    let curve_kinks = kinks(&wc, lo, hi);
    let trim_kinks = kinks(&wn, lo, hi);
    let add = |a: f64, b: f64| (Ivl::from(a) + Ivl::from(b)).hi;
    // (the gap at one trim parameter, both nets' slacks past their ends added)
    let endpoint = |t: f64| -> Result<Option<f64>> {
        let at = Ivl::from(t);
        let Some(r) = psi_over(&psi, at, 0, range)? else {
            return Ok(None);
        };
        let Some(&r0) = r.first() else {
            return Ok(None);
        };
        let wcp = curve_derivs_over(&wc, r0, 0, None)?;
        let w = curve_derivs_over(&wn, at, 0, None)?;
        if wcp.is_empty() || w.is_empty() {
            return Ok(None);
        }
        let (cp, c_slack) = curve_net.partials(&wcp, 0, 0)?;
        let (sp, s_slack) = face_net.partials(&w, 0, 0)?;
        let Some(g) = norm_upper(minus(cp.at(0, 0), sp.at(0, 0))) else {
            return Ok(None);
        };
        let g = add(add(g, c_slack), s_slack);
        Ok(g.is_finite().then_some(g))
    };
    let piece = |a: f64, b: f64| -> Result<Option<PieceBound>> {
        let mut ends = 0.0_f64;
        for t in [a, b] {
            let Some(g) = endpoint(t)? else {
                return Ok(None);
            };
            ends = ends.max(g);
        }
        let span = Ivl::new(a, b);
        let Some(r) = psi_over(&psi, span, 2, range)? else {
            return Ok(None);
        };
        let (Some(&r0), Some(&p1), Some(&p2)) = (r.first(), r.get(1), r.get(2)) else {
            return Ok(None);
        };
        let wcd = uv_derivs_over(&wc, r0, 2)?;
        let wd = uv_derivs_over(&wn, span, 2)?;
        let (Some(c1w), Some(c2w), Some(w1)) = (wcd.get(1), wcd.get(2), wd.get(1)) else {
            return Ok(None);
        };
        let (u1, v1) = (c1w.x, c1w.y);
        let (u2, v2) = (c2w.x, c2w.y);
        // (the curve side's first two derivatives in `r`, where `S_c` is C^1 across every
        // knot line the box crosses; else its first alone, the one-sided partials hulled)
        let lifted = match curve_net.partials(&wcd, 2, 1) {
            Ok((p, slack)) => {
                let c1 = plus(scaled(p.at(1, 0), u1), scaled(p.at(0, 1), v1));
                let mut c2 = scaled(p.at(2, 0), u1 * u1);
                c2 = plus(c2, scaled(p.at(1, 1), Ivl::from(2.0) * u1 * v1));
                c2 = plus(c2, scaled(p.at(0, 2), v1 * v1));
                c2 = plus(c2, scaled(p.at(1, 0), u2));
                c2 = plus(c2, scaled(p.at(0, 1), v2));
                (c1, Some(c2), slack)
            }
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => {
                let (p, slack) = curve_net.partials(&wcd, 1, 0)?;
                let c1 = plus(scaled(p.at(1, 0), u1), scaled(p.at(0, 1), v1));
                (c1, None, slack)
            }
        };
        let (c1, c2, c_slack) = lifted;
        let cp = scaled(c1, p1);
        let h = Ivl::from(b) - Ivl::from(a);
        let corner = trim_kinks.iter().any(|&x| a < x && x < b)
            || curve_kinks.iter().any(|&x| r0.lo < x && x < r0.hi);
        match c2 {
            Some(c2) if !corner => {
                let cpp = plus(scaled(c2, p1 * p1), scaled(c1, p2));
                let Some((term, slack)) = second_term(&face_net, &wd, cp, cpp, h, false)? else {
                    return Ok(None);
                };
                Ok(PieceBound::with(ends, term, add(slack, c_slack)))
            }
            _ => {
                let (p, slack) = face_net.partials(&wd, 1, 0)?;
                let sw = plus(scaled(p.at(1, 0), w1.x), scaled(p.at(0, 1), w1.y));
                let Some(m) = norm_upper(minus(cp, sw)) else {
                    return Ok(None);
                };
                Ok(PieceBound::with(
                    ends,
                    h * Ivl::from(m),
                    add(slack, c_slack),
                ))
            }
        }
    };
    let Some(gap) = bisect(
        range,
        FIRST_PIECES,
        &trim_kinks,
        CLOSE_RELATIVE,
        floor,
        [f64::NEG_INFINITY, f64::INFINITY],
        None,
        |a, b| {
            k.check_cancelled(OP)?;
            piece(a, b)
        },
    )?
    else {
        return Ok(None);
    };
    let bound = add(add(gap, residual), line_slack);
    Ok(bound.is_finite().then_some(bound))
}

/// Not upstream (#18923): [`trim_image_gap_bound`] for a B-spline trim whose domain
/// `[d0, d1]` ends inside `range` while the curve's domain holds all of it. Such a trim is
/// evaluated clamped (out-of-bounds evaluation off: `BSplineCurve::evaluate_point`), so on
/// `[lo, d0]` it is `W(d0)` and on `[d1, hi]` it is `W(d1)`, both points of the image over
/// `[d0', d1'] = [max(lo, d0), min(hi, d1)]`. That inner range is bounded by
/// [`trim_image_gap_bound`] at `B`, its reparametrisation fixing its ends, so
/// `|C(d0') - S(W(d0'))| <= B`; a curve point `C(t)` with `t` in a sliver is then within
/// `|C(t) - C(d0')| + B` of the image, and `|C(t) - C(d0')| <= (d0' - lo) max |C'|` over the
/// sliver ([`curve_derivs_over`], the curve's exact data), plus twice the curve's slack
/// (its evaluation's distance from that data at either point). The bound is `B` plus the
/// larger sliver's term, every step rounded up.
///
/// `None` where the trim is not such a B-spline (out-of-bounds evaluation on, or its domain
/// holds `range`), the curve's exact data or domain does not hold `range`, the inner range
/// is empty, or [`trim_image_gap_bound`] encloses nothing on it.
///
/// # Errors
///
/// The kernel's unported and cancelled statuses.
pub fn clamped_trim_gap_bound(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    uv: &Curve,
    [lo, hi]: [f64; 2],
    floor: f64,
) -> Result<Option<f64>> {
    use crate::curve::curve::CurveKind;

    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return Ok(None);
    }
    let CurveKind::BSpline(bs) = uv.kind() else {
        return Ok(None);
    };
    if bs.is_out_of_bounds_enabled() {
        return Ok(None);
    }
    let (Some((cn, c_slack)), Some((wn, _))) =
        (exact_curve_data(curve, false)?, exact_curve_data(uv, true)?)
    else {
        return Ok(None);
    };
    let (Some(&c0), Some(&c1), Some(&d0), Some(&d1)) = (
        cn.u.get(cn.p),
        cn.u.get(cn.n),
        wn.u.get(wn.p),
        wn.u.get(wn.n),
    ) else {
        return Ok(None);
    };
    if !(c0 <= lo && hi <= c1) || (d0 <= lo && hi <= d1) {
        return Ok(None);
    }
    let (a, b) = (lo.max(d0), hi.min(d1));
    if a.partial_cmp(&b) != Some(core::cmp::Ordering::Less) {
        return Ok(None);
    }
    let Some(inner) = trim_image_gap_bound(k, surface, curve, uv, [a, b], floor)? else {
        return Ok(None);
    };
    let mut worst = Ivl::from(0.0);
    for (s0, s1) in [(lo, a), (b, hi)] {
        if s0.partial_cmp(&s1) != Some(core::cmp::Ordering::Less) {
            continue;
        }
        let d = curve_derivs_over(&cn, Ivl::new(s0, s1), 1, None)?;
        let Some(m) = d.get(1).copied().and_then(norm_upper) else {
            return Ok(None);
        };
        let term = (Ivl::from(s1) - Ivl::from(s0)) * Ivl::from(m)
            + Ivl::from(c_slack)
            + Ivl::from(c_slack);
        if term.hi > worst.hi {
            worst = term;
        }
    }
    let bound = (Ivl::from(inner) + worst).hi;
    Ok(bound.is_finite().then_some(bound))
}

/// Not upstream (#18166): the bound `first` of a curve against a surface (`None` where it is
/// not enclosed), tightened where it is above `enough` (or not enclosed) and the curve lies
/// far from the origin for its size ([`recentre`]): `run` bounds the same pair with both moved
/// by `-T`, `T` the middle of the curve's control points, and the smaller bound is kept.
///
/// Far from the origin the interval enclosures widen with the coordinates themselves, not
/// with the geometry: a rational curve's derivative `(A' - w' C) / w` encloses `A'` and
/// `w' C` apart, each as wide as the coordinate `C` is large, so the second-order term of a
/// piece stops shrinking with it, and the bisection runs out of pieces with the bound held
/// there (`primitive.api_primitives` gen0353: an ellipse at `z = 4.5e8`, 1.2e-7 from its
/// faces by samples, bounded at 4.76e4; gen0748: lines at 6e9, 9.5e-7 by samples, bounded
/// at 1.2e-4). A translation keeps every distance, so it only moves the coordinates the
/// enclosures widen with.
///
/// The moved data are rounded ([`translated_pw`]): each control point lands within its
/// slack of the exact moved point, so each moved NURBS (positive weights: its points are
/// convex combinations of the control points) is within its largest slack of the exact
/// moved curve or surface, and the bound of the moved pair plus both slacks bounds the
/// distance of the given pair. `run` is given `enough` less those slacks; a moved bound that
/// is not finite, or past `over`, keeps `first`.
///
/// # Errors
///
/// Those of `run`.
fn recentred_retry(
    first: Option<f64>,
    [enough, over]: [f64; 2],
    cn: &NurbsCurve,
    net: &NetSurface,
    run: impl FnOnce(&NurbsCurve, &NetSurface, f64) -> Result<Option<f64>>,
) -> Result<Option<f64>> {
    if first.is_some_and(|g| g <= enough) {
        return Ok(first);
    }
    let Some(t) = recentre(cn) else {
        return Ok(first);
    };
    let (Some((moved_curve, curve_slack)), Some((moved_net, net_slack))) =
        (translated_curve(cn, t), net.translated(t))
    else {
        return Ok(first);
    };
    let slack = (Ivl::from(curve_slack) + Ivl::from(net_slack)).hi;
    let moved_enough = (Ivl::from(enough) - Ivl::from(slack)).lo;
    let Some(moved) = run(&moved_curve, &moved_net, moved_enough)? else {
        return Ok(first);
    };
    let moved = (Ivl::from(moved) + Ivl::from(slack)).hi;
    if !(moved.is_finite() && moved <= over) {
        return Ok(first);
    }
    Ok(Some(first.map_or(moved, |g| g.min(moved))))
}

/// The middle `T` of the box of `cn`'s control points, where some coordinate of it is larger
/// than the box's diagonal (the curve lies farther from the origin than its size, so its
/// coordinates, not its shape, set the enclosures' width: [`recentred_retry`]); `None` near
/// the origin, or for data that are not finite or a weight that is not positive.
fn recentre(cn: &NurbsCurve) -> Option<[f64; 3]> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in cn.pw.chunks_exact(4) {
        let [x, y, z, w] = [*p.first()?, *p.get(1)?, *p.get(2)?, *p.get(3)?];
        if !(w.is_finite() && w > 0.0) {
            return None;
        }
        for (i, c) in [x, y, z].into_iter().enumerate() {
            let c = c / w;
            if !c.is_finite() {
                return None;
            }
            let (l, h) = (lo.get_mut(i)?, hi.get_mut(i)?);
            *l = l.min(c);
            *h = h.max(c);
        }
    }
    let [l0, l1, l2] = lo;
    let [h0, h1, h2] = hi;
    let t = [0.5 * (l0 + h0), 0.5 * (l1 + h1), 0.5 * (l2 + h2)];
    let size = (det::powi(h0 - l0, 2) + det::powi(h1 - l1, 2) + det::powi(h2 - l2, 2)).sqrt();
    let far = t.iter().fold(0.0_f64, |m, c| m.max(c.abs()));
    (far.is_finite() && size.is_finite() && far > size).then_some(t)
}

/// The homogeneous control points `pw` (`(x w, y w, z w, w)` each) moved by `-t`, rounded,
/// with a slack no moved point is farther than from the exact moved point `x - t`.
///
/// Each moved coordinate is `X' = fl(X - fl(w t))`, so `|X' - (X - w t)| <= u |w t| +
/// u |X'| / (1 - u)` (`u` the unit roundoff), and the moved point's coordinate `X' / w` is
/// within `u (|t| + |X'| / w / (1 - u))` of `x - t`: bounded by `(|t| + fl(|X'| / w)) * 2u`
/// (twice `u` covers the quotient's rounding and the `1 / (1 - u)`), the three coordinates'
/// norm rounded up. `None` for data that are not finite or a weight that is not positive.
fn translated_pw(pw: &[f64], t: [f64; 3]) -> Option<(Vec<f64>, f64)> {
    let mut out = Vec::new();
    let mut slack = 0.0_f64;
    for p in pw.chunks_exact(4) {
        let [x, y, z, w] = [*p.first()?, *p.get(1)?, *p.get(2)?, *p.get(3)?];
        if !(w.is_finite() && w > 0.0) {
            return None;
        }
        let mut sq = Ivl::from(0.0);
        for (c, tc) in [x, y, z].into_iter().zip(t) {
            let moved = c - w * tc;
            if !moved.is_finite() {
                return None;
            }
            out.push(moved);
            let e = (Ivl::from(tc.abs()) + Ivl::from(moved.abs()) / Ivl::from(w))
                * Ivl::from(f64::EPSILON);
            sq = sq + e * e;
        }
        out.push(w);
        slack = slack.max(sq.sqrt().hi);
    }
    (out.len() == pw.len() && slack.is_finite()).then_some((out, slack))
}

/// `cn` moved by `-t` ([`translated_pw`]), with its slack.
fn translated_curve(cn: &NurbsCurve, t: [f64; 3]) -> Option<(NurbsCurve, f64)> {
    let (pw, slack) = translated_pw(&cn.pw, t)?;
    Some((
        NurbsCurve {
            p: cn.p,
            n: cn.n,
            u: cn.u.clone(),
            pw,
        },
        slack,
    ))
}

#[cfg(test)]
#[path = "curve_surface_gap_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0006, patch 0012, T1.
