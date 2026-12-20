//! A bounded expression language. The parser and shader writer run only on
//! the control thread. The sample loop only sees validated, inline bytecode.
use std::fmt;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub span: Range<usize>,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at bytes {}..{}", self.message, self.span.start, self.span.end)
    }
}

fn error(span: Range<usize>, message: impl Into<String>) -> Diagnostic {
    Diagnostic { span, message: message.into() }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vars {
    pub x: f64, pub y: f64, pub z: f64, pub u: f64, pub v: f64,
    pub t: f64, pub r: f64, pub theta: f64, pub z_re: f64, pub z_im: f64,
    pub a: f64, pub b: f64, pub c: f64, pub d: f64,
    pub sr: f64, pub phase: f64, pub f: f64,
}

const VARS: &[&str] = &[
    "x", "y", "z", "u", "v", "t", "r", "theta", "z_re", "z_im",
    "a", "b", "c", "d", "sr", "phase", "f",
];

impl Vars {
    fn values(&self) -> [f64; 17] {
        [self.x, self.y, self.z, self.u, self.v, self.t, self.r, self.theta,
         self.z_re, self.z_im, self.a, self.b, self.c, self.d, self.sr, self.phase, self.f]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Lp, Hp, Bp, Delay, Noise, Saw, Tri, Square, Pluck,
}

pub trait Dsp {
    fn process(&mut self, effect: Effect, slot: usize, args: [f64; 3]) -> f64;
}

struct Silent;
impl Dsp for Silent {
    fn process(&mut self, _: Effect, _: usize, _: [f64; 3]) -> f64 { 0.0 }
}

#[derive(Debug)]
struct Token<'a> {
    text: &'a str,
    span: Range<usize>,
    value: Option<f64>,
}

fn tokenize(src: &str) -> Result<Vec<Token<'_>>, Diagnostic> {
    let mut tokens = Vec::new();
    let bytes = src.as_bytes();
    let mut at = 0;
    while at < src.len() {
        let start = at;
        let ch = src[at..].chars().next().unwrap();
        at += ch.len_utf8();
        let mut value = None;
        if ch.is_whitespace() { continue; }
        if ch.is_ascii_digit() || ch == '.' {
            let radix = match (ch, bytes.get(at)) {
                ('0', Some(b'x' | b'X')) => 16,
                ('0', Some(b'b' | b'B')) => 2,
                ('0', Some(b'o' | b'O')) => 8,
                _ => 10,
            };
            let n = if radix != 10 {
                at += 1;
                while at < bytes.len() && bytes[at].is_ascii_alphanumeric() { at += 1; }
                u64::from_str_radix(&src[start+2..at], radix).ok().map(|n| n as f64)
            } else {
                while at < bytes.len() && (bytes[at].is_ascii_digit() || bytes[at] == b'.') { at += 1; }
                if matches!(bytes.get(at), Some(b'e' | b'E'))
                    && bytes.get(at+1).is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-'))
                {
                    at += 1;
                    if matches!(bytes.get(at), Some(b'+' | b'-')) { at += 1; }
                    while at < bytes.len() && bytes[at].is_ascii_digit() { at += 1; }
                }
                src[start..at].parse::<f64>().ok().filter(|v| v.is_finite())
            };
            value = Some(n.ok_or_else(|| error(start..at, "Invalid number"))?);
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') { at += 1; }
        } else if matches!(src.get(start..start+2), Some("<<" | ">>" | "<=" | ">=" | "!=" | "==")) {
            at += 1;
        } else if !"+-*/^%~|&<>=(),?:πθφτ−×÷".contains(ch) {
            return Err(error(start..at, format!("Unexpected character {ch}")));
        }
        let text = match &src[start..at] {
            "π" => "pi", "θ" => "theta", "φ" => "phi", "τ" => "tau",
            "−" => "-", "×" => "*", "÷" => "/", other => other,
        };
        tokens.push(Token { text, span: start..at, value });
        if tokens.len() > 2 * MAX_OPS {
            return Err(error(start..at, "Expression exceeds the instruction budget"));
        }
    }
    tokens.push(Token { text: "", span: at..at, value: None });
    Ok(tokens)
}

