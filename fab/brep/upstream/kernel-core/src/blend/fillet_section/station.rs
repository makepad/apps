//! The G^n section's stations: the faces' partial derivatives (a NURBS face by its own net,
//! continued past its knots), the blend's system at a station (the two feet on the faces at
//! distance `tau r_i` and the plane square to the leader), and the feet's truncated power
//! series in `(sigma, eps)` solved order by order with the station's Jacobian.
//!
//! Fork: `sm_Partials`, `sm_Nurbs`, `sm_NurbsOf`, `sm_Span`, `sm_DersBasis`,
//! `sm_NurbsPartials`, `sm_SurfacePartials`, `sm_GnSystem`, `sm_GnEvaluate`,
//! `sm_GnJacobian`, `sm_Solve4`, `sm_GnStation`, `sm_LeaderSeries`, `sm_GnSolveStation` in
//! `source/SMLib/src/SmFilletSection.cpp` (tangency-labs/smlib@11ea2d9); see [`super`] for
//! the table.
//!
//! Deviations: an enclosure (an interval or a Taylor model) takes each face's offset point
//! `S + r N` as one Taylor expansion in the foot's parameters ([`offset_taylor`],
//! tangency-labs/solidcraft#16652), where the fork sums the expansions of `S` and `r N`: the
//! same algebra, but only the first keeps their cancellation near the face's focal
//! distance. It does so only where the offset is not proved short of that distance
//! (`offset_near_focal`, #19306); elsewhere, and in the floating-point jets, it keeps the
//! fork's sum.

use std::borrow::Cow;
use std::sync::Arc;

use super::interval::Ivl;
use super::series::{inv_sqrt_scalar, GnScalar, InvSqrtSeries, Ser, Trunc, VSer, MAX_K, MAX_S, V3};
use super::shared_profile::StationRule;
use crate::error::blend::{BlendFailure, SectionDegeneracy, SectionLimit, SectionProof};
use crate::error::{Failure, Result, SolidError};
use crate::kernel::Kernel;
use crate::math::{Point2, Vec3};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::p1::{NurbCell, SurfParamType};
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
pub use crate::nurbs::curve_enclosure::{ders_basis_flat, knot, span, Mat};
pub(crate) use crate::nurbs::curve_enclosure::{ders_basis_into, MAX_STACK_DEG};
use crate::nurbs::knots::Side;
use crate::nurbs::math::NOW;
use crate::nurbs::nurbs_crv::MAX_DERIV;
use crate::surface::procedural_blend::chamfer::{HeldAngle, StationSize};
use crate::surface::procedural_blend::NetScope;
use crate::surface::surface::{Surface, SurfaceKind};

const OP: &str = "blend::fillet_section::station";

/// `smos_Max(a, b)`: `(a > b) ? a : b`.
#[inline]
pub(crate) fn smax(a: f64, b: f64) -> f64 {
    if a > b {
        a
    } else {
        b
    }
}

/// `sm_Partials`: a face's partial derivatives at a point, `P[a][b] = d^(a+b) S / du^a dv^b`
/// for `a + b <=` the order asked for (`a, b <= MAX_K`).
#[derive(Clone, Debug)]
pub struct Partials<T> {
    stride: usize,
    p: Vec<V3<T>>,
}

impl<T: GnScalar> PartialEq for Partials<T> {
    fn eq(&self, other: &Self) -> bool {
        if self.stride == other.stride {
            return self.p == other.p;
        }
        let n = self.stride.max(other.stride);
        for a in 0..n {
            for b in 0..n {
                if self.at(a, b) != other.at(a, b) {
                    return false;
                }
            }
        }
        true
    }
}

impl<T: GnScalar> Default for Partials<T> {
    fn default() -> Self {
        Self::with_order(MAX_K)
    }
}

impl<T: GnScalar> Partials<T> {
    /// A zero-initialized partials table sized for orders up to `lk` (clamped to `MAX_K`).
    #[must_use]
    pub(crate) fn with_order(lk: usize) -> Self {
        let stride = lk.min(MAX_K) + 1;
        let z = V3 {
            x: T::of(0.0),
            y: T::of(0.0),
            z: T::of(0.0),
        };
        Self {
            stride,
            p: vec![z; stride * stride],
        }
    }

    fn grow_to(&mut self, new_stride: usize) {
        let z = V3 {
            x: T::of(0.0),
            y: T::of(0.0),
            z: T::of(0.0),
        };
        let mut next = vec![z; new_stride * new_stride];
        for a in 0..self.stride {
            for b in 0..self.stride {
                if let (Some(&v), Some(slot)) = (
                    self.p.get(a * self.stride + b),
                    next.get_mut(a * new_stride + b),
                ) {
                    *slot = v;
                }
            }
        }
        self.stride = new_stride;
        self.p = next;
    }

    /// `P[a][b]` (0 past `MAX_K`).
    #[must_use]
    pub fn at(&self, a: usize, b: usize) -> V3<T> {
        let z = V3 {
            x: T::of(0.0),
            y: T::of(0.0),
            z: T::of(0.0),
        };
        if a >= self.stride || b >= self.stride {
            return z;
        }
        self.p.get(a * self.stride + b).copied().unwrap_or(z)
    }

    /// Sets `P[a][b]` (ignored past `MAX_K`).
    pub fn set(&mut self, a: usize, b: usize, v: V3<T>) {
        if a > MAX_K || b > MAX_K {
            return;
        }
        if a >= self.stride || b >= self.stride {
            self.grow_to(MAX_K + 1);
        }
        if let Some(x) = self.p.get_mut(a * self.stride + b) {
            *x = v;
        }
    }
}

/// `sm_Nurbs`: a NURBS surface's data, for its partials at any `(u, v)`: a point outside the
/// knots' range is on the analytic continuation of the end span (a plane goes on as the
/// plane, a cylinder's arc as its circle), the face's own surface beyond its trimmed domain.
#[derive(Clone, Debug, PartialEq)]
pub struct Nurbs {
    /// Degree in u.
    pub p: usize,
    /// Degree in v.
    pub q: usize,
    /// Control points in u.
    pub nu: usize,
    /// Control points in v.
    pub nv: usize,
    /// The full u knot vector.
    pub u: Vec<f64>,
    /// The full v knot vector.
    pub v: Vec<f64>,
    /// The homogeneous control points `(x w, y w, z w, w)`, u-major.
    pub pw: Vec<f64>,
}

/// [`NurbsMemo`]'s count of surfaces kept: a station reads two supports, and a nested
/// blend's stations theirs.
const NURBS_MEMO: usize = 8;

/// Not upstream: the [`Nurbs`] of the B-spline surfaces a kernel's station solves read last
/// (`Kernel::station_nurbs`), each kept with its surface's NURB cell. [`Nurbs::of`] reads
/// only the NURB, and a cell's NURB is set once and never changed in place while the memo
/// holds the cell (an edit detaches a shared cell first), so a hit is what [`Nurbs::of`]
/// gives now. A surface whose NURB is made afresh for each read (a plane's, from its
/// placement) has a new cell each time and only misses.
#[derive(Debug, Default)]
pub struct NurbsMemo {
    kept: Vec<(NurbCell, Arc<Nurbs>)>,
    next: usize,
    /// [`knot_line_turns_memo`]'s answers: the net (held, so its address names it while
    /// kept), the line's direction, the knot's bits and the other parameter's span.
    turns: Vec<KnotTurn>,
    turns_next: usize,
}

/// A [`NurbsMemo`] answer of [`knot_line_turns`]: the net, (direction, knot bits, span of the
/// other parameter), and whether the line turns there.
type KnotTurn = (Arc<Nurbs>, (usize, u64, usize), bool);

/// [`NurbsMemo`]'s count of [`knot_line_turns`] answers kept: a foot's two lines in each
/// direction on its two supports, for the few spans a definition's feet cross.
const TURNS_MEMO: usize = 64;

/// [`knot_line_turns`] of a net [`NurbsMemo::of`] gave, from `k`'s memo where it was asked
/// before. Its answer depends on `at` only through the span of the other parameter holding
/// it, and on the net only through its values, which an `Arc` the memo holds keeps, so a
/// hit is what [`knot_line_turns`] gives now. A definition asks it at every evaluation
/// ([`foot_pieces`]), with the same few lines and spans.
#[must_use]
pub fn knot_line_turns_memo(k: &Kernel, n: &Arc<Nurbs>, c: usize, kn: f64, at: f64) -> bool {
    let (ov, q, ocount) = if c == 0 {
        (&n.v, n.q, n.nv)
    } else {
        (&n.u, n.p, n.nu)
    };
    let key = (c, kn.to_bits(), span(ov, q, ocount, at));
    if let Some(&(_, _, hit)) = k
        .station_nurbs
        .borrow()
        .turns
        .iter()
        .find(|(m, mk, _)| Arc::ptr_eq(m, n) && *mk == key)
    {
        return hit;
    }
    let turns = knot_line_turns(n, c, kn, at);
    let mut memo = k.station_nurbs.borrow_mut();
    let slot = memo.turns_next;
    memo.turns_next = (slot + 1) % TURNS_MEMO;
    let entry = (Arc::clone(n), key, turns);
    if let Some(e) = memo.turns.get_mut(slot) {
        *e = entry;
    } else {
        memo.turns.push(entry);
    }
    turns
}

impl NurbsMemo {
    /// [`Nurbs::of`] `s`, from `k`'s memo where it read `s`'s NURB before.
    ///
    /// # Errors
    ///
    /// Those of [`Nurbs::of`].
    pub fn of(k: &Kernel, s: &BSplineSurface) -> Result<Arc<Nurbs>> {
        let slot = &s.nurb;
        if let Some(hit) = k
            .station_nurbs
            .borrow()
            .kept
            .iter()
            .find(|(cell, _)| slot.is_cell(cell))
            .map(|(_, n)| Arc::clone(n))
        {
            return Ok(hit);
        }
        let n = Arc::new(Nurbs::of(s)?);
        // (only a NURB that is there: an empty cell can still be filled)
        if slot.is_some() {
            let mut memo = k.station_nurbs.borrow_mut();
            let at = memo.next;
            memo.next = (at + 1) % NURBS_MEMO;
            let entry = (slot.cell(), Arc::clone(&n));
            if let Some(e) = memo.kept.get_mut(at) {
                *e = entry;
            } else {
                memo.kept.push(entry);
            }
        }
        Ok(n)
    }
}

/// The full knot vector of unique knots with multiplicities (`GetKnotsPointers`' storage).
fn full_knots(knots: &[f64], mult: &[usize]) -> Vec<f64> {
    let mut u = Vec::new();
    for (&k, &m) in knots.iter().zip(mult) {
        for _ in 0..m {
            u.push(k);
        }
    }
    u
}

impl Nurbs {
    /// `sm_NurbsOf`: the data of a B-spline surface.
    ///
    /// # Errors
    ///
    /// `SM_ERR` when the surface has no NURB, its degrees, knots and net do not agree, or a
    /// weight is not positive.
    pub fn of(s: &BSplineSurface) -> Result<Self> {
        let (ku, mu) = s.knots(SurfParamType::U, None)?;
        let (kv, mv) = s.knots(SurfParamType::V, None)?;
        let (lnu, lnv, cps) = s.control_points()?;
        let p = s.degree(SurfParamType::U);
        let q = s.degree(SurfParamType::V);
        let u = full_knots(&ku, &mu);
        let v = full_knots(&kv, &mv);
        // "SmGnSectionFSG: a face's NURBS data do not agree"
        if p < 1 || q < 1 {
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionUnsupported(SectionLimit::DegreeBelowOne),
            ));
        }
        if u.len() != lnu + p + 1 || v.len() != lnv + q + 1 {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "a face's knots do not number its control points plus its order: a \
                          B-spline surface the kernel holds keeps the two consistent",
                },
            ));
        }
        if cps.len() != lnu * lnv {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "a face's control net is not its rows by its columns: a B-spline \
                          surface the kernel holds keeps its net that size",
                },
            ));
        }
        let mut pw = Vec::new();
        for c in &cps {
            let rational = c.w != NOW;
            let w = if rational { c.w } else { 1.0 };
            pw.extend_from_slice(&[c.x, c.y, c.z, w]);
            let positive = w > 0.0;
            if !positive {
                // "SmGnSectionFSG: a face's weights are not positive"
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::SectionUnsupported(SectionLimit::FaceWeightNotPositive),
                ));
            }
        }
        Ok(Self {
            p,
            q,
            nu: lnu,
            nv: lnv,
            u,
            v,
            pw,
        })
    }

    fn pw_at(&self, i: usize) -> f64 {
        self.pw.get(i).copied().unwrap_or(f64::NAN)
    }
}

/// `sm_SidedSpan` (3bc54a4): [`span`], except at a knot line (within `1e-9 (1 + |x|)` of
/// it), where `side` -1 takes the piece before it and +1 the piece after it; 0 the span
/// [`span`] finds.
#[must_use]
pub fn sided_span(u: &[f64], p: usize, n: usize, x: f64, side: i32) -> usize {
    let mut k = span(u, p, n, x);
    let tol = 1.0e-9 * (1.0 + x.abs());
    let at = |i: usize| knot(u, i as isize);
    if side < 0 && (x - at(k)).abs() <= tol {
        while k > p && at(k - 1).partial_cmp(&at(k)) != Some(core::cmp::Ordering::Less) {
            k -= 1;
        }
        if k > p {
            k -= 1;
        }
    } else if side > 0 && k + 1 < n && (x - at(k + 1)).abs() <= tol {
        k += 1;
        while k + 1 < n && at(k).partial_cmp(&at(k + 1)) != Some(core::cmp::Ordering::Less) {
            k += 1;
        }
    }
    k
}

/// `sm_DersBasis`: the non-zero basis functions `N_{k-p..k}` and their derivatives up to
/// `d` at `x` in span `k`, `ders[d][j]` (the NURBS book's A2.3, its knot differences taken
/// from the knots directly, in `T`: for an interval `T` every result holds the exact one).
#[must_use]
pub fn ders_basis<T: GnScalar>(u: &[f64], k: usize, p: usize, x: T, d: usize) -> Vec<Vec<T>> {
    let ders = ders_basis_flat(u, k, p, x, d);
    (0..=d as isize)
        .map(|i| (0..=p as isize).map(|j| ders.at(i, j)).collect())
        .collect()
}

/// Evaluate a homogeneous partial using the derivative control net instead of
/// summing large products of basis derivatives and nearly equal control points.
/// The local derivative net is on the *same* selected polynomial piece even
/// when the parameter extrapolates across its boundary.
#[allow(clippy::too_many_arguments)]
fn homogeneous_partial<T: GnScalar>(
    n: &Nurbs,
    ku: usize,
    kv: usize,
    u: T,
    v: T,
    a: usize,
    b: usize,
    bu: &mut [T],
    bv: &mut [T],
    net: &mut [[T; 4]],
) -> [T; 4] {
    let zero = T::of(0.0);
    if a > n.p || b > n.q {
        return [zero; 4];
    }
    let stride = n.q + 1;
    let (Some(iu), Some(iv)) = (ku.checked_sub(n.p), kv.checked_sub(n.q)) else {
        return [T::of(f64::NAN); 4];
    };
    for i in 0..=n.p {
        let u_base = (iu + i) * n.nv;
        for j in 0..=n.q {
            let li = 4 * (u_base + iv + j);
            if let Some(slot) = net.get_mut(i * stride + j) {
                *slot = core::array::from_fn(|c| T::of(n.pw_at(li + c)));
            }
        }
    }

    // After r differences the knot vector is trimmed r knots at each end.
    // Derivative control point i uses U[i+p+1]-U[i+r] in the original
    // vector, and p-r+1 as the multiplier. Each denominator contains the
    // selected span. Form the difference of the knots in T (#2559).
    let diff_u = |net: &mut [[T; 4]], jmax: usize| {
        for r in 1..=a {
            for i in 0..=(n.p - r) {
                let lo = knot(&n.u, (iu + i + r) as isize);
                let hi = knot(&n.u, (iu + i + n.p + 1) as isize);
                let scale = T::of((n.p - r + 1) as f64) / (T::of(hi) - T::of(lo));
                for j in 0..=jmax {
                    let cur = i * stride + j;
                    if let Some([x1, y1, z1, w1]) = net.get(cur + stride).copied() {
                        if let Some(slot) = net.get_mut(cur) {
                            let [x0, y0, z0, w0] = *slot;
                            *slot = [
                                (x1 - x0) * scale,
                                (y1 - y0) * scale,
                                (z1 - z0) * scale,
                                (w1 - w0) * scale,
                            ];
                        }
                    }
                }
            }
        }
    };
    let diff_v = |net: &mut [[T; 4]], imax: usize| {
        for r in 1..=b {
            for j in 0..=(n.q - r) {
                let lo = knot(&n.v, (iv + j + r) as isize);
                let hi = knot(&n.v, (iv + j + n.q + 1) as isize);
                let scale = T::of((n.q - r + 1) as f64) / (T::of(hi) - T::of(lo));
                for i in 0..=imax {
                    let cur = i * stride + j;
                    if let Some([x1, y1, z1, w1]) = net.get(cur + 1).copied() {
                        if let Some(slot) = net.get_mut(cur) {
                            let [x0, y0, z0, w0] = *slot;
                            *slot = [
                                (x1 - x0) * scale,
                                (y1 - y0) * scale,
                                (z1 - z0) * scale,
                                (w1 - w0) * scale,
                            ];
                        }
                    }
                }
            }
        }
    };
    let width_u = knot(&n.u, (ku + 1) as isize) - knot(&n.u, ku as isize);
    let width_v = knot(&n.v, (kv + 1) as isize) - knot(&n.v, kv as isize);
    // Difference the shorter span first, before differentiation in the other
    // direction can magnify roundoff. Mixed derivatives commute in exact arithmetic.
    if width_v < width_u {
        diff_v(net, n.p);
        diff_u(net, n.q - b);
    } else {
        diff_u(net, n.q);
        diff_v(net, n.p - a);
    }

    // On the derivative knot vector the span is k-r. Evaluating the reduced
    // degree at k in the original vector is equivalent (the knot indices
    // are shifted together); this also preserves the pinned continuation.
    let pu = n.p - a;
    let pv = n.q - b;
    let (Some(bu_slice), Some(bv_slice)) = (bu.get_mut(..=pu), bv.get_mut(..=pv)) else {
        return [T::of(f64::NAN); 4];
    };
    ders_basis_into(&n.u, ku, pu, u, 0, bu_slice);
    ders_basis_into(&n.v, kv, pv, v, 0, bv_slice);
    let mut h = [zero; 4];
    for (i, &bi) in bu_slice.iter().enumerate() {
        for (j, &bj) in bv_slice.iter().enumerate() {
            let c = bi * bj;
            let Some(point) = net.get(i * stride + j) else {
                return [T::of(f64::NAN); 4];
            };
            for (hc, &pc) in h.iter_mut().zip(point) {
                *hc = *hc + c * pc;
            }
        }
    }
    h
}

