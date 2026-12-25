//! DHO924S generator settings. The voltage convention is Vpp into high impedance.
//! The instrument does not report the external load.
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    sync::Mutex,
};

pub const QUERY: &[u8] = b":SOUR1:OUTP?;:SOUR1:FUNC?;:SOUR1:FREQ?;:SOUR1:VOLT?;:SOUR1:VOLT:OFFS?;:SOUR1:FUNC:SQU:DUTY?;:SOUR1:FUNC:RAMP:SYMM?;*IDN?\n";
pub const OUTPUT_QUERY: &[u8] = b":SOUR1:OUTP?;*IDN?\n";
pub const WAVES: [(&str, &str); 7] = [
    ("SIN", "Sine"),
    ("SQU", "Square"),
    ("RAMP", "Ramp"),
    ("PULS", "Pulse"),
    ("NOIS", "Noise"),
    ("DC", "DC"),
    ("ARB", "Arbitrary"),
];

fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}
fn flag(s: &str) -> Option<bool> {
    match s {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}
fn strip_identity(line: &str) -> Option<&str> {
    let (fields, id) = line.trim().rsplit_once(';')?;
    id.starts_with("OOS,DHO924S,").then_some(fields)
}
pub fn output_reply(line: &str) -> Option<bool> {
    flag(strip_identity(line)?)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub wave: usize,
    pub hz: f64,
    pub vpp: f64,
    pub offset: f64,
    pub duty: f64,
    pub symmetry: f64,
}
impl Settings {
    fn parse(s: &str) -> Option<Self> {
        let mut f = s.split(';');
        let on = flag(f.next()?)?;
        let token = f.next()?;
        let wave = WAVES.iter().position(|(t, _)| *t == token)?;
        let hz = number(f.next()?).filter(|v| *v > 0.)?;
        let vpp = number(f.next()?).filter(|v| *v >= 0.)?;
        let offset = number(f.next()?)?;
        let duty = number(f.next()?).filter(|v| (0.0..=100.).contains(v))?;
        let symmetry = number(f.next()?).filter(|v| (0.0..=100.).contains(v))?;
        f.next().is_none().then_some(Self {
            on,
            wave,
            hz,
            vpp,
            offset,
            duty,
            symmetry,
        })
    }
    pub fn from_reply(s: &str) -> Option<Self> {
        Self::parse(strip_identity(s)?)
    }
    /// What the output can make: 2 mV to 10 Vpp and at most 5 V either way, into high impedance.
    pub fn check(&self) -> Result<(), String> {
        let name = WAVES.get(self.wave).ok_or("Unknown waveform")?.0;
        let max_hz = match name {
            "SIN" => 25e6,
            "RAMP" => 1e6,
            _ => 10e6,
        };
        if !matches!(name, "NOIS" | "DC") && !(0.01..=max_hz).contains(&self.hz) {
            return Err(format!("{name} runs from 0.01 Hz to {} MHz", max_hz / 1e6));
        }
        if name != "DC" && !(0.002..=10.).contains(&self.vpp) {
            return Err("The amplitude goes from 2 mV to 10 Vpp".into());
        }
        let peak = if name == "DC" { 0. } else { self.vpp / 2. };
        // Not `>`: a NaN offset fails too.
        if !(self.offset.abs() + peak <= 5.) {
            return Err("Signal and offset together stay within 5 V".into());
        }
        if !(5.0..=95.).contains(&self.duty) || !(0.0..=100.).contains(&self.symmetry) {
            return Err("Duty goes from 5 to 95 %, symmetry from 0 to 100 %".into());
        }
        Ok(())
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self { on: false, wave: 0, hz: 1000., vpp: 1., offset: 0., duty: 50., symmetry: 50. }
    }
}

/// The measured DAC scale of one output range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LevelCal {
    pub range: u32,
    pub amp_per_volt: f64,
    pub offset_zero: f64,
    pub offset_per_volt: f64,
}

/// What a script asks of the generator of the instrument this app runs on.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(any(makepad_os, test)), allow(dead_code))]
pub(crate) enum Request {
    /// All settings in one step; `on` is not looked at.
    Configure(Settings),
    /// One period, 2 to 8192 points.
    Table(Vec<i16>),
    LevelCal(LevelCal),
    Output(bool),
}

