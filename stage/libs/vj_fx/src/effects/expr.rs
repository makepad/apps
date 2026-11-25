//! Bindings: how a document ties any animatable parameter to the VJ's
//! music-synced signals, as Splash.
//!
//! A binding is a STRING in the document — `sway: "0.2 + 0.6 * env(phase)"`
//! — a Splash expression over the signals below. It is read once at load
//! into a Splash compute kernel (makepad-script-compute: the same compiler
//! and runtime as every kernel, no binding VM of its own) and evaluated per
//! frame; the value is kept per signal vector, so a frame evaluates each
//! binding once.
//!
//! # Signals
//!
//! | name     | meaning                                             |
//! |----------|-----------------------------------------------------|
//! | `time`   | RUN TIME: effect-local seconds (speed-scaled); it   |
//! |          | never stops, wraps or runs backwards                |
//! | `dt`     | last frame's delta seconds                          |
//! | `beat`   | continuous beat position (grows by 1 every beat)    |
//! | `phase`  | beat phase 0..1 at the document's `beat_rate`       |
//! | `bar`    | bar phase 0..1 (`bar_beats` beats per bar, def. 4)  |
//! | `bpm`    | tempo                                               |
//! | `pulse`  | beat envelope 0..1 (exp(-5 phase))                  |
//! | `energy` | overall audio level 0..1 (0 until the host feeds it)|
//! | `bass`   | low band 0..1 (stub 0 until fed)                    |
//! | `mid`    | mid band 0..1 (stub 0 until fed)                    |
//! | `high`   | high band 0..1 (stub 0 until fed)                   |
//! | `kick`   | low-band ONSET 0..1: jumps on a real kick, ~120 ms decay |
//! | `snare`  | mid-band onset 0..1 (snare/clap/vocal attack)       |
//! | `hat`    | high-band onset 0..1 (hats, cymbals, sibilance)     |
//! | `loud`   | loudness vs the recent (~10 s) maximum, 0..1: low in |
//! |          | a breakdown, ~1 in a drop (auto-gained)             |
//! | `lift`   | short/long energy ratio 0..1: 0.5 steady, above =   |
//! |          | building/dropping in, below = falling away          |
//! | `travel` | integral of loudness over document time (seconds at |
//! |          | 1x, 0.25..1.75 per second): SPEED that follows the  |
//! |          | music without jumps. Frozen while paused, wraps at  |
//! |          | 4096 — use `fract(travel * k)` / `sin()`            |
//! | `bassn` `midn` `highn` `energyn` | the four levels AUTO-GAINED  |
//! |          | against their own recent floor/ceiling: 0..1 swings |
//! |          | on mastered music (the raw ones barely move)        |
//! | `drop`   | 1 when the music re-enters after a breakdown (loud  |
//! |          | jumps far above its recent low), ~3 s decay         |
//! | `section` | the ~6 s energy vs the recent max, 0..1 (slow)     |
//! | `hitpulse` | `pulse` scaled by how hard the kick hit ON that beat |
//! |          | (no kick = no pulse): `beat_pulse: "hitpulse * 2"`  |
//! | `p0`..`p11` | the user params for THIS frame: the host's dial  |
//! |          | override when touched, else the doc's own `p0:` value |
//! |          | (a p-param's OWN binding sees other p's as 0)       |
//! | `cycle`  | THE CYCLE's phase 0..1 (a document with `loop_secs`; |
//! |          | the deck transport scrubs, pauses and reverses it;  |
//! |          | 0 without a cycle): effects/timeline.rs             |
//! | `cycle_secs` | seconds into the cycle, 0..loop_secs            |
//!
//! Constants: `pi`, `tau`.
//!
//! # The expression
//!
//! A Splash expression: numbers, signals, `+ - * /`, unary `-`,
//! parentheses, and calls: `sin cos abs floor fract sqrt` (1 arg), `tri saw
//! env` (1 arg: phase-like 0..1 waves — triangle, rising saw = identity
//! fract, cubic decay envelope), `min max pow step` (2), `clamp mix` (3),
//! and the kernel's other maths (`smoothstep`, `atan2`, `exp`, `log`, ...).
//! It is checked and compiled at load (an unknown name or a missing
//! parenthesis is reported with the document); `x / 0` is 0, `sqrt` and
//! `pow` take magnitudes, `fract` keeps the sign, and a result that is not
//! finite reads 0.

