use crate::{
    replay_drive::{Plan, ReplayDrive, Stage},
    replay_record::{self as storage, Record},
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::sync::Arc;

const PREVIEW_SECONDS: f64 = 4.;
const SOURCE_KEYS: [&[LiveId]; 4] = [
    ids!(replay_ch1),
    ids!(replay_ch2),
    ids!(replay_ch3),
    ids!(replay_ch4),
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
#[derive(Clone, Copy)]
enum Action {
    Capture,
    Rewind,
    Play,
    Slot,
    Save,
    Load,
    Export,
    Prepare,
    Arm,
    Stop,
    ReplaceSlot,
    ReplaceArb,
    Cancel,
}
const ACTIONS: [(&[LiveId], Action); 14] = [
    (ids!(replay_capture), Action::Capture),
    (ids!(replay_rewind), Action::Rewind),
    (ids!(replay_play), Action::Play),
    (ids!(replay_slot), Action::Slot),
    (ids!(replay_save), Action::Save),
    (ids!(replay_load), Action::Load),
    (ids!(replay_export), Action::Export),
    (ids!(replay_prepare), Action::Prepare),
    (ids!(replay_arm), Action::Arm),
    (ids!(replay_stop), Action::Stop),
    (ids!(replay_replace_slot), Action::ReplaceSlot),
    (ids!(replay_replace_arb), Action::ReplaceArb),
    (ids!(replay_cancel_slot), Action::Cancel),
    (ids!(replay_cancel_arb), Action::Cancel),
];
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
    pub(super) fn show_replay(&self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        let p = &s.replay;
        let (stage, drive_text) = p.driver.status();
        let record = p.record.clone();
        let index = p.index();
        let slot = p.slot + 1;
        let channel = p.channel;
        let pending = p.confirmation;
        let message = p.message.clone();
        let playing = p.playing.is_some();
        let editable = p.editable();
        let io = p.task.is_none();
        let available = s
            .capture
            .as_ref()
            .and_then(Capture::fixture_route)
            .is_some();
        let plan = p.plan.as_ref().err().cloned();
        let valid = plan.is_none();
        let mut texts = vec![
            (ids!(replay_slot), format!("Slot {slot}   ›")),
            (
                ids!(replay_play),
                if playing {
                    "Pause cursor".into()
                } else {
                    "Play · 4 s".into()
                },
            ),
            (ids!(replay_message), message),
        ];
        if let Some(r) = record.as_ref() {
            texts.push((
                ids!(replay_meta),
                format!(
                    "CH{} · {} · #{} · {} samples · Δt {} · {}",
                    r.channel.number(),
                    r.source(),
                    r.id,
                    r.data.samples.len(),
                    seconds(r.data.x_increment, 4),
                    r.coupling.token()
                ),
            ));
            texts.push((
                ids!(replay_cursor),
                format!(
                    "#{}   {}   {}",
                    index + 1,
                    seconds(r.time(index), 5),
                    volts(f64::from(r.data.samples[index]), 5)
                ),
            ));
            texts.push((
                ids!(replay_levels),
                format!(
                    "Loop {}   ·   {} Vpp   ·   Offset {}",
                    quantity(
                        r.repeat_hz(),
                        4,
                        "Hz",
                        &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]
                    ),
                    quantity(r.max - r.min, 4, "", &[(1., "")]).trim(),
                    volts((r.max + r.min) * 0.5, 4)
                ),
            ));
        } else {
            texts.push((ids!(replay_meta), "No recording selected".into()));
            texts.push((ids!(replay_cursor), "—".into()));
            texts.push((ids!(replay_levels), String::new()));
        }
        let stage_name = match stage {
            Stage::Idle => "Idle",
            Stage::Loading => "Loading",
            Stage::Loaded => "Loaded · output off",
            Stage::Arming => "Arming",
            Stage::Active => "Output active",
            Stage::Stopping => "Stopping",
            Stage::Error => "Error",
        };
        let detail = if stage == Stage::Error {
            drive_text
        } else if stage == Stage::Idle && !valid {
            plan.unwrap_or_default()
        } else if !available {
            "Scope output control unavailable".into()
        } else {
            drive_text
        };
        texts.push((
            ids!(replay_drive_status),
            format!("{stage_name}   ·   {detail}"),
        ));
        let has = record.is_some();
        for (id, text) in texts {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
        for (i, id) in SOURCE_KEYS.iter().enumerate() {
            highlight_button(cx, &self.panel, id, i == channel.index());
            self.panel.button(cx, id).set_enabled(cx, editable);
        }
        for (id, on) in [
            (ids!(replay_capture), editable),
            (ids!(replay_slot), io),
            (ids!(replay_save), has && io),
            (ids!(replay_load), editable),
            (ids!(replay_export), has && io),
            (ids!(replay_play), has),
            (ids!(replay_rewind), has),
            (ids!(replay_prepare), available && editable && valid),
            (ids!(replay_arm), stage == Stage::Loaded),
            (
                ids!(replay_stop),
                matches!(
                    stage,
                    Stage::Loading | Stage::Loaded | Stage::Active | Stage::Arming
                ),
            ),
        ] {
            self.panel.button(cx, id).set_enabled(cx, on);
        }
        self.panel
            .widget(cx, ids!(replay_slot_confirm))
            .set_visible(cx, pending == Confirm::ReplaceSlot);
        self.panel
            .widget(cx, ids!(replay_arb_confirm))
            .set_visible(cx, pending == Confirm::ReplaceArb);
    }
    pub(super) fn handle_replay(&self, cx: &mut Cx, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(replay_open)) {
            cx.get_global::<Instrument>().set_replay_menu(true);
            return;
        }
        if !cx.get_global::<Instrument>().replay.open {
            return;
        }
        if clicked(cx, ids!(replay_back)) {
            cx.get_global::<Instrument>().set_replay_menu(false);
            return;
        }
        let pool = cx.task_pool();
        for (i, id) in SOURCE_KEYS.iter().enumerate() {
            if clicked(cx, id) {
                let s = cx.get_global::<Instrument>();
                s.replay.channel = CHANNELS[i];
                s.replay.confirmation = Confirm::None;
                s.dirty = true;
                return;
            }
        }
        let Some((_, action)) = ACTIONS.iter().find(|(id, _)| clicked(cx, id)) else {
            return;
        };
        let s = cx.get_global::<Instrument>();
        let p = &mut s.replay;
        let result = match action {
            Action::Capture => s.capture_replay(None),
            Action::Rewind => p.preview(0.),
            Action::Play => p.set_playing(p.playing.is_none()),
            Action::Slot => p.select_slot((p.slot + 1) % storage::SLOTS),
            Action::Save => p.file(&pool, FileOp::Save(false)),
            Action::Load => p.file(&pool, FileOp::Load),
            Action::Export => p.file(&pool, FileOp::Export),
            Action::Prepare => {
                p.confirmation = Confirm::ReplaceArb;
                Ok(())
            }
            Action::Arm => p.driver.arm(),
            Action::Stop => {
                p.driver.stop();
                Ok(())
            }
            Action::ReplaceSlot if p.confirmation == Confirm::ReplaceSlot => {
                p.file(&pool, FileOp::Save(true))
            }
            Action::ReplaceArb if p.confirmation == Confirm::ReplaceArb => {
                p.confirmation = Confirm::None;
                s.capture
                    .as_ref()
                    .ok_or_else(|| "No scope connection".to_string())
                    .and_then(|capture| p.driver.load(capture, p.plan.clone()?, true))
            }
            _ => {
                p.confirmation = Confirm::None;
                p.message.clear();
                Ok(())
            }
        };
        if let Err(e) = result {
            s.replay.message = e;
        }
        s.dirty = true;
    }
}
