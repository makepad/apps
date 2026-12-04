//! The three-tier load (`tiers`, ESIMRT S3). A transient load folds the linear devices (R, C, L,
//! K, E, F, G, H, V and I, and a GPIO pad at rest) and evaluates the others on top:
//! - its `g` and `c` are bit-equal to a whole load's, and `f` and `q` agree within rounding, on a
//!   circuit with every kind of device;
//! - a Newton iteration's factor with it is bit-equal to one without it, whatever moved between
//!   iterations;
//! - a transient with it agrees with one without it within rounding-level differences;
//! - a value edit mid-run is heard at once: the load right after it is bit-equal to a fresh
//!   solver's built with the new value, and the run follows the whole-load reference from there,
//!   in Exact and in Fast;
//! - a GPIO pad folds while it rests, iterates from a write through its edge's ramp and folds
//!   again once an accepted point lies past the ramp, the loads bit-equal in `g` and `c` to whole
//!   ones throughout, a state set on its bank directly (a rewind) included;
//! - Fast's direct step (`Solver::try_direct_solve`) solves an op-amp voice inside its rails on
//!   the factored snapshot for nearly every step, within a hair of Newton's run, its charge at the
//!   solution exact, and hands a clipping voice back to Newton at the clamp's corner; every way a
//!   bank changes past the solver (a state set, a pin write, an echo's gain, a value) drops its
//!   snapshot; and a boundary's time-varying terms are its load's at `x = 0`, bit for bit.

use fab_elec_sim::analysis::op::operating_point;
use fab_elec_sim::analysis::tran::{Accepted, Stepper};
use fab_elec_sim::circuit::{Boundary, BoundaryKind};
use fab_elec_sim::dev::boundary::Table;
use fab_elec_sim::expr::Expr;
use fab_elec_sim::livesim::FAST_RELTOL;
use fab_elec_sim::newton::{Extras, Integ};
use fab_elec_sim::stamp::{Bank, Stamps, Tier, UnkKind};
use fab_elec_sim::{BKind, CtlKind, GpioParams, ModelKind, PinMode, PinPull, SimCircuit, Solver, Source, Wave};
use std::sync::Arc;

const PIN: GpioParams = GpioParams { r_on_h: 25.0, r_on_l: 20.0, r_pull: 40e3, r_leak: 1e12, t_edge: 5e-9, vih: 0.55, vil: 0.45 };

fn expr(text: &str) -> Expr {
    Expr::parse(text).unwrap_or_else(|e| panic!("{text} parses: {e}"))
}

/// Every kind of device around one supply: folded ones (R, C, L, K, E, F, G, H, a DC V, a pulsed V,
/// a noise I, a resting GPIO) and iterating ones (D, Q, B, S).
fn mixed() -> SimCircuit {
    let mut c = SimCircuit::new();
    c.model("dm", ModelKind::Diode, &[("cjo", 2e-12), ("rs", 5.0), ("bv", 6.0)]);
    c.model("npn", ModelKind::Npn, &[("is", 1e-15), ("cje", 2e-12), ("cjc", 1e-12), ("tf", 3e-10)]);
    c.model("swm", ModelKind::Sw, &[("ron", 10.0), ("roff", 1e6), ("vt", 0.5), ("vh", 0.1), ("vband", 0.05)]);
    c.v("vdd", "vdd", "0", Source::dc(5.0));
    c.v("vin", "in", "0", Source::wave(Wave::Pulse { v1: 0.0, v2: 1.0, td: 1e-6, tr: 1e-7, tf: 1e-7, pw: 5e-6, per: 1e-5 }));
    c.i("inoise", "nz", "0", Source::wave(Wave::Noise { seed: 7, sigma: 1e-6, dt: 1e-7, base: 1e-7 }));
    c.r("rnz", "nz", "0", 1e3);
    c.r("r1", "in", "a", 1e3);
    c.c("c1", "a", "0", 1e-9);
    c.d("d1", "a", "b", "dm");
    c.r("r2", "b", "0", 2.2e3);
    c.r("rb", "a", "base", 10e3);
    c.q("q1", "col", "base", "0", "npn");
    c.r("rc", "vdd", "col", 4.7e3);
    c.l("l1", "col", "lx", 1e-6);
    c.l("l2", "ly", "0", 1e-6);
    c.k("k1", "l1", "l2", 0.5);
    c.r("rl", "lx", "0", 100.0);
    c.r("rly", "ly", "0", 50.0);
    c.vctl("e1", CtlKind::Vcvs, "e", "0", "a", "0", 2.0);
    c.r("re", "e", "0", 1e3);
    c.vctl("g1", CtlKind::Vccs, "g", "0", "b", "0", 1e-3);
    c.r("rg", "g", "0", 1e3);
    c.ictl("f1", CtlKind::Cccs, "fo", "0", "vdd", 0.01);
    c.r("rf", "fo", "0", 1e3);
    c.ictl("h1", CtlKind::Ccvs, "ho", "0", "vin", 100.0);
    c.r("rh", "ho", "0", 1e3);
    c.b("b1", BKind::I, "bo", "0", expr("1e-3*tanh(v(a))"));
    c.r("rbo", "bo", "0", 1e3);
    c.sw("s1", "vdd", "so", "a", "0", "swm", false);
    c.r("rso", "so", "0", 1e3);
    c.gpio("p1", "pad", "vdd", "0", PIN, PinMode::Input(PinPull::Up));
    c.r("rpad", "pad", "0", 1e5);
    c
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn tiered_load_matches_whole_load() {
    // one loads whole
    let mut whole = Solver::new(&mixed()).expect("the mixed circuit builds");
    whole.opts.tiers = false;
    let mut tiered = Solver::new(&mixed()).expect("the mixed circuit builds");
    let tiers: Vec<(&str, Tier)> = tiered.banks.iter().flat_map(|b| (0..b.len()).map(move |i| (b.kind(), b.tier(i)))).collect();
    for (kind, tier) in &tiers {
        let folded = matches!(*kind, "R" | "C" | "L" | "K" | "ctl" | "V" | "I" | "GPIO");
        assert_eq!(tier.folded(), folded, "{kind} is folded exactly when it is linear (a pad at rest is): {tier:?}");
    }
    assert_eq!(tiers.iter().filter(|t| t.1 == Tier::Timed).count(), 2, "the pulsed V and the noise I follow time");
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for round in 0..6 {
        for u in 1..whole.x.len() {
            let v = if whole.unknowns[u].kind == UnkKind::Voltage { 6.0 * rng.next() - 1.0 } else { 1e-3 * (rng.next() - 0.5) };
            whole.x[u] = v;
            tiered.x[u] = v;
        }
        let mut cx = whole.base_cx();
        cx.tran = true;
        // two loads at each time (a Newton iteration's), the pulse's edge and plateau, the noise
        cx.t = (round / 2) as f64 * 1.03e-6;
        cx.limit = round > 0;
        let (a, b) = (whole.load(&cx), tiered.load(&cx));
        assert_eq!(a.0, b.0, "round {round}: the same instances flag non-convergence");
        for s in 1..whole.g.len() {
            let (r, c) = (&whole.unknowns[whole.slot_row[s] as usize].name, &whole.unknowns[whole.slot_col[s] as usize].name);
            assert_eq!(whole.g[s].to_bits(), tiered.g[s].to_bits(), "round {round}: g[{r}, {c}] {:e} against {:e}", whole.g[s], tiered.g[s]);
            assert_eq!(whole.c[s].to_bits(), tiered.c[s].to_bits(), "round {round}: c[{r}, {c}] {:e} against {:e}", whole.c[s], tiered.c[s]);
        }
        // f and q: the folded part is a product against each row's entries, so rounding is
        // measured against the size of the row's terms
        for u in 1..whole.f.len() {
            let mut scale_f = 0.0f64;
            let mut scale_q = 0.0f64;
            for s in 1..whole.g.len() {
                if whole.slot_row[s] as usize == u {
                    let xc = whole.x[whole.slot_col[s] as usize].abs();
                    scale_f += whole.g[s].abs() * xc;
                    scale_q += whole.c[s].abs() * xc;
                }
            }
            let name = &whole.unknowns[u].name;
            let (fa, fb, qa, qb) = (whole.f[u], tiered.f[u], whole.q[u], tiered.q[u]);
            assert!((fa - fb).abs() <= 1e-14 * (scale_f + fa.abs()) + 1e-300, "round {round}: f[{name}] {fa:e} against {fb:e} (terms {scale_f:e})");
            assert!((qa - qb).abs() <= 1e-14 * (scale_q + qa.abs()) + 1e-300, "round {round}: q[{name}] {qa:e} against {qb:e} (terms {scale_q:e})");
        }
    }
    let plan = tiered.tiers.as_ref().expect("a transient load builds the plan");
    println!("{}", plan.report(&tiered.banks));
}

/// The accepted points of a transient from the operating point to `t_end`, with `edit` applied at
/// the first accepted point at or after its time (a `set_param`, then a restart, as live mode does;
/// `whole_after` turns the tiers off there, so the rest runs on whole loads). Every step is a
/// Newton solve (`Solver::set_direct` off): these runs hold the tiered load to the whole one
/// within rounding, which Fast's direct step, agreeing within Fast's tolerance, is not (its own
/// proofs are `direct_solve_*`).
fn run(c: &SimCircuit, res: f64, t_end: f64, edit: Option<(f64, &str, f64)>, whole_after: bool) -> (Solver, Vec<(f64, Vec<f64>)>) {
    let mut s = Solver::new(c).expect("the circuit builds");
    s.set_direct(false);
    let mut st = Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
    st.set_res(&mut s, res);
    let mut points = Vec::new();
    let mut pending = edit;
    while st.t() < t_end {
        st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| points.push((a.t, s.x.clone()))).expect("the transient runs");
        if let Some((at, name, value)) = pending {
            if st.t() >= at {
                assert!(s.set_param(name, "value", value), "{name} takes a value");
                if whole_after {
                    s.opts.tiers = false;
                }
                st.restart(&s);
                pending = None;
            }
        }
    }
    (s, points)
}

