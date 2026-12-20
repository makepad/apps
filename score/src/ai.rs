//! score on the AI bus: the piece on the desk, its transport, tempo and
//! measures.

use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};
use score_ui::{ProductMode, ScoreAppState};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "score",
        "Score",
        "The window that shows a music score and plays it on the piano: which piece and page, play, pause and stop, tempo, and jumping to a measure.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The piece, key and meter, page, mode, tempo, whether it plays and how many measures it has.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "play_stop",
        "Play or pause the piece. Without `playing` it toggles; `rewind` stops and returns to the beginning.",
        r#"{"type":"object","properties":{"playing":{"type":"boolean"},"rewind":{"type":"boolean"}}}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "goto_measure",
        "Move the playback position to a measure, counted from 1 in order, and show its page.",
        r#"{"type":"object","properties":{"measure":{"type":"integer","minimum":1}},"required":["measure"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "set_tempo",
        "Set the playing tempo in beats per minute (20 to 400). The score is not edited.",
        r#"{"type":"object","properties":{"bpm":{"type":"number","minimum":20,"maximum":400}},"required":["bpm"]}"#,
        Risk::Act,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    Play(bool),
    Stop,
    /// One-based, in score order.
    Measure(usize),
    Tempo(f64),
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

/// `playing` settles the toggle.
pub fn parse(call: &ServiceCall, playing: bool) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    let flag = |args: &Value, key: &str| {
        args.get(key)
            .map(|v| v.as_bool().ok_or_else(|| refuse(&format!("{key} must be true or false"))))
            .transpose()
    };
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "play_stop" => {
            let args = arguments(call, &["playing", "rewind"])?;
            let wanted = flag(&args, "playing")?;
            if flag(&args, "rewind")? == Some(true) {
                if wanted == Some(true) {
                    return Err(refuse("rewind stops; do not also ask to play"));
                }
                return Ok(Command::Stop);
            }
            Ok(Command::Play(wanted.unwrap_or(!playing)))
        }
        "goto_measure" => arguments(call, &["measure"])?
            .get("measure")
            .and_then(Value::as_u64)
            .filter(|n| *n >= 1)
            .and_then(|n| usize::try_from(n).ok())
            .map(Command::Measure)
            .ok_or_else(|| refuse("measure must be a whole number from 1")),
        "set_tempo" => {
            let bpm = match arguments(call, &["bpm"])?.get("bpm") {
                Some(Value::Int(i)) => Some(*i as f64),
                Some(Value::F64(f)) => Some(*f),
                _ => None,
            };
            bpm.filter(|b| (20.0..=400.0).contains(b))
                .map(Command::Tempo)
                .ok_or_else(|| refuse("bpm must be 20 to 400"))
        }
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

pub struct Measure {
    ordinal: u32,
    /// Where it starts, in quarter notes from the beginning.
    pub quarter: f64,
}

/// The measures in score order.
pub fn measures(state: &ScoreAppState) -> Vec<Measure> {
    let mut measures: Vec<Measure> = state
        .document
        .score()
        .measures
        .values()
        .map(|m| Measure {
            ordinal: m.ordinal,
            quarter: m.start.0.numerator() as f64 / m.start.0.denominator() as f64 * 4.0,
        })
        .collect();
    measures.sort_by_key(|m| m.ordinal);
    measures
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub title: String,
    pub key_and_meter: String,
    pub page: usize,
    pub pages: usize,
    pub measures: usize,
    pub editor: bool,
    pub tempo: f64,
    pub playing: bool,
    pub zoom: f64,
    pub performance_credit: Option<&'static str>,
}

pub fn snapshot(state: &ScoreAppState) -> Snapshot {
    Snapshot {
        title: state.document.title().to_string(),
        key_and_meter: state.document.key_and_meter(),
        page: state.ui.current_page,
        pages: state.document.page_count(),
        measures: state.document.score().measures.len(),
        editor: matches!(state.ui.mode, ProductMode::Editor),
        tempo: state.practice.tempo,
        playing: state.practice.playing,
        zoom: state.ui.zoom,
        performance_credit: state.performance_credit,
    }
}

pub fn context(s: &Snapshot) -> String {
    let mode = if s.editor { "editor" } else { "pianist" };
    let transport = if s.playing { "playing" } else { "stopped" };
    format!(
        "Score: \"{}\", page {} of {}, {mode} view, {transport} at {:.0} bpm",
        s.title,
        (s.page + 1).min(s.pages),
        s.pages,
        s.tempo
    )
}

pub fn state_result(call_id: &str, s: &Snapshot) -> ToolResult {
    let data = json::obj(vec![
        ("title", json::s(&s.title)),
        ("key_and_meter", json::s(&s.key_and_meter)),
        ("page", Value::Int((s.page + 1).min(s.pages) as i64)),
        ("pages", Value::Int(s.pages as i64)),
        ("measures", Value::Int(s.measures as i64)),
        ("mode", json::s(if s.editor { "editor" } else { "pianist" })),
        ("tempo_bpm", Value::F64(s.tempo)),
        ("playing", Value::Bool(s.playing)),
        ("zoom", Value::F64(s.zoom)),
        ("performance_credit", s.performance_credit.map_or(Value::Null, json::s)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(s), "the score").with_data(data)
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
        for (name, risk) in [
            ("state", Risk::Read),
            ("play_stop", Risk::Act),
            ("goto_measure", Risk::Act),
            ("set_tempo", Risk::Act),
        ] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 4);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        assert_eq!(parse(&call("play_stop", ""), true).unwrap(), Command::Play(false));
        assert_eq!(parse(&call("play_stop", r#"{"rewind":true}"#), true).unwrap(), Command::Stop);
        assert_eq!(parse(&call("goto_measure", r#"{"measure":12}"#), false).unwrap(), Command::Measure(12));
        assert_eq!(parse(&call("set_tempo", r#"{"bpm":96}"#), false).unwrap(), Command::Tempo(96.0));
        for bad in [("goto_measure", r#"{"measure":0}"#), ("set_tempo", r#"{"bpm":1000}"#), ("state", r#"{"x":1}"#)] {
            assert_eq!(parse(&call(bad.0, bad.1), false).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        let now = Snapshot { title: "Prelude".into(), page: 1, pages: 3, tempo: 72.0, ..Default::default() };
        assert_eq!(context(&now), "Score: \"Prelude\", page 2 of 3, pianist view, stopped at 72 bpm");
        let data = json::parse(state_result("c1", &now).data.as_bytes()).unwrap();
        assert_eq!(data.get("page").and_then(Value::as_i64), Some(2));
    }
}