/// Shared body of [`nurbs_partials`] operating on caller-supplied scratch slices (`nu` of
/// length `>= p + 1`, `nv` `>= q + 1`, `net` `>= (p + 1) * (q + 1)` when `lk > 0`, and
/// `ax`/`ay`/`az`/`w` `>= (lk + 1)^2` when `lk > 0`).
#[allow(clippy::too_many_arguments)]
fn nurbs_partials_with_scratch<T: GnScalar>(
    n: &Nurbs,
    ku: usize,
    kv: usize,
    u: T,
    v: T,
    lk: usize,
    nu: &mut [T],
    nv: &mut [T],
    net: &mut [[T; 4]],
    ax: &mut [T],
    ay: &mut [T],
    az: &mut [T],
    w: &mut [T],
) -> Partials<T> {
    let zero = T::of(0.0);
    let mut out = Partials::with_order(lk);
    let at = |s: &[T], idx: usize| s.get(idx).copied().unwrap_or(zero);
    let set = |s: &mut [T], idx: usize, val: T| {
        if let Some(slot) = s.get_mut(idx) {
            *slot = val;
        }
    };
    if lk == 0 {
        if let (Some(iu), Some(iv)) = (ku.checked_sub(n.p), kv.checked_sub(n.q)) {
            ders_basis_into(&n.u, ku, n.p, u, 0, nu);
            ders_basis_into(&n.v, kv, n.q, v, 0, nv);
            let (mut sx, mut sy, mut sz, mut sw) = (zero, zero, zero, zero);
            for i in 0..=n.p {
                let nui = at(nu, i);
                let u_base = (iu + i) * n.nv;
                for j in 0..=n.q {
                    let li = 4 * (u_base + iv + j);
                    let c = nui * at(nv, j);
                    sx = sx + c * T::of(n.pw_at(li));
                    sy = sy + c * T::of(n.pw_at(li + 1));
                    sz = sz + c * T::of(n.pw_at(li + 2));
                    sw = sw + c * T::of(n.pw_at(li + 3));
                }
            }
            out.set(
                0,
                0,
                V3 {
                    x: sx / sw,
                    y: sy / sw,
                    z: sz / sw,
                },
            );
        } else {
            let nan = T::of(f64::NAN);
            out.set(
                0,
                0,
                V3 {
                    x: nan,
                    y: nan,
                    z: nan,
                },
            );
        }
        return out;
    }
    // Homogeneous derivatives are formed from differences of adjacent control
    // points before multiplication by inverse knot widths. On a short extension
    // span, the direct derivative-basis sum loses these small differences (#35734).
    let m_stride = lk + 1;
    for a in 0..=lk {
        let m_row = a * m_stride;
        for b in 0..=(lk - a) {
            let [sx, sy, sz, sw] = homogeneous_partial(n, ku, kv, u, v, a, b, nu, nv, net);
            let idx = m_row + b;
            set(ax, idx, sx);
            set(ay, idx, sy);
            set(az, idx, sz);
            set(w, idx, sw);
        }
    }
    let w00 = at(w, 0);
    for a in 0..=lk {
        let m_row = a * m_stride;
        for b in 0..=(lk - a) {
            let idx = m_row + b;
            let mut v3 = V3 {
                x: at(ax, idx),
                y: at(ay, idx),
                z: at(az, idx),
            };
            let mut cka = 1.0_f64;
            for i in 0..=a {
                if i > 0 {
                    cka = cka * (a - i + 1) as f64 / i as f64;
                }
                let mut cbj = 1.0_f64;
                for j in 0..=b {
                    if j > 0 {
                        cbj = cbj * (b - j + 1) as f64 / j as f64;
                    }
                    if i == 0 && j == 0 {
                        continue;
                    }
                    let c = T::of(cka * cbj) * at(w, i * m_stride + j);
                    let pij = out.at(a - i, b - j);
                    v3.x = v3.x - c * pij.x;
                    v3.y = v3.y - c * pij.y;
                    v3.z = v3.z - c * pij.z;
                }
            }
            out.set(
                a,
                b,
                V3 {
                    x: v3.x / w00,
                    y: v3.y / w00,
                    z: v3.z / w00,
                },
            );
        }
    }
    out
}

/// `sm_NurbsPartials`: the partials `P[a][b]`, `a + b <= lk`, of the NURBS at `(u, v)` in
/// the spans `(ku, kv)` (the NURBS book's A4.4).
#[must_use]
pub fn nurbs_partials<T: GnScalar>(
    n: &Nurbs,
    ku: usize,
    kv: usize,
    u: T,
    v: T,
    lk: usize,
) -> Partials<T> {
    let zero = T::of(0.0);
    if lk == 0 && n.p <= 3 && n.q <= 3 {
        let mut nu = [zero; 4];
        let mut nv = [zero; 4];
        return nurbs_partials_with_scratch(
            n,
            ku,
            kv,
            u,
            v,
            lk,
            &mut nu,
            &mut nv,
            &mut [],
            &mut [],
            &mut [],
            &mut [],
            &mut [],
        );
    }
    if lk <= 3 && n.p <= 3 && n.q <= 3 {
        const DIM: usize = 4;
        let mut nu = [zero; DIM];
        let mut nv = [zero; DIM];
        let mut net = [[zero; 4]; DIM * DIM];
        let mut ax = [zero; DIM * DIM];
        let mut ay = [zero; DIM * DIM];
        let mut az = [zero; DIM * DIM];
        let mut w = [zero; DIM * DIM];
        return nurbs_partials_with_scratch(
            n, ku, kv, u, v, lk, &mut nu, &mut nv, &mut net, &mut ax, &mut ay, &mut az, &mut w,
        );
    }
    if lk <= MAX_STACK_DEG && n.p <= MAX_STACK_DEG && n.q <= MAX_STACK_DEG {
        const DIM: usize = MAX_STACK_DEG + 1;
        let mut nu = [zero; DIM];
        let mut nv = [zero; DIM];
        let mut net = [[zero; 4]; DIM * DIM];
        let mut ax = [zero; DIM * DIM];
        let mut ay = [zero; DIM * DIM];
        let mut az = [zero; DIM * DIM];
        let mut w = [zero; DIM * DIM];
        return nurbs_partials_with_scratch(
            n, ku, kv, u, v, lk, &mut nu, &mut nv, &mut net, &mut ax, &mut ay, &mut az, &mut w,
        );
    }
    let m_len = if lk == 0 { 0 } else { (lk + 1) * (lk + 1) };
    let net_len = if lk == 0 { 0 } else { (n.p + 1) * (n.q + 1) };
    let mut nu = vec![zero; n.p + 1];
    let mut nv = vec![zero; n.q + 1];
    let mut net = vec![[zero; 4]; net_len];
    let mut ax = vec![zero; m_len];
    let mut ay = vec![zero; m_len];
    let mut az = vec![zero; m_len];
    let mut w = vec![zero; m_len];
    nurbs_partials_with_scratch(
        n, ku, kv, u, v, lk, &mut nu, &mut nv, &mut net, &mut ax, &mut ay, &mut az, &mut w,
    )
}

/// The `SmBSplineSurface` a surface is (an analytic surface is one: a plane, a cone or
/// cylinder, a sphere, a torus, a surface of revolution or of extrusion), with its NURB;
/// `None` for any other kind (`IsKindOf(SmBSplineSurface_TYPE)` false).
///
/// # Errors
///
/// Those of making the NURB.
pub fn as_b_spline<'a>(k: &Kernel, s: &'a Surface) -> Result<Option<Cow<'a, BSplineSurface>>> {
    Ok(match s.kind_with_nurb(k)? {
        SurfaceKind::BSpline(b) => Some(Cow::Borrowed(b)),
        SurfaceKind::ProceduralBlend(pb) => {
            let b = pb.net();
            Some(Cow::Borrowed(b))
        }
        SurfaceKind::BallPatch(bp) => {
            let b = bp.net();
            Some(Cow::Borrowed(b))
        }
        SurfaceKind::Plane(p) => Some(p.base_with_nurb()?),
        SurfaceKind::Cone(c) => Some(Cow::Borrowed(c.rev().base())),
        SurfaceKind::SurfOfRevolution(r) => Some(Cow::Borrowed(r.base())),
        SurfaceKind::Sphere(sp) => Some(Cow::Borrowed(sp.base().base())),
        SurfaceKind::Torus(t) => Some(Cow::Borrowed(t.base().base())),
        SurfaceKind::SurfOfExtrusion(e) => Some(e.base_with_nurb(k)?),
        SurfaceKind::CurveBounded(_)
        | SurfaceKind::Step(_)
        | SurfaceKind::OffsetSurface(_)
        | SurfaceKind::SrfInVolume(_) => None,
    })
}

/// The station solve's stopping step: Newton stops once its last step in every foot
/// parameter x is at most `STATION_STEP (1 + |x|)` (with the residual within the
/// tolerance). Converging quadratically, the root is then within that step of the
/// computed feet, which bounds the stations' error ([`super::recertify::precision_floor`]).
pub const STATION_STEP: f64 = 1.0e-12;

/// The station solve's other stop (#25627): a step that moves each foot, to first order, by no
/// more than `STATION_ROUNDING_ULPS` units in the last place of the feet's coordinates
/// (`STATION_ROUNDING_ULPS * EPSILON * max(1, |P|)`, with the residual within the tolerance).
/// The feet are computed from their surfaces' points, each known only to the rounding of
/// its coordinates: far from the origin that rounding moves the computed feet, and so the
/// Newton step, by more than [`STATION_STEP`] of their parameters, and the solve could not
/// stop although the residual was at its rounding (a round 10000 from the origin: steps of
/// 1.2e-12 of the parameters, residual 8.1e-13, its tolerance 1e-5). Near the origin this
/// floor is far below [`STATION_STEP`]'s in space, which stops first, as before. The feet's
/// error it leaves is bounded in [`super::recertify::precision_floor`].
pub const STATION_ROUNDING_ULPS: f64 = 64.0;

/// How far, to first order, a step `du`, `dv` of its parameters moves the foot whose partials
/// are `p`, and how far that foot lies from the origin.
fn foot_move(p: &Partials<f64>, du: f64, dv: f64) -> (f64, f64) {
    let (at, pu, pv) = (p.at(0, 0), p.at(1, 0), p.at(0, 1));
    let (x, y, z) = (
        pu.x * du + pv.x * dv,
        pu.y * du + pv.y * dv,
        pu.z * du + pv.z * dv,
    );
    (
        (x * x + y * y + z * z).sqrt(),
        (at.x * at.x + at.y * at.y + at.z * at.z).sqrt(),
    )
}

/// `sm_SurfacePartials`: the partials of a face's surface at `uv` up to total order `lk`:
/// a NURBS (every analytic surface is one, evaluated in its net's parameters) by its net,
/// continued past its knots; any other surface, and a blend by its definition (whose net
/// is only its approximation, 014f66f), by its own evaluator, a definition as S whatever
/// [`NetScope`] the caller is in (#2510).
///
/// # Errors
///
/// `SM_ERR` for `lk > MAX_K`; those of [`Nurbs::of`] and the surface's evaluator.
pub fn surface_partials(k: &Kernel, s: &Surface, uv: Point2, lk: usize) -> Result<Partials<f64>> {
    surface_partials_sided(k, s, uv, lk, [0, 0])
}

/// [`surface_partials`] with its `lSideU`, `lSideV` (3bc54a4): at a NURBS face's knot
/// line, -1 the piece before it, +1 the piece after it ([`sided_span`]).
///
/// # Errors
///
/// As [`surface_partials`].
pub fn surface_partials_sided(
    k: &Kernel,
    s: &Surface,
    uv: Point2,
    lk: usize,
    sides: [i32; 2],
) -> Result<Partials<f64>> {
    surface_partials_pinned(k, s, uv, uv, lk, sides)
}

/// [`surface_partials_sided`] with the pieces a side names chosen at `pin`, not at `uv`
/// (not the fork's): a sided station solve keeps, for every iterate, the pieces its sides
/// name at its seed, which its callers place on the knot line. Chosen at each iterate,
/// an iterate as far from the line as the margin of [`sided_span`] took the other piece,
/// and Newton cycled between the two (feet 2e-9 off the old boundary of a face's
/// extension, which is only G1 there: the station failed). A coordinate without a side
/// takes the span of `uv`, as [`surface_partials_sided`].
///
/// # Errors
///
/// As [`surface_partials`].
pub fn surface_partials_pinned(
    k: &Kernel,
    s: &Surface,
    uv: Point2,
    pin: Point2,
    lk: usize,
    sides: [i32; 2],
) -> Result<Partials<f64>> {
    if lk > MAX_K {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionUnsupported(SectionLimit::OrderPastSeries {
                order: lk,
                most: MAX_K,
            }),
        ));
    }
    let definition = matches!(s.kind(), SurfaceKind::ProceduralBlend(_));
    let bs = if definition { None } else { as_b_spline(k, s)? };
    if let Some(bs) = bs {
        let n = NurbsMemo::of(k, &bs)?;
        let at = |x: f64, p: f64, side: i32| if side == 0 { x } else { p };
        let ku = sided_span(&n.u, n.p, n.nu, at(uv.x, pin.x, sides[0]), sides[0]);
        let kv = sided_span(&n.v, n.q, n.nv, at(uv.y, pin.y, sides[1]), sides[1]);
        return Ok(nurbs_partials(&n, ku, kv, uv.x, uv.y, lk));
    }
    // Evaluate(crUV, lK, lK, lSideU >= 0, lSideV >= 0, TRUE, sD, FALSE): a side, the upper
    // interval of a parameter (FromLeft TRUE) or the lower one (c5b6bb7)
    let side_of = |q: i32| if q < 0 { Side::Right } else { Side::Left };
    let flags = EvaluateFlags {
        u_side: side_of(sides[0]),
        v_side: side_of(sides[1]),
        only_upper_half: true,
        non_zero_tangents: false,
    };
    // a station is its definition's, exact to rounding inside any caller's scope: a face
    // that is a definition is solved on S, never its net (#2510)
    let d = {
        let _exact = NetScope::exact(k);
        s.evaluate(k, uv, lk, lk, flags)?
    };
    let mut out = Partials::with_order(lk);
    for a in 0..=lk {
        for b in 0..=(lk - a) {
            let v = d.get(a).and_then(|r| r.get(b)).copied().ok_or_else(|| {
                SolidError::blend(
                    OP,
                    BlendFailure::Defect {
                        why: "the surface's evaluation returned fewer partials than asked: it \
                              returns every partial up to the orders asked",
                    },
                )
            })?;
            out.set(a, b, V3::from_vec3(v));
        }
    }
    Ok(out)
}