use makepad_script_compute_sched::kernel::KernelExt;
use makepad_script_compute::kernel::{KernelRef};
use std::sync::{Arc, Mutex};

/// User param slots p0..p16 (`Signals::P0 + n` is pn): p3 is the host's
/// lever, the rest carry up to sixteen dials (a kinetic kit's).
pub const USER_SLOTS: usize = 17;

/// Signal vector: order is the `Sig::*` indices.
pub const SIG_COUNT: usize = 43;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Signals(pub [f32; SIG_COUNT]);

impl Signals {
    pub const TIME: usize = 0;
    pub const DT: usize = 1;
    pub const BEAT: usize = 2;
    pub const PHASE: usize = 3;
    pub const BAR: usize = 4;
    pub const BPM: usize = 5;
    pub const PULSE: usize = 6;
    pub const ENERGY: usize = 7;
    pub const BASS: usize = 8;
    pub const MID: usize = 9;
    pub const HIGH: usize = 10;
    /// p0..p16 — resolved user params (host dial override, else the doc's
    /// own binding). Contiguous: `P0 + n` is pn.
    pub const P0: usize = 11;
    pub const P1: usize = 12;
    pub const P2: usize = 13;
    pub const P3: usize = 14;
    pub const P4: usize = 15;
    pub const P5: usize = 16;
    pub const P6: usize = 17;
    pub const P7: usize = 18;
    pub const P8: usize = 19;
    pub const P9: usize = 20;
    pub const P10: usize = 21;
    pub const P11: usize = 22;
    pub const P12: usize = 23;
    pub const P13: usize = 24;
    pub const P14: usize = 25;
    pub const P15: usize = 26;
    pub const P16: usize = 27;
    /// Onsets and drive (audio_tex.rs "THE HIT SIGNALS"; view.rs travel).
    pub const KICK: usize = 28;
    pub const SNARE: usize = 29;
    pub const HAT: usize = 30;
    pub const LOUD: usize = 31;
    pub const LIFT: usize = 32;
    pub const TRAVEL: usize = 33;
    pub const HITPULSE: usize = 34;
    /// Auto-gained levels (audio_tex.rs `AudioBinding::norm`).
    pub const BASSN: usize = 35;
    pub const MIDN: usize = 36;
    pub const HIGHN: usize = 37;
    pub const ENERGYN: usize = 38;
    /// Song form (audio_tex.rs `AudioBinding::form`).
    pub const DROP: usize = 39;
    pub const SECTION: usize = 40;
    /// THE CYCLE (effects/timeline.rs): its phase 0..1 and the seconds
    /// into it; both 0 for a document without a cycle.
    pub const CYCLE: usize = 41;
    pub const CYCLE_SECS: usize = 42;
}

fn signal_index(name: &str) -> Option<usize> {
    Some(match name {
        "time" => Signals::TIME,
        "dt" => Signals::DT,
        "beat" => Signals::BEAT,
        "phase" => Signals::PHASE,
        "bar" => Signals::BAR,
        "bpm" => Signals::BPM,
        "pulse" => Signals::PULSE,
        "energy" => Signals::ENERGY,
        "bass" => Signals::BASS,
        "mid" => Signals::MID,
        "high" => Signals::HIGH,
        name if name.len() >= 2 && name.starts_with('p') && name[1..].bytes().all(|b| b.is_ascii_digit()) => {
            let n: usize = name[1..].parse().ok()?;
            (n < USER_SLOTS).then_some(Signals::P0 + n)?
        }
        "kick" => Signals::KICK,
        "snare" => Signals::SNARE,
        "hat" => Signals::HAT,
        "loud" => Signals::LOUD,
        "lift" => Signals::LIFT,
        "travel" => Signals::TRAVEL,
        "hitpulse" => Signals::HITPULSE,
        "bassn" => Signals::BASSN,
        "midn" => Signals::MIDN,
        "highn" => Signals::HIGHN,
        "energyn" => Signals::ENERGYN,
        "drop" => Signals::DROP,
        "section" => Signals::SECTION,
        "cycle" => Signals::CYCLE,
        "cycle_secs" => Signals::CYCLE_SECS,
        _ => return None,
    })
}


/// What a binding may run each evaluation, in counted ops (one element of
/// the kernel language; a binding has no loops by construction).
const BINDING_BUDGET: makepad_script_compute_sched::admission::JobBudget = makepad_script_compute_sched::admission::JobBudget { work: 1 << 21 };

