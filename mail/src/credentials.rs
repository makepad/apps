//! Where Mail keeps its secrets and its account list.
//!
//! Tokens and the optional OAuth client secret live only in the system's
//! credential storage (on macOS one encrypted vault file whose single key
//! the login Keychain keeps, DPAPI-protected files on Windows, the
//! authenticated vault on MakepadOS). `accounts.json` names the active
//! generation and never holds a secret.
use crate::gmail::{encoding::sha256_hex, oauth::{unix_now, OAuthTokens}, Transport};
use makepad_network::blocking_http::{secure_random, CancelToken};
use makepad_strict_json::{obj, parse, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub const KEYCHAIN_SERVICE: &str = "nl.makepad.mail";

fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, exclusive reference; the volatile write
        // keeps the compiler from dropping the store as dead.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Secret bytes: zeroed when dropped, never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
impl Drop for SecretBytes {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}
impl std::fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// A secret string: zeroed when dropped, never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(text: String) -> Self {
        Self(text)
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
impl Drop for SecretString {
    fn drop(&mut self) {
        // SAFETY: zero bytes are valid UTF-8, and the string is not read again.
        wipe(unsafe { self.0.as_bytes_mut() });
    }
}
impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialError {
    AccessDenied(String),
    Unavailable(String),
    Io(String),
    InvalidData(String),
}
impl std::fmt::Display for CredentialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CredentialError::AccessDenied(text) => write!(f, "Credential storage refused access: {text}"),
            CredentialError::Unavailable(text) => f.write_str(text),
            CredentialError::Io(text) => write!(f, "Credential storage failed: {text}"),
            CredentialError::InvalidData(text) => write!(f, "Stored credentials are unreadable: {text}"),
        }
    }
}

/// One secret per account key, kept by the operating system.
pub trait CredentialStore: Send + Sync {
    /// Recheck a revocable vault before using a cached grant.
    fn check_access(&self) -> Result<(), CredentialError> {
        Ok(())
    }
    fn check_cached(&self, _account: &SavedAccount, _access: &SecretString) -> Result<(), CredentialError> {
        Ok(())
    }
    /// Before a sign-in the person asked for: set aside saved secrets that
    /// can never be read again, so that signing in can start over.
    fn set_aside_unreadable(&self) -> Result<(), CredentialError> {
        Ok(())
    }
    /// At start, before the first read: bring over the secrets of
    /// `accounts` that an earlier Mail kept elsewhere, while this store
    /// holds nothing yet.
    fn import_legacy(&self, _accounts: &[SavedAccount]) -> Result<(), CredentialError> {
        Ok(())
    }
    fn get(&self, account: &str) -> Result<Option<SecretBytes>, CredentialError>;
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError>;
    fn delete(&self, account: &str) -> Result<(), CredentialError>;
}

/// Secrets in memory only: every unit test, and a test instance of the app.
#[derive(Default)]
pub struct MemoryCredentialStore(Mutex<HashMap<String, SecretBytes>>);

impl MemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }
    fn items(&self) -> std::sync::MutexGuard<'_, HashMap<String, SecretBytes>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
impl CredentialStore for MemoryCredentialStore {
    fn get(&self, account: &str) -> Result<Option<SecretBytes>, CredentialError> {
        Ok(self.items().get(account).cloned())
    }
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
        drop(self.items().insert(account.to_owned(), SecretBytes::new(secret.to_vec())));
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<(), CredentialError> {
        drop(self.items().remove(account));
        Ok(())
    }
}

/// The store of a system this app has no credential backend for yet.
pub struct UnavailableCredentialStore;

impl UnavailableCredentialStore {
    fn error() -> CredentialError {
        CredentialError::Unavailable("System credential storage is not available on this OS yet".into())
    }
}
impl CredentialStore for UnavailableCredentialStore {
    fn check_access(&self) -> Result<(), CredentialError> {
        Err(Self::error())
    }
    fn get(&self, _account: &str) -> Result<Option<SecretBytes>, CredentialError> {
        Err(Self::error())
    }
    fn set(&self, _account: &str, _secret: &[u8]) -> Result<(), CredentialError> {
        Err(Self::error())
    }
    fn delete(&self, _account: &str) -> Result<(), CredentialError> {
        Err(Self::error())
    }
}

/// The system's credential storage. A test instance (an absolute
/// `MAKEPAD_TEST_HOME`) keeps its secrets in memory, so it never reads or
/// writes the person's own.
#[cfg(test)]
pub fn default_credential_store() -> Arc<dyn CredentialStore> {
    Arc::new(MemoryCredentialStore::new())
}

#[cfg(not(test))]
pub fn default_credential_store() -> Arc<dyn CredentialStore> {
    if std::env::var_os("MAKEPAD_TEST_HOME").is_some_and(|home| PathBuf::from(home).is_absolute()) {
        return Arc::new(MemoryCredentialStore::new());
    }
    #[cfg(makepad_os)]
    {
        Arc::new(MakepadVaultStore)
    }
    #[cfg(all(not(makepad_os), target_os = "macos"))]
    {
        match makepad_widgets::makepad_platform::home::app_data_dir("mail") {
            Some(dir) => Arc::new(
                MasterKeyVault::new(dir.join(VAULT_FILE), Arc::new(KeychainMasterKey)).importing(Arc::new(KeychainLegacyItems)),
            ),
            None => Arc::new(UnavailableCredentialStore),
        }
    }
    #[cfg(all(not(makepad_os), target_os = "windows"))]
    {
        match makepad_widgets::makepad_platform::home::app_data_dir("mail") {
            Some(dir) => Arc::new(WindowsDpapiStore::new(dir.join("vault"))),
            None => Arc::new(UnavailableCredentialStore),
        }
    }
    #[cfg(not(any(makepad_os, target_os = "macos", target_os = "windows")))]
    {
        Arc::new(UnavailableCredentialStore)
    }
}

#[cfg(any(makepad_os, test))]
fn vault_status(status: i32) -> Result<(), CredentialError> {
    match status {
        2 | 258 => Ok(()),
        0 | 256 => Err(CredentialError::Unavailable("Set up the MakepadOS vault before signing in.".into())),
        1 | 257 => Err(CredentialError::AccessDenied("Unlock the MakepadOS vault, then retry.".into())),
        -13 | -1 => Err(CredentialError::AccessDenied("Allow Mail to access the MakepadOS vault.".into())),
        _ => Err(CredentialError::Io("The MakepadOS vault could not be opened.".into())),
    }
}

/// Never hold an open vault file across operations. A lock revokes every
/// descriptor. The shim authenticates each record against its absolute path.
#[cfg(makepad_os)]
pub struct MakepadVaultStore;

#[cfg(makepad_os)]
impl MakepadVaultStore {
    fn path(account: &str) -> PathBuf {
        PathBuf::from("/secrets/mail").join(sha256_hex(account.as_bytes()))
    }

    fn error(error: std::io::Error) -> CredentialError {
        match error.kind() {
            std::io::ErrorKind::PermissionDenied => CredentialError::AccessDenied(
                "Check Mail's access and unlock the MakepadOS vault.".into(),
            ),
            _ => CredentialError::Io("The vault record could not be accessed.".into()),
        }
    }
}

