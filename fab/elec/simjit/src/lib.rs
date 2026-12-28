//! Standalone native refactor and solve for a fixed sparse LU pivot sequence.

mod wave;
pub use wave::WaveCompiler;

use fab_elec_sim::sparse::compiled::{CompileStats, CompiledLu, LuPlan, PlanCompiler};
use relax_backend::rir::{Cls, Cond, FOp, FUn, Func, IOp, Inst, Mem, Reloc, Term, VReg, U64};
use relax_backend::standalone::{self, Alloc, Emitted, Passes};
use relax_session::Options;
use std::ops::Range;
use std::ptr;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// Compiles a sparse LU plan for the native host.
pub struct Compiler;

fn options() -> &'static Options {
    static OPTIONS: OnceLock<Options> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut o = Options::from_env();
        o.ra_quick_coalesce = cfg!(target_arch = "aarch64");
        o.nan_exact = true;
        #[cfg(target_arch = "x86_64")]
        {
            o.cpu = relax_backend::x64::detect_cpu(&o);
        }
        o
    })
}

impl PlanCompiler for Compiler {
    fn compile(&self, plan: &LuPlan) -> Option<Arc<dyn CompiledLu>> {
        if !cfg!(any(target_arch = "aarch64", target_arch = "x86_64")) || options().no_codegen {
            return None;
        }
        let ops = u32::try_from(plan.ops()).ok()?;
        let start = Instant::now();
        let resolve = |r| match r {
            Reloc::Value(v) => Some(v),
            _ => None,
        };
        let compile = |tail_only| standalone::compile(options(), &mut build(plan, tail_only)?, Passes::Blocks, Alloc::Quick, &resolve);
        let emitted = compile(false)?;
        let tail = if plan.tail_start > 0 && plan.tail_start < plan.n { Some(compile(true)?) } else { None };
        let stats = CompileStats {
            compile_ns: u64::try_from(start.elapsed().as_nanos()).ok()?,
            code_bytes: emitted.text_len.checked_add(tail.as_ref().map_or(0, |t| t.text_len))?,
            ops,
        };
        Some(Arc::new(NativeLu {
            emitted,
            tail_start: if tail.is_some() { plan.tail_start } else { 0 },
            tail,
            n: plan.n as usize,
            slots: plan.slots as usize,
            vals: plan.vals as usize,
            stats,
        }))
    }
}

struct NativeLu {
    emitted: Emitted,
    tail: Option<Emitted>,
    tail_start: u32,
    n: usize,
    slots: usize,
    vals: usize,
    stats: CompileStats,
}

type Entry = relax_backend::host_fn_ptr!(fn(u64, *const f64, *mut f64, *mut f64, *mut f64, *mut f64) -> u64);

impl NativeLu {
    fn entry(code: &Emitted) -> Entry {
        // SAFETY: build declares six integer-class parameters and one integer-class result.
        // The mapping uses the standalone host ABI and its owner keeps it throughout the call.
        unsafe { std::mem::transmute(code.code.ptr()) }
    }
    fn run_refactor(&self, code: &Emitted, vals: &[f64], slots: &mut [f64], recip: &mut [f64]) -> Result<(), u32> {
        assert!(vals.len() >= self.vals);
        assert_eq!(slots.len(), self.slots);
        assert_eq!(recip.len(), self.n);
        // SAFETY: every emitted offset fits its checked slice. Op 0 reads vals, writes
        // only through the two exclusive slices, and never accesses the solve arguments.
        let status = unsafe {
            Self::entry(code)(0, vals.as_ptr(), slots.as_mut_ptr(), recip.as_mut_ptr(), ptr::null_mut(), ptr::null_mut())
        };
        match status {
            u64::MAX => Ok(()),
            k => Err(k as u32),
        }
    }
}

impl CompiledLu for NativeLu {
    fn refactor(&self, vals: &[f64], slots: &mut [f64], recip: &mut [f64]) -> Result<(), u32> {
        self.run_refactor(&self.emitted, vals, slots, recip)
    }

