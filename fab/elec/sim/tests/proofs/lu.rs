//! T21: the sparse LU against the dense one on random circuit-patterned matrices.

use fab_elec_sim::num::{Scalar, C64};
use fab_elec_sim::sparse::compiled::{CompileStats, CompiledLu, LuPlan, PlanCompiler, PlanJit, JIT_AFTER};
use fab_elec_sim::sparse::lu::SparseLu;
use fab_elec_sim::sparse::order::{min_degree, min_degree_ranked};
use fab_elec_sim::sparse::{Layout, Lu};
use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
use std::sync::Arc;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() * n as f64) as usize % n
    }
}

/// An MNA-shaped matrix: a random conductance graph over `nodes`, voltage sources (zero
/// diagonals in their branch rows) and transconductances (unsymmetric entries).
fn mna(rng: &mut Lcg, nodes: usize, sources: usize, ctl: usize) -> (usize, Vec<(u32, u32, f64)>) {
    let n = nodes + sources;
    let mut e = Vec::new();
    let cond = |a: usize, b: Option<usize>, g: f64, e: &mut Vec<(u32, u32, f64)>| {
        e.push((a as u32, a as u32, g));
        if let Some(b) = b {
            e.push((b as u32, b as u32, g));
            e.push((a as u32, b as u32, -g));
            e.push((b as u32, a as u32, -g));
        }
    };
    for a in 1..nodes {
        // a spanning chain keeps it connected, plus random extra edges and some ground paths
        cond(a, Some(rng.pick(a)), 1e-3 + rng.next(), &mut e);
    }
    for _ in 0..nodes * 2 {
        let (a, b) = (rng.pick(nodes), rng.pick(nodes));
        if a != b {
            cond(a, Some(b), 10f64.powf(-6.0 + 9.0 * rng.next()), &mut e);
        }
    }
    for _ in 0..nodes / 4 {
        cond(rng.pick(nodes), None, 1e-2 + rng.next(), &mut e);
    }
    for s in 0..sources {
        // distinct nodes: two sources on one node would be a singular (parallel sources) circuit
        let (br, p) = ((nodes + s) as u32, (s * nodes / sources) as u32);
        e.push((p, br, 1.0));
        e.push((br, p, 1.0));
    }
    for _ in 0..ctl {
        let (a, b) = (rng.pick(nodes) as u32, rng.pick(nodes) as u32);
        e.push((a, b, 0.5 * rng.next()));
    }
    (n, e)
}

fn assemble<S: Scalar>(n: usize, e: &[(u32, u32, f64)], dense: bool, val: impl Fn(usize, f64) -> S) -> (Layout, Vec<S>) {
    let entries: Vec<(u32, u32)> = e.iter().map(|&(r, c, _)| (r, c)).collect();
    let (layout, map) = Layout::build(n, &entries, Some(dense));
    let mut v = vec![S::ZERO; layout.len()];
    for (k, &(_, _, x)) in e.iter().enumerate() {
        v[map[k] as usize] += val(k, x);
    }
    (layout, v)
}

/// The normwise backward error |b - A x| / (|A| |x| + |b|), infinity norms.
fn backward<S: Scalar>(n: usize, e: &[(u32, u32, f64)], val: &impl Fn(usize, f64) -> S, x: &[S], b: &[S], transposed: bool) -> f64 {
    let mut r: Vec<S> = b.to_vec();
    let mut row_sum = vec![0.0f64; n];
    for (k, &(row, col, v)) in e.iter().enumerate() {
        let (row, col) = if transposed { (col, row) } else { (row, col) };
        let a = val(k, v);
        r[row as usize] -= a * x[col as usize];
        row_sum[row as usize] += a.mag();
    }
    let norm = |v: &[S]| v.iter().map(|v| v.mag()).fold(0.0, f64::max);
    let an = row_sum.iter().cloned().fold(0.0, f64::max);
    norm(&r) / (an * norm(x) + norm(b))
}

#[test]
fn min_degree_ranked_places_nonlinear_last_preserving_btf() {
    // Two diagonal blocks joined by a one-way edge. The two-column block exercises the
    // small-block shortcut; the larger one must update degrees across rank boundaries.
    let rank = [2, 0, 1, 0, 2, 0, 1, 0];
    let n = rank.len();
    let mut entries: Vec<_> = (0..n as u32).map(|c| (c, c, 5.0)).collect();
    for (a, b) in [(0, 1), (2, 3), (3, 4), (4, 5), (5, 6), (6, 7)] {
        entries.extend([(a, b, -0.75), (b, a, 0.5)]);
    }
    entries.push((1, 2, -0.25));
    let (layout, vals) = assemble(n, &entries, false, |_, x| x);
    let Layout::Sparse { pat, .. } = layout else { unreachable!() };
    let plain = min_degree(&pat);
    let ranked = min_degree_ranked(&pat, &rank);
    assert_eq!(plain.blocks, [0, 2, 8]);
    assert_eq!(ranked.blocks, plain.blocks, "block boundaries");
    for bounds in plain.blocks.windows(2) {
        let steps = bounds[0] as usize..bounds[1] as usize;
        let cols = &ranked.q[steps.clone()];
        assert!(cols.windows(2).all(|w| rank[w[0] as usize] <= rank[w[1] as usize]), "ranks in block {steps:?}");
        let sorted = |cols: &[u32]| { let mut v = cols.to_vec(); v.sort_unstable(); v };
        assert_eq!(sorted(cols), sorted(&plain.q[steps]), "block membership");
    }
    assert_eq!(min_degree_ranked(&pat, &[0; 8]).q, plain.q, "equal ranks preserve degree and index ties");
    assert_eq!(ranked.tail_start, 0, "a one-column prefix stays on the full refactor");
    let mut lu = SparseLu::<f64>::new(pat, Arc::new(ranked));
    lu.factor(&vals).unwrap();
    let rhs: Vec<_> = (1..=n).map(|r| r as f64).collect();
    let mut x = rhs.clone();
    lu.solve(&mut x);
    let residual = backward(n, &entries, &|_, v| v, &x, &rhs, false);
    assert!(residual < 1e-13, "ranked solve backward error {residual:e}");
}

