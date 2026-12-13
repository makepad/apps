//! OOS-side endpoint. All paths and executable arguments come from this module.
use crate::network_admin::{self, Policy, Reply, Request, Status, UsbKey};
use makepad_base64::{base64_decode, base64_encode, BASE64_STANDARD};
use makepad_core_util::sha256::sha256;
use makepad_micro_serde::*;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
const CONFIG: &str = "oos/system.conf";
const IMAGE: &str = "etc/oos/system.conf";
const AUTH: &str = "oos/ssh/authorized_keys";
const BOOT_ACL: &str = "tmp/makepad-dso.boot/network-acl";
const MAX_FILE: usize = 256 * 1024;

fn uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}
fn err(e: io::Error) -> String {
    e.to_string()
}
fn read_small(p: &Path) -> Option<String> {
    let mut buf = String::new();
    File::open(p)
        .ok()?
        .take(65537)
        .read_to_string(&mut buf)
        .ok()?;
    (buf.len() <= 65536).then_some(buf)
}
fn owned_dir(p: &Path, private: bool) -> Result<()> {
    let m = fs::symlink_metadata(p).map_err(err)?;
    if !m.is_dir() || m.uid() != uid() || m.mode() & if private { 0o077 } else { 0o022 } != 0 {
        return Err("Host settings directory has unexpected ownership or permissions".into());
    }
    Ok(())
}
fn plain(p: &Path) -> Result<Option<String>> {
    let m = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(err(e)),
    };
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != uid()
        || m.mode() & 0o022 != 0
        || m.len() > MAX_FILE as u64
    {
        return Err("Unsafe or oversized host settings file".into());
    }
    let f = File::open(p).map_err(err)?;
    let opened = f.metadata().map_err(err)?;
    if opened.ino() != m.ino() || opened.dev() != m.dev() {
        return Err("Host file changed during read".into());
    }
    let mut s = String::new();
    f.take(MAX_FILE as u64 + 1)
        .read_to_string(&mut s)
        .map_err(err)?;
    if s.len() > MAX_FILE {
        return Err("Host file too large".into());
    }
    Ok(Some(s))
}
// Stage on the same filesystem and compare before rename. Other uid-writable
// directories are excluded. Only the single host service handles client writes.
fn replace(p: &Path, old: Option<&str>, new: &str) -> Result<()> {
    if new.len() > MAX_FILE {
        return Err("Host settings file too large".into());
    }
    let parent = p.parent().ok_or("Settings path has no parent")?;
    let tmp = parent.join(format!(
        ".makepad-network-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Clock unavailable")?
            .as_nanos()
    ));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(err)?;
    let result = (|| {
        if old.is_some() && p.file_name().is_some_and(|n| n == "system.conf") {
            f.set_permissions(fs::Permissions::from_mode(
                fs::symlink_metadata(p).map_err(err)?.mode() & 0o777,
            ))
            .map_err(err)?;
        }
        f.write_all(new.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(err)?;
        if plain(p)?.as_deref() != old {
            return Err("Host settings changed; refresh and review again".into());
        }
        fs::rename(&tmp, p).map_err(err)?;
        File::open(parent).and_then(|d| d.sync_all()).map_err(err)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
fn conf<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines()
        .filter_map(|l| {
            let (k, v) = l.trim_start().split_once('=')?;
            if k.trim_end() != key {
                return None;
            }
            let end = v
                .as_bytes()
                .windows(2)
                .position(|pair| matches!(pair[0], b' ' | b'\t') && pair[1] == b'#');
            Some(v[..end.unwrap_or(v.len())].trim())
        })
        .last()
}
// Keep all original lines, comments, keys and duplicate-key precedence. Replace
// just the effective value, preserving that line's whitespace and inline comment.
fn set_conf(s: &str, key: &str, value: &str) -> String {
    let mut output = s.to_owned();
    let mut offset = 0;
    let mut range = None;
    for line in s.split_inclusive('\n') {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                let end = v
                    .as_bytes()
                    .windows(2)
                    .position(|p| matches!(p[0], b' ' | b'\t') && p[1] == b'#')
                    .unwrap_or(v.len());
                let part = &v[..end];
                let start = part.len() - part.trim_start_matches([' ', '\t']).len();
                let stop = part.trim_end().len().max(start);
                let base = offset + k.len() + 1;
                range = Some((base + start, base + stop));
            }
        }
        offset += line.len();
    }
    if let Some((a, b)) = range {
        output.replace_range(a..b, value);
    } else {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&format!("{key} = {value}\n"));
    }
    output
}
fn ipv4(s: &str) -> Option<String> {
    let (ip, n) = s.split_once('/').unwrap_or((s, "32"));
    let ip: u32 = Ipv4Addr::from_str(ip).ok()?.into();
    let n: u32 = n.parse().ok()?;
    if n > 32 {
        return None;
    }
    Some(format!(
        "{}/{}",
        Ipv4Addr::from(ip & u32::MAX.checked_shl(32 - n).unwrap_or(0)),
        n
    ))
}
use std::str::FromStr;
fn split_acl(s: &str) -> (Vec<String>, Vec<String>) {
    let mut four = Vec::new();
    let mut other = Vec::new();
    for word in s
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|w| !w.is_empty())
    {
        if let Some(p) = ipv4(word) {
            if !four.contains(&p) {
                four.push(p);
            }
        } else {
            other.push(word.to_owned());
        }
    }
    (four, other)
}
fn valid_other(s: &str) -> bool {
    if s == "onlink6" {
        return true;
    }
    let (a, n) = s.split_once('/').unwrap_or((s, "128"));
    !a.contains('.') && a.parse::<Ipv6Addr>().is_ok() && n.parse::<u8>().is_ok_and(|v| v <= 128)
}
fn cidrs(prefixes: &[String]) -> Result<Vec<String>> {
    if prefixes.is_empty() || prefixes.len() > 32 {
        return Err("Choose 1–32 trusted IPv4 networks; an empty list opens OOS services".into());
    }
    let mut out = Vec::new();
    for s in prefixes {
        let p = ipv4(s).ok_or("Invalid IPv4 network or prefix length")?;
        if p.ends_with("/0") {
            return Err("Choose specific trusted networks, not all IPv4 addresses".into());
        }
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out)
}

