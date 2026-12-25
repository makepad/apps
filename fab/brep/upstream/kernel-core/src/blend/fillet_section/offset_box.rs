//! Enclosures of an offset surface `Q(u, v) = S(u, v) + d (S_u x S_v) / |S_u x S_v|` and
//! its partial derivatives up to second order over a UV box of its base NURBS net, in
//! outward-rounded [`Ivl`] arithmetic.
//!
//! Not upstream. Built on [`partials_over_piece`] and [`partials_hull`] so UV-lift
//! certification ([`crate::surface::surface::exact_pieces::certified_lift`]) shares the G^n
//! certificate's interval and rational B-spline machinery with zero duplicate interval type
//! or heuristic rounding slack.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use super::certificate::partials_hull;
use super::interval::Ivl;
use super::series::{v_add, v_hull, v_scale, v_sub, V3, VZ};
use super::station::{Nurbs, Partials};
use crate::error::{Result, SolidError};
use crate::geom::nurbs_enclosure::{partials_over_piece, Shift};

const OP: &str = "blend::fillet_section::offset_box";

/// Whether a homogeneous control-point array `pw` (`(x w, y w, z w, w)` per point) is rational
/// (non-constant positive weights) and lies far enough from the origin along at least one
/// coordinate axis that uncentred rational enclosures lose significant accuracy:
/// `|mid_c| >= 512` and `|mid_c| > 4 * max(span_c, 1)` for some axis `c`.
///
/// Checking per-axis prevents an unbounded ruling extent (such as a canonical cylinder's
/// `±INFINITE_PARAMETER` axis) from masking a far-origin cross-section, while non-rational arrays
/// (`w_min == w_max`, where `w' = 0`) and near-origin geometry stay bit-exact with uncentred
/// (`Shift::None`) enclosures.
pub(crate) fn pw_is_far_from_origin(pw: &[f64]) -> bool {
    let (mut min_x, mut min_y, mut min_z) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y, mut max_z) =
        (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let (mut min_w, mut max_w) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut any = false;
    for p in pw.chunks_exact(4) {
        let &[x, y, z, w] = p else {
            return false;
        };
        if !(w.is_finite() && w > 0.0) {
            return false;
        }
        let (px, py, pz) = (x / w, y / w, z / w);
        if !(px.is_finite() && py.is_finite() && pz.is_finite()) {
            return false;
        }
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        min_z = min_z.min(pz);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
        max_z = max_z.max(pz);
        min_w = min_w.min(w);
        max_w = max_w.max(w);
        any = true;
    }
    if !any || min_w >= max_w {
        return false;
    }
    let axis_far = |lo: f64, hi: f64| {
        let span = hi - lo;
        let mid = 0.5 * (lo + hi);
        span.is_finite() && mid.is_finite() && mid.abs() >= 512.0 && mid.abs() > 4.0 * span.max(1.0)
    };
    axis_far(min_x, max_x) || axis_far(min_y, max_y) || axis_far(min_z, max_z)
}

#[inline]
fn v_dot(a: V3<Ivl>, b: V3<Ivl>) -> Ivl {
    (a.x * b.x + a.y * b.y) + a.z * b.z
}

