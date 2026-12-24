//! Compiled plots: machine code on the desktop, generated wasm in the browser.
//!
//! [`MathsKernelRunner`] runs the core's kernels on whatever engine this host has and [`stats`] tells which one it was.
//! [`registry`] is the core's function table with plots that sample through kernels: the numbers a document defines
//! (its sliders above all) enter a kernel as parameters, so moving them compiles nothing.

use makepad_maths_core::error::{MathsError, Result};
use makepad_maths_core::exec::{eval_batch_f64, BackendKind, Buffer, CompiledExpr, Compiler, KernelRunner};
use makepad_maths_core::expr::numeric::{to_real, NumOp, F1, F2};
use makepad_maths_core::expr::Attributes;
use makepad_maths_core::graphics::{
    Bounds, Color, ColorMap, CurveRun, Directive, Graphic, Graphic2D, Graphic3D, Mesh3D, Node2, Node3, Point2, Point3, Raster, Seg, Size,
};
use makepad_maths_core::syntax::names;
use makepad_maths_core::{Env, Expr, Registry, SymId};
use makepad_script_compute::kernel::{Engine, KernelRef};
use makepad_script_compute_sched::kernel::KernelExt;
use makepad_widgets::makepad_platform::monotonic_seconds;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

/// What ran the last kernels and how long it took. Every number is measured where it happens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub engine: Option<Engine>,
    pub compiled: u64,
    /// Of the kernel compiled last.
    pub compile_ms: f64,
    /// The first call of the kernel compiled last, which in a browser's worker links it.
    pub link_ms: f64,
    /// All kernel runs so far.
    pub eval_ms: f64,
    pub samples: u64,
}

impl Stats {
    pub fn engine_name(&self) -> &'static str {
        match self.engine {
            Some(Engine::Native) => "Native JIT",
            Some(Engine::WasmHost) => "Wasm JIT",
            Some(Engine::WasmWorker) => "Wasm Worker JIT",
            Some(Engine::Interpreter) => "Interpreter",
            None => "Idle",
        }
    }
}

#[derive(Default)]
struct Cells {
    engine: AtomicU8,
    compile_ns: AtomicU64,
    link_ns: AtomicU64,
    eval_ns: AtomicU64,
    samples: AtomicU64,
}

static CELLS: LazyLock<Cells> = LazyLock::new(Cells::default);
static COMPILER: LazyLock<Compiler> = LazyLock::new(|| Compiler::new(Arc::new(MathsKernelRunner)));

pub fn stats() -> Stats {
    let ms = |ns: &AtomicU64| ns.load(Relaxed) as f64 * 1e-6;
    Stats {
        engine: match CELLS.engine.load(Relaxed) {
            1 => Some(Engine::Native),
            2 => Some(Engine::WasmHost),
            3 => Some(Engine::WasmWorker),
            4 => Some(Engine::Interpreter),
            _ => None,
        },
        compiled: COMPILER.compile_count(),
        compile_ms: ms(&CELLS.compile_ns),
        link_ms: ms(&CELLS.link_ns),
        eval_ms: ms(&CELLS.eval_ns),
        samples: CELLS.samples.load(Relaxed),
    }
}

fn nanos_since(start: f64) -> u64 {
    ((monotonic_seconds() - start).max(0.0) * 1e9) as u64
}

/// Runs kernels as machine code, as linked wasm, or in the interpreter where the host has neither.
pub struct MathsKernelRunner;

impl KernelRunner for MathsKernelRunner {
    fn kind(&self) -> BackendKind {
        if cfg!(target_arch = "wasm32") {
            BackendKind::Wasm
        } else if cfg!(any(target_arch = "aarch64", target_arch = "x86_64")) {
            BackendKind::Native
        } else {
            BackendKind::Interpreter
        }
    }

    fn run(&self, kernel: &KernelRef, _ctx: &mut [u32], buffers: &mut [Buffer], n: usize) -> Result<()> {
        let before = kernel.engine_runs();
        let names: Vec<String> = kernel.buffer_views().map(|b| b.name.to_string()).collect();
        let failed = |e: &dyn std::fmt::Display| MathsError::NoAnswer(format!("the kernel did not run: {e}"));
        let mut call = kernel.call();
        // The call owns the control word, buffer 0.
        for (name, buffer) in names.iter().zip(buffers.iter_mut()).skip(1) {
            let bound = if buffer.writable { call.output_u32(name, &mut buffer.words) } else { call.input_u32(name, &buffer.words) };
            bound.map_err(|e| failed(&e))?;
        }
        call.run(n).map_err(|e| failed(&e))?;
        drop(call);
        let engine = match kernel.engine_runs().since(&before).engine() {
            Some(Engine::Native) => 1,
            Some(Engine::WasmHost) => 2,
            Some(Engine::WasmWorker) => 3,
            Some(Engine::Interpreter) => 4,
            None => return Ok(()),
        };
        // The one sample of a first call draws nothing, and on a browser's page it comes before the link.
        if n > 1 {
            CELLS.engine.store(engine, Relaxed);
        }
        Ok(())
    }
}

/// Compiles through the app's one compiler and times it.
fn compile(exprs: &[Expr], variables: &[SymId], params: &[SymId]) -> Result<CompiledExpr> {
    let before = COMPILER.compile_count();
    let start = monotonic_seconds();
    let f = COMPILER.compile(exprs, variables, params)?;
    if COMPILER.compile_count() != before {
        CELLS.compile_ns.store(nanos_since(start), Relaxed);
        let start = monotonic_seconds();
        let one = [0.0];
        let mut out = vec![[0.0]; f.outputs()];
        eval_batch_f64(&f, &vec![&one[..]; variables.len()], &vec![0.0; params.len()], &mut out.iter_mut().map(|o| &mut o[..]).collect::<Vec<_>>())?;
        CELLS.link_ns.store(nanos_since(start), Relaxed);
    }
    Ok(f)
}

fn evaluate(f: &CompiledExpr, inputs: &[&[f64]], params: &[f64]) -> Result<Vec<Vec<f64>>> {
    let n = inputs.first().map_or(0, |i| i.len());
    let mut out = vec![vec![0.0; n]; f.outputs()];
    let start = monotonic_seconds();
    eval_batch_f64(f, inputs, params, &mut out.iter_mut().map(|o| &mut o[..]).collect::<Vec<_>>())?;
    CELLS.eval_ns.fetch_add(nanos_since(start), Relaxed);
    CELLS.samples.fetch_add((n * f.outputs()) as u64, Relaxed);
    Ok(out)
}

