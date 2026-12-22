use crate::{fra::Point, panel_state::Text, *};
use makepad_widgets::{makepad_platform::thread::{Class, FrameJob, TaskPool}, makepad_script::*};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

/// `mod.dso.state.response`: the frequency response being collected.
#[derive(ScriptState)]
pub struct ResponseState {
    excitation: u8,
    response: u8,
    /// The stored point shown, the number stored, and its record.
    point: Text<Option<(usize, usize, u64)>>,
    frequency: Text<Option<f64>>,
    gain: Text<Option<f64>>,
    phase: Text<Option<f64>>,
    message: Arc<str>,
}

/// `mod.dso.send.response`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum ResponseCmd {
    #[pick] Open,
    Close,
    Capture,
    /// The next channel for the excitation or the response.
    Excitation,
    Response,
    #[live(false)] Point(bool),
    Export,
    Clear,
}

#[derive(Default)]
struct Curve {
    points: Vec<Point>,
    selected: usize,
    session: Option<Instant>,
    message: Arc<str>,
    saved: Option<PathBuf>,
}
enum Work {
    Measured(Point, Option<Instant>),
    Saved(PathBuf),
}
pub struct Inspector {
    pub open: bool,
    pub inputs: [Channel; 2],
    series: [Curve; 16],
    task: Option<(usize, FrameJob<Result<Work, String>>)>,
}
impl Default for Inspector {
    fn default() -> Self {
        Self {
            open: false,
            inputs: [Channel::Ch1, Channel::Ch2],
            series: Default::default(),
            task: None,
        }
    }
}
fn slot(pair: [Channel; 2]) -> usize {
    4 * pair[0].index() + pair[1].index()
}
impl Inspector {
    pub fn message(&self) -> &Arc<str> {
        &self.series[slot(self.inputs)].message
    }
    pub fn saved(&self) -> Option<&PathBuf> {
        self.series[slot(self.inputs)].saved.as_ref()
    }
    fn notice(&mut self, s: impl Into<Arc<str>>) {
        self.series[slot(self.inputs)].message = s.into();
    }
    pub fn points(&self) -> &[Point] {
        &self.series[slot(self.inputs)].points
    }
    pub fn selected(&self) -> usize {
        self.series[slot(self.inputs)].selected
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn inputs(&mut self, pair: [Channel; 2]) -> Result<(), String> {
        if pair[0] == pair[1] {
            return Err("Choose two different analog inputs".into());
        }
        self.inputs = pair;
        Ok(())
    }
    pub fn select(&mut self, index: usize) -> Result<(), String> {
        if index >= self.points().len() {
            return Err("Choose a captured frequency point".into());
        }
        self.series[slot(self.inputs)].selected = index;
        self.notice("");
        Ok(())
    }
    pub fn clear(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("Wait for the current measurement or save".into());
        }
        self.series[slot(self.inputs)] = Default::default();
        Ok(())
    }
    /// The next channel for the excitation (0) or the response (1) that the other does not use.
    fn cycle_input(&mut self, role: usize) {
        let next = |ch: Channel| CHANNELS[(ch.index() + 1) % 4];
        self.inputs[role] = next(self.inputs[role]);
        if self.inputs[role] == self.inputs[1 - role] { self.inputs[role] = next(self.inputs[role]); }
    }
    pub fn capture(
        &mut self,
        frames: record_history::Frames,
        session: Option<Instant>,
        pool: &TaskPool,
    ) -> Result<(), String> {
        if self.busy() {
            return Err("Measurement or save in progress".into());
        }
        let c = &self.series[slot(self.inputs)];
        if !c.points.is_empty() && c.session != session {
            return Err(
                "A new connection needs a new curve. Save or clear the previous curve".into(),
            );
        }
        let [a, b] = self.inputs.map(|ch| frames[ch.index()].clone());
        let a = a.ok_or("Excitation channel has no waveform")?;
        let b = b.ok_or("Response channel has no waveform")?;
        if c.points.iter().any(|p| p.record == a.hardware_frames) {
            return Err("This acquisition is already in the curve".into());
        }
        if c.points.len() >= 1000 {
            return Err("Curve contains 1000 points. Save it before clearing".into());
        }
        self.task = Some((
            slot(self.inputs),
            pool.submit_frame_job(Class::Background, move || {
                crate::fra::measure(&a, &b)
                    .map(|p| Work::Measured(p, session))
                    .map_err(str::to_owned)
            })
            .map_err(|e| e.to_string())?,
        ));
        self.notice("Measuring tone…");
        Ok(())
    }
    pub fn export(&mut self, pool: &TaskPool) -> Result<(), String> {
        if self.busy() {
            return Err("Measurement or save in progress".into());
        }
        let points = self.points().to_vec();
        if points.is_empty() {
            return Err("Capture a tone before saving".into());
        }
        self.task = Some((
            slot(self.inputs),
            pool.submit_frame_job(Class::Background, move || {
                save(&points).map(Work::Saved).map_err(|e| e.to_string())
            })
            .map_err(|e| e.to_string())?,
        ));
        self.notice("Saving curve…");
        Ok(())
    }
    pub fn poll(&mut self) -> bool {
        let Some((index, done)) = self
            .task
            .as_mut()
            .and_then(|(i, h)| h.try_take().map(|r| (*i, r)))
        else {
            return false;
        };
        self.task = None;
        let curve = &mut self.series[index];
        match done.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(Work::Measured(p, session)) => {
                let pos = curve.points.partition_point(|v| v.frequency <= p.frequency);
                curve.points.insert(pos, p);
                curve.selected = pos;
                curve.session = session;
                curve.message = "".into();
                curve.saved = None;
            }
            Ok(Work::Saved(path)) => {
                curve.message = format!(
                    "Saved {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ).into();
                curve.saved = Some(path);
            }
            Err(e) => curve.message = e.into(),
        }
        true
    }
}
fn save(points: &[Point]) -> io::Result<PathBuf> {
    let dir = crate::capture_directory("Documents")?;
    fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let [a, b] = points[0].inputs;
    let path = dir.join(format!(
        "frequency-response-CH{a}-CH{b}-{}-{stamp}.csv",
        std::process::id()
    ));
    crate::event_exchange::atomic_csv(&path, |w| {
        writeln!(w,"excitation_channel,response_channel,hardware_record,frequency_hz,gain_db,phase_deg,excitation_peak_volts,response_peak_volts,excitation_tone_fraction,response_tone_fraction,excitation_source,response_source,samples,time_increment_seconds,time_origin_seconds")?;
        for p in points {
            writeln!(
                w,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                p.inputs[0],
                p.inputs[1],
                p.record,
                p.frequency,
                p.gain_db,
                p.phase_deg,
                p.peak[0],
                p.peak[1],
                p.fraction[0],
                p.fraction[1],
                p.source[0],
                p.source[1],
                p.count,
                p.dt,
                p.origin
            )?;
        }
        Ok(())
    })?;
    Ok(path)
}
impl Instrument {
    pub fn set_fra_menu(&mut self, open: bool) {
        if open {
            self.set_focus(false);
            self.set_trigger_menu(false);
        }
        self.fra.open = open;
        self.dirty = true;
    }
    pub fn capture_tone(&mut self, pool: &TaskPool) -> Result<(), String> {
        let frames = self.channel_frames();
        let session = self.capture.as_ref().and_then(Capture::session_started);
        self.fra.capture(frames, session, pool)
    }
}
impl App {
    pub(super) fn response_state(&self, s: &Instrument) -> ResponseState {
        let s = &s.fra;
        let current = s.points().get(s.selected());
        ResponseState {
            excitation: s.inputs[0].number(),
            response: s.inputs[1].number(),
            point: Text(current.map(|p| (s.selected() + 1, s.points().len(), p.record)), |point| point.map_or_else(|| "No captured points".into(),
                |(point, count, record)| format!("Stored point {point} / {count}   ·   Record {record}"))),
            frequency: Text(current.map(|p| p.frequency), |hz| hz.map_or_else(|| "— Hz".into(), |hz| quantity(hz, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., "")]))),
            gain: Text(current.map(|p| p.gain_db), |db| db.map_or_else(|| "— dB".into(), |db| format!("{db:+.2} dB"))),
            phase: Text(current.map(|p| p.phase_deg), |deg| deg.map_or_else(|| "—°".into(), |deg| format!("{deg:+.2}°"))),
            message: s.message().clone(),
        }
    }

    pub(super) fn response_command(&mut self, cx: &mut Cx, cmd: &ResponseCmd) {
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        if *cmd == ResponseCmd::Open { return s.set_fra_menu(true); }
        if !s.fra.open { return; }
        s.dirty = true;
        let result = match *cmd {
            ResponseCmd::Open => return,
            ResponseCmd::Close => return s.set_fra_menu(false),
            ResponseCmd::Capture => s.capture_tone(&pool),
            ResponseCmd::Excitation => { s.fra.cycle_input(0); Ok(()) }
            ResponseCmd::Response => { s.fra.cycle_input(1); Ok(()) }
            ResponseCmd::Point(next) => {
                let index = s.fra.selected();
                s.fra.select(if next { (index + 1).min(s.fra.points().len().saturating_sub(1)) } else { index.saturating_sub(1) })
            }
            ResponseCmd::Export => s.fra.export(&pool),
            ResponseCmd::Clear => s.fra.clear(),
        };
        if let Err(error) = result { s.fra.notice(error); }
    }
}

#[test]
fn an_input_cycles_past_the_one_the_other_uses() {
    let mut s = Inspector::default();
    s.cycle_input(0);
    assert_eq!(s.inputs, [Channel::Ch3, Channel::Ch2]);
    for expected in [Channel::Ch4, Channel::Ch1, Channel::Ch2, Channel::Ch4] {
        s.cycle_input(1);
        assert_eq!(s.inputs, [Channel::Ch3, expected]);
    }
}
