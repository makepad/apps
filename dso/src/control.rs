//! The UI owns the Splash VM. Local and authenticated LAN requests share its bounded inbox.
use makepad_widgets::*;
use std::{
    io,
    sync::{mpsc::{self, Receiver, SyncSender}, Mutex, OnceLock},
    time::{Duration, Instant},
};
#[cfg(not(makepad_os))]
use std::io::{Read, Write};
use crate::endpoint;
pub(crate) use endpoint::CONTROL_REPLY_TIMEOUT;
pub(super) const MAX_API_SOURCE: usize = endpoint::MAX_SOURCE;
pub(super) fn stream_path() -> io::Result<std::path::PathBuf> { Ok(endpoint::directory()?.join("stream.sock")) }
#[path = "panel.rs"]
mod panel;

enum Request {
    #[cfg_attr(makepad_os, allow(dead_code))]
    Eval { source: String, reply: SyncSender<String> },
    Network { op: NetworkOp, deadline: Instant, reply: SyncSender<Result<String, (u16, String)>> },
    Panel { code: &'static str, delta: i8 },
}
pub(super) enum NetworkOp {
    Eval(String),
    Call { method: String, args: Vec<makepad_micro_serde::JsonValue> },
}
impl NetworkOp {
    fn run(&self, vm: &mut ScriptVm) -> ScriptValue {
        match self {
            Self::Eval(source) => vm.eval_transient(ScriptMod::new("", "dso-api", "dso:api", 0, 0, source, &[])),
            Self::Call { method, args } => {
                let module = vm.module(id!(dso));
                let function = vm.value(module, LiveId::from_str(method));
                let args: Vec<_> = args.iter().map(|v| json_arg(vm, v)).collect();
                vm.call(function, &args)
            }
        }
    }
}

fn json_arg(vm: &mut ScriptVm, value: &makepad_micro_serde::JsonValue) -> ScriptValue {
    use makepad_micro_serde::JsonValue;
    match value {
        JsonValue::String(s) => vm.new_string(s),
        JsonValue::Array(values) => {
            let array = vm.heap_mut().new_array();
            for v in values {
                let v = json_arg(vm, v);
                vm.heap_mut().array_push_unchecked(array, v);
            }
            array.into()
        }
        JsonValue::Object(fields) => {
            let obj = vm.new_object();
            for (k, v) in fields {
                let key = vm.new_string(k);
                let value = json_arg(vm, v);
                vm.heap_mut().set_value_def(obj, key, value);
            }
            obj.into()
        }
        JsonValue::Bool(v) => (*v).into(),
        _ => value.as_f64().map(ScriptValue::from).unwrap_or(NIL),
    }
}

pub(super) fn network(op: NetworkOp) -> Result<String, (u16, String)> {
    let (reply, answer) = mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(8);
    let tx = NETWORK_SEND.get().ok_or_else(|| (503, "Scope UI is starting".to_owned()))?;
    tx.try_send(Request::Network { op, deadline, reply }).map_err(|_| (503, "Scope control inbox is busy".to_owned()))?;
    SignalToUI::set_ui_signal();
    answer.recv_timeout(CONTROL_REPLY_TIMEOUT).map_err(|_| (504, "No response from the scope UI".to_owned()))?
}

static NETWORK_SEND: OnceLock<SyncSender<Request>> = OnceLock::new();
static INBOX: OnceLock<Mutex<Receiver<Request>>> = OnceLock::new();

fn start(panel: bool) -> Mutex<Receiver<Request>> {
    let (send, inbox) = mpsc::sync_channel(64);
    let _ = NETWORK_SEND.set(send.clone());
    if panel { panel::start(send.clone()); }
    #[cfg(not(makepad_os))]
    std::thread::spawn(move || {
        if let Err(error) = listen(send) {
            eprintln!("DSO control socket: {error}");
        }
    });
    Mutex::new(inbox)
}

#[cfg(not(makepad_os))]
fn listen(send: SyncSender<Request>) -> io::Result<()> {
    let (listener, owner) = endpoint::bind(&endpoint::directory()?, "control")?;
    eprintln!("DSO Splash control: {}", owner.path.display());
    for incoming in listener.incoming() {
        let mut stream = match incoming {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let mut source = String::new();
        if (&mut stream).take((endpoint::MAX_SOURCE + 1) as u64).read_to_string(&mut source).is_err()
            || source.len() > endpoint::MAX_SOURCE {
            let _ = stream.write_all(b"ERR\nExpected UTF-8 Splash source, at most 256 KiB.\n");
            continue;
        }
        if source.is_empty() { continue; }
        let (reply, answer) = mpsc::sync_channel(1);
        if send.send(Request::Eval { source, reply }).is_err() { break; }
        SignalToUI::set_ui_signal();
        let result = answer.recv_timeout(Duration::from_secs(8))
            .unwrap_or_else(|_| "ERR\nThe UI did not return a result in time.".to_owned());
        let _ = writeln!(stream, "{result}");
    }
    Ok(())
}

pub fn handle_event(cx: &mut Cx) {
    // On a scope the front panel belongs to the instance that acquires; a viewer of its stream
    // (a devhub lease's) leaves the keys and lamps to it.
    let panel = !cfg!(makepad_os) || !cx.get_global_ref::<crate::Instrument>().is_some_and(|state| state.viewer);
    #[cfg(target_os = "linux")]
    if panel { panel::update_lights(cx); }
    let inbox = INBOX.get_or_init(|| start(panel));
    // Bound control work per UI turn so a busy encoder cannot starve waveform presentation.
    for _ in 0..16 {
        let Ok(req) = inbox.lock().unwrap().try_recv() else { break };
        if let Request::Network { deadline, reply, .. } = &req {
            if Instant::now() >= *deadline {
                let _ = reply.send(Err((503, "Instrument was busy; request expired before execution".into())));
                continue;
            }
        }
        let answer = cx.with_vm(|vm| {
            // Only layout scripts need the full custom widget vocabulary.
            if let Request::Eval { source, .. } | Request::Network { op: NetworkOp::Eval(source), .. } = &req {
                if source.contains("mod.widgets") || source.contains("mod.dso.panels") || source.contains("mod.dso.layout") {
                    crate::App::register_panels(vm);
                }
            }
            vm.capture_errors();
            let value = vm.with_instruction_limit(1_000_000, |vm| {
                match &req {
                    Request::Eval { source, .. } => {
                        vm.eval_transient(ScriptMod::new("", "dso-control", "dso:control", 0, 0, source, &[]))
                    }
                    Request::Network { op, .. } => op.run(vm),
                    Request::Panel { code, delta } => {
                        let module = vm.module(id!(dso));
                        let callback = vm.value(module, id!(panel));
                        let name = vm.new_string(code);
                        vm.call(callback, &[name, (*delta as f64).into()])
                    }
                }
            });
            let errors = vm.take_errors();
            if !errors.is_empty() { format!("ERR\n{}", errors.join("\n")) }
            else if value.is_err() { format!("ERR\n{}", vm.cast_to_string(value)) }
            else {
                let result = if matches!(&req, Request::Network { .. }) || value.is_object() || value.is_array() { vm.heap_mut().to_json(value) } else { value };
                format!("OK\n{}", vm.cast_to_string(result))
            }
        });
        if let Request::Network { op, reply, .. } = req {
            let result = match answer.strip_prefix("OK\n") {
                Some(json) => Ok(json.to_owned()),
                None => Err((422, answer.trim_start_matches("ERR\n").to_owned())),
            };
            let _ = reply.send(result);
            if matches!(op, NetworkOp::Call { ref method, .. } if method == "status") { continue; }
        }
        else if let Request::Eval { reply, .. } = req { let _ = reply.send(answer); }
        else if answer.starts_with("ERR") { eprintln!("DSO panel: {answer}"); }
        cx.redraw_all();
    }
}