#[inline]
fn v_cross(a: V3<Ivl>, b: V3<Ivl>) -> V3<Ivl> {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

/// The partials `Q[a][b]`, `a + b <= lk` (`lk <= 2`), of the offset surface
/// `Q(u, v) = S(u, v) + d (S_u x S_v) / |S_u x S_v|` on one polynomial piece `(ku, kv)` of
/// `net` over `[ua, ub] x [va, vb]`, enclosed in [`Ivl`].
///
/// The differential formulas match [`crate::surface::offset_surface::OffsetSurface`]
/// (`EvaluatePlainOrSimple`), evaluated in rounded intervals from `net`'s partials up to
/// order `lk + 1`. Where `|S_u x S_v|` is not proved strictly positive over the box (for
/// example across a wide circular quadrant before halving, or at a pole), `1 / |S_u x S_v|`
/// evaluates to [`Ivl::whole`], which no finite tolerance passes and therefore forces
/// subdivision on smooth spans.
///
/// # Errors
///
/// [`SolidError::PortInvariant`] when `lk > 2`; those of [`partials_over_piece`].
#[allow(clippy::too_many_arguments)]
pub fn offset_partials_over_piece(
    net: &Nurbs,
    d: Ivl,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
) -> Result<Partials<Ivl>> {
    offset_and_base_partials_over_piece(net, d, ku, kv, ua, ub, va, vb, lk).map(|(q, _)| q)
}

/// [`offset_partials_over_piece`] with the base surface's partials it is built from: those
/// of `S` up to order `lk + 1` (up to `lk` for an offset of exactly zero, `Q = S`).
///
/// # Errors
///
/// Those of [`offset_partials_over_piece`].
#[allow(clippy::too_many_arguments)]
pub fn offset_and_base_partials_over_piece(
    net: &Nurbs,
    d: Ivl,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
) -> Result<(Partials<Ivl>, Partials<Ivl>)> {
    let shift = if pw_is_far_from_origin(&net.pw) && !(ua == ub && va == vb) {
        Shift::Middle
    } else {
        Shift::None
    };
    offset_and_base_partials_over_piece_shifted(net, d, ku, kv, ua, ub, va, vb, lk, shift)
}

/// [`offset_and_base_partials_over_piece`] with an explicit rational-quotient `shift`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn offset_and_base_partials_over_piece_shifted(
    net: &Nurbs,
    d: Ivl,
    ku: usize,
    kv: usize,
    ua: f64,
    ub: f64,
    va: f64,
    vb: f64,
    lk: usize,
    shift: Shift,
) -> Result<(Partials<Ivl>, Partials<Ivl>)> {
    if lk > 2 {
        return Err(SolidError::port_invariant(
            OP,
            "offset partials requested past second order",
        ));
    }
    // Exact-zero offset identity (Q = S), not a tolerance.
    if d.lo == 0.0 && d.hi == 0.0 {
        let s = partials_over_piece(net, ku, kv, ua, ub, va, vb, lk, None, shift)?;
        return Ok((s.clone(), s));
    }
    let b = partials_over_piece(net, ku, kv, ua, ub, va, vb, lk + 1, None, shift)?;
    Ok((offset_of_base(&b, d, lk), b))
}

