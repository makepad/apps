//! A B-spline surface refitted to new degrees with spans of one length over its own domain, and
//! the boundary rows of its net that such a refit holds exactly.
//!
//! [`refit`] is the least-squares fit through the boundary rows of The NURBS Book §9.4.3, made
//! separable: the surface is sampled at even steps of each parameter (four samples per control
//! point each way, and one more), each column of samples is fitted along u ([`approx_knots`]),
//! then each row of the result along v. The fit is linear in the samples and reproduces
//! constants (its end points are interpolated and its basis sums to one), so a boundary row of
//! the fit depends only on that boundary's samples, and every control point of the fit is an
//! affine combination of samples: a boundary in a plane, or on a line, is refitted in that plane
//! or on that line. The fit is non-rational whatever the surface is: a rational surface is sampled
//! at its points (its homogeneous points over its weights), and the fit of those is a polynomial
//! net. How close the fit is, is not claimed here: a caller certifies it
//! ([`crate::nurbs::srf_deviation::certified_distance`], or
//! [`crate::nurbs::srf_deviation::certified_rational_distance`] for a rational surface), which
//! the fit's domain allows directly, since the fit is on the surface's own domain, its ends the
//! very same numbers.
//!
//! A side the surface closes to one point (a pole: its boundary row one point, or for a rational
//! surface one point projectively) is that point in the refit too, exactly: the row's first
//! Euclidean point.
//!
//! [`held_row`] answers whether a boundary row of the surface lies in the space of a refit
//! along that boundary, and gives it there: the boundary raised to the refit's degree and refined
//! to its knots, exactly ([`elevate_degree`], [`insert_knots`]), when its knots are a part of
//! the refit's. Whether they are is read from the knots alone, before anything is raised, and
//! only the boundary is raised, never the whole net. A refit that takes that row for its own
//! boundary leaves the boundary where it was. A rational surface's boundary row is a polynomial
//! curve with the very same numbers only where every weight along it is exactly 1 (its points are
//! then its Euclidean points): such a row is held as a non-rational one, any other is not.
//!
//! Deviations: none (no upstream counterpart).

use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::math::{Vec3, EFF_ZERO_PARAM};
use crate::nurbs::crv_basic::Boundary;
use crate::nurbs::crv_fit::p1::approx_knots;
use crate::nurbs::knots::{clamped_uniform, KnotVector, Side, MAX_DEGREE};
use crate::nurbs::math::{CPoint, NOW};
use crate::nurbs::nurbs_crv::is_clamped as clamped;
use crate::nurbs::srf_basic::{clamped_collapsed_side_cpoint, CollapseBound, Direction, Surface};
use crate::nurbs::srf_deviation::patch_points;
use crate::nurbs::srf_tool::p1::insert_knots;
use crate::nurbs::srf_tool::p2::elevate_degree;

const OP: &str = "nurbs::srf_rebuild";

/// The most control points a refit makes along one direction.
pub const MAX_COUNT: usize = 4096;

/// The most control points [`uniform_on`] places knots for: a refit's samples along one
/// direction at [`MAX_COUNT`] control points ([`refit_samples`], four a point and one more), the
/// most any caller here asks for.
pub const MAX_PLACED: usize = 4 * MAX_COUNT + 1;

/// The control points a refit of `degree` with `spans` spans makes along one direction,
/// `spans + degree`; `None` for a degree of 0 or past [`MAX_DEGREE`], no spans, or a count past
/// [`MAX_COUNT`].
#[must_use]
pub fn refit_count(degree: usize, spans: usize) -> Option<usize> {
    if degree == 0 || degree > MAX_DEGREE || spans == 0 {
        return None;
    }
    spans
        .checked_add(degree)
        .filter(|c| (2..=MAX_COUNT).contains(c))
}

/// The samples a refit of `count` control points takes along one direction: four per control
/// point and one more; `None` past `usize`.
#[must_use]
pub fn refit_samples(count: usize) -> Option<usize> {
    count.checked_mul(4)?.checked_add(1)
}

