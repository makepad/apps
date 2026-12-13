//! HTTPS control for a paired computer. A verified on-device capture supplies
//! the bind address. Network and waveform serialization stay off the UI thread.
use crate::{
    api_pair,
    control::{self, NetworkOp},
};
use makepad_bounded_http::{BodyError, Conn, Head, HeadError, Method, Resp, Transport};
use makepad_micro_serde::{DeJson, JsonValue, SerJson};
use makepad_network::tls::{TlsIdentity, TlsServer, TlsStream};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const API: &str = include_str!("bin/dsoctl/api.txt");
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
static ACTIVE: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

pub(super) fn address(addr: Option<Ipv4Addr>) {
    let mut active = ACTIVE.lock().unwrap();
    if let Some(old) = active.take() {
        old.store(true, Ordering::Release);
    }
    let Some(ip) = addr else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    *active = Some(stop.clone());
    let _ = thread::Builder::new().name("dso-ai-api".into()).spawn(move || {
        let dir = api_pair::directory();
        while !stop.load(Ordering::Acquire) {
            if let Err(e) = serve(ip, &dir, stop.clone()) {
                eprintln!("DSO HTTPS listener: {e}");
            }
            if !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_secs(2));
            }
        }
    });
}

struct Socket(TlsStream, TcpStream);
impl Read for Socket {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl Write for Socket {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Transport for Socket {
    fn set_read_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        self.1.set_read_timeout(t)
    }
    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.1.set_nonblocking(on)
    }
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.1.peer_addr()
    }
}