struct Expr<'a> {
    name: &'a str,
    span: Range<usize>,
    value: Option<f64>,
    args: Vec<Expr<'a>>,
    depth: usize,
}

impl<'a> Expr<'a> {
    fn node(name: &'a str, span: Range<usize>, args: Vec<Self>) -> Result<Self, Diagnostic> {
        let depth = 1 + args.iter().map(|e| e.depth).max().unwrap_or(0);
        if depth > 64 { return Err(error(span, "Expression nested too deeply")); }
        Ok(Self { name, span, value: None, args, depth })
    }

    fn integer(&self) -> Option<i32> {
        let n = if self.name == "neg" { -self.args.first()?.value? } else { self.value? };
        (n == n as i32 as f64).then_some(n as i32)
    }
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    bytebeat: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str { self.tokens[self.at].text }

    fn expect(&mut self, text: &str) -> Result<(), Diagnostic> {
        if self.peek() != text {
            return Err(error(self.tokens[self.at].span.clone(), format!("Expected '{text}'")));
        }
        self.at += 1;
        Ok(())
    }

    fn expression(&mut self, min: u8, depth: usize) -> Result<Expr<'a>, Diagnostic> {
        let tok = &self.tokens[self.at];
        let span = tok.span.clone();
        let name = tok.text;
        if depth > 64 { return Err(error(span, "Expression nested too deeply")); }
        self.at += 1;
        let mut left = if tok.value.is_some() {
            Expr { name, span, value: tok.value, args: Vec::new(), depth: 1 }
        } else if matches!(name, "+" | "-" | "~") {
            let arg = self.expression(10, depth + 1)?;
            if name == "+" { arg }
            else { Expr::node(if name == "-" { "neg" } else { "~" }, span, vec![arg])? }
        } else if name == "(" || name.starts_with(char::is_alphabetic) {
            let grouping = name == "(";
            let call = !grouping && self.peek() == "(" && !VARS.contains(&name)
                && constant(name).is_none() && name != "i";
            if grouping || call {
                if call { self.at += 1; }
                let mut args = Vec::new();
                if self.peek() != ")" {
                    loop {
                        args.push(self.expression(0, depth + 1)?);
                        if self.peek() != "," { break; }
                        self.at += 1;
                    }
                }
                self.expect(")")?;
                if grouping && args.len() == 1 { args.remove(0) }
                else { Expr::node(if grouping { "tuple" } else { name }, span, args)? }
            } else {
                Expr::node(name, span, Vec::new())?
            }
        } else {
            return Err(error(span, "Expected a number, variable or function"));
        };
        loop {
            let op = self.peek();
            let span = self.tokens[self.at].span.clone();
            let mut implicit = false;
            let precedence = match op {
                "?" => 1,
                "=" | "==" | "!=" | "<" | ">" | "<=" | ">=" => 2,
                "|" => 3, "^" if self.bytebeat => 4, "&" => 5, "<<" | ">>" => 6,
                "+" | "-" => 7, "*" | "/" | "%" => 8, "^" => 11,
                _ if op == "(" || op.starts_with(char::is_alphabetic) => { implicit = true; 8 }
                _ => break,
            };
            if precedence < min { break; }
            if !implicit { self.at += 1; }
            if op == "?" {
                let yes = self.expression(0, depth + 1)?;
                self.expect(":")?;
                let no = self.expression(1, depth + 1)?;
                left = Expr::node("?", span, vec![left, yes, no])?;
            } else {
                let right = self.expression(precedence + u8::from(precedence != 11), depth + 1)?;
                let name = match op {
                    "^" if self.bytebeat => "xor", "^" => "pow", "=" => "==",
                    _ if implicit => "*", _ => op,
                };
                left = Expr::node(name, span, vec![left, right])?;
            }
        }
        Ok(left)
    }
}

fn constant(name: &str) -> Option<f64> {
    use std::f64::consts::*;
    Some(match name { "pi" => PI, "tau" => TAU, "e" => E, "phi" => 1.618033988749895, _ => return None })
}