#[test]
fn lu_solver_ranks_shared_stamp_columns_only_in_fast() {
    use fab_elec_sim::{circuit::ModelKind, live::LiveCmd, livesim::{LiveSim, LiveSpec}, newton::Solver, SimCircuit};

    let mut c = SimCircuit::new();
    c.opts.force_dense = Some(false);
    for (a, b) in [("collector", "base"), ("base", "a"), ("a", "b"), ("b", "c"), ("c", "d"), ("d", "anode")] {
        c.r(&format!("r{a}"), a, b, 1000.0);
    }
    c.model("npn", ModelKind::Npn, &[]);
    c.model("diode", ModelKind::Diode, &[]);
    c.q("q", "collector", "base", "0", "npn");
    c.d("diode", "anode", "base", "diode");
    let check_order = |s: &Solver, exact: bool| {
        let Layout::Sparse { pat, ord } = &s.layout else { unreachable!() };
        // The diode shares the transistor's base. Its column keeps the higher rank.
        let ranked = min_degree_ranked(pat, &[2, 2, 0, 0, 0, 0, 1]);
        let plain = min_degree(pat);
        assert_ne!(ranked.q, plain.q, "the two modes exercise distinct elimination orders");
        let want = if exact { plain } else { ranked };
        assert_eq!((&ord.q, &ord.pref, ord.tail_start), (&want.q, &want.pref, if exact { 0 } else { 4 }));
    };
    for exact in [true, false] {
        c.opts.exact = exact;
        check_order(&Solver::new(&c).unwrap(), exact);
    }

    // Live selects the order from the resolution at construction, including after a Replace.
    // Its circuit can keep rounds enabled in either mode.
    for (initial, next) in [(0.0, 100e-6), (100e-6, 0.0)] {
        let spec = LiveSpec { res: initial, ..LiveSpec::default() };
        let mut sim = LiveSim::new(c.clone(), Default::default(), 1, spec).unwrap();
        check_order(sim.solver(), initial == 0.0);
        assert!(!sim.solver().opts.exact);
        sim.set_res(next);
        sim.apply(LiveCmd::Replace { generation: 2, circuit: Box::new(c.clone()), plan: Default::default() });
        assert_eq!(sim.generation(), 2);
        check_order(sim.solver(), next == 0.0);
        assert!(!sim.solver().opts.exact);
    }
}

fn solved<S: Scalar>(lu: &mut Lu<S>, b: &[S], transposed: bool) -> Vec<S> {
    let mut x = b.to_vec();
    if transposed {
        lu.solve_transposed(&mut x);
    } else {
        lu.solve(&mut x);
    }
    x
}

fn compare<S: Scalar>(kept: &mut Lu<S>, fresh: &mut Lu<S>, b: &[S], bits: &impl Fn(S) -> [u64; 2], step: usize) {
    assert_eq!(kept.work(), fresh.work(), "factor work at step {step}");
    for transposed in [false, true] {
        let actual = solved(kept, b, transposed);
        let expected = solved(fresh, b, transposed);
        for (i, (&a, &e)) in actual.iter().zip(&expected).enumerate() {
            assert!(a.mag().is_finite() && e.mag().is_finite(), "nonfinite solution at {i}");
            assert_eq!(bits(a), bits(e), "n={} step={step} transposed={transposed} x[{i}]: {a:?} != {e:?}", b.len());
        }
    }
}

fn refactor_all<S: Scalar>(lu: &mut Lu<S>, vals: &[S]) {
    match lu {
        Lu::Sparse(s) => s.refactor_all(vals).expect("refactor every column"),
        Lu::Dense(_) => panic!("a forced sparse layout"),
    }
}

fn check<S: Scalar>(rng: &mut Lcg, nodes: usize, val: impl Fn(usize, f64) -> S, what: &str) {
    let (n, e) = mna(rng, nodes, nodes / 10 + 1, nodes / 8);
    let b: Vec<S> = (0..n).map(|i| S::from_f64(1.0 + (i % 7) as f64)).collect();
    let (ld, vd) = assemble(n, &e, true, &val);
    let (ls, vs) = assemble(n, &e, false, &val);
    let mut dlu: Lu<S> = ld.lu();
    let mut slu: Lu<S> = ls.lu();
    dlu.factor(&vd).expect("dense factor");
    slu.factor(&vs).expect("sparse factor");
    for transposed in [false, true] {
        let ws = backward(n, &e, &val, &solved(&mut slu, &b, transposed), &b, transposed);
        let wd = backward(n, &e, &val, &solved(&mut dlu, &b, transposed), &b, transposed);
        assert!(ws < 1e-12 && wd < 1e-12, "{what} n={n} transposed={transposed}: backward error sparse {ws:e}, dense {wd:e}");
    }
    // a refactor on the same values repeats the factor's arithmetic exactly
    let x1 = solved(&mut slu, &b, false);
    slu.refactor(&vs).expect("refactor");
    let x2 = solved(&mut slu, &b, false);
    assert!(x1 == x2, "{what} n={n}: refactor on unchanged values is not bit-identical to the factor");
    // new values on the same pattern: the kept pivots still give a backward-stable solve
    let val2 = |k: usize, x: f64| val(k, x) * S::from_f64(1.0 + 0.3 * ((k * 7919) % 13) as f64 / 13.0);
    let (_, vs2) = assemble(n, &e, false, &val2);
    slu.refactor(&vs2).expect("refactor");
    let wr = backward(n, &e, &val2, &solved(&mut slu, &b, false), &b, false);
    assert!(wr < 1e-12, "{what} n={n}: refactor backward error {wr:e}");
}

#[test]
fn t21_sparse_lu_against_dense() {
    let mut rng = Lcg(0x5eed);
    for nodes in [20, 60, 200] {
        for _ in 0..3 {
            check::<f64>(&mut rng, nodes, |_, x| x, "real");
        }
        // AC: G + jwC with a random capacitive part
        check::<C64>(&mut rng, nodes, |k, x| C64::new(x, 1e-3 * ((k % 5) as f64)), "complex");
    }
    // the ordering keeps a ladder's fill linear: 2000 unknowns, a few nonzeros per column
    let n = 2000;
    let mut e = Vec::new();
    for i in 0..n {
        e.push((i as u32, i as u32, 3.0));
        if i + 1 < n {
            e.push((i as u32, i as u32 + 1, -1.0));
            e.push((i as u32 + 1, i as u32, -1.0));
        }
    }
    let (layout, v) = assemble::<f64>(n, &e, false, |_, x| x);
    let mut lu = layout.lu::<f64>();
    lu.factor(&v).unwrap();
    if let Lu::Sparse(s) = &lu {
        assert!(s.fill() <= 3 * n, "ladder fill {} for {n} unknowns", s.fill());
    } else {
        panic!("a forced sparse layout");
    }
}