/// The samples [`refit`] takes for `degree` (u, v) with `spans` (u, v) spans, rows times
/// columns; `None` where [`refit_count`] refuses either way, or past `usize`.
#[must_use]
pub fn refit_budget(degree: [usize; 2], spans: [usize; 2]) -> Option<usize> {
    let [du, dv] = degree;
    let [su, sv] = spans;
    let rows = refit_samples(refit_count(du, su)?)?;
    let columns = refit_samples(refit_count(dv, sv)?)?;
    rows.checked_mul(columns)
}

/// The clamped knot vector of `count` control points of `degree`, its spans of one length, on
/// `[a, b]`: the ends exactly `a` and `b`, each inner knot `a + (b - a) t` of the unit vector's
/// `t` ([`clamped_uniform`]).
///
/// # Errors
/// `InvalidInput` for a count past [`MAX_PLACED`] (refused before anything is allocated), ends
/// not finite or not rising, the unit vector's refusals, and knots that do not rise once placed
/// where the unit vector's rise (a domain too narrow for the count: two inner knots, or an inner
/// knot and an end, one number).
pub fn uniform_on(count: usize, degree: usize, [a, b]: [f64; 2]) -> Result<Vec<f64>> {
    if count > MAX_PLACED {
        return Err(SolidError::invalid_input(
            OP,
            "more control points than a refit places",
        ));
    }
    if !(a.is_finite() && b.is_finite() && a < b) {
        return Err(SolidError::invalid_input(
            OP,
            "a domain not finite or not rising",
        ));
    }
    let length = b - a;
    if !length.is_finite() {
        return Err(SolidError::invalid_input(
            OP,
            "a domain longer than the floating range",
        ));
    }
    let unit = clamped_uniform(count, degree)?;
    let placed: Vec<f64> = unit
        .iter()
        .map(|&t| {
            if t <= 0.0 {
                a
            } else if t >= 1.0 {
                b
            } else {
                a + length * t
            }
        })
        .collect();
    // each knot as far above the one before as the unit vector's is: equal where they repeat
    // (the clamped ends), strictly above where they rise
    let rises = unit
        .windows(2)
        .zip(placed.windows(2))
        .all(|pair| match pair {
            ([t, s], [x, y]) if t == s => x == y,
            ([_, _], [x, y]) => x < y,
            _ => false,
        });
    if !rises {
        return Err(SolidError::invalid_input(
            OP,
            "a domain too narrow for its knots",
        ));
    }
    Ok(placed)
}

/// The domain `[first, last]` of a clamped knot vector.
fn ends(knots: &[f64]) -> Result<[f64; 2]> {
    match (knots.first(), knots.last()) {
        (Some(&a), Some(&b)) => Ok([a, b]),
        _ => Err(SolidError::invalid_input(OP, "an empty knot vector")),
    }
}

/// The knots a refit of `s` to `degree` with `spans` spans is made on ([`refit`]): each way,
/// spans of one length over `s`'s own domain ([`uniform_on`]). `None` where [`refit_count`]
/// refuses either way.
///
/// # Errors
/// `InvalidInput` for knots not clamped; those of [`uniform_on`].
pub fn refit_knots(
    s: &Surface,
    degree: [usize; 2],
    spans: [usize; 2],
) -> Result<Option<[Vec<f64>; 2]>> {
    if !(clamped(s.u_knots(), s.p()) && clamped(s.v_knots(), s.q())) {
        return Err(SolidError::invalid_input(OP, "knots not clamped"));
    }
    let [du, dv] = degree;
    let [su, sv] = spans;
    let (Some(nu), Some(nv)) = (refit_count(du, su), refit_count(dv, sv)) else {
        return Ok(None);
    };
    Ok(Some([
        uniform_on(nu, du, ends(s.u_knots())?)?,
        uniform_on(nv, dv, ends(s.v_knots())?)?,
    ]))
}

