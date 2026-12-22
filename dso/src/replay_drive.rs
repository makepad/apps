//! Calibrated, periodic replay through the DHO924S's one volatile ARB table.
//! Loading and enabling output are independent, explicit operations.
use crate::{
    capture::Capture,
    fixture_drive::{self as lease, Authority, Route},
    generator::Settings,
    host::Instant,
    Instrument,
};
use makepad_widgets::{makepad_script::*, *};
use std::{
    fmt::Write as _,
    io::{self, BufReader, Read},
    net::{SocketAddr, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

const POINTS: usize = 8192;
const MAX_SAMPLES: usize = 131_072;
const FULL: f64 = 32767.0;

#[derive(Debug)]
pub struct Plan {
    pub hz: f64,
    pub vpp: f64,
    pub offset: f64,
    pub source_samples: usize,
    table: Vec<i16>,
}

impl Plan {
    pub fn from_samples(volts: &[f32], dt: f64) -> Result<Self, String> {
        if !(2..=MAX_SAMPLES).contains(&volts.len()) || !dt.is_finite() || dt <= 0.0 {
            return Err("Expected a timed record of 2–131072 samples".into());
        }
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for &v in volts {
            if !v.is_finite() {
                return Err("Record contains a non-finite voltage".into());
            }
            low = low.min(f64::from(v));
            high = high.max(f64::from(v));
        }
        let n = volts.len();
        let mut plan = Self {
            hz: 1.0 / (n as f64 * dt),
            vpp: high - low,
            offset: (low + high) * 0.5,
            source_samples: n,
            table: vec![0; POINTS],
        };
        plan.check_limits()?;
        if high == low {
            return Ok(plan);
        }
        // The wrap interpolates the final measured sample to the first over
        // one aperture. Appending the first sample would change the period.
        for (j, value) in plan.table.iter_mut().enumerate() {
            let phase = j * n;
            let k = phase / POINTS;
            let f = (phase % POINTS) as f64 / POINTS as f64;
            let a = f64::from(volts[k]);
            let b = f64::from(volts[(k + 1) % n]);
            *value = (((a + (b - a) * f - plan.offset) / plan.vpp) * (2.0 * FULL)).round() as i16;
        }
        let bad_detail = || {
            "Record has detail beyond the 8192-point table. Capture a shorter segment.".to_owned()
        };
        // OOS normalizes the uploaded table again. Anchor its extremes to the
        // measured voltage calibration, then validate *every* original sample.
        let (lo, _) = plan
            .table
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| *v)
            .unwrap();
        let (hi, _) = plan
            .table
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| *v)
            .unwrap();
        if lo == hi || plan.table[lo] as f64 > -0.96 * FULL || (plan.table[hi] as f64) < 0.96 * FULL
        {
            return Err(bad_detail());
        }
        plan.table[lo] = -(FULL as i16);
        plan.table[hi] = FULL as i16;
        for (i, &v) in volts.iter().enumerate() {
            let phase = i * POINTS;
            let j = phase / n;
            let f = (phase % n) as f64 / n as f64;
            let a = f64::from(plan.table[j]);
            let b = f64::from(plan.table[(j + 1) % POINTS]);
            let reconstructed = plan.offset + (a + (b - a) * f) * plan.vpp / (2.0 * FULL);
            if (reconstructed - f64::from(v)).abs() > plan.vpp * 0.02002 {
                return Err(bad_detail());
            }
        }
        Ok(plan)
    }
    fn amplitude(&self) -> f64 {
        self.vpp.max(0.002)
    }
    fn check_limits(&self) -> Result<(), String> {
        if !(2..=MAX_SAMPLES).contains(&self.source_samples)
            || !(0.01..=10_000_000.).contains(&self.hz)
        {
            return Err("ARB record repetition must be 0.01 Hz–10 MHz".into());
        }
        if !(self.vpp == 0.0 || (0.002..=10.).contains(&self.vpp))
            || !self.offset.is_finite()
            || self.offset.abs() > (10.0 - self.amplitude()) * 0.5
        {
            return Err("ARB needs 2 mV–10 Vpp or DC, within ±5 V into high impedance".into());
        }
        Ok(())
    }
    fn validate(&self) -> Result<(), String> {
        self.check_limits()?;
        let extremes = if self.vpp == 0.0 {
            (Some(&0), Some(&0))
        } else {
            (Some(&-32767), Some(&32767))
        };
        if self.table.len() != POINTS
            || (self.table.iter().min(), self.table.iter().max()) != extremes
        {
            return Err("Invalid normalized ARB table".into());
        }
        Ok(())
    }
    fn decode(n: usize, hz: f64, vpp: f64, offset: f64, hex: &str) -> Result<Self, String> {
        if hex.len() != POINTS * 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected exactly 8192 hexadecimal DAC samples".into());
        }
        let table = hex
            .as_bytes()
            .chunks_exact(4)
            .map(|v| u16::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap() as i16)
            .collect();
        let plan = Self {
            source_samples: n,
            hz,
            vpp,
            offset,
            table,
        };
        plan.validate()?;
        Ok(plan)
    }
}

