//! A certified enclosure `[lo, hi]` of the signed area of a closed loop of planar NURBS
//! curves, and the area's sign decided from it (not upstream).
//!
//! The loop is the curves in turn, each taken forwards or backwards, and the straight
//! segments from each curve's end to the next one's start (the last back to the first):
//! a closed curve, whatever gaps its curves leave. Its signed area (positive counter-
//! clockwise, each point counted by its winding number) is, by Green's theorem,
//! `oint (x - x0) dy` for any `x0`; `x0` is taken at the loop's first point, so no term
//! carries the loop's distance from the origin.
//!
//! - **Pieces.** On a polynomial piece of a curve (one knot span) the integrand
//!   `f(t) = (x(t) - x0) y'(t)` is a Taylor model on a cell `[a, b]` of the span [1, 2]:
//!   its Taylor polynomial of degree `ORDER - 1` at the cell's middle `m`, every
//!   coefficient enclosed at `m` (the curve's derivatives there, [`curve_derivs_over`],
//!   rounded interval arithmetic, [`Ivl`]) and integrated exactly, plus the Lagrange
//!   remainder `|f^(ORDER)| / ORDER! int |t - m|^ORDER`, the derivative enclosed over the
//!   whole cell. On a polynomial (non-rational) piece the derivatives past its degree are
//!   0 and the remainder vanishes: the cell is exact up to rounding.
//! - **Closing segments.** From `P` to `Q`, `((P_x - x0) + (Q_x - x0)) (Q_y - P_y) / 2`
//!   exactly, with `P` and `Q` the curves' end points enclosed.
//!
//! The enclosure refines the cell of widest enclosure, one bisection at a time, until the
//! sign is decided (the enclosure excludes 0), or [`CELL_BUDGET`] cells are spent, or no
//! cell is left to cut; then the sign is [`LoopAreaSign::Undecided`]. A loop whose area is
//! 0 (a curve and its way back, two equal lobes of opposite sense) never decides: every
//! enclosure holds its area.
//!
//! References: [1] G. F. Corliss, L. B. Rall, Adaptive, self-validating numerical
//! quadrature, *SIAM J. Sci. Stat. Comput.* 8(5) (1987); [2] K. Makino, M. Berz, Taylor
//! models and other validated functional inclusion methods, *Int. J. Pure Appl. Math.* 4
//! (2003).
//!
//! - **Lifted loops.** [`lifted_loop_area_sign`] takes each curve translated by a
//!   constant `(sx, sy)`, each given as an interval that holds it (a loop on a periodic
//!   surface, its trims moved by whole periods to close across the seam), without
//!   rewriting the curve: the translation enters only the integrand's `x - x0`, as
//!   `x - (x0 - sx)` with `x0 - sx` enclosed, and the curve's ends, enclosed as `p + s`;
//!   `y'` does not change. So the enclosure holds the area of the exact translated loop. A
//!   curve with no translation (the point interval 0) is computed as by [`loop_area_sign`].
//!
//! Deviations: none (not upstream). Bounded work: at most [`CELL_BUDGET`] cells and
//! [`MAX_DEPTH`] bisections of one cell, no recursion (a work list ordered by width, then by
//! insertion), the kernel's cancel token polled every 64 cells.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::blend::fillet_section::certificate::{curve_derivs_over, NurbsCurve};
use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::knot;
use crate::kernel::Kernel;
use crate::{Result, SolidError};

const OP: &str = "mass::loop_area";

/// The degree of a cell's remainder: its Taylor polynomial has degree `ORDER - 1`.
pub const ORDER: usize = 8;

/// The cells past which an enclosure is no longer refined. A bound on the work of one
/// decision, not fitted to a case: a loop whose area is not near 0 decides on its starting
/// cells or within a few bisections of each (the quarter annulus of radius 1e4 and width
/// 1e-3, area 15.7 against a box of 1e8, takes under a hundred).
pub const CELL_BUDGET: usize = 1 << 12;