/// An expression ready to sample, with the document's numbers as its parameters.
struct Sampler {
    f: CompiledExpr,
    params: Vec<f64>,
}

/// The document's numbers that an expression depends on: sliders, and points as lists.
#[derive(Default)]
struct Numbers {
    seen: Vec<SymId>,
    /// Each name with what stands for it in a kernel: itself, or a list of a name per coordinate.
    names: Vec<(SymId, Option<Expr>)>,
    params: Vec<SymId>,
    values: Vec<f64>,
}

impl Numbers {
    /// An environment in which `e` keeps the document's numbers as names, with those numbers. `own` are its variables.
    fn free(env: &Env, e: &Expr, own: &[SymId]) -> (Env, Numbers) {
        let mut n = Numbers { seen: own.to_vec(), ..Default::default() };
        n.find(env, e);
        let mut free = env.clone();
        own.iter().for_each(|x| free.clear(*x));
        for (name, stand_in) in &n.names {
            match stand_in {
                None => free.clear(*name),
                Some(list) => free.define(*name, list.clone()),
            }
        }
        (free, n)
    }

    fn find(&mut self, env: &Env, e: &Expr) {
        if let Expr::Sym(s) = e {
            if self.seen.contains(s) {
                return;
            }
            self.seen.push(*s);
            if let Some(value) = env.definition(*s) {
                self.add(*s, value);
            }
            return;
        }
        if let Expr::Call(head, _) = e {
            self.find(env, head);
        }
        e.any_child(&mut |c| {
            self.find(env, c);
            false
        });
    }

    fn add(&mut self, name: SymId, value: &Expr) {
        if let Some(x) = to_real(value) {
            self.names.push((name, None));
            self.params.push(name);
            self.values.push(x);
            return;
        }
        // A point, not data: those stay what they are.
        let Some(items) = value.items().filter(|i| i.len() <= 4) else { return };
        let Some(numbers) = items.iter().map(to_real).collect::<Option<Vec<_>>>() else { return };
        let parts: Vec<SymId> = (1..=numbers.len()).map(|i| SymId::new(&format!("{}${i}", name.name()))).collect();
        self.names.push((name, Some(Expr::list(parts.iter().map(|p| Expr::Sym(*p)).collect::<Vec<_>>()))));
        self.params.extend(parts);
        self.values.extend(numbers);
    }
}

impl Sampler {
    /// `e` as a kernel over `variables`; `None` if it has no kernel, so another method has to do.
    fn new(env: &mut Env, e: &Expr, variables: &[SymId]) -> Result<Option<Sampler>> {
        let (mut free, numbers) = Numbers::free(env, e, variables);
        let symbolic = free.evaluate(e)?;
        if let Some(f) = Self::kernel(&symbolic, variables, &numbers.params) {
            return Ok(Some(Sampler { f, params: numbers.values }));
        }
        // A number may shape the expression (the length of a sum): then it is part of the kernel.
        let mut env = env.clone();
        variables.iter().for_each(|x| env.clear(*x));
        let settled = env.evaluate(e)?;
        Ok(Self::kernel(&settled, variables, &[]).map(|f| Sampler { f, params: Vec::new() }))
    }

    fn kernel(e: &Expr, variables: &[SymId], params: &[SymId]) -> Option<CompiledExpr> {
        let parts = e.items().map_or_else(|| vec![e.clone()], |i| i.into_owned());
        compile(&parts, variables, params).ok().filter(CompiledExpr::is_kernel)
    }

    fn at(&self, inputs: &[&[f64]]) -> Result<Vec<Vec<f64>>> {
        evaluate(&self.f, inputs, &self.params)
    }

    /// Whether no operation can break the curve where it has values, so evenly spaced samples tell all of it.
    fn is_smooth(&self) -> bool {
        self.f.program().ops.iter().all(|op| match op {
            NumOp::F1(f, _) => {
                use F1::*;
                matches!(f, Neg | Sqrt | Cbrt | Exp | Sin | Cos | Atan | Sinh | Cosh | Tanh | Abs)
            }
            NumOp::F2(f, _, b) => match f {
                F2::Add | F2::Sub | F2::Mul | F2::Hypot | F2::Min | F2::Max => true,
                F2::Div => matches!(self.f.program().ops[*b as usize], NumOp::Const { .. }),
                _ => false,
            },
            NumOp::PowInt(_, n) => *n >= 0,
            NumOp::Input(_) | NumOp::Const { .. } => true,
            _ => false,
        })
    }
}

/// `[x, from, to]` of a plot, with the ends evaluated.
fn range_of(env: &mut Env, spec: &Expr) -> Option<(SymId, f64, f64)> {
    let [Expr::Sym(x), from, to] = spec.args_of("List")? else { return None };
    let mut end = |e: &Expr| env.evaluate(e).ok().as_ref().and_then(to_real);
    let (from, to) = (end(from)?, end(to)?);
    (from < to && (to - from).is_finite()).then_some((*x, from, to))
}

/// The options of a plot, evaluated; `None` where one is no option.
fn options_of(env: &mut Env, args: &[Expr]) -> Option<Vec<(&'static str, Expr)>> {
    let option = |a: &Expr| match a.as_call() {
        Some(("Rule", [Expr::Sym(name), value])) => Some((name.name(), env.evaluate(value).ok()?)),
        _ => None,
    };
    args.iter().map(option).collect()
}

/// `count + 1` numbers from `from` to `to`.
fn steps(from: f64, to: f64, count: usize) -> Vec<f64> {
    (0..=count).map(|i| if i == count { to } else { from + (to - from) * i as f64 / count as f64 }).collect()
}

fn finite_range(values: impl Iterator<Item = f64>) -> Option<[f64; 2]> {
    let mut b = Bounds::<1>::EMPTY;
    values.for_each(|v| b.add([v]));
    b.range(0)
}

type Plot = fn(&mut Env, &[Expr]) -> Result<Option<Graphic>>;

