//! The scope's Wi-Fi as MakepadOS offers it: one status text and four requests, none of which
//! waits for the radio. Elsewhere, and on a MakepadOS from before Wi-Fi, there is no port.
use makepad_widgets::makepad_micro_serde::*;
use std::sync::atomic::{compiler_fence, Ordering};

const ENOSPC: isize = -28;
/// The first room for the status text, and the most it may ask for.
const ROOM: usize = 32 << 10;
const ROOM_MAX: usize = 256 << 10;
pub(crate) const PASSPHRASE_MIN: usize = 8;
pub(crate) const PASSPHRASE_MAX: usize = 63;

/// The system's calls. A request answers 0 once it is accepted, or a negative errno.
pub(crate) trait Calls {
    /// Writes the status and returns its length.
    fn status(&self, out: &mut [u8]) -> isize;
    fn scan(&self) -> i32;
    fn connect(&self, ssid: &[u8], passphrase: &[u8], save: bool) -> i32;
    fn disconnect(&self) -> i32;
    fn forget(&self, ssid: &[u8]) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal { Barred, NoRadio, Busy, BadName, BadPassphrase, NeedsPassphrase, Unsupported, OutOfRange, Failed }

impl Refusal {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Barred => "This app may not manage Wi-Fi",
            Self::NoRadio => "The Wi-Fi adapter is not ready",
            Self::Busy => "Wi-Fi is busy. Try again in a moment.",
            Self::BadName => "This network's name cannot be used",
            Self::BadPassphrase => "A password has 8 to 63 characters",
            Self::NeedsPassphrase => "This network needs a password",
            Self::Unsupported => "WEP, WPA/TKIP and Enterprise networks are not supported",
            Self::OutOfRange => "This network is not in range",
            Self::Failed => "The scope could not answer",
        }
    }
    fn of(code: i32) -> Result<(), Self> {
        Err(match code {
            0 => return Ok(()),
            -1 => Self::Barred,
            -11 => Self::Busy,
            -19 => Self::NoRadio,
            _ => Self::Failed,
        })
    }
}

/// A password as it is typed. It stays in one place in memory and is wiped when it goes.
pub(crate) struct Passphrase { bytes: [u8; PASSPHRASE_MAX], len: usize }

impl Default for Passphrase {
    fn default() -> Self { Self { bytes: [0; PASSPHRASE_MAX], len: 0 } }
}

impl Passphrase {
    /// Takes one more character; whether it could. WPA passwords are printable ASCII.
    pub(crate) fn push(&mut self, c: char) -> bool {
        if !(' '..='~').contains(&c) || self.len == PASSPHRASE_MAX { return false; }
        self.bytes[self.len] = c as u8;
        self.len += 1;
        true
    }
    pub(crate) fn pop(&mut self) {
        self.len = self.len.saturating_sub(1);
        if let Some(b) = self.bytes.get_mut(self.len) { *b = 0; }
    }
    pub(crate) fn clear(&mut self) {
        self.bytes.fill(0);
        // Keeps the compiler from dropping a write that nothing reads.
        std::hint::black_box(&mut self.bytes);
        compiler_fence(Ordering::SeqCst);
        self.len = 0;
    }
    pub(crate) fn len(&self) -> usize { self.len }
    pub(crate) fn is_complete(&self) -> bool { self.len >= PASSPHRASE_MIN }
    pub(crate) fn bytes(&self) -> &[u8] { &self.bytes[..self.len] }
    pub(crate) fn text(&self) -> &str { std::str::from_utf8(self.bytes()).unwrap_or("") }
}

impl Drop for Passphrase {
    fn drop(&mut self) { self.clear(); }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    NoAdapter, UnsupportedHw, MissingFirmware, MissingPhyProfile, Ready, Scanning, Connecting, Connected, Error,
}

