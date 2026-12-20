//! A worker obtains one snapshot. All hit-testing and menu checks reuse it.
use crate::model;
use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountInfo {
    pub path: PathBuf,
    pub label: String,
    pub kind: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub read_only: bool,
    pub removable: bool,
    pub locked: bool,
    pub overlay: bool,
}

impl MountInfo {
    fn load(path: &Path, label: &str, kind: &str) -> Self {
        let mut mount = Self {
            path: path.into(), label: label.into(), kind: kind.into(),
            ..Self::default()
        };
        if let Some((total, free, read_only)) = volume_stats(path) {
            mount.total_bytes = total;
            mount.free_bytes = free;
            mount.read_only = read_only;
        } else if model::is_makepados() && path.starts_with("/mnt") {
            // A volume may disappear while its directory is being listed.
            mount.read_only = true;
        }
        mount
    }
}

const SYSTEM_DIRS: [&str; 4] = ["/std", "/proc", "/dev", "/sys"];

/// Select the most specific containing volume, respecting path boundaries.
pub fn stat_mount<'a>(mounts: &'a [MountInfo], path: &Path) -> Option<&'a MountInfo> {
    mounts.iter().filter(|mount| path.starts_with(&mount.path))
        .max_by_key(|mount| mount.path.as_os_str().len())
}

pub fn read_only(mounts: &[MountInfo], path: &Path) -> bool {
    SYSTEM_DIRS.iter().any(|root| path.starts_with(root))
        || stat_mount(mounts, path).is_some_and(|mount| mount.read_only || mount.locked)
}

pub(super) fn discover(home: &Path) -> Vec<MountInfo> {
    let resident = model::is_makepados();
    let label = if resident { "MakepadOS" } else { "Computer" };
    let mut mounts = vec![MountInfo::load(Path::new("/"), label, "System")];
    // On MakepadOS / is volatile, while /home is backed by the store.
    // On macOS / can be sealed while the data volume remains writable.
    if home != Path::new("/") {
        mounts.push(MountInfo::load(home, "Home", "Data"));
    }
    // Darwin places these trees on the writable data volume even when
    // their parent is the sealed system volume. Include the symlink paths
    // and their canonical parents so both guard checks see the same flags.
    #[cfg(target_os = "macos")]
    for path in ["/private", "/var", "/tmp", "/Users", "/Applications", "/Library", "/usr/local"] {
        mounts.push(MountInfo::load(Path::new(path), "Data", "Data"));
    }
    for path in SYSTEM_DIRS {
        mounts.push(MountInfo {
            path: path.into(), label: model::display_name(Path::new(path)),
            kind: "System".into(), read_only: true, ..MountInfo::default()
        });
    }
    if resident {
        let mut source = MountInfo::load(Path::new("/src"), "Source", "Git");
        source.overlay = ["/overlay/src", "/overlay/deleted"].iter().any(|dir| {
            fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
        });
        mounts.push(source);
        let mut vault = MountInfo::load(Path::new("/secrets"), "Vault", "Encrypted");
        vault.locked = fs::read_dir(&vault.path).is_err();
        mounts.push(vault);
        // The mount directory itself is owned by the host. A mounted
        // child with its own flags takes precedence over this entry.
        mounts.push(MountInfo {
            path: "/mnt".into(), label: "Volumes".into(), kind: "System".into(),
            read_only: true, ..MountInfo::default()
        });
        let mut volumes = fs::read_dir("/mnt").into_iter().flatten().flatten()
            .filter_map(|entry| entry.file_type().ok()?.is_dir().then(|| entry.path()))
            .collect::<Vec<_>>();
        volumes.sort();
        for path in volumes {
            let mut volume = MountInfo::load(&path, &model::display_name(&path), "External");
            volume.removable = true;
            mounts.push(volume);
        }
    } else {
        for volume in makepad_widgets::makepad_platform::storage::mounted_volumes().unwrap_or_default() {
            let mut mount = MountInfo::load(&volume.root, &volume.name, &volume.file_system);
            mount.removable = true;
            mounts.push(mount);
        }
        // The desktop media enumerator deliberately omits manual Linux mounts.
        if cfg!(target_os = "linux") {
            if let Ok(table) = fs::read_to_string("/proc/self/mounts") {
                for (path, kind) in manual_mounts(&table) {
                    let mut mount = MountInfo::load(&path, &model::display_name(&path), kind);
                    mount.removable = true;
                    mounts.push(mount);
                }
            }
        }
    }
    mounts
}

fn manual_mounts(table: &str) -> impl Iterator<Item = (PathBuf, &str)> {
    table.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let name = fields.nth(1)?;
        if !name.starts_with("/mnt/") { return None; }
        let path = PathBuf::from(name.replace("\\040", " ").replace("\\011", "\t")
            .replace("\\012", "\n").replace("\\134", "\\"));
        Some((path, fields.next()?))
    })
}

