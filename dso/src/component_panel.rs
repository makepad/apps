use crate::{
    component_meter::{self, Mode, Reading, Value},
    fixture_drive::{Authority, Drive, Route, TONES},
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
use makepad_widgets::makepad_script::*;
use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub const MODES: [(Mode, &str, &str); 5] = [
    (Mode::Continuity, "continuity", "Continuity"),
    (Mode::Resistance, "resistance", "Resistance"),
    (Mode::Capacitance, "capacitance", "Capacitance"),
    (Mode::Diode, "diode", "Diode"),
    (Mode::Impedance, "impedance", "Impedance"),
];
const MODE_KEYS: [&[LiveId]; 5] = [
    ids!(fixture_cont),
    ids!(fixture_ohms),
    ids!(fixture_cap),
    ids!(fixture_diode),
    ids!(fixture_z),
];
const VOLTAGE_KEYS: [&[LiveId]; 4] = [
    ids!(fixture_ch1), ids!(fixture_ch2), ids!(fixture_ch3), ids!(fixture_ch4),
];
const REFERENCES: [(u32, &[LiveId]); 3] = [
    (1_000, ids!(fixture_ref1k)), (10_000, ids!(fixture_ref10k)), (100_000, ids!(fixture_ref100k)),
];
const CLOSED: f64 = 50.;
const DEFAULT_REFERENCE: u32 = 1_000;
const fn stimulus(mode: Mode) -> Drive {
    match mode {
        Mode::Capacitance => Drive::Step,
        Mode::Impedance => Drive::Tone(TONES[0]),
        _ => Drive::Dc,
    }
}
fn eligible(frames: &record_history::Frames, quiet: bool) -> Result<(), String> {
    let (Some(a), Some(b)) = (&frames[0], &frames[1]) else {
        return Err("Enable CH1 at AFG OUT and CH2 on the red lead first".into());
    };
    if a.hardware_frames != b.hardware_frames || a.sequence != b.sequence {
        return Err("Waiting for synchronous CH1 and CH2".into());
    }
    let (Some((ax, dt, origin)), Some((bx, dy, y0))) = (bus_record::timed(a), bus_record::timed(b))
    else {
        return Err("Both inputs need unclipped timed waveforms".into());
    };
    if ax.len() < 8
        || ax.len() != bx.len()
        || (dt - dy).abs() * ax.len() as f64 + (origin - y0).abs() > 1e-3 * dt
    {
        return Err("Inputs need aligned sample clocks and apertures".into());
    }
    for f in [a, b] {
        if !f.running
            || f.clipped
            || f.coupling != Coupling::DC
            || f.received_at.elapsed() > Duration::from_secs(2)
            || !f.min_volts.is_finite()
            || !f.max_volts.is_finite()
        {
            return Err("Use live, unclipped high-impedance DC inputs with timed waveforms".into());
        }
        if quiet && (f.min_volts < -0.15 || f.max_volts > 0.15) {
            return Err(
                "Voltage present. Disconnect power and discharge the DUT before arming".into(),
            );
        }
    }
    Ok(())
}
struct Client {
    stop: bool,
    done: bool,
    drive: Drive,
    heartbeat: Instant,
    msg: String,
}
type ClientRef = Arc<Mutex<Client>>;
fn start_client(
    route: Route,
    authority: Arc<Authority>,
    drive: Drive,
) -> Result<ClientRef, String> {
    use std::io::Read;
    let mut entropy = [0u8; 4];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut entropy))
        .map_err(|e| e.to_string())?;
    let token = u64::from(u32::from_ne_bytes(entropy).max(1));
    run_client(drive, move |op, drive| match &route {
        Route::Local(addr, serial) => authority.request(*addr, serial, token, op, drive),
        _ => crate::fixture_drive::remote(&route, token, op, drive),
    })
}

fn run_client(
    drive: Drive,
    send: impl Fn(&'static str, Drive) -> Result<String, String> + Send + 'static,
) -> Result<ClientRef, String> {
    let client = Arc::new(Mutex::new(Client {
        stop: false,
        done: false,
        drive,
        heartbeat: Instant::now(),
        msg: "Requesting fixture".into(),
    }));
    let worker = client.clone();
    std::thread::Builder::new()
        .name("fixture-lease-client".into())
        .spawn(move || {
            let mut initial = true;
            let run = (|| -> Result<String, String> {
                loop {
                    let (d, stop) = {
                        let c = worker.lock().unwrap();
                        (
                            c.drive,
                            c.stop || c.heartbeat.elapsed() > Duration::from_secs(3),
                        )
                    };
                    if initial && stop {
                        return Ok("Stopped".into());
                    }
                    let op = if stop {
                        "stop"
                    } else if initial {
                        "arm"
                    } else {
                        "hold"
                    };
                    initial = false;
                    let reply = send(op, d)?;
                    if !matches!(reply.as_str(), "Preparing" | "Active" | "Stopping") {
                        if reply.starts_with("Stopped") || reply.starts_with("Error") {
                            return Ok(reply);
                        }
                        return Err("Unrecognized fixture authority response".into());
                    }
                    worker.lock().unwrap().msg = reply;
                    // Never wait out the heartbeat interval when Stop is requested.
                    for _ in 0..8 {
                        std::thread::sleep(Duration::from_millis(100));
                        if !stop && worker.lock().unwrap().stop {
                            break;
                        }
                    }
                }
            })();
            let mut msg = match run {
                Ok(m) => m,
                Err(e) => {
                    let d = worker.lock().unwrap().drive;
                    let off = send("stop", d).ok();
                    format!(
                        "{e}{}",
                        if off.as_deref().is_some_and(|s| s.starts_with("Stopped")) {
                            " · output off"
                        } else {
                            " · check AFG status on scope"
                        }
                    )
                }
            };
            let mut c = worker.lock().unwrap();
            if msg.len() > 240 {
                msg = "Fixture control failed · check AFG on scope".into();
            }
            c.msg = msg;
            c.done = true;
        })
        .map_err(|e| e.to_string())?;
    Ok(client)
}
const CONTACT_FRESH: Duration = Duration::from_millis(300);
const CHIRP_INTERVAL: Duration = Duration::from_millis(350);

#[derive(Clone, Copy)]
struct ContactFrame {
    session: Instant,
    record: u64,
    received: Instant,
}
impl ContactFrame {
    fn live(frames: &record_history::Frames, session: Option<Instant>) -> Option<Self> {
        let (a, b) = (frames[0].as_ref()?, frames[1].as_ref()?);
        (a.channel == Channel::Ch1 && b.channel == Channel::Ch2
            && a.hardware_frames == b.hardware_frames && a.sequence == b.sequence
            && [a, b].iter().all(|f| f.running && !f.clipped && f.coupling == Coupling::DC
                && f.channel_enabled[0] && f.channel_enabled[1]))
            .then_some(Self {
                session: session?, record: a.hardware_frames, received: a.received_at.min(b.received_at),
            })
    }
    fn key(self) -> (Instant, u64) { (self.session, self.record) }
}

#[derive(Default)]
struct ContinuityChirp {
    current: Option<ContactFrame>,
    resolved: Option<u64>,
    last_pulse: Option<Instant>,
    lease: Option<UnixStream>,
    job: Option<TaskHandle<()>>,
}
impl ContinuityChirp {
    fn track(&mut self, frame: Option<ContactFrame>, now: Instant) {
        if self.job.as_mut().is_some_and(|job| job.try_take().is_some()) {
            self.job = None;
            self.lease = None;
        }
        // Keep the first observation time even when SCPI refreshes a held record.
        if frame.map(ContactFrame::key) != self.current.map(ContactFrame::key) {
            if !self.current.zip(frame).is_some_and(|(a, b)| a.session == b.session && a.record < b.record) {
                // Start at the currently held sweep after entry, reconnect or counter reset.
                self.resolved = frame.map(|f| f.record);
                self.lease = None;
            }
            self.current = frame;
        }
        if self.current.is_some_and(|f| now.saturating_duration_since(f.received) >= CONTACT_FRESH) {
            self.resolved = self.current.map(|f| f.record);
            self.lease = None;
        }
    }

    fn allow(&mut self, measured: ContactFrame, value: Option<&Value>, now: Instant) -> Option<Instant> {
        let frame = self.current?;
        if frame.session != measured.session || measured.record > frame.record
            || self.resolved.is_none_or(|id| measured.record <= id) { return None; }
        // New data can arrive while DSP processes the preceding aperture. Use the
        // newest resolved contact, bounded by the age of its original measurement.
        self.resolved = Some(measured.record);
        let deadline = measured.received.checked_add(CONTACT_FRESH)?;
        if now >= deadline || !matches!(value, Some(Value::Continuity { closed: Some(true), .. })) {
            self.lease = None;
            return None;
        }
        // A hard short resolves the threshold even below the numerical Ω display floor.
        if self.job.is_some()
            || self.last_pulse.is_some_and(|t| now.saturating_duration_since(t) < CHIRP_INTERVAL) {
            return None;
        }
        self.last_pulse = Some(now);
        Some(deadline)
    }

    fn play(&mut self, deadline: Instant, pool: &TaskPool) {
        let Ok((lease, playback)) = UnixStream::pair() else { return; };
        let Ok(task) = pool.submit(Class::Background, move || {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { return; };
            let Some(expires) = SystemTime::now().checked_add(remaining)
                .and_then(|v| v.duration_since(UNIX_EPOCH).ok()) else { return; };
            let Ok(app) = std::env::current_exe() else { return; };
            // Waiting/reaping happens off the UI thread. The helper finishes its own
            // finite pulse if the GUI dies; EOF on its socket cancels queued playback.
            let _ = Command::new(app.with_file_name("dsoctl"))
                .arg("--internal-continuity-pulse").arg(expires.as_millis().to_string())
                .stdin(Stdio::from(OwnedFd::from(playback))).stdout(Stdio::null())
                .status();
        }) else { return; };
        self.job = Some(task);
        self.lease = Some(lease);
    }
}

struct Observation {
    reading: Reading,
    breaks: usize,
    shortest: Option<f64>,
}
impl Observation {
    fn from_reading(mut reading: Reading) -> Self {
        let (mut count, mut shortest) = (0, None::<f64>);
        if let Value::Continuity { breaks, .. } = &mut reading.value {
            for b in std::mem::take(breaks).into_iter().filter(|b| b.complete) {
                count += 1;
                let span = b.end_seconds - b.start_seconds;
                shortest = Some(shortest.map_or(span, |old| old.min(span)));
            }
        }
        Self {
            reading,
            breaks: count,
            shortest,
        }
    }
}
pub(super) fn pane_function_name(mode: Option<Mode>) -> &'static str {
    mode.map_or("voltage", |m| MODES[mode_index(m)].1)
}

