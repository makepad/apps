//! photos on the AI bus: read tools over the wall on screen, a filter and
//! an add.
//!
//! `state` says what the wall shows right now; the same words are the live
//! context.
//! `search{query}` finds pictures by the words they carry (for the comic
//! archive: the date and the hover text), `show{item}` glides the wall
//! onto one, `summary` says what is open. `add{path}` bakes one picture
//! from disk into the open library — the way a generated image lands on
//! the wall — and answers LATER, when the bake thread reports; the view
//! carries that answer through its reply hook, so `answer` says
//! [`Answered::Later`] and the caller (the port, the module executor)
//! waits. Under the window manager the port is the bus, standalone it is
//! the F10 overlay's in-process link, as a module it is the executor —
//! the same `answer` in every case.

use crate::view::PhotosView;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json as json;
use makepad_widgets::*;
use std::path::{Path, PathBuf};

/// A call's answer: now, or later through the view's reply hook.
pub enum Answered {
    Now(ToolResult),
    Later,
}

/// The manifest: who the app is and the tools it exposes.
pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "photos",
        "Photos",
        "The picture wall on screen — a pannable, zoomable grid of a baked \
         collection (each picture's title is whatever words the library \
         recorded for it). Its tools only \
         look: search the words the pictures carry, and show one picture by \
         its id from a search. `add` puts a picture file from this machine \
         on the wall — a generated image saved under the makepad home, or \
         a file in the person's home — and shows it.",
    )
    .with_tool(ToolDef::new(
        "state",
        "What the wall shows now: the library, how many pictures and how many are shown, the filter words and the picked picture.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "search",
        "Find pictures whose title or link contains every word of the query. Answers up to 12 hits as `id — title`; use an id with show.",
        r#"{"type":"object","properties":{"query":{"type":"string","description":"words to look for"}},"required":["query"]}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "show",
        "Glide the wall onto one picture so the person sees it large.",
        r#"{"type":"object","properties":{"item":{"type":"integer","description":"a picture id from search"}},"required":["item"]}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "filter",
        "Filter the wall on screen to the pictures whose title or link holds every word, best first — the pictures fly to their new places; an empty query shows everything again. Use search to LIST matches, filter to SHOW them.",
        r#"{"type":"object","properties":{"query":{"type":"string","description":"words to keep on the wall; empty clears"}},"required":["query"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "summary",
        "How many pictures the wall shows and from which library.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "add",
        "Add a picture file from this machine to the wall and show it: an absolute path to a PNG/JPEG/WebP/GIF under the makepad home's gen folder or under the person's home. Bakes it into the open library; answers when done.",
        r#"{"type":"object","properties":{"path":{"type":"string","description":"absolute path of the image file"},"title":{"type":"string","description":"a caption for the wall, optional"}},"required":["path"]}"#,
        Risk::Act,
    ))
}

/// What the wall shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The library folder's name, never its path; empty with none open.
    pub library: String,
    pub pictures: usize,
    pub shown: usize,
    pub query: String,
    pub selected: Option<(i64, String)>,
}

pub fn snapshot(cx: &mut Cx, view: &PhotosView) -> Snapshot {
    Snapshot {
        library: Path::new(view.library_root()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        pictures: view.pictures(),
        shown: view.visible_count(cx),
        query: view.query(cx),
        selected: view.selected().map(|s| (s.item, s.title.chars().take(120).collect())),
    }
}

pub fn context(s: &Snapshot) -> String {
    if s.pictures == 0 {
        return "Photos: no pictures on the wall".into();
    }
    let mut text = format!("Photos: {} pictures in library \"{}\"", s.pictures, s.library);
    if !s.query.is_empty() {
        let query: String = s.query.chars().take(120).collect();
        text.push_str(&format!(", filtered to \"{query}\" ({} shown)", s.shown));
    }
    if let Some((item, title)) = &s.selected {
        text.push_str(&format!("; picked #{item} {title}"));
    }
    text
}

pub fn state_result(call_id: &str, s: &Snapshot) -> ToolResult {
    let selected = s.selected.as_ref().map_or(json::Value::Null, |(item, title)| {
        json::obj(vec![("id", json::Value::Int(*item)), ("title", json::s(title.clone()))])
    });
    let data = json::obj(vec![
        ("library", json::s(s.library.clone())),
        ("pictures", json::Value::Int(s.pictures as i64)),
        ("shown", json::Value::Int(s.shown as i64)),
        ("query", json::s(s.query.clone())),
        ("selected", selected),
    ])
    .to_json();
    ToolResult::ok(call_id, context(s), "the wall").with_data(data)
}

/// One string argument of a call, trimmed; `None` when absent or not a string.
fn str_arg(call: &ServiceCall, key: &str) -> Option<String> {
    match json::parse(call.args.as_bytes()) {
        Ok(json::Value::Obj(fields)) => fields
            .into_iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.as_str().map(|s| s.trim().to_string())),
        _ => None,
    }
}