// Darwin's statfs uses 32-bit block sizes followed by 64-bit counts.
// Match the native storage backend's 64-bit inode ABI.
#[cfg(all(target_pointer_width = "64", target_vendor = "apple"))]
fn volume_stats(path: &Path) -> Option<(u64, u64, bool)> {
    use std::{ffi::{c_char, c_int, CString}, os::unix::ffi::OsStrExt};

    #[repr(C)]
    struct StatFs {
        block_size: u32,
        io_size: i32,
        blocks: u64,
        free: u64,
        available: u64,
        files: u64,
        files_free: u64,
        fsid: [i32; 2],
        owner: u32,
        fs_type: u32,
        flags: u32,
        subtype: u32,
        type_name: [u8; 16],
        mount_on: [u8; 1024],
        mount_from: [u8; 1024],
        flags_ext: u32,
        reserved: [u32; 7],
    }
    unsafe extern "C" {
        #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
        fn statfs(path: *const c_char, out: *mut StatFs) -> c_int;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: All fields are integers. The path is terminated and both
    // arguments remain valid for the duration of statfs.
    let mut stat: StatFs = unsafe { std::mem::zeroed() };
    if unsafe { statfs(path.as_ptr(), &mut stat) } != 0 { return None; }
    let unit = u64::from(stat.block_size);
    Some((unit.saturating_mul(stat.blocks), unit.saturating_mul(stat.available), stat.flags & 1 != 0))
}

/// LP64 statvfs fields used by Linux and the resident shim.
#[cfg(all(target_pointer_width = "64", target_os = "linux"))]
fn volume_stats(path: &Path) -> Option<(u64, u64, bool)> {
    use std::{ffi::{c_char, c_int, CString}, os::unix::ffi::OsStrExt};

    #[repr(C)]
    #[derive(Default)]
    struct StatVfs {
        block_size: u64,
        fragment_size: u64,
        blocks: u64,
        free: u64,
        available: u64,
        files: u64,
        files_free: u64,
        files_available: u64,
        fsid: u64,
        flags: u64,
        namemax: u64,
        spare: [u64; 8],
    }
    unsafe extern "C" {
        fn statvfs(path: *const c_char, out: *mut StatVfs) -> c_int;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = StatVfs::default();
    // SAFETY: path is terminated and stat covers the LP64 structure including
    // the implementation-specific tail. Neither pointer escapes the call.
    if unsafe { statvfs(path.as_ptr(), &mut stat) } != 0 { return None; }
    let unit = if stat.fragment_size == 0 { stat.block_size } else { stat.fragment_size };
    Some((
        unit.saturating_mul(stat.blocks),
        unit.saturating_mul(stat.available),
        stat.flags & 1 != 0, // ST_RDONLY
    ))
}

#[cfg(not(all(target_pointer_width = "64", any(target_os = "linux", target_vendor = "apple"))))]
fn volume_stats(path: &Path) -> Option<(u64, u64, bool)> {
    makepad_widgets::makepad_platform::storage::volume_available_bytes(path)
        .ok().map(|free| (0, free, false))
}

pub(super) fn eject(path: &Path) -> Result<(), String> {
    #[cfg(all(not(makepad_os), any(target_os = "macos", target_os = "linux")))]
    {
        use std::process::Command;
        #[cfg(target_os = "macos")]
        let status = Command::new("/usr/sbin/diskutil").arg("eject").arg(path).status();
        #[cfg(target_os = "linux")]
        let status = Command::new("/usr/bin/gio").args(["mount", "--unmount"]).arg(path).status()
            .or_else(|_| Command::new("/bin/umount").arg("--").arg(path).status());
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(_) => Err("Unable to eject. Close any files on this volume and try again.".into()),
            Err(error) => Err(format!("Unable to eject: {error}")),
        }
    }
    #[cfg(any(makepad_os, not(any(target_os = "macos", target_os = "linux"))))]
    {
        let _ = path;
        Err("This system does not expose a volume eject service.".into())
    }
}

pub(super) fn unlock_vault() -> Result<(), String> {
    #[cfg(makepad_os)]
    {
        unsafe extern "C" {
            fn makepad_os_vault_unlock_tpm() -> i32;
        }
        // SAFETY: The shim owns the Vault session and takes no caller memory.
        if unsafe { makepad_os_vault_unlock_tpm() } == 0 { return Ok(()); }
    }
    Err("Couldn’t unlock with this device. Unlock the Vault with your passphrase and try again.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_mounts_follow_component_boundaries() {
        let mounts = vec![
            MountInfo { path: "/".into(), ..MountInfo::default() },
            MountInfo { path: "/mnt/photo".into(), read_only: true, ..MountInfo::default() },
            MountInfo { path: "/secrets".into(), locked: true, ..MountInfo::default() },
        ];
        for path in ["/std/lib", "/proc", "/dev/a", "/sys", "/mnt/photo/file", "/secrets"] {
            assert!(read_only(&mounts, Path::new(path)), "{path}");
        }
        for path in ["/devtools", "/system", "/mnt/photos", "/home", "/src"] {
            assert!(!read_only(&mounts, Path::new(path)), "{path}");
        }
        assert_eq!(stat_mount(&mounts, Path::new("/mnt/photo/file")).unwrap().path, Path::new("/mnt/photo"));
    }

    #[test]
    fn external_volume_names_and_kinds_come_from_the_mount_table() {
        let table = "/dev/a / ext4 rw\n/dev/b /mnt/SD\\040Card exfat ro\n/dev/c /mnt/Backup ext4 rw";
        assert_eq!(manual_mounts(table).collect::<Vec<_>>(), vec![
            (PathBuf::from("/mnt/SD Card"), "exfat"),
            (PathBuf::from("/mnt/Backup"), "ext4"),
        ]);
    }

    #[test]
    #[cfg(all(target_pointer_width = "64", any(target_os = "linux", target_os = "macos")))]
    fn capacity_has_consistent_units() {
        let (total, free, _) = volume_stats(&std::env::temp_dir()).unwrap();
        assert!(total > 0 && total >= free);
        // A saturated multiplication can otherwise make both values equal.
        assert_ne!(total, u64::MAX);
        assert_ne!(free, u64::MAX);
    }
}
