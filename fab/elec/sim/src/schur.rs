//! Fast's Schur step (`Solver::try_schur_solve`): a transient step whose only moving devices are
//! a few nonlinear ones (the active transistors of a drum voice's gate) solved as a dense
//! `m x m` Newton on top of the factor the last converged Newton left, by the Woodbury identity.
//!
//! The snapshot splits the iterating instances into `D_N`, the active nonlinear ones on the `m`
//! unknowns `N` they touch, and `D_L`, the rest, which stand on the lines the factor holds (as a
//! direct step's do). The factored matrix is `A_0 = A_base + E_N J_0 E_N^T`, `J_0` being `D_N`'s
//! block in it. With `r_L(t)` the linear rest's right-hand side, the step's system
//! `A_base x + r_L(t) + E_N (f_N(x_N) + a0 q_N(x_N)) = 0` is
//!
//! `x = x^(0) - Z di_N(x_N)`, with `x^(0) = -A_0^-1 r_L(t)`, `Z = A_0^-1 E_N` and
//! `di_N = f_N + a0 q_N - J_0 x_N`,
//!
//! so `x_N` solves the dense `Phi(x_N) = x_N - x^(0)_N + Z_NN di_N(x_N) = 0`, and the whole `x`
//! follows from it by `m` AXPYs. One triangular solve per step (`x^(0)`), `m` per snapshot
//! (`Z`), no second sparse factor: `A_LL` alone may be singular (a voltage source on a base).
//! `D_L`'s guards (`Bank::affine_guard`) at the reconstructed `x` decide whether the step stands;
//! otherwise `D_N`'s iteration history is put back and Newton solves the step as before.
//! Exact never takes one.
//!
//! `N` holds only the unknowns the devices touch nonlinearly (`Bank::schur_unks`: a transistor's
//! internal nodes, not the pins behind its constant series resistances), and `D_N` only the
//! devices that conduct or did lately (`Bank::schur_active`). `dJ = J_N - J_0` is block diagonal
//! by device, so `Phi` and its Jacobian `I + Z_NN dJ` cost `O(m nnz)`; that Jacobian's factor is
//! kept across iterations and steps as a chord while the iterations contract, and a step starts
//! from the exact evaluation at the last step's solution when the predictor lies within Newton's
//! tolerance of it.

use crate::sparse::Lu;
use crate::stamp::{Bank, EvalCx, Unk};
use crate::tiers::TierPlan;

pub const SCHUR_MAX_M: usize = 32;
pub const SCHUR_INNER_ITL: usize = 48;
/// The snapshot's conditioning bound on `max |Z_NN J_0|`.
const SCHUR_COND: f64 = 1e7;
/// `local_of` for an unknown outside `N` (or ground).
const OUTSIDE: u16 = u16::MAX;
/// The longest run of converged Newton solves a failing snapshot's successors skip
/// (`SchurState::backoff`), as a direct step's (`DirectState`).
const MAX_BACKOFF: u32 = 32;

/// An active nonlinear device instance placed inside the Schur kernel `D_N`.
#[derive(Clone, Copy, Debug)]
pub struct SchurDev {
    pub bank: u16,
    pub inst: u32,
}

/// Local dense stamp target for evaluating `D_N` devices directly into an `m`-dim system
/// without touching the full sparse `Solver` vectors.
pub struct LocalStamps<'a> {
    pub m: usize,
    /// Maps global unknown `u in 0..=n` -> local index `0..m` (or `u16::MAX` if GND/unmapped).
    pub local_of: &'a [u16],
    /// Dense row-major `m x m` conductance matrix `G_N`.
    pub g: &'a mut [f64],
    /// Dense row-major `m x m` capacitance matrix `C_N`.
    pub c: &'a mut [f64],
    /// Length-`m` current vector `f_N(x_N)`.
    pub f: &'a mut [f64],
    /// Length-`m` charge vector `q_N(x_N)`.
    pub q: &'a mut [f64],
    pub noncon: u32,
}

impl LocalStamps<'_> {
    /// The local index of unknown `u`, or None outside `N` (ground included).
    #[inline(always)]
    pub fn local(&self, u: Unk) -> Option<usize> {
        let l = self.local_of[u as usize];
        (l != OUTSIDE).then_some(l as usize)
    }
    /// Adds `v` to `G_N` at the unknowns `(r, c)`; nothing where either is outside `N`.
    #[inline(always)]
    pub fn add_g(&mut self, r: Unk, c: Unk, v: f64) {
        if let (Some(r), Some(c)) = (self.local(r), self.local(c)) {
            self.g[r * self.m + c] += v;
        }
    }
    #[inline(always)]
    pub fn add_c(&mut self, r: Unk, c: Unk, v: f64) {
        if let (Some(r), Some(c)) = (self.local(r), self.local(c)) {
            self.c[r * self.m + c] += v;
        }
    }
    /// A current `i` leaving node a and entering node b.
    #[inline(always)]
    pub fn i2(&mut self, a: Unk, b: Unk, i: f64) {
        if let Some(a) = self.local(a) {
            self.f[a] += i;
        }
        if let Some(b) = self.local(b) {
            self.f[b] -= i;
        }
    }
    /// A charge `q` on node a, `-q` on node b.
    #[inline(always)]
    pub fn q2(&mut self, a: Unk, b: Unk, q: f64) {
        if let Some(a) = self.local(a) {
            self.q[a] += q;
        }
        if let Some(b) = self.local(b) {
            self.q[b] -= q;
        }
    }
}