pub(crate) enum Action {
    Load(Arc<Plan>),
    Arm,
    Hold,
    Stop,
}
impl Action {
    pub(crate) fn wire(&self, token: u64, serial: &str) -> String {
        if let Self::Load(p) = self {
            let mut out = format!(
                "mod.dso.replay_lease({token},\"load\",{serial:?},{},{:e},{:e},{:e},\"",
                p.source_samples, p.hz, p.vpp, p.offset
            );
            for &v in &p.table {
                write!(out, "{:04x}", v as u16).unwrap();
            }
            out.push_str("\",true)");
            return out;
        }
        let op = match self {
            Self::Arm => "arm",
            Self::Stop => "stop",
            Self::Hold => "hold",
            Self::Load(_) => unreachable!(),
        };
        format!("mod.dso.replay_lease({token},{op:?},{serial:?})")
    }
}
fn readback(r: &mut BufReader<TcpStream>) -> io::Result<(Settings, f64)> {
    let query = std::str::from_utf8(crate::generator::QUERY).unwrap().trim();
    let reply = lease::exchange(r, &format!(":SOUR1:MOD?;:SOUR1:MOD:FM:DEV?;{query}"))?;
    let answer = reply
        .strip_prefix("0;")
        .ok_or_else(|| io::Error::other("Generator modulation must be off"))?;
    let (fm, fields) = answer
        .split_once(';')
        .ok_or_else(|| io::Error::other("Missing FM deviation"))?;
    let deviation = fm
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or_else(|| io::Error::other("Missing FM deviation"))?;
    let settings = Settings::from_reply(fields)
        .ok_or_else(|| io::Error::other("Missing generator readback"))?;
    Ok((settings, deviation))
}
fn checked(r: &mut BufReader<TcpStream>, cmd: &str, description: &str) -> io::Result<()> {
    let result = lease::exchange(r, cmd)?;
    if result.starts_with("0,") {
        Ok(())
    } else {
        Err(io::Error::other(format!("{description}: {result}")))
    }
}
pub(crate) fn operate(
    me: &Authority,
    addr: SocketAddr,
    serial: &str,
    plan: &Plan,
) -> Result<String, String> {
    plan.validate()?;
    let mut r = lease::connect(addr, serial).map_err(|e| e.to_string())?;
    let (original, original_fm) = readback(&mut r).map_err(|e| e.to_string())?;
    let mut programmed_fm = original_fm;
    if original.on {
        return Err("Generator already on. Replay left its output and settings untouched.".into());
    }
    if !me.alive() {
        return Ok("Stopped · upload canceled".into());
    }
    let planned = Settings {
        on: false,
        wave: 6,
        hz: plan.hz,
        vpp: plan.amplitude(),
        offset: plan.offset,
        ..original
    };
    let mut verified = false;
    let mut uploaded = false;
    let mut armed = false;
    let run = (|| -> io::Result<()> {
        // Set the repeat rate before the amplitude so stock frequency-dependent
        // clamping cannot discard a valid amplitude from this record.
        let setup = format!(
            ":SOUR1:FUNC ARB;:SOUR1:FREQ {};:SOUR1:VOLT {};:SOUR1:VOLT:OFFS {};:SYST:ERR?",
            plan.hz,
            plan.amplitude(),
            plan.offset
        );
        let setup_result = checked(&mut r, &setup, "ARB setup rejected");
        let (actual, fm) = readback(&mut r)?;
        programmed_fm = fm;
        setup_result?;
        let verify = |(s, fm): (Settings, f64), on: bool| {
            if s.on == on
                && lease::same_fm(fm, programmed_fm)
                && lease::changed_only_by_setup(s, planned, planned)
            {
                Ok(())
            } else {
                Err(io::Error::other(
                    "Generator output or calibration differs from the requested replay",
                ))
            }
        };
        verify((actual, fm), false)?;
        verified = true;
        if !me.alive() {
            return Ok(());
        }
        let mut cmd = String::with_capacity(POINTS * 7 + 32);
        cmd.push_str(":SOUR1:ARB:DATA ");
        for (i, v) in plan.table.iter().enumerate() {
            if i != 0 {
                cmd.push(',');
            }
            write!(cmd, "{v}").unwrap();
        }
        cmd.push_str(";:SYST:ERR?");
        uploaded = true;
        checked(&mut r, &cmd, "ARB table upload rejected")?;
        loop {
            verify(readback(&mut r)?, armed)?;
            match me.replay_step(armed) {
                None => break,
                Some(true) if !armed => {
                    verify(readback(&mut r)?, false)?;
                    if !me.alive() {
                        break;
                    }
                    // Even a lost response to OUTP 1 requires confirmed OFF.
                    armed = true;
                    checked(&mut r, ":SOUR1:OUTP 1;:SYST:ERR?", "Output enable rejected")?;
                }
                _ => {}
            }
        }
        Ok(())
    })();
    drop(r);
    if armed {
        // Retain ownership across temporary device/SCPI loss. A stale client
        // cannot re-arm or release this guard. A successful OFF readback is
        // required before another Makepad AFG operation can take the lease.
        me.replay_stopping("Stopping");
        while let Err(e) = lease::connect(addr, serial).and_then(|mut r| lease::off(&mut r, serial))
        {
            me.replay_stopping(&format!(
                "Stopping · output off unconfirmed · retrying: {e}"
            ));
            thread::sleep(Duration::from_millis(750));
        }
    }
    let end = lease::finish(
        addr,
        serial,
        original,
        planned,
        false,
        verified,
        Some(lease::FmDeviation {
            original: original_fm,
            programmed: programmed_fm,
        }),
    )?;
    if let Err(e) = run {
        let table = if uploaded {
            " · volatile ARB table may have been replaced"
        } else {
            ""
        };
        return Err(format!("{e} · {end}{table}"));
    }
    let table = if uploaded {
        " · volatile ARB table replaced"
    } else {
        ""
    };
    Ok(format!("Stopped · {end}{table}"))
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Loading,
    Loaded,
    Arming,
    Active,
    Stopping,
    Error,
}
struct Client {
    stage: Stage,
    message: Arc<str>,
    stop: bool,
    arm: bool,
    tick: Instant,
    done: bool,
}
#[derive(Default)]
pub struct ReplayDrive {
    client: Option<Arc<Mutex<Client>>>,
}
impl ReplayDrive {
    pub fn load(
        &mut self,
        capture: &Capture,
        plan: Arc<Plan>,
        confirmed_replace: bool,
    ) -> Result<(), String> {
        if !confirmed_replace {
            return Err("Confirm replacement of the volatile ARB table before loading".into());
        }
        plan.validate()?;
        if self
            .client
            .as_ref()
            .is_some_and(|c| !c.lock().unwrap().done)
        {
            return Err("Stop the current replay first".into());
        }
        let route = capture.fixture_route().ok_or(
            "Read-only viewer. Use the scope or its authenticated SSH control connection.",
        )?;
        let authority = capture.fixture_authority.clone();
        let mut bytes = [0; 4];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        let token = u64::from(u32::from_ne_bytes(bytes).max(1));
        let client = Arc::new(Mutex::new(Client {
            stage: Stage::Loading,
            message: "Checking generator before upload".into(),
            stop: false,
            arm: false,
            tick: Instant::now(),
            done: false,
        }));
        let worker = client.clone();
        thread::Builder::new()
            .name("replay-client".into())
            .spawn(move || run_client(worker, route, authority, token, plan))
            .map_err(|e| e.to_string())?;
        self.client = Some(client);
        Ok(())
    }
    pub fn arm(&self) -> Result<(), String> {
        let mut c = self
            .client
            .as_ref()
            .ok_or("Load and verify a record first")?
            .lock()
            .unwrap();
        if c.stage != Stage::Loaded || c.stop {
            return Err("Load and verify a record first".into());
        }
        c.arm = true;
        c.stage = Stage::Arming;
        c.message = "Arming".into();
        Ok(())
    }
    pub fn stop(&self) {
        if let Some(c) = &self.client {
            let mut c = c.lock().unwrap();
            if !c.done && !c.stop {
                c.stop = true;
                c.stage = Stage::Stopping;
                c.message = "Stopping · verifying output".into();
            }
        }
    }
    pub fn tick(&self, open: bool) {
        if !open {
            self.stop();
        } else if let Some(c) = &self.client {
            c.lock().unwrap().tick = Instant::now();
        }
    }
    pub fn stage(&self) -> Stage {
        self.client.as_ref().map_or(Stage::Idle, |c| c.lock().unwrap().stage)
    }
    pub fn status(&self) -> (Stage, Arc<str>) {
        self.client
            .as_ref()
            .map(|c| {
                let c = c.lock().unwrap();
                (c.stage, c.message.clone())
            })
            .unwrap_or_else(|| (Stage::Idle, "No replay loaded".into()))
    }
}
impl Drop for ReplayDrive {
    fn drop(&mut self) {
        self.stop();
    }
}
fn run_client(
    client: Arc<Mutex<Client>>,
    route: Route,
    authority: Arc<Authority>,
    token: u64,
    plan: Arc<Plan>,
) {
    let rpc = |a: &Action, arm_sent: bool| match &route {
        Route::Local(addr, serial) => authority.replay(*addr, serial, token, a),
        _ => lease::remote_replay(&route, token, a, arm_sent),
    };
    let mut load = Some(plan);
    let mut arm_sent = false;
    let mut stopping = false;
    let mut transport_error = None;
    let mut lost_since = None;
    loop {
        let action = {
            let mut c = client.lock().unwrap();
            if c.stop || c.tick.elapsed() > Duration::from_secs(3) || lost_since.is_some() {
                if load.is_some() {
                    c.stage = Stage::Idle;
                    c.message = "Stopped · upload canceled".into();
                    c.done = true;
                    return;
                }
                if !stopping {
                    stopping = true;
                    Action::Stop
                } else {
                    Action::Hold
                }
            } else if let Some(p) = load.take() {
                Action::Load(p)
            } else if std::mem::take(&mut c.arm) {
                Action::Arm
            } else {
                Action::Hold
            }
        };
        arm_sent |= matches!(action, Action::Arm);
        match rpc(&action, arm_sent) {
            Ok(msg) => {
                let (stage, done) = match msg.as_str() {
                    "Loading" => (Stage::Loading, false),
                    "Loaded" => (Stage::Loaded, false),
                    "Arming" => (Stage::Arming, false),
                    "Active" => (Stage::Active, false),
                    s if s.starts_with("Stopping") => (Stage::Stopping, false),
                    s if s.starts_with("Stopped") => (Stage::Idle, true),
                    s if s.starts_with("Error") || s.starts_with("Rejected") => {
                        (Stage::Error, true)
                    }
                    _ => {
                        transport_error =
                            Some("Unrecognized replay authority response".to_string());
                        lost_since.get_or_insert_with(Instant::now);
                        if lost_since.is_some_and(|time| time.elapsed() > Duration::from_secs(9)) {
                            let mut c = client.lock().unwrap();
                            c.stage = Stage::Error;
                            c.message = "Replay status unconfirmed · check AFG at scope".into();
                            c.done = true;
                            return;
                        }
                        stopping = false;
                        (Stage::Stopping, false)
                    }
                };
                let mut c = client.lock().unwrap();
                if done {
                    if let Some(e) = transport_error {
                        c.message = format!("{e} · {msg}").into();
                        c.stage = Stage::Error;
                    } else {
                        c.message = msg.into();
                        c.stage = stage;
                    }
                    c.done = true;
                    return;
                }
                if stage == Stage::Stopping || (!c.stop && !c.arm && lost_since.is_none()) {
                    c.stage = stage;
                    c.message = msg.into();
                }
            }
            Err(e) => {
                let mut c = client.lock().unwrap();
                if matches!(&route, Route::Local(..)) && matches!(action, Action::Load(_)) {
                    c.stage = Stage::Error;
                    c.message = e.into();
                    c.done = true;
                    return;
                }
                if lost_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(9) {
                    c.stage = Stage::Error;
                    c.message = format!("Replay status unconfirmed · check AFG at scope · {e}").into();
                    c.done = true;
                    return;
                }
                let cause = transport_error.get_or_insert(e);
                c.stage = Stage::Stopping;
                c.message = format!("Verifying replay stop · {cause}").into();
                stopping = false;
            }
        }
        // Stable leases renew at about 1 Hz. An explicit Arm or Stop wakes the
        // request loop promptly without reconnecting SSH for every UI frame.
        let steps = match client.lock().unwrap().stage {
            Stage::Loaded | Stage::Active => 16,
            _ => 4,
        };
        for _ in 0..steps {
            thread::sleep(Duration::from_millis(50));
            let c = client.lock().unwrap();
            if !stopping && (c.stop || c.arm) {
                break;
            }
        }
    }
}

