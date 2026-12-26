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
    server::{Scheme, WebServer},
    session::{LinkOut, RemoteApp, Session, LINES, LIVE},
    tls::{Names, SelfSigned},
};
use makepad_widgets::{log, makepad_platform::home::app_state_home, SignalToUI};
use std::{io, net::Ipv4Addr, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}, thread, time::Duration};

/// Where the panel is served; 0 is not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ports {
    /// The page over HTTPS. A browser gives only such a page WebGPU and worker threads, and
    /// Safari runs one from the local network in the clear without compiling its code.
    pub(crate) https: u16,
    /// Leads to the HTTPS page. Without one, the page itself.
    pub(crate) http: u16,
}

impl Ports {
    pub(crate) const NONE: Self = Self { https: 0, http: 0 };

    /// The instrument serves where a browser looks without being told. A desktop leaves the
    /// ports under 1024, which need root on some systems, alone.
    pub(crate) const fn usual(instrument: bool) -> Self {
        if instrument { Self { https: 443, http: 80 } } else { Self { https: 8443, http: 8080 } }
    }

    /// `--web-port` and `--web-tls-port`, or `MAKEPAD_DSO_WEB_PORT` and `MAKEPAD_DSO_WEB_TLS_PORT`,
    /// else those of `usual`. Port 0 for the first alone turns both off, as it always has.
    pub(crate) fn chosen(args: &[String], env: impl Fn(&str) -> Option<String>, usual: Self) -> Result<Self, String> {
        let port = |option: &str, var: &str| option_value(args, option).or_else(|| env(var))
            .map(|value| value.trim().parse().map_err(|_| format!("{option} expects a port number, not {value:?}"))).transpose();
        let http = port("--web-port", "MAKEPAD_DSO_WEB_PORT")?;
        let https = port("--web-tls-port", "MAKEPAD_DSO_WEB_TLS_PORT")?;
        Ok(Self { https: https.unwrap_or(if http == Some(0) { 0 } else { usual.https }), http: http.unwrap_or(usual.http) })
    }
}

/// The last value given for an option, as `--name value` or `--name=value`.
fn option_value(args: &[String], name: &str) -> Option<String> {
    let (mut args, mut chosen) = (args.iter(), None);
    while let Some(arg) = args.next() {
        if arg == name { chosen = Some(args.next().cloned().unwrap_or_default()); }
        else if let Some(value) = arg.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) { chosen = Some(value.into()); }
    }
    chosen
}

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

/// The key and certificate of the HTTPS page, made by this machine for itself.
fn identity() -> io::Result<SelfSigned> {
    let home = if cfg!(makepad_os) { PathBuf::from("/home/.makepad") } else { app_state_home() };
    SelfSigned::open(&home.join("dso/web-tls"), "Makepad DSO", || Names { dns: own_names(), ips: lan_address().into_iter().collect() })
}

/// The names this machine has on its network.
#[cfg(makepad_os)]
fn own_names() -> Vec<String> { vec![crate::lan_api::WEB_NAME.into()] }

#[cfg(not(makepad_os))]
fn own_names() -> Vec<String> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| {
        let name = std::env::var("COMPUTERNAME").ok()
            // Not every Linux has the command.
            .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
            .or_else(|| Some(String::from_utf8_lossy(&std::process::Command::new("hostname").output().ok()?.stdout).into_owned()))?;
        local_name(&name)
    }).iter().cloned().collect()
}

/// The mDNS name of a machine called `host`.
#[cfg(any(not(makepad_os), test))]
fn local_name(host: &str) -> Option<String> {
    let label = host.trim().split('.').next()?.to_ascii_lowercase();
    let named = !label.is_empty() && label.len() < 64 && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    named.then(|| format!("{label}.local"))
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

/// The servers of the local network.
#[derive(Default)]
struct Served {
    /// The page itself.
    page: Option<WebServer>,
    /// The way there for a browser that asks in the clear.
    lead: Option<WebServer>,
}

impl Served {
    /// The port of plain HTTP, whatever it answers there.
    fn http(&self) -> Option<u16> {
        self.lead.iter().chain(&self.page).find(|server| server.scheme() == Scheme::Http).map(WebServer::port)
    }
}

pub(crate) struct Remote {
    host: Arc<BundleHost>,
    served: Mutex<Served>,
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
        Remote { host, served: Mutex::default(), link: Mutex::new(None) }
    })
}

/// The port a browser finds the panel at by plain HTTP. None while there is none.
pub(crate) fn http_port() -> Option<u16> { REMOTE.get()?.served.lock().unwrap().http() }

