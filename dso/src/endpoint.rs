use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::OpenOptions,
    os::unix::{fs::{FileTypeExt, OpenOptionsExt, PermissionsExt}, io::AsRawFd, net::{UnixListener, UnixStream}},
};

pub const MAX_SOURCE: usize = 256 * 1024;
/// The local control owner allows eight seconds for a UI evaluation.
pub const CONTROL_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

#[cfg(target_arch = "wasm32")]
pub fn directory() -> io::Result<PathBuf> { Err(crate::host::unsupported()) }

#[cfg(target_arch = "wasm32")]
pub fn bind(directory: &Path, name: &str) -> io::Result<(crate::host::UnixListener, Bound)> {
    let path = directory.join(format!("{name}.sock"));
    let lock = File::create(directory.join(format!("{name}.lock")))?;
    Ok((crate::host::UnixListener::bind(&path)?, Bound { path, _lock: lock }))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn directory() -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    unsafe extern "C" { fn geteuid() -> u32; }
    let uid = unsafe { geteuid() };
    let path = std::env::temp_dir().join(format!("makepad-dso-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        other => other?,
    }
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "DSO control directory must be private and owned by the current user"));
    }
    Ok(path)
}

#[cfg_attr(makepad_os, allow(dead_code))]
pub struct Bound {
    pub path: PathBuf,
    _lock: File,
}

impl Drop for Bound {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(makepad_os, allow(dead_code))]
pub fn bind(directory: &Path, name: &str) -> io::Result<(UnixListener, Bound)> {
    unsafe extern "C" {
        fn flock(fd: i32, op: i32) -> i32;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(directory.join(format!("{name}.lock")))?;
    if unsafe { flock(lock.as_raw_fd(), 2 | 4) } != 0 {
        // LOCK_EX | LOCK_NB
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("another DSO owns the {name} socket: {}", io::Error::last_os_error()),
        ));
    }
    let path = directory.join(format!("{name}.sock"));
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_socket() => match UnixStream::connect(&path) {
            Ok(_) => return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("another DSO owns {}", path.display()))),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            Err(e) => return Err(e),
        },
        Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "unexpected socket path")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&path)?;
    let owner = Bound { path, _lock: lock };
    fs::set_permissions(&owner.path, fs::Permissions::from_mode(0o600))?;
    Ok((listener, owner))
}
