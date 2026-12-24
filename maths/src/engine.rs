//! Keeps the values of the open book up to date, beside the UI: on a thread of its own, or where a browser gives none,
//! a step per frame on the page.
//!
//! The UI hands over whole documents and the newest wins; back come the blocks whose values are new, ready to draw. A
//! book opens picture by picture, so its first page is there before its last is computed.

use crate::controls::{stepped, value_node};
use crate::figure::{short, Figure};
use crate::kernels::{registry, stats, KernelLinker, Stats};
use makepad_maths_core::cas::simplify::Verdict;
use makepad_maths_core::doc::{Block, BlockId, BlockKind, Book, Control, Document, Outcome, Problem};
use makepad_maths_core::expr::{numeric::to_real, Evidence};
use makepad_maths_core::graphics::plots_media::{self, Manipulate, Setting};
use makepad_maths_core::num::uom::ScalarVal;
use makepad_maths_core::splash::Stop;
use makepad_maths_core::syntax::{printer, typeset, SyntaxKind, SyntaxNode};
use makepad_maths_core::{Expr, MathsError, Registry};
use makepad_widgets::makepad_latex_math::MathNode;
use makepad_widgets::makepad_platform::monotonic_seconds;
use makepad_widgets::*;
use std::collections::HashSet;
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;

/// What a block shows below its text.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub answer: Answer,
    pub proof: Option<Proof>,
    /// What went wrong, or stayed undone.
    pub trouble: Option<String>,
    /// For each line of a claim; `None` for a line that claims nothing.
    pub steps: Vec<Option<Proof>>,
    /// The controls of a `manipulate`.
    pub knobs: Vec<Knob>,
}

/// A parameter with a slider of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    pub name: String,
    pub value: f64,
    pub control: Control,
    /// What the whole numbers stand for, where it is a choice.
    pub choices: Vec<String>,
}

impl Knob {
    fn new(c: &plots_media::Control) -> Knob {
        let name = match &c.label {
            Some(Expr::Str(label)) => label.to_string(),
            Some(label) => printer::to_text(label),
            None => c.name.name().into(),
        };
        let (value, control, choices) = match &c.setting {
            Setting::Between { from, to, step } => (to_real(&c.initial).unwrap_or(*from), Control { min: *from, max: *to, step: *step }, Vec::new()),
            Setting::Choice(all) => {
                let value = all.iter().position(|x| *x == c.initial).unwrap_or(0);
                (value as f64, Control { min: 0.0, max: all.len().max(2) as f64 - 1.0, step: Some(1.0) }, all.iter().map(printer::to_text).collect())
            }
        };
        Knob { name, value, control, choices }
    }

    /// A value as it goes into the text.
    pub fn text(&self, value: f64) -> String {
        self.choices.get(value.round() as usize).cloned().unwrap_or_else(|| stepped(&self.control, value))
    }
}

#[derive(Clone, Debug, Default)]
pub enum Answer {
    #[default]
    None,
    Figure(Arc<Figure>),
    /// With its text, for where it is too wide to be set.
    Formula(MathNode, String),
    /// For a value too long to read.
    Text(String),
}

/// How sure an answer is, and what it rests on.
#[derive(Clone, Debug, PartialEq)]
pub struct Proof {
    pub evidence: Evidence,
    pub notes: Vec<String>,
}

/// A row of the table of names.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub block: BlockId,
    pub name: String,
    pub kind: String,
    pub value: String,
    pub uses: Vec<String>,
    pub used_by: Vec<String>,
}

/// What the engine has to tell.
#[derive(Clone, Debug)]
pub struct News {
    /// Which opened book this is about.
    pub book: u64,
    /// The document's revision the values belong to.
    pub revision: u64,
    pub changed: Vec<(BlockId, Arc<Shown>)>,
    pub symbols: Vec<Symbol>,
    pub stats: Stats,
    /// How long the last step took.
    pub seconds: f64,
    /// Nothing more to come for this revision.
    pub done: bool,
}

