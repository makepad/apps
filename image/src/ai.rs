//! image on the AI bus: which picture is open, how it is shown, and what its
//! file says. Zoom and rotation change the view only, never the file.

use crate::widget::ImageSnapshot;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "image",
        "Image",
        "The picture viewer on screen: the open picture, its zoom and rotation, and its file details. Rotating and zooming change the view only; the file is never written.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The open picture: name, pixel size, place in its folder, zoom, fit and rotation.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "zoom",
        "Zoom about the middle of the view. Give exactly one of percent or step.",
        r#"{"type":"object","properties":{"percent":{"type":"number","minimum":5,"maximum":3200},"step":{"type":"string","enum":["in","out"]}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "fit",
        "Show the whole picture in the window (the default), or at actual size (100%).",
        r#"{"type":"object","properties":{"mode":{"type":"string","enum":["window","actual"]}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "rotate",
        "Turn the view clockwise; negative degrees turn it back.",
        r#"{"type":"object","properties":{"degrees":{"type":"integer","enum":[90,180,270,-90]}},"required":["degrees"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "metadata",
        "File details of the open picture: name, folder, format, byte size, pixel size and modification time.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    Metadata,
    ZoomPercent(f64),
    ZoomStep { closer: bool },
    Fit,
    ActualSize,
    /// Clockwise quarter turns.
    Rotate(u8),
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

pub fn parse(call: &ServiceCall) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "metadata" => arguments(call, &[]).map(|_| Command::Metadata),
        "zoom" => {
            let args = arguments(call, &["percent", "step"])?;
            let percent = args.get("percent").map(|v| match v {
                Value::Int(i) => Some(*i as f64),
                Value::F64(f) => Some(*f),
                _ => None,
            });
            match (percent, args.get("step").map(Value::as_str)) {
                (Some(Some(p)), None) if (5.0..=3200.0).contains(&p) => Ok(Command::ZoomPercent(p)),
                (None, Some(Some("in"))) => Ok(Command::ZoomStep { closer: true }),
                (None, Some(Some("out"))) => Ok(Command::ZoomStep { closer: false }),
                _ => Err(refuse("give either percent (5 to 3200) or step (`in` or `out`)")),
            }
        }
        "fit" => match arguments(call, &["mode"])?.get("mode").map(Value::as_str) {
            None | Some(Some("window")) => Ok(Command::Fit),
            Some(Some("actual")) => Ok(Command::ActualSize),
            _ => Err(refuse("mode is `window` or `actual`")),
        },
        "rotate" => match arguments(call, &["degrees"])?.get("degrees").and_then(Value::as_i64) {
            Some(degrees @ (90 | 180 | 270 | -90)) => Ok(Command::Rotate((degrees.rem_euclid(360) / 90) as u8)),
            _ => Err(refuse("degrees must be 90, 180, 270 or -90")),
        },
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

fn file_name(snapshot: &ImageSnapshot) -> Option<String> {
    snapshot.path.as_ref()?.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The volatile line the model sees; zoom is left out so wheeling is quiet.
pub fn context(snapshot: &ImageSnapshot) -> String {
    let Some(name) = file_name(snapshot) else {
        return "Image: no picture open".into();
    };
    let size = if snapshot.width > 0 {
        format!(", {}x{}", snapshot.width, snapshot.height)
    } else {
        String::new()
    };
    format!("Image: {name} ({} of {}{size})", snapshot.index, snapshot.count)
}

fn view_fields(snapshot: &ImageSnapshot) -> Vec<(&'static str, Value)> {
    vec![
        ("name", file_name(snapshot).map_or(Value::Null, json::s)),
        ("index", Value::Int(snapshot.index as i64)),
        ("count", Value::Int(snapshot.count as i64)),
        ("width", Value::Int(snapshot.width.into())),
        ("height", Value::Int(snapshot.height.into())),
        ("zoom_percent", Value::Int(snapshot.zoom_pct.into())),
        ("fit", Value::Bool(snapshot.fit)),
        ("rotation", Value::Int(i64::from(snapshot.turns) * 90)),
    ]
}

pub fn state_result(call_id: &str, snapshot: &ImageSnapshot) -> ToolResult {
    ToolResult::ok(call_id, context(snapshot), "read the viewer").with_data(json::obj(view_fields(snapshot)).to_json())
}

pub fn metadata_result(call_id: &str, snapshot: &ImageSnapshot) -> ToolResult {
    let Some(path) = &snapshot.path else {
        return ToolResult::unavailable(call_id, "no picture is open");
    };
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) => return ToolResult::failed(call_id, format!("cannot read the file: {e}")),
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(Value::Null, |d| Value::Int(d.as_secs() as i64));
    let format = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    let folder = path.parent().map(|p| p.display().to_string());
    let data = json::obj(vec![
        ("name", file_name(snapshot).map_or(Value::Null, json::s)),
        ("folder", folder.map_or(Value::Null, json::s)),
        ("format", format.map_or(Value::Null, json::s)),
        ("bytes", Value::Int(meta.len() as i64)),
        ("width", Value::Int(snapshot.width.into())),
        ("height", Value::Int(snapshot.height.into())),
        ("modified_unix", modified),
    ])
    .to_json();
    ToolResult::ok(call_id, context(snapshot), "read the file details").with_data(data)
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
        for (name, risk) in [("state", Risk::Read), ("zoom", Risk::Act), ("fit", Risk::Act), ("rotate", Risk::Act), ("metadata", Risk::Read)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 5);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        assert_eq!(parse(&call("fit", "")).unwrap(), Command::Fit);
        assert_eq!(parse(&call("zoom", r#"{"percent":150}"#)).unwrap(), Command::ZoomPercent(150.0));
        assert_eq!(parse(&call("rotate", r#"{"degrees":-90}"#)).unwrap(), Command::Rotate(3));
        for bad in [("zoom", "{}"), ("zoom", r#"{"percent":1}"#), ("rotate", r#"{"degrees":45}"#), ("fit", r#"{"mode":"tall"}"#), ("state", "[]")] {
            assert_eq!(parse(&call(bad.0, bad.1)).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        let snapshot = ImageSnapshot { path: Some("shots/cat.png".into()), index: 2, count: 5, width: 40, height: 30, zoom_pct: 100, fit: false, turns: 1 };
        assert_eq!(context(&snapshot), "Image: cat.png (2 of 5, 40x30)");
        let data = json::parse(state_result("c1", &snapshot).data.as_bytes()).unwrap();
        assert_eq!(data.get("rotation").and_then(Value::as_i64), Some(90));
        assert_eq!(context(&ImageSnapshot::default()), "Image: no picture open");
        assert_eq!(metadata_result("c1", &ImageSnapshot::default()).outcome, ToolOutcome::Unavailable);
    }
}
