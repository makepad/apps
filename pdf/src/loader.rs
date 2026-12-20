//! The off-thread document loader.
//!
//! The `PdfView` widget draws lazily already — its `PortalList` only walks
//! the ops of the pages that are actually on screen — but *parsing* is not
//! lazy: `PdfView::load_pdf_data` reads the xref, resolves every page and
//! decompresses every content stream in one synchronous call, on whatever
//! thread it is called from. For a 300-page document that is seconds of
//! frozen UI.
//!
//! So pdf does not call it. A worker thread owns the file bytes, parses
//! page by page, and streams finished [`CachedPage`]s to the UI over a
//! `ToUISender` (which pokes the UI signal, so the viewer wakes up on
//! `Event::Signal` with no polling). The viewer hands each batch straight
//! to `PdfView::append_pages`. Page one is sent on its own, so it appears as
//! soon as it exists; the batches then grow so the tail of a long document
//! costs a handful of wakeups rather than one per page.
//!
//! Nothing in here parses anything itself: `PdfDocument` and
//! `parse_content_stream` are `makepad-pdf-parse`, exactly what the widget
//! calls — this only moves the calls off the UI thread.

use makepad_pdf_parse::{
    content::{parse_content_stream, PdfOp, TextArrayItem},
    document::PdfDocument,
    PdfDict, PdfObj, PdfPage,
};
use makepad_widgets::makepad_platform::thread::{
    CancellationToken, Class, SubmitError, TaskHandle, TaskPool, ToUISender,
};
use makepad_widgets::{CachedPage, Cx};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SendError;

/// The first send is a single page (show something now), then 2, 4, 8...
const FIRST_BATCH: usize = 1;
const MAX_BATCH: usize = 16;

/// What the worker tells the viewer.
pub enum PdfLoadEvent {
    /// The document opened: page count known, nothing parsed yet.
    Opened { page_count: usize, open_ms: u64 },
    /// The document's bookmarks, in reading order. Empty when it has none.
    Outline { entries: Vec<OutlineEntry> },
    /// The next run of parsed pages, in document order, with each page's text.
    Pages { pages: Vec<CachedPage>, texts: Vec<String> },
    /// Every page is parsed.
    Done { total_ms: u64 },
    /// The file could not be read or is not a PDF we understand.
    Failed { message: String },
}

impl std::fmt::Debug for PdfLoadEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Opened {
                page_count,
                open_ms,
            } => write!(f, "Opened({page_count} pages, {open_ms}ms)"),
            Self::Outline { entries } => write!(f, "Outline({})", entries.len()),
            Self::Pages { pages, .. } => write!(f, "Pages({})", pages.len()),
            Self::Done { total_ms } => write!(f, "Done({total_ms}ms)"),
            Self::Failed { message } => write!(f, "Failed({message})"),
        }
    }
}

/// One bookmark of the document.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    pub title: String,
    /// 0 for a top-level entry.
    pub depth: usize,
    /// 0-based page, when the bookmark names a page directly.
    pub page: Option<usize>,
}

/// A generation-tagged loader event. A result from a cancelled document can
/// never be mistaken for the document that replaced it.
#[derive(Debug)]
pub struct PdfLoadMsg {
    pub generation: u64,
    pub event: PdfLoadEvent,
}

