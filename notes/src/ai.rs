//! Assistant tools over the notes on screen: read the state, search and read
//! notes, and change them the way the editor does (edits join the note's undo
//! history; delete moves a note to Recently Deleted).

use crate::engine::{self, cap_preview_chars, display_title};
use crate::model::*;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "notes",
        "Notes",
        "Notes stored on this device: folders, search, the full text of a note, and editing.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The open folder, search text, selected note, undo availability and note counts.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "search",
        "Find active notes whose title or body contains the query. Answers id, title, preview, folder, edited_ms and pinned.",
        r#"{"type":"object","properties":{"query":{"type":"string","description":"text to find"}},"required":["query"]}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "read",
        "Read one active note by id: folder, title, complete source, timestamps and pinned state.",
        r#"{"type":"object","properties":{"id":{"type":"string","description":"note id such as n000001"}},"required":["id"]}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "create",
        "Create a note and show it. The title is its first line.",
        r#"{"type":"object","properties":{"title":{"type":"string","maxLength":512},"body":{"type":"string","maxLength":32768},"folder":{"type":"string","enum":["notes","work","personal"]}},"required":["title"],"additionalProperties":false}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "append",
        "Add text on a new line at the end of a note.",
        r#"{"type":"object","properties":{"id":{"type":"string"},"text":{"type":"string","minLength":1,"maxLength":32768}},"required":["id","text"],"additionalProperties":false}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "replace_section",
        "Replace the text under one Markdown heading (# or ##) of a note, keeping the heading.",
        r#"{"type":"object","properties":{"id":{"type":"string"},"heading":{"type":"string","minLength":1,"maxLength":512},"text":{"type":"string","maxLength":32768}},"required":["id","heading","text"],"additionalProperties":false}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "delete",
        "Delete a note. It moves to Recently Deleted.",
        r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        Risk::Destructive,
    ))
    .with_tool(ToolDef::new(
        "open",
        "Show one note in the editor.",
        r#"{"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}"#,
        Risk::Act,
    ))
}

/// Whether a call changes the document or what is on screen.
pub fn is_change(tool: &str) -> bool {
    matches!(tool, "create" | "append" | "replace_section" | "delete" | "open")
}