impl State {
    pub(crate) const ALL: [(&'static str, Self); 9] = [
        ("no_adapter", Self::NoAdapter), ("unsupported_hw", Self::UnsupportedHw), ("missing_firmware", Self::MissingFirmware),
        ("missing_phy_profile", Self::MissingPhyProfile), ("ready", Self::Ready), ("scanning", Self::Scanning),
        ("connecting", Self::Connecting), ("connected", Self::Connected), ("error", Self::Error),
    ];
    /// Whether the radio takes requests.
    pub(crate) fn is_operational(self) -> bool {
        matches!(self, Self::Ready | Self::Scanning | Self::Connecting | Self::Connected)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Uplink { Both, Ethernet, Wifi, None }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Security {
    Open, Wpa2, Wpa3, Wpa2Wpa3, Unsupported,
    /// A saved network that is not in range.
    Unheard,
}

impl Security {
    fn parse(name: &str) -> Self {
        match name {
            "Open" => Self::Open,
            "WPA2" => Self::Wpa2,
            "WPA3" => Self::Wpa3,
            "WPA2/WPA3" => Self::Wpa2Wpa3,
            _ => Self::Unsupported,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Wpa2 => "WPA2",
            Self::Wpa3 => "WPA3",
            Self::Wpa2Wpa3 => "WPA2/3",
            Self::Unsupported => "Unsupported",
            Self::Unheard => "Not in range",
        }
    }
    pub(crate) fn takes_passphrase(self) -> bool { matches!(self, Self::Wpa2 | Self::Wpa3 | Self::Wpa2Wpa3) }
}

#[derive(Clone, Debug, PartialEq, DeJson)]
struct WireNetwork { ssid: String, bssid: String, channel: i32, band: String, rssi_dbm: Option<i32>, security: String, saved: bool, connected: bool }

#[derive(Clone, Debug, PartialEq, DeJson)]
struct WireStatus {
    state: String, vid: String, pid: String, chip_cut: String, rfe_type: Option<i32>, fw_path: String, phy_path: String,
    ssid: String, bssid: String, channel: Option<i32>, rssi_dbm: Option<i32>, ipv4: String, eth_ipv4: Option<String>, active_uplink: String,
    error: String, saved_ssids: Vec<String>, networks: Vec<WireNetwork>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Network {
    pub ssid: String,
    pub channel: i32,
    pub band: &'static str,
    pub rssi_dbm: Option<i32>,
    pub security: Security,
    pub saved: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub state: State,
    pub vid: String,
    pub pid: String,
    pub chip_cut: String,
    pub rfe_type: Option<i32>,
    pub fw_path: String,
    pub phy_path: String,
    pub ssid: String,
    pub channel: Option<i32>,
    pub rssi_dbm: Option<i32>,
    /// The address on Wi-Fi, and the one on Ethernet: empty without a lease, and on a system that
    /// does not tell.
    pub ipv4: String,
    pub eth_ipv4: String,
    pub uplink: Uplink,
    pub error: String,
    /// The connected network first and then by signal, one entry for each name and security; last
    /// the saved ones out of range.
    pub networks: Vec<Network>,
}

pub(crate) fn band_of(channel: i32) -> &'static str { if channel > 14 { "5G" } else { "2.4G" } }

impl Status {
    /// `None` for a text this app does not know how to read.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let wire = WireStatus::deserialize_json_lenient(text).ok()?;
        let state = State::ALL.iter().find(|(name, _)| *name == wire.state)?.1;
        let mut networks: Vec<Network> = Vec::with_capacity(wire.networks.len());
        let mut found: Vec<_> = wire.networks.into_iter().map(|n| Network {
            band: match n.band.as_str() { "5GHz" => "5G", "2.4GHz" => "2.4G", _ => band_of(n.channel) },
            ssid: n.ssid, channel: n.channel, rssi_dbm: n.rssi_dbm, security: Security::parse(&n.security), saved: n.saved, connected: n.connected,
        }).collect();
        found.sort_by_key(|n| (!n.connected, std::cmp::Reverse(n.rssi_dbm)));
        // A network of several access points is one choice: the system picks among them by name.
        for n in found {
            if !networks.iter().any(|own| own.ssid == n.ssid && own.security == n.security) { networks.push(n); }
        }
        for ssid in wire.saved_ssids {
            if networks.iter().any(|n| n.ssid == ssid) { continue; }
            networks.push(Network { ssid, channel: 0, band: "", rssi_dbm: None, security: Security::Unheard, saved: true, connected: false });
        }
        Some(Self {
            state, vid: wire.vid, pid: wire.pid, chip_cut: wire.chip_cut, rfe_type: wire.rfe_type, fw_path: wire.fw_path,
            phy_path: wire.phy_path, ssid: wire.ssid, channel: wire.channel, rssi_dbm: wire.rssi_dbm, ipv4: wire.ipv4, eth_ipv4: wire.eth_ipv4.unwrap_or_default(),
            uplink: match wire.active_uplink.as_str() { "both" => Uplink::Both, "ethernet" => Uplink::Ethernet, "wifi" => Uplink::Wifi, _ => Uplink::None },
            error: wire.error, networks,
        })
    }
}

/// The system's Wi-Fi, and the last status text it gave.
pub(crate) struct Port { calls: Box<dyn Calls>, room: Vec<u8>, len: usize }

impl Port {
    pub(crate) fn find() -> Option<Self> { system::calls().map(Self::new) }
    pub(crate) fn new(calls: Box<dyn Calls>) -> Self { Self { calls, room: Vec::new(), len: 0 } }

    /// The status when it changed since the last call.
    pub(crate) fn poll(&mut self) -> Result<Option<Status>, Refusal> {
        let mut size = self.room.len().max(ROOM);
        loop {
            let mut room = vec![0; size];
            let code = self.calls.status(&mut room);
            if code == ENOSPC && size < ROOM_MAX { size *= 2; continue; }
            let Ok(len) = usize::try_from(code) else {
                Refusal::of(code as i32)?;
                return Err(Refusal::Failed);
            };
            let text = room.get(..len).ok_or(Refusal::Failed)?;
            if self.room.get(..self.len) == Some(text) && self.len > 0 { return Ok(None); }
            let status = std::str::from_utf8(text).ok().and_then(Status::parse).ok_or(Refusal::Failed)?;
            (self.room, self.len) = (room, len);
            return Ok(Some(status));
        }
    }
    pub(crate) fn scan(&self) -> Result<(), Refusal> { Refusal::of(self.calls.scan()) }
    pub(crate) fn disconnect(&self) -> Result<(), Refusal> { Refusal::of(self.calls.disconnect()) }
    pub(crate) fn forget(&self, ssid: &str) -> Result<(), Refusal> {
        check_name(ssid)?;
        Refusal::of(self.calls.forget(ssid.as_bytes()))
    }
    /// Without a passphrase the system uses the saved one, or joins an open network.
    pub(crate) fn connect(&self, network: &Network, passphrase: Option<&Passphrase>, save: bool) -> Result<(), Refusal> {
        check_name(&network.ssid)?;
        let bytes = match (network.security, passphrase) {
            (Security::Unsupported, _) => return Err(Refusal::Unsupported),
            (Security::Unheard, _) => return Err(Refusal::OutOfRange),
            (Security::Open, _) => &[][..],
            (_, Some(p)) if p.is_complete() => p.bytes(),
            (_, Some(_)) => return Err(Refusal::BadPassphrase),
            (_, None) if network.saved => &[],
            (_, None) => return Err(Refusal::NeedsPassphrase),
        };
        Refusal::of(self.calls.connect(network.ssid.as_bytes(), bytes, save))
    }
}

fn check_name(ssid: &str) -> Result<(), Refusal> {
    // A name that is not UTF-8 arrives with U+FFFD, three bytes for each bad one. The system
    // knows it by that text, but takes no more than 32 bytes.
    if (1..=32).contains(&ssid.len()) { Ok(()) } else { Err(Refusal::BadName) }
}

#[cfg(makepad_os)]
mod system {
    use super::Calls;
    use std::ffi::{c_char, c_void, CStr};

    struct Host {
        status: unsafe extern "C" fn(*mut u8, usize) -> isize,
        scan: unsafe extern "C" fn() -> i32,
        connect: unsafe extern "C" fn(*const u8, usize, *const u8, usize, u8) -> i32,
        disconnect: unsafe extern "C" fn() -> i32,
        forget: unsafe extern "C" fn(*const u8, usize) -> i32,
    }

    /// Looked up by name, so the scope also runs on an image from before Wi-Fi.
    fn symbol(name: &CStr) -> Option<*mut c_void> {
        extern "C" { fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void; }
        // SAFETY: dlsym takes any handle on MakepadOS and a C string.
        let entry = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        (!entry.is_null()).then_some(entry)
    }

    pub(super) fn calls() -> Option<Box<dyn Calls>> {
        let (status, scan) = (symbol(c"__mkp_wifi_status")?, symbol(c"__mkp_wifi_scan")?);
        let (connect, disconnect) = (symbol(c"__mkp_wifi_connect")?, symbol(c"__mkp_wifi_disconnect")?);
        let forget = symbol(c"__mkp_wifi_forget")?;
        // SAFETY: relax_host's wifi_host registers these names only for functions of these types.
        let host = unsafe {
            Host {
                status: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut u8, usize) -> isize>(status),
                scan: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(scan),
                connect: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const u8, usize, *const u8, usize, u8) -> i32>(connect),
                disconnect: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(disconnect),
                forget: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const u8, usize) -> i32>(forget),
            }
        };
        Some(Box::new(host))
    }

