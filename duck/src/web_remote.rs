//! Elvis's remote in a browser: over the local network, or peer to peer after scanning a QR code.
//!
//! The browser runs `makepad-app-duck-remote`, built for the web. One thread, the hub, feeds every
//! browser with how the duck is and what it sees. What a browser asks for comes to the screen's thread
//! through a bounded channel, and is done there as if it were asked for here.
//!
//! DOD budget: with a browser here, 20 texts of about 600 bytes and at most 12 pictures a second, each
//! made once for all browsers. With none the hub sleeps.
use crate::scene::Picture;
use crate::stream::video_router::{FrameSubscription, StampedFrame};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use makepad_duck_remote_proto::{live, About, Command, Map, Reply, Telemetry, DEADMAN_MS, MAPS, SOCKET};
use makepad_lock_free::{triple_buffer, Reader, Writer};
use makepad_wasm_remote::{
    builder::{BuildEvent, BuildState, BundleBuilder, SubprocessDriver, WasmCompileDriver},
    bundle::{locate_workspace_root, BundleSpec, BundleStore, FingerprintInput, LARGE_FONTS, WIDGET_FONTS, WIDGET_ICONS},
    compiler::Compiler,
    host::BundleHost,
    rtc::{LinkState, RtcConfig, RtcHost},
    server::{Scheme, WebServer},
    session::{LinkOut, RemoteApp, Session, LINES, LIVE},
    tls::{Names, SelfSigned},
};
use makepad_widgets::{log, makepad_platform::home::app_state_home, SignalToUI};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Where the remote is served; 0 is not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    /// The page over HTTPS. A browser gives only such a page WebGPU and worker threads, and Safari runs
    /// one from the local network in the clear without compiling its code.
    pub https: u16,
    /// Leads to the HTTPS page. Without one, the page itself.
    pub http: u16,
}

impl Ports {
    pub const USUAL: Self = Self { https: 8448, http: 8088 };

    /// `--remote-port` and `--remote-tls-port`, or `MAKEPAD_DUCK_WEB_PORT` and `MAKEPAD_DUCK_WEB_TLS_PORT`.
    /// Port 0 for the first alone turns both off. And whether any was given, which serves them from the
    /// start: otherwise nothing is served until the operator asks for it.
    pub fn chosen(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<(Self, bool), String> {
        let port = |option: &str, var: &str| {
            let given = option_value(args, option).or_else(|| env(var));
            given.map(|value| value.trim().parse::<u16>().map_err(|_| format!("{option} expects a port number, not {value:?}"))).transpose()
        };
        let (http, https) = (port("--remote-port", "MAKEPAD_DUCK_WEB_PORT")?, port("--remote-tls-port", "MAKEPAD_DUCK_WEB_TLS_PORT")?);
        let ports = Self { https: https.unwrap_or(if http == Some(0) { 0 } else { Self::USUAL.https }), http: http.unwrap_or(Self::USUAL.http) };
        Ok((ports, (http.is_some() || https.is_some()) && ports.is_any()))
    }

    pub fn is_any(self) -> bool { self.https != 0 || self.http != 0 }
}

/// The last value given for an option, as `--name value` or `--name=value`.
fn option_value(args: &[String], name: &str) -> Option<String> {
    let (mut args, mut chosen) = (args.iter(), None);
    while let Some(arg) = args.next() {
        if arg == name {
            chosen = Some(args.next().cloned().unwrap_or_default());
        } else if let Some(value) = arg.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
            chosen = Some(value.into());
        }
    }
    chosen
}

/// The page a scanned link opens. It serves only the static files of `rtc::PEER_PAGE` and the mailbox the
/// two ends find each other by; nothing of the duck passes through it.
const PEER_PAGE: &str = "https://makepad.nl/remote/";
/// How often a browser is told how the duck is.
const TICK: Duration = Duration::from_millis(50);
/// The soonest that one picture follows the other: about 12 a second.
pub const PICTURE_EVERY: Duration = Duration::from_millis(80);
/// A picture is no larger than this.
const VIEW: [usize; 2] = [640, 480];
const QUALITY: u8 = 62;

