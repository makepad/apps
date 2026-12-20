//! video on the AI bus: what is playing, and the player's own transport and
//! volume. The clip file is never written.

use crate::widget::{format_time, VideoSnapshot};
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "video",
        "Video",
        "The video player on screen: the open clip, play and pause, seeking and volume.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The open clip: name, position, duration, playing or paused, volume and mute.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "play_pause",
        "Play or pause. Without `playing` it toggles.",
        r#"{"type":"object","properties":{"playing":{"type":"boolean"}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "seek",
        "Move in the clip. Give exactly one of position_secs (from the start) or offset_secs (from here; negative goes back).",
        r#"{"type":"object","properties":{"position_secs":{"type":"number","minimum":0},"offset_secs":{"type":"number"}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "set_volume",
        "Set the player's volume (0 to 100), mute or unmute it, or both.",
        r#"{"type":"object","properties":{"percent":{"type":"number","minimum":0,"maximum":100},"muted":{"type":"boolean"}}}"#,
        Risk::Act,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    Play(bool),
    /// Seconds from the start.
    Seek(f64),
    Volume { percent: Option<f64>, muted: Option<bool> },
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

/// `now` settles the relative forms: the toggle and the seek offset.
pub fn parse(call: &ServiceCall, now: &VideoSnapshot) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    let open = || {
        if now.name.is_empty() {
            Err(ToolResult::unavailable(&call.call_id, "no clip is open"))
        } else {
            Ok(())
        }
    };
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "play_pause" => {
            let playing = match arguments(call, &["playing"])?.get("playing") {
                None => !now.playing,
                Some(v) => v.as_bool().ok_or_else(|| refuse("playing must be true or false"))?,
            };
            open()?;
            Ok(Command::Play(playing))
        }
        "seek" => {
            let args = arguments(call, &["position_secs", "offset_secs"])?;
            let target = match (args.get("position_secs"), args.get("offset_secs")) {
                (Some(at), None) => number(at).filter(|at| *at >= 0.0),
                (None, Some(by)) => number(by).map(|by| (now.position_secs + by).max(0.0)),
                _ => None,
            }
            .ok_or_else(|| refuse("give one of position_secs (0 or more) or offset_secs"))?;
            open()?;
            let end = if now.duration_secs > 0.0 { now.duration_secs } else { target };
            Ok(Command::Seek(target.min(end)))
        }
        "set_volume" => {
            let args = arguments(call, &["percent", "muted"])?;
            let percent = args
                .get("percent")
                .map(|v| number(v).filter(|p| (0.0..=100.0).contains(p)).ok_or_else(|| refuse("percent must be 0 to 100")))
                .transpose()?;
            let muted = args
                .get("muted")
                .map(|v| v.as_bool().ok_or_else(|| refuse("muted must be true or false")))
                .transpose()?;
            if percent.is_none() && muted.is_none() {
                return Err(refuse("give percent, muted or both"));
            }
            Ok(Command::Volume { percent, muted })
        }
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

fn play_state(snapshot: &VideoSnapshot) -> &'static str {
    if snapshot.ended {
        "ended"
    } else if snapshot.playing {
        "playing"
    } else {
        "paused"
    }
}

/// The volatile line the model sees; the running clock is left out.
pub fn context(snapshot: &VideoSnapshot) -> String {
    if snapshot.name.is_empty() {
        "Video: no clip open".into()
    } else if let Some(error) = &snapshot.error {
        format!("Video: cannot play {} ({error})", snapshot.name)
    } else {
        format!("Video: {}, {}", snapshot.name, play_state(snapshot))
    }
}

pub fn state_result(call_id: &str, snapshot: &VideoSnapshot) -> ToolResult {
    let open = !snapshot.name.is_empty();
    let data = json::obj(vec![
        ("name", if open { json::s(&snapshot.name) } else { Value::Null }),
        ("state", json::s(if open { play_state(snapshot) } else { "empty" })),
        ("position_secs", Value::F64((snapshot.position_secs * 10.0).round() / 10.0)),
        ("duration_secs", Value::F64((snapshot.duration_secs * 10.0).round() / 10.0)),
        ("volume_percent", Value::Int(snapshot.volume_pct.into())),
        ("muted", Value::Bool(snapshot.muted)),
        ("error", snapshot.error.as_ref().map_or(Value::Null, json::s)),
    ])
    .to_json();
    let text = if open {
        format!("{} at {} of {}", context(snapshot), format_time(snapshot.position_secs), format_time(snapshot.duration_secs))
    } else {
        context(snapshot)
    };
    ToolResult::ok(call_id, text, "the player").with_data(data)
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
        for (name, risk) in [("state", Risk::Read), ("play_pause", Risk::Act), ("seek", Risk::Act), ("set_volume", Risk::Act)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 4);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        let now = VideoSnapshot { name: "a.mp4".into(), position_secs: 10.0, duration_secs: 60.0, playing: true, volume_pct: 80, ..Default::default() };
        assert_eq!(parse(&call("play_pause", ""), &now).unwrap(), Command::Play(false));
        assert_eq!(parse(&call("seek", r#"{"offset_secs":-30}"#), &now).unwrap(), Command::Seek(0.0));
        assert_eq!(parse(&call("seek", r#"{"position_secs":90}"#), &now).unwrap(), Command::Seek(60.0));
        assert_eq!(parse(&call("set_volume", r#"{"muted":true}"#), &now).unwrap(), Command::Volume { percent: None, muted: Some(true) });
        for bad in [("seek", "{}"), ("set_volume", "{}"), ("set_volume", r#"{"percent":101}"#), ("play_pause", r#"{"playing":1}"#)] {
            assert_eq!(parse(&call(bad.0, bad.1), &now).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        let empty = VideoSnapshot::default();
        assert_eq!(parse(&call("play_pause", ""), &empty).unwrap_err().outcome, ToolOutcome::Unavailable);
        let data = json::parse(state_result("c1", &now).data.as_bytes()).unwrap();
        assert_eq!(data.get("state").and_then(Value::as_str), Some("playing"));
        assert_eq!(context(&now), "Video: a.mp4, playing");
    }
}