/// Requests from any thread to the thread that owns the hardware, in order. They bypass the
/// control mailbox because a table does not fit in one and because switching off must not be
/// refused by a full one.
pub(crate) struct DirectLink {
    state: Mutex<LinkState>,
    changed: std::sync::Condvar,
}
struct LinkState {
    present: bool,
    last: u64,
    queue: VecDeque<(u64, Request)>,
    done: u64,
    failed: Option<(u64, String)>,
}

pub(crate) static DIRECT: DirectLink = DirectLink::new();
const MAX_REQUESTS: usize = 64;

impl DirectLink {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(LinkState { present: false, last: 0, queue: VecDeque::new(), done: 0, failed: None }),
            changed: std::sync::Condvar::new(),
        }
    }
    fn state(&self) -> std::sync::MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn present(&self) -> bool {
        self.state().present
    }
    /// The error of the last request that failed, until one succeeds.
    pub fn error(&self) -> Option<String> {
        self.state().failed.as_ref().map(|f| f.1.clone())
    }
    /// Queues a request and gives its ticket. Off overtakes every on that still waits.
    pub fn submit(&self, request: Request) -> Result<u64, String> {
        let mut s = self.state();
        if !s.present {
            return Err("This app does not run on the instrument whose generator it shows".into());
        }
        if request == Request::Output(false) {
            s.queue.retain(|(_, r)| *r != Request::Output(true));
        } else if s.queue.len() >= MAX_REQUESTS {
            return Err("The generator is busy. Retry the setting.".into());
        }
        s.last += 1;
        let ticket = s.last;
        s.queue.push_back((ticket, request));
        Ok(ticket)
    }
    /// Waits for a request's result; for worker threads only.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn wait(&self, ticket: u64, timeout: std::time::Duration) -> Result<(), String> {
        let (s, result) = self
            .changed
            .wait_timeout_while(self.state(), timeout, |s| s.present && s.done < ticket)
            .unwrap_or_else(|e| e.into_inner());
        match &s.failed {
            Some((failed, error)) if *failed >= ticket => Err(error.clone()),
            _ if s.done >= ticket => Ok(()),
            _ if result.timed_out() => Err("The generator did not answer".into()),
            _ => Err("The instrument stopped acquiring".into()),
        }
    }
}