/// A divider with a capacitor and a diode clamp, its lower resistor changed mid-run.
fn divider(r2: f64) -> SimCircuit {
    let mut c = SimCircuit::new();
    c.model("dm", ModelKind::Diode, &[("cjo", 1e-12)]);
    c.v("v1", "in", "0", Source::dc(5.0));
    c.r("r1", "in", "out", 1e3);
    c.r("r2", "out", "0", r2);
    c.c("c1", "out", "0", 10e-9);
    c.d("d1", "out", "clamp", "dm");
    c.r("r3", "clamp", "0", 4.7e3);
    c
}

#[test]
fn a_resistor_edit_mid_run_is_heard_at_once() {
    let (t_edit, t_end) = (40e-6, 120e-6);
    for (mode, res) in [("Exact", 0.0), ("Fast", 4e-6)] {
        let (_, plain) = run(&divider(1e3), res, t_end, None, false);
        let (edited, tiered) = run(&divider(1e3), res, t_end, Some((t_edit, "r2", 4.7e3)), false);
        let (_, whole) = run(&divider(1e3), res, t_end, Some((t_edit, "r2", 4.7e3)), true);
        let out = edited.unknown("out").expect("out") as usize;
        // the same run up to the edit, bit for bit
        let before = tiered.iter().take_while(|p| p.0 < t_edit).count();
        assert!(before > 3, "{mode}: points before the edit");
        for (a, b) in tiered.iter().zip(&plain).take(before) {
            assert_eq!((a.0.to_bits(), a.1[out].to_bits()), (b.0.to_bits(), b.1[out].to_bits()), "{mode}: the runs agree before the edit at {:e}", a.0);
        }
        // after it, the tiered run follows the whole-load reference within rounding
        assert_eq!(tiered.len(), whole.len(), "{mode}: the same steps after the edit");
        for (a, b) in tiered.iter().zip(&whole) {
            assert_eq!(a.0.to_bits(), b.0.to_bits(), "{mode}: the same step times");
            assert!((a.1[out] - b.1[out]).abs() <= 1e-9 * b.1[out].abs() + 1e-12, "{mode}: out at {:e}: {:e} against the whole-load {:e}", a.0, a.1[out], b.1[out]);
        }
        // and it is heard: the edited run settles where a fresh solver with the new value sits,
        // the unedited one where the old value's does (ten time constants on)
        let end = |p: &[(f64, Vec<f64>)]| p.last().expect("points").1[out];
        let rest = |r2: f64| {
            let mut s = Solver::new(&divider(r2)).expect("builds");
            operating_point(&mut s, false).expect("the divider's operating point");
            s.x[out]
        };
        let (old, new, old_rest, new_rest) = (end(&plain), end(&tiered), rest(1e3), rest(4.7e3));
        assert!((old - old_rest).abs() < 1e-3 && (new - new_rest).abs() < 1e-3 && (new - old).abs() > 0.5,
            "{mode}: out settles at {old} unedited (rest {old_rest}), {new} edited (rest {new_rest})");
    }
    // the load right after an edit is a fresh solver's with the new value, bit for bit
    let mut edited = Solver::new(&divider(1e3)).expect("builds");
    let mut fresh = Solver::new(&divider(4.7e3)).expect("builds");
    let mut cx = edited.base_cx();
    cx.tran = true;
    cx.limit = false;
    cx.t = 3e-6;
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for u in 1..edited.x.len() {
        let v = 5.0 * rng.next();
        edited.x[u] = v;
        fresh.x[u] = v;
    }
    edited.load(&cx);
    assert!(edited.set_param("r2", "value", 4.7e3), "r2 takes a value");
    edited.load(&cx);
    fresh.load(&cx);
    for (what, a, b) in [("g", &edited.g, &fresh.g), ("c", &edited.c, &fresh.c), ("f", &edited.f, &fresh.f), ("q", &edited.q, &fresh.q)] {
        for (k, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "{what}[{k}] after the edit {x:e} against a fresh solver's {y:e}");
        }
    }
}

