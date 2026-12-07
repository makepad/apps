//! The convexity programme of a fill whose patches move along one direction e, affine in
//! their unknowns (the fork's `sm_SbGraphG1`'s sides and sector conditions, moved out of
//! [`super::graph`] unchanged so that a fill of any order calls them).
//!
//! For a patch `P + H e` with its projection P fixed, the curvature determinants `l`, `m`,
//! `n` are affine in the heights H and the side `o` of its normal is fixed
//! ([`super::certify::affine_fundamentals`]); nothing here depends on the patches' degrees or
//! on the fill's order. The body stays convex where `s [[l, m], [m, n]]` is positive
//! semidefinite on every patch: [`sector_conditions`] are linear sufficient conditions for it
//! on the Bernstein coefficient matrices of each patch's pieces (sector conditions over
//! directions on a half turn, and a patch's own singular direction where it has one), as
//! `C t >= b` in the free unknowns t. Rows with no free unknown in them (a patch's rows fixed
//! by its data: a G2 patch's rows along a round or a face, where `K = 0`) are left to the
//! certificate ([`super::certify::certified_convex`]).

use super::certify::{affine_fundamentals, t_make, t_nonneg, t_pieces, t_scale, AffinePatch};
use super::qp::QpRows;
use super::{el, el_mut, el_ref, past_table, smax, tensor_elevate, Tensor};
use crate::error::Result;
use crate::math::det;
use crate::math::{Vec3, PI};
use core::cell::Cell;

/// `SM_SB_GRAPH_LEVELS`: the sector conditions' halvings.
pub(super) const GRAPH_LEVELS: usize = 1;
/// `SM_SB_GRAPH_DIRECTIONS`: their directions over a half turn.
pub(super) const GRAPH_DIRECTIONS: usize = 16;

/// A patch's curvature determinants as affine functions of the unknowns, and its side.
pub(super) struct PatchCurvatures {
    /// `l`, `m`, `n` at the unknowns 0.
    pub q0: [Tensor; 3],
    /// Each unknown's share in `l`, `m`, `n` (in the patch's `index` order).
    pub qj: [Vec<Tensor>; 3],
    /// The sign of `o` over the whole patch (1 or -1), certified.
    pub side: f64,
}

/// Each patch's curvature determinants, affine in its unknowns, and the side its normal
/// faces: `o` of one sign, certified to `1e-12` of its scale halving up to `depth` times.
/// `Ok(Err(p))`: patch p's `o` is not certified of one sign (the fill folds).
pub(super) fn patch_curvatures(
    patches: &[AffinePatch],
    e: Vec3,
    depth: usize,
) -> Result<core::result::Result<Vec<PatchCurvatures>, usize>> {
    let mut out = Vec::with_capacity(patches.len());
    for (p, patch) in patches.iter().enumerate() {
        let af = affine_fundamentals(patch, e)?;
        let mut neg_o = af.o.clone();
        for x in &mut neg_o.c {
            *x = -*x;
        }
        let d_o = 1.0e-12 * t_scale(&af.o);
        let s = if t_nonneg(&af.o, d_o, depth)? == 1 {
            1.0
        } else if t_nonneg(&neg_o, d_o, depth)? == 1 {
            -1.0
        } else {
            0.0
        };
        if s == 0.0 {
            return Ok(Err(p));
        }
        out.push(PatchCurvatures {
            q0: af.q0,
            qj: af.qj,
            side: s,
        });
    }
    Ok(Ok(out))
}

/// The sector conditions `C t >= b` (`c` row-major, `free` columns), held `1e-12` of each
/// patch's scale inside.
pub(super) struct SectorConditions {
    /// `C`, row-major.
    pub c: Vec<f64>,
    /// `b`.
    pub b: Vec<f64>,
}

/// A patch's affine curvature pieces, before expanding them into sector rows.
struct SectorPatch {
    start: usize,
    end: usize,
    coefficients: usize,
    weights: Vec<[f64; 3]>,
    side: f64,
    scale: f64,
    inside: f64,
    pc0: Vec<Vec<Tensor>>,
    /// The free components' coefficients, laid out so that one piece's coefficient `i` of
    /// component `k` over every unknown `f` is one run: `pcf[k * free + f][piece].c[i]` at
    /// `((piece * coefficients + i) * 3 + k) * free + f` ([`SectorPatch::free_run`]).
    pcf: Vec<f64>,
}

