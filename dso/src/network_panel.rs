//! System settings. A peer may read a public status record and open this page.
//! Only a local touchscreen tap on a reviewed change can submit host policy,
//! and only such a tap can admit a paired computer.
use crate::{
    api_pair,
    fixture_drive::Route,
    lan_api::{self, Pairing, QrState},
    network_admin::{self as admin, Policy, Status, UsbKey},
    qr_widget::DsoQrView,
    *,
};
use makepad_widgets::{
    makepad_platform::thread::{Class, TaskHandle, TaskPool},
    makepad_script::*,
};
use std::{fmt::Write as _, net::Ipv4Addr};

const TAP_WINDOW: Duration = Duration::from_secs(4);
const LOCAL_POLL: Duration = Duration::from_secs(4);
const REMOTE_POLL: Duration = Duration::from_secs(15);
/// Allow stays off this long after a request appears, so a tap meant for
/// whatever it covered cannot answer it.
const ARM_DELAY: Duration = Duration::from_millis(700);
/// Device rows on screen at once; the rest are a page away.
const ROWS: usize = 4;

#[derive(Clone, PartialEq, Eq)]
enum Change {
    Ssh(Policy),
    Lan(Vec<String>),
    Key(String, String),
}
impl Change {
    fn describe(&self) -> String {
        match self{
            Self::Ssh(p)=>format!("SSH {} · password login {}. Applying can interrupt an SSH session.",on(p.ssh),on(p.password_auth)),
            Self::Lan(v)=>format!("Use {} on the next instrument boot. Clients outside the saved networks may lose access.",prefixes(v)),
            Self::Key(name,fp)=>format!("Trust USB key {name} for root SSH login?\n{fp}"),
        }
    }
    fn apply(self, revision: u64) -> Result<Status, String> {
        match self {
            Self::Ssh(p) => admin::apply_local(&p, revision),
            Self::Lan(v) => admin::stage_ipv4(&v, revision),
            Self::Key(_, fp) => admin::enroll_usb(&fp, revision),
        }
    }
}
fn on(v: bool) -> &'static str {
    if v {
        "on"
    } else {
        "off"
    }
}
fn prefixes(v: &[String]) -> String {
    if v.is_empty() {
        "no IPv4 prefixes".into()
    } else {
        v.join(", ")
    }
}
fn canonical_cidr(text: &str) -> Result<String, String> {
    let (ip, bits) = text
        .trim()
        .split_once('/')
        .ok_or("Enter an IPv4 address with a prefix, such as 192.0.2.0/24")?;
    let ip = ip
        .parse::<Ipv4Addr>()
        .map_err(|_| "Enter four IPv4 octets, each 0–255")?;
    let bits = bits
        .parse::<u32>()
        .ok()
        .filter(|b| *b <= 32)
        .ok_or("Prefix length must be 0–32")?;
    if bits == 0 {
        return Err("Choose a specific trusted network instead of /0".into());
    }
    let network = u32::from(ip) & (u32::MAX << (32 - bits));
    if network != u32::from(ip) {
        return Err(format!(
            "Use the network address {}/{bits}",
            Ipv4Addr::from(network)
        ));
    }
    Ok(format!("{ip}/{bits}"))
}