/// The remote as every page can open it, on one thread.
static SPEC: BundleSpec = spec("duck-remote");
/// The same with worker threads, for the pages where a browser allows them.
static THREADS: BundleSpec = spec("duck-remote-threads");

const fn spec(stem: &'static str) -> BundleSpec {
    BundleSpec {
        stem, format: "duck-remote-1", package: "makepad-app-duck-remote", wasm_path: "duck_remote.wasm", max_brotli_bytes: 16 << 20,
        fonts: WIDGET_FONTS, forbidden_fonts: LARGE_FONTS, assets: &[WIDGET_ICONS],
        inputs: &[FingerprintInput::Closure { dir: "apps/apps/duck/remote" }],
    }
}

/// The checkout this app was built from. None for a packaged app.
fn workspace() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3)?;
    locate_workspace_root(&SPEC, root, "apps/apps/duck/src/web_remote.rs")
}

fn bundles() -> Arc<BundleHost> {
    let wake: Arc<dyn Fn(BuildEvent) + Send + Sync> = Arc::new(|event| {
        match event {
            BuildEvent::Finished { .. } => log!("duck remote: built"),
            BuildEvent::Failed { local_error, .. } => log!("duck remote: {local_error}"),
            BuildEvent::Progress(_) => {}
        }
        SignalToUI::set_ui_signal();
    });
    let bundle = |spec: &'static BundleSpec| {
        let dir = std::env::temp_dir().join(format!("makepad-{}-wasm", spec.stem));
        let driver: Arc<dyn WasmCompileDriver> = Arc::new(SubprocessDriver { spec, workspace: workspace(), compiler: Ok(Compiler::Relax), single_threaded: spec.stem != THREADS.stem });
        (BundleStore::with_dirs(spec, vec![dir.clone()]), BundleBuilder::new(spec, dir, wake.clone(), driver, true))
    };
    let (store, builder) = bundle(&SPEC);
    BundleHost::with_threads("MicroDuck Remote", store, builder, bundle(&THREADS))
}

/// What a browser asked for, or that it went.
pub enum What { Do(Command), Gone }

pub struct Asked {
    pub viewer: u32,
    pub at: Instant,
    pub what: What,
}

/// What both ends of a browser's link share with the screen's thread.
struct Shared {
    asked: SyncSender<Asked>,
    hub: SyncSender<ToHub>,
    /// An emergency stop that finds no room in the channel still gets through.
    stop: AtomicBool,
    viewers: AtomicUsize,
    numbers: AtomicU32,
}

/// The browsers of both paths.
struct Browsers(Arc<Shared>);

impl RemoteApp for Browsers {
    fn open(&self, out: LinkOut) -> Option<Box<dyn Session>> {
        let viewer = self.0.numbers.fetch_add(1, Ordering::Relaxed);
        self.0.hub.try_send(ToHub::Join(out.clone())).ok()?;
        Some(Box::new(Browser { viewer, out, shared: self.0.clone() }))
    }
}

/// What one browser sends. Dropped when its link ends.
struct Browser { viewer: u32, out: LinkOut, shared: Arc<Shared> }

