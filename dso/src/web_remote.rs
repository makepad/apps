//! This instrument's own panel in a browser: over the local network, or peer to peer after
//! scanning a QR code.
//!
//! The browser runs the same app, built for the web. It gets the records a
//! `--stream-tcp` viewer gets, and answers with the same request lines and typed controls.
use crate::stream::{self, Record, Viewer, ViewerInput};
use makepad_wasm_remote::{
    builder::{BuildEvent, BuildStop, BundleBuilder, NoCompiler, SubprocessDriver, WasmCompileDriver},
    bundle::{locate_workspace_root, BundleSpec, BundleStore, FingerprintInput, SourceFingerprintCache, LARGE_FONTS, WIDGET_FONTS, WIDGET_ICONS},
    compiler::Compiler,
    host::BundleHost,
    pack::{keep_wire_forms, PackProfile},
    rtc::{LinkState, RtcConfig, RtcHost},
    server::{page_url, WebServer},
    session::{LinkOut, RemoteApp, Session, LINES, LIVE},
};
use makepad_widgets::{log, SignalToUI};
use std::{io, net::Ipv4Addr, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}, thread, time::Duration};

/// The instrument serves where a browser looks without being told. A desktop leaves port 80,
/// which needs root on some systems, alone.
const fn default_port(instrument: bool) -> u16 { if instrument { 80 } else { 8080 } }
pub(crate) const WEB_PORT: u16 = default_port(cfg!(makepad_os));
/// The page a scanned link opens. It serves only the static files of `rtc::PEER_PAGE` and the
/// mailbox the two ends find each other by; nothing of the instrument passes through it.
const PEER_PAGE: &str = "https://makepad.nl/remote/";
/// The channel of records that must arrive: settings, sent once when they change.
pub(crate) const STATES: u8 = 3;
/// With nothing new for this long, the last picture goes out once more: it may have been lost.
const REPEAT: Duration = Duration::from_millis(400);

/// The web app as every page can open it, on one thread.
static SPEC: BundleSpec = spec("dso");
/// The same app with worker threads, for the pages where a browser allows them.
static THREADS: BundleSpec = spec("dso-threads");

const fn spec(stem: &'static str) -> BundleSpec {
    BundleSpec {
        stem, format: "dso-web-1", package: "makepad-dso", wasm_path: "dso.wasm", max_brotli_bytes: 16 << 20,
        fonts: WIDGET_FONTS, forbidden_fonts: LARGE_FONTS, assets: &[WIDGET_ICONS],
        inputs: &[FingerprintInput::Closure { dir: "apps/apps/dso" }],
    }
}

/// The checkout this app was built from. None for a packaged app.
fn workspace() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3)?;
    locate_workspace_root(&SPEC, root, "apps/apps/dso/src/web_remote.rs")
}

fn bundle_dir(spec: &BundleSpec) -> PathBuf {
    if cfg!(makepad_os) { Path::new("/cache/wasm").join(spec.stem) } else { std::env::temp_dir().join(format!("makepad-{}-wasm", spec.stem)) }
}

/// A desktop keeps the web app in step with its checkout. An instrument serves the one it was
/// installed with: its own sources, which it cannot compile, are not even looked at, as walking
/// them for a page's status would hold up its live records.
fn builder(spec: &'static BundleSpec, instrument: bool, dir: PathBuf, wake: Arc<dyn Fn(BuildEvent) + Send + Sync>) -> BundleBuilder {
    let driver: Arc<dyn WasmCompileDriver> = if instrument {
        Arc::new(NoCompiler { workspace: None, mode: Compiler::Relax.mode(threaded(spec)), why: "This instrument cannot build its web app yet. Install a release that includes it." })
    } else {
        Arc::new(compiler(spec, Ok(Compiler::Relax)))
    };
    BundleBuilder::new(spec, dir, wake, driver, !instrument)
}

fn threaded(spec: &BundleSpec) -> bool { spec.stem == THREADS.stem }

