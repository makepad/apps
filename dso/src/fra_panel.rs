use crate::{fra::Point, *};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

#[derive(Default)]
struct Curve {
    points: Vec<Point>,
    selected: usize,
    session: Option<Instant>,
    message: String,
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
    pub fn message(&self) -> &str {
        &self.series[slot(self.inputs)].message
    }
    pub fn saved(&self) -> Option<&PathBuf> {
        self.series[slot(self.inputs)].saved.as_ref()
    }
    fn notice(&mut self, s: String) {
        self.series[slot(self.inputs)].message = s;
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
    /// Moves the excitation (0) or response (1) to the next input the other does not use.
    fn next_input(&mut self, i: usize) -> Result<(), String> {
        let mut pair = self.inputs;
        pair[i] = cycle(&CHANNELS, pair[i]);
        if pair[0] == pair[1] {
            pair[i] = cycle(&CHANNELS, pair[i]);
        }
        self.inputs(pair)
    }
    pub fn select(&mut self, index: usize) -> Result<(), String> {
        if index >= self.points().len() {
            return Err("Choose a captured frequency point".into());
        }
        self.series[slot(self.inputs)].selected = index;
        self.notice(String::new());
        Ok(())
    }
    pub fn clear(&mut self) -> Result<(), String> {
        if self.busy() {
            return Err("Wait for the current measurement or save".into());
        }
        self.series[slot(self.inputs)] = Default::default();
        Ok(())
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
        self.notice("Measuring tone…".into());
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
        self.notice("Saving curve…".into());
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
                curve.message.clear();
                curve.saved = None;
            }
            Ok(Work::Saved(path)) => {
                curve.message = format!(
                    "Saved {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                curve.saved = Some(path);
            }
            Err(e) => curve.message = e,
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
    pub fn show_fra(&self, cx: &mut Cx) {
        let s = &inst(cx).fra;
        let [input, output] = s.inputs.map(Channel::number);
        let (index, count) = (s.selected(), s.points().len());
        let current = s.points().get(index).copied();
        let status = match s.message() {
            "" if current.is_none() => "Capture a stable sine tone on both inputs",
            message => message,
        }
        .to_owned();
        let ui = &mut self.panel.ui(cx);
        ui.text(id!(fra_input), format_args!("Excitation   CH{input}   ›"))
            .text(id!(fra_output), format_args!("Response   CH{output}   ›"))
            .text(id!(fra_status), status);
        match current {
            Some(p) => ui
                .text(id!(fra_record), format_args!("Stored point {} / {count}   ·   Record {}", index + 1, p.record))
                .text(id!(fra_frequency), quantity(p.frequency, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., "")]))
                .text(id!(fra_gain), format_args!("{:+.2} dB", p.gain_db))
                .text(id!(fra_phase), format_args!("{:+.2}°", p.phase_deg)),
            None => ui
                .text(id!(fra_record), "No captured points")
                .text(id!(fra_frequency), "— Hz")
                .text(id!(fra_gain), "— dB")
                .text(id!(fra_phase), "—°"),
        };
    }
    pub fn handle_fra(&mut self, cx: &mut Cx, actions: &Actions) {
        for id in self.panel.clicks(cx, actions) {
            let pool = cx.task_pool();
            let s = inst(cx);
            if id == id!(fra_open) {
                s.set_fra_menu(true);
            }
            if !s.fra.open {
                continue;
            }
            let at = s.fra.selected();
            let result = match id {
                id!(fra_back) => {
                    s.set_fra_menu(false);
                    Ok(())
                }
                id!(fra_input) => s.fra.next_input(0),
                id!(fra_output) => s.fra.next_input(1),
                id!(fra_capture) => s.capture_tone(&pool),
                id!(fra_export) => s.fra.export(&pool),
                id!(fra_clear) => s.fra.clear(),
                id!(fra_next) => s.fra.select((at + 1).min(s.fra.points().len().saturating_sub(1))),
                id!(fra_prev) => s.fra.select(at.saturating_sub(1)),
                _ => continue,
            };
            if let Err(e) = result {
                s.fra.notice(e)
            }
            s.dirty = true;
        }
    }
}
