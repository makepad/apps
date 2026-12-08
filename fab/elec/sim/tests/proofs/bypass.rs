//! Fast's device bypass (`Options::bypass`, ESIMRT S3c): a nonlinear device whose controlling
//! voltages moved by less than a tenth of Newton's tolerance since its last evaluation keeps that
//! evaluation's stamps.
//! - A value edit breaks it (and the single pass): `edits.rs` edits a resting diode's own value, the
//!   resistor feeding it and a resting transistor's beta on the live path.
//! - Exact never bypasses: its run is bit-equal with the bypass allowed or not.
//! - A junction kept from a failed step's retry, under its raised gmin, is evaluated afresh once
//!   gmin is back: the bypass keeps an evaluation only at the gmin it was made at.
//! - Fast with it follows Fast without it within Newton's tolerance (diodes and a behavioural
//!   source), while skipping most of a resting device's evaluations.
//! - Fast's single pass (`Options::single_pass`, on by default with the bypass) is under all of
//!   the above, and saves iterations: without it, a step takes more.
//! - A behavioural source with a corner (`abs`, `uramp`, `min`, `max`, `limit`) keeps its line
//!   only while each corner's operands stay on their side: an op-amp's rail clamp leaves its rail
//!   when its drive turns, as it does without the bypass, and is still bypassed while it rests.
//! - The op-amp macro-model's clamp and tanh output, evaluated natively (`FastExpr`), give the
//!   tape's value, partials and corner sides bit for bit, and a run with them is the tape's run
//!   bit for bit, bypass counts included.
//! - A junction's fresh evaluation that `settle` refused is taken by the confirming load at the
//!   same point unless a limiter moves it there: every load is the one without it, bit for bit.

use fab_elec_sim::analysis::tran::{Accepted, Stepper};
use fab_elec_sim::dev::bjt::{BjtBank, BjtModel};
use fab_elec_sim::dev::diode::{DiodeBank, DiodeModel};
use fab_elec_sim::expr::{Env, Expr, FastExpr, Leaf, Ref, Scratch, Tape};
use fab_elec_sim::stamp::{Bank, EvalCx, Stamps, Topology};
use fab_elec_sim::{BKind, CtlKind, ModelKind, SimCircuit, Solver, Source, Wave};

/// Fast at an audio sample rate.
const SAMPLE: f64 = 1.0 / 48_000.0;

fn bypassed(s: &Solver) -> u64 {
    s.banks.iter().map(|b| b.bypassed()).sum()
}

/// Runs `c` to `t_end` at resolution `res`: the points of `net` and the evaluations skipped.
fn run(c: &SimCircuit, res: f64, t_end: f64, net: &str) -> (Vec<(f64, f64)>, u64) {
    let mut s = Solver::new(c).expect("the circuit builds");
    let out = s.unknown(net).expect("the net") as usize;
    let mut st = Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
    st.set_res(&mut s, res);
    let mut points = Vec::new();
    while st.t() < t_end {
        st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| points.push((a.t, s.x[out]))).expect("the transient runs");
    }
    (points, bypassed(&s))
}

/// A 1 kHz sine through a resistor into two diodes in antiparallel (a soft clipper) loaded by an
/// RC, beside a resting diode bias, and a behavioural gain stage on the clipped signal, its gain
/// set by the bias (a voltage-controlled amplifier) into a resistor.
fn clipper(bypass: bool) -> SimCircuit {
    let mut c = SimCircuit::new();
    c.model("dm", ModelKind::Diode, &[("is", 1e-14), ("cjo", 2e-12), ("tt", 5e-9)]);
    c.v("v1", "in", "0", Source { wave: Wave::Sin { vo: 0.0, va: 2.0, freq: 1e3, td: 0.0, theta: 0.0, phase: 0.0 }, ..Source::dc(0.0) });
    c.r("r1", "in", "clip", 2.2e3);
    c.d("d1", "clip", "0", "dm");
    c.d("d2", "0", "clip", "dm");
    c.r("r2", "clip", "out", 10e3);
    c.c("c1", "out", "0", 10e-9);
    c.v("v2", "rail", "0", Source::dc(9.0));
    c.r("r3", "rail", "bias", 22e3);
    c.d("d3", "bias", "0", "dm");
    c.b("b1", BKind::I, "0", "vca", Expr::parse("1e-4*v(bias)*tanh(2*v(clip))").expect("parses"));
    c.r("r4", "vca", "0", 10e3);
    c.c("c2", "vca", "0", 1e-9);
    c.opts.bypass = bypass;
    c
}