struct Job {
    book: u64,
    document: Document,
}

/// How many parts an expression has, counted up to `limit`.
fn size(e: &Expr, limit: usize) -> usize {
    let mut n = match e {
        Expr::PackedF64(_, v) => v.len(),
        Expr::PackedC64(_, v) => v.len(),
        Expr::PackedI64(_, v) => v.len(),
        _ => 1,
    };
    e.any_child(&mut |c| {
        if n < limit {
            n += size(c, limit - n);
        }
        n >= limit
    });
    n
}

fn length(e: &Expr) -> Option<usize> {
    match e {
        Expr::PackedF64(shape, _) | Expr::PackedC64(shape, _) | Expr::PackedI64(shape, _) => shape.first().copied(),
        _ => e.args_of("List").map(<[Expr]>::len),
    }
}

fn text_of(e: &Expr, limit: usize) -> String {
    if size(e, 400) >= 400 {
        return length(e).map_or_else(|| "long".into(), |n| format!("{n} items"));
    }
    let text = match e {
        Expr::Real(x) => short(*x),
        _ => printer::to_text(&rounded(e)),
    };
    clipped(text, limit)
}

fn clipped(text: String, limit: usize) -> String {
    if text.chars().count() > limit { text.chars().take(limit - 1).chain(['…']).collect() } else { text }
}

/// Machine numbers to the eight digits a reader wants. Copying an answer gives all of them.
fn rounded(e: &Expr) -> Expr {
    let eight = |x: f64| format!("{x:.7e}").parse().unwrap_or(x);
    match e {
        Expr::Real(x) => Expr::Real(eight(*x)),
        Expr::Complex(re, im) => Expr::Complex(eight(*re), eight(*im)),
        Expr::PackedF64(shape, data) => Expr::PackedF64(shape.clone(), data.iter().map(|x| eight(*x)).collect()),
        Expr::PackedC64(shape, data) => Expr::PackedC64(shape.clone(), data.iter().map(|(re, im)| (eight(*re), eight(*im))).collect()),
        Expr::Quantity(q) => {
            let mut q = q.clone();
            if let ScalarVal::Real(x) = &mut q.value {
                *x = eight(*x);
            }
            Expr::Quantity(q)
        }
        _ => e.map_children(&mut rounded),
    }
}

fn kind_of(e: &Expr) -> String {
    match e {
        Expr::Int(_) => "integer".into(),
        Expr::Rat(_) => "exact".into(),
        Expr::Real(_) => "real".into(),
        Expr::Complex(..) => "complex".into(),
        Expr::Interval(_) => "interval".into(),
        Expr::Quantity(q) => q.unit_hint.as_ref().map_or_else(|| q.dim.to_string(), ToString::to_string),
        Expr::Bool(_) => "truth".into(),
        Expr::Str(_) => "text".into(),
        Expr::Graphic(_) => "picture".into(),
        _ => length(e).map_or_else(|| "expression".into(), |n| format!("list of {n}")),
    }
}

/// What the pill of an answer says.
pub fn word(e: Evidence) -> &'static str {
    match e {
        Evidence::Proved => "proved",
        Evidence::Enclosed => "enclosed",
        Evidence::Sampled => "sampled",
        Evidence::Refuted => "refuted",
        Evidence::Unknown => "unknown",
    }
}

impl Proof {
    fn of(v: &Verdict) -> Proof {
        let mut notes: Vec<String> = v.conditions.iter().map(ToString::to_string).collect();
        if let Some(point) = &v.counterexample {
            let at: Vec<String> = point.iter().map(|(x, v)| format!("{} = {}", x.name(), text_of(v, 24))).collect();
            notes.push(format!("fails at {}", at.join(", ")));
        }
        Proof { evidence: v.evidence, notes }
    }
}

