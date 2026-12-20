//! clock on the AI bus: the state on screen, and the timer and alarm
//! controls. The standalone service and the module executor answer the same
//! tools on the same view.

use crate::alarm::{DAILY, WEEKDAYS};
use crate::view::ClockView;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};
use makepad_widgets::Cx;

const MAX_TIMER_SECONDS: i64 = 24 * 3600;
const MAX_LABEL_BYTES: usize = 512;

/// The manifest shared by the standalone service and the module executor.
pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "clock",
        "Clock",
        "The clock on screen: local time and date, alarms, the countdown timer and the stopwatch.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The current local time and date, every alarm, the countdown timer and the stopwatch.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "set_timer",
        "Start a countdown timer. It replaces the current timer, if any.",
        r#"{"type":"object","properties":{"seconds":{"type":"integer","minimum":1,"maximum":86400},"label":{"type":"string","maxLength":512}},"required":["seconds"],"additionalProperties":false}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "cancel_timer",
        "Cancel the current countdown timer.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "set_alarm",
        "Add an alarm at a local time. repeat is once (default), daily, weekdays or weekends.",
        r#"{"type":"object","properties":{"hour":{"type":"integer","minimum":0,"maximum":23},"minute":{"type":"integer","minimum":0,"maximum":59},"label":{"type":"string","maxLength":512},"repeat":{"type":"string","enum":["once","daily","weekdays","weekends"]}},"required":["hour","minute"],"additionalProperties":false}"#,
        Risk::Act,
    ))
}

#[derive(Debug, PartialEq)]
enum Command {
    State,
    SetTimer { seconds: u64, label: String },
    CancelTimer,
    SetAlarm { hour: u32, minute: u32, label: String, days: u8 },
}

fn parse(call: &ServiceCall) -> Result<Command, String> {
    let allowed: &[&str] = match call.tool.as_str() {
        "state" | "cancel_timer" => &[],
        "set_timer" => &["seconds", "label"],
        "set_alarm" => &["hour", "minute", "label", "repeat"],
        other => return Err(format!("unknown tool `{other}`; this app has `state`, `set_timer`, `cancel_timer` and `set_alarm`")),
    };
    let args = match json::parse(call.args.as_bytes()) {
        Ok(Value::Obj(fields)) => fields,
        _ => return Err("tool arguments must be a JSON object".into()),
    };
    if let Some((key, _)) = args.iter().find(|(key, _)| !allowed.contains(&key.as_str())) {
        return Err(format!("unknown argument `{key}`"));
    }
    let get = |key: &str| args.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let number = |key: &str, low: i64, high: i64| {
        get(key)
            .and_then(Value::as_i64)
            .filter(|n| (low..=high).contains(n))
            .ok_or_else(|| format!("{key} must be an integer from {low} to {high}"))
    };
    let label = || match get("label") {
        None => Ok(String::new()),
        Some(Value::Str(s)) if s.len() <= MAX_LABEL_BYTES => Ok(s.clone()),
        Some(_) => Err(format!("label must be a string of at most {MAX_LABEL_BYTES} bytes")),
    };
    Ok(match call.tool.as_str() {
        "state" => Command::State,
        "cancel_timer" => Command::CancelTimer,
        "set_timer" => Command::SetTimer {
            seconds: number("seconds", 1, MAX_TIMER_SECONDS)? as u64,
            label: label()?,
        },
        _ => Command::SetAlarm {
            hour: number("hour", 0, 23)? as u32,
            minute: number("minute", 0, 59)? as u32,
            label: label()?,
            days: match get("repeat").map(|v| v.as_str()) {
                None | Some(Some("once")) => 0,
                Some(Some("daily")) => DAILY,
                Some(Some("weekdays")) => WEEKDAYS,
                Some(Some("weekends")) => DAILY & !WEEKDAYS,
                Some(_) => return Err("repeat must be once, daily, weekdays or weekends".into()),
            },
        },
    })
}

/// Answer one call against the clock on screen. Every branch answers.
pub fn execute(cx: &mut Cx, view: &mut ClockView, call: &ServiceCall) -> ToolResult {
    let command = match parse(call) {
        Ok(command) => command,
        Err(error) => return ToolResult::refused(&call.call_id, error),
    };
    let done = match command {
        Command::State => {
            return ToolResult::ok(&call.call_id, view.ai_summary(), "")
                .with_data(view.ai_state().to_json());
        }
        Command::SetTimer { seconds, label } => {
            view.ai_set_timer(cx, seconds, label);
            "timer started"
        }
        Command::CancelTimer => {
            if !view.ai_cancel_timer(cx) {
                return ToolResult::failed(&call.call_id, "there is no timer to cancel");
            }
            "timer cancelled"
        }
        Command::SetAlarm { hour, minute, label, days } => {
            if !view.ai_set_alarm(cx, hour, minute, label, days) {
                return ToolResult::unavailable(&call.call_id, "the saved alarms have not loaded");
            }
            "alarm added"
        }
    };
    ToolResult::ok(&call.call_id, view.ai_summary(), done).with_data(view.ai_state().to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn manifest_has_state_and_reversible_controls() {
        let m = manifest();
        m.validate().unwrap();
        assert_eq!(m.id, "clock");
        let tools: Vec<_> = m.tools.iter().map(|t| (t.name.as_str(), t.risk)).collect();
        assert_eq!(tools, [
            ("state", Risk::Read),
            ("set_timer", Risk::Act),
            ("cancel_timer", Risk::Act),
            ("set_alarm", Risk::Act),
        ]);
    }

    #[test]
    fn arguments_are_typed_and_bounded() {
        assert_eq!(
            parse(&call("set_timer", r#"{"seconds":300,"label":"tea"}"#)),
            Ok(Command::SetTimer { seconds: 300, label: "tea".into() })
        );
        assert_eq!(
            parse(&call("set_alarm", r#"{"hour":7,"minute":30,"repeat":"weekends"}"#)),
            Ok(Command::SetAlarm { hour: 7, minute: 30, label: String::new(), days: 96 })
        );
        for (tool, args) in [
            ("set_timer", r#"{"seconds":0}"#),
            ("set_timer", r#"{"seconds":86401}"#),
            ("set_alarm", r#"{"hour":24,"minute":0}"#),
            ("set_alarm", r#"{"hour":7,"minute":0,"repeat":"often"}"#),
            ("cancel_timer", r#"{"id":1}"#),
            ("state", "[]"),
            ("now", "{}"),
        ] {
            assert!(parse(&call(tool, args)).is_err(), "{tool} {args}");
        }
    }
}
