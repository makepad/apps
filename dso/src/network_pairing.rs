//! The pairing section of the network page. Only a local touchscreen tap can admit a
//! paired computer or remove one.
use super::*;
use crate::{
    api_pair,
    lan_api::{self, Pairing, QrState},
    qr_widget::DsoQrView,
};

/// Allow stays off this long after a request appears, so a tap meant for
/// whatever it covered cannot answer it.
const ARM_DELAY: Duration = Duration::from_millis(700);
/// Device rows on screen at once; the rest are a page away.
const ROWS: usize = 4;

/// What this visit to the page has shown.
#[derive(Default)]
pub(super) struct Draft {
    /// The manual pairing's code, once made.
    pub(super) code: Option<String>,
    /// The pairing request on screen, and since when.
    request: Option<(String, Instant)>,
    client_page: usize,
    /// The device of each visible row; empty stands for the manual key.
    rows: Vec<String>,
}
#[derive(Default)]
pub(super) struct State {
    /// Revocations run beside the host status reads.
    task: Option<TaskHandle<Result<(), String>>>,
    /// The last pairing request this page was opened for.
    announced: Option<String>,
}
impl Panel {
    pub(super) fn hide_code(&self) { lan_api::hub().hide_qr(); }
    pub(super) fn pairing_busy(&self) -> bool { self.pairing.task.is_some() }
    pub(super) fn poll_pairing(&mut self) -> bool {
        let Some(finished) = self.pairing.task.as_mut().and_then(|t| t.try_take()) else {
            return false;
        };
        self.pairing.task = None;
        match finished.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(_) => self.draft.pairing.code = None,
            Err(e) => self.notice = e,
        }
        true
    }
    /// Removes one device's access, the manual key (`Some("")`), or all access.
    fn revoke(&mut self, pool: &TaskPool, id: Option<String>) {
        if self.pairing.task.is_some() {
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
            result.map_err(|e| e.to_string())
        });
        match task {
            Ok(task) => self.pairing.task = Some(task),
            Err(e) => self.notice = e.to_string(),
        }
    }
}
impl App {
    /// A new pairing request brings its page up, unless that would take over a
    /// workspace that is driving hardware. The request and the QR code then take
    /// the whole sheet, so both fit the compact display.
    pub(super) fn stage_pairing(&self, cx: &mut Cx) {
        // Runs every frame: ask for no more than the stage.
        let (request, qr) = lan_api::hub().stage(api_pair::now_unix());
        let s = cx.get_global::<Instrument>();
        let busy = s.touch_locked || s.usb_gadget.open || s.audio.open || s.fixture.open;
        if let Some(id) = &request {
            if !busy && s.network.pairing.announced.as_ref() != Some(id) {
                s.network.pairing.announced = Some(id.clone());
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
    pub(super) fn show_pairing(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>, local: bool) {
        self.panel.widget(cx, ids!(pair_section)).set_visible(cx, local);
        if !local {
            return;
        }
        let view = lan_api::hub().snapshot(api_pair::now_unix());
        let p = &mut cx.get_global::<Instrument>().network;
        match &view.prompt {
            Some(prompt) if p.draft.pairing.request.as_ref().is_none_or(|(id, _)| *id != prompt.id) => {
                p.draft.pairing.request = Some((prompt.id.clone(), Instant::now()));
            }
            None => p.draft.pairing.request = None,
            _ => {}
        }
        let armed = p.draft.pairing.request.as_ref().is_some_and(|(_, at)| at.elapsed() >= ARM_DELAY);
        let idle = p.pairing.task.is_none();
        let manual_shown = p.draft.pairing.code.is_some();
        let devices = device_rows(&view);
        let pages = devices.len().div_ceil(ROWS).max(1);
        p.draft.pairing.client_page %= pages;
        let page = p.draft.pairing.client_page;
        let shown: Vec<_> = devices.iter().skip(page * ROWS).take(ROWS).collect();
        p.draft.pairing.rows = shown.iter().map(|(id, _)| id.clone()).collect();

        let address = view.address.or(host_ip);
        let mut labels: Vec<(&[LiveId], String)> = vec![
            (
                ids!(network_api_code),
                p.draft.pairing.code.as_ref().and_then(|s| s.split_once('.'))
                    .map_or_else(String::new, |(pin, key)| format!("TLS pin  {pin}\nAccess key  {key}")),
            ),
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
            (ids!(network_api_code), manual_shown),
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
    pub(super) fn handle_pairing(&self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        let hub = lan_api::hub();
        let request = cx.get_global::<Instrument>().network.draft.pairing.request.clone();
        if clicked(cx, ids!(pair_deny)) {
            if let Some((id, _)) = request {
                hub.deny(&id);
            }
        } else if clicked(cx, ids!(pair_qr_hide)) {
            hub.hide_qr();
        } else if clicked(cx, ids!(pair_more)) {
            cx.get_global::<Instrument>().network.draft.pairing.client_page += 1;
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
                if let Some(device) = p.draft.pairing.rows.get(row).cloned() {
                    p.revoke(&pool, Some(device));
                }
            }
        }
        cx.get_global::<Instrument>().dirty = true;
        true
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