fn answer(block: &Block, e: &Expr) -> Answer {
    match e {
        Expr::Graphic(g) => Answer::Figure(Arc::new(Figure::new(g.clone()))),
        // A definition says its value itself, and only what it works out to is news.
        e if block.defines().is_some() && (size(e, 40) >= 40 || !worked_out(block, e)) => Answer::None,
        e if *e == Expr::sym("Null") => Answer::None,
        e if size(e, 600) >= 600 => Answer::Text(text_of(e, 120)),
        e => Answer::Formula(MathNode::Group(typeset::expr(&rounded(e))), printer::to_text(&rounded(e))),
    }
}

pub(crate) fn shown(book: &mut Book, block: &Block) -> Shown {
    let mut out = Shown::default();
    // What the controls of a `manipulate` show now.
    let live = match book.outcome(block.id) {
        Some(Outcome::Value(v)) if v.expr.args_of("Manipulate").is_some() => Some(v.expr.clone()),
        _ => None,
    };
    if let Some(Ok(m)) = live.and_then(|e| Manipulate::from_expr(book.runtime().env_mut(), &e)) {
        out.knobs = m.controls.iter().map(Knob::new).collect();
        match book.runtime().with_values(|env| m.at(env, &[])) {
            Ok(e) => out.answer = answer(block, &e),
            Err(MathsError::Cancelled) => {}
            Err(e) => out.trouble = Some(e.to_string()),
        }
        return out;
    }
    match book.outcome(block.id) {
        None | Some(Outcome::Nothing) => {}
        Some(Outcome::Value(v)) => {
            let defines = block.defines().is_some();
            out.answer = answer(block, &v.expr);
            let notes: Vec<String> = v.conditions.0.iter().map(ToString::to_string).collect();
            let picture = matches!(v.expr, Expr::Graphic(_));
            out.proof = (!defines && !picture && (v.evidence != Evidence::Unknown || !notes.is_empty())).then_some(Proof { evidence: v.evidence, notes });
            out.trouble = (!v.diagnostics.is_empty()).then(|| v.diagnostics.join("\n"));
        }
        Some(Outcome::Values(values)) => out.trouble = values.iter().find_map(|v| v.as_ref().err()).map(ToString::to_string),
        Some(Outcome::Claims(claims)) => {
            out.steps = claims.iter().map(|c| c.as_ref().ok().and_then(Option::as_ref).map(Proof::of)).collect();
            out.trouble = claims.iter().find_map(|c| c.as_ref().err()).map(ToString::to_string);
        }
        Some(Outcome::Failed(MathsError::Cancelled)) => {}
        Some(Outcome::Failed(e)) => out.trouble = Some(e.to_string()),
        Some(Outcome::Contradiction(p)) => out.trouble = Some(match p {
            Problem::Duplicate { name, .. } => format!("{} is defined twice", name.name()),
            Problem::Cycle { .. } => "this definition depends on itself".into(),
        }),
        Some(Outcome::Blocked(by)) => {
            let cause = book.document().block(*by).and_then(|b| b.1.defines());
            out.trouble = Some(cause.map_or_else(|| "waits for a formula above that has an error".into(), |n| format!("waits for {}, which has no value", n.name())));
        }
    }
    out
}

/// Whether something is a number or a list of them, which says its value itself.
fn is_literal(node: &SyntaxNode) -> bool {
    match &node.kind {
        SyntaxKind::Number(_) => true,
        SyntaxKind::List => node.children.iter().all(is_literal),
        SyntaxKind::Prefix(op) => &**op == "-" && node.children.iter().all(is_literal),
        _ => false,
    }
}

/// Whether a definition's value is more than its right side says already.
fn worked_out(block: &Block, value: &Expr) -> bool {
    let BlockKind::Definition(s) = &block.kind else { return false };
    let Ok(syntax) = &s.formula.syntax else { return false };
    let Some(own) = value_node(&syntax.root) else { return false };
    let is_function = matches!(own.kind, SyntaxKind::Function { .. });
    !is_function && !is_literal(own) && syntax.text(own).split_whitespace().collect::<String>() != printer::to_text(value).split_whitespace().collect::<String>()
}