/// The read-only `state` tool.
pub fn state(load: LoadState, doc: &NotesDocument, ui: &NotesUi, call: &ServiceCall) -> ToolResult {
    let fields = match parse_object(&call.args) {
        Ok(fields) => fields,
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    if let Err(e) = require_only(&fields, &[]) {
        return ToolResult::refused(&call.call_id, e);
    }
    let loaded = load == LoadState::Ready;
    let selected = ui.selected.filter(|_| loaded).and_then(|id| doc.note(id)).map_or(Value::Null, |note| {
        let editor = ui.editor.as_ref().filter(|e| e.note_id == note.id);
        json::obj(vec![
            ("id", json::s(note.id.wire())),
            ("title", json::s(cap_preview_chars(&display_title(&note.source), MAX_PREVIEW_CHARS))),
            ("editing", Value::Bool(editor.is_some_and(|e| e.mode == EditorMode::Edit))),
            ("can_undo", Value::Bool(editor.is_some_and(|e| !e.undo.is_empty()))),
            ("deleted", Value::Bool(note.is_deleted())),
        ])
    });
    let data = json::obj(vec![
        ("loaded", Value::Bool(loaded)),
        ("collection", json::s(ui.collection.label())),
        ("query", json::s(cap_preview_chars(&ui.query, MAX_PREVIEW_CHARS))),
        ("selected", selected),
        ("notes", Value::Int(if loaded { engine::active_count(doc) as i64 } else { 0 })),
    ])
    .to_json();
    ToolResult::ok(&call.call_id, data.clone(), "").with_data(data)
}

/// Apply one changing tool. The document and the view state are replaced
/// together, and only when every step succeeded.
pub fn change(
    doc: &mut NotesDocument,
    ui: &mut NotesUi,
    call: &ServiceCall,
    wall_ms: i64,
    elapsed_ms: i64,
) -> ToolResult {
    let mut next_doc = doc.clone();
    let mut next_ui = ui.clone();
    match apply(&mut next_doc, &mut next_ui, call, wall_ms, elapsed_ms) {
        Ok((id, note)) => {
            *doc = next_doc;
            *ui = next_ui;
            let data = json::obj(vec![("id", json::s(id.wire()))]).to_json();
            ToolResult::ok(&call.call_id, format!("{note} {}", id.wire()), note).with_data(data)
        }
        Err(e) => ToolResult::failed(&call.call_id, e),
    }
}

fn apply(
    doc: &mut NotesDocument,
    ui: &mut NotesUi,
    call: &ServiceCall,
    wall_ms: i64,
    elapsed_ms: i64,
) -> Result<(NoteId, &'static str), String> {
    let allowed: &[&str] = match call.tool.as_str() {
        "create" => &["title", "body", "folder"],
        "append" => &["id", "text"],
        "replace_section" => &["id", "heading", "text"],
        _ => &["id"],
    };
    let fields = parse_object(&call.args)?;
    require_only(&fields, allowed)?;
    let text = |key: &str| match field(&fields, key)? {
        Value::Str(s) => Ok(s.as_str()),
        _ => Err(format!("{key} must be a string")),
    };
    if call.tool == "create" {
        let title = text("title")?.trim();
        let body = if fields.iter().any(|(k, _)| k == "body") { text("body")? } else { "" };
        if title.is_empty() || title.contains('\n') {
            return Err("title must be one nonempty line".into());
        }
        let folder = if fields.iter().any(|(k, _)| k == "folder") {
            Some(FolderId::parse(text("folder")?).ok_or("folder must be notes, work or personal")?)
        } else {
            None
        };
        if let Some(folder) = folder {
            ui.collection = Collection::Folder(folder);
        } else if !ui.collection.allows_create() {
            ui.collection = Collection::All;
        }
        let id = engine::create_note(doc, ui, wall_ms)?;
        let source = if body.is_empty() { title.to_string() } else { format!("{title}\n{body}") };
        write(doc, ui, id, source, wall_ms, elapsed_ms)?;
        return Ok((id, "created"));
    }
    let id = NoteId::parse(text("id")?).ok_or("invalid id")?;
    let note = doc.note(id).filter(|n| !n.is_deleted()).ok_or("not_found")?;
    match call.tool.as_str() {
        "append" => {
            let added = text("text")?;
            if added.is_empty() {
                return Err("text must not be empty".into());
            }
            let mut source = note.source.clone();
            if !source.is_empty() && !source.ends_with('\n') {
                source.push('\n');
            }
            source.push_str(added);
            write(doc, ui, id, source, wall_ms, elapsed_ms)?;
            Ok((id, "appended to"))
        }
        "replace_section" => {
            let source = replace_section(&note.source, text("heading")?.trim(), text("text")?)?;
            write(doc, ui, id, source, wall_ms, elapsed_ms)?;
            Ok((id, "updated"))
        }
        "delete" => {
            engine::delete_note(doc, ui, id, wall_ms)?;
            Ok((id, "deleted"))
        }
        "open" => {
            if !engine::in_collection(note, ui.collection) {
                ui.collection = Collection::All;
            }
            ui.query.clear();
            engine::select_note(doc, ui, id);
            Ok((id, "opened"))
        }
        other => Err(format!("unknown tool `{other}`")),
    }
}

/// Write a note's new source as one step of its undo history.
fn write(
    doc: &mut NotesDocument,
    ui: &mut NotesUi,
    id: NoteId,
    source: String,
    wall_ms: i64,
    elapsed_ms: i64,
) -> Result<(), String> {
    let session = match ui.editor.as_mut().filter(|e| e.note_id == id) {
        Some(session) => session,
        None => ui.history.entry(id).or_insert_with(|| EditSession::new(id)),
    };
    let caret = ByteSelection::caret(source.len());
    engine::set_source(doc, session, source, caret, wall_ms, elapsed_ms, EditKind::Paste)?;
    Ok(())
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let line = line.trim();
    line.strip_prefix("# ")
        .map(|t| (1, t.trim()))
        .or_else(|| line.strip_prefix("## ").map(|t| (2, t.trim())))
}

/// The source with the lines under `name` (up to the next heading of the
/// same or a higher level) replaced by `text`.
fn replace_section(source: &str, name: &str, text: &str) -> Result<String, String> {
    let lines: Vec<&str> = source.split('\n').collect();
    let mut found = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| heading(line).filter(|(_, t)| t.eq_ignore_ascii_case(name)).map(|(level, _)| (i, level)));
    let (start, level) = found.next().ok_or_else(|| format!("no heading `{name}` in this note"))?;
    if found.next().is_some() {
        return Err(format!("this note has more than one heading `{name}`"));
    }
    let end = lines[start + 1..]
        .iter()
        .position(|line| heading(line).is_some_and(|(l, _)| l <= level))
        .map_or(lines.len(), |at| start + 1 + at);
    let mut out = lines[..=start].to_vec();
    if !text.is_empty() {
        out.extend(text.trim_end_matches('\n').split('\n'));
    }
    out.extend_from_slice(&lines[end..]);
    Ok(out.join("\n"))
}