/// The control points of the Bézier patches the certified bound of `s` against a surface of
/// `degree` on `knots` (u, v; on `s`'s domain) cuts each surface into ([`patch_points`]), from
/// the knots alone. A caller sizes a certificate by it before any fit, on the knots the fit will
/// have; `None` past `usize`.
#[must_use]
pub fn certificate_points(s: &Surface, degree: [usize; 2], knots: [&[f64]; 2]) -> Option<usize> {
    let [du, dv] = degree;
    let [uk, vk] = knots;
    patch_points(
        [s.u_knots(), uk],
        [s.v_knots(), vk],
        (s.p().max(du), s.q().max(dv)),
    )
}

/// The control points of the Bézier patches the certified bound of `s` against its refit to
/// `degree` with `spans` cuts each surface into ([`certificate_points`] on [`refit_knots`]),
/// before any fit: a caller bounds the certificate by it as it bounds the fit by
/// [`refit_budget`]. `None` where [`refit_count`] refuses, or past `usize`.
///
/// # Errors
/// Those of [`refit_knots`].
pub fn refit_certificate(
    s: &Surface,
    degree: [usize; 2],
    spans: [usize; 2],
) -> Result<Option<usize>> {
    Ok(refit_knots(s, degree, spans)?
        .and_then(|[uk, vk]| certificate_points(s, degree, [&uk, &vk])))
}

/// `s` refitted to `degree` (u, v) with `spans` (u, v) spans of one length each way over its own
/// domain ([`uniform_on`]): the least-squares fit through its boundary rows of its samples at
/// even steps of each parameter, four per control point each way and one more (module docs).
/// The result is on the very same domain as `s`, its knots' ends the same numbers. The work
/// polls `k`'s cancel token at each column and row it fits.
///
/// # Errors
/// `InvalidInput` for knots not clamped, a degree or span count [`refit_count`] refuses, more
/// samples than `max_samples` (rows times columns); `Cancelled` when `k` is cancelled; those of
/// the evaluation and the fits.
pub fn refit(
    k: &Kernel,
    s: &Surface,
    degree: [usize; 2],
    spans: [usize; 2],
    max_samples: usize,
) -> Result<Surface> {
    if !(clamped(s.u_knots(), s.p()) && clamped(s.v_knots(), s.q())) {
        return Err(SolidError::invalid_input(OP, "knots not clamped"));
    }
    let [du, dv] = degree;
    let [su, sv] = spans;
    let (Some(nu), Some(nv)) = (refit_count(du, su), refit_count(dv, sv)) else {
        return Err(SolidError::invalid_input(
            OP,
            "a degree or span count out of range",
        ));
    };
    let (Some(mu), Some(mv)) = (refit_samples(nu), refit_samples(nv)) else {
        return Err(SolidError::invalid_input(OP, "too many samples"));
    };
    if mu.checked_mul(mv).is_none_or(|n| n > max_samples) {
        return Err(SolidError::invalid_input(OP, "too many samples"));
    }
    let (u_domain, v_domain) = (ends(s.u_knots())?, ends(s.v_knots())?);
    // even steps: the distinct knots of a polyline of that many points
    let steps = |count: usize, domain: [f64; 2]| -> Result<Vec<f64>> {
        let knots = uniform_on(count, 1, domain)?;
        knots
            .get(1..=count)
            .map(<[f64]>::to_vec)
            .ok_or_else(|| SolidError::invalid_input(OP, "a sample count past its knots"))
    };
    let (pu, pv) = (steps(mu, u_domain)?, steps(mv, v_domain)?);
    let [uk, vk] = refit_knots(s, degree, spans)?
        .ok_or_else(|| SolidError::invalid_input(OP, "a degree or span count out of range"))?;
    // the samples, row a at u = pu[a], column b at v = pv[b]
    let mut grid: Vec<Vec<Vec3>> = Vec::new();
    for &a in &pu {
        k.check_cancelled(OP)?;
        grid.push(
            pv.iter()
                .map(|&b| s.eval(a, b, Side::Left, Side::Left))
                .collect::<Result<_>>()?,
        );
    }
    // along u, column by column: along_u[i][b] is the i-th u point of column b
    let knots_u = KnotVector::from_slice(&uk)?;
    let mut along_u: Vec<Vec<Vec3>> = (0..nu).map(|_| Vec::new()).collect();
    for b in 0..mv {
        k.check_cancelled(OP)?;
        let column: Vec<Vec3> = grid.iter().filter_map(|row| row.get(b).copied()).collect();
        let fit = approx_knots(&column, &pu, &knots_u, nu.saturating_sub(1), du)?;
        for (row, p) in along_u.iter_mut().zip(fit.cpts()) {
            row.push(Vec3::new(p.x, p.y, p.z));
        }
    }
    // then along v, row by row
    let knots_v = KnotVector::from_slice(&vk)?;
    let mut net: Vec<Vec<CPoint>> = Vec::new();
    for row in &along_u {
        k.check_cancelled(OP)?;
        let fit = approx_knots(row, &pv, &knots_v, nv.saturating_sub(1), dv)?;
        net.push(fit.cpts().to_vec());
    }
    let mut out = Surface::new(net, du, dv, uk, vk)?;
    // a side the surface closes to one point (a pole: its boundary row the very same numbers, or
    // projectively one point) stays one point: the fit of its constant samples is that point only
    // to rounding
    let [u_min, v_min, u_max, v_max] = exact_poles(s);
    let (n, m) = (out.n(), out.m());
    for (pole, at_u, index) in [
        (u_min, true, 0),
        (u_max, true, n),
        (v_min, false, 0),
        (v_max, false, m),
    ] {
        let Some(p) = pole else {
            continue;
        };
        let along = if at_u { m } else { n };
        for c in 0..=along {
            let (i, j) = if at_u { (index, c) } else { (c, index) };
            *out.cpt_mut(i, j)? = CPoint::from_point(p);
        }
    }
    // a cancel that came during the last fit stops the call, not only the next one
    k.check_cancelled(OP)?;
    Ok(out)
}