// An instruction encodes the operation, complex argument mask and operand
// (constant index, variable index or DSP state slot) in a single atomic word.
macro_rules! operations {
    ($($op:ident $text:literal $arity:literal),+ $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        enum Op { $($op),+ }
        const OPS: &[(Op, &str, usize)] = &[$((Op::$op, $text, $arity)),+];
    };
}

operations! {
    Const "" 0, Var "" 0, Imag "" 0, ComplexZ "" 0,
    Add "+" 2, Sub "-" 2, Mul "*" 2, Div "/" 2, Pow "pow" 2, Rem "%" 2, Neg "neg" 1,
    Eq "==" 2, Ne "!=" 2, Lt "<" 2, Le "<=" 2, Gt ">" 2, Ge ">=" 2, Choose "?" 3,
    And "&" 2, Or "|" 2, Xor "xor" 2, Not "~" 1, Shl "<<" 2, Shr ">>" 2,
    Sin "sin" 1, Cos "cos" 1, Tan "tan" 1, Asin "asin" 1, Acos "acos" 1,
    Atan "atan" 1, Atan2 "atan2" 2, Sinh "sinh" 1, Cosh "cosh" 1, Tanh "tanh" 1,
    Exp "exp" 1, Ln "ln" 1, Log2 "log2" 1, Log10 "log10" 1, Sqrt "sqrt" 1,
    Cbrt "cbrt" 1, Abs "abs" 1, Sign "sign" 1, Floor "floor" 1, Ceil "ceil" 1,
    Round "round" 1, Fract "fract" 1, Min "min" 2, Max "max" 2, Clamp "clamp" 3,
    Mix "mix" 3, Step "step" 2, Smooth "smoothstep" 3, Hypot "hypot" 2, Mod "mod" 2,
    Hash "hash21" 2, Fbm "fbm" 2, Bulb "mandelbulb" 3, Gamma "gamma" 1,
    Lp "lp" 2, Hp "hp" 2, Bp "bp" 3, Delay "delay" 3, Noise "noise" 0,
    Saw "saw" 1, Tri "tri" 1, Square "square" 2, Pluck "pluck" 2,
}

impl Op {
    fn cpu_only(self) -> bool {
        matches!(self, Self::And | Self::Or | Self::Xor | Self::Not | Self::Shl | Self::Shr)
            || self.effect().is_some()
    }

    fn effect(self) -> Option<Effect> {
        Some(match self {
            Self::Lp => Effect::Lp, Self::Hp => Effect::Hp, Self::Bp => Effect::Bp,
            Self::Delay => Effect::Delay, Self::Noise => Effect::Noise,
            Self::Saw => Effect::Saw, Self::Tri => Effect::Tri,
            Self::Square => Effect::Square, Self::Pluck => Effect::Pluck,
            _ => return None,
        })
    }
}

const MAX_OPS: usize = 512;
const STACK: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct BytecodeProgram {
    pub(crate) ops: [u32; MAX_OPS],
    pub(crate) len: usize,
    pub(crate) consts: [f64; 128],
    pub channels: usize,
    // Keep only the first unsupported token, without a source map on the audio path.
    shader_error_span: Option<(usize, usize)>,
}

impl Default for BytecodeProgram {
    fn default() -> Self {
        Self { ops: [0; MAX_OPS], len: 0, consts: [0.; 128], channels: 1, shader_error_span: None }
    }
}

#[derive(Default)]
struct Compiler<'a> {
    program: BytecodeProgram,
    constants: usize,
    stack: usize,
    bindings: Vec<(&'a str, i32)>,
    complex: bool,
    audio: bool,
    filters: usize,
    delay: bool,
}

impl<'a> Compiler<'a> {
    fn emit(&mut self, expr: &Expr, op: Op, mask: u32, operand: usize) -> Result<(), Diagnostic> {
        self.stack = self.stack + 1 - OPS[op as usize].2;
        if self.stack > STACK { return Err(error(expr.span.clone(), "Stack exceeds 32 entries")); }
        if self.program.len == MAX_OPS {
            return Err(error(expr.span.clone(), "Expression exceeds 512 instructions"));
        }
        if op.cpu_only() || op == Op::Const && !(self.program.consts[operand] as f32).is_finite() {
            self.program.shader_error_span.get_or_insert((expr.span.start, expr.span.end));
        }
        self.program.ops[self.program.len] = op as u32 | mask << 8 | (operand as u32) << 16;
        self.program.len += 1;
        Ok(())
    }