const PLOTS: &[(&str, &str, Plot)] = &[
    ("Plot", "plot(|x| f, a..b), plot(|x| [f, g, ...], a..b, options): curves over x", plot),
    ("DensityPlot", "density_plot(|x, y| f, a..b, c..d, options): a field as colours", density_plot),
    ("ComplexPlot", "complex_plot(|z| f, corner..corner, options), or a number r for the square around 0: a complex function by its phase and size", complex_plot),
    ("VectorPlot", "vector_plot(|x, y| [u, v], a..b, c..d, options): a field of arrows", vector_plot),
    ("Plot3D", "plot_3d(|x, y| f, a..b, c..d, options): a surface over the plane", plot_3d),
    ("ComplexPlot3D", "complex_plot_3d(|z| f, corner..corner, options): the size as height, the phase as colour", complex_plot_3d),
    ("ParametricPlot3D", "parametric_plot_3d(|u, v| [x, y, z], a..b, c..d, options): a surface in space", parametric_plot_3d),
];

/// The core's functions, with plots that run compiled kernels. What a kernel cannot do goes to the core's own plot of that
/// name, where it has one.
pub fn registry() -> Arc<Registry> {
    static REGISTRY: LazyLock<Arc<Registry>> = LazyLock::new(|| {
        let mut r = (*Registry::standard()).clone();
        for (name, help, _) in PLOTS {
            r.with(name, Attributes::HOLD_ALL, help, |_, _| Ok(None));
        }
        macro_rules! run {
            ($($i:literal)*) => { $(r.with(PLOTS[$i].0, Attributes::HOLD_ALL, PLOTS[$i].1, |env, args| compiled(env, $i, args));)* };
        }
        run!(0 1 2 3 4 5 6);
        Arc::new(r)
    });
    REGISTRY.clone()
}

fn compiled(env: &mut Env, which: usize, args: &[Expr]) -> Result<Option<Expr>> {
    let (name, _, plot) = PLOTS[which];
    match plot(env, args) {
        Ok(Some(g)) => return Ok(Some(g.into())),
        Err(e) if e.is_stop() => return Err(e),
        // The core says better what is wrong, or can do more.
        _ => {}
    }
    match Registry::standard().get(SymId::new(name)).and_then(|b| b.run) {
        Some(run) => run(env, args),
        None => {
            env.note(format!("{name} needs a real function of its variables, with a value for every other name", name = names::of_head(name)));
            Ok(None)
        }
    }
}

fn styles_of(value: &Expr) -> Option<Vec<Node2>> {
    let each = value.items().map_or_else(|| vec![value.clone()], |i| i.into_owned());
    let style = |e: &Expr| match Graphic::from_expr(&Expr::call("Graphics", [Expr::list([e.clone()])])) {
        Ok(Graphic::D2(g)) => g.nodes.into_iter().next(),
        _ => None,
    };
    each.iter().map(style).collect()
}

fn plot(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, spec, rest @ ..] = args else { return Ok(None) };
    let (Some((x, lo, hi)), Some(options)) = (range_of(env, spec), options_of(env, rest)) else { return Ok(None) };
    let Some(f) = Sampler::new(env, body, &[x])? else { return Ok(None) };
    if !f.is_smooth() {
        return Ok(None);
    }
    let mut g = Graphic2D::default();
    g.frame.axes = true;
    g.frame.aspect = makepad_maths_core::graphics::Aspect::Ratio(0.618);
    let mut styles = Vec::new();
    for (name, value) in &options {
        match *name {
            "PlotStyle" => styles = match styles_of(value) {
                Some(s) => s,
                None => return Ok(None),
            },
            "PlotLegends" if value.items().is_none() => return Ok(None),
            _ if g.frame.set(name, value)? => {}
            _ => return Ok(None),
        }
    }
    // Four samples for every point of a wide figure.
    let xs = steps(lo, hi, 4096);
    let curves = f.at(&[&xs])?;
    if curves.iter().flatten().any(|y| !y.is_finite()) {
        return Ok(None);
    }
    let range = finite_range(curves.iter().flatten().copied()).unwrap_or([0.0, 1.0]);
    // As close as the eye sees in the part that shows, however far a curve runs beyond it.
    let shown = g.frame.y.range.unwrap_or(range);
    let slack = 2e-4 * (shown[1] - shown[0]);
    for (i, ys) in curves.iter().enumerate() {
        let mut curve = vec![Node2::Style(Directive::Color(Color::of_series(i))), Node2::Style(Directive::Thickness(Size::Points(2.0)))];
        match styles.get(i % styles.len().max(1)) {
            Some(Node2::Group(inner)) => curve.extend(inner.iter().cloned()),
            Some(node) => curve.push(node.clone()),
            None => {}
        }
        let points: Vec<Point2> = xs.iter().zip(ys).map(|(x, y)| [*x, *y]).collect();
        curve.push(Node2::Curve(CurveRun { segs: vec![Seg { points: straightened(points, slack) }], gaps: Vec::new() }));
        g.nodes.push(Node2::Group(curve));
    }
    let pad = 0.06 * (range[1] - range[0]).max(1e-9);
    g.frame.x.range = g.frame.x.range.or(Some([lo, hi]));
    g.frame.y.range = g.frame.y.range.or(Some([range[0] - pad, range[1] + pad]));
    Ok(Some(Graphic::D2(g)))
}

/// Leaves out the samples a straight line passes within `slack` of.
fn straightened(points: Vec<Point2>, slack: f64) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len() / 4);
    // The slopes from the last kept point that pass every sample since.
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut before = None;
    for p in points {
        let Some(&from) = out.last() else {
            out.push(p);
            continue;
        };
        let slope = |y: f64, from: Point2| (y - from[1]) / (p[0] - from[0]);
        if slope(p[1], from) < low || slope(p[1], from) > high {
            let from = before.unwrap_or(from);
            out.push(from);
            (low, high) = (slope(p[1] - slack, from), slope(p[1] + slack, from));
        } else {
            low = low.max(slope(p[1] - slack, from));
            high = high.min(slope(p[1] + slack, from));
        }
        before = Some(p);
    }
    out.extend(before);
    out
}