fn compiler(spec: &'static BundleSpec, compiler: Result<Compiler, String>) -> SubprocessDriver {
    SubprocessDriver { spec, workspace: workspace(), compiler, single_threaded: !threaded(spec) }
}

/// Builds the web app as a release ships it, each form into its own folder of `out`. Tells
/// `done` of each: its folder and Brotli size.
pub fn precompile(out: &Path, chosen: Option<&str>, mut step: impl FnMut(&str, u8), mut done: impl FnMut(&Path, u64)) -> Result<(), String> {
    for spec in [&SPEC, &THREADS] {
        let dir = out.join(spec.stem);
        let size = precompile_one(spec, &dir, chosen, &mut step)?;
        done(&dir, size);
    }
    Ok(())
}

fn precompile_one(spec: &'static BundleSpec, dir: &Path, chosen: Option<&str>, step: &mut impl FnMut(&str, u8)) -> Result<u64, String> {
    let driver = compiler(spec, Compiler::select(chosen.map(Compiler::parse).transpose()?, std::env::var("MAKEPAD_WASM_COMPILER")));
    let plan = driver.preflight().map_err(|(_, why)| why)?;
    let fingerprint = SourceFingerprintCache::new(spec, None).with_build_mode(driver.build_mode(Some(&plan.toolchain)))
        .compute_now(&plan.workspace_root).map_err(|e| e.to_string())?;
    driver.build(&plan, PackProfile::Production, dir, Some(&fingerprint), &BuildStop::default(), &mut |at| step(at.phase.wire_str(), at.percent))?;
    keep_wire_forms(spec, dir).map_err(|e| e.to_string())?;
    let br = spec.files()[1].clone();
    std::fs::metadata(dir.join(&br)).map(|file| file.len()).map_err(|e| format!("{br}: {e}"))
}

/// The port of `--web-port` or `MAKEPAD_DSO_WEB_PORT`, else `default`; 0 turns the web server off.
pub(crate) fn port(mut args: impl Iterator<Item = String>, env: Option<String>, default: u16) -> Result<u16, String> {
    let mut chosen = env;
    while let Some(arg) = args.next() {
        if arg == "--web-port" { chosen = Some(args.next().unwrap_or_default()); }
        else if let Some(value) = arg.strip_prefix("--web-port=") { chosen = Some(value.into()); }
    }
    chosen.map_or(Ok(default), |value| value.trim().parse().map_err(|_| format!("--web-port expects a port number, not {value:?}")))
}

/// The page at a name: `http://<name>[:port]/`.
pub(crate) fn named_url(name: &str, port: u16) -> String {
    if port == 80 { format!("http://{name}/") } else { format!("http://{name}:{port}/") }
}

/// The browsers of both paths, as viewers of this process's stream.
pub(crate) struct Browsers(pub(crate) Box<dyn Fn() -> Option<Viewer> + Send + Sync>);

fn browsers() -> Arc<Browsers> { Arc::new(Browsers(Box::new(stream::attach))) }

impl RemoteApp for Browsers {
    fn open(&self, out: LinkOut) -> Option<Box<dyn Session>> {
        let viewer = (self.0)()?;
        let input = viewer.input();
        thread::Builder::new().name("dso-web-viewer".into()).spawn(move || send_records(viewer, &out)).ok()?;
        Some(Box::new(Browser(input)))
    }
}

/// What one browser sends. Dropping it ends its viewer.
struct Browser(ViewerInput);

impl Session for Browser {
    fn message(&mut self, channel: u8, bytes: &[u8]) {
        if channel != LINES { return; }
        if let Ok(text) = std::str::from_utf8(bytes) { self.0.line(text); }
    }
}

impl Drop for Browser {
    fn drop(&mut self) { self.0.close(); }
}

/// Takes a record only once the browser's link has room, so a slow browser skips pictures and
/// never holds up acquisition.
fn send_records(mut viewer: Viewer, out: &LinkOut) {
    let input = viewer.input();
    let mut last = Vec::new();
    while !input.is_closed() && !out.is_closed() {
        if !out.wait_sent(REPEAT) { continue; }
        match viewer.next_record(REPEAT) {
            Some(Record { states, picture }) => {
                if !states.is_empty() && !out.send(STATES, states) { return; }
                if picture.is_empty() { continue; }
                last.clone_from(&picture);
                out.latest(LIVE, picture);
            }
            None if !last.is_empty() => out.latest(LIVE, std::mem::take(&mut last)),
            None => {}
        }
    }
}