/// Read and parse `path` on the runtime pool, streaming the result to `tx`.
///
/// Returns immediately. Cancellation is checked between pages, so opening a
/// replacement document does not leave the old parse burning a pool worker.
pub fn spawn_load(
    pool: &TaskPool,
    path: PathBuf,
    tx: ToUISender<PdfLoadMsg>,
    generation: u64,
    cancel: CancellationToken,
) -> Result<TaskHandle<()>, SubmitError> {
    pool.submit(Class::Background, move || {
        let started = Cx::monotonic_now();

        if cancel.is_cancelled() {
            return;
        }

        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(error) => {
                let _ = send(&tx, generation, PdfLoadEvent::Failed {
                    message: format!("{}: {}", file_name(&path), error),
                });
                return;
            }
        };

        let mut doc = match PdfDocument::parse(&data) {
            Ok(doc) => doc,
            Err(error) => {
                let _ = send(&tx, generation, PdfLoadEvent::Failed {
                    message: format!("{}: not a readable PDF ({error:?})", file_name(&path)),
                });
                return;
            }
        };

        let page_count = doc.page_count();
        if cancel.is_cancelled()
            || send(
                &tx,
                generation,
                PdfLoadEvent::Opened {
                page_count,
                    open_ms: elapsed_ms(started),
                },
            )
            .is_err()
        {
            return;
        }

        let entries = outline(&mut doc);
        if send(&tx, generation, PdfLoadEvent::Outline { entries }).is_err() {
            return;
        }

        let mut batch: Vec<CachedPage> = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        let mut batch_target = FIRST_BATCH;
        for index in 0..page_count {
            if cancel.is_cancelled() {
                return;
            }
            let (page, text) = parse_one(&mut doc, index);
            batch.push(page);
            texts.push(text);
            if batch.len() >= batch_target {
                let pages = std::mem::take(&mut batch);
                let texts = std::mem::take(&mut texts);
                if send(&tx, generation, PdfLoadEvent::Pages { pages, texts }).is_err() {
                    return;
                }
                batch_target = (batch_target * 2).min(MAX_BATCH);
            }
        }
        if !batch.is_empty()
            && send(&tx, generation, PdfLoadEvent::Pages { pages: batch, texts }).is_err()
        {
            return;
        }

        let _ = send(&tx, generation, PdfLoadEvent::Done {
            total_ms: elapsed_ms(started),
        });
    })
}

fn send(
    tx: &ToUISender<PdfLoadMsg>,
    generation: u64,
    event: PdfLoadEvent,
) -> Result<(), SendError<PdfLoadMsg>> {
    tx.send(PdfLoadMsg { generation, event })
}

fn elapsed_ms(started: f64) -> u64 {
    ((Cx::monotonic_now() - started).max(0.0) * 1000.0) as u64
}

/// One page and its text, or an empty sheet of the same nominal size when
/// the page or its content stream is broken — a bad page must not take the
/// document down.
fn parse_one(doc: &mut PdfDocument, index: usize) -> (CachedPage, String) {
    match doc.page(index) {
        Ok(page) => {
            let ops = parse_content_stream(&page.content_data).unwrap_or_default();
            let text = page_text(&page, &ops);
            (CachedPage::new(page, ops), text)
        }
        Err(_) => (CachedPage::new(PdfPage::default(), Vec::new()), String::new()),
    }
}

/// A `TJ` gap at least this wide, in thousandths of an em, separates words.
const WORD_GAP: f64 = -180.0;

