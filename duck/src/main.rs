//! Duck: a simulated MicroDuck and the remote control of a real one, on one screen.
//!
//! Each duck runs on a thread of its own ([`daemon`]). The screen takes the newest snapshot every
//! frame and hands over commands; it waits for neither.
pub use makepad_widgets;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_widgets::*;
use std::fmt::Write;
use std::path::PathBuf;

mod audio;
mod daemon;
mod gauges;
mod link;
mod mesh_upload;
mod scene;
#[cfg(test)]
#[path = "../../../../platform/src/test_alloc.rs"]
mod test_alloc;
mod types;
mod ui;

use audio::{Call, Voice};
use daemon::{live, sim::SimTransport, Worker};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::sim::{FootContact, LinkPose, LINK_POSES};
use gauges::{DuckGauges, GaugesAction, Page};
use link::{kind, SkillRequest};
use scene::{DuckScene, DuckSceneAction, Picture, View3d};
use types::{DuckSnapshot, DuckSource, Emotion, Feed, Notice, SimSpeed, UiCmd};

app_main!(App);

/// How often a held drive key is repeated, s: well inside the duck's deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How often the numbers change, s: faster could not be read.
const NUMBERS_EVERY: f64 = 0.08;
const FORWARD_M_S: f32 = 0.1;
const SIDEWAYS_M_S: f32 = 0.05;
const TURN_RAD_S: f32 = 0.8;

/// The drive pad's keys: button, key, and which way it drives.
const DRIVE: [(&[LiveId], KeyCode, [f32; 3]); 6] = [
    (ids!(key_w), KeyCode::KeyW, [FORWARD_M_S, 0., 0.]),
    (ids!(key_s), KeyCode::KeyS, [-FORWARD_M_S, 0., 0.]),
    (ids!(key_a), KeyCode::KeyA, [0., SIDEWAYS_M_S, 0.]),
    (ids!(key_d), KeyCode::KeyD, [0., -SIDEWAYS_M_S, 0.]),
    (ids!(key_q), KeyCode::KeyQ, [0., 0., TURN_RAD_S]),
    (ids!(key_e), KeyCode::KeyE, [0., 0., -TURN_RAD_S]),
];

const SKILLS: [(&[LiveId], SkillRequest); 6] = [
    (ids!(stand_up), SkillRequest::StandUp),
    (ids!(sit), SkillRequest::SitToggle),
    (ids!(pick), SkillRequest::GroundPick),
    (ids!(kick_left), SkillRequest::KickLeft),
    (ids!(kick_right), SkillRequest::KickRight),
    (ids!(roulade), SkillRequest::Roulade),
];

/// The emotions with a button, and what the duck says with them.
const EMOTIONS: [(&[LiveId], Emotion, Option<Call>); 5] = [
    (ids!(happy), Emotion::Happy, Some(Call::Chirp)),
    (ids!(curious), Emotion::Curious, None),
    (ids!(alert), Emotion::Alert, Some(Call::Squawk)),
    (ids!(excited), Emotion::Excited, Some(Call::Trill)),
    (ids!(sleepy), Emotion::Sleepy, None),
];

const SIM_COMMANDS: [(&[LiveId], UiCmd); 4] =
    [(ids!(shove), UiCmd::Shove), (ids!(drop_front), UiCmd::DropFront), (ids!(drop_back), UiCmd::DropBack), (ids!(reset), UiCmd::Reset)];
const POWER: [(&[LiveId], UiCmd); 3] = [(ids!(init), UiCmd::Init), (ids!(enable), UiCmd::Enable), (ids!(relax), UiCmd::Relax)];
const LAMP: [[u8; 3]; 4] = [[0; 3], [255, 255, 255], [255, 150, 20], [40, 90, 255]];
const SPEEDS: [SimSpeed; 3] = [SimSpeed::Paused, SimSpeed::Quarter, SimSpeed::Full];
/// The pose sliders: four for the head, three for the body, the beak.
const POSE: [&[LiveId]; 8] = [ids!(neck), ids!(nod), ids!(look), ids!(tip), ids!(lift), ids!(bank), ids!(bow), ids!(beak)];

