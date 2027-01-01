//! The duck behavior script: a short text that says what the duck does, which of its numbers may be
//! learned, and what a good try is worth.
//!
//! ```text
//! param depth = 0.018 [0.005..0.030]
//! reward height = 4.0
//! yield crouch(depth, 20, 1.0)
//! while duck.feet_down() == 0 { yield balance(1, 1.0) }
//! ```
//!
//! It is compiled to flat operations and run by [`Vm`], a coroutine that goes on by one control step at
//! a time: a `yield` hands a [`Motion`] to the legs for its ticks, and the script continues after it.
//!
//! DOD budget: an [`Op`] is 4 bytes, `Copy`; a step allocates nothing and runs at most [`FUEL`]
//! operations, so that no script can hang whoever runs it.
use super::motion::{Goals, Motion, MotionKind, Mover, Obs};
use std::fmt;

/// Operations that one control step may take. Real scripts take a few dozen.
pub const FUEL: u32 = 4000;
/// As many as the mask of numbers in use has bits.
pub const MOST_PARAMS: usize = 128;
pub const MOST_BYTES: usize = 64 << 10;
const MOST_LOCALS: usize = 32;
const STACK: usize = 32;
/// How deep blocks and brackets nest.
const MOST_DEPTH: u32 = 24;
/// Ticks of one `yield`: a minute.
const MOST_TICKS: f32 = 3000.;

/// What a try is paid for. Each is one number measured on the duck, times the script's own weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Term {
    Height,
    AirTime,
    YawDeg,
    ManualHold,
    OneFootHold,
    LeanDeg,
    Bounce,
    Stability,
    Smoothness,
    Fall,
}

pub const TERMS: usize = 10;

impl Term {
    pub const ALL: [(&'static str, Self); TERMS] = [
        ("height", Self::Height), ("air_time", Self::AirTime), ("yaw_deg", Self::YawDeg), ("manual_hold", Self::ManualHold), ("one_foot_hold", Self::OneFootHold),
        ("lean_deg", Self::LeanDeg), ("bounce", Self::Bounce), ("stability", Self::Stability), ("smoothness", Self::Smoothness), ("fall", Self::Fall),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Tilt,
    Pitch,
    Roll,
    Yaw,
    Height,
    FeetDown,
    LeftFoot,
    RightFoot,
    Speed,
    Tick,
    Fallen,
}

const SENSORS: [(&str, Sensor); 11] = [
    ("tilt", Sensor::Tilt), ("pitch", Sensor::Pitch), ("roll", Sensor::Roll), ("yaw", Sensor::Yaw), ("height", Sensor::Height), ("feet_down", Sensor::FeetDown),
    ("left_foot", Sensor::LeftFoot), ("right_foot", Sensor::RightFoot), ("speed", Sensor::Speed), ("tick", Sensor::Tick), ("fallen", Sensor::Fallen),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Abs,
    Sign,
    Sqrt,
    Sin,
    Cos,
    Min,
    Max,
    Clamp,
}

const FUNCTIONS: [(&str, Function, usize); 8] = [
    ("abs", Function::Abs, 1), ("sign", Function::Sign, 1), ("sqrt", Function::Sqrt, 1), ("sin", Function::Sin, 1), ("cos", Function::Cos, 1),
    ("min", Function::Min, 2), ("max", Function::Max, 2), ("clamp", Function::Clamp, 3),
];

/// One step of the stack machine. Truth is any number but zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Const(u16),
    Param(u8),
    Load(u8),
    Store(u8),
    Sense(Sensor),
    Call(Function),
    Neg,
    Not,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Less,
    LessEq,
    Equal,
    And,
    Or,
    Jump(u16),
    /// Takes a number, and jumps where that is zero.
    JumpUnless(u16),
    Yield(MotionKind),
    End,
}
const _: () = assert!(size_of::<Op>() <= 4 && !std::mem::needs_drop::<Op>());

/// A number that the trainer may turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Box<str>,
    pub default: f32,
    pub low: f32,
    pub high: f32,
}

impl Param {
    /// The number that 16 bits stand for. What is trained, checked and sent is always one of these.
    pub fn value(&self, packed: i16) -> f32 {
        let share = (f32::from(packed.max(-i16::MAX)) + f32::from(i16::MAX)) / (2. * f32::from(i16::MAX));
        self.low + share * (self.high - self.low)
    }