/// A kept numeric plan must repeat a fresh factor bit for bit, including signed zeros and
/// the transposed solve. Skipping must also repeat a refactor of every column. Strong diagonals
/// fix the pivots; the final sequence forces a new plan.
#[test]
fn t21_flat_lu_refactor_is_bit_exact() {
    fn check<S: Scalar>(make: impl Fn(f64, f64) -> S, bits: impl Fn(S) -> [u64; 2]) {
        use fab_elec_sim::sparse::lu::PIVOT_TOL;

        let mut rng = Lcg(0xb17e5ac7);
        for n in [5, 12, 40, 80, 120] {
            for _ in 0..2 {
                let sources = (n / 10).max(1);
                let (_, mut entries) = mna(&mut rng, n - sources, sources, n / 8);
                // Regularise every diagonal, including the voltage-source rows. Domination by
                // far more than 1/PIVOT_TOL forces pivot row q[k], even if pref[k] differs.
                entries.extend((0..n).map(|i| (i as u32, i as u32, 0.0)));
                let (layout, base) = assemble::<f64>(n, &entries, false, |_, x| x);
                let (rows, cols) = layout.coords();
                let mut scale = vec![1.0; n];
                for i in 1..base.len() {
                    scale[cols[i] as usize] += base[i].abs();
                }
                let b: Vec<S> = (0..n).map(|i| match i % 5 {
                    0 => make(0.0, 0.0),
                    1 => make(-0.0, -0.0),
                    _ => make(rng.next() - 0.5, rng.next() - 0.5),
                }).collect();
                let zeros: Vec<S> = (0..n).map(|i| {
                    let z = if i % 2 == 0 { 0.0 } else { -0.0 };
                    make(z, z)
                }).collect();
                let mut kept = layout.lu::<S>();
                for step in 0..9 {
                    let mut vals = vec![S::ZERO; layout.len()];
                    // The trash is deliberately nonzero: fill loads must not read it.
                    vals[0] = make(17.0, -3.0);
                    for i in 1..vals.len() {
                        if rows[i] == cols[i] {
                            let sign = if rows[i] % 2 == 0 { 1.0 } else { -1.0 };
                            let re = sign * 1e6 * scale[cols[i] as usize] * (0.75 + 0.5 * rng.next());
                            vals[i] = make(re, re * 0.01 * rng.next());
                        } else if (i + step) % 7 == 0 {
                            // Assign after assembly so += onto ZERO cannot erase the sign.
                            vals[i] = make(-0.0, -0.0);
                        } else {
                            let re = base[i] * (0.75 + 0.5 * rng.next());
                            vals[i] = make(re, re * 0.1 * (rng.next() - 0.5));
                        }
                    }
                    if step == 0 {
                        kept.factor(&vals).expect("initial factor");
                    } else {
                        kept.refactor(&vals).expect("kept refactor");
                    }
                    assert_eq!(kept.counts(), (1, step as u64), "dominant pivots must stay usable");
                    let mut fresh = layout.lu::<S>();
                    fresh.factor(&vals).expect("fresh factor");
                    compare(&mut kept, &mut fresh, &b, &bits, step);
                    compare(&mut kept, &mut fresh, &zeros, &bits, step);
                }
            }
        }

        // Small changes to none, one or a random subset of the entries. Keep the diagonals
        // dominant so this sequence measures skipped work without changing the pivot plan.
        let (n, mut entries) = mna(&mut rng, 20, 2, 2);
        entries.extend((0..n).map(|i| (i as u32, i as u32, 0.0)));
        let (layout, base) = assemble::<f64>(n, &entries, false, |_, x| x);
        let (rows, cols) = layout.coords();
        let mut scale = vec![1.0; n];
        for i in 1..base.len() {
            scale[cols[i] as usize] += base[i].abs();
        }
        let mut vals: Vec<S> = base.iter().enumerate().map(|(i, &x)| {
            let re = if i > 0 && rows[i] == cols[i] { 1e6 * scale[cols[i] as usize] } else { x };
            make(re, re * 0.01)
        }).collect();
        let zero = (1..vals.len()).find(|&i| rows[i] != cols[i]).unwrap();
        vals[zero] = make(-0.0, -0.0);
        let entries: Vec<usize> = (1..vals.len()).filter(|&i| vals[i] != S::ZERO).collect();
        let b: Vec<S> = (0..n).map(|_| make(rng.next() - 0.5, rng.next() - 0.5)).collect();
        let mut kept = layout.lu::<S>();
        let mut all = layout.lu::<S>();
        kept.factor(&vals).expect("factor before skipping");
        all.factor(&vals).expect("reference factor before skipping");
        for step in 0..24 {
            let one = entries[rng.pick(entries.len())];
            for &i in &entries {
                let change = match step % 4 {
                    0 => false,
                    1 => i == one,
                    2 => rng.next() < 0.125,
                    _ => rng.next() < 0.75,
                };
                if change {
                    vals[i] *= S::from_f64(0.999 + 0.002 * rng.next());
                }
            }
            // Neither a signed-zero change nor a change to the trash is a changed load.
            let z = if (step / 4) % 2 == 0 { 0.0 } else { -0.0 };
            vals[zero] = make(z, z);
            vals[0] = make(step as f64 + 17.0, -3.0);
            let before = kept.column_counts();
            kept.refactor(&vals).expect("skipping refactor");
            refactor_all(&mut all, &vals);
            assert_eq!(kept.counts(), (1, step as u64 + 1), "small changes must keep the pivots");
            assert_eq!(kept.counts(), all.counts(), "same pivot history at step {step}");
            compare(&mut kept, &mut all, &b, &bits, step);
            if step > 0 && step % 4 == 0 {
                assert_eq!(kept.column_counts(), (before.0 + n as u64, before.1), "unchanged loads must skip every column");
            }
        }
        let (skipped, recomputed) = kept.column_counts();
        assert!(skipped > 0 && recomputed > 0, "the sequence must exercise both paths");
        assert_eq!(all.column_counts(), (0, 24 * n as u64), "the reference must never skip");
        all.refactor(&vals).expect("skip after the reference pass");
        assert_eq!(all.column_counts(), (n as u64, 24 * n as u64), "the reference must remember its loads");

        // After eliminating column 0, column 1 has diag = a11 - 1/4 and a candidate of 1.
        // Shrink that kept diagonal below PIVOT_TOL only after some slots have been updated;
        // the full factor must swap rows 1 and 2, then the next refactor must use its new plan.
        let entries = [(0, 0, 4.0), (1, 0, 1.0), (2, 0, -0.0),
                       (0, 1, 1.0), (1, 1, 4.0), (2, 1, 1.0),
                       (0, 2, -0.0), (1, 2, 1.0), (2, 2, 4.0)];
        let (layout, mut vals) = assemble::<S>(3, &entries, false, |_, x| make(x, 0.0));
        let (rows, cols) = layout.coords();
        let diag = (1..vals.len()).find(|&i| rows[i] == 1 && cols[i] == 1).unwrap();
        for i in 1..vals.len() {
            if rows[i].abs_diff(cols[i]) == 2 {
                vals[i] = make(-0.0, -0.0);
            }
        }
        let b = [make(1.0, 0.5), make(-0.0, -0.0), make(0.5, -0.25)];
        let zeros = [make(-0.0, -0.0), S::ZERO, make(-0.0, -0.0)];
        for dirty in [false, true] {
            vals[diag] = make(4.0, 0.0);
            let mut kept = layout.lu::<S>();
            let mut all = layout.lu::<S>();
            kept.factor(&vals).expect("factor before pivot shrink");
            all.factor(&vals).expect("reference factor before pivot shrink");
            kept.refactor(&vals).expect("remember before pivot shrink");
            refactor_all(&mut all, &vals);
            assert_eq!(kept.work(), Some((9, 5, 6)), "full 3x3 factor work");
            for (step, fraction) in [0.25, 0.25, 0.25, 0.125].into_iter().enumerate() {
                vals[diag] = make(0.25 + PIVOT_TOL * fraction, 0.0);
                let before = kept.column_counts();
                if dirty {
                    let changed: &[u32] = if step == 0 || step == 3 { &[1, 1] } else { &[] };
                    kept.refactor_dirty(&vals, changed).expect("dirty refactor through pivot shrink");
                } else {
                    kept.refactor(&vals).expect("refactor through pivot shrink");
                }
                refactor_all(&mut all, &vals);
                assert_eq!(kept.counts(), (2, step as u64 + 2), "one fallback, then reuse the rebuilt plan");
                assert_eq!(kept.counts(), all.counts(), "both paths must fall back once");
                let after = kept.column_counts();
                if step == 0 {
                    assert_eq!(after, (before.0 + 1, before.1 + 1), "count the skipped and failing columns before fallback");
                } else if step == 1 {
                    assert_eq!(after, (before.0, before.1 + 3), "a rebuilt plan must recompute every column once");
                } else if step == 2 {
                    assert_eq!(after, (before.0 + 3, before.1), "unchanged loads must skip after the rebuilt plan is remembered");
                }
                compare(&mut kept, &mut all, &b, &bits, step);
                compare(&mut kept, &mut all, &zeros, &bits, step);
                let mut fresh = layout.lu::<S>();
                fresh.factor(&vals).expect("fresh factor after pivot shrink");
                compare(&mut kept, &mut fresh, &b, &bits, step);
                compare(&mut kept, &mut fresh, &zeros, &bits, step);
            }
        }
    }

    check::<f64>(|re, _| re, |x| [x.to_bits(), 0]);
    check::<C64>(C64::new, |x| [x.re.to_bits(), x.im.to_bits()]);
}