/// `sm_GnSystem`: the blend's system at a station: the two faces' partials at the feet, the
/// leader's point and unit tangent as series in sigma, the offsets `r_i` and the sides
/// `s_i`. `hold`: the offsets held at `tau = 1` (no eps in them).
#[derive(Clone, Debug)]
pub struct GnSystem<'a, T: GnScalar> {
    /// The faces' partials at the feet.
    pub p: [&'a Partials<T>; 2],
    /// The leader's point.
    pub leader: VSer<T>,
    /// The leader's unit tangent.
    pub tangent: VSer<T>,
    /// The offsets.
    pub r: [f64; 2],
    /// The sides.
    pub side: [f64; 2],
    /// The offsets held at `tau = 1`.
    pub hold: bool,
    /// `pR`: a ball whose radius varies, `r(s)` as a series in sigma (`r` unused), or
    /// none (014f66f).
    pub law: Option<&'a Ser<T>>,
    /// How the ball closes on the two faces, where not by offsets of fixed lengths.
    pub rule: Option<StationRule>,
}

/// The Taylor coefficients `W[a][b]` (`a + b <= deg`) of a face's offset point
/// `W(u, v) = S(u, v) + d0 N(u, v)` about the point its partials `pf` were taken at (or
/// over the box they enclose): `W(u0 + du, v0 + dv) = sum W[a][b] du^a dv^b`, `N` the unit
/// normal `S_u x S_v / |S_u x S_v|`. Not the fork's (#16652): the offset taken as one
/// expansion, so an enclosure keeps the cancellation between `S` and `d0 N`, where the
/// sum of their two expansions loses it (each enclosed apart, a coefficient's width is
/// `|S_ab| + |d0 N_ab|` where the true value is their difference: near the face's focal
/// distance, a cylinder of radius R offset by `d0 = -r` near R, every order's width came
/// out `(R + r) / (R - r)` times too wide).
///
/// The algebra, all in `T` (each operation rounded outward for an enclosure):
/// `t[a][b] = P[a][b] / (a! b!)` (the face's own Taylor coefficients, `1 / (a! b!)`
/// rounded in T as [`gn_evaluate`] takes it), `S_u`'s and `S_v`'s coefficients
/// `(a + 1) t[a + 1][b]` and `(b + 1) t[a][b + 1]`, their cross product `n` and `h = n . n`
/// by Cauchy products, and `g = h^(-1/2)` by the recurrence of its homogeneous parts from
/// `h Dg = -g Dh / 2` (`D = du d/du + dv d/dv`, the degree operator):
/// `g_m = -(1 / (m h_0)) sum_{j < m} ((m + j) / 2) h_(m-j) g_j`, `g_0 = 1 / sqrt(h_0)`;
/// then `N = n g` and `W = t + d0 N`. Each coefficient depends only on lower ones, so
/// `W[a][b]` is the same whatever `deg` it is computed to. The partials are read to total
/// order `deg + 1`.
///
/// # Errors
///
/// `SM_ERR` where the normal vanishes (`h_0` not positive), as [`Ser::inv_sqrt`].
pub fn offset_taylor<T: GnScalar>(pf: &Partials<T>, d0: T, deg: usize) -> Result<Vec<V3<T>>> {
    let zero = T::of(0.0);
    let vz = V3 {
        x: zero,
        y: zero,
        z: zero,
    };
    let k1 = deg + 1;
    let w = k1 + 1;
    let idx = |a: usize, b: usize| a * w + b;
    let get = |v: &[V3<T>], a: usize, b: usize| v.get(idx(a, b)).copied().unwrap_or(vz);
    let gets = |v: &[T], a: usize, b: usize| v.get(idx(a, b)).copied().unwrap_or(zero);
    // the face's Taylor coefficients to total degree deg + 1
    let mut t = vec![vz; w * w];
    let mut fa = 1.0_f64;
    for a in 0..=k1 {
        if a > 0 {
            fa *= a as f64;
        }
        let mut fb = 1.0_f64;
        for b in 0..=(k1 - a) {
            if b > 0 {
                fb *= b as f64;
            }
            let sf = T::of(1.0) / T::of(fa * fb);
            let p = pf.at(a, b);
            if let Some(x) = t.get_mut(idx(a, b)) {
                *x = V3 {
                    x: p.x * sf,
                    y: p.y * sf,
                    z: p.z * sf,
                };
            }
        }
    }
    // S_u's and S_v's, to total degree deg
    let mut su = vec![vz; w * w];
    let mut sv = vec![vz; w * w];
    for a in 0..=deg {
        for b in 0..=(deg - a) {
            let (cu, cv) = (T::of((a + 1) as f64), T::of((b + 1) as f64));
            let (tu, tv) = (get(&t, a + 1, b), get(&t, a, b + 1));
            if let (Some(x), Some(y)) = (su.get_mut(idx(a, b)), sv.get_mut(idx(a, b))) {
                *x = V3 {
                    x: tu.x * cu,
                    y: tu.y * cu,
                    z: tu.z * cu,
                };
                *y = V3 {
                    x: tv.x * cv,
                    y: tv.y * cv,
                    z: tv.z * cv,
                };
            }
        }
    }
    // n = S_u x S_v and h = n . n
    let mut n = vec![vz; w * w];
    let mut h = vec![zero; w * w];
    for a in 0..=deg {
        for b in 0..=(deg - a) {
            let mut c = vz;
            for i in 0..=a {
                for j in 0..=b {
                    let (p, q) = (get(&su, i, j), get(&sv, a - i, b - j));
                    c.x = c.x + (p.y * q.z - p.z * q.y);
                    c.y = c.y + (p.z * q.x - p.x * q.z);
                    c.z = c.z + (p.x * q.y - p.y * q.x);
                }
            }
            if let Some(x) = n.get_mut(idx(a, b)) {
                *x = c;
            }
        }
    }
    for a in 0..=deg {
        for b in 0..=(deg - a) {
            let mut c = zero;
            for i in 0..=a {
                for j in 0..=b {
                    let (p, q) = (get(&n, i, j), get(&n, a - i, b - j));
                    c = c + (p.x * q.x + p.y * q.y + p.z * q.z);
                }
            }
            if let Some(x) = h.get_mut(idx(a, b)) {
                *x = c;
            }
        }
    }
    // g = h^(-1/2), degree by degree
    let h0 = gets(&h, 0, 0);
    // 1 / sqrt(h0), refused where the normal vanishes, as the series' own inverse root
    let g0 = inv_sqrt_scalar(h0)?;
    let mut g = vec![zero; w * w];
    if let Some(x) = g.get_mut(idx(0, 0)) {
        *x = g0;
    }
    for m in 1..=deg {
        let scale = T::of(-1.0) / (T::of(m as f64) * h0);
        for a in 0..=m {
            let b = m - a;
            let mut c = zero;
            // g_j's coefficients (p, q), p + q = j < m, times h's at (a - p, b - q)
            for p in 0..=a {
                for q in 0..=b {
                    let j = p + q;
                    if j >= m {
                        continue;
                    }
                    let f = T::of(0.5 * (m + j) as f64);
                    c = c + f * gets(&h, a - p, b - q) * gets(&g, p, q);
                }
            }
            if let Some(x) = g.get_mut(idx(a, b)) {
                *x = scale * c;
            }
        }
    }
    // W = t + d0 n g
    let mut out = vec![vz; (deg + 1) * (deg + 1)];
    for a in 0..=deg {
        for b in 0..=(deg - a) {
            let mut c = vz;
            for i in 0..=a {
                for j in 0..=b {
                    let (p, q) = (get(&n, i, j), gets(&g, a - i, b - j));
                    c.x = c.x + p.x * q;
                    c.y = c.y + p.y * q;
                    c.z = c.z + p.z * q;
                }
            }
            let ta = get(&t, a, b);
            if let Some(x) = out.get_mut(a * (deg + 1) + b) {
                *x = V3 {
                    x: ta.x + d0 * c.x,
                    y: ta.y + d0 * c.y,
                    z: ta.z + d0 * c.z,
                };
            }
        }
    }
    Ok(out)
}

/// How far towards a face's focal distance [`offset_near_focal`] lets an offset reach and
/// still take it as the sum of the expansions of `S` and `d0 N`: a quarter of the way,
/// `d0 k <= 1/4` for both principal curvatures `k`. Measured on a cylinder's rim
/// chamfered by c (radius 10, `d0 k = c / 10`), the joint expansion certifies with the same
/// work at 0.1 and 0.3 (5275 and 5183 cancel-token polls against the sum's 5275 and 5219),
/// in 1.5 times the time, and with less from 0.5 on (5490 against 6338, half the time);
/// a round of 1 on a round of 3 (`d0 k = 1/3`) takes 34 spans with it, 37 without.
const FOCAL_REACH: f64 = 0.25;

/// Whether an enclosure takes a face's offset point `S + d0 N` as one expansion
/// ([`offset_taylor`], #16652) rather than as the sum of the expansions of `S` and `d0 N`
/// (#19306). The two are the same algebra, each an enclosure; the joint one costs more (its
/// own coefficients at every evaluation, and one more series composed with the feet) and
/// is only tighter where the sum loses a cancellation. The offset's first partials are
/// `W_u = (I - d0 W) S_u`, `W` the shape operator, whose eigenvalues `1 - d0 k_i` (`k_i`
/// the principal curvatures along N) vanish at a focal distance; the sum's widths grow as
/// `|S_u| + |d0 N_u|`, at most `(1 + d0 k) / (1 - d0 k)` times the joint ones' where
/// `0 <= d0 k < 1`, and no wider where `d0 k <= 0` (the offset away from the centre of
/// curvature). So the sum is kept where `d0 k_i <= FOCAL_REACH` (a ratio of at most 5/3)
/// is proved for both curvatures at every point the partials `pf` enclose, as
/// `I - (d0 / FOCAL_REACH) W` positive definite:
/// `A = t X [[E, F], [F, G]] - d0 [[l, m], [m, n]]` (`t = FOCAL_REACH`,
/// `X = |S_u x S_v|`, `l = S_uu . (S_u x S_v)`, ...) with `A_11` and `det A` proved
/// positive in `T` (`det A = t^2 X^4 - t d0 X H + d0^2 K`, the form whose sign is the
/// offset's regularity in `offset::construction::sheets`, there with `t = 1`). Not proved
/// (near a focal distance, a box too wide to tell, a NaN), the joint expansion is taken.
/// The test reads the partials to order 2: a caller that has fewer (0 past what it
/// computed) evaluates at degree 0, where the two differ only in their rounding. Always
/// false where `T` takes the sum ([`GnScalar::JOINT_OFFSET`]).
fn offset_near_focal<T: GnScalar>(pf: &Partials<T>, d0: T) -> bool {
    if !T::JOINT_OFFSET {
        return false;
    }
    let dot = |a: V3<T>, b: V3<T>| a.x * b.x + a.y * b.y + a.z * b.z;
    let (su, sv) = (pf.at(1, 0), pf.at(0, 1));
    let n = V3 {
        x: su.y * sv.z - su.z * sv.y,
        y: su.z * sv.x - su.x * sv.z,
        z: su.x * sv.y - su.y * sv.x,
    };
    let tx = T::of(FOCAL_REACH) * dot(n, n).sqrt();
    let a11 = tx * dot(su, su) - d0 * dot(pf.at(2, 0), n);
    let a12 = tx * dot(su, sv) - d0 * dot(pf.at(1, 1), n);
    let a22 = tx * dot(sv, sv) - d0 * dot(pf.at(0, 2), n);
    !(a11.is_positive() && (a11 * a22 - a12 * a12).is_positive())
}

/// The offset's constant term `d0` (its series' at `sigma^0 eps^0`): `r_i s_i`, or the
/// law's radius there times the side.
fn offset_d0<T: GnScalar>(sys: &GnSystem<'_, T>, rf: f64, sidef: f64) -> T {
    match sys.law {
        Some(law) => law.at(0, 0) * T::of(sidef),
        None => T::of(rf * sidef),
    }
}

/// Whether the offset's series has terms past its constant: a law's radius varies with
/// sigma, and with the offsets not held the offset is `tau r_i s_i`, `tau = 1 + eps`.
fn offset_varies<T: GnScalar>(sys: &GnSystem<'_, T>, tr: Trunc) -> bool {
    sys.law.is_some() || (!sys.hold && tr.e() >= 1)
}

/// `W[a][b]` of [`offset_taylor`]'s coefficients computed to degree `deg` (0 past it).
fn offset_at<T: GnScalar>(w: &[V3<T>], deg: usize, a: usize, b: usize) -> V3<T> {
    let zero = T::of(0.0);
    let vz = V3 {
        x: zero,
        y: zero,
        z: zero,
    };
    if a + b > deg {
        return vz;
    }
    w.get(a * (deg + 1) + b).copied().unwrap_or(vz)
}

/// An equal setback d has radius d * (1 + q) / sqrt((1 - q) * (1 + q)), where
/// q is the dot product of the unit normals towards the centre. Both factors must be
/// positive over the station or enclosure. Treating q as a series retains its dependence
/// on the two feet in the Jacobian as well as in the higher coefficients.
///
/// Two setbacks `[d0, d1]` that differ (along faces 0 and 1, T-7073) give each face its own
/// offset: `(d1 + q d0) / sqrt(1 - q^2)` on face 0 and `(d0 + q d1) / sqrt(1 - q^2)` on face 1
/// (the chamfer's offsets at the wedge whose cosine is `-q`), each positive. Equal ones keep
/// the one radius above, both faces' offset.
fn equal_setback_radius<T: GnScalar>(
    normals: &[VSer<T>; 2],
    side: [f64; 2],
    setbacks: [f64; 2],
    tr: Trunc,
) -> Result<[Ser<T>; 2]> {
    let [d0, d1] = setbacks;
    if !(d0.is_finite() && d0 > 0.0 && d1.is_finite() && d1 > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "the chamfer's setback is finite and positive",
        ));
    }
    let [first, second] = normals;
    let [side_first, side_second] = side;
    let q = first
        .dot(second, tr)
        .scale(T::of(side_first * side_second), tr);
    let one = Ser::constant(T::of(1.0));
    let one_plus = one.add(&q, tr);
    let one_minus = one.sub(&q, tr);
    if !(one_plus.at(0, 0).is_positive() && one_minus.at(0, 0).is_positive()) {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
        ));
    }
    let inv_sqrt = one_plus.mul(&one_minus, tr).inv_sqrt(tr)?;
    if d0 == d1 {
        let radius = one_plus.mul(&inv_sqrt, tr).scale(T::of(d0), tr);
        return Ok([radius.clone(), radius]);
    }
    let along = |own: f64, other: f64| -> Result<Ser<T>> {
        let num = Ser::constant(T::of(other)).add(&q.scale(T::of(own), tr), tr);
        if !num.at(0, 0).is_positive() {
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
            ));
        }
        Ok(num.mul(&inv_sqrt, tr))
    };
    Ok([along(d0, d1)?, along(d1, d0)?])
}

/// The two offsets of a chamfer whose distance and angle hold at the current normals
/// ([`HeldAngle`]), as [`equal_setback_radius`] gives two setbacks': on the distance's face
/// `d (s sin a + q cos a) / D`, on the other `d cos a / D`, `D = s cos a - q sin a`,
/// `s = sqrt((1 - q) (1 + q))`. `D` must be positive over the station or enclosure, so the
/// other face's offset is; the distance's face's is signed ([`HeldAngle`]).
fn held_angle_radius<T: GnScalar>(
    normals: &[VSer<T>; 2],
    side: [f64; 2],
    held: HeldAngle,
    tr: Trunc,
) -> Result<[Ser<T>; 2]> {
    let [sin, cos, d] = held_angle_numbers(held)?.map(T::of);
    let [first, second] = normals;
    let [side_first, side_second] = side;
    let q = first
        .dot(second, tr)
        .scale(T::of(side_first * side_second), tr);
    let one = Ser::constant(T::of(1.0));
    let one_plus = one.add(&q, tr);
    let one_minus = one.sub(&q, tr);
    if !(one_plus.at(0, 0).is_positive() && one_minus.at(0, 0).is_positive()) {
        return Err(radius_not_positive());
    }
    let square = one_plus.mul(&one_minus, tr);
    let s = square.mul(&square.inv_sqrt(tr)?, tr);
    let across = s.scale(cos, tr).sub(&q.scale(sin, tr), tr);
    let own = s.scale(sin, tr).add(&q.scale(cos, tr), tr);
    if !across.at(0, 0).is_positive() {
        return Err(radius_not_positive());
    }
    let root = across.inv_sqrt(tr)?;
    let over = root.mul(&root, tr).scale(d, tr);
    let (own, other) = (own.mul(&over, tr), over.scale(cos, tr));
    Ok(if held.second {
        [other, own]
    } else {
        [own, other]
    })
}