/// A grid of samples: how many along each side, from the option or `usual`.
fn plot_points(value: &Expr) -> Option<[usize; 2]> {
    let n = |e: &Expr| to_real(e).filter(|n| (2.0..=4096.0).contains(n)).map(|n| n as usize);
    match value.items().as_deref() {
        Some([a, b]) => Some([n(a)?, n(b)?]),
        Some(_) => None,
        None => n(value).map(|n| [n, n]),
    }
}

/// Every pair of `xs` and `ys`, along x first.
fn pairs(xs: &[f64], ys: &[f64]) -> (Vec<f64>, Vec<f64>) {
    ys.iter().flat_map(|y| xs.iter().map(|x| (*x, *y))).unzip()
}

/// The middles of `n` equal cells.
fn middles(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    (0..n).map(|i| lo + (hi - lo) * (i as f64 + 0.5) / n as f64).collect()
}

fn density_plot(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, x, y, rest @ ..] = args else { return Ok(None) };
    let (Some((x, x0, x1)), Some((y, y0, y1)), Some(options)) = (range_of(env, x), range_of(env, y), options_of(env, rest)) else { return Ok(None) };
    let mut g = Graphic2D::default();
    g.frame.frame = true;
    let (mut colors, mut points, mut range) = (ColorMap::Viridis, [360, 360], None);
    for (name, value) in &options {
        match *name {
            "ColorFunction" => match ColorMap::from_expr(value) {
                Some(map) => colors = map,
                None => return Ok(None),
            },
            "PlotPoints" => match plot_points(value) {
                Some(n) => points = n,
                None => return Ok(None),
            },
            "PlotRange" => match value.items().map(|i| i.iter().map(to_real).collect::<Option<Vec<_>>>()) {
                Some(Some(r)) if r.len() == 2 && r[0] < r[1] => range = Some([r[0], r[1]]),
                _ => return Ok(None),
            },
            _ if g.frame.set(name, value)? => {}
            _ => return Ok(None),
        }
    }
    let Some(f) = Sampler::new(env, body, &[x, y])? else { return Ok(None) };
    let (px, py) = pairs(&middles(x0, x1, points[0]), &middles(y0, y1, points[1]));
    let values = f.at(&[&px, &py])?.swap_remove(0);
    let range = range.or_else(|| finite_range(values.iter().copied())).unwrap_or([0.0, 1.0]);
    g.nodes.push(Node2::Raster(Raster { columns: points[0], values: values.into(), min: [x0, y0], max: [x1, y1], range, colors }));
    g.frame.x.range = Some([x0, x1]);
    g.frame.y.range = Some([y0, y1]);
    Ok(Some(Graphic::D2(g)))
}

/// The real and the imaginary part of `e`, whose names stand for real numbers except `z = x + i y`.
fn parts(e: &Expr, z: SymId, x: &Expr, y: &Expr) -> Option<(Expr, Expr)> {
    let call = |head: &str, args: &[&Expr]| Expr::call(head, args.iter().map(|a| (*a).clone()).collect::<Vec<_>>());
    let zero = || Expr::int(0);
    let times = |(a, b): (Expr, Expr), (c, d): (Expr, Expr)| {
        // Real factors stay cheap: most numbers are.
        if b == zero() && d == zero() {
            return (call("Times", &[&a, &c]), zero());
        }
        (call("Subtract", &[&call("Times", &[&a, &c]), &call("Times", &[&b, &d])]), call("Plus", &[&call("Times", &[&a, &d]), &call("Times", &[&b, &c])]))
    };
    let part = |e: &Expr| parts(e, z, x, y);
    Some(match e {
        Expr::Sym(s) if *s == z => (x.clone(), y.clone()),
        Expr::Sym(s) if s.name() == "I" => (zero(), Expr::int(1)),
        Expr::Complex(re, im) => (Expr::Real(*re), Expr::Real(*im)),
        Expr::Int(_) | Expr::Rat(_) | Expr::Real(_) | Expr::Sym(_) => (e.clone(), zero()),
        _ => match e.as_call()? {
            ("Plus", args) => {
                let (re, im): (Vec<_>, Vec<_>) = args.iter().map(part).collect::<Option<Vec<_>>>()?.into_iter().unzip();
                (Expr::call("Plus", re), Expr::call("Plus", im))
            }
            ("Times", args) => args.iter().map(part).collect::<Option<Vec<_>>>()?.into_iter().reduce(times)?,
            ("Complex", [re, im]) => (re.clone(), im.clone()),
            ("Power", [base, Expr::Int(n)]) => {
                let n: i64 = n.to_string().parse().ok().filter(|n: &i64| n.unsigned_abs() <= 64)?;
                let base = part(base)?;
                let mut power = (Expr::int(1), zero());
                for bit in (0..64 - n.unsigned_abs().leading_zeros()).rev() {
                    power = times(power.clone(), power);
                    if n.unsigned_abs() >> bit & 1 == 1 {
                        power = times(power, base.clone());
                    }
                }
                if n < 0 {
                    let (a, b) = &power;
                    let size = call("Plus", &[&call("Times", &[a, a]), &call("Times", &[b, b])]);
                    power = (call("Divide", &[a, &size]), call("Divide", &[&call("Minus", &[b]), &size]));
                }
                power
            }
            ("Exp", [a]) => exponential(part(a)?),
            ("Power", [base, a]) if base.is_sym("E") => exponential(part(a)?),
            ("Sin", [a]) => {
                let (a, b) = part(a)?;
                (call("Times", &[&call("Sin", &[&a]), &call("Cosh", &[&b])]), call("Times", &[&call("Cos", &[&a]), &call("Sinh", &[&b])]))
            }
            ("Cos", [a]) => {
                let (a, b) = part(a)?;
                (call("Times", &[&call("Cos", &[&a]), &call("Cosh", &[&b])]), call("Minus", &[&call("Times", &[&call("Sin", &[&a]), &call("Sinh", &[&b])])]))
            }
            _ => return None,
        },
    })
}

fn exponential((a, b): (Expr, Expr)) -> (Expr, Expr) {
    let size = Expr::call("Exp", [a]);
    (Expr::call("Times", [size.clone(), Expr::call("Cos", [b.clone()])]), Expr::call("Times", [size, Expr::call("Sin", [b])]))
}

/// A complex function over a rectangle: its phase and its size at every point of a grid.
struct Field {
    corners: [Point2; 2],
    size: Vec<f64>,
    /// In turns, from 0 to 1.
    phase: Vec<f64>,
}

