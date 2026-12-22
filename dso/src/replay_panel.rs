use crate::{
    panel_state::{numbered, Text},
    replay_drive::{Plan, ReplayDrive, Stage},
    replay_record::{self as storage, Record},
    *,
};
use makepad_widgets::{makepad_platform::thread::{Class, FrameJob, TaskPool}, makepad_script::*};
use std::sync::Arc;

const PREVIEW_SECONDS: f64 = 4.;
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    None,
    ReplaceSlot,
    ReplaceArb,
}
pub(super) enum FileOp {
    Load,
    Save(bool),
    Export,
}

/// `mod.dso.state.replay`.
#[derive(ScriptState)]
pub struct ReplayState {
    channel: u8,
    slot: usize,
    playing: bool,
    /// A file is being read or written.
    busy: bool,
    /// Nothing is under way that another recording would disturb.
    editable: bool,
    recorded: bool,
    /// The recording can be loaded into the generator.
    drivable: bool,
    loaded: bool,
    stoppable: bool,
    /// The replacement to confirm: "slot", "output" or none.
    asks: &'static str,
    message: Arc<str>,
    record: Text<Option<(u8, &'static str, u64, usize, f64, Coupling)>>,
    cursor: Text<Option<(usize, f64, f64)>>,
    levels: Text<Option<(f64, f64, f64)>>,
    stage: &'static str,
    detail: Arc<str>,
}

/// `mod.dso.send.replay`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum ReplayCmd {
    #[pick] Open,
    Close,
    #[live(1)] Channel(u32),
    Capture,
    Rewind,
    Play,
    Slot,
    Save,
    Load,
    Export,
    /// Asks before the generator's waveform is replaced.
    Prepare,
    Arm,
    Stop,
    ReplaceSlot,
    ReplaceOutput,
    Cancel,
}