impl SectorPatch {
    /// Coefficient `i` of affine piece `piece` of curvature component `k`, for each of the
    /// `free` unknowns in order.
    fn free_run(&self, free: usize, piece: usize, i: usize, k: usize) -> Result<&[f64]> {
        let start = piece
            .checked_mul(self.coefficients)
            .and_then(|n| n.checked_add(i))
            .and_then(|n| n.checked_mul(3))
            .and_then(|n| n.checked_add(k))
            .and_then(|n| n.checked_mul(free))
            .ok_or_else(past_table)?;
        let end = start.checked_add(free).ok_or_else(past_table)?;
        self.pcf.get(start..end).ok_or_else(past_table)
    }
}

/// Sector rows generated from the affine curvature pieces only when needed.
///
/// Slots follow patch, piece, coefficient, direction, pair order, including slots
/// whose row has no free height. Removing those slots gives exactly the stored
/// programme's row order, so an equal-slack tie selects the same constraint.
pub(super) struct SectorRows {
    free: usize,
    slots: usize,
    patches: Vec<SectorPatch>,
    rows_built: Cell<usize>,
}

impl SectorRows {
    /// An empty programme with `free` unknown heights.
    pub(super) fn new(free: usize) -> Self {
        Self {
            free,
            slots: 0,
            patches: Vec::new(),
            rows_built: Cell::new(0),
        }
    }

    /// Keep one patch's affine pieces and direction weights, not its expanded rows.
    ///
    /// `inside` is the caller's already evaluated inward margin: the planar fill
    /// uses `1e-12 * scale`, the curved fill `1e-12 * strict.factor * scale`.
    /// `theta` includes its closing direction (first angle plus pi).
    pub(super) fn add_patch(
        &mut self,
        theta: &[f64],
        side: f64,
        scale: f64,
        inside: f64,
        pc0: Vec<Vec<Tensor>>,
        pcf: &[Vec<Tensor>],
    ) -> Result<()> {
        let free_components = self.free.checked_mul(3).ok_or_else(past_table)?;
        if pc0.len() != 3 || pcf.len() != free_components || theta.len() < 2 {
            return Err(past_table());
        }
        let first = el_ref(&pc0, 0)?;
        let pieces = first.len();
        let coefficients = first.first().map_or(0, |t| t.c.len());
        for component in pc0.iter().chain(pcf) {
            if component.len() != pieces || component.iter().any(|t| t.c.len() != coefficients) {
                return Err(past_table());
            }
        }
        let mut weights = Vec::new();
        for angles in theta.windows(2) {
            let ta = el(angles, 0)?;
            let (c0, s0) = (det::cos(ta), det::sin(ta));
            for pair in 0..2 {
                let (c1, s1) = if pair == 0 {
                    (c0, s0)
                } else {
                    let tb = el(angles, 1)?;
                    (det::cos(tb), det::sin(tb))
                };
                weights.push([c0 * c1, c0 * s1 + s0 * c1, s0 * s1]);
            }
        }
        let count = pieces
            .checked_mul(coefficients)
            .and_then(|n| n.checked_mul(weights.len()))
            .ok_or_else(past_table)?;
        let end = self.slots.checked_add(count).ok_or_else(past_table)?;
        let mut runs = Vec::new();
        for piece in 0..pieces {
            for i in 0..coefficients {
                for k in 0..3_usize {
                    for f in 0..self.free {
                        let component = k
                            .checked_mul(self.free)
                            .and_then(|v| v.checked_add(f))
                            .ok_or_else(past_table)?;
                        runs.push(el(&el_ref(el_ref(pcf, component)?, piece)?.c, i)?);
                    }
                }
            }
        }
        self.patches.push(SectorPatch {
            start: self.slots,
            end,
            coefficients,
            weights,
            side,
            scale,
            inside,
            pc0,
            pcf: runs,
        });
        self.slots = end;
        Ok(())
    }
}

impl QpRows for SectorRows {
    fn slot_count(&self) -> usize {
        self.slots
    }

    fn rows_built(&self) -> usize {
        self.rows_built.get()
    }