/// The matrix a tiered Newton iteration factors is the whole one, bit for bit, whatever moved
/// between iterations: `a0` held, `a0` changed, a new time, a non-transient load between (the
/// operating point's), a value edit. Checked through the factor itself: the same right-hand side
/// solved through both solvers' LUs gives the same bits, so the partial matrix and the refactor of
/// only the dirty columns leave nothing stale.
#[test]
fn tiered_iterations_factor_the_whole_matrix() {
    // one loads whole
    let mut whole = Solver::new(&mixed()).expect("the mixed circuit builds");
    whole.opts.tiers = false;
    let mut tiered = Solver::new(&mixed()).expect("the mixed circuit builds");
    let n1 = whole.x.len();
    let hist = vec![0.0; n1];
    let mut rng = Rng(0x51_7cc1_b727_220a);
    let mut x = vec![0.0; n1];
    let a0s = [1e6, 1e6, 1e6, 2e6, 2e6, 1e6, 1e6, 3e5, 3e5, 3e5, 1e6, 1e6];
    for (k, &a0) in a0s.iter().enumerate() {
        for u in 1..n1 {
            x[u] = if whole.unknowns[u].kind == UnkKind::Voltage { 5.0 * rng.next() } else { 1e-3 * (rng.next() - 0.5) };
        }
        let mut cx = whole.base_cx();
        cx.tran = true;
        cx.t = (k / 3) as f64 * 2.1e-6;
        if k == 5 {
            // an operating-point load between: the folded slots are written whole
            let dc = whole.base_cx();
            whole.load(&dc);
            tiered.load(&dc);
        }
        if k == 9 {
            assert!(whole.set_param("r1", "value", 1.5e3) && tiered.set_param("r1", "value", 1.5e3), "r1 takes a value");
        }
        for s in [&mut whole, &mut tiered] {
            s.x.copy_from_slice(&x);
            let _ = s.newton(&cx, false, Some(Integ { a0, hist: &hist }), &Extras::default(), 1);
        }
        let e: Vec<f64> = (0..n1).map(|i| if i == 0 { 0.0 } else { rng.next() - 0.5 }).collect();
        let (mut ew, mut et) = (e.clone(), e);
        whole.filter_charge_error(a0, &mut ew);
        tiered.filter_charge_error(a0, &mut et);
        for (i, (a, b)) in ew.iter().zip(&et).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "iteration {k} (a0 {a0:e}): the factors solve row {i} to {a:e} and {b:e}");
        }
    }
}

/// The mixed circuit's transient with and without the tiers, Fast and Exact. The residual's
/// rounding differs, so the error estimates do in their last bits and the step sizes part after a
/// few steps; until then the solutions agree to rounding, and the runs take about as many steps
/// and end in the same state.
#[test]
fn tiered_transient_matches_whole_loads() {
    for res in [0.0, 1e-6] {
        let mut reference = mixed();
        reference.opts.tiers = false;
        let (s, a) = run(&mixed(), res, 20e-6, None, false);
        let (_, b) = run(&reference, res, 20e-6, None, false);
        let mut same = 0;
        let mut worst = 0.0f64;
        for (p, q) in a.iter().zip(&b) {
            if p.0 != q.0 {
                break;
            }
            same += 1;
            for (x, y) in p.1.iter().zip(&q.1) {
                worst = worst.max((x - y).abs() / (y.abs() + 1e-6));
            }
        }
        println!("res {res:e}: {} and {} points, the first {same} the same steps, worst relative difference {worst:e}", a.len(), b.len());
        assert!(same >= 5, "res {res:e}: the steps part at point {same}");
        assert!(worst < 1e-6, "res {res:e}: worst relative difference {worst:e} over the first {same} points");
        assert!((a.len() as f64 - b.len() as f64).abs() <= 0.05 * b.len() as f64, "res {res:e}: {} points against {}", a.len(), b.len());
        // the end within the step control's own reach: Exact's tolerance, Fast's coarser one
        let (ea, eb) = (&a.last().expect("points").1, &b.last().expect("points").1);
        let tol = if res == 0.0 { 1e-3 } else { 5e-3 };
        for u in 1..ea.len() {
            if s.unknowns[u].kind == UnkKind::Voltage && s.unknowns[u].name != "nz" {
                assert!((ea[u] - eb[u]).abs() < tol * eb[u].abs().max(1.0), "res {res:e}: {} ends at {:e} against {:e}", s.unknowns[u].name, ea[u], eb[u]);
            }
        }
    }
}