pub(crate) fn symbols(book: &Book) -> Vec<Symbol> {
    let document = book.document();
    let name = |id: BlockId| document.block(id).and_then(|b| b.1.defines()).map(|n| n.name().to_string());
    document.blocks().filter_map(|(_, b)| {
        let own = b.defines()?;
        let BlockKind::Definition(s) = &b.kind else { return None };
        let syntax = s.formula.syntax.as_ref().ok();
        let value = syntax.and_then(|y| value_node(&y.root));
        // `f(x)` of `f = |x| ...` and of `fn f(x) { ... }`.
        let params = syntax.and_then(|y| match &value.unwrap_or(&y.root).kind {
            SyntaxKind::Function { params, .. } => Some(params.join(", ")),
            _ => None,
        });
        let head = params.as_ref().map_or_else(|| own.name().into(), |p| format!("{}({p})", own.name()));
        let literal = syntax.zip(value.filter(|v| is_literal(v))).map(|(y, v)| y.text(v).to_string());
        let (kind, value) = match book.outcome(b.id) {
            Some(Outcome::Value(v)) if params.is_some() => ("function".into(), text_of(v.expr.args_of("Function").map_or(&v.expr, |f| &f[1]), 60)),
            // A number reads as it was written.
            Some(Outcome::Value(v)) => (kind_of(&v.expr), literal.unwrap_or_else(|| text_of(&v.expr, 60))),
            _ => ("no value".into(), String::new()),
        };
        let mut uses: Vec<String> = book.graph().uses(b.id).iter().filter(|n| **n != own && !book.graph().definers(**n).is_empty()).map(|n| n.name().to_string()).collect();
        uses.sort();
        let mut used_by: Vec<String> = book.graph().dependents(b.id).into_iter().filter_map(name).filter(|n| n != own.name()).collect();
        used_by.sort();
        used_by.dedup();
        Some(Symbol { block: b.id, name: head, kind, value, uses, used_by })
    }).collect()
}

/// Whether a formula calls something that draws or sounds.
pub(crate) fn is_picture(text: &str) -> bool {
    ["plot", "graphics", "chart(", "histogram(", "audio", "sound(", "show(", "manipulate("].iter().any(|h| text.contains(h))
}

/// Whether the reader sees a picture come of this block, so the page may show what it has so far.
fn draws(block: &Block) -> bool {
    matches!(block.kind, BlockKind::Equation(_)) && is_picture(&block.text)
}

/// The one place where documents are evaluated. It holds the book's VM, so it stays on the thread that made it.
struct Room {
    registry: Arc<Registry>,
    open: Option<(u64, Book)>,
    /// How many blocks of the book were evaluated; all once it is open.
    reached: usize,
    next: Option<Document>,
    /// The pictures that ran kernels since the last were linked.
    sampled: HashSet<BlockId>,
}

impl Room {
    fn new() -> Room {
        Room { registry: registry(), open: None, reached: 0, next: None, sampled: HashSet::new() }
    }

    /// Takes a job; answers the switch that stops it, if it opens a book.
    fn start(&mut self, job: Job) -> Option<Stop> {
        self.next = Some(job.document);
        if self.open.as_ref().is_some_and(|o| o.0 == job.book) {
            return None;
        }
        let book = Book::with_registry(Document::parse(""), self.registry.clone());
        let stop = book.stop_handle();
        self.open = Some((job.book, book));
        self.reached = 0;
        self.sampled.clear();
        Some(stop)
    }