#[derive(Clone, Default)]
pub struct SchurState {
    /// Schur steps are allowed at all (`Solver::set_schur`; on by default).
    pub on: bool,
    pub valid: bool,
    pub a0: f64,
    pub gmin: f64,
    pub state_gen: u64,
    /// Number of active nonlinear unknowns (`1 <= m <= SCHUR_MAX_M`).
    pub m: usize,
    /// Global unknown indices (1-based) of the `m` unknowns in `N`.
    pub nodes: Vec<u32>,
    /// Inverse map `global_unk -> local_idx` (`u16::MAX` if in `L` or GND).
    pub local_of: Vec<u16>,
    /// Devices in `D_N` (active BJTs).
    pub devs: Vec<SchurDev>,
    /// Per iterating bank `b`: subset of `plan.iterate[b]` that belong to `D_L` (NOT in `D_N`),
    /// guarded after reconstruction.
    pub dl_iter: Vec<Vec<u32>>,
    /// Constant linear/affine RHS of `D_L` ONLY (i.e. with `D_N` subtracted out):
    /// `b_L_const = f_L_nontimed(x_snap) - G_base * x_snap` (length `n + 1`).
    pub b_l_const: Vec<f64>,
    /// Constant linear/affine charge of `D_L` ONLY:
    /// `d_L_const = q_L_nontimed(x_snap) - C_base * x_snap` (length `n + 1`).
    pub d_l_const: Vec<f64>,
    /// Snapshot nonlinear Jacobian `J_0 = G_{N,0} + a0 * C_{N,0}` (row-major `m x m`).
    pub j0: Vec<f64>,
    /// Full impedance columns `Z = A_0^{-1} E_N` stored column-major (`m` columns of length `n`).
    pub z_cols: Vec<f64>,
    /// Column-major m x m block Z_NN: column j is z_nn[j * m .. (j + 1) * m].
    pub z_nn: Vec<f64>,
    /// Nonzero `(row, col, c_val)` of `C_base = C_full - C_{N,0}` for exact charge recovery.
    pub c_base_entries: Vec<(u32, u32, f64)>,
    /// Newton's absolute tolerance by local unknown (`vntol` or `abstol`).
    tol_abs: Vec<f64>,
    /// Structural nonzero (row, col) pairs of D_N's local Jacobian (<= 9 * devs.len() entries
    /// for intrinsic transistors), ascending.
    dj_nz: Vec<(u16, u16)>,
    /// Snapshot J_0 entries parallel to dj_nz.
    j0_nz: Vec<f64>,
    /// J_N entries parallel to dj_nz at the point j_phi_lu was last factored.
    j_fac_nz: Vec<f64>,
    /// Column-major LU factor of J_phi = I + Z_NN * (J_N - J_0), retained across iterations and
    /// steps (a chord); for `m <= 2` the matrix itself, solved in closed form.
    j_phi_lu: Vec<f64>,
    j_phi_piv: Vec<u8>,
    /// `1 / det` of a 2 x 2 `j_phi_lu`.
    j_phi_inv_det: f64,
    j_phi_valid: bool,
    j_phi_is_identity: bool,
    /// Generation of the device evaluation in `g_n` and `c_n`. A cache hit preserves it.
    eval_gen: u64,
    /// Evaluation and integration coefficient used for the retained factor.
    j_phi_eval_gen: u64,
    j_phi_a0: f64,
    /// Exact cached evaluation from the previous converged Schur step: the inner solution it was
    /// made at (`g_n`, `c_n`, `f_n`, `q_n` still hold it) and the junctions' `gmin` and the
    /// temperature it was made under.
    cached_x_n: Vec<f64>,
    cached_gmin: f64,
    cached_temp: f64,
    cached_valid: bool,
    /// The step coefficient of the last transient solve that converged (`Solver::transient_newton`):
    /// a snapshot is taken only once `a0` holds from one step to the next.
    pub(crate) last_a0: f64,
    // Reusable dense workspaces (zero per-step heap allocations):
    x0: Vec<f64>,
    x_try: Vec<f64>,
    rhs_tmp: Vec<f64>,
    q_tmp: Vec<f64>,
    g_n: Vec<f64>,
    c_n: Vec<f64>,
    f_n: Vec<f64>,
    q_n: Vec<f64>,
    di_n: Vec<f64>,
    phi: Vec<f64>,
    dx_n: Vec<f64>,
    x_n: Vec<f64>,
    saved_dn_iter: Vec<f64>,
    /// A snapshot turned back before it paid for its `Z` (`min_useful` steps) skips the next
    /// `skip` chances to take one, doubling up to `MAX_BACKOFF` while that repeats: a linear rest
    /// that keeps leaving its lines (a diode starting to conduct on every cycle) costs no `m`
    /// solves per Newton solve. A snapshot that served `min_useful` steps resets it.
    since_capture: u64,
    backoff: u32,
    skip: u32,
    /// Stats counters: steps taken, inner Newton iterations (device evaluations), snapshots built,
    /// steps whose inner Newton failed and steps a `D_L` guard (or the reconstruction check)
    /// turned back.
    pub steps: u64,
    pub inner_iters: u64,
    pub builds: u64,
    pub fails: u64,
    pub trips: u64,
}