pub fn skill_name(skill: SkillRequest) -> &'static str {
    match skill {
        SkillRequest::StandUp => "getting up",
        SkillRequest::SitToggle => "sit or stand",
        SkillRequest::GroundPick => "ground pick",
        SkillRequest::KickLeft => "left kick",
        SkillRequest::KickRight => "right kick",
        SkillRequest::Roulade => "roulade",
    }
}

/// The sum of the held keys, each bit one of [`DRIVE`].
fn drive_of(held: u8) -> [f32; 3] {
    let mut sum = [0.; 3];
    for (_, (_, _, way)) in DRIVE.iter().enumerate().filter(|(i, _)| held & 1 << i != 0) {
        (0..3).for_each(|axis| sum[axis] += way[axis]);
    }
    sum
}

fn notice_text(notice: Notice, out: &mut String) {
    let _ = match notice {
        Notice::None => Ok(()),
        Notice::NeedsPolicy(skill) => write!(out, "The simulator cannot do the {} yet: it needs a trained policy.", skill_name(skill)),
        Notice::MustStand => write!(out, "The duck must stand for that. Press Init, then Enable."),
        Notice::CannotGetUp => write!(out, "It could not get up by itself. Press Reset to put it on its feet."),
        Notice::ServoFault => write!(out, "A servo stopped working, see Servos. Press Init to go on."),
        Notice::Refused(of) => write!(out, "The robot cannot do that: {}.", match of {
            kind::DRIVE => "driving",
            kind::HEAD => "moving its head",
            kind::BODY_POSE => "posing its body",
            kind::BEAK => "moving its beak",
            kind::SKILL => "this skill",
            kind::FLASHLIGHT => "its lamp",
            kind::QUACK => "quacking",
            kind::REQUEST_CAMERA => "sending pictures",
            _ => "this command",
        }),
        Notice::Connecting => write!(out, "Connecting…"),
        Notice::CannotReach => write!(out, "No answer from the robot. Trying again."),
        Notice::LinkLost => write!(out, "The link was lost. Trying again."),
        Notice::WrongProtocol => write!(out, "What answers there does not speak this version of DuckLink."),
    };
}

/// The word for what the duck is doing, and its colour.
fn state_word(s: &DuckSnapshot, linked: bool) -> (&'static str, Vec4f) {
    const QUIET: Vec4f = Vec4f { x: 0.66, y: 0.73, z: 0.75, w: 1. };
    const GOOD: Vec4f = Vec4f { x: 0.35, y: 0.88, z: 0.72, w: 1. };
    const BUSY: Vec4f = Vec4f { x: 0.99, y: 0.76, z: 0.36, w: 1. };
    const BAD: Vec4f = Vec4f { x: 1., y: 0.50, z: 0.44, w: 1. };
    match s.mode {
        _ if s.source == DuckSource::LiveLink && !s.connected => (if linked { "Connecting" } else { "Offline" }, QUIET),
        // The brain stops for more than the red button: say what for.
        DuckMode::EmergencyStop => (match s.stop {
            Some(StopCause::Fell) => "Fallen",
            None | Some(StopCause::Requested) => "E-STOP",
            Some(_) => "Fault",
        }, BAD),
        _ if s.fallen => ("Fallen", BAD),
        DuckMode::Limp => ("Limp", BUSY),
        DuckMode::Walk => ("Walk", GOOD),
        DuckMode::Stand => ("Stand", GOOD),
        DuckMode::Idle => ("Idle", QUIET),
    }
}

fn data_dir() -> Option<PathBuf> {
    makepad_widgets::makepad_platform::home::app_data_dir("duck")
}