/// Dirty columns must visit precisely their dependency closure, keep the comparing path's
/// remembered loads current, and reproduce full refactors and fresh factors bit for bit.
#[test]
fn t21_dirty_refactor_is_bit_exact() {
    fn check<S: Scalar>(make: impl Fn(f64, f64) -> S, bits: impl Fn(S) -> [u64; 2]) {
        let mut rng = Lcg(0xd17c01);
        // Include a partially filled second bitset word and dependencies crossing word 0.
        for n in [5, 12, 40, 65, 120] {
            let sources = (n / 10).max(1);
            let (_, mut entries) = mna(&mut rng, n - sources, sources, n / 8);
            entries.extend((0..n).map(|i| (i as u32, i as u32, 0.0)));
            let (layout, base) = assemble::<f64>(n, &entries, false, |_, x| x);
            let q = match &layout {
                Layout::Sparse { ord, .. } => &ord.q,
                Layout::Dense { .. } => panic!("a forced sparse layout"),
            };
            let (rows, cols) = layout.coords();
            let mut scale = vec![1.0; n];
            for i in 1..base.len() {
                scale[cols[i] as usize] += base[i].abs();
            }
            let mut vals: Vec<S> = base.iter().enumerate().map(|(i, &x)| {
                if i > 0 && rows[i] == cols[i] {
                    let sign = if rows[i] % 2 == 0 { 1.0 } else { -1.0 };
                    let re = sign * 1e6 * scale[cols[i] as usize];
                    make(re, re * 0.01)
                } else if i % 7 == 0 {
                    make(-0.0, -0.0)
                } else {
                    make(x, x * 0.01)
                }
            }).collect();
            vals[0] = make(17.0, -3.0);
            let b: Vec<S> = (0..n).map(|_| make(rng.next() - 0.5, rng.next() - 0.5)).collect();
            let zeros: Vec<S> = (0..n).map(|i| {
                let z = if i % 2 == 0 { 0.0 } else { -0.0 };
                make(z, z)
            }).collect();
            let mut dirty = layout.lu::<S>();
            let mut mixed = layout.lu::<S>();
            let mut comparing = layout.lu::<S>();
            let mut all = layout.lu::<S>();
            dirty.refactor_dirty(&vals, &[]).expect("dirty call without a factor");
            assert_eq!(dirty.counts(), (1, 0), "a first dirty call must factor");
            assert_eq!(dirty.column_counts(), (0, 0), "full factors count no refactor columns");
            mixed.factor(&vals).expect("mixed factor");
            comparing.factor(&vals).expect("comparing factor");
            all.factor(&vals).expect("reference factor");
            dirty.refactor_dirty(&vals, &[]).expect("remember every column even with an empty list");
            mixed.refactor_dirty(&vals, &[]).expect("remember mixed loads");
            comparing.refactor(&vals).expect("remember comparing loads");
            refactor_all(&mut all, &vals);
            assert_eq!(dirty.column_counts(), (0, n as u64), "the first dirty refactor must remember all loads");
            compare(&mut dirty, &mut all, &b, &bits, 0);
            compare(&mut dirty, &mut all, &zeros, &bits, 0);

            for step in 0..24 {
                let mut changed = vec![false; n];
                match step % 6 {
                    1 => changed[q[n - 1] as usize] = true,
                    2 => changed[q[0] as usize] = true,
                    3 | 4 => {
                        let chance = if step % 6 == 3 { 0.125 } else { 0.75 };
                        for c in &mut changed {
                            *c = rng.next() < chance;
                        }
                    }
                    _ => {}
                }
                // Perturb every listed column's nonzero diagonal so the comparing refactor
                // is an independent oracle for the dirty closure (including numeric zeros).
                for i in 1..vals.len() {
                    if changed[cols[i] as usize] {
                        if rows[i] == cols[i] {
                            vals[i] *= S::from_f64(1.0005 + 0.001 * rng.next());
                        } else if (i + step) % 7 == 0 {
                            let z = if step % 2 == 0 { -0.0 } else { 0.0 };
                            vals[i] = make(z, z);
                        } else {
                            let re = base[i] * (0.75 + 0.5 * rng.next());
                            vals[i] = make(re, re * 0.1 * (rng.next() - 0.5));
                        }
                    }
                }
                vals[0] = make(step as f64 + 18.0, -3.0);
                let mut listed: Vec<u32> = (0..n).rev().filter(|&c| changed[c]).map(|c| c as u32).collect();
                if step % 6 == 5 {
                    // Extra unchanged columns are legal, including adjacent steps on either
                    // side of a bitset word boundary. They still require a recomputation.
                    listed.push(q[rng.pick(n)]);
                    if n > 64 {
                        listed.extend([q[63], q[64]]);
                    }
                }
                if let Some(&c) = listed.first() {
                    listed.push(c);
                }
                let before = dirty.column_counts();
                let before_comparing = comparing.column_counts();
                let before_mixed = mixed.column_counts();
                dirty.refactor_dirty(&vals, &listed).expect("dirty refactor");
                comparing.refactor(&vals).expect("closure oracle");
                refactor_all(&mut all, &vals);
                // A different cycle from the mutations covers every ordered pair of APIs,
                // with dirty -> comparing and comparing -> dirty both occurring directly.
                match step % 7 {
                    0 | 2 | 6 => mixed.refactor_dirty(&vals, &listed).expect("mixed dirty refactor"),
                    1 | 4 => mixed.refactor(&vals).expect("mixed comparing refactor"),
                    _ => refactor_all(&mut mixed, &vals),
                }
                let after = dirty.column_counts();
                let visited = after.1 - before.1;
                let oracle = comparing.column_counts().1 - before_comparing.1;
                assert_eq!(after.0 - before.0 + visited, n as u64, "every step is skipped or recomputed");
                if step % 6 != 5 {
                    assert_eq!(visited, oracle, "n={n} step={step}: dirty closure must match the comparing refactor");
                }
                match step % 6 {
                    0 => assert_eq!(visited, 0, "an empty list must skip every column"),
                    1 => assert_eq!(visited, 1, "the last step has no dependents, even when listed twice"),
                    2 => assert!(visited > 1, "the first step must exercise propagation to dependents"),
                    5 => {
                        assert!(visited > 0, "unchanged listed columns must still be visited");
                        assert_eq!(oracle, 0, "the comparing refactor must see unchanged loads");
                    }
                    _ => {}
                }
                let mixed_visited = match step % 7 { 0 | 2 | 6 => visited, 1 | 4 => oracle, _ => n as u64 };
                assert_eq!(mixed.column_counts(), (before_mixed.0 + n as u64 - mixed_visited, before_mixed.1 + mixed_visited), "mixed calls must remember loads and reset flags");
                for lu in [&dirty, &mixed, &comparing, &all] {
                    assert_eq!(lu.counts(), (1, step as u64 + 2), "dominant pivots must stay usable");
                }
                let mut fresh = layout.lu::<S>();
                fresh.factor(&vals).expect("fresh reference factor");
                for rhs in [&b, &zeros] {
                    compare(&mut dirty, &mut all, rhs, &bits, step);
                    compare(&mut dirty, &mut fresh, rhs, &bits, step);
                    compare(&mut mixed, &mut all, rhs, &bits, step);
                    compare(&mut comparing, &mut all, rhs, &bits, step);
                }
            }
        }

        // The dense dispatcher factors for a dirty list, or when it holds no factor; an empty list
        // keeps the factor it holds, of the same values, so its solves match a fresh factor's.
        let (layout, mut vals) = assemble::<S>(2, &[(0, 0, 4.0), (1, 1, 3.0), (0, 1, 1.0)], true, |_, x| make(x, 0.0));
        let mut kept = layout.lu::<S>();
        kept.refactor_dirty(&vals, &[]).expect("dense first dirty call");
        assert_eq!(kept.counts(), (1, 0), "a dense LU without a factor factors on an empty dirty list");
        vals[1] = make(5.0, 0.0);
        kept.refactor_dirty(&vals, &[0, 0]).expect("dense dirty dispatch");
        kept.refactor_dirty(&vals, &[]).expect("dense empty dispatch");
        assert_eq!(kept.counts(), (2, 0), "a dense LU factors for a dirty list and keeps its factor for an empty one");
        let mut fresh = layout.lu::<S>();
        fresh.factor(&vals).expect("dense reference factor");
        compare(&mut kept, &mut fresh, &[make(1.0, 0.5), make(-0.0, -0.0)], &bits, 0);
    }

    check::<f64>(|re, _| re, |x| [x.to_bits(), 0]);
    check::<C64>(C64::new, |x| [x.re.to_bits(), x.im.to_bits()]);
}

