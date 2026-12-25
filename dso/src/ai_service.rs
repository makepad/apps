//! Shared Makepad AI service. A desktop instrument uses its existing TLS pairing
//! for physical calls. A tapped or bridged stream never acquires that authority.
mod paired;
use crate::{capture::Frame, control, Instrument};
use makepad_ai_services::{
    card::validate_args, wire::{parse_tool_json, MAX_DATA_BYTES}, AiServicePort, PortEvent, Risk,
    ServiceManifest, ToolDef, ToolResult,
};
use makepad_micro_serde::{DeJson, JsonValue, SerJson};
use makepad_strict_json::Value;
use makepad_widgets::{makepad_platform::thread::{Class, TaskHandle}, Cx, Event};
use std::{net::IpAddr, sync::{Arc, atomic::{AtomicBool, Ordering}}};

const API: &str = include_str!("bin/dsoctl/api.txt");
const EMPTY: &str = r#"{"type":"object","properties":{},"additionalProperties":false}"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Owner, Paired, Stream { writable: bool } }

impl Mode {
    fn full(self) -> bool { matches!(self, Self::Owner | Self::Paired) }
    fn writable(self) -> bool { !matches!(self, Self::Stream { writable: false }) }
}

fn manifest(mode: Mode) -> ServiceManifest {
    let target = match mode {
        Mode::Owner => "Controls and measures this physical oscilloscope.",
        Mode::Paired => "Controls the physical oscilloscope currently connected to this viewer using its existing HTTPS pairing. Waveform reads use the viewer's calibrated acquisition.",
        Mode::Stream { writable: true } => "Reads this waveform viewer and changes acquisition through its configured typed control bridge.",
        Mode::Stream { writable: false } => "Reads this stream viewer. It has no acquisition control connection.",
    };
    let mut manifest = ServiceManifest::new("dso", "Makepad DSO", target)
        .with_tool(ToolDef::new("api", "List the instrument API and the control route available to this instance.", EMPTY, Risk::Read))
        .with_tool(ToolDef::new("status", "Current acquisition, FFT, voltages and settings. Select a field such as channels.ch1 or audio with path.",
            r#"{"type":"object","properties":{"path":{"type":"string","maxLength":128}},"additionalProperties":false}"#, Risk::Read))
        .with_tool(ToolDef::new("waveform", "Read a contiguous slice of the latest displayed channel record in volts. Includes timing, frame identity and sample representation. Count defaults to 128.",
            r#"{"type":"object","properties":{"channel":{"type":"integer","minimum":1,"maximum":4},"start":{"type":"integer","minimum":0,"maximum":4294967295},"count":{"type":"integer","minimum":1,"maximum":256}},"required":["channel"],"additionalProperties":false}"#, Risk::Read));
    if mode.writable() {
        manifest = manifest.with_tool(ToolDef::new("set_timebase", "Set the shared acquisition timebase in seconds per horizontal division. Read status for confirmed settings.",
            r#"{"type":"object","properties":{"seconds_per_div":{"type":"number","minimum":5e-11,"maximum":1000}},"required":["seconds_per_div"],"additionalProperties":false}"#, Risk::Act))
            .with_tool(ToolDef::new("set_channel_scale", "Set the specified analog input's vertical scale in volts per division.",
            r#"{"type":"object","properties":{"channel":{"type":"integer","minimum":1,"maximum":4},"volts_per_div":{"type":"number","exclusiveMinimum":0}},"required":["channel","volts_per_div"],"additionalProperties":false}"#, Risk::Act))
            .with_tool(ToolDef::new("set_trigger_sweep", "Set the hardware trigger sweep. Free runs without waiting for an edge.",
            r#"{"type":"object","properties":{"mode":{"type":"string","enum":["free","auto","normal","single"]}},"required":["mode"],"additionalProperties":false}"#, Risk::Act))
            .with_tool(ToolDef::new("set_running", "Start or stop acquisition on the oscilloscope.",
            r#"{"type":"object","properties":{"running":{"type":"boolean"}},"required":["running"],"additionalProperties":false}"#, Risk::Act));
    }
    if mode.full() {
        manifest = manifest.with_tool(ToolDef::new("call", "Invoke a named mod.dso method on the instrument with positional JSON arguments. May change hardware or drive AFG OUT. Query api for signatures.",
            r#"{"type":"object","properties":{"method":{"type":"string","maxLength":96},"args":{"type":"array","maxItems":32,"items":{}}},"required":["method","args"],"additionalProperties":false}"#, Risk::Destructive))
            .with_tool(ToolDef::new("eval", "Evaluate Splash in the instrument app, including live UI edits and hardware control. May drive physical outputs.",
            r#"{"type":"object","properties":{"source":{"type":"string","maxLength":262144}},"required":["source"],"additionalProperties":false}"#, Risk::Destructive));
    }
    manifest
}

enum Op {
    Api, Status(String), Wave { channel: usize, start: usize, count: usize },
    Call { method: String, args: Vec<Value> }, Eval(String),
}

fn plan(tool: &ToolDef, input: &str) -> Result<Op, String> {
    let args = parse_tool_json(input).map_err(str::to_owned)?;
    let schema = parse_tool_json(&tool.parameters).map_err(str::to_owned)?;
    validate_args(&schema, &args).map_err(|errs| errs.join(", "))?;
    let arg = |k: &str| args.get(k).cloned().unwrap_or(Value::Null);
    let integer = |key, fallback| match args.get(key) {
        Some(Value::Int(v)) => *v as usize,
        Some(Value::F64(v)) => *v as usize,
        _ => fallback,
    };
    let text = |key| args.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let set = |method: &str, args| Op::Call {method: method.to_owned(), args};
    Ok(match tool.name.as_str() {
        "api" => Op::Api,
        "status" => {
            let path = text("path");
            if path.len() > 128 || (!path.is_empty() && !path.split('.').all(identifier)) { return Err("Expected a dotted status field such as channels.ch1".into()); }
            Op::Status(path)
        }
        "waveform" => Op::Wave {
            channel: integer("channel", 0),
            start: integer("start", 0),
            count: integer("count", 128),
        },
        "set_timebase" => set("time_div", vec![arg("seconds_per_div")]),
        "set_channel_scale" => {
            let volts = arg("volts_per_div");
            if !matches!(volts, Value::Int(v) if v > 0) && !matches!(volts, Value::F64(v) if v > 0.) { return Err("volts_per_div must be positive".into()); }
            set("channel_volts_div", vec![arg("channel"), volts])
        }
        "set_trigger_sweep" => set("trigger_sweep", vec![arg("mode")]),
        "set_running" => set("running", vec![arg("running")]),
        "call" => {
            let method = text("method");
            let Value::Arr(params) = arg("args") else { return Err("Expected positional arguments".into()); };
            if method.len()>96 || !identifier(&method) || params.len()>32 { return Err("Expected one method name and at most 32 arguments".into()); }
            set(&method, params)
        }
        "eval" => {
            let source = text("source");
            if source.len() > control::MAX_API_SOURCE { return Err("Splash source exceeds 256 KiB".into()); }
            Op::Eval(source)
        }
        _ => return Err("Unknown instrument tool".into()),
    })
}

fn identifier(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[derive(Default)]
pub(super) struct InstrumentAi {
    port: Option<AiServicePort>, mode: Option<Mode>, pending: Option<Pending>,
}
struct Pending { id: String, cancelled: Arc<AtomicBool>, done: TaskHandle<ToolResult> }

impl InstrumentAi {
    pub fn open(&mut self, cx: &mut Cx) {
        let state = cx.get_global::<Instrument>();
        let mode = if state.viewer || std::env::var_os("MAKEPAD_DSO_WM_VIEW").is_some() {
            Mode::Stream { writable: state.viewer && state.capture.as_ref().is_some_and(|cap| cap.can_control()) }
        } else if cfg!(all(target_os="linux",target_arch="aarch64")) && std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
            Mode::Owner
        } else { Mode::Paired };
        self.mode = Some(mode);
        self.port = AiServicePort::open(cx, manifest(mode));
    }

    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        let (Some(port), Some(mode)) = (&mut self.port, self.mode) else { return };
        if let Some(p) = &mut self.pending {
            if let Some(result) = p.done.try_take() {
                if !p.cancelled.load(Ordering::Acquire) {
                    port.reply(result.unwrap_or_else(|e| ToolResult::unavailable(&p.id, e.to_string())));
                }
                self.pending = None;
            }
        }
        for event in port.handle_event(cx, event) {
            match event {
                PortEvent::Registered(_) => port.set_context(&port.manifest().brief),
                PortEvent::Cancel { call_id } => if let Some(p) = self.pending.as_ref().filter(|p| p.id == call_id) {
                    p.cancelled.store(true, Ordering::Release);
                },
                PortEvent::Call(call) => {
                    let id = call.call_id;
                    if self.pending.is_some() { port.reply(ToolResult::unavailable(id, "Another instrument tool is running; retry it after completion")); continue; }
                    let tool = call.tool.clone();
                    let Some(def) = port.manifest().tool(&tool).cloned() else { port.reply(ToolResult::denied(id, "Tool unavailable on this connection")); continue; };
                    let instrument = cx.get_global::<Instrument>();
                    let capture = instrument.capture.as_ref();
                    let local_owner = capture.is_some_and(|c| c.is_on_scope());
                    let ip = capture.and_then(|c| c.verified_endpoint()).map(|(a,_)| a.ip());
                    let frames = if tool == "waveform" { instrument.acquired_frames() } else { Default::default() };
                    let cancelled = Arc::new(AtomicBool::new(false));
                    let cancel = cancelled.clone();
                    let args = call.args;
                    let call_id = id.clone();
                    let job = cx.task_pool().submit_named(Class::Background, "dso-instrument-tool", move ||
                        execute(&call_id, &def, &args, mode, local_owner, ip, &frames, &cancel));
                    match job {
                        Ok(done) => self.pending = Some(Pending { id, cancelled, done }),
                        Err(e) => port.reply(ToolResult::unavailable(id, e.to_string())),
                    }
                }
                _ => {}
            }
        }
    }
}

fn execute(id: &str, def: &ToolDef, input: &str, mode: Mode, owner: bool, ip: Option<IpAddr>,
    frames: &[Option<Arc<Frame>>;4], cancel: &AtomicBool) -> ToolResult {
    let op = match plan(def, input) { Ok(op) => op, Err(e) => return ToolResult::refused(id, e) };
    if cancel.load(Ordering::Acquire) { return ToolResult::cancelled(id); }
    if matches!(op, Op::Api) {
        let info = manifest(mode);
        let text = if mode.full() { format!("{}\n\n{}", info.brief, API) } else {
            format!("{}\nAvailable tools: {}", info.brief, info.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", "))
        };
        return ToolResult::ok(id, text, "Instrument API");
    }
    if let Op::Wave { channel, start, count } = op {
        let Some(frame) = frames.get(channel - 1).and_then(Option::as_ref) else { return ToolResult::unavailable(id, "Channel has no displayed acquisition") };
        let Some(slice) = frame.samples.get(start..).filter(|v| !v.is_empty()) else { return ToolResult::refused(id, "Start is outside the acquired record") };
        let values = slice[..count.min(slice.len())].to_vec().serialize_json();
        let kind = match frame.timed_samples { Some(true) => "timed", Some(false) => "minmax", None => "unspecified" };
        let json = format!(r#"{{"channel":{channel},"start":{start},"total_samples":{},"sequence":{},"hardware_frame":{},"representation":"{kind}","x_origin_s":{},"x_increment_s":{},"samples_v":{values}}}"#,
            frame.samples.len(), frame.sequence, frame.hardware_frames, finite_json(frame.x_origin), finite_json(frame.x_increment));
        return ToolResult::ok(id, &json, "Calibrated display samples").with_data(json);
    }
    let reply = match mode {
        Mode::Owner if !owner => return ToolResult::unavailable(id, "Waiting for verified local instrument acquisition"),
        Mode::Paired => match ip {
            Some(ip) => paired::request(ip, &op, cancel),
            None => return ToolResult::unavailable(id, "Waiting for the connected instrument's verified address"),
        },
        _ => {
            let op = match &op {
                Op::Status(_) => control::NetworkOp::Call { method: "status".into(), args: vec![] },
                Op::Eval(source) if mode.full() => control::NetworkOp::Eval(source.clone()),
                Op::Call{method,args} if mode.writable() => {
                    let args = args.iter().map(|v|JsonValue::deserialize_json_strict(&v.to_json())).collect::<Result<Vec<_>,_>>();
                    let Ok(args) = args else { return ToolResult::refused(id, "Cannot represent positional arguments") };
                    control::NetworkOp::Call { method: method.clone(), args }
                }
                _ => return ToolResult::denied(id, "This stream has no authority for that instrument command"),
            };
            control::network(op)
        }
    };
    let value = match reply {
        Ok(text) => text,
        Err((401 | 403, e)) => return ToolResult::denied(id, e),
        Err((400 | 404, e)) => return ToolResult::refused(id, e),
        Err((408 | 504, e)) => return ToolResult::timed_out(id, e),
        Err((503, e)) => return ToolResult::unavailable(id, e),
        Err((_, e)) => return ToolResult::failed(id, e),
    };
    if let Op::Status(path) = op {
        let Ok(mut snapshot) = parse_tool_json(&value) else { return ToolResult::failed(id, "Instrument returned invalid status JSON"); };
        if !path.is_empty() {
            let mut selected = &snapshot;
            for k in path.split('.') {
                let Some(v) = selected.get(k) else { return ToolResult::refused(id, format!("Unknown status field: {path}")); };
                selected = v;
            }
            return json_result(id, selected.to_json(), "Instrument readback");
        }
        if value.len() > MAX_DATA_BYTES {
            if let Value::Obj(fields) = &mut snapshot {
                let keys = Value::Arr(fields.iter().map(|(k,_)|Value::Str(k.clone())).collect());
                fields.retain(|(k,_)| matches!(k.as_str(), "status"|"running"|"channel"|"time_div"|"delay"|"trigger_sweep"|"channels"));
                fields.push(("available_fields".into(),keys));
            }
            return json_result(id, snapshot.to_json(), "Select a status path for more detail");
        }
    }
    json_result(id, value, "Instrument reply")
}

fn finite_json(n: f64) -> String { if n.is_finite() { n.to_string() } else { "null".into() } }

fn json_result(id: &str, value: String, note: &str) -> ToolResult {
    if value.len() > MAX_DATA_BYTES {
        ToolResult::failed(id, "Result exceeds 16 KiB. Select a narrower status path or return a smaller Splash value.")
    } else { ToolResult::ok(id, &value, note).with_data(value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instrument_manifest_matches_authority_and_validates_calls_before_dispatch() {
        let owner = manifest(Mode::Owner);
        let writable = manifest(Mode::Stream {writable:true});
        let passive = manifest(Mode::Stream {writable:false});
        for m in [&owner, &writable, &passive] { m.validate().unwrap(); }
        assert_eq!(owner.tool("call").unwrap().risk, Risk::Destructive);
        assert_eq!(owner.tool("eval").unwrap().risk, Risk::Destructive);
        assert_eq!(writable.tool("set_timebase").unwrap().risk, Risk::Act);
        assert!(writable.tool("call").is_none() && writable.tool("eval").is_none());
        assert!(passive.tools.iter().all(|t| t.risk == Risk::Read));
        let scale = owner.tool("set_channel_scale").unwrap();
        for args in [r#"{"channel":5,"volts_per_div":1}"#,r#"{"channel":1,"volts_per_div":0}"#,
            r#"{"channel":1,"volts_per_div":1,"method":"generator_set"}"#] { assert!(plan(scale,args).is_err()); }
        assert!(matches!(plan(scale,r#"{"channel":3,"volts_per_div":0.5}"#),Ok(Op::Call{method,args}) if method=="channel_volts_div" && args==vec![Value::Int(3),Value::F64(0.5)]));
        assert!(plan(owner.tool("call").unwrap(),r#"{"method":"status(); x(","args":[]}"#).is_err());
        assert!(plan(owner.tool("waveform").unwrap(),r#"{"channel":1,"count":257}"#).is_err());
    }
}