impl Session for Browser {
    fn message(&mut self, channel: u8, bytes: &[u8]) {
        if channel != LINES { return; }
        match Command::parse(bytes) {
            // Answered here, so that it tells of the link alone.
            Ok(Command::Ping(id)) => _ = self.out.send(LINES, Reply::Pong(id).line().into_bytes()),
            Ok(command) => {
                if command == Command::Estop { self.shared.stop.store(true, Ordering::Release); }
                // Sticks come again at once; whatever else finds a full channel was asked for more often than it can be done.
                let _ = self.shared.asked.try_send(Asked { viewer: self.viewer, at: Instant::now(), what: What::Do(command) });
                SignalToUI::set_ui_signal();
            }
            Err(why) => log!("duck remote: a line was refused: {why:?}"),
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Without room the silence of its sticks tells the same.
        let _ = self.shared.asked.try_send(Asked { viewer: self.viewer, at: Instant::now(), what: What::Gone });
        SignalToUI::set_ui_signal();
    }
}

/// What the screen's thread and new links hand to the hub.
enum ToHub {
    Join(LinkOut),
    /// The pictures of the robot that is linked, or none.
    Watch(Option<FrameSubscription>),
    /// What the simulated duck sees.
    Shot(Picture),
    About(Vec<u8>),
    Map(Vec<u8>),
    Answer(Vec<u8>),
}

/// How the duck is, and the session that a robot's pictures must be of: none for the simulated one.
#[derive(Clone, Default)]
pub struct Told { pub telemetry: Telemetry, pub session: Option<u32> }

struct Viewer { out: LinkOut, seen: u64 }

/// Feeds the browsers.
struct Hub {
    inbox: Receiver<ToHub>,
    told: Reader<Told>,
    shared: Arc<Shared>,
    viewers: Vec<Viewer>,
    frames: Option<FrameSubscription>,
    about: Vec<u8>,
    map: Vec<u8>,
    /// The newest picture, and how many there were.
    picture: Vec<u8>,
    pictures: u64,
    pictured: Instant,
    /// A picture that came too soon after the one before.
    waits: Option<Arc<StampedFrame>>,
    small: Vec<u8>,
}

impl Hub {
    fn run(mut self) {
        loop {
            // With nobody here it waits for somebody.
            let next = Instant::now() + TICK;
            loop {
                let message = if self.viewers.is_empty() { self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected) }
                    else { self.inbox.recv_timeout(next.saturating_duration_since(Instant::now())) };
                match message {
                    Ok(message) => self.take(message),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                if !self.viewers.is_empty() && Instant::now() >= next { break; }
            }
            self.tick(Instant::now());
        }
    }

    fn take(&mut self, message: ToHub) {
        match message {
            ToHub::Join(out) => {
                for (channel, bytes) in [(LINES, &self.about), (MAPS, &self.map)] {
                    if !bytes.is_empty() { out.send(channel, bytes.clone()); }
                }
                self.viewers.push(Viewer { out, seen: 0 });
                self.count();
            }
            ToHub::Watch(frames) => (self.frames, self.waits) = (frames, None),
            ToHub::Shot(Picture { width, height, rgba }) => if self.told.latest().session.is_none() { self.show(&rgba, 4, width, height) },
            ToHub::About(line) => { self.tell(LINES, &line); self.about = line; }
            ToHub::Map(map) => { self.tell(MAPS, &map); self.map = map; }
            ToHub::Answer(line) => self.tell(LINES, &line),
        }
    }

    fn tell(&self, channel: u8, bytes: &[u8]) {
        for viewer in &self.viewers { viewer.out.send(channel, bytes.to_vec()); }
    }

    fn count(&self) {
        if self.shared.viewers.swap(self.viewers.len(), Ordering::AcqRel) != self.viewers.len() { SignalToUI::set_ui_signal(); }
    }

    fn show(&mut self, pixels: &[u8], channels: usize, width: usize, height: usize) {
        if self.viewers.is_empty() { return; }
        if let Some(jpeg) = encode(pixels, channels, width, height, &mut self.small) {
            (self.picture, self.pictures, self.pictured) = (jpeg, self.pictures + 1, Instant::now());
        }
    }

    fn tick(&mut self, now: Instant) {
        self.viewers.retain(|viewer| !viewer.out.is_closed());
        self.count();
        if self.viewers.is_empty() { return; }
        // The screen's thread goes on for them also while its window is hidden.
        SignalToUI::set_ui_signal();
        let session = self.told.latest().session;
        if let Some(frame) = self.frames.as_mut().and_then(FrameSubscription::take) { self.waits = Some(frame); }
        if now.duration_since(self.pictured) >= PICTURE_EVERY {
            if let Some(frame) = self.waits.take().filter(|frame| Some(frame.session) == session) { self.show(&frame.rgb, 3, frame.width, frame.height); }
        }
        let json = self.told.latest().telemetry.json();
        for viewer in &mut self.viewers {
            // A browser that is behind gets the newest once it has caught up, and nothing in between.
            if !viewer.out.wait_sent(Duration::ZERO) { continue; }
            let picture: &[u8] = if viewer.seen < self.pictures { &self.picture } else { &[] };
            viewer.out.latest(LIVE, live(&json, picture));
            viewer.seen = self.pictures;
        }
    }
}

/// Makes a JPEG of RGB or RGBA pixels, smaller by a whole number if they are more than [`VIEW`].
fn encode(pixels: &[u8], channels: usize, width: usize, height: usize, small: &mut Vec<u8>) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || pixels.len() < width * height * channels { return None; }
    let by = width.div_ceil(VIEW[0]).max(height.div_ceil(VIEW[1])).min(width).min(height);
    let (wide, high) = (width / by, height / by);
    small.clear();
    for y in 0..high {
        for x in 0..wide {
            let mut sum = [0u32; 3];
            for row in y * by..(y + 1) * by {
                let from = (row * width + x * by) * channels;
                for pixel in pixels[from..from + by * channels].chunks_exact(channels) {
                    for (sum, value) in sum.iter_mut().zip(pixel) { *sum += u32::from(*value); }
                }
            }
            small.extend(sum.map(|sum| (sum / (by * by) as u32) as u8));
        }
    }
    let mut jpeg = Vec::with_capacity(small.len() / 12);
    let mut encoder = Encoder::new(&mut jpeg, QUALITY);
    encoder.set_sampling_factor(SamplingFactor::F_2_2);
    encoder.encode(small, wide.try_into().ok()?, high.try_into().ok()?, ColorType::Rgb).ok()?;
    Some(jpeg)
}

