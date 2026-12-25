//! HTTPS control for a paired computer. A verified on-device capture supplies
//! the bind address. Network and waveform serialization stay off the UI thread.
//!
//! Pairing state (waiting requests, the QR offer and the paired-device list) is
//! the [`Hub`], shared with the touchscreen. Its lock is never held across I/O.
use crate::{
    api_pair,
    control::{self, NetworkOp},
    device_key::{revealed, Port},
};
use makepad_bounded_http::{BodyError, Conn, Head, HeadError, Method, Resp, Transport};
use makepad_micro_serde::{DeJson, JsonValue, SerJson};
use makepad_device_pair::{
    pin::{format_pin, PairReject, PinSession, SasPending, SasPoll, PIN_TTL_SECS, SAS_TTL_SECS},
    qr::QrMatrix,
    uri::PairUri,
    PairError,
};
use makepad_network::tls::{to_hex, TlsIdentity, TlsServer, TlsStream};
use makepad_os_net::dns;
use makepad_strict_json::{obj, parse, s, Value};
use makepad_widgets::SignalToUI;
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

const API: &str = include_str!("bin/dsoctl/api.txt");
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
/// Pairing bodies are a few short strings, and arrive unauthenticated.
const MAX_PAIR_BODY: u64 = 1024;
const SERVICE: &str = "_makepad-scope._tcp.local";
const WEB_SERVICE: &str = "_http._tcp.local";
/// The name a browser on the local network opens the panel by.
pub(crate) const WEB_NAME: &str = "rigol.local";
/// Announced records are kept this long, and announced again halfway.
const NAME_TTL: Duration = Duration::from_secs(120);
const MODEL: &str = "DHO924S";
/// How often the listener notices changes another process made to the pairings.
const REFRESH: Duration = Duration::from_secs(2);
static ACTIVE: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// The pairing state the listener and the touchscreen share.
#[derive(Default)]
pub(crate) struct Hub(Mutex<State>);

#[derive(Default)]
struct State {
    /// SHA-256 of the listener's certificate, in hex; empty before it has one.
    cert: String,
    address: Option<Ipv4Addr>,
    /// The network is told that `WEB_NAME` is this instrument.
    named: bool,
    sas: SasPending,
    /// When each waiting request arrived, for its countdown.
    started: Vec<(String, u64)>,
    qr: Option<QrOffer>,
    clients: Vec<(String, String)>,
    manual: bool,
    damaged: bool,
}

struct QrOffer {
    session: PinSession,
    created: u64,
    uri: String,
    matrix: QrMatrix,
}

/// The request to ask the person about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub id: String,
    /// Chosen by the sender: show it as a name, apart from the code.
    pub label: String,
    pub code: String,
    pub remaining: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QrState {
    Live { matrix: QrMatrix, uri: String, remaining: u64 },
    Used,
    LockedOut,
    Expired,
}

/// What the pairing page shows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pairing {
    pub address: Option<Ipv4Addr>,
    pub fingerprint: String,
    pub prompt: Option<Prompt>,
    /// Requests waiting behind the prompt.
    pub queued: usize,
    pub qr: Option<QrState>,
    /// Paired devices as (id, label).
    pub clients: Vec<(String, String)>,
    pub manual: bool,
    pub damaged: bool,
}

pub(crate) fn hub() -> &'static Hub {
    static HUB: OnceLock<Hub> = OnceLock::new();
    HUB.get_or_init(Hub::default)
}

