//! A pairing record belongs to the instrument. It survives application updates
//! in the same private, bind-mounted preferences directory as the panel theme.
use makepad_network::tls::{self, FINGERPRINT_FILE};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub const PORT: u16 = 5560;
pub fn directory() -> PathBuf {
    PathBuf::from("/tmp/dso-home/preferences/ai-api")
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

pub fn revoke(dir: &Path) -> io::Result<()> {
    match fs::remove_file(dir.join("access-key")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn prepare(dir: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(dir)?.is_dir() => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_pair_revoke_and_pair_another_computer() {
        let mut nonce = [0u8; 8];
        tls::os_random(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!("dso-pair-{}", tls::to_hex(&nonce)));
        prepare(&dir).unwrap();
        std::fs::write(dir.join(FINGERPRINT_FILE), "ab".repeat(32)).unwrap();
        let a = pair(&dir).unwrap();
        assert_eq!(a, pair(&dir).unwrap());
        assert_eq!(a, format!("{}.{}", "ab".repeat(16), token(&dir).unwrap()));
        revoke(&dir).unwrap();
        assert!(token(&dir).is_err());
        assert_ne!(pair(&dir).unwrap(), a);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