/// Samples `body` at the points `at` lays between the corners along each axis.
fn complex_field(env: &mut Env, body: &Expr, spec: &Expr, at: &dyn Fn([f64; 2], usize) -> Vec<f64>) -> Result<Option<Field>> {
    let Some([Expr::Sym(z), from, to]) = spec.args_of("List") else { return Ok(None) };
    let mut corner = |e: &Expr| {
        let c = env.evaluate(e).ok()?;
        makepad_maths_core::expr::numeric::to_complex(&c).map(|c| [c.re, c.im])
    };
    let (Some(a), Some(b)) = (corner(from), corner(to)) else { return Ok(None) };
    if !(a[0] < b[0] && a[1] < b[1]) {
        return Ok(None);
    }
    let (mut free, numbers) = Numbers::free(env, body, &[*z]);
    let symbolic = free.evaluate(body)?;
    let axes = [SymId::new("re$"), SymId::new("im$")];
    let [x, y] = axes.map(Expr::Sym);
    let Some((re, im)) = parts(&symbolic, *z, &x, &y) else { return Ok(None) };
    // Evaluated, the sums and products are the ones a kernel knows.
    let both = free.evaluate(&Expr::list([re, im]))?;
    let Some(f) = Sampler::kernel(&both, &axes, &numbers.params) else { return Ok(None) };
    let (px, py) = pairs(&at([a[0], b[0]], 0), &at([a[1], b[1]], 1));
    let values = Sampler { f, params: numbers.values }.at(&[&px, &py])?;
    let size = values[0].iter().zip(&values[1]).map(|(a, b)| a.hypot(*b)).collect();
    let phase = values[0].iter().zip(&values[1]).map(|(a, b)| (b.atan2(*a) / std::f64::consts::TAU).rem_euclid(1.0)).collect();
    Ok(Some(Field { corners: [a, b], size, phase }))
}

const HUES: usize = 120;
const TONES: usize = 48;

/// A colour for every phase (from the left) and tone (black at 0, the pure hue in the middle, white at 1), as one map.
fn phase_colors() -> ColorMap {
    static COLORS: LazyLock<Vec<Color>> = LazyLock::new(|| (0..HUES * TONES).map(|i| phase_color((i / TONES) as f64 / HUES as f64, (i % TONES) as f64 / (TONES - 1) as f64)).collect());
    ColorMap::Custom(COLORS.clone())
}

fn phase_color(turns: f64, tone: f64) -> Color {
    let hue = Color::hsb(turns, 0.82, 0.97);
    let end = if tone < 0.5 { Color::rgb(0.02, 0.02, 0.06) } else { Color::rgb(1.0, 1.0, 1.0) };
    hue.mix(end, (2.0 * tone - 1.0).abs())
}

/// From dark at a zero to light at a pole, with a step at every doubling of the size.
fn tone(size: f64) -> f64 {
    if !size.is_finite() {
        return 1.0;
    }
    let grown = size.powf(0.7);
    let step = if size > 0.0 { size.log2().rem_euclid(1.0) - 0.5 } else { 0.0 };
    (0.06 + 0.80 * grown / (1.0 + grown) + 0.11 * step).clamp(0.0, 1.0)
}

fn complex_plot(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, spec, rest @ ..] = args else { return Ok(None) };
    let Some(options) = options_of(env, rest) else { return Ok(None) };
    let mut g = Graphic2D::default();
    g.frame.frame = true;
    for (name, value) in &options {
        if !g.frame.set(name, value)? {
            return Ok(None);
        }
    }
    const N: usize = 440;
    let Some(field) = complex_field(env, body, spec, &|[lo, hi], _| middles(lo, hi, N))? else { return Ok(None) };
    let index = |(phase, size): (&f64, &f64)| {
        let hue = (phase * HUES as f64) as usize % HUES;
        (hue * TONES + (tone(*size) * (TONES - 1) as f64).round() as usize) as f64
    };
    let values: Vec<f64> = field.phase.iter().zip(&field.size).map(index).collect();
    let [min, max] = field.corners;
    g.nodes.push(Node2::Raster(Raster { columns: N, values: values.into(), min, max, range: [0.0, (HUES * TONES - 1) as f64], colors: phase_colors() }));
    g.frame.x.range = Some([min[0], max[0]]);
    g.frame.y.range = Some([min[1], max[1]]);
    Ok(Some(Graphic::D2(g)))
}

fn vector_plot(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, x, y, rest @ ..] = args else { return Ok(None) };
    let (Some((x, x0, x1)), Some((y, y0, y1)), Some(options)) = (range_of(env, x), range_of(env, y), options_of(env, rest)) else { return Ok(None) };
    let mut g = Graphic2D::default();
    g.frame.frame = true;
    let (mut colors, mut points) = (ColorMap::Viridis, [17, 17]);
    for (name, value) in &options {
        match *name {
            "ColorFunction" => match ColorMap::from_expr(value) {
                Some(map) => colors = map,
                None => return Ok(None),
            },
            "PlotPoints" => match plot_points(value) {
                Some(n) => points = n,
                None => return Ok(None),
            },
            _ if g.frame.set(name, value)? => {}
            _ => return Ok(None),
        }
    }
    let Some(f) = Sampler::new(env, body, &[x, y])? else { return Ok(None) };
    let (px, py) = pairs(&middles(x0, x1, points[0]), &middles(y0, y1, points[1]));
    let values = f.at(&[&px, &py])?;
    let [u, v] = &values[..] else { return Ok(None) };
    let sizes: Vec<f64> = u.iter().zip(v).map(|(u, v)| u.hypot(*v)).collect();
    // One strong arrow beside a pole does not shrink the rest.
    let mut sorted: Vec<f64> = sizes.iter().copied().filter(|s| s.is_finite()).collect();
    sorted.sort_by(f64::total_cmp);
    let most = sorted.get(sorted.len().saturating_sub(1) * 9 / 10).copied().unwrap_or(1.0).max(1e-300);
    let cell = ((x1 - x0) / points[0] as f64).min((y1 - y0) / points[1] as f64);
    g.nodes.push(Node2::Style(Directive::Thickness(Size::Points(1.6))));
    for (i, s) in sizes.iter().enumerate().filter(|(_, s)| s.is_finite() && **s > 0.0) {
        let t = (s / most).min(1.0);
        let half = 0.46 * cell * t.sqrt();
        let (dx, dy) = (u[i] / s * half, v[i] / s * half);
        g.nodes.push(Node2::Style(Directive::Color(colors.at(0.25 + 0.75 * t))));
        g.nodes.push(Node2::Arrow(vec![[px[i] - dx, py[i] - dy], [px[i] + dx, py[i] + dy]]));
    }
    g.frame.x.range = Some([x0, x1]);
    g.frame.y.range = Some([y0, y1]);
    Ok(Some(Graphic::D2(g)))
}