/// The most bisections from a starting cell to one of its cells: past it a cell is kept
/// as it is.
pub const MAX_DEPTH: u32 = 60;

/// An enclosure of a loop's signed area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopArea {
    /// A lower bound of the area.
    pub lo: f64,
    /// An upper bound of the area.
    pub hi: f64,
    /// Cells evaluated, the starting ones included.
    pub cells: usize,
}

/// A loop's signed area's sign, with the enclosure that decides it (or does not).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopAreaSign {
    /// The area is above 0 (`lo > 0`): the loop runs counter-clockwise.
    Positive(LoopArea),
    /// The area is below 0 (`hi < 0`): the loop runs clockwise.
    Negative(LoopArea),
    /// The enclosure holds 0 (or is not finite) when the budget is spent or no cell is
    /// left to cut.
    Undecided(LoopArea),
}

/// One cell of a curve piece.
#[derive(Clone, Copy, Debug)]
struct Cell {
    /// The curve.
    curve: usize,
    /// Its knot span.
    span: usize,
    /// The parameter range.
    a: f64,
    b: f64,
    depth: u32,
    /// The enclosure of `int (x - x0) y' dt` over `[a, b]`, signed by the curve's sense.
    enc: Ivl,
}

/// `1 / n!`, enclosed.
fn inverse_factorial(n: usize) -> Ivl {
    let mut f = 1.0_f64;
    for i in 2..=n {
        f *= i as f64; // exact through 22!
    }
    Ivl::from(1.0) / Ivl::from(f)
}

/// `C(n, i)`, exact for the orders used here.
fn binomial(n: usize, i: usize) -> f64 {
    let mut c = 1.0_f64;
    for j in 1..=i {
        c = c * (n - j + 1) as f64 / j as f64;
    }
    c
}

/// `int x^i` over `[xl, xh]`, enclosed.
fn moment(xl: Ivl, xh: Ivl, i: usize) -> Ivl {
    let mut a = Ivl::from(1.0);
    let mut b = Ivl::from(1.0);
    for _ in 0..=i {
        a = a * xh;
        b = b * xl;
    }
    (a - b) / Ivl::from((i + 1) as f64)
}

/// `int |x|^i` over `[xl, xh]` (`xl <= 0 <= xh`), enclosed.
fn abs_moment(xl: Ivl, xh: Ivl, i: usize) -> Ivl {
    let mut a = Ivl::from(1.0);
    let mut b = Ivl::from(1.0);
    let nl = Ivl::from(0.0) - xl;
    for _ in 0..=i {
        a = a * xh;
        b = b * nl;
    }
    (a + b) / Ivl::from((i + 1) as f64)
}

/// The `n`-th derivative of `f = (x - x0) y'` from the curve's derivatives `d` (to order
/// `n + 1`), by Leibniz's rule.
fn f_derivative(d: &[V3<Ivl>], x0: Ivl, n: usize) -> Ivl {
    let x = |i: usize| {
        let xi = d.get(i).map_or(Ivl::whole(), |v| v.x);
        if i == 0 {
            xi - x0
        } else {
            xi
        }
    };
    let y = |i: usize| d.get(i).map_or(Ivl::whole(), |v| v.y);
    let mut s = Ivl::from(0.0);
    for i in 0..=n {
        s = s + Ivl::from(binomial(n, i)) * x(i) * y(n - i + 1);
    }
    s
}

/// The enclosure of `int (x - x0) y' dt` over `[a, b]` on the curve's piece `span`.
fn piece_integral(cn: &NurbsCurve, span: usize, a: f64, b: f64, x0: Ivl) -> Result<Ivl> {
    let m = 0.5 * (a + b);
    let at_m = curve_derivs_over(cn, Ivl::from(m), ORDER + 1, Some(span))?;
    let over = curve_derivs_over(cn, Ivl::new(a, b), ORDER + 1, Some(span))?;
    let (xl, xh) = (Ivl::from(a) - Ivl::from(m), Ivl::from(b) - Ivl::from(m));
    let mut sum = Ivl::from(0.0);
    for j in 0..ORDER {
        sum = sum + f_derivative(&at_m, x0, j) * inverse_factorial(j) * moment(xl, xh, j);
    }
    let top = f_derivative(&over, x0, ORDER);
    let r = Ivl::from(top.mag()) * inverse_factorial(ORDER) * abs_moment(xl, xh, ORDER);
    // a NaN magnitude (an unbounded derivative) makes the remainder the whole line
    let r = if r.hi.is_nan() { Ivl::whole() } else { r };
    Ok(sum + Ivl::new(-r.hi, r.hi))
}

