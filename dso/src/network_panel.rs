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
        pub(super) fn browser_state(&self, _cx: &mut Cx, _host_ip: Option<Ipv4Addr>) -> BrowserState { Default::default() }
        pub(super) fn browser_command(&self, _cx: &mut Cx, _cmd: &NetworkCmd) {}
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
        pub(super) fn pairing_state(&self, _cx: &mut Cx, _host_ip: Option<Ipv4Addr>) -> PairingState { Default::default() }
        pub(super) fn pairing_command(&self, _cx: &mut Cx, _cmd: &NetworkCmd) {}
    }
}

/// `mod.dso.state.network`: the host's public status, and the edit under way.
#[derive(ScriptState)]
pub struct NetworkState {
    /// "main", "editor", "keys" or "review".
    page: &'static str,
    /// This is the instrument itself: a viewer only reads.
    local: bool,
    writable: bool,
    /// No request is under way.
    idle: bool,
    known: bool,
    editable: bool,
    login: Arc<str>,
    link: Arc<str>,
    route: Arc<str>,
    ssh_state: Arc<str>,
    fingerprint: Arc<str>,
    keys: Arc<str>,
    lan: Arc<str>,
    pending: Arc<str>,
    ssh: Option<bool>,
    password: Option<bool>,
    ssh_changed: bool,
    candidate: Arc<str>,
    /// The key shown is not trusted yet.
    candidate_new: bool,
    more_keys: bool,
    list: Arc<str>,
    pick: Option<Arc<str>>,
    more_subnets: bool,
    entry: Arc<str>,
    lan_changed: bool,
    summary: Arc<str>,
    confirm: &'static str,
    notice: Arc<str>,
}

/// `mod.dso.state.pairing`: requests, codes and paired devices. Peers can read a state, so the
/// secrets, a scannable code and the manual key, are drawn past it.
#[derive(ScriptState, Default)]
pub struct PairingState {
    shown: bool,
    request: bool,
    from: Arc<str>,
    code: Arc<str>,
    expires: Arc<str>,
    /// The share of the request's time that is left.
    left: f64,
    armed: bool,
    /// "live", "used", "locked", "expired", or nil without a code.
    qr: Option<&'static str>,
    qr_expires: Arc<str>,
    key_shown: bool,
    /// No device is being removed.
    idle: bool,
    address: Arc<str>,
    identity: Arc<str>,
    device1: Option<Arc<str>>,
    device2: Option<Arc<str>>,
    device3: Option<Arc<str>>,
    device4: Option<Arc<str>>,
    more: Option<Arc<str>>,
    revocable: bool,
}

/// `mod.dso.state.browser`: where a browser opens this panel. The single-use link itself is
/// drawn past the state, as in `PairingState`.
#[derive(ScriptState, Default)]
pub struct BrowserState {
    shown: bool,
    url: Option<Arc<str>>,
    other: Arc<str>,
    link: bool,
    state: Arc<str>,
    active: bool,
}

/// `mod.dso.send.network`. Any script can send one, so each that grants or changes something
/// counts only with the tap on its own button (`tapped`). Nothing here confirms a reviewed change:
/// `network_touch` does, from the touch itself.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum NetworkCmd {
    #[pick] Open,
    Back,
    Refresh,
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
    #[live(Default::default())] Type(String),
    Clear,
    Delete,
    Add,
    Discard,
    ReviewLan,
    Cancel,
    Allow,
    Deny,
    ShowCode,
    NewCode,
    HideCode,
    ManualKey,
    #[live(0)] Revoke(u32),
    RevokeAll,
    MoreDevices,
    NewLink,
    EndLink,
}