/// The point each clamped side of `s` closes to, in `[UMin, VMin, UMax, VMax]` order: where
/// every control point of the side's boundary row is the very same numbers, or for a rational
/// surface the very same point projectively ([`CollapseBound::ExactReal`]): its first Euclidean
/// point (the homogeneous point over its weight). Not within a tolerance: a distance's square
/// underflows to 0 for rows apart by less than about 1e-154, which are no pole.
fn exact_poles(s: &Surface) -> [Option<Vec3>; 4] {
    let (n, m) = (s.n(), s.m());
    let rational = s.is_rational();
    let side = |knots: &[f64],
                degree: usize,
                at_max: bool,
                count: usize,
                at: &dyn Fn(usize) -> Option<CPoint>| {
        clamped_collapsed_side_cpoint(
            knots,
            degree,
            at_max,
            None,
            count,
            at,
            rational,
            CollapseBound::ExactReal,
        )
        .map(|c| {
            if c.w == NOW {
                Vec3::new(c.x, c.y, c.z)
            } else {
                Vec3::new(c.x / c.w, c.y / c.w, c.z / c.w)
            }
        })
    };
    let (rows, columns) = (m.saturating_add(1), n.saturating_add(1));
    [
        side(s.u_knots(), s.p(), false, rows, &|j: usize| {
            s.cpt(0, j).ok()
        }),
        side(s.v_knots(), s.q(), false, columns, &|i: usize| {
            s.cpt(i, 0).ok()
        }),
        side(s.u_knots(), s.p(), true, rows, &|j: usize| s.cpt(n, j).ok()),
        side(s.v_knots(), s.q(), true, columns, &|i: usize| {
            s.cpt(i, m).ok()
        }),
    ]
}

/// The direction a boundary row along `side` runs in: the u = const sides run along v.
fn along(side: Boundary) -> Direction {
    match side {
        Boundary::Left | Boundary::Right => Direction::V,
        Boundary::Bottom | Boundary::Top => Direction::U,
    }
}

