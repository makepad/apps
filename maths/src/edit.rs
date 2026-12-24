//! What the reader does to the document: every change is text, one gesture is one step back.

use crate::controls::{call_head, defined_value, stepped};
use makepad_maths_core::doc::{Block, BlockId, BlockKind, Document, Edit};
use makepad_maths_core::error::Result;
use makepad_maths_core::syntax::{OccId, SyntaxKind};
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

    /// Writes the value a control of a `Manipulate[body, {a, 0, 1}]` starts at: `{{a, 0.4}, 0, 1}`.
    pub fn knob(&mut self, block: BlockId, index: usize, value: &str, done: bool) -> bool {
        let Some((at, b)) = self.document.block(block) else { return false };
        let Some(formula) = b.formulas().first().copied() else { return false };
        let Ok(syntax) = &formula.syntax else { return false };
        let named = call_head(&syntax.root).filter(|c| c.0 == "Manipulate").and_then(|c| c.1.get(index + 1)?.children.first());
        let Some(named) = named else { return false };
        let text = match (&named.kind, &named.children[..]) {
            (SyntaxKind::List, [name, _, label @ ..]) => {
                let label: String = label.iter().map(|l| format!(", {}", syntax.text(l))).collect();
                format!("{{{}, {value}{label}}}", syntax.text(name))
            }
            _ => format!("{{{}, {value}}}", syntax.text(named)),
        };
        let start = at + formula.span.start;
        let change = self.document.edit(start + named.span.start..start + named.span.end, &text);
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
        let Some(rhs) = s.formula.syntax.as_ref().ok().and_then(|y| y.root.children.get(1)) else { return false };
        let start = start + s.formula.span.start;
        let change = self.document.edit(start + rhs.span.start..start + rhs.span.end, &format!("{{{}, {}}}", at[0], at[1]));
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

    /// The line that does something with a formula: with what a definition defines, or with what a plot shows.
    pub fn line(&self, block: &Block, formula: usize, verb: Verb) -> Option<String> {
        let f = *block.formulas().get(formula)?;
        let syntax = f.syntax.as_ref().ok()?;
        let mut node = &syntax.root;
        if block.defines().is_some() {
            node = node.children.first()?;
        }
        if let Some((_, [first, ..])) = call_head(node).filter(|c| c.0.contains("Plot")) {
            node = if first.kind == SyntaxKind::List { first.children.first().unwrap_or(first) } else { first };
        }
        let text = syntax.text(node).to_string();
        // The variable: the first name nothing defines.
        let mut variable = None;
        node.walk(&mut |n| if let SyntaxKind::Name(name) = &n.kind {
            let own = SymId::new(name);
            let free = name.starts_with(|c: char| c.is_lowercase()) && !self.document.blocks().any(|b| b.1.defines() == Some(own));
            if free && variable.is_none() && symbol_like(name) {
                variable = Some(name.to_string());
            }
        });
        let x = variable.unwrap_or_else(|| "x".into());
        Some(match verb {
            Verb::Simplify => format!("  Simplify[{text}]"),
            Verb::Expand => format!("  Expand[{text}]"),
            Verb::Factor => format!("  Factor[{text}]"),
            Verb::Differentiate => format!("  D[{text}, {x}]"),
            Verb::Plot => format!("  Plot[{text}, {{{x}, -5, 5}}, GridLines -> True, AspectRatio -> 0.5]"),
        })
    }
}

