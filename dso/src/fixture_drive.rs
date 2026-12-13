//! One authority on the scope owns the fixture output. A UI request grants a
//! short renewable lease; merely displaying or measuring a fixture cannot arm it.
use crate::generator::Settings;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const TONES: [u32; 5] = [100, 300, 1000, 3000, 10000];
const IO: Duration = Duration::from_secs(2);
const LEASE: Duration = Duration::from_secs(8);
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Drive {
    Dc,
    Step,
    Tone(u32),
}
impl Drive {
    pub fn code(self) -> u32 {
        match self {
            Self::Dc => 0,
            Self::Step => 1,
            Self::Tone(hz) => hz,
        }
    }
    pub fn parse(n: u32) -> Option<Self> {
        match n {
            0 => Some(Self::Dc),
            1 => Some(Self::Step),
            v if TONES.contains(&v) => Some(Self::Tone(v)),
            _ => None,
        }
    }
    fn setup(self) -> (&'static str, f64, f64, u32) {
        match self {
            Self::Dc => ("DC", 1., 1., 100),
            Self::Step => ("SQU", 1., 0.5, 100),
            Self::Tone(hz) => ("SIN", 1., 0.5, hz),
        }
    }
    fn matches(self, s: Settings) -> bool {
        let (wave, amp, offset, freq) = self.setup();
        crate::generator::WAVES[s.wave].0 == wave
            && (s.offset - offset).abs() < 0.001
            && (self == Self::Dc
                || (s.vpp - amp).abs() < 0.001 && (s.hz - f64::from(freq)).abs() < 0.01)
            && (self != Self::Step || (s.duty - 50.).abs() < 0.01)
    }
}
#[derive(Clone)]
pub enum Route {
    Local(SocketAddr, String),
    Socket(PathBuf),
    #[cfg(target_os = "macos")]
    Ssh(std::net::IpAddr, String),
}
#[derive(Default)]
struct State {
    owner: Option<u64>,
    last: u64,
    expires: Option<Instant>,
    stop: bool,
    message: String,
    desired: Option<Drive>,
    replay_arm: bool,
}
#[derive(Default)]
pub struct Authority {
    state: Mutex<State>,
    wake: Condvar,
}
impl Authority {
    pub fn occupied(&self) -> bool {
        self.state.lock().unwrap().owner.is_some()
    }
    pub fn shutdown(&self) {
        let mut s = self.state.lock().unwrap();
        s.stop = true;
        self.wake.notify_all();
        let _ = self
            .wake
            .wait_timeout_while(s, Duration::from_secs(4), |s| s.owner.is_some());
    }
    pub fn request(
        self: &Arc<Self>,
        addr: SocketAddr,
        serial: &str,
        token: u64,
        op: &str,
        drive: Drive,
    ) -> Result<String, String> {
        if token == 0 || token > u32::MAX as u64 || !addr.ip().is_loopback() {
            return Err("Local fixture authority required".into());
        }
        let mut s = self.state.lock().unwrap();
        match op {
            "arm" => {
                if s.owner.is_some() {
                    return Err("Generator already leased".into());
                }
                s.owner = Some(token);
                s.last = token;
                s.desired = Some(drive);
                s.expires = Some(Instant::now() + LEASE);
                s.stop = false;
                s.message = "Preparing".into();
                let me = self.clone();
                let serial = serial.to_owned();
                if let Err(err) =
                    thread::Builder::new()
                        .name("fixture-output".into())
                        .spawn(move || {
                            let res = operate(&me, addr, &serial, drive);
                            let mut s = me.state.lock().unwrap();
                            s.message = res.unwrap_or_else(|e| format!("Error · {e}"));
                            s.owner = None;
                            me.wake.notify_all();
                        })
                {
                    s.owner = None;
                    s.message = err.to_string();
                    return Err(s.message.clone());
                }
            }
            "hold" | "stop" => {
                if s.desired.is_none() {
                    return Err("This is not a component meter lease".into());
                }
                if s.owner != Some(token) {
                    return if s.last == token {
                        Ok(s.message.clone())
                    } else {
                        Err("Fixture is owned by another session".into())
                    };
                }
                if op == "stop" {
                    s.stop = true;
                    s.message = "Stopping".into();
                    self.wake.notify_all();
                } else if !s.stop {
                    if s.desired != Some(drive) {
                        if !matches!((s.desired, drive), (Some(Drive::Tone(_)), Drive::Tone(_))) {
                            return Err("Stop before changing test".into());
                        }
                        s.desired = Some(drive);
                        s.message = "Preparing".into();
                        self.wake.notify_all();
                    }
                    s.expires = Some(Instant::now() + LEASE);
                }
            }
            _ => return Err("Unknown fixture action".into()),
        }
        Ok(s.message.clone())
    }
    pub(crate) fn replay(
        self: &Arc<Self>,
        addr: SocketAddr,
        serial: &str,
        token: u64,
        action: &crate::replay_drive::Action,
    ) -> Result<String, String> {
        use crate::replay_drive::Action;
        if token == 0 || token > u32::MAX as u64 || !addr.ip().is_loopback() {
            return Err("On-scope replay authority required".into());
        }
        let mut s = self.state.lock().unwrap();
        if let Action::Load(plan) = action {
            if s.owner.is_some() {
                return Err("Generator already leased".into());
            }
            s.owner = Some(token);
            s.last = token;
            s.desired = None;
            s.replay_arm = false;
            s.stop = false;
            s.expires = Some(Instant::now() + LEASE);
            s.message = "Loading".into();
            let me = self.clone();
            let serial = serial.to_owned();
            let plan = plan.clone();
            if let Err(e) = thread::Builder::new()
                .name("replay-output".into())
                .spawn(move || {
                    let res = crate::replay_drive::operate(&me, addr, &serial, &plan);
                    let mut s = me.state.lock().unwrap();
                    s.owner = None;
                    s.message = res.unwrap_or_else(|e| format!("Error · {e}"));
                    me.wake.notify_all();
                })
            {
                s.owner = None;
                s.message = e.to_string();
                return Err(s.message.clone());
            }
        } else {
            if s.desired.is_some() || s.last != token {
                return Err("Replay lease belongs to another session".into());
            }
            if s.owner != Some(token) {
                return Ok(s.message.clone());
            }
            if !s.stop && s.expires.is_none_or(|t| t <= Instant::now()) {
                s.stop = true;
                s.message = "Stopping".into();
                self.wake.notify_all();
            }
            match action {
                Action::Arm if !s.stop && s.message == "Loaded" => {
                    s.replay_arm = true;
                    s.message = "Arming".into();
                    self.wake.notify_all();
                }
                Action::Arm => {
                    return Err("Load and verify the captured table before arming".into())
                }
                Action::Stop => {
                    s.stop = true;
                    s.message = "Stopping".into();
                    self.wake.notify_all();
                }
                Action::Hold => {}
                Action::Load(_) => unreachable!(),
            }
            if !s.stop {
                s.expires = Some(Instant::now() + LEASE);
            }
        }
        Ok(s.message.clone())
    }
    /// Called only by the current replay worker. Waits for Arm, Stop or the next watchdog poll.
    pub(crate) fn replay_step(&self, active: bool) -> Option<bool> {
        let mut s = self.state.lock().unwrap();
        if s.stop || s.expires.is_none_or(|t| t <= Instant::now()) {
            return None;
        }
        if active {
            s.message = "Active".into();
        } else if !s.replay_arm {
            s.message = "Loaded".into();
        }
        if !active && s.replay_arm {
            return Some(true);
        }
        let (s, _) = self
            .wake
            .wait_timeout(s, Duration::from_millis(250))
            .unwrap();
        if s.stop || s.expires.is_none_or(|t| t <= Instant::now()) {
            None
        } else {
            Some(s.replay_arm)
        }
    }
    pub(crate) fn replay_stopping(&self, message: &str) {
        let mut s = self.state.lock().unwrap();
        s.stop = true;
        s.message = message.to_owned();
        self.wake.notify_all();
    }
    pub(crate) fn alive(&self) -> bool {
        let s = self.state.lock().unwrap();
        !s.stop && s.expires.is_some_and(|x| Instant::now() < x)
    }
}