/// The sine and cosine of a held chamfer's angle and its distance, all positive.
fn held_angle_numbers(held: HeldAngle) -> Result<[f64; 3]> {
    let (sin, cos) = crate::math::det::sin_cos(held.angle);
    let numbers = [sin, cos, held.distance];
    if numbers.iter().all(|x| x.is_finite() && *x > 0.0) {
        return Ok(numbers);
    }
    Err(SolidError::invalid_input(
        OP,
        "the chamfer's distance is finite and positive and its angle between 0 and a right one",
    ))
}

fn radius_not_positive() -> SolidError {
    SolidError::blend(
        OP,
        BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
    )
}

/// The two offsets of a chamfer whose size holds at the current normals.
fn station_radius<T: GnScalar>(
    normals: &[VSer<T>; 2],
    side: [f64; 2],
    size: StationSize,
    tr: Trunc,
) -> Result<[Ser<T>; 2]> {
    match size {
        StationSize::Setbacks(setbacks) => equal_setback_radius(normals, side, setbacks, tr),
        StationSize::Angle(held) => held_angle_radius(normals, side, held, tr),
    }
}

/// G's four series and the two feet's (`sm_GnEvaluate`'s `rG`, `rF`).
pub type GnValues<T> = ([Ser<T>; 4], [VSer<T>; 2]);

/// [`GnValues`] and V (`sm_GnEvaluate`'s `pV`).
pub type GnValuesV<T> = ([Ser<T>; 4], [VSer<T>; 2], VSer<T>);

/// `sm_GnEvaluate`: G and the feet `F_i` as series, given the feet's parameters as series
/// `x[0..3]` (u1, v1, u2, v2), whose constant terms are the point the partials were taken
/// at.
///
/// # Errors
///
/// `SM_ERR` where a face's normal vanishes at a foot.
pub fn gn_evaluate<T: GnScalar>(
    sys: &GnSystem<'_, T>,
    x: &[Ser<T>; 4],
    tr: Trunc,
) -> Result<GnValues<T>> {
    let (g, f, _) = gn_evaluate_v(sys, x, tr)?;
    Ok((g, f))
}

/// `sm_GnEvaluate` with its `pV`: G, the feet `F_i`, and the point `V(tau)` off face 1
/// (the ball's centre at `tau = 1`), as series.
///
/// # Errors
///
/// `SM_ERR` where a face's normal vanishes at a foot.
pub fn gn_evaluate_v<T: GnScalar>(
    sys: &GnSystem<'_, T>,
    x: &[Ser<T>; 4],
    tr: Trunc,
) -> Result<GnValuesV<T>> {
    let (g, f, v, _) = gn_evaluate_vn(sys, x, tr)?;
    Ok((g, f, v))
}

/// `sm_GnEvaluate` with its `pV` and `pN` (3bc54a4): also the faces' unit normals at the
/// feet, as series.
///
/// # Errors
///
/// `SM_ERR` where a face's normal vanishes at a foot.
#[allow(clippy::type_complexity)]
pub fn gn_evaluate_vn<T: GnScalar>(
    sys: &GnSystem<'_, T>,
    x: &[Ser<T>; 4],
    tr: Trunc,
) -> Result<([Ser<T>; 4], [VSer<T>; 2], VSer<T>, [VSer<T>; 2])> {
    let zero_s = T::of(0.0);
    let zero = V3 {
        x: zero_s,
        y: zero_s,
        z: zero_s,
    };
    let held = sys.rule.and_then(StationRule::station_size);
    let lm = tr.s() + tr.e();
    let top = lm.min(tr.degree());
    let mut v_out = [VSer::constant(zero), VSer::constant(zero)];
    let mut f_out = [VSer::constant(zero), VSer::constant(zero)];
    let mut n_out = [VSer::constant(zero), VSer::constant(zero)];
    let mut du = Ser::constant(zero_s);
    let mut dv = Ser::constant(zero_s);
    let mut mono = Ser::constant(zero_s);
    let mut su = VSer::constant(zero);
    let mut sv = VSer::constant(zero);
    let mut nrm = VSer::constant(zero);
    let mut nn = Ser::constant(zero_s);
    let mut wv = VSer::constant(zero);
    let mut d = Ser::constant(zero_s);
    let mut w = Ser::constant(zero_s);
    let mut pu: Vec<Ser<T>> = Vec::new();
    let mut pv: Vec<Ser<T>> = Vec::new();
    pu.push(Ser::constant(T::of(1.0)));
    pv.push(Ser::constant(T::of(1.0)));
    for _ in 1..=top {
        pu.push(Ser::constant(zero_s));
        pv.push(Ser::constant(zero_s));
    }
    let rows = x.chunks_exact(2).zip(sys.p).zip(sys.r.iter().zip(sys.side));
    for (f, ((xf, pf), (&rf, sidef))) in rows.enumerate() {
        let (Some(xu), Some(xv)) = (xf.first(), xf.get(1)) else {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the station's system has no foot for a face: its feet are taken in \
                          exact pairs",
                },
            ));
        };
        du.copy_trunc_from(xu, tr);
        dv.copy_trunc_from(xv, tr);
        du.set(0, 0, zero_s);
        dv.set(0, 0, zero_s);
        // the offset point's own expansion (enclosures near a focal distance, #16652,
        // #19306): its constant offset d0
        let d0 = offset_d0(sys, rf, sidef);
        let wt = if held.is_none() && offset_near_focal(pf, d0) {
            Some(offset_taylor(pf, d0, top)?)
        } else {
            None
        };
        for a in 1..=top {
            let (Some((lu_slice, pu_slice)), Some((lv_slice, pv_slice))) =
                (pu.split_at_mut_checked(a), pv.split_at_mut_checked(a))
            else {
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::Defect {
                        why: "the face's powers lack an order after preallocating to top",
                    },
                ));
            };
            let (Some(lu), Some(pua), Some(lv), Some(pva)) = (
                lu_slice.last(),
                pu_slice.first_mut(),
                lv_slice.last(),
                pv_slice.first_mut(),
            ) else {
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::Defect {
                        why: "the face's powers lack the previous order: they start with the \
                              0th and each order is preallocated up to top",
                    },
                ));
            };
            lu.mul_valued_into(&du, a - 1, 1, tr, pua);
            lv.mul_valued_into(&dv, a - 1, 1, tr, pva);
        }
        let Some(s) = f_out.get_mut(f) else {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the output feet array lacks face f",
                },
            ));
        };
        if f > 0 {
            su.zero_computed(tr);
            sv.zero_computed(tr);
            if wt.is_some() {
                wv.zero_computed(tr);
            }
        }
        let mut fa = 1.0_f64;
        for (a, pua) in pu.iter().enumerate() {
            if a > 0 {
                fa *= a as f64;
            }
            let mut fb = 1.0_f64;
            for (b, pvb) in pv.iter().enumerate().take(top - a + 1) {
                if b > 0 {
                    fb *= b as f64;
                }
                pua.mul_valued_into(pvb, a, b, tr, &mut mono);
                // a! b! is exact, 1 / (a! b!) is rounded in T (#2559)
                let sf = T::of(1.0) / T::of(fa * fb);
                let cs = [pf.at(a, b), pf.at(a + 1, b), pf.at(a, b + 1)];
                let outs: [&mut VSer<T>; 3] = [s, &mut su, &mut sv];
                for (c, out) in cs.iter().zip(outs) {
                    let cv = [c.x, c.y, c.z];
                    for (o, &cj) in out.a.iter_mut().zip(&cv) {
                        // o + mono (cj sf), each coefficient rounded as `add` of `scale`
                        o.add_scaled_from(&mono, cj * sf, a + b, tr);
                    }
                }
                if let Some(wt) = &wt {
                    let c = offset_at(wt, top, a, b);
                    for (o, &cj) in wv.a.iter_mut().zip(&[c.x, c.y, c.z]) {
                        o.add_scaled_from(&mono, cj, a + b, tr);
                    }
                }
            }
        }
        su.cross_into(&sv, tr, &mut nrm);
        nrm.dot_into(&nrm, tr, &mut nn);
        let inv_len = nn.inv_sqrt(tr)?;
        let Some(no) = n_out.get_mut(f) else {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the output normals array lacks face f",
                },
            ));
        };
        nrm.times_into(&inv_len, tr, no);
        if held.is_some() {
            continue;
        }
        // the offset towards the ball: tau r_i s_i, tau = 1 + eps (r_i a series in sigma
        // for a law)
        for i in 0..=tr.s() {
            d.set(i, 0, zero_s);
            if tr.e() >= 1 {
                d.set(i, 1, zero_s);
            }
        }
        d.set(0, 0, T::of(rf * sidef));
        if let Some(law) = sys.law {
            for i in 0..=tr.s() {
                d.set(i, 0, law.at(i, 0) * T::of(sidef));
            }
        }
        if !sys.hold && tr.e() >= 1 {
            for i in 0..=tr.s() {
                d.set(i, 1, d.at(i, 0));
            }
        }
        let Some(vo) = v_out.get_mut(f) else {
            return Err(SolidError::blend(
                OP,
                BlendFailure::Defect {
                    why: "the output offset array lacks face f",
                },
            ));
        };
        if wt.is_some() {
            if offset_varies(sys, tr) {
                d.set(0, 0, zero_s);
                inv_len.mul_into(&d, tr, &mut w);
                wv.add_times_into(&nrm, &w, tr, vo);
            } else {
                vo.merge_computed(&wv, tr);
            }
        } else {
            inv_len.mul_into(&d, tr, &mut w);
            s.add_times_into(&nrm, &w, tr, vo);
        }
    }
    if let Some(size) = held {
        let radii = station_radius(&n_out, sys.side, size, tr)?;
        let mut tau = Ser::constant(T::of(1.0));
        if !sys.hold && tr.e() >= 1 {
            tau.set(0, 1, T::of(1.0));
        }
        for ((((centre, foot), normal), side), radius) in v_out
            .iter_mut()
            .zip(&f_out)
            .zip(&n_out)
            .zip(sys.side)
            .zip(&radii)
        {
            let offset = radius.mul(&tau, tr);
            offset.scale_into(T::of(side), tr, &mut w);
            foot.add_times_into(normal, &w, tr, centre);
        }
    }
    let [v0, v1] = v_out;
    let diff = v0.sub(&v1, tr);
    let [g0, g1, g2] = match sys.rule.and_then(StationRule::shared_profile) {
        Some(p) => p.close_series(&diff.a, x, tr),
        None => diff.a,
    };
    v0.sub_into(&sys.leader, tr, &mut su);
    let g3 = su.dot(&sys.tangent, tr);
    Ok(([g0, g1, g2, g3], f_out, v0, n_out))
}

/// [`gn_evaluate_vn`]'s values: G, the feet, V and the faces' unit normals.
pub type GnValuesVN<T> = ([Ser<T>; 4], [VSer<T>; 2], VSer<T>, [VSer<T>; 2]);

/// One face's series that [`GnIncremental`] keeps between evaluations.
#[derive(Clone, Debug)]
struct GnFaceSeries<T: GnScalar> {
    /// `du^a`, `dv^a`: index 0 is 1.
    pu: Vec<Ser<T>>,
    pv: Vec<Ser<T>>,
    s: VSer<T>,
    su: VSer<T>,
    sv: VSer<T>,
    nrm: VSer<T>,
    nn: Ser<T>,
    inv: InvSqrtSeries<T>,
    w: Ser<T>,
    v: VSer<T>,
    n: VSer<T>,
    /// The offset point's joint expansion composed with the feet ([`offset_taylor`]).
    wv: VSer<T>,
    /// Its coefficients, to the orders' total degree (none before the first evaluation,
    /// and none where the offset is the sum, [`offset_near_focal`]).
    wt: Option<Vec<V3<T>>>,
    /// Whether the offset is the joint expansion, decided at the first evaluation.
    joint: Option<bool>,
}

impl<T: GnScalar> GnFaceSeries<T> {
    fn new() -> Self {
        let z = Ser::constant(T::of(0.0));
        let vz = VSer {
            a: core::array::from_fn(|_| z.clone()),
        };
        let one = vec![Ser::constant(T::of(1.0))];
        Self {
            pu: one.clone(),
            pv: one,
            s: vz.clone(),
            su: vz.clone(),
            sv: vz.clone(),
            nrm: vz.clone(),
            nn: z.clone(),
            inv: InvSqrtSeries::default(),
            w: z,
            v: vz.clone(),
            n: vz.clone(),
            wv: vz,
            wt: None,
            joint: None,
        }
    }
}

/// Which unit-normal coefficients [`GnIncremental`] should bring up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NeedNormal {
    None,
    SigmaOnly,
    Full,
}

/// [`gn_evaluate_vn`] evaluated incrementally, for a caller that evaluates the same system
/// again and again as it fills in the feet's series (the certificate's Taylor models and
/// interval enclosures solve them order by order): every series [`gn_evaluate_vn`] takes
/// is kept, and an evaluation computes only the coefficients its truncation computes that
/// no earlier one has computed from the same coefficients of x. Each coefficient depends
/// only on x's coefficients at the same or lower powers of both sigma and eps (see
/// [`Trunc`]), so a kept one stays valid until x changes in that quadrant, and the
/// evaluation's operations, their order and so every value are [`gn_evaluate_vn`]'s, bit
/// for bit: the two must change together (a test compares them).
#[derive(Clone, Debug)]
pub struct GnIncremental<'s, 'a, T: GnScalar> {
    sys: &'s GnSystem<'a, T>,
    /// The orders of the kept series (`Trunc::s`, `Trunc::e`), none before the first.
    orders: Option<(usize, usize)>,
    /// The x the kept series were computed from.
    x: [Ser<T>; 4],
    /// The kept coefficients still valid ([`Trunc::bit`]s, the same for every series
    /// except `faces[f].n`).
    valid: u64,
    /// The kept coefficients of `faces[f].n` still valid.
    n_valid: u64,
    faces: [GnFaceSeries<T>; 2],
    g: [Ser<T>; 4],
    /// `V - leader` (its dot product with the tangent reads all its lower coefficients).
    t: VSer<T>,
    /// Reusable scratch series for incremental updates (zero allocations per call).
    du: Ser<T>,
    dv: Ser<T>,
    mono: Ser<T>,
    d: Ser<T>,
    /// The coefficients computed so far (each evaluation adds those of its series' it
    /// computes, counted once per position).
    computed: u64,
}

impl<'s, 'a, T: GnScalar + PartialEq> GnIncremental<'s, 'a, T> {
    /// An evaluator of `sys` with nothing kept.
    #[must_use]
    pub fn new(sys: &'s GnSystem<'a, T>) -> Self {
        let z = Ser::constant(T::of(0.0));
        Self {
            sys,
            orders: None,
            x: core::array::from_fn(|_| z.clone()),
            valid: 0,
            n_valid: 0,
            faces: [GnFaceSeries::new(), GnFaceSeries::new()],
            g: core::array::from_fn(|_| z.clone()),
            t: VSer {
                a: core::array::from_fn(|_| z.clone()),
            },
            du: z.clone(),
            dv: z.clone(),
            mono: z.clone(),
            d: z,
            computed: 0,
        }
    }

    /// The positions `(i, k)` computed so far, summed over the evaluations: the work
    /// counter of the certificate's feet Taylor models. A [`gn_evaluate_vn`] call computes
    /// every position its truncation computes.
    #[must_use]
    pub const fn computed(&self) -> u64 {
        self.computed
    }

    /// [`gn_evaluate_vn`]`(sys, x, tr)`, bit for bit.
    ///
    /// # Errors
    ///
    /// As [`gn_evaluate_vn`].
    pub fn evaluate(&mut self, x: &[Ser<T>; 4], tr: Trunc) -> Result<GnValuesVN<T>> {
        // With equal setbacks the two faces' offsets depend on both normals, and on a shared
        // profile G takes the feet's parameters. The per-face cache below assumes each offset
        // is independent of the other foot and G their difference.
        if self.sys.rule.is_some() {
            self.computed = self
                .computed
                .saturating_add(u64::from(tr.computed_mask().count_ones()));
            return gn_evaluate_vn(self.sys, x, tr);
        }
        if let Err(e) = self.evaluate_core(x, tr, NeedNormal::Full) {
            self.valid = 0;
            self.n_valid = 0;
            self.orders = None;
            return Err(e);
        }
        let mv = |v: &VSer<T>| VSer {
            a: v.a.each_ref().map(|c| c.masked(tr)),
        };
        let [f0, f1] = &self.faces;
        Ok((
            self.g.each_ref().map(|c| c.masked(tr)),
            [mv(&f0.s), mv(&f1.s)],
            mv(&f0.v),
            [mv(&f0.n), mv(&f1.n)],
        ))
    }

