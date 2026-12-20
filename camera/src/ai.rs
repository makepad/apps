//! camera on the AI bus: what the viewfinder runs, the cameras there are, and
//! the shutter. Taking a picture waits for the person to confirm. The app
//! records no video, so there is no tool for it.

use crate::view::CameraSnapshot;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};
use std::path::PathBuf;

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "camera",
        "Camera",
        "The camera app on screen: which camera the viewfinder runs, and taking one still photo into the camera roll (Photos shows it). It does not record video.",
    )
    .with_tool(ToolDef::new(
        "state",
        "Camera access, the running camera and its picture size, whether a shot is in progress, and the last shot's file name.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "list_devices",
        "The cameras on this machine, which face they point and which one is running.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "capture_photo",
        "Take one still photo with the running camera and save it to the camera roll. Answers when the file is written.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Request,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    ListDevices,
    Capture,
}

/// No tool takes arguments.
pub fn parse(call: &ServiceCall) -> Result<Command, ToolResult> {
    let command = match call.tool.as_str() {
        "state" => Command::State,
        "list_devices" => Command::ListDevices,
        "capture_photo" => Command::Capture,
        other => return Err(ToolResult::refused(&call.call_id, format!("unknown tool `{other}`"))),
    };
    let none = match call.args.trim() {
        "" => true,
        text => matches!(json::parse(text.as_bytes()), Ok(Value::Obj(fields)) if fields.is_empty()),
    };
    if !none {
        return Err(ToolResult::refused(&call.call_id, "this tool takes no arguments"));
    }
    Ok(command)
}

pub fn cannot_capture(snapshot: &CameraSnapshot) -> Option<&'static str> {
    if snapshot.access != "granted" {
        Some("the app has no camera access")
    } else if snapshot.running.is_none() {
        Some("no camera is running")
    } else if snapshot.busy {
        Some("a shot is already being taken")
    } else {
        None
    }
}

fn shot_name(snapshot: &CameraSnapshot) -> Option<String> {
    snapshot.last_shot.as_ref()?.file_name().map(|n| n.to_string_lossy().into_owned())
}

pub fn context(snapshot: &CameraSnapshot) -> String {
    let mut text = match (snapshot.access, snapshot.running) {
        ("denied", _) => "Camera: access is off".to_string(),
        ("waiting", _) => "Camera: waiting for access".to_string(),
        (_, Some((at, width, height))) => match snapshot.cameras.get(at) {
            Some(camera) => format!("Camera: {} running at {width}x{height}", camera.name),
            None => "Camera: starting".to_string(),
        },
        _ if snapshot.cameras.is_empty() => "Camera: no camera found".to_string(),
        _ => "Camera: starting".to_string(),
    };
    if let Some(error) = &snapshot.error {
        text.push_str(&format!("; error: {error}"));
    }
    if let Some(name) = shot_name(snapshot) {
        text.push_str(&format!("; last shot {name}"));
    }
    text
}

pub fn state_result(call_id: &str, snapshot: &CameraSnapshot) -> ToolResult {
    let running = snapshot.running.and_then(|(at, width, height)| {
        let camera = snapshot.cameras.get(at)?;
        Some(json::obj(vec![
            ("name", json::s(&camera.name)),
            ("width", Value::Int(width as i64)),
            ("height", Value::Int(height as i64)),
        ]))
    });
    let data = json::obj(vec![
        ("access", json::s(snapshot.access)),
        ("running", running.unwrap_or(Value::Null)),
        ("cameras", Value::Int(snapshot.cameras.len() as i64)),
        ("busy", Value::Bool(snapshot.busy)),
        ("recording_supported", Value::Bool(false)),
        ("last_shot", shot_name(snapshot).map_or(Value::Null, json::s)),
        ("error", snapshot.error.as_ref().map_or(Value::Null, json::s)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(snapshot), "read the camera").with_data(data)
}

pub fn devices_result(call_id: &str, snapshot: &CameraSnapshot) -> ToolResult {
    let at = snapshot.running.map(|(at, ..)| at);
    let devices = snapshot
        .cameras
        .iter()
        .enumerate()
        .map(|(i, camera)| {
            json::obj(vec![
                ("name", json::s(&camera.name)),
                ("facing", json::s(if camera.front { "front" } else { "back" })),
                ("running", Value::Bool(at == Some(i))),
            ])
        })
        .collect();
    let text = format!("{} camera(s)", snapshot.cameras.len());
    ToolResult::ok(call_id, text, "listed the cameras").with_data(json::obj(vec![("cameras", Value::Arr(devices))]).to_json())
}

pub fn capture_result(call_id: &str, result: Result<PathBuf, String>) -> ToolResult {
    match result {
        Ok(path) => {
            let data = json::obj(vec![("path", json::s(path.display().to_string()))]).to_json();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ToolResult::ok(call_id, format!("saved {name}"), "took a photo").with_data(data)
        }
        Err(why) => ToolResult::failed(call_id, why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::CameraInfo;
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
        for (name, risk) in [("state", Risk::Read), ("list_devices", Risk::Read), ("capture_photo", Risk::Request)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 3);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        assert_eq!(parse(&call("capture_photo", "")).unwrap(), Command::Capture);
        assert_eq!(parse(&call("state", "{}")).unwrap(), Command::State);
        assert_eq!(parse(&call("state", r#"{"a":1}"#)).unwrap_err().outcome, ToolOutcome::Refused);
        assert_eq!(parse(&call("toggle_recording", "")).unwrap_err().outcome, ToolOutcome::Refused);

        let mut snapshot = CameraSnapshot { access: "granted", ..Default::default() };
        assert_eq!(cannot_capture(&snapshot), Some("no camera is running"));
        snapshot.cameras = vec![CameraInfo { name: "Desk".into(), front: true }];
        snapshot.running = Some((0, 1280, 720));
        assert_eq!(cannot_capture(&snapshot), None);
        assert_eq!(context(&snapshot), "Camera: Desk running at 1280x720");
        let data = json::parse(devices_result("c1", &snapshot).data.as_bytes()).unwrap();
        let first = &data.get("cameras").and_then(Value::as_arr).unwrap()[0];
        assert_eq!(first.get("facing").and_then(Value::as_str), Some("front"));
        assert_eq!(capture_result("c1", Err("lost".into())).outcome, ToolOutcome::Failed);
    }
}