impl Hub {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn snapshot(&self, now_unix: u64) -> Pairing {
        let state = self.state();
        let mut prompts = state.sas.prompts(now_unix);
        let prompt = prompts.next().map(|(request, code)| {
            let started = state
                .started
                .iter()
                .find(|(id, _)| id == request.request_id())
                .map_or(now_unix, |(_, at)| *at);
            Prompt {
                id: request.request_id().to_owned(),
                label: request.label().to_owned(),
                code: format_pin(&code),
                remaining: SAS_TTL_SECS.saturating_sub(now_unix.saturating_sub(started)),
            }
        });
        let queued = prompts.count();
        let qr = state.qr.as_ref().map(|offer| {
            let remaining = offer.session.remaining_secs(now_unix);
            if remaining > 0 {
                QrState::Live {
                    matrix: offer.matrix.clone(),
                    uri: offer.uri.clone(),
                    remaining,
                }
            } else if offer.session.attempts_used() >= makepad_device_pair::pin::MAX_PIN_ATTEMPTS {
                QrState::LockedOut
            } else if now_unix.saturating_sub(offer.created) >= PIN_TTL_SECS {
                QrState::Expired
            } else {
                QrState::Used
            }
        });
        Pairing {
            address: state.address,
            fingerprint: state.cert.clone(),
            prompt,
            queued,
            qr,
            clients: state.clients.clone(),
            manual: state.manual,
            damaged: state.damaged,
        }
    }

    /// The request the person should be asked about.
    pub(crate) fn stage(&self, now_unix: u64) -> Option<String> {
        let state = self.state();
        let first = state.sas.prompts(now_unix).next();
        first.map(|(request, _)| request.request_id().to_owned())
    }

    /// The person tapped Allow on the request shown with this id.
    pub(crate) fn approve(&self, id: &str, now_unix: u64) -> bool {
        self.state().sas.approve(id, now_unix)
    }

    pub(crate) fn deny(&self, id: &str) {
        self.state().sas.deny(id);
    }

    /// A fresh one-time PIN. Call only for a tap on the instrument: a session
    /// that restarted by itself would give a guesser unlimited attempts.
    pub(crate) fn show_qr(&self, now_unix: u64) -> Result<(), String> {
        let mut state = self.state();
        state.qr = None;
        let (Some(ip), false) = (state.address, state.cert.is_empty()) else {
            return Err("The HTTPS service is not running yet".into());
        };
        let offer = || -> Result<QrOffer, PairError> {
            let session = PinSession::start(now_unix)?;
            let uri = PairUri {
                scheme: "makepad-scope".into(),
                host: ip.to_string(),
                port: api_pair::PORT,
                pin: *session.pin(),
                fp_prefix: state.cert.chars().take(32).collect(),
            }
            .encode()?;
            let matrix = QrMatrix::encode(uri.as_bytes())?;
            Ok(QrOffer { session, created: now_unix, uri, matrix })
        };
        state.qr = Some(offer().map_err(|e| e.to_string())?);
        Ok(())
    }

    pub(crate) fn hide_qr(&self) {
        self.state().qr = None;
    }

    /// Whether a browser on the local network can open the panel by `WEB_NAME`.
    pub(crate) fn named(&self) -> bool {
        self.state().named
    }

    fn set_address(&self, address: Option<Ipv4Addr>) {
        let mut state = self.state();
        if state.address != address {
            state.address = address;
            state.qr = None;
        }
    }

    /// Rereads the pairings from disk. Call off the UI thread.
    pub(crate) fn refresh(&self, dir: &Path) {
        let clients = api_pair::clients(dir);
        let manual = api_pair::token(dir).is_ok();
        let damaged = clients.is_err();
        let clients: Vec<_> = clients
            .unwrap_or_default()
            .into_iter()
            .map(|c| (c.id, c.label))
            .collect();
        let mut state = self.state();
        if state.clients != clients || state.manual != manual || state.damaged != damaged {
            state.clients = clients;
            state.manual = manual;
            state.damaged = damaged;
            drop(state);
            SignalToUI::set_ui_signal();
        }
    }
}

type Reply = (u16, String);

fn failure(code: u16, message: &str) -> Reply {
    (code, obj(vec![("error", s(message))]).to_json())
}