    fn refactor_tail(&self, vals: &[f64], slots: &mut [f64], recip: &mut [f64]) -> Result<(), u32> {
        self.run_refactor(self.tail.as_ref().unwrap_or(&self.emitted), vals, slots, recip)
    }

    fn tail_start(&self) -> u32 { self.tail_start }

    fn solve(&self, slots: &[f64], recip: &[f64], b: &mut [f64], w: &mut [f64]) {
        assert_eq!(slots.len(), self.slots);
        assert_eq!(recip.len(), self.n);
        assert_eq!(b.len(), self.n);
        assert_eq!(w.len(), self.n);
        // SAFETY: op 1 ignores vals and only reads slots and recip. Its stores target
        // the exclusive b and w slices, with every offset checked at compile time.
        unsafe {
            Self::entry(&self.emitted)(
                1, ptr::null(), slots.as_ptr().cast_mut(), recip.as_ptr().cast_mut(), b.as_mut_ptr(), w.as_mut_ptr(),
            );
        }
    }

    fn stats(&self) -> CompileStats {
        self.stats
    }
}

#[derive(Clone, Copy)]
struct Array {
    base: VReg,
    len: u32,
}

impl Array {
    fn offset(self, index: u32) -> Option<i32> {
        if index >= self.len {
            return None;
        }
        i32::try_from(u64::from(index) * 8).ok()
    }
}

fn build(plan: &LuPlan, tail_only: bool) -> Option<Func> {
    let n = plan.n as usize;
    let ptr_len = n.checked_add(1)?;
    if plan.columns.len() != n
        || plan.piv.len() != n
        || plan.q.len() != n
        || plan.l_ptr.len() != ptr_len
        || plan.u_ptr.len() != ptr_len
        || plan.u_off.len() != n
        || plan.starts.first() != Some(&0)
        || plan.starts.last() != Some(&plan.n)
        || plan.starts.windows(2).any(|p| p[0] > p[1])
    {
        return None;
    }

    let name = if tail_only { "refactor_tail" } else { "sparse_lu" };
    let mut f = Func::new(name.into(), 0);
    let [op, vals, slots, recip, b, w] = std::array::from_fn(|_| f.vreg(Cls::I));
    f.params.extend([op, vals, slots, recip, b, w].into_iter().map(relax_backend::rir::Param::from));
    f.push_ret(Cls::I);
    let entry = f.block();
    let vals = Array { base: vals, len: plan.vals };
    let slots = Array { base: slots, len: plan.slots };
    let recip = Array { base: recip, len: plan.n };
    let mut ir = Builder { f, cur: entry };
    if tail_only {
        ir.refactor(plan, plan.tail_start, vals, slots, recip)?;
    } else {
        let refactor = ir.f.block();
        let solve = ir.f.block();
        ir.term(Term::Branch(op, solve, refactor));
        ir.cur = refactor;
        ir.refactor(plan, 0, vals, slots, recip)?;
        ir.cur = solve;
        ir.solve(plan, slots, recip, Array { base: b, len: plan.n }, Array { base: w, len: plan.n })?;
    }
    Some(ir.f)
}

#[derive(Clone, Copy)]
struct PivotConstants {
    zero: VReg,
    one: VReg,
    tol: VReg,
    infinity: VReg,
}

struct Builder {
    f: Func,
    cur: u32,
}

impl Builder {
    fn emit(&mut self, inst: Inst) {
        let block = &mut self.f.blocks[self.cur as usize];
        block.insts.push(inst);
        block.pos.push(0);
    }

    fn value(&mut self, class: Cls, inst: impl FnOnce(VReg) -> Inst) -> VReg {
        let dst = self.f.vreg(class);
        self.emit(inst(dst));
        dst
    }

    fn term(&mut self, term: Term) {
        self.f.blocks[self.cur as usize].term = term;
    }

    fn ret(&mut self, result: i64) {
        let v = self.value(Cls::I, |d| Inst::Iconst(d, result));
        self.term(Term::Ret1(v));
    }

    fn float(&mut self, x: f64) -> VReg {
        self.value(Cls::F64, |d| Inst::Fconst(d, x.to_bits(), true))
    }