/// Who drives from a browser, and that they still do.
#[derive(Debug, Default)]
pub struct WebDrive {
    held: Option<Held>,
    /// The duck was told to drive, and not yet to stand still.
    drives: bool,
    /// Whoever held a stick when everything was stopped must let go of it, and when they last had not.
    lets_go: Option<(u32, Instant)>,
}

#[derive(Clone, Copy, Debug)]
struct Held { viewer: u32, shares: [f32; 3], at: Instant, is_new: bool }

const DEADMAN: Duration = Duration::from_millis(DEADMAN_MS);
/// A stick that was silent for so long was let go: a held one tells every 50 ms.
const LET_GO: Duration = Duration::from_millis(300);

impl WebDrive {
    /// Takes what a browser's sticks say. Returns false if somebody else drives.
    pub fn hear(&mut self, viewer: u32, shares: [f32; 3], at: Instant) -> bool {
        let rests = shares == [0.; 3];
        if let Some((of, last)) = self.lets_go {
            if of == viewer && !rests && at.saturating_duration_since(last) < LET_GO {
                self.lets_go = Some((of, at));
                return true;
            }
            if of == viewer { self.lets_go = None; }
        }
        let other = self.held.is_some_and(|held| held.viewer != viewer && at.saturating_duration_since(held.at) < DEADMAN);
        if other { return rests; }
        self.held = (!rests).then_some(Held { viewer, shares, at, is_new: true });
        true
    }

    pub fn leave(&mut self, viewer: u32) {
        self.held.take_if(|held| held.viewer == viewer);
        self.lets_go.take_if(|(of, _)| *of == viewer);
    }

    /// Ends the drive. Returns whether there was one.
    pub fn stop(&mut self) -> bool {
        if let Some(held) = self.held.take() { self.lets_go = Some((held.viewer, held.at)); }
        std::mem::take(&mut self.drives)
    }

    /// What to tell the duck now, and when that was asked for: each word of the sticks once, and zero once
    /// after the last one, also when that was not a word but [`DEADMAN_MS`] of silence.
    pub fn step(&mut self, now: Instant) -> Option<([f32; 3], Instant)> {
        self.held.take_if(|held| now.saturating_duration_since(held.at) >= DEADMAN);
        match &mut self.held {
            Some(held) => {
                self.drives = true;
                std::mem::take(&mut held.is_new).then_some((held.shares, held.at))
            }
            None => std::mem::take(&mut self.drives).then_some(([0.; 3], now)),
        }
    }

    pub fn is_held(&self) -> bool { self.held.is_some() }
}

/// The servers of the local network.
struct Served {
    /// The page itself.
    page: WebServer,
    /// The way there for a browser that asks in the clear.
    _lead: Option<WebServer>,
}

/// The screen's end of it all.
pub struct WebRemote {
    pub ports: Ports,
    shared: Arc<Shared>,
    asked: Receiver<Asked>,
    told: Writer<Told>,
    host: Arc<BundleHost>,
    served: Option<Served>,
    /// The servers that a thread is starting.
    starts: Option<Receiver<Result<Served, String>>>,
    link: Option<RtcHost>,
    /// Why the remote is not served.
    pub trouble: String,
    address: (Option<Instant>, Option<Ipv4Addr>),
}

