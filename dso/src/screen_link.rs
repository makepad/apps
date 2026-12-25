//! Full-duplex presentation state for a scope and its viewers. This endpoint
//! transports only bounded, versioned UI documents, never SCPI or Splash code.
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
    time::Duration,
};

#[cfg_attr(makepad_os, allow(unused_imports))]
use crate::endpoint;
use crate::host::{Instant, UnixStream};

pub const MAX_BYTES: usize = 16 * 1024;
const PORT: u16 = 5559;
const MAGIC: &[u8; 8] = b"MPDSCR01";
const MAX_PEERS: usize = 4;
const CADENCE: Duration = Duration::from_millis(16);
const KEEPALIVE: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(6);
const RETRY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Eq, PartialEq)]
enum Role {
    Offline,
    Scope,
    Direct,
    Forwarded(PathBuf),
    /// A viewer of a MakepadOS scope's LAN stream: its `host:port` here.
    Lan(String),
}

/// Which side of the presentation link the capture's source makes this app.
#[derive(Debug)]
pub(crate) enum Side {
    /// It reads an instrument over SCPI. On the stock scope's own panel it is the scope.
    Instrument,
    /// It reads the MakepadOS scope it runs on. Every other app, on the scope's HDMI desktop or
    /// on the LAN, is its viewer.
    #[cfg(any(makepad_os, test))]
    Scope,
    /// It views the LAN stream at `host:port`.
    Lan(String),
    /// It views a stream that has no presentation link of its own.
    None,
}

/// The name a MakepadOS scope gives its viewers. They found it by address, as they found its
/// stream and controls, so they need not know a serial number.
const LAN_SCOPE: &str = "MakepadOS-DSO";

#[derive(Clone)]
struct View {
    seq: u64,
    // Local connection ID and that peer's proposal revision, when applicable.
    from: Option<(u64, u64)>,
    bytes: Arc<[u8]>,
}

#[derive(Default)]
struct Peer {
    ready: bool,
    initial_applied: bool,
    received: u64,
    confirmed: u64,
    ack_sent: u64,
    sent: u64,
}

struct State {
    role: Role,
    enabled: bool,
    /// The app shuts down.
    ended: bool,
    generation: u64,
    endpoint: Option<SocketAddr>,
    serial: String,
    address: Option<Ipv4Addr>,
    lost_peer: bool,
    next_id: u64,
    peers: BTreeMap<u64, Peer>,
    revision: u64,
    latest: Option<View>,
    displayed: Option<Arc<[u8]>>,
    incoming: Option<View>,
    applying: Option<(u64, u64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            role: Role::Offline,
            enabled: true,
            ended: false,
            generation: 0,
            endpoint: None,
            serial: String::new(),
            address: None,
            lost_peer: false,
            next_id: 0,
            peers: BTreeMap::new(),
            revision: 0,
            latest: None,
            displayed: None,
            incoming: None,
            applying: None,
        }
    }
}

impl State {
    fn reset(&mut self) {
        self.lost_peer |= self.peers.values().any(|p| p.ready);
        self.generation += 1;
        self.peers.clear();
        self.incoming = None;
        self.applying = None;
        if self.role != Role::Scope {
            self.latest = None;
            self.displayed = None;
        }
    }

    fn submit(&mut self, bytes: Vec<u8>, from: Option<(u64, u64)>) {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return;
        }
        if self.role != Role::Scope && !self.peers.values().any(|p| p.initial_applied) {
            return;
        }
        if from.is_none() && self.displayed.as_deref() == Some(bytes.as_slice()) {
            return;
        }
        self.revision += 1;
        let bytes: Arc<[u8]> = bytes.into();
        self.displayed = Some(bytes.clone());
        self.latest = Some(View {
            seq: self.revision,
            from,
            bytes,
        });
        // A local edit after a remote proposal supersedes that earlier proposal.
        if from.is_none() {
            self.incoming = None;
        }
    }

    fn receive(&mut self, id: u64, seq: u64, echo: u64, bytes: Vec<u8>) -> io::Result<()> {
        let peer = self.peers.get_mut(&id).ok_or_else(expired)?;
        if seq <= peer.received
            || peer.ack_sent != peer.received
            || (echo != 0 && (self.role == Role::Scope || echo > peer.sent))
        {
            return Err(invalid("invalid screen revision"));
        }
        peer.received = seq;
        if self.role != Role::Scope && echo != 0 {
            if let Some(local) = &self.latest {
                // A late response to our drag must not rewind the next move.
                if local.seq > echo
                    || (local.seq == echo && self.displayed.as_deref() == Some(bytes.as_slice()))
                {
                    self.incoming = None;
                    return Ok(());
                }
            }
        }
        self.incoming = Some(View {
            seq,
            from: Some((id, seq)),
            bytes: bytes.into(),
        });
        Ok(())
    }
}