/// One integer argument of a call (a JSON number, or a numeric string).
fn int_arg(call: &ServiceCall, key: &str) -> Option<i64> {
    match json::parse(call.args.as_bytes()) {
        Ok(json::Value::Obj(fields)) => fields.into_iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
            json::Value::Int(i) => Some(i),
            json::Value::F64(f) => Some(f as i64),
            json::Value::Str(s) => s.trim().parse().ok(),
            _ => None,
        }),
        _ => None,
    }
}

/// Answer one call against the wall. Every branch answers; unknown names
/// are refused with the names that exist.
pub fn answer(cx: &mut Cx, view: &mut PhotosView, call: &ServiceCall) -> Answered {
    Answered::Now(match call.tool.as_str() {
        "add" => {
            let id = call.call_id.as_str();
            let Some(path) = str_arg(call, "path").filter(|p| !p.is_empty()) else {
                return Answered::Now(ToolResult::refused(id, "add needs an absolute `path` to an image file"));
            };
            let path = PathBuf::from(&path);
            if let Err(why) = addable(&path) {
                return Answered::Now(ToolResult::refused(id, why));
            }
            let title = str_arg(call, "title").filter(|t| !t.is_empty()).unwrap_or_else(|| {
                path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
            });
            return match view.start_add(cx, id, &path, &title) {
                Ok(()) => Answered::Later,
                Err(why) => Answered::Now(ToolResult::failed(id, why)),
            };
        }
        _ => answer_now(cx, view, call),
    })
}

/// The jail for `add`: an existing image file under the makepad home's
/// `gen` folder (where the assistant's pictures land) or under the
/// person's own home. Never a relative path, never anything else.
pub fn addable(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("refused: the path must be absolute".to_string());
    }
    let ext_ok = path
        .extension()
        .map(|e| matches!(e.to_string_lossy().to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"))
        .unwrap_or(false);
    if !ext_ok {
        return Err("refused: only png, jpg, jpeg, webp or gif files go on the wall".to_string());
    }
    let inside = allowed_roots().iter().any(|root| path.starts_with(root));
    if !inside {
        return Err("refused: only files under the makepad home's gen folder or the person's home".to_string());
    }
    if !path.is_file() {
        return Err(format!("refused: {} is not a file on this machine", path.display()));
    }
    Ok(())
}

/// Where an added picture may come from. The generated-image root follows
/// AI Chat's app state home. The person's home also supplies pictures.
pub fn allowed_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    // With neither override, the user-home entries below cover the default.
    if std::env::var_os("MAKEPAD_HOME").is_some_and(|home| !home.is_empty())
        || std::env::var_os("MAKEPAD_TEST_HOME").is_some_and(|home| Path::new(&home).is_absolute())
    {
        roots.push(makepad_platform::home::app_state_home().join("gen"));
    }
    if let Some(user_home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let user_home = PathBuf::from(user_home);
        roots.push(user_home.join(".makepad").join("gen"));
        roots.push(user_home);
    }
    roots
}

