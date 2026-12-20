//! code on the AI bus: which file and lines are in front. It reads only;
//! the coding agent in the window is what works on the folder.

use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "code",
        "Makepad Code",
        "The code workspace on screen: its folder, the file in front, the selected lines and the open tabs. It only reports; it does not edit.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The workspace folder, the file in front, its selected lines and unsaved mark, and the open files (folder-relative). No file contents.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
}

/// What is in front. Paths are relative to the workspace folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The workspace folder's name, never its path.
    pub folder: String,
    pub file: Option<String>,
    pub dirty: bool,
    /// One-based, inclusive.
    pub selected: Option<(usize, usize)>,
    pub open: Vec<String>,
    pub unsaved: usize,
}

pub fn context(s: &Snapshot) -> String {
    let Some(file) = &s.file else {
        return format!("Code: folder \"{}\", no file in front, {} open", s.folder, s.open.len());
    };
    let mut text = format!("Code: folder \"{}\", editing {file}", s.folder);
    if s.dirty {
        text.push_str(" (unsaved)");
    }
    match s.selected {
        Some((from, to)) if from == to => text.push_str(&format!(", selection on line {from}")),
        Some((from, to)) => text.push_str(&format!(", lines {from}-{to} selected")),
        None => {}
    }
    text
}

fn state_result(call_id: &str, s: &Snapshot) -> ToolResult {
    // The result has a size bound; many tabs are counted, not all named.
    const NAMED: usize = 64;
    let selected = s.selected.map_or(Value::Null, |(from, to)| {
        json::obj(vec![("from_line", Value::Int(from as i64)), ("to_line", Value::Int(to as i64))])
    });
    let data = json::obj(vec![
        ("folder", json::s(s.folder.clone())),
        ("file", s.file.as_ref().map_or(Value::Null, |f| json::s(f.clone()))),
        ("dirty", Value::Bool(s.dirty)),
        ("selected", selected),
        ("open", Value::Arr(s.open.iter().take(NAMED).map(|p| json::s(p.clone())).collect())),
        ("open_count", Value::Int(s.open.len() as i64)),
        ("unsaved_count", Value::Int(s.unsaved as i64)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(s), "the workspace").with_data(data)
}

pub fn answer(call: &ServiceCall, now: &Snapshot) -> ToolResult {
    let refuse = |why: String| ToolResult::refused(&call.call_id, why);
    if call.tool != "state" {
        return refuse(format!("unknown tool `{}`", call.tool));
    }
    let args = call.args.trim();
    if !args.is_empty() && !matches!(json::parse(args.as_bytes()), Ok(Value::Obj(fields)) if fields.is_empty()) {
        return refuse("state takes no arguments".into());
    }
    state_result(&call.call_id, now)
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
        assert_eq!(m.tool("state").map(|t| t.risk), Some(Risk::Read));
        assert_eq!(m.tools.len(), 1);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        let now = Snapshot {
            folder: "demo".into(),
            file: Some("src/main.rs".into()),
            dirty: true,
            selected: Some((3, 9)),
            open: vec!["src/main.rs".into()],
            unsaved: 1,
        };
        assert_eq!(context(&now), "Code: folder \"demo\", editing src/main.rs (unsaved), lines 3-9 selected");
        assert_eq!(context(&Snapshot { folder: "demo".into(), ..Default::default() }), "Code: folder \"demo\", no file in front, 0 open");
        let answered = answer(&call("state", "{}"), &now);
        let data = json::parse(answered.data.as_bytes()).unwrap();
        assert_eq!(data.get("open_count").and_then(Value::as_i64), Some(1));
        for bad in [("state", r#"{"x":1}"#), ("state", "[]"), ("save", "")] {
            assert_eq!(answer(&call(bad.0, bad.1), &now).outcome, ToolOutcome::Refused, "{bad:?}");
        }
    }
}
