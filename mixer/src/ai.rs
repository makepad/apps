//! mixer on the AI bus: the strips as the console reports them, and fader and
//! mute moves. Everything goes through the same closed set of parameters as a
//! hand on the surface (`safety.rs`). The surface has no solo, so there is no
//! tool for it.

use crate::surface::{fader_param, on_param, twin};
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_app_mixer::model::{MixerModel, StripId};
use makepad_app_mixer::safety::{PVal, Param};
use makepad_app_mixer::units::{db_to_level, level_to_db};
use makepad_strict_json::{self as json, Value};

/// The fader's range in dB; the bottom is silence.
const MIN_DB: f64 = -90.0;
const MAX_DB: f64 = 10.0;

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "mixer",
        "Mixer",
        "The control surface of the live digital mixer on the local network. A change here moves the real console and is heard in the room at once. Read state before changing anything.",
    )
    .with_tool(ToolDef::new(
        "state",
        "Whether a console is connected, and each strip's name, fader level in dB and mute. Unknown values are null.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "set_gain",
        "Move one strip's fader, in dB from -90 (silent) to +10. `strip` is a strip id or name from state.",
        r#"{"type":"object","properties":{"strip":{"type":"string"},"db":{"type":"number","minimum":-90,"maximum":10}},"required":["strip","db"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "set_mute",
        "Mute or unmute one strip.",
        r#"{"type":"object","properties":{"strip":{"type":"string"},"muted":{"type":"boolean"}},"required":["strip","muted"]}"#,
        Risk::Act,
    ))
}

