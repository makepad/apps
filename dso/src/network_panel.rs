//! System settings. A peer may read a public status record and open this page.
//! Only a local touchscreen tap on a reviewed change can submit host policy,
//! and only such a tap can admit a paired computer.
use crate::{
    fixture_drive::Route,
    network_admin::{self as admin, Policy, Status, UsbKey},
    *,
};
use makepad_widgets::{
    makepad_platform::thread::{Class, TaskHandle, TaskPool},
    makepad_script::*,
};
use std::{fmt::Write as _, net::Ipv4Addr};

#[cfg(not(target_arch = "wasm32"))]
#[path = "network_pairing.rs"]
mod pairing;
#[cfg(not(target_arch = "wasm32"))]
#[path = "network_browser.rs"]
mod browser;
/// A page in a browser hands out no further ones.
#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;
    impl App {
        pub(super) fn tick_browser(&self, _cx: &mut Cx) {}
        pub(super) fn show_browser(&self, _cx: &mut Cx, _host_ip: Option<Ipv4Addr>) {}
        pub(super) fn handle_browser(&self, _cx: &mut Cx, _actions: &Actions) -> bool { false }
    }
}
/// Pairing happens on the instrument itself, which a web page never is.
#[cfg(target_arch = "wasm32")]
mod pairing {
    use super::*;
    impl Panel {
        pub(super) fn hide_code(&self) {}
        pub(super) fn poll_pairing(&mut self) -> bool { false }
        pub(super) fn pairing_busy(&self) -> bool { false }
    }
    impl App {
        pub(super) fn stage_pairing(&self, _cx: &mut Cx) {}
        pub(super) fn show_pairing(&self, cx: &mut Cx, _host_ip: Option<Ipv4Addr>, _local: bool) {
            self.panel.widget(cx, ids!(pair_section)).set_visible(cx, false);
        }
        pub(super) fn handle_pairing(&self, _cx: &mut Cx, _actions: &Actions) -> bool { false }
    }
}

const TAP_WINDOW: Duration = Duration::from_secs(4);
const LOCAL_POLL: Duration = Duration::from_secs(4);
const REMOTE_POLL: Duration = Duration::from_secs(15);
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
    ssh: Option<(bool, bool)>,
    lan: Option<Vec<String>>,
    index: usize,
    entry: String,
    keys: Vec<UsbKey>,
    key: usize,
    review: Option<Review>,
    hold: Option<Contact>,
    #[cfg(not(target_arch = "wasm32"))]
    pairing: pairing::Draft,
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
    /// The manual pairing's code.
    #[cfg(not(target_arch = "wasm32"))]
    Api(Option<String>),
}
#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    target: String,
    local: bool,
    #[cfg(not(target_arch = "wasm32"))]
    browser: browser::Shown,
    data: Option<Status>,
    last_ok: Option<Instant>,
    next: Option<Instant>,
    task: Option<(String, bool, TaskHandle<Result<Done, String>>)>,
    draft: Draft,
    error: String,
    notice: String,
    #[cfg(not(target_arch = "wasm32"))]
    pairing: pairing::State,
    /// A pairing card has the whole settings sheet.
    pub(super) staged: bool,
}
impl Panel {
    pub(super) fn visibility(&mut self, open: bool) {
        if open != self.open {
            // A one-time code must not stay valid off screen.
            if !open {
                self.hide_code();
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
            #[cfg(not(target_arch = "wasm32"))]
            Ok(Done::Api(code)) => {
                if self.open {
                    self.draft.pairing.code = code;
                    self.notice.clear();
                }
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
    pub(super) fn tick_network(&self, cx: &mut Cx) {
        self.stage_pairing(cx);
        self.tick_browser(cx);
        let active = {
            let n = &cx.get_global::<Instrument>().network;
            n.open || n.task.is_some() || n.pairing_busy()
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
        self.show_browser(cx, host_ip);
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
        if self.handle_pairing(cx, actions) || self.handle_browser(cx, actions) {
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
