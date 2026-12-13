//! One finite DHO924S key-click pulse. This child owns shutdown even if the GUI exits.
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

fn beeper(class: &Path) -> io::Result<PathBuf> {
    let mut found = None;
    for entry in fs::read_dir(class)? {
        let entry = entry?;
        let name = entry.file_name();
        if !name
            .to_str()
            .and_then(|s| s.strip_prefix("pwmchip"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let path = entry.path();
        if fs::canonicalize(path.join("device"))
            .ok()
            .as_deref()
            .and_then(Path::file_name)
            != Some(std::ffi::OsStr::new("pwm-gpio"))
        {
            continue;
        }
        if found.replace(fs::canonicalize(path)?).is_some() {
            return Err(io::Error::other("Ambiguous pwm-gpio beeper"));
        }
    }
    found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "DHO pwm-gpio beeper unavailable"))
}

fn pulse(
    class: &Path,
    mut permitted: impl FnMut() -> bool,
    hold: impl FnOnce(Duration),
) -> io::Result<()> {
    if !permitted() {
        return Ok(());
    }
    let chip = beeper(class)?;
    let pwm = chip.join("pwm0");
    if !pwm.try_exists()? {
        fs::write(chip.join("export"), "0")?;
    }
    if fs::canonicalize(&pwm)? != pwm {
        return Err(io::Error::other("Unexpected exported PWM channel"));
    }
    let enable = pwm.join("enable");
    match fs::read_to_string(&enable)?.trim() {
        "0" => {}
        "1" => return Ok(()), // Already sounding for another instrument function.
        _ => return Err(io::Error::other("Unknown PWM state")),
    }
    for (name, value) in [("period", "500000"), ("duty_cycle", "100000")] {
        let attribute = pwm.join(name);
        if fs::read_to_string(&attribute)?.trim() != value {
            fs::write(attribute, value)?;
        }
    }
    if !permitted() || fs::read_to_string(&enable)?.trim() != "0" {
        return Ok(());
    }
    let started = fs::write(&enable, "1");
    if started.is_ok() {
        hold(Duration::from_millis(20));
    }
    // An enable write can fail after reaching the driver. Always restore and verify inactive.
    let mut off = Err(io::Error::other("Beeper remained active"));
    for _ in 0..3 {
        off = fs::write(&enable, "0").and_then(|_| {
            if fs::read_to_string(&enable)?.trim() == "0" {
                Ok(())
            } else {
                Err(io::Error::other("Beeper remained active"))
            }
        });
        if off.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    off.and(started)
}

fn play_if_current(
    class: &Path,
    deadline: u128,
    mut lease: std::os::unix::net::UnixStream,
) -> io::Result<()> {
    use std::{
        io::Read,
        time::{SystemTime, UNIX_EPOCH},
    };
    lease.local_addr()?; // Require a Unix socket, including after its peer has withdrawn.
    lease.set_nonblocking(true)?;
    pulse(
        class,
        || {
            let Ok(wall) = SystemTime::now().duration_since(UNIX_EPOCH) else {
                return false;
            };
            deadline
                .checked_sub(wall.as_millis())
                .is_some_and(|remaining| remaining <= 300)
                && matches!(lease.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
        },
        thread::sleep,
    )
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub(super) fn run() -> io::Result<()> {
    use std::os::{fd::AsFd, unix::net::UnixStream};
    let board = fs::read("/sys/firmware/devicetree/base/compatible")?;
    if !board.split(|byte| *byte == 0).any(|name| name == b"rigol,dho900") {
        return Err(io::Error::other("Continuity beeper requires a Rigol DHO board"));
    }
    let mut args = std::env::args().skip(2);
    let deadline = args
        .next()
        .and_then(|v| v.parse::<u128>().ok())
        .filter(|_| args.next().is_none())
        .ok_or_else(|| io::Error::other("Expected pulse deadline"))?;
    play_if_current(
        Path::new("/sys/class/pwm"),
        deadline,
        UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::symlink,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct FakeChip {
        root: PathBuf,
        class: PathBuf,
        pwm: PathBuf,
    }
    impl FakeChip {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "dso-continuity-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let class = root.join("class/pwm");
            let dev = root.join("devices/platform/pwm-gpio");
            let chip = dev.join("pwm/pwmchip4");
            let pwm = chip.join("pwm0");
            fs::create_dir_all(&pwm).unwrap();
            fs::create_dir_all(&class).unwrap();
            symlink(&dev, chip.join("device")).unwrap();
            symlink(&chip, class.join("pwmchip4")).unwrap();
            for (name, v) in [("enable", "0"), ("period", "0"), ("duty_cycle", "0")] {
                fs::write(pwm.join(name), v).unwrap();
            }
            Self { root, class, pwm }
        }
        fn read(&self, key: &str) -> String {
            fs::read_to_string(self.pwm.join(key)).unwrap()
        }
    }
    impl Drop for FakeChip {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn one_2khz_pulse_is_verified_off_even_if_permission_is_lost_while_sounding() {
        let chip = FakeChip::new();
        let allowed = std::cell::Cell::new(true);
        pulse(
            &chip.class,
            || allowed.get(),
            |duration| {
                assert_eq!(duration, Duration::from_millis(20));
                assert_eq!(chip.read("enable"), "1");
                assert_eq!(chip.read("period"), "500000");
                assert_eq!(chip.read("duty_cycle"), "100000");
                allowed.set(false);
            },
        )
        .unwrap();
        assert_eq!(chip.read("enable"), "0");
    }

    #[test]
    fn queued_pulse_checks_source_socket_and_deadline_at_the_actuator() {
        use std::{
            os::unix::net::UnixStream,
            time::{SystemTime, UNIX_EPOCH},
        };
        let chip = FakeChip::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let (permit, endpoint) = UnixStream::pair().unwrap();
        play_if_current(&chip.class, now - 1, endpoint).unwrap();
        drop(permit);
        assert_eq!(chip.read("period"), "0");
        let (permit, endpoint) = UnixStream::pair().unwrap();
        drop(permit);
        play_if_current(&chip.class, now + 250, endpoint).unwrap();
        assert_eq!(chip.read("period"), "0");
        let (_permit, endpoint) = UnixStream::pair().unwrap();
        play_if_current(&chip.class, now + 250, endpoint).unwrap();
        assert_eq!(chip.read("period"), "500000");
        assert_eq!(chip.read("enable"), "0");
    }

    #[test]
    fn busy_unknown_malformed_or_revoked_channels_stay_untouched() {
        let chip = FakeChip::new();
        let enable = chip.pwm.join("enable");
        let no_pulse = |_| panic!("unexpected sound");
        fs::write(&enable, "1").unwrap();
        pulse(&chip.class, || true, no_pulse).unwrap();
        assert_eq!(
            (chip.read("enable"), chip.read("period")),
            ("1".into(), "0".into())
        );
        fs::write(&enable, "?").unwrap();
        assert!(pulse(&chip.class, || true, no_pulse).is_err());
        fs::write(&enable, "0").unwrap();
        let mut first = true;
        pulse(&chip.class, || std::mem::take(&mut first), no_pulse).unwrap();
        assert_eq!(chip.read("enable"), "0");
        let device = chip.class.join("pwmchip4/device");
        fs::remove_file(&device).unwrap();
        symlink(&chip.root, &device).unwrap();
        assert!(pulse(&chip.class, || true, no_pulse).is_err());
        assert_eq!(chip.read("enable"), "0");
    }
}