/// A failed step's retry raises gmin tenfold (`Stepper::step`) and puts it back once the hard
/// spot is passed. A quiet junction kept across that change carries the other gmin's conductance
/// and current (`gmin` times the junction's volts), which at a 1 GOhm node moves the node by tens
/// of millivolts: the first load under the raised gmin and the first at the normal one again
/// evaluate it afresh, bypass or not, and the next one keeps it. A reverse-biased diode and a
/// transistor held off, each at a 1 GOhm node from a 5 V rail.
#[test]
fn a_junction_kept_under_the_retry_gmin_is_evaluated_afresh_once_gmin_is_back() {
    use fab_elec_sim::stamp::EvalCx;
    let quiet = |bypass: bool| {
        let mut c = SimCircuit::new();
        c.model("dm", ModelKind::Diode, &[("is", 1e-14), ("cjo", 2e-12)]);
        c.model("qm", ModelKind::Npn, &[("is", 1e-15), ("bf", 200.0), ("cje", 1e-12), ("cjc", 1e-12)]);
        c.v("v1", "rail", "0", Source::dc(5.0));
        c.r("r1", "rail", "k", 1e9);
        c.d("d1", "0", "k", "dm");
        c.r("r2", "rail", "c", 1e9);
        c.r("r3", "b", "0", 1e9);
        c.q("q1", "c", "b", "0", "qm");
        c.opts.bypass = bypass;
        c
    };
    // the operating point, then loads in a transient's Fast iterations: one under the retry's
    // gmin, two at the normal one, each one's stamps
    let loads = |bypass: bool| {
        let mut s = Solver::new(&quiet(bypass)).expect("the circuit builds");
        Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
        let normal = EvalCx { tran: true, bypass: true, ..s.base_cx() };
        let mut stamps = Vec::new();
        for cx in [EvalCx { gmin: 10.0 * normal.gmin, ..normal.clone() }, normal.clone(), normal] {
            s.load(&cx);
            stamps.push((s.f.clone(), s.g.clone(), bypassed(&s)));
        }
        stamps
    };
    let (on, off) = (loads(true), loads(false));
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    for (k, what) in ["the retry's gmin", "gmin back", "gmin back, again"].iter().enumerate() {
        assert_eq!(bits(&on[k].0), bits(&off[k].0), "{what}: the currents with the bypass are those without it");
        assert_eq!(bits(&on[k].1), bits(&off[k].1), "{what}: the conductances with the bypass are those without it");
    }
    assert_eq!(on[1].2, 0, "gmin back: no junction kept from the retry's gmin");
    assert!(on[2].2 > on[1].2, "at an unchanged gmin the quiet junctions are kept: {} bypassed", on[2].2);
}

/// Newton's device test agrees with no value that is not finite: an evaluation that overflowed
/// is never accepted on a solve's line (`Bank::settle`).
#[test]
fn an_evaluation_that_overflowed_agrees_with_nothing() {
    let s = Solver::new(&clipper(true)).expect("the circuit builds");
    let cx = s.base_cx();
    assert!(cx.reltol > 0.0);
    assert!(cx.agrees(1.0, 1.0 + 1e-9, cx.abstol), "a finite value agrees within the tolerance");
    for (fresh, line) in [(f64::INFINITY, 1.0), (1.0, f64::INFINITY), (f64::NEG_INFINITY, -1.0), (f64::INFINITY, f64::INFINITY), (f64::NAN, 1.0), (1.0, f64::NAN)] {
        assert!(!cx.agrees(fresh, line, cx.abstol), "{fresh} agrees with {line}");
    }
}