/// The layout cutoff (`DENSE_MAX`): a diode-loaded RC ladder of 26 unknowns, a size the dense LU
/// took before the cutoff came down, runs on the sparse LU by default, and its transient matches
/// the dense run within ten times the solver's own band (`reltol * |v| + vntol`) at every
/// compared time, through the pulse's edges and the diodes' turn-on.
#[test]
fn t21_default_layout_transient_matches_dense() {
    use fab_elec_sim::*;
    let build = |dense: Option<bool>| {
        let mut c = SimCircuit::new();
        c.opts.force_dense = dense;
        c.model("dsig", ModelKind::Diode, &[("is", 2.5e-9), ("n", 1.75), ("rs", 0.6), ("cjo", 4e-12), ("tt", 6e-9)]);
        c.v("vin", "n0", "0", Source::wave(Wave::Pulse { v1: 0.0, v2: 5.0, td: 0.0, tr: 10e-6, tf: 10e-6, pw: 0.5e-3, per: 1e-3 }));
        for k in 0..12 {
            let (a, b) = (format!("n{k}"), format!("n{}", k + 1));
            c.r(&format!("r{k}"), &a, &b, 1e3);
            c.c(&format!("c{k}"), &b, "0", 10e-9);
            c.d(&format!("d{k}"), &b, "0", "dsig");
        }
        c
    };
    let go = |c: &SimCircuit| {
        let mut r = Record::default();
        let s = run(c, &Analysis::Tran(TranSpec { tstop: 2e-3, max_step: Some(10e-6), uic: false }), &mut r, &Control::default()).unwrap_or_else(|d| panic!("{d}"));
        (r, s)
    };
    let dense = build(Some(true));
    let (rd, sd) = go(&dense);
    let (rs, ss) = go(&build(None));
    assert!(sd.dense && !ss.dense, "the default layout at {} unknowns is sparse (forced dense: {}, default dense: {})", ss.unknowns, sd.dense, ss.dense);
    assert!(ss.unknowns > 8 && ss.unknowns < 48, "a size between the old and the new cutoff: {}", ss.unknowns);
    let (reltol, vntol) = (dense.opts.reltol, dense.opts.vntol);
    for node in ["n1", "n6", "n12"] {
        for k in 1..=80 {
            let t = k as f64 * 2e-3 / 80.0;
            let (a, b) = (rd.at_time(node, t), rs.at_time(node, t));
            let band = 10.0 * (reltol * a.abs().max(b.abs()) + vntol);
            assert!((a - b).abs() <= band, "{node} at {t:e} s: dense {a} V, sparse {b} V, band {band} V");
        }
    }
}

/// A plan run as `compiled::LuPlan` documents it, step for step: this crate's stand-in for the
/// native code `fab-elec-simjit` makes, so the compiled paths of `SparseLu` run here too.
struct PlanCode(LuPlan);

