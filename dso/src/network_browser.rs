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

    pub(super) fn show_browser(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>) {
        let address = remote().address(own_address(host_ip));
        let s = cx.get_global::<Instrument>();
        s.network.browser.address = address;
        // Only the DSO that reads the instrument has its stream to pass on.
        let viewer = s.viewer;
        let Shown { address, named, link, state, active } = s.network.browser.clone();
        let (main, other) = match (named, address) {
            (Some(named), Some(address)) => (Some(named), format!("or {address}")),
            (None, Some(address)) => (Some(address), "by this instrument's address".into()),
            (named, None) => (named, String::new()),
        };
        for (id, text) in [
            (ids!(web_url), main.as_deref().unwrap_or("Not served on this network")),
            (ids!(web_url_other), &other),
            (ids!(web_link_state), &state),
            (ids!(web_link_new), if active { "New Link" } else { "Show Link" }),
        ] {
            self.panel.widget(cx, id).set_text(cx, text);
        }
        for (id, text) in [(ids!(web_url_qr), &main), (ids!(web_link_qr), &link)] {
            if let Some(mut qr) = self.panel.widget(cx, id).borrow_mut::<DsoQrView>() { qr.set_text(cx, text.as_deref()); }
        }
        for (id, visible) in [
            (ids!(web_section), !viewer),
            (ids!(web_url_card), main.is_some()),
            (ids!(web_url_note), main.is_some()),
            (ids!(web_link_card), link.is_some()),
            (ids!(web_link_end), active),
        ] {
            self.panel.widget(cx, id).set_visible(cx, visible);
        }
    }

    /// On the instrument a link needs a tap on its own screen: it hands out control.
    pub(super) fn handle_browser(&self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(web_link_end)) {
            remote().end_link();
        } else if clicked(cx, ids!(web_link_new)) {
            if cx.get_global::<Instrument>().network.local && !self.accepts_network_tap(cx, ids!(web_link_new)) { return true; }
            let p = &mut cx.get_global::<Instrument>().network;
            p.notice.clear();
            if let Err(error) = remote().new_link(own_address(None)) { p.notice = format!("Browser link: {error}"); }
        } else {
            return false;
        }
        cx.get_global::<Instrument>().dirty = true;
        true
    }
}