#[cfg(makepad_os)]
impl CredentialStore for MakepadVaultStore {
    fn check_access(&self) -> Result<(), CredentialError> {
        unsafe extern "C" {
            fn makepad_os_vault_status() -> i32;
        }
        // SAFETY: the std shim takes no arguments and returns a status code.
        vault_status(unsafe { makepad_os_vault_status() })
    }
    fn check_cached(&self, account: &SavedAccount, access: &SecretString) -> Result<(), CredentialError> {
        // A lock followed by an unlock can occur between any two requests.
        // Authenticate the current record before reusing a cached bearer.
        let changed = || CredentialError::AccessDenied("The vault grant changed. Reopen Mail.".into());
        let saved = self.get(&account.token_key())?.ok_or_else(changed)?;
        let tokens = OAuthTokens::from_json(saved.as_bytes())?;
        if !account.transport.granted(&tokens.scope) || tokens.access_token != *access {
            return Err(changed());
        }
        Ok(())
    }
    fn get(&self, account: &str) -> Result<Option<SecretBytes>, CredentialError> {
        self.check_access()?;
        match std::fs::read(Self::path(account)) {
            Ok(bytes) => Ok(Some(SecretBytes::new(bytes))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Self::error(error)),
        }
    }
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
        self.check_access()?;
        std::fs::create_dir_all("/secrets/mail").map_err(Self::error)?;
        write_private_atomic(&Self::path(account), secret).map_err(|_| {
            self.check_access().err().unwrap_or_else(|| CredentialError::Io("Cannot seal the vault record.".into()))
        })
    }
    fn delete(&self, account: &str) -> Result<(), CredentialError> {
        self.check_access()?;
        match std::fs::remove_file(Self::path(account)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(Self::error(error)),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
pub use vault::{LegacySecrets, MasterKeyProvider, MasterKeyVault, VAULT_FILE};

/// Every secret in one encrypted, authenticated file beside the account
/// list, whose single key the operating system keeps. However many
/// accounts, generations and rotations there are, the key is asked for at
/// most once in a process, and never while no vault file exists yet.
#[cfg(any(target_os = "macos", test))]
mod vault {
    use super::{private_dir, wipe, write_private_atomic, CredentialError, CredentialStore, SavedAccount, SecretBytes};
    use crate::gmail::oauth::unix_now;
    use makepad_network::blocking_http::secure_random;
    use makepad_os_net::aead_ext::XChaCha20Poly1305;
    use std::{collections::BTreeMap, path::PathBuf, sync::{Arc, Mutex}};

    pub const VAULT_FILE: &str = "secrets.vault";
    const MAGIC: &[u8; 8] = b"MPMV1\0\0\0";
    const AAD: &[u8] = b"nl.makepad.mail.vault.v1";
    const KEY_LEN: usize = 32;
    const NONCE_LEN: usize = 24;

    /// The one key that opens the vault, kept by the operating system.
    pub trait MasterKeyProvider: Send + Sync {
        /// The stored key, or `None` when none was ever stored. May ask the person.
        fn load(&self) -> Result<Option<SecretBytes>, CredentialError>;
        /// Store `key`: `Ok(false)` when a key is stored already.
        fn create(&self, key: &[u8]) -> Result<bool, CredentialError>;
    }

    /// Where an earlier Mail kept each secret as an item of its own. Only
    /// read, and only to seal those secrets into the first vault.
    pub trait LegacySecrets: Send + Sync {
        /// The secret saved under `name`, or `None`. May ask the person.
        fn get(&self, name: &str) -> Result<Option<SecretBytes>, CredentialError>;
    }

    /// The vault key, zeroed when dropped.
    struct VaultKey([u8; KEY_LEN]);

    impl VaultKey {
        fn stored(stored: SecretBytes) -> Result<Self, CredentialError> {
            let bytes = stored.as_bytes().try_into()
                .map_err(|_| CredentialError::InvalidData("Mail's vault key in the Keychain is damaged.".into()))?;
            Ok(Self(bytes))
        }
    }
    impl Drop for VaultKey {
        fn drop(&mut self) {
            wipe(&mut self.0);
        }
    }

    enum Key {
        /// Not asked for yet.
        Unknown,
        /// The provider holds none, yet a vault file exists.
        Missing,
        Ready(VaultKey),
    }

    type Entries = BTreeMap<String, SecretBytes>;

    pub struct MasterKeyVault {
        path: PathBuf,
        provider: Arc<dyn MasterKeyProvider>,
        /// Held for every operation: one thread asks for the key, the others wait for its answer.
        key: Mutex<Key>,
        /// Taken by the first import: a process asks for legacy secrets at most once.
        legacy: Mutex<Option<Arc<dyn LegacySecrets>>>,
    }

    fn io(error: impl std::fmt::Display) -> CredentialError {
        CredentialError::Io(error.to_string())
    }
    fn unreadable() -> CredentialError {
        CredentialError::InvalidData("Mail's vault is damaged or sealed with another key. Sign in again to start a new one.".into())
    }

    impl MasterKeyVault {
        pub fn new(path: PathBuf, provider: Arc<dyn MasterKeyProvider>) -> Self {
            Self { path, provider, key: Mutex::new(Key::Unknown), legacy: Mutex::new(None) }
        }

        /// The vault that `import_legacy` fills from `legacy` when no vault file exists yet.
        pub fn importing(self, legacy: Arc<dyn LegacySecrets>) -> Self {
            Self { legacy: Mutex::new(Some(legacy)), ..self }
        }

        fn state(&self) -> std::sync::MutexGuard<'_, Key> {
            self.key.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        fn read(&self) -> Result<Option<Vec<u8>>, CredentialError> {
            match std::fs::read(&self.path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(io(error)),
            }
        }

        /// Serializes the writers of every Mail process; released when dropped.
        fn writers(&self) -> Result<std::fs::File, CredentialError> {
            private_dir(self.path.parent().ok_or_else(|| io("Invalid vault path"))?).map_err(CredentialError::Io)?;
            let mut options = std::fs::OpenOptions::new();
            options.create(true).truncate(false).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let file = options.open(self.path.with_extension("vault.lock")).map_err(io)?;
            file.lock().map_err(io)?;
            Ok(file)
        }

        /// The key that opens the existing file. The provider is asked once;
        /// a refusal is not remembered, so the person's next sign-in may ask again.
        fn existing_key<'a>(&self, key: &'a mut Key) -> Result<&'a VaultKey, CredentialError> {
            if matches!(key, Key::Unknown) {
                *key = match self.provider.load()? {
                    Some(stored) => Key::Ready(VaultKey::stored(stored)?),
                    None => Key::Missing,
                };
            }
            match key {
                Key::Ready(key) => Ok(key),
                _ => Err(CredentialError::InvalidData(
                    "Mail's vault key is missing from the Keychain. Sign in again to start a new vault.".into(),
                )),
            }
        }

        /// The key for a vault not written yet: a new one, unless one is stored already.
        fn new_key<'a>(&self, key: &'a mut Key) -> Result<&'a VaultKey, CredentialError> {
            if !matches!(key, Key::Ready(_)) {
                let mut fresh = VaultKey([0; KEY_LEN]);
                secure_random(&mut fresh.0).map_err(|_| io("The system is not ready to generate secure credentials"))?;
                *key = Key::Ready(if self.provider.create(&fresh.0)? {
                    fresh
                } else {
                    VaultKey::stored(self.provider.load()?.ok_or_else(|| io("The Keychain neither kept nor returned Mail's vault key"))?)?
                });
            }
            self.existing_key(key)
        }

        /// Read, change and reseal the whole vault; `change` says whether it changed anything.
        fn update(&self, change: impl FnOnce(&mut Entries) -> bool) -> Result<(), CredentialError> {
            let mut state = self.state();
            let _writers = self.writers()?;
            let file = self.read()?;
            let mut entries = match &file {
                Some(file) => open(self.existing_key(&mut state)?, file)?,
                None => Entries::new(),
            };
            if !change(&mut entries) {
                return Ok(());
            }
            let key = if file.is_some() { self.existing_key(&mut state)? } else { self.new_key(&mut state)? };
            write_private_atomic(&self.path, &seal(key, &entries)?).map_err(CredentialError::Io)
        }
    }

    impl CredentialStore for MasterKeyVault {
        fn set_aside_unreadable(&self) -> Result<(), CredentialError> {
            let mut state = self.state();
            let _writers = self.writers()?;
            let Some(file) = self.read()? else { return Ok(()) };
            match self.existing_key(&mut state).and_then(|key| open(key, &file)) {
                Err(CredentialError::InvalidData(_)) => {}
                other => return other.map(drop),
            }
            // Kept, never overwritten: the key may still turn up.
            std::fs::rename(&self.path, self.path.with_extension(format!("vault.unreadable-{}", unix_now()))).map_err(io)?;
            makepad_widgets::log!("mail: set aside an unreadable credential vault");
            Ok(())
        }
        /// Reads only the token and client secret each account names, only
        /// while no vault file exists, and at most once in a process. The
        /// first refusal or error ends it and writes nothing.
        fn import_legacy(&self, accounts: &[SavedAccount]) -> Result<(), CredentialError> {
            if accounts.is_empty() {
                return Ok(());
            }
            let Some(legacy) = self.legacy.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() else {
                return Ok(());
            };
            if self.path.try_exists().map_err(io)? {
                return Ok(());
            }
            let mut state = self.state();
            let _writers = self.writers()?;
            if self.read()?.is_some() {
                return Ok(());
            }
            let mut names = Vec::new();
            for account in accounts {
                let secret = account.has_client_secret.then(|| account.secret_key());
                for name in std::iter::once(account.token_key()).chain(secret) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            let mut entries = Entries::new();
            for name in names {
                if let Some(secret) = legacy.get(&name)? {
                    entries.insert(name, secret);
                }
            }
            if entries.is_empty() {
                return Ok(());
            }
            let sealed = seal(self.new_key(&mut state)?, &entries)?;
            write_private_atomic(&self.path, &sealed).map_err(CredentialError::Io)?;
            makepad_widgets::log!("mail: sealed {} secrets saved by an earlier Mail into the vault", entries.len());
            Ok(())
        }
        fn get(&self, account: &str) -> Result<Option<SecretBytes>, CredentialError> {
            let mut state = self.state();
            let Some(file) = self.read()? else { return Ok(None) };
            Ok(open(self.existing_key(&mut state)?, &file)?.remove(account))
        }
        fn set(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
            self.update(|entries| {
                if entries.get(account).is_some_and(|saved| saved.as_bytes() == secret) {
                    return false;
                }
                entries.insert(account.to_owned(), SecretBytes::new(secret.to_vec()));
                true
            })
        }
        fn delete(&self, account: &str) -> Result<(), CredentialError> {
            self.update(|entries| entries.remove(account).is_some())
        }
    }

    /// `MAGIC`, a fresh nonce, then the sealed entries: a count, and each
    /// name and value with its length (little-endian `u32`s).
    fn seal(key: &VaultKey, entries: &Entries) -> Result<Vec<u8>, CredentialError> {
        let length = |len: usize| u32::try_from(len).map(u32::to_le_bytes).map_err(|_| io("A secret is too large for the vault"));
        let size = entries.iter().map(|(name, value)| 8 + name.len() + value.as_bytes().len()).sum::<usize>();
        // Sized up front: a growing buffer would leave copies of secrets behind.
        let mut plain = SecretBytes::new(Vec::with_capacity(4 + size));
        plain.0.extend_from_slice(&length(entries.len())?);
        for (name, value) in entries {
            for field in [name.as_bytes(), value.as_bytes()] {
                plain.0.extend_from_slice(&length(field.len())?);
                plain.0.extend_from_slice(field);
            }
        }
        let mut nonce = [0; NONCE_LEN];
        secure_random(&mut nonce).map_err(|_| io("The system is not ready to generate secure credentials"))?;
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&nonce);
        file.extend(XChaCha20Poly1305::seal(&key.0, &nonce, AAD, plain.as_bytes()));
        Ok(file)
    }

    fn open(key: &VaultKey, file: &[u8]) -> Result<Entries, CredentialError> {
        let body = file.strip_prefix(MAGIC).ok_or_else(unreadable)?;
        let (nonce, sealed) = body.split_first_chunk::<NONCE_LEN>().ok_or_else(unreadable)?;
        let plain = SecretBytes::new(XChaCha20Poly1305::open(&key.0, nonce, AAD, sealed).ok_or_else(unreadable)?);
        decode(plain.as_bytes()).ok_or_else(unreadable)
    }

    fn decode(mut rest: &[u8]) -> Option<Entries> {
        fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
            let (length, tail) = rest.split_first_chunk::<4>()?;
            let (field, tail) = tail.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            *rest = tail;
            Some(field)
        }
        let (count, tail) = rest.split_first_chunk::<4>()?;
        rest = tail;
        let mut entries = Entries::new();
        for _ in 0..u32::from_le_bytes(*count) {
            let name = std::str::from_utf8(field(&mut rest)?).ok()?.to_owned();
            if entries.insert(name, SecretBytes::new(field(&mut rest)?.to_vec())).is_some() {
                return None;
            }
        }
        rest.is_empty().then_some(entries)
    }
}