impl CompiledLu for PlanCode {
    fn refactor(&self, vals: &[f64], slots: &mut [f64], recip: &mut [f64]) -> Result<(), u32> {
        let p = &self.0;
        for (k, col) in p.columns.iter().enumerate() {
            for &(slot, value) in &p.loads[col.loads.start as usize..col.loads.end as usize] {
                slots[slot as usize] = if value == 0 { 0.0 } else { 0.0 + vals[value as usize] };
            }
            for (u_slot, subs) in &p.updates[col.updates.start as usize..col.updates.end as usize] {
                let u = slots[*u_slot as usize];
                for &(dst, l_slot) in &p.subs[subs.start as usize..subs.end as usize] {
                    slots[dst as usize] = slots[dst as usize] - slots[l_slot as usize] * u;
                }
            }
            let d = slots[col.diag as usize];
            let lower = col.lower.start as usize..col.lower.end as usize;
            let m = slots[lower.clone()].iter().fold(d.abs(), |m, l| m.max(l.abs()));
            if !(d.abs() > 0.0 && d.abs() >= p.pivot_tol * m && m.is_finite()) {
                return Err(k as u32);
            }
            recip[k] = 1.0 / d;
            for i in lower {
                slots[i] = slots[i] * recip[k];
            }
        }
        Ok(())
    }

    fn solve(&self, slots: &[f64], recip: &[f64], b: &mut [f64], w: &mut [f64]) {
        let p = &self.0;
        let lb = p.lower_base as usize;
        for bi in (0..p.starts.len() - 1).rev() {
            let (first, end) = (p.starts[bi] as usize, p.starts[bi + 1] as usize);
            for k in first..end {
                let y = b[p.piv[k] as usize];
                if y != 0.0 {
                    for i in p.l_ptr[k] as usize..p.l_ptr[k + 1] as usize {
                        let r = p.l_row[i] as usize;
                        b[r] = b[r] - slots[lb + i] * y;
                    }
                }
            }
            for k in first..end {
                w[k] = b[p.piv[k] as usize];
            }
            for k in (first..end).rev() {
                let wk = w[k] * recip[k];
                w[k] = wk;
                if wk != 0.0 {
                    for i in p.u_ptr[k] as usize..p.u_off[k] as usize {
                        let s = p.u_step[i] as usize;
                        w[s] = w[s] - slots[i] * wk;
                    }
                }
            }
            for k in first..end {
                let xk = w[k];
                if xk != 0.0 {
                    for i in p.u_off[k] as usize..p.u_ptr[k + 1] as usize {
                        let r = p.piv[p.u_step[i] as usize] as usize;
                        b[r] = b[r] - slots[i] * xk;
                    }
                }
            }
        }
        for k in 0..p.n as usize {
            b[p.q[k] as usize] = w[k];
        }
    }

    fn stats(&self) -> CompileStats {
        CompileStats { code_bytes: 0, compile_ns: 0, ops: self.0.ops() as u32 }
    }
}

/// Counts the plans it compiles to `PlanCode`.
struct PlanCompile(Arc<AtomicU32>);

impl PlanCompiler for PlanCompile {
    fn compile(&self, plan: &LuPlan) -> Option<Arc<dyn CompiledLu>> {
        self.0.fetch_add(1, AtomicOrdering::Relaxed);
        Some(Arc::new(PlanCode(plan.clone())))
    }
}

fn sparse(layout: &Layout) -> SparseLu<f64> {
    match layout.lu::<f64>() {
        Lu::Sparse(s) => s,
        Lu::Dense(_) => panic!("a forced sparse layout"),
    }
}

fn solve_bits(lu: &mut SparseLu<f64>, b: &[f64]) -> Vec<u64> {
    let mut x = b.to_vec();
    lu.solve(&mut x);
    x.iter().map(|v| v.to_bits()).collect()
}

/// A dirty refactor with nothing dirty over a compiled plan runs no code: the factors it holds
/// are those of the values, so it counts a refactor that skips every column, and its solves are a
/// fresh factor's bit for bit, after a compiled refactor and right after a full factor (which
/// repeats a refactor's arithmetic) alike.
#[test]
fn lu_refactor_dirty_empty_skips_compiled_and_matches_full() {
    let mut rng = Lcg(0xe3b7_5c1a);
    let (n, mut entries) = mna(&mut rng, 36, 4, 4);
    entries.extend((0..n).map(|i| (i as u32, i as u32, 0.0)));
    let (layout, base) = assemble::<f64>(n, &entries, false, |_, x| x);
    let (rows, cols) = layout.coords();
    let mut scale = vec![1.0; n];
    for i in 1..base.len() {
        scale[cols[i] as usize] += base[i].abs();
    }
    // dominant diagonals keep one pivot sequence for every value set below
    let values = |rng: &mut Lcg| -> Vec<f64> {
        let mut v: Vec<f64> = (0..base.len()).map(|i| {
            if i > 0 && rows[i] == cols[i] { 1e6 * scale[cols[i] as usize] * (0.75 + 0.5 * rng.next()) } else { base[i] * (0.75 + 0.5 * rng.next()) }
        }).collect();
        v[0] = 17.0;
        v
    };
    let b: Vec<f64> = (0..n).map(|_| rng.next() - 0.5).collect();
    let fresh_bits = |vals: &[f64]| {
        let mut fresh = sparse(&layout);
        fresh.factor(vals).expect("a fresh factor");
        solve_bits(&mut fresh, &b)
    };
    let compiles = Arc::new(AtomicU32::new(0));
    let mut lu = sparse(&layout);
    let vals = values(&mut rng);
    lu.factor(&vals).expect("the first factor");
    assert!(lu.compile_now(&PlanCompile(compiles.clone())), "the plan compiles");
    let all: Vec<u32> = (0..n as u32).collect();
    let mut vals = values(&mut rng);
    lu.refactor_dirty(&vals, &all).expect("a compiled dirty refactor");
    assert_eq!((lu.compiled_refactors, lu.factors), (1, 1), "every column dirty runs the compiled plan on the kept pivots");
    assert_eq!(solve_bits(&mut lu, &b), fresh_bits(&vals), "the compiled refactor is a fresh factor's");
    for round in 0..2 {
        // the reference: the compiled refactor the skip leaves out
        let mut ran = lu.clone();
        ran.refactor(&vals).expect("a compiled refactor");
        assert_eq!(ran.compiled_refactors, 2, "round {round}: the reference ran the code");
        let (refactors, skipped, recomputed) = (lu.refactors, lu.columns_skipped, lu.columns_recomputed);
        lu.refactor_dirty(&vals, &[]).expect("an empty dirty refactor");
        assert_eq!(lu.compiled_refactors, 1, "round {round}: nothing dirty runs no compiled refactor");
        assert_eq!((lu.refactors, lu.columns_skipped, lu.columns_recomputed), (refactors + 1, skipped + n as u64, recomputed),
            "round {round}: a refactor that skips every column");
        assert!(lu.compiled_stats().is_some(), "round {round}: the compiled plan stays in use");
        assert_eq!(solve_bits(&mut lu, &b), fresh_bits(&vals), "round {round}: the kept factors solve as a fresh factor's");
        assert_eq!(solve_bits(&mut lu, &b), solve_bits(&mut ran, &b), "round {round}: and as the compiled refactor's");
        // a full factor of new values takes its kept code at once; nothing dirty after it skips
        vals = values(&mut rng);
        lu.factor(&vals).expect("a full factor on the compiled pivots");
        assert!(lu.compiled_stats().is_some(), "round {round}: the factor takes the code of its pivot sequence");
    }
    assert_eq!(compiles.load(AtomicOrdering::Relaxed), 1, "one compile");
}

