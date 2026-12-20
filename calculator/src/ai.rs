//! The document-only API stays read-only. App instances also expose the
//! interactive labs, which never write to the persisted calculator tape.

use crate::engine::{self, format_number, MAX_SOURCE_BYTES};
use crate::model::{AngleMode, CalculatorDoc, ErrorCode};
use makepad_ai_services::wire::{Risk, ServiceCall, ServiceManifest, ToolDef, ToolResult};
use makepad_strict_json::{self as json, Value};

pub fn manifest() -> ServiceManifest {
    ServiceManifest::new(
        "calculator",
        "Calculator",
        "The calculator on screen: evaluate expressions in its angle mode, and drive its modes and math labs.",
    )
    .with_tool(ToolDef::new(
        "state",
        "The mode, angle unit, expression, displayed result, memory and history size.",
        r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        Risk::Read,
    ))
    .with_tool(ToolDef::new(
        "evaluate",
        "Evaluate an expression. Uses the on-screen angle mode. Does not change the calculation, memory, or history.",
        r#"{"type":"object","properties":{"expression":{"type":"string","maxLength":1024}},"required":["expression"],"additionalProperties":false}"#,
        Risk::Read,
    ))
}

/// The standalone window and the hosted instance share this service.
pub fn service_manifest() -> ServiceManifest {
    let mut m = manifest();
    let schema = m.tools[1].parameters.clone();
    m = m
        .with_tool(ToolDef::new(
            "set_mode",
            "Switch the calculator to a mode.",
            r#"{"type":"object","properties":{"mode":{"type":"string","enum":["standard","programmer","2d","3d","shaders","sound"]}},"required":["mode"],"additionalProperties":false}"#,
            Risk::Act,
        ))
        .with_tool(ToolDef::new(
            "set_expression",
            "Put an expression on the calculator's display, in Standard mode.",
            schema.clone(),
            Risk::Act,
        ));
    for (name, description) in [
        ("plot2d", "Add a curve to the 2D plot. Use y=f(x), r=f(theta), (x(t),y(t)), an implicit equation or an inequality."),
        ("surface3d", "Show a 3D surface. Use z=f(x,y), a parametric triple in u,v or an implicit equation."),
        ("shader", "Preview a pixel expression vec4(r,g,b,a), complex function of z, or vector field (P,Q)."),
        ("sound", "Load a mono, stereo or bytebeat expression in Sound. Playback stays stopped until the user starts it."),
    ] {
        m = m.with_tool(ToolDef::new(name, description, schema.clone(), Risk::Act));
    }
    m
}

pub fn execute(
    cx: &mut makepad_widgets::Cx,
    view: &mut crate::view::CalculatorView,
    call: &ServiceCall,
) -> ToolResult {
    use crate::view::Mode;
    let mode = match call.tool.as_str() {
        "state" => return state(view, call),
        "set_mode" => return set_mode(cx, view, call),
        "set_expression" => return set_expression(cx, view, call),
        "plot2d" => Mode::Plot,
        "surface3d" => Mode::Surface,
        "shader" => Mode::Shader,
        "sound" => Mode::Sound,
        _ => return answer(view.doc(), call),
    };
    let src = match parse_args(&call.args) {
        Ok(s) => s,
        Err(e) => return ToolResult::refused(&call.call_id,e),
    };
    match view.load_lab(cx,mode,&src) {
        Ok(()) => {
            let note = if mode == Mode::Sound { "Playback is stopped." } else { "" };
            ToolResult::ok(&call.call_id, format!("Loaded {} in {}",src,call.tool), note)
        }
        Err(e) => ToolResult::failed(&call.call_id,e),
    }
}

