//! Pairing records belong to the instrument. They survive application updates
//! in the same private preferences directory as the panel theme.
//!
//! Three kinds of credential open the API: a per-client 256-bit token kept as a
//! hash in the client registry (code comparison or QR pairing), the single
//! shared 128-bit `access-key` of a manual pairing, and the device's own
//! security phrase, which the system keeps.
use makepad_device_pair::{
    pin::{ClientRegistry, PairedClient},
    PairError,
};
use makepad_network::tls::{self, FINGERPRINT_FILE};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub const PORT: u16 = 5560;
const REGISTRY_FILE: &str = "paired-clients.json";
const LOCK_FILE: &str = "paired-clients.lock";
/// A client's last-seen time is rewritten at most this often.
const SEEN_SAVE_SECS: u64 = 60;
static REGISTRY: Mutex<()> = Mutex::new(());

pub fn directory() -> PathBuf {
    #[cfg(makepad_os)]
    return PathBuf::from("/home/.config/makepad-dso/ai-api");
    #[cfg(not(makepad_os))]
    PathBuf::from("/tmp/dso-home/preferences/ai-api")
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn token(dir: &Path) -> io::Result<String> {
    let token = fs::read_to_string(dir.join("access-key"))?;
    if token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(token)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid scope API key",
        ))
    }
}

pub fn pair(dir: &Path) -> io::Result<String> {
    let pin = fs::read_to_string(dir.join(FINGERPRINT_FILE))?;
    let pin = pin.trim();
    if pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Scope TLS identity unavailable",
        ));
    }
    let key = match token(dir) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut random = [0; 16];
            tls::os_random(&mut random)?;
            let key = tls::to_hex(&random);
            // Only publish the completed key. Concurrent pairing on the panel
            // and through the owner's CLI returns the same credential.
            let tmp = dir.join(format!(".pair-{}", key));
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            let result = (|| {
                f.write_all(key.as_bytes())?;
                f.sync_all()?;
                match fs::hard_link(&tmp, dir.join("access-key")) {
                    Ok(()) => Ok(key),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => token(dir),
                    Err(e) => Err(e),
                }
            })();
            let _ = fs::remove_file(tmp);
            result?
        }
        Err(e) => return Err(e),
    };
    // 128 bits of out-of-band SHA-256 pin, plus 128 bits of bearer key.
    Ok(format!("{}.{}", &pin[..32], key))
}

/// Removes the manual access key only.
pub fn revoke(dir: &Path) -> io::Result<()> {
    match fs::remove_file(dir.join("access-key")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn registry_error(e: PairError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("Paired-device list: {e}"))
}

/// Runs `work` while no other thread or process changes the registry file.
fn locked<T>(dir: &Path, work: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let _local = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(LOCK_FILE))?;
    // A system without file locks still has the in-process lock above.
    let _ = lock.lock();
    work(&dir.join(REGISTRY_FILE))
}

pub fn clients(dir: &Path) -> io::Result<Vec<PairedClient>> {
    locked(dir, |path| {
        ClientRegistry::load_file(path)
            .map(|registry| registry.clients().to_vec())
            .map_err(registry_error)
    })
}

/// Loads the registry, lets `work` change it, and saves it before returning
/// when `work` says the change must persist.
pub fn update<T>(
    dir: &Path,
    work: impl FnOnce(&mut ClientRegistry) -> (T, bool),
) -> io::Result<T> {
    locked(dir, |path| {
        let mut registry = ClientRegistry::load_file(path).map_err(registry_error)?;
        let (value, save) = work(&mut registry);
        if save {
            registry.save_file_atomic(path).map_err(registry_error)?;
        }
        Ok(value)
    })
}

pub fn revoke_client(dir: &Path, id: &str) -> io::Result<()> {
    update(dir, |registry| ((), registry.revoke_client(id)))
}

/// Removes every credential. A damaged registry is replaced by an empty one.
pub fn revoke_all(dir: &Path) -> io::Result<()> {
    let key = revoke(dir);
    locked(dir, |path| {
        ClientRegistry::default()
            .save_file_atomic(path)
            .map_err(registry_error)
    })?;
    key
}

