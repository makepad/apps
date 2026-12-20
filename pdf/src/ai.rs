//! pdf on the AI bus: what is open, turning and zooming, and reading the
//! document's text and bookmarks. Nothing here writes the file.

use crate::loader::OutlineEntry;
use crate::widget::PdfStatus;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult, MAX_DATA_BYTES};
use makepad_strict_json::{self as json, Value};

/// Room kept in a result's data for the fields around a list.
const ENVELOPE_BYTES: usize = 512;
/// Characters of page text shown on either side of a search hit.
const SNIPPET_CHARS: usize = 60;

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "pdf",
        "PDF",
        "The PDF viewer on screen: which document and page it shows, turning pages, zooming, searching the document's text and listing its bookmarks. It cannot change the file.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The open document: name, current page, page count, how many pages are parsed, zoom and fit.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "goto_page",
        "Show a page; pages count from 1.",
        r#"{"type":"object","properties":{"page":{"type":"integer","minimum":1}},"required":["page"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "zoom",
        "Change the zoom. Give exactly one of percent, step (in or out) or fit (width or page).",
        r#"{"type":"object","properties":{"percent":{"type":"number","minimum":10,"maximum":800},"step":{"type":"string","enum":["in","out"]},"fit":{"type":"string","enum":["width","page"]}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "search",
        "Find text in the document, ignoring case. Answers page numbers with the words around the first hit on each page. Text inside embedded drawings is not searched.",
        r#"{"type":"object","properties":{"query":{"type":"string"},"from_page":{"type":"integer","minimum":1}},"required":["query"]}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "outline",
        "The document's bookmarks with their page numbers. Use offset to read on when the answer is truncated.",
        r#"{"type":"object","properties":{"offset":{"type":"integer","minimum":0}}}"#,
        Risk::Read,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Zoom {
    Percent(f64),
    In,
    Out,
    FitWidth,
    FitPage,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    /// 1-based.
    Goto(usize),
    Zoom(Zoom),
    Search { query: String, from: usize },
    Outline { offset: usize },
}

/// The call's arguments, when they are an object holding only `allowed` keys.
fn arguments(call: &ServiceCall, allowed: &[&str]) -> Result<Value, ToolResult> {
    let refuse = |why: String| ToolResult::refused(&call.call_id, why);
    let value = match call.args.trim() {
        "" => Value::Obj(Vec::new()),
        text => json::parse(text.as_bytes()).map_err(|e| refuse(e.to_string()))?,
    };
    let Value::Obj(fields) = &value else {
        return Err(refuse("arguments must be an object".into()));
    };
    if let Some((key, _)) = fields.iter().find(|(key, _)| !allowed.contains(&key.as_str())) {
        return Err(refuse(format!("unknown argument `{key}`")));
    }
    Ok(value)
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(i) => Some(*i as f64),
        Value::F64(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

pub fn parse(call: &ServiceCall) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    let count = |value: &Value, key: &str, min: u64| -> Result<Option<usize>, ToolResult> {
        match value.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|n| *n >= min)
                .map(|n| Some(n as usize))
                .ok_or_else(|| refuse(&format!("{key} must be a whole number of at least {min}"))),
        }
    };
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "goto_page" => {
            let args = arguments(call, &["page"])?;
            count(&args, "page", 1)?.map(Command::Goto).ok_or_else(|| refuse("missing `page`"))
        }
        "zoom" => {
            let Value::Obj(mut fields) = arguments(call, &["percent", "step", "fit"])? else {
                return Err(refuse("arguments must be an object"));
            };
            let (Some((key, value)), true) = (fields.pop(), fields.is_empty()) else {
                return Err(refuse("give exactly one of percent, step or fit"));
            };
            let zoom = match (key.as_str(), value.as_str()) {
                ("percent", _) => number(&value)
                    .filter(|p| (10.0..=800.0).contains(p))
                    .map(Zoom::Percent)
                    .ok_or_else(|| refuse("percent must be between 10 and 800"))?,
                ("step", Some("in")) => Zoom::In,
                ("step", Some("out")) => Zoom::Out,
                ("fit", Some("width")) => Zoom::FitWidth,
                ("fit", Some("page")) => Zoom::FitPage,
                _ => return Err(refuse("step is `in` or `out`; fit is `width` or `page`")),
            };
            Ok(Command::Zoom(zoom))
        }
        "search" => {
            let args = arguments(call, &["query", "from_page"])?;
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .ok_or_else(|| refuse("search needs a non-empty `query`"))?;
            Ok(Command::Search { query: query.into(), from: count(&args, "from_page", 1)?.unwrap_or(1) })
        }
        "outline" => {
            let args = arguments(call, &["offset"])?;
            Ok(Command::Outline { offset: count(&args, "offset", 0)?.unwrap_or(0) })
        }
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