/// Each distinct value of `knots` strictly inside its ends, with how often it is there.
fn inner(knots: &[f64]) -> Vec<(f64, usize)> {
    let (Some(&a), Some(&b)) = (knots.first(), knots.last()) else {
        return Vec::new();
    };
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &k in knots.iter().filter(|&&k| k > a && k < b) {
        match out.last_mut() {
            Some((x, m)) if *x == k => *m = m.saturating_add(1),
            _ => out.push((k, 1)),
        }
    }
    out
}

/// The rounding allowed in placing a knot on the domain from `a` to `b`: eight units in the last
/// place of its largest end, or of its length where that is larger. A knot within it of another
/// is the same knot placed twice ([`held_row`] keeps a surface's own knot within it of a
/// target's), so one value stands for both.
fn placement_slack(a: f64, b: f64) -> f64 {
    8.0 * f64::EPSILON * a.abs().max(b.abs()).max(b - a)
}

/// A boundary row of a surface in a refit's space ([`held_row`]): its control points and the
/// knots they are on.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldRow {
    /// The control points, in the order of the other parameter.
    pub points: Vec<CPoint>,
    /// The knots along the row: the space's, with each of the surface's own knots at its own
    /// value (within eight units in the last place of the domain's largest end of the space's).
    pub knots: Vec<f64>,
}

