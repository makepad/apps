//! The unprivileged Wayland client can issue the instrument controls emitted by
//! remote_capture::command. Parse and rebuild every call before it reaches Splash.
use makepad_micro_serde::{DeJson, JsonValue};
use std::{
    fs, io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

const MAX_COMMAND: usize = 512;

fn instrument_call(source: &str) -> Option<String> {
    let (method, args) = source.strip_prefix("mod.dso.")?.strip_suffix(')')?.split_once('(')?;
    let arity = match method {
        "single" | "force" | "autoset" | "clear_display" | "reset_setup" | "status" => 0,
        "toggle_channel" | "channel" | "focus_channel" | "volts_div" | "offset" | "time_div"
        | "delay" | "coupling" | "running" | "trigger_level" | "trigger_sweep" | "trigger_slope"
        | "trigger_source" | "logic_enabled" => 1,
        "enable_pair" | "channel_enabled" | "channel_volts_div" | "channel_input_scale_step"
        | "channel_offset" | "channel_probe" | "channel_bandwidth" | "channel_coupling"
        | "trigger_setting" | "logic_line" | "logic_threshold" => 2,
        "edge_criteria" | "generator_set" => 3,
        _ => return None,
    };
    let JsonValue::Array(values) = JsonValue::deserialize_json_strict(&format!("[{args}]")).ok()? else { return None };
    if values.len() != arity { return None; }
    let mut params = Vec::with_capacity(arity);
    for value in values {
        params.push(match value {
            JsonValue::String(v) if v.len() <= 64 && !v.is_empty()
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b)) => format!("\"{v}\""),
            JsonValue::Bool(v) => v.to_string(),
            JsonValue::U64(v) => v.to_string(),
            JsonValue::I64(v) => v.to_string(),
            JsonValue::F64(v) if v.is_finite() => v.to_string(),
            _ => return None,
        });
    }
    Some(format!("mod.dso.{method}({})", params.join(",")))
}

fn handle(client: &mut UnixStream, control: &Path) -> io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(2)))?;
    client.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut source = String::new();
    client.take(MAX_COMMAND as u64 + 1).read_to_string(&mut source)?;
    let Some(call) = (source.len() <= MAX_COMMAND).then(|| instrument_call(source.trim())).flatten() else {
        return client.write_all(b"ERR\nExpected a typed instrument control.");
    };
    let mut instrument = UnixStream::connect(control)?;
    instrument.set_write_timeout(Some(Duration::from_secs(2)))?;
    instrument.set_read_timeout(Some(crate::endpoint::CONTROL_REPLY_TIMEOUT))?;
    instrument.write_all(call.as_bytes())?;
    instrument.shutdown(Shutdown::Write)?;
    io::copy(&mut instrument.take(64 * 1024), client)?;
    Ok(())
}

pub fn serve() -> io::Result<()> {
    let directory = Path::new("/tmp/makepad-runtime/tmp/makepad-dso-0");
    while !directory.is_dir() { std::thread::sleep(Duration::from_secs(1)); }
    // This is the host runtime created by dso-boot, never a socket chosen by the worker.
    use std::os::unix::fs::MetadataExt;
    let info = fs::symlink_metadata(directory)?;
    if !info.is_dir() || info.uid() != 0 || info.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "invalid instrument socket owner"));
    }
    let (listener, _owner) = crate::endpoint::bind(directory, "viewer")?;
    let control = directory.join("control.sock");
    for client in listener.incoming() {
        match client {
            Ok(mut client) => if handle(&mut client, &control).is_err() { let _ = client.write_all(b"ERR\nInstrument connection unavailable."); },
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forwards_only_known_instrument_calls_with_primitive_arguments() {
        assert_eq!(instrument_call("mod.dso.time_div(5e-6)").as_deref(), Some("mod.dso.time_div(0.000005)"));
        assert_eq!(instrument_call("mod.dso.channel_enabled(1, true)").as_deref(), Some("mod.dso.channel_enabled(1,true)"));
        assert_eq!(instrument_call("mod.dso.trigger_setting(\"edge\",\"rise\")").as_deref(), Some("mod.dso.trigger_setting(\"edge\",\"rise\")"));
        for source in ["mod.dso.unpair()", "mod.dso.time_div(1);mod.dso.reset_setup()", "mod.dso.time_div([1])",
            "mod.dso.channel(1,2)", "mod.dso.channel(null)", "mod.dso.trigger_sweep(\"$(call)\")",
            "mod.dso.trigger_sweep(\"\\u0022)\\u003b\")", "mod.dso.channel(1e999)"] {
            assert!(instrument_call(source).is_none(), "{source}");
        }
    }
}