    fn violated(
        &self,
        y: &[f64],
        tol: f64,
        taken: &[bool],
        native: bool,
    ) -> Result<Vec<(f64, usize)>> {
        if y.len() != self.free || taken.len() != self.slots {
            return Err(past_table());
        }
        // Bound both evaluation orders, including normalization and the final
        // dot product. The generous issue-specified relative bound is used only
        // when it dominates a gamma bound for this programme's operation count.
        // Each affine component uses n products and n sums; each exact row uses
        // three weighted terms per unknown, normalization, and n products/sums
        // for its slack. 16*n+64 exceeds either path length. Four gamma factors
        // allow both evaluation errors and rounding of the absolute accumulation.
        // Positive dmax preserves the sign; the native correction is nonnegative.
        // The raw/y size guards prevent intermediate overflow in the alternative
        // normalized evaluation order.
        // An absolute floor covers gradual underflow; exceptional arithmetic
        // always goes through the original normalized-row calculation below.
        let operations = 16.0 * self.free as f64 + 64.0;
        let roundoff = operations * f64::EPSILON;
        let y_size = y.iter().fold(0.0, |sum, v| sum + v.abs());
        let cheap = tol >= 0.0
            && roundoff < 0.5
            && 4.0 * roundoff / (1.0 - roundoff) <= 1.0e-10
            && y_size.is_finite()
            && y_size < f64::MAX / 16.0;
        let mut out = Vec::new();
        let mut scratch = Vec::new();
        for patch in &self.patches {
            let mut slot = patch.start;
            for piece in 0..el_ref(&patch.pc0, 0)?.len() {
                for i in 0..patch.coefficients {
                    let mut value = [0.0; 3];
                    let mut magnitude = [0.0; 3];
                    let mut raw_scale = 0.0;
                    let mut regular = cheap && patch.side.abs() == 1.0;
                    if cheap {
                        for k in 0..3 {
                            let c = el(&el_ref(el_ref(&patch.pc0, k)?, piece)?.c, i)?;
                            regular &= c.is_finite() && c.abs() <= f64::MAX / 16.0;
                            let mut v = c;
                            let mut a = c.abs();
                            for (&c, &yf) in patch.free_run(self.free, piece, i, k)?.iter().zip(y) {
                                regular &= c.is_finite() && c.abs() <= f64::MAX / 16.0;
                                raw_scale = smax(raw_scale, c.abs());
                                let term = yf * c;
                                v += term;
                                a += term.abs();
                            }
                            *el_mut(&mut value, k)? = v;
                            *el_mut(&mut magnitude, k)? = a;
                        }
                    }
                    for w in &patch.weights {
                        let current = slot;
                        slot = slot.checked_add(1).ok_or_else(past_table)?;
                        if *taken.get(current).ok_or_else(past_table)? {
                            continue;
                        }
                        let mut v = 0.0;
                        let mut a = patch.inside.abs();
                        if cheap {
                            for (k, &wk) in w.iter().enumerate() {
                                let weight = patch.side * wk;
                                v += weight * el(&value, k)?;
                                a += weight.abs() * el(&magnitude, k)?;
                            }
                            v -= patch.inside;
                        }
                        // Division by dmax can itself underflow. In unnormalized
                        // units its absolute error also scales with dmax, which
                        // is at most six times the largest affine coefficient.
                        let underflow = operations
                            * f64::MIN_POSITIVE
                            * (1.0 + raw_scale)
                            * (1.0 + y_size)
                            * 8.0;
                        let bound = 1.0e-10 * a + underflow;
                        if regular
                            && w.iter().all(|v| v.is_finite() && v.abs() <= 2.0)
                            && v.is_finite()
                            && a.is_finite()
                            && v > bound
                        {
                            continue;
                        }
                        let Some(b) = self.row(current, &mut scratch)? else {
                            continue;
                        };
                        let mut slack = -b;
                        let mut size = b.abs();
                        for (&c, &yf) in scratch.iter().zip(y) {
                            let term = c * yf;
                            slack += term;
                            if native {
                                size += term.abs();
                            }
                        }
                        if native {
                            slack += (y.len() + 1) as f64 * f64::EPSILON * size;
                        }
                        if slack < -tol {
                            out.push((slack, current));
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn row(&self, slot: usize, scratch: &mut Vec<f64>) -> Result<Option<f64>> {
        let patch = self
            .patches
            .iter()
            .find(|patch| slot >= patch.start && slot < patch.end)
            .ok_or_else(past_table)?;
        self.rows_built.set(self.rows_built.get().saturating_add(1));
        let local = slot.checked_sub(patch.start).ok_or_else(past_table)?;
        let directions = patch.weights.len();
        let coefficient = local.checked_div(directions).ok_or_else(past_table)?;
        let piece = coefficient
            .checked_div(patch.coefficients)
            .ok_or_else(past_table)?;
        let i = coefficient
            .checked_rem(patch.coefficients)
            .ok_or_else(past_table)?;
        let w = el_ref(
            &patch.weights,
            local.checked_rem(directions).ok_or_else(past_table)?,
        )?;
        let mut cst = 0.0;
        let mut dmax = 0.0;
        for (k, &wk) in w.iter().enumerate() {
            cst += patch.side * wk * el(&el_ref(el_ref(&patch.pc0, k)?, piece)?.c, i)?;
        }
        let [w0, w1, w2] = *w;
        let r0 = patch.free_run(self.free, piece, i, 0)?;
        let r1 = patch.free_run(self.free, piece, i, 1)?;
        let r2 = patch.free_run(self.free, piece, i, 2)?;
        scratch.resize(self.free, 0.0);
        for (((rf, &c0), &c1), &c2) in scratch.iter_mut().zip(r0).zip(r1).zip(r2) {
            // the three components in order, as a sum over `w`
            let mut s = 0.0;
            s += patch.side * w0 * c0;
            s += patch.side * w1 * c1;
            s += patch.side * w2 * c2;
            *rf = s;
            dmax = smax(dmax, s.abs());
        }
        if !(dmax > 1.0e-11 * patch.scale) {
            return Ok(None);
        }
        for rf in scratch {
            *rf /= dmax;
        }
        Ok(Some((-cst + patch.inside) / dmax))
    }
}

/// Common affine curvature preparation, before independent dense or streamed row assembly.
pub(super) struct SectorPieces {
    /// Sorted half-turn fan, including its closing direction.
    pub theta: Vec<f64>,
    /// Largest coefficient magnitude before the particular/free substitution.
    pub scale: f64,
    /// Curvature components at the particular solution, split into pieces.
    pub pc0: Vec<Vec<Tensor>>,
    /// Curvature components per free direction, in component-major order.
    pub pcf: Vec<Vec<Tensor>>,
}

/// Elevate curvature components, substitute the affine solution and split into pieces.
/// Signs and inward margins belong to the caller; the curved fill supplies its own
/// curvature components without changing its strict margin or row assembly.
pub(super) fn sector_pieces(
    indices: &[usize],
    q0p: &[Tensor],
    qjp: &[Vec<Tensor>],
    kp: f64,
    yp: &[f64],
    zn: &[Vec<f64>],
    free: usize,
) -> Result<SectorPieces> {
    let mut theta: Vec<f64> = (0..GRAPH_DIRECTIONS)
        .map(|k| PI * k as f64 / GRAPH_DIRECTIONS as f64)
        .collect();
    if kp >= 0.0 {
        theta.push(kp);
    }
    theta.sort_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
    theta.push(el(&theta, 0)? + PI);
    let (mut big_p, mut big_q) = (0, 0);
    for t in q0p {
        big_p = if big_p > t.p { big_p } else { t.p };
        big_q = if big_q > t.q { big_q } else { t.q };
    }
    let mut pc0: Vec<Vec<Tensor>> = vec![Vec::new(); 3];
    let components = free.checked_mul(3).ok_or_else(past_table)?;
    let mut pcf: Vec<Vec<Tensor>> = vec![Vec::new(); components];
    let mut scale = 0.0;
    for k in 0..3 {
        let q0k = el_ref(q0p, k)?;
        let mut s0 = tensor_elevate(q0k, big_p, big_q)?;
        let mut sf = vec![t_make(big_p, big_q); free];
        let qjk = el_ref(qjp, k)?;
        for (t, &u) in indices.iter().enumerate() {
            let sj = tensor_elevate(el_ref(qjk, t)?, big_p, big_q)?;
            scale = smax(scale, t_scale(&sj));
            let ypu = el(yp, u)?;
            for (s0i, &sji) in s0.c.iter_mut().zip(&sj.c) {
                *s0i += ypu * sji;
            }
            for (f, sff) in sf.iter_mut().enumerate() {
                let z = el(el_ref(zn, f)?, u)?;
                if z == 0.0 {
                    continue;
                }
                for (sfi, &sji) in sff.c.iter_mut().zip(&sj.c) {
                    *sfi += z * sji;
                }
            }
        }
        scale = smax(scale, t_scale(q0k));
        *el_mut(&mut pc0, k)? = t_pieces(&s0, GRAPH_LEVELS)?;
        for (f, sff) in sf.iter().enumerate() {
            let component = k
                .checked_mul(free)
                .and_then(|v| v.checked_add(f))
                .ok_or_else(past_table)?;
            *el_mut(&mut pcf, component)? = t_pieces(sff, GRAPH_LEVELS)?;
        }
    }
    Ok(SectorPieces {
        theta,
        scale,
        pc0,
        pcf,
    })
}

/// Prepare the planar fill's affine pieces for lazy sector-row generation.
pub(super) fn sector_rows(
    patches: &[AffinePatch],
    curvatures: &[PatchCurvatures],
    kernel: &[f64],
    yp: &[f64],
    zn: &[Vec<f64>],
    free: usize,
) -> Result<SectorRows> {
    let mut rows = SectorRows::new(free);
    for (p, patch) in patches.iter().enumerate() {
        let SectorPieces {
            theta,
            scale,
            pc0,
            pcf,
        } = sector_pieces(
            &patch.index,
            &el_ref(curvatures, p)?.q0,
            &el_ref(curvatures, p)?.qj,
            el(kernel, p)?,
            yp,
            zn,
            free,
        )?;
        rows.add_patch(
            &theta,
            el_ref(curvatures, p)?.side,
            scale,
            1.0e-12 * scale,
            pc0,
            &pcf,
        )?;
    }
    Ok(rows)
}

/// The sector conditions on every patch's pieces' coefficient matrices, over the free
/// unknowns t (the unknowns `y = y_particular + sum_f t_f basis[f]`): `kernel[p]` a direction
/// (in `[0, pi)`) where patch p's second fundamental form is forced singular, or negative.
pub(super) fn sector_conditions(
    patches: &[AffinePatch],
    curvatures: &[PatchCurvatures],
    kernel: &[f64],
    yp: &[f64],
    zn: &[Vec<f64>],
    free: usize,
) -> Result<SectorConditions> {
    let mut cm: Vec<f64> = Vec::new();
    let mut bv: Vec<f64> = Vec::new();
    for (p, patch) in patches.iter().enumerate() {
        let SectorPieces {
            theta,
            scale,
            pc0,
            pcf,
        } = sector_pieces(
            &patch.index,
            &el_ref(curvatures, p)?.q0,
            &el_ref(curvatures, p)?.qj,
            el(kernel, p)?,
            yp,
            zn,
            free,
        )?;
        let sp = el_ref(curvatures, p)?.side;
        let mut row_t = vec![0.0; free];
        let pc00 = el_ref(&pc0, 0)?;
        for pc in 0..pc00.len() {
            for i in 0..el_ref(pc00, pc)?.c.len() {
                for a in 0..theta.len() - 1 {
                    for pair in 0..2 {
                        let ta = el(&theta, a)?;
                        let (c0, s0) = (det::cos(ta), det::sin(ta));
                        let (c1, s1) = if pair == 0 {
                            (c0, s0)
                        } else {
                            let tb = el(&theta, a + 1)?;
                            (det::cos(tb), det::sin(tb))
                        };
                        let w = [c0 * c1, c0 * s1 + s0 * c1, s0 * s1];
                        let mut cst = 0.0;
                        let mut dmax = 0.0;
                        for (k, &wk) in w.iter().enumerate() {
                            cst += sp * wk * el(&el_ref(el_ref(&pc0, k)?, pc)?.c, i)?;
                        }
                        for (f, rf) in row_t.iter_mut().enumerate() {
                            let mut s = 0.0;
                            for (k, &wk) in w.iter().enumerate() {
                                s += sp * wk * el(&el_ref(el_ref(&pcf, k * free + f)?, pc)?.c, i)?;
                            }
                            *rf = s;
                            dmax = smax(dmax, s.abs());
                        }
                        if !(dmax > 1.0e-11 * scale) {
                            continue; // no free height in it: the certificate decides it
                        }
                        for &rf in &row_t {
                            cm.push(rf / dmax);
                        }
                        bv.push((-cst + 1.0e-12 * scale) / dmax); // held a little inside
                    }
                }
            }
        }
    }
    Ok(SectorConditions { c: cm, b: bv })
}

#[cfg(test)]
#[path = "convexity_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