#[test]
fn a_smooth_rc_reuses_the_lu_and_refactors_after_an_edit() {
    let mut c = SimCircuit::new();
    c.opts.profile = true;
    c.v("drive", "in", "0", Source::wave(Wave::Sin { vo: 1.0, va: 0.5, freq: 1e3, td: 0.0, theta: 0.0, phase: 0.0 }));
    c.r("feed", "in", "out", 1e3);
    c.c("cap", "out", "0", 1e-8);
    let mut reference = c.clone();
    reference.opts.tiers = false;
    for res in [0.0, 1e-6] {
        let edit = Some((64e-6, "feed", 2e3));
        let (s, points) = run(&c, res, 128e-6, edit, false);
        let (_, expected) = run(&reference, res, 128e-6, edit, false);
        let profile = s.profile.as_ref().unwrap();
        assert!(profile.chord_updates > 0 && profile.refactors < s.stats.iterations - 1,
            "res {res}: a smooth step reuses its LU, {} chord updates", profile.chord_updates);
        let out = s.unknown("out").unwrap() as usize;
        for (t, x) in points {
            let k = expected.partition_point(|p| p.0 < t).min(expected.len() - 1);
            let (t1, hi) = &expected[k];
            let (t0, lo) = &expected[k.saturating_sub(1)];
            let v = if t1 == t0 { hi[out] } else { lo[out] + (t - t0) / (t1 - t0) * (hi[out] - lo[out]) };
            assert!((x[out] - v).abs() < 1e-5, "res {res} at {t}: {} V against {v} V", x[out]);
        }
    }
}

/// One load of each at `x` and `t` (a transient's, limiting on): `g` and `c` bit-equal, `f` and `q`
/// within the rounding of each row's terms.
fn same_load(whole: &mut Solver, tiered: &mut Solver, x: &[f64], t: f64, what: &str) {
    whole.x.copy_from_slice(x);
    tiered.x.copy_from_slice(x);
    let mut cx = whole.base_cx();
    cx.tran = true;
    cx.t = t;
    let (a, b) = (whole.load(&cx), tiered.load(&cx));
    assert_eq!(a.0, b.0, "{what}: the same instances flag non-convergence");
    for s in 1..whole.g.len() {
        assert_eq!(whole.g[s].to_bits(), tiered.g[s].to_bits(), "{what}: g[{s}] {:e} against {:e}", whole.g[s], tiered.g[s]);
        assert_eq!(whole.c[s].to_bits(), tiered.c[s].to_bits(), "{what}: c[{s}] {:e} against {:e}", whole.c[s], tiered.c[s]);
    }
    for u in 1..whole.f.len() {
        let mut scale = 0.0f64;
        for s in 1..whole.g.len() {
            if whole.slot_row[s] as usize == u {
                scale += (whole.g[s].abs() + whole.c[s].abs()) * x[whole.slot_col[s] as usize].abs();
            }
        }
        let (fa, fb, qa, qb) = (whole.f[u], tiered.f[u], whole.q[u], tiered.q[u]);
        assert!((fa - fb).abs() <= 1e-14 * (scale + fa.abs()) + 1e-300, "{what}: f[{u}] {fa:e} against {fb:e}");
        assert!((qa - qb).abs() <= 1e-14 * (scale + qa.abs()) + 1e-300, "{what}: q[{u}] {qa:e} against {qb:e}");
    }
}

/// A GPIO pad folds while it rests and iterates while its edge ramps: a write starts the ramp (the
/// pad iterates at once), and the first accepted point after one that lies past the ramp's end
/// folds it again (the bank tells the solver, which builds its plan anew). A state set on the bank
/// directly, past the solver (a rewind to a point inside the ramp), unfolds it as well. Every load
/// on the way is a whole load's in `g` and `c`, bit for bit; and a transient with a write mid-run
/// follows the whole-load run and ends with its pad folded.
#[test]
fn gpio_resting_folds_and_ramp_unfolds_then_refolds() {
    let mut whole = Solver::new(&mixed()).expect("the mixed circuit builds");
    whole.opts.tiers = false;
    let mut tiered = Solver::new(&mixed()).expect("the mixed circuit builds");
    let pad = tiered.find_device("p1").expect("the pad");
    let t_edge = PIN.t_edge;
    let voltage: Vec<bool> = whole.unknowns.iter().map(|u| u.kind == UnkKind::Voltage).collect();
    let mut rng = Rng(0x6a09_e667_f3bc_c909);
    let fresh_x = |rng: &mut Rng| -> Vec<f64> {
        (0..voltage.len()).map(|u| if u == 0 { 0.0 } else if voltage[u] { 6.0 * rng.next() - 1.0 } else { 1e-3 * (rng.next() - 0.5) }).collect()
    };
    // how the pad stands, in the bank and in the plan the last load used
    let folded = |s: &Solver| {
        let tier = s.banks[pad.0].tier(pad.1);
        let plan = s.tiers.as_ref().expect("a transient load builds the plan");
        let in_plan = plan.iterate[pad.0].binary_search(&(pad.1 as u32)).is_err();
        assert_eq!(tier.folded(), in_plan, "the plan folds the pad exactly when its tier does: {tier:?}");
        in_plan
    };
    let accept = |s: &mut Solver, x: &[f64], t: f64| {
        let mut cx = s.base_cx();
        cx.tran = true;
        cx.t = t;
        for b in s.banks.iter_mut() {
            b.accept(x, &cx);
        }
    };
    let gen = |s: &Solver| s.banks[pad.0].state_gen();
    let xs = fresh_x(&mut rng);
    same_load(&mut whole, &mut tiered, &xs, 1e-6, "at rest");
    assert!(folded(&tiered), "a pad at rest is folded");
    accept(&mut whole, &xs, 1e-6);
    accept(&mut tiered, &xs, 1e-6);
    // a write at 2 us: the ramp runs to 2 us + t_edge
    let g0 = gen(&tiered);
    let t_write = 2e-6;
    for s in [&mut whole, &mut tiered] {
        s.pin_write(pad, t_write, PinMode::OutLow).expect("the pad takes the write");
    }
    assert!(gen(&tiered) != g0, "a write moves the bank's state count");
    let inside = tiered.banks[pad.0].state(pad.1);
    let xs = fresh_x(&mut rng);
    same_load(&mut whole, &mut tiered, &xs, t_write + 0.3 * t_edge, "inside the ramp");
    assert!(!folded(&tiered), "a ramping pad iterates");
    // accepted inside the ramp, then past its end: still iterating (the ramp ends at the next one)
    for (t, what) in [(t_write + 0.5 * t_edge, "inside the ramp, accepted"), (t_write + 3.0 * t_edge, "past the ramp, first accepted")] {
        accept(&mut whole, &xs, t);
        accept(&mut tiered, &xs, t);
        let xs = fresh_x(&mut rng);
        same_load(&mut whole, &mut tiered, &xs, t + 0.1 * t_edge, what);
        assert!(!folded(&tiered), "{what}: the pad still iterates");
    }
    let g1 = gen(&tiered);
    accept(&mut whole, &xs, t_write + 5.0 * t_edge);
    accept(&mut tiered, &xs, t_write + 5.0 * t_edge);
    assert!(gen(&tiered) != g1, "the ramp's end moves the bank's state count");
    for k in 0..3 {
        let xs = fresh_x(&mut rng);
        same_load(&mut whole, &mut tiered, &xs, t_write + (6.0 + k as f64) * t_edge, "rest after the ramp");
        assert!(folded(&tiered), "an accepted point past the ramp folds the pad again");
    }
    // a rewind on the bank itself, past the solver, back inside the ramp
    for s in [&mut whole, &mut tiered] {
        s.banks[pad.0].set_state(pad.1, &inside);
    }
    let xs = fresh_x(&mut rng);
    same_load(&mut whole, &mut tiered, &xs, t_write + 0.6 * t_edge, "rewound inside the ramp");
    assert!(!folded(&tiered), "a state set inside the ramp unfolds the pad");

    // a transient with a write mid-run (an edge, then rest), Exact, against whole loads
    let run_edge = |c: SimCircuit| {
        let mut s = Solver::new(&c).expect("the circuit builds");
        let mut st = Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
        let pad_net = s.unknown("pad").expect("the pad's net") as usize;
        let mut points = Vec::new();
        let mut written = false;
        while st.t() < 6e-6 {
            st.step(&mut s, 6e-6, &mut |s: &Solver, a: &Accepted| points.push((a.t, s.x[pad_net]))).expect("the transient runs");
            if !written && st.t() >= 2e-6 {
                let t = st.t();
                s.pin_write(pad, t, PinMode::OutLow).expect("the pad takes the write");
                st.restart(&s);
                written = true;
            }
        }
        (s, points)
    };
    let mut reference = mixed();
    reference.opts.tiers = false;
    let (s, a) = run_edge(mixed());
    let (_, b) = run_edge(reference);
    assert!(folded(&s), "the pad rests folded at the run's end");
    assert!(a.iter().any(|p| p.0 > 3e-6 && p.1 < 0.5) && a.iter().any(|p| p.0 < 2e-6 && p.1 > 3.0), "the pad falls from its pull-up to low");
    let mut same = 0;
    for (p, q) in a.iter().zip(&b) {
        if p.0 != q.0 {
            break;
        }
        same += 1;
        assert!((p.1 - q.1).abs() <= 1e-9 * q.1.abs().max(1.0), "the pad at {:e}: {:e} against the whole-load {:e}", p.0, p.1, q.1);
    }
    assert!(same >= 5, "the steps part at point {same}");
    let (ea, eb) = (a.last().expect("points"), b.last().expect("points"));
    assert!((ea.1 - eb.1).abs() < 1e-3, "the pad ends at {:e} against the whole-load {:e}", ea.1, eb.1);
}