fn paired(hub: &Hub, client: &str, token: &str) -> Reply {
    let host = hostname(&hub.state().cert);
    let body = obj(vec![
        ("status", s("paired")),
        ("client_id", s(client)),
        ("token", s(token)),
        ("host", s(host)),
        ("protocol", Value::Int(i64::from(makepad_device_pair::pin::PROTOCOL_VERSION))),
    ]);
    (200, body.to_json())
}

/// The unauthenticated `POST /v1/pair/*` requests.
fn pair_route(hub: &Hub, dir: &Path, target: &str, body: &[u8], now_unix: u64) -> Reply {
    let Ok(body) = parse(body) else {
        return failure(400, "Expected a JSON object");
    };
    let field = |key: &str| body.get(key).and_then(Value::as_str);
    let reply = match target {
        "/v1/pair/start" => pair_start(hub, field("label"), field("commitment"), now_unix),
        "/v1/pair/poll" => pair_poll(hub, dir, field("request_id"), field("client_nonce"), now_unix),
        "/v1/pair/qr" => pair_qr(
            hub,
            dir,
            field("label"),
            field("client_nonce"),
            field("proof"),
            now_unix,
        ),
        "/v1/pair/phrase" => pair_phrase(hub, field("client_nonce")),
        _ => failure(404, "Unknown endpoint"),
    };
    SignalToUI::set_ui_signal();
    reply
}

/// Proves that the scope behind this certificate knows the device's phrase. Whoever typed it can
/// then trust the certificate and send the token.
fn pair_phrase(hub: &Hub, nonce: Option<&str>) -> Reply {
    let Some(port) = Port::find() else { return failure(404, "This scope has no security phrase"); };
    let cert = hub.state().cert.clone();
    match nonce.and_then(|nonce| port.proof(nonce, &cert)) {
        Some(proof) => (200, obj(vec![("proof", s(proof))]).to_json()),
        None => failure(400, "Invalid client_nonce, or the scope has no phrase to compare"),
    }
}

fn pair_start(hub: &Hub, label: Option<&str>, commitment: Option<&str>, now_unix: u64) -> Reply {
    let (Some(label), Some(commitment)) = (label, commitment) else {
        return failure(400, "Expected label and commitment");
    };
    let mut state = hub.state();
    match state.sas.start(label, commitment, now_unix) {
        Ok(challenge) => {
            state
                .started
                .retain(|(_, at)| now_unix.saturating_sub(*at) < SAS_TTL_SECS);
            state.started.push((challenge.request_id.clone(), now_unix));
            let body = obj(vec![
                ("protocol", Value::Int(i64::from(makepad_device_pair::pin::PROTOCOL_VERSION))),
                ("request_id", s(challenge.request_id)),
                ("server_nonce", s(challenge.server_nonce)),
            ]);
            (200, body.to_json())
        }
        Err(PairError::TooManyPending) => {
            failure(503, "Too many pairing requests are waiting. Deny one on the scope.")
        }
        Err(PairError::BadNonce) => failure(400, "Invalid commitment"),
        Err(e) => failure(500, &e.to_string()),
    }
}

fn pair_poll(
    hub: &Hub,
    dir: &Path,
    id: Option<&str>,
    nonce: Option<&str>,
    now_unix: u64,
) -> Reply {
    let (Some(id), Some(nonce)) = (id, nonce) else {
        return failure(400, "Expected request_id and client_nonce");
    };
    if !(32..=64).contains(&nonce.len()) || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return failure(400, "Invalid client_nonce");
    }
    // The registry lock covers collection and the save, so a token is only
    // handed out once its hash is on disk.
    let outcome = api_pair::update(dir, |registry| {
        let mut state = hub.state();
        let cert = state.cert.clone();
        let outcome = state.sas.poll(id, nonce, &cert, now_unix, registry);
        let save = matches!(outcome, Ok(SasPoll::Paired(..)));
        (outcome, save)
    });
    match outcome {
        Ok(Ok(SasPoll::Waiting)) => (200, obj(vec![("status", s("waiting"))]).to_json()),
        Ok(Ok(SasPoll::Paired(client, token))) => {
            hub.refresh(dir);
            paired(hub, &client.id, &token)
        }
        Ok(Ok(SasPoll::Gone)) => (410, obj(vec![("status", s("gone"))]).to_json()),
        Ok(Err(PairError::BadNonce)) => failure(403, "The nonce does not match the commitment"),
        Ok(Err(e)) => failure(500, &e.to_string()),
        Err(e) => failure(500, &e.to_string()),
    }
}