#[cfg(target_os = "macos")]
pub use keychain::{KeychainLegacyItems, KeychainMasterKey};

/// The vault key: one generic password in the login Keychain, through
/// Security.framework. It is only ever added or read, never updated or
/// deleted, so a rebuilt (re-signed) Mail asks the person at most once.
/// The per-secret items of an earlier Mail are only ever read.
#[cfg(target_os = "macos")]
mod keychain {
    use super::{CredentialError, LegacySecrets, MasterKeyProvider, SecretBytes, KEYCHAIN_SERVICE};
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;
    type OSStatus = i32;

    /// `CFDictionaryKeyCallBacks` / `CFDictionaryValueCallBacks`: only their
    /// addresses are used.
    #[repr(C)]
    struct CallBacks {
        _private: [u8; 0],
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: CallBacks;
        static kCFTypeDictionaryValueCallBacks: CallBacks;
        fn CFDictionaryCreate(
            allocator: CFTypeRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            count: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFTypeRef;
        fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
        fn CFDataGetLength(data: CFTypeRef) -> isize;
        fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
        fn CFStringCreateWithBytes(
            allocator: CFTypeRef,
            bytes: *const u8,
            length: isize,
            encoding: u32,
            external: bool,
        ) -> CFTypeRef;
        fn CFRelease(value: CFTypeRef);
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecClass: CFTypeRef;
        static kSecClassGenericPassword: CFTypeRef;
        static kSecAttrService: CFTypeRef;
        static kSecAttrAccount: CFTypeRef;
        static kSecAttrLabel: CFTypeRef;
        static kSecValueData: CFTypeRef;
        static kSecReturnData: CFTypeRef;
        static kSecMatchLimit: CFTypeRef;
        static kSecMatchLimitOne: CFTypeRef;
        fn SecItemAdd(attributes: CFTypeRef, result: *mut CFTypeRef) -> OSStatus;
        fn SecItemCopyMatching(query: CFTypeRef, result: *mut CFTypeRef) -> OSStatus;
    }

    const VAULT_KEY_ACCOUNT: &str = "vault-key";
    const UTF8: u32 = 0x0800_0100;
    const SUCCESS: OSStatus = 0;
    const ITEM_NOT_FOUND: OSStatus = -25300;
    const DUPLICATE_ITEM: OSStatus = -25299;
    const AUTH_FAILED: OSStatus = -25293;
    const USER_CANCELED: OSStatus = -128;
    const INTERACTION_NOT_ALLOWED: OSStatus = -25308;

    /// One owned CoreFoundation object, released on drop.
    struct CfOwned(CFTypeRef);
    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the object came from a Create/Copy call and is released once.
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn owned(value: CFTypeRef) -> Result<CfOwned, CredentialError> {
        if value.is_null() {
            Err(CredentialError::Io("the Keychain request could not be built".into()))
        } else {
            Ok(CfOwned(value))
        }
    }
    fn string(text: &str) -> Result<CfOwned, CredentialError> {
        // SAFETY: the pointer and length describe `text`, which CoreFoundation copies.
        owned(unsafe {
            CFStringCreateWithBytes(std::ptr::null(), text.as_ptr(), text.len() as isize, UTF8, false)
        })
    }
    fn data(bytes: &[u8]) -> Result<CfOwned, CredentialError> {
        // SAFETY: the pointer and length describe `bytes`, which CoreFoundation copies.
        owned(unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize) })
    }
    /// A dictionary that retains its keys and values.
    fn dictionary(pairs: &[(CFTypeRef, CFTypeRef)]) -> Result<CfOwned, CredentialError> {
        let keys: Vec<CFTypeRef> = pairs.iter().map(|pair| pair.0).collect();
        let values: Vec<CFTypeRef> = pairs.iter().map(|pair| pair.1).collect();
        // SAFETY: both arrays hold `pairs.len()` live CoreFoundation objects, and
        // the callback tables are the framework's own, passed by address.
        owned(unsafe {
            CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                pairs.len() as isize,
                &raw const kCFTypeDictionaryKeyCallBacks as *const c_void,
                &raw const kCFTypeDictionaryValueCallBacks as *const c_void,
            )
        })
    }
    /// What the Keychain refused Mail, and what the person can do about it.
    type Refusal = (&'static str, &'static str);
    const VAULT: Refusal = ("open its vault", "Choose Always Allow, then try again");
    const LEGACY: Refusal = (
        "bring over the sign-in an earlier Mail saved",
        "Reopen Mail and choose Always Allow, or sign in again",
    );

    fn failure(status: OSStatus, (refused, advice): Refusal) -> CredentialError {
        match status {
            AUTH_FAILED | USER_CANCELED | INTERACTION_NOT_ALLOWED => CredentialError::AccessDenied(format!(
                "the Keychain did not let Mail {refused} ({status}). {advice}"
            )),
            _ => CredentialError::Io(format!("Keychain error {status}")),
        }
    }

    /// The generic password `account` of Mail's service, or `None`. May ask the person.
    fn find(account: &str, refusal: Refusal) -> Result<Option<SecretBytes>, CredentialError> {
        let (service, account) = (string(KEYCHAIN_SERVICE)?, string(account)?);
        // SAFETY: the `kSec*` and `kCFBooleanTrue` globals are immutable
        // object references the frameworks set up before any code runs.
        let query = unsafe {
            dictionary(&[
                (kSecClass, kSecClassGenericPassword),
                (kSecAttrService, service.0),
                (kSecAttrAccount, account.0),
                (kSecReturnData, kCFBooleanTrue),
                (kSecMatchLimit, kSecMatchLimitOne),
            ])?
        };
        let mut result: CFTypeRef = std::ptr::null();
        // SAFETY: `query` is a live dictionary and `result` a valid out pointer.
        let status = unsafe { SecItemCopyMatching(query.0, &mut result) };
        let result = CfOwned(result);
        match status {
            SUCCESS if !result.0.is_null() => {
                // SAFETY: with `kSecReturnData` the result is a CFData we own.
                let bytes = unsafe {
                    let length = CFDataGetLength(result.0).max(0) as usize;
                    let pointer = CFDataGetBytePtr(result.0);
                    if pointer.is_null() || length == 0 {
                        Vec::new()
                    } else {
                        std::slice::from_raw_parts(pointer, length).to_vec()
                    }
                };
                Ok(Some(SecretBytes::new(bytes)))
            }
            SUCCESS | ITEM_NOT_FOUND => Ok(None),
            status => Err(failure(status, refusal)),
        }
    }

    /// The generic passwords an earlier Mail kept per secret, under the
    /// secret's name. Never written, updated or deleted.
    pub struct KeychainLegacyItems;

    impl LegacySecrets for KeychainLegacyItems {
        fn get(&self, name: &str) -> Result<Option<SecretBytes>, CredentialError> {
            find(name, LEGACY)
        }
    }

    pub struct KeychainMasterKey;

    impl MasterKeyProvider for KeychainMasterKey {
        fn load(&self) -> Result<Option<SecretBytes>, CredentialError> {
            find(VAULT_KEY_ACCOUNT, VAULT)
        }

        fn create(&self, key: &[u8]) -> Result<bool, CredentialError> {
            let (service, account) = (string(KEYCHAIN_SERVICE)?, string(VAULT_KEY_ACCOUNT)?);
            let (label, value) = (string("Makepad Mail")?, data(key)?);
            // SAFETY: as in `find`; every value is a live CoreFoundation object.
            let item = unsafe {
                dictionary(&[
                    (kSecClass, kSecClassGenericPassword),
                    (kSecAttrService, service.0),
                    (kSecAttrAccount, account.0),
                    (kSecAttrLabel, label.0),
                    (kSecValueData, value.0),
                ])?
            };
            // SAFETY: `item` is a live dictionary; no result is asked for.
            match unsafe { SecItemAdd(item.0, std::ptr::null_mut()) } {
                SUCCESS => Ok(true),
                DUPLICATE_ITEM => Ok(false),
                status => Err(failure(status, VAULT)),
            }
        }
    }
}

/// One DPAPI-protected file per account key, bound to the Windows user.
/// Built for tests elsewhere too, where the protection is the file's mode.
#[cfg(any(target_os = "windows", test))]
pub struct WindowsDpapiStore {
    dir: PathBuf,
}

#[cfg(any(target_os = "windows", test))]
impl WindowsDpapiStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
    fn path(&self, account: &str) -> PathBuf {
        self.dir.join(format!("{}.bin", sha256_hex(account.as_bytes())))
    }
    fn purpose(account: &str) -> String {
        format!("{KEYCHAIN_SERVICE}:{account}")
    }
}