enum Finished {
    Loaded(Record, std::path::PathBuf),
    Saved(String, std::path::PathBuf),
    SlotExists,
}
pub struct Panel {
    pub open: bool,
    pub record: Option<Arc<Record>>,
    channel: Channel,
    slot: usize,
    fraction: f64,
    playing: Option<(Instant, f64)>,
    last_draw: Option<Instant>,
    plan: Result<Arc<Plan>, Arc<str>>,
    driver: ReplayDrive,
    confirmation: Confirm,
    task: Option<FrameJob<Result<Finished, String>>>,
    message: Arc<str>,
    pub(super) last_file: Option<std::path::PathBuf>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            record: None,
            channel: Channel::Ch1,
            slot: 0,
            fraction: 0.,
            playing: None,
            last_draw: None,
            plan: Err("Capture a timed record first".into()),
            driver: Default::default(),
            confirmation: Confirm::None,
            task: None,
            message: "".into(),
            last_file: None,
        }
    }
}
impl Panel {
    fn fraction_at(&self, now: Instant) -> f64 {
        self.playing.map_or(self.fraction, |(at, f)| {
            (f + now.saturating_duration_since(at).as_secs_f64() / PREVIEW_SECONDS).clamp(0., 1.)
        })
    }
    pub fn index(&self) -> usize {
        self.record.as_ref().map_or(0, |r| {
            (self.fraction_at(Instant::now()) * (r.data.samples.len() - 1) as f64).round() as usize
        })
    }
    pub fn seek(&mut self, f: f64) {
        self.playing = None;
        self.fraction = f.clamp(0., 1.);
    }
    pub(super) fn preview(&mut self, f: f64) -> Result<(), String> {
        if self.record.is_none() {
            return Err("Capture or load a recording first".into());
        }
        if !f.is_finite() || !(0.0..=1.0).contains(&f) {
            return Err("Cursor position must be between 0 and 1".into());
        }
        self.seek(f);
        Ok(())
    }
    pub(super) fn set_playing(&mut self, playing: bool) -> Result<(), String> {
        if self.record.is_none() {
            return Err("Capture or load a recording first".into());
        }
        if playing && !self.open {
            return Err("Open Waveform replay before playing the preview".into());
        }
        if self.playing.is_some() != playing {
            let now = Instant::now();
            if playing {
                if self.fraction >= 1. {
                    self.fraction = 0.;
                }
                self.playing = Some((now, self.fraction));
            } else {
                self.seek(self.fraction_at(now));
            }
        }
        Ok(())
    }
    pub(super) fn select_slot(&mut self, slot: usize) -> Result<(), String> {
        if self.task.is_some() {
            return Err("File operation in progress".into());
        }
        if slot >= storage::SLOTS {
            return Err("Choose slot 1–4".into());
        }
        self.slot = slot;
        self.confirmation = Confirm::None;
        self.message = "".into();
        Ok(())
    }
    pub(super) fn file_status(&self) -> (Channel, bool, bool) {
        (
            self.channel,
            self.task.is_some(),
            self.confirmation == Confirm::ReplaceSlot,
        )
    }
    fn replace(&mut self, r: Record) {
        self.plan = if r.clipped {
            Err("Input clipped at an ADC rail".into())
        } else {
            Plan::from_samples(&r.data.samples, r.data.x_increment).map(Arc::new).map_err(Into::into)
        };
        self.seek(0.);
        self.record = Some(Arc::new(r));
        self.confirmation = Confirm::None;
    }
    pub(super) fn holds_output(&self) -> bool {
        !matches!(self.driver.stage(), Stage::Idle | Stage::Error)
    }
    pub(super) fn status(&self) -> (usize, bool, Arc<str>, Option<Arc<str>>, String, Arc<str>) {
        let (stage, msg) = self.driver.status();
        (
            self.slot + 1,
            self.playing.is_some(),
            self.message.clone(),
            self.plan.as_ref().err().cloned(),
            format!("{stage:?}"),
            msg,
        )
    }
    fn editable(&self) -> bool {
        self.task.is_none() && matches!(self.driver.stage(), Stage::Idle | Stage::Error)
    }
    pub fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.seek(self.fraction_at(Instant::now()));
        self.confirmation = Confirm::None;
        self.driver.stop();
    }
    pub(super) fn file(&mut self, pool: &TaskPool, op: FileOp) -> Result<(), String> {
        if self.task.is_some() {
            return Err("File operation in progress".into());
        }
        if matches!(op, FileOp::Load) && self.holds_output() {
            return Err("Stop electrical replay before loading another recording".into());
        }
        if !matches!(op, FileOp::Load) && self.record.is_none() {
            return Err("Capture or load a recording first".into());
        }
        let dir = storage::directory()?;
        let path = storage::slot_path(&dir, self.slot);
        let record = self.record.clone();
        let slot = self.slot + 1;
        self.task = Some(
            pool.submit_frame_job(Class::Background, move || match op {
                FileOp::Load => storage::load(&path).map(|r| Finished::Loaded(r, path)),
                FileOp::Save(overwrite) => {
                    let r = record.ok_or("Capture a record first")?;
                    Ok(if storage::save(&path, &r, overwrite)? {
                        Finished::Saved(format!("Saved to slot {slot}"), path)
                    } else {
                        Finished::SlotExists
                    })
                }
                FileOp::Export => {
                    let r = record.ok_or("Capture a record first")?;
                    let csv = storage::export(&dir, &r)?;
                    Ok(Finished::Saved(format!("Exported {}", csv.display()), csv))
                }
            })
            .map_err(|e| e.to_string())?,
        );
        self.confirmation = Confirm::None;
        self.message = "Working…".into();
        Ok(())
    }
    fn tick(&mut self) -> bool {
        self.driver.tick(self.open);
        let mut changed = false;
        if let Some(result) = self.task.as_mut().and_then(|t| t.try_take()) {
            self.task = None;
            changed = true;
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(Finished::Loaded(r, path)) => {
                    self.last_file = Some(path);
                    self.replace(r);
                    self.message = format!("Loaded slot {} for preview", self.slot + 1).into();
                }
                Ok(Finished::Saved(m, path)) => {
                    self.last_file = Some(path);
                    self.message = m.into();
                }
                Ok(Finished::SlotExists) => {
                    self.confirmation = Confirm::ReplaceSlot;
                    self.message = format!("Replace the recording in slot {}?", self.slot + 1).into();
                }
                Err(e) => self.message = e.into(),
            }
        }
        let now = Instant::now();
        if self.open
            && self.playing.is_some()
            && self
                .last_draw
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(33))
        {
            if self.fraction_at(now) >= 1. {
                self.seek(1.);
            }
            self.last_draw = Some(now);
            true
        } else {
            changed
        }
    }
}
impl Instrument {
    pub(super) fn set_replay_menu(&mut self, open: bool) {
        if open {
            if self.replay.open {
                return;
            }
            self.set_focus(false);
            self.set_trigger_menu(false);
            self.replay.channel = self.selected_channel();
            self.replay.open = true;
        } else {
            self.replay.close();
        }
        self.dirty = true;
    }
    pub(super) fn capture_replay(&mut self, channel: Option<Channel>) -> Result<(), String> {
        if !self.replay.editable() {
            return Err("Finish the current file or AFG operation first".into());
        }
        let ch = channel.unwrap_or(self.replay.channel);
        self.replay.channel = ch;
        let frames = self.channel_frames();
        let f = frames[ch.index()]
            .as_ref()
            .ok_or_else(|| format!("CH{} has no current acquisition", ch.number()))?;
        let r = Record::capture(f)?;
        self.replay.replace(r);
        self.replay.message = "Captured for preview".into();
        Ok(())
    }
}
impl App {
    pub(super) fn tick_replay(&self, cx: &mut Cx) {
        if cx.get_global::<Instrument>().replay.tick() {
            self.panel.widget(cx, ids!(replay_plot)).redraw(cx);
        }
    }
    pub(super) fn replay_state(&self, s: &Instrument) -> ReplayState {
        let p = &s.replay;
        let (stage, drive) = p.driver.status();
        let controlled = s.capture.as_ref().and_then(Capture::fixture_route).is_some();
        let record = p.record.as_deref();
        let index = p.index();
        ReplayState {
            channel: p.channel.number(),
            slot: p.slot + 1,
            playing: p.playing.is_some(),
            busy: p.task.is_some(),
            editable: p.editable(),
            recorded: record.is_some(),
            drivable: controlled && p.editable() && p.plan.is_ok(),
            loaded: stage == Stage::Loaded,
            stoppable: matches!(stage, Stage::Loading | Stage::Loaded | Stage::Active | Stage::Arming),
            asks: match p.confirmation { Confirm::None => "", Confirm::ReplaceSlot => "slot", Confirm::ReplaceArb => "output" },
            message: p.message.clone(),
            record: Text(record.map(|r| (r.channel.number(), r.source(), r.id, r.data.samples.len(), r.data.x_increment, r.coupling)),
                |record| record.map_or_else(|| "No recording selected".into(), |(ch, source, id, samples, step, coupling)|
                    format!("CH{ch} · {source} · #{id} · {samples} samples · Δt {} · {}", seconds(step, 4), coupling.token()))),
            cursor: Text(record.map(|r| (index, r.time(index), f64::from(r.data.samples[index]))),
                |cursor| cursor.map_or_else(|| "—".into(), |(index, t, v)| format!("#{}   {}   {}", index + 1, seconds(t, 5), volts(v, 5)))),
            levels: Text(record.map(|r| (r.repeat_hz(), r.max - r.min, (r.max + r.min) * 0.5)),
                |levels| levels.map_or_else(String::new, |(hz, vpp, offset)| format!("Loop {}   ·   {} Vpp   ·   Offset {}",
                    quantity(hz, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]), quantity(vpp, 4, "", &[(1., "")]).trim(), volts(offset, 4)))),
            stage: match stage {
                Stage::Idle => "Idle",
                Stage::Loading => "Loading",
                Stage::Loaded => "Loaded · output off",
                Stage::Arming => "Arming",
                Stage::Active => "Output active",
                Stage::Stopping => "Stopping",
                Stage::Error => "Error",
            },
            detail: match &p.plan {
                Err(reason) if stage == Stage::Idle => reason.clone(),
                _ if stage != Stage::Error && !controlled => "Scope output control unavailable".into(),
                _ => drive,
            },
        }
    }

    pub(super) fn replay_command(&mut self, cx: &mut Cx, cmd: &ReplayCmd) {
        let pool = cx.task_pool();
        let s = cx.get_global::<Instrument>();
        if *cmd == ReplayCmd::Open { s.set_replay_menu(true); }
        if !s.replay.open { return; }
        s.dirty = true;
        let p = &mut s.replay;
        let result = match *cmd {
            ReplayCmd::Open => return,
            ReplayCmd::Close => return s.set_replay_menu(false),
            ReplayCmd::Channel(number) => {
                if let Some(ch) = numbered(number).filter(|_| p.editable()) { (p.channel, p.confirmation) = (ch, Confirm::None); }
                Ok(())
            }
            ReplayCmd::Capture => s.capture_replay(None),
            ReplayCmd::Rewind => p.preview(0.),
            ReplayCmd::Play => p.set_playing(p.playing.is_none()),
            ReplayCmd::Slot => p.select_slot((p.slot + 1) % storage::SLOTS),
            ReplayCmd::Save => p.file(&pool, FileOp::Save(false)),
            ReplayCmd::Load => p.file(&pool, FileOp::Load),
            ReplayCmd::Export => p.file(&pool, FileOp::Export),
            ReplayCmd::Prepare => { p.confirmation = Confirm::ReplaceArb; Ok(()) }
            ReplayCmd::Arm => p.driver.arm(),
            ReplayCmd::Stop => { p.driver.stop(); Ok(()) }
            ReplayCmd::ReplaceSlot if p.confirmation == Confirm::ReplaceSlot => p.file(&pool, FileOp::Save(true)),
            ReplayCmd::ReplaceOutput if p.confirmation == Confirm::ReplaceArb => {
                p.confirmation = Confirm::None;
                s.capture.as_ref().ok_or_else(|| "No scope connection".to_string())
                    .and_then(|capture| p.driver.load(capture, p.plan.clone().map_err(|reason| reason.to_string())?, true))
            }
            ReplayCmd::ReplaceSlot | ReplayCmd::ReplaceOutput | ReplayCmd::Cancel => {
                p.confirmation = Confirm::None;
                p.message = "".into();
                Ok(())
            }
        };
        if let Err(error) = result { s.replay.message = error.into(); }
    }
}