/// The polynomial pieces of a curve: `(span, start, end)` for every non-empty knot span.
fn curve_spans(cn: &NurbsCurve) -> Vec<(usize, f64, f64)> {
    let mut out = Vec::new();
    for k in cn.p..cn.n {
        let (a, b) = (knot(&cn.u, k as isize), knot(&cn.u, k as isize + 1));
        if a < b {
            out.push((k, a, b));
        }
    }
    out
}

/// The curve's start and end points `(x, y)`, enclosed.
fn ends(cn: &NurbsCurve) -> Result<([Ivl; 2], [Ivl; 2])> {
    let spans = curve_spans(cn);
    let (Some(&(k0, a, _)), Some(&(k1, _, b))) = (spans.first(), spans.last()) else {
        return Err(SolidError::invalid_input(OP, "a curve with no knot span"));
    };
    let point = |k: usize, t: f64| -> Result<[Ivl; 2]> {
        let d = curve_derivs_over(cn, Ivl::from(t), 0, Some(k))?;
        let p = d
            .first()
            .ok_or_else(|| SolidError::invalid_input(OP, "a curve point not evaluated"))?;
        Ok([p.x, p.y])
    };
    Ok((point(k0, a)?, point(k1, b)?))
}

/// [`LoopAreaMemo`]'s cap on the words its keys hold (8 bytes each): past it the memo
/// starts again. A guard on memory only: clearing the memo changes no result.
const LOOP_AREA_MEMO_WORDS: usize = 1 << 20;

/// The memo of loop area signs a kernel keeps (not upstream): [`loop_area_sign`]'s result
/// for each loop it certified, by every bit of the loop's input (each curve's degree,
/// knots and homogeneous control points, and its sense). The certificate is a function of
/// that input alone (the kernel is read only for its cancel token), so a hit returns, to
/// the bit, what certifying the loop again returns. A body's check certifies each face's
/// loops twice (both of its pointer checks), and the checks of a body and of the bodies
/// made from it meet the same loops again; each is certified once. Only a certificate that
/// finished is kept (a cancelled one is not). [`Kernel::memoize_curve_caches`] turns it
/// off, with the curve cache memo.
///
/// Since a sign is a function of the loop's bits alone, kernels may share one memo
/// ([`crate::kernel::SharedMemos`], [`LoopAreaMemo::shared`]): a loop one kernel certified
/// is then answered on every kernel holding it, with the same certificate.
#[derive(Debug, Default)]
pub struct LoopAreaMemo(std::sync::Arc<std::sync::Mutex<LoopAreaSigns>>);

/// The signs a [`LoopAreaMemo`] keeps, by loop.
#[derive(Debug, Default)]
struct LoopAreaSigns {
    signs: std::collections::HashMap<Vec<u64>, LoopAreaSign>,
    words: usize,
}

impl LoopAreaMemo {
    /// The signs, locked; a panic elsewhere while they were held left only whole entries
    /// (each insert is one), so they are read on.
    fn lock(&self) -> std::sync::MutexGuard<'_, LoopAreaSigns> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The loops the memo keeps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().signs.len()
    }

    /// Whether it keeps none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().signs.is_empty()
    }

    /// A memo holding the same signs as this one: what either certifies, both answer.
    #[must_use]
    pub fn shared(&self) -> LoopAreaMemo {
        LoopAreaMemo(std::sync::Arc::clone(&self.0))
    }
}