    impl Calls for Host {
        fn status(&self, out: &mut [u8]) -> isize {
            // SAFETY: `out` is valid for its whole length.
            unsafe { (self.status)(out.as_mut_ptr(), out.len()) }
        }
        fn scan(&self) -> i32 {
            // SAFETY: takes nothing.
            unsafe { (self.scan)() }
        }
        fn connect(&self, ssid: &[u8], passphrase: &[u8], save: bool) -> i32 {
            // SAFETY: both slices are valid for their lengths, and the host copies them.
            unsafe { (self.connect)(ssid.as_ptr(), ssid.len(), passphrase.as_ptr(), passphrase.len(), u8::from(save)) }
        }
        fn disconnect(&self) -> i32 {
            // SAFETY: takes nothing.
            unsafe { (self.disconnect)() }
        }
        fn forget(&self, ssid: &[u8]) -> i32 {
            // SAFETY: the slice is valid for its length, and the host copies it.
            unsafe { (self.forget)(ssid.as_ptr(), ssid.len()) }
        }
    }
}

#[cfg(all(target_arch = "wasm32", not(makepad_os)))]
mod system {
    pub(super) fn calls() -> Option<Box<dyn super::Calls>> { None }
}

/// A computer has no such Wi-Fi. `MAKEPAD_DSO_WIFI_MOCK` names a state to show the page in.
#[cfg(not(any(makepad_os, target_arch = "wasm32")))]
mod system {
    pub(super) fn calls() -> Option<Box<dyn super::Calls>> {
        let scene = std::env::var("MAKEPAD_DSO_WIFI_MOCK").ok()?;
        Some(Box::new(super::mock::Mock::scene(&scene)?))
    }
}