fn pair_qr(
    hub: &Hub,
    dir: &Path,
    label: Option<&str>,
    nonce: Option<&str>,
    proof: Option<&str>,
    now_unix: u64,
) -> Reply {
    let (Some(nonce), Some(proof)) = (nonce, proof) else {
        return failure(400, "Expected client_nonce and proof");
    };
    let outcome = api_pair::update(dir, |registry| {
        let mut state = hub.state();
        let cert = state.cert.clone();
        let Some(offer) = state.qr.as_mut() else {
            return (Err(failure(410, "No QR code is shown on the scope")), false);
        };
        let verified = offer.session.verify_and_consume(now_unix, nonce, &cert, proof);
        match verified {
            Ok(()) => match registry.issue_client(label.unwrap_or_default(), now_unix) {
                Ok(issued) => (Ok(issued), true),
                Err(e) => (Err(failure(500, &e.to_string())), false),
            },
            Err(PairReject::BadRequest) => (Err(failure(400, "Invalid client_nonce")), false),
            Err(PairReject::BadProof) => (Err(failure(403, "Wrong proof")), false),
            Err(PairReject::LockedOutRotated | PairReject::LockedOut) => (
                Err(failure(403, "Too many wrong proofs. Tap New Code on the scope.")),
                false,
            ),
            Err(PairReject::Inactive | PairReject::Expired) => (
                Err(failure(410, "The QR code was used or has expired")),
                false,
            ),
        }
    });
    match outcome {
        Ok(Ok((client, token))) => {
            hub.refresh(dir);
            paired(hub, &client.id, &token)
        }
        Ok(Err(reply)) => reply,
        Err(e) => failure(500, &e.to_string()),
    }
}

/// `makepad-scope-a4f2.local`, told apart by the certificate.
fn hostname(cert: &str) -> String {
    let byte = |at| cert.get(at..at + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0);
    dns::device_local_hostname("makepad-scope", [0, 0, 0, 0, byte(0), byte(2)])
}

/// What the scope answers to on the local network.
struct Names {
    ip: Ipv4Addr,
    instance: String,
    host: String,
    /// The port of the panel's page, under `WEB_NAME`, while one is served.
    web: Option<u16>,
}

impl Names {
    fn new(ip: Ipv4Addr, cert: &str) -> Self {
        Self {
            ip,
            instance: format!("Makepad Scope {}", cert.chars().take(4).collect::<String>().to_uppercase()),
            host: hostname(cert),
            web: None,
        }
    }

    fn services(&self) -> impl Iterator<Item = dns::MdnsService<'_>> {
        let service = |service_type, hostname_local, port, txt| dns::MdnsService {
            instance_name: &self.instance,
            service_type,
            hostname_local,
            port,
            txt,
            ttl_secs: NAME_TTL.as_secs() as u32,
        };
        let pairing: &[_] = &[("model", MODEL), ("v", "2")];
        let web: &[_] = &[("path", "/")];
        let pairing = service(SERVICE, self.host.as_str(), api_pair::PORT, pairing);
        [Some(pairing), self.web.map(|port| service(WEB_SERVICE, WEB_NAME, port, web))].into_iter().flatten()
    }

    /// The replies to a query, one for each service it asks about.
    fn replies(&self, query: &[u8]) -> Vec<Vec<u8>> {
        self.services().filter_map(|service| dns::answer_mdns_service_query(&service, self.ip.octets(), query)).collect()
    }
}

