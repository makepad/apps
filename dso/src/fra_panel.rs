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
        let s = &cx.get_global::<Instrument>().fra;
        let pair = s.inputs;
        let index = s.selected();
        let points = s.points();
        let count = points.len();
        let current = points.get(index).copied();
        let record = current.map_or_else(
            || "No captured points".into(),
            |p| {
                format!(
                    "Stored point {} / {count}   ·   Record {}",
                    index + 1,
                    p.record
                )
            },
        );
        let status = if s.message().is_empty() && current.is_none() {
            "Capture a stable sine tone on both inputs"
        } else {
            s.message()
        }
        .to_owned();
        let panel = &self.panel;
        let label = |cx: &mut Cx, k: &[LiveId], v: &str| panel.widget(cx, k).set_text(cx, v);
        label(
            cx,
            ids!(fra_input),
            &format!("Excitation   CH{}   ›", pair[0].number()),
        );
        label(
            cx,
            ids!(fra_output),
            &format!("Response   CH{}   ›", pair[1].number()),
        );
        label(cx, ids!(fra_status), &status);
        label(cx, ids!(fra_record), &record);
        label(
            cx,
            ids!(fra_frequency),
            &current.map_or_else(
                || "— Hz".into(),
                |p| quantity(p.frequency, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., "")]),
            ),
        );
        label(
            cx,
            ids!(fra_gain),
            &current.map_or_else(|| "— dB".into(), |p| format!("{:+.2} dB", p.gain_db)),
        );
        label(
            cx,
            ids!(fra_phase),
            &current.map_or_else(|| "—°".into(), |p| format!("{:+.2}°", p.phase_deg)),
        );
    }
    pub fn handle_fra(&mut self, cx: &mut Cx, actions: &Actions) {
        let panel = self.panel.clone();
        let tap = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if tap(cx, ids!(fra_open)) {
            cx.get_global::<Instrument>().set_fra_menu(true);
            return;
        }
        if !cx.get_global::<Instrument>().fra.open {
            return;
        }
        if tap(cx, ids!(fra_back)) {
            cx.get_global::<Instrument>().set_fra_menu(false);
            return;
        }
        let pool = cx.task_pool();
        let input = tap(cx, ids!(fra_input));
        let output = tap(cx, ids!(fra_output));
        let r = if input || output {
            let s = &mut cx.get_global::<Instrument>().fra;
            let mut pair = s.inputs;
            let i = usize::from(output);
            for _ in 0..4 {
                pair[i] = CHANNELS[(pair[i].index() + 1) % 4];
                if pair[i] != pair[1 - i] {
                    break;
                }
            }
            s.inputs(pair)
        } else if tap(cx, ids!(fra_capture)) {
            cx.get_global::<Instrument>().capture_tone(&pool)
        } else if tap(cx, ids!(fra_export)) {
            cx.get_global::<Instrument>().fra.export(&pool)
        } else if tap(cx, ids!(fra_clear)) {
            cx.get_global::<Instrument>().fra.clear()
        } else {
            let next = tap(cx, ids!(fra_next));
            if !next && !tap(cx, ids!(fra_prev)) {
                return;
            }
            let s = &mut cx.get_global::<Instrument>().fra;
            let index = s.selected();
            s.select(if next {
                (index + 1).min(s.points().len().saturating_sub(1))
            } else {
                index.saturating_sub(1)
            })
        };
        let s = cx.get_global::<Instrument>();
        if let Err(e) = r {
            s.fra.notice(e)
        }
        s.dirty = true;
    }
}