/// The boundary row of `s` along `side` (its control points, in the order of the other
/// parameter) in the space of `degree` on `knots` (a clamped knot vector along that side, on the
/// same domain), when that space holds it: the row raised to `degree` and refined to `knots`
/// exactly. Whether the space holds it is decided from the knots alone (raising a degree by `t`
/// adds `t` to each interior knot's multiplicity) before anything is raised, and then only the
/// boundary row is raised and refined, as a one-span strip of the row and a copy of it: each row
/// of a net is raised and refined on its own, so the row is the very numbers raising `s` would
/// give it, at the cost of one row. A knot of `s` counts as one of `knots` within the rounding
/// of placing it ([`uniform_on`]: eight units in the last place of the domain's largest end);
/// its own value is kept, so the row is `s`'s boundary exactly on the knots returned with it,
/// which are `knots` with those values in place of the ones they matched. A caller installs the
/// row on those knots, never on `knots`. `None` when the space does not hold the row: a degree
/// of `s` above `degree`, a knot of `s` that `knots` lacks, or one more often in `s` once raised
/// than in `knots`; and for a rational `s`, a row with a weight other than exactly 1 (no
/// polynomial row is that curve with the very same numbers). A rational row of weights 1 comes
/// back non-rational, its points the very same numbers.
///
/// # Errors
/// `InvalidInput` for knots not clamped; those of the elevation and the refinement.
pub fn held_row(
    s: &Surface,
    side: Boundary,
    degree: usize,
    knots: &[f64],
) -> Result<Option<HeldRow>> {
    let dir = along(side);
    let own_degree = match dir {
        Direction::V => s.q(),
        _ => s.p(),
    };
    // clamped both ways: across the side too, or its first or last row is not its boundary
    if !(clamped(s.u_knots(), s.p()) && clamped(s.v_knots(), s.q()) && clamped(knots, degree)) {
        return Err(SolidError::invalid_input(OP, "knots not clamped"));
    }
    if own_degree > degree || !weights_one(s, side)? {
        return Ok(None);
    }
    let raise = degree - own_degree;
    let own_knots = match dir {
        Direction::V => s.v_knots(),
        _ => s.u_knots(),
    };
    // raising keeps the ends and adds `raise` to each interior knot's multiplicity, so the
    // raised knots are known before anything is raised
    let [a, b] = ends(knots)?;
    if ends(own_knots)? != [a, b] {
        return Ok(None);
    }
    let slack = placement_slack(a, b);
    let own: Vec<(f64, usize)> = inner(own_knots)
        .into_iter()
        .map(|(x, m)| (x, m.saturating_add(raise)))
        .collect();
    let target = inner(knots);
    // each own knot must be a target knot at least as often: an exact match first, then one
    // within the slack in knot order, each target knot taken by one own knot only
    let mut matched: Vec<Option<(f64, usize)>> = target.iter().map(|_| None).collect();
    let mut rounded: Vec<(f64, usize)> = Vec::new();
    for &(x, m) in &own {
        match target.iter().position(|&(y, _)| y == x) {
            Some(at) => {
                let (Some(&(_, wanted)), Some(slot)) = (target.get(at), matched.get_mut(at)) else {
                    return Ok(None);
                };
                if m > wanted {
                    return Ok(None);
                }
                *slot = Some((x, m));
            }
            None => rounded.push((x, m)),
        }
    }
    // the rounded own knots take target slots in order, decided over all of them at once
    // ([`rounded_slots`]): the first slot within the slack can break the order with a target knot
    // after it, and a later one can leave a slot before it to a knot that needs it
    let Some(taken) = rounded_slots(&target, &matched, &rounded, slack, a) else {
        return Ok(None);
    };
    for (at, (x, m)) in taken.into_iter().zip(rounded) {
        let Some(slot) = matched.get_mut(at) else {
            return Ok(None);
        };
        *slot = Some((x, m));
    }
    // the own values kept in place must still rise with the target's
    let placed: Vec<f64> = target
        .iter()
        .zip(&matched)
        .map(|(&(y, _), found)| found.map_or(y, |(x, _)| x))
        .collect();
    if placed.windows(2).any(|w| matches!(w, [p, q] if p >= q)) {
        return Ok(None);
    }
    // the knots to insert: what each target knot lacks, at the own value where there is one
    let mut insert: Vec<f64> = Vec::new();
    for (&(y, wanted), found) in target.iter().zip(&matched) {
        let (value, have) = found.unwrap_or((y, 0));
        insert.extend(std::iter::repeat_n(value, wanted.saturating_sub(have)));
    }
    // the space holds the row: raise and refine the row alone
    let strip = boundary_strip(s, side)?;
    let raised = if raise > 0 {
        elevate_degree(&strip, raise, dir)?
    } else {
        strip
    };
    let refined = if insert.is_empty() {
        raised
    } else {
        insert_knots(&raised, &insert, dir)?
    };
    let count = knots.len().saturating_sub(degree.saturating_add(1));
    let (row, refined_knots): (Vec<CPoint>, &[f64]) = match dir {
        Direction::V => (refined.row(0)?.to_vec(), refined.v_knots()),
        _ => (
            (0..=refined.n())
                .map(|i| refined.cpt(i, 0))
                .collect::<Result<_>>()?,
            refined.u_knots(),
        ),
    };
    if row.len() != count || refined_knots.len() != knots.len() {
        return Err(SolidError::invalid_input(
            OP,
            "a refined row of another length than its knots",
        ));
    }
    Ok(Some(HeldRow {
        points: row,
        knots: refined_knots.to_vec(),
    }))
}