struct Host {
    root: PathBuf,
}
impl Host {
    fn path(&self, p: &str) -> PathBuf {
        self.root.join(p)
    }
    fn command(&self, bin: &str, args: &[&str]) -> Result<String> {
        // BusyBox timeout bounds the one service restart and every readback. Commands
        // inherit no caller-controlled OOS_CONF_FILES, OOS_SSH_DIR or PATH overrides.
        let out = Command::new(self.path("bin/busybox"))
            .arg("timeout")
            .arg("10")
            .arg(self.path(bin))
            .args(args)
            .env_clear()
            .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "Host command unavailable")?;
        if !out.status.success() {
            return Err("OOS command failed".into());
        }
        if out.stdout.len() > 64 * 1024 {
            return Err("Host command output too large".into());
        }
        String::from_utf8(out.stdout).map_err(|_| "Invalid host readback".into())
    }
    fn mount(&self, path: &str) -> Option<(String, String, String)> {
        let tab = read_small(&self.path("proc/self/mountinfo"))?;
        tab.lines().find_map(|l| {
            let (a, b) = l.split_once(" - ")?;
            let cols: Vec<_> = a.split_whitespace().collect();
            if cols.get(4) != Some(&path) {
                return None;
            }
            let mut fs = b.split_whitespace();
            Some(((*cols.get(5)?).into(), fs.next()?.into(), fs.next()?.into()))
        })
    }
    fn writable<T>(&self, op: impl FnOnce() -> Result<T>) -> Result<T> {
        let (opts, fs, dev) = self
            .mount("/oos")
            .ok_or("Persistent OOS data partition unavailable")?;
        if fs != "ext4" || dev != "/dev/mmcblk0p1" {
            return Err("Unexpected OOS settings mount".into());
        }
        owned_dir(&self.path("oos"), false)?;
        if opts.split(',').any(|o| o == "rw") {
            return op();
        }
        if !opts.split(',').any(|o| o == "ro")
            || self.path("tmp/oos-ui.off").exists()
            || self.path("oos-kexec.oosupd").exists()
        {
            return Err("OOS settings are unavailable during a firmware transition".into());
        }
        self.command("bin/busybox", &["mount", "-o", "remount,rw", "/oos"])
            .map_err(|_| "OOS data partition is read-only")?;
        let done = op();
        self.command("bin/busybox", &["mount", "-o", "remount,ro", "/oos"])
            .map_err(|_| "Could not restore read-only OOS data mount")?;
        done
    }
    fn config(&self) -> Result<(String, Option<String>)> {
        Ok((
            plain(&self.path(IMAGE))?.unwrap_or_default(),
            plain(&self.path(CONFIG))?,
        ))
    }
    fn boot_acl(&self) -> Result<String> {
        // OOS loads net.allow before the acquisition daemon. This root-only
        // tmpfs receipt survives helper restarts but disappears at cold boot.
        if let Some(s) = plain(&self.path(BOOT_ACL))? {
            return Ok(s);
        }
        let (base, own) = self.config()?;
        let acl = conf(own.as_deref().unwrap_or(""), "net.allow")
            .or(conf(&base, "net.allow"))
            .unwrap_or("");
        replace(&self.path(BOOT_ACL), None, acl)?;
        Ok(acl.into())
    }
    fn keys(&self) -> Result<(Option<String>, String)> {
        let dir = self.path("oos/ssh");
        if fs::symlink_metadata(&dir).is_ok() {
            owned_dir(&dir, true)?;
        }
        let own = plain(&self.path(AUTH))?;
        let seed = if own.is_none() {
            plain(&self.path("etc/oos-ssh/authorized_keys"))?.unwrap_or_default()
        } else {
            String::new()
        };
        Ok((own, seed))
    }
    fn ssh_actual(&self) -> (bool, Option<bool>) {
        let pid = read_small(&self.path("run/dropbear.pid"))
            .and_then(|p| p.trim().parse::<u32>().ok())
            .filter(|p| *p > 1);
        let Some(pid) = pid else { return (false, None) };
        let dir = self.path(&format!("proc/{pid}"));
        if !read_small(&dir.join("comm")).is_some_and(|s| s.trim() == "dropbear") {
            return (false, None);
        }
        let mut sockets = Vec::new();
        for file in ["proc/net/tcp", "proc/net/tcp6"] {
            if let Some(tab) = read_small(&self.path(file)) {
                for line in tab.lines().skip(1) {
                    let f: Vec<_> = line.split_whitespace().collect();
                    if f.get(3) == Some(&"0A") && f.get(1).is_some_and(|a| a.ends_with(":0016")) {
                        if let Some(ino) = f.get(9) {
                            sockets.push(format!("socket:[{ino}]"));
                        }
                    }
                }
            }
        }
        let listening = fs::read_dir(dir.join("fd"))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| fs::read_link(f.path()).ok())
            .any(|p| p.to_str().is_some_and(|s| sockets.iter().any(|a| a == s)));
        let password = listening
            .then(|| {
                read_small(&dir.join("cmdline")).map(|cmd| !cmd.split('\0').any(|arg| matches!(arg, "-s" | "-g" | "-w")))
            })
            .flatten();
        (listening, password)
    }
    fn status(&self) -> Result<Status> {
        let (base, own) = self.config()?;
        let get = |k: &str| conf(own.as_deref().unwrap_or(""), k).or_else(|| conf(&base, k));
        let active = self.boot_acl()?;
        let (allowed_ipv4, other_acl) = split_acl(&active);
        let saved = get("net.allow").unwrap_or("");
        let (pending, others) = split_acl(saved);
        let (ssh_running, password_auth_active) = self.ssh_actual();
        let fw = self
            .command("bin/nft", &["list", "chain", "inet", "oos_fw", "input"])
            .unwrap_or_default();
        let firewall_active = fw.contains("hook input") && fw.contains("policy drop");
        let keys = self.keys()?;
        let effective_keys = keys.0.as_deref().unwrap_or(&keys.1);
        let trusted_keys = Some(authorized(effective_keys).len());
        let host = plain(&self.path("oos/ssh/dropbear_ed25519_host_key.pub"))?
            .and_then(|s| public_key(&s, false))
            .map(|k| k.fingerprint);
        let mut h = makepad_core_util::sha256::Sha256::new();
        for s in [&base, own.as_deref().unwrap_or(""), effective_keys, &active] {
            h.update(&(s.len() as u64).to_be_bytes());
            h.update(s.as_bytes());
        }
        let mut u = [0; 8];
        u[2..].copy_from_slice(&h.finish()[..6]);
        let words = self
            .command("bin/busybox", &["ip", "addr", "show", "dev", "eth0"])
            .unwrap_or_default();
        let addresses = words
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let kind = w.next()?;
                let addr = w.next()?;
                let (ip, n) = addr.split_once('/')?;
                let ip: IpAddr = ip.parse().ok()?;
                let n: u8 = n.parse().ok()?;
                ((kind == "inet" && ip.is_ipv4() && n <= 32)
                    || (kind == "inet6" && ip.is_ipv6() && n <= 128))
                    .then(|| format!("{ip}/{n}"))
            })
            .collect();
        let gateway = read_small(&self.path("proc/net/route")).and_then(|s| {
            s.lines()
                .filter_map(|l| {
                    let f: Vec<_> = l.split_whitespace().collect();
                    if f.first() != Some(&"eth0") || f.get(1) != Some(&"00000000") {
                        return None;
                    }
                    let flags = u16::from_str_radix(f.get(3)?, 16).ok()?;
                    if flags & 3 != 3 {
                        return None;
                    }
                    Some((
                        f.get(6)?.parse::<u32>().ok()?,
                        Ipv4Addr::from(u32::from_str_radix(f.get(2)?, 16).ok()?.to_le_bytes()),
                    ))
                })
                .min_by_key(|g| g.0)
                .map(|p| p.1.to_string())
        });
        let link =
            read_small(&self.path("sys/class/net/eth0/carrier")).and_then(|s| match s.trim() {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            });
        let speed_mbps = read_small(&self.path("sys/class/net/eth0/speed"))
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|v| *v > 0);
        Ok(Status {
            revision: u64::from_be_bytes(u),
            policy: Policy {
                ssh: matches!(get("remote.ssh"), Some("1" | "true" | "on")),
                password_auth: !matches!(get("ssh.password"), Some("0" | "false" | "off")),
                allowed_ipv4: allowed_ipv4.clone(),
            },
            interface: "eth0".into(),
            addresses,
            link,
            speed_mbps,
            gateway,
            ssh_running,
            password_auth_active,
            firewall_active,
            fingerprint: host,
            trusted_keys,
            allowlist_editable: others == other_acl && other_acl.iter().all(|a| valid_other(a)),
            other_acl: other_acl
                .into_iter()
                .map(|token| {
                    if valid_other(&token) {
                        token
                    } else {
                        "unrecognized entry".into()
                    }
                })
                .collect(),
            pending_ipv4: (allowed_ipv4 != pending).then_some(pending),
        })
    }
    fn checked(&self, revision: u64) -> Result<Status> {
        let s = self.status()?;
        if s.revision != revision {
            return Err(
                "Network settings or trusted keys changed. Refresh and review again.".into(),
            );
        }
        Ok(s)
    }
    fn stage(&self, prefixes: &[String], revision: u64) -> Result<Status> {
        self.writable(|| {
            let (_, old) = self.config()?;
            let s = self.checked(revision)?;
            if !s.allowlist_editable {
                return Err("Existing non-IPv4 policy cannot be safely edited".into());
            }
            let mut new = cidrs(prefixes)?;
            if s.policy.allowed_ipv4 == new && s.pending_ipv4.is_none() {
                return Ok(s);
            }
            new.extend(s.other_acl);
            let text = set_conf(old.as_deref().unwrap_or(""), "net.allow", &new.join(" "));
            replace(&self.path(CONFIG), old.as_deref(), &text)?;
            // The boot-time nft and in-process acquisition ACL remain in effect.
            self.status()
        })
    }
    fn apply(&self, requested: &Policy, revision: u64) -> Result<Status> {
        self.writable(|| self.apply_ssh(requested, revision))
    }

    fn apply_ssh(&self, requested: &Policy, revision: u64) -> Result<Status> {
        let (_, old) = self.config()?;
        let before = self.checked(revision)?;
        if requested.allowed_ipv4 != before.policy.allowed_ipv4 {
            return Err("Trusted LAN changes require a separate next-boot confirmation".into());
        }
        if *requested == before.policy
            && requested.ssh == before.ssh_running
            && (!requested.ssh || before.password_auth_active == Some(requested.password_auth))
        {
            return Ok(before);
        }
        if !requested.password_auth
            && (requested.ssh || before.policy.password_auth)
            && before.trusted_keys.unwrap_or(0) == 0
        {
            return Err("Enroll a trusted login key before selecting key-only SSH".into());
        }
        if requested.ssh {
            if before.pending_ipv4.is_some() {
                return Err("Restart the scope to activate the staged trusted LAN before starting or restarting SSH".into());
            }
            if !before.firewall_active
                || (requested.allowed_ipv4.is_empty() && before.other_acl.is_empty())
                || !before.other_acl.iter().all(|v| valid_other(v))
                || requested
                    .allowed_ipv4
                    .iter()
                    .chain(&before.other_acl)
                    .any(|v| v.ends_with("/0"))
            {
                return Err(
                    "SSH requires a specific trusted network and an active OOS firewall".into(),
                );
            }
        }

        let mut text = old.clone().unwrap_or_default();
        let word = |b| if b { "on" } else { "off" };
        if requested.ssh != before.policy.ssh {
            text = set_conf(&text, "remote.ssh", word(requested.ssh));
        }
        if requested.password_auth != before.policy.password_auth {
            text = set_conf(&text, "ssh.password", word(requested.password_auth));
        }
        let changed = text != old.as_deref().unwrap_or("");
        if changed {
            replace(&self.path(CONFIG), old.as_deref(), &text)?;
        }
        if !requested.ssh && !before.ssh_running && !before.policy.ssh {
            return self.status();
        }
        let action = if requested.ssh { "restart" } else { "stop" };
        let applied = self.command("bin/oos-ssh", &[action]).and_then(|_| self.status());
        if let Ok(actual) = applied {
            if actual.ssh_running == requested.ssh
                && (!requested.ssh || actual.password_auth_active == Some(requested.password_auth))
            {
                return Ok(actual);
            }
        }
        if changed {
            if let Some(original) = old.as_deref() {
                replace(&self.path(CONFIG), Some(&text), original)?;
            } else if plain(&self.path(CONFIG))?.as_deref() == Some(&text) {
                fs::remove_file(self.path(CONFIG)).map_err(err)?;
                File::open(self.path("oos"))
                    .and_then(|f| f.sync_all())
                    .map_err(err)?;
            } else {
                return Err("Settings changed during SSH restart; refresh".into());
            }
        }
        let recovery = if before.ssh_running {
            "restart"
        } else {
            "stop"
        };
        let restored = self.command("bin/oos-ssh", &[recovery]).is_ok()
            && self.ssh_actual() == (before.ssh_running, before.password_auth_active);
        Err(if restored {
            "SSH change failed; previous settings and listener restored"
        } else {
            "SSH change failed; previous settings restored. Check listener on the scope"
        }
        .into())
    }

    fn candidates(&self) -> Result<Vec<(UsbKey, String)>> {
        let (_, fstype, dev) = self
            .mount("/mnt/usb")
            .ok_or("Insert a USB drive with an OOS folder")?;
        let usb = dev.strip_prefix("/dev/sd").is_some_and(|s| {
            !s.is_empty()
                && s.as_bytes()[0].is_ascii_lowercase()
                && s.as_bytes()[1..].iter().all(u8::is_ascii_digit)
        });
        if !usb || !["vfat", "exfat", "ext4"].contains(&fstype.as_str()) {
            return Err("Expected the OOS front USB mount".into());
        }
        let root = self.path("mnt/usb");
        let dir = root.join("OOS");
        let m = fs::symlink_metadata(&dir)
            .map_err(|_| "USB needs an OOS folder containing an Ed25519 .pub file")?;
        if !m.is_dir() || m.dev() != fs::metadata(&root).map_err(err)?.dev() {
            return Err("Unexpected USB OOS folder".into());
        }
        let (keys, seed) = self.keys()?;
        let existing = authorized(keys.as_deref().unwrap_or(&seed));
        let mut out = Vec::new();
        for (n, entry) in fs::read_dir(&dir).map_err(err)?.enumerate() {
            if n >= 512 {
                return Err("USB OOS folder has too many entries".into());
            }
            let e = entry.map_err(err)?;
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(".pub") || name.len() > 96 || name.chars().any(|c| c.is_control()) {
                continue;
            }
            let path = e.path();
            let before = fs::symlink_metadata(&path).map_err(err)?;
            if !before.is_file()
                || before.nlink() != 1
                || before.dev() != m.dev()
                || before.len() > 4096
            {
                continue;
            }
            // Nonblocking prevents a device/FIFO replacement from wedging the helper.
            #[cfg(target_os = "linux")]
            const NONBLOCK: i32 = 0x800;
            #[cfg(not(target_os = "linux"))]
            const NONBLOCK: i32 = 4;
            let Ok(mut f) = OpenOptions::new()
                .read(true)
                .custom_flags(NONBLOCK)
                .open(&path)
            else {
                continue;
            };
            let after = f.metadata().map_err(err)?;
            if !after.is_file() || after.ino() != before.ino() || after.dev() != before.dev() {
                continue;
            }
            let mut prefix = [0; 12];
            if f.read_exact(&mut prefix).is_err()
                || &prefix[..11] != b"ssh-ed25519"
                || !matches!(prefix[11], b' ' | b'\t')
            {
                continue;
            }
            let mut text = String::from("ssh-ed25519 ");
            if f.take(4097).read_to_string(&mut text).is_err()
                || text.len() > 4096
                || text.trim_end().lines().count() != 1
            {
                continue;
            }
            let Some(key) = public_key(&text, false) else {
                continue;
            };
            if out
                .iter()
                .any(|(k, _): &(UsbKey, String)| k.fingerprint == key.fingerprint)
            {
                continue;
            }
            if out.len() == 32 {
                return Err("USB has more than 32 keys; use a smaller selection".into());
            }
            out.push((
                UsbKey {
                    filename: name.into(),
                    enrolled: existing.contains(&key.fingerprint),
                    fingerprint: key.fingerprint,
                },
                key.line,
            ));
        }
        out.sort_by(|a, b| a.0.filename.cmp(&b.0.filename));
        Ok(out)
    }
    fn enroll(&self, fingerprint: &str, revision: u64) -> Result<Status> {
        self.writable(|| {
            let current = self.checked(revision)?;
            let (meta, line) = self
                .candidates()?
                .into_iter()
                .find(|(k, _)| k.fingerprint == fingerprint)
                .ok_or("Reviewed Ed25519 key is no longer on the USB drive")?;
            if meta.enrolled {
                return Ok(current);
            }
            let dir = self.path("oos/ssh");
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                r => r.map_err(err)?,
            }
            owned_dir(&dir, true)?;
            let (old, seed) = self.keys()?;
            self.checked(revision)?;
            let mut next = old.clone().unwrap_or(seed);
            if next.lines().count() >= 300 || authorized(&next).len() >= 100 {
                return Err("Trusted key file is full".into());
            }
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(&line);
            next.push('\n');
            replace(&self.path(AUTH), old.as_deref(), &next)?;
            self.status()
        })
    }
    fn handle(&self, r: Request) -> Reply {
        match match r {
            Request::Status => self.status().map(Reply::Status),
            Request::Apply { policy, revision } => self.apply(&policy, revision).map(Reply::Status),
            Request::Stage { prefixes, revision } => {
                self.stage(&prefixes, revision).map(Reply::Status)
            }
            Request::Usb => self
                .candidates()
                .map(|c| Reply::Keys(c.into_iter().map(|(m, _)| m).collect())),
            Request::Enroll {
                fingerprint,
                revision,
            } => self.enroll(&fingerprint, revision).map(Reply::Status),
        } {
            Ok(r) => r,
            Err(e) => Reply::Error(e),
        }
    }
}
struct Key {
    fingerprint: String,
    line: String,
}
fn wire<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let value = b.get(4..4usize.checked_add(n)?)?;
    *b = &b[4 + n..];
    Some(value)
}
fn public_key(s: &str, with_options: bool) -> Option<Key> {
    let line = s.trim();
    if line.starts_with('#') || line.len() > 16384 {
        return None;
    }
    let mut tokens = line.split_ascii_whitespace();
    let mut kind = tokens.next()?;
    if with_options
        && !(kind.starts_with("ssh-") || kind.starts_with("ecdsa-") || kind.starts_with("sk-"))
    {
        let mut quoted = false;
        let mut escape = false;
        let off = line
            .char_indices()
            .find(|(_, c)| {
                if escape {
                    escape = false;
                    return false;
                }
                if *c == '\\' {
                    escape = true;
                    return false;
                }
                if *c == '"' {
                    quoted = !quoted;
                }
                !quoted && c.is_ascii_whitespace()
            })?
            .0;
        tokens = line[off..].split_ascii_whitespace();
        kind = tokens.next()?;
    }
    if !with_options && kind != "ssh-ed25519" {
        return None;
    }
    let encoded = tokens.next()?;
    if encoded.len() > 12000 {
        return None;
    }
    let blob = base64_decode(encoded.as_bytes()).ok()?;
    if base64_encode(&blob, &BASE64_STANDARD) != encoded.as_bytes() {
        return None;
    }
    let mut bytes = &blob[..];
    if wire(&mut bytes)? != kind.as_bytes() {
        return None;
    }
    let valid = match kind {
        "ssh-ed25519" | "sk-ssh-ed25519@openssh.com" => {
            let p = wire(&mut bytes)?;
            p.len() == 32 && p.iter().any(|b| *b != 0)
        }
        "ssh-rsa" => {
            let e = wire(&mut bytes)?;
            let n = wire(&mut bytes)?;
            let n = &n[n.iter().position(|v| *v != 0)?..];
            !e.is_empty() && n.len() * 8 - n[0].leading_zeros() as usize >= 2048
        }
        "ecdsa-sha2-nistp256"
        | "ecdsa-sha2-nistp384"
        | "ecdsa-sha2-nistp521"
        | "sk-ecdsa-sha2-nistp256@openssh.com" => {
            let curve = std::str::from_utf8(wire(&mut bytes)?).ok()?;
            let point = wire(&mut bytes)?;
            let width = match curve {
                "nistp256" => 65,
                "nistp384" => 97,
                "nistp521" => 133,
                _ => return None,
            };
            kind.contains(curve) && point.len() == width && point[0] == 4
        }
        _ => false,
    };
    if !valid || kind.starts_with("sk-") && wire(&mut bytes)?.is_empty() || !bytes.is_empty() {
        return None;
    }
    let digest = String::from_utf8(base64_encode(&sha256(&blob), &BASE64_STANDARD)).ok()?;
    Some(Key {
        fingerprint: format!("SHA256:{}", digest.trim_end_matches('=')),
        line: format!("{kind} {encoded}"),
    })
}
fn authorized(s: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for k in s.lines().take(300).filter_map(|l| public_key(l, true)) {
        if !keys.contains(&k.fingerprint) {
            keys.push(k.fingerprint);
        }
    }
    keys
}
pub(crate) fn serve() -> Result<()> {
    let host = Host { root: "/".into() };
    if !cfg!(all(target_os = "linux", target_arch = "aarch64"))
        || uid() != 0
        || !fs::read("/sys/firmware/devicetree/base/compatible")
            .is_ok_and(|b| b.split(|v| *v == 0).any(|name| name == b"rigol,dho900"))
    {
        return Err("Network management requires the OOS host on the scope".into());
    }
    let dir = host.path("tmp/makepad-runtime/tmp/dso-home");
    owned_dir(&dir, true)?;
    owned_dir(&host.path("tmp/makepad-dso.boot"), true)?;
    let (listener, _owner) = crate::endpoint::bind(&dir, "network-admin").map_err(err)?;
    host.boot_acl()?;
    for socket in listener.incoming().flatten() {
        respond(&host, socket);
    }
    Ok(())
}