/// An adapter that exists only in memory, for the tests and for a look at the page.
#[cfg(not(any(makepad_os, target_arch = "wasm32")))]
#[path = "wifi_mock.rs"]
pub(crate) mod mock;

#[cfg(test)]
mod tests {
    use super::*;

    const CONNECTED: &str = r#"{"state":"connected","vid":"2357","pid":"012d","chip_cut":"D","rfe_type":2,
        "fw_path":"/firmware/rtw88/rtw8822b_fw.bin","phy_path":"/firmware/rtw88/rtw8822b_phy.bin",
        "ssid":"Example","bssid":"02:00:00:00:00:ab","channel":36,"rssi_dbm":-51,"ipv4":"192.0.2.7",
        "active_uplink":"wifi","error":"","saved_ssids":["Example"],
        "networks":[{"ssid":"Example","bssid":"02:00:00:00:00:ab","channel":36,"band":"5GHz","rssi_dbm":-51,"security":"WPA2","saved":true,"connected":true}]}"#;

    /// Answers one text, and refuses less room than it needs.
    struct Text { json: String, code: i32 }
    impl Calls for Text {
        fn status(&self, out: &mut [u8]) -> isize {
            if self.code != 0 { return self.code as isize; }
            let Some(room) = out.get_mut(..self.json.len()) else { return ENOSPC; };
            room.copy_from_slice(self.json.as_bytes());
            room.len() as isize
        }
        fn scan(&self) -> i32 { self.code }
        fn connect(&self, _: &[u8], _: &[u8], _: bool) -> i32 { self.code }
        fn disconnect(&self) -> i32 { self.code }
        fn forget(&self, _: &[u8]) -> i32 { self.code }
    }
    fn port(json: &str, code: i32) -> Port { Port::new(Box::new(Text { json: json.into(), code })) }

    #[test]
    fn the_hosts_own_example_reads_in_every_state() {
        let s = Status::parse(CONNECTED).unwrap();
        assert_eq!((s.state, s.uplink, s.rfe_type, s.channel, s.rssi_dbm), (State::Connected, Uplink::Wifi, Some(2), Some(36), Some(-51)));
        assert_eq!((s.vid.as_str(), s.pid.as_str(), s.chip_cut.as_str(), s.ipv4.as_str()), ("2357", "012d", "D", "192.0.2.7"));
        // A system from before `eth_ipv4` reads like one without a wired address.
        assert_eq!(s.eth_ipv4, "");
        let wired = CONNECTED.replace(r#""active_uplink""#, r#""eth_ipv4":"198.51.100.7","active_uplink""#);
        assert_eq!(Status::parse(&wired).unwrap().eth_ipv4, "198.51.100.7");
        assert_eq!((s.networks[0].security, s.networks[0].band, s.networks[0].saved), (Security::Wpa2, "5G", true));
        for (name, uplink) in [("both", Uplink::Both), ("ethernet", Uplink::Ethernet), ("none", Uplink::None)] {
            assert_eq!(Status::parse(&CONNECTED.replace(r#""wifi""#, &format!("\"{name}\""))).unwrap().uplink, uplink);
        }
        for (name, state) in State::ALL {
            let text = CONNECTED.replace(r#""state":"connected""#, &format!(r#""state":"{name}""#));
            assert_eq!(Status::parse(&text).unwrap().state, state);
        }
        assert_eq!(State::ALL.iter().filter(|(_, s)| s.is_operational()).count(), 4);
        for bad in ["", "{}", "{\"state\":\"connected\"}", &CONNECTED.replace(r#""connected","vid""#, r#""asleep","vid""#)] {
            assert!(Status::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn unknown_numbers_and_empty_texts_are_no_values() {
        let text = r#"{"state":"no_adapter","vid":"","pid":"","chip_cut":"","rfe_type":null,"fw_path":"/a","phy_path":"/b","ssid":"","bssid":"",
            "channel":null,"rssi_dbm":null,"ipv4":"","active_uplink":"none","error":"Say \"no\" \u007f","saved_ssids":[],"networks":[],"later":[1,{}]}"#;
        let s = Status::parse(text).unwrap();
        assert_eq!((s.rfe_type, s.channel, s.rssi_dbm, s.uplink), (None, None, None, Uplink::None));
        assert!(s.networks.is_empty());
        assert_eq!(s.error, "Say \"no\" \u{7f}");
    }

    fn entry(ssid: &str, rssi: &str, security: &str, connected: bool) -> String {
        format!(r#"{{"ssid":"{ssid}","bssid":"02:00:00:00:00:01","channel":6,"band":"2.4GHz","rssi_dbm":{rssi},"security":"{security}","saved":false,"connected":{connected}}}"#)
    }
    fn with_networks(list: &[String]) -> String {
        let (head, _) = CONNECTED.split_once(r#""networks":["#).unwrap();
        format!(r#"{head}"networks":[{}]}}"#, list.join(","))
    }

    #[test]
    fn networks_come_connected_first_then_by_signal_and_once_each() {
        let text = with_networks(&[entry("Far", "null", "Open", false), entry("Near", "-40", "WPA3", false), entry("Mesh", "-70", "WPA2", false),
            entry("Mesh", "-50", "WPA2", false), entry("Mesh", "-60", "Open", false), entry("Own", "-80", "WPA2/WPA3", true), entry("Old", "-45", "WEP", false)]);
        let s = Status::parse(&text).unwrap();
        let list: Vec<_> = s.networks.iter().map(|n| (n.ssid.as_str(), n.rssi_dbm, n.security)).collect();
        assert_eq!(list, [("Own", Some(-80), Security::Wpa2Wpa3), ("Near", Some(-40), Security::Wpa3), ("Old", Some(-45), Security::Unsupported),
            ("Mesh", Some(-50), Security::Wpa2), ("Mesh", Some(-60), Security::Open), ("Far", None, Security::Open),
            // Saved, and in no scan: it can still be forgotten.
            ("Example", None, Security::Unheard)]);
        assert!(s.networks.last().unwrap().saved);
    }

    #[test]
    fn a_long_status_gets_more_room_up_to_the_limit() {
        let many: Vec<_> = (0..700).map(|i| entry(&format!("Network {i}"), "-60", "WPA2", false)).collect();
        let text = with_networks(&many);
        assert!(text.len() > 2 * ROOM && text.len() < ROOM_MAX);
        let mut p = port(&text, 0);
        assert_eq!(p.poll().unwrap().unwrap().networks.len(), 701);
        // The same text again is no news, and asks with the room it needed before.
        assert_eq!(p.poll(), Ok(None));
        assert_eq!(p.room.len(), 4 * ROOM);
        let mut p = port(&" ".repeat(ROOM_MAX + 1), 0);
        assert_eq!(p.poll(), Err(Refusal::Failed));
        assert_eq!(port("not json", 0).poll(), Err(Refusal::Failed));
        for (code, why) in [(-1, Refusal::Barred), (-19, Refusal::NoRadio), (-22, Refusal::Failed)] {
            assert_eq!(port("", code).poll(), Err(why));
        }
        assert_eq!((port("", -11).scan(), port("", 0).disconnect()), (Err(Refusal::Busy), Ok(())));
    }

    #[test]
    fn only_names_and_passphrases_the_radio_takes_reach_it() {
        let network = |ssid: &str, security, saved| Network { ssid: ssid.into(), channel: 1, band: "2.4G", rssi_dbm: None, security, saved, connected: false };
        let typed = |text: &str| { let mut p = Passphrase::default(); for c in text.chars() { p.push(c); } p };
        let p = port("", 0);
        let wpa = network("Lab", Security::Wpa2, false);
        assert_eq!(p.connect(&wpa, None, true), Err(Refusal::NeedsPassphrase));
        for text in ["", "1234567"] { assert_eq!(p.connect(&wpa, Some(&typed(text)), true), Err(Refusal::BadPassphrase)); }
        for text in ["12345678", &"x".repeat(63)] { assert_eq!(p.connect(&wpa, Some(&typed(text)), true), Ok(())); }
        assert_eq!(p.connect(&network("Lab", Security::Wpa3, true), None, true), Ok(()));
        assert_eq!(p.connect(&network("Lab", Security::Open, false), None, true), Ok(()));
        assert_eq!(p.connect(&network("Lab", Security::Unsupported, true), None, true), Err(Refusal::Unsupported));
        assert_eq!(p.connect(&network("Lab", Security::Unheard, true), None, true), Err(Refusal::OutOfRange));
        for (len, ok) in [(0, false), (1, true), (32, true), (33, false)] {
            let name = "n".repeat(len);
            assert_eq!(p.connect(&network(&name, Security::Open, false), None, true).is_ok(), ok);
            assert_eq!(p.forget(&name).is_ok(), ok);
        }
    }

    #[test]
    fn a_passphrase_takes_printable_ascii_and_leaves_nothing_behind() {
        let mut p = Passphrase::default();
        for c in ['\n', 'é', '\u{7f}', '\0'] { assert!(!p.push(c)); }
        for _ in 0..PASSPHRASE_MAX { assert!(p.push('~')); }
        assert!(!p.push('x') && p.len() == PASSPHRASE_MAX);
        p.pop();
        assert_eq!(p.bytes[PASSPHRASE_MAX - 1], 0);
        p.clear();
        assert!(p.len() == 0 && p.bytes == [0; PASSPHRASE_MAX] && p.text().is_empty());
        p.pop();
        assert_eq!(p.len(), 0);
    }
}