/// The words of one page's content stream, lines broken where the text
/// position moves down. Text inside form XObjects is not included.
fn page_text(page: &PdfPage, ops: &[PdfOp]) -> String {
    let mut out = String::new();
    let mut font = None;
    let mut line_y = None;
    let show = |out: &mut String, font: Option<&str>, bytes: &[u8]| {
        match font.and_then(|name| page.fonts.get(name)) {
            Some(font) => out.push_str(&makepad_pdf_parse::decode_text(font, bytes)),
            None => out.extend(bytes.iter().map(|&b| b as char)),
        }
    };
    fn gap(out: &mut String, with: char) {
        if !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(with);
        }
    }
    for op in ops {
        match op {
            PdfOp::SetFont(name, _) => font = Some(name.as_str()),
            PdfOp::MoveText(_, y) | PdfOp::MoveTextSetLeading(_, y) => {
                gap(&mut out, if *y != 0.0 { '\n' } else { ' ' });
                line_y = line_y.map(|at: f64| at + y);
            }
            PdfOp::SetTextMatrix(m) => {
                gap(&mut out, if line_y.is_some_and(|at| at != m[5]) { '\n' } else { ' ' });
                line_y = Some(m[5]);
            }
            PdfOp::NextLine => gap(&mut out, '\n'),
            PdfOp::EndText => gap(&mut out, ' '),
            PdfOp::ShowText(bytes) => show(&mut out, font, bytes),
            PdfOp::ShowTextNextLine(bytes) | PdfOp::ShowTextNextLineSpacing(_, _, bytes) => {
                gap(&mut out, '\n');
                show(&mut out, font, bytes);
            }
            PdfOp::ShowTextArray(items) => {
                for item in items {
                    match item {
                        TextArrayItem::Text(bytes) => show(&mut out, font, bytes),
                        TextArrayItem::Adjustment(by) if *by <= WORD_GAP => gap(&mut out, ' '),
                        TextArrayItem::Adjustment(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The `/Outlines` tree in reading order. A node seen before ends its chain,
/// so a looping file cannot hang the loader.
pub fn outline(doc: &mut PdfDocument) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    let Some(first) = doc
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get("Outlines").cloned())
        .and_then(|outlines| doc.resolve_dict(&outlines).ok())
        .and_then(|outlines| outlines.get("First").cloned())
    else {
        return entries;
    };
    let mut seen = HashSet::new();
    // An explicit stack: the nesting depth comes from the file.
    let mut stack = vec![(first, 0usize)];
    while let Some((node, depth)) = stack.pop() {
        if let PdfObj::Ref(r) = &node {
            if !seen.insert(r.num) {
                continue;
            }
        }
        let Ok(dict) = doc.resolve_dict(&node) else {
            continue;
        };
        if let Some(next) = dict.get("Next") {
            stack.push((next.clone(), depth));
        }
        if let Some(child) = dict.get("First") {
            stack.push((child.clone(), depth + 1));
        }
        let title = match dict.get("Title").and_then(|t| doc.resolve(t).ok()) {
            Some(PdfObj::Str(bytes)) => text_string(&bytes),
            _ => String::new(),
        };
        let page = destination_page(doc, &dict);
        entries.push(OutlineEntry { title, depth, page });
    }
    entries
}

fn destination_page(doc: &mut PdfDocument, dict: &PdfDict) -> Option<usize> {
    let dest = match dict.get("Dest") {
        Some(dest) => dest.clone(),
        None => {
            let action = doc.resolve_dict(dict.get("A")?).ok()?;
            if action.get_name("S") != Some("GoTo") {
                return None;
            }
            action.get("D")?.clone()
        }
    };
    let dest = doc.resolve(&dest).ok()?;
    let page = dest.as_array()?.first()?.as_ref()?;
    doc.page_index_of(page.num)
}

/// A PDF text string: UTF-16BE behind a byte order mark, else one byte per char.
fn text_string(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFE, 0xFF]) {
        Some(rest) => {
            let units = rest.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]]));
            char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
        }
        None => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// The last path component, for messages.
pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_document_parses_page_by_page() {
        // The same generator examples/pdf uses for its demo document: 25
        // pages of text, tables, charts and shapes.
        let data = makepad_pdf_parse::generate_test_pdf(25);
        let mut doc = PdfDocument::parse(&data).expect("generated PDF parses");
        assert_eq!(doc.page_count(), 25);
        let (page, text) = parse_one(&mut doc, 0);
        assert_eq!(page.size().x, 612.0);
        assert_eq!(page.size().y, 792.0);
        assert!(!text.trim().is_empty(), "a generated page has words to search");
        assert!(outline(&mut doc).is_empty(), "a document without bookmarks has no outline");
    }

    #[test]
    fn a_broken_page_still_yields_a_sheet() {
        // A document with a plausible header but no usable body: every page
        // request fails, and the fallback sheet keeps its nominal size.
        let mut doc = match PdfDocument::parse(b"%PDF-1.4\n%%EOF\n") {
            Ok(doc) => doc,
            // Refusing the file outright is also fine — that path reports
            // Failed instead, and there is nothing to fall back to.
            Err(_) => return,
        };
        let (page, _) = parse_one(&mut doc, 0);
        assert_eq!(page.size().y, 792.0);
    }

    #[test]
    fn names_come_from_the_last_path_component() {
        assert_eq!(file_name(Path::new("/a/b/paper.pdf")), "paper.pdf");
        assert_eq!(file_name(Path::new("paper.pdf")), "paper.pdf");
    }
}
