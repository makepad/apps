//! Duck: a simulated MicroDuck and the remote control of a real one, on one screen.
//!
//! Each duck runs on a thread of its own ([`daemon`]). The screen takes the newest snapshot every
//! frame and hands over commands; it waits for neither.
#![cfg_attr(not(test), forbid(unsafe_code))]
pub use makepad_widgets;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, ThreadOptions};
use makepad_widgets::*;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

mod ai;
mod audio;
mod companion;
mod daemon;
mod duck_model;
mod duck_stage;
mod embodied;
mod gamepad;
mod gauges;
mod get_up;
mod home;
mod link;
mod mesh_upload;
mod panel;
mod people;
mod projector;
mod scene;
mod stl_override;
pub mod stream;
#[cfg(test)]
#[path = "../../../../platform/src/test_alloc.rs"]
mod test_alloc;
mod training;
mod types;
mod ui;
mod web_panel;
mod web_remote;
pub mod world;

use ai::frontier::{Asks, PROVIDERS};
use ai::room::{Places, Room};
use ai::voice::{Choice, Mic, ROBOT_QUACKS};
use ai::Brain;
use companion::host::Idle;
use embodied::remote::Remote;
use embodied::MindMode;
use home::{Action, ElvisOrder, Home, HomeEvent, HomeOrder};
use panel::{DuckHome, DuckHomeAction};
use people::People;
use audio::{Meter, Voice};
use daemon::{live, sim::{models_dir, SimTransport}, Worker};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::sim::{FootContact, LinkPose, LINK_POSES};
use gauges::{DuckGauges, GaugesAction, Page};
use get_up::{what_holds, GetUp, Goal, Trouble, Turn};
use link::kind;
use projector::panel::Panel;
use projector::Hold;
use stream::video_router::{FrameRouter, FrameSubscription, StampedFrame};
use scene::{DuckScene, DuckSceneAction, MapNotes, View3d};
use training::panel::Studio;
use types::Feed;

// What the functions of [`world`] and [`stream`] take and give, and what that is made of.
pub use ai::omni;
pub use ai::tools::{Act, Now, Reply};
pub use embodied::frontiers::{FrontierTarget, Frontiers};
pub use audio::Call;
pub use link::{CameraFrame, CameraPose, FrameStamp, PolicySlotInfo, PoseSample, ShortStr, SkillRequest, Telemetry, TofFrame, VideoFrame, TOF_ZONES};
pub use scene::Picture;
pub use types::{DuckSnapshot, DuckSource, Emotion, FallRecoveryBadge, Motion, Notice, OperatorStop, PolicyStatus, SimSpeed, Stick, UiCmd};

app_main!(App);

/// How often a held drive key is repeated, s: well inside the duck's deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How often the numbers change, s: faster could not be read.
const NUMBERS_EVERY: f64 = 0.08;
/// What a held key asks of the simulated duck: forward and sideways (m/s) and turning (rad/s). The
/// robot's walking policy stands still when asked for less than about 0.25 m/s forward, 0.36 back, 0.3
/// to the side or 1.2 rad/s on the spot. All three together, any faster, and it falls.
const SIM_SPEEDS: [f32; 3] = [0.4, 0.3, 1.2];
/// The same of a real robot. It runs that same walking policy, so anything slower would leave it standing. It
/// can fall off a table: drive it on the floor.
const LIVE_SPEEDS: [f32; 3] = [0.4, 0.3, 1.2];

/// The drive pad's keys: button, key, and which way it drives, as shares of the full speeds.
const DRIVE: [(&[LiveId], KeyCode, [f32; 3]); 6] = [
    (ids!(key_w), KeyCode::KeyW, [1., 0., 0.]),
    (ids!(key_s), KeyCode::KeyS, [-1., 0., 0.]),
    (ids!(key_a), KeyCode::KeyA, [0., 1., 0.]),
    (ids!(key_d), KeyCode::KeyD, [0., -1., 0.]),
    (ids!(key_q), KeyCode::KeyQ, [0., 0., 1.]),
    (ids!(key_e), KeyCode::KeyE, [0., 0., -1.]),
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
const LAMP: [[u8; 3]; 4] = [[0; 3], [255, 255, 255], [255, 150, 20], [40, 90, 255]];
pub const LAMP_NAMES: [&str; 4] = ["Off", "White", "Amber", "Blue"];
/// The lamp shines so while an agent from outside is the duck's mind: none of the operator's colours, and not so bright
/// that it would colour what the duck sees.
const MIND_LAMP: [u8; 3] = [110, 0, 74];
/// Why a walk ends where the desk mode begins.
const ONLY_HEAD: &str = "only its head may move now";
/// And where the robot was away.
const LINKED_ANEW: &str = "the robot is linked anew";
/// A second press on the E-STOP button, which says Resume by then, takes the stop back only after this, s.
const RESUMES_AFTER: f64 = 1.;
/// How soon it is lit again where something else has changed it, s.
const MIND_LAMP_EVERY: f64 = 1.;
/// Without sound from the robot's microphone for this long, it is not open, s.
const ROBOT_QUIET: f64 = 0.5;
const SPEEDS: [SimSpeed; 3] = [SimSpeed::Paused, SimSpeed::Quarter, SimSpeed::Full];
/// The pose sliders: four for the head, three for the body, the beak.
const POSE: [&[LiveId]; 8] = [ids!(neck), ids!(nod), ids!(look), ids!(tip), ids!(lift), ids!(bank), ids!(bow), ids!(beak)];

/// The place in the lamp switch for a colour. Any is possible: the nearest one is shown, and Off only
/// for a dark lamp.
fn lamp_index(rgb: [u8; 3]) -> usize {
    let far = |i: &usize| LAMP[*i].iter().zip(rgb).map(|(a, b)| u32::from(a.abs_diff(b)).pow(2)).sum::<u32>();
    if rgb == LAMP[0] { 0 } else { (1..LAMP.len()).min_by_key(far).unwrap_or(0) }
}

/// The name of one of the switch's own colours.
pub fn lamp_name(rgb: [u8; 3]) -> Option<&'static str> {
    LAMP.iter().position(|lamp| *lamp == rgb).map(|i| LAMP_NAMES[i])
}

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

/// The sum of the held keys, each bit one of [`DRIVE`], at the speeds for this duck.
fn drive_of(held: u8, source: DuckSource) -> [f32; 3] {
    let speeds = match source {
        DuckSource::Sim => SIM_SPEEDS,
        DuckSource::LiveLink => LIVE_SPEEDS,
    };
    let mut sum = [0.; 3];
    for (_, (_, _, way)) in DRIVE.iter().enumerate().filter(|(i, _)| held & 1 << i != 0) {
        (0..3).for_each(|axis| sum[axis] += way[axis] * speeds[axis]);
    }
    sum
}

/// The drive keys that are held, each a bit as in [`DRIVE`].
#[derive(Default)]
struct Hands {
    /// On the keyboard, and under a finger.
    keys: u8,
    pads: u8,
    /// What a game controller asks for, m/s and rad/s. A held key goes before it.
    stick: [f32; 3],
    /// The duck was told to drive, and not yet to stand still.
    drives: bool,
    due: f64,
    /// The duck's session that the keys were pressed in.
    session: u32,
}

impl Hands {
    fn held(&self) -> u8 {
        self.keys | self.pads
    }

    /// The operator drives, with whatever it is.
    fn is_driving(&self) -> bool {
        self.held() != 0 || self.stick != [0.; 3]
    }

    fn let_go(&mut self) {
        (self.keys, self.pads, self.stick) = (0, 0, [0.; 3]);
    }

    fn clear(&mut self) {
        self.let_go();
        self.drives = false;
    }

    /// Another robot is linked, or none: its sessions count anew, and no robot answers in session 0.
    fn change_robot(&mut self) {
        *self = Self::default();
    }

    /// Lets go of everything where the duck cannot be driven, and where it is another one or was away:
    /// what was held then must be pressed again. A pad that is disabled meanwhile never tells that
    /// the finger left it. Returns whether it let go.
    fn follow(&mut self, duck: &DuckSnapshot) -> bool {
        let ready = (duck.source == DuckSource::Sim || duck.connected) && duck.operator_stop == OperatorStop::None;
        if ready && duck.session == self.session {
            return false;
        }
        self.session = duck.session;
        self.clear();
        true
    }

    /// What to tell the duck now: the held keys or the stick again and again, and to stand still once after them.
    fn drive(&mut self, now: f64, source: DuckSource) -> Option<Stick> {
        if !self.is_driving() {
            self.due = 0.;
            return std::mem::take(&mut self.drives).then(|| Stick::now([0.; 3], self.session));
        }
        if now < self.due {
            return None;
        }
        (self.drives, self.due) = (true, now + DRIVE_EVERY);
        let speeds = if self.held() != 0 { drive_of(self.held(), source) } else { self.stick };
        Some(Stick::now(speeds, self.session))
    }
}

/// Somebody moves the duck themselves, with keys, a controller or a browser, or an agent is its mind: a
/// behavior that it performs gives way to them.
fn is_taken_over(hands: &Hands, pad: &gamepad::Controller, web_drives: bool, is_agent: bool) -> bool {
    is_agent || hands.is_driving() || pad.is_posing() || web_drives
}

/// The robot's beak follows the speech made here.
#[derive(Default)]
struct BeakSync {
    /// When it is told next; `None` while it is at rest.
    due: Option<f64>,
    /// The robot's session in which it said that it moves no beak: it is not asked again.
    refused: Option<u32>,
}

impl BeakSync {
    /// Whether to tell the beak now. After the speech it is told once more, to close. `settles`: the
    /// robot may still object to something else, which a word to the beak would wipe out.
    fn is_due(&mut self, now: f64, duck: &DuckSnapshot, can: bool, speaks: bool, settles: bool) -> bool {
        if duck.notice == Notice::Refused(kind::BEAK) {
            self.refused = Some(duck.session);
        }
        if !can || self.refused == Some(duck.session) || !speaks && self.due.is_none() {
            self.due = None;
            return false;
        }
        if settles || speaks && self.due.is_some_and(|due| now < due) {
            return false;
        }
        self.due = speaks.then_some(now + DRIVE_EVERY);
        true
    }
}

/// The robot's microphone, as far as it tells.
#[derive(Default)]
struct RobotMic {
    meter: Meter,
    /// When it last told, and in which session of the robot.
    heard: Option<(f64, u32)>,
}

impl RobotMic {
    /// Sound from before a pause or of another session does not count any more.
    fn hear(&mut self, pcm: &[i16], session: u32, now: f64) {
        if self.rms(now).is_none() || self.heard.is_some_and(|(_, of)| of != session) {
            self.meter.clear();
        }
        self.heard = Some((now, session));
        self.meter.hear(audio::rms(pcm.iter().map(|v| f32::from(*v) / 32768.)), pcm.len() as f32 / audio::MIC_RATE);
    }

    /// How loud it is; `None` while it is not open.
    fn rms(&self, now: f64) -> Option<f32> {
        self.heard.filter(|(at, _)| now - at < ROBOT_QUIET).map(|_| self.meter.rms())
    }
}

fn notice_text(notice: Notice, models: &Path, out: &mut String) {
    let _ = match notice {
        Notice::None => Ok(()),
        Notice::NeedsPolicy(skill) => write!(out, "There is no policy for the {} in the models folder.", skill_name(skill)),
        Notice::NoPolicies => write!(out, "No velstand.onnx in {}: the built-in gait walks.", models.display()),
        Notice::Busy(skill) => write!(out, "It is still busy: {}.", skill_name(skill)),
        Notice::Stopped => write!(out, "The duck is stopped and does not move. Click Get Up."),
        Notice::MustStand => write!(out, "He must stand for that. Click Get Up first."),
        Notice::CannotGetUp => write!(out, "It could not get up by itself. Press Reset to put it on its feet."),
        Notice::ServoFault => write!(out, "A servo stopped working, see Status. Click Get Up to try again."),
        Notice::Refused(of) => write!(out, "The robot cannot do that: {}.", match of {
            kind::DRIVE => "driving",
            kind::HEAD => "moving its head",
            kind::BODY_POSE => "posing its body",
            kind::BEAK => "moving its beak",
            kind::SKILL => "this skill",
            kind::FLASHLIGHT => "its lamp",
            kind::QUACK => "quacking",
            kind::SPEAKER => "playing sound",
            _ => "this command",
        }),
        Notice::Connecting => write!(out, "Connecting…"),
        Notice::CannotReach => write!(out, "No answer from the robot. Trying again."),
        Notice::LinkLost => write!(out, "The link was lost. Trying again."),
        Notice::NoState => write!(out, "The robot is there, but does not tell how it is."),
        Notice::WrongProtocol => write!(out, "What answers there does not speak this version of DuckLink."),
    };
}

/// Whether the duck may do that as it is now. On the stock system a policy must be driving it for all but getting up.
fn can_do(skill: SkillRequest, duck: &DuckSnapshot) -> bool {
    !duck.is_bridge || skill == SkillRequest::StandUp || matches!(duck.mode, DuckMode::Stand | DuckMode::Walk)
}

