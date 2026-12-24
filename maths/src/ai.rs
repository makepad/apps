//! The tutor: a chat beside the page whose model sees the open step and can change it.
//!
//! The chat (`makepad_app_aichat`) runs the model the reader has picked. This module puts the page's tools on its bus and
//! keeps it told what is on the screen. Whatever the tutor writes is evaluated beside the page first: what would leave
//! an error in the book does not go in.

use crate::engine::{word, Answer, Shown, Symbol};
use crate::kernels::registry;
use crate::steps::Step;
use crate::course::Course;
use crate::view::{BookView, Page};
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_ai_services::Target;
use makepad_app_aichat::AiChatPanel;
use makepad_maths_core::doc::{BlockId, BlockKind, Book, Document, Graph, Outcome};
use makepad_maths_core::expr::Evidence;
use makepad_maths_core::syntax::names;
use makepad_strict_json::{self as json, Value as Json};
use makepad_widgets::ai_slot::AiSlotRequests;
use makepad_widgets::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Chip = ButtonFlat{
        width: Fit height: 26 margin: 0 padding: Inset{left: 11 right: 11}
        draw_text +: {color: mod.maths.ink color_hover: mod.maths.ink color_down: mod.maths.ink color_focus: mod.maths.ink text_style: theme.font_regular{font_size: 9}}
        draw_bg +: {color: mod.maths.raised color_hover: mod.maths.line color_down: mod.maths.line color_focus: mod.maths.raised border_size: 0.0 border_radius: 13.0}
    }
    mod.widgets.TutorView = View{
        width: Fill height: Fill flow: Down
        chips := View{
            width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 padding: Inset{left: 12 right: 12 top: 2 bottom: 10}
            explain := Chip{text: "Explain this tiny step"}
            decode := Chip{text: "Decode every symbol"}
            picture := Chip{text: "Show me visually"}
            breaks := Chip{text: "Why does this break?"}
            challenge := Chip{text: "Give me a mini-challenge"}
        }
        View{width: Fill height: 1 show_bg: true draw_bg +: {color: mod.maths.line}}
        chat_panel := AiChatPanel{width: Fill height: Fill}
    }
}

/// This build has a tutor.
pub const HERE: bool = true;

/// What the chips say for the reader.
const CHIPS: [(&[LiveId], &str); 5] = [
    (ids!(chips.explain), "Explain this step to me, one tiny move at a time. Skip no algebra, and point at what I can see on the page."),
    (ids!(chips.decode), "Decode every symbol in this step: what it is called, what it does to its input, and one concrete number for each."),
    (ids!(chips.picture), "Show me this step visually. Move the sliders on my page or insert a small step with a picture that makes it obvious."),
    (ids!(chips.breaks), "Why does this break? Find the place or the assumption where what this step says stops being true, and show me it happening."),
    (ids!(chips.challenge), "Give me a mini-challenge about this step that I can solve on the page in a few minutes. Do not tell me the answer until I have tried."),
];

const BRIEF: &str = r#"Makepad Maths is a living book: the reader works through a chapter in small steps, and you sit beside them as their tutor. The context line holds the open step's text, its values and any errors; it is always current, so do not ask what they are looking at.

The reader is a sharp engineer with school maths. Build on what they know. Every step you explain is tiny and has a picture or a number to look at. Say of every symbol what it DOES to its input before you use it. No baby talk, no praise for nothing, and never "it is easy to see": show each line of algebra. Be brief: a few sentences, then something to look at or try.

Do things instead of describing them. When a value matters, move it with maths_set_slider while they watch, and say what to look for. When words are not enough, write a small step with maths_insert_step: a line or two, a slider, a picture, a checked claim. Fix mistakes with maths_patch. Say plainly when something is an open problem or a heuristic. "proved" on the page is exact, "enclosed" is a rigorous interval, "sampled" is only a test.

THE LANGUAGE of a book (.maths) is Splash:
# Chapter title, ## A step
Prose with $x**2$ (evaluated maths) or $\alpha^{2}$ (TeX) inside.
a = slider(2, 0..5, 0.1)             a number with a slider, at the start of a line
f = |x| sin(a*x)                     a definition; names are known in the whole book and defined ONCE
  plot(f, -5..5, {grid: true})       two spaces in front: a formula whose answer or picture is shown