/// The memo key of a loop: every bit of its input, each curve's sense, degree and counts
/// first so that no two inputs share a key.
fn memo_key(curves: &[(&NurbsCurve, bool)]) -> Vec<u64> {
    let mut key = Vec::new();
    for &(cn, forwards) in curves {
        key.push(u64::from(forwards));
        key.push(cn.p as u64);
        key.push(cn.n as u64);
        key.push(cn.u.len() as u64);
        key.push(cn.pw.len() as u64);
        key.extend(cn.u.iter().map(|x| x.to_bits()));
        key.extend(cn.pw.iter().map(|x| x.to_bits()));
    }
    key
}

/// The certified signed area of the closed loop of `curves` (each `(curve, forwards)`) and
/// the straight segments joining each curve's end to the next one's start, and its sign
/// (see the module). A loop the kernel certified before is answered from its memo
/// ([`LoopAreaMemo`]), to the bit as certifying it again.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for no curves or a curve with no knot span;
/// [`SolidError::Cancelled`] when the kernel's cancel token fires.
pub fn loop_area_sign(k: &Kernel, curves: &[(&NurbsCurve, bool)]) -> Result<LoopAreaSign> {
    if !k.memoize_curve_caches || curves.is_empty() {
        return certify(k, curves);
    }
    let key = memo_key(curves);
    if let Some(&hit) = k.loop_area_memo.borrow().lock().signs.get(&key) {
        return Ok(hit);
    }
    let sign = certify(k, curves)?;
    let shared = k.loop_area_memo.borrow();
    let mut memo = shared.lock();
    if memo.words + key.len() > LOOP_AREA_MEMO_WORDS {
        memo.signs.clear();
        memo.words = 0;
    }
    memo.words += key.len();
    memo.signs.insert(key, sign);
    Ok(sign)
}

/// [`loop_area_sign`] computed: the certificate itself.
fn certify(k: &Kernel, curves: &[(&NurbsCurve, bool)]) -> Result<LoopAreaSign> {
    area_sign(k, curves, &[])
}

/// [`loop_area_sign`] of the loop with curve `i` translated by a vector in `shifts[i]`
/// (intervals `(sx, sy)` holding it; no translation for a curve past the end of `shifts`),
/// enclosed for the exact translation (see the module).
///
/// # Errors
///
/// As [`loop_area_sign`].
pub fn lifted_loop_area_sign(
    k: &Kernel,
    curves: &[(&NurbsCurve, bool)],
    shifts: &[(Ivl, Ivl)],
) -> Result<LoopAreaSign> {
    area_sign(k, curves, shifts)
}

/// `p + s` enclosed, `p` unchanged where `s` is the point interval 0.
fn shifted(p: [Ivl; 2], s: (Ivl, Ivl)) -> [Ivl; 2] {
    let zero = Ivl::from(0.0);
    let [x, y] = p;
    [
        if s.0 == zero { x } else { x + s.0 },
        if s.1 == zero { y } else { y + s.1 },
    ]
}