/// The word for what the duck is doing, and its colour.
fn state_word(s: &DuckSnapshot, linked: bool) -> (&'static str, Vec4f) {
    const QUIET: Vec4f = Vec4f { x: 0.66, y: 0.73, z: 0.75, w: 1. };
    const GOOD: Vec4f = Vec4f { x: 0.35, y: 0.88, z: 0.72, w: 1. };
    const BUSY: Vec4f = Vec4f { x: 0.99, y: 0.76, z: 0.36, w: 1. };
    const BAD: Vec4f = Vec4f { x: 1., y: 0.50, z: 0.44, w: 1. };
    match s.mode {
        // Before all else: a stop that the robot may not know of.
        _ if s.operator_stop == OperatorStop::Unsent => ("Stop unsent", BAD),
        _ if s.operator_stop == OperatorStop::Unconfirmed => ("Stopping?", BAD),
        _ if s.source == DuckSource::LiveLink && !s.connected => (if linked { "Connecting" } else { "Offline" }, QUIET),
        _ if s.operator_stop == OperatorStop::Holds => ("E-STOP", BAD),
        // The brain stops for more than the red button: say what for.
        DuckMode::EmergencyStop => (match (s.stop, Trouble::of(s)) {
            (Some(StopCause::Fell), _) => "Fallen",
            (None, Some(trouble)) if trouble.is_fall() => "Fallen",
            (None, Some(trouble)) if !trouble.is_stop() => "Fault",
            (None | Some(StopCause::Requested), _) => "E-STOP",
            (Some(_), _) => "Fault",
        }, BAD),
        _ if s.recovery == FallRecoveryBadge::Falling => ("Falling", BAD),
        _ if s.recovery.is_getting_up() => ("Getting up", BUSY),
        _ if s.fallen => ("Fallen", BAD),
        _ if s.recovery == FallRecoveryBadge::Limp => ("Limp", BUSY),
        DuckMode::Limp => ("Limp", BUSY),
        DuckMode::Walk => ("Walk", GOOD),
        DuckMode::Stand => ("Stand", GOOD),
        DuckMode::Idle => ("Idle", QUIET),
    }
}

/// Whether the duck uses more than its head, its beak and its lights for this. In the desk mode it is on a
/// charger or near an edge, and nobody may ask that of it.
fn leaves_desk(command: UiCmd) -> bool {
    match command.unscoped() {
        UiCmd::Drive(stick) => stick.speeds != [0.; 3],
        // With its joints on it stands up.
        UiCmd::Enable | UiCmd::WalkTo(_) | UiCmd::Skill(_) | UiCmd::BodyPose(_) => true,
        _ => false,
    }
}

/// Both ducks, by one look at each in a frame. What may be done, for whom it is done, who speaks and what the screen
/// shows all come from this: with a second look a robot could be back in a new session between them, and do what was
/// allowed in the last one.
#[derive(Clone, Copy, Default)]
struct Ducks {
    sim: Option<DuckSnapshot>,
    robot: Option<DuckSnapshot>,
    /// An emergency stop was asked for that these snapshots may not tell of yet.
    stop_asked: [bool; 2],
}

impl Ducks {
    fn look(sim: Option<&mut Worker>, link: Option<&mut Worker>) -> Self {
        // The stop first: a worker that takes it in between tells of it in its snapshot.
        let look = |duck: Option<&mut Worker>| duck.map_or((false, None), |duck| (duck.is_stop_asked(), Some(*duck.latest())));
        let ((sim_stop, sim), (robot_stop, robot)) = (look(sim), look(link));
        Self { sim, robot, stop_asked: [sim_stop, robot_stop] }
    }

    fn of(&self, source: DuckSource) -> Option<&DuckSnapshot> {
        match source {
            DuckSource::Sim => self.sim.as_ref(),
            DuckSource::LiveLink => self.robot.as_ref(),
        }
    }

    /// The session that the robot is in, or `None` while it is away.
    fn session(&self) -> Option<u32> {
        self.robot.as_ref().filter(|robot| robot.connected).map(|robot| robot.session)
    }

    /// The operator stopped that duck and has not taken it back. A stop does not wait for the next frame, so `worker`
    /// is asked for one that came since.
    fn is_stopped(&self, source: DuckSource, worker: Option<&Worker>) -> bool {
        self.stop_asked[source as usize] || worker.is_some_and(Worker::is_stop_asked) || self.of(source).is_some_and(|duck| duck.operator_stop != OperatorStop::None)
    }

    /// What is said comes from the robot's own loudspeaker.
    fn robot_speaks(&self, source: DuckSource) -> bool {
        source == DuckSource::LiveLink && self.robot.as_ref().is_some_and(|robot| robot.connected && robot.has_speaker)
    }
}

/// How freely the simulated duck and the robot each may move, as the operator has last set it.
struct Freedom {
    /// A click on the floor sends it there.
    goes: [bool; 2],
    idle: [Idle; 2],
    /// The robot's session that this was set in.
    session: Option<u32>,
}

impl Default for Freedom {
    fn default() -> Self {
        Self { goes: [true, false], idle: [Idle::Full; 2], session: None }
    }
}

impl Freedom {
    /// A robot that is linked anew may stand somewhere else now: no click on the floor sends it off. How it lives
    /// stays as it was set.
    /// `session`: the one it is in, or `None` while it is away. Returns whether it is another one.
    fn follow(&mut self, session: Option<u32>) -> bool {
        let is_new = session.is_some() && session != self.session;
        if is_new {
            self.restrain();
            self.session = session;
        }
        is_new
    }

    fn restrain(&mut self) {
        let robot = DuckSource::LiveLink as usize;
        (self.goes[robot], self.session) = (false, None);
    }
}

/// The robot's address as it was typed last, in [`data_dir`].
const LAST_HOST: &str = "last_host.txt";

/// Where the duck keeps whom and what it knows: people, places and the home.
fn memory_dir() -> PathBuf {
    makepad_widgets::makepad_platform::home::makepad_home().join("duck")
}

fn data_dir() -> Option<PathBuf> {
    makepad_widgets::makepad_platform::home::app_data_dir("duck")
}

fn save_picture(dir: PathBuf, picture: Picture) -> Result<String, String> {
    let png = Cx::encode_rgba_as_png(picture.width as u32, picture.height as u32, &picture.rgba)?;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let name = format!("duck-eye-{}.png", since.as_millis());
    // It shows somebody's home.
    home::store::save_bytes(&dir, &name, &png)?;
    Ok(format!("Picture: {}", dir.join(name).display()))
}

/// The pictures of a robot's link, for the screen.
struct Eye {
    pictures: FrameSubscription,
    /// The robot's session that the picture on the screen is of, or 0.
    session: u32,
}

/// What becomes of the picture on the screen.
enum Look {
    Stays,
    Goes,
    New(Arc<StampedFrame>),
}

impl Eye {
    /// `session` is the one the robot is in now, or `None` while it is away. It can be back in a new one
    /// before anybody saw that it was away; its picture from before goes all the same.
    fn look(&mut self, session: Option<u32>) -> Look {
        let picture = self.pictures.take().filter(|picture| Some(picture.session) == session);
        if let Some(picture) = picture {
            self.session = picture.session;
            return Look::New(picture);
        }
        if session == Some(self.session) { Look::Stays } else { Look::Goes }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live] ui: WidgetRef,
    #[rust] sim: Option<Worker>,
    #[rust] link: Option<Worker>,
    /// What the robot sees. A clone of its pictures serves anybody else who looks.
    #[rust] eye: Option<Eye>,
    /// Links that were left and still stop their robots.
    #[rust] leaving: Vec<Worker>,
    #[rust] source: DuckSource,
    #[rust(DuckSnapshot::new(DuckSource::Sim))] shown: DuckSnapshot,
    /// The simulated duck as it stood at first.
    #[rust] standing: Option<([LinkPose; LINK_POSES], [FootContact; 8], bool)>,
    /// Where the policies are looked for.
    #[rust(models_dir())] models: PathBuf,
    #[rust] voice: Option<Voice>,
    #[rust] hands: Hands,
    #[rust] pad: gamepad::Pad,
    #[rust] host: String,
    /// The robot that was left while an emergency stop was on, and how far that had come.
    #[rust] left_stopped: Option<(String, OperatorStop)>,
    /// The duck shown is on its way up, or out of a stop.
    #[rust] get_up: Option<GetUp>,
    /// When the emergency stop was last asked for.
    #[rust] stopped_at: Option<f64>,
    /// The app ends as soon as the link has stopped its robot.
    #[rust] closes: bool,
    #[rust] numbers_due: f64,
    #[rust] page: Page,
    #[rust] panel: Option<Panel>,
    /// The slide that the model waits for.
    #[rust] ai_slide: Option<u64>,
    /// One of these pages is shown instead of one of the gauges'.
    #[rust] ai_page: bool,
    #[rust] home_page: bool,
    #[rust] ai: Brain,
    /// Since the start; for the model's movements, which frames alone do not drive.
    #[rust(std::time::Instant::now())] clock: std::time::Instant,
    /// The next picture of the head camera is to be saved.
    #[rust] saves_picture: bool,
    #[rust] beak: BeakSync,
    /// Whose picture the GPU was asked for, if it is the model's.
    #[rust] ai_capture: Option<u64>,
    /// The way in for an agent, closed until the operator opens it.
    #[rust] remote: Option<Remote>,
    /// The picture that the GPU was asked for is the agent's as well.
    #[rust] mind_capture: bool,
    /// The lamp as the operator wants it, while it shines for an agent, and when it is lit again at the soonest.
    #[rust] own_lamp: Option<([u8; 3], f64)>,
    /// Frames for which the conversation is still scrolled to its end.
    #[rust] ai_scrolls: u8,
    #[rust(2usize)] speed: usize,
    #[rust(true)] balance: bool,
    #[rust] rays: bool,
    #[rust] listens: bool,
    /// Only close the mic on leaving Omni if selecting that mode opened it.
    #[rust] omni_mic: bool,
    /// The map of the room is drawn.
    #[rust(true)] maps: bool,
    #[rust] may: Freedom,
    /// As they were at the start of this frame.
    #[rust] ducks: Ducks,
    #[rust] home_events: Vec<HomeEvent>,
    #[rust] robot_mic: RobotMic,
    #[rust] frame: NextFrame,
    #[rust] saving: Option<TaskHandle<Result<String, String>>>,
    /// The chosen voice is being kept, and the newest choice that is to be kept after it.
    #[rust] keeping_voice: Option<TaskHandle<Result<(), String>>>,
    #[rust] unkept_voice: Option<String>,
    /// What the screen itself has to say, before the duck's own notice.
    #[rust] own_notice: String,
    #[rust] words: String,
    /// Behaviors that are written as scripts and learned.
    #[rust] studio: Option<Studio>,
    /// The remote in browsers.
    #[rust] web: web_panel::Web,
}

impl App {
    /// Selects a new full-duplex session, or resumes the local voice pipeline.
    pub fn attach_omni(&mut self, transport: Option<Box<dyn omni::OmniTransport>>) {
        self.ai.attach_omni(transport, self.voice.as_mut());
    }

    fn start(&mut self, cx: &mut Cx) {
        let (voice, mut synth) = Voice::new();
        let level = voice.level.clone();
        self.voice = Some(voice);
        let (panel, mut music) = Panel::new();
        panel.start(cx, &self.ui);
        self.panel = Some(panel);
        cx.audio_output(0, move |info, out| {
            synth.fill(info.sample_rate as f32, out);
            music.mix(info.sample_rate as f32, out);
        });
        let models = self.models.clone();
        let sim = Worker::spawn(&cx.thread_spawner(), "duck-sim", DuckSource::Sim, move |ends| match SimTransport::new(level, models) {
            Ok(sim) => sim.run(ends),
            Err(e) => error!("the simulated duck cannot start: {e:?}"),
        });
        match sim {
            Ok(sim) => self.sim = Some(sim),
            Err(e) => self.own_notice = format!("The simulator cannot start: {e}"),
        }
        match Studio::start(&cx.thread_spawner()) {
            Ok(studio) => self.studio = Some(studio),
            Err(e) => error!("the trainer cannot start: {e}"),
        }
        self.wake_ai(cx);
        self.ai.mouth.choice.load(&memory_dir());
        self.ai.mouth.choice.settle(&makepad_ai_hub::speech::weights::kokoro_voices());
        self.ai.mind.borrow_mut().clean_up();
        self.remote = Some(Remote::open(cx, self.ai.mind.clone(), self.clock));
        self.start_web();
        if let Some(host) = data_dir().and_then(|dir| std::fs::read_to_string(dir.join(LAST_HOST)).ok()) {
            self.ui.widget(cx, ids!(host)).set_text(cx, host.trim());
        }
    }

    /// Gives the brain its memory, its map and its home. What cannot start is missed only where it is used.
    fn wake_ai(&mut self, cx: &mut Cx) {
        let (dir, spawner, wake) = (memory_dir(), cx.thread_spawner(), self.ai.wake.clone());
        let missed = |what: &str, e: &dyn std::fmt::Display| error!("{what} cannot start: {e}");
        self.ai.people = People::spawn(&spawner, dir.join("people.json"), wake.clone()).map_err(|e| missed("the memory for people", &e)).ok();
        self.ai.home = Home::spawn(&spawner, dir.clone(), wake).map_err(|e| missed("the smart home", &e)).ok();
        let world = world::World::spawn(&spawner, Room::config(), Arc::new(world::hub_client::AiHub::default()));
        self.ai.room = world.map_err(|e| missed("the map of the room", &e)).ok().map(|world| Room::new(world, Places::spawn(&spawner, dir)));
        self.ai.companion.idle = self.may.idle[self.source as usize];
    }

    fn worker(&mut self) -> Option<&mut Worker> {
        match self.source {
            DuckSource::Sim => self.sim.as_mut(),
            DuckSource::LiveLink => self.link.as_mut(),
        }
    }