/// A compiled refactor whose pivot check fails falls back to a full factor; a dirty refactor with
/// nothing dirty after it never answers with the slots the failed code left: after a fallback
/// that found new pivots it solves as a fresh factor does, and after one that found the matrix
/// singular it is singular again until values that factor come.
#[test]
fn lu_refactor_dirty_after_failed_compiled_pivot_does_not_skip() {
    use fab_elec_sim::sparse::lu::PIVOT_TOL;
    // after column 0, column 1's diagonal is a11 - 1/4 beside a candidate of 1
    let entries = [(0, 0, 4.0), (1, 0, 1.0), (2, 0, 0.5), (0, 1, 1.0), (1, 1, 4.0), (2, 1, 1.0), (0, 2, 0.5), (1, 2, 1.0), (2, 2, 4.0)];
    let (layout, good) = assemble::<f64>(3, &entries, false, |_, x| x);
    let (rows, cols) = layout.coords();
    let at = |r: u32, c: u32| (1..good.len()).find(|&i| rows[i] == r && cols[i] == c).expect("an entry");
    let b = [1.0, -0.5, 0.25];
    let fresh_bits = |vals: &[f64]| {
        let mut fresh = sparse(&layout);
        fresh.factor(vals).expect("a fresh factor");
        solve_bits(&mut fresh, &b)
    };
    let compiles = Arc::new(AtomicU32::new(0));
    // the kept pivot shrinks below PIVOT_TOL: the code fails, the factor swaps rows 1 and 2
    let mut lu = sparse(&layout);
    lu.factor(&good).expect("the first factor");
    assert!(lu.compile_now(&PlanCompile(compiles.clone())), "the plan compiles");
    let mut shrunk = good.clone();
    shrunk[at(1, 1)] = 0.25 + 0.25 * PIVOT_TOL;
    lu.refactor_dirty(&shrunk, &[1]).expect("the fallback factor finds new pivots");
    assert_eq!((lu.compiled_refactors, lu.factors, lu.pivot_changes), (1, 2, 1), "the code ran, failed its pivot check and the factor moved the pivots");
    let (recomputed, refactors) = (lu.columns_recomputed, lu.refactors);
    lu.refactor_dirty(&shrunk, &[]).expect("nothing dirty after the fallback");
    assert_eq!((lu.columns_recomputed, lu.refactors), (recomputed + 3, refactors + 1), "the rebuilt plan's first refactor visits every column");
    assert_eq!(solve_bits(&mut lu, &b), fresh_bits(&shrunk), "the fallback's factors are a fresh factor's");
    // column 1 all zero: the code fails at its pivot and the fallback factor finds it singular
    let mut lu = sparse(&layout);
    lu.factor(&good).expect("the first factor");
    assert!(lu.compile_now(&PlanCompile(compiles.clone())), "the plan compiles");
    let mut singular = good.clone();
    for r in 0..3 {
        singular[at(r, 1)] = 0.0;
    }
    let err = lu.refactor_dirty(&singular, &[1]).expect_err("a singular column fails the code and the factor");
    assert_eq!((err.col, lu.compiled_refactors, lu.factors), (1, 1, 2), "the code ran, then the factor met column 1");
    for round in 0..2 {
        let again = lu.refactor_dirty(&singular, &[]).expect_err("nothing dirty is no stale Ok over the failed code's slots");
        assert_eq!(again.col, 1, "round {round}: the same singular column");
    }
    lu.refactor_dirty(&good, &[]).expect("values that factor");
    assert_eq!(solve_bits(&mut lu, &b), fresh_bits(&good), "factors afresh, not the failed slots");
}

/// An LU that returns to 8 pivot sequences keeps the code of each (`JIT_KEEP`, drum16's LUs
/// return to at most 6): one compile per sequence however often it returns, each found in the
/// LU's own list after a factor even with no compile facility to ask; and an LU that factored a
/// plan before another LU's compile of it came back takes that code when it asks, compiling none.
#[test]
fn lu_jit_keep_retains_six_pivot_orders_without_eviction() {
    let n = 8;
    let entries: Vec<(u32, u32)> = (0..n as u32).flat_map(|c| (0..n as u32).map(move |r| (r, c))).collect();
    let (layout, map) = Layout::build(n, &entries, Some(false));
    let mut rng = Lcg(0x6a17_4b33);
    // shift `s`: column c's large entry on row (c + s) % n, the rest a million times smaller,
    // so threshold pivoting takes that row and the sequences differ by shift
    let orders: Vec<Vec<f64>> = (0..n).map(|s| {
        let mut v = vec![0.0; layout.len()];
        for (&(r, c), &i) in entries.iter().zip(&map) {
            v[i as usize] = if r as usize == (c as usize + s) % n { 1.0 + rng.next() } else { 1e-6 * (0.5 + rng.next()) };
        }
        v
    }).collect();
    let compiles = Arc::new(AtomicU32::new(0));
    let jit = PlanJit {
        post: Arc::new(|job: Box<dyn FnOnce() + Send>| job()),
        compiler: Arc::new(PlanCompile(compiles.clone())),
        codes: Arc::default(),
    };
    let warm = |lu: &mut SparseLu<f64>, vals: &[f64]| {
        for _ in 0..=JIT_AFTER {
            lu.refactor(vals).expect("it refactors");
            lu.adopt();
        }
        lu.adopt();
    };
    let mut lu = sparse(&layout);
    lu.set_jit(Some(jit.clone()));
    let mut late = sparse(&layout);
    late.set_jit(Some(jit.clone()));
    late.factor(&orders[0]).expect("the second LU factors before the first compiles");
    assert!(late.compiled_stats().is_none(), "nothing compiled yet");
    for _ in 0..3 {
        for vals in &orders {
            lu.factor(vals).expect("a shifted dominant matrix factors");
            warm(&mut lu, vals);
            assert!(lu.compiled_stats().is_some(), "every sequence runs compiled once warm");
        }
    }
    assert_eq!((lu.compiles_asked, compiles.load(AtomicOrdering::Relaxed)), (n as u64, n as u32), "one compile per pivot sequence, none on a return");
    assert_eq!(lu.factors, 3 * n as u64, "every factor");
    assert_eq!(lu.pivot_changes, 3 * n as u64 - 1, "{n} distinct sequences, every factor moved them");
    // with no facility, the LU's own list holds them all
    lu.set_jit(None);
    for (s, vals) in orders.iter().enumerate() {
        lu.factor(vals).expect("it factors");
        assert!(lu.compiled_stats().is_some(), "shift {s}: kept by the LU itself");
        let mut want = sparse(&layout);
        want.factor(vals).expect("an interpreted factor");
        let x: Vec<f64> = (0..n).map(|i| i as f64 - 3.5).collect();
        assert_eq!(solve_bits(&mut lu, &x), solve_bits(&mut want, &x), "shift {s}: the kept code solves as the interpreted plan");
    }
    // the second LU asks after the first's compile came back: the facility's code, no compile
    warm(&mut late, &orders[0]);
    assert!(late.compiled_stats().is_some() && late.compiles_asked == 0, "the late LU takes the cached code, asking no compile");
    assert_eq!(compiles.load(AtomicOrdering::Relaxed), n as u32, "still one compile per sequence");
}