fn answer_now(cx: &mut Cx, view: &mut PhotosView, call: &ServiceCall) -> ToolResult {
    let id = call.call_id.as_str();
    match call.tool.as_str() {
        "state" => state_result(id, &snapshot(cx, view)),
        "search" => {
            let Some(query) = str_arg(call, "query").filter(|q| !q.is_empty()) else {
                return ToolResult::refused(id, "search needs a `query`");
            };
            let hits = view.search(cx, &query);
            if hits.is_empty() {
                return ToolResult::ok(id, format!("nothing on the wall matches \"{query}\""), "no matches");
            }
            let text = hits
                .iter()
                .map(|(item, title, _)| format!("{item} — {}", title.chars().take(160).collect::<String>()))
                .collect::<Vec<_>>()
                .join("\n");
            let data = json::Value::Arr(
                hits.iter()
                    .map(|(item, title, link)| {
                        json::obj(vec![("id", json::Value::Int(*item)), ("title", json::s(title.clone())), ("link", json::s(link.clone()))])
                    })
                    .collect(),
            )
            .to_json();
            ToolResult::ok(id, text, format!("{} match(es)", hits.len())).with_data(data)
        }
        "show" => {
            let Some(item) = int_arg(call, "item") else {
                return ToolResult::refused(id, "show needs an `item` id from search");
            };
            if view.show(cx, item) {
                ToolResult::ok(id, format!("showing picture {item}"), "shown")
            } else {
                ToolResult::failed(id, format!("no picture {item} on the wall"))
            }
        }
        "filter" => {
            let query = str_arg(call, "query").unwrap_or_default();
            view.set_query(cx, &query);
            let shown = view.visible_count(cx);
            let total = view.pictures();
            if query.is_empty() {
                ToolResult::ok(id, format!("the wall shows all {total} pictures again"), "cleared")
            } else if shown == 0 {
                ToolResult::ok(id, format!("nothing on the wall matches \"{query}\""), "no matches")
            } else {
                ToolResult::ok(id, format!("the wall shows the {shown} of {total} pictures matching \"{query}\""), format!("{shown} shown"))
            }
        }
        "summary" => ToolResult::ok(id, view.summary(), "the wall"),
        other => ToolResult::refused(id, format!("photos has no tool `{other}`; it has state, search, show, filter, summary, add")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_validates_and_only_reads() {
        let m = manifest();
        assert_eq!(m.id, "photos");
        m.validate().expect("a manifest the wire accepts");
        assert_eq!(m.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["state", "search", "show", "filter", "summary", "add"]);
        assert!(m.tools.iter().filter(|t| t.name != "add" && t.name != "filter").all(|t| t.risk == Risk::Read));
        assert_eq!(m.tool("filter").unwrap().risk, Risk::Act);
        assert_eq!(m.tool("add").unwrap().risk, Risk::Act);
    }

    #[test]
    fn manifest_validates_and_includes_state() {
        let m = manifest();
        m.validate().unwrap();
        for (name, risk) in [("state", Risk::Read), ("filter", Risk::Act), ("add", Risk::Act)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
    }

    #[test]
    fn the_state_reads_from_memory() {
        let now = Snapshot { library: "photos".into(), pictures: 30, shown: 4, query: "robot".into(), selected: Some((7, "a robot".into())) };
        assert_eq!(context(&now), "Photos: 30 pictures in library \"photos\", filtered to \"robot\" (4 shown); picked #7 a robot");
        let data = json::parse(state_result("c", &now).data.as_bytes()).unwrap();
        assert_eq!(data.get("shown").and_then(json::Value::as_i64), Some(4));
        assert_eq!(context(&Snapshot::default()), "Photos: no pictures on the wall");
    }

    #[test]
    fn arguments_are_read_by_name_and_kind() {
        let call = ServiceCall { call_id: "c".into(), tool: "show".into(), args: r#"{"item": 42, "query": " robot "}"#.into(), caller: None, origin: makepad_ai_services::CallOrigin::Conversation };
        assert_eq!(int_arg(&call, "item"), Some(42));
        assert_eq!(str_arg(&call, "query").as_deref(), Some("robot"));
        let text_id = ServiceCall { call_id: "c".into(), tool: "show".into(), args: r#"{"item": "7"}"#.into(), caller: None, origin: makepad_ai_services::CallOrigin::Conversation };
        assert_eq!(int_arg(&text_id, "item"), Some(7));
        assert_eq!(int_arg(&call, "nope"), None);
        let bad = ServiceCall { call_id: "c".into(), tool: "show".into(), args: "[]".into(), caller: None, origin: makepad_ai_services::CallOrigin::Conversation };
        assert_eq!(int_arg(&bad, "item"), None);
    }

    #[test]
    fn add_takes_only_image_files_inside_the_allowed_roots() {
        assert!(addable(Path::new("relative.png")).unwrap_err().contains("absolute"), "a relative image path must be refused");
        assert!(addable(Path::new("/etc/passwd")).unwrap_err().contains("only png"), "a non-image extension must be refused");
        assert!(addable(Path::new("/etc/hosts.png")).unwrap_err().contains("only files under"), "images outside the allowed roots must be refused");
        let home = std::env::var_os("HOME").map(PathBuf::from).expect("HOME");
        let missing = home.join("surely-not-here-zz.png");
        assert!(addable(&missing).unwrap_err().contains("not a file"), "a missing image in the person's home must reach the file check");
        assert!(allowed_roots().contains(&makepad_platform::home::app_state_home().join("gen")), "Photos must accept the current instance's AI Chat gen directory");
    }
}