#[derive(Default)]
struct Link {
    state: Mutex<State>,
    wake: Condvar,
}

fn global() -> &'static Arc<Link> {
    static LINK: OnceLock<Arc<Link>> = OnceLock::new();
    LINK.get_or_init(|| Arc::new(Link::default()))
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
fn expired() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "presentation link changed")
}

pub fn publish(bytes: Vec<u8>) {
    let link = global();
    link.state.lock().unwrap().submit(bytes, None);
    link.wake.notify_all();
}

pub fn poll() -> Option<Vec<u8>> {
    poll_from(global())
}

fn poll_from(link: &Link) -> Option<Vec<u8>> {
    let mut s = link.state.lock().unwrap();
    let v = s.incoming.take()?;
    s.applying = v.from;
    Some(v.bytes.to_vec())
}

/// Called on the UI thread after the typed presentation decoder has accepted and
/// applied the whole document. Only the scope turns proposals into broadcasts.
pub fn accepted(bytes: Vec<u8>) {
    accept_on(global(), bytes);
}

fn accept_on(link: &Link, bytes: Vec<u8>) {
    let mut s = link.state.lock().unwrap();
    let Some((id, seq)) = s.applying.take() else {
        return;
    };
    let Some(peer) = s.peers.get_mut(&id) else {
        return;
    };
    peer.initial_applied = true;
    if s.role == Role::Scope {
        s.submit(bytes, Some((id, seq)));
    } else {
        s.displayed = Some(bytes.into());
    }
    link.wake.notify_all();
}

pub fn connected() -> bool {
    global()
        .state
        .lock()
        .unwrap()
        .peers
        .values()
        .any(|p| p.ready)
}

pub fn take_peer_lost() -> bool {
    std::mem::take(&mut global().state.lock().unwrap().lost_peer)
}

pub fn set_enabled(enabled: bool) {
    enable_on(global(), enabled);
}

fn enable_on(link: &Link, enabled: bool) {
    let mut s = link.state.lock().unwrap();
    if s.enabled != enabled {
        s.enabled = enabled;
        s.reset();
        // Re-enabling publishes the current UI. An old, pre-opt-out view
        // must never be offered to a peer during that first frame.
        s.latest = None;
        s.displayed = None;
        link.wake.notify_all();
    }
}

/// The link's role, and the address and name it starts with.
fn role(side: Side, panel: bool, forwarded: Option<PathBuf>) -> (Role, Option<Ipv4Addr>, &'static str) {
    match (side, forwarded) {
        (_, Some(p)) => (Role::Forwarded(p), None, ""),
        // On every address: loopback for the desktop's viewer, the rest for the LAN.
        #[cfg(any(makepad_os, test))]
        (Side::Scope, _) => (Role::Scope, Some(Ipv4Addr::UNSPECIFIED), LAN_SCOPE),
        (Side::Lan(stream), _) => {
            // The link is beside the stream, at the same host.
            let host = stream.rsplit_once(':').map_or(stream.as_str(), |(host, _)| host);
            (Role::Lan(format!("{host}:{PORT}")), None, "")
        }
        (Side::Instrument, _) if panel => (Role::Scope, None, ""),
        (Side::Instrument, _) => (Role::Direct, None, ""),
        (Side::None, _) => (Role::Offline, None, ""),
    }
}

/// Only the app that is the scope owns listeners. Desktop loopback captures
/// (including SSH forwards), stream viewers and desktop --remote never own one.
pub(crate) fn configure(side: Side, forwarded: Option<PathBuf>) {
    let hardware = cfg!(target_os = "linux")
        && std::env::var_os("MAKEPAD_DSO_PANEL").as_deref()
            == Some(std::ffi::OsStr::new("/dev/ttyS0"))
        && std::env::var_os("MAKEPAD_DRM_CONNECTOR").as_deref()
            == Some(std::ffi::OsStr::new("DSI-1"));
    let (role, address, serial) = role(side, hardware, forwarded);
    let link = global();
    {
        let mut s = link.state.lock().unwrap();
        s.role = role;
        s.endpoint = None;
        s.serial = serial.into();
        s.address = address;
        s.reset();
    }
    link.wake.notify_all();
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let link = Arc::clone(link);
        if let Err(error) = thread::Builder::new()
            .name("dso-screen-link".into())
            .spawn(move || supervise(link))
        {
            eprintln!("Presentation sync unavailable: {error}");
        }
    });
}