fn parse_object(args: &str) -> Result<Vec<(String, Value)>, String> {
    match json::parse(args.as_bytes()) {
        Ok(Value::Obj(fields)) => Ok(fields),
        Ok(_) => Err("arguments must be an object".into()),
        Err(e) => Err(e.to_string()),
    }
}

fn require_only(fields: &[(String, Value)], keys: &[&str]) -> Result<(), String> {
    for (k, _) in fields {
        if !keys.contains(&k.as_str()) {
            return Err(format!("unknown argument `{k}`"));
        }
    }
    Ok(())
}

fn field<'a>(fields: &'a [(String, Value)], key: &str) -> Result<&'a Value, String> {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .ok_or_else(|| format!("missing `{key}`"))
}

pub fn answer(load: LoadState, doc: &NotesDocument, call: &ServiceCall) -> ToolResult {
    if load != LoadState::Ready {
        return ToolResult::unavailable(&call.call_id, "not_ready");
    }
    match call.tool.as_str() {
        "search" => search(doc, call),
        "read" => read(doc, call),
        other => ToolResult::refused(
            &call.call_id,
            format!("unknown tool `{other}`; this app has state, search, read, create, append, replace_section, delete and open"),
        ),
    }
}

fn search(doc: &NotesDocument, call: &ServiceCall) -> ToolResult {
    let fields = match parse_object(&call.args) {
        Ok(f) => f,
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    if let Err(e) = require_only(&fields, &["query"]) {
        return ToolResult::refused(&call.call_id, e);
    }
    let query = match field(&fields, "query") {
        Ok(Value::Str(s)) => s,
        Ok(_) => return ToolResult::refused(&call.call_id, "query must be a string"),
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return ToolResult::refused(&call.call_id, "query must be a nonempty string");
    }
    if trimmed.len() > MAX_SEARCH_QUERY_BYTES {
        return ToolResult::refused(&call.call_id, "query is too long");
    }
    let hits = engine::search_active(doc, trimmed);
    let total = hits.len();
    let take = hits.iter().take(MAX_SEARCH_HITS);
    let mut items = Vec::new();
    // Reserve the complete envelope, including the worst-case boolean length.
    let envelope_bytes = json::obj(vec![
        ("total", Value::Int(total as i64)),
        ("truncated", Value::Bool(false)),
        ("hits", Value::Arr(Vec::new())),
    ])
    .to_json()
    .len();
    let mut output_bytes = envelope_bytes;
    for note in take {
        let item = json::obj(vec![
            ("id", json::s(note.id.wire())),
            ("title", json::s(display_title(&note.source))),
            (
                "preview",
                json::s(cap_preview_chars(&engine::display_preview(&note.source), MAX_PREVIEW_CHARS)),
            ),
            ("folder", json::s(note.folder.as_str())),
            ("edited_ms", Value::Int(note.edited_ms)),
            ("pinned", Value::Bool(note.pinned)),
        ]);
        let item_bytes = item.to_json().len() + usize::from(!items.is_empty());
        if output_bytes + item_bytes > MAX_SEARCH_OUTPUT_BYTES {
            break;
        }
        output_bytes += item_bytes;
        items.push(item);
    }
    let truncated = items.len() < total;
    let data = json::obj(vec![
        ("total", Value::Int(total as i64)),
        ("truncated", Value::Bool(truncated)),
        ("hits", Value::Arr(items)),
    ])
    .to_json();
    let text = if truncated {
        format!("{total} notes matched; results truncated")
    } else {
        format!("{total} notes matched")
    };
    ToolResult::ok(&call.call_id, text, "").with_data(data)
}

fn read(doc: &NotesDocument, call: &ServiceCall) -> ToolResult {
    let fields = match parse_object(&call.args) {
        Ok(f) => f,
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    if let Err(e) = require_only(&fields, &["id"]) {
        return ToolResult::refused(&call.call_id, e);
    }
    let id_s = match field(&fields, "id") {
        Ok(Value::Str(s)) => s,
        Ok(_) => return ToolResult::refused(&call.call_id, "id must be a string"),
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    let Some(id) = NoteId::parse(id_s) else {
        return ToolResult::refused(&call.call_id, "invalid id");
    };
    let Some(note) = doc.note(id) else {
        return ToolResult::failed(&call.call_id, "not_found");
    };
    if note.is_deleted() {
        return ToolResult::failed(&call.call_id, "not_found");
    }
    let data = json::obj(vec![
        ("id", json::s(note.id.wire())),
        ("folder", json::s(note.folder.as_str())),
        ("title", json::s(display_title(&note.source))),
        ("source", json::s(&note.source)),
        ("created_ms", Value::Int(note.created_ms)),
        ("edited_ms", Value::Int(note.edited_ms)),
        ("pinned", Value::Bool(note.pinned)),
    ])
    .to_json();
    if data.len() > MAX_READ_OUTPUT_BYTES {
        return ToolResult::failed(&call.call_id, "note is too large to read");
    }
    ToolResult::ok(&call.call_id, display_title(&note.source), "").with_data(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::set_source;
    use crate::model::{ByteSelection, EditKind, EditSession};
    use crate::seed;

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
    fn search_limits_whole_results_and_always_returns_complete_json() {
        for title in ["€".repeat(10_000), "a".repeat(30_000), "\"".repeat(30_000)] {
            let mut doc = NotesDocument::empty(0);
            for id in 1..=3 {
                doc.notes.push(Note {
                    id: NoteId(id), folder: FolderId::Notes,
                    source: format!("{title}\nneedle"), pinned: false,
                    created_ms: 0, edited_ms: 0, deleted_ms: None,
                });
            }
            doc.next_id = 4;
            assert!(crate::storage::decode(&crate::storage::encode(&doc).unwrap()).is_ok());
            let before = doc.clone();
            let result = answer(LoadState::Ready, &doc, &call("search", r#"{"query":"needle"}"#));
            assert_eq!(result.outcome, makepad_ai_services::wire::ToolOutcome::Ok);
            assert!(result.data.len() <= MAX_SEARCH_OUTPUT_BYTES);
            let data = json::parse(result.data.as_bytes()).unwrap();
            assert_eq!(data.get("total").and_then(Value::as_i64), Some(3));
            assert_eq!(data.get("truncated").and_then(Value::as_bool), Some(true));
            let hits = data.get("hits").and_then(Value::as_arr).unwrap();
            assert!(!hits.is_empty() && hits.len() < 3);
            for hit in hits {
                assert_eq!(hit.get("title").and_then(Value::as_str), Some(title.as_str()));
            }
            assert_eq!(doc, before);
        }
    }

    #[test]
    fn manifest_marks_delete_destructive() {
        let m = manifest();
        m.validate().unwrap();
        assert_eq!(m.id, "notes");
        let tools: Vec<_> = m.tools.iter().map(|t| (t.name.as_str(), t.risk)).collect();
        assert_eq!(tools, [
            ("state", Risk::Read),
            ("search", Risk::Read),
            ("read", Risk::Read),
            ("create", Risk::Act),
            ("append", Risk::Act),
            ("replace_section", Risk::Act),
            ("delete", Risk::Destructive),
            ("open", Risk::Act),
        ]);
    }

    #[test]
    fn changes_are_undoable_and_all_or_nothing() {
        let now = 1_788_955_200_000;
        let mut doc = seed::generate(now);
        let mut ui = engine::initial_ui(&doc);
        let run = |doc: &mut NotesDocument, ui: &mut NotesUi, tool: &str, args: &str| {
            change(doc, ui, &call(tool, args), now, 0)
        };
        let made = run(&mut doc, &mut ui, "create", r###"{"title":"Plan","body":"## Todo\nold\n## Later\nkeep","folder":"work"}"###);
        assert!(made.outcome.is_ok(), "{}", made.text);
        let id = ui.selected.unwrap();
        let args = format!(r#"{{"id":"{}","heading":"todo","text":"new"}}"#, id.wire());
        assert!(run(&mut doc, &mut ui, "replace_section", &args).outcome.is_ok());
        assert_eq!(doc.note(id).unwrap().source, "Plan\n## Todo\nnew\n## Later\nkeep");
        let args = format!(r#"{{"id":"{}","text":"more"}}"#, id.wire());
        assert!(run(&mut doc, &mut ui, "append", &args).outcome.is_ok());
        assert!(doc.note(id).unwrap().source.ends_with("keep\nmore"));
        assert_eq!(ui.editor.as_ref().unwrap().undo.len(), 3);

        let before = (doc.clone(), ui.clone());
        for (tool, args) in [
            ("create", r#"{"title":" "}"#.to_string()),
            ("create", format!(r#"{{"title":"big","body":"{}"}}"#, "x".repeat(MAX_SOURCE_BYTES + 1))),
            ("append", r#"{"id":"n999999","text":"x"}"#.to_string()),
            ("replace_section", format!(r#"{{"id":"{}","heading":"none","text":""}}"#, id.wire())),
        ] {
            assert!(!run(&mut doc, &mut ui, tool, &args).outcome.is_ok(), "{tool}");
            assert_eq!((&doc, &ui), (&before.0, &before.1), "{tool} left a partial change");
        }

        let args = format!(r#"{{"id":"{}"}}"#, id.wire());
        assert!(run(&mut doc, &mut ui, "delete", &args).outcome.is_ok());
        assert!(doc.note(id).unwrap().is_deleted());
        assert!(!run(&mut doc, &mut ui, "open", &args).outcome.is_ok());
        let seen = state(LoadState::Ready, &doc, &ui, &call("state", "{}"));
        assert!(seen.data.contains("\"loaded\":true"));
    }

    #[test]
    fn search_and_read_use_accepted_edits_and_skip_deleted() {
        let mut doc = seed::generate(1_788_955_200_000);
        let mut session = EditSession::new(NoteId(1));
        let now = doc.seed_anchor_ms;
        set_source(
            &mut doc,
            &mut session,
            "Weekend groceries\n\nUNSAVED_TOKEN basil".into(),
            ByteSelection::caret(0),
            now,
            0,
            EditKind::Paste,
        )
        .unwrap();
        let found = answer(
            LoadState::Ready,
            &doc,
            &call("search", r#"{"query":"UNSAVED_TOKEN"}"#),
        );
        assert_eq!(found.outcome, makepad_ai_services::wire::ToolOutcome::Ok);
        assert!(found.data.contains("n000001"));
        let missing = answer(
            LoadState::Ready,
            &doc,
            &call("read", r#"{"id":"n000019"}"#),
        );
        assert!(missing.text.contains("not_found"));
        let ready = answer(LoadState::Loading, &doc, &call("search", r#"{"query":"a"}"#));
        assert!(ready.text.contains("not_ready"));
        let bad = answer(LoadState::Ready, &doc, &call("search", r#"{"query":"a","extra":1}"#));
        assert_eq!(bad.outcome, makepad_ai_services::wire::ToolOutcome::Refused);
        let empty = answer(LoadState::Ready, &doc, &call("search", r#"{"query":"   "}"#));
        assert_eq!(empty.outcome, makepad_ai_services::wire::ToolOutcome::Refused);
        let huge = "x".repeat(MAX_SEARCH_QUERY_BYTES + 1);
        let over = answer(
            LoadState::Ready,
            &doc,
            &call("search", &format!(r#"{{"query":"{huge}"}}"#)),
        );
        assert_eq!(over.outcome, makepad_ai_services::wire::ToolOutcome::Refused);
        let read_ok = answer(LoadState::Ready, &doc, &call("read", r#"{"id":"n000001"}"#));
        assert!(read_ok.data.contains("UNSAVED_TOKEN"));
    }
}