    /// The duck shown is stopped, as far as this frame knows.
    fn is_stopped(&self) -> bool {
        let worker = match self.source {
            DuckSource::Sim => self.sim.as_ref(),
            DuckSource::LiveLink => self.link.as_ref(),
        };
        self.ducks.is_stopped(self.source, worker)
    }

    /// A robot can be away between a click and its thread, so a movement is for the session on the screen.
    fn send(&mut self, command: UiCmd) {
        self.own_notice.clear();
        if matches!(command, UiCmd::Relax | UiCmd::Reset | UiCmd::LoadModels) {
            self.get_up = None;
        }
        if self.ai.companion.is_docked() && leaves_desk(command) {
            self.own_notice = "He is on his charger: only his head moves.".into();
            return;
        }
        self.pass(command);
    }

    /// What the duck does by itself is sent without a word on the screen.
    fn pass(&mut self, command: UiCmd) {
        if command == UiCmd::Hush {
            // Coalesce barge-in and local playback cancellation before the next speaker handoff.
            self.ai.mouth.hushes_robot |= self.ai.mouth.robot_speaks;
            return;
        }
        if self.ai.companion.is_docked() && leaves_desk(command) {
            return;
        }
        let command = if self.source == DuckSource::LiveLink { command.scoped(self.shown.session) } else { command };
        if self.source == DuckSource::LiveLink && command.unscoped() == UiCmd::Quack {
            self.ai.ears.deafen_robot(ROBOT_QUACKS);
        }
        // Whoever relaxes the duck wants it to lie still.
        if command == UiCmd::Relax {
            self.ai.companion.end_animate();
        }
        if let Some(worker) = self.worker() {
            worker.send(command);
        }
    }

    /// The duck shown is stopped by somebody or something, and the button in the corner takes that back.
    fn needs_resume(&self) -> bool {
        let sim = self.source == DuckSource::Sim;
        let was_left = !sim && self.link.is_none() && self.left_stopped.is_some();
        self.is_stopped() || was_left || (sim || self.shown.connected) && self.shown.mode == DuckMode::EmergencyStop
    }

    /// The operator wants the duck shown out of its stop and up, whatever it does now. This alone takes an emergency
    /// stop back.
    fn get_up(&mut self, cx: &mut Cx, goal: Goal) {
        let at = self.clock.elapsed().as_secs_f64();
        self.own_notice.clear();
        if let Some(up) = &mut self.get_up {
            return up.aim(goal);
        }
        self.ai.yield_walk(at);
        let was_stopped = self.needs_resume();
        if self.source == DuckSource::LiveLink {
            self.left_stopped = None;
            if let Some(link) = &mut self.link {
                link.clear_stop();
            }
            if !self.shown.connected {
                let cleared = if was_stopped { "The stop is cleared. " } else { "" };
                self.own_notice = format!("{cleared}Elvis is not connected yet: click Get Up when he is.");
                return;
            }
        } else if SPEEDS[self.speed] == SimSpeed::Paused {
            self.speed = SPEEDS.len() - 1;
            self.ui.segmented_control(cx, ids!(speed)).set_selected(cx, self.speed);
            self.pass(UiCmd::Speed(SPEEDS[self.speed]));
        }
        self.get_up = Some(GetUp::new(goal, &self.shown, at));
    }

    /// Takes the next step on the duck's way up, if it is on one.
    fn help_up(&mut self, cx: &mut Cx) {
        let Some(mut up) = self.get_up.take() else { return };
        let at = self.clock.elapsed().as_secs_f64();
        // What it does by itself would hide what the robot objects to.
        self.ai.companion.hold_idle(at);
        match up.tick(at, &self.shown) {
            Turn::Wait => self.get_up = Some(up),
            Turn::Send(command) => {
                self.pass(command);
                if command == UiCmd::Reset {
                    self.centre(cx);
                    self.own_notice = "The simulator put him back on his feet: no policy that gets up from the floor is loaded.".into();
                }
                self.get_up = Some(up);
            }
            Turn::Done(skill) => skill.into_iter().for_each(|skill| self.pass(UiCmd::Skill(skill))),
            Turn::Failed(why) => self.own_notice = why,
        }
    }

    /// A skill that was clicked. A duck that only holds itself stands up for it first.
    fn ask_skill(&mut self, cx: &mut Cx, skill: SkillRequest) {
        match self.shown.mode {
            _ if skill == SkillRequest::StandUp => self.get_up(cx, Goal::Stand),
            _ if self.needs_resume() || self.shown.fallen || !self.shown.mode.has_torque() => self.own_notice = "He must stand for that. Click Get Up first.".into(),
            DuckMode::Idle => self.get_up(cx, Goal::Do(skill)),
            _ => self.send(UiCmd::Skill(skill)),
        }
    }

    /// Lets the duck live by itself, or takes that back.
    fn toggle_animate(&mut self) {
        self.own_notice.clear();
        if self.ai.companion.is_animated() {
            if self.ai.companion.end_animate() {
                self.pass(UiCmd::Drive(Stick::now([0.; 3], self.shown.session)));
            }
            return;
        }
        if self.ai.mind.borrow().is_agent() {
            self.own_notice = "An agent is Elvis's mind now. Press Take back first, then Animate.".into();
            return;
        }
        if self.is_duck_hidden() {
            self.own_notice = "Go back to Live first: nobody lets a duck loose that cannot be seen.".into();
            return;
        }
        let duck = self.shown;
        let now = self.now(&duck, self.is_stopped());
        if let Err(why) = self.ai.companion.animate(&now) {
            self.own_notice = why.into();
        }
    }

    /// Stops both ducks: whoever presses it does not look first at which one is shown.
    fn emergency_stop(&mut self) {
        (self.get_up, self.stopped_at) = (None, Some(self.clock.elapsed().as_secs_f64()));
        self.hands.clear();
        self.stop_web();
        for worker in [&mut self.sim, &mut self.link].into_iter().flatten() {
            worker.emergency_stop();
        }
        self.ducks.stop_asked = [true; 2];
        self.studio.iter_mut().for_each(Studio::stop);
        self.ai.on_estop(self.voice.as_mut());
        self.panel.iter_mut().for_each(Panel::silence);
        self.beak.due = None;
    }

    /// Ends the model's turn.
    fn interrupt_ai(&mut self) {
        if self.ai.cancel(self.voice.as_mut()) {
            self.send(UiCmd::Drive(Stick::now([0.; 3], 0)));
        }
    }

    /// Ends the model's turn, and what was said for it, before the duck it moves is another one.
    fn part_ai(&mut self) {
        self.forget_motions();
        if self.ai.change_duck(self.voice.as_mut()) {
            self.send(UiCmd::Drive(Stick::now([0.; 3], 0)));
        }
        // While it still is this one's.
        self.light_mind();
    }

    /// The operator chooses who thinks for the duck.
    fn choose_mind(&mut self, cx: &mut Cx, mode: MindMode) {
        self.own_notice.clear();
        if mode == MindMode::OmniDuplex && !self.ai.omni_attached() {
            match omni::HubOmniTransport::new(self.ai.wake.clone()) {
                Ok(transport) => self.attach_omni(Some(Box::new(transport))),
                Err(why) => {
                    self.own_notice = format!("Omni Voice could not start: {why}");
                    return;
                }
            }
        }
        if mode != MindMode::OmniDuplex {
            if self.omni_mic {
                self.listen(cx, Mic::Off);
            }
            if self.ai.omni_attached() {
                self.attach_omni(None);
            }
        }
        self.ai.choose_mind(mode, self.clock.elapsed().as_secs_f64(), self.voice.as_mut());
        if mode == MindMode::OmniDuplex && self.ai.ears.mic == Mic::Off {
            self.listen(cx, Mic::Open);
            self.omni_mic = true;
        }
        self.light_mind();
    }

    /// Lights the lamp while an agent is the duck's mind, so that everybody near it sees that, and puts it back after.
    fn light_mind(&mut self) {
        let (is_agent, at) = (self.ai.mind.borrow().is_agent(), self.clock.elapsed().as_secs_f64());
        let (lamp, notice) = (self.shown.flashlight_rgb, self.shown.notice);
        match &mut self.own_lamp {
            None if is_agent => {
                // A dance may have lit it in its own colours.
                self.own_lamp = Some((self.ai.companion.give_lamp().unwrap_or(lamp), at + MIND_LAMP_EVERY));
                self.pass(UiCmd::Flashlight(MIND_LAMP));
            }
            Some((own, _)) if !is_agent => {
                let own = *own;
                self.own_lamp = None;
                self.pass(UiCmd::Flashlight(own));
            }
            // It may have none.
            Some((_, due)) if lamp != MIND_LAMP && at >= *due && notice != Notice::Refused(kind::FLASHLIGHT) => {
                *due = at + MIND_LAMP_EVERY;
                self.pass(UiCmd::Flashlight(MIND_LAMP));
            }
            _ => {}
        }
    }

    /// Lights the lamp as the operator wants it, or keeps that until no agent is there.
    fn set_lamp(&mut self, rgb: [u8; 3]) {
        match &mut self.own_lamp {
            Some((own, _)) => {
                *own = rgb;
                self.own_notice = "The lamp shows that an agent is Elvis's mind. Yours comes back after it.".into();
            }
            None => self.send(UiCmd::Flashlight(rgb)),
        }
    }

    /// Takes the picture that an agent waits for. `is_new`: the robot has just sent one; an older one would not do.
    fn capture_for_mind(&mut self, cx: &mut Cx, is_new: bool) {
        if !self.ai.mind.borrow().wants_picture() || self.source == DuckSource::LiveLink && !is_new {
            return;
        }
        // One that is under way was asked for before: this one comes after it.
        let taken = self.scene(cx, |cx, scene| (!scene.is_capturing()).then(|| scene.capture_eye(cx))).flatten();
        match taken {
            None => {}
            Some(Ok(picture)) => {
                self.ai.mind.borrow_mut().picture_is_coming();
                match picture {
                    Some(picture) => self.show_mind(cx, picture),
                    None => self.mind_capture = true,
                }
            }
            Some(Err(_)) => self.ai.mind.borrow_mut().lose_picture("the camera has no picture yet"),
        }
    }

    /// Answers the agent's requests that have waited long enough.
    fn answer_mind(&mut self) {
        self.ai.mind.borrow_mut().answer_waiting(self.clock.elapsed().as_secs_f64());
        if let Some(remote) = &mut self.remote {
            remote.answer();
        }
    }

    /// Writes a picture down for the agent, away from the screen's thread.
    fn show_mind(&mut self, cx: &mut Cx, picture: Picture) {
        let mut mind = self.ai.mind.borrow_mut();
        let Some((slot, wide)) = mind.place_picture() else { return };
        let seq = slot.seq;
        match cx.task_pool().submit(Class::Interactive, move || slot.write(picture, wide)) {
            Ok(task) => mind.picture_is_written(seq, task),
            Err(e) => mind.lose_picture(&format!("{e:?}")),
        }
    }

    /// Drops what still waits to move the duck shown, before it is another one or was away.
    fn forget_motions(&mut self) {
        self.beak.due = None;
        if let Some(worker) = self.worker() {
            worker.forget_motions();
        }
    }

    /// Takes the newest state of the duck shown. Call it before [`Self::run_ai`]: a link goes down and
    /// comes back by itself, and what the model was asked before that counts no more.
    fn follow_duck(&mut self) {
        self.ducks = Ducks::look(self.sim.as_mut(), self.link.as_mut());
        let shown = self.ducks.of(self.source).copied();
        if self.may.follow(self.ducks.session()) && self.source == DuckSource::LiveLink {
            self.ai.stop_walking(LINKED_ANEW);
        }
        match shown.filter(|snapshot| snapshot.step > 0) {
            // Without a link, or before its thread has published, a standing duck is shown, not what the
            // duck before it last did.
            None => {
                self.shown = DuckSnapshot::new(self.source);
                if let Some((poses, contacts, is_stock_body)) = self.standing {
                    (self.shown.link_poses, self.shown.foot_contacts, self.shown.is_stock_body) = (poses, contacts, is_stock_body);
                }
            }
            Some(snapshot) => {
                self.standing.get_or_insert((snapshot.link_poses, snapshot.foot_contacts, snapshot.is_stock_body));
                self.shown = snapshot;
            }
        }
        // Before anything is sent, which would hand over what waits.
        if self.hands.follow(&self.shown) {
            self.stop_web();
            self.forget_motions();
        }
        if self.ai.follow(&self.shown, self.voice.as_mut()) {
            self.send(UiCmd::Drive(Stick::now([0.; 3], 0)));
        }
    }

    fn ask_ai(&mut self, cx: &mut Cx, look: bool) {
        let input = self.ui.text_input(cx, ids!(ai_text));
        let text = input.text();
        if self.studio.as_mut().is_some_and(|studio| studio.obey(&text)) {
            return input.set_text(cx, "");
        }
        if self.ai.ask_at(self.clock.elapsed().as_secs_f64(), &text, look, self.voice.as_mut()) {
            self.send(UiCmd::Drive(Stick::now([0.; 3], 0)));
        }
        input.set_text(cx, "");
    }