/// The capture worker has already verified *IDN?, the active hardware source and
/// (for discovery) its pinned serial. Follow that exact IP after DHCP changes.
pub(crate) fn verified(endpoint: SocketAddr, serial: &str) {
    let link = global();
    let mut s = link.state.lock().unwrap();
    if !matches!(s.role, Role::Direct | Role::Scope) || !valid_serial(serial.as_bytes()) {
        return;
    }
    if s.role == Role::Scope && !endpoint.ip().is_loopback() {
        return;
    }
    if s.role == Role::Scope { crate::display_lease::start(); }
    s.endpoint = Some(SocketAddr::new(endpoint.ip(), PORT));
    s.serial = serial.to_owned();
    s.reset();
    link.wake.notify_all();
}

pub(crate) fn scope_address(addr: Option<Ipv4Addr>) {
    let link = global();
    let mut s = link.state.lock().unwrap();
    if s.role != Role::Scope || s.serial.is_empty() {
        return;
    }
    let addr = addr.filter(|a| !a.is_unspecified() && !a.is_multicast() && !a.is_broadcast());
    if s.address != addr {
        #[cfg(not(target_arch = "wasm32"))]
        crate::lan_api::address(addr);
        s.address = addr;
        s.reset();
        link.wake.notify_all();
    }
}

pub(crate) fn lost() {
    let link = global();
    let mut s = link.state.lock().unwrap();
    if matches!(s.role, Role::Scope | Role::Direct) && s.endpoint.take().is_some() {
        #[cfg(not(target_arch = "wasm32"))]
        if s.role == Role::Scope { crate::lan_api::address(None); }
        s.serial.clear();
        s.address = None;
        s.reset();
        link.wake.notify_all();
    }
}

/// The app shuts down: the link's threads leave.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn end() { global().end(); }

#[cfg(not(target_arch = "wasm32"))]
impl Link {
    fn end(&self) {
        let mut s = self.state.lock().unwrap();
        s.ended = true;
        s.reset();
        self.wake.notify_all();
    }
}

fn valid_serial(serial: &[u8]) -> bool {
    !serial.is_empty()
        && serial != b"0"
        && serial.len() <= 96
        && serial.iter().all(|b| b.is_ascii_graphic())
}

enum Route {
    Listen(Option<Ipv4Addr>),
    Tcp(SocketAddr),
    Host(String),
    Unix(PathBuf),
}

fn route(s: &State) -> Option<Route> {
    if !s.enabled {
        return None;
    }
    match &s.role {
        Role::Scope if !s.serial.is_empty() => Some(Route::Listen(s.address)),
        Role::Direct => s.endpoint.map(Route::Tcp),
        Role::Forwarded(p) => Some(Route::Unix(p.clone())),
        Role::Lan(host) => Some(Route::Host(host.clone())),
        _ => None,
    }
}

fn supervise(link: Arc<Link>) {
    loop {
        let (generation, path, serial) = {
            let mut s = link.state.lock().unwrap();
            loop {
                if s.ended { return; }
                if let Some(path) = route(&s) {
                    break (s.generation, path, s.serial.clone());
                }
                s = link.wake.wait(s).unwrap();
            }
        };
        match path {
            Route::Listen(ip) => listen(&link, generation, ip.map(|ip| (ip, PORT)), &serial),
            // This thread may wait for the name's address.
            Route::Host(host) => {
                let sock = host.to_socket_addrs().ok().into_iter().flatten()
                    .find_map(|addr| TcpStream::connect_timeout(&addr, RETRY).ok());
                if let Some(sock) = sock {
                    connect(&link, generation, Socket::Tcp(sock), &serial);
                }
            }
            Route::Tcp(addr) => {
                if let Ok(sock) = TcpStream::connect_timeout(&addr, RETRY) {
                    connect(&link, generation, Socket::Tcp(sock), &serial);
                }
            }
            Route::Unix(path) => {
                if let Ok(sock) = UnixStream::connect(path) {
                    connect(&link, generation, Socket::Unix(sock), &serial);
                }
            }
        }
        let s = link.state.lock().unwrap();
        drop(
            link.wake
                .wait_timeout_while(s, RETRY, |s| s.generation == generation)
                .unwrap(),
        );
    }
}