pub(crate) fn exchange(r: &mut BufReader<TcpStream>, q: &str) -> io::Result<String> {
    writeln!(r.get_mut(), "{q}")?;
    let mut text = String::new();
    (&mut *r).take(4096).read_line(&mut text)?;
    if !text.ends_with('\n') {
        return Err(io::Error::other("Missing fixture readback"));
    }
    Ok(text.trim().into())
}
pub(crate) fn connect(addr: SocketAddr, serial: &str) -> io::Result<BufReader<TcpStream>> {
    let socket = TcpStream::connect_timeout(&addr, IO)?;
    socket.set_read_timeout(Some(IO))?;
    socket.set_write_timeout(Some(IO))?;
    let mut r = BufReader::new(socket);
    let id = exchange(&mut r, "*IDN?")?;
    if !identity(&id, serial) {
        return Err(io::Error::other("Connected scope identity changed"));
    }
    Ok(r)
}
fn identity(id: &str, serial: &str) -> bool {
    !serial.is_empty() && id.split(',').take(3).eq(["OOS", "DHO924S", serial])
}
const CHECK:&str=":CHAN1:DISP?;:CHAN1:COUP?;:CHAN1:UNIT?;:CHAN2:DISP?;:CHAN2:COUP?;:CHAN2:UNIT?;:SOUR1:MOD?;:SOUR1:OUTP?;:SOUR1:FUNC?;:SOUR1:FREQ?;:SOUR1:VOLT?;:SOUR1:VOLT:OFFS?;:SOUR1:FUNC:SQU:DUTY?;:SOUR1:FUNC:RAMP:SYMM?;*IDN?";
fn readback(r: &mut BufReader<TcpStream>) -> io::Result<Settings> {
    let reply = exchange(r, CHECK)?;
    let mut p = reply.splitn(8, ';');
    for expected in ["1", "DC", "VOLT", "1", "DC", "VOLT", "0"] {
        let actual = p.next().unwrap_or("");
        if !(actual == expected || expected == "VOLT" && actual == "VOLTS") {
            return Err(io::Error::other(
                "Enable CH1 and CH2, volts / DC high impedance, with AFG modulation off",
            ));
        }
    }
    Settings::from_reply(p.next().unwrap_or(""))
        .ok_or_else(|| io::Error::other("Unknown generator settings"))
}
pub(crate) fn off(r: &mut BufReader<TcpStream>, serial: &str) -> io::Result<()> {
    let reply = exchange(r, ":SOUR1:OUTP 0;:SOUR1:OUTP?;*IDN?")?;
    if !reply
        .strip_prefix("0;")
        .is_some_and(|id| identity(id, serial))
    {
        return Err(io::Error::other("Output off unconfirmed"));
    }
    Ok(())
}
fn programmed(drive: Drive, original: Settings) -> Settings {
    let (wave, vpp, offset, hz) = drive.setup();
    Settings {
        on: false,
        wave: crate::generator::WAVES
            .iter()
            .position(|w| w.0 == wave)
            .unwrap(),
        vpp,
        offset,
        hz: f64::from(hz),
        duty: 50.,
        ..original
    }
}
pub(crate) fn changed_only_by_setup(s: Settings, from: Settings, to: Settings) -> bool {
    let same = |v: f64, a: f64, b: f64| {
        (v - a).abs() < 1e-6 * (1. + a.abs()) || (v - b).abs() < 1e-6 * (1. + b.abs())
    };
    (s.wave == from.wave || s.wave == to.wave)
        && same(s.hz, from.hz, to.hz)
        && same(s.vpp, from.vpp, to.vpp)
        && same(s.offset, from.offset, to.offset)
        && same(s.duty, from.duty, to.duty)
        && same(s.symmetry, from.symmetry, to.symmetry)
}
fn configuration(s: Settings) -> String {
    format!(":SOUR1:FUNC {};:SOUR1:FREQ {};:SOUR1:VOLT {};:SOUR1:VOLT:OFFS {};:SOUR1:FUNC:SQU:DUTY {};:SOUR1:FUNC:RAMP:SYMM {};:SYST:ERR?",
        crate::generator::WAVES[s.wave].0,s.hz,s.vpp,s.offset,s.duty,s.symmetry)
}
fn gen(r: &mut BufReader<TcpStream>) -> io::Result<(Settings, bool)> {
    let q = std::str::from_utf8(crate::generator::QUERY).unwrap().trim();
    let reply = exchange(r, &format!(":SOUR1:MOD?;{q}"))?;
    let (modulation, fields) = reply
        .split_once(';')
        .ok_or_else(|| io::Error::other("Missing generator modulation state"))?;
    let s = Settings::from_reply(fields)
        .ok_or_else(|| io::Error::other("Generator readback unavailable"))?;
    Ok((s, modulation != "0"))
}
pub(crate) struct FmDeviation {
    pub original: f64,
    pub programmed: f64,
}
pub(crate) fn same_fm(actual: f64, wanted: f64) -> bool {
    (actual - wanted).abs() <= 1.0e-6 * wanted.abs().max(1.0)
}
fn fm_deviation(r: &mut BufReader<TcpStream>) -> io::Result<f64> {
    exchange(r, ":SOUR1:MOD:FM:DEV?")?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| io::Error::other("Missing FM deviation readback"))
}
pub(crate) fn finish(
    addr: SocketAddr,
    serial: &str,
    original: Settings,
    planned: Settings,
    armed: bool,
    verified: bool,
    deviation: Option<FmDeviation>,
) -> Result<String, String> {
    let mut last = String::new();
    for _ in 0..3 {
        let attempt = (|| -> io::Result<String> {
            let mut r = connect(addr, serial)?;
            if armed {
                off(&mut r, serial)?;
            }
            let (s, modulation) = gen(&mut r)?;
            if s.on {
                return Ok("Generator changed externally; settings preserved".into());
            }
            // Before enable, a failed batch may have changed only a subset of
            // our fields. After verification, any distinct setting is external.
            if modulation
                || !changed_only_by_setup(s, if verified { planned } else { original }, planned)
            {
                return Ok("Output off · intervening settings preserved".into());
            }
            if let Some(fm) = &deviation {
                let cur = fm_deviation(&mut r)?;
                if !same_fm(cur, fm.programmed) && !same_fm(cur, fm.original) {
                    return Ok("Output off · intervening FM setting preserved".into());
                }
            }
            if !changed_only_by_setup(s, original, original) {
                let err = exchange(&mut r, &configuration(original))?;
                let (s, modulation) = gen(&mut r)?;
                if !err.starts_with("0,")
                    || modulation
                    || s.on
                    || !changed_only_by_setup(s, original, original)
                {
                    return Err(io::Error::other(
                        "Saved generator setup could not be verified",
                    ));
                }
            }
            if let Some(fm) = &deviation {
                if !same_fm(fm_deviation(&mut r)?, fm.original) {
                    let err = exchange(
                        &mut r,
                        &format!(":SOUR1:MOD:FM:DEV {};:SYST:ERR?", fm.original),
                    )?;
                    if !err.starts_with("0,") || !same_fm(fm_deviation(&mut r)?, fm.original) {
                        return Err(io::Error::other("Saved FM deviation could not be verified"));
                    }
                }
            }
            Ok("Output off · original settings restored".into())
        })();
        match attempt {
            Ok(s) => return Ok(s),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("Cleanup unconfirmed · check AFG on scope · {last}"))
}
fn operate(
    me: &Authority,
    addr: SocketAddr,
    serial: &str,
    mut drive: Drive,
) -> Result<String, String> {
    let mut r = connect(addr, serial).map_err(|e| e.to_string())?;
    let original = readback(&mut r).map_err(|e| e.to_string())?;
    if original.on {
        return Err("Generator already on; fixture did not take ownership".into());
    }
    if !me.alive() {
        return Ok("Stopped".into());
    }
    let mut planned = programmed(drive, original);
    let mut armed = false;
    let mut verified = false;
    let run = (|| -> io::Result<()> {
        let err = exchange(&mut r, &configuration(planned))?;
        let actual = readback(&mut r)?;
        if !err.starts_with("0,") || actual.on || !drive.matches(actual) {
            return Err(io::Error::other(
                "Fixture setup could not be verified with output off",
            ));
        }
        planned = actual;
        verified = true;
        if !me.alive() {
            return Ok(());
        }
        // Even a lost ON reply requires an OFF transaction and its readback.
        armed = true;
        let err = exchange(&mut r, ":SOUR1:OUTP 1;:SYST:ERR?")?;
        if !err.starts_with("0,") {
            return Err(io::Error::other("Generator rejected output enable"));
        }
        while me.alive() {
            let s = readback(&mut r)?;
            if !s.on || !drive.matches(s) {
                return Err(io::Error::other("Fixture output or input setup changed"));
            }
            let mut state = me.state.lock().unwrap();
            if state.stop {
                break;
            }
            if let Some(next @ Drive::Tone(hz)) = state.desired.filter(|d| *d != drive) {
                drop(state);
                planned.hz = f64::from(hz);
                let err = exchange(&mut r, &format!(":SOUR1:FREQ {hz};:SYST:ERR?"))?;
                if !err.starts_with("0,") {
                    return Err(io::Error::other("Frequency step rejected"));
                }
                drive = next;
                continue;
            }
            state.message = "Active".into();
            let _ = me.wake.wait_timeout(state, Duration::from_millis(300));
        }
        Ok(())
    })();
    drop(r);
    let ending = finish(addr, serial, original, planned, armed, verified, None)?;
    run.map_err(|e| format!("{e} · {ending}"))?;
    Ok(format!("Stopped · {ending}"))
}

// All paths carry the same four typed arguments. SSH accepts only an IP verified
// by acquisition and a pretrusted host key, with no prompts or arbitrary source.
pub fn remote(route: &Route, token: u64, op: &'static str, drive: Drive) -> Result<String, String> {
    let serial = rpc_serial(route)?;
    let expr = format!(
        "mod.dso.fixture_lease({token},\"{op}\",{},{serial:?})",
        drive.code()
    );
    send_typed(route, &expr, IO)
}
pub(crate) fn remote_network_status(route: &Route) -> Result<String, String> {
    let serial=rpc_serial(route)?;
    let query=format!("mod.dso.network_status({serial:?})");
    send_typed(route,&query,Duration::from_secs(4))
        .map_err(|_|"Host details unavailable over authenticated scope control".to_string())
}
pub(crate) fn remote_replay(
    route: &Route,
    token: u64,
    action: &crate::replay_drive::Action,
    arm_sent: bool,
) -> Result<String, String> {
    let serial = rpc_serial(route)?;
    // Staging cannot enable output. Allow the full control evaluation budget
    // until Arm is first sent; thereafter use the short electrical deadline.
    let timeout = if arm_sent {
        IO
    } else {
        crate::control::CONTROL_REPLY_TIMEOUT
    };
    send_typed(route, &action.wire(token, serial), timeout)
}
fn rpc_serial(route: &Route) -> Result<&str, String> {
    let serial = match route {
        #[cfg(target_os = "macos")]
        Route::Ssh(_, s) => s.as_str(),
        _ => "",
    };
    if !serial
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || serial.len() > 64
    {
        return Err("Unsupported scope serial".into());
    }
    Ok(serial)
}
fn forwarded_lease(
    mut socket: std::os::unix::net::UnixStream,
    expr: &str,
    timeout: Duration,
) -> io::Result<String> {
    let deadline = Instant::now() + timeout;
    // Darwin refuses socket-option changes after the peer has closed, even
    // when a complete acknowledgement is buffered. Set them before sending.
    let interval = timeout.min(Duration::from_millis(100));
    socket.set_write_timeout(Some(interval))?;
    socket.set_read_timeout(Some(interval))?;
    let check_deadline = || {
        if Instant::now() >= deadline {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Control request deadline elapsed",
            ))
        } else {
            Ok(())
        }
    };
    let retry = |kind| {
        matches!(
            kind,
            io::ErrorKind::Interrupted | io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        )
    };
    let mut request = expr.as_bytes();
    while !request.is_empty() {
        check_deadline()?;
        match socket.write(request) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Incomplete control request",
                ))
            }
            Ok(n) => request = &request[n..],
            Err(e) if retry(e.kind()) => continue,
            Err(e) => return Err(e),
        }
    }
    socket.shutdown(Shutdown::Write)?;

    // The control owner sends a status line and a single-line lease result.
    // A complete reply is usable even while SSH is forwarding the socket EOF.
    // Host status is a bounded, hex-encoded public record; lease replies stay small.
    let limit=if expr.starts_with("mod.dso.network_status(") { 2*crate::network_admin::LIMIT+32 } else {4096};
    let mut data=vec![0u8;limit];
    let mut len = 0;
    let mut lines = 0;
    while len < data.len() {
        check_deadline()?;
        let n = match socket.read(&mut data[len..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Incomplete control reply",
                ))
            }
            Ok(n) => n,
            Err(e) if retry(e.kind()) => continue,
            Err(e) => return Err(e),
        };
        for i in len..len + n {
            if data[i] == b'\n' {
                lines += 1;
                if lines == 2 {
                    let text = std::str::from_utf8(&data[..i]).map_err(io::Error::other)?;
                    let (header, value) = text.split_once('\n').unwrap();
                    return match header {
                        "OK" => Ok(value.to_owned()),
                        "ERR" => Err(io::Error::other(value.to_owned())),
                        _ => Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Invalid control reply",
                        )),
                    };
                }
            }
        }
        len += n;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "Oversized control reply",
    ))
}
fn send_typed(route: &Route, expr: &str, timeout: Duration) -> Result<String, String> {
    let reply = match route {
        Route::Socket(path) => std::os::unix::net::UnixStream::connect(path)
            .and_then(|s| forwarded_lease(s, expr, timeout))
            .map_err(|e| format!("Forwarded control: {e}"))?,
        #[cfg(target_os = "macos")]
        Route::Ssh(ip, _) => {
            use std::process::{Command, Stdio};
            let mut child = Command::new("/usr/bin/ssh")
                .args([
                    "-T",
                    "-oBatchMode=yes",
                    "-oStrictHostKeyChecking=yes",
                    "-oConnectTimeout=2",
                    "-oServerAliveInterval=2",
                    "-oServerAliveCountMax=1",
                    "-oClearAllForwardings=yes",
                    "-oControlMaster=no",
                    "-oControlPath=none",
                ])
                .arg(format!("root@{ip}"))
                .args(["/bin/dso-boot", "eval"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(expr.as_bytes())
                .map_err(|e| e.to_string())?;
            let r = child.wait_with_output().map_err(|e| e.to_string())?;
            if !r.status.success() {
                return Err("Fixture control unavailable · authorize SSH for this scope or Arm on its display".into());
            }
            String::from_utf8_lossy(&r.stdout).into_owned()
        }
        Route::Local(..) => return Err("Local lease must use scope authority".into()),
    };
    Ok(reply.trim().trim_matches('"').into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering},
    };
    #[test]
    fn forwarded_control_rejects_incomplete_and_oversized_acknowledgements() {
        use std::os::unix::net::UnixStream;
        let incomplete = b"OK\nActive".to_vec();
        let oversized = [b"OK\n".as_slice(), &[b'x'; 4100]].concat();
        for (bytes, kind) in [
            (incomplete, io::ErrorKind::UnexpectedEof),
            (oversized, io::ErrorKind::InvalidData),
        ] {
            let (client, mut peer) = UnixStream::pair().unwrap();
            let server = thread::spawn(move || {
                let mut request = String::new();
                peer.read_to_string(&mut request).unwrap();
                assert_eq!(request, "private fixture");
                peer.write_all(&bytes).unwrap();
            });
            let err = forwarded_lease(client, "private fixture", IO).unwrap_err();
            assert_eq!(err.kind(), kind, "{err:#?}");
            server.join().unwrap();
        }
    }
    #[derive(Clone)]
    struct Board {
        s: Settings,
        writes: Vec<String>,
        partial: bool,
        reject_arb: bool,
        drop_enable_reply: bool,
        reject_off: bool,
        fm: f64,
        modulation: bool,
        drift: bool,
        unsuitable: bool,
    }
    impl Board {
        fn reply(&mut self, line: &str) -> String {
            let mut answers = Vec::new();
            let mut failed = false;
            for part in line.trim().split(';') {
                if let Some((cmd, v)) = part.split_once(' ') {
                    self.writes.push(part.into());
                    if self.partial && cmd == ":SOUR1:VOLT" {
                        self.partial = false;
                        failed = true;
                    }
                    if failed {
                        continue;
                    }
                    match cmd {
                        ":SOUR1:FUNC" => {
                            self.s.wave = crate::generator::WAVES
                                .iter()
                                .position(|w| w.0 == v)
                                .unwrap()
                        }
                        ":SOUR1:ARB:DATA" => {
                            assert_eq!(v.split(',').count(), 8192);
                            assert!(v.split(',').all(|v| v.parse::<i16>().is_ok()));
                            failed = self.reject_arb;
                            if !failed {
                                self.s.wave = 6;
                            }
                        }
                        ":SOUR1:VOLT" => self.s.vpp = v.parse().unwrap(),
                        ":SOUR1:VOLT:OFFS" => self.s.offset = v.parse().unwrap(),
                        ":SOUR1:FREQ" => {
                            self.s.hz = v.parse().unwrap();
                            self.fm = self.fm.min(self.s.hz);
                        }
                        ":SOUR1:MOD:FM:DEV" => self.fm = v.parse::<f64>().unwrap().min(self.s.hz),
                        ":SOUR1:FUNC:SQU:DUTY" => self.s.duty = v.parse().unwrap(),
                        ":SOUR1:FUNC:RAMP:SYMM" => self.s.symmetry = v.parse().unwrap(),
                        ":SOUR1:OUTP" if self.reject_off && v == "0" => failed = true,
                        ":SOUR1:OUTP" => self.s.on = v == "1",
                        _ => panic!("unexpected write {part}"),
                    }
                } else {
                    answers.push(match part {
                        "*IDN?" => "OOS,DHO924S,TEST,1".into(),
                        ":SYST:ERR?" => if failed { "-1,failure" } else { "0,ok" }.into(),
                        ":CHAN1:DISP?" | ":CHAN2:DISP?" => "1".into(),
                        ":CHAN1:COUP?" | ":CHAN2:COUP?" => {
                            if self.unsuitable { "AC" } else { "DC" }.into()
                        }
                        ":CHAN1:UNIT?" | ":CHAN2:UNIT?" => "VOLT".into(),
                        ":SOUR1:MOD?" => u8::from(self.modulation).to_string(),
                        ":SOUR1:MOD:FM:DEV?" => self.fm.to_string(),
                        ":SOUR1:OUTP?" => u8::from(self.s.on).to_string(),
                        ":SOUR1:FUNC?" => crate::generator::WAVES[self.s.wave].0.into(),
                        ":SOUR1:FREQ?" => self.s.hz.to_string(),
                        ":SOUR1:VOLT?" => {
                            if self.drift && self.s.on {
                                self.s.vpp = 0.3;
                            }
                            self.s.vpp.to_string()
                        }
                        ":SOUR1:VOLT:OFFS?" => self.s.offset.to_string(),
                        ":SOUR1:FUNC:SQU:DUTY?" => self.s.duty.to_string(),
                        ":SOUR1:FUNC:RAMP:SYMM?" => self.s.symmetry.to_string(),
                        _ => panic!("unexpected query {part}"),
                    });
                }
            }
            answers.join(";")
        }
    }
    struct Server {
        board: Arc<Mutex<Board>>,
        addr: SocketAddr,
        done: Arc<AtomicBool>,
    }
    fn original() -> Settings {
        Settings {
            on: false,
            wave: 2,
            hz: 420.,
            vpp: 0.36,
            offset: -0.27,
            duty: 40.,
            symmetry: 73.,
        }
    }
    impl Server {
        fn new() -> Self {
            let sock = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = sock.local_addr().unwrap();
            let board = Arc::new(Mutex::new(Board {
                s: original(),
                writes: Vec::new(),
                partial: false,
                reject_arb: false,
                drop_enable_reply: false,
                reject_off: false,
                fm: 123.,
                modulation: false,
                drift: false,
                unsuitable: false,
            }));
            let done = Arc::new(AtomicBool::new(false));
            let st = board.clone();
            let exit = done.clone();
            thread::spawn(move || {
                for conn in sock.incoming().flatten() {
                    if exit.load(Ordering::Acquire) {
                        break;
                    }
                    let mut r = BufReader::new(conn);
                    let mut line = String::new();
                    while r.read_line(&mut line).unwrap_or(0) > 0 {
                        let mut b = st.lock().unwrap();
                        let a = b.reply(&line);
                        if line.starts_with(":SOUR1:OUTP 1;") && b.drop_enable_reply {
                            b.drop_enable_reply = false;
                            break;
                        }
                        drop(b);
                        if writeln!(r.get_mut(), "{a}").is_err() {
                            break;
                        }
                        line.clear();
                    }
                }
            });
            Self { board, addr, done }
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            self.done.store(true, Ordering::Release);
            let _ = TcpStream::connect(self.addr);
        }
    }
    fn wait(a: &Authority, f: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while !f(&a.state.lock().unwrap()) {
            assert!(start.elapsed() < Duration::from_secs(4));
            thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn fixture_rejects_busy_modifications_and_restores_original_off_settings() {
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        srv.board.lock().unwrap().s.on = true;
        a.request(srv.addr, "TEST", 77, "arm", Drive::Dc).unwrap();
        wait(&a, |s| s.owner.is_none());
        assert!(srv.board.lock().unwrap().writes.is_empty());
        {
            let mut b = srv.board.lock().unwrap();
            b.s.on = false;
            b.unsuitable = true;
        }
        a.request(srv.addr, "TEST", 77, "arm", Drive::Step).unwrap();
        wait(&a, |s| s.owner.is_none());
        assert!(srv.board.lock().unwrap().writes.is_empty());
        srv.board.lock().unwrap().unsuitable = false;
        a.request(srv.addr, "TEST", 77, "arm", Drive::Tone(100))
            .unwrap();
        wait(&a, |s| s.message == "Active");
        assert!(a.request(srv.addr, "TEST", 12, "arm", Drive::Step).is_err());
        assert!(a.request(srv.addr, "TEST", 12, "stop", Drive::Dc).is_err());
        a.request(srv.addr, "TEST", 77, "hold", Drive::Tone(300))
            .unwrap();
        wait(&a, |s| s.message == "Active");
        assert_eq!(srv.board.lock().unwrap().s.hz, 300.);
        a.request(srv.addr, "TEST", 77, "stop", Drive::Tone(300))
            .unwrap();
        wait(&a, |s| s.owner.is_none());
        assert_eq!(srv.board.lock().unwrap().s, original());
    }
    #[test]
    fn partial_setup_restores_without_enable_and_manual_edit_stays_after_cleanup() {
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        srv.board.lock().unwrap().partial = true;
        a.request(srv.addr, "TEST", 1, "arm", Drive::Tone(100))
            .unwrap();
        wait(&a, |s| s.owner.is_none());
        {
            let b = srv.board.lock().unwrap();
            assert_eq!(b.s, original());
            assert!(!b.writes.iter().any(|v| v == ":SOUR1:OUTP 1"));
        }
        srv.board.lock().unwrap().drift = true;
        a.request(srv.addr, "TEST", 1, "arm", Drive::Tone(300))
            .unwrap();
        wait(&a, |s| s.owner.is_none());
        let b = srv.board.lock().unwrap();
        assert!(!b.s.on);
        assert_eq!(b.s.vpp, 0.3);
    }
    #[test]
    fn expired_owner_is_disabled_and_identity_mismatch_writes_nothing() {
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        a.request(srv.addr, "OTHER", 1, "arm", Drive::Dc).unwrap();
        wait(&a, |s| s.owner.is_none());
        assert!(srv.board.lock().unwrap().writes.is_empty());
        a.request(srv.addr, "TEST", 1, "arm", Drive::Step).unwrap();
        wait(&a, |s| s.message == "Active");
        a.state.lock().unwrap().expires = Some(Instant::now());
        a.wake.notify_all();
        wait(&a, |s| s.owner.is_none());
        assert_eq!(srv.board.lock().unwrap().s, original());
    }
    fn replay_plan() -> crate::replay_drive::Action {
        crate::replay_drive::Action::Load(Arc::new(
            crate::replay_drive::Plan::from_samples(&[-0.75, 0.25, 1.25, 0.25], 0.00025).unwrap(),
        ))
    }
    #[test]
    fn replay_load_arm_stop_is_exclusive_uses_all_codes_and_restores_knobs() {
        use crate::replay_drive::Action;
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        a.replay(srv.addr, "TEST", 81, &replay_plan()).unwrap();
        wait(&a, |s| s.message == "Loaded");
        {
            let b = srv.board.lock().unwrap();
            assert!(!b.s.on);
            assert_eq!(
                (b.s.wave, b.s.hz, b.s.vpp, b.s.offset),
                (6, 1000., 2., 0.25)
            );
            let upload = b
                .writes
                .iter()
                .find_map(|s| s.strip_prefix(":SOUR1:ARB:DATA "))
                .unwrap();
            let codes: Vec<i16> = upload.split(',').map(|v| v.parse().unwrap()).collect();
            assert_eq!(
                (codes.len(), codes[0], codes[2048], codes[4096]),
                (8192, -32767, 0, 32767)
            );
            assert!(!b.writes.iter().any(|s| s.contains("OUTP 1")));
        }
        assert!(a.request(srv.addr, "TEST", 81, "stop", Drive::Dc).is_err());
        assert!(a.request(srv.addr, "TEST", 90, "arm", Drive::Dc).is_err());
        assert!(a.replay(srv.addr, "TEST", 90, &Action::Arm).is_err());
        a.replay(srv.addr, "TEST", 81, &Action::Arm).unwrap();
        wait(&a, |s| s.message == "Active");
        assert!(srv.board.lock().unwrap().s.on);
        a.replay(srv.addr, "TEST", 81, &Action::Stop).unwrap();
        wait(&a, |s| s.owner.is_none());
        assert!(a
            .replay(srv.addr, "TEST", 81, &Action::Hold)
            .unwrap()
            .contains("volatile ARB table replaced"));
        assert_eq!(srv.board.lock().unwrap().s, original());
        a.request(srv.addr, "TEST", 2, "arm", Drive::Dc).unwrap();
        wait(&a, |s| s.message == "Active");
        assert!(a.replay(srv.addr, "TEST", 2, &Action::Stop).is_err());
        assert!(a.replay(srv.addr, "TEST", 81, &replay_plan()).is_err());
        a.shutdown();
    }
    #[test]
    fn replay_preflight_rejects_identity_busy_or_modulation_without_writes() {
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        for (serial, on, modulation) in [
            ("ANOTHER", false, false),
            ("TEST", true, false),
            ("TEST", false, true),
        ] {
            {
                let mut b = srv.board.lock().unwrap();
                b.s.on = on;
                b.modulation = modulation;
            }
            a.replay(srv.addr, serial, 7, &replay_plan()).unwrap();
            wait(&a, |s| s.owner.is_none());
            let b = srv.board.lock().unwrap();
            assert!(b.writes.is_empty());
            assert_eq!(b.s.on, on);
        }
    }
    #[test]
    fn replay_invalid_upload_lost_enable_reply_and_lease_expiry_recover() {
        use crate::replay_drive::Action;
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        for fail_upload in [false, true] {
            {
                let mut b = srv.board.lock().unwrap();
                b.partial = !fail_upload;
                b.reject_arb = fail_upload;
                b.writes.clear();
            }
            a.replay(srv.addr, "TEST", 7, &replay_plan()).unwrap();
            wait(&a, |s| s.owner.is_none());
            let b = srv.board.lock().unwrap();
            assert_eq!(b.s, original());
            assert!(!b.writes.iter().any(|s| s.contains("OUTP 1")));
            assert_eq!(
                b.writes.iter().any(|s| s.starts_with(":SOUR1:ARB:DATA")),
                fail_upload
            );
        }
        {
            let mut b = srv.board.lock().unwrap();
            b.reject_arb = false;
            b.drop_enable_reply = true;
        }
        a.replay(srv.addr, "TEST", 7, &replay_plan()).unwrap();
        wait(&a, |s| s.message == "Loaded");
        a.replay(srv.addr, "TEST", 7, &Action::Arm).unwrap();
        wait(&a, |s| s.owner.is_none());
        {
            let b = srv.board.lock().unwrap();
            assert_eq!(b.s, original());
            assert!(b.writes.iter().any(|v| v == ":SOUR1:OUTP 0"));
        }
        for arm in [false, true] {
            a.replay(srv.addr, "TEST", 7, &replay_plan()).unwrap();
            wait(&a, |s| s.message == "Loaded");
            if arm {
                a.replay(srv.addr, "TEST", 7, &Action::Arm).unwrap();
                wait(&a, |s| s.message == "Active");
            }
            a.state.lock().unwrap().expires = Some(Instant::now());
            a.wake.notify_all();
            wait(&a, |s| s.owner.is_none());
            assert_eq!(srv.board.lock().unwrap().s, original());
        }
    }
    #[test]
    fn replay_preserves_manual_knob_changes_and_truly_restores_off() {
        use crate::replay_drive::Action;
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        a.replay(srv.addr, "TEST", 9, &replay_plan()).unwrap();
        wait(&a, |s| s.message == "Loaded");
        srv.board.lock().unwrap().s.offset = 0.31;
        a.replay(srv.addr, "TEST", 9, &Action::Arm).unwrap();
        wait(&a, |s| s.owner.is_none());
        let b = srv.board.lock().unwrap();
        assert_eq!(b.s.offset, 0.31);
        assert!(!b.s.on);
        assert!(!b.writes.iter().any(|s| s.contains("OUTP 1")));
    }
    #[test]
    fn replay_keeps_exclusive_authority_until_off_is_acknowledged_after_disconnect() {
        use crate::replay_drive::Action;
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        a.replay(srv.addr, "TEST", 7, &replay_plan()).unwrap();
        wait(&a, |s| s.message == "Loaded");
        a.replay(srv.addr, "TEST", 7, &Action::Arm).unwrap();
        wait(&a, |s| s.message == "Active");
        srv.board.lock().unwrap().reject_off = true;
        a.replay(srv.addr, "TEST", 7, &Action::Stop).unwrap();
        wait(&a, |s| s.message.contains("unconfirmed"));
        assert!(a.occupied());
        assert!(srv.board.lock().unwrap().s.on);
        assert!(a.request(srv.addr, "TEST", 9, "arm", Drive::Dc).is_err());
        srv.board.lock().unwrap().reject_off = false;
        wait(&a, |s| s.owner.is_none());
        assert_eq!(srv.board.lock().unwrap().s, original());
    }
    #[test]
    fn replay_restores_hidden_fm_deviation_clamped_by_oos_and_preserves_manual_change() {
        use crate::replay_drive::{Action, Plan};
        let srv = Server::new();
        let a = Arc::new(Authority::default());
        let low = Action::Load(Arc::new(Plan::from_samples(&[-1., 1.], 0.05).unwrap()));
        for manual in [false, true] {
            a.replay(srv.addr, "TEST", 83, &low).unwrap();
            wait(&a, |s| s.message == "Loaded");
            {
                let mut b = srv.board.lock().unwrap();
                assert_eq!(b.fm, 10.);
                if manual {
                    b.fm = 3.;
                }
            }
            a.replay(srv.addr, "TEST", 83, &Action::Stop).unwrap();
            wait(&a, |s| s.owner.is_none());
            let b = srv.board.lock().unwrap();
            assert_eq!(b.fm, if manual { 3. } else { 123. });
            if !manual {
                assert_eq!(b.s, original());
            }
            assert!(!b.s.on);
        }
    }
}
