//! The device's security phrase: six words (or 64 hex digits) that sign its updates and admit a
//! computer to its HTTPS API. MakepadOS keeps it; elsewhere there is none.
use makepad_network::tls;
use makepad_os_core::{kdf::hmac_sha256, ota_phrase::{canonicalize_ota_key_text, OtaKeyText}};
use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};

/// The room a key text needs.
const ROOM: usize = 64;
/// These keep what the API derives from the key apart from everything the key signs.
const PROOF_DOMAIN: &[u8] = b"makepad-dso-phrase-proof-v1";
const TOKEN_DOMAIN: &[u8] = b"makepad-dso-phrase-token-v1";

type Call = fn(&mut [u8; ROOM]) -> i32;

/// The system's calls: each writes the key text and returns its length, or a negative errno.
#[derive(Clone, Copy)]
pub(crate) struct Port { pub read: Call, pub rotate: Call }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal { Barred, NoKey, NoRandom, Busy, Failed }

impl Refusal {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Barred => "This app may not manage the phrase",
            Self::NoKey => "No phrase in this scope's store. Rotate makes one.",
            Self::NoRandom => "The hardware random numbers are unavailable",
            Self::Busy => "An update is running. Try again when it is done.",
            Self::Failed => "The scope could not answer",
        }
    }
}

fn ask(call: Call) -> Result<OtaKeyText, Refusal> {
    let mut room = [0; ROOM];
    let code = call(&mut room);
    let text = usize::try_from(code).ok().and_then(|n| room.get(..n))
        .and_then(|text| std::str::from_utf8(text).ok()).and_then(canonicalize_ota_key_text);
    room.fill(0);
    text.ok_or(match code { -1 => Refusal::Barred, -2 => Refusal::NoKey, -6 => Refusal::NoRandom, -16 => Refusal::Busy, _ => Refusal::Failed })
}

impl Port {
    /// The system's port; none on a computer and on a MakepadOS from before the phrase.
    pub(crate) fn find() -> Option<Self> { system::port() }
    pub(crate) fn read(self) -> Result<OtaKeyText, Refusal> { ask(self.read) }
    /// Replaces the phrase. Takes a good part of a second.
    pub(crate) fn rotate(self) -> Result<OtaKeyText, Refusal> { ask(self.rotate) }

    /// Whether `bearer` is the phrase, in any spelling, or the token made from it.
    pub(crate) fn admits(self, bearer: &str) -> bool {
        // A stranger's text never costs a key derivation: the texts are compared, and the token
        // is made once for each phrase.
        let Some(given) = canonicalize_ota_key_text(bearer) else { return false; };
        let Ok(own) = self.read() else { return false; };
        let digest = |text: &OtaKeyText| hmac_sha256(b"", text.as_str().as_bytes());
        tls::constant_time_eq(&digest(&given), &digest(&own))
            || given.as_str().len() == 64 && tls::constant_time_eq(given.as_str().as_bytes(), self.with_key(own, token).as_bytes())
    }

    /// Shows a client that this scope knows the phrase, and which certificate is its own. The
    /// client then sends the token, never the phrase.
    pub(crate) fn proof(self, nonce: &str, cert: &str) -> Option<String> {
        if !(32..=64).contains(&nonce.len()) || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        let own = self.read().ok()?;
        Some(self.with_key(own, |key| proof(key, nonce, cert)))
    }

    fn with_key<T>(self, text: OtaKeyText, work: impl FnOnce(&[u8; 32]) -> T) -> T {
        static DERIVED: Mutex<Option<(OtaKeyText, [u8; 32])>> = Mutex::new(None);
        let mut derived = DERIVED.lock().unwrap_or_else(|e| e.into_inner());
        if derived.as_ref().is_none_or(|(of, _)| *of != text) { *derived = Some((text, text.key())); }
        let (_, key) = derived.as_ref().expect("derived above");
        work(key)
    }
}

fn token(key: &[u8; 32]) -> String { tls::to_hex(&hmac_sha256(key, TOKEN_DOMAIN)) }

fn proof(key: &[u8; 32], nonce: &str, cert: &str) -> String {
    let own = hmac_sha256(key, PROOF_DOMAIN);
    tls::to_hex(&hmac_sha256(&own, format!("{}\0{}", nonce.to_ascii_lowercase(), cert.to_ascii_lowercase()).as_bytes()))
}

static REVEALED: AtomicUsize = AtomicUsize::new(0);

/// The screen shows a secret: nothing may copy it to the network now.
pub(crate) fn revealed() -> bool { REVEALED.load(Ordering::Acquire) != 0 }

/// Held while the screen shows a secret.
pub(crate) struct OnScreen(());

