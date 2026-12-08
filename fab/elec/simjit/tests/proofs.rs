use fab_elec_sim::sparse::compiled::{CompiledLu, LuPlan, PlanCompiler, PlanJit, JIT_AFTER};
use fab_elec_sim::sparse::{lu::SparseLu, order::{min_degree_ranked, order}, pattern::Pattern, Singular};
use fab_elec_sim::wave::{WaveCompiler as _, WavePlan};
use fab_elec_simjit::{Compiler, WaveCompiler};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

struct Lcg(u64);

impl Lcg {
    fn word(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }

    fn below(&mut self, end: usize) -> usize {
        ((u64::from(self.word()) * end as u64) >> 32) as usize
    }

    fn unit(&mut self) -> f64 {
        f64::from(self.word()) / 4294967296.0
    }

    fn coefficient(&mut self, row: u32, col: u32) -> f64 {
        if row == col { 4.0 + self.unit() } else { -0.125 - 0.25 * self.unit() }
    }
}

fn entries(n: usize, block_size: usize, rng: &mut Lcg) -> Vec<(u32, u32)> {
    let mut entries = Vec::new();
    for col in 0..n {
        let first = col / block_size * block_size;
        // The cycle makes the whole diagonal block strongly connected for every seed.
        let mut rows = vec![col, first + (col - first + 1) % block_size];
        let count = 3 + rng.below(4);
        while rows.len() < count {
            let row = first + rng.below(block_size);
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
        entries.extend(rows.into_iter().map(|r| (r as u32, col as u32)));
        if col == first && first > 0 {
            entries.push(((first - 1) as u32, col as u32));
        }
    }
    entries
}

#[test]
fn refactor_and_solve_match_the_interpreted_plan() {
    let mut rng = Lcg(0x6c75_706c_616e);
    for (n, block_size) in [(8, 8), (17, 17), (27, 27), (120, 6)] {
        let entries = entries(n, block_size, &mut rng);
        let (pat, map) = Pattern::from_entries(n, &entries);
        let ord = order(&pat);
        let first_col = ord.q[0];
        let diag = pat.find(first_col, first_col).expect("first column needs its diagonal") as usize;
        let mut vals = vec![0.0; pat.nnz() + 1];
        vals[0] = f64::NAN; // Fill loads must ignore the trash cell.
        for (&(row, col), &i) in entries.iter().zip(&map) {
            vals[i as usize] = rng.coefficient(row, col);
        }
        let pat = Arc::new(pat);
        let mut a = SparseLu::<f64>::new(pat.clone(), Arc::new(ord));
        a.factor(&vals).expect("the initial diagonally dominant matrix must factor");
        let plan = a.plan().expect("a full factor must produce a plan");
        assert_eq!(plan.starts.len() - 1, n / block_size, "n={n}: diagonal block count");
        if n > block_size {
            assert!(
                plan.u_off.iter().zip(&plan.u_ptr[1..]).any(|(off, end)| off < end),
                "n={n}: the block solve must update earlier right-hand sides"
            );
        }
        // The first column has no preceding updates. Its first L slot is a direct
        // matrix entry, so changing this one input can force a specific kept pivot out.
        let challenger = pat.find(plan.l_row[0], first_col)
            .expect("the first L entry must come from the first matrix column") as usize;
        let mut b = a.clone();
        assert!(b.compile_now(&Compiler), "n={n}: build nodes have native code generation");
        let stats = b.compiled_stats().expect("the compiled plan must be active");
        assert_eq!(stats.ops as usize, plan.ops(), "n={n}: compiled plan operation count");
        assert!(stats.code_bytes > 0, "n={n}: the plan must contain native instructions");

        let mut x = vec![0.0; n];
        let mut y = x.clone();
        for round in 0..200 {
            for _ in 0..1 + rng.below(n) {
                let e = rng.below(entries.len());
                let (row, col) = entries[e];
                vals[map[e] as usize] = rng.coefficient(row, col);
            }
            match round % 100 {
                45 => vals[challenger] = 32768.0,
                46 => vals[challenger] = -0.0,
                _ => {}
            }
            let before = a.factors;
            let interpreted = a.refactor(&vals);
            let compiled = b.refactor(&vals);
            assert_eq!(compiled, interpreted, "n={n} round={round}: refactor result");
            assert!(interpreted.is_ok(), "n={n} round={round}: perturbed matrix must remain solvable");
            assert_eq!(b.factors, a.factors, "n={n} round={round}: kept-pivot fallback");
            if matches!(round % 100, 45 | 46) {
                assert_eq!(a.factors, before + 1, "n={n} round={round}: forced change must reject the kept pivot");
            }
            if b.compiled_stats().is_none() {
                assert!(b.compile_now(&Compiler), "n={n} round={round}: build nodes must compile the replacement pivots");
            }

            for (row, value) in x.iter_mut().enumerate() {
                *value = if round % 16 == 0 {
                    if row % 2 == 0 { -0.0 } else { 0.0 }
                } else if row % 5 == 0 {
                    -0.0
                } else if rng.below(4) == 0 {
                    0.0
                } else {
                    rng.unit() - 0.5
                };
            }
            if round == 80 {
                x[first_col as usize] = f64::from_bits(0x7ff8_0000_0000_0123);
            }
            y.copy_from_slice(&x);
            a.solve(&mut x);
            b.solve(&mut y);
            for (col, (got, want)) in y.iter().zip(&x).enumerate() {
                assert_eq!(got.to_bits(), want.to_bits(), "n={n} round={round} col={col}: solution bits");
            }
        }
        assert_eq!(b.compiled_refactors, 200, "n={n}: every round must enter the compiled refactor");
        assert_eq!(b.compiled_solves, 200, "n={n}: every round must enter the compiled solve");

        // With |d| = m = infinity the magnitude and threshold comparisons both pass.
        // Only the finiteness test rejects this pivot, and full pivot search reports its column.
        vals[diag] = f64::INFINITY;
        let singular = Err(Singular { col: first_col });
        assert_eq!(a.refactor(&vals), singular, "n={n}: interpreted singular column");
        assert_eq!(b.refactor(&vals), singular, "n={n}: compiled singular column");
    }
}

#[test]
fn wave_runs_match_the_interpreted_plan() {
    let samples = 1000;
    let mut rng = Lcg(0x7761_7665);
    for (name, plan) in [
        ("coupled ports", WavePlan {
            ports: 2, inputs: 2, outputs: 3,
            rows: vec![(0, 4), (4, 7), (7, 10), (10, 10), (10, 11)],
            terms: vec![3, 0, 2, 1, 0, 3, 1, 3, 1, 0, 2],
        }),
        ("no inputs", WavePlan {
            ports: 1, inputs: 0, outputs: 1,
            rows: vec![(0, 1), (1, 2)], terms: vec![0, 0],
        }),
        ("no outputs", WavePlan {
            ports: 2, inputs: 1, outputs: 0,
            rows: vec![(0, 0), (0, 3)], terms: vec![0, 2, 1],
        }),
    ] {
        let compiled = WaveCompiler.compile(&plan).unwrap_or_else(|| panic!("plan={name}: native compile"));
        let (ports, inputs, outputs) = (plan.ports as usize, plan.inputs as usize, plan.outputs as usize);
        let width = f64::from(plan.ports + plan.inputs);
        let consts: Vec<_> = (0..plan.ops()).map(|_| (0.5 + 0.5 * rng.unit()) / width).collect();
        let initial: Vec<_> = (0..ports).map(|_| rng.unit() - 0.5).collect();
        let mut u: Vec<_> = (0..samples * inputs).map(|_| rng.unit() - 0.5).collect();
        // The single-input output keeps the sign of its first product.
        u[..inputs].fill(-0.0);
        u[inputs..2 * inputs].fill(0.0);

        for chunk in [samples, 7] {
            let (mut want_a, mut got_a) = (initial.clone(), initial.clone());
            let mut want_b = vec![0.0; ports];
            let mut got_b = vec![f64::NAN; ports];
            let mut want_y = vec![0.0; samples * outputs];
            let mut got_y = vec![f64::NAN; samples * outputs];
            for start in (0..samples).step_by(chunk) {
                let end = (start + chunk).min(samples);
                let us = &u[start * inputs..end * inputs];
                let ys = start * outputs..end * outputs;
                plan.run(&consts, &mut want_a, us, &mut want_y[ys.clone()], &mut want_b, end - start);
                compiled.run(&consts, &mut got_a, us, &mut got_y[ys], &mut got_b, end - start);
                let last = end - 1;
                for k in 0..ports {
                    assert_eq!(got_a[k].to_bits(), want_a[k].to_bits(), "plan={name} sample={last} chunk={chunk}: a[{k}]");
                }
            }
            for s in 0..samples {
                for k in 0..outputs {
                    let i = s * outputs + k;
                    assert_eq!(got_y[i].to_bits(), want_y[i].to_bits(), "plan={name} sample={s} chunk={chunk}: y[{k}]");
                }
            }
        }
    }
}

/// Counts the plans it compiles.
struct Counting(Arc<AtomicU32>);

impl PlanCompiler for Counting {
    fn compile(&self, plan: &LuPlan) -> Option<Arc<dyn CompiledLu>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Compiler.compile(plan)
    }
}