fn save_picture(dir: PathBuf, picture: Picture) -> Result<String, String> {
    let png = Cx::encode_rgba_as_png(picture.width as u32, picture.height as u32, &picture.rgba)?;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let path = dir.join(format!("duck-eye-{}.png", since.as_millis()));
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, png)).map_err(|e| e.to_string())?;
    Ok(format!("Picture: {}", path.display()))
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live] ui: WidgetRef,
    #[rust] sim: Option<Worker>,
    #[rust] link: Option<Worker>,
    #[rust] source: DuckSource,
    #[rust(DuckSnapshot::new(DuckSource::Sim))] shown: DuckSnapshot,
    /// The simulated duck as it stood at first.
    #[rust] standing: Option<([LinkPose; LINK_POSES], [FootContact; 8])>,
    #[rust] voice: Option<Voice>,
    /// Drive keys held on the keyboard, and under a finger.
    #[rust] keys: u8,
    #[rust] pads: u8,
    #[rust] drives: bool,
    #[rust] drive_due: f64,
    #[rust] numbers_due: f64,
    #[rust] page: Page,
    #[rust(2usize)] speed: usize,
    #[rust(true)] balance: bool,
    #[rust] rays: bool,
    #[rust] listens: bool,
    #[rust] frame: NextFrame,
    #[rust] saving: Option<TaskHandle<Result<String, String>>>,
    /// What the screen itself has to say, before the duck's own notice.
    #[rust] own_notice: String,
    #[rust] words: String,
}

impl App {
    fn start(&mut self, cx: &mut Cx) {
        let (voice, mut synth) = Voice::new();
        let level = voice.level.clone();
        self.voice = Some(voice);
        cx.audio_output(0, move |info, out| synth.fill(info.sample_rate as f32, out));
        let sim = Worker::spawn(&cx.thread_spawner(), "duck-sim", DuckSource::Sim, move |ends| match SimTransport::new(level) {
            Ok(sim) => sim.run(ends),
            Err(e) => error!("the simulated duck cannot start: {e:?}"),
        });
        match sim {
            Ok(sim) => self.sim = Some(sim),
            Err(e) => self.own_notice = format!("The simulator cannot start: {e}"),
        }
        if let Some(host) = data_dir().and_then(|dir| std::fs::read_to_string(dir.join("last_host.txt")).ok()) {
            self.ui.widget(cx, ids!(host)).set_text(cx, host.trim());
        }
    }

    fn worker(&mut self) -> Option<&mut Worker> {
        match self.source {
            DuckSource::Sim => self.sim.as_mut(),
            DuckSource::LiveLink => self.link.as_mut(),
        }
    }

    fn send(&mut self, command: UiCmd) {
        self.own_notice.clear();
        if let Some(worker) = self.worker() {
            worker.send(command);
        }
    }

    /// Stops both ducks: whoever presses it does not look first at which one is shown.
    fn emergency_stop(&mut self) {
        (self.keys, self.pads, self.drives) = (0, 0, false);
        for worker in [&mut self.sim, &mut self.link].into_iter().flatten() {
            worker.emergency_stop();
        }
    }

    fn release_keys(&mut self) {
        (self.keys, self.pads) = (0, 0);
        self.drive(f64::INFINITY);
    }

    /// Repeats the held keys, and stops once when they are let go.
    fn drive(&mut self, now: f64) {
        let held = self.keys | self.pads;
        if held == 0 {
            if std::mem::take(&mut self.drives) {
                self.drive_due = 0.;
                self.send(UiCmd::Drive([0.; 3]));
            }
        } else if now >= self.drive_due {
            (self.drives, self.drive_due) = (true, now + DRIVE_EVERY);
            self.send(UiCmd::Drive(drive_of(held)));
        }
    }

    fn set_source(&mut self, cx: &mut Cx, source: DuckSource) {
        if source == self.source {
            return;
        }
        self.release_keys();
        self.source = source;
        self.own_notice.clear();
        // The simulator rests while a robot is shown.
        let speed = if source == DuckSource::Sim { SPEEDS[self.speed] } else { SimSpeed::Paused };
        if let Some(sim) = &mut self.sim {
            sim.send(UiCmd::Speed(speed));
        }
        // The sliders said what was asked of the duck shown before.
        self.centre(cx);
        let mut lamp = [0; 3];
        if source == DuckSource::Sim {
            // A robot is not moved by being looked at; the simulated duck follows its sliders.
            [0, 4, 7].into_iter().for_each(|first| self.send_pose(cx, first));
            lamp = self.sim.as_mut().map_or(lamp, |sim| sim.latest().flashlight_rgb);
        }
        self.ui.segmented_control(cx, ids!(lamp)).set_selected(cx, LAMP.iter().position(|rgb| *rgb == lamp).unwrap_or(0));
        self.ui.segmented_control(cx, ids!(source)).set_selected(cx, source as usize);
        self.numbers_due = 0.;
    }