pub(crate) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(replay_lease),
        script_args!(
            token = NIL,
            operation = NIL,
            serial = NIL,
            count = NIL,
            frequency = NIL,
            vpp = NIL,
            offset = NIL,
            table = NIL,
            replace = NIL
        ),
        |vm, args| {
            let unsigned = |v: ScriptValue| {
                v.as_number()
                    .filter(|v| v.fract() == 0. && (1.0..=u32::MAX as f64).contains(v))
                    .map(|v| v as u32)
            };
            let Some(token) = unsigned(vm.value(args, id!(token))) else {
                return script_err_invalid_args!(vm.trap(), "Invalid replay owner");
            };
            let op = vm.value(args, id!(operation));
            let op = vm.cast_to_string(op).to_string();
            let serial = vm.value(args, id!(serial));
            let pin = vm.cast_to_string(serial).to_string();
            let action = match op.as_str() {
                "load" => {
                    if vm.value(args, id!(replace)).as_bool() != Some(true) {
                        return script_err_invalid_args!(
                            vm.trap(),
                            "Confirm volatile ARB replacement"
                        );
                    }
                    let Some(n) = unsigned(vm.value(args, id!(count))) else {
                        return script_err_invalid_args!(vm.trap(), "Invalid source length");
                    };
                    let (Some(hz), Some(vpp), Some(offset)) = (
                        vm.value(args, id!(frequency)).as_number(),
                        vm.value(args, id!(vpp)).as_number(),
                        vm.value(args, id!(offset)).as_number(),
                    ) else {
                        return script_err_invalid_args!(vm.trap(), "Invalid replay calibration");
                    };
                    let hex = vm.value(args, id!(table));
                    let hex = vm.cast_to_string(hex);
                    match Plan::decode(n as usize, hz, vpp, offset, &hex) {
                        Ok(p) => Action::Load(Arc::new(p)),
                        Err(e) => return script_err_invalid_args!(vm.trap(), "{e}"),
                    }
                }
                "arm" => Action::Arm,
                "hold" => Action::Hold,
                "stop" => Action::Stop,
                _ => return script_err_invalid_args!(vm.trap(), "Invalid replay operation"),
            };
            let result = vm.with_cx_mut(|cx| {
                let capture = cx
                    .get_global::<Instrument>()
                    .capture
                    .as_ref()
                    .ok_or("Scope unavailable")?;
                let Some(Route::Local(addr, serial)) = capture.fixture_route() else {
                    return Err("Only the scope acquisition authority can drive replay".into());
                };
                if !pin.is_empty() && pin != serial {
                    return Err("Connected scope serial changed".into());
                }
                capture
                    .fixture_authority
                    .replay(addr, &serial, u64::from(token), &action)
            });
            match result {
                Ok(s) => vm.new_string(&s),
                Err(e) => vm.new_string(&format!("Rejected · {e}")),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_aperture_levels_and_wrap_match_the_source() {
        let p = Plan::from_samples(&[-0.75, 0.25, 1.25, 0.25], 0.00025).unwrap();
        assert_eq!(
            (p.hz, p.vpp, p.offset, p.source_samples),
            (1000., 2., 0.25, 4)
        );
        assert_eq!(p.table.len(), 8192);
        assert_eq!(
            (p.table[0], p.table[2048], p.table[4096], p.table[6144]),
            (-32767, 0, 32767, 0)
        );
        assert!(p.table[8191] < -32700 && p.table[8191] > p.table[0]);
        let p = Plan::from_samples(&[0.6; 37], 1e-5).unwrap();
        assert_eq!(p.vpp, 0.);
        assert_eq!(p.amplitude(), 0.002);
        assert_eq!(p.offset, 0.6f32 as f64);
        assert!(p.table.iter().all(|v| *v == 0));
        let long: Vec<_> = (0..131072)
            .map(|i| ((i as f64) * std::f64::consts::TAU / 131072.).sin() as f32)
            .collect();
        assert!(Plan::from_samples(&long, 1e-7).is_ok());
    }
    #[test]
    fn reject_unrepresentable_signal_and_invalid_calibration() {
        for (v, dt) in [
            (&[0.0, 1.0][..], f64::NAN),
            (&[0.0, 1.0], -1.0),
            (&[0.0, 1.0], 1e-12),
            (&[0.0, 1.0], 51.),
            (&[0., f32::INFINITY], 1e-3),
            (&[0.][..], 1e-3),
            (&[6., 5.], 1e-3),
            (&[0., 0.0001], 1e-3),
            (&[5., 5.], 1e-3),
        ] {
            assert!(Plan::from_samples(v, dt).is_err());
        }
        let mut narrow = vec![0.; 16384];
        narrow[11] = 1.;
        assert!(Plan::from_samples(&narrow, 1e-6)
            .unwrap_err()
            .contains("detail"));
        // Anchor alone is insufficient: narrow missed interior excursions must also fail.
        narrow[1024..2048].fill(1.);
        assert!(Plan::from_samples(&narrow, 1e-6)
            .unwrap_err()
            .contains("detail"));
    }
    #[test]
    fn typed_wire_is_bounded_and_rejects_malformed_or_overrange_data() {
        let p = Arc::new(Plan::from_samples(&[-1., 1.], 1e-4).unwrap());
        let msg = Action::Load(p.clone()).wire(11, "SERIAL01");
        assert!(msg.len() < 33_000);
        let (_, body) = msg.rsplit_once(",\"").unwrap();
        let hex = body.strip_suffix("\",true)").unwrap();
        assert_eq!(hex.len(), 32768);
        assert_eq!(
            Plan::decode(2, p.hz, p.vpp, p.offset, hex).unwrap().table,
            p.table
        );
        assert!(Plan::decode(2, p.hz, 20., p.offset, hex).is_err());
        assert!(Plan::decode(2, p.hz, p.vpp, p.offset, &hex[4..]).is_err());
        assert!(Plan::decode(2, p.hz, p.vpp, p.offset, &"8000".repeat(POINTS)).is_err());
        assert!(Plan::decode(2, p.hz, p.vpp, p.offset, &"000;".repeat(POINTS)).is_err());
        assert!(Plan::decode(2, p.hz, p.vpp, p.offset, &"0000".repeat(POINTS)).is_err());
        assert!(!Action::Arm.wire(11, "SERIAL01").contains(hex));
    }
    #[test]
    fn forwarded_socket_loads_without_enable_then_arms_and_stops_on_page_close() {
        use std::{
            io::Write,
            os::unix::{fs::DirBuilderExt, net::UnixListener},
            path::PathBuf,
        };
        struct PrivateDir(PathBuf);
        impl Drop for PrivateDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dso-r-{nonce:x}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let dir = PrivateDir(dir);
        let path = dir.0.join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let plan = Arc::new(Plan::from_samples(&[-1., 1.], 0.0005).unwrap());
        let upload = Action::Load(plan.clone()).wire(43, "");
        let server = thread::spawn(move || {
            let mut ops = Vec::new();
            let mut active = false;
            let mut stopped = false;
            let mut previous = None;
            let mut delayed = false;
            for stream in listener.incoming() {
                drop(previous.take());
                let mut stream = stream.unwrap();
                let mut cmd = String::new();
                stream.read_to_string(&mut cmd).unwrap();
                let (op, reply) = if cmd == upload {
                    ("load", "Loading")
                } else if cmd == Action::Arm.wire(43, "") {
                    assert!(ops.contains(&"hold"));
                    active = true;
                    ("arm", "Arming")
                } else if cmd == Action::Stop.wire(43, "") {
                    stopped = true;
                    ("stop", "Stopping")
                } else {
                    assert_eq!(cmd, Action::Hold.wire(43, ""));
                    (
                        "hold",
                        if stopped {
                            "Stopped · Output off · original settings restored"
                        } else if active {
                            "Active"
                        } else {
                            "Loaded"
                        },
                    )
                };
                ops.push(op);
                if reply == "Loaded" && !delayed {
                    // The real control owner can take up to eight seconds to
                    // evaluate. Forwarding may split the two-line response.
                    stream.write_all(b"OK\nLo").unwrap();
                    thread::sleep(Duration::from_millis(2250));
                    stream
                        .write_all(b"aded\n")
                        .expect("staged client must wait for the complete reply");
                    delayed = true;
                } else {
                    writeln!(stream, "OK\n{reply}").unwrap();
                }
                if op == "load" {
                    // A tunnel may deliver the closing EOF after the result.
                    // The client must consume the framed reply to issue Hold.
                    previous = Some(stream);
                }
                if reply.starts_with("Stopped") {
                    break;
                }
            }
            ops
        });
        let shared = Arc::new(Mutex::new(Client {
            stage: Stage::Loading,
            message: "".into(),
            stop: false,
            arm: false,
            tick: Instant::now(),
            done: false,
        }));
        let driver = ReplayDrive {
            client: Some(shared.clone()),
        };
        assert!(driver.arm().is_err());
        let worker = thread::spawn(move || {
            run_client(
                shared,
                Route::Socket(path),
                Arc::new(Authority::default()),
                43,
                plan,
            )
        });
        let wait = |stage| {
            let deadline = Instant::now()
                + if stage == Stage::Loaded {
                    crate::endpoint::CONTROL_REPLY_TIMEOUT + Duration::from_secs(1)
                } else {
                    Duration::from_secs(4)
                };
            while driver.status().0 != stage {
                assert!(
                    Instant::now() < deadline,
                    "waiting for {stage:?}: {:?}",
                    driver.status()
                );
                driver.tick(true);
                thread::sleep(Duration::from_millis(10));
            }
        };
        wait(Stage::Loaded);
        driver.arm().unwrap();
        wait(Stage::Active);
        driver.tick(false);
        wait(Stage::Idle);
        assert!(driver.status().1.contains("Output off"));
        worker.join().unwrap();
        let ops = server.join().unwrap();
        assert_eq!(ops.iter().filter(|op| **op == "load").count(), 1);
        assert_eq!(ops.iter().filter(|op| **op == "arm").count(), 1);
        assert_eq!(ops.iter().filter(|op| **op == "stop").count(), 1);
    }
}