/// [`lifted_loop_area_sign`]; [`loop_area_sign`] with no shifts.
fn area_sign(
    k: &Kernel,
    curves: &[(&NurbsCurve, bool)],
    shifts: &[(Ivl, Ivl)],
) -> Result<LoopAreaSign> {
    let zero = Ivl::from(0.0);
    let shift = |i: usize| shifts.get(i).copied().unwrap_or((zero, zero));
    if curves.is_empty() {
        return Err(SolidError::invalid_input(OP, "a loop with no curves"));
    }
    // each curve's start and end in the loop's direction
    let mut loop_ends = Vec::new();
    for (i, &(cn, forwards)) in curves.iter().enumerate() {
        let (s, e) = ends(cn)?;
        let (s, e) = (shifted(s, shift(i)), shifted(e, shift(i)));
        loop_ends.push(if forwards { (s, e) } else { (e, s) });
    }
    let x0 = Ivl::from(loop_ends.first().map_or(f64::NAN, |(s, _)| s[0].mid()));
    if x0.lo.is_nan() {
        return Ok(LoopAreaSign::Undecided(LoopArea {
            lo: f64::NEG_INFINITY,
            hi: f64::INFINITY,
            cells: 0,
        }));
    }

    // the closing segments, from each curve's end to the next one's start
    let mut fixed = Ivl::from(0.0);
    for ((_, p), (q, _)) in loop_ends.iter().zip(loop_ends.iter().cycle().skip(1)) {
        fixed = fixed + ((p[0] - x0) + (q[0] - x0)) * (q[1] - p[1]) * Ivl::from(0.5);
    }

    let mut cells: Vec<Cell> = Vec::new();
    let mut alive: Vec<bool> = Vec::new();
    let mut heap: BinaryHeap<(u64, Reverse<usize>)> = BinaryHeap::new();
    let push = |cells: &mut Vec<Cell>,
                alive: &mut Vec<bool>,
                heap: &mut BinaryHeap<(u64, Reverse<usize>)>,
                curve: usize,
                span: usize,
                a: f64,
                b: f64,
                depth: u32|
     -> Result<()> {
        let (cn, forwards) = curves
            .get(curve)
            .copied()
            .ok_or_else(|| SolidError::invalid_input(OP, "a cell of no curve"))?;
        // (x + sx) - x0 = x - (x0 - sx)
        let sx = shift(curve).0;
        let x0 = if sx == zero { x0 } else { x0 - sx };
        let mut enc = piece_integral(cn, span, a, b, x0)?;
        if !forwards {
            enc = Ivl::new(-enc.hi, -enc.lo);
        }
        let w = enc.hi - enc.lo;
        // the widest first; an unbounded or undefined one before every bounded one
        let key = if w >= 0.0 { w } else { f64::INFINITY };
        heap.push((key.to_bits(), Reverse(cells.len())));
        cells.push(Cell {
            curve,
            span,
            a,
            b,
            depth,
            enc,
        });
        alive.push(true);
        Ok(())
    };
    for (ci, &(cn, _)) in curves.iter().enumerate() {
        for (span, a, b) in curve_spans(cn) {
            push(&mut cells, &mut alive, &mut heap, ci, span, a, b, 0)?;
        }
    }

    let total = |cells: &[Cell], alive: &[bool]| {
        let mut sum = fixed;
        for (c, &on) in cells.iter().zip(alive) {
            if on {
                sum = sum + c.enc;
            }
        }
        sum
    };
    loop {
        let t = total(&cells, &alive);
        let area = LoopArea {
            lo: t.lo,
            hi: t.hi,
            cells: cells.len(),
        };
        // written so that a NaN end decides nothing
        if t.lo > 0.0 && t.hi.is_finite() {
            return Ok(LoopAreaSign::Positive(area));
        }
        if t.hi < 0.0 && t.lo.is_finite() {
            return Ok(LoopAreaSign::Negative(area));
        }
        if cells.len() >= CELL_BUDGET {
            return Ok(LoopAreaSign::Undecided(area));
        }
        // cut the widest cell that can be cut
        let cut = loop {
            let Some((_, Reverse(i))) = heap.pop() else {
                break None;
            };
            let Some(c) = cells.get(i).copied() else {
                continue;
            };
            let tm = 0.5 * (c.a + c.b);
            if c.depth < MAX_DEPTH && c.a < tm && tm < c.b {
                break Some((i, c, tm));
            }
        };
        let Some((i, c, tm)) = cut else {
            return Ok(LoopAreaSign::Undecided(area));
        };
        if let Some(on) = alive.get_mut(i) {
            *on = false;
        }
        push(
            &mut cells,
            &mut alive,
            &mut heap,
            c.curve,
            c.span,
            c.a,
            tm,
            c.depth + 1,
        )?;
        push(
            &mut cells,
            &mut alive,
            &mut heap,
            c.curve,
            c.span,
            tm,
            c.b,
            c.depth + 1,
        )?;
        if cells.len() % 64 < 2 {
            k.check_cancelled(OP)?;
        }
    }
}

#[cfg(test)]
#[path = "loop_area_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