#[test]
fn exact_never_bypasses_and_fast_keeps_its_tolerance() {
    let t_end = 3e-3;
    let (on, n_on) = run(&clipper(true), 0.0, t_end, "out");
    let (off, _) = run(&clipper(false), 0.0, t_end, "out");
    assert_eq!(on.len(), off.len(), "Exact: the same steps with the bypass allowed");
    for (a, b) in on.iter().zip(&off) {
        assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "Exact: bit-equal at {:e}", a.0);
    }
    assert_eq!(n_on, 0, "Exact skipped no evaluation");

    let fast_run = |c: &SimCircuit| {
        let mut s = Solver::new(c).expect("builds");
        let out = s.unknown("out").expect("out") as usize;
        let mut st = Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
        st.set_res(&mut s, SAMPLE);
        let mut fast = Vec::new();
        while st.t() < t_end {
            st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| fast.push((a.t, s.x[out]))).expect("the transient runs");
        }
        (fast, s)
    };
    let (fast, s) = fast_run(&clipper(true));
    let mut without = clipper(true);
    without.opts.single_pass = 0;
    let (_, confirming) = fast_run(&without);
    let per_step = |s: &Solver| s.stats.iterations as f64 / s.stats.steps as f64;
    assert!(per_step(&s) < per_step(&confirming) - 0.3, "the single pass saves iterations: {:.2} a step, {:.2} without it", per_step(&s), per_step(&confirming));
    let (plain, _) = run(&clipper(false), SAMPLE, t_end, "out");
    let (vca, _) = run(&clipper(true), SAMPLE, t_end, "vca");
    let (vca_plain, _) = run(&clipper(false), SAMPLE, t_end, "vca");
    // the resting bias diode alone is a quarter of the evaluations
    let evaluations = s.stats.loads * 4;
    assert!(bypassed(&s) * 5 > evaluations, "Fast skipped {} of {evaluations} device evaluations", bypassed(&s));
    assert!(s.banks.iter().any(|b| b.kind() == "b" && b.bypassed() > 0), "Fast bypassed the gain stage at rest (the sine's peaks)");
    // against Fast without the bypass, interpolated at each point
    for (net, with, without) in [("out", &fast, &plain), ("vca", &vca, &vca_plain)] {
        let swing = without.iter().map(|p| p.1.abs()).fold(0.0, f64::max);
        assert!(swing > 0.05, "{net} swings: {swing} V");
        for &(t, v) in with.iter().filter(|p| p.0 > without[0].0) {
            let k = without.partition_point(|p| p.0 < t).min(without.len() - 1).max(1);
            let ((t0, v0), (t1, v1)) = (without[k - 1], without[k]);
            let want = if t1 > t0 { v0 + (v1 - v0) * (t - t0) / (t1 - t0) } else { v1 };
            assert!((v - want).abs() < 2e-3 * swing, "Fast: {net} at {:.1} us is {v:.5} V with the bypass, {want:.5} V without", t * 1e6);
        }
    }
}

/// An op-amp's dominant-pole node held inside its rails by the library's clamp (`uramp` past
/// either rail, 10 S), driven through a transconductance by a 1 kHz sine hard enough to rail it
/// each half cycle.
fn clamped(bypass: bool) -> SimCircuit {
    let mut c = SimCircuit::new();
    c.v("v1", "in", "0", Source { wave: Wave::Sin { vo: 0.0, va: 10e-3, freq: 1e3, td: 0.0, theta: 0.0, phase: 0.0 }, ..Source::dc(0.0) });
    c.vctl("gm", CtlKind::Vccs, "0", "x", "in", "0", 0.1);
    c.r("r0", "x", "0", 1e6);
    c.c("c0", "x", "0", 16e-9);
    c.b("clamp", BKind::I, "x", "0", Expr::parse("10*(uramp(v(x)-5)-uramp(-5-v(x)))").expect("parses"));
    c.opts.bypass = bypass;
    c
}