    fn scalar(&mut self, expr: &Expr<'a>) -> Result<bool, Diagnostic> {
        use Op::*;
        let fail = |msg: &str| error(expr.span.clone(), msg);
        let name = expr.name;
        if expr.args.is_empty() {
            let binding = self.bindings.iter().rev().find(|(k, _)| *k == name).map(|p| p.1 as f64);
            if let Some(value) = expr.value.or(binding).or_else(|| constant(name)) {
                let idx = self.program.consts[..self.constants].iter()
                    .position(|x| *x == value).unwrap_or(self.constants);
                if idx == self.program.consts.len() { return Err(fail("More than 128 constants")); }
                self.program.consts[idx] = value;
                self.constants = self.constants.max(idx + 1);
                self.emit(expr, Const, 0, idx)?;
                return Ok(false);
            }
            if name == "i" || self.complex && name == "z" {
                if self.audio { return Err(fail("Expected real audio samples")); }
                self.emit(expr, if name == "i" { Imag } else { ComplexZ }, 0, 0)?;
                return Ok(true);
            }
            if let Some(idx) = VARS.iter().position(|v| *v == name) {
                self.emit(expr, Var, 0, idx)?;
                return Ok(false);
            }
        }
        if matches!(name, "sum" | "prod") {
            let [index, lo, hi, term] = expr.args.as_slice() else {
                return Err(fail("Expected index, lower bound, upper bound and term"));
            };
            let (Some(lo), Some(hi)) = (lo.integer(), hi.integer()) else {
                return Err(fail("Bounds must be integer literals"));
            };
            if !index.name.starts_with(char::is_alphabetic) || !index.args.is_empty()
                || hi < lo || i64::from(hi) - i64::from(lo) >= 32 {
                return Err(fail("Expected an index name and 1 to 32 terms"));
            }
            let mut complex = false;
            for k in lo..=hi {
                self.bindings.push((index.name, k));
                let next = self.scalar(term)?;
                self.bindings.pop();
                if k != lo {
                    self.emit(expr, if name == "sum" { Add } else { Mul },
                        complex as u32 | (next as u32) << 1, 0)?;
                }
                complex |= next;
            }
            return Ok(complex);
        }
        let ident = match name { "log" => "log10", "cmul" => "*", "cdiv" => "/", "cpow" => "pow",
            "cexp" => "exp", "csin" => "sin", _ => name };
        let Some(&(op, _, arity)) = OPS.iter().find(|(_, key, _)| *key == ident) else {
            return Err(fail(&format!("Unknown variable or function '{name}'")));
        };
        if expr.args.len() != arity {
            return Err(fail(&format!("{name} expects {arity} arguments")));
        }
        let mut mask = 0;
        for (i, arg) in expr.args.iter().enumerate() {
            if self.scalar(arg)? { mask |= 1 << i; }
        }
        if mask != 0 && !matches!(op, Add | Sub | Mul | Div | Neg | Pow | Abs | Exp | Ln | Sin | Cos | Sqrt) {
            return Err(fail("Function requires real arguments"));
        }
        if self.audio && matches!(op, Bulb | Fbm) {
            return Err(fail("Use this function in a visual lab"));
        }
        let mut slot = 0;
        if let Some(effect) = op.effect() {
            if !self.audio { return Err(fail("DSP functions are available in Sound")); }
            match effect {
                Effect::Lp | Effect::Hp | Effect::Bp => {
                    slot = self.filters;
                    if slot == 4 { return Err(fail("At most four filter stages")); }
                    self.filters += 1;
                }
                Effect::Pluck | Effect::Delay => {
                    if self.delay { return Err(fail("One delay or pluck per program")); }
                    self.delay = true;
                }
                _ => {}
            }
        }
        self.emit(expr, op, mask, slot)?;
        Ok(mask != 0 && op != Abs)
    }
}

