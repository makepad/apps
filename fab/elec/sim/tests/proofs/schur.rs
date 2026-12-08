//! Fast's Schur step (`Solver::try_schur_solve`, `fab_elec_sim::schur`): a drum voice's
//! envelope gate, two transistors among op-amps and passives, solved as a dense Newton on its
//! conducting transistors' intrinsic unknowns on top of the factor the last Newton left:
//! - with Schur steps on, the gate struck by a sharp trigger runs on Schur (or direct) steps for
//!   nearly every step with no Newton failure, within a hair of the run without them, and the
//!   charge at every solution is Newton's, a whole load's to the last update's second order;
//! - a step whose solution takes an op-amp past its rails (an instance of the linear rest off its
//!   line) is turned back with the transistors' iteration history and the solution as they were,
//!   and Newton solves it: the clipping run follows the one without Schur steps;
//! - a transistor whose base a voltage source drives (the rest's matrix alone singular) is solved
//!   to rounding: the Woodbury form needs only the whole factored matrix;
//! - the snapshot holds a conducting transistor's intrinsic nodes alone: a chopper's two, the
//!   struck follower's three while it conducts and a while after, none of a cold one's;
//! - a snapshot is taken where the next steps keep its `a0`, not on the climb after each
//!   breakpoint, and the inner Newton reuses its factor and the last step's evaluation;
//! - a base resistance that varies with the current and extrinsic and substrate capacitances bring
//!   the external base and the substrate into the snapshot, solved to rounding.

use fab_elec_sim::analysis::tran::{Accepted, Stepper};
use fab_elec_sim::expr::Expr;
use fab_elec_sim::livesim::FAST_RELTOL;
use fab_elec_sim::newton::{Extras, Integ};
use fab_elec_sim::stamp::EvalCx;
use fab_elec_sim::{BKind, CtlKind, ModelKind, SimCircuit, Solver, Source, Wave};

/// The time resolution of these proofs (a 96 kHz sample).
const RES: f64 = 1.0 / 96e3;

fn expr(text: &str) -> Expr {
    Expr::parse(text).unwrap_or_else(|e| panic!("{text} parses: {e}"))
}

/// The bench's small-signal NPN (`Q_NPN_SIGNAL`): with its base and collector resistances, each
/// transistor brings two internal nodes.
fn npn(c: &mut SimCircuit) {
    c.model("qs", ModelKind::Npn, &[("is", 7e-15), ("bf", 300.0), ("vaf", 75.0), ("br", 4.0), ("ikf", 0.07), ("cje", 4.5e-12),
        ("cjc", 3.5e-12), ("tf", 3e-10), ("tr", 2e-7), ("rb", 10.0), ("rc", 1.0)]);
}

/// One op-amp section as the bench lowers one: a transconductance into `{name}#x`, the dominant
/// pole there, a clamp holding that node between the rails `va` and `0`, and the output as the
/// current `ilim tanh((v(x) - v(out)) / v0)`.
fn opamp(c: &mut SimCircuit, name: &str, inp: &str, inn: &str, out: &str) {
    let (a0, gbw, r0, ilim, rout) = (1e5, 1e6, 1e6, 0.02, 75.0);
    let x = format!("{name}#x");
    c.vctl(&format!("{name}.gm"), CtlKind::Vccs, "0", &x, inp, inn, a0 / r0);
    c.r(&format!("{name}.r0"), &x, "vref", r0);
    c.c(&format!("{name}.c0"), &x, "vref", a0 / (2.0 * std::f64::consts::PI * gbw * r0));
    let mut e = expr("10*(uramp(v(x)-v(hi))-uramp(v(lo)-v(x)))");
    e.rename(&|n| match n { "x" => x.clone(), "hi" => "va".to_owned(), _ => "0".to_owned() }, &|d| d.to_owned());
    c.b(&format!("{name}.clamp"), BKind::I, &x, "0", e);
    let mut e = expr(&format!("{ilim}*tanh((v(x)-v(o))/{})", rout * ilim));
    e.rename(&|n| if n == "x" { x.clone() } else { out.to_owned() }, &|d| d.to_owned());
    c.b(&format!("{name}.out"), BKind::I, "0", out, e);
}