/// The partials `Q[a][b]`, `a + b <= lk` (`lk <= 2`), of the offset `Q = S + d n` from the
/// base's partials `b` up to order `lk + 1` over one box, by the formulas of
/// [`offset_and_base_partials_over_piece`], whatever encloses `b` (a NURBS net's piece, or a
/// blend's definition, #20432). An entry of `b` that is missing reads as zero, so `b` must hold
/// every order up to `lk + 1`.
pub(crate) fn offset_of_base(b: &Partials<Ivl>, d: Ivl, lk: usize) -> Partials<Ivl> {
    let s = b.at(0, 0);
    let bu = b.at(1, 0);
    let bv = b.at(0, 1);
    let c = v_cross(bu, bv);
    let m_len = v_dot(c, c).sqrt();
    let inv_len = Ivl::from(1.0) / m_len;
    let n = v_scale(c, inv_len);

    let mut out = Partials::default();
    out.set(0, 0, v_add(s, v_scale(n, d)));
    if lk == 0 {
        return out;
    }

    let b20 = b.at(2, 0);
    let b11 = b.at(1, 1);
    let b02 = b.at(0, 2);

    let cu = v_add(v_cross(b20, bv), v_cross(bu, b11));
    let mu = v_dot(n, cu);
    let nu = v_scale(v_sub(cu, v_scale(n, mu)), inv_len);
    out.set(1, 0, v_add(bu, v_scale(nu, d)));

    let cv = v_add(v_cross(b11, bv), v_cross(bu, b02));
    let mv = v_dot(n, cv);
    let nv = v_scale(v_sub(cv, v_scale(n, mv)), inv_len);
    out.set(0, 1, v_add(bv, v_scale(nv, d)));
    if lk == 1 {
        return out;
    }

    let two = Ivl::from(2.0);
    let b30 = b.at(3, 0);
    let b21 = b.at(2, 1);
    let b12 = b.at(1, 2);
    let b03 = b.at(0, 3);

    let cuu = v_add(
        v_add(v_cross(b30, bv), v_cross(v_scale(b20, two), b11)),
        v_cross(bu, b21),
    );
    let muu = (v_dot(cu, cu) + v_dot(c, cuu) - mu * mu) * inv_len;
    let nuu = v_scale(
        v_sub(v_sub(cuu, v_scale(nu, two * mu)), v_scale(n, muu)),
        inv_len,
    );
    out.set(2, 0, v_add(b20, v_scale(nuu, d)));

    let cuv = v_add(v_add(v_cross(b21, bv), v_cross(b20, b02)), v_cross(bu, b12));
    let muv = (v_dot(cu, cv) + v_dot(c, cuv) - mu * mv) * inv_len;
    let nuv = v_scale(
        v_sub(
            v_sub(v_sub(cuv, v_scale(nv, mu)), v_scale(nu, mv)),
            v_scale(n, muv),
        ),
        inv_len,
    );
    out.set(1, 1, v_add(b11, v_scale(nuv, d)));

    let cvv = v_add(
        v_add(v_cross(b12, bv), v_cross(v_scale(b11, two), b02)),
        v_cross(bu, b03),
    );
    let mvv = (v_dot(cv, cv) + v_dot(c, cvv) - mv * mv) * inv_len;
    let nvv = v_scale(
        v_sub(v_sub(cvv, v_scale(nv, two * mv)), v_scale(n, mvv)),
        inv_len,
    );
    out.set(0, 2, v_add(b02, v_scale(nvv, d)));
    out
}

/// The offset surface's partials to total order `lk` (`lk <= 2`) over every part of the box
/// `pu` x `pv`, each on its own polynomial piece ([`offset_partials_over_piece`]), hulled
/// ([`partials_hull`]).
///
/// # Errors
///
/// Those of [`offset_partials_over_piece`]; [`SolidError::PortInvariant`] for an empty box.
pub fn offset_partials_over_parts(
    net: &Nurbs,
    d: Ivl,
    pu: &[(f64, f64, usize)],
    pv: &[(f64, f64, usize)],
    lk: usize,
) -> Result<Partials<Ivl>> {
    let mut out: Option<Partials<Ivl>> = None;
    for &(ua, ub, ku) in pu {
        for &(va, vb, kv) in pv {
            let p = offset_partials_over_piece(net, d, ku, kv, ua, ub, va, vb, lk)?;
            out = Some(match out {
                None => p,
                Some(h) => partials_hull(h, &p, lk),
            });
        }
    }
    out.ok_or_else(|| SolidError::port_invariant(OP, "an offset UV box without parts"))
}

/// Symmetric interval `[-x.mag(), +x.mag()]` componentwise, holding `v` and `-v`.
fn v_sym(v: V3<Ivl>) -> V3<Ivl> {
    let sym = |x: Ivl| {
        let m = x.mag();
        if m.is_nan() {
            Ivl::whole()
        } else {
            Ivl::new(-m, m)
        }
    };
    V3 {
        x: sym(v.x),
        y: sym(v.y),
        z: sym(v.z),
    }
}