/// What the plots in space share: the frame, the colours, how fine the grid is, how many lines it shows.
struct Surface {
    g: Graphic3D,
    colors: ColorMap,
    points: [usize; 2],
    mesh: usize,
}

impl Surface {
    fn new(points: [usize; 2], options: &[(&'static str, Expr)]) -> Result<Option<Surface>> {
        let mut s = Surface { g: Graphic3D::default(), colors: ColorMap::Viridis, points, mesh: 12 };
        for (name, value) in options {
            match *name {
                "ColorFunction" => match ColorMap::from_expr(value) {
                    Some(map) => s.colors = map,
                    None => return Ok(None),
                },
                "PlotPoints" => match plot_points(value) {
                    Some(n) => s.points = n,
                    None => return Ok(None),
                },
                "Mesh" => match to_real(value) {
                    Some(n) if (0.0..1000.0).contains(&n) => s.mesh = n as usize,
                    _ if value.is_sym("None") => s.mesh = 0,
                    _ => return Ok(None),
                },
                _ if s.g.frame.set(name, value)? => {}
                _ => return Ok(None),
            }
        }
        Ok(Some(s))
    }

    /// The mesh over a grid of `points + 1` samples along each side, without the cells that lack a value.
    fn mesh(mut self, positions: Vec<Point3>, normals: Vec<Point3>, colors: Vec<Color>) -> Graphic {
        let [nu, nv] = self.points;
        let at = |i: usize, j: usize| (j * (nu + 1) + i) as u32;
        let whole = |i: u32| positions[i as usize].iter().all(|x| x.is_finite());
        let mut triangles = Vec::with_capacity(2 * nu * nv);
        for j in 0..nv {
            for i in 0..nu {
                let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                triangles.extend([[a, b, c], [a, c, d]].into_iter().filter(|t| t.iter().all(|i| whole(*i))));
            }
        }
        let mut lines = Vec::new();
        if self.mesh > 0 {
            let line = |indices: Vec<u32>| indices.split(|i| !whole(*i)).filter(|l| l.len() > 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
            for k in 0..=self.mesh {
                lines.extend(line((0..=nv).map(|j| at(k * nu / self.mesh, j)).collect()));
                lines.extend(line((0..=nu).map(|i| at(i, k * nv / self.mesh)).collect()));
            }
        }
        self.g.nodes.push(Node3::Mesh(Arc::new(Mesh3D { positions, normals, colors, triangles, lines })));
        Graphic::D3(self.g)
    }
}

fn cross(a: Point3, b: Point3) -> Point3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: Point3) -> Point3 {
    let size = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if size > 0.0 && size.is_finite() { v.map(|x| x / size) } else { [0.0, 0.0, 1.0] }
}

/// Positions over a grid with their normals, from the function itself a small step to every side: seams stay invisible.
fn surface_points(f: &Sampler, us: &[f64], vs: &[f64], place: &dyn Fn(f64, f64, &[Vec<f64>], usize) -> Point3) -> Result<(Vec<Point3>, Vec<Point3>)> {
    let span = |x: &[f64]| x.last().copied().unwrap_or(1.0) - x.first().copied().unwrap_or(0.0);
    let (hu, hv) = (1e-4 * span(us), 1e-4 * span(vs));
    let (pu, pv) = pairs(us, vs);
    let sample = |du: f64, dv: f64| -> Result<Vec<Point3>> {
        let (u, v): (Vec<f64>, Vec<f64>) = pu.iter().zip(&pv).map(|(u, v)| (u + du, v + dv)).unzip();
        let values = f.at(&[&u, &v])?;
        Ok((0..u.len()).map(|i| place(u[i], v[i], &values, i)).collect())
    };
    let positions = sample(0.0, 0.0)?;
    let (left, right, below, above) = (sample(-hu, 0.0)?, sample(hu, 0.0)?, sample(0.0, -hv)?, sample(0.0, hv)?);
    let less = |a: Point3, b: Point3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let normals = (0..positions.len()).map(|i| unit(cross(unit(less(right[i], left[i])), unit(less(above[i], below[i]))))).collect();
    Ok((positions, normals))
}

fn shade(colors: &ColorMap, values: &[f64]) -> Vec<Color> {
    let [lo, hi] = finite_range(values.iter().copied()).unwrap_or([0.0, 1.0]);
    let span = if hi > lo { hi - lo } else { 1.0 };
    values.iter().map(|v| if v.is_finite() { colors.at((v - lo) / span) } else { colors.at(0.0) }).collect()
}

fn plot_3d(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, x, y, rest @ ..] = args else { return Ok(None) };
    let (Some((x, x0, x1)), Some((y, y0, y1)), Some(options)) = (range_of(env, x), range_of(env, y), options_of(env, rest)) else { return Ok(None) };
    let Some(mut s) = Surface::new([120, 120], &options)? else { return Ok(None) };
    let Some(f) = Sampler::new(env, body, &[x, y])? else { return Ok(None) };
    let (us, vs) = (steps(x0, x1, s.points[0]), steps(y0, y1, s.points[1]));
    let (positions, normals) = surface_points(&f, &us, &vs, &|u, v, z, i| [u, v, z[0][i]])?;
    let heights: Vec<f64> = positions.iter().map(|p| p[2]).collect();
    let colors = shade(&s.colors, &heights);
    s.g.frame.box_ratios = s.g.frame.box_ratios.or(Some([1.0, 1.0, 0.45]));
    s.g.frame.show_axes = true;
    Ok(Some(s.mesh(positions, normals, colors)))
}

fn complex_plot_3d(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, spec, rest @ ..] = args else { return Ok(None) };
    let Some(options) = options_of(env, rest) else { return Ok(None) };
    let Some(mut s) = Surface::new([200, 200], &options)? else { return Ok(None) };
    let points = s.points;
    let Some(field) = complex_field(env, body, spec, &|[lo, hi], axis| steps(lo, hi, points[axis]))? else { return Ok(None) };
    // A pole is as high as the picture: the bulk of the heights sets it.
    let top = s.g.frame.axes[2].range.map_or_else(|| {
        let mut sizes: Vec<f64> = field.size.iter().copied().filter(|x| x.is_finite()).collect();
        sizes.sort_by(f64::total_cmp);
        1.6 * sizes.get(sizes.len() * 9 / 10).copied().unwrap_or(1.0)
    }, |r| r[1]);
    let ([a, b], n) = (field.corners, points[0] + 1);
    let height = |i: usize| if field.size[i].is_finite() { field.size[i].min(top) } else { top };
    let step = [(b[0] - a[0]) / points[0] as f64, (b[1] - a[1]) / points[1] as f64];
    let positions: Vec<Point3> = (0..field.size.len()).map(|i| [a[0] + step[0] * (i % n) as f64, a[1] + step[1] * (i / n) as f64, height(i)]).collect();
    let normals = (0..positions.len()).map(|i| {
        let (x, y) = (i % n, i / n);
        let slope = |lo: usize, hi: usize, step: f64| (height(hi) - height(lo)) / step;
        let across = [i - usize::from(x > 0), i + usize::from(x + 1 < n)];
        let along = [i - if y > 0 { n } else { 0 }, i + if y < points[1] { n } else { 0 }];
        let dx = slope(across[0], across[1], step[0] * (across[1] - across[0]) as f64);
        let dy = slope(along[0], along[1], step[1] * ((along[1] - along[0]) / n) as f64);
        unit([-dx, -dy, 1.0])
    }).collect();
    let colors = field.phase.iter().map(|p| Color::hsb(*p, 0.78, 0.95)).collect();
    s.g.frame.box_ratios = s.g.frame.box_ratios.or(Some([1.0, 1.0, 0.6]));
    s.g.frame.show_axes = true;
    Ok(Some(s.mesh(positions, normals, colors)))
}