    /// Updates `G` up to `tr` in place and returns a borrow of `G` with zero output
    /// allocations (skipping unit normals, which order-by-order solves do not read).
    /// Every coefficient computed by `tr` matches [`gn_evaluate_vn`] bit for bit.
    ///
    /// # Errors
    ///
    /// As [`gn_evaluate_vn`].
    pub fn evaluate_g(&mut self, x: &[Ser<T>; 4], tr: Trunc) -> Result<&[Ser<T>; 4]> {
        if self.sys.rule.is_some() {
            self.computed = self
                .computed
                .saturating_add(u64::from(tr.computed_mask().count_ones()));
            let (g, _, _, _) = gn_evaluate_vn(self.sys, x, tr)?;
            self.g = g;
            return Ok(&self.g);
        }
        if let Err(e) = self.evaluate_core(x, tr, NeedNormal::None) {
            self.valid = 0;
            self.n_valid = 0;
            self.orders = None;
            return Err(e);
        }
        Ok(&self.g)
    }

    /// Completes the incremental evaluation at `tr` (computing unit normals only where
    /// `need_normal_sigma` is true, and then only to `Trunc(tr.s(), 0)` for
    /// [`gn_top_jets`]). Follow with [`Self::into_fv`] to move the series out without
    /// cloning.
    ///
    /// # Errors
    ///
    /// As [`gn_evaluate_vn`].
    pub fn evaluate_final(
        &mut self,
        x: &[Ser<T>; 4],
        tr: Trunc,
        need_normal_sigma: bool,
    ) -> Result<()> {
        if self.sys.rule.is_some() {
            self.computed = self
                .computed
                .saturating_add(u64::from(tr.computed_mask().count_ones()));
            let (g, [fs0, fs1], v, [fn0, fn1]) = gn_evaluate_vn(self.sys, x, tr)?;
            self.g = g;
            let [f0, f1] = &mut self.faces;
            f0.s = fs0;
            f1.s = fs1;
            f0.v = v;
            f0.n = fn0;
            f1.n = fn1;
            return Ok(());
        }
        let need_n = if need_normal_sigma {
            NeedNormal::SigmaOnly
        } else {
            NeedNormal::None
        };
        if let Err(e) = self.evaluate_core(x, tr, need_n) {
            self.valid = 0;
            self.n_valid = 0;
            self.orders = None;
            return Err(e);
        }
        Ok(())
    }

    /// Consumes the evaluator after [`Self::evaluate_final`], masking and moving out
    /// `(f, v, n)` with zero allocations.
    #[must_use]
    #[allow(clippy::type_complexity)]
    pub fn into_fv(
        self,
        tr: Trunc,
        need_normal_sigma: bool,
    ) -> ([VSer<T>; 2], VSer<T>, Option<[VSer<T>; 2]>) {
        let [mut f0, mut f1] = self.faces;
        f0.s.mask_in_place(tr);
        f1.s.mask_in_place(tr);
        f0.v.mask_in_place(tr);
        let n = if need_normal_sigma {
            let sigma = Trunc::new(tr.s(), 0).unwrap_or(tr);
            f0.n.mask_in_place(sigma);
            f1.n.mask_in_place(sigma);
            Some([f0.n, f1.n])
        } else {
            None
        };
        ([f0.s, f1.s], f0.v, n)
    }

    /// Completes the incremental evaluation at `tr` with full unit normals and moves
    /// `(f, v, n)` out without cloning.
    #[allow(clippy::type_complexity)]
    pub(crate) fn finish_vn(
        mut self,
        x: &[Ser<T>; 4],
        tr: Trunc,
    ) -> Result<([VSer<T>; 2], VSer<T>, [VSer<T>; 2])> {
        if self.sys.rule.is_some() {
            self.computed = self
                .computed
                .saturating_add(u64::from(tr.computed_mask().count_ones()));
            let (_, f, v, n) = gn_evaluate_vn(self.sys, x, tr)?;
            return Ok((f, v, n));
        }
        self.evaluate_core(x, tr, NeedNormal::Full)?;
        let [mut f0, mut f1] = self.faces;
        f0.s.mask_in_place(tr);
        f1.s.mask_in_place(tr);
        f0.v.mask_in_place(tr);
        f0.n.mask_in_place(tr);
        f1.n.mask_in_place(tr);
        Ok(([f0.s, f1.s], f0.v, [f0.n, f1.n]))
    }

    fn evaluate_core(&mut self, x: &[Ser<T>; 4], tr: Trunc, need_n: NeedNormal) -> Result<()> {
        if self.orders != Some((tr.s(), tr.e())) {
            let computed = self.computed;
            *self = Self::new(self.sys);
            self.computed = computed;
            self.orders = Some((tr.s(), tr.e()));
        }
        // a coefficient of x that changed invalidates every kept one at or above both its
        // powers (within this evaluator's orders)
        let max_s = tr.s();
        let max_e = tr.e();
        for (xn, xo) in x.iter().zip(&mut self.x) {
            for i in 0..=max_s {
                for k in 0..=max_e {
                    if xn.at(i, k) != xo.at(i, k) {
                        for i2 in i..=max_s {
                            for k2 in k..=max_e {
                                let mask = !Trunc::bit(i2, k2);
                                self.valid &= mask;
                                self.n_valid &= mask;
                            }
                        }
                    }
                }
            }
            xo.copy_trunc_from(xn, tr);
        }
        let all = tr.computed_mask();
        let btr = tr.skipping(self.valid);
        let btr_mask = btr.computed_mask();
        self.computed = self
            .computed
            .saturating_add(u64::from(btr_mask.count_ones()));
        if btr_mask != 0 {
            let lm = tr.s() + tr.e();
            let top = lm.min(tr.degree());
            let zero_s = T::of(0.0);
            let sys = self.sys;
            let rows = x.chunks_exact(2).zip(sys.p).zip(sys.r.iter().zip(sys.side));
            for (fs, ((xf, pf), (&rf, sidef))) in self.faces.iter_mut().zip(rows) {
                let (Some(xu), Some(xv)) = (xf.first(), xf.get(1)) else {
                    return Err(SolidError::blend(
                        OP,
                        BlendFailure::Defect {
                            why: "the station's system has no foot for a face: its feet are taken \
                                  in exact pairs",
                        },
                    ));
                };
                self.du.copy_trunc_from(xu, tr);
                self.dv.copy_trunc_from(xv, tr);
                self.du.set(0, 0, zero_s);
                self.dv.set(0, 0, zero_s);
                while fs.pu.len() <= top {
                    fs.pu.push(Ser::constant(zero_s));
                    fs.pv.push(Ser::constant(zero_s));
                }
                for a in 1..=top {
                    let (Some((lu_slice, pu_slice)), Some((lv_slice, pv_slice))) =
                        (fs.pu.split_at_mut_checked(a), fs.pv.split_at_mut_checked(a))
                    else {
                        return Err(SolidError::blend(
                            OP,
                            BlendFailure::Defect {
                                why: "the face's kept powers lack an order after resizing to top",
                            },
                        ));
                    };
                    let (Some(lu), Some(pua), Some(lv), Some(pva)) = (
                        lu_slice.last(),
                        pu_slice.first_mut(),
                        lv_slice.last(),
                        pv_slice.first_mut(),
                    ) else {
                        return Err(SolidError::blend(
                            OP,
                            BlendFailure::Defect {
                                why: "the face's kept powers lack an order: they start with the \
                                      0th and each order is resized up to top",
                            },
                        ));
                    };
                    lu.mul_valued_into(&self.du, a - 1, 1, btr, pua);
                    lv.mul_valued_into(&self.dv, a - 1, 1, btr, pva);
                }
                fs.s.zero_computed(btr);
                fs.su.zero_computed(btr);
                fs.sv.zero_computed(btr);
                // the offset point's joint expansion near a focal distance (#16652, #19306),
                // decided and its coefficients computed once per orders (each the same whatever
                // degree it is computed to, so [`gn_evaluate_vn`]'s)
                if fs.joint.is_none() {
                    let d0 = offset_d0(sys, rf, sidef);
                    let near = offset_near_focal(pf, d0);
                    if near {
                        fs.wt = Some(offset_taylor(pf, d0, lm)?);
                    }
                    fs.joint = Some(near);
                }
                if fs.wt.is_some() {
                    fs.wv.zero_computed(btr);
                }
                let mut fa = 1.0_f64;
                for (a, pua) in fs.pu.iter().enumerate().take(top + 1) {
                    if a > 0 {
                        fa *= a as f64;
                    }
                    let mut fb = 1.0_f64;
                    for (b, pvb) in fs.pv.iter().enumerate().take(top - a + 1) {
                        if b > 0 {
                            fb *= b as f64;
                        }
                        pua.mul_valued_into(pvb, a, b, btr, &mut self.mono);
                        let sf = T::of(1.0) / T::of(fa * fb);
                        let cs = [pf.at(a, b), pf.at(a + 1, b), pf.at(a, b + 1)];
                        let outs: [&mut VSer<T>; 3] = [&mut fs.s, &mut fs.su, &mut fs.sv];
                        for (c, out) in cs.iter().zip(outs) {
                            let cv = [c.x, c.y, c.z];
                            for (o, &cj) in out.a.iter_mut().zip(&cv) {
                                o.add_scaled_from(&self.mono, cj * sf, a + b, btr);
                            }
                        }
                        if let Some(wt) = &fs.wt {
                            let c = offset_at(wt, lm, a, b);
                            for (o, &cj) in fs.wv.a.iter_mut().zip(&[c.x, c.y, c.z]) {
                                o.add_scaled_from(&self.mono, cj, a + b, btr);
                            }
                        }
                    }
                }
                fs.su.cross_into(&fs.sv, btr, &mut fs.nrm);
                fs.nrm.dot_into(&fs.nrm, btr, &mut fs.nn);
                let inv_len = fs.inv.update(&fs.nn, btr)?;
                for i in 0..=tr.s() {
                    self.d.set(i, 0, zero_s);
                    if tr.e() >= 1 {
                        self.d.set(i, 1, zero_s);
                    }
                }
                self.d.set(0, 0, T::of(rf * sidef));
                if let Some(law) = sys.law {
                    for i in 0..=tr.s() {
                        self.d.set(i, 0, law.at(i, 0) * T::of(sidef));
                    }
                }
                if !sys.hold && tr.e() >= 1 {
                    for i in 0..=tr.s() {
                        self.d.set(i, 1, self.d.at(i, 0));
                    }
                }
                // (kept, as every series a later product reads: a product's coefficient reads
                // its operands' lower ones, which an incremental call does not compute again)
                if fs.wt.is_some() {
                    if offset_varies(sys, tr) {
                        self.d.set(0, 0, zero_s);
                        inv_len.mul_into(&self.d, btr, &mut fs.w);
                        fs.wv.add_times_into(&fs.nrm, &fs.w, btr, &mut fs.v);
                    } else {
                        fs.v.merge_computed(&fs.wv, btr);
                    }
                } else {
                    inv_len.mul_into(&self.d, btr, &mut fs.w);
                    fs.s.add_times_into(&fs.nrm, &fs.w, btr, &mut fs.v);
                }
            }
            let [f0, f1] = &self.faces;
            for ((g, v0), v1) in self.g.iter_mut().zip(&f0.v.a).zip(&f1.v.a) {
                v0.sub_into(v1, btr, g);
            }
            f0.v.sub_into(&sys.leader, btr, &mut self.t);
            if let Some(g3) = self.g.get_mut(3) {
                self.t.dot_into(&sys.tangent, btr, g3);
            }
            self.valid |= all;
        }
        match need_n {
            NeedNormal::None => {}
            NeedNormal::SigmaOnly => {
                let sigma = Trunc::new(tr.s(), 0)?.computing(tr.s().min(tr.degree()), 0);
                let ntr = sigma.skipping(self.n_valid);
                if ntr.computed_mask() != 0 {
                    for fs in &mut self.faces {
                        fs.nrm.times_into(fs.inv.out(), ntr, &mut fs.n);
                    }
                }
                self.n_valid |= sigma.computed_mask();
            }
            NeedNormal::Full => {
                let ntr = tr.skipping(self.n_valid);
                if ntr.computed_mask() != 0 {
                    for fs in &mut self.faces {
                        fs.nrm.times_into(fs.inv.out(), ntr, &mut fs.n);
                    }
                }
                self.n_valid |= all;
            }
        }
        Ok(())
    }
}

/// `sm_GnTopJets` (3bc54a4): the section's jets of order `top` (its order n) and up, from
/// the faces' order-n partials only. The feet's parameters are solved to order n - 1 in
/// eps, and the face curve `C_i(tau) = S_i(x_i(tau))`, `x_i` so truncated, is a curve on
/// face i whose jet agrees with the feet's to order n - 1; its eps^n coefficient's part
/// along the face's normal is the face's own, its tangent part only the
/// parametrization's. The jet of order k >= n is that normal part, `N (N . C_k)`, so the
/// section is as continuous as the face's n-th partials. `f` holds C on entry, the jets on
/// return; `n` the faces' unit normals at the feet.
pub fn gn_top_jets<T: GnScalar>(top: usize, tr: Trunc, n: &[VSer<T>; 2], f: &mut [VSer<T>; 2]) {
    if top < 1 || top > tr.e() {
        return;
    }
    let sigma = Trunc::new(tr.s(), 0).unwrap_or(tr);
    let zero_s = T::of(0.0);
    let zero = V3 {
        x: zero_s,
        y: zero_s,
        z: zero_s,
    };
    let mut sn = VSer::constant(zero);
    let mut sc = VSer::constant(zero);
    let mut dot = Ser::constant(zero_s);
    let mut sj = VSer::constant(zero);
    for (ff, nf) in f.iter_mut().zip(n) {
        for (dst, src) in sn.a.iter_mut().zip(&nf.a) {
            for i in 0..=tr.s() {
                dst.set(i, 0, src.at(i, 0));
            }
        }
        for kk in top..=tr.e() {
            for (cc, fc) in sc.a.iter_mut().zip(&ff.a) {
                for i in 0..=tr.s() {
                    cc.set(i, 0, fc.at(i, kk));
                }
            }
            sn.dot_into(&sc, sigma, &mut dot);
            sn.times_into(&dot, sigma, &mut sj);
            for (fc, jc) in ff.a.iter_mut().zip(&sj.a) {
                for i in 0..=tr.s() {
                    fc.set(i, kk, jc.at(i, 0));
                }
            }
        }
    }
}

/// First-order dual number `c0 + c1 eps` (`Trunc(0, 1)` on the stack, zero heap
/// allocations), reproducing every [`Ser<T>`] operation's rounding order bit for bit.
#[derive(Clone, Copy)]
struct Dual<T> {
    c0: T,
    c1: T,
}

impl<T: GnScalar> Dual<T> {
    #[inline]
    fn new(c0: T, c1: T) -> Self {
        Self { c0, c1 }
    }

    #[inline]
    fn zero() -> Self {
        let z = T::of(0.0);
        Self { c0: z, c1: z }
    }

    #[inline]
    fn add(self, b: Self) -> Self {
        Self {
            c0: self.c0 + b.c0,
            c1: self.c1 + b.c1,
        }
    }

    #[inline]
    fn sub(self, b: Self) -> Self {
        Self {
            c0: self.c0 - b.c0,
            c1: self.c1 - b.c1,
        }
    }

    #[inline]
    fn scale(self, f: T) -> Self {
        Self {
            c0: self.c0 * f,
            c1: self.c1 * f,
        }
    }

    #[inline]
    fn mul(self, b: Self) -> Self {
        let z = T::of(0.0);
        Self {
            c0: z + self.c0 * b.c0,
            c1: (z + self.c0 * b.c1) + self.c1 * b.c0,
        }
    }

    #[inline]
    fn inv_sqrt(self) -> Result<Self> {
        let x0 = self.c0;
        if !x0.is_positive() {
            return Err(SolidError::blend(
                "blend::fillet_section::Ser::inv_sqrt",
                BlendFailure::SectionDegenerate(SectionDegeneracy::VectorVanishes),
            ));
        }
        let z = T::of(0.0);
        let one = T::of(1.0);
        let z1 = self.c1 * (one / x0);
        let pow1 = z + one * z1;
        let sum1 = z + pow1 * T::of(-0.5);
        let inv_s = one / x0.sqrt();
        Ok(Self {
            c0: one * inv_s,
            c1: sum1 * inv_s,
        })
    }
}

/// 3D vector of [`Dual<T>`].
#[derive(Clone, Copy)]
struct V3Dual<T>([Dual<T>; 3]);

impl<T: GnScalar> V3Dual<T> {
    #[inline]
    fn zero() -> Self {
        let z = Dual::zero();
        Self([z, z, z])
    }