    fn connect(&mut self, cx: &mut Cx) {
        let host = self.ui.widget(cx, ids!(host)).text().trim().to_string();
        let port = host.rsplit_once(':').filter(|(name, _)| !name.is_empty()).and_then(|(_, port)| port.parse::<u16>().ok());
        self.set_source(cx, DuckSource::LiveLink);
        if port.is_none_or(|port| port == 0) {
            self.own_notice = "Enter the robot's address and port, as in name:7788.".into();
            return;
        }
        if let Some(dir) = data_dir() {
            let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("last_host.txt"), &host));
        }
        self.disconnect(cx);
        self.own_notice.clear();
        match Worker::spawn(&cx.thread_spawner(), "duck-link", DuckSource::LiveLink, move |ends| live::run(host, ends)) {
            Ok(link) => self.link = Some(link),
            Err(e) => self.own_notice = format!("The link cannot start: {e}"),
        }
    }

    fn disconnect(&mut self, cx: &mut Cx) {
        // Its thread stops the robot and ends by itself.
        self.link = None;
        self.scene(cx, |cx, scene| scene.forget_picture(cx));
    }

    fn scene<R>(&self, cx: &mut Cx, with: impl FnOnce(&mut Cx, &mut DuckScene) -> R) -> Option<R> {
        let widget = self.ui.widget(cx, ids!(scene));
        let mut scene = widget.borrow_mut::<DuckScene>()?;
        Some(with(cx, &mut scene))
    }

    fn slider(&self, cx: &mut Cx, i: usize) -> f32 {
        self.ui.slider(cx, POSE[i]).value().unwrap_or(0.) as f32
    }

    fn centre(&mut self, cx: &mut Cx) {
        for id in POSE {
            self.ui.slider(cx, id).set_value(cx, 0.);
        }
    }

    fn send_pose(&mut self, cx: &mut Cx, changed: usize) {
        let value: [f32; 8] = std::array::from_fn(|i| self.slider(cx, i));
        let rad = |i: usize| value[i].to_radians();
        self.send(match changed {
            0..=3 => UiCmd::Head([rad(0), rad(1), rad(2), rad(3)]),
            4..=6 => UiCmd::BodyPose([value[4] * 1e-3, rad(5), rad(6)]),
            _ => UiCmd::Beak(value[7] / 100.),
        });
    }

    fn save(&mut self, cx: &mut Cx, picture: Picture) {
        let Some(dir) = data_dir() else {
            self.own_notice = "There is no folder to save the picture in.".into();
            return;
        };
        match cx.task_pool().submit(Class::Background, move || save_picture(dir.join("pictures"), picture)) {
            Ok(task) => self.saving = Some(task),
            Err(e) => self.own_notice = format!("The picture was not saved: {e:?}"),
        }
    }

    fn next_frame(&mut self, cx: &mut Cx, now: f64) {
        self.frame = cx.new_next_frame();
        self.drive(now);
        for worker in [&mut self.sim, &mut self.link].into_iter().flatten() {
            worker.flush();
        }
        match self.worker().map(|worker| *worker.latest()) {
            // Without a link a standing duck is shown, not what the simulator's last did.
            None => {
                self.shown = DuckSnapshot::new(self.source);
                if let Some((poses, contacts)) = self.standing {
                    (self.shown.link_poses, self.shown.foot_contacts) = (poses, contacts);
                }
            }
            // Its thread has not published yet.
            Some(snapshot) if snapshot.step == 0 => {}
            Some(snapshot) => {
                self.standing.get_or_insert((snapshot.link_poses, snapshot.foot_contacts));
                self.shown = snapshot;
            }
        }
        while let Some(feed) = self.link.as_mut().and_then(Worker::take_feed) {
            match feed {
                Feed::Camera(frame) if frame.is_whole() => {
                    self.scene(cx, |cx, scene| scene.show_picture(cx, &frame, now));
                }
                Feed::Mic(pcm) if self.listens && self.source == DuckSource::LiveLink => {
                    if let Some(voice) = &mut self.voice {
                        voice.hear(&pcm);
                    }
                }
                _ => {}
            }
        }
        let shown = self.shown;
        self.scene(cx, |cx, scene| scene.advance(cx, &shown, now));
        if now >= self.numbers_due {
            self.numbers_due = now + NUMBERS_EVERY;
            self.show(cx);
        }
        if let Some(done) = self.saving.as_mut().and_then(TaskHandle::try_take) {
            self.saving = None;
            self.own_notice = match done {
                Ok(Ok(saved)) => saved,
                Ok(Err(e)) => format!("The picture was not saved: {e}"),
                Err(e) => format!("The picture was not saved: {e:?}"),
            };
        }
    }

    /// Puts the state on screen. Every setter skips a value it already shows.
    fn show(&mut self, cx: &mut Cx) {
        let shown = self.shown;
        let sim = self.source == DuckSource::Sim;
        let (word, color) = state_word(&shown, self.link.is_some());
        let state = self.ui.label(cx, ids!(state));
        state.set_text(cx, word);
        state.set_text_color(cx, color);

        let mut words = std::mem::take(&mut self.words);
        words.clear();
        if sim || shown.connected {
            if shown.battery_v > 0. {
                let _ = write!(words, "{:.1} V", shown.battery_v);
            }
            if shown.cpu_temp_c > 0. {
                let _ = write!(words, "   {:.0} °C", shown.cpu_temp_c);
            }
        }
        self.ui.label(cx, ids!(vitals)).set_text(cx, &words);
        words.clear();
        words.push_str(&self.own_notice);
        if words.is_empty() {
            notice_text(shown.notice, &mut words);
        }
        if words.is_empty() && (sim || shown.connected) && shown.mode == DuckMode::EmergencyStop {
            // Other commands clear the notice, but not the stop.
            words.push_str(match shown.stop {
                Some(StopCause::Fell) => "It fell and lies limp. Press Get Up, or Init when it is on its feet.",
                None | Some(StopCause::Requested) => "Stopped, torque off. Press Init to go on.",
                Some(_) => "It stopped because something failed, see State and Servos. Press Init to go on.",
            });
        }
        if words.is_empty() {
            words.push_str(match (sim, self.link.is_some()) {
                (true, _) => "Click the floor to walk there  ·  WASD, QE drive  ·  Drag to orbit",
                (_, true) => "WASD, QE drive  ·  Drag to orbit, scroll to zoom, shift-drag to pan",
                _ => "Not connected. Enter the robot's host and port, then press Connect.",
            });
        }
        self.ui.label(cx, ids!(notice)).set_text(cx, &words);
        self.words = words;

        self.ui.button(cx, ids!(connect)).set_text(cx, if self.link.is_some() { "Disconnect" } else { "Connect" });
        self.ui.widget(cx, ids!(speed)).set_visible(cx, sim);
        for (id, _) in SIM_COMMANDS {
            self.ui.button(cx, id).set_visible(cx, sim);
        }
        self.ui.view(cx, ids!(pose)).set_visible(cx, self.page == Page::State);
        self.ui.view(cx, ids!(sensor_tools)).set_visible(cx, self.page == Page::Sensors);
        self.ui.widget(cx, ids!(drop_rate)).set_visible(cx, sim && self.page == Page::Servos);
        let can = sim || shown.connected;
        for id in POWER.map(|(id, _)| id).into_iter().chain(SKILLS.map(|(id, _)| id)).chain(DRIVE.map(|(id, _, _)| id)).chain([ids!(quack) as &[LiveId]]) {
            self.ui.button(cx, id).set_enabled(cx, can);
        }
        for (id, _, _) in EMOTIONS {
            self.ui.button(cx, id).set_enabled(cx, sim);
        }
        for (i, (id, _, _)) in DRIVE.into_iter().enumerate() {
            self.ui.button(cx, id).set_active(cx, (self.keys | self.pads) & 1 << i != 0);
        }
        for (id, on) in [(ids!(balance), self.balance), (ids!(rays), self.rays), (ids!(listen), self.listens)] {
            self.ui.button(cx, id).set_active(cx, on);
        }
        self.ui.button(cx, ids!(listen)).set_enabled(cx, !sim);
        self.ui.button(cx, ids!(picture)).set_enabled(cx, self.saving.is_none());
        if let Some(mut gauges) = self.ui.widget(cx, ids!(gauges)).borrow_mut::<DuckGauges>() {
            gauges.show(cx, self.page, &shown);
        }
    }
}

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.ui.button(cx, id).clicked(actions);
        let tab = |cx: &mut Cx, id: &[LiveId]| self.ui.segmented_control(cx, id).selected(actions);

        if self.ui.button(cx, ids!(estop)).pressed(actions) || clicked(cx, ids!(estop)) {
            self.emergency_stop();
            return;
        }
        for (i, (id, _, _)) in DRIVE.into_iter().enumerate() {
            let button = self.ui.button(cx, id);
            if button.pressed(actions) {
                self.pads |= 1 << i;
                self.drive_due = 0.;
            } else if button.clicked(actions) || button.released(actions) {
                self.pads &= !(1 << i);
            }
        }
        if let Some(&(_, command)) = POWER.iter().chain(&SIM_COMMANDS).find(|(id, _)| clicked(cx, id)) {
            self.send(command);
            if command == UiCmd::Reset {
                self.centre(cx);
            }
        } else if let Some(&(_, skill)) = SKILLS.iter().find(|(id, _)| clicked(cx, id)) {
            self.send(UiCmd::Skill(skill));
        } else if let Some(&(_, emotion, call)) = EMOTIONS.iter().find(|(id, _, _)| clicked(cx, id)) {
            self.send(UiCmd::Express(emotion));
            if let (Some(voice), Some(call)) = (&mut self.voice, call) {
                voice.say(call);
            }
        } else if clicked(cx, ids!(quack)) {
            self.send(UiCmd::Quack);
            if let Some(voice) = self.voice.as_mut().filter(|_| self.source == DuckSource::Sim) {
                voice.say(Call::Quack);
            }
        } else if clicked(cx, ids!(connect)) {
            if self.link.is_some() {
                self.disconnect(cx);
            } else {
                self.connect(cx);
            }
        } else if self.ui.text_input(cx, ids!(host)).returned(actions).is_some() {
            self.connect(cx);
        } else if clicked(cx, ids!(balance)) {
            self.balance = !self.balance;
        } else if clicked(cx, ids!(rays)) {
            self.rays = !self.rays;
        } else if clicked(cx, ids!(listen)) {
            self.listens = !self.listens;
        } else if clicked(cx, ids!(picture)) {
            self.own_notice.clear();
            match self.scene(cx, |cx, scene| scene.capture_eye(cx)) {
                Some(Ok(Some(picture))) => self.save(cx, picture),
                Some(Err(_)) => self.own_notice = "There is no picture yet.".into(),
                _ => {}
            }
        } else if clicked(cx, ids!(centre)) {
            self.centre(cx);
            [0, 4, 7].into_iter().for_each(|first| self.send_pose(cx, first));
        } else if let Some(i) = tab(cx, ids!(source)) {
            self.set_source(cx, if i == 0 { DuckSource::Sim } else { DuckSource::LiveLink });
        } else if let Some(i) = tab(cx, ids!(speed)) {
            self.speed = i.min(SPEEDS.len() - 1);
            self.send(UiCmd::Speed(SPEEDS[self.speed]));
        } else if let Some(i) = tab(cx, ids!(camera)) {
            self.scene(cx, |cx, scene| scene.set_view(cx, View3d::ALL[i.min(4)]));
        } else if let Some(i) = tab(cx, ids!(pages)) {
            self.page = Page::ALL[i.min(2)];
        } else if let Some(i) = tab(cx, ids!(lamp)) {
            self.send(UiCmd::Flashlight(LAMP[i.min(3)]));
        } else if let Some(rate) = self.ui.slider(cx, ids!(drop_rate)).slided(actions) {
            self.send(UiCmd::DropPerMille(rate.clamp(0., 50.) as u16));
        } else if let Some(i) = POSE.iter().position(|id| self.ui.slider(cx, id).slided(actions).is_some()) {
            self.send_pose(cx, i);
        }
        let (balance, rays) = (self.balance, self.rays);
        self.scene(cx, |cx, scene| {
            if (scene.shows_balance, scene.shows_rays) != (balance, rays) {
                scene.show_overlays(cx, balance, rays);
            }
        });

        let of = |cx: &mut Cx, id: &[LiveId]| actions.find_widget_action(self.ui.widget(cx, id).widget_uid());
        let (floor, cable) = (of(cx, ids!(scene)).map(|action| action.cast()), of(cx, ids!(gauges)).map(|action| action.cast()));
        if let (Some(DuckSceneAction::Floor(at)), DuckSource::Sim) = (floor, self.source) {
            self.send(UiCmd::WalkTo(at));
        }
        if let Some(GaugesAction::ToggleServo(id)) = cable {
            self.send(UiCmd::ToggleServo(id));
        }
        self.numbers_due = 0.;
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        makepad_widgets::script_mod(vm);
        scene::script_mod(vm);
        gauges::script_mod(vm);
        ui::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::Startup => {
                self.start(cx);
                self.ui.segmented_control(cx, ids!(speed)).set_selected(cx, self.speed);
                self.frame = cx.new_next_frame();
            }
            Event::LiveEdit => {
                self.ui.segmented_control(cx, ids!(source)).set_selected(cx, self.source as usize);
                self.ui.segmented_control(cx, ids!(speed)).set_selected(cx, self.speed);
            }
            Event::AudioDevices(devices) => cx.use_audio_outputs(&devices.default_output()),
            Event::Signal => {
                if let Some(Some(done)) = self.scene(cx, |cx, scene| scene.take_capture(cx)) {
                    match done {
                        Ok(picture) => self.save(cx, picture),
                        Err(e) => self.own_notice = format!("The picture was not saved: {e:?}"),
                    }
                }
            }
            // Works in the text field too.
            Event::KeyDown(key) if key.key_code == KeyCode::Escape => self.emergency_stop(),
            Event::KeyDown(key) if !cx.text_input_has_focus() && !(key.modifiers.control || key.modifiers.logo || key.modifiers.alt) => {
                if let Some(i) = DRIVE.iter().position(|(_, code, _)| *code == key.key_code) {
                    if self.keys & 1 << i == 0 {
                        self.drive_due = 0.;
                    }
                    self.keys |= 1 << i;
                }
            }
            Event::KeyUp(key) => {
                if let Some(i) = DRIVE.iter().position(|(_, code, _)| *code == key.key_code) {
                    self.keys &= !(1 << i);
                }
            }
            // The key-up would go to another window.
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => self.release_keys(),
            Event::Shutdown => {
                for worker in [self.link.take(), self.sim.take()].into_iter().flatten() {
                    worker.quit();
                }
            }
            _ => {}
        }
        if let Some(frame) = self.frame.is_event(event) {
            self.next_frame(cx, frame.time);
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_keys_add_up_and_cancel() {
        assert_eq!(drive_of(0), [0.; 3]);
        assert_eq!(drive_of(0b01_0001), [FORWARD_M_S, 0., TURN_RAD_S]);
        assert_eq!(drive_of(0b11_1111), [0.; 3]);
    }

    #[test]
    fn a_stop_and_a_fall_are_what_the_badge_says_first() {
        let mut s = DuckSnapshot::new(DuckSource::Sim);
        (s.mode, s.fallen) = (DuckMode::Walk, true);
        assert_eq!(state_word(&s, false).0, "Fallen");
        s.mode = DuckMode::EmergencyStop;
        assert_eq!(state_word(&s, false).0, "E-STOP", "wherever it lies");
        s.stop = Some(StopCause::Fell);
        assert_eq!(state_word(&s, false).0, "Fallen");
        s.source = DuckSource::LiveLink;
        assert_eq!((state_word(&s, false).0, state_word(&s, true).0), ("Offline", "Connecting"), "an old state is not shown as the robot's");
    }
}