    fn bin(&mut self, op: FOp, a: VReg, b: VReg) -> VReg {
        self.value(Cls::F64, |d| Inst::FBin(op, true, d, a, b))
    }

    fn abs(&mut self, a: VReg) -> VReg {
        self.value(Cls::F64, |d| Inst::FUnary(FUn::Abs, true, d, a))
    }

    fn cmp(&mut self, cond: Cond, a: VReg, b: VReg) -> VReg {
        self.value(Cls::I, |d| Inst::FCmp(cond, true, d, a, b))
    }

    fn load(&mut self, array: Array, i: u32) -> Option<VReg> {
        let offset = array.offset(i)?;
        Some(self.value(Cls::F64, |d| Inst::Load(Mem::F64, d, array.base, offset)))
    }

    fn store(&mut self, array: Array, i: u32, v: VReg) -> Option<()> {
        self.emit(Inst::Store(Mem::F64, array.base, array.offset(i)?, v));
        Some(())
    }

    fn sub_product(&mut self, dst: Array, i: u32, left: VReg, right: VReg) -> Option<()> {
        let old = self.load(dst, i)?;
        let product = self.bin(FOp::Mul, left, right);
        let new = self.bin(FOp::Sub, old, product);
        self.store(dst, i, new)
    }

    fn refactor(&mut self, p: &LuPlan, first: u32, vals: Array, slots: Array, recip: Array) -> Option<()> {
        let constants = PivotConstants { zero: self.float(0.0), one: self.float(1.0), tol: self.float(p.pivot_tol), infinity: self.float(f64::INFINITY) };
        for k in first..p.n {
            self.emit_column(p, k, vals, slots, recip, constants)?;
        }
        self.ret(-1);
        Some(())
    }

    fn emit_column(&mut self, p: &LuPlan, k: u32, vals: Array, slots: Array, recip: Array, constants: PivotConstants) -> Option<()> {
        let PivotConstants { zero, one, tol, infinity } = constants;
        let col = &p.columns[k as usize];
        for &(slot, value) in p.loads.get(col.loads.start as usize..col.loads.end as usize)? {
            let v = if value == 0 {
                zero
            } else {
                let input = self.load(vals, value)?;
                self.bin(FOp::Add, zero, input)
            };
            self.store(slots, slot, v)?;
        }
        for (u_slot, subs) in p.updates.get(col.updates.start as usize..col.updates.end as usize)? {
            let u = self.load(slots, *u_slot)?;
            for &(dst, l_slot) in p.subs.get(subs.start as usize..subs.end as usize)? {
                let l = self.load(slots, l_slot)?;
                self.sub_product(slots, dst, l, u)?;
            }
        }
        let diag = self.load(slots, col.diag)?;
        let magnitude = self.abs(diag);
        let mut max = magnitude;
        for i in col.lower.clone() {
            let l = self.load(slots, i)?;
            let x = self.abs(l);
            // max and x are magnitudes, max starting at |d|. For a d that is not NaN, max
            // never is (only an x ordered above it replaces it), so the ordered greater test
            // is `f64::max`: a NaN x keeps max, and equal magnitudes have equal bits. For a
            // NaN d the pivot check fails on `|d| > 0` whatever max holds.
            let greater = self.cmp(Cond::Gt, x, max);
            max = self.value(Cls::F64, |d| Inst::Sel(d, greater, x, max));
        }
        let positive = self.cmp(Cond::Gt, magnitude, zero);
        let threshold = self.bin(FOp::Mul, tol, max);
        let large = self.cmp(Cond::Ge, magnitude, threshold);
        // A maximum of absolute values is finite exactly when it is ordered below +inf.
        let finite = self.cmp(Cond::Lt, max, infinity);
        let usable = self.value(Cls::I, |d| Inst::IBin(IOp::And, U64, d, positive, large));
        let ok = self.value(Cls::I, |d| Inst::IBin(IOp::And, U64, d, usable, finite));
        let next = self.f.block();
        let failed = self.f.block();
        self.term(Term::Branch(ok, next, failed));
        self.cur = failed;
        self.ret(i64::from(k));
        self.cur = next;

        let inv = self.bin(FOp::Div, one, diag);
        self.store(recip, k, inv)?;
        for i in col.lower.clone() {
            let l = self.load(slots, i)?;
            let scaled = self.bin(FOp::Mul, l, inv);
            self.store(slots, i, scaled)?;
        }
        Some(())
    }