/// A binding compiled into a Splash kernel: one output, the signals it
/// reads as params. Cheap to clone (shared); evaluation keeps the last
/// signal vector's value, so every reader of a frame shares one run.
#[derive(Clone)]
pub struct Expr {
    inner: Arc<ExprInner>,
}

struct ExprInner {
    /// The kernel's Splash source.
    source: String,
    kernel: KernelRef,
    /// The signals it reads: (param name, index into [`Signals`]).
    reads: Vec<(String, usize)>,
    /// A binding function's other parameters: (param name, value).
    args: Vec<(String, f32)>,
    last: Mutex<Option<(Signals, f32)>>,
}

impl std::fmt::Debug for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Expr({:?})", self.inner.source.lines().rev().nth(1).unwrap_or(""))
    }
}

impl Expr {
    /// Read `source` as Splash and compile it (the kernel engine keeps
    /// each distinct expression once per process). Errors carry a
    /// human/LLM-readable message and are reported with the document.
    pub fn compile(source: &str) -> Result<Expr, String> {
        let mut reader = Reader { src: source, out: String::new(), reads: Vec::new(), terms: 0 };
        reader.read()?;
        if reader.terms > 256 {
            return Err("expression too long (max 256 terms)".to_string());
        }
        let mut src = String::new();
        for (name, _) in &reader.reads {
            src.push_str(&format!("let {name} = param(0.0)\n"));
        }
        src.push_str(KERNEL_HELPERS);
        src.push_str("let out = output(f32)\nfn element(i) {\n    out[i] = ");
        src.push_str(reader.out.trim());
        src.push_str("\n}\n");
        let kernel = makepad_render_kernels::compile(&src, &[], &[])
            .map_err(|e| format!("'{source}': {}", e.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; ")))?;
        // A binding is the document's code: admitted as untrusted (one
        // element within the element bound, no loops by construction).
        makepad_script_compute_sched::admission::admit(&kernel, 1, makepad_script_compute_sched::admission::Origin::Store, &BINDING_BUDGET).map_err(|r| format!("'{source}': refused: {r}"))?;
        Ok(Expr { inner: Arc::new(ExprInner { source: src, kernel, reads: reader.reads, args: Vec::new(), last: Mutex::new(None) }) })
    }

    /// A binding written as a Splash function, `fn(beat, seed) { let b =
    /// floor(beat) return b * 0.5 + seed }`, from its text: a parameter
    /// named after a signal reads that signal every frame, any other takes
    /// its value from `args` (the binding's `{bind: fn(..) {..} seed: 7}`).
    /// The body is the kernel's own language (`fract` is `x - floor(x)`,
    /// `trunc`, `clamp` with ordered bounds ...), compiled as the binding's
    /// kernel; nothing around the function is visible to it.
    pub fn compile_fn(text: &str, args: &[(String, f32)]) -> Result<Expr, String> {
        let head = text.trim_start();
        let Some(rest) = head.strip_prefix("fn") else { return Err(format!("'{text}': a binding function starts with `fn(`")) };
        let (Some(open), Some(close)) = (rest.find('('), rest.find(')')) else { return Err(format!("'{text}': a binding function needs its parameter list")) };
        let mut reads = Vec::new();
        let mut own_args = Vec::new();
        let mut call = Vec::new();
        for p in rest[open + 1..close].split(',').map(|p| p.split(':').next().unwrap_or("").trim()).filter(|p| !p.is_empty()) {
            let param = format!("s_{p}");
            if let Some(index) = signal_index(p) {
                reads.push((param.clone(), index));
            } else if let Some((_, v)) = args.iter().find(|(n, _)| n == p) {
                own_args.push((param.clone(), *v));
            } else {
                return Err(format!(
                    "binding parameter '{p}' is not a signal (time dt beat phase bar bpm pulse energy bass mid high p0..p11 ...) nor given beside `bind:`"
                ));
            }
            call.push(param);
        }
        let mut src = String::new();
        for p in &call {
            src.push_str(&format!("let {p} = param(0.0)\n"));
        }
        src.push_str(KERNEL_HELPERS);
        src.push_str("fn vj_bind");
        src.push_str(rest.trim_end());
        src.push_str(&format!("\nlet out = output(f32)\nfn element(i) {{\n    out[i] = vj_bind({})\n}}\n", call.join(", ")));
        let kernel = makepad_render_kernels::compile(&src, &[], &[])
            .map_err(|e| format!("'{text}': {}", e.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; ")))?;
        makepad_script_compute_sched::admission::admit(&kernel, 1, makepad_script_compute_sched::admission::Origin::Store, &BINDING_BUDGET).map_err(|r| format!("'{text}': refused: {r}"))?;
        Ok(Expr { inner: Arc::new(ExprInner { source: src, kernel, reads, args: own_args, last: Mutex::new(None) }) })
    }

    /// The kernel's Splash source.
    pub fn source(&self) -> &str {
        &self.inner.source
    }

    /// Evaluate against the frame's signals. A result that is not finite
    /// reads 0.
    pub fn eval(&self, sig: &Signals) -> f32 {
        let mut last = self.inner.last.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((s, v)) = &*last {
            if s == sig {
                return *v;
            }
        }
        let mut out = [0.0f32; 1];
        let mut call = self.inner.kernel.call();
        call.set_work_limit(BINDING_BUDGET.work);
        for (name, index) in &self.inner.reads {
            call.set_param(name, sig.0[*index]);
        }
        for (name, v) in &self.inner.args {
            call.set_param(name, *v);
        }
        let ran = call.output("out", &mut out).is_ok() && call.run(1).is_ok();
        let v = if ran && out[0].is_finite() { out[0] } else { 0.0 };
        *last = Some((*sig, v));
        v
    }
}

/// The document language's own forms, as kernel helpers: the waves, a
/// `fract` that keeps the sign, `sqrt` and `pow` of magnitudes, a `clamp`
/// whose bounds may come either way round.
const KERNEL_HELPERS: &str = "\
fn vj_fract(a) { return a - trunc(a) }
fn vj_wrap(a) { return a - floor(a) }
fn vj_tri(a) { return 1.0 - abs(vj_wrap(a) * 2.0 - 1.0) }
fn vj_env(a) { let q = 1.0 - clamp(vj_wrap(a), 0.0, 1.0) return q * q * q }
fn vj_clamp(a, lo, hi) { return clamp(a, min(lo, hi), max(lo, hi)) }
fn vj_sqrt(a) { return sqrt(max(a, 0.0)) }
fn vj_pow(a, b) { return pow(abs(a), b) }
";

/// A parameter that is either a constant or a compiled binding.
#[derive(Clone)]
pub enum Animatable {
    Const(f32),
    Bound(Expr),
}

impl Animatable {
    pub fn value(&self, sig: &Signals) -> f32 {
        match self {
            Animatable::Const(v) => *v,
            Animatable::Bound(e) => e.eval(sig),
        }
    }
    pub fn constant(v: f32) -> Self {
        Animatable::Const(v)
    }
}

// ---------------------------------------------------------------------------
// Reading the expression: names are checked (a signal, `pi`/`tau`, or a
// function), the signals become the kernel's params and the document
// language's own functions become the helpers above; the kernel compiler
// checks the rest when the expression is read.
// ---------------------------------------------------------------------------

/// The functions an expression may call, as the kernel writes them.
fn function(name: &str) -> Option<&'static str> {
    Some(match name {
        "fract" => "vj_fract",
        "sqrt" => "vj_sqrt",
        "pow" => "vj_pow",
        "clamp" => "vj_clamp",
        "tri" => "vj_tri",
        "saw" => "vj_wrap",
        "env" => "vj_env",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "abs" => "abs",
        "floor" => "floor",
        "ceil" => "ceil",
        "round" => "round",
        "trunc" => "trunc",
        "sign" => "sign",
        "min" => "min",
        "max" => "max",
        "mix" => "mix",
        "step" => "step",
        "smoothstep" => "smoothstep",
        "atan" => "atan",
        "atan2" => "atan2",
        "asin" => "asin",
        "acos" => "acos",
        "exp" => "exp",
        "exp2" => "exp2",
        "log" => "log",
        "log2" => "log2",
        "hypot" => "hypot",
        _ => return None,
    })
}

struct Reader<'a> {
    src: &'a str,
    out: String,
    reads: Vec<(String, usize)>,
    terms: usize,
}

impl Reader<'_> {
    fn read(&mut self) -> Result<(), String> {
        let b = self.src.as_bytes();
        let mut i = 0;
        let mut depth = 0i32;
        let mut want_operand = true;
        // Depths at which a leading minus waits for its operand to end:
        // `-x` is written `(0.0 - x)`, so it binds to its operand alone.
        let mut negated: Vec<i32> = Vec::new();
        let close = |out: &mut String, negated: &mut Vec<i32>, depth: i32| {
            while negated.last() == Some(&depth) {
                negated.pop();
                out.push(')');
            }
        };
        while i < b.len() {
            let c = b[i] as char;
            if c.is_whitespace() {
                self.out.push(' ');
                i += 1;
                continue;
            }
            if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
                if !want_operand {
                    return Err(format!("unexpected number at {i}"));
                }
                let start = i;
                while i < b.len() && ((b[i] as char).is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                let text = &self.src[start..i];
                let v: f32 = text.parse().map_err(|_| format!("bad number '{text}' at {start}"))?;
                self.out.push_str(&float_literal(v));
                self.terms += 1;
                want_operand = false;
                close(&mut self.out, &mut negated, depth);
                continue;
            }
            if c.is_ascii_alphabetic() || c == '_' {
                if !want_operand {
                    return Err(format!("unexpected name at {i}"));
                }
                let start = i;
                while i < b.len() && ((b[i] as char).is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let name = &self.src[start..i];
                let mut k = i;
                while k < b.len() && (b[k] as char).is_whitespace() {
                    k += 1;
                }
                self.terms += 1;
                if b.get(k) == Some(&b'(') {
                    let Some(f) = function(name) else {
                        return Err(format!(
                            "unknown function '{name}' (sin cos abs floor fract sqrt tri saw env \
                             min max pow step clamp mix smoothstep ...)"
                        ));
                    };
                    self.out.push_str(f);
                    continue;
                }
                match name {
                    "pi" => self.out.push_str(&float_literal(std::f32::consts::PI)),
                    "tau" => self.out.push_str(&float_literal(std::f32::consts::TAU)),
                    _ => {
                        let Some(index) = signal_index(name) else {
                            return Err(format!(
                                "unknown signal '{name}' (time dt beat phase bar bpm pulse energy \
                                 bass mid high p0..p11, constants pi tau)"
                            ));
                        };
                        let param = format!("s_{name}");
                        if !self.reads.iter().any(|(n, _)| *n == param) {
                            self.reads.push((param.clone(), index));
                        }
                        self.out.push_str(&param);
                    }
                }
                want_operand = false;
                close(&mut self.out, &mut negated, depth);
                continue;
            }
            match c {
                '(' => {
                    depth += 1;
                    want_operand = true;
                }
                ')' => {
                    depth -= 1;
                    if depth < 0 || want_operand {
                        return Err(format!("unexpected ')' at {i}"));
                    }
                    self.out.push(')');
                    i += 1;
                    close(&mut self.out, &mut negated, depth);
                    continue;
                }
                ',' => {
                    if depth == 0 || want_operand {
                        return Err(format!("unexpected ',' at {i}"));
                    }
                    want_operand = true;
                }
                '-' if want_operand => {
                    self.out.push_str("(0.0 - ");
                    negated.push(depth);
                    i += 1;
                    continue;
                }
                '+' | '-' | '*' | '/' => {
                    if want_operand {
                        return Err(format!("unexpected '{c}' at {i}"));
                    }
                    want_operand = true;
                }
                _ => return Err(format!("unexpected '{c}' at {i}")),
            }
            self.out.push(c);
            i += 1;
        }
        if depth != 0 {
            return Err("missing ')'".to_string());
        }
        if want_operand {
            return Err("expression ended early".to_string());
        }
        Ok(())
    }
}

/// A float as the kernel reads it: always with a point, so a literal never
/// reads as an integer.
fn float_literal(v: f32) -> String {
    let s = format!("{v:?}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig() -> Signals {
        let mut s = Signals([0.0; SIG_COUNT]);
        s.0[Signals::TIME] = 2.0;
        s.0[Signals::PHASE] = 0.25;
        s.0[Signals::BAR] = 0.5;
        s.0[Signals::BPM] = 120.0;
        s.0[Signals::ENERGY] = 0.8;
        s
    }

    /// A binding written as a Splash function: signal parameters read the
    /// frame, the others take the values given beside it; a parameter that
    /// is neither is refused.
    #[test]
    fn a_binding_function_reads_signals_and_its_values() {
        let s = sig();
        let e = Expr::compile_fn("fn(time, energy, k) {\n    let t = floor(time)\n    return t * k + energy\n}", &[("k".into(), 3.0)]).unwrap();
        assert_eq!(e.eval(&s), 2.0 * 3.0 + 0.8);
        let same = Expr::compile("floor(time) * 3.0 + energy").unwrap();
        assert_eq!(e.eval(&s).to_bits(), same.eval(&s).to_bits());
        assert!(Expr::compile_fn("fn(time, nope) { return time }", &[]).unwrap_err().contains("'nope'"));
    }

    fn close(e: &str, s: &Signals, want: f32) {
        let got = Expr::compile(e).unwrap_or_else(|err| panic!("{e}: {err}")).eval(s);
        assert!((got - want).abs() < 1e-4, "{e}: {got} != {want}");
    }

    #[test]
    fn arithmetic_and_precedence() {
        close("1 + 2 * 3 - 4 / 2", &sig(), 5.0);
        close("(1 + 2) * 3", &sig(), 9.0);
        close("-time * 2", &sig(), -4.0);
        close("2 - -1", &sig(), 3.0);
        close("7 / 2", &sig(), 3.5);
    }

    #[test]
    fn signals_and_functions() {
        close("sin(bar * tau)", &sig(), (0.5f32 * std::f32::consts::TAU).sin());
        close("mix(0.2, 1.0, energy)", &sig(), 0.84);
        close("env(phase)", &sig(), 0.75f32.powi(3));
        close("clamp(bpm / 120, 0, 1)", &sig(), 1.0);
        close("clamp(0.5, 1, 0)", &sig(), 0.5);
        close("tri(0.75)", &sig(), 0.5);
        close("saw(-0.25)", &sig(), 0.75);
        close("fract(-0.25)", &sig(), -0.25);
        close("step(0.5, 0.5) + step(0.6, 0.5)", &sig(), 1.0);
        close("smoothstep(0.0, 1.0, 0.5)", &sig(), 0.5);
    }

    #[test]
    fn bare_signal_expr() {
        let mut s = Signals([0.0; SIG_COUNT]);
        s.0[Signals::P0] = 0.7;
        close("p0", &s, 0.7);
    }

    #[test]
    fn user_param_signals() {
        // p0..p3 are signals: dial-routed bindings like "0.4 + p1*1.2".
        let mut s = sig();
        s.0[Signals::P0] = 0.5;
        s.0[Signals::P1] = 0.25;
        s.0[Signals::P3] = 1.0;
        close("0.4 + p1 * 1.2", &s, 0.7);
        close("mix(0.2, 1.0, p0) + p2 + p3", &s, 1.6);
    }

    #[test]
    fn user_signals_are_seventeen_and_contiguous() {
        for n in 0..USER_SLOTS {
            assert_eq!(signal_index(&format!("p{n}")), Some(Signals::P0 + n), "p{n}");
        }
        assert_eq!(signal_index("p17"), None);
        let mut s = Signals([0.0; SIG_COUNT]);
        s.0[Signals::P0 + 9] = 0.25;
        assert!((Expr::compile("p9 * 4").unwrap().eval(&s) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_frame_evaluates_once_and_follows_its_signals() {
        let e = Expr::compile("beat * 0.25").unwrap();
        let mut s = sig();
        s.0[Signals::BEAT] = 8.0;
        assert_eq!(e.eval(&s), 2.0);
        assert_eq!(e.clone().eval(&s), 2.0);
        s.0[Signals::BEAT] = 4.0;
        assert_eq!(e.eval(&s), 1.0);
    }

    #[test]
    fn errors_are_readable() {
        assert!(Expr::compile("sin(").is_err());
        assert!(Expr::compile("(1 + 2").is_err());
        assert!(Expr::compile("1 2").is_err());
        assert!(Expr::compile("blorp * 2").unwrap_err().contains("unknown signal"));
        assert!(Expr::compile("warp(1)").unwrap_err().contains("unknown function"));
        assert!(Expr::compile("1 + ").is_err());
    }

    #[test]
    fn division_by_zero_and_nan_are_tamed() {
        close("1 / 0", &sig(), 0.0);
        assert!(Expr::compile("pow(-2, 0.5)").unwrap().eval(&sig()).is_finite());
    }
}
