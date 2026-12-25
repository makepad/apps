use crate::{
    replay_drive::{Plan, ReplayDrive, Stage},
    replay_record::{self as storage, Record},
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::sync::Arc;

const PREVIEW_SECONDS: f64 = 4.;
const SOURCE_KEYS: [(LiveId, Channel); 4] = [
    (id!(replay_ch1), Channel::Ch1), (id!(replay_ch2), Channel::Ch2),
    (id!(replay_ch3), Channel::Ch3), (id!(replay_ch4), Channel::Ch4),
];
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
    plan: Result<Arc<Plan>, String>,
    driver: ReplayDrive,
    confirmation: Confirm,
    task: Option<FrameJob<Result<Finished, String>>>,
    message: String,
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
            message: String::new(),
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
        self.message.clear();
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
            Plan::from_samples(&r.data.samples, r.data.x_increment).map(Arc::new)
        };
        self.seek(0.);
        self.record = Some(Arc::new(r));
        self.confirmation = Confirm::None;
    }
    pub(super) fn holds_output(&self) -> bool {
        !matches!(self.driver.status().0, Stage::Idle | Stage::Error)
    }
    pub(super) fn status(&self) -> (usize, bool, String, Option<String>, String, String) {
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
        self.task.is_none() && matches!(self.driver.status().0, Stage::Idle | Stage::Error)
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
                    self.message = format!("Loaded slot {} for preview", self.slot + 1);
                }
                Ok(Finished::Saved(m, path)) => {
                    self.last_file = Some(path);
                    self.message = m;
                }
                Ok(Finished::SlotExists) => {
                    self.confirmation = Confirm::ReplaceSlot;
                    self.message = format!("Replace the recording in slot {}?", self.slot + 1);
                }
                Err(e) => self.message = e,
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
        let frames = self.acquired_frames();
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
        if inst(cx).replay.tick() {
            self.panel.widget(cx, ids!(replay_plot)).redraw(cx);
        }
    }
    pub(super) fn show_replay(&self, cx: &mut Cx) {
        let s = inst(cx);
        let p = &s.replay;
        let (stage, drive_text) = p.driver.status();
        let (record, index, message) = (p.record.clone(), p.index(), p.message.clone());
        let (slot, channel, pending) = (p.slot + 1, p.channel, p.confirmation);
        let (playing, editable, io) = (p.playing.is_some(), p.editable(), p.task.is_none());
        let available = s.capture.as_ref().and_then(Capture::fixture_route).is_some();
        let plan = p.plan.as_ref().err().cloned();
        let valid = plan.is_none();
        let has = record.is_some();
        let stage_name = match stage {
            Stage::Idle => "Idle",
            Stage::Loading => "Loading",
            Stage::Loaded => "Loaded · output off",
            Stage::Arming => "Arming",
            Stage::Active => "Output active",
            Stage::Stopping => "Stopping",
            Stage::Error => "Error",
        };
        let detail = match plan {
            Some(reason) if stage == Stage::Idle => reason,
            _ if stage != Stage::Error && !available => "Scope output control unavailable".into(),
            _ => drive_text,
        };
        let ui = &mut self.panel.ui(cx);
        match &record {
            Some(r) => {
                let (dt, coupling) = (seconds(r.data.x_increment, 4), r.coupling.token());
                let (at, level) = (seconds(r.time(index), 5), volts(f64::from(r.data.samples[index]), 5));
                let hz = quantity(r.repeat_hz(), 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]);
                let vpp = quantity(r.max - r.min, 4, "", &[(1., "")]);
                let offset = volts((r.max + r.min) * 0.5, 4);
                ui.text(id!(replay_meta), format_args!("CH{} · {} · #{} · {} samples · Δt {dt} · {coupling}",
                        r.channel.number(), r.source(), r.id, r.data.samples.len()))
                    .text(id!(replay_cursor), format_args!("#{}   {at}   {level}", index + 1))
                    .text(id!(replay_levels), format_args!("Loop {hz}   ·   {} Vpp   ·   Offset {offset}", vpp.trim()))
            }
            None => ui.text(id!(replay_meta), "No recording selected")
                .text(id!(replay_cursor), "—")
                .text(id!(replay_levels), ""),
        };
        for (id, _) in SOURCE_KEYS {
            ui.enable(id, editable);
        }
        ui.choose(&SOURCE_KEYS, Some(channel))
            .text(id!(replay_slot), format_args!("Slot {slot}   ›"))
            .text(id!(replay_play), if playing { "Pause cursor" } else { "Play · 4 s" })
            .text(id!(replay_message), message)
            .text(id!(replay_drive_status), format_args!("{stage_name}   ·   {detail}"))
            .enable(id!(replay_capture), editable)
            .enable(id!(replay_slot), io)
            .enable(id!(replay_save), has && io)
            .enable(id!(replay_load), editable)
            .enable(id!(replay_export), has && io)
            .enable(id!(replay_play), has)
            .enable(id!(replay_rewind), has)
            .enable(id!(replay_prepare), available && editable && valid)
            .enable(id!(replay_arm), stage == Stage::Loaded)
            .enable(id!(replay_stop), matches!(stage, Stage::Loading | Stage::Loaded | Stage::Active | Stage::Arming))
            .show(id!(replay_slot_confirm), pending == Confirm::ReplaceSlot)
            .show(id!(replay_arb_confirm), pending == Confirm::ReplaceArb);
    }
    pub(super) fn handle_replay(&self, cx: &mut Cx, actions: &Actions) {
        for id in self.panel.clicks(cx, actions) {
            let pool = cx.task_pool();
            let s = inst(cx);
            if id == id!(replay_open) {
                s.set_replay_menu(true);
            }
            if s.replay.open {
                s.replay_click(&pool, id);
            }
        }
    }
}
impl Instrument {
    /// A key of the replay controls. The open page or bench keeps the electrical drive alive.
    pub(super) fn replay_click(&mut self, pool: &TaskPool, id: LiveId) {
        let s = self;
        let p = &mut s.replay;
        let result = match id {
            id!(replay_capture) => s.capture_replay(None),
            id!(replay_rewind) => p.preview(0.),
            id!(replay_play) => p.set_playing(p.playing.is_none()),
            id!(replay_slot) => p.select_slot((p.slot + 1) % storage::SLOTS),
            id!(replay_save) => p.file(pool, FileOp::Save(false)),
            id!(replay_load) => p.file(pool, FileOp::Load),
            id!(replay_export) => p.file(pool, FileOp::Export),
            id!(replay_prepare) => {
                p.confirmation = Confirm::ReplaceArb;
                Ok(())
            }
            id!(replay_arm) => p.driver.arm(),
            id!(replay_stop) => {
                p.driver.stop();
                Ok(())
            }
            id!(replay_replace_slot) if p.confirmation == Confirm::ReplaceSlot => p.file(pool, FileOp::Save(true)),
            id!(replay_replace_arb) if p.confirmation == Confirm::ReplaceArb => {
                p.confirmation = Confirm::None;
                s.capture
                    .as_ref()
                    .ok_or_else(|| "No scope connection".to_string())
                    .and_then(|capture| p.driver.load(capture, p.plan.clone()?, true))
            }
            id!(replay_replace_slot) | id!(replay_replace_arb) | id!(replay_cancel_slot) | id!(replay_cancel_arb) => {
                p.confirmation = Confirm::None;
                p.message.clear();
                Ok(())
            }
            _ => {
                let Some(channel) = choice_of(&SOURCE_KEYS, id) else { return };
                p.channel = channel;
                p.confirmation = Confirm::None;
                Ok(())
            }
        };
        if let Err(e) = result {
            s.replay.message = e;
        }
        s.dirty = true;
    }
    /// The input and slot in use, and the question that waits for an answer.
    pub(super) fn replay_choice(&self) -> (Channel, usize, Option<&'static str>) {
        let question = match self.replay.confirmation {
            Confirm::None => None,
            Confirm::ReplaceSlot => Some("Replace the recording in this slot?"),
            Confirm::ReplaceArb => Some("Replace the generator's volatile ARB table?"),
        };
        (self.replay.channel, self.replay.slot, question)
    }
    /// Answers that question.
    pub(super) fn replay_answer(&mut self, pool: &TaskPool, yes: bool) {
        let id = match (self.replay.confirmation, yes) {
            (Confirm::None, _) => return,
            (Confirm::ReplaceSlot, true) => id!(replay_replace_slot),
            (Confirm::ReplaceArb, true) => id!(replay_replace_arb),
            (_, false) => id!(replay_cancel_slot),
        };
        self.replay_click(pool, id);
    }
}