fn mode_index(mode: Mode) -> usize {
    MODES.iter().position(|entry| entry.0 == mode).expect("all component modes registered")
}

// Grid jobs only borrow captured samples. Stimulus ownership and continuity sound
// remain with the expanded workspace. At most one batch is pending for all panes.
type GridValues = [Option<Result<(String, String), &'static str>>; MODES.len()];

#[derive(Copy, Clone, Eq, PartialEq)]
struct GridInput {
    samples: usize,
    dt: u64,
    start: u64,
    scale: u64,
    offset: u64,
    raw: Option<(usize, u64, u64)>,
}

#[derive(Copy, Clone, Eq, PartialEq)]
struct GridRecord {
    session: Option<Instant>,
    hardware: u64,
    reference: u32,
    axes: [GridInput; 2],
    history: bool,
}

fn grid_record(
    frames: &record_history::Frames, session: Option<Instant>, reference: u32, history: bool,
) -> Result<GridRecord, &'static str> {
    let source = frames[0].as_deref().ok_or("Enable CH1 source")?;
    let dut = frames[1].as_deref().ok_or("Enable CH2 sense")?;
    if source.channel != Channel::Ch1 || dut.channel != Channel::Ch2 ||
        source.hardware_frames != dut.hardware_frames || source.sequence != dut.sequence {
        return Err("Waiting for simultaneous samples");
    }
    let input = |f: &Frame| {
        if f.clipped { return Err("Input clipped"); }
        if f.coupling != Coupling::DC { return Err("Use high-impedance DC coupling"); }
        let (s, dt, origin) = bus_record::timed(f).ok_or("Waiting for timed samples")?;
        Ok(GridInput {
            samples: s.len(), dt: dt.to_bits(), start: origin.to_bits(),
            scale: f.volts_per_div.to_bits(), offset: f.offset_volts.to_bits(),
            raw: f.phase_raw.as_ref().map(|r| (r.samples.len(), r.x_increment.to_bits(), r.x_origin.to_bits())),
        })
    };
    Ok(GridRecord {
        session, hardware: source.hardware_frames, reference,
        axes: [input(source)?, input(dut)?], history,
    })
}

struct GridBatch {
    record: GridRecord,
    requested: u8,
    received: Instant,
    results: GridValues,
}

impl GridBatch {
    fn measure(record: GridRecord, requested: u8, source: &Frame, dut: &Frame) -> Self {
        let results = std::array::from_fn(|index| (requested & (1 << index) != 0).then(|| {
            component_meter::measure(
                MODES[index].0, Some(source), Some(dut), f64::from(record.reference), CLOSED,
            ).map(|r| reading_detail(&r))
        }));
        Self { record, requested, received: source.received_at.min(dut.received_at), results }
    }

    fn readable(&self, current: GridRecord, running: bool, now: Instant) -> bool {
        self.record == current || (running && !current.history
            && self.record.hardware < current.hardware
            && GridRecord { hardware: current.hardware, ..self.record } == current
            && now.saturating_duration_since(self.received) < Duration::from_secs(1))
    }
}

#[derive(Default)]
struct GridMeters {
    task: Option<TaskHandle<GridBatch>>,
    last: Option<GridBatch>,
    bound_pane: Option<Channel>,
    lease_pane: Option<Channel>,
    driving: Option<(Channel, Preset, Option<Instant>)>,
    slide: Option<screen_sync::Slide>,
}

impl GridMeters {
    fn tick(&mut self, requested: u8, record: Option<GridRecord>, frames: &record_history::Frames, pool: &TaskPool) -> bool {
        let mut changed = false;
        if let Some(done) = self.task.as_mut().and_then(|task| task.try_take()) {
            self.task = None;
            self.last = done.ok();
            changed = true;
        }
        let Some(record) = record.filter(|_| requested != 0) else {
            return self.last.take().is_some() || changed;
        };
        if self.task.is_none() && !self.last.as_ref().is_some_and(|b|
            b.record == record && (b.requested & requested) == requested)
        {
            let (Some(source), Some(dut)) = (frames[0].clone(), frames[1].clone()) else { return changed; };
            self.task = pool.submit(Class::Background, move || {
                GridBatch::measure(record, requested, &source, &dut)
            }).ok();
        }
        changed
    }
}

pub struct Panel {
    grid: GridMeters,
    pub open: bool,
    pub mode: Mode,
    pub voltage_input: Option<Channel>,
    pub reference_ohms: u32,
    pub reading: Option<Reading>,
    pub status: String,
    pub drive_status: String,
    pub breaks: usize,
    pub shortest: Option<f64>,
    shortest_sample: bool,
    pub observed: f64,
    pub curve: Vec<(f64, f64, f64)>,
    client: Option<ClientRef>,
    tone: usize,
    completed: bool,
    last_counted: Option<u64>,
    capture_key: Option<(Option<Instant>, u64, usize)>,
    epoch: u64,
    job: Option<(u64, Option<ContactFrame>, TaskHandle<Result<Observation, &'static str>>)>,
    chirp: ContinuityChirp,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            grid: GridMeters::default(),
            open: false,
            mode: Mode::Continuity,
            voltage_input: None,
            reference_ohms: DEFAULT_REFERENCE,
            reading: None,
            status: String::new(),
            drive_status: "Passive".into(),
            breaks: 0,
            shortest: None,
            shortest_sample: false,
            observed: 0.,
            curve: Vec::new(),
            client: None,
            tone: 0,
            completed: false,
            last_counted: None,
            capture_key: None,
            epoch: 0,
            job: None,
            chirp: ContinuityChirp::default(),
        }
    }
}
impl Panel {
    pub fn stop(&mut self) {
        if let Some(c) = &self.client {
            c.lock().unwrap().stop = true;
        }
    }
    pub fn reset(&mut self) {
        self.chirp.track(None, Instant::now());
        self.epoch = self.epoch.wrapping_add(1);
        self.reading = None;
        self.capture_key = None;
        self.status.clear();
        self.breaks = 0;
        self.shortest = None;
        self.shortest_sample = false;
        self.observed = 0.;
        self.curve.clear();
        self.tone = 0;
        self.completed = false;
        self.last_counted = None;
    }
    pub fn select(&mut self, m: Mode) -> Result<(), String> {
        if self.mode == m && self.voltage_input.is_none() {
            return Ok(());
        }
        if self.client.is_some() {
            return Err("Stop the current test first".into());
        }
        self.mode = m;
        self.voltage_input = None;
        self.drive_status = "Passive".into();
        self.reset();
        Ok(())
    }
    pub fn select_reference(&mut self, ohms: u32) -> Result<(), String> {
        if !REFERENCES.iter().any(|r| r.0 == ohms) {
            return Err("Match the adapter to 1000, 10000 or 100000 Ω total".into());
        }
        if ohms == self.reference_ohms { return Ok(()); }
        if self.armed() { return Err("Stop the current test before changing reference".into()); }
        self.reference_ohms = ohms;
        self.drive_status = "Passive".into();
        self.reset();
        if let Some((_,_,job)) = self.job.take() { job.cancel(); }
        Ok(())
    }
    fn mode_name(&self) -> &'static str {
        if self.voltage_input.is_some() { "voltage" } else {
            MODES.iter().find(|m| m.0 == self.mode).expect("all component modes").1
        }
    }
    pub fn select_voltage(&mut self, channel: Channel) -> Result<(), String> {
        if self.voltage_input == Some(channel) { return Ok(()); }
        if self.armed() { return Err("Stop the current test first".into()); }
        if self.voltage_input.is_none() {
            self.reset();
            if let Some((_, _, task)) = self.job.take() { task.cancel(); }
            self.chirp.lease = None;
            if let Some(task) = self.chirp.job.take() { task.cancel(); }
        }
        self.voltage_input = Some(channel);
        self.drive_status = "Passive".into();
        Ok(())
    }
    pub fn armed(&self) -> bool { self.client.is_some() }

    fn confirmed_active(&self) -> bool {
        self.client.as_ref().is_some_and(|client| {
            let c = client.lock().unwrap();
            !c.stop && !c.done && c.msg == "Active"
        })
    }
    fn apply(&mut self, obs: Observation) {
        let r = obs.reading;
        match &r.value {
            Value::Continuity {
                observed_seconds, ..
            } => {
                if self.last_counted.is_none_or(|id| r.record > id) {
                    self.last_counted = Some(r.record);
                    self.breaks += obs.breaks;
                    self.observed += observed_seconds;
                    if let Some(span) = obs.shortest {
                        if self.shortest.is_none_or(|old| span < old) {
                            self.shortest = Some(span);
                            self.shortest_sample = span == 0.;
                        }
                    }
                }
            }
            Value::Impedance {
                hz,
                real_ohms,
                imag_ohms,
                ..
            } => {
                if let Some(c) = &self.client {
                    let mut c = c.lock().unwrap();
                    if (*hz / f64::from(TONES[self.tone]) - 1.).abs() >= 0.05
                        || c.msg != "Active"
                        || c.stop
                    {
                        return;
                    }
                    if self.tone + 1 < TONES.len() {
                        self.tone += 1;
                        c.drive = Drive::Tone(TONES[self.tone]);
                    } else {
                        c.stop = true;
                        self.completed = true;
                    }
                }
                let p = (*hz, *real_ohms, *imag_ohms);
                if let Some(old) = self
                    .curve
                    .iter_mut()
                    .find(|old| (old.0 / hz - 1.).abs() < 0.03)
                {
                    *old = p;
                } else {
                    if self.curve.len() == 32 {
                        self.curve.remove(0);
                    }
                    self.curve.push(p);
                }
                self.curve.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            _ => {}
        }
        self.reading = Some(r);
        self.status.clear();
    }
    fn refresh_client(&mut self, frames: &record_history::Frames) -> bool {
        let mut changed = false;
        if let Some(c) = &self.client {
            let mut v = c.lock().unwrap();
            v.heartbeat = Instant::now();
            if !(self.open || self.grid.driving.is_some()) || eligible(frames, false).is_err() {
                v.stop = true;
            }
            let done = v.done;
            let msg = if done && self.completed && v.msg.starts_with("Stopped") {
                "Sweep complete · output off"
            } else if !done && v.stop {
                "Stopping"
            } else {
                &v.msg
            };
            if self.drive_status != msg {
                if msg == "Active" {
                    self.capture_key = None;
                }
                self.drive_status = msg.into();
                changed = true;
            }
            drop(v);
            if done {
                self.client = None;
                self.grid.lease_pane = None;
                self.grid.driving = None;
                changed = true;
            }
        }
        changed
    }
    pub fn tick(
        &mut self,
        frames: record_history::Frames,
        session: Option<Instant>,
        local_live: bool,
        pool: &TaskPool,
    ) -> bool {
        if self.voltage_input.is_some() { return false; }
        let live = (local_live && (self.open || self.grid.driving.is_some()) && self.mode == Mode::Continuity)
            .then(|| ContactFrame::live(&frames, session)).flatten();
        self.chirp.track(live, Instant::now());
        let mut changed = self.refresh_client(&frames);
        if let Some((epoch, measured, task)) = &mut self.job {
            if let Some(done) = task.try_take() {
                let valid = *epoch == self.epoch && (self.open || self.grid.driving.is_some());
                let measured = *measured;
                self.job = None;
                if valid {
                    if let Some(measured) = measured {
                        let value = done.as_ref().ok().and_then(|result| result.as_ref().ok())
                            .map(|obs| &obs.reading.value);
                        if let Some(deadline) = self.chirp.allow(measured, value, Instant::now()) {
                            self.chirp.play(deadline, pool);
                        }
                    }
                    match done {
                        Ok(Ok(r)) => self.apply(r),
                        Ok(Err(e)) => {
                            self.reading = None;
                            self.status = e.into();
                        }
                        Err(e) => {
                            self.reading = None;
                            self.status = e.to_string();
                        }
                    }
                    changed = true;
                }
            }
        }
        if !(self.open || self.grid.driving.is_some()) || self.completed || self.job.is_some() {
            return changed;
        }
        let (Some(a), Some(b)) = (frames[0].as_ref(), frames[1].as_ref()) else {
            if self.status != "Enable CH1 at AFG OUT and CH2 on the red lead" {
                self.reading = None;
                self.status = "Enable CH1 at AFG OUT and CH2 on the red lead".into();
                return true;
            }
            return changed;
        };
        if self.capture_key.is_some_and(|p| p.0 != session) {
            self.reset();
        }
        let a = a.clone();
        let b = b.clone();
        let key = (
            session,
            a.hardware_frames,
            usize::from(a.phase_raw.is_some()) + 2 * usize::from(b.phase_raw.is_some()),
        );
        if a.hardware_frames != b.hardware_frames
            || a.sequence != b.sequence
            || self.capture_key == Some(key)
        {
            return changed;
        }
        // The same hardware aperture may be transferred again with extra RAW data.
        // A successful aperture must only contribute once to aggregate break counts.
        if self
            .reading
            .as_ref()
            .is_some_and(|r| r.record == a.hardware_frames)
        {
            return changed;
        }
        self.capture_key = Some(key);
        match pool.submit(Class::Background, self.measurement_job(a, b)) {
            Ok(task) => self.job = Some((self.epoch, self.chirp.current, task)),
            Err(e) => {
                self.status = e.to_string();
                return true;
            }
        }
        changed
    }
    fn measurement_job(&self, source: Arc<Frame>, dut: Arc<Frame>)
        -> impl FnOnce() -> Result<Observation, &'static str> + Send + 'static
    {
        let mode = self.mode;
        let reference = f64::from(self.reference_ohms);
        move || component_meter::measure(mode, Some(&source), Some(&dut), reference, CLOSED)
            .map(Observation::from_reading)
    }
    pub fn detail(&self) -> (String, String) {
        let Some(r) = &self.reading else {
            if self.mode == Mode::Impedance {
                if let Some(&(hz, re, im)) = self.curve.last() {
                    return (
                        format!(
                            "{:.2} Ω   ∠ {:.1}°",
                            re.hypot(im),
                            im.atan2(re).to_degrees()
                        ),
                        format!(
                            "Stored {:.1} Hz   ·   R {:.2} Ω   ·   X {:+.2} Ω",
                            hz, re, im
                        ),
                    );
                }
            }
            return ("—".into(), self.status.clone());
        };
        reading_detail(r)
    }
}