/// The scope's DNS-SD announcement, answered from the listener's own loop.
struct Announcer {
    socket: UdpSocket,
    names: Names,
    hub: &'static Hub,
    /// When to announce again, and after how long the time after that.
    next: (Instant, Duration),
}

impl Announcer {
    fn open(ip: Ipv4Addr, cert: &str, hub: &'static Hub) -> io::Result<Option<Self>> {
        if !makepad_network::lan::allowed() {
            return Ok(None);
        }
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, dns::MDNS_PORT))?;
        socket.join_multicast_v4(&Ipv4Addr::from(dns::MDNS_ADDR), &ip)?;
        socket.set_multicast_ttl_v4(255)?;
        socket.set_nonblocking(true)?;
        Ok(Some(Self { socket, names: Names::new(ip, cert), hub, next: (Instant::now(), Duration::from_secs(1)) }))
    }

    /// Announces what changed or is due (twice at first: a packet can be lost), and answers.
    fn tick(&mut self, web: Option<u16>) {
        if self.names.web != web {
            if self.names.web.is_some() {
                self.announce(true);
            }
            self.names.web = web;
            self.next = (Instant::now(), Duration::from_secs(1));
            self.hub.state().named = web.is_some();
            SignalToUI::set_ui_signal();
        }
        let (at, after) = self.next;
        if Instant::now() >= at {
            self.announce(false);
            self.next = (Instant::now() + after, NAME_TTL / 2);
        }
        self.answer();
    }

    fn announce(&self, goodbye: bool) {
        for service in self.names.services() {
            let ip = self.names.ip.octets();
            let packet = if goodbye {
                dns::encode_mdns_service_goodbye(&service, ip)
            } else {
                dns::encode_mdns_service_announce(&service, ip)
            };
            if let Ok(packet) = packet {
                let _ = self.socket.send_to(&packet, (Ipv4Addr::from(dns::MDNS_ADDR), dns::MDNS_PORT));
            }
        }
    }

    fn answer(&self) {
        let mut packet = [0; 1500];
        // Bounded so a flood cannot keep the listener from accepting clients.
        for _ in 0..16 {
            let Ok((n, from)) = self.socket.recv_from(&mut packet) else {
                return;
            };
            let SocketAddr::V4(from) = from else { continue };
            let to = SocketAddr::from(dns::mdns_reply_to(&packet[..n], (from.ip().octets(), from.port())));
            for reply in self.names.replies(&packet[..n]) {
                let _ = self.socket.send_to(&reply, to);
            }
        }
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.announce(true);
        self.hub.state().named = false;
    }
}

pub(super) fn address(addr: Option<Ipv4Addr>) {
    hub().set_address(addr);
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
    let tls = TlsServer::new(TlsIdentity::load_or_create(dir, "Makepad DSO")?)?;
    let listener = TcpListener::bind((ip, api_pair::PORT))?;
    let cert = to_hex(&tls.fingerprint());
    // Discovery is a convenience: pairing by address works without it.
    // After a change of address the last listener's announcer can hold the port a moment longer.
    let mut tries = 0;
    let announcer = loop {
        match Announcer::open(ip, &cert, hub()) {
            Ok(announcer) => break announcer,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse && tries < 5 => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                eprintln!("DSO discovery: {e}");
                break None;
            }
        }
    };
    serve_on(listener, tls, dir, stop, hub(), announcer)
}

fn serve_on(
    listener: TcpListener,
    tls: TlsServer,
    dir: &Path,
    stop: Arc<AtomicBool>,
    hub: &'static Hub,
    mut announcer: Option<Announcer>,
) -> io::Result<()> {
    hub.state().cert = to_hex(&tls.fingerprint());
    hub.refresh(dir);
    let tls = Arc::new(tls);
    listener.set_nonblocking(true)?;
    let mut refreshed = Instant::now();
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
        if let Some(announcer) = &mut announcer {
            announcer.tick(crate::web_remote::served_port());
        }
        if refreshed.elapsed() >= REFRESH {
            refreshed = Instant::now();
            hub.refresh(dir);
        }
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
        // Some systems hand on the listener's nonblocking mode.
        tcp.set_nonblocking(false)?;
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
                        let _ = request(&mut conn, &dir, &stop, hub);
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
    api_pair::permitted(dir, key, api_pair::now_unix(), |key| Port::find().is_some_and(|port| port.admits(key)))
}

