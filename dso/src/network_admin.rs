//! Local, typed host-management requests. No file names or programs are accepted by the service.
use makepad_micro_serde::*;
use std::{
    io::{Read, Write},
    net::Shutdown,
    time::Duration,
};
#[cfg(target_arch = "wasm32")]
use crate::host::UnixStream;
#[cfg(not(target_arch = "wasm32"))]
use std::os::unix::net::UnixStream;

pub(crate) const SOCKET: &str = "/tmp/dso-home/network-admin.sock";
pub(crate) const LIMIT: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, SerJson, DeJson)]
pub struct Policy {
    pub ssh: bool,
    pub password_auth: bool,
    pub allowed_ipv4: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, SerJson, DeJson)]
pub struct Status {
    pub revision: u64,
    pub policy: Policy,
    pub interface: String,
    pub addresses: Vec<String>,
    pub link: Option<bool>,
    pub speed_mbps: Option<u32>,
    pub gateway: Option<String>,
    pub ssh_running: bool,
    pub password_auth_active: Option<bool>,
    pub firewall_active: bool,
    pub fingerprint: Option<String>,
    pub trusted_keys: Option<usize>,
    pub other_acl: Vec<String>,
    pub allowlist_editable: bool,
    pub pending_ipv4: Option<Vec<String>>,
}
#[derive(Clone, Debug, PartialEq, Eq, SerJson, DeJson)]
pub struct UsbKey {
    pub filename: String,
    pub fingerprint: String,
    pub enrolled: bool,
}

#[derive(SerJson, DeJson)]
pub enum Request {
    Status,
    Apply {
        policy: Policy,
        revision: u64,
    },
    Stage {
        prefixes: Vec<String>,
        revision: u64,
    },
    Usb,
    Enroll {
        fingerprint: String,
        revision: u64,
    },
}
#[derive(SerJson, DeJson)]
pub enum Reply {
    Status(Status),
    Keys(Vec<UsbKey>),
    Error(String),
}

pub fn status_wire(status: &Status) -> String {
    status.serialize_json()
}
pub fn parse_status_wire(text: &str) -> Result<Status, String> {
    if text.len() > LIMIT {
        return Err("Network status too large".into());
    }
    Status::deserialize_json_strict(text).map_err(|_| "Invalid network status".into())
}

pub(crate) fn receive(reader: impl Read) -> Result<String, String> {
    let mut buf = Vec::new();
    reader
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "Network helper did not reply")?;
    if buf.len() > LIMIT {
        return Err("Network message too large".into());
    }
    String::from_utf8(buf).map_err(|_| "Invalid network message".into())
}
fn call(request: Request) -> Result<Reply, String> {
    let mut socket =
        UnixStream::connect(SOCKET).map_err(|_| "On-scope network helper unavailable")?;
    let timeout = Some(Duration::from_secs(18));
    socket
        .set_write_timeout(timeout)
        .and_then(|_| socket.set_read_timeout(timeout))
        .and_then(|_| socket.write_all(request.serialize_json().as_bytes()))
        .and_then(|_| socket.shutdown(Shutdown::Write))
        .map_err(|_| "Network helper request failed")?;
    match Reply::deserialize_json_strict(&receive(socket)?)
        .map_err(|_| "Invalid network helper reply")?
    {
        Reply::Error(e) => Err(e),
        r => Ok(r),
    }
}
fn status(request: Request) -> Result<Status, String> {
    match call(request)? {
        Reply::Status(s) => Ok(s),
        _ => Err("Expected a network status reply".into()),
    }
}
pub fn read() -> Result<Status, String> {
    status(Request::Status)
}
pub fn apply_local(policy: &Policy, expected_revision: u64) -> Result<Status, String> {
    status(Request::Apply {
        policy: policy.clone(),
        revision: expected_revision,
    })
}
pub fn stage_ipv4(prefixes: &[String], expected_revision: u64) -> Result<Status, String> {
    status(Request::Stage {
        prefixes: prefixes.to_vec(),
        revision: expected_revision,
    })
}
pub fn usb_keys() -> Result<Vec<UsbKey>, String> {
    match call(Request::Usb)? {
        Reply::Keys(keys) => Ok(keys),
        _ => Err("Expected a USB key list".into()),
    }
}
pub fn enroll_usb(fingerprint: &str, expected_revision: u64) -> Result<Status, String> {
    status(Request::Enroll {
        fingerprint: fingerprint.into(),
        revision: expected_revision,
    })
}
