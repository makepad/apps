//! What the reader does to the document: every change is text, one gesture is one step back.

use crate::controls::{call_head, defined_value, is_plot, stepped, value_node};
use makepad_maths_core::doc::{Block, BlockId, BlockKind, Document, Edit};
use makepad_maths_core::error::Result;
use makepad_maths_core::splash::lower;
use makepad_maths_core::syntax::{names, OccId, SyntaxKind, SyntaxNode};
use makepad_maths_core::SymId;

pub struct Editor {
    pub document: Document,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The frames of the gesture going on, as one edit.
    gesture: Option<Edit>,
}

/// What the reader can have done with a formula.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verb {
    Simplify,
    Expand,
    Factor,
    Differentiate,
    Plot,
}

impl Editor {
    pub fn new(source: &str) -> Editor {
        Editor { document: Document::parse(source), undo: Vec::new(), redo: Vec::new(), gesture: None }
    }

    /// Takes a change over. `done` ends the gesture it belongs to. Answers whether the text is another.
    fn change(&mut self, change: Result<(Document, Edit)>, done: bool) -> bool {
        let Ok((document, edit)) = change else { return false };
        let changed = edit.old != edit.new;
        if changed {
            self.document = document;
            self.gesture = Some(match self.gesture.take() {
                None => edit,
                Some(so_far) => so_far.then(&edit).unwrap_or_else(|| {
                    self.undo.push(so_far);
                    edit
                }),
            });
            self.redo.clear();
        }
        if done {
            self.finish();
        }
        changed
    }

    pub fn finish(&mut self) {
        self.undo.extend(self.gesture.take().filter(|e| e.old != e.new));
    }