fn reading_detail(r: &Reading) -> (String, String) {
        let ohm = |v: f64| quantity(v, 4, "Ω", &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]);
        match &r.value {
            Value::Open => (
                "Open circuit".into(),
                "Current below measurement resolution".into(),
            ),
            Value::Short => (
                "Short circuit".into(),
                "DUT voltage below measurement resolution".into(),
            ),
            Value::Resistance { ohms } => (
                ohm(*ohms),
                "Measured from voltage and series current".into(),
            ),
            Value::Diode {
                forward_volts,
                current_amps,
            } => (
                volts(*forward_volts, 4),
                format!(
                    "Forward drop at {}",
                    quantity(*current_amps, 4, "A", &[(1., ""), (1e-3, "m"), (1e-6, "µ")])
                ),
            ),
            Value::Capacitance {
                farads,
                tau_seconds,
            } => (
                quantity(
                    *farads,
                    4,
                    "F",
                    &[
                        (1., ""),
                        (1e-3, "m"),
                        (1e-6, "µ"),
                        (1e-9, "n"),
                        (1e-12, "p"),
                    ],
                ),
                format!("RC time constant {}", seconds(*tau_seconds)),
            ),
            Value::Continuity { ohms, closed, .. } => (
                match closed {
                    Some(true) => "Closed",
                    Some(false) => "Open",
                    None => "Indeterminate",
                }
                .into(),
                format!(
                    "{}   ·   continuity threshold 50 Ω",
                    ohms.map_or("— Ω".into(), ohm)
                ),
            ),
            Value::Impedance {
                hz,
                real_ohms,
                imag_ohms,
                magnitude_ohms,
                phase_degrees,
            } => (
                format!("{}   ∠ {:.1}°", ohm(*magnitude_ohms), phase_degrees),
                format!(
                    "{:.3} Hz   ·   R {}   ·   X {}",
                    hz,
                    ohm(*real_ohms),
                    ohm(*imag_ohms)
                ),
            ),
        }
}
fn seconds(v: f64) -> String {
    quantity(
        v,
        4,
        "s",
        &[(1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n")],
    )
}
struct VoltageReading {
    display: String,
    note: &'static str,
    volts: Option<f64>,
    record: Option<u64>,
    held: bool,
}

fn voltage_reading(frame: Option<&Frame>, enabled: Option<bool>) -> VoltageReading {
    let frame = frame.filter(|_| enabled != Some(false));
    let (display, note) = dc_readout(frame);
    // dc_readout owns all coupling, clipping and finite-value checks.
    let confirmed = frame.filter(|_| display != "—");
    VoltageReading {
        display, note: if enabled == Some(false) { "Input off" } else { note },
        volts: confirmed.map(|f| f.dc_volts),
        record: confirmed.map(|f| f.hardware_frames),
        held: confirmed.is_some_and(|f| !f.running),
    }
}

impl Instrument {
    fn grid_functions(&self) -> u8 {
        let meter = Preset::Wave(RenderMode::Multimeter);
        let slide = self.fixture.grid.slide.filter(|s| self.focus && s.position != 0);
        if slide.is_none() && !self.channel_modes.contains(&RenderMode::Multimeter) { return 0; }
        let enabled = self.display_mask().unwrap_or_else(|| std::array::from_fn(|i| {
            self.snapshot.as_ref().is_some_and(|s| s.frames[i].is_some())
        }));
        let enabled_mask = enabled.iter().enumerate().fold(0u8, |m, (i, &on)| m | (u8::from(on) << i));
        let mut modes = 0;
        for ch in Channel::ALL {
            let Some(mode) = self.meter_functions[ch.index()].filter(|_| enabled[ch.index()]) else { continue; };
            let group = self.group_mask(ch) & enabled_mask;
            let primary = CHANNELS[self.pane_primary(group)];
            let preview = slide.is_some_and(|s| {
                let Some(&from) = CHANNELS.get(usize::from(s.channel)) else { return false; };
                group & (1 << from.index()) != 0 &&
                    self.preset(from).step(if s.position < 0 { 1 } else { -1 }) == meter
            });
            if self.preset(primary) == meter || preview { modes |= 1 << mode_index(mode); }
        }
        modes
    }

    pub(super) fn grid_meter_inputs_needed(&self) -> bool { self.grid_functions() != 0 }

    pub(super) fn pane_meter_readout(&self, ch: Channel, func: Option<Mode>) -> (String, String) {
        let frames = self.display_frames();
        let Some(mode) = func else {
            let reading = voltage_reading(frames[ch.index()].as_deref(), self.display_mask().map(|m| m[ch.index()]));
            let detail = if self.history_record().is_some() { format!("{} · History", reading.note) }
                else if reading.held { format!("{} · Held", reading.note) } else { reading.note.into() };
            return (reading.display, detail);
        };
        let inputs = if mode == Mode::Continuity && !(self.driving_meter_pane() == Some(ch)
            && self.fixture.confirmed_active() && self.capture.as_ref().is_some_and(Capture::is_on_scope)) {
            "CH1 source · CH2 sense · silent"
        } else { "CH1 source · CH2 sense" };
        let unavailable = |why: &str| ("—".into(), format!("{inputs} · {why}"));
        let session = self.capture.as_ref().and_then(Capture::session_started);
        let current = match grid_record(&frames, session, self.fixture.reference_ohms, self.history_record().is_some()) {
            Ok(record) => record,
            Err(why) => return unavailable(why),
        };
        let running = frames[..2].iter().all(|f| f.as_ref().is_some_and(|f| f.running));
        let Some(batch) = self.fixture.grid.last.as_ref().filter(|b| b.readable(current, running, Instant::now()))
            else { return unavailable("Measuring"); };
        match &batch.results[mode_index(mode)] {
            Some(Ok((value, detail))) => {
                let label = if current.history { "History" } else if running { "Record" } else { "Held" };
                (value.clone(), format!("{inputs} · {label} {} · {detail}", batch.record.hardware))
            }
            Some(Err(why)) => unavailable(why),
            None => unavailable("Measuring"),
        }
    }

    pub(super) fn select_pane_meter(&mut self, ch: Channel, func: Option<Mode>) -> Result<(), String> {
        if self.driving_meter_pane() == Some(ch) && self.meter_functions[ch.index()] != func {
            self.fixture.stop();
        }
        if self.fixture.open && self.fixture.grid.bound_pane == Some(ch) {
            self.select_workspace_function(ch, func)?;
        }
        self.dirty |= self.meter_functions[ch.index()] != func;
        self.meter_functions[ch.index()] = func;
        if self.driving_meter_pane() != Some(ch) || !self.meter_band_visible(ch) {
            self.set_channel_render_mode(ch, RenderMode::Multimeter);
        }
        Ok(())
    }

    pub(super) fn driving_meter_pane(&self) -> Option<Channel> {
        self.fixture.grid.driving.map(|(ch, _, _)| ch)
    }

    fn meter_band_visible(&self, ch: Channel) -> bool {
        let Some(enabled) = self.display_mask() else { return false; };
        if !enabled[ch.index()] { return false; }
        let mask = enabled.iter().enumerate().fold(0u8, |m, (i, &on)| m | (u8::from(on) << i));
        let primary = self.pane_primary(self.group_mask(ch) & mask);
        self.preset(CHANNELS[primary]) == Preset::Wave(RenderMode::Multimeter)
    }

    fn show_armed_meter_in_pane(&mut self) -> Result<(), String> {
        let ch = self.fixture.grid.bound_pane.ok_or("Expand a multimeter pane first")?;
        if !self.fixture.open || !self.fixture.confirmed_active() || self.fixture.grid.lease_pane != Some(ch) {
            return Err("Arm this pane and wait for confirmed active output".into());
        }
        if !self.meter_band_visible(ch) || self.history_record().is_some() ||
            self.meter_functions[ch.index()] != Some(self.fixture.mode) {
            return Err("The owning live multimeter pane must be visible".into());
        }
        eligible(&self.channel_frames(), false)?;
        // Every ordinary close still calls stop. Only this explicit handoff carries
        // the same client (and thus the original authority token) through set_focus.
        let client = self.fixture.client.take();
        self.set_focus(true);
        self.fixture.client = client;
        self.fixture.open = false;
        self.fixture.grid.driving = Some((ch, self.preset(ch),
            self.capture.as_ref().and_then(Capture::session_started)));
        self.dirty = true;
        Ok(())
    }

    fn check_grid_drive(&mut self, route_available: bool) {
        let Some((ch, preset, session)) = self.fixture.grid.driving else { return; };
        if !route_available || session != self.capture.as_ref().and_then(Capture::session_started)
            || !self.focus || self.history_record().is_some() ||
            self.audio.open || self.raw.source.is_some() || self.replay.open || self.network.open ||
            self.fra.open || self.generator_open || self.trigger_menu || !self.meter_band_visible(ch) ||
            self.preset(ch) != preset || self.meter_functions[ch.index()] != Some(self.fixture.mode) {
            self.fixture.stop();
        }
    }

    pub(super) fn expand_pane_meter(&mut self, ch: Channel) -> Result<(), String> {
        if self.fixture.armed() && self.fixture.grid.lease_pane != Some(ch) {
            return Err("Stop the active fixture before expanding another pane".into());
        }
        if !self.fixture.armed() {
            match self.meter_functions[ch.index()] {
                Some(mode) => self.fixture.select(mode)?,
                None => self.fixture.select_voltage(ch)?,
            }
        }
        self.fixture.grid.bound_pane = Some(ch);
        self.fixture.grid.driving = None;
        self.show_meter_workspace();
        Ok(())
    }

    fn select_workspace_function(&mut self, input: Channel, mode: Option<Mode>) -> Result<(), String> {
        match mode {
            Some(mode) => self.fixture.select(mode)?,
            None => self.fixture.select_voltage(input)?,
        }
        if let Some(ch) = self.fixture.grid.bound_pane.filter(|_| self.fixture.open) {
            self.meter_functions[ch.index()] = mode;
        }
        self.dirty = true;
        Ok(())
    }

    fn meter_voltage(&self, ch: Channel) -> VoltageReading {
        let enabled = self.snapshot.as_ref().and_then(|s| s.channel_enabled).map(|mask| mask[ch.index()]);
        let frames = self.channel_frames();
        voltage_reading(frames[ch.index()].as_deref(), enabled)
    }
    fn show_meter_workspace(&mut self) {
        self.audio.visibility(false);
        if self.raw.source.is_some() { self.close_raw(); }
        self.set_focus(false);
        // set_trigger_menu closes an open fixture, including its active stimulus.
        if !self.fixture.open { self.set_trigger_menu(false); }
        self.fixture.open = true;
        self.dirty = true;
    }
    pub(super) fn open_voltage_meter(&mut self, ch: Channel) {
        if self.fixture.select_voltage(ch).is_ok() {
            self.fixture.grid.bound_pane = None;
            self.show_meter_workspace();
        }
    }
    pub fn set_fixture_menu(&mut self, open: bool) {
        if open {
            if let Some(owner) = self.driving_meter_pane() {
                let _ = self.expand_pane_meter(owner);
                return;
            }
            // Legacy scripts enter the component workspace through fixture_menu.
            // Preserve a configured component mode; fresh passive entries use continuity.
            if !self.fixture.open { self.fixture.grid.bound_pane = None; }
            if self.fixture.voltage_input.is_some() {
                let _ = self.select_workspace_function(self.selected_channel(), Some(Mode::Continuity));
            }
            self.show_meter_workspace();
        } else if self.fixture.open || self.driving_meter_pane().is_some() {
            self.fixture.grid.bound_pane = None;
            self.fixture.stop();
            self.fixture.open = false;
            self.set_focus(true);
            self.dirty = true;
        }
    }
    pub fn start_fixture(&mut self) -> Result<(), String> {
        if self.fixture.voltage_input.is_some() {
            return Err("DC voltage is passive. Select a component test to arm its stimulus.".into());
        }
        if !self.fixture.open {
            return Err("Open the component meter before arming".into());
        }
        if self.fixture.armed() {
            return Err("Test already in progress".into());
        }
        let capture = self.capture.as_ref().ok_or("Waiting for scope")?;
        let route = capture
            .fixture_route()
            .ok_or("Passive viewer · Arm on the scope or connect an SSH control socket")?;
        eligible(&self.channel_frames(), true)?;
        self.fixture.reset();
        self.fixture.drive_status = "Requesting fixture".into();
        self.fixture.client = Some(start_client(
            route,
            capture.fixture_authority.clone(),
            stimulus(self.fixture.mode),
        )?);
        self.fixture.grid.lease_pane = self.fixture.grid.bound_pane;
        self.dirty = true;
        Ok(())
    }
    pub fn fixture_rpc(
        &self,
        token: u64,
        op: &str,
        drive: Drive,
        pin: &str,
    ) -> Result<String, String> {
        let capture = self.capture.as_ref().ok_or("Scope unavailable")?;
        let Some(Route::Local(addr, serial)) = capture.fixture_route() else {
            return Err("Only the on-scope acquisition process can own the fixture".into());
        };
        if !pin.is_empty() && pin != serial {
            return Err("Connected scope serial changed".into());
        }
        if op == "arm" {
            eligible(&self.channel_frames(), true)?;
        }
        if op == "hold" && eligible(&self.channel_frames(), false).is_err() {
            capture
                .fixture_authority
                .request(addr, &serial, token, "stop", drive)?;
            return Err("Fixture inputs changed; stopping output".into());
        }
        capture
            .fixture_authority
            .request(addr, &serial, token, op, drive)
    }
}
impl App {
    pub(super) fn tick_grid_meters(&mut self, cx: &mut Cx) {
        let slide = self.panel.widget(cx, ids!(plot)).borrow::<plot::DsoPlot>().and_then(|p| p.screen_swipe());
        let state = cx.get_global::<Instrument>();
        state.fixture.grid.slide = slide;
        let requested = state.grid_functions();
        if requested == 0 && state.fixture.grid.task.is_none() && state.fixture.grid.last.is_none() { return; }
        let pool = cx.task_pool();
        let state = cx.get_global::<Instrument>();
        let frames = state.display_frames();
        let session = state.capture.as_ref().and_then(Capture::session_started);
        let record = grid_record(&frames, session, state.fixture.reference_ohms, state.history_record().is_some()).ok();
        state.dirty |= state.fixture.grid.tick(requested, record, &frames, &pool);
    }

    pub fn tick_fixture(&mut self, cx: &mut Cx) {
        if cx.get_global::<Instrument>().fixture.voltage_input.is_some() { return; }
        let pool = cx.task_pool();
        let state = cx.get_global::<Instrument>();
        if !state.fixture.open && !state.fixture.armed() && state.fixture.job.is_none()
            && state.fixture.chirp.job.is_none() && state.fixture.chirp.current.is_none() {
            return;
        }
        if state.driving_meter_pane().is_some() {
            let connected = state.capture.as_ref().and_then(Capture::fixture_route).is_some();
            state.check_grid_drive(connected);
        }
        let frames = state.channel_frames();
        let session = state.capture.as_ref().and_then(Capture::session_started);
        let local_live = (state.fixture.open || (state.driving_meter_pane().is_some() && state.fixture.confirmed_active()))
            && state.fixture.mode == Mode::Continuity
            && state.history_record().is_none()
            && state.snapshot.as_ref().and_then(|s| s.trigger).is_some_and(|t| t.status != TriggerStatus::Stopped)
            && state.capture.as_ref().is_some_and(Capture::is_on_scope);
        state.dirty |= state.fixture.tick(frames, session, local_live, &pool);
    }
    pub fn show_fixture(&self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        let voltage = s.fixture.voltage_input;
        let mode = s.fixture.mode;
        let active = s.fixture.armed();
        let reference = s.fixture.reference_ohms;
        let dc = voltage.map(|ch| (ch, s.meter_voltage(ch)));
        let bound = s.fixture.grid.bound_pane;
        let can_transfer = voltage.is_none() && active && bound.is_some() && s.fixture.grid.lease_pane == bound;
        let confirmed = can_transfer && s.fixture.confirmed_active()
            && bound.is_some_and(|ch| s.meter_band_visible(ch) && s.meter_functions[ch.index()] == Some(mode))
            && s.history_record().is_none();
        self.panel.widget(cx, ids!(fixture_run_in_pane)).set_visible(cx, can_transfer);
        self.panel.button(cx, ids!(fixture_run_in_pane)).set_enabled(cx, confirmed);
        self.panel.widget(cx, ids!(fixture_channels)).set_visible(cx, voltage.is_some());
        self.panel.widget(cx, ids!(fixture_ranges)).set_visible(cx, voltage.is_none());
        self.panel.widget(cx, ids!(fixture_stimulus)).set_visible(cx, voltage.is_none());
        self.panel.widget(cx, ids!(fixture_sense)).set_visible(cx, voltage.is_none());
        highlight_button(cx, &self.panel, ids!(fixture_dc), voltage.is_some());
        self.panel.button(cx, ids!(fixture_dc)).set_enabled(cx, !active);
        for (n, key) in MODE_KEYS.iter().enumerate() {
            highlight_button(cx, &self.panel, key, voltage.is_none() && mode == MODES[n].0);
            self.panel.button(cx, key).set_enabled(cx, !active);
        }
        if let Some((ch, dc)) = dc {
            for (key, input) in VOLTAGE_KEYS.iter().zip(Channel::ALL) {
                highlight_button(cx, &self.panel, key, input == ch);
            }
            let detail = if dc.held { format!("{} · Held", dc.note) } else { dc.note.into() };
            let wiring = if ch == Channel::Ch2 {
                "Two-lead adapter · open TEST. Red to test point, black to ground.".into()
            } else {
                format!("CH{} tip to test point, ground clip to common. Adapter uses CH2 with TEST open.", ch.number())
            };
            for (id,text) in [
                (ids!(fixture_state), format!("CH{} · DC voltage · Passive", ch.number())),
                (ids!(fixture_result), dc.display), (ids!(fixture_detail), detail),
                (ids!(fixture_wiring), wiring),
            ] { self.panel.widget(cx, id).set_text(cx, &text); }
            for (id, show) in [
                (ids!(fixture_result), true), (ids!(fixture_detail), true), (ids!(fixture_wiring), true),
                (ids!(fixture_wiring_done), false), (ids!(fixture_completed), false),
                (ids!(fixture_breaks), false), (ids!(fixture_progress), false),
                (ids!(fixture_curve), false), (ids!(fixture_curve_head), false),
                (ids!(fixture_plan), false), (ids!(fixture_connection), false),
            ] { self.panel.widget(cx, id).set_visible(cx, show); }
            for key in [ids!(fixture_arm), ids!(fixture_stop), ids!(fixture_clear)] {
                self.panel.button(cx, key).set_enabled(cx, false);
            }
            return;
        }
        for (ohms, key) in REFERENCES {
            highlight_button(cx, &self.panel, key, reference == ohms);
            self.panel.button(cx, key).set_enabled(cx, !active);
        }
        let s = cx.get_global::<Instrument>();
        let f = &s.fixture;
        let available = s
            .capture
            .as_ref()
            .and_then(Capture::fixture_route)
            .is_some();
        let (value, mut detail) = f.detail();
        if mode == Mode::Continuity && s.capture.as_ref().is_some_and(Capture::is_on_scope) {
            if !detail.is_empty() { detail.push_str("   ·   "); }
            detail.push_str("Chirp on live closure");
        }
        let status = format!("{} · {}", MODES.iter().find(|m| m.0 == mode).unwrap().2,
            if f.drive_status == "Passive" { "Stimulus disarmed" } else { &f.drive_status });
        let observed = format!(
            "{} observed breaks   ·   shortest {}   ·   {} sampled",
            f.breaks,
            f.shortest.map_or_else(
                || "—".into(),
                |t| if f.shortest_sample {
                    "1 open sample · duration unresolved".into()
                } else {
                    seconds(t)
                }
            ),
            seconds(f.observed)
        );
        let pts: Vec<String> = f
            .curve
            .iter()
            .map(|(hz, re, im)| format!("{hz:>8.1} Hz    {re:>8.2} Ω    {im:>+8.2} Ω"))
            .collect();
        let completed = f.completed && !active && mode == Mode::Impedance;
        let mut frequency = String::from("Hz ");
        let mut resistance = String::from("R Ω");
        let mut reactance = String::from("X Ω");
        if completed {
            for &(hz, re, im) in f
                .curve
                .iter()
                .filter(|p| {
                    TONES
                        .iter()
                        .any(|t| (p.0 / f64::from(*t) - 1.).abs() < 0.05)
                })
                .take(TONES.len())
            {
                use std::fmt::Write as _;
                let _ = write!(frequency, " {hz:>8.0}");
                let _ = write!(resistance, " {re:>8.2}");
                let _ = write!(reactance, " {im:>8.2}");
            }
        }
        let progress = if active && mode == Mode::Impedance {
            format!(
                "Measuring {} Hz   ·   step {} / 5",
                TONES[f.tone],
                f.tone + 1
            )
        } else {
            String::new()
        };
        let kilo = f.reference_ohms / 1_000;
        let limit = match f.reference_ohms {
            1_000 => "1 mA", 10_000 => "100 µA", _ => "10 µA",
        };
        let resistor = if kilo == 1 { "1 kΩ".into() } else { format!("1 kΩ + {} kΩ", kilo - 1) };
        let wiring = format!("AFG OUT → {resistor} → TEST closed → red");
        let drive = match mode {
            Mode::Capacitance => format!("Arm for 0–1 V square, 100 Hz · up to {limit}. Capture a full RC edge."),
            Mode::Impedance => format!("Arm for 0–1 V sine, 100 Hz–10 kHz · up to {limit}. Show ≥3 cycles at 100 Hz."),
            Mode::Resistance => {
                let guidance = if f.reference_ohms == 1_000 {
                    "Suggested DUT range 100 Ω–10 kΩ."
                } else {
                    "Reads DUT in parallel with CH2."
                };
                format!("Best near {kilo} kΩ. {guidance}\nArm for 1 V DC · up to {limit} through {kilo} kΩ.")
            }
            _ => format!("Arm for 1 V DC · {kilo} kΩ reference · up to {limit}."),
        };
        for (id, text) in [
            (ids!(fixture_final), format!("Last point   {value}")),
            (ids!(fixture_end_hz), frequency),
            (ids!(fixture_end_r), resistance),
            (ids!(fixture_end_x), reactance),
            (ids!(fixture_result), value),
            (ids!(fixture_detail), detail),
            (ids!(fixture_state), status),
            (ids!(fixture_breaks), observed),
            (ids!(fixture_plan), drive),
            (ids!(fixture_wiring), wiring.clone()),
            (ids!(fixture_wiring_done), wiring),
            (ids!(fixture_progress), progress),
            (ids!(fixture_curve), pts.join("\n")),
            (
                ids!(fixture_connection),
                if available {
                    String::new()
                } else {
                    "Passive viewer · Arm on scope or supply --control-socket over SSH.".into()
                },
            ),
        ] {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
        for (id, show) in [
            (ids!(fixture_plan), true),
            (ids!(fixture_wiring), !completed),
            (ids!(fixture_wiring_done), completed),
            (ids!(fixture_result), !completed),
            (ids!(fixture_detail), !completed),
            (ids!(fixture_completed), completed),
            (ids!(fixture_breaks), mode == Mode::Continuity),
            (ids!(fixture_progress), active && mode == Mode::Impedance),
            (
                ids!(fixture_curve),
                !completed && !pts.is_empty() && mode == Mode::Impedance,
            ),
            (
                ids!(fixture_curve_head),
                !completed && !pts.is_empty() && mode == Mode::Impedance,
            ),
            (ids!(fixture_connection), !available),
        ] {
            self.panel.widget(cx, id).set_visible(cx, show);
        }
        self.panel
            .button(cx, ids!(fixture_arm))
            .set_enabled(cx, available && !active);
        self.panel
            .button(cx, ids!(fixture_stop))
            .set_enabled(cx, active);
        self.panel
            .button(cx, ids!(fixture_clear))
            .set_enabled(cx, !active);
    }
    pub fn handle_fixture(&mut self, cx: &mut Cx, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        let from_channel = clicked(cx, ids!(fixture_meter_open));
        if from_channel || clicked(cx, ids!(fixture_open)) || clicked(cx, ids!(meter_workspace_open)) {
            let s = cx.get_global::<Instrument>();
            let ch = if from_channel && self.has_channel_tabs { self.settings_channel.unwrap_or_else(||s.selected_channel()) } else { s.selected_channel() };
            if s.preset(ch) == Preset::Wave(RenderMode::Multimeter) {
                let _ = s.expand_pane_meter(ch);
            } else {
                s.open_voltage_meter(ch);
            }
            return;
        }
        if clicked(cx, ids!(fixture_run_in_pane)) {
            let s = cx.get_global::<Instrument>();
            if let Err(e) = s.show_armed_meter_in_pane() { s.fixture.status = e; s.dirty = true; }
            return;
        }
        if clicked(cx, ids!(fixture_back)) {
            cx.get_global::<Instrument>().set_fixture_menu(false);
            return;
        }
        let s = cx.get_global::<Instrument>();
        if !s.fixture.open {
            return;
        }
        if clicked(cx, ids!(fixture_dc)) {
            let s = cx.get_global::<Instrument>();
            let ch = s.fixture.grid.bound_pane.or(s.fixture.voltage_input).unwrap_or_else(||s.selected_channel());
            let _ = s.select_workspace_function(ch, None);
            return;
        }
        if cx.get_global::<Instrument>().fixture.voltage_input.is_some() {
            for (key,ch) in VOLTAGE_KEYS.iter().zip(Channel::ALL) {
                if clicked(cx,key) {
                    let _ = cx.get_global::<Instrument>().select_workspace_function(ch, None);
                    return;
                }
            }
        }
        for (n, key) in MODE_KEYS.iter().enumerate() {
            if clicked(cx, key) {
                let s = cx.get_global::<Instrument>();
                let _ = s.select_workspace_function(s.selected_channel(), Some(MODES[n].0));
                return;
            }
        }
        if cx.get_global::<Instrument>().fixture.voltage_input.is_some() { return; }
        for (ohms, key) in REFERENCES {
            if clicked(cx, key) {
                let s = cx.get_global::<Instrument>();
                if let Err(e) = s.fixture.select_reference(ohms) { s.fixture.status = e; }
                s.dirty = true;
                return;
            }
        }
        if clicked(cx, ids!(fixture_arm)) {
            let s = cx.get_global::<Instrument>();
            if let Err(err) = s.start_fixture() {
                s.fixture.drive_status = err;
            }
            s.dirty = true;
        }
        if clicked(cx, ids!(fixture_stop)) {
            cx.get_global::<Instrument>().fixture.stop();
        }
        if clicked(cx, ids!(fixture_clear)) {
            let s = cx.get_global::<Instrument>();
            if !s.fixture.armed() {
                s.fixture.reset();
                s.dirty = true;
            }
        }
    }
}
fn channel_arg(arg: ScriptValue) -> Option<Channel> {
    let n = arg.as_number()?;
    Channel::ALL.into_iter().find(|ch| f64::from(ch.number()) == n)
}
pub fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(module, id_lut!(pane_meter), script_args!(channel=NIL, function=NIL), |vm, args| {
        let Some(ch) = channel_arg(vm.value(args, id!(channel))) else {
            return script_err_invalid_args!(vm.trap(), "Expected a channel number from 1 to 4");
        };
        let arg = vm.value(args, id!(function));
        if arg.is_nil() {
            let name = vm.with_cx(|cx| cx.get_global_ref::<Instrument>()
                .map(|s| pane_function_name(s.meter_functions[ch.index()])));
            return name.map_or(NIL, |n| vm.new_string(n));
        }
        let name = vm.cast_to_string(arg);
        let mode = match name.as_str() {
            "dc" | "voltage" => None,
            name => {
                let Some(&(mode, _, _)) = MODES.iter().find(|m| m.1 == name) else {
                    return script_err_invalid_args!(vm.trap(), "Unknown multimeter function");
                };
                Some(mode)
            }
        };
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().select_pane_meter(ch, mode)) {
            Ok(()) => TRUE,
            Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
        }
    });
    vm.add_method(module, id_lut!(voltage_meter), script_args!(channel=NIL), |vm,args| {
        let arg=vm.value(args,id!(channel));
        let input=if arg.is_nil() {None} else if let Some(ch)=channel_arg(arg){Some(ch)} else {
            return script_err_invalid_args!(vm.trap(),"Expected a channel number from 1 to 4");
        };
        let r=vm.with_cx_mut(|cx| {
            let s=cx.get_global::<Instrument>();
            let ch=input.unwrap_or_else(||s.selected_channel());
            s.fixture.select_voltage(ch)?;
            s.fixture.grid.bound_pane = None;
            s.show_meter_workspace();
            Ok::<(),String>(())
        });
        match r { Ok(())=>TRUE, Err(e)=>script_err_invalid_args!(vm.trap(),"{e}") }
    });
    vm.add_method(module, id_lut!(fixture_input), script_args!(channel=NIL), |vm,args| {
        let arg=vm.value(args,id!(channel));
        if arg.is_nil() {
            return vm.with_cx(|cx|cx.get_global_ref::<Instrument>()?.fixture.voltage_input)
                .map_or(NIL,|c| f64::from(c.number()).into());
        }
        let Some(ch)=channel_arg(arg) else {return script_err_invalid_args!(vm.trap(),"Expected a channel number from 1 to 4");};
        let r=vm.with_cx_mut(|cx| {
            let s=cx.get_global::<Instrument>();
            s.select_workspace_function(ch, None)
        });
        match r { Ok(())=>TRUE, Err(e)=>script_err_invalid_args!(vm.trap(),"{e}") }
    });
    vm.add_method(module, id_lut!(fixture_reference), script_args!(ohms=NIL), |vm,args| {
        let arg=vm.value(args,id!(ohms));
        if arg.is_nil() {
            return vm.with_cx(|cx|cx.get_global_ref::<Instrument>().map(|s| s.fixture.reference_ohms))
                .map_or(NIL,|ohms| f64::from(ohms).into());
        }
        let Some(n)=arg.as_number().and_then(|v| REFERENCES.iter().map(|r|r.0).find(|&r|f64::from(r)==v))
            else {return script_err_invalid_args!(vm.trap(),"Match the adapter to 1000, 10000 or 100000 Ω total");};
        let r=vm.with_cx_mut(|cx|{
            let s=cx.get_global::<Instrument>();
            s.fixture.select_reference(n)?;
            s.dirty=true;
            Ok::<(),String>(())
        });
        match r { Ok(())=>TRUE, Err(e)=>script_err_invalid_args!(vm.trap(),"{e}") }
    });
    vm.add_method(
        module,
        id_lut!(fixture_menu),
        script_args!(open = NIL),
        |vm, args| {
            let Some(o) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected menu visibility");
            };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_fixture_menu(o));
            TRUE
        },
    );
    vm.add_method(
        module,
        id_lut!(fixture_mode),
        script_args!(mode = NIL),
        |vm, args| {
            let arg = vm.value(args, id!(mode));
            if arg.is_nil() {
                let mode=vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map(|s|s.fixture.mode_name()));
                return mode.map_or(NIL, |m|vm.new_string(m));
            }
            let name = vm.cast_to_string(arg);
            let voltage = matches!(name.as_str(),"voltage"|"dc");
            let mode = MODES.iter().find(|m| m.1 == name).map(|m|m.0);
            if !voltage && mode.is_none() {return script_err_invalid_args!(vm.trap(),"Unknown meter mode");}
            let r = vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                let ch = s.fixture.grid.bound_pane.filter(|_| s.fixture.open)
                    .or(s.fixture.voltage_input).unwrap_or_else(|| s.selected_channel());
                s.select_workspace_function(ch, mode)
            });
            match r {
                Ok(()) => TRUE,
                Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
            }
        },
    );
    vm.add_method(
        module,
        id_lut!(fixture_arm),
        script_args!(),
        |vm, _| match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().start_fixture()) {
            Ok(()) => TRUE,
            Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
        },
    );
    vm.add_method(module, id_lut!(fixture_stop), script_args!(), |vm, _| {
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().fixture.stop());
        TRUE
    });
    vm.add_method(
        module,
        id_lut!(fixture_lease),
        script_args!(token = NIL, operation = NIL, drive = NIL, serial = NIL),
        |vm, args| {
            let unsigned = |v: ScriptValue| {
                v.as_number()
                    .filter(|v| {
                        v.is_finite() && v.fract() == 0. && (0.0..=u32::MAX as f64).contains(v)
                    })
                    .map(|v| v as u32)
            };
            let Some(token) = unsigned(vm.value(args, id!(token))) else {
                return script_err_invalid_args!(vm.trap(), "Invalid owner token");
            };
            let Some(drive) = unsigned(vm.value(args, id!(drive))).and_then(Drive::parse) else {
                return script_err_invalid_args!(vm.trap(), "Unknown fixture source");
            };
            let op = vm.value(args, id!(operation));
            let op = vm.cast_to_string(op).to_string();
            let pin = vm.value(args, id!(serial));
            let pin = vm.cast_to_string(pin).to_string();
            match vm.with_cx_mut(|cx| {
                cx.get_global::<Instrument>()
                    .fixture_rpc(u64::from(token), &op, drive, &pin)
            }) {
                Ok(msg) => vm.new_string(&msg),
                Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
            }
        },
    );
}
pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((mode, open, drive, error, reading, breaks, shortest, single, obs, curve, voltage, reference, armed, driving)) = vm
        .with_cx(|cx| {
            let s = cx.get_global_ref::<Instrument>()?;
            let p = &s.fixture;
            let voltage = p.voltage_input.map(|ch|(ch,s.meter_voltage(ch)));
            // Keep interval vectors in the worker/UI model. Splash needs only published scalars.
            let reading = p.reading.as_ref().map(|r| {
                let v = match &r.value {
                    Value::Open => ("open", vec![]),
                    Value::Short => ("short", vec![]),
                    Value::Resistance { ohms } => {
                        ("resistance", vec![(id_lut!(resistance_ohms), *ohms)])
                    }
                    Value::Continuity { ohms, closed, .. } => (
                        match closed {
                            Some(true) => "closed",
                            Some(false) => "open",
                            None => "indeterminate",
                        },
                        ohms.map(|v| (id_lut!(resistance_ohms), v))
                            .into_iter()
                            .collect(),
                    ),
                    Value::Diode {
                        forward_volts,
                        current_amps,
                    } => (
                        "diode",
                        vec![
                            (id_lut!(forward_volts), *forward_volts),
                            (id_lut!(current_amps), *current_amps),
                        ],
                    ),
                    Value::Capacitance {
                        farads,
                        tau_seconds,
                    } => (
                        "capacitance",
                        vec![
                            (id_lut!(farads), *farads),
                            (id_lut!(tau_seconds), *tau_seconds),
                        ],
                    ),
                    Value::Impedance {
                        hz,
                        real_ohms,
                        imag_ohms,
                        magnitude_ohms,
                        phase_degrees,
                    } => (
                        "impedance",
                        vec![
                            (id_lut!(frequency_hz), *hz),
                            (id_lut!(real_ohms), *real_ohms),
                            (id_lut!(imag_ohms), *imag_ohms),
                            (id_lut!(magnitude_ohms), *magnitude_ohms),
                            (id_lut!(phase_degrees), *phase_degrees),
                        ],
                    ),
                };
                (r.record, r.samples, r.origin_seconds, r.step_seconds, v)
            });
            Some((
                p.mode_name(),
                p.open,
                p.drive_status.clone(),
                voltage.as_ref().map_or_else(||p.status.clone(),|(_,dc)|dc.note.to_owned()),
                reading,
                p.breaks,
                p.shortest,
                p.shortest_sample,
                p.observed,
                p.curve.len(), voltage, p.reference_ohms,
                p.confirmed_active(), s.driving_meter_pane(),
            ))
        })
    else {
        return NIL;
    };
    let obj = vm.new_object();
    for (k, v) in [
        (id_lut!(mode), mode),
        (id_lut!(drive), &drive),
        (id_lut!(message), &error),
    ] {
        let v = vm.new_string(v);
        vm.set_value_def(obj, k, v);
    }
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(armed), armed);
    vm.set_value_def(obj, id_lut!(driving_pane), driving.map_or(NIL, |ch| f64::from(ch.number()).into()));
    vm.set_value_def(obj, id_lut!(reference_ohms), f64::from(reference));
    vm.set_value_def(obj, id_lut!(voltage_input), voltage.as_ref().map_or(NIL,|(ch,_)| f64::from(ch.number()).into()));
    if let Some((_,dc))=voltage {
        let result=vm.new_string(if dc.volts.is_some() {"voltage"} else {"unavailable"});
        vm.set_value_def(obj,id_lut!(result),result);
        vm.set_value_def(obj,id_lut!(dc_volts),dc.volts.map_or(NIL,|v|v.into()));
        vm.set_value_def(obj,id_lut!(record),dc.record.map_or(NIL,|v|(v as f64).into()));
        vm.set_value_def(obj,id_lut!(held),dc.held);
    }
    vm.set_value_def(obj, id_lut!(curve_points), curve as f64);
    vm.set_value_def(obj, id_lut!(observed_breaks), breaks as f64);
    vm.set_value_def(obj, id_lut!(observed_seconds), obs);
    vm.set_value_def(
        obj,
        id_lut!(shortest_observed_seconds),
        shortest.filter(|_| !single).map_or(NIL, |v| v.into()),
    );
    vm.set_value_def(obj, id_lut!(shortest_is_one_sample), single);
    if let Some((record, n, origin, dt, (state, fields))) = reading {
        let v = vm.new_string(state);
        vm.set_value_def(obj, id_lut!(result), v);
        for (k, v) in [
            (id_lut!(record), record as f64),
            (id_lut!(samples), n as f64),
            (id_lut!(origin_seconds), origin),
            (id_lut!(step_seconds), dt),
        ]
        .into_iter()
        .chain(fields)
        {
            vm.set_value_def(obj, k, v);
        }
    }
    obj.into()
}