/// `refactor_if_pref` and `solve_4` against a fresh `factor` and one `solve` per right-hand side,
/// bit for bit, on a complex nodal matrix `G + jwC` swept over its points: conductances on every
/// node and capacitors on some (so a resistive column keeps its values from point to point), and
/// a node held by a capacitor alone, singular at DC. Its preferred (matched) pivots hold at every
/// AC point, so the kept factor refactors there. The sweep starts at DC (refused, as the fresh
/// factor refuses it), then the AC points one after another, DC again and back: every factor and
/// solution is the fresh factor's to the bit, -0.0 inputs and all-zero lanes included. Over the
/// AC points after the first, the kept factor keeps its pivots (no full factor) and skips the
/// resistive columns.
#[test]
fn lu_refactor_if_pref_and_solve_4_bit_exact_with_factor_c64() {
    let mut rng = Lcg(0x5b5b_0c64);
    let (n0, mut entries) = mna(&mut rng, 36, 0, 0);
    // (row, column, g, c): the conductances, a capacitor on every fourth node to ground and
    // across some pairs, and node `n0` held to node 0 by a capacitor only
    let mut e: Vec<(u32, u32, f64, f64)> = entries.drain(..).map(|(r, c, g)| (r, c, g, 0.0)).collect();
    let cap = |a: u32, b: Option<u32>, c: f64, e: &mut Vec<(u32, u32, f64, f64)>| {
        e.push((a, a, 0.0, c));
        if let Some(b) = b {
            e.push((b, b, 0.0, c));
            e.push((a, b, 0.0, -c));
            e.push((b, a, 0.0, -c));
        }
    };
    for a in (0..33u32).step_by(4) {
        cap(a, None, 1e-9 * (1.0 + rng.next()), &mut e);
    }
    for _ in 0..6 {
        let (a, b) = (rng.pick(33) as u32, rng.pick(33) as u32);
        if a != b {
            cap(a, Some(b), 1e-10 * (1.0 + rng.next()), &mut e);
        }
    }
    let n = n0 + 1;
    cap(n0 as u32, Some(0), 1e-9, &mut e);
    let coords: Vec<(u32, u32)> = e.iter().map(|&(r, c, _, _)| (r, c)).collect();
    let (layout, map) = Layout::build(n, &coords, Some(false));
    // an off-diagonal value given as -0.0: it loads as +0.0 in both
    let (rows, cols) = layout.coords();
    let negative_zero = (1..layout.len()).find(|&i| rows[i] != cols[i]).expect("an off-diagonal entry");
    let at = |w: f64| -> Vec<C64> {
        let mut v = vec![C64::ZERO_C; layout.len()];
        for (k, &(_, _, g, c)) in e.iter().enumerate() {
            v[map[k] as usize] += C64::new(g, w * c);
        }
        v[negative_zero] = C64::new(-0.0, -0.0);
        v
    };
    let bits = |z: C64| [z.re.to_bits(), z.im.to_bits()];
    // seven right-hand sides: some zeros, a -0.0, one all zero
    let rhs: Vec<Vec<C64>> = (0..7).map(|m| (0..n).map(|i| match (m, i % 3) {
        (5, _) => C64::ZERO_C,
        (_, 0) => C64::new(-0.0, 0.0),
        _ => C64::new(rng.next() - 0.5, rng.next() - 0.5),
    }).collect()).collect();
    let ac: Vec<f64> = (0..12).map(|i| 2.0 * std::f64::consts::PI * 10.0 * 2f64.powi(i)).collect();
    let sweep: Vec<f64> = [0.0].into_iter().chain(ac.iter().copied()).chain([0.0]).chain(ac.iter().rev().copied()).collect();
    let mut kept = layout.lu::<C64>();
    let mut w4 = Vec::new();
    let mut ac_factors: Option<u64> = None;
    for (step, &w) in sweep.iter().enumerate() {
        let vals = at(w);
        let mut fresh = layout.lu::<C64>();
        let (got, want) = (kept.refactor_if_pref(&vals), fresh.factor(&vals));
        assert_eq!(got, want, "step {step} (w {w:e}): the kept factor succeeds or refuses as the fresh one");
        if want.is_err() {
            assert_eq!(w, 0.0, "only DC is singular");
            continue;
        }
        let mut b4: Vec<[C64; 4]> = (0..n).map(|i| [rhs[0][i], rhs[1][i], rhs[2][i], rhs[3][i]]).collect();
        kept.solve_4(&mut b4, &mut w4);
        for (m, b) in rhs.iter().enumerate() {
            let mut x = b.clone();
            fresh.solve(&mut x);
            let mine: Vec<C64> = if m < 4 {
                b4.iter().map(|lane| lane[m]).collect()
            } else {
                let mut y = b.clone();
                kept.solve(&mut y);
                y
            };
            for i in 0..n {
                assert_eq!(bits(mine[i]), bits(x[i]), "step {step} (w {w:e}), right-hand side {m}, entry {i}: {:?} against {:?}", mine[i], x[i]);
            }
        }
        // past the first AC factor, the AC points before DC again refactor on the kept pivots
        if (1..=ac.len()).contains(&step) {
            let factors = kept.counts().0;
            assert_eq!(*ac_factors.get_or_insert(factors), factors, "step {step}: the AC points keep their pivots, no full factor");
        }
    }
    let (skipped, recomputed) = kept.column_counts();
    assert!(skipped > 0 && recomputed > 0, "the refactors skip the columns that keep their values: {skipped} skipped, {recomputed} recomputed");
}