/// The volatile line the model sees: the document and page, nothing that
/// changes while merely scrolling within a page.
pub fn context(status: &PdfStatus) -> String {
    if let Some(error) = &status.error {
        format!("PDF: {error}")
    } else if status.page_count == 0 {
        match status.name.as_str() {
            "" | "no document" => "PDF: no document open".into(),
            name => format!("PDF: opening {name}"),
        }
    } else {
        format!("PDF: {}, page {} of {}", status.name, status.page, status.page_count)
    }
}

pub fn state_result(call_id: &str, status: &PdfStatus) -> ToolResult {
    let fit = if status.fit_width {
        "width"
    } else if status.fit_page {
        "page"
    } else {
        "none"
    };
    let open = status.page_count > 0;
    let data = json::obj(vec![
        ("name", if open { json::s(&status.name) } else { Value::Null }),
        ("page", Value::Int(status.page as i64)),
        ("page_count", Value::Int(status.page_count as i64)),
        ("pages_parsed", Value::Int(status.loaded as i64)),
        ("zoom_percent", Value::Int(status.zoom_pct.into())),
        ("fit", json::s(fit)),
        ("thumbnails", Value::Bool(status.thumbs)),
        ("error", status.error.as_ref().map_or(Value::Null, json::s)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(status), "read the viewer").with_data(data)
}

/// The words around the first hit, `None` when the page has no hit.
fn snippet(text: &str, needle: &[char]) -> Option<String> {
    let chars: Vec<char> = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let at = chars
        .windows(needle.len())
        .position(|w| w.iter().zip(needle).all(|(a, b)| fold(*a) == *b))?;
    let start = at.saturating_sub(SNIPPET_CHARS);
    let end = (at + needle.len() + SNIPPET_CHARS).min(chars.len());
    Some(chars[start..end].iter().collect::<String>().trim().to_string())
}

pub fn search_result(call_id: &str, texts: &[String], page_count: usize, query: &str, from: usize) -> ToolResult {
    if page_count == 0 {
        return ToolResult::unavailable(call_id, "no document is open");
    }
    let needle: Vec<char> = query.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    let mut hits = Vec::new();
    let mut bytes = ENVELOPE_BYTES;
    let mut next_page = None;
    for (index, text) in texts.iter().enumerate().skip(from - 1) {
        let Some(snippet) = snippet(text, &needle) else { continue };
        let hit = json::obj(vec![("page", Value::Int(index as i64 + 1)), ("snippet", json::s(snippet))]);
        bytes += hit.to_json().len() + 1;
        if bytes > MAX_DATA_BYTES {
            next_page = Some(index + 1);
            break;
        }
        hits.push(hit);
    }
    let unparsed = page_count.saturating_sub(texts.len());
    let mut summary = format!("{} page(s) hold the text", hits.len());
    if let Some(page) = next_page {
        summary.push_str(&format!("; more from page {page}"));
    }
    if unparsed > 0 {
        summary.push_str(&format!("; {unparsed} page(s) not parsed yet"));
    }
    let data = json::obj(vec![
        ("hits", Value::Arr(hits)),
        ("next_page", next_page.map_or(Value::Null, |p| Value::Int(p as i64))),
        ("unparsed_pages", Value::Int(unparsed as i64)),
    ])
    .to_json();
    ToolResult::ok(call_id, summary, "searched the document").with_data(data)
}

pub fn outline_result(call_id: &str, entries: &[OutlineEntry], offset: usize) -> ToolResult {
    let mut items = Vec::new();
    let mut bytes = ENVELOPE_BYTES;
    for entry in entries.iter().skip(offset) {
        let item = json::obj(vec![
            // A title is a label; a pathological one must not fill the answer alone.
            ("title", json::s(entry.title.chars().take(200).collect::<String>())),
            ("depth", Value::Int(entry.depth as i64)),
            ("page", entry.page.map_or(Value::Null, |p| Value::Int(p as i64 + 1))),
        ]);
        bytes += item.to_json().len() + 1;
        if bytes > MAX_DATA_BYTES {
            break;
        }
        items.push(item);
    }
    let end = offset + items.len();
    let next = (end < entries.len()).then_some(end);
    let summary = if entries.is_empty() {
        "the document has no bookmarks".to_string()
    } else {
        format!("{} of {} bookmarks", items.len(), entries.len())
    };
    let data = json::obj(vec![
        ("total", Value::Int(entries.len() as i64)),
        ("entries", Value::Arr(items)),
        ("next_offset", next.map_or(Value::Null, |n| Value::Int(n as i64))),
    ])
    .to_json();
    ToolResult::ok(call_id, summary, "read the bookmarks").with_data(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_ai_services::wire::ToolOutcome;

    fn call(tool: &str, args: &str) -> ServiceCall {
        ServiceCall {
            call_id: "c1".into(),
            tool: tool.into(),
            args: args.into(),
            caller: None,
            origin: makepad_ai_services::CallOrigin::Conversation,
        }
    }

    #[test]
    fn manifest_validates_and_includes_state() {
        let m = manifest();
        m.validate().unwrap();
        for (name, risk) in [("state", Risk::Read), ("goto_page", Risk::Act), ("zoom", Risk::Act), ("search", Risk::Read), ("outline", Risk::Read)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 5);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        assert_eq!(parse(&call("state", "")).unwrap(), Command::State);
        assert_eq!(parse(&call("goto_page", r#"{"page":3}"#)).unwrap(), Command::Goto(3));
        assert_eq!(parse(&call("zoom", r#"{"fit":"page"}"#)).unwrap(), Command::Zoom(Zoom::FitPage));
        for bad in [("goto_page", r#"{"page":0}"#), ("zoom", "{}"), ("zoom", r#"{"percent":5}"#), ("zoom", r#"{"step":"in","fit":"page"}"#), ("search", r#"{"query":" "}"#), ("state", r#"{"x":1}"#)] {
            assert_eq!(parse(&call(bad.0, bad.1)).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        let status = PdfStatus { name: "a.pdf".into(), page: 2, page_count: 3, loaded: 3, zoom_pct: 125, ..Default::default() };
        let result = state_result("c1", &status);
        let data = json::parse(result.data.as_bytes()).unwrap();
        assert_eq!(data.get("page").and_then(Value::as_i64), Some(2));
        assert_eq!(data.get("zoom_percent").and_then(Value::as_i64), Some(125));
        assert_eq!(context(&status), "PDF: a.pdf, page 2 of 3");
    }

    #[test]
    fn search_and_outline_answer_whole_entries() {
        let texts = vec!["Alpha\nBeta".to_string(), "gamma".into(), "the BETA test".into()];
        let found = search_result("c1", &texts, 4, "beta", 1);
        let data = json::parse(found.data.as_bytes()).unwrap();
        let hits = data.get("hits").and_then(Value::as_arr).unwrap();
        assert_eq!(hits.iter().filter_map(|h| h.get("page").and_then(Value::as_i64)).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(data.get("unparsed_pages").and_then(Value::as_i64), Some(1));
        assert_eq!(search_result("c1", &[], 0, "beta", 1).outcome, ToolOutcome::Unavailable);

        let entries: Vec<OutlineEntry> = (0..500).map(|i| OutlineEntry { title: "chapter".repeat(10), depth: 0, page: Some(i) }).collect();
        let listed = outline_result("c1", &entries, 0);
        assert!(listed.data.len() <= MAX_DATA_BYTES);
        let data = json::parse(listed.data.as_bytes()).unwrap();
        let next = data.get("next_offset").and_then(Value::as_u64).unwrap() as usize;
        assert_eq!(data.get("entries").and_then(Value::as_arr).unwrap().len(), next);
    }
}