pub fn compile(src: &str) -> Result<BytecodeProgram, Diagnostic> {
    build(src, false, false, false)
}

pub fn compile_complex(src: &str) -> Result<BytecodeProgram, Diagnostic> {
    build(src, true, false, false)
}

pub fn compile_audio(src: &str, bytebeat: bool) -> Result<BytecodeProgram, Diagnostic> {
    build(src, false, true, bytebeat)
}

fn build(src: &str, complex: bool, audio: bool, bytebeat: bool) -> Result<BytecodeProgram, Diagnostic> {
    let mut parser = Parser { tokens: tokenize(src)?, at: 0, bytebeat };
    let expr = parser.expression(0, 0)?;
    if !parser.peek().is_empty() {
        return Err(error(parser.tokens[parser.at].span.clone(), "Unexpected token"));
    }
    let mut compiler = Compiler { complex, audio, ..Default::default() };
    let arity = match expr.name {
        "tuple" if (2..=4).contains(&expr.args.len()) => expr.args.len(),
        "vec2" => 2, "vec3" => 3, "vec4" => 4,
        _ => 1,
    };
    if arity > 1 {
        if expr.args.len() != arity || audio && arity > 2 {
            return Err(error(expr.span.clone(), if audio { "Expected mono or stereo" } else { "Wrong vector dimension" }));
        }
        for arg in &expr.args {
            if compiler.scalar(arg)? { return Err(error(arg.span.clone(), "Expected a real component")); }
        }
        compiler.program.channels = arity;
    } else if compiler.scalar(&expr)? {
        compiler.program.channels = 2;
    }
    Ok(compiler.program)
}

fn hash(x: f64, y: f64) -> f64 {
    let n = (12.9898*x + 78.233*y).sin()*43758.5453;
    n-n.floor()
}

fn fbm(mut x: f64, mut y: f64) -> f64 {
    let mut total = 0.;
    let mut gain = 0.5;
    for _ in 0..5 {
        let smooth = |v: f64| v*v*(3.-2.*v);
        let (u,v) = (x.floor(),y.floor());
        let (a,b) = (smooth(x-u), smooth(y-v));
        let row = |r| hash(u,r)*(1.-a) + hash(u+1.,r)*a;
        total += gain*(row(v)*(1.-b)+row(v+1.)*b);
        gain *= 0.5;
        (x,y) = (1.6*x-1.2*y, 1.2*x+1.6*y);
    }
    total
}

// Distance estimate for the power-eight Mandelbulb. A negative interior
// gives the implicit surface solver a bracket to refine at the silhouette.
fn mandelbulb(x: f64, y: f64, z: f64) -> f64 {
    let (mut u,mut v,mut w) = (x,y,z);
    let mut slope = 1.;
    for _ in 0..10 {
        let r = u.hypot(v).hypot(w);
        if r > 2. { return 0.5*r.ln()*r/slope; }
        let phi = 8.*v.atan2(u);
        let theta = 8.*(w/r.max(1e-12)).clamp(-1.,1.).acos();
        let k = r.powi(7);
        slope = 8.*k*slope+1.;
        u = x + k*r*theta.sin()*phi.cos();
        v = y + k*r*theta.sin()*phi.sin();
        w = z + k*r*theta.cos();
    }
    -1./slope
}

// Shift the argument into the asymptotic range for Stirling's series.
fn gamma(mut x: f64) -> f64 {
    if !x.is_finite() || (x <= 0.0 && x.fract() == 0.0) { return f64::NAN; }
    if x < 0.5 {
        let pi = std::f64::consts::PI;
        return pi / ((pi * x).sin() * gamma(1.0 - x));
    }
    let mut product = 1.0;
    while x < 12.0 { product *= x; x += 1.0; }
    let z = 1.0 / (x * x);
    let series = (1.0/12.0 + z * (-1.0/360.0 + z * (1.0/1260.0 - z/1680.0))) / x;
    ((x - 0.5) * x.ln() - x + 0.5 * std::f64::consts::TAU.ln() + series).exp() / product
}