    fn nonzero_updates(
        &mut self,
        value: VReg,
        zero: VReg,
        range: Range<u32>,
        mut update: impl FnMut(&mut Self, u32) -> Option<()>,
    ) -> Option<()> {
        if !range.is_empty() {
            let is_zero = self.cmp(Cond::Eq, value, zero);
            let body = self.f.block();
            let next = self.f.block();
            self.term(Term::Branch(is_zero, next, body));
            self.cur = body;
            for i in range {
                update(self, i)?;
            }
            self.term(Term::Jump(next));
            self.cur = next;
        }
        Some(())
    }

    fn solve(&mut self, p: &LuPlan, slots: Array, recip: Array, b: Array, w: Array) -> Option<()> {
        let zero = self.float(0.0);
        for bounds in p.starts.windows(2).rev() {
            let steps = bounds[0] as usize..bounds[1] as usize;
            for k in steps.clone() {
                let y = self.load(b, p.piv[k])?;
                self.nonzero_updates(y, zero, p.l_ptr[k]..p.l_ptr[k + 1], |ir, i| {
                    let l = ir.load(slots, p.lower_base.checked_add(i)?)?;
                    ir.sub_product(b, *p.l_row.get(i as usize)?, l, y)
                })?;
            }
            for k in steps.clone() {
                let y = self.load(b, p.piv[k])?;
                self.store(w, k as u32, y)?;
            }
            for k in steps.clone().rev() {
                let y = self.load(w, k as u32)?;
                let inv = self.load(recip, k as u32)?;
                let x = self.bin(FOp::Mul, y, inv);
                self.store(w, k as u32, x)?;
                self.nonzero_updates(x, zero, p.u_ptr[k]..p.u_off[k], |ir, i| {
                    let u = ir.load(slots, i)?;
                    ir.sub_product(w, *p.u_step.get(i as usize)?, u, x)
                })?;
            }
            for k in steps {
                let x = self.load(w, k as u32)?;
                self.nonzero_updates(x, zero, p.u_off[k]..p.u_ptr[k + 1], |ir, i| {
                    let u = ir.load(slots, i)?;
                    let step = *p.u_step.get(i as usize)?;
                    ir.sub_product(b, *p.piv.get(step as usize)?, u, x)
                })?;
            }
        }
        for (k, &col) in (0..p.n).zip(&p.q) {
            let x = self.load(w, k)?;
            self.store(b, col, x)?;
        }
        self.ret(0);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_elec_sim::sparse::{compiled::CodeCache, lu::SparseLu, order::min_degree_ranked, pattern::Pattern};

    #[test]
    fn identical_pivots_with_different_tails_get_distinct_cached_code() {
        let (pat, _) = Pattern::from_entries(5, &[(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
        let pat = Arc::new(pat);
        let vals = [0.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let plan = |rank: &[u8]| {
            let mut lu = SparseLu::new(pat.clone(), Arc::new(min_degree_ranked(&pat, rank)));
            lu.factor(&vals).unwrap();
            Arc::new(lu.plan().unwrap())
        };
        let tail = plan(&[0, 0, 0, 0, 1]);
        let full = plan(&[]);
        assert_eq!((&full.q, &full.piv), (&tail.q, &tail.piv));
        let cache = CodeCache::default();
        cache.put(tail.clone(), Compiler.compile(&tail).unwrap());
        assert!(cache.get(&full).is_none(), "full-only plan cannot adopt tail code");
        cache.put(full.clone(), Compiler.compile(&full).unwrap());
        assert_eq!(cache.get(&tail).unwrap().tail_start(), 4);
        let code = cache.get(&full).unwrap();
        assert_eq!(code.tail_start(), 0);
        let mut singular = vals;
        singular[1] = 0.0;
        assert_eq!(code.refactor_tail(&singular, &mut [0.0; 5], &mut [0.0; 5]), Err(0), "full-only entry checks the first pivot");
    }
}