    #[inline]
    fn add(self, b: Self) -> Self {
        let [a0, a1, a2] = self.0;
        let [b0, b1, b2] = b.0;
        Self([a0.add(b0), a1.add(b1), a2.add(b2)])
    }

    #[inline]
    fn sub(self, b: Self) -> Self {
        let [a0, a1, a2] = self.0;
        let [b0, b1, b2] = b.0;
        Self([a0.sub(b0), a1.sub(b1), a2.sub(b2)])
    }

    #[inline]
    fn times(self, s: Dual<T>) -> Self {
        let [a0, a1, a2] = self.0;
        Self([a0.mul(s), a1.mul(s), a2.mul(s)])
    }

    #[inline]
    fn dot(self, b: Self) -> Dual<T> {
        let [a0, a1, a2] = self.0;
        let [b0, b1, b2] = b.0;
        a0.mul(b0).add(a1.mul(b1)).add(a2.mul(b2))
    }

    #[inline]
    fn cross(self, b: Self) -> Self {
        let [a0, a1, a2] = self.0;
        let [b0, b1, b2] = b.0;
        Self([
            a1.mul(b2).sub(a2.mul(b1)),
            a2.mul(b0).sub(a0.mul(b2)),
            a0.mul(b1).sub(a1.mul(b0)),
        ])
    }
}

/// Constant term `W[0][0]` of [`offset_taylor`] without allocating tables.
fn offset_taylor_deg0<T: GnScalar>(pf: &Partials<T>, d0: T) -> Result<V3<T>> {
    let zero = T::of(0.0);
    let one = T::of(1.0);
    #[allow(clippy::eq_op)]
    let sf = one / one;
    let scale = |p: V3<T>, f: T| V3 {
        x: p.x * f,
        y: p.y * f,
        z: p.z * f,
    };
    let t00 = scale(pf.at(0, 0), sf);
    let su = scale(scale(pf.at(1, 0), sf), one);
    let sv = scale(scale(pf.at(0, 1), sf), one);
    let n = V3 {
        x: zero + (su.y * sv.z - su.z * sv.y),
        y: zero + (su.z * sv.x - su.x * sv.z),
        z: zero + (su.x * sv.y - su.y * sv.x),
    };
    let h0 = zero + (n.x * n.x + n.y * n.y + n.z * n.z);
    let g0 = inv_sqrt_scalar(h0)?;
    let c = V3 {
        x: zero + n.x * g0,
        y: zero + n.y * g0,
        z: zero + n.z * g0,
    };
    Ok(V3 {
        x: t00.x + d0 * c.x,
        y: t00.y + d0 * c.y,
        z: t00.z + d0 * c.z,
    })
}

/// Evaluates `G` at `Trunc(0, 0)` directly on the stack (zero heap allocations), matching
/// `gn_evaluate(sys, x, Trunc(0, 0))` bit for bit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gn_evaluate_point_ref<T: GnScalar>(
    p: [&Partials<T>; 2],
    x: &[T; 4],
    leader: &VSer<T>,
    tangent: &VSer<T>,
    r: [f64; 2],
    side: [f64; 2],
    law: Option<&Ser<T>>,
    rule: Option<StationRule>,
) -> Result<[T; 4]> {
    let held = rule.and_then(StationRule::station_size);
    let zero = T::of(0.0);
    let one = T::of(1.0);
    let vz = V3 {
        x: zero,
        y: zero,
        z: zero,
    };
    #[allow(clippy::eq_op)]
    let sf = one / one;
    let mono0 = zero + one * one;
    let mut v_out = [vz; 2];
    let mut f_out = [vz; 2];
    let mut n_out = [vz; 2];
    for (f, ((pf, &rf), sidef)) in p.into_iter().zip(r.iter()).zip(side).enumerate() {
        let d0 = match law {
            Some(l) => l.at(0, 0) * T::of(sidef),
            None => T::of(rf * sidef),
        };
        let near = held.is_none() && offset_near_focal(pf, d0);
        let scaled = |c: V3<T>| V3 {
            x: zero + mono0 * (c.x * sf),
            y: zero + mono0 * (c.y * sf),
            z: zero + mono0 * (c.z * sf),
        };
        let s = scaled(pf.at(0, 0));
        let su = scaled(pf.at(1, 0));
        let sv = scaled(pf.at(0, 1));
        let nrm = V3 {
            x: (zero + su.y * sv.z) - (zero + su.z * sv.y),
            y: (zero + su.z * sv.x) - (zero + su.x * sv.z),
            z: (zero + su.x * sv.y) - (zero + su.y * sv.x),
        };
        let nn = ((zero + nrm.x * nrm.x) + (zero + nrm.y * nrm.y)) + (zero + nrm.z * nrm.z);
        let inv_len = inv_sqrt_scalar(nn)?;
        if held.is_some() {
            if let (Some(fo), Some(no)) = (f_out.get_mut(f), n_out.get_mut(f)) {
                *fo = s;
                *no = V3 {
                    x: zero + nrm.x * inv_len,
                    y: zero + nrm.y * inv_len,
                    z: zero + nrm.z * inv_len,
                };
            }
            continue;
        }
        let vf = if near {
            let w00 = offset_taylor_deg0(pf, d0)?;
            let wv = V3 {
                x: zero + mono0 * w00.x,
                y: zero + mono0 * w00.y,
                z: zero + mono0 * w00.z,
            };
            if law.is_some() {
                let dw = zero + inv_len * zero;
                V3 {
                    x: wv.x + (zero + nrm.x * dw),
                    y: wv.y + (zero + nrm.y * dw),
                    z: wv.z + (zero + nrm.z * dw),
                }
            } else {
                wv
            }
        } else {
            let dw = zero + inv_len * d0;
            V3 {
                x: s.x + (zero + nrm.x * dw),
                y: s.y + (zero + nrm.y * dw),
                z: s.z + (zero + nrm.z * dw),
            }
        };
        if let Some(vo) = v_out.get_mut(f) {
            *vo = vf;
        }
    }
    let radii = match held {
        None => None,
        Some(StationSize::Angle(held)) => Some(held_angle_point(n_out, side, held)?),
        Some(StationSize::Setbacks([d0, d1])) => {
            if !(d0.is_finite() && d0 > 0.0 && d1.is_finite() && d1 > 0.0) {
                return Err(SolidError::invalid_input(
                    OP,
                    "the chamfer's setback is finite and positive",
                ));
            }
            let [n0, n1] = n_out;
            let [s0, s1] = side;
            let q = (((zero + n0.x * n1.x) + (zero + n0.y * n1.y)) + (zero + n0.z * n1.z))
                * T::of(s0 * s1);
            let one_plus = one + q;
            let one_minus = one - q;
            if !(one_plus.is_positive() && one_minus.is_positive()) {
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
                ));
            }
            let inv_sq = inv_sqrt_scalar(zero + one_plus * one_minus)?;
            // equal setbacks: one radius (as before); two that differ: each face's own offset,
            // as `equal_setback_radius`
            let offsets = if d0 == d1 {
                let radius = (zero + one_plus * inv_sq) * T::of(d0);
                let offset = zero + radius * one;
                [offset, offset]
            } else {
                let along = |own: f64, other: f64| -> Result<T> {
                    let num = T::of(other) + q * T::of(own);
                    if !num.is_positive() {
                        return Err(SolidError::blend(
                            OP,
                            BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
                        ));
                    }
                    Ok(zero + (zero + num * inv_sq) * one)
                };
                [along(d0, d1)?, along(d1, d0)?]
            };
            Some(offsets)
        }
    };
    if let Some(offsets) = radii {
        for ((((centre, foot), normal), sidef), offset) in v_out
            .iter_mut()
            .zip(f_out)
            .zip(n_out)
            .zip(side)
            .zip(offsets)
        {
            let os = offset * T::of(sidef);
            *centre = V3 {
                x: foot.x + (zero + normal.x * os),
                y: foot.y + (zero + normal.y * os),
                z: foot.z + (zero + normal.z * os),
            };
        }
    }
    let [v0, v1] = v_out;
    let [l0, l1, l2] = &leader.a;
    let [t0, t1, t2] = &tangent.a;
    let tl = V3 {
        x: v0.x - l0.at(0, 0),
        y: v0.y - l1.at(0, 0),
        z: v0.z - l2.at(0, 0),
    };
    let g3 =
        ((zero + tl.x * t0.at(0, 0)) + (zero + tl.y * t1.at(0, 0))) + (zero + tl.z * t2.at(0, 0));
    let diff = [v0.x - v1.x, v0.y - v1.y, v0.z - v1.z];
    let [g0, g1, g2] = match rule.and_then(StationRule::shared_profile) {
        Some(p) => p.close(diff, x),
        None => diff,
    };
    Ok([g0, g1, g2, g3])
}

/// Evaluates one face's foot, unit normal, and (when `equal_setback` is false) offset point
/// at `Trunc(0, 1)` with `hold = true` and `du = (0, du1)`, `dv = (0, dv1)`, matching
/// [`gn_evaluate_vn`] bit for bit.
#[allow(clippy::too_many_arguments)]
fn eval_face_dual<T: GnScalar>(
    pf: &Partials<T>,
    d0: T,
    has_law: bool,
    equal_setback: bool,
    du1: T,
    dv1: T,
    wt: Option<&[V3<T>]>,
) -> Result<(V3Dual<T>, V3Dual<T>, V3Dual<T>)> {
    let zero = T::of(0.0);
    let one = T::of(1.0);
    #[allow(clippy::eq_op)]
    let sf = one / one;
    let pu1 = zero + one * du1;
    let pv1 = zero + one * dv1;
    let mono00 = Dual::new(zero + one * one, (zero + one * zero) + zero * one);
    let mono01 = Dual::new(zero, zero + one * pv1);
    let mono10 = Dual::new(zero, zero + pu1 * one);
    let mut s = V3Dual::zero();
    let mut su = V3Dual::zero();
    let mut sv = V3Dual::zero();
    let mut wv = V3Dual::zero();
    let accum = |out: &mut V3Dual<T>, mono: Dual<T>, c: V3<T>, from: usize| {
        for (o, cj) in out.0.iter_mut().zip([c.x, c.y, c.z]) {
            if from == 0 {
                o.c0 = o.c0 + mono.c0 * cj;
            }
            o.c1 = o.c1 + mono.c1 * cj;
        }
    };
    let scale_v3 = |c: V3<T>| V3 {
        x: c.x * sf,
        y: c.y * sf,
        z: c.z * sf,
    };
    for (a, b, mono) in [(0, 0, mono00), (0, 1, mono01), (1, 0, mono10)] {
        let from = a + b;
        accum(&mut s, mono, scale_v3(pf.at(a, b)), from);
        accum(&mut su, mono, scale_v3(pf.at(a + 1, b)), from);
        accum(&mut sv, mono, scale_v3(pf.at(a, b + 1)), from);
        if let Some(wt) = wt {
            accum(&mut wv, mono, offset_at(wt, 1, a, b), from);
        }
    }
    let nrm = su.cross(sv);
    let inv_len = nrm.dot(nrm).inv_sqrt()?;
    if equal_setback {
        return Ok((s, nrm.times(inv_len), V3Dual::zero()));
    }
    let d = Dual::new(d0, zero);
    let vf = if wt.is_some() {
        if has_law {
            wv.add(nrm.times(inv_len.mul(Dual::zero())))
        } else {
            wv
        }
    } else {
        s.add(nrm.times(inv_len.mul(d)))
    };
    Ok((s, V3Dual::zero(), vf))
}

/// Equal-setback radius in [`Dual<T>`] (`Trunc(0, 1)`), matching [`equal_setback_radius`]
/// bit for bit.
fn equal_setback_radius_dual<T: GnScalar>(
    normals: [V3Dual<T>; 2],
    side: [f64; 2],
    setbacks: [f64; 2],
) -> Result<[Dual<T>; 2]> {
    let [d0, d1] = setbacks;
    if !(d0.is_finite() && d0 > 0.0 && d1.is_finite() && d1 > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "the chamfer's setback is finite and positive",
        ));
    }
    let [first, second] = normals;
    let [side_first, side_second] = side;
    let q = first.dot(second).scale(T::of(side_first * side_second));
    let one = Dual::new(T::of(1.0), T::of(0.0));
    let one_plus = one.add(q);
    let one_minus = one.sub(q);
    if !(one_plus.c0.is_positive() && one_minus.c0.is_positive()) {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
        ));
    }
    let inv_sqrt = one_plus.mul(one_minus).inv_sqrt()?;
    if d0 == d1 {
        let radius = one_plus.mul(inv_sqrt).scale(T::of(d0));
        return Ok([radius, radius]);
    }
    let along = |own: f64, other: f64| -> Result<Dual<T>> {
        let num = Dual::new(T::of(other), T::of(0.0)).add(q.scale(T::of(own)));
        if !num.c0.is_positive() {
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionNotProved(SectionProof::RadiusPositive),
            ));
        }
        Ok(num.mul(inv_sqrt))
    };
    Ok([along(d0, d1)?, along(d1, d0)?])
}

/// [`held_angle_radius`] in [`Dual<T>`] (`Trunc(0, 1)`), bit for bit.
fn held_angle_radius_dual<T: GnScalar>(
    normals: [V3Dual<T>; 2],
    side: [f64; 2],
    held: HeldAngle,
) -> Result<[Dual<T>; 2]> {
    let [sin, cos, d] = held_angle_numbers(held)?.map(T::of);
    let [first, second] = normals;
    let [side_first, side_second] = side;
    let q = first.dot(second).scale(T::of(side_first * side_second));
    let one = Dual::new(T::of(1.0), T::of(0.0));
    let one_plus = one.add(q);
    let one_minus = one.sub(q);
    if !(one_plus.c0.is_positive() && one_minus.c0.is_positive()) {
        return Err(radius_not_positive());
    }
    let square = one_plus.mul(one_minus);
    let s = square.mul(square.inv_sqrt()?);
    let across = s.scale(cos).sub(q.scale(sin));
    let own = s.scale(sin).add(q.scale(cos));
    if !across.c0.is_positive() {
        return Err(radius_not_positive());
    }
    let root = across.inv_sqrt()?;
    let over = root.mul(root).scale(d);
    let (own, other) = (own.mul(over), over.scale(cos));
    Ok(if held.second {
        [other, own]
    } else {
        [own, other]
    })
}

/// [`held_angle_radius`] at `Trunc(0, 0)`, bit for bit.
fn held_angle_point<T: GnScalar>(
    [n0, n1]: [V3<T>; 2],
    [s0, s1]: [f64; 2],
    held: HeldAngle,
) -> Result<[T; 2]> {
    let [sin, cos, d] = held_angle_numbers(held)?.map(T::of);
    let zero = T::of(0.0);
    let one = T::of(1.0);
    let q = (((zero + n0.x * n1.x) + (zero + n0.y * n1.y)) + (zero + n0.z * n1.z)) * T::of(s0 * s1);
    let (one_plus, one_minus) = (one + q, one - q);
    if !(one_plus.is_positive() && one_minus.is_positive()) {
        return Err(radius_not_positive());
    }
    let square = zero + one_plus * one_minus;
    let s = zero + square * inv_sqrt_scalar(square)?;
    let across = s * cos - q * sin;
    let own = s * sin + q * cos;
    if !across.is_positive() {
        return Err(radius_not_positive());
    }
    let root = inv_sqrt_scalar(across)?;
    let over = (zero + root * root) * d;
    // each offset times tau = 1, as the series
    let own = zero + (zero + own * over) * one;
    let other = zero + (over * cos) * one;
    Ok(if held.second {
        [other, own]
    } else {
        [own, other]
    })
}