impl OnScreen {
    pub(crate) fn new() -> Self {
        REVEALED.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for OnScreen {
    fn drop(&mut self) { REVEALED.fetch_sub(1, Ordering::AcqRel); }
}

/// The phrase while the screen shows it.
pub(crate) struct Revealed { text: OtaKeyText, _shown: OnScreen }

impl Revealed {
    pub(crate) fn new(text: OtaKeyText) -> Self { Self { text, _shown: OnScreen::new() } }
    pub(crate) fn text(&self) -> &str { self.text.as_str() }
}

#[cfg(makepad_os)]
mod system {
    use super::{Port, ROOM};
    use std::ffi::{c_char, c_void, CStr};
    type Entry = unsafe extern "C" fn(*mut u8, usize) -> i32;

    /// Looked up by name, so the scope also runs on an image from before the phrase.
    fn entry(name: &CStr) -> Option<Entry> {
        extern "C" { fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void; }
        // SAFETY: dlsym takes any handle on MakepadOS and a C string.
        let entry = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        if entry.is_null() { return None; }
        // SAFETY: these names are registered only for functions of this type (relax_host's ota_key_host).
        Some(unsafe { std::mem::transmute::<*mut c_void, Entry>(entry) })
    }

    fn call(name: &CStr, room: &mut [u8; ROOM]) -> i32 {
        // SAFETY: the room is valid for its whole length.
        entry(name).map_or(-1, |entry| unsafe { entry(room.as_mut_ptr(), room.len()) })
    }

    const READ: &CStr = c"__mkp_ota_key_read";
    const ROTATE: &CStr = c"__mkp_ota_key_rotate";

    pub(super) fn port() -> Option<Port> {
        entry(READ).and(entry(ROTATE))?;
        Some(Port { read: |room| call(READ, room), rotate: |room| call(ROTATE, room) })
    }
}

#[cfg(not(any(makepad_os, test)))]
mod system {
    pub(super) fn port() -> Option<super::Port> { None }
}

/// A scope whose phrase the tests know.
#[cfg(all(test, not(makepad_os)))]
mod system {
    use super::{Port, ROOM};
    pub(super) fn port() -> Option<Port> { Some(Port { read, rotate: |_| -16 }) }
    fn read(room: &mut [u8; ROOM]) -> i32 { super::tests::answer(super::tests::PHRASE, room) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) const PHRASE: &str = "abacus-ability-above-absorb-zoology-zucchini";
    pub(crate) const NEXT: &str = "zucchini-zoology-absorb-above-ability-abacus";
    pub(crate) fn answer(text: &str, room: &mut [u8; ROOM]) -> i32 {
        room[..text.len()].copy_from_slice(text.as_bytes());
        text.len() as i32
    }
    /// What `dso-ai.py` derives from [`PHRASE`]; its tests have the same values.
    pub(crate) const TOKEN: &str = "b648472e3e865002076b1947506cb4fd05efcf1130f9561b1703c4548b97f7d4";
    const PROOF: &str = "fc553cf982a8c7bf27dfdeac4c95ca8318b807ed98a840ba81f692ba8105f245";
    const NONCE: &str = "000102030405060708090a0b0c0d0e0f";
    const CERT: &str = "a1b2c3d4e5f607180000000000000000000000000000000000000000000000ff";

    #[test]
    fn the_phrase_in_any_spelling_and_its_token_open_the_api_and_nothing_else_does() {
        let port = Port::find().unwrap();
        for bearer in [PHRASE, "Abacus ability ABOVE absorb  zoology zucchini", "abacus_ability_above_absorb_zoology_zucchini", TOKEN] {
            assert!(port.admits(bearer), "{bearer}");
        }
        let key = tls::to_hex(&canonicalize_ota_key_text(PHRASE).unwrap().key());
        for bearer in ["", "abacus", NEXT, &key, &"0".repeat(64)] { assert!(!port.admits(bearer), "{bearer}"); }
        assert_eq!(port.proof(NONCE, CERT).as_deref(), Some(PROOF));
        assert!(port.proof("zz", CERT).is_none() && port.proof(&NONCE[..30], CERT).is_none());
    }

    #[test]
    fn a_hex_key_opens_the_api_and_refusals_have_words() {
        let hex = Port { read: |room| answer(&"ab".repeat(32), room), rotate: |_| -6 };
        assert!(hex.admits(&"AB".repeat(32)) && !hex.admits(PHRASE));
        assert_eq!(hex.rotate(), Err(Refusal::NoRandom));
        let none = Port { read: |_| -2, rotate: |room| answer(NEXT, room) };
        assert_eq!(none.read(), Err(Refusal::NoKey));
        assert!(!none.admits(PHRASE) && none.proof(NONCE, CERT).is_none());
        assert_eq!(none.rotate().unwrap().as_str(), NEXT);
        for (code, why) in [(-1, Refusal::Barred), (-16, Refusal::Busy), (-34, Refusal::Failed)] {
            static CODE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
            CODE.store(code, Ordering::Relaxed);
            assert_eq!(Port { read: |_| CODE.load(Ordering::Relaxed), rotate: |_| 0 }.read(), Err(why));
        }
    }
}
