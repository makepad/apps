//! The assembled system and Newton's method (E3 1.2, 1.5).
//!
//! Each iteration evaluates every bank at `x`, forms `J = G + a0 C` and `r = f + a0 q + hist`,
//! solves `J dx = -r` and steps. It has converged when every unknown moved less than
//! `reltol * max(|x_new|, |x_old|) + vntol` (`abstol` for currents) and no device reported that
//! its current disagreed with its last linearisation or that it limited: the first test alone
//! accepts a stalled iteration.

use crate::analysis::op::OpStage;
use crate::blocks::BlockPlan;
use crate::circuit::{Options, SimCircuit};
use crate::schur::{Outcome, SchurState, View};
use crate::sparse::{order::min_degree_ranked, pattern::Pattern, Layout, Lu, DENSE_MAX};
use crate::stamp::{Bank, EvalCx, Stamps, Topology, Unk, UnkKind, UnknownInfo};
use crate::tiers::TierPlan;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiagKind {
    /// The circuit could not be set up (a missing model, a bad value).
    Setup,
    /// The matrix is singular at an unknown.
    Singular,
    /// No operating point after every aid.
    NoConvergence,
    /// The time step fell below its floor.
    TimestepTooSmall,
    /// The run was stopped by its control.
    Stopped,
}

/// A located diagnostic: names, never row numbers.
#[derive(Clone, Debug)]
pub struct SimDiag {
    pub kind: DiagKind,
    pub message: String,
    /// The nets and devices involved, most relevant first.
    pub at: Vec<String>,
    pub time: Option<f64>,
    /// The last partial solution, by unknown, for inspection.
    pub partial: Option<Vec<f64>>,
}

impl SimDiag {
    pub fn setup(msg: String) -> SimDiag {
        SimDiag { kind: DiagKind::Setup, message: msg, at: Vec::new(), time: None, partial: None }
    }
}

impl std::fmt::Display for SimDiag {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)?;
        if !self.at.is_empty() {
            write!(f, " (at {})", self.at.join(", "))?;
        }
        if let Some(t) = self.time {
            write!(f, " at t = {t:e} s")?;
        }
        Ok(())
    }
}

/// The integrator's contribution to one Newton solve.
#[derive(Clone, Copy)]
pub struct Integ<'a> {
    pub a0: f64,
    pub hist: &'a [f64],
}

/// Extra terms the operating-point aids add.
#[derive(Clone, Copy, Default)]
pub struct Extras<'a> {
    /// Gmin stepping: a conductance from every voltage node to ground.
    pub gshunt: f64,
    /// Held nodes (unknown, value, conductance): initial conditions and nodesets.
    pub hold: &'a [(Unk, f64, f64)],
    /// Pseudo-transient: a conductance `C/h` to the previous solution on every voltage node.
    pub pt: Option<(f64, &'a [f64])>,
}

#[derive(Clone, Copy, Debug)]
pub enum NewtonFail {
    Singular(Unk),
    NoConvergence { noncon: Option<(usize, u32)> },
    NonFinite(Unk),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub loads: u64,
    pub iterations: u64,
    /// Newton solves stopped early after proving an exact iteration cycle.
    pub cycles: u64,
    pub solves: u64,
    pub steps: u64,
    pub rejected: u64,
    /// `rejected` by cause: Newton did not converge; the step was cut to a threshold crossing;
    /// the provisional first step after a restart was too long; the truncation error was too
    /// large.
    pub rejected_newton: u64,
    pub rejected_crossing: u64,
    pub rejected_provisional: u64,
    pub rejected_error: u64,
    /// Steps accepted at the representable step although their truncation error was above tolerance.
    pub floor_steps: u64,
    /// Of those, the ones accepted at a time resolution (`Stepper::set_res`) whose estimate does
    /// not reach back to an unresolved edge's start: such an estimate measures the edge's jump,
    /// which its edge point carries exactly. What happened within the rest is below the resolution
    /// (`Accepted::coarse`).
    pub coarse_steps: u64,
    /// First steps after a pin write that Newton solved from the solution last converged under the
    /// same pins (`Stepper::seed`, a warm start), the Newton iterations those took, and the warm
    /// starts that failed and fell back to the predictor.
    pub warm_starts: u64,
    pub warm_iterations: u64,
    pub warm_misses: u64,
}

/// A time step the transient took only through the gmin ladder, its last resort: Newton failed
/// at the step floor after the Gear 2 retry, and the step was solved again under a conductance
/// from every node to ground, reduced stage by stage (`Stepper`). A run that needed one is
/// visible by its record: the run went on where it used to stop with `TimestepTooSmall`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rescue {
    /// The failed step's start, seconds.
    pub t: f64,
    /// Where Newton failed, as a stop would have reported it (`SimDiag::at`): the device that did
    /// not converge first, then the unknowns with the largest residuals.
    pub at: Vec<String>,
    /// The shunt the step settled at, siemens: 0 when the last stage solved it without one, else a
    /// stage at or below the model's gmin.
    pub gmin: f64,
    /// Ladder stages solved, the exact one included.
    pub stages: u32,
}

/// Why a step was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reject {
    Newton,
    Crossing,
    Provisional,
    Error,
}

/// One rejected step of a profiled run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rejection {
    /// The step's start and its length.
    pub t: f64,
    pub h: f64,
    pub why: Reject,
    /// Steps accepted since the last restart (a corner, a crossing, a value change) before it.
    pub since_restart: u32,
}

/// One provisional point of a profiled run, recorded once confirmed or final at a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerStep {
    /// The restart time the provisional step started from.
    pub t: f64,
    /// Provisional rejections of this point plus one.
    pub attempts: u64,
    /// The first provisional rejection's model z; NaN if absent or that retry fell back.
    pub z_first: f64,
    /// The confirming step's provisional error ratio; NaN if final without confirmation.
    pub p_accepted: f64,
    /// Confirming step length / provisional step length; NaN without confirmation.
    pub k: f64,
    /// The confirming step was judged by the filtered estimate (`STIFF_CARRY`).
    pub stiff: bool,
}

/// Why a Newton iteration did not end the solve (`Profile::open_by`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpenBy {
    /// The junction initialisation of a first iteration.
    InitJunctions,
    /// An instance (bank, instance) reported itself not converged: limited, a current off its line,
    /// a branch flipped (the load's last such instance).
    Instance(u32, u32),
    /// The unknown whose update was the largest past its tolerance, where Fast's single pass was
    /// not asked. Where it was, a moved unknown keeps nothing open by itself: after the first
    /// iteration every live signal has moved since the last point, which Newton starts from.
    Unknown(u32),
    /// Fast's single pass was asked and this nonlinear bank refused to settle (`Bank::settle`),
    /// the first that did.
    Settle(u32),
    /// Nothing moved, but a nonlinear circuit's first iteration never ends a solve.
    FirstIteration,
}

/// Where a profiled run's time goes (`Options::profile`): nanoseconds in device evaluation
/// (`load`), full factorisations, refactorisations and triangular solves, and every rejection.
/// The rest is split into assembly, updates, step control, prediction, history and the sinks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub load_ns: u64,
    pub factor_ns: u64,
    pub refactor_ns: u64,
    pub solve_ns: u64,
    /// Clearing the whole-board load's conductance, capacitance, current and charge arrays.
    pub clear_ns: u64,
    /// Combining the Jacobian and right-hand side, including shunts, holds and pseudo-time.
    pub combine_ns: u64,
    /// Applying Newton's update and testing convergence over the unknowns.
    pub update_ns: u64,
    /// Step setup, integration coefficients, prediction and seeding, outside loads and Newton.
    pub predict_ns: u64,
    /// Threshold scans and the crossing decisions before the truncation estimate.
    pub crossing_ns: u64,
    /// Charge at the solution and the charge and solution derivatives.
    pub charge_ns: u64,
    /// Raw and filtered truncation estimates (with the charge caps of the rows they reach) and
    /// their step choices, outside triangular solves.
    pub estimate_ns: u64,
    /// Accepting points and maintaining their history, outside the caller's sinks.
    pub accept_ns: u64,
    /// Calls to the accepted-point sink.
    pub emit_ns: u64,
    /// Attempt bookkeeping, Newton-failure retries and rescue control, outside loads and Newton.
    pub control_ns: u64,
    /// Comparing and copying the last matrix for the profile's `same_matrix` count.
    pub profile_overhead_ns: u64,
    pub factors: u64,
    pub refactors: u64,
    /// Newton updates made with a retained numeric factor and freshly evaluated residual.
    pub chord_updates: u64,
    /// Refactors whose matrix was bit for bit the one factored before it.
    pub same_matrix: u64,
    /// Refactor columns skipped (their inputs unchanged) and recomputed, so far (`Lu::column_counts`).
    pub columns_skipped: u64,
    pub columns_recomputed: u64,
    /// Distinct columns a dirty-column refactor was handed (`Lu::refactor_dirty`: changed in the
    /// matrix), before the ones that read them, and those refactors that followed a move of `a0`
    /// (which moves every capacitive slot); and each bank's evaluation time in tiered loads.
    pub columns_dirty: u64,
    pub a0_moves: u64,
    /// What kept Newton open for another iteration, counted per iteration that did not end it.
    pub open_by: std::collections::BTreeMap<OpenBy, u64>,
    /// Fast's single pass: solves it accepted, and by bank the asks it refused (`Bank::settle`).
    pub settled: u64,
    pub settle_refused: Vec<u64>,
    pub bank_ns: Vec<u64>,
    /// Steps tried and their Newton iterations by kind: a step on its way (0), a step after a
    /// restart, the provisional one or its confirming one (1), a step cut to a crossing (2).
    pub kind_steps: [u64; 3],
    pub kind_iterations: [u64; 3],
    pub rejections: Vec<Rejection>,
    pub corners: Vec<CornerStep>,
    /// The last factored matrix, for `same_matrix`.
    pub last_matrix: Vec<f64>,
    /// Where the work goes (`analysis::attrib`), when the caller sets it up.
    pub attrib: Option<Box<crate::analysis::attrib::Attribution>>,
}