#[test]
fn a_clamp_leaves_its_rail_as_its_drive_turns() {
    // On the rail the clamp's line is its 10 S side. Kept past the corner, it held the node a
    // drive / 10 under the rail, well inside the bypass band, so the node never left.
    let t_end = 1.2e-3;
    let (with, kept) = run(&clamped(true), SAMPLE, t_end, "x");
    assert!(kept > 0, "Fast keeps the clamp's line while it rests on a rail");
    let (without, _) = run(&clamped(false), SAMPLE, t_end, "x");
    let first = |p: &[(f64, f64)], after: f64, past: &dyn Fn(f64) -> bool| p.iter().find(|q| q.0 > after && past(q.1)).map(|q| q.0);
    assert!(first(&without, 0.0, &|v| v > 4.99).is_some_and(|t| t < 0.5e-3), "the drive rails the node high in the first half cycle");
    assert!(first(&without, 0.5e-3, &|v| v < -4.99).is_some_and(|t| t < 1.0e-3), "and low in the second");
    for (rail, after, off) in [("high", 0.3e-3, &(|v: f64| v < 4.0) as &dyn Fn(f64) -> bool), ("low", 0.8e-3, &|v: f64| v > -4.0)] {
        let want = first(&without, after, off).expect("the node leaves its rail without the bypass");
        let got = first(&with, after, off);
        assert!(got.is_some_and(|t| (t - want).abs() < 2.5 * SAMPLE), "the node leaves its {rail} rail at {:.1} us with the bypass, {:.1} us without", got.map_or(f64::NAN, |t| t * 1e6), want * 1e6);
    }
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

/// `text` compiled with `x`, `hi`, `lo` and `o` the unknowns 1 to 4 and `0` the ground.
fn tape(text: &str) -> Tape {
    let e = Expr::parse(text).unwrap_or_else(|e| panic!("{text} parses: {e}"));
    e.compile(&mut |r| match r {
        Ref::Node("0") => Ok(Leaf::Value(0.0)),
        Ref::Node(n) => ["x", "hi", "lo", "o"].iter().position(|&m| m == n).map(|k| Leaf::Unknown(k as u32 + 1)).ok_or(format!("no node {n}")),
        r => Err(format!("{r:?}")),
    })
    .unwrap_or_else(|e| panic!("{text} compiles: {e}"))
}

/// An op-amp section (`bench`'s lowering): a transconductance into its dominant-pole node, the
/// rail clamp there and the tanh output into a load; a second section clamped between 5 V and
/// ground (the ground folded to a constant) whose output reads its node alone. `gain_last` writes
/// each gain after its product, which no kernel matches (the tape runs) and which multiplies the
/// same two values, so it is the kernels' reference bit for bit.
fn opamp(gain_last: bool) -> SimCircuit {
    let k = |gain: &str, body: &str| Expr::parse(&if gain_last { format!("({body})*{gain}") } else { format!("{gain}*({body})") }).expect("parses");
    let mut c = SimCircuit::new();
    c.v("vcc", "vcc", "0", Source::dc(5.0));
    c.v("vee", "vee", "0", Source::dc(-5.0));
    c.v("v1", "in", "0", Source { wave: Wave::Sin { vo: 0.0, va: 10e-3, freq: 1e3, td: 0.0, theta: 0.0, phase: 0.0 }, ..Source::dc(0.0) });
    for (x, out, gm, rails, drive) in [
        ("x", "out", 0.1, "uramp(v(x)-v(vcc))-uramp(v(vee)-v(x))", "tanh((v(x)-v(out))/50)"),
        ("y", "out2", 0.05, "uramp(v(y)-5)-uramp(v(0)-v(y))", "tanh(v(y)/50)"),
    ] {
        c.vctl(&format!("gm{x}"), CtlKind::Vccs, "0", x, "in", "0", gm);
        c.r(&format!("r0{x}"), x, "0", 1e6);
        c.c(&format!("c0{x}"), x, "0", 16e-9);
        c.b(&format!("clamp{x}"), BKind::I, x, "0", k("10", rails));
        c.b(&format!("drive{x}"), BKind::I, "0", out, k("0.02", drive));
        c.r(&format!("rl{x}"), out, "0", 1e3);
        c.c(&format!("cl{x}"), out, "0", 1e-9);
    }
    c.opts.bypass = true;
    c
}

/// The native kernels against the tapes they stand for: the clamp with its rails as inputs, as
/// constants and at ground, the tanh output with a second input, a constant, ground and none;
/// every value, partial and corner side at a thousand points (inside the band, past either rail,
/// on a rail exactly, at -0) bit for bit. Shapes outside the model's (the gain last, the time, a
/// step) match nothing. A circuit of two sections with them then runs as its tape reference
/// (`opamp`) does bit for bit, in Exact and in Fast with the bypass: every point, every bypass
/// count, every crossing, and a load at an input that is not finite (the tape's, there).
#[test]
fn behav_fast_kernels_bit_exact_with_tape() {
    let clamp = |hi: Option<u32>, hi_v: f64, lo: Option<u32>, lo_v: f64| FastExpr::OpAmpClamp { k: 10.0, x: 0, hi, hi_v, lo, lo_v };
    let cases = [
        ("10*(uramp(v(x)-v(hi))-uramp(v(lo)-v(x)))", clamp(Some(1), 0.0, Some(2), 0.0)),
        ("10*(uramp(v(x)-5)-uramp(v(0)-v(x)))", clamp(None, 5.0, None, 0.0)),
        ("10*(uramp(v(x)-5)-uramp(-5-v(x)))", clamp(None, 5.0, None, -5.0)),
        ("10*(uramp(v(x)-v(hi))-uramp(v(hi)-v(x)))", clamp(Some(1), 0.0, Some(1), 0.0)),
        ("0.02*tanh((v(x)-v(o))/50)", FastExpr::OpAmpTanh { ilim: 0.02, v0: 50.0, a: 0, b: Some(1), b_v: 0.0 }),
        ("0.02*tanh((v(x)-v(0))/50)", FastExpr::OpAmpTanh { ilim: 0.02, v0: 50.0, a: 0, b: None, b_v: 0.0 }),
        ("0.02*tanh(v(x)/50)", FastExpr::OpAmpTanh { ilim: 0.02, v0: 50.0, a: 0, b: None, b_v: 0.0 }),
        ("-0.02*tanh((v(x)-2.5)/0.3)", FastExpr::OpAmpTanh { ilim: -0.02, v0: 0.3, a: 0, b: None, b_v: 2.5 }),
    ];
    let special = [0.0, -0.0, 5.0, -5.0, 2.5, 5.0f64.next_up(), 5.0f64.next_down(), -5.0f64.next_down(), 1e-300, -1e-300, 1e300];
    let mut rng = Rng(0x3c6e_f372_fe94_f82b);
    let (mut s, mut grad, mut kgrad, mut sides, mut ksides) = (Scratch::default(), [0.0; 3], [0.0; 3], [0.0; 2], [0.0; 2]);
    for (text, want) in cases {
        let t = tape(text);
        assert_eq!(t.match_fast(), Some(want), "{text}: its kernel");
        s.fit(&t);
        let (k, n) = (t.inputs().len(), t.corners());
        let mut x = [0.0; 5];
        for point in 0..1000 {
            for v in &mut x[1..] {
                *v = if rng.next() < 0.3 { special[(rng.next() * special.len() as f64) as usize] } else { 16.0 * rng.next() - 8.0 };
            }
            if point % 7 == 0 {
                // a rail exactly
                x[1] = x[2 + (point / 7) % 2];
            }
            let env = Env { time: 1e-3, temper: 27.0 };
            let f = t.eval(&x, env, &mut s, &mut grad);
            t.sides(&s, &mut sides[..n]);
            let ins: Vec<f64> = t.inputs().iter().map(|&u| x[u as usize]).collect();
            let kf = want.eval(&ins, &mut kgrad, &mut ksides);
            let bits = |v: &[f64]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert_eq!(kf.to_bits(), f.to_bits(), "{text} at {x:?}: the value {kf:e} against the tape's {f:e}");
            assert_eq!(bits(&kgrad[..k]), bits(&grad[..k]), "{text} at {x:?}: the partials {kgrad:?} against the tape's {grad:?}");
            assert_eq!(bits(&ksides[..n]), bits(&sides[..n]), "{text} at {x:?}: the sides");
            assert_eq!(t.value(&x, env, &mut s).to_bits(), f.to_bits(), "{text} at {x:?}: the tape's value alone");
            t.sides_at(&x, env, &mut s, &mut sides[..n]);
            want.sides_at(&ins, &mut ksides);
            assert_eq!(bits(&ksides[..n]), bits(&sides[..n]), "{text} at {x:?}: the sides alone");
        }
    }
    for text in ["(uramp(v(x)-v(hi))-uramp(v(lo)-v(x)))*10", "tanh((v(x)-v(o))/50)*0.02", "0.02*tanh(v(x)/50+time)", "1e-3*tanh(v(x))",
        "10*(uramp(v(x)-5)-uramp(v(x)-5))", "10*(uramp(v(x)-5)-u(-5-v(x)))", "0.02*tanh((v(x)-v(x))/50)"] {
        assert_eq!(tape(text).match_fast(), None, "{text} is no kernel's shape");
    }

    // the circuit, with the kernels and as its tape reference
    let t_end = 1.5e-3;
    for res in [0.0, SAMPLE] {
        let run = |gain_last: bool| {
            let mut s = Solver::new(&opamp(gain_last)).expect("the circuit builds");
            let mut st = Stepper::start(&mut s, false, 1e-6).expect("the operating point converges");
            st.set_res(&mut s, res);
            let mut points: Vec<(f64, Vec<f64>)> = Vec::new();
            while st.t() < t_end {
                st.step(&mut s, t_end, &mut |s: &Solver, a: &Accepted| points.push((a.t, s.x.clone()))).expect("the transient runs");
            }
            (s, points)
        };
        let ((fast, a), (reference, b)) = (run(false), run(true));
        assert_eq!(a.len(), b.len(), "res {res:e}: the same steps");
        for (p, q) in a.iter().zip(&b) {
            let bits = |v: &[f64]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert_eq!((p.0.to_bits(), bits(&p.1)), (q.0.to_bits(), bits(&q.1)), "res {res:e}: the point at {:e}", p.0);
        }
        let kept = |s: &Solver| s.banks.iter().map(|b| (b.kind(), b.bypassed())).collect::<Vec<_>>();
        assert_eq!(kept(&fast), kept(&reference), "res {res:e}: the same evaluations bypassed");
        assert_eq!((fast.stats.loads, fast.stats.iterations), (reference.stats.loads, reference.stats.iterations), "res {res:e}: the same work");
        let x = fast.unknown("x").expect("x") as usize;
        let rails = a.iter().filter(|p| p.1[x] > 4.99).count() * a.iter().filter(|p| p.1[x] < -4.99).count();
        assert!(rails > 0, "res {res:e}: the clamp holds the node on both rails");
        if res > 0.0 {
            assert!(fast.banks.iter().any(|b| b.kind() == "b" && b.bypassed() > 0), "Fast bypassed the sections at rest");
        }
        for k in 1..a.len() {
            for (f, r) in fast.banks.iter().zip(&reference.banks) {
                assert_eq!(f.crossing(&a[k - 1].1, &a[k].1), r.crossing(&b[k - 1].1, &b[k].1), "res {res:e}: the same crossings");
            }
        }
    }
    // an input that is not finite: the tape's evaluation, flagged, in both
    let (mut fast, mut reference) = (Solver::new(&opamp(false)).expect("builds"), Solver::new(&opamp(true)).expect("builds"));
    for bad in [f64::NAN, f64::INFINITY] {
        for s in [&mut fast, &mut reference] {
            let x = s.unknown("x").expect("x") as usize;
            s.x.fill(0.5);
            s.x[0] = 0.0;
            s.x[x] = bad;
        }
        let cx = EvalCx { tran: true, ..fast.base_cx() };
        let (a, b) = (fast.load(&cx), reference.load(&cx));
        assert!(a.0 > 0 && a.0 == b.0, "{bad}: the same instances flag it: {} and {}", a.0, b.0);
        for (what, p, q) in [("g", &fast.g, &reference.g), ("f", &fast.f, &reference.f)] {
            for (k, (u, v)) in p.iter().zip(q.iter()).enumerate() {
                assert_eq!(u.to_bits(), v.to_bits(), "{bad}: {what}[{k}] {u:e} against {v:e}");
            }
        }
    }
}

/// Every load of a junction bank driven alone, through the moves of a Fast transient's Newton
/// (inside the bypass band, past it, far past it where the limiter acts), with `settle` asked
/// first as the single pass asks it: the bank as it runs, and its copy whose `settle` keeps no
/// refused evaluation (a probe copy asked instead, kept only when it accepts). Every stamp, every
/// non-convergence count and the iteration history agree bit for bit. Every seventh move is
/// settled without limiting and loaded with it: a limited junction misses what was kept.
fn staged_lockstep<B: Bank + Clone>(mut a: B, c: &SimCircuit, drive: &[(&str, f64)], what: &str) {
    let mut topo = Topology::from_nodes(&c.nodes);
    a.setup(&mut topo).unwrap_or_else(|e| panic!("{what}: {e}"));
    a.temperature(300.15, 300.15);
    let len = topo.entries.len() + 1;
    let n1 = topo.unknowns.len();
    let at = |name: &str| topo.unknowns.iter().position(|u| u.name == name).expect("a terminal's unknown");
    let mut x = vec![0.0; n1];
    for &(name, v) in drive {
        x[at(name)] = v;
    }
    // internal nodes start at their terminals' (series resistances carry nothing yet)
    for u in 0..n1 {
        if topo.unknowns[u].name.contains('#') {
            x[u] = drive.iter().find(|d| topo.unknowns[u].name.ends_with(&format!("#{}", &d.0[..1]))).map_or(0.0, |d| d.1);
        }
    }
    let cx = EvalCx {
        t: 1e-6, tran: true, init_junctions: false, src_scale: 1.0, limit: true, gmin: 1e-12, edge_hold: false, bypass: true, settle: true,
        reltol: 1e-3, abstol: 1e-12, vntol: 1e-6, chgtol: 1e-14, temp: 300.15,
    };
    let load = |bank: &mut B, x: &[f64]| {
        let (mut g, mut cc, mut f, mut q) = (vec![0.0; len], vec![0.0; len], vec![0.0; n1], vec![0.0; n1]);
        let mut st = Stamps { g: &mut g, c: &mut cc, f: &mut f, q: &mut q, noncon: 0, noncon_at: 0 };
        bank.eval(x, &cx, &mut st);
        let noncon = st.noncon;
        let mut history = Vec::new();
        bank.iter_state(&mut history);
        let bits: Vec<u64> = g.iter().chain(&cc).chain(&f).chain(&q).chain(&history).map(|v| v.to_bits()).collect();
        (bits, noncon)
    };
    let mut b = a.clone();
    assert_eq!(load(&mut a, &x), load(&mut b, &x), "{what}: the first load");
    let mut rng = Rng(0xa54f_f53a_5f1d_36f1);
    let (mut refused, mut limited_misses) = (0, 0);
    for round in 0..600 {
        let scale = [1e-8, 1e-4, 3e-3, 2e-2, 0.8][round % 5];
        for u in 1..n1 {
            x[u] += scale * (rng.next() - 0.5);
        }
        let unlimited = round % 7 == 3;
        let settle_cx = EvalCx { limit: !unlimited, ..cx.clone() };
        let settled = a.settle(&x, &settle_cx);
        let mut probe = b.clone();
        assert_eq!(probe.settle(&x, &settle_cx), settled, "{what}, round {round}: settle answers alike");
        if settled {
            b = probe;
        } else {
            refused += 1;
        }
        let (la, lb) = (load(&mut a, &x), load(&mut b, &x));
        limited_misses += (!settled && unlimited && scale > 0.5 && la.1 > 0) as u32;
        assert_eq!(la, lb, "{what}, round {round} (moves of {scale:e}): the load after settle against the one without its kept evaluation");
    }
    assert!(refused > 50, "{what}: settle refused {refused} moves");
    assert!(limited_misses > 0, "{what}: some refused moves were limited at the load");
}

/// The junction banks' kept evaluations (`settle` to the confirming load) and the transistor's
/// skipped leakage exponentials: a signal NPN with no `ise`/`isc` (the board's), a PNP with them,
/// and a signal diode with series resistance, each through `staged_lockstep`.
#[test]
fn bjt_zero_ise_isc_and_staged_settle_bit_exact() {
    let npn = [("is", 7e-15), ("bf", 300.0), ("vaf", 75.0), ("br", 4.0), ("ikf", 0.07), ("cje", 4.5e-12), ("cjc", 3.5e-12), ("tf", 3e-10), ("tr", 2e-7), ("rb", 10.0), ("rc", 1.0)];
    let pnp = [("is", 1e-14), ("bf", 150.0), ("vaf", 50.0), ("ise", 1e-13), ("isc", 1e-13), ("cje", 8e-12), ("cjc", 4e-12), ("tf", 4e-10), ("rb", 10.0), ("rc", 1.0)];
    for (name, kind, params, drive) in [
        ("q1", ModelKind::Npn, &npn[..], [("c", 5.0), ("b", 0.65), ("e", 0.0)]),
        ("q1", ModelKind::Pnp, &pnp[..], [("c", 0.0), ("b", 4.35), ("e", 5.0)]),
    ] {
        let mut c = SimCircuit::new();
        c.model("qm", kind, params);
        c.q(name, "c", "b", "e", "qm");
        let mut bank = BjtBank::new(c.devices.q.clone(), vec![BjtModel::from_card(c.find_model("qm").expect("the model"))]);
        bank.bypass = true;
        staged_lockstep(bank, &c, &drive, &format!("{kind:?}"));
    }
    let mut c = SimCircuit::new();
    c.model("dm", ModelKind::Diode, &[("is", 2.5e-9), ("n", 1.75), ("rs", 0.6), ("cjo", 4e-12), ("m", 0.33), ("vj", 0.7), ("tt", 4e-9), ("bv", 100.0), ("ibv", 1e-7)]);
    c.d("d1", "a", "k", "dm");
    let mut bank = DiodeBank::new(c.devices.d.clone(), vec![DiodeModel::from_card(c.find_model("dm").expect("the model"))]);
    bank.bypass = true;
    staged_lockstep(bank, &c, &[("a", 0.6), ("k", 0.0)], "diode");
}