/// The target slots the rounded own knots `own` take ([`held_row`]), one each, in order, so that
/// own knot `j` is within `slack` of its slot's value, the slot wants it at least as often as it
/// is there, the slot is not one an exact match holds already (`fixed`), and the knots placed
/// rise from `start`: an own knot in each slot it takes, the target's own value in every other.
/// `None` where no such slots exist.
///
/// A walk of the slots in order, each state the own knots placed so far and whether the slot
/// before took one (which says the value placed there), each step keeping the target's value
/// where it rises or placing the next own knot where it may go. Each state remembers the one
/// it came from, so the slots are read back from the end. An own knot is placed only within the
/// slack of a slot, so a state whose next own knot no later slot comes within the slack of is
/// dropped, and the states alive at a slot are the few own knots near it.
fn rounded_slots(
    target: &[(f64, usize)],
    fixed: &[Option<(f64, usize)>],
    own: &[(f64, usize)],
    slack: f64,
    start: f64,
) -> Option<Vec<usize>> {
    use std::collections::BTreeMap;
    // each state reached at a slot: (own knots placed, whether this slot took one), with the
    // state it came from
    let mut steps: Vec<BTreeMap<(usize, bool), (usize, bool)>> = Vec::new();
    let mut alive: Vec<(usize, bool)> = vec![(0, false)];
    for (i, &(y, wanted)) in target.iter().enumerate() {
        let free = fixed.get(i).is_some_and(Option::is_none);
        let mut next: BTreeMap<(usize, bool), (usize, bool)> = BTreeMap::new();
        for &(j, took) in &alive {
            // the value placed in the slot before: the last own knot placed, the target's, or
            // the domain's start
            let before = if took {
                own.get(j.checked_sub(1)?)?.0
            } else {
                match i.checked_sub(1) {
                    Some(k) => target.get(k)?.0,
                    None => start,
                }
            };
            if y > before {
                next.entry((j, false)).or_insert((j, took));
            }
            let fits = |&(x, m): &(f64, usize)| {
                free && (x - y).abs() <= slack && m <= wanted && x > before
            };
            if own.get(j).is_some_and(fits) {
                next.entry((j.saturating_add(1), true)).or_insert((j, took));
            }
        }
        // an own knot below every later slot's reach is lost
        if let Some(&(later, _)) = target.get(i.saturating_add(1)) {
            next.retain(|&(j, _), _| own.get(j).is_none_or(|&(x, _)| later - x <= slack));
        }
        if next.is_empty() {
            return None;
        }
        alive = next.keys().copied().collect();
        steps.push(next);
    }
    let mut at = alive.into_iter().find(|&(j, _)| j == own.len())?;
    let mut slots = vec![0_usize; own.len()];
    for (i, step) in steps.iter().enumerate().rev() {
        let &before = step.get(&at)?;
        if at.1 {
            *slots.get_mut(at.0.checked_sub(1)?)? = i;
        }
        at = before;
    }
    Some(slots)
}

/// The boundary row of `s` along `side` as a surface of its own: the row and a copy of it, one
/// straight span across on `s`'s own domain that way, the row's degree and knots along it as
/// `s`'s. Its first row (u = const sides) or first column (v = const sides) is the boundary, and
/// raising or refining it along the boundary does to that row exactly what doing so to `s` does
/// to `s`'s boundary row, since each row of a net is raised and refined on its own.
fn boundary_strip(s: &Surface, side: Boundary) -> Result<Surface> {
    let across = |k: &[f64]| ends(k).map(|[a, b]| vec![a, a, b, b]);
    match side {
        Boundary::Left | Boundary::Right => {
            let i = if side == Boundary::Left { 0 } else { s.n() };
            let row: Vec<CPoint> = s.row(i)?.iter().map(polynomial).collect();
            Surface::new(
                vec![row.clone(), row],
                1,
                s.q(),
                across(s.u_knots())?,
                s.v_knots().to_vec(),
            )
        }
        Boundary::Bottom | Boundary::Top => {
            let j = if side == Boundary::Bottom { 0 } else { s.m() };
            let net = (0..=s.n())
                .map(|i| s.cpt(i, j).map(|c| vec![polynomial(&c), polynomial(&c)]))
                .collect::<Result<Vec<_>>>()?;
            Surface::new(net, s.p(), 1, s.u_knots().to_vec(), across(s.v_knots())?)
        }
    }
}

/// `c` as a non-rational point: itself where it is one, and its homogeneous coordinates (the very
/// same numbers as its Euclidean ones) where its weight is exactly 1. Only rows
/// [`weights_one`] passes are read through it.
fn polynomial(c: &CPoint) -> CPoint {
    if c.w == 1.0 {
        CPoint::new(c.x, c.y, c.z, NOW)
    } else {
        *c
    }
}