fn respond(host: &Host, mut socket: std::os::unix::net::UnixStream) {
    let timeout = Some(Duration::from_secs(2));
    if socket.set_read_timeout(timeout).is_err() || socket.set_write_timeout(timeout).is_err() {
        return;
    }
    let reply = match network_admin::receive(&socket)
        .ok()
        .and_then(|s| Request::deserialize_json_strict(&s).ok())
    {
        Some(r) => host.handle(r),
        None => Reply::Error("Invalid network management request".into()),
    };
    let _ = socket.write_all(reply.serialize_json().as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const GLOBAL: &str =
        "remote.ssh = off\nssh.password = on\nnet.allow = 192.0.2.0/24 fd12::/64 onlink6\n";
    const MOUNT:&str="20 1 179:1 / /oos rw,noatime - ext4 /dev/mmcblk0p1 rw\n21 1 8:1 / /mnt/usb rw,nodev,nosuid,noexec - vfat /dev/sda1 rw\n";
    struct Fixture(Host);
    impl std::ops::Deref for Fixture {
        type Target = Host;
        fn deref(&self) -> &Host {
            &self.0
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    impl Fixture {
        fn new() -> Self {
            static ID: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "dso-network-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let f = Self(Host { root });
            for dir in [
                "etc/oos",
                "etc/oos-ssh",
                "oos",
                "tmp/makepad-dso.boot",
                "mnt/usb/OOS",
                "proc/self",
                "proc/net",
                "sys/class/net/eth0",
                "bin",
                "run",
                "proc/42/fd",
            ] {
                fs::create_dir_all(f.path(dir)).unwrap();
            }
            f.write(IMAGE, GLOBAL);
            f.write(
                CONFIG,
                "# local configuration\nother = leave-me  # maintained by OOS\n",
            );
            f.write("proc/self/mountinfo", MOUNT);
            f.write("sys/class/net/eth0/carrier", "1");
            f.write("sys/class/net/eth0/speed", "100");
            f.write("proc/net/route","Iface Destination Gateway Flags RefCnt Use Metric\neth0 00000000 010200C0 0003 0 0 2\n");
            f.write("proc/net/tcp","sl local rem st tx tr rt uid timeout inode\n 0: 00000000:0016 00000000:0000 0A 0 0 0 0 0 246 1\n");
            f.write("proc/42/comm", "dropbear\n");
            symlink("socket:[246]", f.path("proc/42/fd/7")).unwrap();
            // All host commands point to this temporary tree, including mount and stop.
            f.write(
                "bin/busybox",
                r#"#!/bin/sh
dir=${0%/*}; root=${dir%/*}
if [ "$1" = timeout ]; then shift 2; exec "$@"; fi
case "$1" in
ip) echo '    inet 192.0.2.3/24 scope global eth0'; echo '    inet6 fd12::3/64 scope global';;
mount) echo "$*" >> "$root/mount.calls";;
*) exit 2;;
esac
"#,
            );
            f.write(
                "bin/nft",
                "#!/bin/sh\necho 'type filter hook input priority filter; policy drop;'\n",
            );
            f.write("bin/oos-ssh",r#"#!/bin/sh
dir=${0%/*}; root=${dir%/*}
echo "$1" >> "$root/ssh.calls"
case "$1" in
stop) rm -f "$root/run/dropbear.pid"; exit 0;;
restart) [ ! -f "$root/fail" ] || exit 1
echo 42 > "$root/run/dropbear.pid"
if grep -Eq '^ssh.password *= *off' "$root/oos/system.conf"; then printf 'dropbear\0-s\0' > "$root/proc/42/cmdline"; else printf 'dropbear\0' > "$root/proc/42/cmdline"; fi;;
*) exit 2;;
esac
"#);
            for b in ["bin/busybox", "bin/nft", "bin/oos-ssh"] {
                fs::set_permissions(f.path(b), fs::Permissions::from_mode(0o700)).unwrap();
            }
            f
        }
        fn write(&self, p: &str, v: &str) {
            fs::write(self.path(p), v).unwrap();
        }
    }
    fn pubkey(byte: u8) -> String {
        let mut blob = Vec::from(&b"\0\0\0\x0bssh-ed25519\0\0\0\x20"[..]);
        blob.extend_from_slice(&[byte; 32]);
        format!(
            "ssh-ed25519 {} owner@desk",
            String::from_utf8(base64_encode(&blob, &BASE64_STANDARD)).unwrap()
        )
    }
    #[test]
    fn boot_acl_is_distinct_from_pending_and_inherited_ipv6_is_preserved() {
        let h = Fixture::new();
        let st = h.status().unwrap();
        assert_eq!(st.policy.allowed_ipv4, ["192.0.2.0/24"]);
        assert_eq!(st.other_acl, ["fd12::/64", "onlink6"]);
        assert_eq!(st.addresses, ["192.0.2.3/24", "fd12::3/64"]);
        assert_eq!(st.gateway.as_deref(), Some("192.0.2.1"));
        assert_eq!((st.speed_mbps, st.link), (Some(100), Some(true)));
        for p in [vec![], vec!["0.0.0.0/0".into()], vec!["999.0.0.1".into()]] {
            assert!(h.stage(&p, st.revision).is_err());
        }
        let saved = h.stage(&["198.51.100.8/24".into()], st.revision).unwrap();
        assert_eq!(saved.policy.allowed_ipv4, st.policy.allowed_ipv4);
        assert_eq!(saved.pending_ipv4, Some(vec!["198.51.100.0/24".into()]));
        assert!(!h.path("ssh.calls").exists());
        assert_eq!(read_small(&h.path(IMAGE)).unwrap(), GLOBAL);
        assert!(read_small(&h.path(CONFIG)).unwrap().contains(
            "other = leave-me  # maintained by OOS\nnet.allow = 198.51.100.0/24 fd12::/64 onlink6"
        ));
        assert!(h.stage(&["203.0.113.0/24".into()], st.revision).is_err());
        fs::remove_file(h.path(BOOT_ACL)).unwrap(); // new boot's empty tmpfs
        let fresh = h.status().unwrap();
        assert_eq!(fresh.policy.allowed_ipv4, ["198.51.100.0/24"]);
        assert_eq!(fresh.pending_ipv4, None);
        assert_eq!(fresh.other_acl, st.other_acl);
    }
    #[test]
    fn usb_review_detects_swap_and_preserves_existing_restricted_keys_and_identity() {
        let h = Fixture::new();
        let a = pubkey(1);
        let b = pubkey(2);
        h.write(
            "etc/oos-ssh/authorized_keys",
            &format!("# seed\nfrom=\"192.0.2.7\" {a}\n"),
        );
        h.write("mnt/usb/OOS/a.pub", &a);
        h.write("mnt/usb/OOS/b.pub", &b);
        h.write("mnt/usb/OOS/bad.pub", "ssh-ed25519 AAAA bad");
        h.write("mnt/usb/OOS/key", "SECRET");
        h.write(
            "mnt/usb/OOS/private.pub",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nsecret",
        );
        symlink(h.path(CONFIG), h.path("mnt/usb/OOS/fake.pub")).unwrap();
        let keys = h.candidates().unwrap();
        assert_eq!(keys.len(), 2);
        assert!(keys[0].0.enrolled);
        let reviewed = keys[1].0.fingerprint.clone();
        let st = h.status().unwrap();
        h.write("mnt/usb/OOS/b.pub", &pubkey(3));
        assert!(h.enroll(&reviewed, st.revision).is_err());
        assert!(!h.path(AUTH).exists());
        h.write("mnt/usb/OOS/b.pub", &b);
        let fresh = h.enroll(&reviewed, st.revision).unwrap();
        assert_eq!(fresh.trusted_keys, Some(2));
        let auth = read_small(&h.path(AUTH)).unwrap();
        assert!(auth.starts_with(&format!("# seed\nfrom=\"192.0.2.7\" {a}\n")));
        assert!(!auth.contains("owner@desk\nssh-ed25519 AAAA bad"));
        assert_eq!(fs::metadata(h.path(AUTH)).unwrap().mode() & 0o777, 0o600);
        assert!(h.enroll(&reviewed, st.revision).is_err());
        h.enroll(&reviewed, fresh.revision).unwrap();
        assert_eq!(read_small(&h.path(AUTH)).unwrap(), auth);
        assert!(!h.path("oos/ssh/password").exists());
        assert!(!h.path("ssh.calls").exists());
        h.write("oos/ssh/dropbear_ed25519_host_key.pub", &a);
        assert_eq!(
            h.status().unwrap().fingerprint,
            Some(keys[0].0.fingerprint.clone())
        );
    }
    #[test]
    fn live_ssh_requires_valid_keys_and_native_firewall_and_rolls_back_failure() {
        let h = Fixture::new();
        let initial = h.status().unwrap();
        let mut p = initial.policy.clone();
        p.ssh = true;
        p.password_auth = false;
        assert!(h.apply(&p, initial.revision).is_err());
        assert!(!h.path("ssh.calls").exists());
        h.write("etc/oos-ssh/authorized_keys", &pubkey(4));
        let st = h.status().unwrap();
        let old = read_small(&h.path(CONFIG)).unwrap();
        h.write("fail", "");
        assert!(h.apply(&p, st.revision).unwrap_err().contains("restored"));
        assert_eq!(read_small(&h.path(CONFIG)).unwrap(), old);
        fs::remove_file(h.path("fail")).unwrap();
        let on = h.apply(&p, st.revision).unwrap();
        assert!(on.ssh_running);
        assert_eq!(on.password_auth_active, Some(false));
        assert_eq!(on.policy, p);
        assert_eq!(
            read_small(&h.path("ssh.calls")).unwrap(),
            "restart\nstop\nrestart\n"
        );
        let mut off = p;
        off.ssh = false;
        assert!(!h.apply(&off, on.revision).unwrap().ssh_running);
        fs::remove_file(h.path("bin/nft")).unwrap();
        let st = h.status().unwrap();
        let mut on = off;
        on.ssh = true;
        assert!(h.apply(&on, st.revision).is_err());
    }
    #[test]
    fn typed_socket_returns_public_status_and_rejects_other_requests() {
        use std::{net::Shutdown, os::unix::net::UnixStream};
        let fixture = Fixture::new();
        let read = |source: &str| {
            let (mut client, server) = UnixStream::pair().unwrap();
            client.write_all(source.as_bytes()).unwrap();
            client.shutdown(Shutdown::Write).unwrap();
            respond(&fixture, server);
            Reply::deserialize_json_strict(&network_admin::receive(client).unwrap()).unwrap()
        };
        let encoded = Request::Status.serialize_json();
        let Reply::Status(status) = read(&encoded) else {
            panic!("missing status reply")
        };
        let wire = network_admin::status_wire(&status);
        assert_eq!(network_admin::parse_status_wire(&wire).unwrap(), status);
        assert!(!wire.contains("authorized_keys"));
        assert!(matches!(read(r#"{"Command":["uname"]}"#), Reply::Error(_)));
        assert!(matches!(read(&(encoded + " { }")), Reply::Error(_)));
        for r in [
            Request::Stage {
                prefixes: vec!["192.0.2.1/32".into()],
                revision: 12,
            },
            Request::Usb,
            Request::Apply {
                policy: status.policy.clone(),
                revision: 1,
            },
            Request::Enroll {
                fingerprint: "SHA256:test".into(),
                revision: 3,
            },
        ] {
            let bytes = r.serialize_json();
            assert_eq!(
                Request::deserialize_json_strict(&bytes)
                    .unwrap()
                    .serialize_json(),
                bytes
            );
        }
        assert!(!fixture.path("ssh.calls").exists());
    }

    #[test]
    fn operations_use_only_oos_mount_and_restore_readonly_even_on_failure() {
        let h = Fixture::new();
        h.write("proc/self/mountinfo", &MOUNT.replace("/oos rw", "/oos ro"));
        let st = h.status().unwrap();
        assert!(h.stage(&[], st.revision).is_err());
        assert_eq!(
            read_small(&h.path("mount.calls")).unwrap(),
            "mount -o remount,rw /oos\nmount -o remount,ro /oos\n"
        );
        h.write(
            "proc/self/mountinfo",
            &MOUNT.replace("/dev/mmcblk0p1", "/dev/fake"),
        );
        assert!(h.stage(&["203.0.113.0/24".into()], st.revision).is_err());
        assert_eq!(
            read_small(&h.path("mount.calls")).unwrap().lines().count(),
            2
        );
        assert_eq!(
            set_conf(
                "other=true\n  remote.ssh  =  off   # existing\n",
                "remote.ssh",
                "on"
            ),
            "other=true\n  remote.ssh  =  on   # existing\n"
        );
    }
}
