use super::{band_of, Calls};
use std::{cell::{Cell, RefCell}, fmt::Write};

#[derive(Clone)]
struct Seen { ssid: &'static str, channel: i32, rssi: i32, security: &'static str }

const SEEN: [Seen; 9] = [
    Seen { ssid: "Workshop", channel: 36, rssi: -51, security: "WPA2/WPA3" },
    Seen { ssid: "Bench 2", channel: 6, rssi: -58, security: "WPA2" },
    Seen { ssid: "Lab guest", channel: 11, rssi: -63, security: "Open" },
    Seen { ssid: "Upstairs", channel: 100, rssi: -66, security: "WPA3" },
    Seen { ssid: "Printer hall with a very long na", channel: 1, rssi: -71, security: "WPA2" },
    Seen { ssid: "Office", channel: 44, rssi: -74, security: "Unsupported" },
    Seen { ssid: "Café", channel: 6, rssi: -78, security: "WPA2" },
    Seen { ssid: "Workshop", channel: 1, rssi: -80, security: "WPA2/WPA3" },
    Seen { ssid: "Garden", channel: 13, rssi: -88, security: "WPA2/WPA3" },
];

/// What was last asked to connect: the name, the passphrase's length, and whether to save it.
pub(crate) type Asked = (String, usize, bool);

pub(crate) struct Mock {
    state: Cell<&'static str>,
    ssid: RefCell<String>,
    saved: RefCell<Vec<String>>,
    pub(crate) asked: RefCell<Option<Asked>>,
    error: Cell<&'static str>,
    /// How often the status was read, and the reading at which a scan or a connection is done.
    pub(crate) reads: Cell<u32>,
    done: Cell<u32>,
    ethernet: bool,
}

impl Mock {
    /// The names `MAKEPAD_DSO_WIFI_MOCK` takes.
    pub(crate) fn scene(name: &str) -> Option<Self> {
        let state = match name {
            "connected" | "both" => "connected",
            "ready" | "ethernet" => "ready",
            "no_adapter" => "no_adapter",
            "unsupported" => "unsupported_hw",
            "missing_firmware" => "missing_firmware",
            "missing_phy" => "missing_phy_profile",
            "error" => "error",
            _ => return None,
        };
        let on = state == "connected";
        Some(Self {
            state: Cell::new(state), ssid: RefCell::new(if on { "Workshop".into() } else { String::new() }),
            saved: RefCell::new(vec!["Workshop".into(), "Upstairs".into(), "Field van".into()]), asked: RefCell::new(None),
            error: Cell::new(if state == "error" { "The adapter stopped answering. Trying again." } else { "" }),
            reads: Cell::new(0), done: Cell::new(0), ethernet: matches!(name, "ethernet" | "both"),
        })
    }

    fn radio(&self) -> bool { matches!(self.state.get(), "ready" | "scanning" | "connecting" | "connected") }

    fn begin(&self, state: &'static str) {
        self.state.set(state);
        self.done.set(self.reads.get() + 3);
    }

    /// A scan and a connection take a few readings, as they take a while on the radio.
    fn advance(&self) {
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() < self.done.get() { return; }
        match self.state.get() {
            "scanning" => self.state.set(if self.ssid.borrow().is_empty() { "ready" } else { "connected" }),
            "connecting" => {
                self.state.set("connected");
                if let Some((ssid, _, true)) = &*self.asked.borrow() {
                    let mut saved = self.saved.borrow_mut();
                    if !saved.contains(ssid) { saved.push(ssid.clone()); }
                }
            }
            _ => {}
        }
    }

    fn json(&self) -> String {
        let (state, ssid) = (self.state.get(), self.ssid.borrow());
        let saved = self.saved.borrow();
        let on = state == "connected";
        let own = SEEN.iter().find(|n| n.ssid == *ssid);
        let (vid, pid) = match state { "no_adapter" => ("", ""), "unsupported_hw" => ("0bda", "8179"), _ => ("2357", "012d") };
        let cut = if matches!(state, "no_adapter" | "unsupported_hw") { "" } else { "D" };
        let rfe = if self.radio() || state == "missing_phy_profile" { "2" } else { "null" };
        let number = |v: Option<i32>| v.map_or("null".to_owned(), |v| v.to_string());
        let uplink = match (self.ethernet, on) { (true, true) => "both", (true, false) => "ethernet", (false, true) => "wifi", _ => "none" };
        let mut o = format!(
            r#"{{"state":"{state}","vid":"{vid}","pid":"{pid}","chip_cut":"{cut}","rfe_type":{rfe},"fw_path":"/firmware/rtw88/rtw8822b_fw.bin","phy_path":"/firmware/rtw88/rtw8822b_phy.bin","ssid":"{ssid}","bssid":"","channel":{},"rssi_dbm":{},"ipv4":"{}","eth_ipv4":"{}","active_uplink":"{uplink}","error":"{}","saved_ssids":["#,
            number(own.map(|n| n.channel)), number(own.map(|n| n.rssi)), if on { "192.0.2.7" } else { "" },
            if self.ethernet { "198.51.100.7" } else { "" }, self.error.get());
        let names: Vec<_> = saved.iter().map(|s| format!("\"{s}\"")).collect();
        let _ = write!(o, "{}],\"networks\":[", names.join(","));
        if self.radio() {
            for (i, n) in SEEN.iter().enumerate() {
                let band = if band_of(n.channel) == "5G" { "5GHz" } else { "2.4GHz" };
                let connected = on && own.is_some_and(|own| std::ptr::eq(own, n));
                let _ = write!(o, r#"{}{{"ssid":"{}","bssid":"02:00:00:00:00:{i:02x}","channel":{},"band":"{band}","rssi_dbm":{},"security":"{}","saved":{},"connected":{connected}}}"#,
                    if i > 0 { "," } else { "" }, n.ssid, n.channel, n.rssi, n.security, saved.iter().any(|s| s == n.ssid));
            }
        }
        o.push_str("]}");
        o
    }
}

impl Calls for Mock {
    fn status(&self, out: &mut [u8]) -> isize {
        self.advance();
        let text = self.json();
        let Some(room) = out.get_mut(..text.len()) else { return -28; };
        room.copy_from_slice(text.as_bytes());
        room.len() as isize
    }
    fn scan(&self) -> i32 {
        if !self.radio() { return -19; }
        self.begin("scanning");
        0
    }
    fn connect(&self, ssid: &[u8], passphrase: &[u8], save: bool) -> i32 {
        if !self.radio() { return -19; }
        if !(1..=32).contains(&ssid.len()) || !matches!(passphrase.len(), 0 | 8..=63) { return -22; }
        let Ok(name) = std::str::from_utf8(ssid) else { return -22; };
        *self.ssid.borrow_mut() = name.into();
        *self.asked.borrow_mut() = Some((name.into(), passphrase.len(), save));
        self.begin("connecting");
        0
    }
    fn disconnect(&self) -> i32 {
        if !self.radio() { return -19; }
        self.ssid.borrow_mut().clear();
        self.state.set("ready");
        0
    }
    fn forget(&self, ssid: &[u8]) -> i32 {
        self.saved.borrow_mut().retain(|s| s.as_bytes() != ssid);
        if self.ssid.borrow().as_bytes() == ssid { return self.disconnect(); }
        0
    }
}