/// What the snapshot and a step read of the solver.
pub(crate) struct View<'a> {
    pub banks: &'a mut [Box<dyn Bank>],
    pub plan: &'a mut TierPlan,
    pub lu: &'a mut Lu<f64>,
    pub n: usize,
}

/// How a step ended (`SchurState::step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// `x`, `dx` and `q` hold the step's solution.
    Taken,
    /// The inner Newton did not converge; nothing changed.
    Failed,
    /// A `D_L` instance left its line at the solution (or the reconstruction disagreed): nothing
    /// changed, and the snapshot no longer serves.
    Tripped,
}

/// Evaluates every `D_N` instance at `x` into the zeroed local arrays; returns the non-converged
/// count. `snapshot` stamps the factored lines instead (`Bank::schur_snapshot_inst`).
#[allow(clippy::too_many_arguments)]
fn eval_dn(banks: &mut [Box<dyn Bank>], devs: &[SchurDev], local_of: &[u16], m: usize, x: &[f64], cx: &EvalCx, snapshot: bool,
    g: &mut [f64], c: &mut [f64], f: &mut [f64], q: &mut [f64]) -> u32 {
    g.fill(0.0);
    c.fill(0.0);
    f.fill(0.0);
    q.fill(0.0);
    let mut st = LocalStamps { m, local_of, g, c, f, q, noncon: 0 };
    for d in devs {
        let bank = &mut banks[d.bank as usize];
        if snapshot {
            bank.schur_snapshot_inst(d.inst as usize, x, &mut st);
        } else {
            bank.eval_schur_inst(d.inst as usize, x, cx, &mut st);
        }
    }
    st.noncon
}

/// Factors the column-major `m x m` matrix `a` (`a[col * m + row]`) in place by partial pivoting:
/// `P a = L U`, `L`'s unit-diagonal multipliers below the diagonal and the row swaps in `piv`.
/// False on a pivot under `1e-14` of the largest entry or a value not finite.
fn dense_factor_col(a: &mut [f64], piv: &mut [u8], m: usize) -> bool {
    let mut amax = 0.0f64;
    for v in a.iter() {
        if !v.is_finite() {
            return false;
        }
        amax = amax.max(v.abs());
    }
    let floor = 1e-14 * amax;
    for k in 0..m {
        let ck = k * m;
        let (mut p, mut best) = (k, a[ck + k].abs());
        for r in k + 1..m {
            let v = a[ck + r].abs();
            if v > best {
                (p, best) = (r, v);
            }
        }
        if !(best > floor) {
            return false;
        }
        piv[k] = p as u8;
        if p != k {
            for col in 0..m {
                a.swap(col * m + k, col * m + p);
            }
        }
        let inv = 1.0 / a[ck + k];
        for r in k + 1..m {
            a[ck + r] *= inv;
        }
        let (head, tail) = a.split_at_mut((k + 1) * m);
        let lk = &head[ck + k + 1..ck + m];
        for col in tail.chunks_exact_mut(m) {
            let akc = col[k];
            if akc != 0.0 {
                for (v, &l) in col[k + 1..].iter_mut().zip(lk) {
                    *v -= l * akc;
                }
            }
        }
    }
    true
}

/// Solves `a y = b` in place on `dense_factor_col`'s factor; false on a value not finite.
fn dense_solve_col(a: &[f64], piv: &[u8], b: &mut [f64], m: usize) -> bool {
    for (k, &p) in piv.iter().enumerate().take(m) {
        let p = usize::from(p);
        if p != k {
            b.swap(k, p);
        }
    }
    for k in 0..m {
        let bk = b[k];
        if bk != 0.0 {
            let col = &a[k * m..(k + 1) * m];
            for r in k + 1..m {
                b[r] -= col[r] * bk;
            }
        }
    }
    for k in (0..m).rev() {
        let col = &a[k * m..(k + 1) * m];
        b[k] /= col[k];
        let bk = b[k];
        if bk != 0.0 {
            for r in 0..k {
                b[r] -= col[r] * bk;
            }
        }
    }
    b.iter().all(|v| v.is_finite())
}

/// Adds `plan`'s time-varying part at `cx.t` and every iterating boundary's to `rhs` and `q`.
fn add_timed(banks: &mut [Box<dyn Bank>], plan: &mut TierPlan, cx: &EvalCx, rhs: &mut [f64], q: &mut [f64]) {
    plan.eval_timed_rhs(banks, cx, rhs, q);
    for (b, insts) in banks.iter().zip(&plan.iterate) {
        if !insts.is_empty() && b.has_affine_timed_rhs() {
            b.affine_timed_rhs(insts, cx, rhs, q);
        }
    }
}