    /// Opens the microphone, or closes it. Whoever talks is not talked over.
    fn listen(&mut self, cx: &mut Cx, mic: Mic) {
        self.omni_mic = false;
        // What came since the last frame was heard before the key was pressed, or let go.
        self.hear_robot();
        if mic == Mic::Off {
            return self.ai.ears.release(cx);
        }
        self.ai.mouth.hush(self.voice.as_mut());
        let wake = self.ai.wake.clone();
        self.ai.ears.open(cx, mic, &wake);
        // Continuous voice bypasses the legacy utterance and identity pipeline.
        if self.ai.omni_active() { return }
        // Whoever talks next is to be known, and answered, at once.
        if let Some(people) = &mut self.ai.people {
            people.prepare();
        }
        self.ai.prime();
    }

    /// Lets the model go on, and does what it asks for.
    fn run_ai(&mut self, cx: &mut Cx) {
        let stopped = self.is_stopped();
        let Some(mut voice) = self.voice.take() else { return };
        self.ai.may_walk = self.may.goes[self.source as usize];
        self.ai.mouth.speak_through(self.ducks.robot_speaks(self.source), &mut voice);
        self.ai.mouth.robot_sounds = self.link.as_ref().is_some_and(Worker::is_speaking);
        let duck = self.shown;
        let now = self.now(&duck, stopped);
        if self.is_duck_hidden() {
            // Nothing walks by itself that cannot be seen.
            self.ai.companion.hold_idle(now.at);
        }
        self.ai.tick(&now, &mut voice);
        self.voice = Some(voice);
        if self.omni_mic && !self.ai.omni_attached() {
            self.listen(cx, Mic::Off);
        }
        if let Some(why) = self.ai.notice.take() {
            self.own_notice = why;
        }
        let idles = self.ai.companion.idles();
        let mut acts = std::mem::take(&mut self.ai.acts);
        for act in acts.drain(..) {
            match act {
                // The controller holds the head: what the duck wants to do with it is where that begins.
                Act::Send(command) if self.pad.holds(command) => {
                    if !idles {
                        self.show_pose(cx, command);
                    }
                }
                Act::Send(command) if idles => self.pass(command),
                Act::Send(command) => {
                    self.send(command);
                    self.show_pose(cx, command);
                }
                Act::Call(call) => _ = self.voice.as_mut().map(|voice| voice.say(call)),
                Act::Look => {
                    let id = self.ai.begin_capture();
                    self.capture_for_ai(cx, id);
                }
                Act::Say(text) => {
                    let wake = self.ai.wake.clone();
                    self.ai.mouth.say(&text, &wake);
                }
                Act::Quick(reply) => {
                    let wake = self.ai.wake.clone();
                    self.ai.mouth.say_quick(&reply, self.voice.as_mut(), &wake);
                }
                Act::EmergencyStop => self.emergency_stop(),
                Act::Project(content) => self.ai_slide = self.panel.as_mut().map(|panel| panel.project(cx, &self.ui, content)),
                Act::ClearProjector => _ = self.panel.as_mut().map(|panel| panel.show.borrow_mut().projector.clear()),
            }
        }
        self.speak_on_robot();
        // Its room is used again, unless something was asked for meanwhile.
        if self.ai.acts.is_empty() {
            self.ai.acts = acts;
        }
    }