    /// Draws the pictures that ran kernels once more, with those that were linked meanwhile. The values stay: a kernel
    /// gives the same bits either way.
    fn again(&mut self) {
        let Some((_, book)) = &mut self.open else { return };
        book.revisit(self.sampled.drain());
        self.next.get_or_insert_with(|| book.document().clone());
    }

    /// Goes on to the next picture of a book that opens, or to the newest document of an open one.
    fn step(&mut self) -> Option<News> {
        let document = self.next.take()?;
        let (id, book) = self.open.as_mut()?;
        let start = monotonic_seconds();
        let revision = document.revision();
        let ends: Vec<(usize, bool)> = document.blocks().map(|(at, b)| (at + b.text.len(), draws(b))).collect();
        let stop = if self.reached >= ends.len() { ends.len() } else { ends[self.reached..].iter().position(|e| e.1).map_or(ends.len(), |k| self.reached + k + 1) };
        // Behind the last picture there is no reason to pause.
        let stop = if ends[stop..].iter().any(|e| e.1) { stop } else { ends.len() };
        let part = if stop == ends.len() { None } else { document.edit(ends[stop - 1].0..document.source().len(), "").ok() };
        let done = part.is_none();
        self.reached = if done { usize::MAX } else { stop };
        let samples = stats().samples;
        let changed = book.update(part.map_or_else(|| document.clone(), |p| p.0));
        if stats().samples > samples {
            self.sampled.extend(changed.iter().filter(|id| book.document().block(**id).is_some_and(|b| draws(b.1))));
        }
        let changed = changed.into_iter().filter_map(|id| {
            let block = book.document().block(id)?.1.clone();
            Some((id, Arc::new(shown(book, &block))))
        }).collect();
        if !done {
            self.next = Some(document);
        }
        Some(News { book: *id, revision, changed, symbols: symbols(book), stats: stats(), seconds: monotonic_seconds() - start, done })
    }
}

enum Message {
    /// Stops the book being opened.
    Stop(Stop),
    News(Box<News>),
}

enum Seat {
    Worker { jobs: SyncSender<Job>, messages: Receiver<Message> },
    Page { room: Box<Room>, next_frame: NextFrame },
}

pub struct Engine {
    seat: Seat,
    /// The newest document, while the worker's hands are full.
    waiting: Option<Job>,
    stop: Option<Stop>,
    linker: KernelLinker,
    book: u64,
    pub busy: bool,
}

fn work(jobs: Receiver<Job>, messages: std::sync::mpsc::Sender<Message>) {
    let mut room = Room::new();
    loop {
        let mut newest = if room.next.is_none() {
            let Ok(job) = jobs.recv() else { return };
            Some(job)
        } else {
            None
        };
        while let Ok(job) = jobs.try_recv() {
            newest = Some(job);
        }
        if let Some(stop) = newest.and_then(|job| room.start(job)) {
            if messages.send(Message::Stop(stop)).is_err() {
                return;
            }
        }
        if let Some(news) = room.step() {
            if messages.send(Message::News(Box::new(news))).is_err() {
                return;
            }
        }
        SignalToUI::set_ui_signal();
    }
}

impl Engine {
    pub fn new(cx: &mut Cx) -> Engine {
        let threads = !cfg!(target_arch = "wasm32") || cfg!(target_feature = "atomics");
        let worker = if threads {
            let (jobs, inbox) = sync_channel(1);
            let (outbox, messages) = channel();
            cx.spawn_worker(move || work(inbox, outbox)).ok().map(|_| Seat::Worker { jobs, messages })
        } else {
            None
        };
        let seat = worker.unwrap_or_else(|| Seat::Page { room: Box::new(Room::new()), next_frame: NextFrame::default() });
        Engine { seat, waiting: None, stop: None, linker: KernelLinker::default(), book: 0, busy: false }
    }

    /// Opens another book; what is still going on for the last one stops.
    pub fn open(&mut self, cx: &mut Cx, document: Document) -> u64 {
        self.book += 1;
        if let Some(stop) = self.stop.take().filter(|_| self.busy) {
            stop.stop();
        }
        self.update(cx, document);
        self.book
    }