> f(x)**2 + cos(a*x)**2 == 1 -- reason   a claim, checked; a line "> = ..." continues a derivation
Blocks have an empty line between them. A formula never contains an empty line; it goes on over indented lines.
- Write every product with `*` and powers with `**`. Lists are [a, b] and count from 0: xs[0]. Calls are f(x), functions |x, y| x*y or fn f(x) { ... }, ranges 0..2*pi and 1..=n (with its end). Options are an object at the end: {grid: true, range: -2..2, color: #4cc9f0, aspect: 0.4, points: 200}.
- Constants: pi, e, i, inf. Exact fractions rat(1, 3), complex numbers 2 + 3*i, units 3*u.km/u.h and (q).to("m/s").
- Algebra: simplify, expand, factor, diff(f(x), x), integrate(f(x), x), integrate(|x| f(x), 0..1), n_integrate, limit(|x| sin(x)/x, 0), series(|x| exp(x), 0, 5), sum(|k| 1/k**2, 1..=inf), solve(|x| x**2 == 4), find_root(|x| cos(x) - x, 1), ndsolve(|t, y| -y, 1, 0..5).
- Lists: table(|k| k**2, 1..=10), xs.map(|x| 2*x), select(xs, |x| x > 1), nest, fold, total, range, linspace. Matrices multiply with dot(a, v); eigenvalues, matrix_exp, det, inverse.
- Pictures: plot(|x| [sin(x), cos(x)], 0..2*pi), parametric_plot, contour_plot, density_plot(|x, y| x*y, -1..1, -1..1), plot_3d, parametric_plot_3d, complex_plot(|z| z**2, 2), complex_plot_3d, vector_plot, stream_plot, list_line_plot, histogram, bar_chart, array_plot, graph_plot, graphics([line([[0, 0], [1, 1]], {color: #4cc9f0}), point([1, 1]), locator("P", P)], {axes: true}), graphics_3d, show(picture, picture), graphics_row([picture, picture]).
- Also zeta(s), zeta_zero(k), audio_generate(|t| sin(880*pi*t), 0..1).
Look a function up with maths_read {"find": "name"} when you are not sure of it.
Do not redefine a name that is there or a function of the library, and do not use e, i or u as names of your own."#;

fn manifest() -> ServiceManifest {
    let tool = |name: &str, description: &str, parameters: &str, risk: Risk| ToolDef::new(name, description, parameters, risk);
    ServiceManifest::new("maths", "Maths", BRIEF)
        .with_tool(tool("maths_read", "The open book: its steps, and of one step or of all the text, the sliders, the names with their values, every result with how sure it is, and errors. With `find`, the functions whose name or description has that word instead.",
            r#"{"type": "object", "properties": {"step": {"type": "integer", "minimum": 1, "description": "this step rather than the open one"}, "all": {"type": "boolean", "description": "the whole book"}, "find": {"type": "string", "description": "look functions up"}}}"#, Risk::Read))
        .with_tool(tool("maths_set_slider", "Move a slider, or give a plain number another value, while the reader watches. One step back undoes it. Answers with what the page shows then.",
            r#"{"type": "object", "properties": {"name": {"type": "string", "description": "the name it defines"}, "value": {"type": "number"}}, "required": ["name", "value"]}"#, Risk::Act))
        .with_tool(tool("maths_insert_step", "Put a new small step behind the open one and turn to it. It is evaluated first; with an error in it nothing changes and you get the reason. One undo step.",
            r#"{"type": "object", "properties": {"title": {"type": "string", "minLength": 1, "description": "its heading, without ##"}, "source": {"type": "string", "minLength": 1, "description": "its text in the book's language, without the heading"}}, "required": ["title", "source"]}"#, Risk::Act))
        .with_tool(tool("maths_patch", "Change the open book in place: each edit's `old` is exact text that occurs once, `new` replaces it. Evaluated first; with a new error nothing changes and you get the reason. One undo step.",
            r#"{"type": "object", "properties": {"edits": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {"old": {"type": "string", "minLength": 1}, "new": {"type": "string"}}, "required": ["old", "new"]}}}, "required": ["edits"]}"#, Risk::Act))
        .with_tool(tool("maths_write", "Replace the text of the whole open book. Read all of it first. Evaluated first; with a new error nothing changes and you get the reason. One undo step.",
            r#"{"type": "object", "properties": {"source": {"type": "string", "minLength": 1}}, "required": ["source"]}"#, Risk::Act))
        .with_tool(tool("maths_navigate", "Turn the page: to a step, a chapter or a showcase by its title, or between one step at a time and the whole page. Or save a new lesson as a file in the open course folder and turn to it.",
            r##"{"type": "object", "properties": {"view": {"type": "string", "enum": ["steps", "scroll"]}, "step": {"type": "integer", "minimum": 1}, "chapter": {"type": "string", "description": "a chapter's title or file"}, "showcase": {"type": "string", "description": "a showcase's title"}, "save_lesson": {"type": "object", "properties": {"title": {"type": "string", "minLength": 1}, "stage": {"type": "string", "description": "a stage of the course, or a new one"}, "source": {"type": "string", "minLength": 1, "description": "the whole lesson, from # Title on"}}, "required": ["title", "source"]}}}"##, Risk::Act))
}

/// What a call wants to do to the text.
#[derive(Clone, Debug)]
enum Change {
    Insert { title: String, source: String },
    Patch(Vec<(String, String)>),
    Write(String),
    /// Nothing to this book: a lesson to be saved.
    Lesson { title: String, stage: String, source: String },
}

impl Change {
    /// The text it makes of a document at a step.
    fn text(&self, document: &Document, steps: &[Step], step: usize) -> Result<String, String> {
        let source = document.source();
        match self {
            Change::Insert { title, source: body } => {
                let title = title.trim().trim_start_matches('#').trim();
                // A model likes to write the heading too.
                let body = body.trim_matches('\n');
                let body = match body.split_once('\n') {
                    Some((first, rest)) if first.starts_with("## ") => rest.trim_matches('\n'),
                    _ => body,
                };
                if body.lines().any(|l| l.starts_with("# ") || l.starts_with("## ")) {
                    return Err("one step has one heading: insert the others one after the other".into());
                }
                let last = steps[step].blocks.end.checked_sub(1).and_then(|b| document.blocks().nth(b));
                let (front, back) = source.split_at(last.map_or(source.len(), |(at, b)| at + b.text.len()));
                let gap = if front.trim().is_empty() { "" } else { "\n\n" };
                Ok(format!("{}{gap}## {title}\n\n{}\n\n{back}", front.trim_end(), body.trim_end()))
            }
            Change::Patch(edits) => {
                let mut text = source.to_string();
                for (old, new) in edits {
                    match text.matches(old.as_str()).count() {
                        1 => text = text.replacen(old.as_str(), new, 1),
                        0 => return Err(format!("the book has no such text: {old}")),
                        n => return Err(format!("this text occurs {n} times, give more of it: {old}")),
                    }
                }
                Ok(text)
            }
            Change::Write(source) | Change::Lesson { source, .. } => Ok(source.clone()),
        }
    }
}

/// Evaluates what a new text changes, without the rest of the book. `before` are the errors that are there already.
/// Answers what else there is to say about it, or why it cannot go in.
fn check(old: &Document, source: &str, before: &HashMap<BlockId, String>) -> Result<Vec<String>, String> {
    let front = old.source().char_indices().zip(source.chars()).find(|((_, a), b)| a != b).map_or(old.source().len().min(source.len()), |((i, _), _)| i);
    let (new, _) = old.edit(front..old.source().len(), &source[front..]).map_err(|e| e.to_string())?;
    let same: HashSet<(BlockId, &str)> = old.blocks().map(|(_, b)| (b.id, b.text.trim_end())).collect();
    let known: HashSet<BlockId> = old.blocks().map(|(_, b)| b.id).collect();
    let graph = Graph::new(&new);
    // What reads a name that is gone, or defined anew, is touched too.
    let names = |d: &Document, g: &Graph| -> HashMap<BlockId, Vec<_>> { d.blocks().map(|(_, b)| (b.id, g.sources(b.id))).collect() };
    let (reads, read) = (names(&new, &graph), names(old, &Graph::new(old)));
    let mut touched: HashSet<BlockId> = new.blocks().filter(|(_, b)| !same.contains(&(b.id, b.text.trim_end())) || !known.contains(&b.id) || reads.get(&b.id) != read.get(&b.id)).map(|(_, b)| b.id).collect();
    for id in touched.clone() {
        touched.extend(graph.dependents(id));
    }
    let mut needed = touched.clone();
    let mut open: Vec<BlockId> = touched.iter().copied().collect();
    while let Some(id) = open.pop() {
        open.extend(graph.sources(id).into_iter().filter(|s| needed.insert(*s)));
    }
    let blocks: Vec<_> = new.blocks().map(|b| b.1).filter(|b| needed.contains(&b.id)).collect();
    let part: String = blocks.iter().map(|b| format!("{}\n\n", b.text.trim_end())).collect();
    let mut book = Book::with_registry(Document::parse(&part), registry());
    let shown: Vec<_> = book.document().blocks().map(|b| b.1.clone()).collect();
    let (mut wrong, mut notes) = (Vec::new(), Vec::new());
    for (b, own) in shown.iter().zip(blocks) {
        if !touched.contains(&own.id) {
            continue;
        }
        let first = own.text.trim().lines().next().unwrap_or("").to_string();
        // Words may hold TeX the evaluator has no use for.
        let trouble = if matches!(b.kind, BlockKind::Prose { .. }) { None } else { crate::engine::shown(&mut book, b).trouble };
        if let Some(trouble) = trouble.filter(|t| before.get(&own.id) != Some(t)) {
            wrong.push(format!("`{first}`: {trouble}"));
        }
        if let Some(Outcome::Claims(claims)) = book.outcome(b.id) {
            if claims.iter().flatten().flatten().any(|v| v.evidence == Evidence::Refuted) {
                notes.push(format!("`{first}` is refuted"));
            }
        }
    }
    if wrong.is_empty() { Ok(notes) } else { Err(format!("nothing was changed, as this would not work:\n{}", wrong.join("\n"))) }
}

/// The part of the page a model is told about.
struct Desk<'a> {
    document: &'a Document,
    steps: &'a [Step],
    shown: &'a HashMap<BlockId, Arc<Shown>>,
    symbols: &'a [Symbol],
}

impl Desk<'_> {
    fn source(&self, step: &Step) -> String {
        let text: String = self.document.blocks().skip(step.blocks.start).take(step.blocks.len()).map(|(_, b)| &*b.text).collect();
        text.trim_end().into()
    }

    /// Each block of a step that shows something: its first line, and what is below it.
    fn results(&self, step: &Step) -> Vec<Json> {
        let mut out = Vec::new();
        for (_, b) in self.document.blocks().skip(step.blocks.start).take(step.blocks.len()) {
            let Some(shown) = self.shown.get(&b.id).filter(|_| !matches!(b.kind, BlockKind::Prose { .. } | BlockKind::Heading { .. })) else { continue };
            let mut row = Vec::new();
            match &shown.answer {
                Answer::None => {}
                Answer::Figure(_) => row.push(("shows", json::s("a picture"))),
                Answer::Formula(_, text) | Answer::Text(text) => row.push(("shows", json::s(text.clone()))),
            }
            let sure = |p: &crate::engine::Proof| {
                let notes = p.notes.join(", ");
                if notes.is_empty() { word(p.evidence).to_string() } else { format!("{}: {notes}", word(p.evidence)) }
            };
            if let Some(p) = &shown.proof {
                row.push(("evidence", json::s(sure(p))));
            }
            if shown.steps.iter().any(Option::is_some) {
                row.push(("lines", Json::Arr(shown.steps.iter().map(|p| p.as_ref().map_or(Json::Null, |p| json::s(sure(p)))).collect())));
            }
            if let Some(trouble) = &shown.trouble {
                row.push(("error", json::s(trouble.clone())));
            }
            if !row.is_empty() {
                let text: String = b.text.trim().chars().take(160).collect();
                row.insert(0, ("block", json::s(text)));
                out.push(json::obj(row));
            }
        }
        out
    }

    fn sliders(&self) -> Vec<Json> {
        self.document.blocks().filter_map(|(_, b)| {
            let (c, value, name) = (b.control()?, crate::controls::defined_value(b)?.0, b.defines()?);
            Some(json::obj(vec![("name", json::s(name.name())), ("value", Json::F64(value)), ("min", Json::F64(c.min)), ("max", Json::F64(c.max)), ("step", Json::F64(crate::controls::step_of(&c)))]))
        }).collect()
    }

    fn read(&self, open: usize, which: Option<usize>) -> Vec<(&'static str, Json)> {
        let named = |k: usize| json::s(format!("{}. {}", k + 1, self.steps[k].title));
        let mut out = vec![("open_step", named(open)), ("steps", Json::Arr((0..self.steps.len()).map(named).collect())), ("sliders", Json::Arr(self.sliders()))];
        let names = self.symbols.iter().map(|s| json::s(format!("{} = {} ({})", s.name, s.value, s.kind))).collect();
        out.push(("names", Json::Arr(names)));
        match which {
            Some(k) => {
                out.push(("source", json::s(self.source(&self.steps[k]))));
                out.push(("results", Json::Arr(self.results(&self.steps[k]))));
            }
            None => {
                out.push(("source", json::s(self.document.source())));
                out.push(("results", Json::Arr(self.steps.iter().flat_map(|s| self.results(s)).collect())));
            }
        }
        out
    }
}

fn desk(book: &BookView) -> Desk<'_> {
    Desk { document: &book.editor.document, steps: &book.steps, shown: &book.shown, symbols: &book.symbols }
}

fn title(book: &BookView) -> String {
    match book.open {
        Page::Show(_) => format!("{} (a showcase)", book.title_of(book.open)),
        Page::Chapter(i, _) => format!("{} ({}, in the course {})", book.title_of(book.open), book.course.stages[i].title, book.course.title),
    }
}

/// What the page shows at a step, for a reply.
fn seen(book: &BookView, which: Option<usize>, more: Vec<(&'static str, Json)>) -> Json {
    let mut all = more;
    all.push(("book", json::s(title(book))));
    all.extend(desk(book).read(book.step, which));
    json::obj(all)
}

/// The functions with a word in their name or description.
fn find(word: &str) -> Json {
    let word = word.to_lowercase();
    let registry = registry();
    let mut found: Vec<_> = registry.all().into_iter().map(|b| (names::of_head(b.name), b.help)).filter(|b| b.0.contains(&word) || b.1.to_lowercase().contains(&word)).map(|b| (b.0 != word, b.0, b.1)).collect();
    found.sort();
    Json::Arr(found.into_iter().take(40).map(|f| json::s(f.2)).collect())
}

enum Wait {
    /// Evaluated beside the page, for this text of the book.
    Check { job: FrameJob<Result<Vec<String>, String>>, change: Change, of: Document, text: String },
    /// Done; the page is still working on what it shows.
    Settle { notes: Vec<String> },
}

struct Pending {
    call_id: String,
    tool: String,
    wait: Wait,
}

/// Seconds that takes: slow enough to see what it does to the picture.
const GLIDE_TIME: f64 = 0.9;

/// A slider on its way to a value.
struct Glide {
    block: BlockId,
    from: f64,
    to: f64,
    since: Option<f64>,
}

#[derive(Default)]
pub struct Tutor {
    glide: Option<Glide>,
    port: Option<AiServicePort>,
    linked: bool,
    pending: Vec<Pending>,
    /// The text the model has read as a whole, which it may replace.
    read: Option<Arc<str>>,
    /// What the chat was last told about.
    told: Option<(Page, usize, u64, usize)>,
    next_frame: NextFrame,
}

fn panel(cx: &mut Cx, view: &View) -> WidgetRef {
    view.widget(cx, ids!(chat_panel))
}

/// What the tools do to the page.
impl BookView {
    /// Turns to a block that is on another step, unless the reader can see from here what it does.
    fn show_block(&mut self, cx: &mut Cx, block: BlockId) {
        let Some(step) = self.step_of(block).filter(|_| self.paged) else { return self.reveal(cx, block) };
        let here = self.steps[self.step].blocks.clone();
        let dependents = Graph::new(&self.editor.document).dependents(block);
        let used = self.editor.document.blocks().skip(here.start).take(here.len()).any(|(_, b)| dependents.contains(&b.id));
        if step != self.step && !used {
            self.go(cx, step);
        }
    }

    /// Takes another text for the whole book.
    fn take_text(&mut self, cx: &mut Cx, text: &str) {
        self.playing = None;
        self.structural = true;
        if self.editor.replace(text) {
            self.changed(cx);
        }
    }

    /// Turns to a lesson that was added to the course.
    fn take_lesson(&mut self, cx: &mut Cx, course: Course, at: (usize, usize)) {
        self.keep_draft();
        self.course = course;
        self.show_course(cx, true);
        self.open_kept(cx, Page::Chapter(at.0, at.1));
    }
}

impl Tutor {
    /// Leaves a slider where it is.
    pub fn still(&mut self) {
        self.glide = None;
    }

    /// Lets a slider go to a value, where the reader can see it go. A number without a slider changes at once.
    fn glide(&mut self, cx: &mut Cx, book: &mut BookView, block: BlockId, to: f64) {
        book.editor.finish();
        book.playing = None;
        let Some((_, b)) = book.editor.document.block(block) else { return };
        let Some((from, _)) = crate::controls::defined_value(b) else { return };
        if b.control().is_some() {
            self.glide = Some(Glide { block, from, to, since: None });
        } else if book.editor.define(block, &to.to_string(), true) {
            book.changed(cx);
        }
    }

    fn glide_on(&mut self, cx: &mut Cx, book: &mut BookView, time: f64) {
        let Some(g) = &mut self.glide else { return };
        let part = ((time - *g.since.get_or_insert(time)) / GLIDE_TIME).min(1.0);
        let done = part >= 1.0;
        // The next value when the last one is drawn, and in any case the last.
        if done || !book.engine.as_ref().is_some_and(|e| e.busy) {
            let value = g.from + (g.to - g.from) * part * part * (3.0 - 2.0 * part);
            let block = g.block;
            if done {
                self.glide = None;
            }
            if book.editor.slide(block, value, done) {
                book.changed(cx);
            }
        }
    }

    /// Nothing moves and nothing is being computed.
    fn is_settled(&self, book: &BookView) -> bool {
        self.glide.is_none() && book.engine.as_ref().is_some_and(|e| !e.busy)
    }

    /// Whether the keys go to the chat.
    pub fn is_typing(&self, cx: &mut Cx, view: &View) -> bool {
        let input = panel(cx, view).widget(cx, ids!(input)).area();
        // Not drawn yet, it has the empty area that a window without a focus has too.
        !input.is_empty() && cx.has_key_focus(input)
    }

    fn link(&mut self, cx: &mut Cx, view: &View) {
        let chat = panel(cx, view);
        let Some(chat) = chat.borrow::<AiChatPanel>() else { return };
        self.linked = true;
        match AiServicePort::in_process(manifest()) {
            Ok((port, link)) => match chat.registry().register(link, "this window", None) {
                Ok(_) => self.port = Some(port),
                Err(e) => error!("maths tutor: the chat does not take the page's tools: {e}"),
            },
            Err(e) => error!("maths tutor: {e}"),
        }
    }

    pub fn handle_event(&mut self, cx: &mut Cx, book: &mut BookView, event: &Event) {
        if !self.linked {
            self.link(cx, &book.view);
        }
        let events = self.port.as_mut().map_or_else(Vec::new, |port| port.handle_event(cx, event));
        for event in events {
            match event {
                PortEvent::Call(call) => self.call(cx, book, call),
                PortEvent::Cancel { call_id } => self.pending.retain(|p| p.call_id != call_id),
                _ => {}
            }
        }
        if let Event::NextFrame(frame) = event {
            self.glide_on(cx, book, frame.time);
        }
        if !self.pending.is_empty() && matches!(event, Event::NextFrame(_) | Event::Signal) {
            self.go_on(cx, book);
        }
        // The bridge's `/ai` routes reach this chat: the window's own overlay would be a second one.
        let requests = cx.global::<AiSlotRequests>();
        requests.open = None;
        let (says, answers) = (std::mem::take(&mut requests.say), std::mem::take(&mut requests.confirm));
        if !says.is_empty() || !answers.is_empty() {
            if let Some(mut chat) = panel(cx, &book.view).borrow_mut::<AiChatPanel>() {
                answers.iter().for_each(|how| chat.answer_cards(cx, how));
                says.into_iter().for_each(|line| chat.say(cx, line));
            }
        }
        if matches!(event, Event::Signal | Event::NextFrame(_) | Event::Timer(_) | Event::Startup) && self.is_settled(book) {
            self.tell(cx, book);
        }
    }

    /// The chips' clicks, which come out of the page's own events.
    pub fn handle_actions(&mut self, cx: &mut Cx, view: &View, actions: &Actions) {
        for (chip, line) in CHIPS {
            if view.button(cx, chip).clicked(actions) {
                if let Some(mut chat) = panel(cx, view).borrow_mut::<AiChatPanel>() {
                    chat.say(cx, line.into());
                }
            }
        }
    }

    /// Keeps the chat told what the reader sees.
    fn tell(&mut self, cx: &mut Cx, book: &BookView) {
        let now = (book.open, book.step, book.editor.document.revision(), book.shown.len());
        if self.told == Some(now) || !self.linked {
            return;
        }
        let chat = panel(cx, &book.view);
        let Some(mut chat) = chat.borrow_mut::<AiChatPanel>() else { return };
        self.told = Some(now);
        let desk = desk(book);
        let (n, k) = (book.steps.len(), book.step);
        let name = &book.steps[k].title;
        let mut context = format!("Book: {}\nStep {} of {n}: {name}\n--- its text\n{}\n--- its results\n", title(book), k + 1, desk.source(&book.steps[k]));
        for row in desk.results(&book.steps[k]) {
            context += &row.to_json();
            context.push('\n');
        }
        context += &format!("--- sliders\n{}\n", Json::Arr(desk.sliders()).to_json());
        chat.set_target(cx, Some(Target { label: format!("Step {} · {name}", k + 1), app: "maths".into(), context, attachments: Vec::new() }));
    }

    fn reply(&self, call_id: &str, tool: &str, result: Result<Json, String>) {
        let Some(port) = &self.port else { return };
        port.reply(match result {
            Ok(value) => ToolResult::ok(call_id, value.to_json(), tool),
            Err(why) => ToolResult::refused(call_id, why),
        });
    }

    fn call(&mut self, cx: &mut Cx, book: &mut BookView, call: ServiceCall) {
        let args = json::parse_depth(call.args.as_bytes(), json::TOOL_JSON_DEPTH).unwrap_or(Json::Obj(Vec::new()));
        match self.start(cx, book, &call.tool, &args) {
            Ok(Some(wait)) => {
                self.pending.push(Pending { call_id: call.call_id, tool: call.tool, wait });
                self.next_frame = cx.new_next_frame();
            }
            Ok(None) => {
                let which = match (args.get("all").and_then(Json::as_bool), args.get("step").and_then(Json::as_u64)) {
                    (Some(true), _) => None,
                    (_, Some(k)) => Some((k as usize).clamp(1, book.steps.len()) - 1),
                    _ => Some(book.step),
                };
                let reply = match args.get("find").and_then(Json::as_str) {
                    Some(word) => find(word),
                    None => seen(book, which, Vec::new()),
                };
                if which.is_none() {
                    self.read = Some(book.editor.document.source().into());
                }
                self.reply(&call.call_id, &call.tool, Ok(reply));
            }
            Err(why) => self.reply(&call.call_id, &call.tool, Err(why)),
        }
    }

    /// Does what a call asks for. `None`: it only wants to read.
    fn start(&mut self, cx: &mut Cx, book: &mut BookView, tool: &str, args: &Json) -> Result<Option<Wait>, String> {
        let text = |args: &Json, key: &str| args.get(key).and_then(Json::as_str).filter(|t| !t.trim().is_empty()).map(str::to_string).ok_or(format!("`{key}` is missing"));
        let change = match tool {
            "maths_read" => return Ok(None),
            "maths_set_slider" => {
                let value = match args.get("value") {
                    Some(Json::F64(x)) => *x,
                    Some(Json::Int(x)) => *x as f64,
                    _ => return Err("`value` is not a number".into()),
                };
                let (block, value) = slider(&book.editor.document, &text(args, "name")?, value)?;
                book.show_block(cx, block);
                self.glide(cx, book, block, value);
                return Ok(Some(Wait::Settle { notes: Vec::new() }));
            }
            "maths_insert_step" => Change::Insert { title: text(args, "title")?, source: text(args, "source")? },
            "maths_patch" => {
                let edits = args.get("edits").and_then(Json::as_arr).unwrap_or(&[]);
                let edits: Vec<_> = edits.iter().filter_map(|e| Some((e.get("old")?.as_str()?.to_string(), e.get("new")?.as_str()?.to_string()))).filter(|e| !e.0.is_empty()).collect();
                if edits.is_empty() {
                    return Err("`edits` has no edit with `old` and `new`".into());
                }
                Change::Patch(edits)
            }
            "maths_write" => {
                if self.read.as_deref() != Some(book.editor.document.source()) {
                    return Err("the book is not as you last read it: read all of it first (maths_read with all: true)".into());
                }
                Change::Write(text(args, "source")?)
            }
            "maths_navigate" => match args.get("save_lesson") {
                Some(lesson) => Change::Lesson { title: text(lesson, "title")?, stage: text(lesson, "stage").unwrap_or_default(), source: text(lesson, "source")? },
                None => {
                    self.navigate(cx, book, args)?;
                    return Ok(Some(Wait::Settle { notes: Vec::new() }));
                }
            },
            _ => return Err(format!("there is no tool {tool}")),
        };
        self.check(cx, book, change).map(Some)
    }

    /// Evaluates a change on the pool, beside the page.
    fn check(&self, cx: &mut Cx, book: &BookView, change: Change) -> Result<Wait, String> {
        let own = book.editor.document.clone();
        let text = change.text(&own, &book.steps, book.step)?;
        // A lesson is a book of its own.
        let of = if matches!(change, Change::Lesson { .. }) { Document::parse("") } else { own.clone() };
        let before: HashMap<BlockId, String> = book.shown.iter().filter_map(|(id, s)| Some((*id, s.trouble.clone()?))).collect();
        let new = text.clone();
        let job = cx.task_pool().submit_frame_job(Class::Visible, move || check(&of, &new, &before)).map_err(|e| format!("no worker is free: {e:?}"))?;
        Ok(Wait::Check { job, change, of: own, text })
    }

    fn navigate(&mut self, cx: &mut Cx, book: &mut BookView, args: &Json) -> Result<(), String> {
        let found = |titles: Vec<(Page, String, String)>, name: &str| {
            let name = name.to_lowercase();
            let is = |t: &str| t.to_lowercase() == name;
            let page = titles.iter().find(|t| is(&t.1) || is(&t.2)).or_else(|| titles.iter().find(|t| t.1.to_lowercase().contains(&name)));
            page.map(|t| t.0).ok_or_else(|| format!("there is none called {name}; there are: {}", titles.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ")))
        };
        self.still();
        let page = if let Some(name) = args.get("chapter").and_then(Json::as_str) {
            Some(found(book.course.places().filter_map(|p| book.course.chapter(p).map(|c| (Page::Chapter(p.0, p.1), c.title.clone(), c.file.clone()))).collect(), name)?)
        } else if let Some(name) = args.get("showcase").and_then(Json::as_str) {
            Some(found(crate::showcases::SHOWCASES.iter().enumerate().map(|(k, s)| (Page::Show(k), s.title.into(), String::new())).collect(), name)?)
        } else {
            None
        };
        if let Some(page) = page {
            book.show_course(cx, matches!(page, Page::Chapter(..)));
            book.open(cx, page);
        }
        if let Some(view) = args.get("view").and_then(Json::as_str) {
            book.set_paged(cx, view != "scroll");
        }
        if let Some(step) = args.get("step").and_then(Json::as_u64) {
            if step == 0 || step as usize > book.steps.len() {
                return Err(format!("this book has the steps 1 to {}", book.steps.len()));
            }
            book.go(cx, step as usize - 1);
        }
        Ok(())
    }

    fn go_on(&mut self, cx: &mut Cx, book: &mut BookView) {
        for mut p in std::mem::take(&mut self.pending) {
            match p.wait {
                Wait::Check { mut job, change, of, text } => {
                    let Some(checked) = job.try_take() else {
                        self.pending.push(Pending { wait: Wait::Check { job, change, of, text }, ..p });
                        continue;
                    };
                    let lesson = matches!(change, Change::Lesson { .. });
                    let next = match checked.unwrap_or_else(|e| Err(format!("the check stopped: {e:?}"))) {
                        // The reader has moved something meanwhile: once more, with that in it.
                        Ok(_) if !lesson && of.source() != book.editor.document.source() => self.check(cx, book, change),
                        Ok(notes) => self.apply(cx, book, change, &text).map(|()| Wait::Settle { notes }),
                        Err(why) => Err(why),
                    };
                    match next {
                        Ok(wait) => {
                            p.wait = wait;
                            self.pending.push(p);
                        }
                        Err(why) => self.reply(&p.call_id, &p.tool, Err(why)),
                    }
                }
                Wait::Settle { notes } if self.is_settled(book) => {
                    let notes = notes.into_iter().map(json::s).collect::<Vec<_>>();
                    let more = if notes.is_empty() { Vec::new() } else { vec![("notes", Json::Arr(notes))] };
                    self.reply(&p.call_id, &p.tool, Ok(seen(book, Some(book.step), more)));
                }
                wait => self.pending.push(Pending { wait, ..p }),
            }
        }
        if !self.pending.is_empty() {
            self.next_frame = cx.new_next_frame();
        }
    }

    fn apply(&mut self, cx: &mut Cx, book: &mut BookView, change: Change, text: &str) -> Result<(), String> {
        if let Change::Lesson { title, stage, source } = change {
            return save_lesson(cx, book, &title, &stage, &source);
        }
        self.still();
        book.take_text(cx, text);
        if let Change::Write(_) = change {
            self.read = Some(text.into());
        }
        if let Change::Insert { .. } = change {
            book.go(cx, book.step + 1);
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn save_lesson(cx: &mut Cx, book: &mut BookView, title: &str, stage: &str, source: &str) -> Result<(), String> {
    let source = if source.trim_start().starts_with("# ") { source.trim().to_string() + "\n" } else { format!("# {title}\n\n{}\n", source.trim()) };
    let file = book.course.save_lesson(stage, title, &source)?;
    let folder = book.course.folder.clone().ok_or("the course has no folder")?;
    let course = crate::course::Course::read(&folder)?;
    let at = course.find(&file).ok_or("the lesson was saved but not found again")?;
    book.take_lesson(cx, course, at);
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn save_lesson(_cx: &mut Cx, _book: &mut BookView, _title: &str, _stage: &str, _source: &str) -> Result<(), String> {
    Err("a page in a browser has no folder to save a lesson in".into())
}

/// The block that gives a name its number, and the value as far as the slider goes.
fn slider(document: &Document, name: &str, value: f64) -> Result<(BlockId, f64), String> {
    let numbers = || document.blocks().filter_map(|(_, b)| Some((b, b.defines()?, crate::controls::defined_value(b)?)));
    let Some((b, ..)) = numbers().find(|n| n.1.name() == name.trim()) else {
        return Err(format!("no number is called {name}; there are: {}", numbers().map(|n| n.1.name().to_string()).collect::<Vec<_>>().join(", ")));
    };
    match b.control() {
        Some(c) if value < c.min.min(c.max) || value > c.max.max(c.min) => Err(format!("{name} goes from {} to {}", c.min, c.max)),
        _ if !value.is_finite() => Err("that is no number".into()),
        _ => Ok((b.id, value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Editor;
    use crate::steps;

    const PAGE: &str = "# Book\n\nWords.\n\n## One\n\na = slider(2, 0..5, 0.5)\n\nb = a**2\n\n  b + 1\n\n## Two\n\n> b == a**2\n";

    fn write(change: Change, step: usize) -> Result<(String, Vec<String>), String> {
        let document = Document::parse(PAGE);
        let text = change.text(&document, &steps::partition(&document), step)?;
        check(&document, &text, &HashMap::new()).map(|notes| (text, notes))
    }

    #[test]
    fn a_step_goes_behind_the_open_one_and_is_checked() {
        let insert = |title: &str, source: &str| write(Change::Insert { title: title.into(), source: source.into() }, 0);
        let (text, notes) = insert("## In between", "## In between\n\nLook.\n\n  plot(|x| a*x, 0..1)\n").unwrap();
        assert!(notes.is_empty() && text == PAGE.replace("## Two", "## In between\n\nLook.\n\n  plot(|x| a*x, 0..1)\n\n## Two"), "{text}");
        let titles: Vec<_> = steps::partition(&Document::parse(&text)).into_iter().map(|s| s.title).collect();
        assert_eq!(titles, ["One", "In between", "Two"]);
        // One undo step, and nothing but the step is new.
        let mut e = Editor::new(PAGE);
        assert!(e.replace(&text) && e.document.source() == text && e.undo() && e.document.source() == PAGE);
        // At the end, too.
        let last = write(Change::Insert { title: "End".into(), source: "  a".into() }, 1).unwrap().0;
        assert!(last.ends_with("> b == a**2\n\n## End\n\n  a\n\n"));
        for (source, why) in [("  plot(|x| a*x, 0", "plot"), ("a = 3", "defined twice"), ("Words\n\n## More\n\n  1", "one heading")] {
            let e = insert("Bad", source).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert_eq!(insert("Claim", "> a + 1 == a").unwrap().1, ["`> a + 1 == a` is refuted"]);
    }

    #[test]
    fn a_patch_is_exact_and_breaks_nothing_elsewhere() {
        let patch = |edits: &[(&str, &str)]| write(Change::Patch(edits.iter().map(|e| (e.0.into(), e.1.into())).collect()), 0);
        assert_eq!(patch(&[("b + 1", "b + 2"), ("Words.", "More words.")]).unwrap().0, PAGE.replace("b + 1", "b + 2").replace("Words.", "More words."));
        assert!(patch(&[("a**2", "a**3")]).unwrap_err().contains("2 times") && patch(&[("c", "d")]).unwrap_err().contains("no such text"));
        // `b` is used in the other step.
        let e = patch(&[("b = a**2", "b = a**"), ("Words.", "x")]).unwrap_err();
        assert!(e.contains("b = a**") && e.contains("> b == a**2"), "{e}");
        assert!(write(Change::Write("# Other\n\n  1 + 1\n".into()), 0).is_ok());
        // An error that was there before does not stand in the way.
        let old = Document::parse("c = \n\n  1\n");
        let id = old.blocks().next().unwrap().1.id;
        assert!(check(&old, "c = \n\n  2\n", &HashMap::new()).is_ok() && check(&old, "c = 1 +\n\n  1\n", &HashMap::new()).is_err() && !old.source().is_empty() && id == BlockId(0));
    }

    #[test]
    fn the_model_reads_what_the_reader_sees() {
        let document = Document::parse(PAGE);
        let steps = steps::partition(&document);
        let mut book = Book::with_registry(document.clone(), registry());
        let blocks: Vec<_> = document.blocks().map(|b| b.1.clone()).collect();
        let shown = blocks.iter().map(|b| (b.id, Arc::new(crate::engine::shown(&mut book, b)))).collect();
        let symbols = crate::engine::symbols(&book);
        let desk = Desk { document: &document, steps: &steps, shown: &shown, symbols: &symbols };
        let one = json::obj(desk.read(0, Some(0))).to_json();
        for part in [r#""open_step":"1. One""#, r#""steps":["1. One","2. Two"]"#, r#""name":"a","value":2.0,"min":0.0,"max":5.0,"step":0.5"#, r#""a = 2 (integer)""#, r#"{"block":"b + 1","shows":"5"}"#] {
            assert!(one.contains(part), "{part} in {one}");
        }
        assert!(!one.contains("> b == a**2"));
        let two = json::obj(desk.read(0, Some(1))).to_json();
        assert!(two.contains(r#""lines":["proved: a = 2"]"#) && json::obj(desk.read(0, None)).to_json().contains("## Two"), "{two}");

        let a = blocks.iter().find(|b| b.control().is_some()).unwrap().id;
        assert_eq!(slider(&document, "a", 3.5), Ok((a, 3.5)));
        assert!(slider(&document, "a", 9.0).unwrap_err().contains("0 to 5") && slider(&document, "q", 1.0).unwrap_err().contains("there are: a"));
        assert!(find("zeta").to_json().contains("zeta_zero(k)"));
    }

    #[test]
    fn the_chat_takes_the_tools() {
        let (_, link) = AiServicePort::in_process(manifest()).unwrap();
        drop(link);
        let names: Vec<_> = manifest().tools.into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["maths_read", "maths_set_slider", "maths_insert_step", "maths_patch", "maths_write", "maths_navigate"]);
        // The lines of the brief that show the language are in it.
        let sample = BRIEF.lines().filter(|l| ["a = slider(2", "f = |x|", "  plot(f", "> f(x)**2"].iter().any(|s| l.starts_with(s)));
        let sample: String = sample.map(|l| format!("{}\n\n", l.split("   ").find(|p| !p.trim().is_empty()).unwrap_or(l).split(" -- ").next().unwrap())).collect();
        let sample = sample.replace("plot(f", "  plot(f").replace("    plot", "  plot");
        assert_eq!(check(&Document::parse(""), &sample, &HashMap::new()), Ok(Vec::new()), "{sample}");
    }
}