    /// The duck and what surrounds it, as they are in this frame.
    fn now<'a>(&self, duck: &'a DuckSnapshot, stopped: bool) -> Now<'a> {
        Now {
            at: self.clock.elapsed().as_secs_f64(),
            duck,
            stopped,
            paused: self.source == DuckSource::Sim && SPEEDS[self.speed] == SimSpeed::Paused,
            hands: self.hands.is_driving() || self.web_drives(),
            sees: self.ai.sees,
            mute: None,
            docked: self.ai.companion.is_docked(),
        }
    }

    /// Hands over what the robot is to say with its own loudspeaker.
    fn speak_on_robot(&mut self) {
        self.ai.cover_own_voice(self.link.as_ref().is_some_and(Worker::is_speaking), self.voice.as_ref());
        let mouth = &mut self.ai.mouth;
        if self.ai.ears.mic == Mic::Held && !mouth.for_robot.is_empty() {
            // Whoever talks is not talked over, and its microphones would hear it.
            mouth.hush(self.voice.as_mut());
        }
        // Without a link it waits, as the mouth counts it, until the mouth is told of another loudspeaker.
        let (Some(link), Some(robot)) = (&mut self.link, &self.ducks.robot) else { return };
        let (hushes, pcm) = (std::mem::take(&mut mouth.hushes_robot), std::mem::take(&mut mouth.for_robot));
        if hushes {
            link.hush_speaker();
        }
        if !pcm.is_empty() {
            match link.speak(pcm, robot) {
                Ok(()) => mouth.robot_took(),
                // Much is on its way to it already: this goes with the next frames.
                Err(pcm) => mouth.for_robot = if mouth.robot_speaks { pcm } else { Vec::new() },
            }
        }
    }

    /// Sends the duck to a point of the floor, through the map of the room.
    fn go_to(&mut self, at: [f32; 2]) {
        let stopped = self.is_stopped();
        let duck = self.shown;
        let now = self.now(&duck, stopped);
        self.own_notice = match self.ai.go_to_floor(at, &now) {
            Ok(()) => String::new(),
            Err(why) => format!("It does not go there: {why}."),
        };
    }

    /// Sets how the duck lives when nobody wants anything of it.
    fn set_idle(&mut self, idle: Idle) {
        self.may.idle[self.source as usize] = idle;
        self.ai.companion.idle = idle;
        if self.ai.companion.is_docked() {
            self.ai.stop_walking(ONLY_HEAD);
            self.pass(UiCmd::Drive(Stick::now([0.; 3], 0)));
        }
    }

    /// What the home has to tell, and what it wants of the duck.
    fn run_home(&mut self) {
        let mut events = std::mem::take(&mut self.home_events);
        if let Some(home) = &mut self.ai.home {
            home.poll(&mut events);
        }
        if let Some(why) = self.ai.room.as_mut().and_then(|room| room.places.trouble.take()) {
            self.own_notice = why;
        }
        for event in events.drain(..) {
            match event {
                HomeEvent::Changed => {}
                HomeEvent::Failed(why) => {
                    self.own_notice.clone_from(&why);
                    self.ai.tell(why);
                }
                HomeEvent::Paired(backend, count) => self.own_notice = format!("{} is paired: {count} lights.", backend.name()),
                HomeEvent::Elvis(order) => self.obey_home(order),
            }
        }
        self.home_events = events;
    }

    fn obey_home(&mut self, order: ElvisOrder) {
        let mut feel = |emotion| if self.source == DuckSource::Sim { self.pass(UiCmd::Express(emotion)) };
        match order {
            ElvisOrder::Lamp(rgb) => self.set_lamp(rgb),
            ElvisOrder::Dance => self.ai.begin_dance(),
            ElvisOrder::Sleep => feel(Emotion::Sleepy),
            ElvisOrder::Wake => feel(Emotion::Happy),
            ElvisOrder::ShowMovie(_) => self.ai.tell("My projector is ready. Tell me what the movie is about, and I make you one!".into()),
        }
    }

    fn press_home(&mut self, action: DuckHomeAction) {
        let source = self.source;
        let (Some(home), Some(room), true) = (&mut self.ai.home, &mut self.ai.room, self.ai.people.is_some()) else {
            self.own_notice = "A part of the duck's memory did not start.".into();
            return;
        };
        let told = match action {
            DuckHomeAction::None => return,
            DuckHomeAction::Scene(name) => match home.order(&HomeOrder::Scene(name.into())) {
                Ok(says) => return self.ai.tell(says),
                Err(why) => Err(why),
            },
            DuckHomeAction::Room(target, on) => home.order(&HomeOrder::Set { target, action: if on { Action::On } else { Action::Off }, level: None, color: None }).map(|_| String::new()),
            DuckHomeAction::Switch(id, on) => { home.set(&id, on, None, None); return }
            DuckHomeAction::Level(id, level) => { home.set(&id, level > 0., Some(level), None); return }
            DuckHomeAction::Color(id, rgb) => { home.set(&id, true, None, Some(rgb)); return }
            DuckHomeAction::Enable(backend, on) => { home.set_enabled(backend, on); return }
            DuckHomeAction::Address(address) => { home.set_hue_address(&address); return }
            DuckHomeAction::Pair(address) => {
                let is_new = address != home.view().hue_address;
                home.pair_hue(is_new.then_some(address.as_str()));
                Ok("Press the round button on the Hue bridge within half a minute.".into())
            }
            DuckHomeAction::SavePlace(name) => room.save_place(&name, &self.shown).map(|name| format!("This place is called \"{name}\" now.")),
            DuckHomeAction::ForgetPlace(name) => room.places.forget(&name, source).map(|()| String::new()),
            DuckHomeAction::ForgetPerson(name) => { self.ai.forget_person(&name); return }
            DuckHomeAction::GoTo(name) => { self.ai.talk.go_to(name); return }
        };
        self.own_notice = told.unwrap_or_else(|why| why);
    }

    /// The map of the room and where the duck goes, for the 3D view.
    fn show_map(&mut self, cx: &mut Cx) {
        let Some(mut room) = self.ai.room.take() else { return };
        let knows = room.knows_duck(&self.shown);
        let (mesh, shift, goal, places) = room.drawing(&self.shown);
        let mut places = places.of(self.source).map(|place| (place.name.as_str(), place.at, place.is_sure));
        let mesh = Some(mesh).filter(|_| self.maps && knows);
        self.scene(cx, |cx, scene| scene.show_map(cx, mesh, MapNotes { shift, goal, places: &mut places }));
        drop(places);
        self.ai.room = Some(room);
    }

    /// Asks the camera for the picture with that number. If an older one is still on its way, this one
    /// is asked for when that has come.
    fn capture_for_ai(&mut self, cx: &mut Cx, id: u64) {
        match self.scene(cx, |cx, scene| (scene.is_capturing(), scene.capture_eye(cx))) {
            Some((_, Ok(Some(picture)))) => self.show_ai(cx, id, picture),
            Some((false, Ok(None))) => self.ai_capture = Some(id),
            Some((true, Ok(None))) => {}
            _ => self.ai.see(id, Err("the camera has no picture yet".into())),
        }
    }

    /// Makes a picture ready for the model, away from the screen's thread.
    fn show_ai(&mut self, cx: &mut Cx, id: u64, picture: Picture) {
        match cx.task_pool().submit(Class::Interactive, move || ai::vision::encode(picture)) {
            Ok(task) => self.ai.encode(id, task),
            Err(e) => self.ai.see(id, Err(format!("{e:?}"))),
        }
    }

    /// Puts the sliders where the model has moved the duck, so that the next touch of one does not
    /// throw the others back.
    fn show_pose(&mut self, cx: &mut Cx, command: UiCmd) {
        let mut set = |i: usize, value: f32| self.ui.slider(cx, POSE[i]).set_value(cx, value.into());
        match command.unscoped() {
            UiCmd::Head(head) => head.into_iter().enumerate().for_each(|(i, rad)| set(i, rad.to_degrees())),
            UiCmd::BodyPose([height, roll, pitch]) => [height * 1e3, roll.to_degrees(), pitch.to_degrees()].into_iter().enumerate().for_each(|(i, value)| set(4 + i, value)),
            UiCmd::Flashlight(rgb) if self.own_lamp.is_none() => self.ui.segmented_control(cx, ids!(lamp)).set_selected(cx, lamp_index(rgb)),
            _ => {}
        }
    }

    fn is_speaking(&self) -> bool {
        self.voice.as_ref().is_some_and(|voice| self.ai.mouth.is_speaking(voice))
    }

    /// The robot's beak follows what the duck says here; the simulator's does so by itself.
    fn move_robots_beak(&mut self, cx: &mut Cx, now: f64) {
        let speaks = self.is_speaking();
        let can = self.source == DuckSource::LiveLink && self.shown.connected && !self.shown.is_bridge && self.shown.mode.has_torque() && !self.is_stopped();
        let settles = self.ai.settles(self.clock.elapsed().as_secs_f64());
        if !self.beak.is_due(now, &self.shown, can, speaks, settles) {
            return;
        }
        let (asked, session) = (self.slider(cx, 7) / 100., self.shown.session);
        let level = self.voice.as_ref().filter(|_| speaks).map_or(0., |voice| self.ai.mouth.beak(voice));
        if let Some(worker) = self.worker() {
            worker.send(UiCmd::Scoped(session, Motion::Beak(asked.max(level))));
        }
    }

    /// Who thinks for the duck, and that an agent does: nobody in front of the screen should have to look for it.
    fn show_mind_mode(&mut self, cx: &mut Cx) {
        let (mode, left) = { let mind = self.ai.mind.borrow(); (mind.mode(), mind.lease_left(self.clock.elapsed().as_secs_f64())) };
        self.ui.segmented_control(cx, ids!(ai_mind)).set_selected(cx, mode as usize);
        self.ui.view(cx, ids!(agent_banner)).set_visible(cx, left.is_some());
        let Some(left) = left else { return };
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        let _ = write!(words, "Embodied Agent is live: an agent from outside {} what is said to Elvis, and moves him. {left:.0} s left unless it asks again.", if self.ai.sees { "gets Elvis's pictures and" } else { "gets" });
        self.ui.label(cx, ids!(agent_note)).set_text(cx, &words);
        self.words = words;
    }

    fn show_ai_page(&mut self, cx: &mut Cx) {
        self.ui.view(cx, ids!(ai_panel)).set_visible(cx, self.ai_page);
        self.ui.view(cx, ids!(home_panel)).set_visible(cx, self.home_page);
        self.ui.view(cx, ids!(inspector)).set_visible(cx, !self.ai_page && !self.home_page);
        if self.home_page {
            if let (Some(mut panel), Some(room)) = (self.ui.widget(cx, ids!(home)).borrow_mut::<DuckHome>(), &self.ai.room) {
                let people = self.ai.people.as_ref().map_or(&[][..], People::known);
                panel.show(cx, self.ai.home.as_ref().map(Home::view), room.places.of(self.source), people);
            }
        }
        if !self.ai_page {
            return;
        }
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        self.ai.status(&mut words);
        self.ui.label(cx, ids!(ai_route)).set_text(cx, &words);
        self.ui.label(cx, ids!(ai_doing)).set_text(cx, self.ai.doing());
        words.clear();
        if self.ai.take_log(&mut words) {
            self.ui.label(cx, ids!(ai_log)).set_text(cx, &words);
            self.ai_scrolls = 3;
        }
        self.words = words;
        // The new end is known only once it was drawn.
        if self.ai_scrolls > 0 {
            self.ai_scrolls -= 1;
            self.ui.view(cx, ids!(ai_scroll)).set_scroll_pos(cx, dvec2(0., 1e9));
        }
        let mic = self.ai.ears.mic;
        self.ui.segmented_control(cx, ids!(ai_big)).set_selected(cx, self.ai.asks as usize);
        self.ui.segmented_control(cx, ids!(ai_provider)).set_selected(cx, self.ai.provider);
        self.ui.button(cx, ids!(ai_talk)).set_active(cx, mic == Mic::Held);
        self.ui.button(cx, ids!(ai_open)).set_active(cx, mic == Mic::Open);
        self.ui.button(cx, ids!(ai_look)).set_enabled(cx, self.ai.sees);
        self.ui.button(cx, ids!(ai_stop)).set_enabled(cx, self.ai.is_busy() || self.is_speaking() || self.ai.mouth.awaits_sound());
        self.show_voice(cx);
    }

    /// The voice that was chosen, out of those the engine has, and who sounds with it.
    fn show_voice(&mut self, cx: &mut Cx) {
        let choice = &self.ai.mouth.choice;
        let voices = self.ui.drop_down(cx, ids!(ai_voice));
        if !voices.has_labels(&choice.names) {
            voices.set_labels(cx, choice.names.clone());
        }
        voices.set_selected_item(cx, choice.index());
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        if let Some(engine) = &choice.engine {
            let _ = write!(words, "{engine} · ");
        }
        words.push_str(match self.ai.mouth.robot_speaks {
            true => "Robot speaker",
            false if cfg!(target_os = "macos") => "Mac speaker",
            false => "Computer speaker",
        });
        // The robot's sends sound all the time, whoever listens.
        words.push_str(match (self.source, self.ai.ears.mic) {
            (DuckSource::LiveLink, _) if self.ai.ears.robot_feeds() => " · Robot mic (live)",
            (DuckSource::LiveLink, _) => " · Robot mic (no sound)",
            (DuckSource::Sim, Mic::Off) => "",
            (DuckSource::Sim, _) if cfg!(target_os = "macos") => " · Mac mic",
            (DuckSource::Sim, _) => " · Computer mic",
        });
        self.ui.label(cx, ids!(ai_voice_from)).set_text(cx, &words);
        self.words = words;
    }

    fn choose_voice(&mut self, cx: &mut Cx, i: usize) {
        let Some(id) = self.ai.mouth.choice.ids.get(i).cloned() else { return };
        self.ai.choose_voice(&id, self.voice.as_mut());
        self.unkept_voice = Some(self.ai.mouth.choice.kept().into());
        self.keep_voice(cx);
    }

    /// Has the chosen voice written down, one choice after the other so that the newest stays.
    fn keep_voice(&mut self, cx: &mut Cx) {
        let mut failed = None;
        if let Some(done) = self.keeping_voice.as_mut().and_then(TaskHandle::try_take) {
            self.keeping_voice = None;
            failed = done.unwrap_or_else(|e| Err(format!("{e:?}"))).err();
        }
        if self.keeping_voice.is_none() {
            if let Some(id) = self.unkept_voice.take() {
                match cx.task_pool().submit(Class::Background, move || Choice::save(&memory_dir(), &id)) {
                    Ok(task) => self.keeping_voice = Some(task),
                    Err(e) => failed = Some(format!("{e:?}")),
                }
            }
        }
        if let Some(why) = failed {
            self.own_notice = format!("The voice is not kept: {why}");
        }
    }

    fn release_keys(&mut self) {
        self.hands.let_go();
        self.drive(f64::INFINITY);
    }

    fn drive(&mut self, now: f64) {
        if self.shown.is_bridge {
            return self.hands.clear();
        }
        if let Some(stick) = self.hands.drive(now, self.source) {
            self.send(UiCmd::Drive(stick));
        }
    }

    fn set_source(&mut self, cx: &mut Cx, source: DuckSource) {
        if source == self.source {
            return;
        }
        // A behavior was asked of the duck shown until now.
        self.get_up = None;
        self.studio.iter_mut().for_each(Studio::stop);
        self.part_ai();
        self.release_keys();
        // A browser's drive ends with the duck it was for.
        if self.stop_web() {
            self.send(UiCmd::Drive(Stick::now([0.; 3], self.shown.session)));
        }
        self.source = source;
        // Before any key can be pressed for it: a robot is heard with its own microphones alone.
        let wake = self.ai.wake.clone();
        self.ai.ears.listen_through(cx, source == DuckSource::LiveLink, &wake);
        self.ai.companion.idle = self.may.idle[source as usize];
        self.own_notice.clear();
        // The simulator rests while a robot is shown.
        let speed = if source == DuckSource::Sim { SPEEDS[self.speed] } else { SimSpeed::Paused };
        if let Some(sim) = &mut self.sim {
            sim.send(UiCmd::Speed(speed));
        }
        // The sliders said what was asked of the duck shown before.
        self.centre(cx);
        if source == DuckSource::Sim {
            // A robot is not moved by being looked at; the simulated duck follows its sliders.
            [0, 4, 7].into_iter().for_each(|first| self.send_pose(cx, first));
        }
        let lamp = self.ducks.of(source).map_or([0; 3], |duck| duck.flashlight_rgb);
        self.ui.segmented_control(cx, ids!(lamp)).set_selected(cx, lamp_index(lamp));
        self.ui.segmented_control(cx, ids!(source)).set_selected(cx, source as usize);
        self.numbers_due = 0.;
    }

    fn connect(&mut self, cx: &mut Cx) {
        let host = self.ui.widget(cx, ids!(host)).text().trim().to_string();
        self.set_source(cx, DuckSource::LiveLink);
        let Some(robot) = live::RobotAddress::parse(&host) else {
            self.own_notice = "Enter the robot's IP or name, as in 192.0.2.2 or name:7788.".into();
            return;
        };
        if let Some(dir) = data_dir() {
            if let Err(why) = home::store::save(&dir, LAST_HOST, &host) {
                log!("duck: the robot's address is not kept: {why}");
            }
        }
        self.disconnect(cx);
        self.own_notice.clear();
        self.host = robot.host;
        let router = FrameRouter::default();
        self.eye = Some(Eye { pictures: router.subscribe(), session: 0 });
        self.watch_web();
        // Two single pictures are on their way at most, and a burst of H.264. The thread ends with the link.
        let (video, arrivals) = std::sync::mpsc::sync_channel(8);
        let films = Arc::new(AtomicBool::new(false));
        let decodes = films.clone();
        let options = ThreadOptions { name: Some("duck-video".into()), ..Default::default() };
        match cx.thread_spawner().spawn_worker(options, move || live::watch(router, arrivals, &decodes)) {
            Ok(thread) => thread.detach(),
            Err(e) => self.own_notice = format!("The robot's pictures cannot be shown: {e}"),
        }
        match Worker::spawn(&cx.thread_spawner(), "duck-link", DuckSource::LiveLink, move |ends| live::run(host, ends, video, films)) {
            Ok(mut link) => {
                // Leaving a stopped robot does not take the stop back.
                if self.left_stopped.take_if(|(host, _)| *host == self.host).is_some() {
                    link.emergency_stop();
                }
                self.link = Some(link);
            }
            Err(e) => self.own_notice = format!("The link cannot start: {e}"),
        }
        // The address field would go on taking the drive keys as text.
        cx.set_key_focus(Area::Empty);
    }

    fn disconnect(&mut self, cx: &mut Cx) {
        self.get_up = None;
        self.studio.iter_mut().for_each(Studio::stop);
        if self.source == DuckSource::LiveLink {
            self.part_ai();
            // The next link knows of no lamp yet.
            self.ui.segmented_control(cx, ids!(lamp)).set_selected(cx, 0);
        }
        self.release_keys();
        self.hands.change_robot();
        self.may.restrain();
        self.ai.companion.idle = self.may.idle[self.source as usize];
        self.beak = BeakSync::default();
        self.robot_mic = RobotMic::default();
        // Its thread stops the robot and ends by itself.
        if let Some(mut link) = self.link.take() {
            // Where no robot ever answered there is none to stop on the next link.
            if link.is_stopped() && link.latest().session != 0 {
                self.left_stopped = Some((self.host.clone(), link.latest().operator_stop));
            }
            link.quit();
            self.leaving.push(link);
        }
        (self.ducks.robot, self.ducks.stop_asked[DuckSource::LiveLink as usize]) = (None, false);
        self.eye = None;
        self.watch_web();
        self.scene(cx, |cx, scene| scene.forget_picture(cx));
        // The next one stands somewhere else.
        if let Some(room) = &mut self.ai.room {
            room.change_robot();
        }
    }

    /// Whether every robot has had its last word.
    fn links_ended(&self) -> bool {
        self.link.iter().chain(&self.leaving).all(Worker::has_ended)
    }

    /// Ends the links before the app, and holds the app's end until that is done. Asked a second time,
    /// the app goes at once.
    fn holds_quit(&mut self) -> bool {
        if self.closes || self.links_ended() {
            return false;
        }
        if let Some(link) = &self.link {
            link.quit();
        }
        self.closes = true;
        true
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
        if self.source == DuckSource::LiveLink && self.shown.is_bridge && changed > 2 {
            return;
        }
        let value: [f32; 8] = std::array::from_fn(|i| self.slider(cx, i));
        let rad = |i: usize| value[i].to_radians();
        let command = match changed {
            0..=3 => UiCmd::Head([rad(0), rad(1), rad(2), rad(3)]),
            4..=6 => UiCmd::BodyPose([value[4] * 1e-3, rad(5), rad(6)]),
            _ => UiCmd::Beak(value[7] / 100.),
        };
        self.send(command);
        self.rest_at(command);
    }

    /// The operator has posed the duck so: its own life goes on from there, a little later.
    fn rest_at(&mut self, pose: UiCmd) {
        self.ai.companion.heed(&Act::Send(pose), self.shown.is_stock_body);
        self.ai.companion.hold_idle(self.clock.elapsed().as_secs_f64());
    }

    /// The operator powers the duck, or puts it somewhere: nothing else walks it then.
    fn take_over(&mut self, command: UiCmd) {
        self.ai.yield_walk(self.clock.elapsed().as_secs_f64());
        self.send(command);
    }

    fn express(&mut self, emotion: Emotion, call: Option<Call>) {
        self.send(UiCmd::Express(emotion));
        if let (Some(voice), Some(call)) = (&mut self.voice, call) {
            voice.say(call);
        }
    }

    fn quack(&mut self) {
        self.send(UiCmd::Quack);
        if let Some(voice) = self.voice.as_mut().filter(|_| self.source == DuckSource::Sim) {
            voice.say(Call::Quack);
        }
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
        self.follow_duck();
        // Before the model looks through the eye.
        let robot = self.ducks.session();
        let look = self.eye.as_mut().map_or(Look::Goes, |eye| eye.look(robot));
        match &look {
            Look::New(picture) if self.source == DuckSource::LiveLink => {
                self.ai.sight = Some(picture.clone());
                // The models of this computer look at it: only while the operator lets them see and wants the map.
                if let Some(room) = self.ai.room.as_mut().filter(|_| self.ai.sees && self.maps) {
                    room.see(&self.shown, self.clock.elapsed().as_secs_f64(), picture);
                }
            }
            Look::Goes => self.ai.sight = None,
            _ => {}
        }
        let is_new = matches!(look, Look::New(_));
        self.scene(cx, |cx, scene| match look {
            Look::New(picture) => scene.show_picture(cx, &picture, now),
            Look::Goes => scene.forget_picture(cx),
            Look::Stays => {}
        });
        self.ai.viewer = if self.source == DuckSource::Sim { self.scene(cx, |_, scene| scene.viewer()).flatten() } else { None };
        if let Some(link) = &self.link {
            // Always: to open it takes the robot a word or two.
            link.listen(self.source == DuckSource::LiveLink);
        }
        self.run_pad(cx, now);
        self.drive(now);
        self.run_web(cx);
        self.help_up(cx);
        self.run_home();
        self.run_ai(cx);
        self.light_mind();
        self.capture_for_mind(cx, is_new);
        self.answer_mind();
        self.move_robots_beak(cx, now);
        for worker in [&mut self.sim, &mut self.link].into_iter().flatten() {
            worker.flush();
        }
        self.hear_robot();
        self.keep_voice(cx);
        self.advance_projector(cx, now);
        let replayed = self.advance_training(cx, now);
        let shown = replayed.unwrap_or(self.shown);
        self.scene(cx, |cx, scene| scene.advance(cx, &shown, now));
        self.show_map(cx);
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

    /// Takes what came from the robot's microphones.
    fn hear_robot(&mut self) {
        let robot = self.ducks.session();
        while let Some(feed) = self.link.as_mut().and_then(Worker::take_feed) {
            match (feed, robot) {
                (Feed::Mic { pcm, channels, at }, Some(session)) => {
                    if self.source == DuckSource::LiveLink {
                        self.ai.ears.feed_robot_pcm_with_mouth(&pcm, channels, at, &mut self.ai.mouth);
                    }
                    let pcm = types::mono(pcm, channels);
                    self.robot_mic.hear(&pcm, session, self.clock.elapsed().as_secs_f64());
                    if let Some(voice) = self.voice.as_mut().filter(|_| self.listens && self.source == DuckSource::LiveLink && !self.ai.mouth.echoes_afar(at)) {
                        voice.hear(&pcm);
                    }
                }
                _ => {}
            }
        }
    }

    /// The scene shows a behavior that is being trained. Nobody drives a duck that cannot be seen.
    fn is_duck_hidden(&self) -> bool {
        self.studio.as_ref().is_some_and(Studio::hides_duck)
    }

    /// Lets the duck go on performing a behavior, and returns what the scene shows instead of him while
    /// one is being trained.
    fn advance_training(&mut self, cx: &mut Cx, now: f64) -> Option<DuckSnapshot> {
        let mut studio = self.studio.take()?;
        let (stopped, docked, agent) = (self.is_stopped(), self.ai.companion.is_docked(), self.ai.mind.borrow().is_agent());
        let taken = is_taken_over(&self.hands, &self.pad.controller, self.web_drives(), agent);
        if let Some((head, body)) = studio.advance(now, &self.shown, stopped, docked, taken) {
            // His own life waits meanwhile.
            self.ai.companion.hold_idle(self.clock.elapsed().as_secs_f64());
            for pose in std::iter::once(head).chain(body) {
                self.pass(pose);
                self.show_pose(cx, pose);
            }
        }
        let replayed = if studio.is_open { studio.training.replay(now, &self.shown) } else { None };
        if studio.is_open {
            studio.show_frame(cx, &self.ui);
        } else if !studio.training.said.is_empty() {
            self.own_notice = std::mem::take(&mut studio.training.said);
        }
        self.studio = Some(studio);
        replayed
    }

    /// The projector goes on by a frame, with its beam in the scene, and the model hears of its slide.
    fn advance_projector(&mut self, cx: &mut Cx, now: f64) {
        let Some(mut panel) = self.panel.take() else { return };
        let all = self.worker().is_some_and(Worker::is_stopped);
        let mut link = self.link.as_mut();
        panel.hold(Hold { all, robot: link.as_mut().is_some_and(|link| link.is_stopped()) });
        let robot = link.as_mut().and_then(|link| {
            let stopped = link.is_stopped();
            let duck = link.latest();
            (!stopped && duck.connected && duck.has_speaker).then_some(duck.session)
        });
        panel.advance(cx, &self.ui, now, robot, |playback, pcm| link.as_mut().map_or(0, |link| link.play(playback, pcm)));
        // Also when there is nothing to send: what waits of an older one goes.
        if let Some(link) = link {
            link.turn_to(panel.playback());
        }
        let (kind, picture) = {
            let show = panel.show.borrow();
            if let Some(shown) = self.ai_slide.filter(|_| self.ai.projects()).and_then(|id| show.projector.outcome(id)) {
                self.ai_slide = None;
                self.ai.projected(shown);
            }
            (show.slide().map(|slide| slide.content.kind()), show.picture())
        };
        self.scene(cx, |_, scene| scene.set_beam(kind, picture));
        self.panel = Some(panel);
    }

    /// How loud the duck's ear hears it: the robot's own microphone, or the computer's.
    fn mic_rms(&self) -> Option<f32> {
        let now = self.clock.elapsed().as_secs_f64();
        self.robot_mic.rms(now).filter(|_| self.source == DuckSource::LiveLink).or_else(|| self.ai.ears.loudness())
    }

    /// Puts the state on screen. Every setter skips a value it already shows.
    fn show(&mut self, cx: &mut Cx) {
        let shown = DuckSnapshot { mic_rms: self.mic_rms(), spk_rms: self.voice.as_ref().map_or(0., |voice| self.ai.mouth.loudness(voice)), ..self.shown };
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
        // First what may still move, whichever duck is shown.
        let told = self.ducks.robot.as_ref().map(|robot| robot.operator_stop);
        words.push_str(match (told, &self.left_stopped) {
            (Some(OperatorStop::Unsent), _) => "No link: the robot does not know of the E-STOP yet. It is told first, unless you click Resume.",
            (Some(OperatorStop::Unconfirmed), _) => "The robot has not confirmed the E-STOP. Look at it before you go near.",
            (None, Some((_, OperatorStop::None | OperatorStop::Unsent | OperatorStop::Unconfirmed))) => "The robot had not confirmed the E-STOP when you disconnected. Look at it, or connect again.",
            _ => "",
        });
        if words.is_empty() {
            // What it does by itself stands beside what else there is to tell.
            self.ai.companion.tell_animate(&mut words);
            let own = words.len();
            if own > 0 {
                words.push_str("   |   ");
            }
            let bare = words.len();
            words.push_str(&self.own_notice);
            if words.len() == bare {
                match (self.get_up.as_ref().map(GetUp::goal), what_holds(&shown)) {
                    (Some(Goal::Hold), _) => words.push_str("Clearing the stop…"),
                    (Some(_), _) => words.push_str("Getting up…"),
                    // Before what it refuses, which follows from this.
                    (None, Some(trouble)) => trouble.explain(&shown, &mut words),
                    (None, None) => {}
                }
            }
            if words.len() == bare {
                notice_text(shown.notice, &self.models, &mut words);
            }
            if words.len() == bare {
                words.truncate(own);
            }
        }
        if words.is_empty() && (sim || shown.connected) && shown.mode == DuckMode::EmergencyStop {
            // Other commands clear the notice, but not the stop.
            words.push_str(match shown.stop {
                Some(StopCause::Fell) => "Elvis fell. Click Get Up.",
                None | Some(StopCause::Requested) => "Stopped, motors off. Click Get Up to stand, or Resume to only clear the stop.",
                Some(_) => "It stopped because something failed, see Status. Click Get Up to try again.",
            });
        }
        if words.is_empty() && (sim || shown.connected) && shown.mode == DuckMode::Limp && shown.recovery == FallRecoveryBadge::Limp {
            words.push_str("Relaxed, motors off. Click Get Up to stand.");
        }
        if words.is_empty() {
            words.push_str(match (sim, self.link.is_some()) {
                _ if self.is_duck_hidden() => "Drag to orbit, scroll to zoom",
                (true, _) | (_, true) if self.may.goes[self.source as usize] => "Click the floor to walk there  ·  WASD, QE drive  ·  Drag to orbit",
                _ if shown.is_bridge => "Drag to orbit, scroll to zoom, shift-drag to pan",
                (true, _) | (_, true) => "WASD, QE drive  ·  Drag to orbit, scroll to zoom, shift-drag to pan",
                _ => "Not connected. Enter the robot's IP, then press Connect.",
            });
        }
        self.ui.label(cx, ids!(notice)).set_text(cx, &words);
        words.clear();
        let known = sim || shown.connected;
        let model = shown.telemetry.policy_model.as_str();
        self.ui.label(cx, ids!(policy_model)).set_text(cx, match model {
            _ if !known => "No robot",
            "" => "Model not told",
            model => model,
        });
        if known {
            let _ = write!(words, "{}", shown.telemetry.policy_mode.as_str());
            if !sim {
                words.push_str("  ·  live");
            } else if shown.policy.loaded > 0 {
                let _ = write!(words, "  ·  {:.0} µs  ·  {} files", shown.policy.eval_us, shown.policy.loaded);
            }
            if shown.policy.refused > 0 {
                let _ = write!(words, ", {} refused", shown.policy.refused);
            }
        }
        self.ui.label(cx, ids!(policy_state)).set_text(cx, &words);
        self.words = words;

        self.ui.button(cx, ids!(connect)).set_text(cx, if self.link.is_some() { "Disconnect" } else { "Connect" });
        self.ui.widget(cx, ids!(speed)).set_visible(cx, sim);
        for id in SIM_COMMANDS.map(|(id, _)| id).into_iter().chain([ids!(click_go) as &[LiveId], ids!(roulade)]) {
            self.ui.button(cx, id).set_visible(cx, sim);
        }
        let resumes = self.needs_resume();
        for (id, on) in [(ids!(estop) as &[LiveId], !resumes), (ids!(resume), resumes)] {
            let button = self.ui.button(cx, id);
            if button.visible() != on {
                button.set_visible(cx, on);
                // The finger that pressed the other one is still there.
                button.reset_hover(cx);
            }
        }
        self.ui.view(cx, ids!(pose)).set_visible(cx, self.page == Page::Pose);
        self.ui.view(cx, ids!(policy_tools)).set_visible(cx, !self.ai_page && !self.home_page && self.page == Page::Status);
        self.ui.button(cx, ids!(load_models)).set_visible(cx, sim);
        self.ui.view(cx, ids!(sensor_tools)).set_visible(cx, self.page == Page::Sensors);
        self.ui.widget(cx, ids!(drop_rate)).set_visible(cx, sim);
        let can = sim || shown.connected;
        for id in [ids!(relax) as &[LiveId], ids!(quack)] {
            self.ui.button(cx, id).set_enabled(cx, can);
        }
        for (id, skill) in SKILLS {
            let may = if skill == SkillRequest::StandUp { can || resumes } else { can && (can_do(skill, &shown) || shown.mode == DuckMode::Idle) };
            self.ui.button(cx, id).set_enabled(cx, may);
        }
        for id in DRIVE.map(|(id, _, _)| id).into_iter().chain([ids!(click_go) as &[LiveId]]) {
            self.ui.button(cx, id).set_enabled(cx, can && !shown.is_bridge);
        }
        for id in [ids!(tip) as &[LiveId], ids!(lift), ids!(bank), ids!(bow), ids!(beak)] {
            self.ui.widget(cx, id).set_visible(cx, !shown.is_bridge);
        }
        for id in [ids!(drive_note) as &[LiveId], ids!(pose_note)] {
            self.ui.widget(cx, id).set_visible(cx, shown.is_bridge);
        }
        for (id, _, _) in EMOTIONS {
            self.ui.button(cx, id).set_enabled(cx, sim);
        }
        for (i, (id, _, _)) in DRIVE.into_iter().enumerate() {
            self.ui.button(cx, id).set_active(cx, self.hands.held() & 1 << i != 0);
        }
        for (id, on) in [(ids!(balance), self.balance), (ids!(rays), self.rays), (ids!(listen), self.listens), (ids!(map), self.maps), (ids!(click_go), self.may.goes[self.source as usize]), (ids!(animate), self.ai.companion.is_animated())] {
            self.ui.button(cx, id).set_active(cx, on);
        }
        self.ui.button(cx, ids!(listen)).set_enabled(cx, self.listens || !sim && shown.has_mic);
        self.ui.button(cx, ids!(picture)).set_enabled(cx, self.saving.is_none());
        self.show_pad(cx);
        self.show_mind_mode(cx);
        self.show_ai_page(cx);
        self.show_sheet(cx);
        if let Some(panel) = &mut self.panel {
            panel.show(cx, &self.ui, word);
        }
        if let Some(studio) = self.studio.as_mut().filter(|studio| studio.is_open) {
            studio.show(cx, &self.ui, &self.shown);
        }
        if let Some(mut gauges) = self.ui.widget(cx, ids!(gauges)).borrow_mut::<DuckGauges>() {
            // The status fills the page's height, whatever that is, so that all of it is seen at once.
            let room = self.ui.view(cx, ids!(inspector)).area().rect(cx).size.y;
            gauges.show(cx, self.page, room, &shown);
        }
    }
}

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let ui = self.ui.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| ui.button(cx, id).clicked(actions);
        let tab = |cx: &mut Cx, id: &[LiveId]| ui.segmented_control(cx, id).selected(actions);

        if self.ui.button(cx, ids!(estop)).pressed(actions) || clicked(cx, ids!(estop)) {
            self.emergency_stop();
            return;
        }
        if clicked(cx, ids!(resume)) {
            // A second click of whoever pressed E-STOP in a hurry is no wish to go on.
            if self.stopped_at.is_none_or(|at| self.clock.elapsed().as_secs_f64() - at >= RESUMES_AFTER) {
                self.get_up(cx, Goal::Hold);
            }
            return;
        }
        for (i, (id, _, _)) in DRIVE.into_iter().enumerate() {
            let button = self.ui.button(cx, id);
            if button.pressed(actions) {
                self.hands.pads |= 1 << i;
                self.hands.due = 0.;
            } else if button.clicked(actions) || button.released(actions) {
                self.hands.pads &= !(1 << i);
            }
        }
        if let Some(panel) = &mut self.panel {
            panel.handle_actions(cx, &self.ui, actions);
        }
        let mode = tab(cx, ids!(mode));
        if mode.is_some() {
            // What was held is let go of: the duck goes out of sight.
            self.release_keys();
        }
        if let Some(studio) = &mut self.studio {
            if let Some(i) = mode {
                studio.open(cx, &self.ui, i == 1);
            }
            studio.handle_actions(cx, &self.ui, actions);
        }
        self.handle_web(cx, actions);
        let talk = self.ui.button(cx, ids!(ai_talk));
        if talk.pressed(actions) {
            self.listen(cx, Mic::Held);
        } else if (talk.clicked(actions) || talk.released(actions)) && self.ai.ears.mic == Mic::Held {
            self.listen(cx, Mic::Off);
        }
        if let Some(sees) = self.ui.check_box(cx, ids!(ai_sees)).changed(actions) {
            self.ai.let_see(sees);
        }
        if let Some(speaks) = self.ui.check_box(cx, ids!(ai_speaks)).changed(actions) {
            self.ai.speaks = speaks;
            self.ai.mouth.restart(self.voice.as_mut());
        }
        if let Some(i) = self.ui.drop_down(cx, ids!(ai_voice)).changed(actions) {
            self.choose_voice(cx, i);
        }
        if clicked(cx, ids!(ai_voice_test)) {
            let wake = self.ai.wake.clone();
            self.ai.mouth.sample(self.voice.as_mut(), &wake);
        }
        if clicked(cx, ids!(relax)) {
            self.take_over(UiCmd::Relax);
        } else if let Some(&(_, command)) = SIM_COMMANDS.iter().find(|(id, _)| clicked(cx, id)) {
            if matches!(command, UiCmd::Shove | UiCmd::DropFront | UiCmd::DropBack) {
                self.send(command);
            } else {
                self.take_over(command);
            }
            if command == UiCmd::Reset {
                self.centre(cx);
            }
        } else if let Some(&(_, skill)) = SKILLS.iter().find(|(id, _)| clicked(cx, id)) {
            // What it does by itself waits until that is over.
            self.ai.yield_skill(self.clock.elapsed().as_secs_f64());
            self.ask_skill(cx, skill);
        } else if let Some(&(_, emotion, call)) = EMOTIONS.iter().find(|(id, _, _)| clicked(cx, id)) {
            self.express(emotion, call);
        } else if clicked(cx, ids!(load_models)) {
            self.send(UiCmd::LoadModels);
            self.centre(cx);
        } else if clicked(cx, ids!(quack)) {
            self.quack();
        } else if clicked(cx, ids!(pad_open)) {
            self.pad.shows_keys = !self.pad.shows_keys;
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
        } else if clicked(cx, ids!(map)) {
            self.maps = !self.maps;
        } else if clicked(cx, ids!(click_go)) {
            let goes = &mut self.may.goes[self.source as usize];
            *goes ^= true;
            if self.ai.let_walk(*goes) {
                self.pass(UiCmd::Drive(Stick::now([0.; 3], 0)));
            }
        } else if clicked(cx, ids!(animate)) {
            self.toggle_animate();
        } else if let Some(i) = tab(cx, ids!(ai_mind)) {
            if let Some(&mode) = MindMode::ALL.get(i) {
                self.choose_mind(cx, mode);
            }
        } else if clicked(cx, ids!(agent_end)) {
            let local = self.ai.mind.borrow().local();
            self.choose_mind(cx, local);
        } else if let Some(i) = tab(cx, ids!(ai_big)) {
            self.ai.asks = Asks::ALL[i.min(2)];
        } else if let Some(i) = tab(cx, ids!(ai_provider)) {
            self.ai.choose_provider(i.min(PROVIDERS.len() - 1));
        } else if self.saving.is_none() && clicked(cx, ids!(picture)) {
            self.own_notice.clear();
            match self.scene(cx, |cx, scene| scene.capture_eye(cx)) {
                Some(Ok(Some(picture))) => self.save(cx, picture),
                Some(Ok(None)) => self.saves_picture = true,
                _ => self.own_notice = "There is no picture yet.".into(),
            }
        } else if clicked(cx, ids!(ai_ask)) || self.ui.text_input(cx, ids!(ai_text)).returned(actions).is_some() {
            self.ask_ai(cx, false);
        } else if clicked(cx, ids!(ai_look)) {
            self.ask_ai(cx, true);
        } else if clicked(cx, ids!(ai_stop)) {
            self.interrupt_ai();
        } else if clicked(cx, ids!(ai_new)) {
            self.interrupt_ai();
            self.ai.start_over();
        } else if clicked(cx, ids!(ai_open)) {
            let mic = if self.ai.ears.mic == Mic::Open { Mic::Off } else { Mic::Open };
            self.listen(cx, mic);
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
        } else if let Some(i) = tab(cx, ids!(colors)) {
            self.scene(cx, |cx, scene| scene.set_colors(cx, duck_model::Colorway::ALL[i.min(4)]));
        } else if let Some(i) = tab(cx, ids!(pages)) {
            (self.ai_page, self.home_page) = (i == Page::ALL.len(), i == Page::ALL.len() + 1);
            self.ai_scrolls = 3;
            if i < Page::ALL.len() {
                self.page = Page::ALL[i.min(2)];
            }
        } else if let Some(i) = tab(cx, ids!(lamp)) {
            self.set_lamp(LAMP[i.min(3)]);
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
        let (floor, cable, home) = (of(cx, ids!(scene)).map(|action| action.cast()), of(cx, ids!(gauges)).map(|action| action.cast()), of(cx, ids!(home)).map(|action| action.cast()));
        if let Some(DuckSceneAction::Floor(at)) = floor {
            if self.may.goes[self.source as usize] && !self.is_duck_hidden() {
                self.go_to(at);
            }
        }
        if let Some(action) = home {
            self.press_home(action);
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
        makepad_render::script_mod(vm);
        makepad_motion_draw::script_mod(vm);
        projector::holo::script_mod(vm);
        projector::view::script_mod(vm);
        scene::script_mod(vm);
        gamepad::script_mod(vm);
        gauges::script_mod(vm);
        panel::script_mod(vm);
        training::panel::script_mod(vm);
        web_panel::script_mod(vm);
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
                self.ui.segmented_control(cx, ids!(pages)).set_selected(cx, if self.ai_page { Page::ALL.len() } else if self.home_page { Page::ALL.len() + 1 } else { self.page as usize });
                self.ui.segmented_control(cx, ids!(source)).set_selected(cx, self.source as usize);
                self.ui.segmented_control(cx, ids!(speed)).set_selected(cx, self.speed);
                if let Some(studio) = &mut self.studio {
                    let is_open = studio.is_open;
                    self.ui.segmented_control(cx, ids!(mode)).set_selected(cx, is_open as usize);
                    studio.open(cx, &self.ui, is_open);
                }
            }
            Event::AudioDevices(devices) => {
                cx.use_audio_outputs(&devices.default_output());
                self.ai.ears.set_device(cx, devices.default_input().first().copied());
            }
            Event::GameInputConnected(_) => self.pad.is_listed = false,
            Event::PermissionResult(result) => self.ai.ears.permission(cx, result),
            Event::Signal => {
                self.follow_duck();
                self.leaving.retain(|link| !link.has_ended());
                if self.closes && self.links_ended() {
                    cx.quit();
                }
                if let Some(Some(done)) = self.scene(cx, |cx, scene| scene.take_capture(cx)) {
                    let (saves, shows_mind) = (std::mem::take(&mut self.saves_picture), std::mem::take(&mut self.mind_capture));
                    let (taken, wanted) = (self.ai_capture.take(), self.ai.wants_picture());
                    let ours = wanted.filter(|_| taken == wanted);
                    match done {
                        // One picture serves all who asked for it.
                        Ok(picture) => {
                            let copy = || Picture { rgba: picture.rgba.clone(), ..picture };
                            self.show_web(copy);
                            if shows_mind {
                                self.show_mind(cx, copy());
                            }
                            match (ours, saves) {
                                (Some(id), true) => {
                                    self.show_ai(cx, id, copy());
                                    self.save(cx, picture);
                                }
                                (Some(id), false) => self.show_ai(cx, id, picture),
                                (None, true) => self.save(cx, picture),
                                (None, false) => {}
                            }
                        }
                        Err(e) => {
                            if saves {
                                self.own_notice = format!("The picture was not saved: {e:?}");
                            }
                            if shows_mind {
                                self.ai.mind.borrow_mut().lose_picture("the camera's picture was lost");
                            }
                            if let Some(id) = ours {
                                self.ai.see(id, Err(format!("the camera's picture was lost: {e:?}")));
                            }
                        }
                    }
                    // This one was from before the model asked.
                    if let (None, Some(id)) = (ours, wanted) {
                        self.capture_for_ai(cx, id);
                    }
                }
                // What the hub sent does not wait for the next frame.
                self.run_web(cx);
                self.run_ai(cx);
            }
            // Nothing waits here: the screen goes on until the link's thread signals its end.
            Event::QuitRequested(quit) => {
                if self.holds_quit() {
                    quit.handled.set(true);
                }
            }
            // The projector's window goes back into the main one, whose own end is the app's.
            Event::WindowCloseRequested(close) if self.ui.window(cx, ids!(projector_window)).window_id() == Some(close.window_id) => {
                close.accept_close.set(false);
                if let Some(panel) = &mut self.panel {
                    panel.pop_out(cx, &self.ui, false);
                }
            }
            Event::WindowCloseRequested(close) => {
                if self.holds_quit() {
                    close.accept_close.set(false);
                } else {
                    cx.quit();
                }
            }
            // Works in the text field too.
            Event::KeyDown(key) if key.key_code == KeyCode::Escape => self.emergency_stop(),
            Event::KeyDown(key) if key.key_code == KeyCode::KeyP && key.modifiers.shift && key.modifiers.is_primary() && !key.is_repeat => {
                if let Some(panel) = &mut self.panel {
                    let out = !panel.is_out();
                    panel.pop_out(cx, &self.ui, out);
                }
            }
            // On the model's page Space is for talking, not for the button that was clicked last.
            Event::KeyDown(KeyEvent { key_code: KeyCode::Space, is_repeat, .. }) if self.ai_page && !cx.text_input_has_focus() => {
                if !is_repeat && self.ai.ears.mic != Mic::Held {
                    self.listen(cx, Mic::Held);
                }
                return;
            }
            Event::KeyUp(KeyEvent { key_code: KeyCode::Space, .. }) if self.ai.ears.mic == Mic::Held => {
                self.listen(cx, Mic::Off);
                return;
            }
            // A key that only repeats was pressed before, perhaps before a stop or for another duck.
            Event::KeyDown(key) if !key.is_repeat && !cx.text_input_has_focus() && !self.is_duck_hidden() && !(key.modifiers.control || key.modifiers.logo || key.modifiers.alt) => {
                if let Some(i) = DRIVE.iter().position(|(_, code, _)| *code == key.key_code && !self.shown.is_bridge) {
                    self.hands.due = 0.;
                    self.hands.keys |= 1 << i;
                }
            }
            Event::KeyUp(key) => {
                if let Some(i) = DRIVE.iter().position(|(_, code, _)| *code == key.key_code) {
                    self.hands.keys &= !(1 << i);
                }
            }
            // The key-up would go to another window.
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => {
                self.release_keys();
                if self.ai.ears.mic == Mic::Held {
                    self.listen(cx, Mic::Off);
                }
            }
            Event::Shutdown => {
                self.ai.shut_down();
                self.web = Default::default();
                // The trainer's threads end with their queues.
                self.studio = None;
                // Dropped, their threads end by themselves. A robot whose link had no time to stop it
                // does so by its own deadman.
                (self.link, self.sim) = (None, None);
                self.leaving.clear();
            }
            _ => {}
        }
        if let Some(frame) = self.frame.is_event(event) {
            self.next_frame(cx, frame.time);
        }
        if let Some(remote) = &mut self.remote {
            remote.handle_event(cx, event);
        }
        if let Some(panel) = &self.panel {
            panel.show.borrow_mut().handle_event(cx, event);
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{CameraFrame, FrameStamp};

    #[test]
    fn a_lamp_that_shines_is_never_shown_as_off() {
        LAMP.into_iter().enumerate().for_each(|(i, rgb)| assert_eq!(lamp_index(rgb), i));
        assert_eq!([[0; 3], [255, 150, 20], [1, 0, 0]].map(lamp_name), [Some("Off"), Some("Amber"), None]);
        assert_eq!([[1, 0, 0], [240, 250, 230], [200, 120, 0], [0, 0, 200]].map(lamp_index), [3, 1, 2, 3]);
    }

    #[test]
    fn on_a_desk_only_the_head_the_beak_and_the_lights_move() {
        let stick = |speed| UiCmd::Drive(Stick::now([speed, 0., 0.], 1));
        for command in [stick(0.1), UiCmd::Enable, UiCmd::WalkTo([1., 0.]), UiCmd::Skill(SkillRequest::StandUp), UiCmd::BodyPose([0.; 3]), UiCmd::Skill(SkillRequest::Roulade).scoped(3)] {
            assert!(leaves_desk(command), "{command:?}");
        }
        for command in [stick(0.), UiCmd::Head([0.1; 4]).scoped(3), UiCmd::Beak(1.), UiCmd::Flashlight([9; 3]), UiCmd::Quack, UiCmd::Relax] {
            assert!(!leaves_desk(command), "{command:?}");
        }
    }

    #[test]
    fn what_was_allowed_in_one_session_moves_nothing_in_the_next_however_soon_that_comes() {
        let (mut worker, mut ends) = daemon::channels(DuckSource::LiveLink);
        let robot = |step, session| DuckSnapshot { step, session, connected: true, ..DuckSnapshot::new(DuckSource::LiveLink) };
        let here = DuckSource::LiveLink as usize;
        let mut may = Freedom::default();
        let mut frame = |may: &mut Freedom, comes: Option<DuckSnapshot>| {
            let ducks = Ducks::look(None, Some(&mut worker));
            // It is back in a new session in the middle of the frame.
            comes.into_iter().for_each(|robot| ends.snapshots.publish(robot));
            may.follow(ducks.session());
            let command = UiCmd::Skill(SkillRequest::Roulade).scoped(ducks.of(DuckSource::LiveLink).unwrap().session);
            // The session it is for, if it may go anywhere at all.
            may.goes[here].then(|| match command {
                UiCmd::Scoped(session, _) => session,
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(frame(&mut may, Some(robot(1, 1))), None);
        assert_eq!(frame(&mut may, None), None);
        may.goes[here] = true;
        // The link refuses what is for the session before.
        assert_eq!((frame(&mut may, Some(robot(2, 2))), frame(&mut may, None)), (Some(1), None));
        assert_eq!((may.goes[here], may.idle[here], may.session), (false, Idle::Full, Some(2)));
    }

    #[test]
    fn a_robot_that_is_back_within_a_frame_changes_nothing_in_it_but_a_stop_does() {
        let (mut worker, mut ends) = daemon::channels(DuckSource::LiveLink);
        let here = DuckSource::LiveLink;
        ends.snapshots.publish(DuckSnapshot { step: 1, session: 1, connected: true, has_speaker: true, ..DuckSnapshot::new(here) });
        let ducks = Ducks::look(None, Some(&mut worker));
        // Another one answers in the middle of the frame: it is stopped and has no loudspeaker.
        ends.snapshots.publish(DuckSnapshot { step: 2, session: 2, connected: true, operator_stop: OperatorStop::Holds, flashlight_rgb: [9; 3], ..DuckSnapshot::new(here) });
        assert!(worker.latest().session == 2 && worker.is_stopped(), "it is there already");
        let all = |ducks: &Ducks, worker: &Worker| (ducks.session(), ducks.robot_speaks(here), ducks.is_stopped(here, Some(worker)), ducks.of(here).map(|duck| duck.flashlight_rgb));
        assert_eq!(all(&ducks, &worker), (Some(1), true, false, Some([0; 3])));
        assert!(!ducks.robot_speaks(DuckSource::Sim) && worker.speak(vec![1; 9], ducks.of(here).unwrap()).is_ok());
        // The next frame has all of it.
        let ducks = Ducks::look(None, Some(&mut worker));
        assert_eq!(all(&ducks, &worker), (Some(2), false, true, Some([9; 3])));
        assert!(worker.speak(vec![1; 9], ducks.of(here).unwrap()).is_err());
        // A stop waits for no frame, and is not lost when the link takes it in the middle of one.
        ends.snapshots.publish(DuckSnapshot { step: 3, session: 2, connected: true, ..DuckSnapshot::new(here) });
        let ducks = Ducks::look(None, Some(&mut worker));
        assert!(!ducks.is_stopped(here, Some(&worker)));
        worker.emergency_stop();
        assert!(ducks.is_stopped(here, Some(&worker)));
        let ducks = Ducks::look(None, Some(&mut worker));
        assert!(ends.take_emergency_stop() && ducks.is_stopped(here, Some(&worker)));
    }

    #[test]
    fn a_robot_that_is_linked_anew_goes_nowhere_by_itself_and_lives_as_before() {
        let robot = DuckSource::LiveLink as usize;
        let mut may = Freedom::default();
        let set = |may: &mut Freedom| (may.goes, may.idle) = ([true; 2], [Idle::Still; 2]);
        let is_free = |may: &Freedom| may.goes[robot];
        // No robot is ever held to its head alone.
        assert_eq!(may.idle, [Idle::Full; 2]);
        assert!(may.follow(Some(7)) && may.idle == [Idle::Full; 2]);
        may.restrain();
        assert_eq!(may.idle, [Idle::Full; 2]);
        // Set before it answers, and again in its session.
        set(&mut may);
        assert!(!may.follow(None) && is_free(&may) && may.follow(Some(1)) && !is_free(&may));
        set(&mut may);
        assert!(!may.follow(Some(1)) && !may.follow(None) && is_free(&may));
        // It comes back, also if nobody saw it away; and another one, whose session has the same number.
        assert!(may.follow(Some(2)) && !is_free(&may));
        set(&mut may);
        may.restrain();
        assert!(!is_free(&may) && may.follow(Some(2)));
        assert_eq!((may.goes[0], may.idle), (true, [Idle::Still; 2]), "the rest stays as it is");
    }

    #[test]
    fn a_silent_robot_never_brings_an_old_loudness_back() {
        let (loud, silent) = ([16384i16; 160], [0i16; 160]);
        // The same session goes on, falls quiet for too long, or is another one.
        for (session, at, is_old) in [(1, 0.1, false), (1, ROBOT_QUIET, true), (2, 0.1, true)] {
            let mut mic = RobotMic::default();
            assert_eq!(mic.rms(0.), None);
            mic.hear(&loud, 1, 0.);
            assert_eq!((mic.rms(0.1), mic.rms(ROBOT_QUIET)), (Some(0.5), None));
            mic.hear(&silent, session, at);
            assert_eq!(mic.rms(at) == Some(0.), is_old, "session {session} at {at} s");
        }
    }

    #[test]
    fn a_picture_from_before_the_robot_was_away_is_not_shown_after() {
        let mut router = FrameRouter::default();
        let mut eye = Eye { pictures: router.subscribe(), session: 0 };
        let see = |router: &mut FrameRouter, session, shade| {
            router.session = session;
            router.publish_raw(&CameraFrame { width: 1, height: 1, rgb: vec![shade; 3] }, FrameStamp::default()).unwrap();
        };
        let shade = |look| if let Look::New(picture) = look { Some(picture.rgb[0]) } else { None };
        assert!(matches!(eye.look(None), Look::Goes));
        see(&mut router, 1, 10);
        assert_eq!(shade(eye.look(Some(1))), Some(10));
        assert!(matches!(eye.look(Some(1)), Look::Stays));
        // Nobody saw that it was away. One from before is decoded only now.
        assert!(matches!(eye.look(Some(2)), Look::Goes));
        see(&mut router, 1, 20);
        assert!(matches!(eye.look(Some(2)), Look::Goes) && matches!(eye.look(Some(2)), Look::Goes));
        see(&mut router, 2, 30);
        assert_eq!(shade(eye.look(Some(2))), Some(30));
        assert!(matches!(eye.look(Some(2)), Look::Stays) && matches!(eye.look(None), Look::Goes));
        // Another link, whose first session has the number of the one before.
        let mut eye = Eye { pictures: router.subscribe(), session: 0 };
        router.forget();
        assert!(matches!(eye.look(Some(2)), Look::Goes));
    }

    #[test]
    fn held_keys_add_up_and_cancel() {
        for source in [DuckSource::Sim, DuckSource::LiveLink] {
            assert_eq!((drive_of(0, source), drive_of(0b11_1111, source)), ([0.; 3], [0.; 3]));
        }
        assert_eq!(drive_of(0b01_0001, DuckSource::Sim), [0.4, 0., 1.2]);
    }

    #[test]
    fn no_held_keys_ask_for_more_than_the_full_speeds() {
        let mut most = [[0f32; 3]; 2];
        for held in 0..1 << DRIVE.len() {
            for (most, source) in most.iter_mut().zip([DuckSource::Sim, DuckSource::LiveLink]) {
                let mut hands = Hands { keys: held, ..Hands::default() };
                let speeds = hands.drive(1., source).map_or([0.; 3], |stick| stick.speeds);
                (0..3).for_each(|axis| most[axis] = most[axis].max(speeds[axis].abs()));
            }
        }
        assert_eq!(most, [[0.4, 0.3, 1.2]; 2]);
    }

    #[test]
    fn keys_a_controller_a_browser_and_an_agent_all_take_over_from_a_behavior() {
        let rests = gamepad::Controller::default();
        let taken = |hands: &Hands, web, agent| is_taken_over(hands, &rests, web, agent);
        assert!(!taken(&Hands::default(), false, false));
        assert!(taken(&Hands { keys: 1, ..Hands::default() }, false, false) && taken(&Hands { pads: 1, ..Hands::default() }, false, false));
        let mut hands = Hands { stick: [0., 0., 0.1], ..Hands::default() };
        assert!(taken(&hands, false, false) && taken(&Hands::default(), true, false) && taken(&Hands::default(), false, true));
        // As the training view opens, a stick that is still held is let go of as well.
        assert!(hands.drive(1., DuckSource::Sim).is_some());
        hands.let_go();
        assert!(!taken(&hands, false, false));
        assert_eq!(hands.drive(f64::INFINITY, DuckSource::Sim).map(|stick| stick.speeds), Some([0.; 3]));
    }

    #[test]
    fn what_was_held_when_the_robot_left_must_be_pressed_again() {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        let (mut hands, mut now) = (Hands::default(), 0.);
        // One frame: what goes out in it.
        let mut frame = |hands: &mut Hands, duck: &DuckSnapshot| {
            now += 0.1;
            hands.follow(duck);
            hands.drive(now, duck.source).map(|stick| (stick.speeds, stick.session))
        };
        let forward = [LIVE_SPEEDS[0], 0., 0.];
        // Pressed before the robot answers.
        hands.keys = 1;
        assert_eq!(frame(&mut hands, &duck), None);
        (duck.connected, duck.session) = (true, 1);
        assert_eq!(frame(&mut hands, &duck), None);
        hands.pads = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 1)));
        // It leaves, and the pad never tells that it was let go.
        duck.connected = false;
        assert_eq!(frame(&mut hands, &duck), None);
        (duck.connected, duck.session) = (true, 2);
        (0..5).for_each(|_| assert_eq!(frame(&mut hands, &duck), None));
        hands.pads = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 2)));
        // It was away for less than a frame.
        duck.session = 3;
        (0..5).for_each(|_| assert_eq!(frame(&mut hands, &duck), None));
        // A stop lets go too; only a new press after Init counts.
        hands.pads = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 3)));
        duck.operator_stop = OperatorStop::Holds;
        assert_eq!(frame(&mut hands, &duck), None);
        duck.operator_stop = OperatorStop::None;
        assert_eq!(frame(&mut hands, &duck), None);
        hands.keys = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 3)));
        hands.keys = 0;
        assert_eq!(frame(&mut hands, &duck), Some(([0.; 3], 3)));
        assert_eq!(frame(&mut hands, &duck), None);
        // Another link, whose first session has the number of the one before.
        hands.keys = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 3)));
        hands.change_robot();
        (0..5).for_each(|_| assert_eq!(frame(&mut hands, &duck), None));
        // Also where the key went down again before the new robot answered.
        hands.change_robot();
        hands.keys = 1;
        assert_eq!(frame(&mut hands, &duck), None);
        hands.keys = 1;
        assert_eq!(frame(&mut hands, &duck), Some((forward, 3)));
    }

    #[test]
    fn a_beak_that_was_refused_is_left_alone_and_no_objection_is_wiped_out() {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        (duck.connected, duck.session) = (true, 1);
        let mut beak = BeakSync::default();
        assert!(beak.is_due(0., &duck, true, true, false) && !beak.is_due(0.01, &duck, true, true, false));
        // It waits while a tool's command settles, and closes afterwards, once.
        assert!(!beak.is_due(1., &duck, true, false, true));
        assert!(beak.is_due(1.1, &duck, true, false, false) && !beak.is_due(1.2, &duck, true, false, false));
        duck.notice = Notice::Refused(kind::SKILL);
        assert!(beak.is_due(2., &duck, true, true, false), "that was not about the beak");
        duck.notice = Notice::Refused(kind::BEAK);
        assert!(!beak.is_due(3., &duck, true, true, false));
        duck.notice = Notice::None;
        assert!(!beak.is_due(4., &duck, true, true, false), "for the whole session");
        duck.session = 2;
        assert!(beak.is_due(5., &duck, true, true, false));
    }

    #[test]
    fn a_stop_and_a_fall_are_what_the_badge_says_first() {
        let mut s = DuckSnapshot::new(DuckSource::Sim);
        (s.mode, s.fallen) = (DuckMode::Walk, true);
        assert_eq!(state_word(&s, false).0, "Fallen");
        // As a robot tells it that lies limp.
        (s.mode, s.limp, s.recovery) = (DuckMode::Limp, true, FallRecoveryBadge::Limp);
        assert_eq!(state_word(&s, false).0, "Fallen");
        s.fallen = false;
        assert_eq!(state_word(&s, false).0, "Limp");
        s.mode = DuckMode::EmergencyStop;
        assert_eq!(state_word(&s, false).0, "E-STOP", "wherever it lies");
        s.stop = Some(StopCause::Fell);
        assert_eq!(state_word(&s, false).0, "Fallen");
        s.source = DuckSource::LiveLink;
        assert_eq!((state_word(&s, false).0, state_word(&s, true).0), ("Offline", "Connecting"), "an old state is not shown as the robot's");
        s.operator_stop = OperatorStop::Unsent;
        assert_eq!(state_word(&s, true).0, "Stop unsent");
        (s.connected, s.operator_stop, s.mode) = (true, OperatorStop::Holds, DuckMode::Stand);
        assert_eq!(state_word(&s, true).0, "E-STOP");
        // A robot tells its reason in words.
        (s.operator_stop, s.mode, s.stop) = (OperatorStop::None, DuckMode::EmergencyStop, None);
        for (told, word) in [("emergency_stop", "E-STOP"), ("fell", "Fallen"), ("out_of_range: head_yaw", "Fault")] {
            s.telemetry.limited_by.set(told);
            assert_eq!(state_word(&s, true).0, word);
        }
    }
}