    pub fn can_undo(&self) -> bool {
        self.gesture.is_some() || !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.finish();
        let Some(edit) = self.undo.pop() else { return false };
        let Ok(document) = self.document.apply(&edit.inverse()) else { return false };
        self.document = document;
        self.redo.push(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish();
        let Some(edit) = self.redo.pop() else { return false };
        let Ok(document) = self.document.apply(&edit) else { return false };
        self.document = document;
        self.undo.push(edit);
        true
    }

    pub fn scrub(&mut self, block: BlockId, formula: usize, occ: OccId, text: &str, done: bool) -> bool {
        let change = self.document.scrub(block, formula, occ, text);
        self.change(change, done)
    }

    /// Gives a definition with a slider another value.
    pub fn slide(&mut self, block: BlockId, value: f64, done: bool) -> bool {
        let Some(control) = self.document.block(block).and_then(|b| b.1.control()) else { return false };
        self.define(block, &stepped(&control, value), done)
    }

    /// Writes another number into `a = 2`.
    pub fn define(&mut self, block: BlockId, number: &str, done: bool) -> bool {
        let Some((at, b)) = self.document.block(block) else { return false };
        let Some((_, span)) = defined_value(b) else { return false };
        let change = self.document.edit(at + span.start..at + span.end, number);
        self.change(change, done)
    }

    /// Writes the value a control of a `manipulate(|a| body, 0..1)` starts at: `{range: 0..1, start: 0.4}`.
    pub fn knob(&mut self, block: BlockId, index: usize, value: &str, done: bool) -> bool {
        let Some((at, b)) = self.document.block(block) else { return false };
        let Some(formula) = b.formulas().first().copied() else { return false };
        let Ok(syntax) = &formula.syntax else { return false };
        let Some(control) = call_head(&syntax.root).filter(|c| c.0 == "manipulate").and_then(|c| c.1.get(index + 1)) else { return false };
        let own = syntax.text(control);
        // The whole control at every step of a drag, so that the drag is one edit.
        let text = match &control.kind {
            SyntaxKind::Object(fields) => {
                let (from, to, new) = match (fields.iter().position(|f| &**f == "start"), control.children.last()) {
                    (Some(i), _) => (control.children[i].span.start, control.children[i].span.end, value.to_string()),
                    (None, Some(last)) => (last.span.end, last.span.end, format!(", start: {value}")),
                    (None, None) => return false,
                };
                format!("{}{new}{}", &own[..from - control.span.start], &own[to - control.span.start..])
            }
            SyntaxKind::List => format!("{{choices: {own}, start: {value}}}"),
            _ => format!("{{range: {own}, start: {value}}}"),
        };
        let start = at + formula.span.start;
        let change = self.document.edit(start + control.span.start..start + control.span.end, &text);
        self.change(change, done)
    }

    /// Takes another text for the whole document, as one step back. Only what differs counts as changed.
    pub fn replace(&mut self, source: &str) -> bool {
        self.finish();
        let old = self.document.source();
        let front = old.char_indices().zip(source.chars()).find(|((_, a), b)| a != b).map_or(old.len().min(source.len()), |((i, _), _)| i);
        let same = old[front..].chars().rev().zip(source[front..].chars().rev()).take_while(|(a, b)| a == b).map(|c| c.0.len_utf8()).sum::<usize>();
        let change = self.document.edit(front..old.len() - same, &source[front..source.len() - same]);
        self.change(change, true)
    }

    /// Writes a point into the definition a locator is named after.
    pub fn locate(&mut self, name: &str, at: [f64; 2], done: bool) -> bool {
        let id = SymId::new(name);
        let Some((start, b)) = self.document.blocks().find(|b| b.1.defines() == Some(id)) else { return false };
        let BlockKind::Definition(s) = &b.kind else { return false };
        let Some(value) = s.formula.syntax.as_ref().ok().and_then(|y| value_node(&y.root)) else { return false };
        let start = start + s.formula.span.start;
        let change = self.document.edit(start + value.span.start..start + value.span.end, &format!("[{}, {}]", at[0], at[1]));
        self.change(change, done)
    }

    /// The text of a block without the empty lines after it.
    pub fn text(&self, block: BlockId) -> Option<&str> {
        Some(self.document.block(block)?.1.text.trim_end())
    }

    /// Replaces a block's text; nothing removes the block.
    pub fn rewrite(&mut self, block: BlockId, text: &str) -> bool {
        let Some((at, b)) = self.document.block(block) else { return false };
        let mut text = text.trim_end().to_string();
        // Two spaces make a formula; retyping one without them does not turn it into words, only a `\` does.
        let words = |text: &str| Document::parse(text).blocks().next().is_some_and(|b| matches!(b.1.kind, BlockKind::Prose { .. }));
        if matches!(b.kind, BlockKind::Equation(_)) && !text.starts_with('\\') && words(&text) {
            text = text.lines().map(|l| format!("  {l}\n")).collect::<String>().trim_end().to_string();
        }
        let end = if text.trim().is_empty() { b.text.len() } else { b.text.trim_end().len() };
        let change = self.document.edit(at..at + end, if text.trim().is_empty() { "" } else { text.as_str() });
        self.change(change, true)
    }

    /// Puts a new block behind another, or at the end. Answers its id.
    pub fn insert(&mut self, behind: Option<BlockId>, text: &str) -> Option<BlockId> {
        let source = self.document.source();
        let at = behind.and_then(|b| self.document.block(b)).map_or(source.len(), |(at, b)| at + b.text.len());
        let gap = match &source[..at] {
            "" => "",
            s if s.ends_with("\n\n") => "",
            s if s.ends_with('\n') => "\n",
            _ => "\n\n",
        };
        let change = self.document.edit(at..at, &format!("{gap}{}\n\n", text.trim_end()));
        self.change(change, true);
        self.document.block_at(at + gap.len()).map(|b| b.1.id)
    }

    /// How a function that a block defines is called: `f(x, y)`, with its first parameter.
    fn called(&self, name: &str) -> Option<(String, String)> {
        let id = SymId::new(name);
        let block = self.document.blocks().find(|b| b.1.defines() == Some(id))?.1;
        let root = &block.formulas().first()?.syntax.as_ref().ok()?.root;
        let function = if let SyntaxKind::Define(_) = root.kind { root.children.first()? } else { root };
        let SyntaxKind::Function { params, .. } = &function.kind else { return None };
        Some((format!("{name}({})", params.join(", ")), params.first()?.to_string()))
    }

    /// The line that does something with a formula: with what a definition defines, or with what a plot shows.
    pub fn line(&self, block: &Block, formula: usize, verb: Verb) -> Option<String> {
        let f = *block.formulas().get(formula)?;
        let syntax = f.syntax.as_ref().ok()?;
        let of = |node: &SyntaxNode| match &node.kind {
            SyntaxKind::Name(name) => self.called(name),
            _ => None,
        };
        let (text, own) = match block.defines() {
            Some(name) => self.called(name.name()).map_or_else(|| (name.name().to_string(), None), |(text, x)| (text, Some(x))),
            None => {
                let mut node = &syntax.root;
                let mut own = None;
                if let Some((_, [first, ..])) = call_head(node).filter(|c| is_plot(c.0)) {
                    node = first;
                    // The first curve of `|x| [f, g]` or `[f, g]`.
                    loop {
                        node = match (&node.kind, node.children.first()) {
                            (SyntaxKind::Function { params, .. }, Some(body)) => {
                                own = params.first().map(ToString::to_string);
                                body
                            }
                            (SyntaxKind::List, Some(first)) => first,
                            _ => break,
                        };
                    }
                }
                of(node).map_or_else(|| (syntax.text(node).to_string(), own), |(text, x)| (text, Some(x)))
            }
        };
        // The variable: the function's, or the first name nothing defines.
        let is_free = |name: &str| names::constant(name).is_none() && !self.document.blocks().any(|b| b.1.defines().is_some_and(|d| d.name() == name));
        let x = own.or_else(|| lower(&text, true).ok()?.free.into_iter().find(|n| !n.called && is_free(&n.name)).map(|n| n.name));
        let x = x.unwrap_or_else(|| "x".into());
        Some(match verb {
            Verb::Simplify => format!("  simplify({text})"),
            Verb::Expand => format!("  expand({text})"),
            Verb::Factor => format!("  factor({text})"),
            Verb::Differentiate => format!("  diff({text}, {x})"),
            Verb::Plot => format!("  plot(|{x}| {text}, -5..5, {{grid: true, aspect: 0.5}})"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "a = slider(1, -2..2, 0.5)\n\nP = [0, 1]\n\nf = |x| sin(3*x) + a\n\n  plot(|t| [f(t), 1], -3..3)\n";

    fn ids(e: &Editor) -> Vec<BlockId> {
        e.document.blocks().map(|b| b.1.id).collect()
    }

    #[test]
    fn a_retyped_formula_stays_one() {
        let mut e = Editor::new("  1 + 1\n\nWords\n");
        let id = ids(&e)[0];
        assert!(e.rewrite(id, "bar_chart([1, 2],\n{chart_labels: [\"a\", \"b\"]})"));
        assert_eq!(e.document.source(), "  bar_chart([1, 2],\n  {chart_labels: [\"a\", \"b\"]})\n\nWords\n");
        let id = ids(&e)[0];
        assert!(e.rewrite(id, "b = 3") && e.document.source().starts_with("b = 3\n"));
        let mut e = Editor::new("  1 + 1\n");
        let id = ids(&e)[0];
        assert!(e.rewrite(id, "\\Only words") && e.document.source().starts_with("\\Only words"));
    }

    #[test]
    fn a_drag_is_one_step_back() {
        let mut e = Editor::new(PAGE);
        let id = ids(&e);
        for (k, value) in [0.8, 0.4, -0.2, -1.3].into_iter().enumerate() {
            e.slide(id[0], value, k == 3);
        }
        assert_eq!(e.text(id[0]), Some("a = slider(-1.5, -2..2, 0.5)"));
        let occ = e.document.block(id[2]).unwrap().1.formulas()[0].syntax.as_ref().unwrap().numbers()[0].occ;
        assert!(e.scrub(id[2], 0, occ, "4", false) && e.scrub(id[2], 0, occ, "12", false) && !e.scrub(id[2], 0, occ, "12", true));
        assert!(e.locate("P", [0.25, -2.0], false) && e.locate("P", [0.5, -2.0], true));
        assert!(e.document.source().contains("P = [0.5, -2]") && e.document.source().contains("sin(12*x)"));
        assert!(e.undo() && e.document.source().contains("P = [0, 1]"));
        assert!(e.undo() && e.document.source().contains("sin(3*x)"));
        assert!(e.undo() && !e.can_undo() && e.document.source() == PAGE);
        assert!(e.redo() && e.redo() && e.redo() && !e.redo() && e.document.source().contains("P = [0.5, -2]"));
        assert_eq!(ids(&e), id);
    }

    #[test]
    fn a_control_of_a_picture_writes_its_value() {
        let mut e = Editor::new("  manipulate(|a, b, c| plot(|x| sin(a*x + b), 0..6, {style: c}), 1..5, {range: 0..3, label: \"shift\"}, [red, blue])\n");
        let id = ids(&e)[0];
        assert!(e.knob(id, 0, "2.5", false) && e.knob(id, 0, "3", true) && e.knob(id, 1, "1.5", true) && e.knob(id, 2, "blue", true) && !e.knob(id, 3, "1", true));
        let written = "  manipulate(|a, b, c| plot(|x| sin(a*x + b), 0..6, {style: c}), {range: 1..5, start: 3}, {range: 0..3, label: \"shift\", start: 1.5}, {choices: [red, blue], start: blue})";
        assert_eq!(e.text(id), Some(written));
        assert!(e.undo() && e.undo() && e.undo() && !e.can_undo());
    }

    #[test]
    fn another_text_is_one_step_back() {
        let mut e = Editor::new(PAGE);
        let id = ids(&e);
        let new = PAGE.replace("sin(3*x)", "cos(é*x)");
        assert!(e.replace(&new) && e.document.source() == new && ids(&e) == id && !e.replace(&new));
        assert!(e.undo() && !e.can_undo() && e.document.source() == PAGE);
        assert!(e.replace("aa") && e.replace("a") && e.document.source() == "a" && e.undo() && e.undo());
    }

    #[test]
    fn blocks_come_and_go() {
        let mut e = Editor::new(PAGE);
        let id = ids(&e);
        let b = |e: &Editor, i: usize| e.document.block(id[i]).unwrap().1.clone();
        assert_eq!(e.line(&b(&e, 2), 0, Verb::Differentiate).unwrap(), "  diff(f(x), x)");
        assert_eq!(e.line(&b(&e, 3), 0, Verb::Simplify).unwrap(), "  simplify(f(t))");
        assert_eq!(e.line(&b(&e, 3), 0, Verb::Plot).unwrap(), "  plot(|t| f(t), -5..5, {grid: true, aspect: 0.5})");
        let new = e.insert(Some(id[2]), "  diff(f(x), x)").unwrap();
        assert_eq!((ids(&e)[3], e.text(new)), (new, Some("  diff(f(x), x)")));
        let last = e.insert(None, "A note.").unwrap();
        assert_eq!(*ids(&e).last().unwrap(), last);
        assert!(e.rewrite(new, "") && ids(&e).len() == 5 && e.undo() && e.undo() && e.undo());
        assert_eq!(e.document.source(), PAGE);
    }
}