fn listen(link: &Arc<Link>, generation: u64, at: Option<(Ipv4Addr, u16)>, serial: &str) {
    #[cfg(not(makepad_os))]
    let unix = endpoint::directory()
        .and_then(|p| endpoint::bind(&p, "screen"))
        .ok();
    #[cfg(makepad_os)]
    let unix: Option<(std::os::unix::net::UnixListener, endpoint::Bound)> = None;
    if let Some((l, _owner)) = &unix {
        if l.set_nonblocking(true).is_err() {
            return;
        }
    }
    let tcp = at.and_then(|at| TcpListener::bind(at).ok());
    if let Some(l) = &tcp {
        if l.set_nonblocking(true).is_err() {
            return;
        }
    }
    if tcp.is_none() && unix.is_none() {
        return;
    }
    let started = Instant::now();
    loop {
        for socket in [
            tcp.as_ref()
                .and_then(|l| l.accept().ok())
                .map(|(s, _)| Socket::Tcp(s)),
            unix.as_ref()
                .and_then(|(l, _)| l.accept().ok())
                .map(|(s, _)| Socket::Unix(s)),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(id) = reserve(link, generation) {
                let link = Arc::clone(link);
                let serial = serial.to_owned();
                let worker = Arc::clone(&link);
                if thread::Builder::new()
                    .name("dso-screen-peer".into())
                    .spawn(move || {
                        run_peer(&worker, id, socket, &serial, true);
                    })
                    .is_err()
                {
                    remove(&link, id);
                }
            }
        }
        let s = link.state.lock().unwrap();
        if s.generation != generation {
            break;
        }
        drop(
            link.wake
                .wait_timeout_while(s, Duration::from_millis(60), |s| s.generation == generation)
                .unwrap(),
        );
        // Retry an interface that was announced before it was bindable.
        if tcp.is_none() && at.is_some() && started.elapsed() >= RETRY {
            break;
        }
    }
}

fn reserve(link: &Link, generation: u64) -> Option<u64> {
    let mut s = link.state.lock().unwrap();
    if s.generation != generation || !s.enabled || s.peers.len() >= MAX_PEERS {
        return None;
    }
    s.next_id += 1;
    let id = s.next_id;
    s.peers.insert(id, Peer::default());
    Some(id)
}

fn connect(link: &Arc<Link>, generation: u64, sock: Socket, serial: &str) {
    if let Some(id) = reserve(link, generation) {
        run_peer(link, id, sock, serial, false);
    }
}

enum Socket {
    Tcp(TcpStream),
    Unix(UnixStream),
}
macro_rules! socket_call {
    ($s:expr, $m:ident $(,$a:expr)*) => { match $s {
        Socket::Tcp(s) => s.$m($($a),*), Socket::Unix(s) => s.$m($($a),*),
    } };
}
impl Read for Socket {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        socket_call!(self, read, b)
    }
}
impl Write for Socket {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        socket_call!(self, write, b)
    }
    fn flush(&mut self) -> io::Result<()> {
        socket_call!(self, flush)
    }
}

impl Socket {
    fn clone_stream(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(s) => s.try_clone().map(Self::Tcp),
            Self::Unix(s) => s.try_clone().map(Self::Unix),
        }
    }
    fn prepare(&self) -> io::Result<()> {
        // BSD and macOS hand the listener's non-blocking mode to the sockets it accepts.
        socket_call!(self, set_nonblocking, false)?;
        if let Self::Tcp(s) = self {
            s.set_nodelay(true)?;
        }
        socket_call!(self, set_read_timeout, Some(TIMEOUT))?;
        socket_call!(self, set_write_timeout, Some(TIMEOUT))
    }
}

fn hello(s: &mut Socket, serial: &str, authority: bool) -> io::Result<()> {
    fn put(s: &mut Socket, name: &[u8]) -> io::Result<()> {
        let mut b = Vec::from(MAGIC.as_slice());
        b.push(name.len() as u8);
        b.extend_from_slice(name);
        s.write_all(&b)
    }
    if !authority {
        put(s, serial.as_bytes())?;
    }
    let mut header = [0; 9];
    s.read_exact(&mut header)?;
    if &header[..8] != MAGIC || header[8] > 96 {
        return Err(invalid("unknown presentation protocol"));
    }
    let mut name = vec![0; header[8] as usize];
    s.read_exact(&mut name)?;
    // SSH direct-tcpip originates on the scope itself. This also permits
    // local Unix-to-TCP forwarding on Dropbear, which lacks streamlocal.
    let forwarded = match &*s {
        Socket::Unix(_) => true,
        Socket::Tcp(tcp) => tcp.peer_addr()?.ip() == tcp.local_addr()?.ip(),
    };
    if authority {
        let unnamed = name.is_empty() && (forwarded || serial == LAN_SCOPE);
        if name != serial.as_bytes() && !unnamed {
            return Err(invalid("unexpected scope identity"));
        }
        put(s, serial.as_bytes())?;
    } else if !valid_serial(&name) || (!serial.is_empty() && name != serial.as_bytes()) {
        return Err(invalid("unexpected scope identity"));
    }
    Ok(())
}