#[cfg(test)]
mod chirp_tests {
    use super::*;

    fn frames(record: u64, dut: f32, now: Instant) -> record_history::Frames {
        let input = |channel, volts| {
            let mut f = crate::plot::test_waveform(record);
            f.channel = channel;
            f.running = true;
            f.received_at = now;
            f.timed_samples = Some(true);
            f.samples.fill(volts);
            f.volts_per_div = 0.1;
            Some(Arc::new(f))
        };
        [input(Channel::Ch1, 1.), input(Channel::Ch2, dut), None, None]
    }

    fn grid_snapshot(inputs: record_history::Frames) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(),
            frame: inputs[0].clone(), channel_enabled: Some(std::array::from_fn(|i| inputs[i].is_some())),
            active_channel: Some(Channel::Ch1), frames: inputs,
        })
    }

    #[test]
    fn simultaneous_grid_functions_are_passive_and_expanded_edits_stay_with_the_tile() {
        let mut s = Instrument::default();
        let inputs = frames(72, 0.5, Instant::now());
        s.snapshot = Some(grid_snapshot(inputs.clone()));
        s.select_pane_meter(Channel::Ch1, Some(Mode::Resistance)).unwrap();
        s.select_pane_meter(Channel::Ch2, Some(Mode::Diode)).unwrap();
        assert!(s.focus && !s.fixture.open && !s.fixture.armed() && s.fixture.chirp.lease.is_none());
        let mask = s.grid_functions();
        assert_eq!(mask, (1 << mode_index(Mode::Resistance)) | (1 << mode_index(Mode::Diode)));
        let key = grid_record(&inputs, None, 1_000, false).unwrap();
        let batch = GridBatch::measure(key, mask, inputs[0].as_deref().unwrap(), inputs[1].as_deref().unwrap());
        assert_eq!(batch.results.iter().flatten().count(), 2);
        // The primary controls how the whole group is drawn. Individual functions
        // still belong to the separate input bands in that merged picture.
        s.set_channel_render_mode(Channel::Ch2, RenderMode::Trace);
        s.view_groups = [0, 0, 2, 3];
        assert_eq!(s.grid_functions(), mask);
        s.fixture.grid.last = Some(batch);
        let ohms = s.pane_meter_readout(Channel::Ch1, Some(Mode::Resistance));
        let diode = s.pane_meter_readout(Channel::Ch2, Some(Mode::Diode));
        assert!(ohms.0.contains("kΩ") && ohms.1.contains("CH2 sense") && ohms.1.contains("Record 72"));
        assert!(diode.0.contains("V") && diode.1.contains("Forward drop"));
        s.expand_pane_meter(Channel::Ch2).unwrap();
        assert_eq!(s.fixture.mode, Mode::Diode);
        s.select_workspace_function(Channel::Ch2, Some(Mode::Continuity)).unwrap();
        assert_eq!(s.meter_functions[..2], [Some(Mode::Resistance), Some(Mode::Continuity)]);
        s.set_fixture_menu(false);
        assert!(s.focus && !s.fixture.armed());
        s.open_voltage_meter(Channel::Ch1);
        s.select_workspace_function(Channel::Ch1, Some(Mode::Impedance)).unwrap();
        assert_eq!(s.meter_functions[..2], [Some(Mode::Resistance), Some(Mode::Continuity)]);
    }

    #[test]
    fn explicitly_transferring_an_armed_lease_keeps_one_mock_afg_until_the_owning_pane_changes() {
        use std::sync::mpsc;
        let mut s = Instrument::default();
        s.snapshot = Some(grid_snapshot(frames(81, 0.5, Instant::now())));
        s.select_pane_meter(Channel::Ch1, Some(Mode::Resistance)).unwrap();
        s.select_pane_meter(Channel::Ch2, Some(Mode::Diode)).unwrap();
        s.expand_pane_meter(Channel::Ch1).unwrap();
        assert!(s.show_armed_meter_in_pane().is_err());
        let (tx, rx) = mpsc::channel();
        let client = run_client(Drive::Dc, move |op, _| {
            tx.send(op).map_err(|e| e.to_string())?;
            Ok(if op == "stop" { "Stopped · output off" } else { "Active" }.into())
        }).unwrap();
        s.fixture.client = Some(client.clone());
        s.fixture.grid.lease_pane = Some(Channel::Ch1);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "arm");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !s.fixture.confirmed_active() && Instant::now() < deadline {
            std::thread::yield_now();
        }
        s.snapshot = Some(grid_snapshot(frames(82, 0.5, Instant::now())));
        s.show_armed_meter_in_pane().unwrap();
        assert_eq!(s.driving_meter_pane(), Some(Channel::Ch1));
        assert!(s.focus && !s.fixture.open);
        assert!(s.expand_pane_meter(Channel::Ch2).is_err());
        s.check_grid_drive(true);
        s.fixture.refresh_client(&frames(83, 0.5, Instant::now()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "hold");
        s.expand_pane_meter(Channel::Ch1).unwrap();
        assert!(s.fixture.open && Arc::ptr_eq(&client, s.fixture.client.as_ref().unwrap()));
        assert_eq!(s.driving_meter_pane(), None);
        s.snapshot = Some(grid_snapshot(frames(84, 0.5, Instant::now())));
        s.show_armed_meter_in_pane().unwrap();
        s.set_channel_render_mode(Channel::Ch1, RenderMode::Trace);
        s.check_grid_drive(true);
        assert!(client.lock().unwrap().stop);
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                "stop" => break, "hold" => {}, op => panic!("Unexpected extra AFG request {op}"),
            }
        }
    }

    #[test]
    fn grid_lease_interlocks_stop_on_missing_inputs_route_function_or_hidden_owner() {
        for change in 0..5 {
            let mut s = Instrument::default();
            let mut inputs = frames(1, 0.5, Instant::now());
            s.snapshot = Some(grid_snapshot(inputs.clone()));
            s.select_pane_meter(Channel::Ch1, Some(Mode::Resistance)).unwrap();
            s.expand_pane_meter(Channel::Ch1).unwrap();
            let c = Arc::new(Mutex::new(Client {
                drive: Drive::Dc, stop: false, done: false, heartbeat: Instant::now(), msg: "Active".into(),
            }));
            s.fixture.client = Some(c.clone());
            s.fixture.grid.lease_pane = Some(Channel::Ch1);
            s.show_armed_meter_in_pane().unwrap();
            match change {
                0 => { inputs[1] = None; s.fixture.refresh_client(&inputs); }
                1 => s.check_grid_drive(false),
                2 => { s.select_pane_meter(Channel::Ch1, Some(Mode::Diode)).unwrap(); }
                3 => { inputs[0] = None; s.snapshot = Some(grid_snapshot(inputs)); s.check_grid_drive(true); }
                _ => s.set_fixture_menu(false),
            }
            assert!(c.lock().unwrap().stop, "Interlock {change} did not release the fixture");
        }
    }

    #[test]
    fn grid_values_are_scoped_to_the_reference_record_and_paired_inputs() {
        let now = Instant::now();
        let mut inputs = frames(73, 0.5, now);
        let key = grid_record(&inputs, None, 1_000, false).unwrap();
        let batch = GridBatch::measure(key, 1 << mode_index(Mode::Resistance),
            inputs[0].as_deref().unwrap(), inputs[1].as_deref().unwrap());
        let next = GridRecord { hardware: 74, ..key };
        assert!(batch.readable(key, false, now));
        assert!(batch.readable(next, true, now));
        assert!(!batch.readable(next, false, now));
        assert!(!batch.readable(next, true, now + Duration::from_secs(1)));
        assert!(!batch.readable(GridRecord { history: true, ..key }, false, now));
        assert!(!batch.readable(GridRecord { session: Some(now), ..key }, true, now));
        assert!(!batch.readable(GridRecord { reference: 10_000, ..key }, true, now));
        let mut s = Instrument::default();
        s.fixture.grid.last = Some(batch);
        s.snapshot = Some(grid_snapshot(inputs.clone()));
        s.fixture.select_reference(10_000).unwrap();
        assert_eq!(s.pane_meter_readout(Channel::Ch1, Some(Mode::Resistance)).0, "—");
        s.snapshot = None;
        let ch2 = Arc::get_mut(inputs[1].as_mut().unwrap()).unwrap();
        ch2.sequence += 1;
        assert!(grid_record(&inputs, None, 1_000, false).is_err());
        inputs[1] = None;
        s.snapshot = Some(grid_snapshot(inputs));
        let missing = s.pane_meter_readout(Channel::Ch1, Some(Mode::Resistance));
        assert_eq!(missing.0, "—");
        assert!(missing.1.contains("Enable CH2 sense"));
    }

    #[test]
    fn meter_jobs_use_the_declared_physical_series_resistor() {
        let mut panel = Panel::default();
        assert_eq!(panel.reference_ohms, 1_000);
        panel.select(Mode::Resistance).unwrap();
        let inputs = frames(71, 0.5, Instant::now());
        for reference in [1_000, 10_000, 100_000] {
            panel.select_reference(reference).unwrap();
            assert!(panel.reading.is_none());
            let job = panel.measurement_job(inputs[0].clone().unwrap(), inputs[1].clone().unwrap());
            let obs = job().unwrap();
            assert!(matches!(obs.reading.value, Value::Resistance { ohms } if (ohms - f64::from(reference)).abs() < 1e-6));
            panel.apply(obs);
            let epoch = panel.epoch;
            panel.select_reference(reference).unwrap();
            assert_eq!(panel.epoch, epoch);
            assert!(panel.reading.is_some());
        }
        assert!(panel.select_reference(9_000).is_err());
        assert_eq!(panel.reference_ohms, 100_000);
        assert!(panel.reading.is_some());
    }

    #[test]
    fn voltage_uses_the_dc_readout_validity_and_reports_stopped_records() {
        let mut frame = crate::plot::test_waveform(18);
        frame.dc_volts = -0.31;
        let dc = voltage_reading(Some(&frame), Some(true));
        assert_eq!((dc.display, dc.note), dc_readout(Some(&frame)));
        assert_eq!((dc.volts, dc.record, dc.held), (Some(-0.31), Some(18), true));
        let off = voltage_reading(Some(&frame), Some(false));
        assert_eq!((off.note, off.volts, off.record), ("Input off", None, None));
        assert_eq!(voltage_reading(None, Some(true)).note, "Waiting for waveform");
        frame.clipped = true;
        assert_eq!(voltage_reading(Some(&frame), None).volts, None);
        frame.clipped = false;
        frame.coupling = Coupling::AC;
        assert_eq!(voltage_reading(Some(&frame), None).note, "AC coupled");
        frame.coupling = Coupling::DC;
        frame.dc_volts = f64::NAN;
        assert_eq!(voltage_reading(Some(&frame), None).volts, None);
    }

    #[test]
    fn voltage_workspace_is_passive_and_fixture_reentry_preserves_owned_stimulus() {
        let mut state = Instrument::default();
        let selected = state.selected_channel();
        state.audio.visibility(true);
        state.open_voltage_meter(Channel::Ch4);
        assert!(!state.audio.open);
        assert!(state.fixture.open);
        assert_eq!(state.fixture.mode_name(), "voltage");
        assert_eq!(state.fixture.voltage_input, Some(Channel::Ch4));
        assert_eq!(state.selected_channel(), selected);
        assert!(state.start_fixture().unwrap_err().contains("passive"));
        assert!(state.fixture.client.is_none() && state.fixture.job.is_none() && state.fixture.chirp.lease.is_none());
        state.set_fixture_menu(true);
        assert_eq!(state.fixture.voltage_input, None);
        assert_eq!(state.fixture.mode, Mode::Continuity);
        let client = Arc::new(Mutex::new(Client {
            drive: Drive::Dc, stop: false, done: false, heartbeat: Instant::now(), msg: "Active".into(),
        }));
        state.fixture.client = Some(client.clone());
        state.set_fixture_menu(true);
        assert!(!client.lock().unwrap().stop);
        state.open_voltage_meter(Channel::Ch2);
        assert_eq!(state.fixture.voltage_input, None);
        assert!(!client.lock().unwrap().stop);
        assert!(state.fixture.select_reference(10_000).is_err());
        assert_eq!(state.fixture.reference_ohms, 1_000);
        assert!(state.fixture.select_reference(1_000).is_ok());
        state.set_fixture_menu(false);
        assert!(state.focus && !state.fixture.open && client.lock().unwrap().stop);
    }

    #[test]
    fn passive_short_chirps_on_a_new_record_then_at_bounded_intervals() {
        let t = Instant::now();
        let mut chirp = ContinuityChirp::default();
        let mut observe = |id, ms, volts| {
            let now = t + Duration::from_millis(ms);
            let f = frames(id, volts, now);
            let live = ContactFrame::live(&f, Some(t)).unwrap();
            chirp.track(Some(live), now);
            let r = component_meter::measure(Mode::Continuity, f[0].as_deref(), f[1].as_deref(), f64::from(DEFAULT_REFERENCE), CLOSED);
            r.ok().and_then(|r| chirp.allow(live, Some(&r.value), now)).is_some()
        };
        assert!(!observe(10, 0, 0.));    // A held aperture when entering the page.
        assert!(observe(11, 10, 0.));    // A hard short resolves even below the numeric Ω floor.
        assert!(!observe(12, 30, 0.01));
        assert!(!observe(12, 500, 0.01)); // Fresh transfer, unchanged hardware ID.
        assert!(observe(13, 510, 0.01)); // ~10 Ω with a passive, external 1 V stimulus.
        assert!(!observe(14, 900, 1.));  // Open.
        assert!(!observe(15, 920, (50. / 1050.) as f32)); // Unresolved at threshold.
        assert!(observe(16, 940, 0.01));
    }

    #[test]
    fn slower_poll_consumes_completed_contacts_and_a_newer_open_revokes_playback() {
        let start = Instant::now();
        let closed_frames = frames(1, 0.01, start);
        let open_frames = frames(1, 1., start);
        let reading = |f: &record_history::Frames| {
            component_meter::measure(Mode::Continuity, f[0].as_deref(), f[1].as_deref(), f64::from(DEFAULT_REFERENCE), CLOSED).unwrap().value
        };
        let closed = reading(&closed_frames);
        let open = reading(&open_frames);
        let mut chirp = ContinuityChirp::default();
        let mut submitted = None;
        let mut sounded = Vec::new();
        for poll in 0..20 {
            // A 16 Hz UI always sees a later record than the one sent to DSP on
            // its last poll. The 24 Hz source advances by one or two acquisitions.
            let now = start + Duration::from_micros(poll * 62_500);
            let record = poll * 24 / 16;
            let current = ContactFrame { session: start, record, received: start + Duration::from_micros(record * 1_000_000 / 24) };
            chirp.track(Some(current), now);
            if let Some(finished) = submitted {
                if chirp.allow(finished, Some(&closed), now).is_some() { sounded.push(poll); }
            }
            submitted = Some(current);
        }
        assert_eq!(sounded, [2, 8, 14]);
        let (lease, mut actuator) = UnixStream::pair().unwrap();
        chirp.lease = Some(lease);
        let now = start + Duration::from_millis(1250);
        let previous = submitted.unwrap();
        chirp.track(Some(ContactFrame { record: 30, received: now, ..previous }), now);
        assert!(chirp.allow(previous, Some(&open), now).is_none());
        use std::io::Read;
        actuator.set_nonblocking(true).unwrap();
        assert_eq!(actuator.read(&mut [0]).unwrap(), 0);
        assert!(chirp.allow(previous, Some(&closed), now).is_none());
    }

    #[test]
    fn stopped_mixed_delayed_and_reconnected_records_cannot_authorize_sound() {
        let t = Instant::now();
        let mut f = frames(20, 0., t);
        Arc::get_mut(f[0].as_mut().unwrap()).unwrap().running = false;
        assert!(ContactFrame::live(&f, Some(t)).is_none());
        let a = Arc::get_mut(f[0].as_mut().unwrap()).unwrap();
        a.running = true;
        a.sequence += 1;
        assert!(ContactFrame::live(&f, Some(t)).is_none());
        let mut chirp = ContinuityChirp::default();
        let f = frames(21, 0., t);
        let value = component_meter::measure(Mode::Continuity, f[0].as_deref(), f[1].as_deref(), f64::from(DEFAULT_REFERENCE), CLOSED).unwrap().value;
        let first = ContactFrame::live(&f, Some(t)).unwrap();
        let next = ContactFrame { record: 22, ..first };
        chirp.track(Some(first), t);
        chirp.track(Some(next), t);
        assert!(chirp.allow(first, Some(&value), t).is_none());
        assert!(chirp.allow(next, Some(&value), t + CONTACT_FRESH).is_none());
        chirp.track(None, t); // Menu hidden, history selected, STOP or source unavailable.
        chirp.track(Some(next), t);
        assert!(chirp.allow(next, Some(&value), t).is_none());
        let reconnect = ContactFrame { session: t + CHIRP_INTERVAL, ..next };
        chirp.track(Some(reconnect), t + CHIRP_INTERVAL);
        assert!(chirp.allow(next, Some(&value), t + CHIRP_INTERVAL).is_none());
    }
}