fn complex_eval(op: Op, a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    use Op::*;
    let [x, y] = a;
    let [u, v] = b;
    match op {
        Add => [x+u, y+v], Sub => [x-u, y-v], Neg => [-x, -y],
        Mul => [x*u-y*v, x*v+y*u],
        Div => {
            let den = u*u + v*v;
            [(x*u+y*v)/den, (y*u-x*v)/den]
        }
        Exp => [x.exp()*y.cos(), x.exp()*y.sin()],
        Ln => [x.hypot(y).ln(), y.atan2(x)],
        Sin => [x.sin()*y.cosh(), x.cos()*y.sinh()],
        Cos => [x.cos()*y.cosh(), -x.sin()*y.sinh()],
        Abs => [x.hypot(y), 0.0],
        Pow | Sqrt => {
            let [u,v] = if op == Sqrt { [0.5, 0.0] } else { b };
            if x == 0.0 && y == 0.0 && v == 0.0 && u >= 0.0 {
                return [if u == 0.0 { 1.0 } else { 0.0 }, 0.0];
            }
            let log = x.hypot(y).ln();
            let arg = y.atan2(x);
            let scale = (u*log - v*arg).exp();
            let angle = u*arg + v*log;
            [scale * angle.cos(), scale * angle.sin()]
        }
        _ => [f64::NAN, 0.0],
    }
}

impl BytecodeProgram {
    /// Only a distance estimate in unscaled world coordinates can bound a ray step.
    pub(crate) fn is_distance_estimate(&self) -> bool {
        self.ops[..self.len] == [
            Op::Var as u32, Op::Var as u32 | 1 << 16, Op::Var as u32 | 2 << 16, Op::Bulb as u32,
        ]
    }

    pub fn is_constant(&self) -> bool {
        self.ops[..self.len].iter().all(|word| {
            let op = OPS[(word & 255) as usize].0;
            !matches!(op, Op::Var | Op::ComplexZ) && op.effect().is_none()
        })
    }

    pub fn eval(&self, vars: &Vars) -> [f64; 4] {
        self.render(vars, &mut Silent)
    }

    pub fn render(&self, vars: &Vars, dsp: &mut impl Dsp) -> [f64; 4] {
        use Op::*;
        let inputs = vars.values();
        let mut stack = [0.0; STACK];
        let mut imag = [0.0; STACK];
        let mut top = 0;
        for &word in &self.ops[..self.len] {
            let (op, _, arity) = OPS[(word & 255) as usize];
            let operand = (word >> 16) as usize;
            top -= arity;
            let a: f64 = stack[top];
            let b: f64 = if arity >= 2 { stack[top+1] } else { 0.0 };
            let c: f64 = if arity >= 3 { stack[top+2] } else { 0.0 };
            let mask = (word >> 8) & 255;
            if mask != 0 {
                let left = [a, if mask & 1 != 0 { imag[top] } else { 0.0 }];
                let right = [b, if mask & 2 != 0 { imag[top+1] } else { 0.0 }];
                [stack[top], imag[top]] = complex_eval(op, left, right);
                top += 1;
                continue;
            }
            let bits = |x: f64| x as i64 as u32;
            stack[top] = match op {
                Var => inputs[operand], Const => self.consts[operand],
                Imag => { imag[top] = 1.0; 0.0 }
                ComplexZ => { imag[top] = vars.z_im; vars.z_re }
                Add => a+b, Sub => a-b, Mul => a*b, Div => a/b, Pow => a.powf(b), Rem => a%b, Neg => -a,
                Eq => (a == b) as u8 as f64, Ne => (a != b) as u8 as f64,
                Lt => (a < b) as u8 as f64, Le => (a <= b) as u8 as f64,
                Gt => (a > b) as u8 as f64, Ge => (a >= b) as u8 as f64,
                Choose => if a != 0.0 { b } else { c },
                And => (bits(a) & bits(b)) as f64, Or => (bits(a) | bits(b)) as f64,
                Xor => (bits(a) ^ bits(b)) as f64, Not => (!bits(a)) as f64,
                Shl => bits(a).wrapping_shl(bits(b)) as f64, Shr => bits(a).wrapping_shr(bits(b)) as f64,
                Sin => a.sin(), Cos => a.cos(), Tan => a.tan(), Asin => a.asin(), Acos => a.acos(),
                Atan => a.atan(), Atan2 => a.atan2(b), Sinh => a.sinh(), Cosh => a.cosh(), Tanh => a.tanh(),
                Exp => a.exp(), Ln => a.ln(), Log2 => a.log2(), Log10 => a.log10(),
                Sqrt => a.sqrt(), Cbrt => a.cbrt(), Abs => a.abs(), Sign => if a == 0.0 { 0.0 } else { a.signum() },
                Floor => a.floor(), Ceil => a.ceil(), Round => a.round(), Fract => a-a.floor(),
                Min => a.min(b), Max => a.max(b), Clamp => a.max(b).min(c), Mix => a+(b-a)*c,
                Step => (b >= a) as u8 as f64,
                Smooth => {
                    let p = ((c-a)/(b-a)).clamp(0.0, 1.0);
                    p*p*(3.0-2.0*p)
                }
                Hash => hash(a,b), Fbm => fbm(a,b), Bulb => mandelbulb(a,b,c),
                Hypot => a.hypot(b), Mod => a-b*(a/b).floor(), Gamma => gamma(a),
                _ => dsp.process(op.effect().unwrap(), operand, [a,b,c]),
            };
            top += 1;
        }
        if top == 1 && self.channels == 2 { stack[1] = imag[0]; }
        [stack[0], stack[1], stack[2], stack[3]]
    }
}