impl Stats {
    pub(crate) fn reject(&mut self, why: Reject) {
        self.rejected += 1;
        match why {
            Reject::Newton => self.rejected_newton += 1,
            Reject::Crossing => self.rejected_crossing += 1,
            Reject::Provisional => self.rejected_provisional += 1,
            Reject::Error => self.rejected_error += 1,
        }
    }
}

fn ns(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// The numeric factor's integration coefficient and step length. Reuse may cross
/// an accepted step boundary only after a measured contraction.
#[derive(Clone, Copy, Default)]
struct Chord {
    h: f64,
    time: f64,
    end: f64,
    last_h: f64,
    commits: u64,
    uses: u8,
    contracting: bool,
}

/// Fast's direct step (`Solver::try_direct_solve`): the frozen system of the last converged
/// transient solve, kept while its iterating devices stay on the lines it was factored with.
///
/// Taken right after a transient Newton solve under a time resolution (`EvalCx::bypass`) that
/// converged with a whole load and a factor at its last iteration, when every iterating bank
/// says its instances stand on lines (`Bank::affine_snapshot_ok`). That load's `f` and `q` are
/// affine in `x` along those lines: `f(x, t) = G x + b + b_timed(t)` and `q(x, t) = C x + d +
/// d_timed(t)`, with `G`, `C` its stamps, `b_timed` and `d_timed` the `Timed` instances' part
/// (`TierPlan::eval_timed_rhs`) and an iterating boundary's (`Bank::affine_timed_rhs`), and `b`,
/// `d` the rest, solved for once here. A step at the same `a0` then solves `(G + a0 C) x = -(b +
/// b_timed(t) + a0 (d + d_timed(t)) + hist)` with the LU already factored, and is taken when every
/// iterating instance agrees at the solution with the line it stood on (`Bank::affine_guard`, the
/// test Fast's single pass accepts a point with); otherwise Newton solves the step as before.
///
/// Any load, factor or value edit drops it (`Solver::load`, `refresh`, `set_param`, `retune`,
/// `pin_write`), as does a bank changed directly (`Bank::state_gen`), a moved `gmin` and an `a0`
/// moved past `A0_HOLD_REL` (grid jitter within it is corrected for, `try_direct_solve`). A
/// copy of the solver copies it with the banks and the LU it was taken on, so a restored copy
/// (a snapshot) goes on as the run did. Exact never takes one: it never runs under
/// `EvalCx::bypass`.
#[derive(Clone, Default)]
struct DirectState {
    /// Direct steps are allowed at all (`Solver::set_direct`; on by default).
    on: bool,
    valid: bool,
    /// The `a0` the LU was factored with (`TierPlan::jac_a0` at the capture).
    a0: f64,
    gmin: f64,
    state_gen: u64,
    /// `b` and `d` by row: `f` and `q` of the snapshot's load less their time-varying part and
    /// less `G x` and `C x` at the load's point.
    b_const: Vec<f64>,
    d_const: Vec<f64>,
    /// The capacitance entries of the snapshot's load (row, column, value index), for the charge
    /// at a direct solution, `q = d + d_timed(t) + C x`.
    c_entries: Vec<(u32, u32, u32)>,
    /// Scratch for a step, reused.
    x_try: Vec<f64>,
    q_try: Vec<f64>,
    rhs_try: Vec<f64>,
    /// Steps taken directly, so far, and on the present snapshot.
    steps: u64,
    since_capture: u64,
    /// A snapshot whose first step failed a guard skips the next `skip` chances to take one,
    /// doubling up to `MAX_BACKOFF` while that repeats: a device out of its line (a voice being
    /// struck) costs Newton no extra solve per step. A direct step resets it.
    backoff: u32,
    skip: u32,
}

/// The longest run of converged steps a failing snapshot skips (`DirectState::backoff`).
const MAX_BACKOFF: u32 = 32;

/// Relative tolerance for holding a factored `a0` across IEEE-754 uniform-grid subtraction
/// jitter (`k * grid - (k - 1) * grid` varies by up to ~3e-11 over 2 s, ~2e-8 over 1000 s).
/// Used in Fast under a time resolution (`EvalCx::bypass`); every real step cut (>= 0.1%) misses cleanly.
const A0_HOLD_REL: f64 = 1e-7;

/// True when a step's `a0` is within `A0_HOLD_REL` of the one the matrix was factored with, so
/// Fast keeps that factor: the Newton right-hand side still uses the step's own `a0`.
#[inline]
fn a0_holds(a0: f64, held: f64) -> bool {
    held.is_finite() && held != 0.0 && (a0 - held).abs() <= A0_HOLD_REL * held.abs()
}

#[derive(Clone)]
pub struct Solver {
    pub unknowns: Vec<UnknownInfo>,
    pub n: usize,
    /// The device banks. Values change through `set_param`, `retune` and `pin_write`, which keep
    /// the three-tier load's folded stamps current.
    pub banks: Vec<Box<dyn Bank>>,
    pub layout: Layout,
    lu: Lu<f64>,
    pub g: Vec<f64>,
    pub c: Vec<f64>,
    jac: Vec<f64>,
    charge_error_v: Vec<f64>,
    pub f: Vec<f64>,
    pub q: Vec<f64>,
    /// After a solve: dx by unknown (index 0 is 0).
    pub dx: Vec<f64>,
    /// Value index of each voltage unknown's diagonal (0 for currents).
    pub diag: Vec<u32>,
    /// Unknown row and column of each value index (0 for the trash).
    pub slot_row: Vec<u32>,
    pub slot_col: Vec<u32>,
    pub x: Vec<f64>,
    pub opts: Options,
    /// Circuit temperature, kelvin.
    pub temp: f64,
    pub nonlinear: bool,
    pub stats: Stats,
    /// The steps the transient took only through its gmin ladder, in time order.
    pub rescues: Vec<Rescue>,
    /// Opt-in operating-point stage trace; a probe enables it with `Some(Vec::new())`.
    pub op_trace: Option<Vec<OpStage>>,
    /// Largest first-iteration move and its unknown in the last Newton call, for `OpStage`.
    pub(crate) first_move: (f64, u32),
    /// `Some` while `Options::profile` is on.
    pub profile: Option<Box<Profile>>,
    /// Load by block, when `Options::border` cuts the circuit into more than one block.
    pub blocks: Option<Box<BlockPlan>>,
    /// The three-tier load's plan (`tiers`), built at the first transient load with
    /// `Options::tiers` and dropped by a value edit on a folded instance.
    pub tiers: Option<Box<TierPlan>>,
    /// Whether the last load was a tiered one (its matrix changes only where the plan says).
    tiered: bool,
    /// The columns the next refactor recomputes (0-based), reused.
    dirty: Vec<u32>,
    /// Newton's absolute tolerance by unknown: `vntol` for a voltage, `abstol` for a current.
    abs_tol: Vec<f64>,
    /// The node initial conditions and nodesets, by unknown.
    pub ics: Vec<(Unk, f64)>,
    pub nodesets: Vec<(Unk, f64)>,
    /// The values set since it was built (`set_param`): (device, key, value), the newest per
    /// device and key. A solver built anew from the circuit takes them from here.
    pub edits: Vec<(String, String, f64)>,
    /// The circuit's own value under each of `edits`' keys, from before its first edit there
    /// (`Bank::param`), in `edits`' order: None where the bank does not say, or for a part another
    /// device absorbed. An edit back to it is no edit to what the circuit is (`states::key`).
    pub edits_own: Vec<Option<f64>>,
    chord: Chord,
    fresh: bool,
    // Reused Brent checkpoint and comparison scratch, first touched after eight iterations.
    cycle_x: Vec<f64>,
    cycle_history: Vec<f64>,
    iter_history: Vec<f64>,
    cycle_factors: u64,
    /// Fast's direct step (`try_direct_solve`).
    direct: DirectState,
    /// Fast's Schur step (`try_schur_solve`).
    schur: SchurState,
    /// The last solve wrote `q` at the solution itself (a direct step): `charge_at_solution`
    /// copies it without adding `C dx`.
    q_at_solution: bool,
    /// The last Newton iteration was a load and a factored solve (not a chord update).
    last_full: bool,
}

pub const KELVIN: f64 = 273.15;

impl Solver {
    pub fn new(ckt: &SimCircuit) -> Result<Self, SimDiag> {
        Self::new_ordered(ckt, !ckt.opts.exact)
    }

    /// Builds the sparse ordering for this solver. Live runs choose it from their resolution.
    pub(crate) fn new_ordered(ckt: &SimCircuit, ranked: bool) -> Result<Self, SimDiag> {
        let mut banks = crate::dev::build(ckt).map_err(SimDiag::setup)?;
        let mut topo = Topology::from_nodes(&ckt.nodes);
        for b in banks.iter_mut() {
            b.setup(&mut topo).map_err(SimDiag::setup)?;
        }
        let n = topo.unknowns.len() - 1;
        // a diagonal for every voltage unknown: gmin stepping and pseudo-transient need it
        let mut diag_req = vec![0u32; n + 1];
        for u in 1..=n {
            if topo.unknowns[u].kind == UnkKind::Voltage {
                diag_req[u] = topo.slot(u as Unk, u as Unk);
            }
        }
        let entries: Vec<(u32, u32)> = topo.entries.iter().map(|&(r, c)| (r - 1, c - 1)).collect();
        let (layout, map) = if !ranked || ckt.opts.force_dense.unwrap_or(n < DENSE_MAX) {
            Layout::build(n, &entries, ckt.opts.force_dense)
        } else {
            let mut rank = vec![0u8; n];
            for bank in &mut banks {
                let device_rank = match bank.kind() {
                    "b" | "D" | "S" => 1,
                    "Q" | "M" | "J" => 2,
                    _ => continue,
                };
                // Before remapping, each non-ground stamp is a 1-based request into entries.
                for &slot in bank.slots().iter() {
                    if slot != 0 {
                        let col = entries[slot as usize - 1].1 as usize;
                        rank[col] = rank[col].max(device_rank);
                    }
                }
            }
            let (pat, map) = Pattern::from_entries(n, &entries);
            let ord = min_degree_ranked(&pat, &rank);
            (Layout::Sparse { pat: pat.into(), ord: ord.into() }, map)
        };
        let remap = |s: &mut u32| {
            if *s != 0 {
                *s = map[*s as usize - 1];
            }
        };
        for b in banks.iter_mut() {
            b.slots().iter_mut().for_each(remap);
        }
        diag_req.iter_mut().for_each(remap);
        let (rows, cols) = layout.coords();
        let slot_row = rows.iter().map(|&r| if r == u32::MAX { 0 } else { r + 1 }).collect();
        let slot_col = cols.iter().map(|&c| if c == u32::MAX { 0 } else { c + 1 }).collect();
        let len = layout.len();
        let temp = ckt.temp_c + KELVIN;
        for b in banks.iter_mut() {
            b.temperature(temp, ckt.opts.tnom + KELVIN);
        }
        let nonlinear = banks.iter().any(|b| b.nonlinear() && b.len() > 0);
        let mut ics = Vec::new();
        let mut nodesets = Vec::new();
        for (i, nd) in ckt.nodes.iter().enumerate().skip(1) {
            if let Some(v) = nd.ic {
                ics.push((i as Unk, v));
            }
            if let Some(v) = nd.nodeset {
                nodesets.push((i as Unk, v));
            }
        }
        let border: Vec<Unk> = ckt.opts.border.iter().filter_map(|name| topo.unknowns.iter().position(|u| u.name == *name)).filter(|&u| u != 0).map(|u| u as Unk).collect();
        let blocks = if border.is_empty() {
            None
        } else {
            let names: Vec<String> = topo.unknowns.iter().map(|u| u.name.clone()).collect();
            BlockPlan::build(&banks, n, len, &names, border).map(Box::new)
        };
        let abs_tol = topo.unknowns.iter().map(|u| if u.kind == UnkKind::Voltage { ckt.opts.vntol } else { ckt.opts.abstol }).collect();
        Ok(Solver {
            edits: Vec::new(),
            edits_own: Vec::new(),
            blocks,
            tiers: None,
            tiered: false,
            dirty: Vec::new(),
            abs_tol,
            unknowns: topo.unknowns,
            n,
            banks,
            lu: {
                let mut lu = layout.lu();
                lu.set_jit(ckt.opts.plan_jit.clone());
                lu
            },
            layout,
            g: vec![0.0; len],
            c: vec![0.0; len],
            jac: vec![0.0; len],
            charge_error_v: vec![0.0; n + 1],
            f: vec![0.0; n + 1],
            q: vec![0.0; n + 1],
            dx: vec![0.0; n + 1],
            diag: diag_req,
            slot_row,
            slot_col,
            x: vec![0.0; n + 1],
            opts: ckt.opts.clone(),
            temp,
            nonlinear,
            stats: Stats::default(),
            rescues: Vec::new(),
            op_trace: None,
            first_move: (0.0, 0),
            profile: ckt.opts.profile.then(Box::default),
            ics,
            nodesets,
            chord: Chord::default(),
            fresh: true,
            cycle_x: Vec::new(),
            cycle_history: Vec::new(),
            iter_history: Vec::new(),
            cycle_factors: 0,
            direct: DirectState { on: true, ..DirectState::default() },
            schur: SchurState::new(),
            q_at_solution: false,
            last_full: false,
        })
    }

    /// The unknown of that name (a net, or `name#branch` / `name#internal`).
    pub fn unknown(&self, name: &str) -> Option<Unk> {
        self.unknowns.iter().position(|u| u.name == name).map(|i| i as Unk)
    }

    /// The bank and instance of the device of that name.
    pub fn find_device(&self, name: &str) -> Option<(usize, usize)> {
        self.banks.iter().enumerate().find_map(|(b, bank)| bank.find(name).map(|i| (b, i)))
    }

    /// Changes a device value between solves (sweeps, live mode), kept in `edits`; false if
    /// unknown. A part another device absorbed (a timing cell's resistor) is set on that device
    /// (`Bank::set_absorbed`).
    pub fn set_param(&mut self, name: &str, key: &str, v: f64) -> bool {
        let found = match self.find_device(name) {
            Some((b, i)) => {
                let own = self.banks[b].param(i, key);
                Some((b, i, own, self.banks[b].set_param(i, key, v)))
            }
            None => (0..self.banks.len()).find_map(|b| self.banks[b].set_absorbed(name, key, v).map(|i| (b, i, None, true))),
        };
        let Some((b, i, own, set)) = found else { return false };
        self.direct.valid = false;
        self.schur.valid = false;
        self.edited(b, i);
        self.banks.iter_mut().for_each(|bank| bank.value_edited());
        if set {
            match self.edits.iter_mut().find(|(d, k, _)| d == name && k == key) {
                Some(e) => e.2 = v,
                None => {
                    self.edits.push((name.into(), key.into(), v));
                    self.edits_own.push(own);
                }
            }
        }
        set
    }

    /// Retunes a named independent source between solves; `None` if it is not found or not a source.
    pub fn retune(&mut self, name: &str, t: f64, source: crate::circuit::Source) -> Option<crate::circuit::Retuned> {
        let (b, i) = self.find_device(name)?;
        let retuned = self.banks[b].retune(i, t, source);
        self.direct.valid = false;
        self.schur.valid = false;
        self.edited(b, i);
        self.banks.iter_mut().for_each(|bank| bank.value_edited());
        retuned
    }

    /// Feeds a named boundary source between solves; false if absent or not a boundary.
    /// Only replaces the points it reads: no value edit or integration restart. A fold's `Timed`
    /// part read at its last instant goes (`TierPlan::forget_instant`): a load at that instant
    /// again reads the new points.
    /// A running stepper re-reads its pending event with `Stepper::breaks_changed` after a feed.
    pub fn feed(&mut self, name: &str, table: std::sync::Arc<crate::dev::boundary::Table>, delay: f64) -> bool {
        let Some((b, i)) = self.find_device(name) else { return false };
        if let Some(plan) = &mut self.tiers {
            plan.forget_instant();
        }
        // a direct step reads the fed values at its own time, and judges an echo's gain against
        // the one it was factored with (`Bank::affine_guard`): new points keep its snapshot
        let kept = self.direct.valid && self.direct.state_gen == self.banks_state_gen();
        let kept_schur = self.schur.valid && self.schur.state_gen == self.banks_state_gen();
        let fed = self.banks[b].feed(i, table, delay);
        if kept {
            self.direct.state_gen = self.banks_state_gen();
        }
        if kept_schur {
            self.schur.state_gen = self.banks_state_gen();
        }
        fed
    }

    /// Writes a GPIO by its bank and instance handle between solves.
    pub fn pin_write(&mut self, dev: (usize, usize), t: f64, mode: crate::circuit::PinMode) -> Option<crate::circuit::Retuned> {
        let bank = self.banks.get_mut(dev.0)?;
        if dev.1 >= bank.len() {
            return None;
        }
        let written = bank.pin_write(dev.1, t, mode);
        self.direct.valid = false;
        self.schur.valid = false;
        self.edited(dev.0, dev.1);
        written
    }

    /// A bank whose instances changed tier by their own state (`Bank::take_tier_dirty`: a GPIO's
    /// edge began or ended, a state set on the bank directly) drops the tier plan, so the next
    /// transient load folds what now rests and evaluates what now moves. Every bank is asked, so
    /// each clears its flag.
    fn check_tier_dirty(&mut self) {
        let mut dirty = false;
        for b in &mut self.banks {
            dirty |= b.take_tier_dirty();
        }
        if dirty {
            self.tiers = None;
        }
    }

    /// A value of instance `i` of bank `b` may have changed: a plan that folded it, or that would
    /// fold it now, is dropped, and the next transient load builds it again from the new values.
    fn edited(&mut self, b: usize, i: usize) {
        self.chord.contracting = false;
        let folded = self.tiers.as_ref().is_some_and(|plan| plan.iterate[b].binary_search(&(i as u32)).is_err());
        if folded || self.banks[b].tier(i).folded() {
            self.tiers = None;
        }
    }

    /// Adds a GPIO voltage watch by its bank and instance handle between solves.
    pub fn pin_watch(&mut self, dev: (usize, usize), id: u32, level: f64, edge: crate::circuit::PinEdge) -> bool {
        let Some(bank) = self.banks.get_mut(dev.0) else { return false };
        dev.1 < bank.len() && bank.pin_watch(dev.1, id, level, edge)
    }

    /// Removes all GPIO watches, retaining any hits already recorded.
    pub fn clear_watches(&mut self) {
        for bank in &mut self.banks {
            bank.clear_watches();
        }
    }

    /// Appends and drains all pending GPIO hits in time order.
    pub fn pin_hits(&mut self, out: &mut Vec<(u32, f64)>) {
        let start = out.len();
        for bank in &mut self.banks {
            bank.pin_hits(out);
        }
        out[start..].sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    }

    pub fn base_cx(&self) -> EvalCx {
        EvalCx {
            t: 0.0,
            tran: false,
            init_junctions: false,
            src_scale: 1.0,
            limit: true,
            gmin: self.opts.gmin,
            edge_hold: false,
            bypass: false,
            settle: false,
            reltol: self.opts.reltol,
            abstol: self.opts.abstol,
            vntol: self.opts.vntol,
            chgtol: self.opts.chgtol,
            temp: self.temp,
        }
    }

    /// Evaluates the banks at `self.x` into `g`, `c`, `f` and `q`: every instance, or in a
    /// transient (`Options::tiers`) the iterating ones on top of the folded rest (`tiers`), which
    /// writes the same arrays. Returns the non-converged count and the last such (bank, instance).
    pub fn load(&mut self, cx: &EvalCx) -> (u32, Option<(usize, u32)>) {
        self.direct.valid = false;
        self.schur.valid = false;
        self.q_at_solution = false;
        self.check_tier_dirty();
        self.chord.contracting = false;
        self.stats.loads += 1;
        let timed;
        // a transient load folds what does not iterate (`tiers`): every other load is the whole one
        self.tiered = self.opts.tiers && cx.tran && cx.src_scale == 1.0;
        if !self.tiered {
            if let Some(plan) = self.tiers.as_deref_mut() {
                plan.synced = false;
            }
        }
        let (total, at) = if self.tiered {
            if self.tiers.is_none() {
                self.tiers = Some(Box::new(TierPlan::build(&mut self.banks, self.n, self.g.len(), &self.slot_row, &self.slot_col, cx)));
            }
            let plan = self.tiers.as_deref_mut().expect("built above");
            timed = self.profile.is_some().then(Instant::now);
            plan.load(&mut self.banks, &self.x, cx, &mut self.g, &mut self.c, &mut self.f, &mut self.q, self.profile.as_mut().map(|p| &mut p.bank_ns))
        } else if let Some(plan) = self.blocks.as_mut() {
            timed = self.profile.is_some().then(Instant::now);
            plan.load(&mut self.banks, &self.x, cx, None, &mut self.g, &mut self.c, &mut self.f, &mut self.q)
        } else {
            let clearing = self.profile.is_some().then(Instant::now);
            self.g.iter_mut().for_each(|v| *v = 0.0);
            self.c.iter_mut().for_each(|v| *v = 0.0);
            self.f.iter_mut().for_each(|v| *v = 0.0);
            self.q.iter_mut().for_each(|v| *v = 0.0);
            if let (Some(since), Some(p)) = (clearing, self.profile.as_mut()) {
                p.clear_ns += ns(since);
            }
            timed = self.profile.is_some().then(Instant::now);
            let (mut sum, mut last) = (0, None);
            for (bi, b) in self.banks.iter_mut().enumerate() {
                let mut st = Stamps { g: &mut self.g, c: &mut self.c, f: &mut self.f, q: &mut self.q, noncon: 0, noncon_at: 0 };
                b.eval(&self.x, cx, &mut st);
                if st.noncon > 0 {
                    sum += st.noncon;
                    last = Some((bi, st.noncon_at));
                }
            }
            (sum, last)
        };
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.load_ns += ns(since);
            if let Some(a) = p.attrib.as_mut() {
                let start = Instant::now();
                a.on_load(&self.x, &self.g, &self.c, &self.f, &self.q);
                a.overhead_ns += ns(start);
            }
        }
        (total, at)
    }

    /// Makes `self.x` every device's last point: one load with limiting off, no solve. The iterate
    /// of a limited Newton is `x` together with the devices' last points (the limiters measure the
    /// next step from them), so a stage that restarts from a saved or zeroed `x` restores both.
    pub fn reseat(&mut self, cx: &EvalCx) {
        self.load(&EvalCx { limit: false, init_junctions: false, ..cx.clone() });
    }

    /// One factor-and-solve of the assembled system; `dx` holds the step.
    /// `fast`: the step iterates under a time resolution (`EvalCx::bypass`), so the factored `a0`
    /// may be held through grid jitter (`a0_holds`).
    fn solve_step(&mut self, integ: Option<Integ>, ex: &Extras, fast: bool) -> Result<(), NewtonFail> {
        let timed = self.profile.is_some().then(Instant::now);
        let n = self.n;
        // After a tiered load without the operating point's extras, the matrix changes only on the
        // iterating instances' slots, and on the folded capacitances' when `a0` moved: those are
        // written, and the columns of those whose value moved are refactored. Otherwise every slot
        // is, and the refactor compares.
        let plain = ex.gshunt == 0.0 && ex.hold.is_empty() && ex.pt.is_none();
        let planned = self.tiered && plain && integ.is_some();
        if !planned {
            // this matrix's folded slots will not hold one `a0`'s values
            if let Some(plan) = self.tiers.as_deref_mut() {
                plan.jac_a0 = f64::NAN;
            }
        }
        let plan = if planned { self.tiers.as_deref_mut() } else { None };
        let (mut partial, mut a0_moved) = (false, false);
        match (integ, plan) {
            (Some(ig), Some(plan)) => {
                let a0 = ig.a0;
                // Fast holds the factored `a0` through grid jitter (the right-hand side below
                // keeps the step's own); Exact never does
                let hold_a0 = fast && !self.opts.exact && !self.fresh && a0_holds(a0, plan.jac_a0);
                let jac_a0 = if hold_a0 { plan.jac_a0 } else { a0 };
                self.dirty.clear();
                if plan.jac_a0.is_nan() {
                    for s in 0..self.jac.len() {
                        self.jac[s] = self.g[s] + a0 * self.c[s];
                    }
                } else {
                    // `jac` holds what the LU loaded last: a slot whose value moved, bit for bit,
                    // makes its column dirty, and no other column changed
                    let jac = &mut self.jac;
                    let (g, c, dirty) = (&self.g, &self.c, &mut self.dirty);
                    let mut write = |slots: &[u32], cols: &[u32]| {
                        for (&s, &col) in slots.iter().zip(cols) {
                            let s = s as usize;
                            let v = g[s] + jac_a0 * c[s];
                            if v.to_bits() != jac[s].to_bits() {
                                jac[s] = v;
                                dirty.push(col);
                            }
                        }
                    };
                    if !hold_a0 && plan.jac_a0.to_bits() != a0.to_bits() {
                        write(&plan.a0_slots, &plan.a0_slot_cols);
                        a0_moved = true;
                    }
                    write(&plan.nl_slots, &plan.nl_slot_cols);
                    partial = true;
                }
                // the `a0` the matrix holds: a held one stays pinned, so drift never accumulates
                plan.jac_a0 = jac_a0;
                for i in 0..=n {
                    self.dx[i] = -(self.f[i] + a0 * self.q[i] + ig.hist[i]);
                }
            }
            (Some(ig), None) => {
                for s in 0..self.jac.len() {
                    self.jac[s] = self.g[s] + ig.a0 * self.c[s];
                }
                for i in 0..=n {
                    self.dx[i] = -(self.f[i] + ig.a0 * self.q[i] + ig.hist[i]);
                }
            }
            (None, _) => {
                self.jac.copy_from_slice(&self.g);
                for i in 0..=n {
                    self.dx[i] = -self.f[i];
                }
            }
        }
        if ex.gshunt != 0.0 {
            for u in 1..=n {
                let d = self.diag[u] as usize;
                if d != 0 {
                    self.jac[d] += ex.gshunt;
                    self.dx[u] -= ex.gshunt * self.x[u];
                }
            }
        }
        for &(u, v, gh) in ex.hold {
            let d = self.diag[u as usize] as usize;
            self.jac[d] += gh;
            self.dx[u as usize] -= gh * (self.x[u as usize] - v);
        }
        if let Some((gpt, prev)) = ex.pt {
            for u in 1..=n {
                let d = self.diag[u] as usize;
                if d != 0 {
                    self.jac[d] += gpt;
                    self.dx[u] -= gpt * (self.x[u] - prev[u]);
                }
            }
        }
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.combine_ns += ns(since);
            let overhead = Instant::now();
            if partial {
                // the tiered path compared every slot it wrote: no dirty column is a bit-equal
                // matrix, counted without walking the whole matrix
                if !self.fresh && self.dirty.is_empty() {
                    p.same_matrix += 1;
                }
                p.last_matrix.clear();
            } else {
                if !self.fresh && p.last_matrix.len() == self.jac.len() && p.last_matrix.iter().zip(&self.jac).all(|(a, b)| a.to_bits() == b.to_bits()) {
                    p.same_matrix += 1;
                }
                p.last_matrix.clone_from(&self.jac);
            }
            p.profile_overhead_ns += ns(overhead);
        }
        let timed = self.profile.is_some().then(Instant::now);
        let full = self.fresh;
        let r = if full {
            self.lu.factor(&self.jac)
        } else if partial {
            if let Some(p) = self.profile.as_mut() {
                // a column with several moved slots is listed once per slot; the refactor's order
                // does not matter
                self.dirty.sort_unstable();
                self.dirty.dedup();
                p.columns_dirty += self.dirty.len() as u64;
                p.a0_moves += a0_moved as u64;
            }
            self.lu.refactor_dirty(&self.jac, &self.dirty)
        } else {
            self.lu.refactor(&self.jac)
        };
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            if full {
                p.factor_ns += ns(since);
                p.factors += 1;
            } else {
                p.refactor_ns += ns(since);
                p.refactors += 1;
            }
            (p.columns_skipped, p.columns_recomputed) = self.lu.column_counts();
        }
        if let Err(s) = r {
            self.fresh = true;
            return Err(NewtonFail::Singular(s.col + 1));
        }
        self.fresh = false;
        self.solve_rhs();
        Ok(())
    }

    fn solve_rhs(&mut self) {
        let timed = self.profile.is_some().then(Instant::now);
        self.lu.solve(&mut self.dx[1..]);
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.solve_ns += ns(since);
        }
        self.dx[0] = 0.0;
        self.stats.solves += 1;
    }

    /// Whether `x` moved from `x0` by more than Newton's own test allows at any unknown.
    /// A run at rest does not move, so this is a cheap test before `static_converged`.
    pub fn moved_from(&self, x0: &[f64]) -> bool {
        x0.len() != self.x.len() || (1..=self.n).any(|u| {
            let (x, old) = (self.x[u], x0[u]);
            !((x - old).abs() <= self.opts.reltol * x.abs().max(old.abs()) + self.abs_tol[u])
        })
    }

    /// Whether `x` solves the static system at `cx` (dynamic terms dropped, a step of unbounded
    /// length) by Newton's own test: one load and one solve, every unknown's update within
    /// `reltol * max(|x_new|, |x_old|) + vntol` (`abstol` for currents), and no device reporting
    /// non-convergence. `x` is left as it was; devices are reseated at `x` and the next solve
    /// factors afresh.
    pub fn static_converged(&mut self, cx: &EvalCx) -> bool {
        let (noncon, _) = self.load(cx);
        let mut converged = false;
        if self.solve_step(None, &Extras::default(), false).is_ok() {
            let mut moved = false;
            for u in 1..=self.n {
                let d = self.dx[u];
                let xo = self.x[u];
                let xn = xo + d;
                if !xn.is_finite() {
                    moved = true;
                    break;
                }
                if d.abs() > self.opts.reltol * xn.abs().max(xo.abs()) + self.abs_tol[u] {
                    moved = true;
                }
            }
            converged = !moved && noncon == 0;
        }
        self.reseat(cx);
        self.fresh = true;
        converged
    }

    /// Newton from `self.x`. `init` starts junctions at their critical voltage on the first
    /// iteration. Returns the iteration count.
    ///
    /// An exact cycle stops with `NoConvergence`: after the first iteration, the next iteration
    /// is a function of `x`, the banks' iteration history and the LU pivots. The values and
    /// history are compared bit for bit, and an unchanged count of kept pivot choices
    /// (`Lu::kept_pivots`) proves the pivots have not changed. Thus this stop never shortens a
    /// converging solve. Brent checkpoints
    /// start at eight iterations, so a Newton converging in under eight pays nothing for them.
    pub fn newton(&mut self, cx: &EvalCx, init: bool, integ: Option<Integ>, ex: &Extras, max_iter: u32) -> Result<u32, NewtonFail> {
        self.chord.contracting = false;
        self.iterate(cx, init, integ, ex, max_iter, 0.0)
    }

    /// `smooth`: the step continues the last one with nothing between them (no breakpoint, retry or
    /// restart); `steady_a0`: it also runs at the full order and the largest step, so its `a0` is
    /// the one the next steps keep (a Schur snapshot pays off there).
    pub(crate) fn transient_newton(&mut self, cx: &EvalCx, ig: Integ, itl: u32, start: f64, h: f64, smooth: bool, steady_a0: bool) -> Result<u32, NewtonFail> {
        let commits = self.banks.iter().map(|b| b.commits()).sum();
        self.chord.contracting &= smooth && self.chord.end == start && self.chord.commits == commits
            && (h - self.chord.last_h).abs() <= 0.02 * self.chord.last_h
            && (h - self.chord.h).abs() <= 0.02 * self.chord.h;
        self.chord.commits = commits;
        if self.try_direct_solve(cx, ig) || self.try_schur_solve(cx, ig) {
            // no Newton sequence measured a contraction for the chord
            self.chord.contracting = false;
            self.chord.last_h = h;
            self.chord.end = cx.t;
            self.schur.last_a0 = ig.a0;
            return Ok(1);
        }
        let result = self.iterate(cx, false, Some(ig), &Extras::default(), itl, h);
        self.chord.last_h = h;
        self.chord.end = cx.t;
        self.chord.contracting &= result.is_ok();
        if result.is_ok() {
            // a conducting transistor breaks every direct snapshot's line guard: skip its m solves
            let active_schur = self.schur.on && !self.opts.exact && cx.bypass && self.has_active_schur_devs(cx);
            if !active_schur {
                self.capture_direct(cx, ig.a0);
            } else {
                self.direct.valid = false;
            }
            if !self.direct.valid {
                self.capture_schur(cx, ig.a0, smooth, steady_a0);
            }
            self.schur.last_a0 = ig.a0;
        }
        result
    }

    /// A chord uses the current residual with the frozen LU. A step that fails
    /// to contract is discarded before changing x. A potentially changed
    /// Jacobian always gets an ordinary Newton confirmation, so charge_at_solution
    /// and the stiff error filter see the accepted step's C and numeric factors.
    fn chord_step(&mut self, cx: &EvalCx, ig: Integ, previous: Option<f64>) -> Option<bool> {
        self.check_tier_dirty();
        let plan = self.tiers.as_mut()?;
        if !plan.synced || (ig.a0 - plan.jac_a0).abs() > 0.02 * plan.jac_a0 { return None; }
        let timed = self.profile.is_some().then(Instant::now);
        let exact = plan.residual(&mut self.banks, &self.x, cx, self.chord.time, &mut self.f, &mut self.q);
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) { p.load_ns += ns(since); }
        self.stats.loads += 1;
        let exact = exact? && ig.a0 == plan.jac_a0;
        for i in 0..=self.n {
            self.dx[i] = -(self.f[i] + ig.a0 * self.q[i] + ig.hist[i]);
        }
        self.solve_rhs();
        if self.dx.iter().any(|d| !d.is_finite() || previous.is_some_and(|p| d.abs() > 0.4 * p)) {
            return None;
        }
        // A small chord correction would finish Newton. Confirm with the
        // current Jacobian from this same iterate before moving a single node.
        if !exact && (1..=self.n).all(|i| {
            let x = self.x[i];
            let d = self.dx[i];
            d.abs() <= self.opts.reltol * (x + d).abs().max(x.abs()) + self.abs_tol[i]
        }) {
            return None;
        }
        Some(exact)
    }

    fn iterate(&mut self, cx: &EvalCx, init: bool, integ: Option<Integ>, ex: &Extras, max_iter: u32, h: f64) -> Result<u32, NewtonFail> {
        self.first_move = (0.0, 0);
        self.q_at_solution = false;
        // a step boundary: Fast takes compiled LU plans here (Exact keeps the interpreted ones)
        if cx.bypass {
            self.lu.adopt();
        }
        let mut cx = cx.clone();
        // never under an operating point's aids: a shunted or held stage is not the circuit's point
        let plain = ex.gshunt == 0.0 && ex.hold.is_empty() && ex.pt.is_none();
        let single_pass = plain && cx.bypass && cx.tran && self.opts.bypass && self.opts.single_pass > 0;
        cx.settle = single_pass && self.opts.single_pass > 1;
        let chord_allowed = h > 0.0 && self.opts.tiers && self.profile.as_ref().is_none_or(|p| p.attrib.is_none());
        let mut previous = None;
        let mut last_noncon = None;
        for iter in 0..max_iter {
            cx.init_junctions = init && iter == 0;
            let trial = if chord_allowed && self.chord.contracting && !self.fresh && self.chord.uses < 6 && iter < 7 && iter + 1 < max_iter {
                integ.and_then(|ig| self.chord_step(&cx, ig, previous))
            } else { None };
            self.last_full = trial.is_none();
            let (noncon, at) = if trial.is_some() {
                self.chord.uses += 1;
                if let Some(p) = &mut self.profile { p.chord_updates += 1; }
                (0, None)
            } else {
                let status = self.load(&cx);
                self.solve_step(integ, ex, cx.bypass)?;
                self.chord.h = h;
                self.chord.time = cx.t;
                self.chord.uses = 0;
                status
            };
            if at.is_some() {
                last_noncon = at;
            }
            self.stats.iterations += 1;
            let timed = self.profile.is_some().then(Instant::now);
            let mut moved = false;
            let profiling = self.profile.is_some();
            let mut worst = (0.0, 0);
            let mut norm = 0.0_f64;
            for u in 1..=self.n {
                let d = self.dx[u];
                norm = norm.max(d.abs());
                if iter == 0 && (self.first_move.1 == 0 || d.abs() > self.first_move.0) {
                    self.first_move = (d.abs(), u as Unk);
                }
                let xo = self.x[u];
                let xn = xo + d;
                if !xn.is_finite() {
                    if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
                        p.update_ns += ns(since);
                    }
                    return Err(NewtonFail::NonFinite(u as Unk));
                }
                let tol = self.opts.reltol * xn.abs().max(xo.abs()) + self.abs_tol[u];
                if d.abs() > tol {
                    moved = true;
                    if profiling && d.abs() > worst.0 * tol {
                        worst = (d.abs() / tol, u);
                    }
                }
                self.x[u] = xn;
            }
            // An affine system solved with its own Jacobian has zero
            // contraction factor even when Fast omits its confirming solve.
            self.chord.contracting = chord_allowed && noncon == 0
                && ((!self.nonlinear && trial != Some(false)) || previous.is_some_and(|p| norm <= 0.4 * p));
            previous = Some(norm);
            let confirmed = trial != Some(false);
            let converged = confirmed && !moved && noncon == 0 && !cx.init_junctions && (iter > 0 || !self.nonlinear);
            if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
                p.update_ns += ns(since);
            }
            if converged {
                return Ok(iter + 1);
            }
            // Fast's single pass: the next load would leave every nonlinear device's part of the
            // solved system as it is (`Bank::settle`), so its iteration would only confirm `x`.
            // The load's flag judged the line made at the previous point against this load's
            // point; `settle` judges the line just solved at the point it returns, and refuses
            // whatever raised the flag (a limiter that would act, a B branch step, a value not
            // finite, a device without `settle`), so the flag does not gate it.
            let mut refused = None;
            if confirmed && single_pass && !cx.init_junctions {
                match self.settles(&cx) {
                    Ok(()) => return Ok(iter + 1),
                    Err(b) => refused = Some(b),
                }
            }
            if let Some(p) = self.profile.as_mut() {
                let why = match (cx.init_junctions, at) {
                    (true, _) => OpenBy::InitJunctions,
                    (false, Some((b, i))) if noncon > 0 => OpenBy::Instance(b as u32, i),
                    _ => match refused {
                        Some(b) => OpenBy::Settle(b as u32),
                        None if moved => OpenBy::Unknown(worst.1 as u32),
                        None => OpenBy::FirstIteration,
                    },
                };
                *p.open_by.entry(why).or_default() += 1;
            }
            if iter >= 7 {
                // Iteration eight creates the first checkpoint of this call. Compare before
                // replacing it, and only gather history when every unknown matches exactly.
                if iter > 7 && self.x[1..=self.n].iter().zip(&self.cycle_x).all(|(x, saved)| x.to_bits() == saved.to_bits()) {
                    self.iter_history.clear();
                    for bank in &self.banks {
                        bank.iter_state(&mut self.iter_history);
                    }
                    if self.iter_history.len() == self.cycle_history.len()
                        && self.iter_history.iter().zip(&self.cycle_history).all(|(x, saved)| x.to_bits() == saved.to_bits())
                        && self.lu.kept_pivots() == self.cycle_factors
                    {
                        self.stats.cycles += 1;
                        return Err(NewtonFail::NoConvergence { noncon: last_noncon });
                    }
                }
                if (iter + 1).is_power_of_two() {
                    self.cycle_x.clear();
                    self.cycle_x.extend_from_slice(&self.x[1..=self.n]);
                    self.cycle_history.clear();
                    for bank in &self.banks {
                        bank.iter_state(&mut self.cycle_history);
                    }
                    self.cycle_factors = self.lu.kept_pivots();
                }
            }
        }
        Err(NewtonFail::NoConvergence { noncon: last_noncon })
    }

    /// Asks every nonlinear bank whether it settles at `self.x` (`Bank::settle`), stopping at
    /// the first that does not: that bank is the error.
    fn settles(&mut self, cx: &EvalCx) -> Result<(), usize> {
        let timed = self.profile.is_some().then(Instant::now);
        let x = &self.x;
        let refused = self.banks.iter_mut().position(|b| b.nonlinear() && !b.settle(x, cx));
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            // device evaluation, as a load's
            p.load_ns += ns(since);
            match refused {
                Some(b) => {
                    p.settle_refused.resize(self.banks.len(), 0);
                    p.settle_refused[b] += 1;
                }
                None => p.settled += 1,
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// The charges at the accepted solution: `q + C dx` from the last load and solve. The
    /// linearised update keeps the discrete charge balance exact (E3 1.2). After a direct step
    /// `q` is already the charge at the solution (`try_direct_solve`).
    pub fn charge_at_solution(&self, out: &mut [f64]) {
        out.copy_from_slice(&self.q);
        if self.q_at_solution {
            out[0] = 0.0;
            return;
        }
        for s in self.c_slots() {
            let cv = self.c[s];
            if cv != 0.0 {
                out[self.slot_row[s] as usize] += cv * self.dx[self.slot_col[s] as usize];
            }
        }
        out[0] = 0.0;
    }

    /// Ascending, every slot `c` may hold a nonzero on after the last load: after a tiered load
    /// the plan's (`TierPlan::c_slots`), otherwise all.
    fn c_slots(&self) -> impl Iterator<Item = usize> + '_ {
        let plan = self.tiers.as_deref().filter(|_| self.tiered);
        let (list, all) = match plan {
            Some(plan) => (&plan.c_slots[..], 0..0),
            None => (&[][..], 1..self.c.len()),
        };
        list.iter().map(|&s| s as usize).chain(all)
    }

    /// Row `node` of the inverse of the last solved matrix, in ground-indexed scratch: one
    /// transposed solve. A voltage import's branch entry gives the response to raising its
    /// boundary value.
    pub fn gain_row(&mut self, node: u32, z: &mut [f64]) {
        debug_assert_eq!(z.len(), self.n + 1);
        z.fill(0.0);
        if node != 0 {
            z[node as usize] = 1.0;
            self.lu.solve_transposed(&mut z[1..]);
        }
    }

    /// Applies the stiff error filter `C (G + a0 C)^-1 a0` to a charge error. `a0 e` is
    /// its current defect; the solve turns that into an error of `x`, and `C` turns it back
    /// into charge, so the row tolerances are unchanged. Valid only while the LU holds this
    /// step's last Newton iteration matrix; it is reused without refactoring.
    pub fn filter_charge_error(&mut self, a0: f64, e: &mut [f64]) {
        let timed = self.profile.is_some().then(Instant::now);
        let v = &mut self.charge_error_v;
        debug_assert_eq!(v.len(), e.len());
        for (v, &error) in v.iter_mut().zip(e.iter()) {
            *v = a0 * error;
        }
        v[0] = 0.0;
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.estimate_ns += ns(since);
        }
        let timed = self.profile.is_some().then(Instant::now);
        self.lu.solve(&mut v[1..]);
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.solve_ns += ns(since);
        }
        self.stats.solves += 1;
        let timed = self.profile.is_some().then(Instant::now);
        e.fill(0.0);
        let v = &self.charge_error_v;
        for s in self.c_slots() {
            let cv = self.c[s];
            if cv != 0.0 {
                e[self.slot_row[s] as usize] += cv * v[self.slot_col[s] as usize];
            }
        }
        e[0] = 0.0;
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.estimate_ns += ns(since);
        }
    }

    /// Forces a full factor at the next solve (after a value change that may move pivots).
    pub fn refresh(&mut self) {
        self.fresh = true;
        self.direct.valid = false;
        self.schur.valid = false;
        self.schur.last_a0 = f64::NAN;
    }

    /// Allows or forbids Fast's direct steps (`try_direct_solve`; allowed by default). Forbidden,
    /// every transient step is a Newton solve, as before them.
    pub fn set_direct(&mut self, on: bool) {
        self.direct.on = on;
        self.direct.valid = false;
    }

    /// Transient steps taken by a direct step so far.
    pub fn direct_steps(&self) -> u64 {
        self.direct.steps
    }

    /// Whether a direct step's snapshot stands: taken, and no bank changed since
    /// (`Bank::state_gen`).
    pub fn direct_holds(&self) -> bool {
        self.direct.valid && self.direct.state_gen == self.banks_state_gen()
    }

    /// The sum of every bank's `state_gen`: each only grows, so the sum moves when any does.
    fn banks_state_gen(&self) -> u64 {
        self.banks.iter().fold(0u64, |sum, b| sum.wrapping_add(b.state_gen()))
    }

    /// Takes Fast's direct-step snapshot (`DirectState`) after a converged transient solve at `cx`
    /// and `a0`, when its last iteration loaded and factored on the tiered path under a time
    /// resolution and every iterating bank stands on lines; otherwise there is none.
    fn capture_direct(&mut self, cx: &EvalCx, a0: f64) {
        self.direct.valid = false;
        if !self.direct.on || self.opts.exact || !self.opts.tiers || !self.tiered || self.fresh || !self.last_full
            || !cx.bypass || !cx.tran || cx.src_scale != 1.0 || cx.gmin.to_bits() != self.opts.gmin.to_bits()
            || self.profile.as_ref().is_some_and(|p| p.attrib.is_some())
        {
            return;
        }
        if self.direct.skip > 0 {
            self.direct.skip -= 1;
            return;
        }
        let Some(plan) = self.tiers.as_deref_mut() else { return };
        if !plan.synced || !a0_holds(a0, plan.jac_a0) {
            return;
        }
        if self.banks.iter().zip(&plan.iterate).any(|(b, insts)| !insts.is_empty() && !b.affine_snapshot_ok(insts, cx)) {
            return;
        }
        let timed = self.profile.is_some().then(Instant::now);
        let n = self.n;
        let d = &mut self.direct;
        for v in [&mut d.rhs_try, &mut d.q_try, &mut d.x_try, &mut d.b_const, &mut d.d_const] {
            v.clear();
            v.resize(n + 1, 0.0);
        }
        // the time-varying part at the load's time, as a direct step adds it at its own
        plan.eval_timed_rhs(&mut self.banks, cx, &mut d.rhs_try, &mut d.q_try);
        for (b, insts) in self.banks.iter().zip(&plan.iterate) {
            if !insts.is_empty() && b.has_affine_timed_rhs() {
                b.affine_timed_rhs(insts, cx, &mut d.rhs_try, &mut d.q_try);
            }
        }
        for r in 1..=n {
            d.b_const[r] = self.f[r] - d.rhs_try[r];
            d.d_const[r] = self.q[r] - d.q_try[r];
        }
        // less G x and C x at the load's point (the solution less the last update)
        d.c_entries.clear();
        for s in 1..self.g.len() {
            let (r, col) = (self.slot_row[s] as usize, self.slot_col[s] as usize);
            if r == 0 || col == 0 {
                continue;
            }
            let at = self.x[col] - self.dx[col];
            let (g, c) = (self.g[s], self.c[s]);
            if g != 0.0 {
                d.b_const[r] -= g * at;
            }
            if c != 0.0 {
                d.d_const[r] -= c * at;
                d.c_entries.push((r as u32, col as u32, s as u32));
            }
        }
        // the `a0` the LU holds, which a held step's own may differ from within `A0_HOLD_REL`
        d.a0 = plan.jac_a0;
        d.gmin = cx.gmin;
        d.since_capture = 0;
        d.valid = true;
        self.direct.state_gen = self.banks_state_gen();
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.combine_ns += ns(since);
        }
    }

    /// The snapshot no longer serves: a guard that failed on its first step backs the next
    /// snapshots off (`DirectState::backoff`).
    fn drop_direct(&mut self, guard_failed: bool) {
        let d = &mut self.direct;
        if guard_failed && d.since_capture == 0 {
            d.backoff = (d.backoff * 2).clamp(1, MAX_BACKOFF);
            d.skip = d.backoff;
        }
        d.valid = false;
    }

    /// Fast's direct step for the transient step at `cx` with `ig` (`DirectState`): one solve on
    /// the snapshot's factored system, taken when every iterating instance agrees with its line at
    /// the solution. True when it set `x`, `dx` and `q` (the charge at the solution); false, with
    /// nothing changed, when Newton must solve the step.
    fn try_direct_solve(&mut self, cx: &EvalCx, ig: Integ) -> bool {
        if !self.direct.valid {
            return false;
        }
        self.check_tier_dirty();
        let holds = self.direct.on && !self.opts.exact && self.opts.tiers && !self.fresh && cx.bypass && cx.tran && cx.src_scale == 1.0
            && a0_holds(ig.a0, self.direct.a0) && self.direct.gmin.to_bits() == cx.gmin.to_bits()
            && self.direct.state_gen == self.banks_state_gen()
            && self.tiers.as_ref().is_some_and(|p| p.synced && p.jac_a0.to_bits() == self.direct.a0.to_bits());
        if !holds {
            self.drop_direct(false);
            return false;
        }
        let timed = self.profile.is_some().then(Instant::now);
        let n = self.n;
        let plan = self.tiers.as_deref_mut().expect("checked above");
        let d = &mut self.direct;
        d.rhs_try.copy_from_slice(&d.b_const);
        d.q_try.copy_from_slice(&d.d_const);
        plan.eval_timed_rhs(&mut self.banks, cx, &mut d.rhs_try, &mut d.q_try);
        for (b, insts) in self.banks.iter().zip(&plan.iterate) {
            if !insts.is_empty() && b.has_affine_timed_rhs() {
                b.affine_timed_rhs(insts, cx, &mut d.rhs_try, &mut d.q_try);
            }
        }
        d.x_try[0] = 0.0;
        for r in 1..=n {
            d.x_try[r] = -(d.rhs_try[r] + ig.a0 * d.q_try[r] + ig.hist[r]);
        }
        // the LU holds G + d.a0 C: correct for the step's own a0 about the last solution, which
        // leaves a residual of (a0 - d.a0) C (x - x_prev), far under the tolerances
        let da0 = ig.a0 - d.a0;
        if da0 != 0.0 {
            for &(r, col, s) in &d.c_entries {
                d.x_try[r as usize] -= da0 * self.c[s as usize] * self.x[col as usize];
            }
        }
        let solving = self.profile.is_some().then(Instant::now);
        self.lu.solve(&mut d.x_try[1..]);
        self.stats.solves += 1;
        let guarding = self.profile.is_some().then(Instant::now);
        let finite = d.x_try[1..].iter().all(|v| v.is_finite());
        let agrees = finite && self.banks.iter().zip(&plan.iterate).all(|(b, insts)| insts.is_empty() || b.affine_guard(&d.x_try, insts, cx));
        if let (Some(since), Some(solving), Some(guarding), Some(p)) = (timed, solving, guarding, self.profile.as_mut()) {
            p.combine_ns += u64::try_from((solving - since).as_nanos()).unwrap_or(u64::MAX);
            p.solve_ns += u64::try_from((guarding - solving).as_nanos()).unwrap_or(u64::MAX);
            p.load_ns += ns(guarding);
        }
        if !agrees {
            // a transistor whose line missed is active: the next snapshot is a Schur one holding it
            if finite && self.schur.on {
                for (b, insts) in self.banks.iter_mut().zip(&plan.iterate) {
                    if !insts.is_empty() && b.supports_schur() {
                        b.schur_heat(&self.direct.x_try, insts, cx);
                    }
                }
            }
            self.drop_direct(true);
            return false;
        }
        let timed = self.profile.is_some().then(Instant::now);
        let d = &mut self.direct;
        for r in 1..=n {
            self.dx[r] = d.x_try[r] - self.x[r];
            self.x[r] = d.x_try[r];
        }
        self.dx[0] = 0.0;
        // the charge at the solution: d + d_timed(t) + C x
        self.q.copy_from_slice(&d.q_try);
        for &(r, col, s) in &d.c_entries {
            self.q[r as usize] += self.c[s as usize] * self.x[col as usize];
        }
        self.q[0] = 0.0;
        self.q_at_solution = true;
        d.steps += 1;
        d.since_capture += 1;
        d.backoff = 0;
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.update_ns += ns(since);
        }
        true
    }

    /// Allows or forbids Fast's Schur steps (`try_schur_solve`; allowed by default).
    pub fn set_schur(&mut self, on: bool) {
        self.schur.on = on;
        self.schur.valid = false;
    }

    /// Fast's Schur steps so far: (steps taken, inner Newton iterations, snapshots built, steps
    /// whose inner Newton failed, steps a guard turned back).
    pub fn schur_stats(&self) -> (u64, u64, u64, u64, u64) {
        let s = &self.schur;
        (s.steps, s.inner_iters, s.builds, s.fails, s.trips)
    }

    /// Transient steps taken by a Schur step so far.
    pub fn schur_steps(&self) -> u64 {
        self.schur.steps
    }

    /// Whether a Schur step's snapshot stands: taken, and no bank changed since; with the size of
    /// its dense system.
    pub fn schur_holds(&self) -> Option<usize> {
        (self.schur.valid && self.schur.state_gen == self.banks_state_gen()).then_some(self.schur.m)
    }

    /// Takes Fast's Schur snapshot (`crate::schur`) after a converged transient solve at `cx` and
    /// `a0` that left no direct-step snapshot, on the same conditions as that one: its last
    /// iteration loaded and factored on the tiered path under a time resolution.
    /// Only on a smooth step whose `a0` the next ones keep (`steady_a0`, or the last step's held):
    /// a snapshot on a climbing step size dies at the next step's `a0` before it pays for its `Z`.
    fn capture_schur(&mut self, cx: &EvalCx, a0: f64, smooth: bool, steady_a0: bool) {
        self.schur.valid = false;
        if !(smooth && (steady_a0 || a0_holds(a0, self.schur.last_a0))) {
            return;
        }
        if !self.schur.on || self.opts.exact || !self.opts.tiers || !self.tiered || self.fresh || !self.last_full
            || !cx.bypass || !cx.tran || cx.src_scale != 1.0 || cx.gmin.to_bits() != self.opts.gmin.to_bits()
            || self.profile.as_ref().is_some_and(|p| p.attrib.is_some())
        {
            return;
        }
        let state_gen = self.banks_state_gen();
        let Some(plan) = self.tiers.as_deref_mut() else { return };
        if !plan.synced || !a0_holds(a0, plan.jac_a0) {
            return;
        }
        let timed = self.profile.is_some().then(Instant::now);
        // the `a0` the LU holds
        let held = plan.jac_a0;
        let view = View { banks: &mut self.banks, plan, lu: &mut self.lu, n: self.n };
        let solves = self.schur.build(view, &self.g, &self.c, &self.f, &self.q, &self.x, &self.dx, &self.slot_row, &self.slot_col, &self.abs_tol, held, cx, state_gen);
        self.stats.solves += solves;
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.solve_ns += ns(since);
        }
    }

    /// Whether an iterating instance of a bank with Schur steps is conducting (or did lately), so
    /// a Schur snapshot, not a direct one, can serve the next steps.
    fn has_active_schur_devs(&self, cx: &EvalCx) -> bool {
        let Some(plan) = self.tiers.as_deref() else { return false };
        self.banks.iter().zip(&plan.iterate).any(|(bank, insts)| {
            !insts.is_empty() && bank.supports_schur() && insts.iter().any(|&i| bank.schur_active(i as usize, cx))
        })
    }

    /// Fast's Schur step for the transient step at `cx` with `ig` (`crate::schur`): the active
    /// transistors' dense Newton on the snapshot's factored system, taken when every other
    /// iterating instance agrees with its line at the solution. True when it set `x`, `dx` and `q`
    /// (the charge at the solution); false, with nothing changed (the transistors' iteration
    /// history put back), when Newton must solve the step. Exact never takes one.
    pub fn try_schur_solve(&mut self, cx: &EvalCx, ig: Integ) -> bool {
        if !self.schur.valid {
            return false;
        }
        self.check_tier_dirty();
        let holds = self.schur.on && !self.opts.exact && self.opts.tiers && !self.fresh && cx.bypass && cx.tran && cx.src_scale == 1.0
            && a0_holds(ig.a0, self.schur.a0) && self.schur.gmin.to_bits() == cx.gmin.to_bits()
            && self.schur.state_gen == self.banks_state_gen()
            && self.tiers.as_ref().is_some_and(|p| p.synced && p.jac_a0.to_bits() == self.schur.a0.to_bits());
        if !holds {
            self.schur.valid = false;
            return false;
        }
        let timed = self.profile.is_some().then(Instant::now);
        let plan = self.tiers.as_deref_mut().expect("checked above");
        let view = View { banks: &mut self.banks, plan, lu: &mut self.lu, n: self.n };
        let outcome = self.schur.step(view, &mut self.x, &mut self.dx, &mut self.q, cx, ig.a0, ig.hist);
        self.stats.solves += 1;
        if let (Some(since), Some(p)) = (timed, self.profile.as_mut()) {
            p.load_ns += ns(since);
        }
        if outcome != Outcome::Taken {
            return false;
        }
        self.q_at_solution = true;
        true
    }

    pub fn lu_counts(&self) -> (u64, u64) {
        self.lu.counts()
    }

    /// The sparse factor's size and work: (entries of L and U, multiply-subtracts a refactor and a
    /// solve do); None for the dense LU or before the first factor.
    pub fn lu_work(&self) -> Option<(usize, usize, usize)> {
        self.lu.work()
    }

    /// What the LU's compiled plan in use cost and made, if any (`Options::plan_jit`).
    pub fn lu_compiled(&self) -> Option<crate::sparse::compiled::CompileStats> {
        self.lu.compiled_stats()
    }

    /// (full factors, those that changed the pivot sequence) so far: what a compiled factor
    /// plan would be rebuilt on.
    pub fn lu_pivots(&self) -> (u64, u64) {
        (self.lu.counts().0, self.lu.pivot_changes())
    }

    /// Names a Newton failure in design terms.
    pub fn diag_of(&self, fail: NewtonFail, kind: DiagKind, what: &str) -> SimDiag {
        let mut at = Vec::new();
        let message = match fail {
            NewtonFail::Singular(u) => {
                at.push(self.unknowns[u as usize].name.clone());
                return SimDiag {
                    kind: DiagKind::Singular,
                    message: format!("{what}: the matrix is singular at {} (a node with no DC path to ground, or a loop of voltage sources and inductors)", self.unknowns[u as usize].name),
                    at,
                    time: None,
                    partial: Some(self.x.clone()),
                };
            }
            NewtonFail::NonFinite(u) => {
                at.push(self.unknowns[u as usize].name.clone());
                format!("{what}: the solution overflowed at {}", self.unknowns[u as usize].name)
            }
            NewtonFail::NoConvergence { noncon } => {
                let mut reason = None;
                if let Some((b, i)) = noncon {
                    at.push(self.banks[b].inst_name(i as usize).to_string());
                    reason = self.banks[b].noncon_reason(i as usize);
                }
                // the rows with the largest residual at the last iterate
                let mut rows: Vec<(f64, usize)> = (1..=self.n).map(|u| (self.f[u].abs(), u)).collect();
                rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                for &(_, u) in rows.iter().take(3) {
                    at.push(self.unknowns[u].name.clone());
                }
                match reason {
                    Some(reason) => format!("{what}: Newton did not converge ({reason})"),
                    None => format!("{what}: Newton did not converge"),
                }
            }
        };
        SimDiag { kind, message, at, time: None, partial: Some(self.x.clone()) }
    }
}