/// Code compiled for one LU serves every LU of the same plan (pattern, ordering and pivot
/// sequence) through the compile facility's `CodeCache`: a new LU takes it at its first factor,
/// with no compile of its own and the interpreted plan's bits, as a block cut again in a shape it
/// had does; an LU whose values pivot it elsewhere finds none.
#[test]
fn an_lu_of_a_compiled_plan_takes_its_code_at_its_first_factor() {
    let mut rng = Lcg(0x6361_6368_6564);
    let n = 27;
    let entries = entries(n, n, &mut rng);
    let (pat, map) = Pattern::from_entries(n, &entries);
    let ord = Arc::new(order(&pat));
    let first_col = ord.q[0];
    let mut vals = vec![0.0; pat.nnz() + 1];
    for (&(row, col), &i) in entries.iter().zip(&map) {
        vals[i as usize] = rng.coefficient(row, col);
    }
    let pat = Arc::new(pat);
    let compiles = Arc::new(AtomicU32::new(0));
    let jit = PlanJit { post: Arc::new(|job| job()), compiler: Arc::new(Counting(compiles.clone())), codes: Arc::default() };
    let lu = |jit: Option<&PlanJit>| {
        let mut lu = SparseLu::<f64>::new(pat.clone(), ord.clone());
        lu.set_jit(jit.cloned());
        lu
    };
    let mut a = lu(Some(&jit));
    a.factor(&vals).expect("the diagonally dominant matrix factors");
    for _ in 0..=JIT_AFTER {
        a.refactor(&vals).expect("it refactors");
        a.adopt();
    }
    a.adopt();
    assert!(a.compiled_stats().is_some(), "the first LU compiled its plan after {JIT_AFTER} refactors");
    assert_eq!((compiles.load(Ordering::Relaxed), jit.codes.len()), (1, 1), "one compile, kept by the facility");

    let mut b = lu(Some(&jit));
    b.factor(&vals).expect("the same matrix factors");
    assert!(b.compiled_stats().is_some() && b.compiles_asked == 0, "a new LU of the same plan runs its code from its first factor, asking no compile");
    let mut c = lu(None);
    c.factor(&vals).expect("the same matrix factors");
    for k in 0..4 {
        for _ in 0..1 + rng.below(n) {
            let e = rng.below(entries.len());
            let (row, col) = entries[e];
            vals[map[e] as usize] = rng.coefficient(row, col);
        }
        assert_eq!(b.refactor(&vals), c.refactor(&vals), "refactor {k}: the cached code and the interpreted plan agree");
        let x: Vec<f64> = (0..n).map(|_| rng.unit() - 0.5).collect();
        let (mut got, mut want) = (x.clone(), x);
        b.solve(&mut got);
        c.solve(&mut want);
        for (col, (g, w)) in got.iter().zip(&want).enumerate() {
            assert_eq!(g.to_bits(), w.to_bits(), "refactor {k} col {col}: the cached code's solution is the interpreted plan's");
        }
    }
    assert_eq!(b.compiled_refactors, 4, "every refactor ran the cached code");

    // the first column's first L entry far over its diagonal moves the first pivot
    let challenger = pat.find(b.plan().expect("factored").l_row[0], first_col).expect("the first L entry is a matrix entry") as usize;
    vals[challenger] = 32768.0;
    let mut d = lu(Some(&jit));
    d.factor(&vals).expect("the challenged matrix factors");
    assert!(d.compiled_stats().is_none(), "another pivot sequence finds no code");
    assert_eq!(compiles.load(Ordering::Relaxed), 1, "and none was compiled");
}