fn parametric_plot_3d(env: &mut Env, args: &[Expr]) -> Result<Option<Graphic>> {
    let [body, u, v, rest @ ..] = args else { return Ok(None) };
    let (Some((u, u0, u1)), Some((v, v0, v1)), Some(options)) = (range_of(env, u), range_of(env, v), options_of(env, rest)) else { return Ok(None) };
    let Some(mut s) = Surface::new([160, 48], &options)? else { return Ok(None) };
    let Some(f) = Sampler::new(env, body, &[u, v])?.filter(|f| f.f.outputs() == 3) else { return Ok(None) };
    let (us, vs) = (steps(u0, u1, s.points[0]), steps(v0, v1, s.points[1]));
    let (positions, normals) = surface_points(&f, &us, &vs, &|_, _, p, i| [p[0][i], p[1][i], p[2][i]])?;
    // A map whose ends meet follows the parameter that goes around; any other shows the height.
    let colors = if s.colors == ColorMap::Twilight {
        let n = us.len();
        (0..positions.len()).map(|i| s.colors.at((i % n) as f64 / (n - 1) as f64)).collect()
    } else {
        shade(&s.colors, &positions.iter().map(|p| p[2]).collect::<Vec<_>>())
    };
    s.g.frame.boxed = options.iter().any(|(name, value)| *name == "Boxed" && *value == Expr::Bool(true));
    Ok(Some(s.mesh(positions, normals, colors)))
}

