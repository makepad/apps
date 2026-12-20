//! looper on the AI bus: the clip on repeat, play and pause, and its sound.
//! The looper plays one video; it has no tracks or tempo.

use crate::view::LooperSnapshot;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "looper",
        "Looper",
        "The window that plays one video clip on repeat (a fireplace, an ambience): which clip, play and pause, and volume. It is not a music loop station: no tracks, no tempo.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The clip, whether it plays, its volume and mute, and whether the window is full screen.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "play_stop",
        "Play or pause the clip. Without `playing` it toggles.",
        r#"{"type":"object","properties":{"playing":{"type":"boolean"}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "set_volume",
        "Set the volume (0 to 100), mute or unmute, or both.",
        r#"{"type":"object","properties":{"percent":{"type":"number","minimum":0,"maximum":100},"muted":{"type":"boolean"}}}"#,
        Risk::Act,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    Play(bool),
    Sound { percent: Option<f64>, muted: Option<bool> },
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

/// `now` settles the toggle.
pub fn parse(call: &ServiceCall, now: &LooperSnapshot) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "play_stop" => {
            let playing = match arguments(call, &["playing"])?.get("playing") {
                None => !now.playing,
                Some(v) => v.as_bool().ok_or_else(|| refuse("playing must be true or false"))?,
            };
            if now.name.is_empty() {
                return Err(ToolResult::unavailable(&call.call_id, "no clip is open"));
            }
            Ok(Command::Play(playing))
        }
        "set_volume" => {
            let args = arguments(call, &["percent", "muted"])?;
            let percent = args
                .get("percent")
                .map(|v| {
                    match v {
                        Value::Int(i) => Some(*i as f64),
                        Value::F64(f) => Some(*f),
                        _ => None,
                    }
                    .filter(|p| (0.0..=100.0).contains(p))
                    .ok_or_else(|| refuse("percent must be 0 to 100"))
                })
                .transpose()?;
            let muted = args
                .get("muted")
                .map(|v| v.as_bool().ok_or_else(|| refuse("muted must be true or false")))
                .transpose()?;
            if percent.is_none() && muted.is_none() {
                return Err(refuse("give percent, muted or both"));
            }
            Ok(Command::Sound { percent, muted })
        }
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

pub fn context(snapshot: &LooperSnapshot) -> String {
    if let Some(error) = &snapshot.error {
        format!("Looper: {error}")
    } else if snapshot.name.is_empty() {
        "Looper: no clip open".into()
    } else {
        let state = if snapshot.playing { "playing" } else { "paused" };
        format!("Looper: {}, {state}", snapshot.name)
    }
}

pub fn state_result(call_id: &str, snapshot: &LooperSnapshot) -> ToolResult {
    let data = json::obj(vec![
        ("name", if snapshot.name.is_empty() { Value::Null } else { json::s(&snapshot.name) }),
        ("playing", Value::Bool(snapshot.playing)),
        ("volume_percent", Value::Int(snapshot.volume_pct.into())),
        ("muted", Value::Bool(snapshot.muted)),
        ("fullscreen", Value::Bool(snapshot.fullscreen)),
        ("error", snapshot.error.as_ref().map_or(Value::Null, json::s)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(snapshot), "the looper").with_data(data)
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
        for (name, risk) in [("state", Risk::Read), ("play_stop", Risk::Act), ("set_volume", Risk::Act)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 3);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        let now = LooperSnapshot { name: "fire.mp4".into(), playing: true, volume_pct: 50, ..Default::default() };
        assert_eq!(parse(&call("play_stop", ""), &now).unwrap(), Command::Play(false));
        assert_eq!(parse(&call("set_volume", r#"{"percent":20}"#), &now).unwrap(), Command::Sound { percent: Some(20.0), muted: None });
        for bad in [("set_volume", "{}"), ("set_volume", r#"{"percent":-1}"#), ("set_bpm", "{}")] {
            assert_eq!(parse(&call(bad.0, bad.1), &now).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        assert_eq!(parse(&call("play_stop", ""), &LooperSnapshot::default()).unwrap_err().outcome, ToolOutcome::Unavailable);
        assert_eq!(context(&now), "Looper: fire.mp4, playing");
        let data = json::parse(state_result("c1", &now).data.as_bytes()).unwrap();
        assert_eq!(data.get("volume_percent").and_then(Value::as_i64), Some(50));
    }
}