#[cfg(any(target_os = "windows", test))]
impl CredentialStore for WindowsDpapiStore {
    fn get(&self, account: &str) -> Result<Option<SecretBytes>, CredentialError> {
        let protected = match std::fs::read(self.path(account)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(CredentialError::Io(error.to_string())),
        };
        makepad_network::at_rest::unprotect_at_rest(&Self::purpose(account), &protected)
            .map(|bytes| Some(SecretBytes::new(bytes)))
            .map_err(|error| CredentialError::InvalidData(error.to_string()))
    }
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
        let io = |error: std::io::Error| CredentialError::Io(error.to_string());
        let (protected, _) =
            makepad_network::at_rest::protect_at_rest(&Self::purpose(account), secret).map_err(io)?;
        private_dir(&self.dir).map_err(CredentialError::Io)?;
        write_private_atomic(&self.path(account), &protected).map_err(CredentialError::Io)
    }
    fn delete(&self, account: &str) -> Result<(), CredentialError> {
        match std::fs::remove_file(self.path(account)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(CredentialError::Io(error.to_string())),
        }
    }
}

/// Create `dir` for this user only and keep it out of backups.
pub(crate) fn private_dir(dir: &std::path::Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir).map_err(|e| e.to_string())?;
    if !dir.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
        return Err("Private storage must be a directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    // A volume without the backup mark still holds the files safely.
    let _ = makepad_network::at_rest::exclude_from_backups(dir);
    Ok(())
}

/// Write `bytes` beside `path` with owner-only access, then rename over it.
pub(crate) fn write_private_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    write_unless_cancelled(path, bytes, None)
}