/// Links the kernels of an engine that runs on the page's own thread. Workers link the kernels they run by themselves.
#[derive(Default)]
pub struct KernelLinker {
    #[cfg(target_arch = "wasm32")]
    pending: Vec<(makepad_widgets::WasmLinkId, f64, Vec<(KernelRef, bool)>)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl KernelLinker {
    /// Nothing to link: machine code is made where it is compiled.
    pub fn pump(&mut self, _cx: &mut makepad_widgets::Cx, _on_page: bool) -> bool {
        false
    }
}

#[cfg(target_arch = "wasm32")]
impl KernelLinker {
    /// Takes the kernels compiled since the last call and, for an engine on the page, links them. Answers whether some
    /// finished, so what the interpreter drew so far can run again.
    pub fn pump(&mut self, cx: &mut makepad_widgets::Cx, on_page: bool) -> bool {
        use makepad_script_compute::{kernel, wasm::Target};
        // The queue fills whoever runs the kernels.
        let kernels = kernel::take_unlinked();
        if !on_page {
            return false;
        }
        kernel::mark_wasm_link_thread();
        // The kernels hold no fused operations, so it does not matter how this browser would do them.
        let shared = cfg!(target_feature = "atomics");
        let target = Target { shared, max_pages: shared.then_some(65536), relaxed_fma: false };
        let mut link = |kernels: &[kernel::KernelRef]| {
            let refs: Vec<&kernel::Kernel> = kernels.iter().map(|k| k.as_ref()).collect();
            let Some((bytes, index)) = kernel::wasm_module(&refs, target) else { return false };
            let id = cx.link_wasm_module(bytes);
            self.pending.push((id, monotonic_seconds(), kernels.iter().cloned().zip(index).collect()));
            true
        };
        // One without a wasm form does not keep the others from theirs.
        if !kernels.is_empty() && !link(&kernels) {
            for k in kernels.chunks(1) {
                if !link(k) {
                    makepad_widgets::warning!("maths: a kernel has no wasm form and stays interpreted");
                }
            }
        }
        let mut linked = false;
        self.pending.retain(|(id, start, kernels)| {
            let Some(result) = cx.wasm_link_result(*id) else { return true };
            match result {
                Ok(slots) => {
                    for ((k, simd), slot) in kernels.iter().zip(slots) {
                        if *simd { k.set_wasm_slots(0, slot) } else { k.set_wasm_slots(slot, 0) }
                    }
                    CELLS.link_ns.store(nanos_since(*start), Relaxed);
                    linked = true;
                }
                Err(e) => makepad_widgets::warning!("maths: the browser refused a kernel, which stays interpreted: {e}"),
            }
            false
        });
        linked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_maths_core::exec::Interpreter;
    use makepad_maths_core::syntax::formula;
    use makepad_maths_core::Runtime;

    #[test]
    fn machine_code_and_the_interpreter_give_the_same_bits() {
        let mut env = Runtime::new();
        let sources = ["sin(k*x) + cos(3*x)/2", "exp(-x**2*k)*sin(9*x)", "(x**2 - k**2)/(x - k)", "sqrt(x) + ln(x + 2)", "atan(x, k)*tanh(x)", "when(x < k, x**3, abs(x - 1))"];
        let exprs: Vec<Expr> = sources.iter().map(|s| env.run(s).unwrap().expr).collect();
        let (x, k) = ([SymId::new("x")], [SymId::new("k")]);
        // Past one chunk of the scheduler, with the points that have no value.
        let xs: Vec<f64> = (0..10_000).map(|i| (i as f64 - 5_000.0) / 1_000.0).collect();
        let bits = |runner: Arc<dyn KernelRunner>| {
            let f = Compiler::new(runner).compile(&exprs, &x, &k).unwrap();
            assert!(f.is_kernel());
            let mut out = vec![vec![0.0; xs.len()]; exprs.len()];
            eval_batch_f64(&f, &[&xs], &[0.75], &mut out.iter_mut().map(|o| &mut o[..]).collect::<Vec<_>>()).unwrap();
            out.into_iter().flatten().map(f64::to_bits).collect::<Vec<_>>()
        };
        assert!(bits(Arc::new(MathsKernelRunner)) == bits(Arc::new(Interpreter)));
        assert_eq!(MathsKernelRunner.kind(), BackendKind::Native);
        assert_eq!(stats().engine, Some(Engine::Native));
    }

    #[test]
    fn moving_a_number_compiles_nothing() {
        let mut book = Runtime::with_registry(registry());
        book.run("wave = |x, y| sin(k*sqrt((x - d)**2 + y**2)) + sin(k*sqrt((x + d)**2 + y**2))").unwrap();
        let mut picture = |k: f64, d: f64, at: [f64; 2]| {
            book.run_as("numbers", &format!("k = {k}\nd = {d}\np = [{}, {}]", at[0], at[1])).unwrap();
            let made = ["density_plot(wave, -5..5, -5..5, {points: 24})", "plot(|x| [wave(x, 1), p[0]*x + p[1]], -5..5)", "complex_plot(|z| (z**2 - k)/(z - p[0] - p[1]*i), 2)"].map(|s| book.eval("plot", s).unwrap().expr);
            assert!(made.iter().all(|e| matches!(e, Expr::Graphic(_))), "{made:?}");
            made
        };
        let first = picture(2.0, 1.0, [0.5, 0.25]);
        // Other tests compile at the same time, so one quiet step in many tells: a formula with the number in it would be
        // new in every one of them. A point moves like a number.
        assert!((1..200).map(|i| f64::from(i) / 128.0).any(|i| {
            let compiled = stats().compiled;
            assert_ne!(picture(2.0 + i, 1.0 + i, [i, 1.0 - i]), first);
            stats().compiled == compiled
        }));

        let mut env = Env::new();
        let k = SymId::new("k");
        let body = formula("sin(k*x)").unwrap();
        let samplers: Vec<Sampler> = [0, 1, 2].iter().map(|v| {
            env.define(k, Expr::int(*v));
            Sampler::new(&mut env, &body, &[SymId::new("x")]).unwrap().unwrap()
        }).collect();
        assert!(samplers.windows(2).all(|w| std::ptr::eq(w[0].f.kernel().unwrap().as_ref(), w[1].f.kernel().unwrap().as_ref())));
        assert_eq!(samplers[1].params, [1.0]);
    }

    #[test]
    fn a_complex_function_has_its_zeros_dark_and_its_poles_light() {
        let mut env = Env::with_registry(registry());
        env.define(SymId::new("p"), Expr::Real(0.5));
        let body = formula("(z**3 - 1)/(z + p*i)").unwrap();
        let corner = |x: &str| formula(x).unwrap();
        let spec = Expr::list([Expr::sym("z"), corner("-2 - 2*i"), corner("2 + 2*i")]);
        let mut field = |at: [f64; 2]| complex_field(&mut env, &body, &spec, &|_, axis| vec![at[axis]]).unwrap().unwrap();
        assert!(field([1.0, 0.0]).size[0] < 1e-12);
        assert!(!(field([0.0, -0.5]).size[0] < 1e12));
        // At 2: 7/(2 + i/2).
        let two = field([2.0, 0.0]);
        assert!((two.size[0] - 7.0 / 4.25f64.sqrt()).abs() < 1e-12);
        assert!((two.phase[0] - (1.0 - (0.25f64).atan() / std::f64::consts::TAU)).abs() < 1e-12);
        assert!(tone(0.0) < 0.1 && tone(1e9) > 0.8);
    }

    #[test]
    fn a_curve_that_leaves_the_frame_costs_the_others_nothing() {
        let mut book = Runtime::with_registry(registry());
        let Expr::Graphic(g) = book.value_of("plot(|x| [sin(x), x**9], -14..14, {range: -2..2})").unwrap() else { panic!() };
        let Graphic::D2(g) = &*g else { panic!() };
        let mut kept = Vec::new();
        g.walk(&mut |node, _| if let Node2::Curve(run) = node { kept.push(run.segs[0].points.len()) });
        assert!(kept[0] > 100, "{kept:?}");
    }

    #[test]
    fn a_straightened_curve_stays_close() {
        let points: Vec<Point2> = steps(0.0, 10.0, 4096).into_iter().map(|x| [x, x.sin()]).collect();
        let kept = straightened(points.clone(), 1e-3);
        assert!(kept.len() < 500 && kept[0] == points[0] && kept.last() == points.last());
        for p in &points {
            let i = kept.partition_point(|q| q[0] < p[0]).max(1);
            let (a, b) = (kept[i - 1], kept[i]);
            let y = a[1] + (b[1] - a[1]) * (p[0] - a[0]) / (b[0] - a[0]);
            assert!((y - p[1]).abs() < 3e-3, "{p:?}");
        }
    }
}