#[derive(Clone)]
struct Review {
    change: Change,
    revision: u64,
}
#[derive(Default)]
struct Draft {
    touch: Option<Contact>,
    ticket: Option<(Instant, Vec2d)>,
    api_pair: Option<String>,
    ssh: Option<(bool, bool)>,
    lan: Option<Vec<String>>,
    index: usize,
    entry: String,
    keys: Vec<UsbKey>,
    key: usize,
    review: Option<Review>,
    hold: Option<Contact>,
    /// The pairing request on screen, and since when.
    request: Option<(String, Instant)>,
    client_page: usize,
    /// The device of each visible row; empty stands for the manual key.
    rows: Vec<String>,
}
#[derive(Clone, Copy)]
struct Contact {
    uid: u64,
    down: Instant,
    seq: u64,
    start: Vec2d,
}
impl Contact {
    fn release(self, uid: u64, now: Instant, seq: u64, pos: Vec2d) -> bool {
        uid == self.uid
            && seq > self.seq
            && now.saturating_duration_since(self.down) <= TAP_WINDOW
            && (pos - self.start).length() <= 14.
    }
}
enum Done {
    Read(Status),
    Applied(Status),
    Keys(Vec<UsbKey>),
    Api(Option<String>),
    Revoked,
}
#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    target: String,
    local: bool,
    data: Option<Status>,
    last_ok: Option<Instant>,
    next: Option<Instant>,
    task: Option<(String, bool, TaskHandle<Result<Done, String>>)>,
    draft: Draft,
    error: String,
    notice: String,
    /// Revocations run beside the host status reads.
    pairing_task: Option<TaskHandle<Result<Done, String>>>,
    /// The last pairing request this page was opened for.
    announced: Option<String>,
    /// A pairing card has the whole settings sheet.
    pub(super) staged: bool,
}
impl Panel {
    pub(super) fn visibility(&mut self, open: bool) {
        if open != self.open {
            // A one-time code must not stay valid off screen.
            if !open {
                lan_api::hub().hide_qr();
            }
            self.open = open;
            self.draft = Default::default();
            self.notice.clear();
            self.next = None;
        }
    }
    pub(super) fn verified_ipv4(&self) -> Option<Ipv4Addr> {
        if !self.open
            || !self.error.is_empty()
            || self
                .last_ok
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
        {
            return None;
        }
        self.data.as_ref()?.addresses.iter().find_map(|a| {
            a.split('/')
                .next()?
                .parse::<Ipv4Addr>()
                .ok()
                .filter(|a| !a.is_loopback())
        })
    }
    pub(super) fn layout_changed(&mut self) {
        self.draft = Default::default();
        self.staged = false;
    }
    fn route(s: &Instrument) -> (String, Option<Route>, bool) {
        let Some(c) = &s.capture else {
            return (String::new(), None, false);
        };
        let route = c.fixture_route();
        let local = c.is_on_scope();
        let id = match &route {
            Some(Route::Local(addr, serial)) => format!("{addr} {serial}"),
            Some(Route::Socket(path)) => format!("forward:{}", path.display()),
            #[cfg(target_os = "macos")]
            Some(Route::Ssh(ip, serial)) => format!("{ip} {serial}"),
            None => String::new(),
        };
        (id, route, local)
    }
    fn select_target(&mut self, key: String, local: bool) {
        if self.target != key || self.local != local {
            self.target = key;
            self.local = local;
            self.data = None;
            self.last_ok = None;
            self.next = None;
            self.error.clear();
            self.notice.clear();
            self.draft = Default::default();
        }
    }
    fn start(
        &mut self,
        pool: &TaskPool,
        interactive: bool,
        work: impl FnOnce() -> Result<Done, String> + Send + 'static,
    ) -> Result<(), String> {
        if self.task.is_some() {
            return Err("A network request is in progress".into());
        }
        self.task = Some((
            self.target.clone(),
            interactive,
            pool.submit(Class::Background, work)
                .map_err(|e| e.to_string())?,
        ));
        Ok(())
    }
    fn read(&mut self, pool: &TaskPool, route: Option<Route>) {
        if self.task.is_some() || self.next.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.next = Some(Instant::now() + if self.local { LOCAL_POLL } else { REMOTE_POLL });
        let Some(route) = route else {
            return;
        };
        let local = self.local;
        if let Err(e) = self.start(pool, false, move || {
            if local {
                return admin::read().map(Done::Read);
            }
            let wire = crate::fixture_drive::remote_network_status(&route)?;
            decode_remote(&wire).map(Done::Read)
        }) {
            self.error = e;
        }
    }
    fn poll(&mut self) -> bool {
        let Some((key, interactive, finished)) = self
            .task
            .as_mut()
            .and_then(|(key, interactive, t)| t.try_take().map(|v| (key.clone(), *interactive, v)))
        else {
            return false;
        };
        self.task = None;
        if key != self.target {
            return false;
        }
        match finished.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(Done::Api(code)) => {
                if self.open {
                    self.draft.api_pair = code;
                    self.notice.clear();
                }
            }
            Ok(Done::Revoked) => {
                self.draft.api_pair = None;
                self.notice.clear();
            }
            Ok(Done::Keys(keys)) => {
                self.draft.keys = keys;
                self.draft.key = 0;
                self.notice = if self.draft.keys.is_empty() {
                    "No Ed25519 .pub key found in USB OOS/".into()
                } else {
                    "Select a key and review its fingerprint".into()
                };
            }
            Ok(Done::Applied(s)) => {
                self.install(s);
                self.draft = Default::default();
                self.notice = "Saved · showing confirmed host settings".into();
            }
            Ok(Done::Read(s)) => self.install(s),
            Err(e) if interactive => {
                self.notice = e;
                self.next = None;
                self.draft.review = None;
                self.draft.hold = None;
            }
            Err(e) => {
                self.error = e;
                self.draft.review = None;
                self.draft.hold = None;
                if self.error == "pending" {
                    self.next = Some(Instant::now() + Duration::from_secs(2));
                }
            }
        }
        true
    }
    fn poll_pairing(&mut self) -> bool {
        let Some(finished) = self.pairing_task.as_mut().and_then(|t| t.try_take()) else {
            return false;
        };
        self.pairing_task = None;
        match finished.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(_) => self.draft.api_pair = None,
            Err(e) => self.notice = e,
        }
        true
    }
    /// Removes one device's access, the manual key (`Some("")`), or all access.
    fn revoke(&mut self, pool: &TaskPool, id: Option<String>) {
        if self.pairing_task.is_some() {
            return;
        }
        let task = pool.submit(Class::Background, move || {
            let dir = api_pair::directory();
            let result = match id.as_deref() {
                None => api_pair::revoke_all(&dir),
                Some("") => api_pair::revoke(&dir),
                Some(id) => api_pair::revoke_client(&dir, id),
            };
            lan_api::hub().refresh(&dir);
            result.map(|()| Done::Revoked).map_err(|e| e.to_string())
        });
        match task {
            Ok(task) => self.pairing_task = Some(task),
            Err(e) => self.notice = e.to_string(),
        }
    }
    fn install(&mut self, s: Status) {
        if self
            .data
            .as_ref()
            .is_some_and(|old| old.revision != s.revision)
        {
            if self.draft.review.is_some() || self.draft.lan.is_some() || self.draft.ssh.is_some() {
                self.notice = "Host policy changed. Review the updated settings.".into();
            }
            self.draft = Default::default();
        }
        self.error.clear();
        self.last_ok = Some(Instant::now());
        self.data = Some(s);
    }
    fn writable(&self) -> bool {
        self.open
            && self.local
            && self.data.is_some()
            && self.error.is_empty()
            && self
                .last_ok
                .is_some_and(|t| t.elapsed() < Duration::from_secs(20))
    }
    fn review(&mut self, change: Change) {
        if self.writable() {
            self.draft.review = Some(Review {
                change,
                revision: self.data.as_ref().unwrap().revision,
            });
            self.draft.hold = None;
            self.notice.clear();
        }
    }
    fn submit(&mut self, pool: &TaskPool) -> Result<(), String> {
        if !self.writable() {
            return Err("Refresh on the instrument before confirming".into());
        }
        if self.task.is_some() {
            return Err("Network request in progress. Tap to confirm when it completes.".into());
        }
        let r = self
            .draft
            .review
            .take()
            .ok_or("Review a change before confirming")?;
        if self.data.as_ref().map(|s| s.revision) != Some(r.revision) {
            return Err("Host settings changed. Review again.".into());
        }
        self.start(pool, true, move || {
            r.change.apply(r.revision).map(Done::Applied)
        })?;
        self.notice = "Applying reviewed change…".into();
        Ok(())
    }
}
fn encode_remote(s: &Status) -> String {
    let text = admin::status_wire(s);
    if text.len() > admin::LIMIT {
        return "unavailable".into();
    }
    let mut result = String::with_capacity(4 + text.len() * 2);
    result.push_str("NET1");
    for b in text.as_bytes() {
        write!(&mut result, "{b:02x}").unwrap();
    }
    result
}
fn decode_remote(wire: &str) -> Result<Status, String> {
    if wire == "pending" {
        return Err("pending".into());
    }
    let raw = wire
        .strip_prefix("NET1")
        .ok_or("Host network details unavailable")?;
    if raw.len() > 2 * admin::LIMIT || raw.len() % 2 != 0 {
        return Err("Invalid network status length".into());
    }
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for b in raw.as_bytes().chunks_exact(2) {
        let hex = std::str::from_utf8(b).map_err(|_| "Invalid network status")?;
        bytes.push(u8::from_str_radix(hex, 16).map_err(|_| "Invalid network status")?);
    }
    admin::parse_status_wire(std::str::from_utf8(&bytes).map_err(|_| "Invalid network status")?)
}
impl Instrument {
    fn network_menu(&mut self, open: bool) {
        if open {
            if self.network.open {
                return;
            }
            self.set_focus(false);
            self.set_trigger_menu(false);
        }
        self.network.visibility(open);
        self.dirty = true;
    }
}
fn local_sequence(cx: &Cx) -> Option<u64> {
    if cx.injected_by().is_some() {
        return None;
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        use makepad_widgets::makepad_platform::makepad_hal::{
            self as hal,
            user_input::{last, Origin, What},
        };
        let input = last()?;
        return (input.origin == Origin::Device
            && input.what == What::Pointer
            && hal::clock_ns().saturating_sub(input.at_ns) < 500_000_000)
            .then_some(input.seq);
    }
    #[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
    None
}
impl App {
    /// A new pairing request brings its page up, unless that would take over a
    /// workspace that is driving hardware. The request and the QR code then take
    /// the whole sheet, so both fit the compact display.
    fn stage_pairing(&self, cx: &mut Cx) {
        // Runs every frame: ask for no more than the stage.
        let (request, qr) = lan_api::hub().stage(api_pair::now_unix());
        let s = cx.get_global::<Instrument>();
        let busy = s.touch_locked || s.usb_gadget.open || s.audio.open || s.fixture.open;
        if let Some(id) = &request {
            if !busy && s.network.announced.as_ref() != Some(id) {
                s.network.announced = Some(id.clone());
                s.network.draft.review = None;
                s.network.draft.hold = None;
                s.network_menu(true);
                s.dirty = true;
            }
        }
        let staged = s.network.open && s.network.local && (request.is_some() || qr);
        if s.network.staged == staged {
            return;
        }
        s.network.staged = staged;
        s.dirty = true;
        // A custom panel without the stage keeps its settings on screen.
        let stage = self.panel.widget(cx, ids!(pair_stage));
        if !stage.is_empty() {
            stage.set_visible(cx, staged);
            self.panel.widget(cx, ids!(settings_contents)).set_visible(cx, !staged);
        }
    }
    pub(super) fn tick_network(&self, cx: &mut Cx) {
        self.stage_pairing(cx);
        let active = {
            let n = &cx.get_global::<Instrument>().network;
            n.open || n.task.is_some() || n.pairing_task.is_some()
        };
        if !active {
            return;
        }
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        let (key, route, local) = Panel::route(s);
        let p = &mut s.network;
        p.select_target(key, local);
        s.dirty |= p.poll();
        s.dirty |= p.poll_pairing();
        let reviewing = p.draft.review.is_some()
            && p.last_ok
                .is_some_and(|t| t.elapsed() < Duration::from_secs(12));
        if p.open && p.draft.hold.is_none() && !reviewing {
            p.read(&pool, route);
        }
    }
    fn accepts_network_tap(&self, cx: &mut Cx, id: &[LiveId]) -> bool {
        let rect = self.panel.button(cx, id).area().clipped_rect(cx);
        cx.get_global::<Instrument>()
            .network
            .draft
            .ticket
            .take()
            .is_some_and(|(time, pos)| {
                time.elapsed() <= Duration::from_millis(400)
                    && rect.size.x > 0.
                    && rect.size.y > 0.
                    && rect.contains(pos)
            })
    }
    pub(super) fn network_touch(&self, cx: &mut Cx, event: &Event) -> bool {
        let s = cx.get_global::<Instrument>();
        let p = &mut s.network;
        if !p.open {
            return false;
        }
        if matches!(event, Event::WindowLostFocus(_)) {
            p.draft.hold = None;
            p.draft.touch = None;
            p.draft.ticket = None;
            return false;
        }
        let Event::TouchUpdate(touch) = event else {
            return false;
        };
        let claimed = p.draft.hold.is_some();
        let writable = p.writable();
        let authorized =
            !s.focus && !s.touch_locked && s.capture.as_ref().is_some_and(Capture::is_on_scope);
        let reviewing = p.draft.review.is_some();
        let confirm = self
            .panel
            .button(cx, ids!(network_confirm))
            .area()
            .clipped_rect(cx);
        let seq = local_sequence(cx);
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        let p = &mut s.network;
        if !authorized || touch.touches.len() != 1 {
            p.draft.hold = None;
            p.draft.touch = None;
            p.draft.ticket = None;
            return claimed;
        }
        let point = &touch.touches[0];
        let now = Instant::now();
        let inside = confirm.size.x >= 44. && confirm.size.y >= 42. && confirm.contains(point.abs);
        match point.state {
            TouchState::Start => {
                p.draft.ticket = None;
                let contact = seq.map(|seq| Contact {
                    uid: point.uid,
                    down: now,
                    seq,
                    start: point.abs,
                });
                p.draft.touch = contact;
                p.draft.hold = contact.filter(|_| writable && reviewing && inside && p.task.is_none());
                p.draft.hold.is_some()
            }
            TouchState::Stop => {
                let contact = p.draft.touch.take();
                p.draft.hold = None;
                let valid = contact
                    .zip(seq)
                    .is_some_and(|(c, seq)| c.release(point.uid, now, seq, point.abs));
                if claimed {
                    if inside && valid {
                        if let Err(e) = p.submit(&pool) {
                            p.notice = e;
                        }
                    } else {
                        p.notice = "Tap the confirmation on the instrument touchscreen".into();
                    }
                    s.dirty = true;
                } else if valid {
                    p.draft.ticket = Some((now, point.abs));
                }
                claimed
            }
            TouchState::Move | TouchState::Cancel => {
                if point.state == TouchState::Cancel
                    || p.draft
                        .touch
                        .is_some_and(|h| h.uid != point.uid || (point.abs - h.start).length() > 14.)
                    || claimed && !inside
                {
                    p.draft.hold = None;
                    p.draft.touch = None;
                }
                claimed
            }
            _ => claimed,
        }
    }
    pub(super) fn show_network(&self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        let p = &s.network;
        let verified = s.capture.as_ref().and_then(Capture::verified_endpoint);
        let scope_ip = s.snapshot.as_ref().and_then(|v| v.ethernet_ip).or_else(|| {
            verified.as_ref().and_then(|(addr, _)| match addr.ip() {
                std::net::IpAddr::V4(v) if !v.is_loopback() => Some(v),
                _ => None,
            })
        });
        let info = p.data.as_ref();
        let host_ip = info
            .and_then(|v| {
                v.addresses.iter().find_map(|a| {
                    a.split('/')
                        .next()?
                        .parse::<Ipv4Addr>()
                        .ok()
                        .filter(|a| !a.is_loopback())
                })
            })
            .or(scope_ip);
        let login = host_ip.map_or_else(
            || "Ethernet address unavailable".into(),
            |v| format!("ssh root@{v}"),
        );
        let link = match info {
            Some(s) => {
                let state = match s.link {
                    Some(true) => "link up",
                    Some(false) => "link down",
                    None => "link unknown",
                };
                format!(
                    "{}   ·   {state}{}   ·   Gateway {}",
                    s.interface,
                    s.speed_mbps
                        .map_or_else(String::new, |n| format!("   ·   {n} Mbit/s")),
                    s.gateway.as_deref().unwrap_or("unavailable")
                )
            }
            None => "Ethernet link speed and gateway unavailable".into(),
        };
        let mut transport = verified.map_or_else(
            || {
                if s.viewer {
                    "Waveform stream".into()
                } else {
                    s.status().into()
                }
            },
            |(a, serial)| format!("SCPI {a}   ·   DHO924S {serial}"),
        );
        if info.is_some() && !p.error.is_empty() {
            transport.push_str("   ·   Last known host details");
        }
        let remote = !p.local;
        let authority = if remote {
            "Read-only viewer. Copy the Mac’s public key (usually ~/.ssh/id_ed25519.pub) into OOS/ on USB, then choose Import USB public key on the instrument."
        } else {
            "To grant a Mac or AI SSH access, import its public Ed25519 .pub file from the USB OOS/ folder. Compare fingerprints before trusting it."
        };
        let writable = p.writable();
        let idle = p.task.is_none();
        let editing = p.draft.lan.is_some();
        let picking = !p.draft.keys.is_empty();
        let review = p.draft.review.clone();
        let policy = info.map(|v| (v.policy.ssh, v.policy.password_auth));
        let draft = p.draft.ssh.or(policy);
        let ssh_changed = draft != policy;
        let mut labels = vec![
            (ids!(network_login), login),
            (ids!(network_link), link),
            (ids!(network_route), transport),
            (ids!(network_owner), authority.into()),
            (ids!(network_api_code), p.draft.api_pair.as_ref().and_then(|s| s.split_once('.'))
                .map_or_else(String::new, |(pin,key)|format!("TLS pin  {pin}\nAccess key  {key}"))),
        ];
        let (ssh, fp, keys, lan, pending) = match info {
            Some(v) => {
                let pw = v
                    .password_auth_active
                    .map_or_else(|| "unreported".into(), |b| on(b).to_string());
                let running = if v.ssh_running { "running" } else { "stopped" };
                let fw = if v.firewall_active {
                    "active"
                } else {
                    "inactive"
                };
                let extra = if v.other_acl.is_empty() {
                    String::new()
                } else {
                    format!("   ·   Other rules {}", v.other_acl.join(", "))
                };
                (
                    format!("SSH {running}   ·   Password login {pw}"),
                    format!(
                        "Host key   {}",
                        v.fingerprint.as_deref().unwrap_or("unavailable")
                    ),
                    v.trusted_keys.map_or_else(
                        || "Trusted keys   unavailable".into(),
                        |n| format!("Trusted keys   {n}"),
                    ),
                    format!("This boot   {}{extra}", prefixes(&v.policy.allowed_ipv4)),
                    format!(
                        "Next boot   {}   ·   Firewall {fw}",
                        v.pending_ipv4
                            .as_ref()
                            .map_or_else(|| "unchanged".into(), |v| prefixes(v))
                    ),
                )
            }
            None => (
                "SSH policy unavailable".into(),
                "Host key   unavailable".into(),
                "Trusted keys   unavailable".into(),
                "Trusted IPv4 prefixes unavailable".into(),
                String::new(),
            ),
        };
        labels.extend([
            (ids!(network_ssh_state), ssh),
            (ids!(network_fingerprint), fp),
            (ids!(network_keys), keys),
            (ids!(network_lan), lan),
            (ids!(network_pending), pending),
        ]);
        if let Some((ssh, pw)) = draft {
            labels.push((ids!(network_ssh), format!("SSH   {}", on(ssh))));
            labels.push((
                ids!(network_password),
                format!("Password login   {}", on(pw)),
            ));
        }
        let chosen = p.draft.keys.get(p.draft.key).cloned();
        if let Some(k) = &chosen {
            labels.push((
                ids!(network_candidate),
                format!(
                    "{}   ·   {} of {}{}\n{}",
                    k.filename,
                    p.draft.key + 1,
                    p.draft.keys.len(),
                    if k.enrolled {
                        "   ·   Already trusted"
                    } else {
                        ""
                    },
                    k.fingerprint
                ),
            ));
        }
        if let Some(list) = &p.draft.lan {
            labels.push((
                ids!(network_list),
                format!("Next boot   {}", prefixes(list)),
            ));
            labels.push((
                ids!(network_pick),
                list.get(p.draft.index)
                    .map_or_else(|| "Empty list".into(), |x| format!("{x}   ›")),
            ));
            labels.push((
                ids!(network_entry),
                if p.draft.entry.is_empty() {
                    "Enter network / prefix".into()
                } else {
                    p.draft.entry.clone()
                },
            ));
        }
        let note = if !p.error.is_empty() {
            if p.error == "pending" {
                "Reading the instrument’s network settings…".into()
            } else {
                p.error.clone()
            }
        } else {
            p.notice.clone()
        };
        if let Some(r) = &review {
            labels.push((ids!(network_summary), r.change.describe()));
            let action = match r.change {
                Change::Key(..) => "Trust this key",
                Change::Ssh(..) => "Apply SSH settings",
                Change::Lan(..) => "Save for next boot",
            };
            labels.push((ids!(network_confirm), action.into()));
        }
        labels.push((ids!(network_notice), note.clone()));
        let can_edit_lan = info.is_some_and(|v| v.allowlist_editable);
        let list = p.draft.lan.as_ref();
        let lan_changed = info
            .zip(list)
            .is_some_and(|(s, v)| v != s.pending_ipv4.as_ref().unwrap_or(&s.policy.allowed_ipv4));
        let has_subnet = list.is_some_and(|l| !l.is_empty());
        let has_info = info.is_some();
        let multiple_subnets = list.is_some_and(|l| l.len() > 1);
        let add_ready = !p.draft.entry.is_empty();
        let key_count = p.draft.keys.len();
        let show_api_code = !remote && p.draft.api_pair.is_some();
        for (id, t) in labels {
            self.panel.widget(cx, id).set_text(cx, &t);
        }
        for (id, v) in [
            (ids!(network_main), review.is_none() && !editing && !picking),
            (ids!(network_editor), review.is_none() && editing),
            (ids!(network_key_picker), review.is_none() && picking),
            (ids!(network_review), review.is_some()),
            (ids!(network_notice), !note.is_empty()),
            (ids!(network_ssh_actions), !remote && has_info),
            (ids!(network_ssh_review), !remote && ssh_changed),
            (ids!(network_usb), !remote),
            (ids!(network_api_code), show_api_code),
            (ids!(network_edit), !remote && can_edit_lan),
        ] {
            self.panel.widget(cx, id).set_visible(cx, v);
        }
        for (id, v) in [
            (ids!(network_ssh), writable),
            (ids!(network_password), writable),
            (ids!(network_usb), writable && idle),
            (ids!(network_edit), writable),
            (ids!(network_confirm), writable && idle),
            (
                ids!(network_key_review),
                writable && chosen.is_some_and(|k| !k.enrolled),
            ),
            (ids!(network_key_next), key_count > 1),
            (ids!(network_pick), multiple_subnets),
            (ids!(network_remove), has_subnet),
            (ids!(network_add), add_ready),
            (ids!(network_lan_review), writable && lan_changed),
            (ids!(network_refresh), idle),
        ] {
            self.panel.button(cx, id).set_enabled(cx, v);
        }
        self.show_pairing(cx, host_ip, !remote);
    }
    fn show_pairing(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>, local: bool) {
        self.panel.widget(cx, ids!(pair_section)).set_visible(cx, local);
        if !local {
            return;
        }
        let view = lan_api::hub().snapshot(api_pair::now_unix());
        let p = &mut cx.get_global::<Instrument>().network;
        match &view.prompt {
            Some(prompt) if p.draft.request.as_ref().is_none_or(|(id, _)| *id != prompt.id) => {
                p.draft.request = Some((prompt.id.clone(), Instant::now()));
            }
            None => p.draft.request = None,
            _ => {}
        }
        let armed = p.draft.request.as_ref().is_some_and(|(_, at)| at.elapsed() >= ARM_DELAY);
        let idle = p.pairing_task.is_none();
        let manual_shown = p.draft.api_pair.is_some();
        let devices = device_rows(&view);
        let pages = devices.len().div_ceil(ROWS).max(1);
        p.draft.client_page %= pages;
        let page = p.draft.client_page;
        let shown: Vec<_> = devices.iter().skip(page * ROWS).take(ROWS).collect();
        p.draft.rows = shown.iter().map(|(id, _)| id.clone()).collect();

        let address = view.address.or(host_ip);
        let mut labels: Vec<(&[LiveId], String)> = vec![
            (
                ids!(network_api_url),
                address.map_or_else(
                    || "Ethernet address unavailable".into(),
                    |ip| format!("https://{ip}:{}", api_pair::PORT),
                ),
            ),
            (ids!(pair_identity), identity(&view)),
            (
                ids!(pair_hint),
                "On your laptop run  dso-ai.py pair  and compare the codes.".to_owned(),
            ),
        ];
        if let Some(prompt) = &view.prompt {
            let queued = match view.queued {
                0 => String::new(),
                n => format!("   ·   {n} more waiting"),
            };
            labels.push((ids!(pair_from), format!("Pairing request from: {}", prompt.label)));
            labels.push((ids!(pair_code), prompt.code.clone()));
            labels.push((
                ids!(pair_expires),
                format!("Expires in {}{queued}", clock(prompt.remaining)),
            ));
            let left = prompt.remaining as f32 / makepad_device_pair::pin::SAS_TTL_SECS as f32;
            self.panel
                .view(cx, ids!(pair_countdown))
                .set_uniform(cx, id!(left), &[left]);
        }
        let mut matrix = None;
        if let Some(qr) = &view.qr {
            let (title, hint, expires) = match qr {
                QrState::Live { matrix: code, remaining, .. } => {
                    matrix = Some(code);
                    (
                        "Scan to pair",
                        "Give the scanned link to your laptop:\ndso-ai.py pair --qr \"<link>\"",
                        format!("Code valid for {}", clock(*remaining)),
                    )
                }
                QrState::Used => ("Code used", "Each code admits one device.", String::new()),
                QrState::LockedOut => (
                    "Code locked",
                    "Three wrong attempts. A new code needs your tap.",
                    String::new(),
                ),
                QrState::Expired => ("Code expired", "Tap New Code to try again.", String::new()),
            };
            labels.push((ids!(pair_qr_title), title.into()));
            labels.push((ids!(pair_qr_hint), hint.into()));
            labels.push((ids!(pair_qr_expires), expires));
        }
        for (name, (id, label)) in PAIR_NAMES.iter().zip(&shown) {
            let text = if id.is_empty() {
                label.clone()
            } else {
                format!("{label}   ·   {}", id.get(..6).unwrap_or(id))
            };
            labels.push((*name, text));
        }
        if pages > 1 {
            labels.push((ids!(pair_more), format!("More devices   {} of {pages}", page + 1)));
        }
        for (id, text) in labels {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
        if let Some(mut qr) = self
            .panel
            .widget(cx, ids!(pair_qr_view))
            .borrow_mut::<DsoQrView>()
        {
            qr.set_matrix(cx, matrix);
        }
        for (id, visible) in [
            (ids!(pair_request), view.prompt.is_some()),
            (ids!(pair_qr), view.qr.is_some() && view.prompt.is_none()),
            (ids!(pair_qr_card), matrix.is_some()),
            (ids!(pair_actions), view.qr.is_none()),
            (ids!(pair_none), devices.is_empty()),
            (ids!(pair_more), pages > 1),
            (ids!(network_api_revoke), !devices.is_empty() || view.damaged),
        ] {
            self.panel.widget(cx, id).set_visible(cx, visible);
        }
        for (i, row) in PAIR_ROWS.iter().enumerate() {
            self.panel.widget(cx, row).set_visible(cx, i < shown.len());
        }
        self.panel.button(cx, ids!(pair_allow)).set_enabled(cx, armed);
        for id in PAIR_REVOKES {
            self.panel.button(cx, id).set_enabled(cx, idle);
        }
        self.panel.button(cx, ids!(network_api_revoke)).set_enabled(cx, idle);
        self.panel.button(cx, ids!(network_api_pair)).set_enabled(cx, !manual_shown);
    }
    /// The pairing page's buttons. Those that grant or remove access need a tap
    /// on the instrument; those that only refuse do not.
    fn handle_pairing(&self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        let hub = lan_api::hub();
        let request = cx.get_global::<Instrument>().network.draft.request.clone();
        if clicked(cx, ids!(pair_deny)) {
            if let Some((id, _)) = request {
                hub.deny(&id);
            }
        } else if clicked(cx, ids!(pair_qr_hide)) {
            hub.hide_qr();
        } else if clicked(cx, ids!(pair_more)) {
            cx.get_global::<Instrument>().network.draft.client_page += 1;
        } else {
            let buttons: [&[LiveId]; 5] = [
                ids!(pair_allow),
                ids!(pair_qr_show),
                ids!(pair_qr_new),
                ids!(network_api_pair),
                ids!(network_api_revoke),
            ];
            let Some(id) = buttons
            .into_iter()
            .chain(PAIR_REVOKES)
            .find(|id| clicked(cx, id)) else {
                return false;
            };
            if !self.accepts_network_tap(cx, id) || !cx.get_global::<Instrument>().network.local {
                return true;
            }
            let pool = cx.task_pool();
            let p = &mut cx.get_global::<Instrument>().network;
            p.notice.clear();
            if id == ids!(pair_allow) {
                // Answer the request that was on screen, not whichever is oldest now.
                if let Some((request, at)) = request {
                    if at.elapsed() >= ARM_DELAY && !hub.approve(&request, api_pair::now_unix()) {
                        p.notice = "That request has expired".into();
                    }
                }
            } else if id == ids!(pair_qr_show) || id == ids!(pair_qr_new) {
                if let Err(e) = hub.show_qr(api_pair::now_unix()) {
                    p.notice = e;
                }
            } else if id == ids!(network_api_pair) {
                if let Err(e) = p.start(&pool, true, || {
                    api_pair::pair(&api_pair::directory())
                        .map(|code| Done::Api(Some(code)))
                        .map_err(|e| e.to_string())
                }) {
                    p.notice = e;
                }
            } else if id == ids!(network_api_revoke) {
                p.revoke(&pool, None);
            } else if let Some(row) = PAIR_REVOKES.iter().position(|r| *r == id) {
                if let Some(device) = p.draft.rows.get(row).cloned() {
                    p.revoke(&pool, Some(device));
                }
            }
        }
        cx.get_global::<Instrument>().dirty = true;
        true
    }
    pub(super) fn handle_network(&self, cx: &mut Cx, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(network_open)) {
            cx.get_global::<Instrument>().network_menu(true);
            return;
        }
        if !cx.get_global::<Instrument>().network.open {
            return;
        }
        if clicked(cx, ids!(network_back)) {
            cx.get_global::<Instrument>().network_menu(false);
            return;
        }
        if clicked(cx, ids!(network_refresh)) {
            let p = &mut cx.get_global::<Instrument>().network;
            p.next = None;
            return;
        }
        if self.handle_pairing(cx, actions) {
            return;
        }
        if !cx.get_global::<Instrument>().network.writable() {
            return;
        }
        let pool = cx.task_pool();
        if let Some((id, key)) = KEYPAD.iter().find(|(id, _)| clicked(cx, id)) {
            if !self.accepts_network_tap(cx, id) {
                return;
            }
            let s = cx.get_global::<Instrument>();
            let p = &mut s.network;
            if p.draft.lan.is_some() && p.draft.review.is_none() {
                if p.draft.entry.len() < 18 {
                    p.draft.entry.push(*key);
                }
                p.notice.clear();
                s.dirty = true;
            }
            return;
        }
        let actions = [
            (ids!(network_ssh), Action::Ssh),
            (ids!(network_password), Action::Password),
            (ids!(network_ssh_review), Action::ReviewSsh),
            (ids!(network_usb), Action::Usb),
            (ids!(network_edit), Action::Edit),
            (ids!(network_key_back), Action::BackKey),
            (ids!(network_key_next), Action::NextKey),
            (ids!(network_key_review), Action::ReviewKey),
            (ids!(network_pick), Action::Pick),
            (ids!(network_remove), Action::Remove),
            (ids!(net_clear), Action::Clear),
            (ids!(net_del), Action::Delete),
            (ids!(network_add), Action::Add),
            (ids!(network_cancel_edit), Action::Discard),
            (ids!(network_lan_review), Action::ReviewLan),
            (ids!(network_cancel), Action::Cancel),
        ];
        let Some((id, action)) = actions.into_iter().find(|(id, _)| clicked(cx, *id)) else {
            return;
        };
        if !self.accepts_network_tap(cx, id) {
            return;
        }
        let s = cx.get_global::<Instrument>();
        let p = &mut s.network;
        let Some(info) = p.data.as_ref() else {
            return;
        };
        let mut top = false;
        match action {
            Action::Cancel => {
                p.draft.review = None;
                p.draft.hold = None;
                p.notice.clear();
                top = true;
            }
            _ if p.draft.review.is_some() => return,
            Action::Ssh | Action::Password => {
                let (ssh, pw) = p
                    .draft
                    .ssh
                    .get_or_insert((info.policy.ssh, info.policy.password_auth));
                if action == Action::Ssh {
                    *ssh = !*ssh;
                } else {
                    *pw = !*pw;
                }
            }
            Action::ReviewSsh => {
                if let Some((ssh, password_auth)) = p.draft.ssh {
                    p.review(Change::Ssh(Policy {
                        ssh,
                        password_auth,
                        allowed_ipv4: info.policy.allowed_ipv4.clone(),
                    }));
                    top = true;
                }
            }
            Action::Usb => {
                p.notice = "Reading public keys in USB OOS/…".into();
                if let Err(e) = p.start(&pool, true, || admin::usb_keys().map(Done::Keys)) {
                    p.notice = e;
                }
                top = true;
            }
            Action::NextKey if !p.draft.keys.is_empty() => {
                p.draft.key = (p.draft.key + 1) % p.draft.keys.len();
            }
            Action::BackKey => {
                p.draft.keys.clear();
                p.notice.clear();
                top = true;
            }
            Action::ReviewKey => {
                if let Some(key) = p.draft.keys.get(p.draft.key).filter(|k| !k.enrolled) {
                    p.review(Change::Key(key.filename.clone(), key.fingerprint.clone()));
                    top = true;
                }
            }
            Action::Edit if info.allowlist_editable => {
                p.draft.lan = Some(
                    info.pending_ipv4
                        .clone()
                        .unwrap_or_else(|| info.policy.allowed_ipv4.clone()),
                );
                p.draft.index = 0;
                p.draft.entry.clear();
                p.notice.clear();
                top = true;
            }
            Action::Pick => {
                if let Some(l) = p.draft.lan.as_ref().filter(|v| !v.is_empty()) {
                    p.draft.index = (p.draft.index + 1) % l.len();
                }
            }
            Action::Remove => {
                if let Some(l) = p.draft.lan.as_mut().filter(|l| !l.is_empty()) {
                    l.remove(p.draft.index);
                    p.draft.index = p.draft.index.min(l.len().saturating_sub(1));
                }
            }
            Action::Clear => p.draft.entry.clear(),
            Action::Delete => {
                p.draft.entry.pop();
            }
            Action::Add => {
                if let Some(l) = &mut p.draft.lan {
                    match canonical_cidr(&p.draft.entry) {
                        Ok(_) if l.len() >= 32 => {
                            p.notice = "The allowlist supports up to 32 IPv4 networks".into()
                        }
                        Ok(v) if !l.contains(&v) => {
                            l.push(v);
                            p.draft.index = l.len() - 1;
                            p.draft.entry.clear();
                            p.notice.clear();
                        }
                        Ok(_) => p.notice = "That subnet is already in the list".into(),
                        Err(e) => p.notice = e,
                    }
                }
            }
            Action::Discard => {
                p.draft.lan = None;
                p.draft.entry.clear();
                p.notice.clear();
                top = true;
            }
            Action::ReviewLan => {
                if let Some(list) = &p.draft.lan {
                    if list.is_empty() {
                        p.notice = "Add at least one trusted IPv4 network".into();
                    } else if !p.draft.entry.is_empty() {
                        p.notice = "Add or clear the unfinished subnet first".into();
                    } else {
                        p.review(Change::Lan(list.clone()));
                        top = true;
                    }
                }
            }
            _ => (),
        }
        s.dirty = true;
        if top {
            self.panel
                .view(cx, ids!(network_panel))
                .set_scroll_pos(cx, dvec2(0., 0.));
        }
    }
}
/// Paired devices as (id, name), the manual key last with an empty id.
fn device_rows(view: &Pairing) -> Vec<(String, String)> {
    let mut rows = view.clients.clone();
    if view.manual {
        rows.push((String::new(), "Manual access key".into()));
    }
    rows
}
/// `SHA-256 a1b2…ef90   ·   2 paired devices`
fn identity(view: &Pairing) -> String {
    let cert = &view.fingerprint;
    let print = match (cert.get(..4), cert.len().checked_sub(4).and_then(|at| cert.get(at..))) {
        (Some(head), Some(tail)) => format!("TLS SHA-256 {head}…{tail}"),
        _ => "HTTPS service starting…".into(),
    };
    if view.damaged {
        return format!("{print}   ·   Device list unreadable. Revoke All resets it.");
    }
    match device_rows(view).len() {
        1 => format!("{print}   ·   1 paired device"),
        n => format!("{print}   ·   {n} paired devices"),
    }
}
fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
const PAIR_ROWS: [&[LiveId]; ROWS] = [
    ids!(pair_row_0),
    ids!(pair_row_1),
    ids!(pair_row_2),
    ids!(pair_row_3),
];
const PAIR_NAMES: [&[LiveId]; ROWS] = [
    ids!(pair_name_0),
    ids!(pair_name_1),
    ids!(pair_name_2),
    ids!(pair_name_3),
];
const PAIR_REVOKES: [&[LiveId]; ROWS] = [
    ids!(pair_revoke_0),
    ids!(pair_revoke_1),
    ids!(pair_revoke_2),
    ids!(pair_revoke_3),
];
#[derive(PartialEq)]
enum Action {
    Ssh,
    Password,
    ReviewSsh,
    Usb,
    Edit,
    NextKey,
    BackKey,
    ReviewKey,
    Pick,
    Remove,
    Clear,
    Delete,
    Add,
    Discard,
    ReviewLan,
    Cancel,
}
const KEYPAD: [(&[LiveId], char); 12] = [
    (ids!(net_0), '0'),
    (ids!(net_1), '1'),
    (ids!(net_2), '2'),
    (ids!(net_3), '3'),
    (ids!(net_4), '4'),
    (ids!(net_5), '5'),
    (ids!(net_6), '6'),
    (ids!(net_7), '7'),
    (ids!(net_8), '8'),
    (ids!(net_9), '9'),
    (ids!(net_slash), '/'),
    (ids!(net_dot), '.'),
];

pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(network_menu),
        script_args!(open = NIL),
        |vm, args| {
            let Some(open) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected network page visibility");
            };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().network_menu(open));
            TRUE
        },
    );
    // Only a bounded public record traverses the existing authenticated control
    // connection. Reading this method never opens the page or changes policy.
    vm.add_method(
        module,
        id_lut!(network_status),
        script_args!(serial = NIL),
        |vm, args| {
            let v = vm.value(args, id!(serial));
            let serial = if v.is_nil() {
                String::new()
            } else {
                vm.cast_to_string(v).to_string()
            };
            let wire = vm.with_cx_mut(|cx| {
                let pool = cx.task_pool();
                let s = cx.get_global::<Instrument>();
                let (key, route, local) = Panel::route(s);
                if !local
                    || !serial.is_empty()
                        && s.capture
                            .as_ref()
                            .and_then(Capture::verified_endpoint)
                            .is_none_or(|(_, id)| id != serial)
                {
                    return "unavailable".into();
                }
                let p = &mut s.network;
                p.select_target(key, true);
                p.poll();
                p.read(&pool, route);
                if let Some(data) = p.data.as_ref().filter(|_| {
                    p.error.is_empty()
                        && p.last_ok
                            .is_some_and(|t| t.elapsed() < Duration::from_secs(15))
                }) {
                    return encode_remote(data);
                }
                if !p.error.is_empty() {
                    return "unavailable".into();
                }
                "pending".into()
            });
            vm.new_string(&wire)
        },
    );
}
pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, local, fresh, data, error, ip, addr)) = vm.with_cx(|cx| {
        let s = cx.get_global_ref::<Instrument>()?;
        let p = &s.network;
        Some((
            p.open,
            p.local,
            p.error.is_empty()
                && p.last_ok
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(30)),
            p.data.clone(),
            p.error.clone(),
            s.snapshot.as_ref().and_then(|s| s.ethernet_ip),
            s.capture.as_ref().and_then(Capture::verified_endpoint),
        ))
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(local_instrument), local);
    vm.set_value_def(obj, id_lut!(fresh), fresh);
    for (key, value) in [
        (id_lut!(reported_ipv4), ip.map(|v| v.to_string())),
        (
            id_lut!(acquisition_endpoint),
            addr.map(|(a, _)| a.to_string()),
        ),
        (id_lut!(error), (!error.is_empty()).then_some(error)),
    ] {
        if let Some(value) = value {
            let v = vm.new_string(&value);
            vm.set_value_def(obj, key, v);
        }
    }
    if let Some(s) = data {
        vm.set_value_def(obj, id_lut!(ssh_enabled), s.policy.ssh);
        vm.set_value_def(obj, id_lut!(ssh_running), s.ssh_running);
        vm.set_value_def(obj, id_lut!(password_auth), s.policy.password_auth);
        vm.set_value_def(obj, id_lut!(firewall_active), s.firewall_active);
        if let Some(v) = s.link {
            vm.set_value_def(obj, id_lut!(link_up), v);
        }
        if let Some(v) = s.password_auth_active {
            vm.set_value_def(obj, id_lut!(password_auth_active), v);
        }
        if let Some(n) = s.speed_mbps {
            vm.set_value_def(obj, id_lut!(speed_mbps), n as f64);
        }
        if let Some(n) = s.trusted_keys {
            vm.set_value_def(obj, id_lut!(trusted_keys), n as f64);
        }
        for (k, v) in [
            (id_lut!(gateway), s.gateway),
            (id_lut!(host_fingerprint), s.fingerprint),
            (id_lut!(interface), Some(s.interface)),
        ] {
            if let Some(v) = v {
                let v = vm.new_string(&v);
                vm.set_value_def(obj, k, v);
            }
        }
        for (k, v) in [
            (id_lut!(addresses), Some(s.addresses)),
            (id_lut!(allowed_ipv4), Some(s.policy.allowed_ipv4)),
            (id_lut!(pending_ipv4), s.pending_ipv4),
            (id_lut!(other_acl), Some(s.other_acl)),
        ] {
            if let Some(v) = v {
                let a = vm.heap_mut().new_array();
                for item in v {
                    let v = vm.new_string(&item);
                    vm.heap_mut().array_push_unchecked(a, v);
                }
                vm.set_value_def(obj, k, ScriptValue::from(a));
            }
        }
    }
    obj.into()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn info() -> Status {
        Status {
            revision: 5,
            policy: Policy {
                ssh: true,
                password_auth: false,
                allowed_ipv4: vec!["198.51.100.0/24".into()],
            },
            interface: "eth0".into(),
            addresses: vec!["198.51.100.22/24".into()],
            link: Some(true),
            speed_mbps: Some(1000),
            gateway: Some("198.51.100.1".into()),
            ssh_running: true,
            password_auth_active: Some(false),
            firewall_active: true,
            fingerprint: Some("SHA256:sample-public-fingerprint".into()),
            trusted_keys: Some(2),
            other_acl: vec![],
            allowlist_editable: true,
            pending_ipv4: None,
        }
    }
    #[test]
    fn reviewed_state_expires_on_page_close_or_host_revision_change() {
        let mut p = Panel::default();
        p.visibility(true);
        p.select_target("scope".into(), true);
        p.install(info());
        p.review(Change::Lan(vec!["192.0.2.0/24".into()]));
        assert!(p.draft.review.is_some());
        let mut changed = info();
        changed.revision += 1;
        p.install(changed);
        assert!(p.draft.review.is_none());
        p.review(Change::Ssh(info().policy));
        p.visibility(false);
        assert!(p.draft.review.is_none());
        p.visibility(true);
        p.select_target("viewer".into(), false);
        p.install(info());
        p.review(Change::Lan(vec![]));
        assert!(p.draft.review.is_none());
    }
    #[test]
    fn a_deliberate_tap_requires_same_contact_and_another_physical_report() {
        let down = Instant::now();
        let pos = dvec2(10., 15.);
        let hold = Contact {
            uid: 4,
            down,
            seq: 10,
            start: pos,
        };
        assert!(!hold.release(4, down + Duration::from_millis(65), 10, pos));
        assert!(!hold.release(5, down + Duration::from_millis(65), 11, pos));
        assert!(!hold.release(4, down + TAP_WINDOW + Duration::from_millis(1), 11, pos));
        assert!(!hold.release(
            4,
            down + Duration::from_millis(65),
            11,
            pos + dvec2(17., 0.)
        ));
        assert!(hold.release(4, down + Duration::from_millis(65), 11, pos));
    }
    #[test]
    fn pairing_header_counts_devices_and_the_manual_key() {
        let mut view = Pairing {
            fingerprint: format!("a1b2{}ef90", "0".repeat(56)),
            clients: vec![("0123456789abcdef".into(), "laptop".into())],
            ..Default::default()
        };
        assert_eq!(identity(&view), "TLS SHA-256 a1b2…ef90   ·   1 paired device");
        view.manual = true;
        assert_eq!(device_rows(&view).len(), 2);
        assert!(identity(&view).ends_with("2 paired devices"));
        assert_eq!((clock(114), clock(5)), ("1:54".into(), "0:05".into()));
    }
    #[test]
    fn public_status_wire_and_explicit_ipv4_prefixes() {
        let s = info();
        assert_eq!(decode_remote(&encode_remote(&s)).unwrap(), s);
        assert!(decode_remote("NET1c9").is_err());
        assert!(decode_remote("pending").is_err());
        assert_eq!(canonical_cidr("198.51.100.0/24").unwrap(), "198.51.100.0/24");
        assert!(canonical_cidr("198.51.100.7/24").is_err());
        assert!(canonical_cidr("198.51.100.0/33").is_err());
    }
}