fn write_unless_cancelled(path: &std::path::Path, bytes: &[u8], cancel: Option<&CancelToken>) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let base = path.file_name().ok_or("Invalid file name")?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let (temporary, mut file) = loop {
        let mut name = base.to_owned();
        name.push(format!(".tmp.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let temporary = path.with_file_name(name);
        match options.open(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    };
    let result = (|| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(std::io::Error::other("Sign-in cancelled"));
        }
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|e| e.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedAccount {
    pub email: String,
    pub client_id: String,
    pub has_client_secret: bool,
    pub transport: Transport,
    /// Empty only for credentials from before account generations.
    pub generation: String,
}

impl SavedAccount {
    fn token_key(&self) -> String {
        if self.generation.is_empty() {
            return token_store_key(&self.email);
        }
        format!("{}:{}:{}", token_store_key(&self.email), sha256_hex(self.client_id.as_bytes()), self.generation)
    }

    fn secret_key(&self) -> String {
        let mut key = client_secret_store_key(&self.client_id);
        if !self.generation.is_empty() {
            key.push(':');
            key.push_str(&self.generation);
        }
        key
    }

    fn json(&self) -> Value {
        let transport = match self.transport {
            Transport::GmailRest => "rest",
            Transport::GmailSmtpImap => "smtp-imap",
        };
        obj(vec![
            ("email", Value::Str(self.email.clone())),
            ("client_id", Value::Str(self.client_id.clone())),
            ("has_client_secret", Value::Bool(self.has_client_secret)),
            ("transport", Value::Str(transport.into())),
            ("generation", Value::Str(self.generation.clone())),
        ])
    }

    fn parse(item: &Value) -> Result<Self, String> {
        let damaged = "The account list is damaged";
        let field = |key: &str| item.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
        let email = field("email").ok_or(damaged)?;
        let client_id = field("client_id").ok_or(damaged)?;
        if email.trim() != email || crate::contacts::validate_email_addr(email).is_none()
            || !client_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(damaged.into());
        }
        let transport = match item.get("transport") {
            None => Transport::GmailRest,
            Some(Value::Str(mode)) if mode == "rest" => Transport::GmailRest,
            Some(Value::Str(mode)) if mode == "smtp-imap" => Transport::GmailSmtpImap,
            _ => return Err(damaged.into()),
        };
        let generation = match item.get("generation") {
            None => String::new(),
            Some(Value::Str(value)) if value.is_empty()
                || (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())) => value.clone(),
            _ => return Err(damaged.into()),
        };
        let has_client_secret = match item.get("has_client_secret") {
            None => false,
            Some(value) => value.as_bool().ok_or(damaged)?,
        };
        Ok(Self {
            email: email.to_owned(), client_id: client_id.to_owned(), has_client_secret, transport, generation,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountsConfig {
    pub active_account: Option<String>,
    pub accounts: Vec<SavedAccount>,
}

impl AccountsConfig {
    /// The saved account to open at start.
    pub fn active(&self) -> Option<&SavedAccount> {
        let email = self.active_account.as_deref()?;
        self.accounts.iter().find(|account| account.email.eq_ignore_ascii_case(email))
    }
    /// Add or replace `account` and make it the active one.
    pub fn upsert_active(&mut self, account: SavedAccount) {
        self.active_account = Some(account.email.clone());
        if let Some(saved) = self.accounts.iter_mut().find(|saved| saved.email.eq_ignore_ascii_case(&account.email)) {
            *saved = account;
        } else {
            self.accounts.push(account);
        }
    }
    pub fn remove(&mut self, email: &str) {
        self.accounts.retain(|saved| !saved.email.eq_ignore_ascii_case(email));
        if self.active_account.as_deref().is_some_and(|active| active.eq_ignore_ascii_case(email)) {
            self.active_account = self.accounts.first().map(|account| account.email.clone());
        }
    }
}

/// `accounts.json`: which accounts exist. Never a token or a client secret.
#[derive(Clone)]
pub struct AccountConfigStore {
    path: PathBuf,
    writes: Arc<Mutex<AccountWrites>>,
}

#[derive(Default)]
struct AccountWrites {
    attempt: u64,
    before: Option<AccountsConfig>,
}

impl AccountConfigStore {
    pub fn default_path() -> Result<PathBuf, String> {
        #[cfg(test)]
        if !std::env::var_os("MAKEPAD_TEST_HOME").is_some_and(|home| PathBuf::from(home).is_absolute()) {
            return Err("Mail tests require an isolated account folder".into());
        }
        makepad_widgets::makepad_platform::home::app_data_dir("mail")
            .map(|dir| dir.join("accounts.json"))
            .ok_or_else(|| "This system names no folder for Mail's settings".to_string())
    }
    pub fn new(path: PathBuf) -> Self {
        Self { path, writes: Arc::default() }
    }
    pub fn load(&self) -> Result<AccountsConfig, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(AccountsConfig::default()),
            Err(error) => return Err(format!("Cannot read the account list: {error}")),
        };
        let value = parse(&bytes).map_err(|error| format!("The account list is damaged: {error}"))?;
        if value.get("version").and_then(Value::as_i64) != Some(1) {
            return Err("The account list has an unknown version".into());
        }
        let mut accounts = Vec::new();
        let mut emails = std::collections::HashSet::new();
        for item in value.get("accounts").and_then(Value::as_arr).ok_or("The account list is damaged")? {
            let account = SavedAccount::parse(item)?;
            if !emails.insert(account.email.to_ascii_lowercase()) {
                return Err("The account list contains a duplicate account".into());
            }
            accounts.push(account);
        }
        let active_account = match value.get("active_account") {
            Some(Value::Str(email)) if emails.contains(&email.to_ascii_lowercase()) => Some(email.clone()),
            Some(Value::Null) | None if accounts.is_empty() => None,
            _ => return Err("The active account is missing or damaged".into()),
        };
        Ok(AccountsConfig { active_account, accounts })
    }
    pub fn save(&self, config: &AccountsConfig) -> Result<(), String> {
        let _guard = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.publish(config, None)
    }
    pub(crate) fn set_primary(&self, account: &SavedAccount) -> Result<AccountsConfig, String> {
        let _guard = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut current = self.load()?;
        if !current.accounts.contains(account) {
            return Err("The account changed. Select it again in Mail Settings.".into());
        }
        current.active_account = Some(account.email.clone());
        self.publish(&current, None)?;
        Ok(current)
    }
    fn publish(&self, config: &AccountsConfig, cancel: Option<&CancelToken>) -> Result<(), String> {
        let json = obj(vec![
            ("version", Value::Int(1)),
            ("active_account", config.active_account.clone().map_or(Value::Null, Value::Str)),
            ("accounts", Value::Arr(config.accounts.iter().map(SavedAccount::json).collect())),
        ])
        .to_json();
        private_dir(self.path.parent().ok_or("Invalid account list path")?)?;
        write_unless_cancelled(&self.path, json.as_bytes(), cancel)
    }
    pub(crate) fn mail_dir(&self) -> &std::path::Path {
        self.path.parent().unwrap_or(std::path::Path::new("."))
    }
    /// The search cache of one account, beside the account list.
    pub fn cache_path_for(&self, email: &str) -> PathBuf {
        let name = &sha256_hex(email.trim().to_lowercase().as_bytes())[..16];
        self.path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("cache")
            .join(format!("gmail-{name}.sqlite3"))
    }
    /// One account's local drafts and contacts, beside its search cache.
    /// Nothing in it is ever written back to the mail server.
    pub fn local_db_path_for(&self, email: &str) -> PathBuf {
        self.cache_path_for(email).with_file_name(format!(
            "local-{}.sqlite3",
            &sha256_hex(email.trim().to_lowercase().as_bytes())[..16]
        ))
    }
    /// One account's AI scanner state: its sheets' queues, the envelopes it
    /// has read and the skip rules it has learned, beside the search cache.
    pub fn ai_scan_db_path_for(&self, email: &str) -> PathBuf {
        self.cache_path_for(email).with_file_name(format!(
            "ai-scan-{}.sqlite3",
            &sha256_hex(email.trim().to_lowercase().as_bytes())[..16]
        ))
    }
    /// Where the scanner keeps one account's downloaded attachments.
    pub fn attachment_cache_dir_for(&self, email: &str) -> PathBuf {
        self.cache_path_for(email)
            .with_file_name("attachments")
            .join(&sha256_hex(email.trim().to_lowercase().as_bytes())[..16])
    }
    /// Where the scanner writes its spreadsheets, beside the account list.
    pub fn mailboxes_dir(&self) -> PathBuf {
        self.path.parent().unwrap_or(std::path::Path::new(".")).join("mailboxes")
    }
    /// Where the bookkeeping workbooks are kept, beside the account list.
    pub fn bookkeeping_dir(&self) -> PathBuf {
        self.path.parent().unwrap_or(std::path::Path::new(".")).join("bookkeeping")
    }
}

fn generation() -> Result<String, String> {
    let mut random = [0; 32];
    secure_random(&mut random).map_err(|_| "The system is not ready to generate secure credentials")?;
    Ok(sha256_hex(&random))
}

fn set_checked(store: &dyn CredentialStore, key: &str, bytes: &[u8]) -> Result<(), String> {
    store.set(key, bytes).map_err(|error| error.to_string())?;
    if !store.get(key).map_err(|error| error.to_string())?.is_some_and(|saved| saved.as_bytes() == bytes) {
        return Err("Credential storage could not verify the saved value".into());
    }
    Ok(())
}

fn valid_secret(secret: &str) -> bool {
    !secret.trim().is_empty() && !secret.chars().any(char::is_control)
}

impl AccountConfigStore {
    fn sync_parent(&self) -> Result<(), String> {
        #[cfg(unix)]
        std::fs::File::open(self.path.parent().ok_or("Invalid account list path")?)
            .and_then(|dir| dir.sync_all()).map_err(|_| "Cannot sync the Mail settings folder")?;
        Ok(())
    }

    /// Store only account metadata beside the list. A restart can tell which
    /// generation won from the single atomic rename of accounts.json.
    fn stage(&self, candidates: &[&SavedAccount]) -> Result<(), String> {
        let journal = obj(vec![
            ("existing", Value::Bool(self.path.try_exists().map_err(|_| "Cannot check the account list")?)),
            ("candidates", Value::Arr(candidates.iter().map(|account| account.json()).collect())),
        ]).to_json();
        write_private_atomic(&self.path.with_extension("pending"), journal.as_bytes())?;
        self.sync_parent()
    }

    fn recover_locked(&self, store: &dyn CredentialStore) -> Result<(), String> {
        let path = self.path.with_extension("pending");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("Cannot read the pending account change".into()),
        };
        let damaged = "The pending account change is damaged";
        let value = parse(&bytes).map_err(|_| damaged)?;
        if value.get("existing").and_then(Value::as_bool).ok_or(damaged)?
            && !self.path.try_exists().map_err(|_| damaged)?
        {
            return Err("The account list disappeared during an update. Restore it before continuing.".into());
        }
        let candidates = value.get("candidates").and_then(Value::as_arr).ok_or(damaged)?.iter()
            .map(SavedAccount::parse).collect::<Result<Vec<_>, _>>()?;
        let current = self.load()?;
        // Persist the account-list rename before deleting old credentials.
        self.sync_parent()?;
        for account in candidates {
            let tokens = account.token_key();
            if !current.accounts.iter().any(|saved| saved.token_key() == tokens) {
                store.delete(&tokens).map_err(|error| error.to_string())?;
            }
            let secret = account.secret_key();
            if account.has_client_secret && !current.accounts.iter().any(|saved| saved.secret_key() == secret) {
                store.delete(&secret).map_err(|error| error.to_string())?;
            }
        }
        std::fs::remove_file(path).map_err(|_| "Cannot finish the pending account change".to_owned())
    }

    pub fn recover(&self, store: &dyn CredentialStore) -> Result<(), String> {
        let _guard = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.recover_locked(store)
    }

    /// Check both durable stores before asking the user to grant access.
    /// All calls run on the account worker, including keychain prompts.
    pub fn preflight(&self, store: &dyn CredentialStore) -> Result<u64, String> {
        let mut writes = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        writes.attempt = writes.attempt.wrapping_add(1);
        writes.before = None;
        if unix_now() <= 0 {
            return Err("Set the system clock before signing in.".into());
        }
        let config = self.load()?;
        store.set_aside_unreadable().map_err(|error| error.to_string())?;
        self.recover_locked(store)?;
        store.check_access().map_err(|error| error.to_string())?;
        let probe = format!("probe-{}", generation()?);
        let path = self.path.with_extension(&probe);
        private_dir(self.path.parent().ok_or("Invalid account list path")?)?;
        write_private_atomic(&path, probe.as_bytes())?;
        let readable = std::fs::read(&path).is_ok_and(|bytes| bytes == probe.as_bytes());
        std::fs::remove_file(path).map_err(|_| "Cannot remove temporary Mail settings")?;
        if !readable {
            return Err("Cannot verify Mail settings".into());
        }
        let check = set_checked(store, &probe, b"mail");
        store.delete(&probe).map_err(|error| error.to_string())?;
        check?;
        if store.get(&probe).map_err(|error| error.to_string())?.is_some() {
            return Err("Credential storage cannot delete credentials".into());
        }
        writes.before = Some(config);
        Ok(writes.attempt)
    }

    /// A client secret is retrieved only from a generation of this client.
    pub fn client_secret(&self, store: &dyn CredentialStore, client_id: &str) -> Result<Option<SecretString>, String> {
        let _guard = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let config = self.load()?;
        let Some(account) = config.accounts.iter().rev()
            .find(|account| account.client_id == client_id && account.has_client_secret)
        else {
            return Ok(None);
        };
        let Some(bytes) = store.get(&account.secret_key()).map_err(|error| error.to_string())? else {
            return Err("The saved OAuth client secret is missing. Enter it again.".into());
        };
        let secret = std::str::from_utf8(bytes.as_bytes()).ok()
            .filter(|text| valid_secret(text))
            .ok_or("The saved OAuth client secret is damaged. Enter it again.")?;
        Ok(Some(SecretString::new(secret.to_owned())))
    }

    pub fn load_tokens(&self, store: &dyn CredentialStore, account: &SavedAccount) -> Result<Option<OAuthTokens>, String> {
        let Some(bytes) = store.get(&account.token_key()).map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let tokens = OAuthTokens::from_json(bytes.as_bytes()).map_err(|error| error.to_string())?;
        if !account.transport.granted(&tokens.scope) {
            return Err("The saved grant lacks permission for this transport. Reconnect in Mail.".into());
        }
        Ok(Some(tokens))
    }

    pub fn commit_sign_in(
        &self,
        store: &dyn CredentialStore,
        attempt: u64,
        mut account: SavedAccount,
        tokens: &OAuthTokens,
        stored_secret: Option<&SecretString>,
        cancel: &CancelToken,
    ) -> Result<SavedAccount, String> {
        let mut writes = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if cancel.is_cancelled() || attempt != writes.attempt {
            return Err("Sign-in cancelled".into());
        }
        let mut config = self.load()?;
        if writes.before.take().as_ref() != Some(&config) {
            return Err("The saved accounts changed. Start sign-in again.".into());
        }
        if !account.transport.granted(&tokens.scope) {
            return Err("Gmail did not grant the required permissions".into());
        }
        if stored_secret.is_some_and(|secret| !valid_secret(secret.as_str())) {
            return Err("Enter a valid secret for this client.".into());
        }
        account.generation = generation()?;
        account.has_client_secret = stored_secret.is_some();
        SavedAccount::parse(&account.json())?;
        let pair = tokens.to_secret_json();
        OAuthTokens::from_json(pair.as_str().as_bytes()).map_err(|error| error.to_string())?;
        if let Some(old) = config.accounts.iter().find(|saved| saved.email.eq_ignore_ascii_case(&account.email)) {
            self.stage(&[old, &account])?;
        } else {
            self.stage(&[&account])?;
        }
        config.upsert_active(account.clone());
        let result = (|| {
            set_checked(store, &account.token_key(), pair.as_str().as_bytes())?;
            if cancel.is_cancelled() {
                return Err("Sign-in cancelled".to_owned());
            }
            if let Some(secret) = stored_secret {
                set_checked(store, &account.secret_key(), secret.as_str().as_bytes())?;
            }
            store.check_access().map_err(|error| error.to_string())?;
            self.publish(&config, Some(cancel))
        })();
        if let Err(cleanup) = self.recover_locked(store) {
            if let Err(error) = &result {
                return Err(format!("{error}. Recovery is pending. {cleanup}"));
            }
            // The new identity is already durable. Never report a failed
            // sign-in after the pointer has moved. Retry cleanup on startup.
            makepad_widgets::log!("mail: old credential cleanup will resume on startup");
        }
        result.map(|()| account)
    }

    /// Serialized with sign-in and disconnect. A stale worker cannot restore
    /// a deleted grant or overwrite a newer rotation from another manager.
    pub(crate) fn rotate(
        &self,
        store: &dyn CredentialStore,
        account: &SavedAccount,
        previous: &SecretString,
        tokens: &OAuthTokens,
        cancel: &CancelToken,
    ) -> Result<(), String> {
        let _guard = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !self.load()?.accounts.contains(account) {
            return Err("The saved account changed".into());
        }
        let saved = self.load_tokens(store, account)?.ok_or("The saved credentials are missing")?;
        let next = tokens.to_secret_json();
        if saved.to_secret_json() == next {
            return Ok(());
        }
        if saved.refresh_token != *previous || !account.transport.granted(&tokens.scope) {
            return Err("The saved grant changed. Reconnect in Mail.".into());
        }
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        set_checked(store, &account.token_key(), next.as_str().as_bytes())
    }

    pub fn disconnect(&self, store: &dyn CredentialStore, account: &SavedAccount) -> Result<Option<OAuthTokens>, String> {
        let mut writes = self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        writes.before = None;
        self.recover_locked(store)?;
        let mut config = self.load()?;
        if !config.accounts.contains(account) {
            return if config.accounts.iter().any(|saved| saved.email.eq_ignore_ascii_case(&account.email)) {
                Err("The saved account changed. Reload Mail before signing out.".into())
            } else {
                Ok(None)
            };
        }
        let tokens = self.load_tokens(store, account)?;
        self.stage(&[account])?;
        config.remove(&account.email);
        self.publish(&config, None)?;
        self.recover_locked(store).map_err(|error| format!("Disconnected. Credential cleanup is pending. {error}"))?;
        Ok(tokens)
    }
}

/// `gmail:tokens:<lower-case email>`
pub fn token_store_key(email: &str) -> String {
    format!("gmail:tokens:{}", email.trim().to_lowercase())
}

/// `gmail:client-secret:<sha256 hex of the client id>`
pub fn client_secret_store_key(client_id: &str) -> String {
    format!("gmail:client-secret:{}", sha256_hex(client_id.as_bytes()))
}

/// The OAuth client from `MAKEPAD_GMAIL_CLIENT_ID` and
/// `MAKEPAD_GMAIL_CLIENT_SECRET`. Neither is ever written to disk or a log.
#[cfg(test)]
pub fn env_client_credentials() -> (Option<String>, Option<SecretString>) {
    (None, None)
}

#[cfg(not(test))]
pub fn env_client_credentials() -> (Option<String>, Option<SecretString>) {
    let read = |key: &str| {
        std::env::var(key)
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    let id = read("MAKEPAD_GMAIL_CLIENT_ID");
    let secret = id.as_ref().and_then(|_| read("MAKEPAD_GMAIL_CLIENT_SECRET")).map(SecretString::new);
    (id, secret)
}

/// A vault key held in memory that counts each request: the tests' Keychain.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestKey {
    key: Mutex<Option<Vec<u8>>>,
    pub(crate) deny: std::sync::atomic::AtomicBool,
    loads: std::sync::atomic::AtomicUsize,
    creates: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl TestKey {
    pub(crate) fn holding(key: [u8; 32]) -> Self {
        Self { key: Mutex::new(Some(key.to_vec())), ..Default::default() }
    }
    /// How often the key was read, and how often one was stored.
    pub(crate) fn requests(&self) -> (usize, usize) {
        use std::sync::atomic::Ordering::SeqCst;
        (self.loads.load(SeqCst), self.creates.load(SeqCst))
    }
}

#[cfg(test)]
impl MasterKeyProvider for TestKey {
    fn load(&self) -> Result<Option<SecretBytes>, CredentialError> {
        use std::sync::atomic::Ordering::SeqCst;
        self.loads.fetch_add(1, SeqCst);
        if self.deny.load(SeqCst) {
            return Err(CredentialError::AccessDenied("the test refused".into()));
        }
        Ok(self.key.lock().unwrap().clone().map(SecretBytes::new))
    }
    fn create(&self, key: &[u8]) -> Result<bool, CredentialError> {
        self.creates.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut stored = self.key.lock().unwrap();
        if stored.is_some() {
            return Ok(false);
        }
        *stored = Some(key.to_vec());
        Ok(true)
    }
}

/// The items an earlier Mail kept, held in memory: the tests' legacy
/// Keychain. It records every name asked for.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestLegacy {
    items: HashMap<String, Vec<u8>>,
    pub(crate) deny: std::sync::atomic::AtomicBool,
    asked: Mutex<Vec<String>>,
}

#[cfg(test)]
impl TestLegacy {
    pub(crate) fn holding(items: &[(&str, &[u8])]) -> Self {
        Self { items: items.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect(), ..Default::default() }
    }
    /// Every name asked for, in order.
    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl LegacySecrets for TestLegacy {
    fn get(&self, name: &str) -> Result<Option<SecretBytes>, CredentialError> {
        self.asked.lock().unwrap().push(name.to_owned());
        if self.deny.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(CredentialError::AccessDenied("the test refused".into()));
        }
        Ok(self.items.get(name).cloned().map(SecretBytes::new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gmail::testutil::TempDir;

    #[test]
    fn vault_distinguishes_absent_locked_denied_and_broken() {
        for tpm in [0, 0x100] {
            assert!(matches!(vault_status(tpm), Err(CredentialError::Unavailable(_))));
            assert!(matches!(vault_status(tpm | 1), Err(CredentialError::AccessDenied(_))));
            assert_eq!(vault_status(tpm | 2), Ok(()));
        }
        assert!(matches!(vault_status(-13), Err(CredentialError::AccessDenied(_))));
        assert!(matches!(vault_status(-5), Err(CredentialError::Io(_))));
        assert_eq!(env_client_credentials(), (None, None));
    }

    fn account(email: &str) -> SavedAccount {
        SavedAccount {
            email: email.to_owned(), client_id: "desktop.apps.googleusercontent.com".into(),
            ..Default::default()
        }
    }

    fn pair(refresh: &str, scope: &str) -> OAuthTokens {
        OAuthTokens {
            access_token: SecretString::new("synthetic-access".into()),
            refresh_token: SecretString::new(refresh.into()),
            expires_at_unix: 3600,
            refresh_margin_secs: 300,
            scope: scope.into(),
        }
    }

    struct FaultStore<'a> {
        inner: &'a MemoryCredentialStore,
        after: &'static str,
        cancel: Option<CancelToken>,
    }

    impl CredentialStore for FaultStore<'_> {
        fn get(&self, key: &str) -> Result<Option<SecretBytes>, CredentialError> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, bytes: &[u8]) -> Result<(), CredentialError> {
            self.inner.set(key, bytes)?;
            if key.starts_with(self.after) {
                if let Some(cancel) = &self.cancel {
                    cancel.cancel();
                } else {
                    return Err(CredentialError::Io("injected failure".into()));
                }
            }
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), CredentialError> {
            self.inner.delete(key)
        }
    }

    #[test]
    fn changing_primary_keeps_order_and_checks_the_account_generation() {
        let dir = TempDir::new("primary");
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        let mut config = AccountsConfig::default();
        let first = account("one@example.test");
        let second = account("two@example.test");
        config.upsert_active(first.clone());
        config.upsert_active(second.clone());
        store.save(&config).unwrap();
        let mut latest = store.set_primary(&first).unwrap();
        assert_eq!(latest.active(), Some(&first));
        assert_eq!(store.load().unwrap(), latest);
        let updated = SavedAccount { transport: Transport::GmailSmtpImap, ..first.clone() };
        latest.upsert_active(updated.clone());
        store.save(&latest).unwrap();
        assert!(store.set_primary(&first).is_err());
        assert_eq!(store.load().unwrap().accounts, vec![updated, second]);
    }

    #[test]
    fn failed_reconnect_keeps_other_accounts_and_existing_credentials() {
        use crate::gmail::oauth::{FULL_MAIL_SCOPE, GMAIL_SCOPES};
        let dir = TempDir::new("reconnect");
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        let secrets = MemoryCredentialStore::new();
        let initial = pair("old-refresh", GMAIL_SCOPES);
        let old_secret = SecretString::new("original-secret".into());
        let cancel = CancelToken::new();
        for email in ["other@example.test", "a@example.test"] {
            let attempt = store.preflight(&secrets).unwrap();
            store.commit_sign_in(&secrets, attempt, account(email), &initial, Some(&old_secret), &cancel).unwrap();
        }
        let original = store.load().unwrap();
        let original_keys = secrets.items().clone();
        let mut updated = original.active().unwrap().clone();
        updated.transport = Transport::GmailSmtpImap;
        let next = pair("next-refresh", FULL_MAIL_SCOPE);
        let secret = SecretString::new("new-secret".into());
        let first = store.preflight(&secrets).unwrap();
        let second = store.preflight(&secrets).unwrap();
        assert!(store.commit_sign_in(&secrets, first, updated.clone(), &next, Some(&secret), &cancel).is_err());
        assert!(store.commit_sign_in(&secrets, second, updated.clone(), &initial, Some(&secret), &cancel).is_err());
        for after in ["gmail:tokens:", "gmail:client-secret:"] {
            for cancelled in [false, true] {
                let cancel = CancelToken::new();
                let fault = FaultStore { inner: &secrets, after, cancel: cancelled.then(|| cancel.clone()) };
                let attempt = store.preflight(&fault).unwrap();
                assert!(store.commit_sign_in(&fault, attempt, updated.clone(), &next, Some(&secret), &cancel).is_err());
                assert_eq!(store.load().unwrap(), original);
                assert!(*secrets.items() == original_keys);
                assert!(!store.path.with_extension("pending").exists());
            }
        }
        let attempt = store.preflight(&secrets).unwrap();
        let saved = store.commit_sign_in(&secrets, attempt, updated, &next, Some(&secret), &cancel).unwrap();
        let config = store.load().unwrap();
        assert_eq!(config.accounts.len(), 2);
        assert_eq!(config.active(), Some(&saved));
        assert_eq!(config.accounts[0], original.accounts[0]);
        assert!(store.load_tokens(&secrets, original.active().unwrap()).unwrap().is_none());
        assert_eq!(store.load_tokens(&secrets, &saved).unwrap().unwrap().refresh_token, next.refresh_token);
        assert_eq!(store.client_secret(&secrets, &saved.client_id).unwrap(), Some(secret));
        assert_eq!(store.client_secret(&secrets, "different.apps.googleusercontent.com").unwrap(), None);
        let json = std::fs::read_to_string(&store.path).unwrap();
        for sensitive in ["old-refresh", "next-refresh", "new-secret", "original-secret", "synthetic-access"] {
            assert!(!json.contains(sensitive));
        }
        let attempt = store.preflight(&secrets).unwrap();
        std::fs::write(&store.path, b"{").unwrap();
        assert!(store.commit_sign_in(&secrets, attempt, saved, &next, None, &cancel).is_err());
        assert!(store.preflight(&secrets).is_err());
        assert_eq!(std::fs::read(&store.path).unwrap(), b"{");
    }

    #[test]
    fn interrupted_publication_preserves_only_the_referenced_generation() {
        use crate::gmail::oauth::GMAIL_SCOPES;
        let dir = TempDir::new("publication");
        let secrets = MemoryCredentialStore::new();
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        let original = pair("original", GMAIL_SCOPES);
        let newer = pair("replacement", GMAIL_SCOPES);
        let cancel = CancelToken::new();
        let attempt = store.preflight(&secrets).unwrap();
        let first = store.commit_sign_in(&secrets, attempt, account("a@example.test"), &original, None, &cancel).unwrap();
        let second = SavedAccount { generation: generation().unwrap(), ..first.clone() };
        for published in [false, true] {
            store.stage(&[&first, &second]).unwrap();
            secrets.set(&second.token_key(), newer.to_secret_json().as_str().as_bytes()).unwrap();
            if published {
                let mut config = store.load().unwrap();
                config.upsert_active(second.clone());
                store.save(&config).unwrap();
            }
            let reopened = AccountConfigStore::new(store.path.clone());
            reopened.recover(&secrets).unwrap();
            reopened.recover(&secrets).unwrap();
            let current = if published { &second } else { &first };
            assert_eq!(reopened.load().unwrap().active(), Some(current));
            assert!(reopened.load_tokens(&secrets, current).unwrap().is_some());
            assert_eq!(secrets.items().len(), 1);
        }
        assert!(store.rotate(&secrets, &first, &original.refresh_token, &newer, &cancel).is_err());
        assert!(store.disconnect(&secrets, &first).is_err());
        assert_eq!(store.disconnect(&secrets, &second).unwrap().unwrap().refresh_token, newer.refresh_token);
        assert!(store.rotate(&secrets, &second, &newer.refresh_token, &original, &cancel).is_err());
        assert!(secrets.items().is_empty());
        assert_eq!(store.load().unwrap(), AccountsConfig::default());
    }

    #[test]
    fn secret_debug_is_redacted() {
        let secret = SecretString::new("top-secret".into());
        let shown = format!("{secret:?}");
        assert!(!shown.contains("top-secret"));
        assert_eq!(shown, "[REDACTED]");
        assert_eq!(format!("{:?}", SecretBytes::new(b"top-secret".to_vec())), "[REDACTED]");
        assert_eq!(secret.as_str(), "top-secret", "the value stays readable to its owner");
        let wrapped = format!("{:?}", Some(secret));
        assert_eq!(wrapped, "Some([REDACTED])", "redaction holds inside other values");
    }

    fn round_trip(store: &dyn CredentialStore) {
        assert_eq!(store.get("gmail:tokens:a@x.test").unwrap(), None, "empty at first");
        store.set("gmail:tokens:a@x.test", b"one").unwrap();
        assert_eq!(store.get("gmail:tokens:a@x.test").unwrap().unwrap().as_bytes(), b"one");
        store.set("gmail:tokens:a@x.test", b"two-longer").unwrap();
        assert_eq!(
            store.get("gmail:tokens:a@x.test").unwrap().unwrap().as_bytes(),
            b"two-longer",
            "a second set overwrites"
        );
        assert_eq!(store.get("gmail:tokens:b@x.test").unwrap(), None, "accounts are separate");
        store.delete("gmail:tokens:a@x.test").unwrap();
        assert_eq!(store.get("gmail:tokens:a@x.test").unwrap(), None, "deleted");
        store.delete("gmail:tokens:a@x.test").unwrap();
    }

    #[test]
    fn memory_store_upsert_get_delete_round_trip() {
        round_trip(&MemoryCredentialStore::new());
        // The file vault follows the same contract (its protection is DPAPI on Windows).
        let dir = TempDir::new("vault");
        round_trip(&WindowsDpapiStore::new(dir.path().join("vault")));
        round_trip(&MasterKeyVault::new(dir.path().join(VAULT_FILE), Arc::new(TestKey::default())));
        assert!(matches!(
            UnavailableCredentialStore.get("x"),
            Err(CredentialError::Unavailable(_))
        ));
    }

    #[test]
    fn account_config_round_trip_never_writes_secrets() {
        let dir = TempDir::new("accounts");
        let store = AccountConfigStore::new(dir.path().join("mail").join("accounts.json"));
        assert_eq!(store.load().unwrap(), AccountsConfig::default(), "a missing file is an empty list");
        let mut config = AccountsConfig::default();
        config.upsert_active(SavedAccount {
            email: "user@gmail.com".into(),
            client_id: "123456.apps.googleusercontent.com".into(),
            has_client_secret: true,
            ..Default::default()
        });
        store.save(&config).unwrap();
        assert_eq!(store.load().unwrap(), config, "reloads identically");
        assert_eq!(store.load().unwrap().active().map(|a| a.email.as_str()), Some("user@gmail.com"));
        std::thread::scope(|scope| {
            let writers = (0..8).map(|_| scope.spawn(|| store.save(&config))).collect::<Vec<_>>();
            for writer in writers { writer.join().unwrap().unwrap(); }
        });
        assert_eq!(store.load().unwrap(), config, "concurrent atomic replacements leave a complete file");
        let raw = std::fs::read_to_string(dir.path().join("mail").join("accounts.json")).unwrap();
        for key in ["\"refresh_token\"", "\"access_token\"", "\"client_secret\""] {
            assert!(!raw.contains(key), "{key} must never be written: {raw}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.path().join("mail").join("accounts.json")), 0o600);
            assert_eq!(mode(&dir.path().join("mail")), 0o700);
        }
        let cache = store.cache_path_for("User@Gmail.com");
        assert_eq!(cache, store.cache_path_for("user@gmail.com"), "one cache per account");
        assert!(!cache.to_string_lossy().contains("user"), "the address is not in the file name");
        assert_eq!(store.bookkeeping_dir(), dir.path().join("mail").join("bookkeeping"), "the workbooks are kept beside the account list");
        config.remove("USER@gmail.com");
        assert_eq!(config, AccountsConfig::default(), "removing the last account clears the active one");
        std::fs::write(dir.path().join("mail").join("accounts.json"), b"{\"version\":1,").unwrap();
        assert!(store.load().is_err(), "malformed JSON is an error");
        std::fs::write(dir.path().join("mail").join("accounts.json"), b"{\"version\":2,\"accounts\":[]}").unwrap();
        assert!(store.load().is_err(), "an unknown version is an error");
        assert_eq!(token_store_key(" User@Gmail.com "), "gmail:tokens:user@gmail.com");
        assert!(client_secret_store_key("abc").starts_with("gmail:client-secret:ba7816bf"));
    }

    /// Two sign-ins with a client secret, a rotation, a sign-out and every
    /// read in between ask for the vault key at most once; a reopened vault
    /// reads it once more and then never again.
    #[test]
    fn vault_asks_for_its_one_key_at_most_once() {
        use crate::gmail::oauth::GMAIL_SCOPES;
        let dir = TempDir::new("vault-once");
        let path = dir.path().join(VAULT_FILE);
        let key = Arc::new(TestKey::default());
        let vault = MasterKeyVault::new(path.clone(), key.clone());
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        assert_eq!(vault.get("gmail:tokens:a@example.test").unwrap(), None);
        vault.delete("gmail:tokens:a@example.test").unwrap();
        assert_eq!(key.requests(), (0, 0), "no vault yet: nothing to ask for");
        let (cancel, secret) = (CancelToken::new(), SecretString::new("client-secret-value".into()));
        let mut saved = Vec::new();
        for email in ["one@example.test", "two@example.test"] {
            let attempt = store.preflight(&vault).unwrap();
            let tokens = pair("refresh-value", GMAIL_SCOPES);
            saved.push(store.commit_sign_in(&vault, attempt, account(email), &tokens, Some(&secret), &cancel).unwrap());
        }
        for account in &saved {
            assert!(store.load_tokens(&vault, account).unwrap().is_some());
        }
        assert_eq!(store.client_secret(&vault, &saved[0].client_id).unwrap(), Some(secret.clone()));
        let rotated = OAuthTokens { access_token: SecretString::new("rotated-access".into()), ..pair("refresh-value", GMAIL_SCOPES) };
        store.rotate(&vault, &saved[0], &rotated.refresh_token, &rotated, &cancel).unwrap();
        assert!(store.disconnect(&vault, &saved[1]).unwrap().is_some());
        assert_eq!(key.requests(), (0, 1), "the key is made once and never read back");

        let file = std::fs::read(&path).unwrap();
        assert!(file.starts_with(b"MPMV1\0\0\0"));
        let shown = String::from_utf8_lossy(&file);
        for plain in ["client-secret-value", "refresh-value", "rotated-access", "one@example.test", "gmail:tokens"] {
            assert!(!shown.contains(plain), "{plain} is sealed");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let reopened = MasterKeyVault::new(path, key.clone());
        assert_eq!(store.load_tokens(&reopened, &saved[0]).unwrap().unwrap().access_token, rotated.access_token);
        assert!(store.load_tokens(&reopened, &saved[1]).unwrap().is_none(), "signed out");
        assert_eq!(store.client_secret(&reopened, &saved[0].client_id).unwrap(), Some(secret));
        let attempt = store.preflight(&reopened).unwrap();
        store.commit_sign_in(&reopened, attempt, account("three@example.test"), &pair("third", GMAIL_SCOPES), None, &cancel).unwrap();
        assert_eq!(key.requests(), (1, 1), "a reopened vault reads its key once");
    }

    /// A damaged file, a wrong key, a key gone from the Keychain and a
    /// refused prompt each fail without touching the file. Only a sign-in
    /// sets an unreadable vault aside, and never one it was refused.
    #[test]
    fn unreadable_vault_fails_cleanly_and_only_a_sign_in_sets_it_aside() {
        use crate::gmail::oauth::GMAIL_SCOPES;
        let dir = TempDir::new("vault-unreadable");
        let path = dir.path().join(VAULT_FILE);
        let name = "gmail:tokens:a@example.test";
        let sealed = MasterKeyVault::new(path.clone(), Arc::new(TestKey::holding([7; 32])));
        sealed.set(name, b"secret").unwrap();
        let good = std::fs::read(&path).unwrap();
        let mut flipped = good.clone();
        *flipped.last_mut().unwrap() ^= 1;
        let cases = [
            ("damaged", flipped, TestKey::holding([7; 32])),
            ("truncated", good[..20].to_vec(), TestKey::holding([7; 32])),
            ("foreign", b"not a vault at all, but long enough to hold a nonce".to_vec(), TestKey::holding([7; 32])),
            ("wrong key", good.clone(), TestKey::holding([9; 32])),
            ("key gone", good.clone(), TestKey::default()),
        ];
        for (case, bytes, key) in cases {
            std::fs::write(&path, &bytes).unwrap();
            let key = Arc::new(key);
            let vault = MasterKeyVault::new(path.clone(), key.clone());
            assert!(matches!(vault.get(name), Err(CredentialError::InvalidData(_))), "{case}");
            assert!(matches!(vault.set(name, b"other"), Err(CredentialError::InvalidData(_))), "{case}");
            assert!(matches!(vault.delete(name), Err(CredentialError::InvalidData(_))), "{case}");
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{case}: never overwritten");
            assert!(key.requests().0 <= 1 && key.requests().1 == 0, "{case}: no new key over an old vault");
        }

        // A refused prompt is an answer for this request only, and sets nothing aside.
        std::fs::write(&path, &good).unwrap();
        let key = Arc::new(TestKey::holding([7; 32]));
        key.deny.store(true, std::sync::atomic::Ordering::SeqCst);
        let vault = MasterKeyVault::new(path.clone(), key.clone());
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        assert!(matches!(vault.get(name), Err(CredentialError::AccessDenied(_))));
        assert!(store.preflight(&vault).unwrap_err().contains("refused access"));
        assert_eq!((key.requests(), std::fs::read(&path).unwrap()), ((2, 0), good.clone()));
        key.deny.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(vault.get(name).unwrap().unwrap().as_bytes(), b"secret", "the next request may ask again");

        // With the key gone, signing in keeps the old file beside a new vault.
        let key = Arc::new(TestKey::default());
        let vault = MasterKeyVault::new(path.clone(), key.clone());
        assert!(store.load_tokens(&vault, &account("a@example.test")).is_err());
        let attempt = store.preflight(&vault).unwrap();
        let cancel = CancelToken::new();
        let saved = store.commit_sign_in(&vault, attempt, account("a@example.test"), &pair("new", GMAIL_SCOPES), None, &cancel).unwrap();
        assert!(store.load_tokens(&vault, &saved).unwrap().is_some());
        assert_eq!(key.requests(), (1, 1));
        let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("secrets.vault.unreadable-")).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read(aside[0].path()).unwrap(), good, "the unreadable vault is kept as it was");
    }

    /// Accounts saved before the vault, each with a client secret, and the
    /// items an earlier Mail kept for them beside ones it left behind.
    fn legacy_accounts(dir: &TempDir, emails: &[&str]) -> (AccountConfigStore, Vec<SavedAccount>, Arc<TestLegacy>) {
        use crate::gmail::oauth::GMAIL_SCOPES;
        let store = AccountConfigStore::new(dir.path().join("accounts.json"));
        let mut config = AccountsConfig::default();
        let mut items = Vec::new();
        for email in emails {
            let account = SavedAccount { has_client_secret: true, generation: generation().unwrap(), ..account(email) };
            let older = SavedAccount { generation: generation().unwrap(), ..account.clone() };
            items.push((account.token_key(), pair(&format!("refresh-{email}"), GMAIL_SCOPES).to_secret_json().as_str().as_bytes().to_vec()));
            items.push((account.secret_key(), b"legacy-client-secret".to_vec()));
            items.push((older.token_key(), b"an older generation".to_vec()));
            items.push((token_store_key(email), b"from before generations".to_vec()));
            config.upsert_active(account);
        }
        items.push((format!("probe-{}", generation().unwrap()), b"mail".to_vec()));
        store.save(&config).unwrap();
        let items: Vec<(&str, &[u8])> = items.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
        (store, config.accounts, Arc::new(TestLegacy::holding(&items)))
    }

    /// Exactly the token and client secret the account list names move
    /// into a new vault, once: neither a second import nor a reopened vault
    /// reads the old items again.
    #[test]
    fn legacy_sign_in_moves_into_the_vault_once() {
        let dir = TempDir::new("legacy-import");
        let (store, accounts, legacy) = legacy_accounts(&dir, &["a@example.test"]);
        let path = dir.path().join(VAULT_FILE);
        let key = Arc::new(TestKey::default());
        let vault = MasterKeyVault::new(path.clone(), key.clone()).importing(legacy.clone());
        vault.import_legacy(&accounts).unwrap();
        let account = &accounts[0];
        assert_eq!(legacy.asked(), [account.token_key(), account.secret_key()], "only the two items the account names");
        assert_eq!(key.requests(), (0, 1), "one new vault key, never read back");
        assert_eq!(store.load_tokens(&vault, account).unwrap().unwrap().refresh_token.as_str(), "refresh-a@example.test");
        assert_eq!(store.client_secret(&vault, &account.client_id).unwrap().unwrap().as_str(), "legacy-client-secret");
        assert_eq!(vault.get(&token_store_key(&account.email)).unwrap(), None, "items it did not name stay behind");
        let shown = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(!shown.contains("refresh-a@example.test") && !shown.contains("legacy-client-secret"), "sealed");

        vault.import_legacy(&accounts).unwrap();
        let reopened = MasterKeyVault::new(path, key.clone()).importing(legacy.clone());
        reopened.import_legacy(&accounts).unwrap();
        assert!(store.load_tokens(&reopened, account).unwrap().is_some());
        assert_eq!(legacy.asked().len(), 2, "the old items are never read again");
        assert_eq!(key.requests(), (1, 1));
    }

    /// With a vault in place, or no account listed, nothing is read; when
    /// none of the named items exists, no vault is made.
    #[test]
    fn legacy_items_are_read_only_before_the_first_vault() {
        let dir = TempDir::new("legacy-skip");
        let (store, accounts, legacy) = legacy_accounts(&dir, &["a@example.test"]);
        let path = dir.path().join(VAULT_FILE);
        let key = Arc::new(TestKey::default());
        MasterKeyVault::new(path.clone(), key.clone()).importing(legacy.clone()).import_legacy(&[]).unwrap();
        assert!(legacy.asked().is_empty() && !path.exists(), "no account, nothing to bring over");

        let unrelated = Arc::new(TestLegacy::holding(&[("gmail:tokens:other@example.test", b"other")]));
        MasterKeyVault::new(path.clone(), key.clone()).importing(unrelated.clone()).import_legacy(&accounts).unwrap();
        assert_eq!(unrelated.asked().len(), 2);
        assert!(!path.exists() && key.requests() == (0, 0), "nothing found: no vault and no key");

        // A sign-in made the vault.
        let (plain, cancel) = (MasterKeyVault::new(path.clone(), key.clone()), CancelToken::new());
        let attempt = store.preflight(&plain).unwrap();
        let tokens = pair("signed-in", crate::gmail::oauth::GMAIL_SCOPES);
        let signed_in = store.commit_sign_in(&plain, attempt, accounts[0].clone(), &tokens, None, &cancel).unwrap();
        let file = std::fs::read(&path).unwrap();
        let vault = MasterKeyVault::new(path.clone(), key.clone()).importing(legacy.clone());
        vault.import_legacy(&accounts).unwrap();
        vault.import_legacy(&store.load().unwrap().accounts).unwrap();
        assert!(legacy.asked().is_empty(), "a vault exists: the old items are never read");
        assert_eq!(std::fs::read(&path).unwrap(), file);
        assert_eq!(store.load_tokens(&vault, &signed_in).unwrap().unwrap().refresh_token.as_str(), "signed-in");
    }

    /// The first refusal ends the import: nothing more is asked in this
    /// run, and neither a vault nor a vault key nor a changed account list
    /// is left behind. The next start asks again and brings all over.
    #[test]
    fn a_refused_legacy_item_stops_at_once_and_writes_nothing() {
        let dir = TempDir::new("legacy-refused");
        let (store, accounts, legacy) = legacy_accounts(&dir, &["a@example.test", "b@example.test"]);
        let list = std::fs::read(&store.path).unwrap();
        let path = dir.path().join(VAULT_FILE);
        let key = Arc::new(TestKey::default());
        legacy.deny.store(true, std::sync::atomic::Ordering::SeqCst);
        let vault = MasterKeyVault::new(path.clone(), key.clone()).importing(legacy.clone());
        assert!(matches!(vault.import_legacy(&accounts), Err(CredentialError::AccessDenied(_))));
        assert_eq!(legacy.asked().len(), 1, "four items named, one asked");
        vault.import_legacy(&accounts).unwrap();
        assert!(store.load_tokens(&vault, &accounts[0]).unwrap().is_none());
        assert_eq!(legacy.asked().len(), 1, "no second request in the same run");
        assert!(!path.exists() && key.requests() == (0, 0), "no vault and no vault key");
        assert_eq!(std::fs::read(&store.path).unwrap(), list, "the account list is untouched");

        legacy.deny.store(false, std::sync::atomic::Ordering::SeqCst);
        let next = MasterKeyVault::new(path, key.clone()).importing(legacy.clone());
        next.import_legacy(&accounts).unwrap();
        assert_eq!(legacy.asked().len(), 5);
        for account in &accounts {
            assert!(store.load_tokens(&next, account).unwrap().is_some());
        }
    }
}