/// The time resolution of the direct-step proofs (a 96 kHz sample).
const RES: f64 = 1.0 / 96e3;

/// One op-amp section as the bench lowers one (`examples/rig/edrum.rs`): a transconductance into
/// `{name}#x`, the dominant pole there, a clamp holding that node between the rails `va` and `vb`
/// (the native `OpAmpClamp` kernel) and the output as the current `ilim tanh((v(x) - v(out)) /
/// v0)` (`OpAmpTanh`).
fn opamp(c: &mut SimCircuit, name: &str, inp: &str, inn: &str, out: &str) {
    let (a0, gbw, r0, ilim, rout) = (1e5, 1e6, 1e6, 0.02, 75.0);
    let x = format!("{name}#x");
    c.vctl(&format!("{name}.gm"), CtlKind::Vccs, "0", &x, inp, inn, a0 / r0);
    c.r(&format!("{name}.r0"), &x, "0", r0);
    c.c(&format!("{name}.c0"), &x, "0", a0 / (2.0 * std::f64::consts::PI * gbw * r0));
    let mut e = expr("10*(uramp(v(x)-v(hi))-uramp(v(lo)-v(x)))");
    e.rename(&|n| match n { "x" => x.clone(), "hi" => "va".to_owned(), _ => "vb".to_owned() }, &|d| d.to_owned());
    c.b(&format!("{name}.clamp"), BKind::I, &x, "0", e);
    let mut e = expr(&format!("{ilim}*tanh((v(x)-v(o))/{})", rout * ilim));
    e.rename(&|n| if n == "x" { x.clone() } else { out.to_owned() }, &|d| d.to_owned());
    c.b(&format!("{name}.out"), BKind::I, "0", out, e);
}

/// A voice as a drum board's: a sine of amplitude `amp` and a boundary-fed signal `fb` (a voltage
/// boundary with an echo of `filt`, so it iterates) summed by an inverting op-amp, an RC low pass,
/// a follower, a clamp diode to the upper rail (off inside the rails) and an indicator LED held on
/// from it. Linear while the summer stays inside its +-5 V rails. At Fast's tolerance, as a live
/// run under a time resolution solves it (`LiveSpec::reltol_at`).
fn voice(amp: f64) -> SimCircuit {
    let mut c = SimCircuit::new();
    c.opts.reltol = FAST_RELTOL;
    c.model("dsig", ModelKind::Diode, &[("is", 1e-14), ("n", 1.8)]);
    c.v("vpos", "va", "0", Source::dc(5.0));
    c.v("vneg", "vb", "0", Source::dc(-5.0));
    c.v("vin", "src", "0", Source::wave(Wave::Sin { vo: 0.0, va: amp, freq: 2e3, td: 0.0, theta: 0.0, phase: 0.0 }));
    let fb = c.node("fb");
    let filt = c.node("filt");
    c.devices.boundary.push(Boundary { name: "feed".into(), node: fb, kind: BoundaryKind::Voltage, v0: 0.0 });
    c.devices.boundary.push(Boundary { name: "feed.echo".into(), node: filt, kind: BoundaryKind::Echo { of: 0 }, v0: 0.0 });
    c.r("rin", "src", "inm", 10e3);
    c.r("rfb", "fb", "inm", 10e3);
    c.r("rf", "u1o", "inm", 20e3);
    opamp(&mut c, "u1", "0", "inm", "u1o");
    c.r("rlp", "u1o", "filt", 1e3);
    c.c("clp", "filt", "0", 100e-9);
    opamp(&mut c, "u2", "filt", "o2", "o2");
    c.r("rload", "o2", "0", 10e3);
    c.d("dclamp", "o2", "va", "dsig");
    c.r("rled", "va", "led", 4.7e3);
    c.d("dled", "led", "0", "dsig");
    c
}