pub(crate) struct Remote {
    host: Arc<BundleHost>,
    server: Mutex<Option<WebServer>>,
    link: Mutex<Option<RtcHost>>,
}

static REMOTE: OnceLock<Remote> = OnceLock::new();

/// This process's remote. Its first use starts nothing yet.
pub(crate) fn remote() -> &'static Remote {
    REMOTE.get_or_init(|| {
        let wake: Arc<dyn Fn(BuildEvent) + Send + Sync> = Arc::new(|event| match event {
            BuildEvent::Finished { .. } => log!("DSO web app: built"),
            BuildEvent::Failed { local_error, .. } => log!("DSO web app: {local_error}"),
            BuildEvent::Progress(_) => {}
        });
        let bundle = |spec| {
            let dir = bundle_dir(spec);
            (BundleStore::with_dirs(spec, vec![dir.clone()]), builder(spec, cfg!(makepad_os), dir, wake.clone()))
        };
        let (store, builder) = bundle(&SPEC);
        let host = BundleHost::with_threads("Makepad DSO", store, builder, bundle(&THREADS));
        Remote { host, server: Mutex::new(None), link: Mutex::new(None) }
    })
}

/// The port the panel's page is served at. None while it is not.
pub(crate) fn served_port() -> Option<u16> { REMOTE.get()?.served_port() }

/// Serves the panel on the local network. Returns at once.
pub(crate) fn serve(port: u16) {
    if port == 0 { return; }
    let started = thread::Builder::new().name("dso-web-start".into()).spawn(move || {
        let mut reported = None;
        loop {
            match remote().listen(port) {
                Ok(()) => return,
                // Early in an instrument's boot its network can still refuse the port.
                Err(error) => if reported != Some(error.kind()) {
                    log!("DSO web panel, port {port}: {error}");
                    reported = Some(error.kind());
                }
            }
            if !cfg!(makepad_os) { return; }
            thread::sleep(Duration::from_millis(500));
        }
    });
    if let Err(error) = started { log!("DSO web panel: {error}"); }
}

/// The app shuts down: nothing is served any more.
pub(crate) fn end() {
    let Some(remote) = REMOTE.get() else { return };
    let ended = (remote.server.lock().unwrap().take(), remote.link.lock().unwrap().take());
    drop(ended);
}

impl Remote {
    fn listen(&self, port: u16) -> io::Result<()> {
        let server = WebServer::start(self.host.clone(), browsers(), "dso", port)?;
        let address = lan_address().map_or_else(|| format!("port {}", server.port()), |ip| page_url(ip.into(), server.port()));
        log!("DSO web panel: {address}");
        *self.server.lock().unwrap() = Some(server);
        SignalToUI::set_ui_signal();
        Ok(())
    }

    fn served_port(&self) -> Option<u16> { Some(self.server.lock().unwrap().as_ref()?.port()) }

    /// The local address of the panel's page. None while it is not served.
    pub(crate) fn address(&self, ip: Option<Ipv4Addr>) -> Option<String> {
        Some(page_url(ip?.into(), self.served_port()?))
    }

    /// Makes a new link for one browser. The one before ends, with its connection.
    pub(crate) fn new_link(&self, ip: Option<Ipv4Addr>) -> Result<(), String> {
        let mut link = self.link.lock().unwrap();
        if link.is_none() {
            let changed = Box::new(SignalToUI::set_ui_signal);
            *link = Some(RtcHost::start(self.host.clone(), browsers(), RtcConfig::new(PEER_PAGE), changed).map_err(|e| e.to_string())?);
        }
        if let Some(link) = &*link { link.new_link(ip); }
        Ok(())
    }

