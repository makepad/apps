//! translator on the AI bus: the direction and the text on screen, choosing
//! the direction, translating a text on the person's own hub or phone, and
//! clearing the boxes.

use crate::lang::Lang;
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "translator",
        "Translator",
        "The English and Chinese translator on screen. It translates with the model the person set up (their own hub or their phone); only these two languages.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The direction, the screen (text, camera or listen), the text and its translation.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "set_languages",
        "Choose the direction by the language translated from: en, zh, or auto to detect it. The other language is the target.",
        r#"{"type":"object","properties":{"from":{"type":"string","enum":["en","zh","auto"]}},"required":["from"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "translate_text",
        "Put a text in the source box (replacing what is there) and translate it. Answers when the translation is done.",
        r#"{"type":"object","properties":{"text":{"type":"string"},"from":{"type":"string","enum":["en","zh"]}},"required":["text"]}"#,
        Risk::Act,
    ))
    .with_tool(ToolDef::new(
        "clear",
        "Empty the source and translation boxes. History is kept.",
        r#"{"type":"object","properties":{}}"#,
        Risk::Act,
    ))
}

#[derive(Debug, PartialEq)]
pub enum Command {
    State,
    /// `None` detects the source language.
    Languages(Option<Lang>),
    Translate { text: String, pick: Option<Lang> },
    Clear,
}

/// What the view shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub from: Lang,
    /// The person chose `from`; otherwise it is detected.
    pub picked: bool,
    pub mode: &'static str,
    pub source: String,
    pub translation: String,
    pub pinyin: String,
    pub translating: bool,
    pub offline: bool,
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

fn language(code: &str) -> Option<Lang> {
    [Lang::En, Lang::Zh].into_iter().find(|l| l.code() == code)
}

pub fn parse(call: &ServiceCall) -> Result<Command, ToolResult> {
    let refuse = |why: &str| ToolResult::refused(&call.call_id, why);
    match call.tool.as_str() {
        "state" => arguments(call, &[]).map(|_| Command::State),
        "clear" => arguments(call, &[]).map(|_| Command::Clear),
        "set_languages" => match arguments(call, &["from"])?.get("from").and_then(Value::as_str) {
            Some("auto") => Ok(Command::Languages(None)),
            Some(code) => language(code).map(|l| Command::Languages(Some(l))).ok_or_else(|| refuse("from is en, zh or auto")),
            None => Err(refuse("set_languages needs `from`")),
        },
        "translate_text" => {
            let args = arguments(call, &["text", "from"])?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| refuse("translate_text needs a non-empty `text`"))?;
            let pick = args
                .get("from")
                .map(|v| v.as_str().and_then(language).ok_or_else(|| refuse("from is en or zh")))
                .transpose()?;
            Ok(Command::Translate { text: text.to_string(), pick })
        }
        other => Err(refuse(&format!("unknown tool `{other}`"))),
    }
}

/// The volatile line the model sees; the text itself is read with `state`.
pub fn context(snapshot: &Snapshot) -> String {
    let how = if snapshot.picked { "chosen" } else { "detected" };
    format!(
        "Translator: {} to {} ({how}), {} screen",
        snapshot.from.name(),
        snapshot.from.other().name(),
        snapshot.mode
    )
}

pub fn state_result(call_id: &str, snapshot: &Snapshot) -> ToolResult {
    let data = json::obj(vec![
        ("from", json::s(snapshot.from.code())),
        ("to", json::s(snapshot.from.other().code())),
        ("detected", Value::Bool(!snapshot.picked)),
        ("screen", json::s(snapshot.mode)),
        ("text", json::s(&snapshot.source)),
        ("translation", json::s(&snapshot.translation)),
        ("pinyin", json::s(&snapshot.pinyin)),
        ("translating", Value::Bool(snapshot.translating)),
        ("offline", Value::Bool(snapshot.offline)),
    ])
    .to_json();
    ToolResult::ok(call_id, context(snapshot), "read the translator").with_data(data)
}

/// The outcome of one translation job: the source language and the text.
pub fn translate_result(call_id: &str, outcome: Result<(Lang, String), String>) -> ToolResult {
    match outcome {
        Ok((from, translation)) => {
            let data = json::obj(vec![
                ("from", json::s(from.code())),
                ("to", json::s(from.other().code())),
                ("translation", json::s(&translation)),
            ])
            .to_json();
            ToolResult::ok(call_id, translation, "translated").with_data(data)
        }
        Err(why) => ToolResult::failed(call_id, why),
    }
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
        for (name, risk) in [("state", Risk::Read), ("set_languages", Risk::Act), ("translate_text", Risk::Act), ("clear", Risk::Act)] {
            assert_eq!(m.tool(name).map(|t| t.risk), Some(risk), "{name}");
        }
        assert_eq!(m.tools.len(), 4);
    }

    #[test]
    fn arguments_and_state_read_from_memory() {
        assert_eq!(parse(&call("set_languages", r#"{"from":"auto"}"#)).unwrap(), Command::Languages(None));
        assert_eq!(
            parse(&call("translate_text", r#"{"text":" hello ","from":"en"}"#)).unwrap(),
            Command::Translate { text: "hello".into(), pick: Some(Lang::En) }
        );
        for bad in [("set_languages", "{}"), ("set_languages", r#"{"from":"fr"}"#), ("translate_text", r#"{"text":""}"#), ("clear", r#"{"x":1}"#)] {
            assert_eq!(parse(&call(bad.0, bad.1)).unwrap_err().outcome, ToolOutcome::Refused, "{bad:?}");
        }
        let snapshot = Snapshot { from: Lang::Zh, picked: false, mode: "text", source: "你好".into(), translation: "Hello".into(), pinyin: String::new(), translating: false, offline: false };
        assert_eq!(context(&snapshot), "Translator: Chinese to English (detected), text screen");
        let data = json::parse(state_result("c1", &snapshot).data.as_bytes()).unwrap();
        assert_eq!(data.get("translation").and_then(Value::as_str), Some("Hello"));
        assert_eq!(translate_result("c1", Err("hub down".into())).outcome, ToolOutcome::Failed);
        assert_eq!(translate_result("c1", Ok((Lang::En, "你好".into()))).text, "你好");
    }
}