/// Whether `bearer` opens the API: a paired client's token, the manual key, or
/// what `device` admits for the device's phrase.
pub fn permitted(dir: &Path, bearer: &str, now_unix: u64, device: impl FnOnce(&str) -> bool) -> bool {
    let paired = match bearer.len() {
        32 => token(dir).is_ok_and(|expected| {
            expected.len() == bearer.len()
                && tls::constant_time_eq(expected.as_bytes(), bearer.as_bytes())
        }),
        64 => update(dir, |registry| {
            let before = registry.clients().to_vec();
            let Some(client) = registry.authorize(bearer, now_unix) else {
                return (false, false);
            };
            let stale = before.iter().any(|old| {
                old.id == client.id
                    && now_unix.saturating_sub(old.last_seen_unix) >= SEEN_SAVE_SECS
            });
            (true, stale)
        })
        .unwrap_or(false),
        _ => false,
    };
    paired || device(bearer)
}

pub fn prepare(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "The pairing directory is not a directory",
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_dir() -> PathBuf {
    let mut nonce = [0u8; 8];
    tls::os_random(&mut nonce).unwrap();
    let dir = std::env::temp_dir().join(format!("dso-pair-{}", tls::to_hex(&nonce)));
    prepare(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_pair_revoke_and_pair_another_computer() {
        let dir = test_dir();
        std::fs::write(dir.join(FINGERPRINT_FILE), "ab".repeat(32)).unwrap();
        let a = pair(&dir).unwrap();
        assert_eq!(a, pair(&dir).unwrap());
        assert_eq!(a, format!("{}.{}", "ab".repeat(16), token(&dir).unwrap()));
        revoke(&dir).unwrap();
        assert!(token(&dir).is_err());
        assert_ne!(pair(&dir).unwrap(), a);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clients_and_the_manual_key_are_revoked_apart_or_together() {
        let dir = test_dir();
        std::fs::write(dir.join(FINGERPRINT_FILE), "ab".repeat(32)).unwrap();
        pair(&dir).unwrap();
        let manual = token(&dir).unwrap();
        let permitted = |dir: &Path, key: &str, now| super::permitted(dir, key, now, |_| false);
        assert!(super::permitted(&dir, "six words", 1001, |key| key == "six words"));
        let issue = |label: &str| {
            update(&dir, |r| (r.issue_client(label, 1000).unwrap(), true)).unwrap()
        };
        let (laptop, a) = issue("laptop");
        let (_, b) = issue("agent");
        for key in [&manual, &a, &b] {
            assert!(permitted(&dir, key, 1001), "{}", key.len());
        }
        assert!(!permitted(&dir, &"0".repeat(64), 1001));
        assert!(!permitted(&dir, &"0".repeat(32), 1001));
        assert!(!permitted(&dir, "", 1001));

        // Last seen is saved only when it has moved far enough.
        assert_eq!(clients(&dir).unwrap()[0].last_seen_unix, 1000);
        assert!(permitted(&dir, &a, 1000 + SEEN_SAVE_SECS));
        assert_eq!(clients(&dir).unwrap()[0].last_seen_unix, 1000 + SEEN_SAVE_SECS);

        revoke_client(&dir, &laptop.id).unwrap();
        assert!(!permitted(&dir, &a, 1100));
        assert!(permitted(&dir, &b, 1100) && permitted(&dir, &manual, 1100));
        revoke_all(&dir).unwrap();
        assert!(!permitted(&dir, &b, 1100) && !permitted(&dir, &manual, 1100));
        assert!(clients(&dir).unwrap().is_empty());

        // A damaged list admits nobody until Revoke All replaces it.
        std::fs::write(dir.join(REGISTRY_FILE), "not json").unwrap();
        assert!(clients(&dir).is_err() && !permitted(&dir, &b, 1100));
        revoke_all(&dir).unwrap();
        assert!(clients(&dir).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
