//! The network page's browser section: this panel's address on the local network, and a
//! single-use link for a browser anywhere else.
use super::*;
use crate::{lan_api, qr_widget::DsoQrView, web_remote::{self, remote}};
use makepad_wasm_remote::rtc::{LinkPhase, LinkState};

/// What the section shows.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Shown {
    /// The page's address by number.
    address: Option<String>,
    /// The page's address by name, while the network is told the name.
    named: Option<String>,
    link: Option<String>,
    state: String,
    /// A link exists, waiting or in use.
    active: bool,
}

/// Where to open the panel from the same network. On the instrument its network service names
/// the address; elsewhere it is this computer's own, never that of the instrument it shows.
fn own_address(host_ip: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    if cfg!(makepad_os) { lan_api::hub().snapshot(crate::api_pair::now_unix()).address.or(host_ip) } else { web_remote::lan_address() }
}

fn named_address() -> Option<String> {
    let port = web_remote::served_port().filter(|_| lan_api::hub().named())?;
    Some(web_remote::named_url(lan_api::WEB_NAME, port))
}

fn clock(until: Instant) -> String {
    let left = until.saturating_duration_since(Instant::now()).as_secs();
    format!("{}:{:02}", left / 60, left % 60)
}

/// What to say of a link, and whether one exists.
fn describe(phase: &LinkPhase) -> (String, bool) {
    match phase {
        LinkPhase::Off => ("A scanned link connects one browser directly to this instrument, encrypted end to end.".into(), false),
        LinkPhase::Finding => ("Making a link…".into(), true),
        LinkPhase::Waiting { until } => (format!("Opens in the first browser that connects. Valid for {}.", clock(*until)), true),
        LinkPhase::Connected { browser } => (format!("Connected: {browser}"), true),
        LinkPhase::Away { browser, until } => (format!("{browser} left. It can come back for {}.", clock(*until)), true),
        LinkPhase::Expired => ("The link ran out. Make a new one to connect.".into(), false),
        LinkPhase::Failed(why) => ((*why).into(), false),
    }
}

impl App {
    /// Marks the page for an update when the section would read differently.
    pub(super) fn tick_browser(&self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        if !s.network.open { return; }
        let LinkState { phase, url } = remote().link().unwrap_or(LinkState { phase: LinkPhase::Off, url: None });
        let (state, active) = describe(&phase);
        let address = s.network.browser.address.clone();
        let shown = Shown { address, named: named_address(), link: url, state, active };
        if s.network.browser != shown {
            s.network.browser = shown;
            s.dirty = true;
        }
    }

    pub(super) fn browser_state(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>) -> BrowserState {
        let address = remote().address(own_address(host_ip));
        let s = cx.get_global::<Instrument>();
        s.network.browser.address = address;
        // Only the DSO that reads the instrument has its stream to pass on.
        let shown = !s.viewer;
        let Shown { address, named, link, state, active } = s.network.browser.clone();
        let (url, other) = match (named, address) {
            (Some(named), Some(address)) => (Some(named), format!("or {address}")),
            (None, Some(address)) => (Some(address), "by this instrument's address".into()),
            (named, None) => (named, String::new()),
        };
        if let Some(mut code) = self.panel.widget(cx, ids!(web_link_qr)).borrow_mut::<DsoQrView>() { code.set_text(cx, link.as_deref().unwrap_or("")); }
        BrowserState { shown, url: url.map(Into::into), other: other.into(), link: link.is_some(), state: state.into(), active }
    }

    /// On the instrument a link needs a tap on its own screen: it hands out control.
    pub(super) fn browser_command(&self, cx: &mut Cx, cmd: &NetworkCmd) {
        if *cmd == NetworkCmd::EndLink { return remote().end_link(); }
        if cx.get_global::<Instrument>().network.local && !self.accepts_network_tap(cx, cmd) { return; }
        let p = &mut cx.get_global::<Instrument>().network;
        p.notice.clear();
        if let Err(error) = remote().new_link(own_address(None)) { p.notice = format!("Browser link: {error}"); }
    }
}