/// drum16's envelope gate as the snare uses it: a 5 V trigger pulse through `rt` into an NPN
/// follower charging `c_env`, a second NPN switched by the sound source chopping the envelope at
/// the output through `rc`, and an inverting op-amp summer on a 2.5 V signal ground mixing it,
/// with gain `rf / 22k`; with `clip`, a diode from the summer's output to 3.5 V clips it there.
/// At Fast's tolerance.
fn gate(rf: f64, clip: bool) -> SimCircuit {
    gate_src(rf, clip, 0.6, 0.6)
}

/// The gate with its sound source swinging `va` about `vo`: about 2.6 V holds the chopper on.
fn gate_src(rf: f64, clip: bool, vo: f64, va: f64) -> SimCircuit {
    let mut c = SimCircuit::new();
    c.opts.reltol = FAST_RELTOL;
    npn(&mut c);
    c.v("vpos", "va", "0", Source::dc(5.0));
    c.v("vsg", "vref", "0", Source::dc(2.5));
    c.v("vtrig", "trig", "0", Source::wave(Wave::Pulse { v1: 0.0, v2: 5.0, td: 1e-3, tr: 1e-6, tf: 1e-6, pw: 1e-3, per: 1.0 }));
    c.v("vsrc", "src", "0", Source::wave(Wave::Sin { vo, va, freq: 1.7e3, td: 0.0, theta: 0.0, phase: 0.0 }));
    c.r("rt", "trig", "tb", 1e3);
    c.q("q1", "va", "tb", "env", "qs");
    c.c("cenv", "env", "0", 470e-9);
    c.r("rdis", "env", "0", 47e3);
    c.r("rc", "env", "out", 100e3);
    c.r("rsrc", "src", "cb", 33e3);
    c.r("rbias", "cb", "0", 10e3);
    c.q("q2", "out", "cb", "0", "qs");
    c.r("rin", "out", "sum", 22e3);
    c.r("rf", "mix", "sum", rf);
    opamp(&mut c, "u1", "vref", "sum", "mix");
    c.r("rload", "mix", "vref", 10e3);
    if clip {
        c.model("dclip", ModelKind::Diode, &[("is", 1e-14), ("n", 1.8)]);
        c.v("vclip", "clip", "0", Source::dc(3.5));
        c.d("dc", "mix", "clip", "dclip");
    }
    c
}