/// Functions written in small letters, `sin` or `sqrt`, are no variables.
fn symbol_like(name: &str) -> bool {
    name.chars().count() <= 2 || !["sin", "cos", "tan", "exp", "log", "sqrt", "abs"].contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "a = 1 from -2 to 2 step 0.5\n\nP = {0, 1}\n\nf(x) = Sin[3 x] + a\n\n  Plot[{f(t), 1}, {t, -3, 3}]\n";

    fn ids(e: &Editor) -> Vec<BlockId> {
        e.document.blocks().map(|b| b.1.id).collect()
    }

    #[test]
    fn a_retyped_formula_stays_one() {
        let mut e = Editor::new("  1 + 1\n\nWords\n");
        let id = ids(&e)[0];
        assert!(e.rewrite(id, "BarChart[{1, 2},\nChartLabels -> {a, b}]"));
        assert_eq!(e.document.source(), "  BarChart[{1, 2},\n  ChartLabels -> {a, b}]\n\nWords\n");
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
        assert_eq!(e.text(id[0]), Some("a = -1.5 from -2 to 2 step 0.5"));
        let occ = e.document.block(id[2]).unwrap().1.formulas()[0].syntax.as_ref().unwrap().numbers()[0].occ;
        assert!(e.scrub(id[2], 0, occ, "4", false) && e.scrub(id[2], 0, occ, "12", false) && !e.scrub(id[2], 0, occ, "12", true));
        assert!(e.locate("P", [0.25, -2.0], false) && e.locate("P", [0.5, -2.0], true));
        assert!(e.document.source().contains("P = {0.5, -2}") && e.document.source().contains("Sin[12 x]"));
        assert!(e.undo() && e.document.source().contains("P = {0, 1}"));
        assert!(e.undo() && e.document.source().contains("Sin[3 x]"));
        assert!(e.undo() && !e.can_undo() && e.document.source() == PAGE);
        assert!(e.redo() && e.redo() && e.redo() && !e.redo() && e.document.source().contains("P = {0.5, -2}"));
        assert_eq!(ids(&e), id);
    }

    #[test]
    fn a_control_of_a_picture_writes_its_value() {
        let mut e = Editor::new("  Manipulate[Plot[Sin[a x + b], {x, 0, 6}], {a, 1, 5}, {{b, 0, \"shift\"}, 0, 3}]\n");
        let id = ids(&e)[0];
        assert!(e.knob(id, 0, "2.5", false) && e.knob(id, 0, "3", true) && e.knob(id, 1, "1.5", true) && !e.knob(id, 2, "1", true));
        assert_eq!(e.text(id), Some("  Manipulate[Plot[Sin[a x + b], {x, 0, 6}], {{a, 3}, 1, 5}, {{b, 1.5, \"shift\"}, 0, 3}]"));
        assert!(e.undo() && e.undo() && !e.can_undo());
    }

    #[test]
    fn another_text_is_one_step_back() {
        let mut e = Editor::new(PAGE);
        let id = ids(&e);
        let new = PAGE.replace("Sin[3 x]", "Cos[é x]");
        assert!(e.replace(&new) && e.document.source() == new && ids(&e) == id && !e.replace(&new));
        assert!(e.undo() && !e.can_undo() && e.document.source() == PAGE);
        assert!(e.replace("aa") && e.replace("a") && e.document.source() == "a" && e.undo() && e.undo());
    }

    #[test]
    fn blocks_come_and_go() {
        let mut e = Editor::new(PAGE);
        let id = ids(&e);
        let b = |e: &Editor, i: usize| e.document.block(id[i]).unwrap().1.clone();
        assert_eq!(e.line(&b(&e, 2), 0, Verb::Differentiate).unwrap(), "  D[f(x), x]");
        assert_eq!(e.line(&b(&e, 3), 0, Verb::Simplify).unwrap(), "  Simplify[f(t)]");
        let new = e.insert(Some(id[2]), "  D[f(x), x]").unwrap();
        assert_eq!((ids(&e)[3], e.text(new)), (new, Some("  D[f(x), x]")));
        let last = e.insert(None, "A note.").unwrap();
        assert_eq!(*ids(&e).last().unwrap(), last);
        assert!(e.rewrite(new, "") && ids(&e).len() == 5 && e.undo() && e.undo() && e.undo());
        assert_eq!(e.document.source(), PAGE);
    }
}