pub enum Answer {
    Reply(ToolResult),
    /// Parameters to send, and what to answer once they are.
    Send { sets: Vec<(Param, PVal)>, result: ToolResult },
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

/// One strip by its id ("Ch 1", "Bus 3", "Main 1"; also "main") or console name.
fn find_strip(model: &MixerModel, wanted: &str) -> Result<StripId, String> {
    let wanted = wanted.trim();
    let strips = model.strips();
    let by_id = strips.iter().find(|s| {
        s.label().eq_ignore_ascii_case(wanted) || (**s == StripId::Main && wanted.eq_ignore_ascii_case("main"))
    });
    if let Some(strip) = by_id {
        return Ok(*strip);
    }
    let mut named = strips.iter().filter(|s| model.strip_name(**s).eq_ignore_ascii_case(wanted));
    match (named.next(), named.next()) {
        (Some(strip), None) => Ok(*strip),
        (Some(_), Some(_)) => Err(format!("several strips are named `{wanted}`; use the strip id")),
        _ => Err(format!("there is no strip `{wanted}`; state lists them")),
    }
}

/// One gesture on a strip: a virtual pair takes it on both halves.
fn gesture(strip: StripId, param: Param, value: PVal) -> Vec<(Param, PVal)> {
    let mut sets = Vec::new();
    if strip.is_virtual_pair() {
        sets.extend(twin(param).map(|other| (other, value.clone())));
    }
    sets.push((param, value));
    sets
}

pub fn answer(connected: bool, model: &MixerModel, call: &ServiceCall) -> Answer {
    match moves(connected, model, call) {
        Ok(answer) => answer,
        Err(result) => Answer::Reply(result),
    }
}

fn moves(connected: bool, model: &MixerModel, call: &ServiceCall) -> Result<Answer, ToolResult> {
    let id = call.call_id.as_str();
    let refuse = |why: String| ToolResult::refused(id, why);
    let allowed: &[&str] = match call.tool.as_str() {
        "state" => &[],
        "set_gain" => &["strip", "db"],
        "set_mute" => &["strip", "muted"],
        other => return Err(refuse(format!("unknown tool `{other}`"))),
    };
    let args = arguments(call, allowed)?;
    if call.tool == "state" {
        return Ok(Answer::Reply(state_result(id, connected, model)));
    }
    let wanted = args.get("strip").and_then(Value::as_str).ok_or_else(|| refuse("missing `strip`".into()))?;
    let value = if call.tool == "set_gain" {
        let db = match args.get("db") {
            Some(Value::Int(i)) => Some(*i as f64),
            Some(Value::F64(f)) => Some(*f),
            _ => None,
        };
        let db = db
            .filter(|db| (MIN_DB..=MAX_DB).contains(db))
            .ok_or_else(|| refuse("db must be a number from -90 to 10".into()))?;
        PVal::F(db_to_level(db as f32))
    } else {
        let muted = args.get("muted").and_then(Value::as_bool).ok_or_else(|| refuse("muted must be true or false".into()))?;
        PVal::I(if muted { 0 } else { 1 })
    };
    if !connected {
        return Err(ToolResult::unavailable(id, "no console is connected"));
    }
    let strip = find_strip(model, wanted).map_err(refuse)?;
    let param = if call.tool == "set_gain" { fader_param(strip) } else { on_param(strip) };
    // Never move what the console has not reported: it is real hardware.
    if model.get(param).is_none() {
        return Err(ToolResult::unavailable(id, "the console has not reported this strip yet"));
    }
    let name = model.strip_name(strip);
    let said = match &value {
        PVal::F(level) => format!("{name} fader to {}", db_text(*level)),
        _ => format!("{name} {}", if value == PVal::I(0) { "muted" } else { "unmuted" }),
    };
    Ok(Answer::Send { sets: gesture(strip, param, value), result: ToolResult::ok(id, said, "sent to the console") })
}

fn db_text(level: f32) -> String {
    let db = level_to_db(level);
    if db.is_finite() {
        format!("{db:.1} dB")
    } else {
        "-inf".into()
    }
}

fn muted(model: &MixerModel, strip: StripId) -> Option<bool> {
    model.get_i(on_param(strip)).map(|on| on == 0)
}

/// The volatile line the model sees: the desk and what is muted.
pub fn context(connected: bool, model: &MixerModel) -> String {
    if !connected {
        return "Mixer: searching for a console".into();
    }
    let desk = model.device.as_ref().and_then(|d| d.model.as_deref()).unwrap_or("console");
    let off: Vec<String> = model
        .strips()
        .into_iter()
        .filter(|s| muted(model, *s) == Some(true))
        .map(|s| model.strip_name(s))
        .collect();
    let off = if off.is_empty() { "nothing".into() } else { off.join(", ") };
    format!("Mixer: {desk} connected; muted: {off}")
}

pub fn state_result(call_id: &str, connected: bool, model: &MixerModel) -> ToolResult {
    let strips = if connected { model.strips() } else { Vec::new() };
    let strips = strips
        .into_iter()
        .map(|strip| {
            let level = model.get_f(fader_param(strip));
            let db = level.map_or(Value::Null, |f| Value::F64(f64::from((level_to_db(f).max(MIN_DB as f32) * 10.0).round()) / 10.0));
            json::obj(vec![
                ("strip", json::s(strip.label())),
                ("name", json::s(model.strip_name(strip))),
                ("level_db", db),
                ("muted", muted(model, strip).map_or(Value::Null, Value::Bool)),
                ("stereo_pair", Value::Bool(!matches!(strip, StripId::Main | StripId::Ch { paired: false, .. } | StripId::Bus { paired: false, .. }))),
            ])
        })
        .collect();
    let data = json::obj(vec![("connected", Value::Bool(connected)), ("strips", Value::Arr(strips))]).to_json();
    ToolResult::ok(call_id, context(connected, model), "read the desk").with_data(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_ai_services::wire::ToolOutcome;
    use makepad_app_mixer::safety::Ch;

    fn call(tool: &str, args: &str) -> ServiceCall {
        ServiceCall {
            call_id: "c1".into(),
            tool: tool.into(),
            args: args.into(),
            caller: None,
            origin: makepad_ai_services::CallOrigin::Conversation,
        }
    }

    fn reply(answer: Answer) -> ToolResult {
        match answer {
            Answer::Reply(result) => result,
            Answer::Send { .. } => panic!("expected a reply, not a send"),
        }
    }

    #[test]
    fn manifest_validates_and_includes_state() {
        let m = manifest();
        m.validate().unwrap();
        for (name, risk) in [("state", Risk::Read), ("set_gain", Risk::Act), ("set_mute", Risk::Act)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 3);
    }

    #[test]
    fn moves_need_a_reported_strip_and_drive_both_halves_of_a_pair() {
        let mut model = MixerModel::default();
        let mute = call("set_mute", r#"{"strip":"ch 1","muted":true}"#);
        assert_eq!(reply(answer(false, &model, &mute)).outcome, ToolOutcome::Unavailable);
        assert_eq!(reply(answer(true, &model, &mute)).outcome, ToolOutcome::Unavailable, "unreported");
        let one = Ch::new(1).unwrap();
        model.apply(Param::ChMixOn(one), PVal::I(1));
        model.apply(Param::ChConfigName(one), PVal::S("Vocal".into()));
        let Answer::Send { sets, result } = answer(true, &model, &call("set_mute", r#"{"strip":"vocal","muted":true}"#)) else {
            panic!("expected a send");
        };
        assert_eq!(sets, [(Param::ChMixOn(Ch::new(2).unwrap()), PVal::I(0)), (Param::ChMixOn(one), PVal::I(0))]);
        assert_eq!(result.text, "Vocal muted");
        for bad in [("set_gain", r#"{"strip":"Vocal","db":11}"#), ("set_mute", r#"{"strip":"nope","muted":true}"#), ("set_solo", "{}")] {
            assert_eq!(reply(answer(true, &model, &call(bad.0, bad.1))).outcome, ToolOutcome::Refused, "{bad:?}");
        }
        model.apply(Param::ChMixOn(one), PVal::I(0));
        assert_eq!(context(true, &model), "Mixer: console connected; muted: Vocal");
        let data = json::parse(reply(answer(true, &model, &call("state", ""))).data.as_bytes()).unwrap();
        let first = &data.get("strips").and_then(Value::as_arr).unwrap()[0];
        assert_eq!(first.get("muted").and_then(Value::as_bool), Some(true));
        assert!(first.get("level_db").unwrap().is_null());
    }
}