    pub fn update(&mut self, cx: &mut Cx, document: Document) {
        self.waiting = Some(Job { book: self.book, document });
        self.busy = true;
        self.send(cx);
    }

    fn send(&mut self, cx: &mut Cx) {
        let Some(job) = self.waiting.take() else { return };
        match &mut self.seat {
            Seat::Worker { jobs, .. } => if let Err(TrySendError::Full(job)) = jobs.try_send(job) {
                self.waiting = Some(job);
            },
            Seat::Page { room, next_frame } => {
                room.start(job);
                *next_frame = cx.new_next_frame();
            }
        }
    }

    /// Call for every event: takes what the engine has to tell.
    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) -> Vec<News> {
        let mut news = Vec::new();
        match &mut self.seat {
            Seat::Worker { messages, .. } => {
                if !matches!(event, Event::Signal) {
                    return news;
                }
                loop {
                    match messages.try_recv() {
                        Ok(Message::Stop(stop)) => self.stop = Some(stop),
                        Ok(Message::News(n)) => news.push(*n),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            error!("maths: the evaluator stopped");
                            self.busy = false;
                            break;
                        }
                    }
                }
                self.linker.pump(cx, false);
            }
            Seat::Page { room, next_frame } => {
                if next_frame.is_event(event).is_some() {
                    news.extend(room.step());
                    if room.next.is_some() {
                        *next_frame = cx.new_next_frame();
                    }
                }
                if self.linker.pump(cx, true) {
                    room.again();
                    *next_frame = cx.new_next_frame();
                }
            }
        }
        news.retain(|n| n.book == self.book);
        if news.last().is_some_and(|n| n.done) && self.waiting.is_none() {
            self.busy = false;
        }
        self.send(cx);
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(room: &mut Room, book: u64, source: &str) -> Document {
        let document = Document::parse(source);
        room.start(Job { book, document: document.clone() });
        document
    }

    #[test]
    fn a_book_opens_picture_by_picture() {
        let mut room = Room::new();
        let document = open(&mut room, 1, "# Title\n\na = slider(2, 0..5)\n\n  plot(|x| a*x, 0..1)\n\nb = a**2 + 1\n\n  plot(|x| b*x, 0..1)\n\n> a + a == 2*a\n");
        let first = room.step().unwrap();
        assert!(!first.done && first.changed.len() == 3 && matches!(first.changed[2].1.answer, Answer::Figure(_)));
        let last = room.step().unwrap();
        assert!(last.done && last.changed.len() == 3 && room.step().is_none());
        // The ids are those of the whole document.
        assert!(first.changed.iter().chain(&last.changed).map(|c| c.0).eq(document.blocks().map(|b| b.1.id)));
        assert_eq!(last.changed[2].1.steps[0].as_ref().unwrap().evidence, Evidence::Proved);
        let names: Vec<_> = last.symbols.iter().map(|s| (&*s.name, &*s.kind, &*s.value, s.uses.len(), s.used_by.len())).collect();
        assert_eq!(names, [("a", "integer", "2", 0, 1), ("b", "integer", "5", 1, 0)]);

        // A slider's step evaluates what depends on it, at once.
        let at = document.source().find('2').unwrap();
        room.start(Job { book: 1, document: document.edit(at..at + 1, "3").unwrap().0 });
        let moved = room.step().unwrap();
        assert!(moved.done && moved.changed.len() >= 4 && moved.revision == 1);
        assert_eq!(moved.symbols[1].value, "10");
    }

    #[test]
    fn a_linked_kernel_draws_only_the_pictures_again() {
        let mut room = Room::new();
        open(&mut room, 1, "a = 2\n\nb = a**2\n\n  plot(|x| sin(b*x), 0..1)\n\n> a + a == 2*a\n");
        while room.step().is_some() {}
        let evaluations = |room: &Room| room.open.as_ref().unwrap().1.evaluations();
        let before = evaluations(&room);
        room.again();
        let news = room.step().unwrap();
        assert!(news.done && news.changed.is_empty() && room.step().is_none());
        assert_eq!(evaluations(&room), before + 1);
    }

    #[test]
    fn trouble_is_told_where_it_is() {
        let mut room = Room::new();
        open(&mut room, 1, "w = 3*u.m + 5*u.s\n\n  w**2\n\nc = d\n\nd = c\n\nlong = range(1000)\n\n  long\n");
        let news = room.step().unwrap();
        let trouble: Vec<_> = news.changed.iter().map(|c| c.1.trouble.clone().unwrap_or_default()).collect();
        assert!(!trouble[0].is_empty() && trouble.iter().any(|t| t == "waits for w, which has no value"), "{trouble:?}");
        assert_eq!(trouble.iter().filter(|t| *t == "this definition depends on itself").count(), 2);
        assert!(news.changed.iter().any(|c| matches!(&c.1.answer, Answer::Text(t) if t == "1000 items")));
    }

    #[test]
    fn a_manipulate_shows_its_picture_and_its_controls() {
        let mut room = Room::new();
        open(&mut room, 1, "k = 2\n\n  manipulate(|a, c| plot(|x| k*sin(a*x), 0..2*pi, {style: c}), {range: 1..5, start: 3, step: 0.5}, [red, blue])\n\n  manipulate(|n| n**2, {range: 2..9, step: 1})\n");
        let mut news = Vec::new();
        while let Some(n) = room.step() {
            news.extend(n.changed);
        }
        let shown = &news[1].1;
        assert!(matches!(shown.answer, Answer::Figure(_)) && shown.trouble.is_none(), "{shown:?}");
        assert_eq!((shown.knobs[0].value, shown.knobs[0].text(3.3)), (3.0, "3.5".into()));
        assert_eq!((shown.knobs[1].choices.len(), shown.knobs[1].control.max), (2, 1.0));
        assert!(matches!(&news[2].1.answer, Answer::Formula(_, text) if text == "4"));
    }

    #[test]
    fn a_new_book_leaves_nothing_of_the_last() {
        let mut room = Room::new();
        open(&mut room, 1, "a = 2\n\n  a + 1\n");
        room.step().unwrap();
        open(&mut room, 2, "  a + 1\n");
        let news = room.step().unwrap();
        assert!(news.book == 2 && news.symbols.is_empty() && news.changed.len() == 1);
    }

    #[test]
    fn answers_read_short_and_quiet_definitions_show_their_text() {
        assert_eq!(printer::to_text(&rounded(&Expr::call("List", [Expr::Real(9316.656073805196), Expr::Real(-0.1), Expr::int(12345678901)]))), "[9316.6561, -0.1, 12345678901]");
        assert_eq!(printer::to_text(&rounded(&Expr::PackedF64([2].into(), [0.1 + 0.2, 21.022039638771556].into()))), "[0.3, 21.02204]");
        let mut room = Room::new();
        open(&mut room, 1, "a = range(4)\n\nf = |x, y| a[0]*x + y\n\nfn g(t) { t**2 }\n");
        let news = room.step().unwrap();
        let symbols: Vec<_> = news.symbols.iter().map(|s| (&*s.name, &*s.kind, &*s.value)).collect();
        assert_eq!(symbols, [("a", "list of 4", "[1, 2, 3, 4]"), ("f(x, y)", "function", "x + y"), ("g(t)", "function", "t**2")]);
        // A list says its value where its text does not; a function is what it says.
        assert!(matches!(&news.changed[0].1.answer, Answer::Formula(_, text) if text == "[1, 2, 3, 4]"));
        assert!(news.changed[1..].iter().all(|c| matches!(c.1.answer, Answer::None)));
    }
}