impl SchurState {
    /// No snapshot, Schur steps allowed.
    pub fn new() -> SchurState {
        SchurState { on: true, last_a0: f64::NAN, ..SchurState::default() }
    }

    /// The steps a snapshot must serve to pay for its `Z` (`m` solves) before a failure on it
    /// stops counting against the next ones (`backoff`).
    fn min_useful(&self) -> u64 {
        ((self.m + 1) / 2).max(2) as u64
    }

    /// Takes the snapshot after a converged transient Newton whose last iteration loaded and
    /// factored (the caller checks that, and that the factor holds `a0`): `f`, `q`, `g`, `c` are
    /// that load's, at `x - dx`. Returns the triangular solves it made; `valid` says whether it
    /// stands.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(&mut self, v: View, g: &[f64], c: &[f64], f: &[f64], q: &[f64], x: &[f64], dx: &[f64],
        slot_row: &[u32], slot_col: &[u32], abs_tol: &[f64], a0: f64, cx: &EvalCx, state_gen: u64) -> u64 {
        self.valid = false;
        self.cached_valid = false;
        self.eval_gen = 0;
        self.j_phi_eval_gen = u64::MAX;
        if self.skip > 0 {
            self.skip -= 1;
            return 0;
        }
        let View { banks, plan, lu, n } = v;
        // D_N: the iterating instances that conduct or did lately, on the unknowns they touch
        // nonlinearly
        self.devs.clear();
        let mut nodes = Vec::new();
        for (b, (bank, insts)) in banks.iter().zip(&plan.iterate).enumerate() {
            if insts.is_empty() || !bank.supports_schur() {
                continue;
            }
            for &i in insts {
                if bank.schur_active(i as usize, cx) {
                    self.devs.push(SchurDev { bank: b as u16, inst: i });
                    bank.schur_unks(i as usize, &mut nodes);
                }
            }
        }
        nodes.retain(|&u| u != 0);
        nodes.sort_unstable();
        nodes.dedup();
        let m = nodes.len();
        if m == 0 || m > SCHUR_MAX_M || banks.len() > usize::from(u16::MAX) {
            return 0;
        }
        // D_L: the rest of the iterating instances, each on its factored line
        self.dl_iter.resize(banks.len(), Vec::new());
        for (b, insts) in plan.iterate.iter().enumerate() {
            let dl = &mut self.dl_iter[b];
            dl.clear();
            dl.extend(insts.iter().copied().filter(|&i| !self.devs.iter().any(|d| usize::from(d.bank) == b && d.inst == i)));
            if !dl.is_empty() && !banks[b].affine_snapshot_ok(dl, cx) {
                return 0;
            }
        }
        self.m = m;
        self.local_of.clear();
        self.local_of.resize(n + 1, OUTSIDE);
        for (j, &u) in nodes.iter().enumerate() {
            self.local_of[u as usize] = j as u16;
        }
        self.tol_abs.clear();
        self.tol_abs.extend(nodes.iter().map(|&u| abs_tol[u as usize]));
        self.nodes = nodes;
        for w in [&mut self.x0, &mut self.x_try, &mut self.rhs_tmp, &mut self.q_tmp, &mut self.b_l_const, &mut self.d_l_const] {
            w.clear();
            w.resize(n + 1, 0.0);
        }
        for w in [&mut self.g_n, &mut self.c_n, &mut self.j0, &mut self.z_nn, &mut self.j_phi_lu] {
            w.clear();
            w.resize(m * m, 0.0);
        }
        for w in [&mut self.f_n, &mut self.q_n, &mut self.di_n, &mut self.phi, &mut self.dx_n, &mut self.x_n, &mut self.cached_x_n] {
            w.clear();
            w.resize(m, 0.0);
        }
        // the load's point
        for r in 1..=n {
            self.x_try[r] = x[r] - dx[r];
        }
        let x_load = &self.x_try;
        eval_dn(banks, &self.devs, &self.local_of, m, x_load, cx, true, &mut self.g_n, &mut self.c_n, &mut self.f_n, &mut self.q_n);
        for k in 0..m * m {
            self.j0[k] = self.g_n[k] + a0 * self.c_n[k];
        }
        // the structural pattern of dJ: each device's own unknowns, block by block; a device
        // stamping outside its own unknowns would break the sparse forms, so none is trusted
        self.dj_nz.clear();
        let (mut unks, mut locs) = (Vec::new(), Vec::new());
        for d in &self.devs {
            unks.clear();
            banks[d.bank as usize].schur_unks(d.inst as usize, &mut unks);
            locs.clear();
            locs.extend(unks.iter().filter_map(|&u| {
                let l = self.local_of[u as usize];
                (l != OUTSIDE).then_some(l)
            }));
            locs.sort_unstable();
            locs.dedup();
            for &j in &locs {
                for &k in &locs {
                    self.dj_nz.push((j, k));
                }
            }
        }
        self.dj_nz.sort_unstable();
        self.dj_nz.dedup();
        let mut inside = 0usize;
        for j in 0..m {
            for k in 0..m {
                let jk = j * m + k;
                if self.dj_nz.binary_search(&(j as u16, k as u16)).is_ok() {
                    inside += 1;
                } else if self.g_n[jk] != 0.0 || self.c_n[jk] != 0.0 {
                    return 0;
                }
            }
        }
        debug_assert_eq!(inside, self.dj_nz.len());
        self.j0_nz.clear();
        self.j0_nz.extend(self.dj_nz.iter().map(|&(j, k)| self.j0[usize::from(j) * m + usize::from(k)]));
        self.j_fac_nz.clear();
        self.j_fac_nz.extend_from_slice(&self.j0_nz);
        // the whole load's constant part, as a direct step's (`DirectState`), less D_N's
        add_timed(banks, plan, cx, &mut self.rhs_tmp, &mut self.q_tmp);
        for r in 1..=n {
            self.b_l_const[r] = f[r] - self.rhs_tmp[r];
            self.d_l_const[r] = q[r] - self.q_tmp[r];
        }
        self.c_base_entries.clear();
        for s in 1..g.len() {
            let (r, col) = (slot_row[s] as usize, slot_col[s] as usize);
            if r == 0 || col == 0 {
                continue;
            }
            let at = x_load[col];
            if g[s] != 0.0 {
                self.b_l_const[r] -= g[s] * at;
            }
            if c[s] != 0.0 {
                self.d_l_const[r] -= c[s] * at;
            }
            let (lr, lc) = (self.local_of[r], self.local_of[col]);
            let base = if lr != OUTSIDE && lc != OUTSIDE { c[s] - self.c_n[usize::from(lr) * m + usize::from(lc)] } else { c[s] };
            if base != 0.0 {
                self.c_base_entries.push((r as u32, col as u32, base));
            }
        }
        for (j, &u) in self.nodes.iter().enumerate() {
            self.b_l_const[u as usize] -= self.f_n[j];
            self.d_l_const[u as usize] -= self.q_n[j];
        }
        for &(j, k) in &self.dj_nz {
            let (j, k) = (usize::from(j), usize::from(k));
            let at = x_load[self.nodes[k] as usize];
            let u = self.nodes[j] as usize;
            self.b_l_const[u] += self.g_n[j * m + k] * at;
            self.d_l_const[u] += self.c_n[j * m + k] * at;
        }
        // Z = A_0^-1 E_N, one solve per column; Z_NN column-major
        self.z_cols.clear();
        self.z_cols.resize(m * n, 0.0);
        for (j, &u) in self.nodes.iter().enumerate() {
            let col = &mut self.z_cols[j * n..(j + 1) * n];
            col[u as usize - 1] = 1.0;
            lu.solve(col);
            let zcol = &mut self.z_nn[j * m..(j + 1) * m];
            for (i, &ui) in self.nodes.iter().enumerate() {
                zcol[i] = col[ui as usize - 1];
            }
        }
        // conditioning: a snapshot at a hard saturation cancels too much to trust
        if !self.z_cols.iter().all(|v| v.is_finite()) {
            return m as u64;
        }
        self.j_phi_lu.fill(0.0);
        for (idx, &(j, k)) in self.dj_nz.iter().enumerate() {
            let v = self.j0_nz[idx];
            if v != 0.0 {
                let (j, k) = (usize::from(j), usize::from(k));
                let zcol = &self.z_nn[j * m..(j + 1) * m];
                for (d, &z) in self.j_phi_lu[k * m..(k + 1) * m].iter_mut().zip(zcol) {
                    *d += z * v;
                }
            }
        }
        let worst = self.j_phi_lu.iter().fold(0.0f64, |w, v| if v.is_finite() { w.max(v.abs()) } else { f64::INFINITY });
        if !(worst < SCHUR_COND) {
            return m as u64;
        }
        // the chord starts at the snapshot, where dJ is zero: the identity
        self.j_phi_lu.fill(0.0);
        for i in 0..m {
            self.j_phi_lu[i * m + i] = 1.0;
        }
        self.j_phi_piv.clear();
        self.j_phi_piv.extend((0..m).map(|i| i as u8));
        self.j_phi_inv_det = 1.0;
        self.j_phi_valid = true;
        self.j_phi_is_identity = true;
        self.j_phi_a0 = a0;
        self.a0 = a0;
        self.gmin = cx.gmin;
        self.state_gen = state_gen;
        self.valid = true;
        self.since_capture = 0;
        self.builds += 1;
        m as u64
    }

    /// Newton's test on local unknown `i`: `d` within `reltol * max(|a|, |b|) + vntol` (`abstol`).
    #[inline]
    fn within(&self, i: usize, d: f64, a: f64, b: f64, cx: &EvalCx) -> bool {
        d.abs() <= cx.reltol * a.abs().max(b.abs()) + self.tol_abs[i]
    }

    /// Puts back what the inner Newton changed on `D_N`'s instances; a snapshot turned back before
    /// it paid for its `Z` backs the next ones off. The cached evaluation and the chord factor go.
    fn restore(&mut self, banks: &mut [Box<dyn Bank>]) {
        self.valid = false;
        if self.since_capture < self.min_useful() {
            self.backoff = (self.backoff * 2).clamp(1, MAX_BACKOFF);
            self.skip = self.backoff;
        }
        self.cached_valid = false;
        self.j_phi_valid = false;
        let mut k = 0;
        for d in &self.devs {
            k += banks[d.bank as usize].schur_restore(d.inst as usize, &self.saved_dn_iter[k..]);
        }
    }

    /// Factors `J_phi = I + Z_NN (J_N - J_0)` at the last evaluation (`g_n`, `c_n`) and `a0`,
    /// over `dJ`'s pattern: the identity where nothing moved, closed form for `m <= 2`.
    fn factor_j_phi(&mut self, a0: f64) -> bool {
        let m = self.m;
        self.j_phi_valid = false;
        self.j_phi_lu.fill(0.0);
        for i in 0..m {
            self.j_phi_lu[i * m + i] = 1.0;
        }
        let mut any_dj = false;
        for (idx, &(j, k)) in self.dj_nz.iter().enumerate() {
            let (ju, ku) = (usize::from(j), usize::from(k));
            let jk = ju * m + ku;
            let jn = self.g_n[jk] + a0 * self.c_n[jk];
            self.j_fac_nz[idx] = jn;
            let dj = jn - self.j0_nz[idx];
            if dj != 0.0 {
                any_dj = true;
                let zcol = &self.z_nn[ju * m..(ju + 1) * m];
                for (d, &z) in self.j_phi_lu[ku * m..(ku + 1) * m].iter_mut().zip(zcol) {
                    *d += z * dj;
                }
            }
        }
        self.j_phi_is_identity = !any_dj;
        let ok = if !any_dj {
            true
        } else if m == 1 {
            let a = self.j_phi_lu[0];
            a.is_finite() && a.abs() > 1e-14
        } else if m == 2 {
            let a = &self.j_phi_lu;
            let amax = a.iter().fold(0.0f64, |w, v| if v.is_finite() { w.max(v.abs()) } else { f64::INFINITY });
            let det = a[0] * a[3] - a[2] * a[1];
            let ok = amax.is_finite() && det.is_finite() && det.abs() > (1e-14 * amax) * amax;
            if ok {
                self.j_phi_inv_det = 1.0 / det;
            }
            ok
        } else {
            dense_factor_col(&mut self.j_phi_lu, &mut self.j_phi_piv, m)
        };
        self.j_phi_valid = ok;
        if ok {
            self.j_phi_eval_gen = self.eval_gen;
            self.j_phi_a0 = a0;
        }
        ok
    }

    /// Solves `J_phi dx_n = -Phi` on the retained factor. False on a non-finite result.
    fn solve_j_phi(&mut self) -> bool {
        let m = self.m;
        for i in 0..m {
            self.dx_n[i] = -self.phi[i];
        }
        if self.j_phi_is_identity {
            return self.dx_n.iter().all(|v| v.is_finite());
        }
        if m == 1 {
            self.dx_n[0] /= self.j_phi_lu[0];
        } else if m == 2 {
            let a = &self.j_phi_lu;
            let (b0, b1) = (self.dx_n[0], self.dx_n[1]);
            self.dx_n[0] = (a[3] * b0 - a[2] * b1) * self.j_phi_inv_det;
            self.dx_n[1] = (a[0] * b1 - a[1] * b0) * self.j_phi_inv_det;
        } else {
            return dense_solve_col(&self.j_phi_lu, &self.j_phi_piv, &mut self.dx_n, m);
        }
        self.dx_n.iter().all(|v| v.is_finite())
    }

    fn step_small(&self, cx: &EvalCx) -> bool {
        (0..self.m).all(|i| self.within(i, self.dx_n[i], self.x_n[i] + self.dx_n[i], self.x_n[i], cx))
    }

    /// Whether `J_N` at the last evaluation moved off the factored one by a quarter (a device just
    /// switched), so the chord would overshoot.
    fn drifted(&self, a0: f64) -> bool {
        let m = self.m;
        self.dj_nz.iter().zip(&self.j_fac_nz).any(|(&(j, k), &fac)| {
            let jk = usize::from(j) * m + usize::from(k);
            let jn = self.g_n[jk] + a0 * self.c_n[jk];
            !((jn - fac).abs() <= 0.25 * fac.abs() + 1e-6)
        })
    }

    /// One step at `cx` with integration coefficient `a0` and history `hist` from the solution `x`
    /// (the predictor): on `Taken`, `x`, `dx` and `q` (the charge at the solution) are the step's.
    /// The caller checked that the snapshot holds (`a0` within the factor's hold, the banks
    /// unchanged).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(&mut self, v: View, x: &mut [f64], dx: &mut [f64], q: &mut [f64], cx: &EvalCx, a0: f64, hist: &[f64]) -> Outcome {
        let View { banks, plan, lu, n } = v;
        let m = self.m;
        // step 1: the linear rest's solution, x^(0) = -A_0^-1 r_L(t), corrected (as a direct step
        // is) for an a0 held within the factor's hold about the last solution
        self.rhs_tmp.copy_from_slice(&self.b_l_const);
        self.q_tmp.copy_from_slice(&self.d_l_const);
        add_timed(banks, plan, cx, &mut self.rhs_tmp, &mut self.q_tmp);
        self.x0[0] = 0.0;
        for r in 1..=n {
            self.x0[r] = -(self.rhs_tmp[r] + a0 * self.q_tmp[r] + hist[r]);
        }
        let da0 = a0 - self.a0;
        if da0 != 0.0 {
            for &(r, col, cv) in &self.c_base_entries {
                self.x0[r as usize] -= da0 * cv * x[col as usize];
            }
        }
        lu.solve(&mut self.x0[1..]);
        if !self.x0[1..].iter().all(|v| v.is_finite()) {
            self.valid = false;
            self.fails += 1;
            return Outcome::Failed;
        }
        self.saved_dn_iter.clear();
        for d in &self.devs {
            banks[d.bank as usize].schur_save(d.inst as usize, &mut self.saved_dn_iter);
        }
        // step 2: the inner Newton on Phi(x_N) = x_N - x^(0)_N + Z_NN di_N(x_N), from the last
        // step's solution where the predictor lies within Newton's tolerance of it (its exact
        // evaluation is still in g_n, c_n, f_n, q_n), else from the predictor
        let cache_hit = self.cached_valid
            && self.cached_gmin.to_bits() == cx.gmin.to_bits()
            && self.cached_temp.to_bits() == cx.temp.to_bits()
            && (0..m).all(|i| {
                let (xu, xc) = (x[self.nodes[i] as usize], self.cached_x_n[i]);
                (xu - xc).abs() <= cx.reltol * xu.abs().max(xc.abs()) + self.tol_abs[i]
            });
        for (j, &u) in self.nodes.iter().enumerate() {
            let v = if cache_hit { self.cached_x_n[j] } else { x[u as usize] };
            self.x_n[j] = v;
            self.x_try[u as usize] = v;
        }
        let mut converged = false;
        let mut prev_phi_inf = f64::INFINITY;
        let mut chord_uses = 0u32;
        for iter in 0..SCHUR_INNER_ITL {
            let limited = if iter == 0 && cache_hit {
                false
            } else {
                self.inner_iters += 1;
                self.eval_gen += 1;
                eval_dn(banks, &self.devs, &self.local_of, m, &self.x_try, cx, false, &mut self.g_n, &mut self.c_n, &mut self.f_n, &mut self.q_n) > 0
            };
            self.residual(a0);
            let (mut phi_inf, mut phi_small, mut finite) = (0.0f64, true, true);
            for i in 0..m {
                let p = self.phi[i];
                finite &= p.is_finite();
                phi_inf = phi_inf.max(p.abs());
                phi_small &= self.within(i, p, self.x_n[i], self.x0[self.nodes[i] as usize], cx);
            }
            if !finite {
                break;
            }
            // a fresh factor where the chord may not serve: small systems, a limited or new
            // evaluation, a slow contraction, or a Jacobian moved off the factored one
            let fresh = m <= 2 || !self.j_phi_valid || limited || chord_uses >= 4 || (iter > 0 && phi_inf > 0.35 * prev_phi_inf)
                || self.drifted(a0);
            if fresh {
                if !self.factor_j_phi(a0) {
                    break;
                }
                chord_uses = 0;
            } else {
                chord_uses += 1;
            }
            if !self.solve_j_phi() {
                // a chord that failed gets one fresh factor
                if fresh || !self.factor_j_phi(a0) {
                    break;
                }
                chord_uses = 0;
                if !self.solve_j_phi() {
                    break;
                }
            }
            // Confirm a small chord update with the current evaluation's Jacobian. A cache hit
            // can already hold that factor. If the confirmed update is large, iterate with it.
            let mut accept = !limited && phi_small && self.step_small(cx);
            if accept && !fresh && (self.j_phi_eval_gen != self.eval_gen || (a0 - self.j_phi_a0).abs() > 1e-9 * self.j_phi_a0.abs()) {
                if !self.factor_j_phi(a0) || !self.solve_j_phi() {
                    break;
                }
                chord_uses = 0;
                accept = self.step_small(cx);
            }
            // Both the residual and the confirmed update fit Newton's tolerance. Carrying di_N
            // along this same dJ makes x^(0) - Z di_N land on x_n + dx_n (Phi + J_phi dx_n = 0).
            if accept {
                for (idx, &(j, k)) in self.dj_nz.iter().enumerate() {
                    let (j, k) = (usize::from(j), usize::from(k));
                    let dj = self.g_n[j * m + k] + a0 * self.c_n[j * m + k] - self.j0_nz[idx];
                    self.di_n[j] += dj * self.dx_n[k];
                }
                converged = true;
                break;
            }
            for i in 0..m {
                self.x_n[i] += self.dx_n[i];
                self.x_try[self.nodes[i] as usize] = self.x_n[i];
            }
            prev_phi_inf = phi_inf;
        }
        if !converged {
            self.restore(banks);
            self.fails += 1;
            return Outcome::Failed;
        }
        // step 3: the whole x, x^(0) - Z di_N
        self.x_try[0] = 0.0;
        self.x_try[1..=n].copy_from_slice(&self.x0[1..=n]);
        for j in 0..m {
            let di = self.di_n[j];
            if di != 0.0 {
                let col = &self.z_cols[j * n..(j + 1) * n];
                for (xr, &z) in self.x_try[1..=n].iter_mut().zip(col) {
                    *xr -= z * di;
                }
            }
        }
        let recon_ok = self.x_try[1..=n].iter().all(|v| v.is_finite())
            && (0..m).all(|i| {
                let at = self.x_n[i] + self.dx_n[i];
                self.within(i, self.x_try[self.nodes[i] as usize] - at, at, 0.0, cx)
            });
        // step 4: every D_L instance on its line at the solution
        let dl_ok = recon_ok && banks.iter().zip(&self.dl_iter).all(|(b, insts)| insts.is_empty() || b.affine_guard(&self.x_try, insts, cx));
        if !dl_ok {
            self.restore(banks);
            // a transistor whose line missed joins the next snapshot's D_N
            if recon_ok {
                for (b, insts) in banks.iter_mut().zip(&self.dl_iter) {
                    if !insts.is_empty() && b.supports_schur() {
                        b.schur_heat(&self.x_try, insts, cx);
                    }
                }
            }
            self.trips += 1;
            return Outcome::Tripped;
        }
        // step 5: the solution and its charge, d_L + d_timed(t) + C_base x + q_N(x_N)
        for r in 1..=n {
            dx[r] = self.x_try[r] - x[r];
            x[r] = self.x_try[r];
        }
        dx[0] = 0.0;
        q.copy_from_slice(&self.q_tmp);
        for &(r, col, cv) in &self.c_base_entries {
            q[r as usize] += cv * x[col as usize];
        }
        // q_N was evaluated at x_n, a last update (and the reconstruction's rounding) short of
        // the solution: carried there along C_N, as Newton carries its charge
        for (j, &u) in self.nodes.iter().enumerate() {
            q[u as usize] += self.q_n[j];
        }
        for &(j, k) in &self.dj_nz {
            let (j, k) = (usize::from(j), usize::from(k));
            let cv = self.c_n[j * m + k];
            if cv != 0.0 {
                q[self.nodes[j] as usize] += cv * (x[self.nodes[k] as usize] - self.x_n[k]);
            }
        }
        q[0] = 0.0;
        for d in &self.devs {
            banks[d.bank as usize].schur_sync(d.inst as usize, x);
        }
        // the evaluation at x_n is exact and unlimited: the next step may start from it
        self.cached_x_n.copy_from_slice(&self.x_n);
        self.cached_gmin = cx.gmin;
        self.cached_temp = cx.temp;
        self.cached_valid = true;
        self.steps += 1;
        self.since_capture += 1;
        if self.since_capture >= self.min_useful() {
            self.backoff = 0;
        }
        // every 512 steps, a device that cooled lets the next snapshot shrink
        if self.since_capture & 511 == 511 && self.devs.len() > 1
            && self.devs.iter().any(|d| !banks[d.bank as usize].schur_active(d.inst as usize, cx))
        {
            self.valid = false;
        }
        Outcome::Taken
    }

    /// `di_N = f_N + a0 q_N - J_0 x_N` and `Phi = x_N - x^(0)_N + Z_NN di_N` at the last evaluation,
    /// over `dJ`'s pattern and `Z_NN`'s columns.
    fn residual(&mut self, a0: f64) {
        let m = self.m;
        for j in 0..m {
            self.di_n[j] = self.f_n[j] + a0 * self.q_n[j];
        }
        for (idx, &(j, k)) in self.dj_nz.iter().enumerate() {
            self.di_n[usize::from(j)] -= self.j0_nz[idx] * self.x_n[usize::from(k)];
        }
        for i in 0..m {
            self.phi[i] = self.x_n[i] - self.x0[self.nodes[i] as usize];
        }
        for j in 0..m {
            let di = self.di_n[j];
            if di != 0.0 {
                let zcol = &self.z_nn[j * m..(j + 1) * m];
                for (p, &z) in self.phi.iter_mut().zip(zcol) {
                    *p += z * di;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{dense_factor_col, dense_solve_col};

    /// The column-major factor pivots past a zero leading entry, solves to rounding, and refuses a
    /// singular system.
    #[test]
    fn dense_factor_col_pivots_and_refuses_singular() {
        // row-major [[0, 2, 1], [1, 1, 0], [3, 0, 1]], stored by column
        let rows = [[0.0, 2.0, 1.0], [1.0, 1.0, 0.0], [3.0, 0.0, 1.0]];
        let mut a: Vec<f64> = (0..9).map(|k| rows[k % 3][k / 3]).collect();
        let want = [1.0, -2.0, 0.5];
        let mut b: Vec<f64> = rows.iter().map(|r| r.iter().zip(want).map(|(a, w)| a * w).sum()).collect();
        let mut piv = [0u8; 3];
        assert!(dense_factor_col(&mut a, &mut piv, 3));
        assert!(dense_solve_col(&a, &piv, &mut b, 3));
        for (got, w) in b.iter().zip(want) {
            assert!((got - w).abs() < 1e-14, "{got} against {w}");
        }
        // the third column the sum of the first two
        let mut s = vec![1.0, 2.0, 2.0, 4.0, 1.0, 1.0, 5.0, 3.0, 3.0];
        assert!(!dense_factor_col(&mut s, &mut piv, 3), "a singular system is refused");
    }
}