/// The refactor of steps `from..n` as `LuPlan` documents it, the pivot check's maximum folded
/// with `f64::max`: the reference the native code is held to.
fn reference_refactor(p: &LuPlan, from: usize, vals: &[f64], slots: &mut [f64], recip: &mut [f64]) -> Result<(), u32> {
    for (k, col) in p.columns.iter().enumerate().skip(from) {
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

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn refactor_tail_bit_exact_with_full_refactor() {
    let n = 7;
    let mut rng = Lcg(0x7461_696c);
    let entries = entries(n, n, &mut rng);
    let (pat, map) = Pattern::from_entries(n, &entries);
    let rank = [2, 0, 0, 1, 0, 0, 1];
    let ord = min_degree_ranked(&pat, &rank);
    let mut vals = vec![0.0; pat.nnz() + 1];
    for (&(r, c), &s) in entries.iter().zip(&map) {
        vals[s as usize] = rng.coefficient(r, c);
    }
    let mut lu = SparseLu::<f64>::new(Arc::new(pat), Arc::new(ord));
    lu.factor(&vals).unwrap();
    let plan = lu.plan().unwrap();
    let code = Compiler.compile(&plan).unwrap();
    assert_eq!((plan.tail_start, code.tail_start()), (4, 4), "four rank-zero columns qualify");
    let mut slots = vec![0.0; plan.slots as usize];
    let mut recip = vec![0.0; n];
    code.refactor(&vals, &mut slots, &mut recip).unwrap();
    let mut full = lu.clone();
    assert!(lu.compile_now(&Compiler));
    let rhs = [1.0, -0.3, 0.8, 0.0, -0.0, 2.0, -0.6];
    let t = plan.tail_start as usize;
    // Poison a prefix input after factoring it. The standalone tail must use the existing
    // factors and never load that input; accidentally running the full entry fails its pivot.
    let mut probe = vals.clone();
    for (&(_, c), &s) in entries.iter().zip(&map) {
        if c == plan.q[0] { probe[s as usize] = 0.0; }
    }
    code.refactor_tail(&probe, &mut slots, &mut recip).expect("tail leaves prefix inputs unread");
    // Start exactly at the boundary, then strictly after it, then dirty both sides.
    for changed in [&plan.q[t..], &plan.q[n - 1..], &[plan.q[t], plan.q[t - 1]][..]] {
        for (&(r, c), &s) in entries.iter().zip(&map) {
            if changed.contains(&c) {
                vals[s as usize] = rng.coefficient(r, c);
            }
        }
        let mut want_slots = vec![f64::NAN; slots.len()];
        let mut want_recip = vec![f64::NAN; n];
        code.refactor(&vals, &mut want_slots, &mut want_recip).unwrap();
        let before = (lu.columns_skipped, lu.columns_recomputed);
        lu.refactor_dirty(&vals, changed).unwrap();
        let tail_only = changed.iter().all(|&c| rank[c as usize] != 0);
        let skipped = if tail_only { t } else { 0 };
        assert_eq!((lu.columns_skipped - before.0, lu.columns_recomputed - before.1), (skipped as u64, (n - skipped) as u64));
        if tail_only {
            code.refactor_tail(&vals, &mut slots, &mut recip).unwrap();
            assert_eq!(bits(&slots), bits(&want_slots), "all factor slots");
            assert_eq!(bits(&recip), bits(&want_recip), "all reciprocals");
        } else {
            slots = want_slots;
            recip = want_recip;
        }
        full.refactor_all(&vals).unwrap();
        let (mut got, mut want) = (rhs, rhs);
        lu.solve(&mut got);
        full.solve(&mut want);
        assert_eq!(bits(&got), bits(&want), "dirty dispatch vs a full interpreted solve");
    }
    // A singular tail column must report its absolute step and fall back to pivot search.
    for (&(_, c), &s) in entries.iter().zip(&map) {
        if c == plan.q[t] {
            vals[s as usize] = 0.0;
        }
    }
    assert_eq!(code.refactor_tail(&vals, &mut slots, &mut recip), Err(t as u32));
    let singular = Err(Singular { col: plan.q[t] });
    assert_eq!(lu.refactor_dirty(&vals, &[plan.q[t]]), singular);
    assert_eq!(lu.refactor_dirty(&vals, &[]), singular, "failed factors cannot be reused");
}

/// `bits` with every NaN one value: which payload an operation on two NaNs keeps is the
/// instruction's operand order, which IEEE-754 leaves open, and no result reads it.
fn class_bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| if x.is_nan() { f64::NAN.to_bits() } else { x.to_bits() }).collect()
}