fn state(view: &crate::view::CalculatorView, call: &ServiceCall) -> ToolResult {
    if !matches!(json::parse(call.args.as_bytes()), Ok(Value::Obj(fields)) if fields.is_empty()) {
        return ToolResult::refused(&call.call_id, "state takes no arguments");
    }
    let doc = view.doc();
    let data = json::obj(vec![
        ("mode", json::s(view.mode_name())),
        ("angle", json::s(doc.angle.as_str())),
        ("expression", json::s(&doc.session.source)),
        ("summary", json::s(view.ai_summary())),
        ("memory", doc.memory.map_or(Value::Null, json_num)),
        ("history_entries", Value::Int(doc.history.len() as i64)),
    ])
    .to_json();
    ToolResult::ok(&call.call_id, view.ai_summary(), "").with_data(data)
}

fn set_mode(cx: &mut makepad_widgets::Cx, view: &mut crate::view::CalculatorView, call: &ServiceCall) -> ToolResult {
    let name = match parse_mode(&call.args) {
        Ok(name) => name,
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    view.switch_mode(cx, name);
    ToolResult::ok(&call.call_id, format!("{} mode", view.mode_name()), "")
}

fn parse_mode(args: &str) -> Result<crate::view::Mode, String> {
    use crate::view::Mode;
    let value = json::parse(args.as_bytes()).map_err(|_| "invalid arguments".to_string())?;
    let mode = match &value {
        Value::Obj(pairs) if pairs.len() == 1 => value.get("mode").and_then(Value::as_str),
        _ => None,
    };
    Mode::ALL
        .into_iter()
        .find(|m| Some(m.name()) == mode)
        .ok_or_else(|| "mode must be standard, programmer, 2d, 3d, shaders or sound".to_string())
}

fn set_expression(cx: &mut makepad_widgets::Cx, view: &mut crate::view::CalculatorView, call: &ServiceCall) -> ToolResult {
    let expression = match parse_args(&call.args) {
        Ok(s) => s,
        Err(e) => return ToolResult::refused(&call.call_id, e),
    };
    match view.set_expression(cx, &expression) {
        Ok(()) => ToolResult::ok(&call.call_id, view.ai_summary(), ""),
        Err(e) => ToolResult::failed(&call.call_id, e),
    }
}

pub fn answer(doc: &CalculatorDoc, call: &ServiceCall) -> ToolResult {
    match call.tool.as_str() {
        "evaluate" => eval_on(doc, call),
        other => ToolResult::refused(&call.call_id, format!("unknown tool `{other}`")),
    }
}

pub fn eval_on(doc: &CalculatorDoc, call: &ServiceCall) -> ToolResult {
    let expression = match parse_args(&call.args) {
        Ok(s) => s,
        Err(msg) => return ToolResult::refused(&call.call_id, msg),
    };
    if expression.len() > MAX_SOURCE_BYTES {
        return ToolResult::refused(&call.call_id, "expression exceeds 1024 bytes");
    }
    match engine::evaluate(&expression, doc.angle) {
        Ok(value) => {
            let formatted = format_number(value);
            let data = json::obj(vec![
                ("value", json_num(value)),
                ("formatted", json::s(&formatted)),
                ("angle", json::s(doc.angle.as_str())),
            ])
            .to_json();
            ToolResult::ok(&call.call_id, formatted, "").with_data(data)
        }
        Err(e) if e.code == ErrorCode::Limit => ToolResult::refused(&call.call_id, "expression limit exceeded"),
        Err(e) => {
            let data = json::obj(vec![
                ("code", json::s(e.code.as_str())),
                ("byte_offset", Value::Int(e.byte_offset as i64)),
            ])
            .to_json();
            ToolResult::failed(
                &call.call_id,
                format!("{} at {}", e.code.as_str(), e.byte_offset),
            )
            .with_data(data)
        }
    }
}

fn json_num(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < i64::MAX as f64 && (v as i64) as f64 == v {
        Value::Int(v as i64)
    } else {
        Value::F64(v)
    }
}

fn parse_args(args: &str) -> Result<String, String> {
    if args.len() > 8192 { return Err("arguments too large".into()); }
    let value = json::parse(args.as_bytes()).map_err(|_| "invalid arguments".to_string())?;
    let Value::Obj(pairs) = value else {
        return Err("arguments must be an object".into());
    };
    let mut expression = None;
    for (k, v) in &pairs {
        match k.as_str() {
            "expression" => {
                let s = v.as_str().ok_or_else(|| "expression must be a string".to_string())?;
                if s.len() > 1024 {
                    return Err("expression exceeds maxLength 1024".into());
                }
                expression = Some(s.to_string());
            }
            other => return Err(format!("unexpected property `{other}`")),
        }
    }
    expression.ok_or_else(|| "missing expression".to_string())
}

/// Used by tests that do not construct a view.
pub fn eval_expression(expression: &str, angle: AngleMode) -> Result<(f64, String), ErrorCode> {
    engine::evaluate(expression, angle)
        .map(|v| (v, format_number(v)))
        .map_err(|e| e.code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed;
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
    fn both_app_hosts_offer_the_labs_and_read_only_eval() {
        let m = service_manifest();
        m.validate().unwrap();
        assert_eq!(m.tools.len(), 8);
        assert!(m.tools[..2].iter().all(|t| t.risk == Risk::Read));
        for (def, name) in m.tools[2..].iter().zip(["set_mode","set_expression","plot2d","surface3d","shader","sound"]) {
            assert_eq!(def.name, name);
            assert_eq!(def.risk, Risk::Act);
        }
    }

    #[test]
    fn modes_are_a_closed_list() {
        use crate::view::Mode;
        assert_eq!(parse_mode(r#"{"mode":"3d"}"#), Ok(Mode::Surface));
        for args in [r#"{"mode":"basic"}"#, r#"{"mode":"2d","x":1}"#, "{}", "[]"] {
            assert!(parse_mode(args).is_err(), "{args}");
        }
    }

    #[test]
    fn the_document_manifest_is_read_only() {
        let m = manifest();
        assert_eq!(m.id, "calculator");
        m.validate().unwrap();
        let names: Vec<_> = m.tools.iter().map(|t| (t.name.as_str(), t.risk)).collect();
        assert_eq!(names, [("state", Risk::Read), ("evaluate", Risk::Read)]);
    }

    #[test]
    fn eval_succeeds_refuses_bad_args_and_fails_math() {
        let doc = seed::initial();
        let ok = eval_on(&doc, &call("evaluate", r#"{"expression":"200+10%"}"#));
        assert_eq!(ok.outcome, ToolOutcome::Ok);
        assert!(ok.data.contains("\"value\":220"));
        assert!(ok.data.contains("\"angle\":\"deg\""));

        let refused = eval_on(&doc, &call("evaluate", r#"{"expression":"1","extra":true}"#));
        assert_eq!(refused.outcome, ToolOutcome::Refused);

        let missing = eval_on(&doc, &call("evaluate", r#"{}"#));
        assert_eq!(missing.outcome, ToolOutcome::Refused);

        let fail = eval_on(&doc, &call("evaluate", r#"{"expression":"1/0"}"#));
        assert_eq!(fail.outcome, ToolOutcome::Failed);
        assert!(fail.data.contains("division_by_zero"));

        let unknown = answer(&doc, &call("nope", "{}"));
        assert_eq!(unknown.outcome, ToolOutcome::Refused);
    }

    #[test]
    fn eval_does_not_mutate_the_document() {
        let mut doc = seed::initial();
        doc.session.source = "9".into();
        doc.session.value = 9.0;
        let before = doc.clone();
        let _ = eval_on(&doc, &call("evaluate", r#"{"expression":"2+2"}"#));
        assert_eq!(doc, before);
    }
    #[test]
    fn tool_refuses_all_engine_limits_and_unknown_tools() {
        let doc = seed::initial();
        for expression in ["(".repeat(100), "1+".repeat(200), "1".repeat(1025)] {
            let args = json::obj(vec![("expression", json::s(&expression))]).to_json();
            assert_eq!(answer(&doc, &call("evaluate", &args)).outcome, ToolOutcome::Refused);
        }
        assert_eq!(answer(&doc, &call("nope", "{}")).outcome, ToolOutcome::Refused);
    }

}