/// Evaluates both the residual `G(x)` at `tau = 1` and the Jacobian `dG/dx` on the stack
/// without cloning `leader`/`tangent` or allocating series, matching [`gn_linearize`] bit
/// for bit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gn_linearize_ref<T: GnScalar>(
    p: [&Partials<T>; 2],
    x: &[T; 4],
    leader: &VSer<T>,
    tangent: &VSer<T>,
    r: [f64; 2],
    side: [f64; 2],
    law: Option<&Ser<T>>,
    rule: Option<StationRule>,
) -> Result<([T; 4], [[T; 4]; 4])> {
    let held = rule.and_then(StationRule::station_size);
    let shared = rule.and_then(StationRule::shared_profile);
    let zero = T::of(0.0);
    let one = T::of(1.0);
    let [p0, p1] = p;
    let d0_of = |rf: f64, sidef: f64| match law {
        Some(l) => l.at(0, 0) * T::of(sidef),
        None => T::of(rf * sidef),
    };
    let d00 = d0_of(r[0], side[0]);
    let d01 = d0_of(r[1], side[1]);
    let has_law = law.is_some();
    let eq = held.is_some();
    let wt0 = if !eq && offset_near_focal(p0, d00) {
        Some(offset_taylor(p0, d00, 1)?)
    } else {
        None
    };
    let wt1 = if !eq && offset_near_focal(p1, d01) {
        Some(offset_taylor(p1, d01, 1)?)
    } else {
        None
    };
    let f0_const = eval_face_dual(p0, d00, has_law, eq, zero, zero, wt0.as_deref())?;
    let f1_const = eval_face_dual(p1, d01, has_law, eq, zero, zero, wt1.as_deref())?;
    let f0_u = eval_face_dual(p0, d00, has_law, eq, one, zero, wt0.as_deref())?;
    let f0_v = eval_face_dual(p0, d00, has_law, eq, zero, one, wt0.as_deref())?;
    let f1_u = eval_face_dual(p1, d01, has_law, eq, one, zero, wt1.as_deref())?;
    let f1_v = eval_face_dual(p1, d01, has_law, eq, zero, one, wt1.as_deref())?;
    let [l0, l1, l2] = &leader.a;
    let [t0, t1, t2] = &tangent.a;
    let leader_d = V3Dual([
        Dual::new(l0.at(0, 0), l0.at(0, 1)),
        Dual::new(l1.at(0, 0), l1.at(0, 1)),
        Dual::new(l2.at(0, 0), l2.at(0, 1)),
    ]);
    let tangent_d = V3Dual([
        Dual::new(t0.at(0, 0), t0.at(0, 1)),
        Dual::new(t1.at(0, 0), t1.at(0, 1)),
        Dual::new(t2.at(0, 0), t2.at(0, 1)),
    ]);
    let pairs = [
        (f0_u, f1_const),
        (f0_v, f1_const),
        (f0_const, f1_u),
        (f0_const, f1_v),
    ];
    let mut residual = [zero; 4];
    let mut jac = [[zero; 4]; 4];
    let tau_one = Dual::new(one, zero);
    for (j, ((s0, n0, mut v0), (s1, n1, mut v1))) in pairs.into_iter().enumerate() {
        if let Some(size) = held {
            let [r0, r1] = match size {
                StationSize::Setbacks(d) => equal_setback_radius_dual([n0, n1], side, d)?,
                StationSize::Angle(held) => held_angle_radius_dual([n0, n1], side, held)?,
            };
            v0 = s0.add(n0.times(r0.mul(tau_one).scale(T::of(side[0]))));
            v1 = s1.add(n1.times(r1.mul(tau_one).scale(T::of(side[1]))));
        }
        let diff = v0.sub(v1);
        let g3 = v0.sub(leader_d).dot(tangent_d);
        let [d0, d1, d2] = match &shared {
            Some(p) => {
                let [a, b, c] = p.close(diff.0.map(|d| d.c0), x);
                let [a1, b1, c1] = p.close_along(diff.0.map(|d| d.c1), j);
                [Dual::new(a, a1), Dual::new(b, b1), Dual::new(c, c1)]
            }
            None => diff.0,
        };
        let g = [d0, d1, d2, g3];
        if j == 0 {
            residual = g.map(|gi| gi.c0);
        }
        for (row, gi) in jac.iter_mut().zip(g) {
            if let Some(slot) = row.get_mut(j) {
                *slot = gi.c1;
            }
        }
    }
    Ok((residual, jac))
}

/// [`gn_jacobian`] borrowing `leader` and `tangent` with zero series allocations.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gn_jacobian_ref<T: GnScalar>(
    p: [&Partials<T>; 2],
    x: &[T; 4],
    leader: &VSer<T>,
    tangent: &VSer<T>,
    r: [f64; 2],
    side: [f64; 2],
    law: Option<&Ser<T>>,
    rule: Option<StationRule>,
) -> Result<[[T; 4]; 4]> {
    Ok(gn_linearize_ref(p, x, leader, tangent, r, side, law, rule)?.1)
}

/// `sm_GnJacobian`: the Jacobian `dG/dx` at x's constant terms and tau = 1: G along
/// `x + e_j eps`, first order. An equal setback's offset still follows the feet.
///
/// # Errors
///
/// Those of [`gn_evaluate`].
pub fn gn_jacobian<T: GnScalar>(sys: &GnSystem<'_, T>, x: &[Ser<T>; 4]) -> Result<[[T; 4]; 4]> {
    Ok(gn_linearize(sys, x)?.1)
}

/// Each seeded column has the same constant term, G(x) at tau = 1.
fn gn_linearize<T: GnScalar>(
    sys: &GnSystem<'_, T>,
    x: &[Ser<T>; 4],
) -> Result<([T; 4], [[T; 4]; 4])> {
    gn_linearize_ref(
        sys.p,
        &x.each_ref().map(|c| c.at(0, 0)),
        &sys.leader,
        &sys.tangent,
        sys.r,
        sys.side,
        sys.law,
        sys.rule,
    )
}

/// `sm_Solve4`: solves `A y = b`, 4 x 4, by Gaussian elimination with partial pivoting.
///
/// # Errors
///
/// `SM_ERR` where a pivot is at most `1e-13` of A's largest entry ("the blend's system is
/// singular at a station (its faces' normals agree there)").
pub fn solve4(ca: &[[f64; 4]; 4], cb: &[f64; 4]) -> Result<[f64; 4]> {
    // a[i][j], a[i][4] = b[i]
    let mut a = Mat::<f64>::zeros(4, 5);
    for (i, (ar, &b)) in ca.iter().zip(cb).enumerate() {
        for (j, &x) in ar.iter().enumerate() {
            a.set(i as isize, j as isize, x);
        }
        a.set(i as isize, 4, b);
    }
    let mut scale = 0.0_f64;
    for i in 0..4 {
        for j in 0..4 {
            scale = smax(scale, a.at(i, j).abs());
        }
    }
    for c in 0..4_isize {
        let mut p = c;
        for r in (c + 1)..4 {
            if a.at(r, c).abs() > a.at(p, c).abs() {
                p = r;
            }
        }
        let regular = a.at(p, c).abs() > 1.0e-13 * scale;
        if !regular {
            // "the blend's system is singular at a station (its faces' normals agree there)"
            return Err(SolidError::blend(
                OP,
                BlendFailure::SectionDegenerate(SectionDegeneracy::NormalsAgree),
            ));
        }
        for j in 0..5 {
            let t = a.at(c, j);
            a.set(c, j, a.at(p, j));
            a.set(p, j, t);
        }
        for r in (c + 1)..4 {
            let m = a.at(r, c) / a.at(c, c);
            for j in c..5 {
                a.set(r, j, a.at(r, j) - m * a.at(c, j));
            }
        }
    }
    let mut y = Mat::<f64>::zeros(1, 4);
    for c in (0..4_isize).rev() {
        let mut v = a.at(c, 4);
        for j in (c + 1)..4 {
            v -= a.at(c, j) * y.at(0, j);
        }
        y.set(0, c, v / a.at(c, c));
    }
    Ok([y.at(0, 0), y.at(0, 1), y.at(0, 2), y.at(0, 3)])
}

/// `sm_GnStation`: one station of the blend: the leader's parameter, the feet's series and
/// the faces' series there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GnStation {
    /// The leader's parameter.
    pub s: f64,
    /// u1, v1, u2, v2 in `(sigma, eps)`.
    pub x: [Ser<f64>; 4],
    /// The feet on faces 1 and 2.
    pub f: [VSer<f64>; 2],
    /// `sV`: V, the point at `tau r_i` from the faces (the ball's centre at `tau = 1`).
    pub v: VSer<f64>,
    /// `dW`: the equal area thumbweight there (NaN: not resolved).
    pub w: f64,
    /// `dWds`: and its s-derivative (NaN: not resolved).
    pub wds: f64,
    /// `lSteps`: the Newton steps the feet took (014f66f).
    pub steps: u32,
    /// `aiBefore` (3bc54a4): the series above are the station's on the pieces after it
    /// along s (the leader's, a face's where a foot is on one of its knot lines); a
    /// face's side for the pieces before it ([`sided_span`]).
    pub before: [i32; 4],
    /// `bSided`: the series on the pieces before it are set (`xl`, `fl`, `wdsl`).
    pub sided: bool,
    /// `asXL`: x on the pieces before the station, whose s-derivatives the span ending
    /// here takes (the values agree; the derivatives differ where the leader or a face is
    /// not smooth at the station).
    pub xl: [Ser<f64>; 4],
    /// `asFL`: the feet on the pieces before it.
    pub fl: [VSer<f64>; 2],
    /// `sVL` (cc08236): V on the pieces before it.
    pub vl: VSer<f64>,
    /// `dWdsL`: the equal area thumbweight's s-derivative on them.
    pub wdsl: f64,
}

impl GnStation {
    /// `sm_InF`: foot `f`'s series as the span ending here takes them.
    #[must_use]
    pub fn in_f(&self, f: usize) -> Option<&VSer<f64>> {
        if self.sided {
            self.fl.get(f)
        } else {
            self.f.get(f)
        }
    }

    /// `sm_InX`: parameter `q`'s series as the span ending here takes them.
    #[must_use]
    pub fn in_x(&self, q: usize) -> Option<&Ser<f64>> {
        if self.sided {
            self.xl.get(q)
        } else {
            self.x.get(q)
        }
    }

    /// `sm_InWds`: the thumbweight's s-derivative as the span ending here takes it.
    #[must_use]
    pub const fn in_wds(&self) -> f64 {
        if self.sided {
            self.wdsl
        } else {
            self.wds
        }
    }
}

/// The options of `sm_GnSolveStation` past its station (3bc54a4 and 014f66f): `pR`
/// (a radius law as a series in sigma), `lTop` (the section's order: its jets of that
/// order and up are the face curve's normal parts, [`gn_top_jets`]; 0 none), `pSides`
/// (a face's side at a knot line for each parameter, [`sided_span`]) and `bBefore` (the
/// leader's piece before `s` at one of its knots).
#[derive(Clone, Copy, Debug, Default)]
pub struct StationOptions<'a> {
    /// `pR`.
    pub law: Option<&'a Ser<f64>>,
    /// How the ball closes on the two faces, where not by offsets of fixed lengths.
    pub rule: Option<StationRule>,
    /// `lTop`.
    pub top: usize,
    /// `pSides`.
    pub sides: Option<[i32; 4]>,
    /// Where `sides` name the pieces, on a knot line (the seed when none): a foot's piece
    /// named on a line its seed is off.
    pub pin: Option<[f64; 4]>,
    /// `bBefore`.
    pub before: bool,
}

/// What `sm_GnSolveStation` hands back through `pC` and `pN`: the face curves C (the feet
/// before [`gn_top_jets`]) and the faces' unit normals at the feet.
#[derive(Clone, Copy, Debug)]
pub struct StationCurves {
    /// `pC`.
    pub c: [VSer<f64>; 2],
    /// `pN`.
    pub n: [VSer<f64>; 2],
}

/// `sm_LeaderSeries`: the leader (centre line) at `s` as series in sigma up to `tr.s`: its
/// point, and its unit tangent (which takes one derivative more).
///
/// # Errors
///
/// Those of the curve's evaluation; `SM_ERR` where its tangent vanishes.
pub fn leader_series(c: &BSplineCurve, s: f64, tr: Trunc) -> Result<(VSer<f64>, VSer<f64>)> {
    leader_series_sided(c, s, tr, false)
}

/// [`leader_series`] with its `bBefore` (3bc54a4): at a knot of the leader, its piece
/// before `s` (lower interval) instead of the one after it.
///
/// # Errors
///
/// As [`leader_series`].
pub fn leader_series_sided(
    c: &BSplineCurve,
    s: f64,
    tr: Trunc,
    before: bool,
) -> Result<(VSer<f64>, VSer<f64>)> {
    let sigma = Trunc::new(tr.s(), 0)?;
    // a polynomial leader's derivatives past its degree are zero; a rational one's are
    // evaluated (014f66f)
    let mut derivs = tr.s() + 1;
    if !c.is_rational()? {
        derivs = derivs.min(c.degree()?);
    }
    // "SmGnSectionFSG: the leader's derivatives of this order are not evaluated": a
    // rational leader's order can pass the most the curve evaluator takes
    if derivs > MAX_DERIV {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionUnsupported(SectionLimit::OrderPastSeries {
                order: derivs,
                most: MAX_DERIV,
            }),
        ));
    }
    let mut d = c.evaluate(s, derivs, !before, false).map_err(|e| {
        Failure::new(
            OP,
            BlendFailure::Defect {
                why: "the leader's evaluation failed at an order within the most the curve \
                      evaluator takes, on a curve whose degree it just read",
            },
        )
        .caused_by(e)
        .into_error()
    })?;
    d.resize(tr.s() + 2, Vec3::ZERO);
    let zero = V3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    let mut l = VSer::constant(zero);
    let mut d1 = l;
    let mut fact = 1.0_f64;
    // (`d` holds the orders 0 to `tr.s() + 1`: each j and the next, j to `tr.s()`)
    for (j, (dj, dj1)) in d.iter().zip(d.iter().skip(1)).enumerate() {
        if j > 0 {
            fact *= j as f64;
        }
        let cl = [dj.x, dj.y, dj.z];
        let cd = [dj1.x, dj1.y, dj1.z];
        for ((la, da), (&x, &y)) in l.a.iter_mut().zip(d1.a.iter_mut()).zip(cl.iter().zip(&cd)) {
            la.set(j, 0, x / fact);
            da.set(j, 0, y / fact);
        }
    }
    let inv = d1.dot(&d1, sigma).inv_sqrt(sigma)?;
    let t = d1.times(&inv, sigma);
    Ok((l, t))
}

/// `sm_GnSolveStation`: the station at leader parameter `s`: the feet solved by Newton
/// from the seeds (u1, v1, u2, v2), then their series in `(sigma, eps)` up to `tr`, order by
/// order with the station's Jacobian.
///
/// # Errors
///
/// `SM_ERR` when Newton does not converge in 50 steps ("the feet of a station did not
/// converge"), the system is singular, or an evaluation fails.
#[allow(clippy::too_many_arguments)]
pub fn gn_solve_station(
    k: &Kernel,
    faces: [&Surface; 2],
    leader: &BSplineCurve,
    s: f64,
    seed: [f64; 4],
    r: [f64; 2],
    side: [f64; 2],
    tr: Trunc,
    tol: f64,
) -> Result<GnStation> {
    gn_solve_station_counted(k, faces, leader, s, seed, r, side, tr, tol, None).0
}

/// [`gn_solve_station`] with the fork's `pR` (a radius law as a series in sigma, 014f66f)
/// and the Newton steps taken, which are counted even where the solve fails.
#[allow(clippy::too_many_arguments)]
pub fn gn_solve_station_counted(
    k: &Kernel,
    faces: [&Surface; 2],
    leader: &BSplineCurve,
    s: f64,
    seed: [f64; 4],
    r: [f64; 2],
    side: [f64; 2],
    tr: Trunc,
    tol: f64,
    law: Option<&Ser<f64>>,
) -> (Result<GnStation>, u32) {
    let opts = StationOptions {
        law,
        ..StationOptions::default()
    };
    let (st, steps) = gn_solve_station_with(k, faces, leader, s, seed, r, side, tr, tol, opts);
    (st.map(|(st, _)| st), steps)
}

/// `sm_GnSolveStation` with all its options ([`StationOptions`]), its `pC` and `pN`
/// ([`StationCurves`]) and the Newton steps taken (counted even where the solve fails).
#[allow(clippy::too_many_arguments)]
pub fn gn_solve_station_with(
    k: &Kernel,
    faces: [&Surface; 2],
    leader: &BSplineCurve,
    s: f64,
    seed: [f64; 4],
    r: [f64; 2],
    side: [f64; 2],
    tr: Trunc,
    tol: f64,
    opts: StationOptions<'_>,
) -> (Result<(GnStation, StationCurves)>, u32) {
    let mut steps = 0_u32;
    let st = solve_station_body(
        k, faces, leader, s, seed, r, side, tr, tol, opts, &mut steps,
    );
    (st, steps)
}