    pub(crate) fn end_link(&self) {
        if let Some(link) = &*self.link.lock().unwrap() { link.end_link(); }
    }

    /// None before the first link was made.
    pub(crate) fn link(&self) -> Option<LinkState> { self.link.lock().unwrap().as_ref().map(RtcHost::state) }
}

#[cfg(any(makepad_os, test))]
fn usable_lan_ipv4(ip: Ipv4Addr) -> Option<Ipv4Addr> {
    (!ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast() && !ip.is_broadcast()).then_some(ip)
}

/// This computer's own address on its network. On MakepadOS, connecting a UDP socket to the mDNS
/// multicast address resolves the bound physical LAN IPv4 without sending any packet or taking a
/// WireGuard tunnel route.
#[cfg(makepad_os)]
pub(crate) fn lan_address() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect((Ipv4Addr::new(224, 0, 0, 251), 5353)).ok()?;
    match sock.local_addr().ok()? {
        std::net::SocketAddr::V4(v4) => usable_lan_ipv4(*v4.ip()),
        std::net::SocketAddr::V6(_) => None,
    }
}

#[cfg(not(makepad_os))]
pub(crate) fn lan_address() -> Option<Ipv4Addr> {
    use std::time::Instant;
    /// Asked for on every update of an open page.
    static LAST: Mutex<Option<(Instant, Option<Ipv4Addr>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((_, ip)) = last.filter(|(at, _)| at.elapsed() < Duration::from_secs(5)) { return ip; }
    let interfaces = makepad_core_util::netif::interfaces();
    let own = |usable: fn(&Ipv4Addr) -> bool| interfaces.iter().map(|i| i.addr).find(usable);
    let ip = own(Ipv4Addr::is_private).or_else(|| own(|ip| !ip.is_link_local()));
    *last = Some((Instant::now(), ip));
    ip
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use makepad_wasm_remote::{builder::BuildState, pack::{pack_mtwb, write_bundle_atomic, PackInput}};
    use std::{io::{Read, Write}, net::TcpStream};

    /// A browser's WebSocket to `/ws/dso`.
    pub(crate) struct Page(TcpStream);

    impl Page {
        pub(crate) fn open(port: u16) -> Self {
            let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(socket, "GET /ws/dso HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nConnection: Upgrade\r\n\
                Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            assert!(head.starts_with(b"HTTP/1.1 101 "), "{}", String::from_utf8_lossy(&head));
            Self(socket)
        }

        /// Sends request lines or controls, masked as a browser masks them.
        pub(crate) fn lines(&mut self, text: &[u8]) { self.frame(0x81, text) }

        fn frame(&mut self, first: u8, text: &[u8]) {
            let mut frame = vec![first];
            if text.len() < 126 { frame.push(0x80 | text.len() as u8); }
            else {
                frame.push(0x80 | 126);
                frame.extend((text.len() as u16).to_be_bytes());
            }
            let mask = [9, 8, 7, 6];
            frame.extend(mask);
            frame.extend(text.iter().zip(mask.iter().cycle()).map(|(byte, mask)| byte ^ mask));
            self.0.write_all(&frame).unwrap();
        }

        /// The next message: its channel and bytes. Pings before it are answered, as a browser does.
        pub(crate) fn message(&mut self) -> (u32, Vec<u8>) {
            loop {
                let mut head = [0; 2];
                self.0.read_exact(&mut head).unwrap();
                let len = match head[1] {
                    126 => { let mut n = [0; 2]; self.0.read_exact(&mut n).unwrap(); u16::from_be_bytes(n).into() }
                    127 => { let mut n = [0; 8]; self.0.read_exact(&mut n).unwrap(); u64::from_be_bytes(n) as usize }
                    n => n.into(),
                };
                let mut bytes = vec![0; len];
                self.0.read_exact(&mut bytes).unwrap();
                match head[0] {
                    0x82 => return (bytes.remove(0).into(), bytes),
                    0x89 => self.frame(0x8a, &bytes),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn serve_viewers(attach: impl Fn() -> Option<Viewer> + Send + Sync + 'static) -> WebServer {
        let dir = std::env::temp_dir().join(format!("makepad-dso-web-test-{}", std::process::id()));
        let driver = Arc::new(NoCompiler { workspace: None, mode: "", why: "" });
        let builder = BundleBuilder::new(&SPEC, dir.clone(), Arc::new(|_| {}), driver, false);
        let host = BundleHost::new("DSO", BundleStore::with_dirs(&SPEC, vec![dir]), builder);
        WebServer::start(host, Arc::new(Browsers(Box::new(attach))), "dso", 0).unwrap()
    }

    #[test]
    fn the_port_comes_from_the_option_before_the_environment() {
        let port = |args: &str, env: Option<&str>| super::port(args.split_whitespace().map(str::to_owned), env.map(str::to_owned), WEB_PORT);
        assert_eq!([port("", None), port("--web-port 0", Some("81")), port("--web-port=9000", None), port("--connect x", Some("81"))],
            [Ok(WEB_PORT), Ok(0), Ok(9000), Ok(81)]);
        assert_eq!((default_port(true), default_port(false)), (80, 8080));
        assert_eq!(WEB_PORT, default_port(cfg!(makepad_os)));
        assert!(port("--web-port", None).is_err() && port("--web-port=99999", None).is_err());
    }

    /// An instrument has its sources beside it, but serves the bundle it was installed with.
    #[test]
    fn an_instrument_serves_its_bundle_without_looking_at_sources() {
        let dir = std::env::temp_dir().join(format!("makepad-dso-instrument-bundle-{}", std::process::id()));
        let builder = |instrument| super::builder(&SPEC, instrument, dir.clone(), Arc::new(|_| panic!("a build started")));
        let input = PackInput { host_js: b"host".to_vec(), wasm: b"\0asm\x01\0\0\0".to_vec(),
            fonts: vec![("a.ttf".into(), vec![1; 16])], assets: vec![("a.svg".into(), vec![2; 16])], build_id: "installed".into() };
        let mut bundle = pack_mtwb(&SPEC, &input, PackProfile::OnDemand).unwrap();
        bundle.manifest.source_fingerprint = Some("5f".repeat(32));
        write_bundle_atomic(&SPEC, &dir, &bundle).unwrap();
        let instrument = builder(true);
        assert_eq!(instrument.expected_fingerprint(), None);
        let host = BundleHost::new("DSO", BundleStore::with_dirs(&SPEC, vec![dir.clone()]), instrument);
        let status = host.status(false);
        assert!(!status.stale && matches!(status.build, BuildState::Idle));
        assert_eq!(status.bundle.unwrap().manifest.build_id, "installed");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn port_80_is_left_out_of_an_address() {
        let ip = Ipv4Addr::new(192, 0, 2, 7).into();
        assert_eq!((named_url("rigol.local", 80), page_url(ip, 80)), ("http://rigol.local/".into(), "http://192.0.2.7/".into()));
        assert_eq!((named_url("rigol.local", 8080), page_url(ip, 8080)), ("http://rigol.local:8080/".into(), "http://192.0.2.7:8080/".into()));
    }

    /// The longest link there is still fits the code on the network page.
    #[test]
    fn a_link_fits_its_code() {
        let link = format!("{PEER_PAGE}?abcd#{}", "x".repeat(83));
        assert!(makepad_qr::Qr::encode(link.as_bytes()).unwrap().size <= 45);
    }

    #[test]
    fn usable_lan_ipv4_rejects_non_host_addresses() {
        assert_eq!(usable_lan_ipv4(Ipv4Addr::UNSPECIFIED), None);
        assert_eq!(usable_lan_ipv4(Ipv4Addr::LOCALHOST), None);
        assert_eq!(usable_lan_ipv4(Ipv4Addr::BROADCAST), None);
        assert_eq!(usable_lan_ipv4(Ipv4Addr::new(224, 0, 0, 251)), None);
        assert_eq!(usable_lan_ipv4(Ipv4Addr::new(192, 0, 2, 7)), Some(Ipv4Addr::new(192, 0, 2, 7)));
    }
}