    pub fn pack(&self, value: f32) -> i16 {
        self.pack_share((value - self.low) / (self.high - self.low))
    }

    /// The place between the lowest and the highest, from 0 to 1.
    pub fn pack_share(&self, share: f32) -> i16 {
        ((share.clamp(0., 1.) * 2. - 1.) * f32::from(i16::MAX)).round() as i16
    }

    pub fn share(&self, packed: i16) -> f32 {
        (self.value(packed) - self.low) / (self.high - self.low)
    }
}

/// A compiled script.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub ops: Vec<Op>,
    /// The line of each operation, from 1.
    lines: Vec<u16>,
    consts: Vec<f32>,
    pub params: Vec<Param>,
    /// The weight of each [`Term`], a penalty's below zero.
    pub weights: [f32; TERMS],
}

impl Program {
    pub fn compile(text: &str) -> Result<Self, ScriptError> {
        if text.len() > MOST_BYTES {
            return Err(ScriptError { line: 1, why: "the script is too long".into() });
        }
        let tokens = tokens(text)?;
        let mut parser = Parser { tokens: &tokens, at: 0, program: Self::default(), locals: Vec::new(), depth: 0, brackets: 0, stack: 0, breaks: Vec::new(), loops: 0 };
        parser.block(false)?;
        let line = parser.line();
        parser.emit(Op::End, line)?;
        let program = parser.program;
        if !program.ops.iter().any(|op| matches!(op, Op::Yield(_))) {
            return Err(ScriptError { line: 1, why: "nothing moves yet: add a motion, as in `yield balance(50, 1.0)`".into() });
        }
        Ok(program)
    }

    /// The parameters as they are written in the script.
    pub fn defaults(&self) -> Vec<i16> {
        self.params.iter().map(|param| param.pack(param.default)).collect()
    }

    /// The numbers of a set of packed ones, in `out`.
    pub fn values_into(&self, packed: &[i16], out: &mut [f32; MOST_PARAMS]) {
        for ((out, param), packed) in out.iter_mut().zip(&self.params).zip(packed) {
            *out = param.value(*packed);
        }
    }

    /// The motions that the script can ask for.
    pub fn motions(&self) -> impl Iterator<Item = MotionKind> + '_ {
        self.ops.iter().filter_map(|op| if let Op::Yield(kind) = op { Some(*kind) } else { None })
    }

    /// The numbers that are written into the script and are not learned.
    pub fn fixed(&self) -> &[f32] {
        &self.consts
    }

    /// The behavior as a robot would take it: the operations, the fixed numbers and the learned ones.
    /// Names, lines and rewards stay here.
    pub fn pack(&self, packed: &[i16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 10 * self.params.len() + 4 * self.consts.len() + 3 * self.ops.len());
        out.extend_from_slice(b"DKB1");
        out.push(self.params.len() as u8);
        out.extend_from_slice(&(self.consts.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.ops.len() as u16).to_le_bytes());
        for (param, packed) in self.params.iter().zip(packed) {
            out.extend_from_slice(&param.low.to_le_bytes());
            out.extend_from_slice(&param.high.to_le_bytes());
            out.extend_from_slice(&packed.to_le_bytes());
        }
        self.consts.iter().for_each(|value| out.extend_from_slice(&value.to_le_bytes()));
        for op in &self.ops {
            let (tag, wide, operand) = match *op {
                Op::Const(i) => (0, true, i),
                Op::Jump(to) => (1, true, to),
                Op::JumpUnless(to) => (2, true, to),
                Op::Param(i) => (3, false, i.into()),
                Op::Load(i) => (4, false, i.into()),
                Op::Store(i) => (5, false, i.into()),
                Op::Sense(sensor) => (6, false, sensor as u16),
                Op::Call(function) => (7, false, function as u16),
                Op::Yield(kind) => (8, false, kind as u16),
                simple => {
                    out.push(9 + SIMPLE.iter().position(|op| *op == simple).unwrap_or(0) as u8);
                    continue;
                }
            };
            out.push(tag);
            out.extend_from_slice(&operand.to_le_bytes()[..if wide { 2 } else { 1 }]);
        }
        out
    }
}

/// The operations without an operand, in the order of their tags.
const SIMPLE: [Op; 13] = [Op::End, Op::Neg, Op::Not, Op::Add, Op::Sub, Op::Mul, Op::Div, Op::Rem, Op::Less, Op::LessEq, Op::Equal, Op::And, Op::Or];