impl WebRemote {
    /// Starts nothing but a thread that sleeps.
    pub fn new(ports: Ports) -> Result<Self, String> { Self::with_host(ports, bundles()) }

    fn with_host(ports: Ports, host: Arc<BundleHost>) -> Result<Self, String> {
        // A burst of a few browsers while the screen draws one frame.
        let ((asks, asked), (hub, inbox), (told, telling)) = (sync_channel(256), sync_channel(64), triple_buffer(Told::default()));
        let shared = Arc::new(Shared { asked: asks, hub, stop: AtomicBool::new(false), viewers: AtomicUsize::new(0), numbers: AtomicU32::new(1) });
        let hub = Hub {
            inbox, told: telling, shared: shared.clone(), viewers: Vec::new(), frames: None, about: Vec::new(), map: Vec::new(),
            picture: Vec::new(), pictures: 0, pictured: Instant::now(), waits: None, small: Vec::new(),
        };
        thread::Builder::new().name("duck-remote".into()).spawn(move || hub.run()).map_err(|e| e.to_string())?;
        Ok(Self { ports, shared, asked, told, host, served: None, starts: None, link: None, trouble: String::new(), address: (None, None) })
    }

    pub fn viewers(&self) -> usize { self.shared.viewers.load(Ordering::Acquire) }

    /// Whether an emergency stop came. It counts before everything else that was asked for.
    pub fn take_stop(&self) -> bool { self.shared.stop.swap(false, Ordering::AcqRel) }

    /// What came since the last time. After a stop, only what came after it.
    pub fn take_asked(&self, stopped: bool, out: &mut Vec<Asked>) {
        out.extend(self.asked.try_iter());
        if stopped {
            let after = out.iter().rposition(|asked| matches!(asked.what, What::Do(Command::Estop)));
            // One that found no room came after all of these.
            out.drain(..after.map_or(out.len(), |at| at + 1));
        }
    }

    pub fn tell(&mut self, told: Told) { self.told.publish(told); }

    /// Returns false if the hub is too busy: ask again.
    fn hand(&self, message: ToHub) -> bool { self.shared.hub.try_send(message).is_ok() }

    pub fn watch(&self, frames: Option<FrameSubscription>) -> bool { self.hand(ToHub::Watch(frames)) }

    pub fn show(&self, picture: Picture) { self.hand(ToHub::Shot(picture)); }

    pub fn tell_about(&self, about: &About) -> bool { self.hand(ToHub::About(Reply::About(about.clone()).line().into_bytes())) }

    pub fn tell_map(&self, map: &Map) -> bool { self.hand(ToHub::Map(map.bytes())) }

    pub fn answer(&self, text: &str) -> bool { self.hand(ToHub::Answer(Reply::Answer(text.into()).line().into_bytes())) }

    fn browsers(&self) -> Arc<Browsers> { Arc::new(Browsers(self.shared.clone())) }

    /// Serves the remote on the local network. Returns at once: making the page's key takes a moment.
    pub fn serve(&mut self) {
        if self.is_served() || !self.ports.is_any() { return; }
        self.trouble.clear();
        let (ports, host, app) = (self.ports, self.host.clone(), self.browsers());
        let (done, starts) = sync_channel(1);
        let started = thread::Builder::new().name("duck-remote-start".into()).spawn(move || {
            let served = listen(ports, host, app, &app_state_home().join("duck/web-tls"));
            let _ = done.send(served);
            SignalToUI::set_ui_signal();
        });
        match started {
            Ok(_) => self.starts = Some(starts),
            Err(e) => self.trouble = e.to_string(),
        }
    }

    /// Ends the local pages, and the browsers that are there.
    pub fn stop_serving(&mut self) {
        let ended = (self.served.take(), self.starts.take());
        // A server waits for its threads, and the screen for nothing.
        let _ = thread::Builder::new().name("duck-remote-end".into()).spawn(move || drop(ended));
    }

    /// It is served, or about to be.
    pub fn is_served(&self) -> bool { self.served.is_some() || self.starts.is_some() }