/// Whether every control point of `s`'s boundary row along `side` is non-rational or of weight
/// exactly 1, so the row is a polynomial curve with the very same numbers ([`held_row`]).
fn weights_one(s: &Surface, side: Boundary) -> Result<bool> {
    let one = |c: &CPoint| c.w == NOW || c.w == 1.0;
    match side {
        Boundary::Left => Ok(s.row(0)?.iter().all(one)),
        Boundary::Right => Ok(s.row(s.n())?.iter().all(one)),
        Boundary::Bottom => (0..=s.n()).try_fold(true, |all, i| Ok(all && one(&s.cpt(i, 0)?))),
        Boundary::Top => (0..=s.n()).try_fold(true, |all, i| Ok(all && one(&s.cpt(i, s.m())?))),
    }
}

/// `knots`, a knot vector, carried affinely onto the domain of `onto` (its first knot to its
/// last), the other way round for `reversed`: each knot at the same place along the domain,
/// measured from its end for `reversed`, the result rising. A row on `knots` and the same row
/// on the result (reversed for `reversed`) are one curve. Each end knot is `onto`'s end exactly,
/// and an interior knot is within rounding of its place. Where the domains are the same and
/// `reversed` is not set, it is `knots` itself, exactly. `None` where the new domain cannot hold
/// them: a knot not finite there, or rounding that merges two distinct knots (a span lost) or
/// splits a repeated one, so the knots would no longer describe the same spans.
///
/// # Errors
/// `InvalidInput` for knot vectors of different lengths, or a domain with no length.
pub fn knots_onto(knots: &[f64], onto: &[f64], reversed: bool) -> Result<Option<Vec<f64>>> {
    if knots.len() != onto.len() {
        return Err(SolidError::invalid_input(
            OP,
            "knot vectors of different lengths",
        ));
    }
    let [first, last] = ends(knots)?;
    let [a, b] = ends(onto)?;
    if !(last > first && b > a) {
        return Err(SolidError::invalid_input(OP, "a domain with no length"));
    }
    if !reversed && first == a && last == b {
        return Ok(Some(knots.to_vec()));
    }
    let (span, to) = (last - first, b - a);
    let place = |k: f64| {
        if k == first {
            if reversed {
                b
            } else {
                a
            }
        } else if k == last {
            if reversed {
                a
            } else {
                b
            }
        } else if reversed {
            a + to * ((last - k) / span)
        } else {
            a + to * ((k - first) / span)
        }
    };
    // the source in the order the result reads it, and the result
    let source: Vec<f64> = if reversed {
        knots.iter().rev().map(|&k| -k).collect()
    } else {
        knots.to_vec()
    };
    let out: Vec<f64> = if reversed {
        knots.iter().rev().map(|&k| place(k)).collect()
    } else {
        knots.iter().map(|&k| place(k)).collect()
    };
    // every step kept: a rise stays a rise, a repeat stays a repeat
    let kept = out.iter().all(|k| k.is_finite())
        && source
            .windows(2)
            .zip(out.windows(2))
            .all(|(s, o)| matches!((s, o), ([s0, s1], [o0, o1]) if (s0 < s1) == (o0 < o1) && (s0 == s1) == (o0 == o1)));
    Ok(kept.then_some(out))
}

/// Whether knot vectors `a` and `b` are one up to an affine map (`b` reversed for `reversed`):
/// each knot's place along its domain is the same on both to the kernel's zero for parameters
/// ([`EFF_ZERO_PARAM`]), as the seam check asks of two rows that are one curve.
///
/// `false` where `b` cannot be carried onto `a`'s domain ([`knots_onto`]).
///
/// # Errors
/// Those of [`knots_onto`].
pub fn knots_match(a: &[f64], b: &[f64], reversed: bool) -> Result<bool> {
    let [first, last] = ends(a)?;
    let span = last - first;
    let Some(mapped) = knots_onto(b, a, reversed)? else {
        return Ok(false);
    };
    Ok(a.iter()
        .zip(&mapped)
        .all(|(&x, &y)| (x - y).abs() <= EFF_ZERO_PARAM * span))
}

#[cfg(test)]
#[path = "srf_rebuild_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
