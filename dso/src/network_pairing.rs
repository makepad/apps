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
    /// workspace that is driving hardware. The request then takes the whole sheet,
    /// so it fits the compact display.
    pub(super) fn stage_pairing(&self, cx: &mut Cx) {
        // Runs every frame: ask for no more than the stage.
        let request = lan_api::hub().stage(api_pair::now_unix());
        let s = inst(cx);
        let busy = s.touch_locked || s.audio.open || s.fixture.open;
        if let Some(id) = &request {
            if !busy && s.network.pairing.announced.as_ref() != Some(id) {
                s.network.pairing.announced = Some(id.clone());
                s.network.draft.review = None;
                s.network.draft.hold = None;
                s.network_menu(true);
                s.dirty = true;
            }
        }
        let staged = s.network.open && s.network.local && request.is_some();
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
    pub(super) fn show_pairing(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>, local: bool, shown: bool) {
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(pair_section), shown);
        if !local {
            ui.show(id!(pair_qr), false)
                .show(id!(pair_actions), false)
                .show(id!(pair_devices), false)
                .show(id!(network_api_code), false)
                .show(id!(pair_none), true)
                .text(id!(network_api_url), "Pairing is done on the scope")
                .text(id!(pair_identity), "Open System → Remote on its touchscreen.")
                .text(id!(pair_none), "A paired laptop or AI reads and controls the scope over HTTPS.");
            return;
        }
        let view = lan_api::hub().snapshot(api_pair::now_unix());
        let p = &mut inst(cx).network;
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
        let code = p.draft.pairing.code.as_ref().and_then(|s| s.split_once('.'))
            .map_or_else(String::new, |(pin, key)| format!("TLS pin  {pin}\nAccess key  {key}"));
        let url = address.map_or_else(|| "Ethernet address unavailable".into(), |ip| format!("https://{ip}:{}", api_pair::PORT));
        let ui = &mut self.panel.ui(cx);
        ui.text(id!(network_api_code), code)
            .text(id!(network_api_url), url)
            .text(id!(pair_none), "No paired devices yet. On your laptop run  dso-ai.py pair  and compare the codes.")
            .text(id!(pair_identity), identity(&view));
        if let Some(prompt) = &view.prompt {
            let queued = match view.queued {
                0 => String::new(),
                n => format!("   ·   {n} more waiting"),
            };
            ui.text(id!(pair_from), format_args!("Pairing request from: {}", prompt.label))
                .text(id!(pair_code), &prompt.code)
                .text(id!(pair_expires), format_args!("Expires in {}{queued}", clock(prompt.remaining)));
            let left = prompt.remaining as f32 / makepad_device_pair::pin::SAS_TTL_SECS as f32;
            ui.at(id!(pair_countdown)).as_view().set_uniform(ui.cx, id!(left), &[left]);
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
            ui.text(id!(pair_qr_title), title).text(id!(pair_qr_hint), hint).text(id!(pair_qr_expires), expires);
        }
        for (i, (row, name, revoke)) in PAIR_ROWS.into_iter().enumerate() {
            let device = shown.get(i);
            ui.show(row, device.is_some()).enable(revoke, idle);
            match device {
                Some((id, label)) if !id.is_empty() => _ = ui.text(name, format_args!("{label}   ·   {}", id.get(..6).unwrap_or(id))),
                Some((_, label)) => _ = ui.text(name, label),
                None => {}
            }
        }
        if let Some(mut qr) = ui.at(id!(pair_qr_view)).borrow_mut::<DsoQrView>() {
            qr.set_matrix(ui.cx, matrix);
        }
        ui.text_or_hide(id!(pair_more), (pages > 1).then(|| format!("More devices   {} of {pages}", page + 1)))
            .show(id!(network_api_code), manual_shown)
            .show(id!(pair_request), view.prompt.is_some())
            .show(id!(pair_qr), view.qr.is_some())
            .show(id!(pair_qr_card), matrix.is_some())
            .show(id!(pair_list), view.qr.is_none())
            .show(id!(pair_actions), true)
            .show(id!(pair_devices), !devices.is_empty() || view.damaged)
            .show(id!(pair_rows_2), shown.len() > 2)
            .show(id!(pair_none), devices.is_empty())
            .enable(id!(pair_allow), armed)
            .enable(id!(network_api_revoke), idle)
            .enable(id!(network_api_pair), !manual_shown);
    }
    /// The pairing page's buttons. Those that grant or remove access need a tap
    /// on the instrument; those that only refuse do not.
    pub(super) fn pairing_click(&self, cx: &mut Cx, id: LiveId) -> bool {
        let hub = lan_api::hub();
        let request = inst(cx).network.draft.pairing.request.clone();
        let row = PAIR_ROWS.iter().position(|(.., revoke)| *revoke == id);
        match id {
            id!(pair_deny) => {
                if let Some((id, _)) = request {
                    hub.deny(&id);
                }
            }
            id!(pair_qr_hide) => hub.hide_qr(),
            id!(pair_more) => inst(cx).network.draft.pairing.client_page += 1,
            _ if row.is_none() && !TAP_BUTTONS.contains(&id) => return false,
            _ if !inst(cx).network.local => return true,
            _ if !self.accepts_network_tap(cx, id) => inst(cx).network.notice = "Tap the key on the scope touchscreen itself".into(),
            _ => {
                let pool = cx.task_pool();
                let p = &mut inst(cx).network;
                p.notice.clear();
                match id {
                    // Answer the request that was on screen, not whichever is oldest now.
                    id!(pair_allow) => if let Some((request, at)) = request {
                        if at.elapsed() >= ARM_DELAY && !hub.approve(&request, api_pair::now_unix()) {
                            p.notice = "That request has expired".into();
                        }
                    }
                    id!(pair_qr_show) | id!(pair_qr_new) => if let Err(e) = hub.show_qr(api_pair::now_unix()) {
                        p.notice = e;
                    }
                    id!(network_api_pair) => if let Err(e) = p.start(&pool, true, || {
                        api_pair::pair(&api_pair::directory())
                            .map(|code| Done::Api(Some(code)))
                            .map_err(|e| e.to_string())
                    }) {
                        p.notice = e;
                    }
                    id!(network_api_revoke) => p.revoke(&pool, None),
                    _ => if let Some(device) = row.and_then(|row| p.draft.pairing.rows.get(row).cloned()) {
                        p.revoke(&pool, Some(device));
                    }
                }
            }
        }
        edit(cx);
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
/// Each device's row, its name and its Revoke button.
const PAIR_ROWS: [(LiveId, LiveId, LiveId); ROWS] = [
    (id!(pair_row_0), id!(pair_name_0), id!(pair_revoke_0)),
    (id!(pair_row_1), id!(pair_name_1), id!(pair_revoke_1)),
    (id!(pair_row_2), id!(pair_name_2), id!(pair_revoke_2)),
    (id!(pair_row_3), id!(pair_name_3), id!(pair_revoke_3)),
];
/// The other buttons that need a tap on the instrument.
const TAP_BUTTONS: [LiveId; 5] =
    [id!(pair_allow), id!(pair_qr_show), id!(pair_qr_new), id!(network_api_pair), id!(network_api_revoke)];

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