fn unit_normal_over_parts(
    net: &Nurbs,
    pu: &[(f64, f64, usize)],
    pv: &[(f64, f64, usize)],
) -> Result<V3<Ivl>> {
    let mut out: Option<V3<Ivl>> = None;
    let far = pw_is_far_from_origin(&net.pw);
    for &(ua, ub, ku) in pu {
        for &(va, vb, kv) in pv {
            let shift = if far && !(ua == ub && va == vb) {
                Shift::Middle
            } else {
                Shift::None
            };
            let b = partials_over_piece(net, ku, kv, ua, ub, va, vb, 1, None, shift)?;
            let m = v_cross(b.at(1, 0), b.at(0, 1));
            let inv_l = Ivl::from(1.0) / v_dot(m, m).sqrt();
            let n = v_scale(m, inv_l);
            out = Some(match out {
                None => n,
                Some(h) => v_hull(h, n),
            });
        }
    }
    out.ok_or_else(|| SolidError::port_invariant(OP, "an offset surface UV box without parts"))
}

/// Encloses the total jump of `Q(u, v)` across any multiplicity-`p` inner `u`-knot strictly
/// crossed by `pu` and any multiplicity-`q` inner `v`-knot strictly crossed by `pv`.
///
/// Across a knot of multiplicity strictly below the degree, `net` is at least `C^1`, so
/// `S_u x S_v` and `Q` are continuous (`|S_u x S_v| = 0` already forces [`Ivl::whole`] in
/// [`offset_partials_over_piece`]) and contribute zero jump. Across a knot of multiplicity
/// equal to the degree (`mult == p` or `mult == q`, where `S` itself is identically `C^0`
/// continuous across the knot line), `Q_after - Q_before = d (n_after - n_before)` is
/// enclosed directly in [`Ivl`] with no heuristic slack: when `mono_u` (resp. `mono_v`) holds
/// on the parameter span, the curve crosses each such knot at most once, contributing
/// `v_sym(d (n_after - n_before))`; when the coordinate is not proved monotonic (or
/// `mult > degree`), returns `Ok(None)` so the caller uses the unconditional direct range
/// enclosure on that span.
///
/// # Errors
///
/// Those of [`partials_over_piece`].
pub fn offset_crossed_knot_jumps(
    net: &Nurbs,
    d: Ivl,
    pu: &[(f64, f64, usize)],
    pv: &[(f64, f64, usize)],
    mono_u: bool,
    mono_v: bool,
) -> Result<Option<V3<Ivl>>> {
    // Exact-zero offset identity (Q = S), not a tolerance.
    if d.lo == 0.0 && d.hi == 0.0 {
        return Ok(Some(VZ));
    }
    let mut jump = VZ;
    for (&(ua, ub, ku_l), &(uc, ud, ku_r)) in pu.iter().zip(pu.iter().skip(1)) {
        if !(ua < ub && ub == uc && uc < ud) {
            continue;
        }
        let mult = net.u.iter().filter(|&&k| k == ub).count();
        if mult < net.p {
            continue;
        }
        if mult > net.p || !mono_u {
            return Ok(None);
        }
        let n_l = unit_normal_over_parts(net, &[(ub, ub, ku_l)], pv)?;
        let n_r = unit_normal_over_parts(net, &[(ub, ub, ku_r)], pv)?;
        jump = v_add(jump, v_sym(v_scale(v_sub(n_r, n_l), d)));
    }
    for (&(va, vb, kv_l), &(vc, vd, kv_r)) in pv.iter().zip(pv.iter().skip(1)) {
        if !(va < vb && vb == vc && vc < vd) {
            continue;
        }
        let mult = net.v.iter().filter(|&&k| k == vb).count();
        if mult < net.q {
            continue;
        }
        if mult > net.q || !mono_v {
            return Ok(None);
        }
        let n_l = unit_normal_over_parts(net, pu, &[(vb, vb, kv_l)])?;
        let n_r = unit_normal_over_parts(net, pu, &[(vb, vb, kv_r)])?;
        jump = v_add(jump, v_sym(v_scale(v_sub(n_r, n_l), d)));
    }
    Ok(Some(jump))
}

#[cfg(test)]
#[path = "offset_box_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
