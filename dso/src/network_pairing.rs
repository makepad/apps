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
    }
    pub(super) fn pairing_state(&self, cx: &mut Cx, host_ip: Option<Ipv4Addr>) -> PairingState {
        let p = &mut cx.get_global::<Instrument>().network;
        if !p.local { return Default::default(); }
        let view = lan_api::hub().snapshot(api_pair::now_unix());
        let draft = &mut p.draft.pairing;
        match &view.prompt {
            Some(prompt) if draft.request.as_ref().is_none_or(|(id, _)| *id != prompt.id) => {
                draft.request = Some((prompt.id.clone(), Instant::now()));
            }
            None => draft.request = None,
            _ => {}
        }
        let devices = device_rows(&view);
        let pages = devices.len().div_ceil(ROWS).max(1);
        draft.client_page %= pages;
        let shown: Vec<_> = devices.iter().skip(draft.client_page * ROWS).take(ROWS).collect();
        draft.rows = shown.iter().map(|(id, _)| id.clone()).collect();
        let device = |row: usize| shown.get(row).map(|(id, label)| if id.is_empty() { label.as_str().into() }
            else { format!("{label}   ·   {}", id.get(..6).unwrap_or(id)).into() });
        let prompt = view.prompt.as_ref();
        let (qr, matrix, remaining) = match &view.qr {
            Some(QrState::Live { matrix, remaining, .. }) => (Some("live"), Some(matrix), Some(*remaining)),
            Some(QrState::Used) => (Some("used"), None, None),
            Some(QrState::LockedOut) => (Some("locked"), None, None),
            Some(QrState::Expired) => (Some("expired"), None, None),
            None => (None, None, None),
        };
        let state = PairingState {
            shown: true,
            request: prompt.is_some(),
            from: prompt.map_or_else(|| "".into(), |prompt| format!("Pairing request from: {}", prompt.label).into()),
            code: prompt.map_or("", |prompt| &prompt.code).into(),
            expires: prompt.map_or_else(|| "".into(), |prompt| {
                let queued = if view.queued == 0 { String::new() } else { format!("   ·   {} more waiting", view.queued) };
                format!("Expires in {}{queued}", clock(prompt.remaining)).into()
            }),
            left: prompt.map_or(0., |prompt| prompt.remaining as f64 / makepad_device_pair::pin::SAS_TTL_SECS as f64),
            armed: draft.request.as_ref().is_some_and(|(_, at)| at.elapsed() >= ARM_DELAY),
            qr,
            qr_expires: remaining.map_or_else(|| "".into(), |left| format!("Code valid for {}", clock(left)).into()),
            key_shown: draft.code.is_some(),
            idle: p.pairing.task.is_none(),
            address: view.address.or(host_ip).map_or_else(|| "Ethernet address unavailable".into(), |ip| format!("https://{ip}:{}", api_pair::PORT).into()),
            identity: identity(&view).into(),
            device1: device(0),
            device2: device(1),
            device3: device(2),
            device4: device(3),
            more: (pages > 1).then(|| format!("More devices   {} of {pages}", draft.client_page + 1).into()),
            revocable: !devices.is_empty() || view.damaged,
        };
        let key = draft.code.as_ref().and_then(|s| s.split_once('.'))
            .map_or_else(String::new, |(pin, key)| format!("TLS pin  {pin}\nAccess key  {key}"));
        self.panel.label(cx, ids!(network_api_code)).set_text(cx, &key);
        if let Some(mut code) = self.panel.widget(cx, ids!(pair_qr_view)).borrow_mut::<DsoQrView>() { code.set_matrix(cx, matrix); }
        state
    }
    /// Those that grant or remove access need a tap on the instrument; those that only refuse
    /// do not.
    pub(super) fn pairing_command(&self, cx: &mut Cx, cmd: &NetworkCmd) {
        use NetworkCmd as C;
        let hub = lan_api::hub();
        if cmd.tapped().is_some() && (!self.accepts_network_tap(cx, cmd) || !cx.get_global::<Instrument>().network.local) { return; }
        let pool = cx.task_pool();
        let p = &mut cx.get_global::<Instrument>().network;
        if cmd.tapped().is_some() { p.notice.clear(); }
        // Answer the request that was on screen, not whichever is oldest now.
        let request = p.draft.pairing.request.clone();
        match cmd {
            C::Deny => if let Some((id, _)) = request { hub.deny(&id); },
            C::Allow => if let Some((id, at)) = request {
                if at.elapsed() >= ARM_DELAY && !hub.approve(&id, api_pair::now_unix()) { p.notice = "That request has expired".into(); }
            },
            C::HideCode => hub.hide_qr(),
            C::ShowCode | C::NewCode => if let Err(e) = hub.show_qr(api_pair::now_unix()) { p.notice = e; },
            C::ManualKey => if let Err(e) = p.start(&pool, true, || {
                api_pair::pair(&api_pair::directory()).map(|code| Done::Api(Some(code))).map_err(|e| e.to_string())
            }) { p.notice = e; },
            C::RevokeAll => p.revoke(&pool, None),
            &C::Revoke(row) => if let Some(device) = p.draft.pairing.rows.get(row as usize).cloned() { p.revoke(&pool, Some(device)); },
            C::MoreDevices => p.draft.pairing.client_page += 1,
            _ => (),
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