fn request(conn: &mut Conn<Socket>, dir: &Path, stop: &AtomicBool, hub: &Hub) -> io::Result<()> {
    let mut head = match conn.next_request(5000, 5000, stop) {
        Ok(h) => h,
        Err(HeadError::Bad(code, why)) => return conn.write_resp(false, &error(code, why)),
        Err(HeadError::Timeout) => return conn.write_resp(false, &error(408, "Request deadline expired")),
        Err(_) => return Ok(()),
    };
    if head.method == Method::Post && head.target.starts_with("/v1/pair/") && !stop.load(Ordering::Acquire) {
        let (code, body) = match conn.read_body_full(&mut head, MAX_PAIR_BODY, 5000) {
            Ok(body) => pair_route(hub, dir, &head.target, &body, api_pair::now_unix()),
            Err(BodyError::TooLarge) => failure(413, "Pairing body exceeds 1 KiB"),
            Err(BodyError::Timeout) => failure(408, "Body deadline expired"),
            Err(_) => failure(400, "Invalid request body"),
        };
        let reply = Resp::bytes(code, "application/json", body.into_bytes()).closing();
        return conn.write_resp(false, &reply);
    }
    let auth = head.authorization.take().unwrap_or_default();
    let key = auth.strip_prefix("Bearer ").unwrap_or("");
    if stop.load(Ordering::Acquire) || !permitted(dir, key) {
        return conn.write_resp(
            false,
            &error(401, "Pair with dso-ai.py pair, then allow it on the scope")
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
    if revealed() && !matches!(head.target.as_str(), "/v1/api" | "/v1/status") {
        return error(503, "The scope shows a secret on its screen. Try again when it is hidden.");
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_device_pair::pin::{compute_pair_proof, compute_sas_code, SasSession};
    use makepad_network::{socket_stream::SocketStream, tls};

    /// A TLS client that insists on the certificate it expects.
    fn call(port: u16, cert: &str, method: &str, path: &str, key: &str, body: &str) -> (u16, String) {
        let (mut stream, der) = SocketStream::connect_capture("127.0.0.1", &port.to_string()).unwrap();
        assert_eq!(tls::to_hex(&tls::fingerprint(&der)), cert);
        stream.set_read_timeout(Some(CLIENT_TIMEOUT)).unwrap();
        let auth = if key.is_empty() { String::new() } else { format!("Authorization: Bearer {key}\r\n") };
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: scope\r\n{auth}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stream.flush().unwrap();
        let mut reply = Vec::new();
        let mut chunk = [0; 4096];
        // The server closes after one reply; a missing close_notify is not a failure.
        while let Ok(n @ 1..) = stream.read(&mut chunk) {
            reply.extend_from_slice(&chunk[..n]);
        }
        let reply = String::from_utf8(reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_owned())
    }

    fn text(body: &str, key: &str) -> String {
        parse(body.as_bytes()).unwrap().get(key).and_then(Value::as_str).unwrap().to_owned()
    }

    /// The same literals as `tools/test_dso_ai.py`.
    #[test]
    fn dso_ai_py_vectors() {
        let (client, server) = ("000102030405060708090a0b0c0d0e0f", "f0e0d0c0b0a090807060504030201000");
        let cert = "a1b2c3d4e5f607180000000000000000000000000000000000000000000000ff";
        assert_eq!(
            makepad_device_pair::pin::compute_client_commitment(client).unwrap(),
            "bf0b083cd60281ef42f5234ff66599ae4ffb03057014fb0f8ea2f7175d7decf4"
        );
        assert_eq!(&compute_sas_code(client, server, cert).unwrap(), b"340170");
        assert_eq!(
            compute_pair_proof(b"482917", client, cert).unwrap(),
            "ea24f63beabda66115dc0fadc296eef2a37a34cc2e740e226272fe9c5706fdd7"
        );
    }

    #[test]
    fn rigol_local_names_the_scope_while_its_page_is_served() {
        let ip = Ipv4Addr::new(192, 0, 2, 7);
        let mut names = Names::new(ip, "a4f200");
        let ask = |names: &Names, name: &str, qtype| names.replies(&dns::encode_query(0, name, qtype, false, false).unwrap());
        assert!(ask(&names, WEB_NAME, dns::QTYPE_A).is_empty(), "no page, no name");
        names.web = Some(80);
        for name in ["rigol.local", "rigol.local.", "RIGOL.local"] {
            let [reply] = &ask(&names, name, dns::QTYPE_A)[..] else { panic!("{name}") };
            assert_eq!(*reply, dns::encode_mdns_a_response(WEB_NAME, ip.octets(), 120).unwrap(), "{name}");
        }
        // Said at once, or a browser waits for them before it opens the page.
        for qtype in [dns::QTYPE_AAAA, dns::QTYPE_HTTPS] {
            let [reply] = &ask(&names, WEB_NAME, qtype)[..] else { panic!("{qtype}") };
            assert_eq!((reply[7], reply[11]), (1, 1), "the denial, and the address along with it");
        }
        assert!(ask(&names, "other.local", dns::QTYPE_A).is_empty());
        // The pairing service keeps the instrument's own name.
        let own = hostname("a4f200");
        assert_ne!(own, WEB_NAME);
        assert_eq!(ask(&names, &own, dns::QTYPE_A), [dns::encode_mdns_a_response(&own, ip.octets(), 120).unwrap()]);
        for (service, host, port) in [(WEB_SERVICE, WEB_NAME, 80), (SERVICE, own.as_str(), api_pair::PORT)] {
            let [reply] = &ask(&names, service, dns::QTYPE_PTR)[..] else { panic!("{service}") };
            let record = dns::parse_mdns_service_response(reply).unwrap();
            assert_eq!((record.hostname.as_str(), record.ip, record.port), (host, Some(ip.octets()), port));
        }
    }

    #[test]
    fn pairs_by_code_and_by_qr_over_tls_and_admits_only_those_tokens() {
        let dir = api_pair::test_dir();
        let server = TlsServer::new(TlsIdentity::load_or_create(&dir, "Makepad DSO").unwrap()).unwrap();
        let cert = to_hex(&server.fingerprint());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hub: &'static Hub = Box::leak(Box::default());
        hub.set_address(Some(Ipv4Addr::LOCALHOST));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (dir, stop) = (dir.clone(), stop.clone());
            thread::spawn(move || serve_on(listener, server, &dir, stop, hub, None))
        };
        let post = |path: &str, body: String| call(port, &cert, "POST", path, "", &body);
        let now = api_pair::now_unix;
        let start = |session: &SasSession| {
            let (code, body) = post("/v1/pair/start", format!(r#"{{"label":"laptop","commitment":"{}"}}"#, session.commitment().unwrap()));
            assert_eq!(code, 200, "{body}");
            (text(&body, "request_id"), text(&body, "server_nonce"))
        };
        let poll = |id: &str, nonce: &str| post("/v1/pair/poll", format!(r#"{{"request_id":"{id}","client_nonce":"{nonce}"}}"#));

        // Unrevealed: nothing to compare yet.
        let session = SasSession::start().unwrap();
        let (id, server_nonce) = start(&session);
        assert_eq!(hub.snapshot(now()).prompt, None);
        let (nonce, shown) = session.reveal(&server_nonce, &cert).unwrap();
        assert_eq!(poll(&id, &"f".repeat(32)).0, 403);
        assert_eq!(poll(&id, "zz").0, 400);
        assert_eq!(hub.snapshot(now()).prompt, None);

        // Revealed: both sides have the same code, and the scope waits.
        assert_eq!(poll(&id, &nonce), (200, r#"{"status":"waiting"}"#.to_owned()));
        let prompt = hub.snapshot(now()).prompt.unwrap();
        assert_eq!((prompt.id.as_str(), prompt.label.as_str()), (id.as_str(), "laptop"));
        assert_eq!(prompt.code, format_pin(&shown));
        assert_eq!(shown, compute_sas_code(&nonce, &server_nonce, &cert).unwrap());

        // Allowed: the token is handed out once and works.
        assert!(hub.approve(&id, now()));
        let (code, body) = poll(&id, &nonce);
        assert_eq!((code, text(&body, "status").as_str()), (200, "paired"));
        let token = text(&body, "token");
        assert_eq!(token.len(), 64);
        assert_eq!(poll(&id, &nonce).0, 410);
        assert_eq!(hub.snapshot(now()).clients.len(), 1);
        assert_eq!(call(port, &cert, "GET", "/v1/api", &token, "").0, 200);
        // Past authorization; this test has no scope UI to answer.
        let (code, body) = call(port, &cert, "GET", "/v1/status", &token, "");
        assert_eq!(code, 503, "{body}");
        assert_eq!(call(port, &cert, "GET", "/v1/status", &"0".repeat(64), "").0, 401);

        // The device's phrase, or the token made from it, once the scope has proved that it knows it.
        use crate::device_key::tests::{PHRASE, TOKEN};
        let (code, body) = post("/v1/pair/phrase", format!(r#"{{"client_nonce":"{}"}}"#, "0f".repeat(16)));
        assert_eq!((code, text(&body, "proof")), (200, Port::find().unwrap().proof(&"0f".repeat(16), &cert).unwrap()));
        assert_eq!(post("/v1/pair/phrase", "{}".into()).0, 400);
        for key in [PHRASE, "Abacus Ability above absorb zoology zucchini", TOKEN] {
            assert_eq!(call(port, &cert, "GET", "/v1/api", key, "").0, 200, "{key}");
        }

        let session = SasSession::start().unwrap();
        let (id, server_nonce) = start(&session);
        let (nonce, _) = session.reveal(&server_nonce, &cert).unwrap();
        assert_eq!(poll(&id, &nonce).0, 200);
        hub.deny(&id);
        assert_eq!(poll(&id, &nonce).0, 410);

        // QR: nothing without a tap; three wrong proofs end the code.
        let nonce = "000102030405060708090a0b0c0d0e0f";
        let qr = |proof: &str| post("/v1/pair/qr", format!(r#"{{"label":"agent","client_nonce":"{nonce}","proof":"{proof}"}}"#));
        assert_eq!(qr("00").0, 410);
        let offered = || {
            hub.show_qr(now()).unwrap();
            let Some(QrState::Live { uri, .. }) = hub.snapshot(now()).qr else { panic!("no code") };
            let uri = PairUri::parse(&uri).unwrap();
            assert!(uri.matches_cert(&cert));
            compute_pair_proof(&uri.pin, nonce, &cert).unwrap()
        };
        let good = offered();
        for _ in 0..3 {
            assert_eq!(qr("00").0, 403);
        }
        assert_eq!(qr(&good).0, 403);
        assert_eq!(hub.snapshot(now()).qr, Some(QrState::LockedOut));
        let (code, body) = qr(&offered());
        assert_eq!(code, 200, "{body}");
        let second = text(&body, "token");
        assert_eq!(hub.snapshot(now()).qr, Some(QrState::Used));
        assert_eq!(hub.snapshot(now()).clients.len(), 2);

        api_pair::revoke_all(&dir).unwrap();
        for token in [&token, &second] {
            assert_eq!(call(port, &cert, "GET", "/v1/api", token, "").0, 401);
        }
        stop.store(true, Ordering::Release);
        worker.join().unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