/// What is wrong with a script, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    pub line: usize,
    pub why: String,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line {}: {}", self.line, self.why)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token<'a> {
    Word(&'a str),
    Number(f32),
    Mark(&'static str),
    End,
}

const MARKS: [&str; 26] = ["..", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "!", "=", "(", ")", "{", "}", "[", "]", ",", ".", ";", ":"];

fn tokens(text: &str) -> Result<Vec<(Token<'_>, usize)>, ScriptError> {
    let mut out = Vec::new();
    let mut last = 1;
    for (i, whole) in text.lines().enumerate() {
        let line = i + 1;
        last = line;
        if line >= usize::from(u16::MAX) {
            return Err(ScriptError { line, why: "the script has too many lines".into() });
        }
        let cut = [whole.find('#'), whole.find("//")].into_iter().flatten().min().unwrap_or(whole.len());
        let mut rest = whole[..cut].trim_start();
        while let Some(first) = rest.chars().next() {
            let len = if first.is_ascii_alphabetic() || first == '_' {
                let len = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
                out.push((Token::Word(&rest[..len]), line));
                len
            } else if first.is_ascii_digit() {
                // `0..8` is a range and not the number `0.`.
                let digits = |from: usize| rest[from..].find(|c: char| !c.is_ascii_digit()).map_or(rest.len(), |len| from + len);
                let mut len = digits(0);
                if rest[len..].starts_with('.') && rest[len + 1..].starts_with(|c: char| c.is_ascii_digit()) {
                    len = digits(len + 1);
                }
                let number = rest[..len].parse::<f32>().ok().filter(|number| number.is_finite());
                out.push((Token::Number(number.ok_or_else(|| ScriptError { line, why: format!("`{}` is too large", &rest[..len]) })?), line));
                len
            } else {
                let Some(mark) = MARKS.into_iter().find(|mark| rest.starts_with(mark)) else {
                    return Err(ScriptError { line, why: format!("`{first}` means nothing here") });
                };
                out.push((Token::Mark(mark), line));
                mark.len()
            };
            rest = rest[len..].trim_start();
        }
    }
    out.push((Token::End, last));
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [(Token<'a>, usize)],
    at: usize,
    program: Program,
    /// The names in reach, each at its place in the machine.
    locals: Vec<&'a str>,
    depth: u32,
    /// Open brackets: within them an expression goes on over the line's end.
    brackets: u32,
    /// How many numbers wait on the machine's stack.
    stack: usize,
    /// Jumps out of the loops around here, still to be pointed at their ends.
    breaks: Vec<usize>,
    loops: u32,
}

/// The operators by how tightly they bind, the loosest first.
const LEVELS: [&[&str]; 5] = [&["or", "||"], &["and", "&&"], &["==", "!=", "<", ">", "<=", ">="], &["+", "-"], &["*", "/", "%"]];

impl<'a> Parser<'a> {
    fn peek(&self) -> Token<'a> {
        self.tokens[self.at].0
    }

    fn line(&self) -> usize {
        self.tokens[self.at].1
    }

    fn next(&mut self) -> Token<'a> {
        let token = self.peek();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    fn fail<T>(&self, why: impl Into<String>) -> Result<T, ScriptError> {
        // At a line's end what is missing is missing there, not on the next line.
        Err(ScriptError { line: self.line(), why: why.into() })
    }

    fn is(&self, mark: &str) -> bool {
        matches!(self.peek(), Token::Mark(next) | Token::Word(next) if next == mark)
    }

    fn take(&mut self, mark: &str) -> bool {
        let is = self.is(mark);
        if is {
            self.next();
        }
        is
    }

    fn expect(&mut self, mark: &str) -> Result<(), ScriptError> {
        if self.take(mark) { Ok(()) } else { self.fail(format!("expected `{mark}`, found {}", self.found())) }
    }

    fn found(&self) -> String {
        match self.peek() {
            Token::Word(word) => format!("`{word}`"),
            Token::Number(number) => format!("`{number}`"),
            Token::Mark(mark) => format!("`{mark}`"),
            Token::End => "the end of the script".into(),
        }
    }

    fn word(&mut self, what: &str) -> Result<&'a str, ScriptError> {
        match self.peek() {
            Token::Word(word) => {
                self.next();
                Ok(word)
            }
            _ => self.fail(format!("expected {what}, found {}", self.found())),
        }
    }

    /// A plain number with its sign, as `param` and `reward` take it.
    fn literal(&mut self) -> Result<f32, ScriptError> {
        let sign = if self.take("-") { -1. } else { 1. };
        match self.peek() {
            Token::Number(number) => {
                self.next();
                Ok(sign * number)
            }
            _ => self.fail(format!("expected a number, found {}", self.found())),
        }
    }

    fn emit(&mut self, op: Op, line: usize) -> Result<usize, ScriptError> {
        let (takes, gives) = match op {
            Op::Const(_) | Op::Param(_) | Op::Load(_) | Op::Sense(_) => (0, 1),
            Op::Store(_) | Op::JumpUnless(_) => (1, 0),
            Op::Call(function) => (FUNCTIONS[function as usize].2, 1),
            Op::Neg | Op::Not => (1, 1),
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem | Op::Less | Op::LessEq | Op::Equal | Op::And | Op::Or => (2, 1),
            Op::Yield(kind) => (kind.arguments().len(), 0),
            Op::Jump(_) | Op::End => (0, 0),
        };
        self.stack = self.stack - takes + gives;
        if self.stack > STACK {
            return Err(ScriptError { line, why: "this expression is too long; split it with `let`".into() });
        }
        let at = self.program.ops.len();
        if at >= usize::from(u16::MAX) {
            return Err(ScriptError { line, why: "the script is too long".into() });
        }
        self.program.ops.push(op);
        self.program.lines.push(line as u16);
        Ok(at)
    }

    fn number(&mut self, value: f32, line: usize) -> Result<(), ScriptError> {
        let consts = &mut self.program.consts;
        let at = consts.iter().position(|known| known.to_bits() == value.to_bits()).unwrap_or_else(|| {
            consts.push(value);
            consts.len() - 1
        });
        self.emit(Op::Const(at as u16), line).map(|_| ())
    }

    fn here(&self) -> u16 {
        self.program.ops.len() as u16
    }

    /// Points the jump at `from` to the operation that comes next.
    fn land(&mut self, from: usize) {
        let to = self.here();
        if let Op::Jump(at) | Op::JumpUnless(at) = &mut self.program.ops[from] {
            *at = to;
        }
    }

    fn new_local(&mut self, name: &'a str) -> Result<u8, ScriptError> {
        if self.locals.len() >= MOST_LOCALS {
            return self.fail(format!("more than {MOST_LOCALS} names at once"));
        }
        self.locals.push(name);
        Ok(self.locals.len() as u8 - 1)
    }

    fn local(&self, name: &str) -> Option<u8> {
        self.locals.iter().rposition(|local| *local == name).map(|at| at as u8)
    }

    fn param(&self, name: &str) -> Option<u8> {
        self.program.params.iter().position(|param| *param.name == *name).map(|at| at as u8)
    }

    fn deeper(&mut self) -> Result<(), ScriptError> {
        self.depth += 1;
        if self.depth > MOST_DEPTH { self.fail("too many brackets inside each other") } else { Ok(()) }
    }

    /// Statements up to the closing bracket, or up to the end of the script.
    fn block(&mut self, is_inner: bool) -> Result<(), ScriptError> {
        self.deeper()?;
        let names = self.locals.len();
        if is_inner {
            self.expect("{")?;
        }
        loop {
            if self.peek() == Token::End {
                if is_inner {
                    return self.fail("a `}` is missing");
                }
                break;
            }
            if self.is("}") {
                if !is_inner {
                    return self.fail("this `}` closes nothing");
                }
                self.next();
                break;
            }
            self.statement()?;
            self.take(";");
        }
        self.locals.truncate(names);
        self.depth -= 1;
        Ok(())
    }

    fn statement(&mut self) -> Result<(), ScriptError> {
        let line = self.line();
        let word = self.word("a statement")?;
        match word {
            "param" => self.declare_param(),
            "reward" | "penalty" => {
                let name = self.word("what is rewarded")?;
                let Some((_, term)) = Term::ALL.into_iter().find(|(known, _)| *known == name) else {
                    return Err(ScriptError { line, why: format!("nobody measures `{name}`; there is {}", list(Term::ALL.iter().map(|(name, _)| *name))) });
                };
                self.expect("=")?;
                let weight = self.literal()?;
                self.program.weights[term as usize] = if word == "penalty" { -weight } else { weight };
                Ok(())
            }
            "let" => {
                let name = self.word("a name")?;
                if name == "duck" || self.param(name).is_some() {
                    return Err(ScriptError { line, why: format!("`{name}` already has a meaning") });
                }
                self.expect("=")?;
                self.expression()?;
                let at = self.new_local(name)?;
                self.emit(Op::Store(at), line).map(|_| ())
            }
            "if" => self.branch(line),
            "while" => {
                let top = self.here();
                self.expression()?;
                let out = self.emit(Op::JumpUnless(0), line)?;
                self.round(out, |parser| parser.emit(Op::Jump(top), line).map(|_| ()))
            }
            "for" => self.count(line),
            "break" => {
                if self.loops == 0 {
                    return Err(ScriptError { line, why: "`break` is outside of a loop".into() });
                }
                let jump = self.emit(Op::Jump(0), line)?;
                self.breaks.push(jump);
                Ok(())
            }
            "yield" => {
                let name = self.word("a motion")?;
                let Some(kind) = MotionKind::ALL.into_iter().find(|kind| kind.name() == name) else {
                    return Err(ScriptError { line, why: format!("there is no motion `{name}`; there is {}", list(MotionKind::ALL.iter().map(|kind| kind.name()))) });
                };
                self.arguments(name, kind.arguments(), line)?;
                self.emit(Op::Yield(kind), line).map(|_| ())
            }
            name => {
                if !self.take("=") {
                    return Err(ScriptError { line, why: format!("`{name}` is no statement; a motion is asked for with `yield`") });
                }
                let Some(at) = self.local(name) else {
                    let why = if self.param(name).is_some() { format!("`{name}` is a parameter: only the trainer changes it") } else { format!("`{name}` is not known yet; write `let {name} = …`") };
                    return Err(ScriptError { line, why });
                };
                self.expression()?;
                self.emit(Op::Store(at), line).map(|_| ())
            }
        }
    }

    fn declare_param(&mut self) -> Result<(), ScriptError> {
        let line = self.line();
        let fail = |why: String| Err(ScriptError { line, why });
        let name = self.word("the parameter's name")?;
        if name == "duck" || self.param(name).is_some() || self.local(name).is_some() {
            return fail(format!("`{name}` already has a meaning"));
        }
        if self.program.params.len() >= MOST_PARAMS {
            return fail(format!("more than {MOST_PARAMS} parameters"));
        }
        self.expect("=")?;
        let default = self.literal()?;
        self.expect("[")?;
        let low = self.literal()?;
        self.expect("..")?;
        let high = self.literal()?;
        self.expect("]")?;
        if low >= high || !(high - low).is_finite() {
            return fail(format!("the range of `{name}` is empty: {low} must be less than {high}"));
        }
        if !(low..=high).contains(&default) {
            return fail(format!("`{name}` starts at {default}, outside of its range {low}..{high}"));
        }
        self.program.params.push(Param { name: name.into(), default, low, high });
        Ok(())
    }

    fn branch(&mut self, line: usize) -> Result<(), ScriptError> {
        self.deeper()?;
        self.expression()?;
        let other = self.emit(Op::JumpUnless(0), line)?;
        self.block(true)?;
        if self.take("else") {
            let end = self.emit(Op::Jump(0), line)?;
            self.land(other);
            let line = self.line();
            if self.take("if") { self.branch(line)? } else { self.block(true)? }
            self.land(end);
        } else {
            self.land(other);
        }
        self.depth -= 1;
        Ok(())
    }

    /// A loop's body, what leads back to its top, and its end, where `out` and every `break` go.
    fn round(&mut self, out: usize, back: impl FnOnce(&mut Self) -> Result<(), ScriptError>) -> Result<(), ScriptError> {
        let breaks = self.breaks.len();
        self.loops += 1;
        self.block(true)?;
        self.loops -= 1;
        back(self)?;
        self.land(out);
        for jump in self.breaks.split_off(breaks) {
            self.land(jump);
        }
        Ok(())
    }

    fn count(&mut self, line: usize) -> Result<(), ScriptError> {
        let names = self.locals.len();
        let name = self.word("the counter's name")?;
        if name == "duck" || self.param(name).is_some() {
            return Err(ScriptError { line, why: format!("`{name}` already has a meaning") });
        }
        self.expect("in")?;
        self.expression()?;
        self.expect("..")?;
        // Both ends are worked out before the counter has its name.
        self.expression()?;
        // No script can write these names.
        let (counter, end, shown) = (self.new_local("")?, self.new_local("")?, self.new_local(name)?);
        self.emit(Op::Store(end), line)?;
        self.emit(Op::Store(counter), line)?;
        let top = self.here();
        self.emit(Op::Load(counter), line)?;
        self.emit(Op::Load(end), line)?;
        self.emit(Op::Less, line)?;
        let out = self.emit(Op::JumpUnless(0), line)?;
        // The body has a copy: whatever it does to that, the loop ends.
        self.emit(Op::Load(counter), line)?;
        self.emit(Op::Store(shown), line)?;
        self.round(out, |parser| {
            parser.emit(Op::Load(counter), line)?;
            parser.number(1., line)?;
            parser.emit(Op::Add, line)?;
            parser.emit(Op::Store(counter), line)?;
            parser.emit(Op::Jump(top), line).map(|_| ())
        })?;
        self.locals.truncate(names);
        Ok(())
    }

    fn arguments(&mut self, name: &str, wanted: &[&str], line: usize) -> Result<(), ScriptError> {
        self.expect("(")?;
        self.brackets += 1;
        let mut count = 0;
        while !self.is(")") {
            if count > 0 {
                self.expect(",")?;
            }
            self.expression()?;
            count += 1;
            if count > wanted.len() {
                break;
            }
        }
        if count != wanted.len() {
            return Err(ScriptError { line, why: format!("`{name}` takes ({})", wanted.join(", ")) });
        }
        self.brackets -= 1;
        self.expect(")")
    }

    fn expression(&mut self) -> Result<(), ScriptError> {
        self.deeper()?;
        self.level(0)?;
        self.depth -= 1;
        Ok(())
    }

    fn level(&mut self, level: usize) -> Result<(), ScriptError> {
        let Some(operators) = LEVELS.get(level) else { return self.unary() };
        self.level(level + 1)?;
        loop {
            // A new line begins a new statement, unless a bracket is open.
            let goes_on = self.brackets > 0 || self.at > 0 && self.tokens[self.at - 1].1 == self.line();
            let Some(operator) = operators.iter().find(|operator| goes_on && self.is(operator)) else { return Ok(()) };
            let line = self.line();
            self.next();
            self.level(level + 1)?;
            let ops: &[Op] = match *operator {
                "or" | "||" => &[Op::Or],
                "and" | "&&" => &[Op::And],
                "==" => &[Op::Equal],
                "!=" => &[Op::Equal, Op::Not],
                "<" => &[Op::Less],
                "<=" => &[Op::LessEq],
                ">" => &[Op::LessEq, Op::Not],
                ">=" => &[Op::Less, Op::Not],
                "+" => &[Op::Add],
                "-" => &[Op::Sub],
                "*" => &[Op::Mul],
                "/" => &[Op::Div],
                _ => &[Op::Rem],
            };
            for op in ops {
                self.emit(*op, line)?;
            }
        }
    }

    fn unary(&mut self) -> Result<(), ScriptError> {
        let line = self.line();
        self.deeper()?;
        if self.take("-") {
            self.unary()?;
            self.emit(Op::Neg, line)?;
        } else if self.take("!") || self.take("not") {
            self.unary()?;
            self.emit(Op::Not, line)?;
        } else {
            self.value(line)?;
        }
        self.depth -= 1;
        Ok(())
    }

    fn value(&mut self, line: usize) -> Result<(), ScriptError> {
        if self.take("(") {
            self.brackets += 1;
            self.expression()?;
            self.brackets -= 1;
            return self.expect(")");
        }
        if let Token::Number(number) = self.peek() {
            self.next();
            return self.number(number, line);
        }
        let name = self.word("a number, a name or a sensor")?;
        if name == "duck" {
            self.expect(".")?;
            let name = self.word("a sensor")?;
            let Some((_, sensor)) = SENSORS.into_iter().find(|(known, _)| *known == name) else {
                return Err(ScriptError { line, why: format!("the duck has no `{name}()`; it has {}", list(SENSORS.iter().map(|(name, _)| *name))) });
            };
            self.arguments(name, &[], line)?;
            return self.emit(Op::Sense(sensor), line).map(|_| ());
        }
        if let Some(at) = self.local(name) {
            return self.emit(Op::Load(at), line).map(|_| ());
        }
        if let Some(at) = self.param(name) {
            return self.emit(Op::Param(at), line).map(|_| ());
        }
        match name {
            "true" => return self.number(1., line),
            "false" => return self.number(0., line),
            "pi" => return self.number(std::f32::consts::PI, line),
            _ => {}
        }
        let Some((_, function, count)) = FUNCTIONS.into_iter().find(|(known, _, _)| *known == name) else {
            return Err(ScriptError { line, why: format!("`{name}` is not known here") });
        };
        self.arguments(name, &["a", "b", "c"][..count], line)?;
        self.emit(Op::Call(function), line).map(|_| ())
    }
}

fn list(names: impl Iterator<Item = &'static str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// How a run is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    #[default]
    Runs,
    /// The script is through. The duck keeps its balance from here on.
    Done,
    /// It fell or was stopped: no torque any more.
    Aborted,
    /// This line ran on and on without a `yield`, or gave a motion what is no number.
    Stuck(u16),
}

/// One run of a [`Program`].
#[derive(Clone, Copy, Debug)]
pub struct Vm {
    at: usize,
    stack: [f32; STACK],
    locals: [f32; MOST_LOCALS],
    tick: u32,
    pub mover: Mover,
    /// The line whose motion runs now.
    pub line: u16,
    /// The parameters that were read for that motion, each a bit.
    pub used: u128,
    pub progress: Progress,
}
const _: () = assert!(size_of::<Vm>() <= 768 && !std::mem::needs_drop::<Vm>());

impl Default for Vm {
    fn default() -> Self {
        Self { at: 0, stack: [0.; STACK], locals: [0.; MOST_LOCALS], tick: 0, mover: Mover::default(), line: 0, used: 0, progress: Progress::Runs }
    }
}

impl Vm {
    /// Ends the run with the torque off. Nothing starts it again.
    pub fn stop(&mut self) {
        self.progress = Progress::Aborted;
    }

    /// One control step: what the joints are to do now. `params` are the numbers of this `program`.
    pub fn step(&mut self, program: &Program, params: &[f32; MOST_PARAMS], obs: &Obs) -> Goals {
        if obs.fallen && self.progress != Progress::Aborted {
            self.stop();
        }
        if self.progress == Progress::Runs && self.mover.is_through() {
            self.think(program, params, obs);
        }
        if self.progress == Progress::Aborted {
            (self.line, self.used) = (0, 0);
            return Goals::LIMP;
        }
        if self.progress != Progress::Runs {
            (self.line, self.used) = (0, 0);
            self.mover.rest();
        }
        self.tick += 1;
        self.mover.step(obs)
    }

    /// Runs the script up to its next motion.
    fn think(&mut self, program: &Program, params: &[f32; MOST_PARAMS], obs: &Obs) {
        let (mut top, mut used) = (0, 0u128);
        for _ in 0..FUEL {
            let (at, line) = (self.at, program.lines[self.at]);
            self.at += 1;
            let mut push = |stack: &mut [f32; STACK], value: f32| {
                stack[top] = value;
                top += 1;
            };
            match program.ops[at] {
                Op::Const(i) => push(&mut self.stack, program.consts[usize::from(i)]),
                Op::Param(i) => {
                    used |= 1 << i;
                    push(&mut self.stack, params[usize::from(i)]);
                }
                Op::Load(i) => push(&mut self.stack, self.locals[usize::from(i)]),
                Op::Sense(sensor) => {
                    let value = self.sense(sensor, obs);
                    push(&mut self.stack, value);
                }
                Op::Store(i) => {
                    top -= 1;
                    self.locals[usize::from(i)] = self.stack[top];
                }
                Op::Jump(to) => self.at = to.into(),
                Op::JumpUnless(to) => {
                    top -= 1;
                    if self.stack[top] == 0. {
                        self.at = to.into();
                    }
                }
                Op::Neg => self.stack[top - 1] = -self.stack[top - 1],
                Op::Not => self.stack[top - 1] = f32::from(self.stack[top - 1] == 0.),
                Op::Call(function) => {
                    top -= FUNCTIONS[function as usize].2 - 1;
                    let [a, b, c] = [0, 1, 2].map(|i| self.stack.get(top - 1 + i).copied().unwrap_or(0.));
                    self.stack[top - 1] = match function {
                        Function::Abs => a.abs(),
                        Function::Sign => if a == 0. { 0. } else { a.signum() },
                        Function::Sqrt => a.max(0.).sqrt(),
                        Function::Sin => a.sin(),
                        Function::Cos => a.cos(),
                        Function::Min => a.min(b),
                        Function::Max => a.max(b),
                        Function::Clamp => a.min(c).max(b),
                    };
                }
                Op::Yield(kind) => {
                    top -= kind.arguments().len();
                    let mut motion = Motion { kind, args: [0.; 7] };
                    motion.args[..kind.arguments().len()].copy_from_slice(&self.stack[top..top + kind.arguments().len()]);
                    if motion.args.iter().any(|arg| !arg.is_finite()) {
                        self.progress = Progress::Stuck(line);
                        return;
                    }
                    (self.line, self.used) = (line, used);
                    return self.mover.begin(motion, MOST_TICKS);
                }
                Op::End => {
                    self.progress = Progress::Done;
                    return;
                }
                op => {
                    top -= 1;
                    let (a, b) = (self.stack[top - 1], self.stack[top]);
                    self.stack[top - 1] = match op {
                        Op::Add => a + b,
                        Op::Sub => a - b,
                        Op::Mul => a * b,
                        Op::Div => a / b,
                        Op::Rem => a.rem_euclid(b),
                        Op::Less => f32::from(a < b),
                        Op::LessEq => f32::from(a <= b),
                        Op::Equal => f32::from(a == b),
                        Op::And => f32::from(a != 0. && b != 0.),
                        _ => f32::from(a != 0. || b != 0.),
                    };
                }
            }
        }
        self.progress = Progress::Stuck(program.lines[self.at.min(program.lines.len() - 1)]);
    }

    fn sense(&self, sensor: Sensor, obs: &Obs) -> f32 {
        match sensor {
            Sensor::Tilt => obs.tilt,
            Sensor::Pitch => obs.pitch,
            Sensor::Roll => obs.roll,
            Sensor::Yaw => obs.yaw,
            Sensor::Height => obs.height,
            Sensor::FeetDown => f32::from(u8::from(obs.feet[0]) + u8::from(obs.feet[1])),
            Sensor::LeftFoot => f32::from(obs.feet[0]),
            Sensor::RightFoot => f32::from(obs.feet[1]),
            Sensor::Speed => obs.speed,
            Sensor::Tick => self.tick as f32,
            Sensor::Fallen => f32::from(obs.fallen),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What a robot would read out of the bytes: the operations, the fixed numbers and the learned ones.
    pub fn unpack(bytes: &[u8]) -> Option<(Vec<Op>, Vec<f32>, Vec<f32>)> {
        let mut rest = bytes.strip_prefix(b"DKB1")?;
        let mut take = |count: usize| {
            let (taken, left) = rest.split_at_checked(count)?;
            rest = left;
            Some(taken)
        };
        let params = usize::from(take(1)?[0]);
        let mut word = || Some(u16::from_le_bytes(take(2)?.try_into().ok()?));
        let (consts, count) = (word()?, word()?);
        let float = |bytes: &[u8]| f32::from_le_bytes(bytes.try_into().unwrap());
        let mut values = Vec::new();
        for _ in 0..params {
            let param = Param { name: "".into(), default: 0., low: float(take(4)?), high: float(take(4)?) };
            values.push(param.value(i16::from_le_bytes(take(2)?.try_into().ok()?)));
        }
        let consts = (0..consts).map(|_| take(4).map(float)).collect::<Option<_>>()?;
        let mut ops = Vec::new();
        for _ in 0..count {
            let tag = take(1)?[0];
            let operand = match tag {
                0..=2 => u16::from_le_bytes(take(2)?.try_into().ok()?),
                3..=8 => take(1)?[0].into(),
                _ => 0,
            };
            let (small, i) = (operand as u8, usize::from(operand));
            ops.push(match tag {
                0 => Op::Const(operand),
                1 => Op::Jump(operand),
                2 => Op::JumpUnless(operand),
                3 => Op::Param(small),
                4 => Op::Load(small),
                5 => Op::Store(small),
                6 => Op::Sense(SENSORS[i].1),
                7 => Op::Call(FUNCTIONS[i].1),
                8 => Op::Yield(MotionKind::ALL[i]),
                _ => SIMPLE[usize::from(tag) - 9],
            });
        }
        rest.is_empty().then_some((ops, consts, values))
    }
}