/// Every IEEE-754 class a pivot check meets: finite of both signs, both zeros, subnormals,
/// infinities and NaNs of both signs with payloads.
const SPECIAL: [f64; 14] = [
    1.5, -2.0, 4.0e3, -1.0e-3, 0.0, -0.0, 5e-324, -1.0e-310, f64::MAX, f64::INFINITY, f64::NEG_INFINITY, f64::NAN,
    f64::from_bits(0xfff8_0000_0000_0042), f64::from_bits(0x7ff0_0000_0000_0001),
];

/// The pivot check's three-instruction maximum (`|x|`, an ordered greater test, a select) is
/// `f64::max` and the pivot check exactly: with the first step's diagonal and both its L entries
/// drawn from every IEEE-754 class (each combination), and then with every entry drawn at random
/// from those classes and ordinary values, the native refactor returns what the documented one
/// returns and writes the same bits to every slot and reciprocal (any NaN for a NaN once two NaNs
/// meet in the arithmetic, `class_bits`); and it fails at the first step
/// exactly when `|d| > 0`, `|d| >= tol * max` and a finite max do not all hold.
#[test]
fn pivot_max_is_f64_max_on_every_ieee_class() {
    let n = 3;
    let entries: Vec<(u32, u32)> = (0..n as u32).flat_map(|c| (0..n as u32).map(move |r| (r, c))).collect();
    let (pat, map) = Pattern::from_entries(n, &entries);
    let ord = order(&pat);
    let mut base = vec![0.0; pat.nnz() + 1];
    for (&(r, c), &i) in entries.iter().zip(&map) {
        base[i as usize] = if r == c { 8.0 + r as f64 } else { 1.0 + 0.25 * (r + 2 * c) as f64 };
    }
    let mut lu = SparseLu::<f64>::new(Arc::new(pat), Arc::new(ord));
    lu.factor(&base).expect("a diagonally dominant matrix factors");
    let plan = lu.plan().expect("a plan");
    let code = Compiler.compile(&plan).expect("build nodes have native code generation");
    let first = &plan.columns[0];
    assert_eq!(first.updates.len(), 0, "the first step reads its values as loaded");
    assert_eq!(first.lower.len(), 2, "the first step of a dense 3x3 has two L entries");
    // the value index behind the first step's diagonal and each of its L entries
    let value_of = |slot: u32| plan.loads[first.loads.start as usize..first.loads.end as usize].iter().find(|l| l.0 == slot).expect("a loaded slot").1 as usize;
    let at = [value_of(first.diag), value_of(first.lower.start), value_of(first.lower.start + 1)];
    let run = |vals: &[f64], what: &str, bits: fn(&[f64]) -> Vec<u64>| {
        let (mut s0, mut r0) = (vec![0.0; plan.slots as usize], vec![0.0; n]);
        let (mut s1, mut r1) = (s0.clone(), r0.clone());
        let got = code.refactor(vals, &mut s0, &mut r0);
        let want = reference_refactor(&plan, 0, vals, &mut s1, &mut r1);
        assert_eq!(got, want, "{what}: refactor result");
        assert_eq!(bits(&s0), bits(&s1), "{what}: slot bits");
        assert_eq!(bits(&r0), bits(&r1), "{what}: reciprocal bits");
        got
    };
    let mut vals = base.clone();
    let mut failed = 0;
    for &d in &SPECIAL {
        for &l0 in &SPECIAL {
            for &l1 in &SPECIAL {
                vals[at[0]] = d;
                vals[at[1]] = l0;
                vals[at[2]] = l1;
                let what = format!("d={d:e} l={l0:e},{l1:e}");
                let got = run(&vals, &what, bits);
                // the loads add +0: -0 loads as +0
                let (d, m) = (0.0 + d, [l0, l1].iter().fold((0.0 + d).abs(), |m, l| m.max((0.0 + l).abs())));
                let ok = d.abs() > 0.0 && d.abs() >= plan.pivot_tol * m && m.is_finite();
                assert_eq!(got == Err(0), !ok, "{what}: the first step's pivot check");
                failed += usize::from(!ok);
            }
        }
    }
    assert!(failed > 0 && failed < SPECIAL.len().pow(3), "both outcomes of the check: {failed} failed");
    let mut rng = Lcg(0x6d61_786e_616e);
    for round in 0..2000 {
        for (&(r, c), &i) in entries.iter().zip(&map) {
            vals[i as usize] = if rng.below(3) == 0 { SPECIAL[rng.below(SPECIAL.len())] } else { rng.coefficient(r, c) };
        }
        let _ = run(&vals, &format!("round {round}"), class_bits);
    }
}