    /// Takes over the servers once they run.
    pub fn poll(&mut self) {
        let Some(starts) = &self.starts else { return };
        match starts.try_recv() {
            Ok(Ok(served)) => self.served = Some(served),
            Ok(Err(why)) => self.trouble = why,
            Err(TryRecvError::Disconnected) => self.trouble = "The server did not start.".into(),
            Err(TryRecvError::Empty) => return,
        }
        self.starts = None;
    }

    /// The page's address, while it is served and this computer is on a network.
    pub fn address(&mut self) -> Option<String> {
        let ip = self.lan_address();
        let page = &self.served.as_ref()?.page;
        Some(page.scheme().origin(&ip?.to_string(), page.port()) + "/")
    }

    /// This computer's own address on its network, looked up again every few seconds.
    fn lan_address(&mut self) -> Option<Ipv4Addr> {
        if self.address.0.is_none_or(|at| at.elapsed() > Duration::from_secs(5)) { self.address = (Some(Instant::now()), lan_address()); }
        self.address.1
    }

    /// Makes a link for one browser anywhere. The one before ends, with its browser.
    pub fn new_link(&mut self) -> Result<(), String> {
        let ip = self.lan_address();
        if self.link.is_none() {
            let changed = Box::new(SignalToUI::set_ui_signal);
            self.link = Some(RtcHost::start(self.host.clone(), self.browsers(), RtcConfig::new(PEER_PAGE), changed).map_err(|e| e.to_string())?);
        }
        if let Some(link) = &self.link { link.new_link(ip); }
        Ok(())
    }

    pub fn end_link(&self) {
        if let Some(link) = &self.link { link.end_link(); }
    }

    /// None before the first link was made.
    pub fn link(&self) -> Option<LinkState> { self.link.as_ref().map(RtcHost::state) }

    /// How the page for the browsers is coming along. It starts no build: the first browser does.
    pub fn bundle(&self) -> String {
        let status = self.host.peek();
        match status.build {
            BuildState::Building(progress) => format!("Building Wasm… {}%", progress.percent),
            BuildState::Failed { .. } => "Build failed, see the log".into(),
            _ if status.bundle.is_some() => "Ready".into(),
            _ => "Built when first opened".into(),
        }
    }
}

fn listen(ports: Ports, host: Arc<BundleHost>, app: Arc<Browsers>, keys: &Path) -> Result<Served, String> {
    let at = |port: u16| move |e: std::io::Error| format!("Port {port}: {e}");
    if ports.https == 0 {
        return Ok(Served { page: WebServer::start(host, app, SOCKET, ports.http).map_err(at(ports.http))?, _lead: None });
    }
    let names = || Names { dns: own_name().into_iter().collect(), ips: lan_address().into_iter().collect() };
    let identity = SelfSigned::open(keys, "MicroDuck Remote", names).map_err(|e| format!("The page's key: {e}"))?;
    let page = WebServer::start_https(host, app, SOCKET, ports.https, Arc::new(identity)).map_err(at(ports.https))?;
    debug_assert_eq!(page.scheme(), Scheme::Https);
    let lead = if ports.http == 0 { None } else { Some(page.redirect(ports.http).map_err(at(ports.http))?) };
    Ok(Served { page, _lead: lead })
}

/// The mDNS name of this computer.
fn own_name() -> Option<String> {
    let host = std::env::var("COMPUTERNAME").ok()
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| Some(String::from_utf8_lossy(&std::process::Command::new("hostname").output().ok()?.stdout).into_owned()))?;
    local_name(&host)
}

fn local_name(host: &str) -> Option<String> {
    let label = host.trim().split('.').next()?.to_ascii_lowercase();
    let named = !label.is_empty() && label.len() < 64 && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    named.then(|| format!("{label}.local"))
}

fn lan_address() -> Option<Ipv4Addr> {
    let interfaces = makepad_core_util::netif::interfaces();
    let own = |usable: fn(&Ipv4Addr) -> bool| interfaces.iter().map(|interface| interface.addr).find(usable);
    own(Ipv4Addr::is_private).or_else(|| own(|ip| !ip.is_link_local() && !ip.is_loopback()))
}

#[cfg(test)]
mod tests;