/// A table of `f` sampled every half resolution over `[0, end]`, its first and last points events.
fn sampled(end: f64, f: impl Fn(f64) -> f64) -> Arc<Table> {
    let n = (end / (0.5 * RES)).ceil() as usize;
    let t: Vec<f64> = (0..=n).map(|i| i as f64 * 0.5 * RES).collect();
    let v = t.iter().map(|&t| f(t)).collect();
    Arc::new(Table { t, v, events: vec![0, n as u32], edges: vec![] })
}

/// The voice's boundary fed (a 500 Hz signal, the echo's far reading and a static gain), a Fast
/// transient at `RES` with direct steps on or off, on the sample grid or not, every accepted point
/// kept; and the worst
/// relative difference between the charge at the solution (`charge_at_solution`) and a whole load's
/// charge there.
fn voice_run(c: &SimCircuit, direct: bool, grid: bool, t_end: f64) -> (Solver, Vec<(f64, Vec<f64>)>, f64) {
    let mut s = Solver::new(c).expect("the voice builds");
    s.set_direct(direct);
    let tone = |t: f64| 0.2 * (std::f64::consts::TAU * 500.0 * t).sin();
    assert!(s.feed("feed", sampled(t_end + 4.0 * RES, tone), 0.0), "the boundary takes its feed");
    assert!(s.feed("feed.echo", sampled(t_end + 4.0 * RES, |t| 0.5 * tone(t)), 0.0), "the echo takes its feed");
    assert!(s.set_param("feed.echo", "g", 0.05), "the echo takes a static gain");
    let mut st = Stepper::start(&mut s, false, RES).expect("the voice's operating point converges");
    st.set_res(&mut s, RES);
    if grid {
        st.set_grid(RES);
    }
    let mut points = Vec::new();
    let mut worst_q = 0.0f64;
    while st.t() < t_end {
        st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| {
            points.push((a.t, s.x.clone()));
            if a.t < RES {
                // the start's provisional steps, before the first sample
                return;
            }
            let mut q = vec![0.0; s.x.len()];
            s.charge_at_solution(&mut q);
            let mut whole = s.clone();
            let mut cx = whole.base_cx();
            cx.tran = true;
            cx.t = a.t;
            cx.limit = false;
            whole.load(&cx);
            let scale = whole.q.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            for u in 1..q.len() {
                worst_q = worst_q.max((q[u] - whole.q[u]).abs() / scale);
            }
        }).expect("the voice runs");
    }
    (s, points, worst_q)
}

/// The largest difference at `names` between two runs' points, `b` interpolated at `a`'s times.
fn worst_between(s: &Solver, a: &[(f64, Vec<f64>)], b: &[(f64, Vec<f64>)], names: &[&str]) -> f64 {
    let mut worst = 0.0f64;
    for name in names {
        let u = s.unknown(name).expect("the node") as usize;
        for (t, x) in a {
            let k = b.partition_point(|p| p.0 < *t).min(b.len() - 1);
            let (t1, hi) = &b[k];
            let (t0, lo) = &b[k.saturating_sub(1)];
            let v = if t1 == t0 { hi[u] } else { lo[u] + (t - t0) / (t1 - t0) * (hi[u] - lo[u]) };
            worst = worst.max((x[u] - v).abs());
        }
    }
    worst
}

/// Fast's direct step on a voice inside its rails: once the run settles into its sample steps,
/// nearly every step is one solve on the snapshot's factored system (the op-amps' tanh outputs
/// and their clamps' deadbands, the resting diodes, the boundary's moving feed and echo all
/// agreeing with their lines), the waveform is Newton's within a hair of Fast's tolerance, and the
/// charge at every solution is a whole load's there, to rounding. Driven past its rails the
/// summer's clamp leaves its deadband: the direct step hands those steps to Newton at the corner
/// and takes them again once the voice is back inside, and the run is as close to a fine
/// reference as Newton's own Fast run is (to 10 uV). The steps it cannot take are the start's, those whose
/// `a0` moved by an ulp as the time crossed a power of two, and those whose devices left their
/// lines.
#[test]
fn direct_solve_matches_newton_on_opamp_voice_and_trips_on_rail_clip() {
    let t_end = 8e-3;
    let names = ["u1o", "filt", "o2", "fb"];
    for (what, amp) in [("inside the rails", 0.5), ("clipping", 4.0)] {
        let c = voice(amp);
        let (s, on, q_on) = voice_run(&c, true, false, t_end);
        let (_, off, q_off) = voice_run(&c, false, false, t_end);
        let mut fine = c.clone();
        fine.opts.reltol = 1e-6;
        let (_, reference, _) = voice_run(&fine, false, false, t_end);
        let (direct, steps) = (s.direct_steps(), s.stats.steps);
        let worst = worst_between(&s, &on, &off, &names);
        let (on_err, off_err) = (worst_between(&s, &on, &reference, &names), worst_between(&s, &off, &reference, &names));
        let u1o = s.unknown("u1o").expect("u1o") as usize;
        let peak = on.iter().fold(0.0f64, |m, p| m.max(p.1[u1o].abs()));
        println!("{what}: {direct} direct of {steps} steps, {} and {} points, {worst:e} V from Newton's run, {on_err:e} V from the fine run \
            (Newton {off_err:e} V), peak {peak} V, charge {q_on:e} (Newton {q_off:e})", on.len(), off.len());
        assert!(q_on < 1e-12 && q_off < 1e-12, "{what}: the charge at the solution is a whole load's: {q_on:e} direct, {q_off:e} Newton");
        // a direct step's line is held to a tenth of Newton's device test across steps: within
        // 10 uV (a part in 10^5 of the swing) of a fine run where Newton's is exact, and no
        // further from it than Newton's run where that is not
        assert!(on_err <= 1.1 * off_err + 1e-5, "{what}: the direct run is {on_err:e} V from the fine run, Newton's {off_err:e} V");
        if amp < 1.0 {
            assert!(peak < 4.0, "{what}: the summer stays inside its rails: peak {peak} V");
            assert!(direct as f64 > 0.9 * steps as f64, "{what}: {direct} of {steps} steps direct");
            assert!(worst < 1e-5, "{what}: the direct run is Newton's within {worst:e} V");
        } else {
            assert!(peak > 4.8 && peak < 5.2, "{what}: the summer clips at its rails: peak {peak} V");
            assert!(direct > 0 && (direct as f64) < 0.8 * steps as f64, "{what}: {direct} of {steps} steps direct, Newton taking the clamp's");
            assert!(worst < 1e-3, "{what}: the direct run is Newton's within {worst:e} V");
        }
    }
}