/// A Fast transient of `c` at `RES` with Schur steps on or off, every accepted point kept with the
/// size of the Schur snapshot standing after it; and the worst relative difference between the
/// charge at the solution and a whole load's there, over the points a Schur step solved. A Schur
/// step's charge is Newton's: evaluated at its last iterate and carried along the capacitances
/// over the last update, so it is a whole load's to the second order of that update (a jump at
/// the trigger's corner moves Newton's own far off it).
#[allow(clippy::type_complexity)]
fn run(c: &SimCircuit, schur: bool, t_end: f64) -> (Solver, Vec<(f64, Vec<f64>)>, f64, Vec<Option<usize>>) {
    let mut s = Solver::new(c).expect("the gate builds");
    s.set_schur(schur);
    let mut st = Stepper::start(&mut s, false, RES).expect("the gate's operating point converges");
    st.set_res(&mut s, RES);
    let mut points = Vec::new();
    let mut held = Vec::new();
    let mut worst_q = 0.0f64;
    let mut seen = (0, 0);
    while st.t() < t_end {
        st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| {
            points.push((a.t, s.x.clone()));
            held.push(s.schur_holds());
            // one step tried since the last point, and it was a Schur step
            let now = (s.stats.steps, s.schur_steps());
            let by_schur = now.0 == seen.0 + 1 && now.1 == seen.1 + 1;
            seen = now;
            if !by_schur {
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
        }).expect("the gate runs");
    }
    (s, points, worst_q, held)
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

/// The largest difference at `names` between two runs at the times both solved (a switching edge
/// a step or two wide makes interpolating one run at the other's times meaningless).
fn worst_shared(s: &Solver, a: &[(f64, Vec<f64>)], b: &[(f64, Vec<f64>)], names: &[&str]) -> (f64, usize) {
    let (mut worst, mut shared) = (0.0f64, 0);
    for (t, x) in a {
        let k = b.partition_point(|p| p.0 < *t);
        let Some((_, y)) = b.get(k).filter(|p| p.0 == *t) else { continue };
        shared += 1;
        for name in names {
            let u = s.unknown(name).expect("the node") as usize;
            worst = worst.max((x[u] - y[u]).abs());
        }
    }
    (worst, shared)
}

/// A run of `c` stepped until its Schur snapshot stands and has taken a step after `after`
/// seconds, with the stepper's next time.
fn holding(c: &SimCircuit, after: f64, within: f64) -> (Solver, f64) {
    let mut s = Solver::new(c).expect("the circuit builds");
    let mut st = Stepper::start(&mut s, false, RES).expect("the operating point converges");
    st.set_res(&mut s, RES);
    let mut before = 0;
    while !(st.t() > after && s.schur_holds().is_some() && s.schur_steps() > before) {
        if st.t() <= after {
            before = s.schur_steps();
        }
        assert!(st.t() < within, "a Schur snapshot stands within {within:e} s");
        st.step(&mut s, within, &mut |_: &Solver, _: &Accepted| {}).expect("the circuit runs");
    }
    let t = st.t();
    (s, t)
}

/// A transient step's context at `t` as the stepper gives Fast's, and a backward Euler history
/// about the solution at the factor's `a0` (any history makes a system the step must solve).
fn step_at(s: &Solver, t: f64) -> (EvalCx, f64, Vec<f64>) {
    let mut cx = s.base_cx();
    cx.tran = true;
    cx.bypass = true;
    cx.t = t;
    let a0 = s.tiers.as_ref().expect("a tiered run").jac_a0;
    let mut q = vec![0.0; s.x.len()];
    s.charge_at_solution(&mut q);
    let hist = q.iter().map(|q| -a0 * q).collect();
    (cx, a0, hist)
}

/// Every bank's iteration history and states, for a bit-for-bit comparison.
fn history(s: &Solver) -> Vec<u64> {
    let mut v = Vec::new();
    for b in &s.banks {
        b.iter_state(&mut v);
        for i in 0..b.len() {
            v.extend(b.state(i));
        }
    }
    v.extend_from_slice(&s.x);
    v.into_iter().map(f64::to_bits).collect()
}

/// The gate struck by a sharp trigger: with Schur steps on, the steps the transistors move on are
/// Schur steps (the quiet ones direct steps), nearly every step is one or the other, no Newton
/// solve fails, the waveform is the Newton run's within a hair of Fast's tolerance, and the charge
/// at every solution is a whole load's to the second order of the last update, as Newton's is.
#[test]
fn schur_matches_full_newton_on_bjt_gate_and_eliminates_failures() {
    let t_end = 8e-3;
    let c = gate(15e3, false);
    let (s, on, q_on, _) = run(&c, true, t_end);
    let (off_s, off, _, _) = run(&c, false, t_end);
    let (steps, inner, builds, fails, trips) = s.schur_stats();
    let (direct, all) = (s.direct_steps(), s.stats.steps);
    let worst = worst_between(&s, &on, &off, &["env", "out", "mix", "tb", "cb"]);
    println!("{steps} Schur and {direct} direct of {all} steps ({inner} inner iterations, {builds} snapshots, {fails} failed, {trips} tripped); \
        Newton failures {} with, {} without ({} steps); {worst:e} V from the Newton run; charge {q_on:e}; solves {} against {}",
        s.stats.rejected_newton, off_s.stats.rejected_newton, off_s.stats.steps, s.stats.solves, off_s.stats.solves);
    assert!(q_on < 1e-9, "the charge at a Schur solution is a whole load's to the last update's second order: {q_on:e}");
    assert_eq!(s.stats.rejected_newton, 0, "no Newton solve fails with Schur steps");
    assert!(steps as f64 > 0.5 * all as f64, "{steps} of {all} steps are Schur steps");
    assert!((steps + direct) as f64 > 0.9 * all as f64, "{steps} Schur and {direct} direct of {all} steps");
    assert!(worst < 1e-4, "the Schur run is Newton's within {worst:e} V");
}

/// The summer at a gain of 45 swings into a clip diode when the trigger strikes: a Schur step
/// whose solution turns the diode on (an instance of the linear rest off its line) is turned back
/// and Newton solves the step; the clipping run follows the run without Schur steps. On a
/// snapshot, a step that would drive the summer's pole past its rail is turned back the same way,
/// the transistors' iteration history, every bank's state and the solution exactly as they were,
/// where the step without that push is taken.
#[test]
fn schur_fallback_restores_dn_iter_state_on_dl_guard_trip() {
    let t_end = 6e-3;
    let c = gate(1e6, true);
    let (s, on, _, _) = run(&c, true, t_end);
    let (off_s, off, _, _) = run(&c, false, t_end);
    let (steps, _, builds, fails, trips) = s.schur_stats();
    let worst = worst_between(&s, &on, &off, &["env", "out", "mix"]);
    let mix = s.unknown("mix").expect("mix") as usize;
    let hi = on.iter().fold(f64::NEG_INFINITY, |hi, p| hi.max(p.1[mix]));
    println!("clipping: {steps} Schur of {} steps, {builds} snapshots, {fails} failed, {trips} tripped; mix up to {hi} V; {worst:e} V from the Newton run; Newton failures {} with, {} without",
        s.stats.steps, s.stats.rejected_newton, off_s.stats.rejected_newton);
    assert!(hi > 3.9 && hi < 4.9, "the diode clips the summer below its rail: up to {hi} V");
    assert!(steps as f64 > 0.5 * s.stats.steps as f64, "{steps} of {} steps are Schur steps", s.stats.steps);
    assert!(s.stats.rejected_newton <= off_s.stats.rejected_newton, "no more Newton failures with Schur steps than without");
    assert!(worst < 1e-3, "the Schur run is Newton's within {worst:e} V");

    // on a snapshot: the step as it comes is taken, a step pushed past the rail is turned back
    let (s, t) = holding(&gate(15e3, false), 1.2e-3, 4e-3);
    let (cx, a0, hist) = step_at(&s, t + RES);
    let mut taken = s.clone();
    assert!(taken.try_schur_solve(&cx, Integ { a0, hist: &hist }), "the step as it comes is a Schur step");
    let pole = s.unknown("u1#x").expect("the summer's pole") as usize;
    let mut pushed = hist.clone();
    pushed[pole] -= 0.5;
    let mut back = s.clone();
    let (_, _, _, fails, trips) = back.schur_stats();
    let before = history(&back);
    assert!(!back.try_schur_solve(&cx, Integ { a0, hist: &pushed }), "the step past the rail is turned back");
    let (_, _, _, fails_after, trips_after) = back.schur_stats();
    assert_eq!(trips_after, trips + 1, "a guard of the linear rest turned it back ({fails} to {fails_after} failed)");
    assert!(history(&back) == before, "the iteration history, every state and the solution are as they were");
    assert!(back.schur_holds().is_none(), "a tripped snapshot no longer serves");
    // Newton solves the turned-back step from that untouched state
    back.newton(&cx, false, Some(Integ { a0, hist: &pushed }), &Extras::default(), 100).expect("Newton solves the step");
    let x = back.x[pole];
    assert!(x > 5.0 - 0.1 || x < 0.1, "the pole sits at a rail: {x} V");
}

/// A voltage-controlled voltage source drives a transistor's base: the branch current of that
/// source reaches only the base's row, so the matrix of the linear rest alone (without the
/// transistor's unknowns) is singular, while the whole factored one is not. A Schur step solves
/// the step from the whole factor alone: the whole load's residual at its solution is rounding,
/// and Newton's solution of the same step is the same to 1e-12 V.
#[test]
fn schur_handles_singular_all_via_woodbury_identity() {
    let mut c = SimCircuit::new();
    c.opts.reltol = 1e-9;
    c.opts.vntol = 1e-12;
    c.opts.abstol = 1e-15;
    npn(&mut c);
    c.v("vpos", "va", "0", Source::dc(5.0));
    c.v("vin", "in", "0", Source::wave(Wave::Sin { vo: 0.68, va: 0.05, freq: 2e3, td: 0.0, theta: 0.0, phase: 0.0 }));
    c.vctl("ebase", CtlKind::Vcvs, "b", "0", "in", "0", 1.0);
    c.q("q1", "c", "b", "e", "qs");
    c.r("re", "e", "0", 100.0);
    c.r("rc", "va", "c", 1e3);
    c.c("cl", "c", "0", 10e-9);
    let (s, t) = holding(&c, 2e-4, 2e-3);
    let m = s.schur_holds().expect("the snapshot stands");
    let (cx, a0, hist) = step_at(&s, t + RES);
    let ig = Integ { a0, hist: &hist };
    let mut schur = s.clone();
    assert!(schur.try_schur_solve(&cx, ig), "a Schur step solves it");
    // the whole system's residual at the solution, evaluated exactly
    let mut whole = schur.clone();
    let exact = EvalCx { limit: false, bypass: false, ..cx.clone() };
    whole.load(&exact);
    let (mut worst, mut scale) = (0.0f64, 0.0f64);
    for u in 1..=whole.n {
        let r = whole.f[u] + a0 * whole.q[u] + hist[u];
        worst = worst.max(r.abs());
        scale = scale.max(whole.f[u].abs()).max((a0 * whole.q[u]).abs());
    }
    let mut newton = s.clone();
    newton.newton(&exact, false, Some(ig), &Extras::default(), 100).expect("Newton solves the step");
    let apart = (1..=s.n).fold(0.0f64, |w, u| w.max((schur.x[u] - newton.x[u]).abs()));
    println!("singular rest: m = {m}, residual {worst:e} A of {scale:e} A, {apart:e} V from Newton");
    assert!(worst <= 1e-12 * scale, "the whole system holds at the Schur solution: {worst:e} A of {scale:e} A");
    assert!(apart < 1e-12, "the Schur solution is Newton's within {apart:e} V");
}

/// Two emitter followers share a base drive. Their emitter loads give the conducting junctions
/// high gain. With the loads biased at 24 V, the on-state chord's correction fits Fast's relative
/// voltage tolerance even as the drive takes the followers into cutoff. The true update is large.
#[test]
fn schur_chord_confirms_exact_jacobian_on_bjt_turnoff() {
    let mut c = SimCircuit::new();
    c.model("qs", ModelKind::Npn, &[("is", 7e-15), ("bf", 300.0)]);
    c.v("vcc", "cc", "0", Source::dc(28.0));
    c.v("vref", "ref", "0", Source::dc(24.0));
    c.v("drive", "b", "0", Source::wave(Wave::Pwl(vec![(0.0, 25.2), (20.0 * RES, 25.2), (21.0 * RES, 22.5)])));
    for (q, e, r, cap, ohms) in [("q1", "e1", "r1", "c1", 10e3), ("q2", "e2", "r2", "c2", 33e3)] {
        c.q(q, "cc", "b", e, "qs");
        c.r(r, e, "ref", ohms);
        c.c(cap, e, "0", 100e-12);
    }
    for (reltol, max_error) in [(1e-9, 1e-12), (FAST_RELTOL, FAST_RELTOL)] {
        let mut c = c.clone();
        c.opts.reltol = reltol;
        if reltol != FAST_RELTOL {
            c.opts.vntol = 1e-12;
            c.opts.abstol = 1e-15;
        }
        let (mut s, _) = holding(&c, 0.0, 20.0 * RES);
        assert_eq!(s.schur_holds(), Some(4), "both followers share the collector and base");
        let b = s.unknown("b").unwrap() as usize;
        let e = s.unknown("e1").unwrap() as usize;
        assert!(s.x[b] - s.x[e] > 0.55, "the snapshot holds a conducting junction");
        let (cx, a0, hist) = step_at(&s, 22.0 * RES);
        let ig = Integ { a0, hist: &hist };
        let exact = EvalCx { bypass: false, limit: false, ..cx.clone() };
        let mut newton = s.clone();
        newton.newton(&exact, false, Some(ig), &Extras::default(), 100).expect("full Newton solves the falling edge");
        let trips = s.schur_stats().4;
        assert!(s.try_schur_solve(&cx, ig), "the conducting snapshot solves the falling edge at reltol {reltol}");
        assert_eq!(s.schur_stats().4, trips, "the falling edge did not trip reconstruction");
        assert!(newton.x[b] - newton.x[e] < 0.0, "the falling edge reverse biases the junction");
        for u in 1..=s.n {
            let error = (s.x[u] - newton.x[u]).abs();
            assert!(error < max_error, "unknown {u} is {} against Newton's {} at reltol {reltol} (error {error:e})", s.x[u], newton.x[u]);
        }
        s.opts.tiers = false;
        s.load(&exact);
        let mut scale = 0.0f64;
        for u in 1..=s.n {
            scale = scale.max((a0 * s.q[u]).abs()).max(hist[u].abs()).max(s.f[u].abs());
        }
        for u in 1..=s.n {
            let residual = s.f[u] + a0 * s.q[u] + hist[u];
            assert!(residual.abs() < 1e-12 * scale, "row {u} residual {residual:e} of {scale:e} at reltol {reltol}");
        }
    }
}

/// The bench's small-signal NPN with a base resistance falling from 100 to 10 ohm with the
/// current, half its base-collector capacitance on the external base and a substrate junction.
fn npn_ext(c: &mut SimCircuit) {
    c.model("qx", ModelKind::Npn, &[("is", 7e-15), ("bf", 300.0), ("vaf", 75.0), ("br", 4.0), ("ikf", 0.07), ("cje", 4.5e-12),
        ("cjc", 3.5e-12), ("tf", 3e-10), ("tr", 2e-7), ("rb", 100.0), ("rbm", 10.0), ("rc", 1.0), ("xcjc", 0.5), ("cjs", 2e-12)]);
}

/// The gate with its chopper held on: quiet, the snapshot holds the chopper's internal base and
/// collector alone (its emitter is ground; its base and collector pins reach it only through
/// linear resistances, the cold follower nothing); the struck follower joins with its internal
/// base and collector and its emitter, the envelope; and once the trigger is over and the
/// follower has stayed cold for its hot steps, the snapshot shrinks back to the chopper's two
/// (until the decaying envelope swings the follower's reverse junctions past what its line
/// carries: a turned-back step takes it in again). Throughout, the run is the Newton run's
/// within Fast's tolerance at the times both solved and its charge Newton's.
#[test]
fn schur_excludes_linear_bjt_pins_and_cold_devices() {
    let t_end = 16e-3;
    let c = gate_src(15e3, false, 2.6, 0.2);
    let (s, on, q_on, held) = run(&c, true, t_end);
    let (_, off, _, _) = run(&c, false, t_end);
    let (steps, inner, builds, fails, trips) = s.schur_stats();
    let (worst, shared) = worst_shared(&s, &on, &off, &["env", "out", "mix"]);
    let sizes = |from: f64, to: f64| {
        let mut v: Vec<usize> = on.iter().zip(&held).filter(|(p, _)| p.0 > from && p.0 < to).filter_map(|(_, m)| *m).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let (quiet, struck) = (sizes(0.3e-3, 1e-3), sizes(1e-3, 2e-3));
    let back = on.iter().zip(&held).filter(|(p, m)| p.0 > 2e-3 && **m == Some(2)).map(|(p, _)| p.0).next();
    println!("cold devices: m {quiet:?} quiet, {struck:?} struck (2 again from {back:?} s); {steps} Schur of {} steps \
        ({inner} inner iterations, {builds} snapshots, {fails} failed, {trips} tripped); {worst:e} V from the Newton run over {shared} shared points; charge {q_on:e}",
        s.stats.steps);
    assert_eq!(quiet, [2], "quiet, the chopper's internal base and collector alone");
    assert!(struck.contains(&5), "struck, the follower's three join: {struck:?}");
    // the trigger ends at 2 ms; the follower then stays hot for its 512 steps (5.3 ms at this
    // resolution) and leaves at the next shrink check
    let back = back.expect("the cold follower leaves the snapshot");
    assert!(back > 2e-3 + 512.0 * RES && back < 2e-3 + 1100.0 * RES, "it leaves after its hot steps: at {back} s");
    assert!(q_on < 1e-7, "the charge at a Schur solution is Newton's: {q_on:e}");
    assert!(worst < FAST_RELTOL * 1.0, "the Schur run is Newton's within Fast's tolerance: {worst:e} V");
}

/// Four choppers, each on its own phase of the sound source, with a 1 kHz clock whose edges are
/// breakpoints: after each, the step climbs back through a few sizes and orders whose `a0` the
/// next step does not keep, where no snapshot is taken; one is taken once the step settles. On a
/// snapshot the inner Newton starts from the last step's evaluation and reuses its factor, so a
/// step costs about one evaluation.
#[test]
fn schur_skips_builds_on_climb_steps_and_reuses_chord_lu() {
    let t_end = 12e-3;
    let mut c = SimCircuit::new();
    c.opts.reltol = FAST_RELTOL;
    npn(&mut c);
    c.v("vpos", "va", "0", Source::dc(5.0));
    c.v("vclk", "clk", "0", Source::wave(Wave::Pulse { v1: 0.0, v2: 5.0, td: 0.5e-3, tr: 1e-6, tf: 1e-6, pw: 0.5e-3, per: 1e-3 }));
    for k in 0..4 {
        let (src, cb, out) = (format!("src{k}"), format!("cb{k}"), format!("out{k}"));
        let phase = 90.0 * k as f64;
        c.v(&format!("vs{k}"), &src, "0", Source::wave(Wave::Sin { vo: 2.6, va: 0.2, freq: 1.7e3, td: 0.0, theta: 0.0, phase }));
        c.r(&format!("rs{k}"), &src, &cb, 33e3);
        c.r(&format!("rb{k}"), &cb, "0", 10e3);
        c.r(&format!("rl{k}"), "va", &out, 10e3);
        c.r(&format!("rk{k}"), "clk", &out, 47e3);
        c.c(&format!("co{k}"), &out, "0", 1e-9);
        c.q(&format!("q{k}"), &out, &cb, "0", "qs");
    }
    let (s, on, q_on, held) = run(&c, true, t_end);
    let (off_s, off, _, _) = run(&c, false, t_end);
    let (steps, inner, builds, fails, trips) = s.schur_stats();
    let m = held.iter().flatten().copied().max().unwrap_or(0);
    let (worst, shared) = worst_shared(&s, &on, &off, &["out0", "out1", "out2", "out3"]);
    let edges = 2 * ((t_end - 0.5e-3) / 1e-3).ceil() as u64;
    println!("climbs: m {m}, {steps} Schur and {} direct of {} steps ({inner} inner iterations, {builds} snapshots, {fails} failed, {trips} tripped) \
        over {edges} clock edges; {worst:e} V from the Newton run over {shared} shared points; charge {q_on:e}; solves {} against {}",
        s.direct_steps(), s.stats.steps, s.stats.solves, off_s.stats.solves);
    assert_eq!(m, 8, "the snapshot holds the four choppers' internal bases and collectors");
    assert!(builds <= edges + 4, "a snapshot per settled stretch, none on the climbs: {builds} over {edges} edges");
    assert!(steps as f64 > 0.7 * s.stats.steps as f64, "{steps} of {} steps are Schur steps", s.stats.steps);
    assert!((inner as f64) < 1.8 * steps as f64, "a Schur step costs about one evaluation: {inner} for {steps} steps");
    assert!(q_on < 1e-7, "the charge at a Schur solution is Newton's: {q_on:e}");
    assert!(worst < FAST_RELTOL * 1.0, "the Schur run is Newton's within Fast's tolerance: {worst:e} V");
}

/// A transistor whose base resistance falls with its current and whose base-collector capacitance
/// splits onto the external base, with a substrate junction to a -1 V substrate: its unknowns in a
/// snapshot include the external base and the substrate, and a Schur step at a tight tolerance is
/// Newton's solution of the same step to 1e-12 V, the whole system's residual rounding.
#[test]
fn schur_handles_variable_rb_and_extrinsic_caps_exactly() {
    let mut c = SimCircuit::new();
    c.opts.reltol = 1e-9;
    c.opts.vntol = 1e-12;
    c.opts.abstol = 1e-15;
    npn_ext(&mut c);
    c.v("vpos", "va", "0", Source::dc(5.0));
    c.v("vsub", "sub", "0", Source::dc(-1.0));
    c.v("vin", "in", "0", Source::wave(Wave::Sin { vo: 0.8, va: 0.05, freq: 2e3, td: 0.0, theta: 0.0, phase: 0.0 }));
    c.r("rin", "in", "b", 1e3);
    c.q4("q1", "c", "b", "e", "sub", "qx");
    c.r("re", "e", "0", 100.0);
    c.r("rc", "va", "c", 1e3);
    c.c("cl", "c", "0", 10e-9);
    let (s, t) = holding(&c, 2e-4, 2e-3);
    let m = s.schur_holds().expect("the snapshot stands");
    let bank = s.banks.iter().find(|b| b.supports_schur()).expect("the transistor bank");
    let mut unks = Vec::new();
    bank.schur_unks(0, &mut unks);
    for pin in ["b", "e", "sub"] {
        let u = s.unknown(pin).expect("the pin");
        assert!(unks.contains(&u), "the snapshot's unknowns {unks:?} hold {pin} ({u})");
    }
    assert!(!unks.contains(&s.unknown("c").expect("c")), "the collector pin reaches the transistor through rc alone");
    let (cx, a0, hist) = step_at(&s, t + RES);
    let ig = Integ { a0, hist: &hist };
    let mut schur = s.clone();
    assert!(schur.try_schur_solve(&cx, ig), "a Schur step solves it");
    let mut whole = schur.clone();
    let exact = EvalCx { limit: false, bypass: false, ..cx.clone() };
    whole.load(&exact);
    let (mut worst, mut scale) = (0.0f64, 0.0f64);
    for u in 1..=whole.n {
        let r = whole.f[u] + a0 * whole.q[u] + hist[u];
        worst = worst.max(r.abs());
        scale = scale.max(whole.f[u].abs()).max((a0 * whole.q[u]).abs());
    }
    let mut newton = s.clone();
    newton.newton(&exact, false, Some(ig), &Extras::default(), 100).expect("Newton solves the step");
    let apart = (1..=s.n).fold(0.0f64, |w, u| w.max((schur.x[u] - newton.x[u]).abs()));
    println!("extrinsic: m = {m}, unknowns {unks:?}, residual {worst:e} A of {scale:e} A, {apart:e} V from Newton");
    assert_eq!(m, 5, "the internal base and collector, the emitter, the external base and the substrate");
    assert!(worst <= 1e-12 * scale, "the whole system holds at the Schur solution: {worst:e} A of {scale:e} A");
    assert!(apart < 1e-12, "the Schur solution is Newton's within {apart:e} V");
}