fn remove(link: &Link, id: u64) {
    let mut s = link.state.lock().unwrap();
    let was_ready = s.peers.remove(&id).is_some_and(|p| p.ready);
    let owns_view = s
        .latest
        .as_ref()
        .and_then(|v| v.from)
        .is_some_and(|(i, _)| i == id);
    s.lost_peer |= was_ready && (s.role != Role::Scope || owns_view);
    if s.incoming
        .as_ref()
        .and_then(|v| v.from)
        .is_some_and(|(i, _)| i == id)
    {
        s.incoming = None;
    }
    if s.applying.is_some_and(|(i, _)| i == id) {
        s.applying = None;
    }
    if s.role != Role::Scope && s.peers.is_empty() {
        s.latest = None;
        s.displayed = None;
    }
    link.wake.notify_all();
}

fn run_peer(link: &Arc<Link>, id: u64, mut socket: Socket, serial: &str, authority: bool) {
    if socket
        .prepare()
        .and_then(|_| hello(&mut socket, serial, authority))
        .is_ok()
    {
        let writer = socket.clone_stream();
        if let Ok(mut writer) = writer {
            if let Some(peer) = link.state.lock().unwrap().peers.get_mut(&id) {
                peer.ready = authority;
            }
            let reader_link = Arc::clone(link);
            thread::scope(|scope| {
                scope.spawn(|| {
                    let _ = receive_packets(&reader_link, id, &mut socket);
                    remove(&reader_link, id);
                });
                let _ = send_packets(link, id, &mut writer);
                let _ = socket_call!(&writer, shutdown, Shutdown::Both);
            });
        }
    }
    remove(link, id);
}

const VIEW: u8 = 1;
const ACK: u8 = 2;
const PING: u8 = 3;
// An ACK consumes zero payload. A view includes the sender's monotonically
// increasing revision plus the client's originating revision for its own echo.
fn write_packet(w: &mut impl Write, kind: u8, seq: u64, echo: u64, data: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(21 + data.len());
    buf.push(kind);
    buf.extend_from_slice(&seq.to_be_bytes());
    buf.extend_from_slice(&echo.to_be_bytes());
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    w.write_all(&buf)
}

fn receive_packets(link: &Link, id: u64, r: &mut impl Read) -> io::Result<()> {
    loop {
        let mut h = [0; 21];
        r.read_exact(&mut h)?;
        let kind = h[0];
        let seq = u64::from_be_bytes(h[1..9].try_into().unwrap());
        let echo = u64::from_be_bytes(h[9..17].try_into().unwrap());
        let n = u32::from_be_bytes(h[17..21].try_into().unwrap()) as usize;
        match kind {
            VIEW if n > 0 && n <= MAX_BYTES && seq != 0 => {
                let mut data = vec![0; n];
                r.read_exact(&mut data)?;
                let mut s = link.state.lock().unwrap();
                s.receive(id, seq, echo, data)?;
                let peer = s.peers.get_mut(&id).ok_or_else(expired)?;
                peer.ready = true;
                link.wake.notify_all();
            }
            ACK if n == 0 && echo == 0 && seq != 0 => {
                let mut s = link.state.lock().unwrap();
                let peer = s.peers.get_mut(&id).ok_or_else(expired)?;
                if seq != peer.sent || seq <= peer.confirmed {
                    return Err(invalid("unexpected presentation ACK"));
                }
                peer.confirmed = seq;
                link.wake.notify_all();
            }
            PING if n == 0 && echo == 0 && seq == 0 => {
                if !link.state.lock().unwrap().peers.contains_key(&id) {
                    return Err(expired());
                }
            }
            _ => return Err(invalid("invalid presentation frame")),
        }
    }
}

