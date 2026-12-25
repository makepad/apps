//! The Remote page's browser links: this panel's address on the local network, and a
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
    status: String,
    state: String,
    /// A link exists, waiting or in use.
    pub(super) active: bool,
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

/// A link's state in a word, what to say of it, and whether one exists.
fn describe(phase: &LinkPhase) -> (String, String, bool) {
    match phase {
        LinkPhase::Off => ("OFF".into(), "Share live view and control from outside this network, encrypted end to end.".into(), false),
        LinkPhase::Finding => ("• MAKING".into(), "Making a link…".into(), true),
        LinkPhase::Waiting { until } => (format!("• WAITING · {}", clock(*until)),
            "Opens in the first browser that connects, encrypted end to end.".into(), true),
        LinkPhase::Connected { browser } => ("• CONNECTED".into(), format!("Connected: {browser}"), true),
        LinkPhase::Away { browser, until } => (format!("• AWAY · {}", clock(*until)), format!("{browser} left and can come back until then."), true),
        LinkPhase::Expired => ("EXPIRED".into(), "The link ran out. Make a new one to connect.".into(), false),
        LinkPhase::Failed(why) => ("FAILED".into(), (*why).into(), false),
    }
}

/// The link as far as it may be read aloud: its secret follows the `#`.
fn public_part(link: &str) -> String {
    let link = link.trim_start_matches("https://");
    link.split_once('#').map_or_else(|| link.into(), |(page, _)| format!("{page}#…"))
}

const NEEDS_TAP: &str = "Tap Show Link on the scope touchscreen to create a remote link";

impl Instrument {
    /// The page's address on this network, the single-use link with its state, and whether that exists.
    pub(crate) fn browser_access(&self) -> (Option<String>, (String, String, bool), Option<String>) {
        if self.viewer { return (None, describe(&LinkPhase::Off), None); }
        let LinkState { phase, url } = remote().link().unwrap_or(LinkState { phase: LinkPhase::Off, url: None });
        (named_address().or_else(|| remote().address(own_address(None))), describe(&phase), url)
    }

    /// Makes or ends the link from the bench. It hands out control, so on the instrument itself it
    /// takes the tap that the touch layout checks.
    pub(crate) fn bench_link(&self, make: bool) -> Result<(), String> {
        if !make { remote().end_link(); return Ok(()); }
        if self.viewer { return Err("Open Remote on the scope this window shows".into()); }
        if cfg!(makepad_os) || self.network.local || std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
            return Err("Make the link in the Touch layout: System, Remote".into());
        }
        remote().new_link(own_address(None)).map_err(|e| format!("Browser link: {e}"))
    }
}

impl App {
    /// Marks the page for an update when the section would read differently.
    pub(super) fn tick_browser(&self, cx: &mut Cx) {
        let s = inst(cx);
        if s.focus && !s.network.open { return; }
        if !s.network.open {
            // The System page names an active link.
            let active = remote().link().is_some_and(|l| !matches!(l.phase, LinkPhase::Off | LinkPhase::Expired | LinkPhase::Failed(_)));
            s.dirty |= s.network.browser.active != active;
            s.network.browser.active = active;
            return;
        }
        let LinkState { phase, url } = remote().link().unwrap_or(LinkState { phase: LinkPhase::Off, url: None });
        let (status, state, active) = describe(&phase);
        let address = s.network.browser.address.clone();
        let shown = Shown { address, named: named_address(), link: url, status, state, active };
        if s.network.browser != shown {
            s.network.browser = shown;
            s.dirty = true;
        }
    }

    pub(super) fn show_browser(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>) {
        let address = remote().address(own_address(host_ip));
        let s = inst(cx);
        s.network.browser.address = address;
        // Only the DSO that reads the instrument has its stream to pass on.
        let viewer = s.viewer;
        let Shown { address, named, link, status, state, active } = s.network.browser.clone();
        let foot = if !s.network.link_notice.is_empty() { s.network.link_notice.clone() }
            else { "Valid for 10 min unused · Ends once revoked or closed".into() };
        let (main, other) = match (named, address) {
            (Some(named), Some(address)) => (Some(named), address),
            (None, address) => (address, String::new()),
            (named, None) => (named, String::new()),
        };
        // A viewer has no stream of its own to pass on.
        let (main, link) = if viewer { (None, None) } else { (main, link) };
        for (id, text) in [(ids!(web_url_qr), &main), (ids!(web_link_qr), &link)] {
            if let Some(mut qr) = self.panel.widget(cx, id).borrow_mut::<DsoQrView>() { qr.set_text(cx, text.as_deref()); }
        }
        self.panel.ui(cx)
            .show(id!(web_url_card), main.is_some())
            .show(id!(web_url_empty), main.is_none())
            .show(id!(web_url_other), !viewer && !other.is_empty())
            .show(id!(web_link_card), link.is_some())
            .show(id!(web_link_empty), link.is_none())
            .show(id!(web_link_end), active)
            .enable(id!(web_link_new), !viewer)
            .text(id!(web_url), main.as_deref().unwrap_or(if viewer { "Viewing another scope" } else { "Not served on this network" }))
            .text(id!(web_url_other), other)
            .text(id!(web_url_note), match (&main, viewer) {
                (Some(_), _) => "Scan on the same network to view and control the live scope in any browser.",
                (None, true) => "Open Remote on that scope to share it.",
                (None, false) => "Connect the scope to a network to open it in a browser.",
            })
            .text(id!(web_link_status), status)
            .text(id!(web_link_title), if active { "One browser · any network" } else { "No active link" })
            .text(id!(web_link_state), state)
            .text_or_hide(id!(web_link_url), link.as_deref().map(public_part))
            .text(id!(web_link_new), if active { "New Link" } else { "Show Link" })
            .text(id!(web_link_foot), foot);
    }

    /// On the instrument a link needs a tap on its own screen: it hands out control.
    pub(super) fn browser_click(&self, cx: &mut Cx, id: LiveId) -> bool {
        match id {
            id!(web_link_end) => {
                inst(cx).network.link_notice.clear();
                remote().end_link();
            }
            id!(web_link_new) => {
                let allowed = !inst(cx).network.local || self.accepts_network_tap(cx, id);
                inst(cx).network.link_notice = if !allowed { NEEDS_TAP.into() }
                    else if let Err(error) = remote().new_link(own_address(None)) { format!("Browser link: {error}") }
                    else { String::new() };
            }
            _ => return false,
        }
        edit(cx);
        true
    }
}