/// The body of [`gn_solve_station_counted`].
#[allow(clippy::too_many_arguments)]
fn solve_station_body(
    k: &Kernel,
    faces: [&Surface; 2],
    leader: &BSplineCurve,
    s: f64,
    seed: [f64; 4],
    r: [f64; 2],
    side: [f64; 2],
    tr: Trunc,
    tol: f64,
    opts: StationOptions<'_>,
    steps: &mut u32,
) -> Result<(GnStation, StationCurves)> {
    let law = opts.law;
    let rule = opts.rule;
    // (the shared profile's equation stands for the heights only where one ball of one
    // radius closes on both tubes)
    if rule.and_then(StationRule::shared_profile).is_some() && (r[0] != r[1] || law.is_some()) {
        return Err(SolidError::invalid_input(
            OP,
            "a station on a shared profile has a ball of one radius",
        ));
    }
    let sides = opts.sides.unwrap_or([0, 0, 0, 0]);
    let pin = opts.pin.unwrap_or(seed);
    if tr.s() > MAX_S {
        return Err(SolidError::blend(
            OP,
            BlendFailure::SectionUnsupported(SectionLimit::OrderPastSeries {
                order: tr.s(),
                most: MAX_S,
            }),
        ));
    }
    let lk = tr.s() + tr.e() + 1;
    let (l, t) = leader_series_sided(leader, s, tr, opts.before)?;
    let [f0, f1] = faces;
    // (a side names a piece at the seed, on the knot line: every iterate keeps it)
    let partials_at = |x: &[f64; 4], order: usize| -> Result<[Partials<f64>; 2]> {
        Ok([
            surface_partials_pinned(
                k,
                f0,
                Point2::new(x[0], x[1]),
                Point2::new(pin[0], pin[1]),
                order,
                [sides[0], sides[1]],
            )?,
            surface_partials_pinned(
                k,
                f1,
                Point2::new(x[2], x[3]),
                Point2::new(pin[2], pin[3]),
                order,
                [sides[2], sides[3]],
            )?,
        ])
    };

    // the feet at tau = 1, by Newton (the leader at sigma = 0 only)
    let mut x = seed;
    let mut converged = false;
    let mut it = 0;
    // the last iteration's residual and step, for a station that does not converge
    let mut last: Option<(f64, f64)> = None;
    while it < 50 && !converged {
        *steps += 1;
        let pp = partials_at(&x, 2)?;
        let [p0, p1] = &pp;
        let (g, jac) = gn_linearize_ref([p0, p1], &x, &l, &t, r, side, law, rule)?;
        let mut b = [0.0_f64; 4];
        let mut res = 0.0_f64;
        for (bi, gi) in b.iter_mut().zip(&g) {
            *bi = -gi;
            res = smax(res, bi.abs());
        }
        let dx = solve4(&jac, &b)?;
        // (each foot's move in space and its distance from the origin, before the step)
        let [d0, d1, d2, d3] = dx;
        let (move0, far0) = foot_move(p0, d0, d1);
        let (move1, far1) = foot_move(p1, d2, d3);
        let rounding = STATION_ROUNDING_ULPS * f64::EPSILON * smax(1.0, smax(far0, far1));
        let mut step = 0.0_f64;
        for (xq, &dq) in x.iter_mut().zip(&dx) {
            *xq += dq;
            step = smax(step, dq.abs() / (1.0 + xq.abs()));
        }
        // converged: the residual within the tolerance and the step at rounding: of the
        // parameters, or of the feet's coordinates (#25627)
        if res <= tol && (step <= STATION_STEP || smax(move0, move1) <= rounding) {
            converged = true;
        }
        last = Some((res, step));
        it += 1;
    }
    if !converged {
        return Err(SolidError::blend(
            OP,
            BlendFailure::StationDidNotConverge {
                s,
                residual: last.map(|(res, _)| res),
                tolerance: tol,
                step: last.map(|(_, step)| step),
                iterations: u32::try_from(it).ok(),
            },
        ));
    }

    // the series, order by order: each coefficient of G is J x[i][k] plus the lower ones'
    let pp = partials_at(&x, lk)?;
    let [p0, p1] = &pp;
    let sys = GnSystem {
        p: [p0, p1],
        leader: l,
        tangent: t,
        r,
        side,
        hold: false,
        law,
        rule,
    };
    let mut sx = x.map(Ser::constant);
    let jac = gn_jacobian_ref([p0, p1], &x, &sys.leader, &sys.tangent, r, side, law, rule)?;
    // (the coefficients of one total degree do not enter each other's: one evaluation
    // solves them all; G is computed only at that degree and below, and at the powers of
    // eps solved for, bit for bit the whole truncation's there (`Trunc::computing`), and
    // not at all at an order with none to solve)
    let eps_solved = if opts.top >= 1 {
        tr.e().min(opts.top - 1)
    } else {
        tr.e()
    };
    let (mut f, v, n) = if tr.s() + tr.e() >= 1 {
        let mut series = GnIncremental::new(&sys);
        for tot in 1..=(tr.s() + tr.e()) {
            let eps = eps_solved.min(tot);
            if tot > tr.s() + eps {
                continue;
            }
            let g = series.evaluate_g(&sx, tr.computing(tot, eps))?;
            for i in 0..=tr.s().min(tot) {
                let kk = tot - i;
                // (to order lTop - 1 in eps with lTop: gn_top_jets)
                if kk > tr.e() || (opts.top >= 1 && kk >= opts.top) {
                    continue;
                }
                let b = [
                    g[0].at(i, kk),
                    g[1].at(i, kk),
                    g[2].at(i, kk),
                    g[3].at(i, kk),
                ]
                .map(|v| -v);
                let y = solve4(&jac, &b)?;
                for (sq, &yq) in sx.iter_mut().zip(&y) {
                    sq.set(i, kk, yq);
                }
            }
        }
        series.finish_vn(&sx, tr)?
    } else {
        let (_, f, v, n) = gn_evaluate_vn(&sys, &sx, tr)?;
        (f, v, n)
    };
    let curves = StationCurves { c: f, n };
    gn_top_jets(opts.top, tr, &n, &mut f);
    let zero = V3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    Ok((
        GnStation {
            s,
            x: sx,
            f,
            v,
            w: f64::NAN,
            wds: f64::NAN,
            steps: *steps,
            before: [0; 4],
            sided: false,
            xl: [Ser::constant(0.0); 4],
            fl: [VSer::constant(zero); 2],
            vl: VSer::constant(zero),
            wdsl: f64::NAN,
        },
        curves,
    ))
}

/// `sm_FeetOnKnots` (c5b6bb7): the feet `x` of a station that stand on a knot line of
/// their face (within the margin a crossing station is placed by, `Build`'s), moving
/// along s as `dir` says, where the face's partials to order `partials` differ on the
/// line's two sides (it is `C^(p - multiplicity)` there): the side of that line each foot
/// coordinate is taken on (+-1, [`sided_span`]'s; 0 off such a line), the piece it moves
/// into as s grows, or with `before` the one it comes from; and whether some foot's side
/// is not the piece a solve without sides takes there (the span the foot's value is in,
/// [`span`]'s), so that the station is solved again with these sides.
///
/// # Errors
///
/// Those of a face's NURB and its knots.
pub fn feet_on_knots(
    k: &Kernel,
    faces: [&Surface; 2],
    x: [f64; 4],
    dir: [f64; 4],
    before: bool,
    partials: usize,
) -> Result<([i32; 4], bool)> {
    let mut sides = [0_i32; 4];
    let mut other = false;
    for (f, face) in faces.into_iter().enumerate() {
        // SM_CAST_PTR(SmBSplineSurface, apFace[f]) (a blend by its definition: its net)
        let Some(bs) = as_b_spline(k, face)? else {
            continue;
        };
        // (the full knot vectors and degrees [`Nurbs::of`] gathers, as the memo kept them
        // for this face's NURB; read again where they cannot be gathered)
        let memo = NurbsMemo::of(k, &bs).ok();
        for c in 0..2 {
            let param = if c == 0 {
                SurfParamType::U
            } else {
                SurfParamType::V
            };
            // GetKnotsPointers' full knot vector
            let (kv, ord): (Cow<'_, [f64]>, usize) = match &memo {
                Some(n) if c == 0 => (Cow::Borrowed(n.u.as_slice()), n.p + 1),
                Some(n) => (Cow::Borrowed(n.v.as_slice()), n.q + 1),
                None => {
                    let (knots, mult) = bs.knots(param, None)?;
                    (Cow::Owned(full_knots(&knots, &mult)), bs.degree(param) + 1)
                }
            };
            let q = 2 * f + c;
            let xq = x.get(q).copied().unwrap_or(f64::NAN);
            let mut m = ord;
            while m + ord < kv.len() {
                let km = knot(&kv, m as isize);
                if (xq - km).abs() <= 1.0e-9 * (1.0 + km.abs()) {
                    // the face is C^(p - multiplicity) across the line: partials to that
                    // order agree on its sides
                    let mult_m = kv.iter().filter(|&&kj| kj == km).count();
                    let smooth = (partials as i64) <= (ord as i64 - 1) - mult_m as i64;
                    if smooth {
                        break;
                    }
                    let d = dir.get(q).copied().unwrap_or(f64::NAN);
                    let mut side = if d < 0.0 { -1 } else { 1 };
                    if before {
                        side = -side;
                    }
                    if let Some(sq) = sides.get_mut(q) {
                        *sq = side;
                    }
                    if (side < 0 && xq >= km) || (side > 0 && xq < km) {
                        other = true;
                    }
                    break;
                }
                m += 1;
            }
        }
    }
    Ok((sides, other))
}

/// The piece of a B-spline support a foot coordinate lies in, between two knot lines, and
/// whether the support is only C0 across each of them: a line of multiplicity at least the
/// degree, inside the domain, where the face may turn, so that a foot near it is
/// two-valued, one on each piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootPiece {
    /// The line the piece starts on.
    pub lo: f64,
    /// The line it ends on.
    pub hi: f64,
    /// Whether the face is only C0 across `lo`.
    pub lo_kink: bool,
    /// Whether the face is only C0 across `hi`.
    pub hi_kink: bool,
}

/// Whether `face` may turn across a knot line of its net: only a stored B-spline surface.
/// Every other kind is smooth by its type, though its net's knots may be full (a rational
/// circle's quarter knots are G1 lines of multiplicity 2 on a degree-2 net), and a support
/// that is a definition is solved on S, not its net, whose knot lines are the stations
/// ([`surface_partials_pinned`] takes no pin there).
#[must_use]
pub fn may_kink(face: &Surface) -> bool {
    matches!(face.kind(), SurfaceKind::BSpline(_))
}

/// Whether the net `n` turns across its knot line `kn` of direction `c` (0 a line of
/// constant u) on the line's span holding `at`, the other parameter. A knot of
/// multiplicity the degree puts the line on a control row i (the row before the knot's
/// first place in the knot vector), and the face is G1 across it exactly where
/// `det[R_{i-1}, R_i, R_{i+1}, R_i']` vanishes along the line, R the rows as homogeneous
/// curves in the other parameter and ' along it (rational nets too): on each of the line's
/// spans a polynomial of degree under `4 q`, which `4 q` points decide. The line turns on
/// that span where the determinant, enclosed in interval arithmetic from the stored net,
/// holds no 0 at one of them; a knot past the degree's multiplicity parts the face, and a
/// row the net lacks is taken as turning. A knot under the degree's multiplicity does not
/// turn.
#[must_use]
pub fn knot_line_turns(n: &Nurbs, c: usize, kn: f64, at: f64) -> bool {
    let (kv, p, count, ov, q, ocount) = if c == 0 {
        (&n.u, n.p, n.nu, &n.v, n.q, n.nv)
    } else {
        (&n.v, n.q, n.nv, &n.u, n.p, n.nu)
    };
    let m = kv.iter().filter(|&&x| x == kn).count();
    if m < p {
        return false;
    }
    if m > p {
        return true;
    }
    let Some(i) = kv
        .iter()
        .position(|&x| x == kn)
        .and_then(|f| f.checked_sub(1))
    else {
        return true;
    };
    if i == 0 || i + 1 >= count {
        return true;
    }
    let cp = |row: usize, j: usize, d: usize| -> Ivl {
        let at = if c == 0 {
            row * n.nv + j
        } else {
            j * n.nv + row
        };
        Ivl::from(n.pw.get(4 * at + d).copied().unwrap_or(f64::NAN))
    };
    let samples = 4 * q.max(1);
    {
        let kk = span(ov, q, ocount, at);
        let (a, b) = (knot(ov, kk as isize), knot(ov, kk as isize + 1));
        if a >= b {
            return false;
        }
        for l in 0..samples {
            let t = a + (b - a) * (l as f64 + 0.5) / samples as f64;
            let ders = ders_basis::<Ivl>(ov, kk, q, Ivl::from(t), 1);
            let zero = Ivl::from(0.0);
            let mut rows = [[zero; 4]; 4];
            for (jj, (&nb, &nd)) in ders
                .first()
                .into_iter()
                .flatten()
                .zip(ders.get(1).into_iter().flatten())
                .enumerate()
            {
                let j = kk + jj - q;
                for d in 0..4 {
                    for (slot, row) in [(0, i - 1), (1, i), (2, i + 1)] {
                        if let Some(x) = rows.get_mut(slot).and_then(|r| r.get_mut(d)) {
                            *x = *x + nb * cp(row, j, d);
                        }
                    }
                    if let Some(x) = rows.get_mut(3).and_then(|r| r.get_mut(d)) {
                        *x = *x + nd * cp(i, j, d);
                    }
                }
            }
            // det[R_{i-1}, R_i, R_{i+1}, R_i'] = det[R_i, R_i - R_{i-1}, R_{i+1} - R_i, R_i']
            let [before, on, after, along] = rows;
            let cols = [on, sub4(on, before), sub4(after, on), along];
            let det = det4(&cols);
            if !det.is_finite() || det.mig() > 0.0 {
                return true;
            }
        }
    }
    false
}

/// `a - b`, by components.
fn sub4(a: [Ivl; 4], b: [Ivl; 4]) -> [Ivl; 4] {
    let ([a0, a1, a2, a3], [b0, b1, b2, b3]) = (a, b);
    [a0 - b0, a1 - b1, a2 - b2, a3 - b3]
}

/// The determinant of the 4 x 4 matrix of columns `m`, by cofactors along the first.
fn det4(m: &[[Ivl; 4]; 4]) -> Ivl {
    let [[a0, a1, a2, a3], b, c, d] = *m;
    // the 3 x 3 minor of columns b, c, d without row r
    let minor = |r: usize| -> Ivl {
        let keep = |v: [Ivl; 4]| -> [Ivl; 3] {
            let [v0, v1, v2, v3] = v;
            match r {
                0 => [v1, v2, v3],
                1 => [v0, v2, v3],
                2 => [v0, v1, v3],
                _ => [v0, v1, v2],
            }
        };
        let ([b0, b1, b2], [c0, c1, c2], [d0, d1, d2]) = (keep(b), keep(c), keep(d));
        b0 * (c1 * d2 - c2 * d1) - b1 * (c0 * d2 - c2 * d0) + b2 * (c0 * d1 - c1 * d0)
    };
    a0 * minor(0) - a1 * minor(1) + a2 * minor(2) - a3 * minor(3)
}

/// The pieces [`FootPiece`] the feet `x` lie in on their supports: none for a support that
/// [`may_kink`] says cannot turn at its knots, nor for a foot on a knot line (within the
/// margin a crossing station is placed by, [`feet_on_knots`]'s), which names no piece.
///
/// # Errors
///
/// Those of a face's NURB.
pub fn foot_pieces(
    k: &Kernel,
    faces: [&Surface; 2],
    x: [f64; 4],
) -> Result<[Option<FootPiece>; 4]> {
    let mut pieces = [None; 4];
    for (f, face) in faces.into_iter().enumerate() {
        if !may_kink(face) {
            continue;
        }
        let Some(bs) = as_b_spline(k, face)? else {
            continue;
        };
        let n = NurbsMemo::of(k, &bs)?;
        for c in 0..2 {
            let (kv, p, count) = if c == 0 {
                (&n.u, n.p, n.nu)
            } else {
                (&n.v, n.q, n.nv)
            };
            let q = 2 * f + c;
            let xq = x.get(q).copied().unwrap_or(f64::NAN);
            let j = span(kv, p, count, xq);
            let (lo, hi) = (knot(kv, j as isize), knot(kv, j as isize + 1));
            let on = |kn: f64| (xq - kn).abs() <= 1.0e-9 * (1.0 + kn.abs());
            if on(lo) || on(hi) {
                continue;
            }
            // inside the domain (knots p and count bound it), of multiplicity at least p
            let (first, last) = (knot(kv, p as isize), knot(kv, count as isize));
            let kink = |kn: f64| {
                kn > first
                    && kn < last
                    && kv.iter().filter(|&&kj| kj == kn).count() >= p
                    && knot_line_turns_memo(
                        k,
                        &n,
                        c,
                        kn,
                        x.get(2 * f + 1 - c).copied().unwrap_or(f64::NAN),
                    )
            };
            if let Some(slot) = pieces.get_mut(q) {
                *slot = Some(FootPiece {
                    lo,
                    hi,
                    lo_kink: kink(lo),
                    hi_kink: kink(hi),
                });
            }
        }
    }
    Ok(pieces)
}

/// A unit vector check helper for tests and callers: `Vec3` of a `V3<f64>`.
#[must_use]
pub fn vec3(v: V3<f64>) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[cfg(test)]
#[allow(clippy::needless_range_loop)]
#[path = "station_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