impl NetworkCmd {
    /// The button whose tap on the instrument the command needs. None for one that only reads,
    /// leaves or refuses.
    fn tapped(&self) -> Option<&'static [LiveId]> {
        Some(match self {
            Self::Open | Self::Back | Self::Refresh | Self::Deny | Self::HideCode | Self::MoreDevices | Self::EndLink => return None,
            Self::Ssh => ids!(network_ssh),
            Self::Password => ids!(network_password),
            Self::ReviewSsh => ids!(network_ssh_review),
            Self::Usb => ids!(network_usb),
            Self::Edit => ids!(network_edit),
            Self::NextKey => ids!(network_key_next),
            Self::BackKey => ids!(network_key_back),
            Self::ReviewKey => ids!(network_key_review),
            Self::Pick => ids!(network_pick),
            Self::Remove => ids!(network_remove),
            // An unknown one is no key's.
            Self::Type(key) => KEYPAD.iter().find(|(_, known)| known == key).map_or(&[], |(id, _)| *id),
            Self::Clear => ids!(net_clear),
            Self::Delete => ids!(net_del),
            Self::Add => ids!(network_add),
            Self::Discard => ids!(network_cancel_edit),
            Self::ReviewLan => ids!(network_lan_review),
            Self::Cancel => ids!(network_cancel),
            Self::Allow => ids!(pair_allow),
            Self::ShowCode => ids!(pair_qr_show),
            Self::NewCode => ids!(pair_qr_new),
            Self::ManualKey => ids!(network_api_pair),
            Self::Revoke(row) => [ids!(pair_revoke_0), ids!(pair_revoke_1), ids!(pair_revoke_2), ids!(pair_revoke_3)]
                .get(*row as usize).map_or(&[], |id| *id),
            Self::RevokeAll => ids!(network_api_revoke),
            Self::NewLink => ids!(web_link_new),
        })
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
    /// Steps the edit under way. Whether the page starts again at its top.
    fn edit(&mut self, cmd: &NetworkCmd) -> bool {
        use NetworkCmd as C;
        let Some(info) = self.data.as_ref() else { return false };
        match cmd {
            C::Cancel => {
                self.draft.review = None;
                self.draft.hold = None;
                self.notice.clear();
                return true;
            }
            _ if self.draft.review.is_some() => (),
            C::Ssh | C::Password => {
                let (ssh, pw) = self.draft.ssh.get_or_insert((info.policy.ssh, info.policy.password_auth));
                let on = if *cmd == C::Ssh { ssh } else { pw };
                *on = !*on;
            }
            C::ReviewSsh => if let Some((ssh, password_auth)) = self.draft.ssh {
                let allowed_ipv4 = info.policy.allowed_ipv4.clone();
                self.review(Change::Ssh(Policy { ssh, password_auth, allowed_ipv4 }));
                return true;
            },
            C::NextKey if !self.draft.keys.is_empty() => self.draft.key = (self.draft.key + 1) % self.draft.keys.len(),
            C::BackKey => {
                self.draft.keys.clear();
                self.notice.clear();
                return true;
            }
            C::ReviewKey => if let Some(key) = self.draft.keys.get(self.draft.key).filter(|k| !k.enrolled) {
                self.review(Change::Key(key.filename.clone(), key.fingerprint.clone()));
                return true;
            },
            C::Edit if info.allowlist_editable => {
                self.draft.lan = Some(info.pending_ipv4.clone().unwrap_or_else(|| info.policy.allowed_ipv4.clone()));
                self.draft.index = 0;
                self.draft.entry.clear();
                self.notice.clear();
                return true;
            }
            C::Type(key) if self.draft.lan.is_some() => {
                if self.draft.entry.len() < 18 { self.draft.entry.push_str(key); }
                self.notice.clear();
            }
            C::Pick => if let Some(l) = self.draft.lan.as_ref().filter(|v| !v.is_empty()) {
                self.draft.index = (self.draft.index + 1) % l.len();
            },
            C::Remove => if let Some(l) = self.draft.lan.as_mut().filter(|l| !l.is_empty()) {
                l.remove(self.draft.index);
                self.draft.index = self.draft.index.min(l.len().saturating_sub(1));
            },
            C::Clear => self.draft.entry.clear(),
            C::Delete => { self.draft.entry.pop(); }
            C::Add => if let Some(l) = &mut self.draft.lan {
                match canonical_cidr(&self.draft.entry) {
                    Ok(_) if l.len() >= 32 => self.notice = "The allowlist supports up to 32 IPv4 networks".into(),
                    Ok(v) if !l.contains(&v) => {
                        l.push(v);
                        self.draft.index = l.len() - 1;
                        self.draft.entry.clear();
                        self.notice.clear();
                    }
                    Ok(_) => self.notice = "That subnet is already in the list".into(),
                    Err(e) => self.notice = e,
                }
            },
            C::Discard => {
                self.draft.lan = None;
                self.draft.entry.clear();
                self.notice.clear();
                return true;
            }
            C::ReviewLan => if let Some(list) = &self.draft.lan {
                if list.is_empty() {
                    self.notice = "Add at least one trusted IPv4 network".into();
                } else if !self.draft.entry.is_empty() {
                    self.notice = "Add or clear the unfinished subnet first".into();
                } else {
                    self.review(Change::Lan(list.clone()));
                    return true;
                }
            },
            _ => (),
        }
        false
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
    /// Whether `cmd` comes from a tap on its own button, on the instrument's own screen.
    fn accepts_network_tap(&self, cx: &mut Cx, cmd: &NetworkCmd) -> bool {
        let Some(id) = cmd.tapped() else { return true };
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
    /// What the page shows, and the secrets it draws past the script's state.
    pub(super) fn publish_network(&self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        let (now, host_ip) = self.network_state(s);
        cx.publish_state(now);
        let now = self.pairing_state(cx, host_ip);
        cx.publish_state(now);
        let now = self.browser_state(cx, host_ip);
        cx.publish_state(now);
    }

    fn network_state(&self, s: &Instrument) -> (NetworkState, Option<Ipv4Addr>) {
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
            .and_then(|v| v.addresses.iter().find_map(|a| a.split('/').next()?.parse::<Ipv4Addr>().ok().filter(|a| !a.is_loopback())))
            .or(scope_ip);
        let mut route = verified.map_or_else(
            || if s.viewer { "Waveform stream".into() } else { s.status().to_owned() },
            |(a, serial)| format!("SCPI {a}   ·   DHO924S {serial}"),
        );
        if info.is_some() && !p.error.is_empty() { route.push_str("   ·   Last known host details"); }
        let policy = info.map(|v| (v.policy.ssh, v.policy.password_auth));
        let draft = p.draft.ssh.or(policy);
        let chosen = p.draft.keys.get(p.draft.key);
        let list = p.draft.lan.as_ref();
        let review = p.draft.review.as_ref();
        let state = NetworkState {
            page: if review.is_some() { "review" } else if list.is_some() { "editor" } else if chosen.is_some() { "keys" } else { "main" },
            local: p.local,
            writable: p.writable(),
            idle: p.task.is_none(),
            known: info.is_some(),
            editable: info.is_some_and(|v| v.allowlist_editable),
            login: host_ip.map_or_else(|| "Ethernet address unavailable".into(), |v| format!("ssh root@{v}").into()),
            link: info.map_or_else(|| "Ethernet link speed and gateway unavailable".into(), |v| {
                let link = match v.link { Some(true) => "link up", Some(false) => "link down", None => "link unknown" };
                let speed = v.speed_mbps.map_or_else(String::new, |n| format!("   ·   {n} Mbit/s"));
                format!("{}   ·   {link}{speed}   ·   Gateway {}", v.interface, v.gateway.as_deref().unwrap_or("unavailable")).into()
            }),
            route: route.into(),
            ssh_state: info.map_or_else(|| "SSH policy unavailable".into(), |v| format!("SSH {}   ·   Password login {}",
                if v.ssh_running { "running" } else { "stopped" }, v.password_auth_active.map_or("unreported", on)).into()),
            fingerprint: format!("Host key   {}", info.and_then(|v| v.fingerprint.as_deref()).unwrap_or("unavailable")).into(),
            keys: info.and_then(|v| v.trusted_keys).map_or_else(|| "Trusted keys   unavailable".into(), |n| format!("Trusted keys   {n}").into()),
            lan: info.map_or_else(|| "Trusted IPv4 prefixes unavailable".into(), |v| {
                let other = if v.other_acl.is_empty() { String::new() } else { format!("   ·   Other rules {}", v.other_acl.join(", ")) };
                format!("This boot   {}{other}", prefixes(&v.policy.allowed_ipv4)).into()
            }),
            pending: info.map_or_else(|| "".into(), |v| format!("Next boot   {}   ·   Firewall {}",
                v.pending_ipv4.as_ref().map_or_else(|| "unchanged".into(), |v| prefixes(v)), if v.firewall_active { "active" } else { "inactive" }).into()),
            ssh: draft.map(|d| d.0),
            password: draft.map(|d| d.1),
            ssh_changed: draft != policy,
            candidate: chosen.map_or_else(|| "".into(), |k| format!("{}   ·   {} of {}{}\n{}", k.filename, p.draft.key + 1, p.draft.keys.len(),
                if k.enrolled { "   ·   Already trusted" } else { "" }, k.fingerprint).into()),
            candidate_new: chosen.is_some_and(|k| !k.enrolled),
            more_keys: p.draft.keys.len() > 1,
            list: list.map_or_else(|| "".into(), |list| format!("Next boot   {}", prefixes(list)).into()),
            pick: list.and_then(|list| list.get(p.draft.index)).map(|subnet| subnet.as_str().into()),
            more_subnets: list.is_some_and(|l| l.len() > 1),
            entry: p.draft.entry.as_str().into(),
            lan_changed: info.zip(list).is_some_and(|(s, v)| v != s.pending_ipv4.as_ref().unwrap_or(&s.policy.allowed_ipv4)),
            summary: review.map_or_else(|| "".into(), |r| r.change.describe().into()),
            confirm: match review.map(|r| &r.change) {
                Some(Change::Key(..)) => "Trust this key",
                Some(Change::Ssh(..)) => "Apply SSH settings",
                Some(Change::Lan(..)) => "Save for next boot",
                None => "Confirm change",
            },
            notice: match p.error.as_str() {
                "" => p.notice.as_str(),
                "pending" => "Reading the instrument’s network settings…",
                error => error,
            }.into(),
        };
        (state, host_ip)
    }

    pub(super) fn network_command(&mut self, cx: &mut Cx, cmd: &NetworkCmd) {
        use NetworkCmd as C;
        if *cmd == C::Open {
            cx.get_global::<Instrument>().network_menu(true);
            return;
        }
        if !cx.get_global::<Instrument>().network.open { return; }
        match cmd {
            C::Back => cx.get_global::<Instrument>().network_menu(false),
            C::Refresh => cx.get_global::<Instrument>().network.next = None,
            C::NewLink | C::EndLink => self.browser_command(cx, cmd),
            C::Allow | C::Deny | C::ShowCode | C::NewCode | C::HideCode | C::ManualKey | C::Revoke(_) | C::RevokeAll | C::MoreDevices => self.pairing_command(cx, cmd),
            _ => {
                if !cx.get_global::<Instrument>().network.writable() || !self.accepts_network_tap(cx, cmd) { return; }
                let pool = cx.task_pool();
                let p = &mut cx.get_global::<Instrument>().network;
                let top = if *cmd == C::Usb && p.draft.review.is_none() {
                    p.notice = "Reading public keys in USB OOS/…".into();
                    if let Err(e) = p.start(&pool, true, || admin::usb_keys().map(Done::Keys)) { p.notice = e; }
                    true
                } else { p.edit(cmd) };
                if top { self.panel.view(cx, ids!(network_panel)).set_scroll_pos(cx, dvec2(0., 0.)); }
            }
        }
        cx.get_global::<Instrument>().dirty = true;
    }
}
const KEYPAD: [(&[LiveId], &str); 12] = [
    (ids!(net_0), "0"),
    (ids!(net_1), "1"),
    (ids!(net_2), "2"),
    (ids!(net_3), "3"),
    (ids!(net_4), "4"),
    (ids!(net_5), "5"),
    (ids!(net_6), "6"),
    (ids!(net_7), "7"),
    (ids!(net_8), "8"),
    (ids!(net_9), "9"),
    (ids!(net_slash), "/"),
    (ids!(net_dot), "."),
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
    fn a_command_that_changes_something_needs_the_tap_on_its_own_button() {
        use NetworkCmd as C;
        let (mut cx, mut app) = panels::panel_app();
        let s = cx.get_global::<Instrument>();
        s.set_focus(false);
        s.network_menu(true);
        s.network.select_target("scope".into(), true);
        s.network.install(info());
        app.load_visible_panels(&mut cx);
        let state = app.panel_state(cx.get_global::<Instrument>(), None, false, None);
        cx.publish_state(state);
        app.publish_network(&mut cx);
        app.tick_settings_modal(&mut cx, true);
        app.panel.view(&cx, ids!(settings_sheet)).set_walk(&mut cx, Walk::fixed(892., 556.));
        panels::end_turn(&mut cx);
        let mut frame = panels::test_frame(&mut cx);
        frame(&mut cx, &app.panel);
        // The last section of a page higher than the sheet.
        app.panel.view(&cx, ids!(network_panel)).set_scroll_pos(&mut cx, dvec2(0., 1e4));
        for _ in 0..2 {
            cx.redraw_all();
            frame(&mut cx, &app.panel);
        }
        let ssh = app.panel.button(&cx, ids!(network_ssh)).area().rect(&cx).center();
        let sent = |cx: &mut Cx, app: &mut App, at: Option<Vec2d>, cmd| {
            cx.get_global::<Instrument>().network.draft.ticket = at.map(|at| (Instant::now(), at));
            app.network_command(cx, &cmd);
            cx.get_global::<Instrument>().network.draft.ssh
        };
        assert_eq!(sent(&mut cx, &mut app, None, C::Ssh), None, "a script alone");
        assert_eq!(sent(&mut cx, &mut app, Some(ssh), C::Password), None, "a tap on another button");
        assert_eq!(sent(&mut cx, &mut app, Some(ssh), C::Ssh), Some((false, false)));
        assert_eq!(sent(&mut cx, &mut app, None, C::Ssh), Some((false, false)), "one tap, one command");
        for cmd in [C::Allow, C::ShowCode, C::NewCode, C::ManualKey, C::Revoke(0), C::RevokeAll, C::NewLink, C::Usb, C::ReviewSsh, C::Type("1".into())] {
            assert!(cmd.tapped().is_some_and(|id| !id.is_empty()), "{cmd:?}");
        }
        for cmd in [C::Revoke(4), C::Type("12".into())] { assert_eq!(cmd.tapped(), Some(&[][..]), "{cmd:?}"); }
    }
    #[test]
    fn an_edited_allowlist_is_reviewed_before_it_is_saved() {
        use NetworkCmd as C;
        let mut p = Panel::default();
        p.visibility(true);
        p.select_target("scope".into(), true);
        p.install(info());
        assert!(p.edit(&C::Edit));
        for key in ["1", "9", "2", ".", "0", ".", "2", ".", "0", "/", "2", "4"] { p.edit(&C::Type(key.into())); }
        assert!(!p.edit(&C::ReviewLan));
        assert_eq!(p.notice, "Add or clear the unfinished subnet first");
        p.edit(&C::Add);
        assert_eq!(p.draft.lan.as_ref().unwrap(), &["198.51.100.0/24", "192.0.2.0/24"]);
        assert!(p.edit(&C::ReviewLan));
        assert!(!p.edit(&C::Remove) && p.draft.lan.as_ref().unwrap().len() == 2, "nothing changes under review");
        assert!(p.edit(&C::Cancel) && p.draft.review.is_none());
        p.edit(&C::Pick);
        p.edit(&C::Remove);
        assert_eq!(p.draft.lan.as_ref().unwrap(), &["192.0.2.0/24"]);
        assert!(p.edit(&C::Discard) && p.draft.lan.is_none());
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