fn send_packets(link: &Link, id: u64, w: &mut impl Write) -> io::Result<()> {
    let mut next_data = Instant::now();
    let mut next_ack = next_data;
    let mut heartbeat = next_data + KEEPALIVE;
    let mut ack_deadline = next_data + TIMEOUT;
    loop {
        let mut state = link.state.lock().unwrap();
        let peer = state.peers.get(&id).ok_or_else(expired)?;
        let now = Instant::now();
        let mut wake_at = heartbeat;
        if peer.received > peer.ack_sent {
            if now >= next_ack {
                let seq = peer.received;
                state.peers.get_mut(&id).unwrap().ack_sent = seq;
                drop(state);
                write_packet(w, ACK, seq, 0, &[])?;
                next_ack = Instant::now() + CADENCE;
                continue;
            }
            wake_at = wake_at.min(next_ack);
        }
        if peer.confirmed != peer.sent {
            if now >= ack_deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            wake_at = wake_at.min(ack_deadline);
        } else if let Some(view) = state.latest.as_ref().filter(|v| v.seq > peer.sent).cloned() {
            if now >= next_data {
                state.peers.get_mut(&id).unwrap().sent = view.seq;
                drop(state);
                let echo = view
                    .from
                    .filter(|(origin, _)| *origin == id)
                    .map_or(0, |(_, seq)| seq);
                write_packet(w, VIEW, view.seq, echo, &view.bytes)?;
                let written = Instant::now();
                next_data = written + CADENCE;
                heartbeat = written + KEEPALIVE;
                ack_deadline = written + TIMEOUT;
                continue;
            }
            wake_at = wake_at.min(next_data);
        }
        if now >= heartbeat {
            drop(state);
            write_packet(w, PING, 0, 0, &[])?;
            heartbeat = Instant::now() + KEEPALIVE;
        } else {
            drop(
                link.wake
                    .wait_timeout(state, wake_at.saturating_duration_since(now))
                    .unwrap(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Cursor, thread::JoinHandle};

    fn link(role: Role) -> Arc<Link> {
        Arc::new(Link {
            state: Mutex::new(State {
                role,
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    fn put(link: &Link, value: &[u8]) {
        link.state.lock().unwrap().submit(value.to_vec(), None);
        link.wake.notify_all();
    }

    fn wait_value(link: &Link, expected: &[u8]) {
        let limit = Instant::now() + Duration::from_secs(2);
        while Instant::now() < limit {
            if let Some(bytes) = poll_from(link) {
                assert_eq!(bytes, expected);
                accept_on(link, bytes);
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("presentation update was not delivered: {expected:?}");
    }

    fn pair(host: &Arc<Link>, client: &Arc<Link>) -> Vec<(Arc<Link>, u64, JoinHandle<()>)> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client_socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (scope_socket, _) = listener.accept().unwrap();
        [(host, scope_socket, true), (client, client_socket, false)]
            .into_iter()
            .map(|(link, sock, authority)| {
                let id = reserve(link, 0).unwrap();
                let l = Arc::clone(link);
                let work = thread::spawn(move || {
                    run_peer(&l, id, Socket::Tcp(sock), "DHO_TEST", authority)
                });
                (Arc::clone(link), id, work)
            })
            .collect()
    }

    fn stop(handles: Vec<(Arc<Link>, u64, JoinHandle<()>)>) {
        for (link, id, _) in &handles {
            remove(link, *id);
        }
        for (_, _, work) in handles {
            work.join().unwrap();
        }
    }

    #[test]
    fn real_tcp_reconnect_gets_scope_state_and_two_way_held_drag_settles() {
        let host = link(Role::Scope);
        let viewer = link(Role::Direct);
        let second = link(Role::Direct);
        put(&host, b"trace + meter");
        put(&viewer, b"offline local default");
        let mut all = pair(&host, &viewer);
        wait_value(&viewer, b"trace + meter");
        all.extend(pair(&host, &second));
        wait_value(&second, b"trace + meter");
        // Exercise an intermediate held move, independently of the later release.
        put(&viewer, b"swipe CH2 -28%");
        wait_value(&host, b"swipe CH2 -28%");
        wait_value(&second, b"swipe CH2 -28%");
        for i in 0u32..1000 {
            put(&viewer, &i.to_le_bytes());
        }
        put(&viewer, b"CH2 FFT settled");
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(b) = poll_from(&host) {
                let done = b == b"CH2 FFT settled";
                accept_on(&host, b);
                if done {
                    break;
                }
            }
            assert!(Instant::now() < until, "lost settled frame");
            thread::sleep(Duration::from_millis(2));
        }
        // A local scope edit also travels to the Mac under the same protocol.
        put(&host, b"scope starts return swipe");
        wait_value(&viewer, b"scope starts return swipe");
        put(&host, b"scope returned to trace");
        wait_value(&viewer, b"scope returned to trace");
        stop(all);
        put(&host, b"CH3 grid while disconnected");
        put(&viewer, b"stale cached swipe");
        let all = pair(&host, &viewer);
        wait_value(&viewer, b"CH3 grid while disconnected");
        assert!(poll_from(&host).is_none());
        stop(all);
    }

    #[test]
    fn a_makepad_os_scope_is_the_authority_of_its_desktop_and_lan_viewers() {
        let stream = |a: &str| Side::Lan(a.into());
        assert_eq!(role(Side::Scope, false, None), (Role::Scope, Some(Ipv4Addr::UNSPECIFIED), LAN_SCOPE));
        assert!(valid_serial(LAN_SCOPE.as_bytes()));
        assert_eq!(role(stream("127.0.0.1:5558"), false, None).0, Role::Lan("127.0.0.1:5559".into()));
        assert_eq!(role(stream("[2001:db8::7]:6000"), false, None).0, Role::Lan("[2001:db8::7]:5559".into()));
        assert_eq!(role(stream("dso.example:5558"), false, Some("/s".into())).0, Role::Forwarded("/s".into()));
        assert_eq!(role(Side::Instrument, true, None).0, Role::Scope);
        assert_eq!(role(Side::Instrument, false, None).0, Role::Direct);
        assert_eq!(role(Side::None, true, None).0, Role::Offline);
    }

    /// The panel's app, the desktop's window beside it and a viewer on the LAN, over their real
    /// routes: they follow one another while the setting is on, each side can stop, and it
    /// resumes with the scope's picture.
    #[test]
    fn screen_sync_follows_its_setting_between_a_scope_and_its_viewers() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let scope = link(Role::Scope);
        scope.state.lock().unwrap().serial = LAN_SCOPE.into();
        let host = Arc::clone(&scope);
        let mut work = vec![thread::spawn(move || loop {
            let (enabled, ended, generation) = {
                let s = host.state.lock().unwrap();
                (s.enabled, s.ended, s.generation)
            };
            if ended { return; }
            if enabled { listen(&host, generation, Some((Ipv4Addr::UNSPECIFIED, port)), LAN_SCOPE); }
            thread::sleep(Duration::from_millis(5));
        })];
        let viewers = [0, 1].map(|_| link(Role::Lan(format!("localhost:{port}"))));
        for viewer in &viewers {
            let viewer = Arc::clone(viewer);
            work.push(thread::spawn(move || supervise(viewer)));
        }
        let [desktop, lan] = &viewers;
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let limit = Instant::now() + Duration::from_secs(6);
            while !done() {
                assert!(Instant::now() < limit, "{what}");
                thread::sleep(Duration::from_millis(2));
            }
        };
        let peers = |l: &Link| l.state.lock().unwrap().peers.values().filter(|p| p.ready).count();

        put(&scope, b"scope: grid");
        until("both joined", &|| peers(desktop) == 1 && peers(lan) == 1);
        for viewer in &viewers { wait_value(viewer, b"scope: grid"); }
        put(desktop, b"desktop: FFT");
        wait_value(&scope, b"desktop: FFT");
        wait_value(lan, b"desktop: FFT");
        put(&scope, b"scope: meter");
        for viewer in &viewers { wait_value(viewer, b"scope: meter"); }

        // One viewer stops alone.
        enable_on(lan, false);
        until("the viewer left", &|| peers(&scope) == 1 && lan.state.lock().unwrap().peers.is_empty());
        put(&scope, b"scope: rows");
        wait_value(desktop, b"scope: rows");
        assert!(poll_from(lan).is_none());
        // The scope stops: nobody is connected and an edit stays where it was made.
        enable_on(&scope, false);
        until("all left", &|| peers(&scope) == 0 && peers(desktop) == 0);
        put(desktop, b"desktop: alone");
        thread::sleep(Duration::from_millis(100));
        assert!(poll_from(&scope).is_none() && poll_from(desktop).is_none());
        // On again: the scope's picture, not what a viewer did meanwhile.
        enable_on(&scope, true);
        enable_on(lan, true);
        put(&scope, b"scope: again");
        until("both back", &|| peers(desktop) == 1 && peers(lan) == 1);
        for viewer in &viewers { wait_value(viewer, b"scope: again"); }

        for link in viewers.iter().chain([&scope]) { link.end(); }
        for work in work { work.join().unwrap(); }
    }

    #[test]
    fn the_link_leaves_with_its_app() {
        for role in [Role::Offline, Role::Scope] {
            let link = link(role);
            let link2 = Arc::clone(&link);
            let work = thread::spawn(move || supervise(link2));
            link.end();
            work.join().unwrap();
        }
    }

    fn read_view(socket: &mut Socket) -> (u64, Vec<u8>) {
        let mut h = [0; 21];
        socket.read_exact(&mut h).unwrap();
        assert_eq!(h[0], VIEW);
        let mut bytes = vec![0; u32::from_be_bytes(h[17..].try_into().unwrap()) as usize];
        socket.read_exact(&mut bytes).unwrap();
        (u64::from_be_bytes(h[1..9].try_into().unwrap()), bytes)
    }

    #[test]
    fn stalled_reader_has_one_inflight_and_resumes_at_latest_over_unix() {
        let host = link(Role::Scope);
        put(&host, b"initial");
        let (a, b) = UnixStream::pair().unwrap();
        let id = reserve(&host, 0).unwrap();
        let l = host.clone();
        let worker = thread::spawn(move || run_peer(&l, id, Socket::Unix(a), "serial1", true));
        let mut s = Socket::Unix(b);
        s.prepare().unwrap();
        hello(&mut s, "", false).unwrap();
        let (seq, first) = read_view(&mut s);
        assert_eq!(first, b"initial");
        for i in 0u32..10_000 {
            put(&host, &i.to_be_bytes());
        }
        // Even with a writable transport, only the first view may be in flight.
        socket_call!(&s, set_read_timeout, Some(Duration::from_millis(60))).unwrap();
        assert!(s.read_exact(&mut [0]).is_err());
        write_packet(&mut s, ACK, seq, 0, &[]).unwrap();
        let (_, last) = read_view(&mut s);
        assert_eq!(last, 9999u32.to_be_bytes());
        drop(s);
        worker.join().unwrap();
    }

    struct Fragments(Cursor<Vec<u8>>);
    impl Read for Fragments {
        fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
            let n = dst.len().min(1);
            self.0.read(&mut dst[..n])
        }
    }
    #[test]
    fn fragmented_and_malformed_messages_do_not_replace_authoritative_state() {
        let l = link(Role::Scope);
        put(&l, b"known good");
        let id = reserve(&l, 0).unwrap();
        let mut wire = Vec::new();
        write_packet(&mut wire, VIEW, 1, 0, b"pending validation").unwrap();
        receive_packets(&l, id, &mut Fragments(Cursor::new(wire))).unwrap_err();
        assert_eq!(
            poll_from(&l).as_deref(),
            Some(b"pending validation".as_slice())
        );
        assert_eq!(
            l.state
                .lock()
                .unwrap()
                .latest
                .as_ref()
                .unwrap()
                .bytes
                .as_ref(),
            b"known good"
        );
        for (kind, seq, len) in [
            (VIEW, 2, MAX_BYTES + 1),
            (99, 1, 0),
            (ACK, 7, 0),
            (VIEW, 0, 5),
            (VIEW, 2, 7),
        ] {
            let mut msg = Vec::new();
            write_packet(&mut msg, kind, seq, 0, &[]).unwrap();
            msg[17..].copy_from_slice(&(len as u32).to_be_bytes());
            assert!(receive_packets(&l, id, &mut &msg[..]).is_err());
            assert!(poll_from(&l).is_none());
        }
    }

    #[test]
    fn reconnect_drops_old_epoch_and_wrong_serial_cannot_attach() {
        let l = link(Role::Scope);
        for _ in 0..MAX_PEERS {
            assert!(reserve(&l, 0).is_some());
        }
        assert!(reserve(&l, 0).is_none());
        l.state.lock().unwrap().reset();
        assert!(reserve(&l, 0).is_none());
        let (a, b) = UnixStream::pair().unwrap();
        let work = thread::spawn(move || hello(&mut Socket::Unix(a), "scope-A", true));
        assert!(hello(&mut Socket::Unix(b), "scope-B", false).is_err());
        assert!(work.join().unwrap().is_err());
    }
    #[test]
    fn opt_out_invalidates_peer_and_reenable_waits_for_new_authoritative_snapshot() {
        let host = link(Role::Scope);
        put(&host, b"previous screen");
        let id = reserve(&host, 0).unwrap();
        host.state.lock().unwrap().peers.get_mut(&id).unwrap().ready = true;
        enable_on(&host, false);
        assert!(reserve(&host, 1).is_none());
        assert!(host.state.lock().unwrap().latest.is_none());
        enable_on(&host, true);
        assert!(reserve(&host, 0).is_none());
        assert!(host.state.lock().unwrap().latest.is_none());
        put(&host, b"current scope screen");
        assert_eq!(
            host.state
                .lock()
                .unwrap()
                .latest
                .as_ref()
                .unwrap()
                .bytes
                .as_ref(),
            b"current scope screen"
        );
        let viewer = link(Role::Direct);
        put(&viewer, b"unconnected Mac defaults");
        assert!(viewer.state.lock().unwrap().latest.is_none());
        let _handshake = reserve(&viewer, 0).unwrap();
        put(&viewer, b"pre-snapshot Mac defaults");
        assert!(viewer.state.lock().unwrap().latest.is_none());
    }

    #[test]
    fn an_accepted_external_change_does_not_hide_a_later_identical_local_selection() {
        let viewer = link(Role::Direct);
        let id = reserve(&viewer, 0).unwrap();
        let inject = |seq, data: &[u8]| {
            let mut state = viewer.state.lock().unwrap();
            let peer = state.peers.get_mut(&id).unwrap();
            peer.ack_sent = peer.received;
            state.receive(id, seq, 0, data.to_vec()).unwrap();
            drop(state);
            wait_value(&viewer, data);
        };
        inject(1, b"scope startup");
        put(&viewer, b"my FFT");
        inject(2, b"other viewer meter");
        put(&viewer, b"my FFT");
        let state = viewer.state.lock().unwrap();
        assert_eq!(state.revision, 2);
        assert_eq!(state.latest.as_ref().unwrap().bytes.as_ref(), b"my FFT");
    }
}