/// On a sample grid, a step's length is the difference of two of the grid's products
/// (`k * RES - (k - 1) * RES`), which wobbles by ulps from step to step, and so does `a0`: Fast
/// holds the factored `a0` through that wobble (`A0_HOLD_REL`) and corrects a direct step for the
/// step's own `a0` about the last solution. So a voice inside its rails on the grid still goes
/// direct on nearly every step though its steps' lengths differ in their bits on many of them; the
/// waveform is Newton's on the same grid within a hair of Fast's tolerance and the charge at every
/// solution is a whole load's, to rounding.
#[test]
fn direct_solve_holds_across_uniform_grid_a0_jitter() {
    let t_end = 8e-3;
    let names = ["u1o", "filt", "o2", "fb"];
    let c = voice(0.5);
    let (s, on, q_on) = voice_run(&c, true, true, t_end);
    let (_, off, _) = voice_run(&c, false, true, t_end);
    // the grid's steps whose length differs in its bits from the step before (both a sample's)
    let lengths: Vec<f64> = on.windows(2).map(|w| w[1].0 - w[0].0).filter(|h| (h - RES).abs() < 1e-6 * RES).collect();
    let wobbles = lengths.windows(2).filter(|w| w[0].to_bits() != w[1].to_bits()).count();
    let (direct, steps) = (s.direct_steps(), s.stats.steps);
    let worst = worst_between(&s, &on, &off, &names);
    println!("on the grid: {direct} direct of {steps} steps, {wobbles} of {} sample steps' lengths moved by ulps, \
        {worst:e} V from Newton's run, charge {q_on:e}", lengths.len());
    assert!(lengths.len() > 700, "the run steps on its samples: {} sample steps", lengths.len());
    assert!(wobbles as f64 > 0.2 * lengths.len() as f64, "the grid's step lengths wobble: {wobbles} of {}", lengths.len());
    assert!(direct as f64 > 0.95 * steps as f64, "{direct} of {steps} steps direct through the wobble");
    assert!(worst < 1e-5, "the direct run is Newton's within {worst:e} V");
    assert!(q_on < 1e-12, "the charge at the solution is a whole load's: {q_on:e}");
}

/// Steps `s` until its direct-step snapshot stands (`Solver::direct_holds`) and one more step
/// took it; panics if that does not happen within `within` seconds.
fn until_direct(s: &mut Solver, st: &mut Stepper, within: f64, what: &str) {
    let end = st.t() + within;
    let before = s.direct_steps();
    while !(s.direct_holds() && s.direct_steps() > before) {
        assert!(st.t() < end, "{what}: no direct step within {within:e} s");
        st.step(s, end, &mut |_: &Solver, _: &Accepted| {}).expect("the voice runs");
    }
}

/// Every way a bank changes outside a solve drops the direct step's snapshot at once, and the run
/// takes a new one afterwards: a state set on a bank directly (as a hand-over and a rewind do),
/// a pin write, an echo's gain set on the bank, each moving the bank's `state_gen`; and a value
/// edit through the solver.
#[test]
fn direct_solve_invalidates_on_set_state_pin_write_echo_gain_and_set_param() {
    let mut c = voice(0.5);
    c.gpio("p1", "pad", "va", "0", PIN, PinMode::Input(PinPull::Up));
    c.r("rpad", "pad", "0", 1e5);
    let t_end = 8e-3;
    let mut s = Solver::new(&c).expect("the voice builds");
    let tone = |t: f64| 0.2 * (std::f64::consts::TAU * 500.0 * t).sin();
    assert!(s.feed("feed", sampled(t_end, tone), 0.0) && s.feed("feed.echo", sampled(t_end, tone), 0.0), "the boundary takes its feed");
    assert!(s.set_param("feed.echo", "g", 0.05), "the echo takes a static gain");
    let mut st = Stepper::start(&mut s, false, RES).expect("the operating point converges");
    st.set_res(&mut s, RES);
    until_direct(&mut s, &mut st, 1e-3, "at the start");
    let led = s.find_device("dled").expect("the LED");
    let pad = s.find_device("p1").expect("the pad");
    let echo = s.find_device("feed.echo").expect("the echo");
    // a state set on the bank, past the solver
    let g0 = s.banks[led.0].state_gen();
    let vd = s.banks[led.0].state(led.1);
    s.banks[led.0].set_state(led.1, &vd);
    assert!(s.banks[led.0].state_gen() != g0, "a set state moves the diode bank's count");
    assert!(!s.direct_holds(), "a set state drops the snapshot");
    until_direct(&mut s, &mut st, 1e-3, "after the set state");
    // a pin write: the pad ramps (it iterates and refuses a snapshot), then rests folded again
    let g0 = s.banks[pad.0].state_gen();
    let t = st.t();
    s.pin_write(pad, t, PinMode::OutLow).expect("the pad takes the write");
    st.restart(&s);
    assert!(s.banks[pad.0].state_gen() != g0, "a pin write moves the GPIO bank's count");
    assert!(!s.direct_holds(), "a pin write drops the snapshot");
    until_direct(&mut s, &mut st, 1e-3, "after the pin write");
    // an echo's gain set on the bank, past the solver
    let g0 = s.banks[echo.0].state_gen();
    assert!(s.banks[echo.0].set_param(echo.1, "g", 0.07), "the echo takes a gain");
    assert!(s.banks[echo.0].state_gen() != g0, "an echo's gain moves the boundary bank's count");
    assert!(!s.direct_holds(), "an echo's gain drops the snapshot");
    until_direct(&mut s, &mut st, 1e-3, "after the echo's gain");
    // a value edit through the solver
    assert!(s.set_param("rload", "value", 12e3), "the load takes a value");
    st.restart(&s);
    assert!(!s.direct_holds(), "a value edit drops the snapshot");
    until_direct(&mut s, &mut st, 1e-3, "after the value edit");
}

