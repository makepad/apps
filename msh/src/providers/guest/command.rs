//! The `vm` command line and its `@linux` shorthand.
//!
//! msh's grammar knows neither, so the shell reads these lines itself with
//! the same lexer. The guest program's words are taken literally: nothing is
//! expanded and no shell is involved. Stages after the first `|` are msh's
//! own and keep their source text.

use makepad_msh_core::{
    command,
    lexer::{self, Kind, Token},
    PartKind, SplashFrontEnd,
};

/// What an unknown command does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fallback {
    #[default]
    Off,
    Ask,
    Auto,
}

impl Fallback {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Auto => "auto",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Off, Self::Ask, Self::Auto].into_iter().find(|f| f.name() == name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunSpec {
    pub pty: bool,
    /// A host path, or a guest path under `/workspace`.
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub argv: Vec<String>,
    /// The msh stages the guest's stdout is piped into, as written.
    pub stages: Vec<String>,
}

impl RunSpec {
    /// The msh pipeline that reads the guest's stdout from `pipe`.
    pub fn downstream(&self, pipe: &str) -> String {
        match self.stages.split_first() {
            None => format!("cat < '{pipe}'"),
            Some((first, rest)) => rest.iter().fold(format!("{first} < '{pipe}'"), |line, stage| {
                line + " | " + stage
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmCommand {
    Status,
    Mount(Option<String>),
    Diff,
    Open,
    Fallback(Option<Fallback>),
    Run(RunSpec),
}

pub const USAGE: &str = "vm status | mount [dir] | diff | open | fallback [off|ask|auto] | \
run [--pty] [--cwd dir] [--env K=V]... -- program [args]";

/// The first word of a line, if the line is addressed to the VM.
fn addressed(source: &str) -> bool {
    let head = source.trim_start().split(|c: char| c.is_whitespace() || "|;&<>".contains(c)).next();
    matches!(head, Some("vm" | "@linux"))
}

/// The command on a `vm` or `@linux` line; `None` for every other line.
pub fn parse(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Option<Result<VmCommand, String>> {
    addressed(source).then(|| parse_addressed(source, engine))
}

/// The head of a line that names no msh command, so the fallback may apply.
pub fn unknown_head(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Option<String> {
    if source.trim_start().starts_with('=') || addressed(source) {
        return None;
    }
    let tokens = lexer::lex(source, engine).ok()?;
    let head = tokens.iter().find_map(|t| match &t.kind {
        Kind::Newline => None,
        Kind::Word(word) => Some(word.bare()),
        _ => Some(None),
    })??;
    let known = command(head).is_some() || head == "let" || head.starts_with('@');
    (!known).then(|| head.to_owned())
}

/// A whole unknown command line as the run `@linux` would make of it.
pub fn forwarded(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Result<RunSpec, String> {
    match parse_addressed(&format!("@linux {}", source.trim()), engine)? {
        VmCommand::Run(run) => Ok(run),
        _ => Err(USAGE.into()),
    }
}

/// The literal text of one guest argument.
fn literal(token: &Token) -> Result<String, String> {
    let Kind::Word(word) = &token.kind else {
        return Err("only `|` may follow a VM command; quote other operators to pass them on".into());
    };
    let mut text = String::new();
    for part in &word.parts {
        match &part.kind {
            PartKind::Literal(s) => text.push_str(s),
            PartKind::Ref(_) | PartKind::Island(_) => {
                return Err("quote `$` with single quotes: guest arguments are passed literally".into())
            }
        }
    }
    Ok(text)
}

fn parse_addressed(source: &str, engine: Option<&dyn SplashFrontEnd>) -> Result<VmCommand, String> {
    let tokens = lexer::lex(source, engine)
        .map_err(|diag| format!("{}; quote guest arguments that contain shell syntax", diag.message))?;
    let tokens: Vec<Token> = tokens.into_iter().skip_while(|t| t.kind == Kind::Newline).collect();
    let pipe = tokens.iter().position(|t| t.kind == Kind::Pipe);
    let (guest, rest) = tokens.split_at(pipe.unwrap_or(tokens.len()));
    let mut guest = guest;
    while let Some((last, head)) = guest.split_last() {
        if last.kind != Kind::Newline {
            break;
        }
        guest = head;
    }
    let words = guest.iter().map(literal).collect::<Result<Vec<_>, _>>()?;
    let mut words = words.into_iter().peekable();
    let head = words.next().ok_or(USAGE)?;
    let mut run = RunSpec::default();
    if head == "@linux" {
        run.pty = words.next_if(|w| w == "--pty").is_some();
    } else {
        let sub = words.next().unwrap_or_else(|| "status".into());
        match sub.as_str() {
            "run" | "exec" => loop {
                match words.peek().map(String::as_str) {
                    Some("--pty") => {
                        words.next();
                        run.pty = true;
                    }
                    Some("--cwd") => {
                        words.next();
                        run.cwd = Some(words.next().ok_or("--cwd needs a directory")?);
                    }
                    Some("--env") => {
                        words.next();
                        let pair = words.next().ok_or("--env needs K=V")?;
                        let (key, value) = pair.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or("--env needs K=V")?;
                        run.env.push((key.to_owned(), value.to_owned()));
                    }
                    Some("--") => {
                        words.next();
                        break;
                    }
                    Some(flag) if flag.starts_with('-') => return Err(format!("unknown flag {flag}; put it after `--`")),
                    _ => break,
                }
            },
            other => {
                let args: Vec<String> = words.collect();
                if !rest.is_empty() {
                    return Err(format!("`vm {other}` cannot be piped"));
                }
                return match (other, args.as_slice()) {
                    ("status", []) => Ok(VmCommand::Status),
                    ("diff", []) => Ok(VmCommand::Diff),
                    ("open", []) => Ok(VmCommand::Open),
                    ("mount", []) => Ok(VmCommand::Mount(None)),
                    ("mount", [dir]) => Ok(VmCommand::Mount(Some(dir.clone()))),
                    ("fallback", []) => Ok(VmCommand::Fallback(None)),
                    ("fallback", [mode]) => Fallback::named(mode)
                        .map(|f| VmCommand::Fallback(Some(f)))
                        .ok_or_else(|| "expected off, ask or auto".into()),
                    _ => Err(USAGE.into()),
                };
            }
        }
    }
    run.argv = words.collect();
    if run.argv.is_empty() {
        return Err("no program to run in the VM".into());
    }
    if !rest.is_empty() {
        if run.pty {
            return Err("a --pty run cannot be piped".into());
        }
        run.stages = stages(source, rest)?;
    }
    Ok(VmCommand::Run(run))
}

/// The source of each stage in `tokens`, which begin with a pipe.
fn stages(source: &str, tokens: &[Token]) -> Result<Vec<String>, String> {
    let mut stages = Vec::new();
    for group in tokens.split(|t| t.kind == Kind::Pipe).skip(1) {
        if group.iter().any(|t| matches!(t.kind, Kind::And | Kind::Or | Kind::Semi | Kind::Background)) {
            return Err("a VM pipeline cannot be chained or sent to the background".into());
        }
        let group: Vec<&Token> = group.iter().filter(|t| t.kind != Kind::Newline).collect();
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            return Err("expected a command after `|`".into());
        };
        let text = &source[first.span.start..last.span.end];
        let words: Vec<&str> = text.split_whitespace().collect();
        match words.as_slice() {
            // Guest output is already a stream of lines.
            ["lines"] => {}
            [name @ ("head" | "tail"), count] if count.bytes().all(|b| b.is_ascii_digit()) => {
                stages.push(format!("{name} -n {count}"));
            }
            _ => stages.push(text.to_owned()),
        }
    }
    Ok(stages)
}