impl BytecodeProgram {
    /// Emit only known names and canonical numeric literals. A complex program
    /// expects the complex helper methods of DrawMathShader.
    pub fn shader(&self) -> Result<String, Diagnostic> {
        use Op::*;
        let mut stack: Vec<String> = Vec::new();
        let (start, end) = self.shader_error_span.unwrap_or_default();
        for &word in &self.ops[..self.len] {
            let (op, name, arity) = OPS[(word & 255) as usize];
            let operand = (word >> 16) as usize;
            let mask = (word >> 8) & 255;
            if op.cpu_only() { return Err(error(start..end, format!("'{name}' is CPU only"))); }
            let mut args = stack.split_off(stack.len() - arity);
            if mask != 0 {
                for (idx, component) in args.iter_mut().enumerate() {
                    if mask & (1 << idx) == 0 { *component = format!("vec2({component}, 0.0)"); }
                }
            }
            let arg = |n: usize| args.get(n).map(String::as_str).unwrap_or("");
            let (a,b,c) = (arg(0), arg(1), arg(2));
            let out = match op {
                Var => VARS[operand].to_string(),
                Const => {
                    let v = self.consts[operand] as f32;
                    if !v.is_finite() { return Err(error(start..end, "Constant outside shader range")); }
                    if v.fract() == 0.0 { format!("{v:.1}") } else { v.to_string() }
                }
                Imag => "vec2(0.0, 1.0)".into(), ComplexZ => "vec2(z_re, z_im)".into(),
                Neg => format!("(-{a})"),
                Add | Sub => format!("({a} {name} {b})"),
                Abs if mask != 0 => format!("length({a})"),
                _ if mask != 0 => {
                    let method = match op { Mul => "mul", Div => "div", _ => name };
                    format!("self.c{method}({})", args.join(", "))
                }
                Mul | Div => format!("({a} {name} {b})"),
                Pow => match b.parse::<f32>() {
                    Ok(2.0) if VARS.contains(&a) => format!("({a} * {a})"),
                    Ok(n) if n.fract() == 0.0 && n % 2.0 == 0.0 => format!("pow(abs({a}), {b})"),
                    Ok(n) if n.fract() != 0.0 => format!("pow({a}, {b})"),
                    _ => format!("self.real_power({a}, {b})"),
                },
                Eq | Ne | Lt | Le | Gt | Ge => format!("(if {a} {name} {b} {{ 1.0 }} else {{ 0.0 }})"),
                Choose => format!("(if {a} != 0.0 {{ {b} }} else {{ {c} }})"),
                Log10 => format!("(log({a}) / 2.302585093)"),
                Ln => format!("log({a})"),
                Hypot => format!("length(vec2({a}, {b}))"),
                Cbrt => format!("self.cube_root({a})"),
                Rem => format!("modf({a}, {b})"),
                Gamma => format!("self.gamma_value({a})"),
                Hash | Fbm => format!("self.{name}(vec2({a}, {b}))"),
                Bulb => format!("self.mandelbulb(vec3({a}, {b}, {c}))"),
                _ => format!("{name}({})", args.join(", ")),
            };
            stack.push(out);
        }
        match stack.len() {
            0 => Err(error(0..0, "Empty expression")),
            1 => Ok(stack.remove(0)),
            n => Ok(format!("vec{n}({})", stack.join(", "))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_targets_and_precedence() {
        let v = Vars { x: 2., t: 257., ..Default::default() };
        for (source, expected) in [
            ("-2^2 + 2^-3", -3.875), ("2^3^2", 512.), ("3x(x+1)(x-1)", 18.),
            ("0x2a + 0o10 + 0b11 + 1e-3", 53.001), ("2pi/τ", 1.),
            ("sum(k,1,4,k^2) + prod(j,1,4,j)", 54.), ("gamma(5)", 24.),
            ("x>1?clamp(-3,0,1):sqrt(-1)", 0.), ("log10(100)+ln(e)", 3.),
            ("mod(-1,4)+fract(-1.75)", 3.25),
        ] {
            let p = compile(source).unwrap();
            assert!((p.eval(&v)[0] - expected).abs() < 1e-9, "{source}");
        }
        let p = compile("(x^2,sin(t),max(x,1))").unwrap();
        assert_eq!(p.channels, 3);
        assert_eq!(p.shader().unwrap(), "vec3((x * x), sin(t), max(x, 1.0))");
        let p = compile_audio("((t>>8)^3) & 7", true).unwrap();
        assert_eq!(p.eval(&v)[0], 2.);
        assert_eq!(compile_audio("sum(k,1,12,sin(tau*k*f*t)/k)", false).unwrap().channels, 1);
    }

    #[test]
    fn complex_values_and_typed_output() {
        let v = Vars { z_re: 1., z_im: 2., ..Default::default() };
        let p = compile_complex("(z^2-1)/(1+i)").unwrap();
        let [x,y,..] = p.eval(&v);
        assert!(x.abs() < 1e-10 && (y-4.0).abs() < 1e-10);
        assert!(p.shader().unwrap().contains("self.cdiv"));
        assert_eq!(compile("abs(3+4i)").unwrap().eval(&v)[0], 5.0);
        assert!(compile_audio("(x,y,z)", false).is_err());
        assert!(compile("mandelbulb(0,0,0)").unwrap().eval(&v)[0] < 0.);
        assert!(compile("mandelbulb(3,0,0)").unwrap().eval(&v)[0] > 0.);
        assert!((0.0..1.0).contains(&compile("fbm(3,1.2)").unwrap().eval(&v)[0]));
    }

    #[test]
    fn diagnostics_and_bounds() {
        assert_eq!(compile("π + oops").unwrap_err().span, 5..9);
        assert_eq!(compile("x + ").unwrap_err().span, 4..4);
        assert_eq!(compile("sin(π) + 1e60").unwrap().shader().unwrap_err().span, 10..14);
        assert_eq!(compile("sin(π) >> 2").unwrap().shader().unwrap_err().span, 8..10);
        for src in ["x);mod.foo()", "1e-", "0xGG", "max(1)", "sin()", "x+🎵",
            "sum(k,1,33,k)", "sum(k,1,32,prod(j,1,32,j+k))", "clamp(0, i, 1)"] {
            assert!(compile(src).is_err(), "{src}");
        }
        assert!(compile(&"(".repeat(200)).is_err());
        assert!(compile_audio("delay(t,1,2)+pluck(f,a)", false).is_err());
    }
}