fn serve(ip: Ipv4Addr, dir: &Path, stop: Arc<AtomicBool>) -> io::Result<()> {
    api_pair::prepare(dir)?;
    let tls = Arc::new(TlsServer::new(TlsIdentity::load_or_create(dir, "Makepad DSO")?)?);
    let listener = TcpListener::bind((ip, api_pair::PORT))?;
    listener.set_nonblocking(true)?;
    let clients = Arc::new(AtomicUsize::new(0));
    let handshakes = Arc::new(Mutex::new(Vec::<(Arc<AtomicBool>, Instant, TcpStream)>::new()));
    while !stop.load(Ordering::Acquire) {
        handshakes.lock().unwrap().retain(|(done, end, socket)| {
            if done.load(Ordering::Acquire) {
                return false;
            }
            if Instant::now() >= *end {
                let _ = socket.shutdown(Shutdown::Both);
                return false;
            }
            true
        });
        let tcp = match listener.accept() {
            Ok((tcp, _)) => tcp,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(90));
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        // Reserve room for the renderer and simultaneous instrument clients.
        if clients.load(Ordering::Relaxed) >= 12 {
            continue;
        }
        tcp.set_read_timeout(Some(CLIENT_TIMEOUT))?;
        tcp.set_write_timeout(Some(CLIENT_TIMEOUT))?;
        let done = Arc::new(AtomicBool::new(false));
        handshakes
            .lock()
            .unwrap()
            .push((done.clone(), Instant::now() + CLIENT_TIMEOUT, tcp.try_clone()?));
        clients.fetch_add(1, Ordering::Relaxed);
        let tls = tls.clone();
        let dir = dir.to_owned();
        let stop = stop.clone();
        let count = clients.clone();
        if thread::Builder::new()
            .name("dso-api-client".into())
            .spawn(move || {
                let tls = tls.accept(tcp);
                done.store(true, Ordering::Release);
                if let Ok(tls) = tls {
                    if let Ok(tcp) = tls.try_clone_tcp() {
                        let mut conn = Conn::over(Socket(tls, tcp), 1000);
                        let _ = request(&mut conn, &dir, &stop);
                    }
                }
                count.fetch_sub(1, Ordering::Relaxed);
            })
            .is_err()
        {
            clients.fetch_sub(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn error(code: u16, message: &str) -> Resp {
    Resp::bytes(
        code,
        "application/json",
        format!("{{\"error\":{}}}", message.to_owned().serialize_json()).into_bytes(),
    )
    .closing()
}
fn json(value: String) -> Resp {
    Resp::bytes(200, "application/json", value.into_bytes()).closing()
}
fn permitted(dir: &Path, key: &str) -> bool {
    api_pair::token(dir).is_ok_and(|expected| {
        expected.len() == key.len()
            && expected
                .bytes()
                .zip(key.bytes())
                .fold(0, |diff, (a, b)| diff | (a ^ b))
                == 0
    })
}

fn request(conn: &mut Conn<Socket>, dir: &Path, stop: &AtomicBool) -> io::Result<()> {
    let mut head = match conn.next_request(5000, 5000, stop) {
        Ok(h) => h,
        Err(HeadError::Bad(code, why)) => return conn.write_resp(false, &error(code, why)),
        Err(HeadError::Timeout) => return conn.write_resp(false, &error(408, "Request deadline expired")),
        Err(_) => return Ok(()),
    };
    let auth = head.authorization.take().unwrap_or_default();
    let key = auth.strip_prefix("Bearer ").unwrap_or("");
    if stop.load(Ordering::Acquire) || !permitted(dir, key) {
        return conn.write_resp(
            false,
            &error(401, "Pair under System / Network & SSH on the scope")
                .with_header("WWW-Authenticate", "Bearer".into()),
        );
    }
    if head.method == Method::Get && head.target == "/v1/stream" {
        return stream(conn, dir, key, stop);
    }
    let reply = route(conn, &mut head, dir, key, stop);
    conn.write_resp(false, &reply)
}
fn route(conn: &mut Conn<Socket>, head: &mut Head, dir: &Path, key: &str, stop: &AtomicBool) -> Resp {
    if head.method == Method::Get {
        return match head.target.as_str() {
            "/v1/api" => Resp::bytes(200, "text/plain; charset=utf-8", API.as_bytes().into()).closing(),
            "/v1/status" => control_result(control::network(NetworkOp::Call {
                method: "status".into(),
                args: vec![],
            })),
            "/v1/screenshot" => screenshot(),
            value if value.starts_with("/v1/waveform/") => waveform(head),
            _ => error(404, "Unknown endpoint"),
        };
    }
    if head.method != Method::Post {
        return error(405, "Expected GET or POST");
    }
    let eval = head.target == "/v1/eval";
    let method = head.target.strip_prefix("/v1/call/").unwrap_or("").to_owned();
    if !eval
        && (method.is_empty()
            || method.len() > 96
            || !method.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    {
        return error(404, "Unknown endpoint");
    }
    let body = match conn.read_body_full(head, super::control::MAX_API_SOURCE as u64, 5000) {
        Ok(b) => b,
        Err(BodyError::TooLarge) => return error(413, "Body exceeds 256 KiB"),
        Err(BodyError::Timeout) => return error(408, "Body deadline expired"),
        Err(_) => return error(400, "Invalid request body"),
    };
    let Ok(body) = String::from_utf8(body) else {
        return error(400, "Expected UTF-8");
    };
    if stop.load(Ordering::Acquire) || !permitted(dir, key) {
        return error(401, "Access revoked");
    }
    let op = if eval {
        NetworkOp::Eval(body)
    } else {
        match JsonValue::deserialize_json_strict(&body) {
            Ok(JsonValue::Array(args)) => NetworkOp::Call { method, args },
            _ => return error(400, "Expected a JSON array of positional arguments"),
        }
    };
    control_result(control::network(op))
}
fn control_result(value: Result<String, (u16, String)>) -> Resp {
    match value {
        Ok(v) => json(v),
        Err((code, s)) => error(code, &s),
    }
}
/// Capture the current LCD frame through dsoctl's existing owner-verified
/// scanout path. Its own deadline also covers UI/renderer startup.
fn screenshot() -> Resp {
    if crate::display_lease::requested() {
        return error(503, "The physical display is held by a local GPU owner");
    }
    static CAPTURE: Mutex<()> = Mutex::new(());
    let Ok(_guard) = CAPTURE.try_lock() else {
        return error(503, "LCD capture is already in progress");
    };
    let result = std::env::current_exe().and_then(|app| {
        std::process::Command::new(app.with_file_name("dsoctl"))
            .arg("--screenshot")
            .output()
    });
    match result {
        Ok(output) if output.status.success() => Resp::bytes(200, "image/png", output.stdout).closing(),
        Ok(output) => error(503, String::from_utf8_lossy(&output.stderr).trim()),
        Err(e) => error(503, &format!("LCD capture unavailable: {e}")),
    }
}

fn waveform(head: &Head) -> Resp {
    let ch = match head.segs.as_slice() {
        [_, _, v] => v.parse::<usize>().ok().filter(|n| (1..=4).contains(n)),
        _ => None,
    };
    let Some(ch) = ch else {
        return error(400, "Channel must be 1 through 4");
    };
    let Some(frame) = crate::stream::latest_channel(ch - 1) else {
        return error(404, "Channel has no acquisition");
    };
    let (samples, t0, dt, kind) = match head.query_get("source").unwrap_or("display") {
        "display" => (
            &frame.samples,
            frame.x_origin,
            frame.x_increment,
            match frame.timed_samples {
                Some(true) => "timed",
                Some(false) => "minmax",
                None => "unspecified",
            },
        ),
        "raw" => match &frame.phase_raw {
            Some(r) => (&r.samples, r.x_origin, r.x_increment, "timed"),
            None if frame.timed_samples == Some(true) => {
                (&frame.samples, frame.x_origin, frame.x_increment, "timed")
            }
            _ => return error(404, "No uniform sample record is available for this channel"),
        },
        _ => return error(400, "source must be display or raw"),
    };
    let mut response = format!("{{\"channel\":{ch},\"sequence\":{},\"hardware_frame\":{},\"running\":{},\"representation\":\"{kind}\",\"x_origin_s\":{t0},\"x_increment_s\":{dt},\"samples_v\":",
        frame.sequence, frame.hardware_frames, frame.running);
    let mut encoded = makepad_micro_serde::SerJsonState::new();
    std::mem::swap(&mut encoded.out, &mut response);
    samples.ser_json(0, &mut encoded);
    encoded.out.push('}');
    json(encoded.out)
}
fn stream(conn: &mut Conn<Socket>, dir: &Path, key: &str, stop: &AtomicBool) -> io::Result<()> {
    let mut socket = match std::os::unix::net::UnixStream::connect(crate::control::stream_path()?) {
        Ok(s) => s,
        Err(_) => return conn.write_resp(false, &error(503, "Waveform publisher unavailable")),
    };
    // Same negotiation as dso-stream --all. The scope's existing publisher
    // owns snapshot freshness, time calibration, and digital block encoding.
    socket.write_all(b"DSO2\nDSO3\nDSO4\nDSO5\nDSO6\nDSO7\nDSO8\nDSOA\nDSOB\n")?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    conn.write_chunk(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n")?;
    let mut buf = [0; 32 * 1024];
    let mut verified = Instant::now();
    while !stop.load(Ordering::Acquire) {
        if verified.elapsed() >= Duration::from_secs(1) {
            if !permitted(dir, key) {
                break;
            }
            verified = Instant::now();
        }
        match socket.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => conn.write_chunk(&buf[..n])?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