/// The side of the thread that owns the hardware.
#[cfg(any(makepad_os, test))]
impl DirectLink {
    pub fn set_present(&self, present: bool) {
        let mut s = self.state();
        s.present = present;
        s.queue.clear();
        drop(s);
        self.changed.notify_all();
    }
    /// The next request, which stays queued until [`Self::finish`].
    pub fn next(&self) -> Option<(u64, Request)> {
        self.state().queue.front().cloned()
    }
    pub fn finish(&self, ticket: u64, result: Result<(), String>) {
        let mut s = self.state();
        // An off may have removed it meanwhile.
        s.queue.retain(|(t, _)| *t != ticket);
        s.done = s.done.max(ticket);
        s.failed = result.err().map(|e| (ticket, e));
        drop(s);
        self.changed.notify_all();
    }
}
#[cfg_attr(makepad_os, allow(dead_code))]
pub fn write(w: &mut impl Write, settings: Option<Settings>) -> io::Result<()> {
    let s = settings.map_or_else(String::new, |s| {
        format!(
            "{};{};{};{};{};{};{}",
            u8::from(s.on),
            WAVES[s.wave].0,
            s.hz,
            s.vpp,
            s.offset,
            s.duty,
            s.symmetry
        )
    });
    w.write_all(b"DSOB")?;
    w.write_all(&(8 + s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}
pub fn read(r: &mut impl Read) -> io::Result<Option<Settings>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid generator settings");
    let mut len = [0; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len);
    if n == 8 {
        return Ok(None);
    }
    if !(9..=1032).contains(&n) {
        return Err(invalid());
    }
    let mut buf = vec![0; (n - 8) as usize];
    r.read_exact(&mut buf)?;
    Settings::parse(std::str::from_utf8(&buf).map_err(|_| invalid())?)
        .map(Some)
        .ok_or_else(invalid)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Output(bool),
    Wave(usize),
    Hz(f64),
    Vpp(f64),
    Offset(f64),
    Duty(f64),
    Symmetry(f64),
}
impl Change {
    pub fn parse(k: &str, v: &str) -> Option<Self> {
        Some(match k {
            "output" => Self::Output(flag(v)?),
            "wave" => Self::Wave(
                WAVES
                    .iter()
                    .position(|(t, n)| t.eq_ignore_ascii_case(v) || n.eq_ignore_ascii_case(v))?,
            ),
            "frequency" => Self::Hz(number(v).filter(|x| *x > 0.)?),
            "amplitude" => Self::Vpp(number(v).filter(|x| *x >= 0.)?),
            "offset" => Self::Offset(number(v)?),
            "duty" => Self::Duty(number(v).filter(|x| (5.0..=95.).contains(x))?),
            "symmetry" => Self::Symmetry(number(v).filter(|x| (0.0..=100.).contains(x))?),
            _ => return None,
        })
    }
    pub fn field(self) -> (&'static str, &'static str, String) {
        match self {
            Self::Output(v) => ("output", "OUTP", u8::from(v).to_string()),
            Self::Wave(i) => ("wave", "FUNC", WAVES[i].0.into()),
            Self::Hz(v) => ("frequency", "FREQ", v.to_string()),
            Self::Vpp(v) => ("amplitude", "VOLT", v.to_string()),
            Self::Offset(v) => ("offset", "VOLT:OFFS", v.to_string()),
            Self::Duty(v) => ("duty", "FUNC:SQU:DUTY", v.to_string()),
            Self::Symmetry(v) => ("symmetry", "FUNC:RAMP:SYMM", v.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generator_requires_confirmed_fields_and_negotiates_missing_readback() {
        let s = Settings::from_reply("0;SIN;1000;1;-0.25;50;75;OOS,DHO924S,fixture,1").unwrap();
        for v in [Some(s), None] {
            let mut b = Vec::new();
            write(&mut b, v).unwrap();
            assert_eq!(&b[..4], b"DSOB");
            assert_eq!(read(&mut &b[4..]).unwrap(), v);
        }
        assert_eq!(output_reply("1;OOS,DHO924S,id,1"), Some(true));
        assert_eq!(output_reply("OOS,DHO924S,id,1"), None);
        assert!(Settings::from_reply("0;SIN;1000;NaN;0;50;50;OOS,DHO924S,id,1").is_none());
        assert!(Change::parse("amplitude", "inf").is_none());
        assert!(Change::parse("wave", "SIN;:RUN").is_none());
    }

    #[test]
    fn limits_hold_for_every_waveform() {
        let ok = Settings::default();
        assert!(ok.check().is_ok());
        assert!(Settings { wave: 5, hz: 0., vpp: 0., offset: -5., ..ok }.check().is_ok(), "DC is an offset alone");
        for bad in [
            Settings { hz: f64::NAN, ..ok }, Settings { hz: 26e6, ..ok }, Settings { wave: 1, hz: 11e6, ..ok }, Settings { wave: 2, hz: 2e6, ..ok },
            Settings { vpp: f64::NAN, ..ok }, Settings { vpp: 10.1, ..ok }, Settings { vpp: 0.001, ..ok },
            Settings { offset: 4.6, ..ok }, Settings { offset: f64::NAN, ..ok }, Settings { duty: 1., ..ok }, Settings { wave: 7, ..ok },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_off_request_overtakes_a_waiting_on_and_is_never_refused() {
        let link = DirectLink::new();
        assert!(link.submit(Request::Output(true)).is_err(), "no instrument behind it");
        link.set_present(true);
        let set = link.submit(Request::Configure(Settings::default())).unwrap();
        link.submit(Request::Output(true)).unwrap();
        while link.submit(Request::Table(vec![0, 1])).is_ok() {}
        let off = link.submit(Request::Output(false)).unwrap();
        let mut seen = Vec::new();
        while let Some((ticket, request)) = link.next() {
            link.finish(ticket, if ticket == set { Err("refused".into()) } else { Ok(()) });
            seen.push(request);
        }
        assert!(!seen.contains(&Request::Output(true)) && seen.last() == Some(&Request::Output(false)));
        let wait = |t| link.wait(t, std::time::Duration::ZERO);
        assert!(wait(off).is_ok() && wait(off + 1).is_err());
        let last = link.submit(Request::Output(true)).unwrap();
        link.finish(last, Err("no scale".into()));
        assert_eq!((wait(last), link.error()), (Err("no scale".into()), Some("no scale".into())));
        link.submit(Request::Output(true)).unwrap();
        link.set_present(false);
        assert!(link.next().is_none() && !link.present());
    }
}