/// Serves the panel on the local network. Returns at once.
pub(crate) fn serve(ports: Ports) {
    if ports == Ports::NONE { return; }
    let started = thread::Builder::new().name("dso-web-start".into()).spawn(move || {
        let mut reported = None;
        loop {
            match remote().listen(ports) {
                Ok(()) => return,
                // Early in an instrument's boot its network can still refuse the ports.
                Err((port, error)) => if reported != Some(error.kind()) {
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
    let ended = (std::mem::take(&mut *remote.served.lock().unwrap()), remote.link.lock().unwrap().take());
    drop(ended);
}

impl Remote {
    /// Opens what is not open yet of `ports`. An error comes with the port it is about.
    fn listen(&self, ports: Ports) -> Result<(), (u16, io::Error)> {
        let page = self.served.lock().unwrap().page.is_some();
        if !page {
            let (host, app) = (self.host.clone(), browsers());
            let port = if ports.https == 0 { ports.http } else { ports.https };
            let server = if ports.https == 0 { WebServer::start(host, app, "dso", port) }
                else { identity().and_then(|identity| WebServer::start_https(host, app, "dso", port, Arc::new(identity))) };
            self.served.lock().unwrap().page = Some(server.map_err(|error| (port, error))?);
            log!("DSO web panel: {}", self.address(lan_address()).unwrap_or_else(|| format!("port {port}")));
            SignalToUI::set_ui_signal();
        }
        let mut served = self.served.lock().unwrap();
        if ports.https != 0 && ports.http != 0 && served.lead.is_none() {
            let Some(page) = &served.page else { return Ok(()) };
            served.lead = Some(page.redirect(ports.http).map_err(|error| (ports.http, error))?);
            SignalToUI::set_ui_signal();
        }
        Ok(())
    }

    /// The page's address at `host`, a name or an IP address. None while it is not served.
    pub(crate) fn address_at(&self, host: &str) -> Option<String> {
        let served = self.served.lock().unwrap();
        let page = served.page.as_ref()?;
        Some(page.scheme().origin(host, page.port()) + "/")
    }

    /// The local address of the panel's page. None while it is not served.
    pub(crate) fn address(&self, ip: Option<Ipv4Addr>) -> Option<String> { self.address_at(&ip?.to_string()) }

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
    fn the_ports_come_from_the_options_before_the_environment() {
        let ports = |args: &str, http: Option<&str>, https: Option<&str>, usual| {
            let args: Vec<String> = args.split_whitespace().map(str::to_owned).collect();
            let env = |name: &str| match name { "MAKEPAD_DSO_WEB_PORT" => http, "MAKEPAD_DSO_WEB_TLS_PORT" => https, _ => None }.map(str::to_owned);
            Ports::chosen(&args, env, usual).map(|ports| (ports.https, ports.http))
        };
        let usual = Ports::usual(false);
        for (args, http, https, expected) in [
            ("", None, None, (8443, 8080)),
            ("--web-port=9000", None, Some("9443"), (9443, 9000)),
            ("--web-tls-port 0", None, Some("9443"), (0, 8080)),
            ("--connect x", Some("81"), None, (8443, 81)),
            ("--web-port 0", Some("81"), None, (0, 0)),
            ("--web-port 0 --web-tls-port=9443", None, None, (9443, 0)),
        ] {
            assert_eq!(ports(args, http, https, usual), Ok(expected), "{args}");
        }
        // One that runs beside the instrument's own serves only where it is told.
        assert_eq!((ports("", None, None, Ports::NONE), ports("--web-port 9000", None, None, Ports::NONE)), (Ok((0, 0)), Ok((0, 9000))));
        assert_eq!(Ports::usual(true), Ports { https: 443, http: 80 });
        for wrong in ["--web-port", "--web-port=99999", "--web-tls-port x"] { assert!(ports(wrong, None, None, usual).is_err(), "{wrong}"); }
    }

    #[test]
    fn a_host_name_is_known_by_its_first_label() {
        assert_eq!(local_name("Scope-Desk.example.org\n").as_deref(), Some("scope-desk.local"));
        assert_eq!([local_name(""), local_name("two words"), local_name("a;b")], [None, None, None]);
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

    /// The page is served over HTTPS beside the way there, or in the clear alone.
    #[test]
    fn an_address_says_how_the_page_is_served() {
        let dir = std::env::temp_dir().join(format!("makepad-dso-web-address-{}", std::process::id()));
        let identity = SelfSigned::open(&dir, "DSO", Names::default).unwrap();
        let driver = Arc::new(NoCompiler { workspace: None, mode: "", why: "" });
        let builder = BundleBuilder::new(&SPEC, dir.clone(), Arc::new(|_| {}), driver, false);
        let host = BundleHost::new("DSO", BundleStore::with_dirs(&SPEC, vec![dir.clone()]), builder);
        let app = || Arc::new(Browsers(Box::new(|| None)));
        let remote = Remote { host: host.clone(), served: Mutex::default(), link: Mutex::new(None) };
        assert_eq!((remote.address_at("rigol.local"), remote.served.lock().unwrap().http()), (None, None));
        let page = WebServer::start_https(host.clone(), app(), "dso", 0, Arc::new(identity)).unwrap();
        let (port, lead) = (page.port(), page.redirect(0).unwrap());
        let http = lead.port();
        *remote.served.lock().unwrap() = Served { page: Some(page), lead: Some(lead) };
        assert_eq!(remote.address(Some(Ipv4Addr::new(192, 0, 2, 7))), Some(format!("https://192.0.2.7:{port}/")));
        assert_eq!(remote.served.lock().unwrap().http(), Some(http));
        let page = WebServer::start(host, app(), "dso", 0).unwrap();
        let port = page.port();
        *remote.served.lock().unwrap() = Served { page: Some(page), lead: None };
        assert_eq!(remote.address_at("rigol.local"), Some(format!("http://rigol.local:{port}/")));
        assert_eq!(remote.served.lock().unwrap().http(), Some(port));
        drop(remote);
        std::fs::remove_dir_all(dir).unwrap();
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