/// A boundary's time-varying terms (`Bank::affine_timed_rhs`) are what its load adds at `x = 0`,
/// bit for bit, for a voltage with a port (its impedance's every term), a static echo and an
/// exported one, and a current, at times along their tables; at another `x` the load is those
/// terms plus its own `G x` to rounding. An echo whose exported gain moves fails the guard away
/// from the time it was loaded at; a static one holds.
#[test]
fn direct_solve_boundary_feed_tracks_time_varying_port() {
    let mut c = SimCircuit::new();
    let (input, load, sink) = (c.node("in"), c.node("load"), c.node("sink"));
    c.devices.boundary.push(Boundary { name: "vb".into(), node: input, kind: BoundaryKind::Voltage, v0: 0.5 });
    c.devices.boundary.push(Boundary { name: "vb.port".into(), node: input, kind: BoundaryKind::Port { of: 0, second: true }, v0: 0.0 });
    c.devices.boundary.push(Boundary { name: "vb.echo".into(), node: load, kind: BoundaryKind::Echo { of: 0 }, v0: 0.0 });
    c.devices.boundary.push(Boundary { name: "vb.echo2".into(), node: sink, kind: BoundaryKind::Echo { of: 0 }, v0: 0.0 });
    c.devices.boundary.push(Boundary { name: "vb.echo2#gain".into(), node: 0, kind: BoundaryKind::EchoGain { echo: 3 }, v0: 0.0 });
    c.devices.boundary.push(Boundary { name: "ib".into(), node: sink, kind: BoundaryKind::Current, v0: 1e-3 });
    c.r("r", "in", "load", 1e3);
    c.c("cl", "load", "0", 10e-9);
    c.r("rs", "sink", "0", 2e3);
    let mut s = Solver::new(&c).expect("the boundaries build");
    let t_end = 1e-3;
    let wave = |f: f64, a: f64| sampled(t_end, move |t| a * (std::f64::consts::TAU * f * t).sin() + 0.1);
    for (name, key, v) in [("vb.port", "r", 3.0), ("vb.port", "rb", 40.0), ("vb.port", "tau", 2e-6), ("vb.port", "l", 1e-7),
        ("vb.port", "rb2", 7.0), ("vb.port", "tau2", 5e-5), ("vb.echo", "g", 0.25), ("vb.echo2", "g", 0.5)] {
        assert!(s.set_param(name, key, v), "{name} takes {key}");
    }
    for (name, table) in [("vb", wave(1e3, 0.7)), ("vb.port", wave(3e3, 0.3)), ("vb.echo", wave(2e3, 0.4)), ("vb.echo2", wave(5e3, 0.2)),
        ("vb.echo2#gain", wave(700.0, 0.3)), ("ib", wave(4e3, 1e-3))] {
        assert!(s.feed(name, table, 0.0), "{name} takes its feed");
    }
    let (b, _) = s.find_device("vb").expect("the boundary bank");
    let all: Vec<u32> = (0..s.banks[b].len() as u32).collect();
    let (n1, len) = (s.x.len(), s.g.len());
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for k in 0..24 {
        let mut cx = s.base_cx();
        cx.tran = true;
        cx.t = (k as f64 + rng.next()) * t_end / 24.0;
        let zeros = vec![0.0; n1];
        let (mut g, mut cap, mut f, mut q) = (vec![0.0; len], vec![0.0; len], vec![0.0; n1], vec![0.0; n1]);
        s.banks[b].eval_some(&zeros, &cx, &mut Stamps { g: &mut g, c: &mut cap, f: &mut f, q: &mut q, noncon: 0, noncon_at: 0 }, &all);
        let (mut rhs, mut dq) = (vec![0.0; n1], vec![0.0; n1]);
        s.banks[b].affine_timed_rhs(&all, &cx, &mut rhs, &mut dq);
        for u in 1..n1 {
            assert_eq!((f[u].to_bits(), q[u].to_bits()), (rhs[u].to_bits(), dq[u].to_bits()),
                "t {:e}: {} at x = 0: the load's ({:e}, {:e}) against the timed terms' ({:e}, {:e})", cx.t, s.unknowns[u].name, f[u], q[u], rhs[u], dq[u]);
        }
        // at another x: the load is the timed terms plus G x and C x
        let x: Vec<f64> = (0..n1).map(|u| if u == 0 { 0.0 } else { 2.0 * rng.next() - 1.0 }).collect();
        let (mut g, mut cap, mut f, mut q) = (vec![0.0; len], vec![0.0; len], vec![0.0; n1], vec![0.0; n1]);
        s.banks[b].eval_some(&x, &cx, &mut Stamps { g: &mut g, c: &mut cap, f: &mut f, q: &mut q, noncon: 0, noncon_at: 0 }, &all);
        let (mut fl, mut ql) = (rhs.clone(), dq.clone());
        let mut scale = vec![0.0f64; n1];
        for sl in 1..len {
            let (r, col) = (s.slot_row[sl] as usize, s.slot_col[sl] as usize);
            fl[r] += g[sl] * x[col];
            ql[r] += cap[sl] * x[col];
            scale[r] += (g[sl].abs() + cap[sl].abs()) * x[col].abs();
        }
        for u in 1..n1 {
            assert!((f[u] - fl[u]).abs() <= 1e-14 * (scale[u] + f[u].abs()) && (q[u] - ql[u]).abs() <= 1e-14 * (scale[u] + q[u].abs()),
                "t {:e}: {}: the load ({:e}, {:e}) against the timed terms and G x ({:e}, {:e})", cx.t, s.unknowns[u].name, f[u], q[u], fl[u], ql[u]);
        }
        // the guard: the exported gain moved since the load at another time, the static one did not
        assert!(s.banks[b].affine_guard(&x, &all, &cx), "t {:e}: the guard holds at the time it was loaded", cx.t);
        let mut later = cx.clone();
        later.t += 0.1 * t_end / 24.0;
        assert!(!s.banks[b].affine_guard(&x, &all, &later), "t {:e}: an exported gain that moved fails the guard", cx.t);
    }
    assert!(s.set_param("vb.echo2", "exported", 0.0), "the second echo takes its static gain");
    let mut cx = s.base_cx();
    cx.tran = true;
    cx.t = 0.3 * t_end;
    let zeros = vec![0.0; n1];
    let (mut g, mut cap, mut f, mut q) = (vec![0.0; len], vec![0.0; len], vec![0.0; n1], vec![0.0; n1]);
    s.banks[b].eval_some(&zeros, &cx, &mut Stamps { g: &mut g, c: &mut cap, f: &mut f, q: &mut q, noncon: 0, noncon_at: 0 }, &all);
    let mut later = cx.clone();
    later.t = 0.7 * t_end;
    assert!(s.banks[b].affine_guard(&zeros, &all, &later), "static gains hold the guard at any time");
}
