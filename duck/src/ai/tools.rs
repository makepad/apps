//! What the model can do with the duck: what it is told about them, how its calls are
//! read, and how they are carried out one after the other.
//!
//! Nothing here reaches the duck by itself. The [`Runner`] hands out [`Act`]s, which the app does
//! as if the operator had asked for them. Moving is refused while the operator's stop holds.
use super::voice::QuickReply;
use crate::audio::Call;
use crate::companion::host::Trackers;
use crate::companion::play_modes::Play;
use crate::companion::Outcome;
use crate::link::{kind, SkillRequest};
use crate::projector::{presets, web, LoopMode, ModelDialect, ProjectorContent, ANSWER_S, HELD};
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, Emotion, Motion, Notice, OperatorStop, Stick, UiCmd};
use fab_microduck::behavior::StopCause;
use fab_microduck::imu::projected_gravity;
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_strict_json::{obj, parse, s, Value};
use std::collections::VecDeque;
use std::path::Path;

pub const STOPPED: &str = "refused: operator E-STOP is active";
pub const EMERGENCY_STOP: &str = "emergency_stop";
pub const DOCKED: &str = "refused: the duck sits on its charger or on a desk, where only its head may move; the operator can switch the desk mode off";
/// What walks the duck about: an agent and the large model need the operator's "Click to Go" for it.
pub const WALKS: [&str; 10] = ["walk", "come_over", "follow_me", "kick_ball", "go_to_place", "go_to_point", "explore_frontier", "walk_to_object", "find_object", "scan_surroundings"];
const NO_PEOPLE: &str = "nothing tells the duck where people are yet; look with look_camera and walk in short steps";
const NO_BALL: &str = "nothing tells the duck where the ball is yet; look with look_camera and walk in short steps";
const TOOK_OVER: &str = "the operator took over";
const AWAY: &str = "the robot was away meanwhile; ask for it anew";
/// The longest text of one `say`, in characters: half a minute of speech.
const SAY_CHARS: usize = 400;
/// The fastest walk: forward, left (m/s), turning left (rad/s), either way. A real robot can fall off a
/// table, so it is asked for less.
const WALK_MOST: [f32; 3] = [0.45, 0.25, 1.2];
pub const LIVE_WALK_MOST: [f32; 3] = [0.15, 0.08, 0.8];
/// How often a walk is told again, s: well inside the duck's own deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How long the duck has to object to a command, s.
const SETTLE: f64 = 0.3;
/// How long a game may take to turn out impossible, s: the companion waits for [`SETTLE`] itself.
const BEGINS: f64 = 2. * SETTLE;
/// How long a picture may take, s, and how long after one the next is taken.
const LOOK: f64 = 3.;
const LOOK_EVERY: f64 = 1.5;
/// How long a slide may take until it is shown or refused, s: longer than the projector's own limit.
const PROJECT: f64 = ANSWER_S + 5.;
/// The longest title and caption of a slide, in characters.
const TITLE_CHARS: usize = 80;
const CAPTION_CHARS: usize = 300;

/// A call that was read and is within the duck's limits.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolCall {
    Status,
    Look,
    /// Forward, left (m/s), turning left (rad/s), and for how long (s).
    Walk([f32; 3], f32),
    Stop,
    Head([f32; 4]),
    BodyPose([f32; 3]),
    Emotion(Emotion),
    Skill(SkillRequest),
    Lamp([u8; 3]),
    Sound(Call),
    Say(String),
    EmergencyStop,
    Play(Play),
    StopPlaying,
    Project(ProjectorContent),
    ClearProjector,
}

const EMOTIONS: [(&str, Emotion); 6] = [
    ("neutral", Emotion::Neutral), ("happy", Emotion::Happy), ("curious", Emotion::Curious),
    ("alert", Emotion::Alert), ("excited", Emotion::Excited), ("sleepy", Emotion::Sleepy),
];
const SKILLS: [(&str, SkillRequest); 6] = [
    ("stand_up", SkillRequest::StandUp), ("sit_toggle", SkillRequest::SitToggle), ("ground_pick", SkillRequest::GroundPick),
    ("kick_left", SkillRequest::KickLeft), ("kick_right", SkillRequest::KickRight), ("roulade", SkillRequest::Roulade),
];
const DIALECTS: [(&str, ModelDialect); 2] = [("sandbox", ModelDialect::Sandbox), ("fab", ModelDialect::Fab)];
const YES_NO: [(&str, bool); 2] = [("true", true), ("false", false)];
const CALLS: [(&str, Call); 4] = [("quack", Call::Quack), ("chirp", Call::Chirp), ("trill", Call::Trill), ("squawk", Call::Squawk)];

/// Name, description, and the parameters' JSON schema: its properties and which are required.
const TOOLS: [(&str, &str, &str, &str); 22] = [
    ("duck_status", "How the duck is now: mode, the policy model it runs, E-STOP, battery, servo temperatures, tilt, and the nearest obstacle ahead.", "", ""),
    ("look_camera", "Takes a picture with the camera in the duck's head and shows it to you.", "", ""),
    ("walk", "Walks at a steady speed for a while, then stops by itself; answers when it has stopped. Speeds left out are 0. A real robot goes slower: at most 0.15, 0.08 and 0.8; the answer tells the speeds used.",
        r#""vx":{"type":"number","description":"forward, m/s, -0.45 to 0.45"},"vy":{"type":"number","description":"to the left, m/s, -0.25 to 0.25"},"yaw_rate":{"type":"number","description":"turning left, rad/s, -1.2 to 1.2"},"duration_s":{"type":"number","description":"seconds, at most 4"}"#, r#""duration_s""#),
    ("stop", "Stops walking at once, also a walk called just before. A walk ends by itself, so this is only for cutting one short.", "", ""),
    ("look_head", "Turns the head there and keeps it there, angles in rad. Angles left out are 0, which is straight ahead.",
        r#""neck_yaw":{"type":"number","description":"the neck, -0.52 to 0.52"},"head_pitch":{"type":"number","description":"positive looks down, -0.52 to 0.52"},"head_yaw":{"type":"number","description":"positive looks left, -0.87 to 0.87"},"head_roll":{"type":"number","description":"tilts the head, -0.43 to 0.43"}"#, ""),
    ("set_body_pose", "Leans or lowers the body while standing, and keeps it so. What is left out is 0, the resting stance.",
        r#""height":{"type":"number","description":"m above rest, -0.03 to 0.008"},"roll":{"type":"number","description":"rad, -0.08 to 0.08"},"pitch":{"type":"number","description":"rad, -0.12 to 0.12"}"#, ""),
    ("set_emotion", "Shows an emotion with head and beak for a few seconds.", r#""emotion":{"type":"string","enum":["neutral","happy","curious","alert","excited","sleepy"]}"#, r#""emotion""#),
    ("run_skill", "Starts a trained movement. Says so when the duck cannot do it.", r#""skill":{"type":"string","enum":["stand_up","sit_toggle","ground_pick","kick_left","kick_right","roulade"]}"#, r#""skill""#),
    ("set_lamp", "Sets the colour of the lamp in the face; all 0 is off.", r#""r":{"type":"integer","description":"0 to 255"},"g":{"type":"integer","description":"0 to 255"},"b":{"type":"integer","description":"0 to 255"}"#, r#""r","g","b""#),
    ("sound_call", "Makes a duck's sound.", r#""call":{"type":"string","enum":["quack","chirp","trill","squawk"]}"#, r#""call""#),
    ("say", "Speaks a text aloud now, before your answer is finished. Your answer itself is spoken too: do not repeat it here.", r#""text":{"type":"string","description":"at most 400 characters"}"#, r#""text""#),
    (EMERGENCY_STOP, "Cuts the power of all servos at once; the duck falls limp, this conversation's turn ends, and only the operator can undo it. For danger only.", "", ""),
    ("come_over", "Walks over to the person, around what stands in the way, stops in front of them and looks up at them. Answers when it is there, or why it is not.", "", ""),
    ("follow_me", "Walks after the person, a little behind them, and waits where they wait. Goes on until stop_playing.", "", ""),
    ("kick_ball", "Looks for the ball, walks up to it and kicks it. Answers when that is done, or why it is not.", "", ""),
    ("dance_party", "Dances on the spot for half a minute, to the music if the microphone hears some.", "", ""),
    ("stop_playing", "Ends following, coming over, the ball game or the dance at once.", "", ""),
    ("project_motion", "Shows an animated film on your projector: a story, a diagram that builds up, or a 3D scene that moves. You write it as one Splash document. \
2D layers are Text, Rect and Ellipse with at: vec2(x, y) from the top left; a value moves with tween(from, to, start_s, end_s, @ease_out). \
A Scene3D layer holds scene.Mesh and scene.Group3D children; scene.spin(vec3(0, 60, 0)) turns in degrees a second. Lists have no commas between their items, numbers have no quotes. Answers when it is shown, or with the lines that are wrong.",
        r#""title":{"type":"string"},"splash_code":{"type":"string","description":"the whole document"},"caption":{"type":"string","description":"one short sentence under it"}"#, r#""title","splash_code""#),
    ("project_model_3d", "Builds a 3D model and shows it on your projector on a turntable that can be turned by hand. Dialect sandbox is for coloured things, animals and toys, in m with Y up: \
m.box, m.sphere, m.cone, m.torus, m.lathe, each with material, pos and rot as vec3. Dialect fab is for solid parts to print, in mm with Y up: \
m.box, m.cylinder, m.sphere, m.ellipsoid, m.gear, joined by m.union(a, b), m.subtract(a, b), m.blend([a b], 2mm), and shown by object(part). Answers when it is shown, or with the lines that are wrong.",
        r#""title":{"type":"string"},"splash_code":{"type":"string","description":"the whole program"},"dialect":{"type":"string","enum":["sandbox","fab"]},"caption":{"type":"string","description":"one short sentence under it"}"#, r#""title","splash_code","dialect""#),
    ("play_synth", "Plays music or a sound that you write as a Splash score, at most 60 s, and shows its waves on your projector. \
A Loop plays an instrument by hits, a line of x and . in sixteenths, or by code with play(@c4, {dur: 0.5}) and sleep(beats); a Section names its loops, and the Score its sections. Answers when it plays, or with the lines that are wrong.",
        r#""title":{"type":"string"},"splash_score":{"type":"string","description":"the whole score"},"to_robot":{"type":"boolean","description":"true: from the robot's own loudspeaker"}"#, r#""title","splash_score""#),
    ("project_web", "Shows a public web page on your projector.", r#""title":{"type":"string"},"url":{"type":"string","description":"begins with https:// or http://"},"caption":{"type":"string","description":"one short sentence under it"}"#, r#""title","url""#),
    ("clear_projector", "Ends the film, model, music or page on your projector.", "", ""),
];

/// Whole programs that work, for the tools that take one.
const EXAMPLES: [(&str, &[(&str, &str)]); 3] = [
    ("project_motion", &[("Example", presets::HINT_MOTION)]),
    ("project_model_3d", &[("Example for sandbox", presets::HINT_SANDBOX), ("Example for fab", presets::HINT_FAB)]),
    ("play_synth", &[("Example", presets::HINT_SCORE)]),
];

pub fn specs() -> Vec<ToolSpec> {
    TOOLS.iter().map(|(name, words, properties, required)| {
        let mut words = String::from(*words);
        for (what, program) in EXAMPLES.iter().filter(|(of, _)| of == name).flat_map(|(_, programs)| *programs) {
            words.push_str(&format!("\n{what}:\n{program}"));
        }
        ToolSpec::new(*name, words, format!(r#"{{"type":"object","properties":{{{properties}}},"required":[{required}],"additionalProperties":false}}"#))
    }).collect()
}

/// The arguments of one call. Each may be used once, and none may be left over.
struct Args<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Args<'a> {
    fn take(&mut self, name: &str) -> Result<Option<&'a str>, String> {
        let Some(at) = self.0.iter().position(|(key, _)| *key == name) else { return Ok(None) };
        let (_, value) = self.0.swap_remove(at);
        if self.0.iter().any(|(key, _)| *key == name) {
            return Err(format!("{name} is given twice"));
        }
        Ok(Some(value))
    }

    fn needed(&mut self, name: &str) -> Result<&'a str, String> {
        self.take(name)?.ok_or_else(|| format!("{name} is missing"))
    }

    /// Words to show, cut to so many characters; none where they are left out.
    fn words(&mut self, name: &str, most: usize) -> Result<String, String> {
        Ok(self.take(name)?.unwrap_or_default().trim().chars().take(most).collect())
    }

    /// A JSON number, brought within the limits; 0 where it is left out.
    fn number(&mut self, name: &str, low: f32, high: f32) -> Result<f32, String> {
        let Some(text) = self.take(name)? else { return Ok(0.) };
        let value = match parse(text.trim().as_bytes()) {
            Ok(Value::Int(value)) => value as f64,
            Ok(Value::F64(value)) if value.is_finite() => value,
            _ => return Err(format!("{name} must be a number, not {text:?}")),
        };
        Ok(value.clamp(low.into(), high.into()) as f32)
    }

    fn title(&mut self) -> Result<String, String> {
        Ok(self.needed("title")?.trim().chars().take(TITLE_CHARS).collect())
    }

    fn one_of<T: Copy>(&mut self, name: &str, all: &[(&str, T)]) -> Result<T, String> {
        let word = self.needed(name)?.trim();
        all.iter().find(|(name, _)| *name == word).map(|(_, value)| *value).ok_or_else(|| {
            let names: Vec<_> = all.iter().map(|(name, _)| *name).collect();
            format!("{name} must be one of {}, not {word:?}", names.join(", "))
        })
    }
}

impl ToolCall {
    /// Reads a call as the hub hands it over: every value is its text.
    pub fn read(name: &str, args: &[(String, String)]) -> Result<Self, String> {
        let mut args = Args(args.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect());
        let call = match name {
            "duck_status" => Self::Status,
            "look_camera" => Self::Look,
            "walk" => {
                let [vx, vy, yaw] = WALK_MOST;
                let speeds = [args.number("vx", -vx, vx)?, args.number("vy", -vy, vy)?, args.number("yaw_rate", -yaw, yaw)?];
                let given = args.0.iter().any(|(key, _)| *key == "duration_s");
                let seconds = args.number("duration_s", 0., 4.)?;
                if !given || seconds <= 0. {
                    return Err("duration_s must be more than 0".into());
                }
                Self::Walk(speeds, seconds)
            }
            "stop" => Self::Stop,
            "look_head" => Self::Head([args.number("neck_yaw", -0.52, 0.52)?, args.number("head_pitch", -0.52, 0.52)?, args.number("head_yaw", -0.87, 0.87)?, args.number("head_roll", -0.43, 0.43)?]),
            "set_body_pose" => Self::BodyPose([args.number("height", -0.03, 0.008)?, args.number("roll", -0.08, 0.08)?, args.number("pitch", -0.12, 0.12)?]),
            "set_emotion" => Self::Emotion(args.one_of("emotion", &EMOTIONS)?),
            "run_skill" => Self::Skill(args.one_of("skill", &SKILLS)?),
            "set_lamp" => {
                let mut channel = |name: &str| {
                    let text = args.needed(name)?;
                    match parse(text.trim().as_bytes()) {
                        Ok(Value::Int(value)) => Ok(value.clamp(0, 255) as u8),
                        _ => Err(format!("{name} must be a whole number, not {text:?}")),
                    }
                };
                Self::Lamp([channel("r")?, channel("g")?, channel("b")?])
            }
            "sound_call" => Self::Sound(args.one_of("call", &CALLS)?),
            "say" => {
                let text = args.needed("text")?.trim();
                match text.chars().count() {
                    0 => return Err("text is empty".into()),
                    1..=SAY_CHARS => Self::Say(text.into()),
                    long => return Err(format!("text is too long: {long} of {SAY_CHARS} characters; say it in parts")),
                }
            }
            EMERGENCY_STOP => Self::EmergencyStop,
            "come_over" => Self::Play(Play::ComeOver),
            "follow_me" => Self::Play(Play::FollowMe),
            "kick_ball" => Self::Play(Play::KickBall),
            "dance_party" => Self::Play(Play::Dance),
            "stop_playing" => Self::StopPlaying,
            "project_motion" => Self::Project(ProjectorContent::Motion {
                title: args.title()?, splash_code: args.needed("splash_code")?.into(), caption: args.words("caption", CAPTION_CHARS)?, duration_s: None, loop_mode: LoopMode::Loop,
            }),
            "project_model_3d" => Self::Project(ProjectorContent::Model3d {
                title: args.title()?, dialect: args.one_of("dialect", &DIALECTS)?, splash_code: args.needed("splash_code")?.into(), caption: args.words("caption", CAPTION_CHARS)?,
            }),
            "play_synth" => {
                let given = args.0.iter().any(|(key, _)| *key == "to_robot");
                let to_robot = given && args.one_of("to_robot", &YES_NO)?;
                Self::Project(ProjectorContent::Synth { title: args.title()?, splash_score: args.needed("splash_score")?.into(), caption: String::new(), to_robot })
            }
            "project_web" => {
                let url = args.needed("url")?.trim();
                web::check_public(url)?;
                Self::Project(ProjectorContent::Web { title: args.title()?, url: url.into(), caption: args.words("caption", CAPTION_CHARS)?, typed: false })
            }
            "clear_projector" => Self::ClearProjector,
            _ => return Err(format!("there is no tool {name:?}")),
        };
        match args.0.first() {
            Some((extra, _)) => Err(format!("{name} takes no {extra}")),
            None => Ok(call),
        }
    }

    /// More than the head and the beak move for it. A dance is done with the head alone where it must be.
    pub fn leaves_desk(&self) -> bool {
        matches!(self, Self::Walk(..) | Self::BodyPose(_) | Self::Skill(_) | Self::Play(Play::ComeOver | Play::FollowMe | Play::KickBall))
    }

    /// The duck pushes for this one, so an emergency stop forbids it.
    pub fn moves(&self) -> bool {
        matches!(self, Self::Walk(..) | Self::Head(_) | Self::BodyPose(_) | Self::Skill(_) | Self::Play(_))
    }

    fn name(&self) -> &'static str {
        TOOLS[match self {
            Self::Status => 0,
            Self::Look => 1,
            Self::Walk(..) => 2,
            Self::Stop => 3,
            Self::Head(_) => 4,
            Self::BodyPose(_) => 5,
            Self::Emotion(_) => 6,
            Self::Skill(_) => 7,
            Self::Lamp(_) => 8,
            Self::Sound(_) => 9,
            Self::Say(_) => 10,
            Self::EmergencyStop => 11,
            Self::Play(Play::ComeOver) => 12,
            Self::Play(Play::FollowMe) => 13,
            Self::Play(Play::KickBall) => 14,
            Self::Play(Play::Dance) => 15,
            Self::StopPlaying => 16,
            Self::Project(ProjectorContent::Motion { .. }) => 17,
            Self::Project(ProjectorContent::Model3d { .. }) => 18,
            Self::Project(ProjectorContent::Synth { .. }) => 19,
            Self::Project(ProjectorContent::Web { .. }) => 20,
            Self::ClearProjector => 21,
        }].0
    }
}

/// What the app is to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Send(UiCmd),
    Call(Call),
    /// Take a picture and hand it to [`super::Brain::see`].
    Look,
    Say(String),
    /// What it has ready to say, at once and over everything else.
    Quick(QuickReply),
    EmergencyStop,
    /// Show this and tell [`super::Brain::projected`] what came of it.
    Project(ProjectorContent),
    ClearProjector,
}

/// The duck and what surrounds it, as the screen knows them at one moment.
pub struct Now<'a> {
    /// Seconds on a clock that only goes forward.
    pub at: f64,
    pub duck: &'a DuckSnapshot,
    /// The operator's stop holds, or was asked for and is not in the snapshot yet.
    pub stopped: bool,
    /// The simulator's clock stands still.
    pub paused: bool,
    /// The operator drives by hand.
    pub hands: bool,
    /// The operator lets the model see.
    pub sees: bool,
    /// Why nothing can be spoken, if so. [`super::Brain::tick`] fills it in.
    pub mute: Option<&'a str>,
    /// It may move nothing but its head and its beak: it is on its charger or on a desk.
    pub docked: bool,
}

/// A tool's answer: one JSON object, and whether it tells of a failure. The hub puts it between
/// `<tool_response>` tags.
pub type Reply = (String, bool);

pub fn done(name: &str, facts: Vec<(&str, Value)>) -> Reply {
    let head = [("ok", Value::Bool(true)), ("tool", s(name))];
    (obj(head.into_iter().chain(facts).collect()).to_json(), false)
}

pub fn failed(name: &str, why: impl Into<String>) -> Reply {
    (obj(vec![("ok", Value::Bool(false)), ("tool", s(name)), ("error", s(why))]).to_json(), true)
}

/// To three decimals; `null` where nothing was measured.
fn number(value: f32) -> Value {
    if value.is_finite() { Value::F64((f64::from(value) * 1e3).round() / 1e3) } else { Value::Null }
}

fn numbers(values: &[f32]) -> Value {
    Value::Arr(values.iter().map(|value| number(*value)).collect())
}

fn status(now: &Now, playing: Option<Play>) -> Reply {
    let duck = now.duck;
    let live = duck.source == DuckSource::LiveLink;
    let mut facts = vec![("source", s(if live { "live" } else { "sim" })), ("e_stop", Value::Bool(now.stopped))];
    if live && !duck.connected {
        // What it said last is no longer known to be so.
        facts.push(("connected", Value::Bool(false)));
        return done("duck_status", facts);
    }
    let temps = duck.servo_health.iter().filter(|servo| servo.online && servo.temp_c > 0.).map(|servo| servo.temp_c);
    let (low, high) = temps.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), t| (low.min(t), high.max(t)));
    let nearest = duck.tof_dist_mm.iter().zip(duck.tof_status).filter(|(_, status)| tof_is_usable(*status)).map(|(mm, _)| *mm).min();
    let gravity = if live && duck.body_imu.orientation_us.is_none() { f32::NAN } else { projected_gravity(duck.body_imu.quat_wxyz)[2] };
    let feeling = Emotion::ALL.into_iter().max_by(|a, b| duck.emotion_weights[*a as usize].total_cmp(&duck.emotion_weights[*b as usize]));
    let known = |text: &str| if text.is_empty() { Value::Null } else { s(text) };
    facts.extend([
        ("connected", Value::Bool(true)),
        ("mode", s(duck.mode.name())),
        ("stop_cause", duck.stop.map_or(Value::Null, |cause: StopCause| s(cause.name()))),
        ("paused", Value::Bool(now.paused)),
        ("fallen", Value::Bool(duck.fallen)),
        ("gravity_z", number(gravity)),
        ("battery_v", if duck.battery_v > 0. { number(duck.battery_v) } else { Value::Null }),
        ("servo_temp_c", numbers(&[low, high])),
        ("policy_model", known(duck.telemetry.policy_model.as_str())),
        // `held` and `limp`: the model is loaded and does not drive.
        ("policy_mode", known(duck.telemetry.policy_mode.as_str())),
        // A robot does not say how it feels.
        ("emotion", if live { Value::Null } else { feeling.map_or(Value::Null, |emotion| s(emotion.name())) }),
        ("playing", playing.map_or(Value::Null, |play| s(play.name()))),
        ("skill", duck.skill.map_or(Value::Null, |skill| s(crate::skill_name(skill)))),
        ("nearest_obstacle_m", nearest.map_or(Value::Null, |mm| number(f32::from(mm) * 1e-3))),
    ]);
    done("duck_status", facts)
}

/// The operator's stop holds, or is on its way.
fn is_stopped(now: &Now) -> bool {
    now.stopped || now.duck.operator_stop != OperatorStop::None
}

/// Why the duck will not do this now.
fn refusal(call: &ToolCall, now: &Now) -> Option<String> {
    let duck = now.duck;
    let live = duck.source == DuckSource::LiveLink;
    let why = match call {
        _ if call.moves() && is_stopped(now) => STOPPED,
        ToolCall::Status | ToolCall::Stop | ToolCall::StopPlaying | ToolCall::EmergencyStop => return None,
        ToolCall::Project(ProjectorContent::Synth { .. } | ProjectorContent::Web { .. }) if is_stopped(now) => HELD,
        // The projector is this app's own: it needs neither a robot nor its motors.
        ToolCall::Project(_) | ToolCall::ClearProjector => return None,
        ToolCall::Say(_) => return now.mute.map(Into::into),
        ToolCall::Look if !now.sees => "the operator has switched your vision off",
        _ if live && !duck.connected => "no robot is connected",
        _ if call.leaves_desk() && now.docked => DOCKED,
        _ if call.moves() && now.paused => "the simulator is paused; the operator can start it again",
        ToolCall::Walk(..) | ToolCall::Play(_) if now.hands => "the operator is driving",
        ToolCall::Walk(..) | ToolCall::Play(_) if !duck.mode.is_balancing() => "the duck is not standing; the operator must press Init, then Enable",
        ToolCall::Head(_) | ToolCall::BodyPose(_) if !duck.mode.has_torque() => "the servos are off; the operator must press Init, then Enable",
        ToolCall::BodyPose(_) if duck.is_bridge => "the robot's own system does not lean its body; use look_head",
        ToolCall::Emotion(_) if live => "the robot takes no emotions; use look_head or sound_call",
        ToolCall::Sound(call) if live && *call != Call::Quack => "the robot can only quack",
        _ => return None,
    };
    Some(why.into())
}

/// Why a call would be refused if it came now; `None` also for a tool that is not of this module.
pub fn objects(name: &str, args: &[(String, String)], now: &Now, trackers: &Trackers) -> Option<String> {
    if !TOOLS.iter().any(|(tool, ..)| *tool == name) {
        return None;
    }
    match ToolCall::read(name, args) {
        Ok(call) => refusal(&call, now).or_else(|| trackers.misses(&call).map(Into::into)),
        Err(why) => Some(why),
    }
}

impl Trackers {
    /// What nothing tells the duck, if the call needs it.
    fn misses(&self, call: &ToolCall) -> Option<&'static str> {
        match call {
            ToolCall::Play(Play::ComeOver | Play::FollowMe) if !self.person => Some(NO_PEOPLE),
            ToolCall::Play(Play::KickBall) if !self.ball => Some(NO_BALL),
            _ => None,
        }
    }
}

/// What the duck objected to, if it did. The beak is no tool's: only the speech moves it. And a duck
/// without policies still walks.
fn objection(notice: Notice) -> Option<String> {
    if matches!(notice, Notice::None | Notice::Connecting | Notice::NoState | Notice::NoPolicies | Notice::Refused(kind::BEAK)) {
        return None;
    }
    let mut words = String::new();
    crate::notice_text(notice, Path::new(""), &mut words);
    Some(words)
}

#[derive(Debug)]
enum Running {
    /// It is for the duck in that `session` alone. `stale` is the notice from before it.
    Walk { speeds: [f32; 3], began: f64, until: f64, due: f64, from: [f64; 3], session: u32, stale: Notice },
    /// The command is out; the duck may still object.
    Settle { until: f64, facts: Vec<(&'static str, Value)> },
    /// The picture is asked for `at` that time.
    Look { at: f64, asked: bool },
    /// The companion plays until it says how that ended. One that goes on without the turn counts as
    /// begun at that time.
    Play(Play, f64),
    /// The slide is being built, until then.
    Project { until: f64 },
}

/// Carries out the calls of one turn in their order, one at a time, and keeps their answers.
#[derive(Default)]
pub struct Runner {
    /// Calls that wait, each with the number of its answer and the duck's session it came in.
    queue: VecDeque<(usize, ToolCall, u32)>,
    running: Option<(usize, &'static str, Running)>,
    replies: Vec<Option<Reply>>,
    /// When the last picture was asked for.
    looked: Option<f64>,
    /// What there is to see people and the ball with.
    pub trackers: Trackers,
    /// The game that the duck plays now, and how the last one ended.
    pub playing: Option<Play>,
    pub ended: Option<(Play, Outcome)>,
    /// A game to begin, or to stop playing.
    pub asked: Option<Option<Play>>,
    /// The operator took over in this turn: the model does not get the duck up any more, which would
    /// give it back its torque.
    yielded: bool,
}

impl Runner {
    /// Takes a call. A stop does not wait for its turn.
    pub fn call(&mut self, name: &str, args: &[(String, String)], now: &Now, acts: &mut Vec<Act>) {
        let number = self.replies.len();
        self.replies.push(None);
        match ToolCall::read(name, args) {
            Err(why) => self.replies[number] = Some(failed(name, why)),
            Ok(ToolCall::EmergencyStop) => {
                acts.push(Act::EmergencyStop);
                self.replies[number] = Some(done(name, vec![]));
            }
            Ok(ToolCall::Stop) => {
                self.stop_walks("cut short by stop", now.at);
                // To nod is to turn the head several times.
                self.queue_out(|call| matches!(call, ToolCall::Head(_)), "cut short by stop");
                self.asked = Some(None);
                acts.push(stand_still());
                self.replies[number] = Some(done(name, vec![]));
            }
            Ok(ToolCall::StopPlaying) => {
                self.queue_out(|call| matches!(call, ToolCall::Play(_)), "cut short by stop_playing");
                self.asked = Some(None);
                self.replies[number] = Some(done(name, vec![]));
            }
            // At once: the stop may be over by the time its turn comes.
            Ok(call) if call.moves() && is_stopped(now) => self.replies[number] = Some(failed(name, STOPPED)),
            Ok(ToolCall::Skill(SkillRequest::StandUp)) if self.yielded => self.replies[number] = Some(failed(name, TOOK_OVER)),
            Ok(call) => self.queue.push_back((number, call, now.duck.session)),
        }
    }

    /// A call that is carried out elsewhere: the number of its answer, which [`Self::answer`] brings.
    pub fn elsewhere(&mut self) -> usize {
        self.replies.push(None);
        self.replies.len() - 1
    }

    pub fn answer(&mut self, number: usize, reply: Reply) {
        if let Some(place) = self.replies.get_mut(number) {
            *place = Some(reply);
        }
    }

    /// The number of the newest answer.
    pub fn newest(&self) -> Option<usize> {
        self.replies.len().checked_sub(1)
    }

    /// The answer with that number, if it is there.
    pub fn take_reply(&mut self, number: usize) -> Option<Reply> {
        self.replies.get_mut(number)?.take()
    }

    /// Forgets the answers that nobody waits for, unless something still goes on.
    pub fn rest(&mut self) {
        if self.queue.is_empty() && self.running.is_none() {
            self.replies.clear();
        }
    }

    /// Forgets the calls that wait and are such.
    fn queue_out(&mut self, is_such: impl Fn(&ToolCall) -> bool, why: &str) {
        self.queue.retain(|(number, call, _)| {
            let out = is_such(call);
            if out {
                self.replies[*number] = Some(failed(call.name(), why));
            }
            !out
        });
    }

    /// Ends the walk under way and forgets those that wait. Returns whether the duck was walking for one.
    pub fn stop_walks(&mut self, why: &str, at: f64) -> bool {
        self.queue_out(|call| matches!(call, ToolCall::Walk(..) | ToolCall::Play(_)), why);
        let ended = self.running.take_if(|(_, _, running)| matches!(running, Running::Walk { .. }));
        if let Some((number, name, Running::Walk { began, .. })) = ended {
            self.replies[number] = Some(failed(name, format!("{why} after {:.1} s", at - began)));
        }
        ended.is_some()
    }

    /// The operator moves the duck, or cuts its power. What waits must not undo that.
    pub fn yield_to_operator(&mut self, at: f64) {
        self.yielded = true;
        self.queue_out(|call| matches!(call, ToolCall::Skill(_)), TOOK_OVER);
        self.stop_walks(TOOK_OVER, at);
    }

    /// Forgets everything. Returns whether the duck was walking for it.
    pub fn clear(&mut self) -> bool {
        self.queue.clear();
        self.replies.clear();
        (self.asked, self.yielded) = (None, false);
        matches!(self.running.take(), Some((_, _, Running::Walk { .. })))
    }

    /// The answers in the order of the calls, once all are there.
    pub fn take_replies(&mut self) -> Option<Vec<Reply>> {
        if self.replies.is_empty() || self.replies.iter().any(Option::is_none) {
            return None;
        }
        Some(self.replies.drain(..).flatten().collect())
    }

    /// Whether the duck may still object to a command: another one now would wipe that out.
    pub fn settles(&self, at: f64) -> bool {
        match self.running {
            Some((_, _, Running::Settle { .. })) => true,
            Some((_, _, Running::Walk { began, .. })) => at - began <= SETTLE,
            _ => false,
        }
    }

    /// Whether a call of the model walks the duck now.
    pub fn walks(&self) -> bool {
        matches!(self.running, Some((_, _, Running::Walk { .. })))
    }

    /// Whether a picture is awaited.
    pub fn looks(&self) -> bool {
        matches!(self.running, Some((_, _, Running::Look { asked: true, .. })))
    }

    /// The picture is on its way to the model, or there is none.
    pub fn looked(&mut self, seen: Result<(), String>) {
        if let Some((number, name, _)) = self.running.take_if(|(_, _, running)| matches!(running, Running::Look { asked: true, .. })) {
            self.replies[number] = Some(match seen {
                Ok(()) => done(name, vec![("picture", s("attached"))]),
                Err(why) => failed(name, why),
            });
        }
    }

    /// Whether the answer to a slide is awaited.
    pub fn projects(&self) -> bool {
        matches!(self.running, Some((_, _, Running::Project { .. })))
    }

    /// The slide is shown, or this is why not.
    pub fn projected(&mut self, shown: Result<(), String>) {
        if let Some((number, name, _)) = self.running.take_if(|(_, _, running)| matches!(running, Running::Project { .. })) {
            self.replies[number] = Some(match shown {
                Ok(()) => done(name, vec![]),
                Err(why) => failed(name, why),
            });
        }
    }

    /// Goes on with the calls. Idle, it costs nothing.
    pub fn tick(&mut self, now: &Now, acts: &mut Vec<Act>) {
        loop {
            if let Some((number, name, Running::Play(play, begun))) = self.running {
                self.replies[number] = Some(match self.ended.take_if(|(ended, _)| *ended == play) {
                    Some((_, how @ Outcome::Done)) => done(name, vec![("outcome", s(how.words()))]),
                    Some((_, how)) => failed(name, how.words()),
                    None if now.at < begun => return,
                    None => {
                        let until = if play == Play::Dance { "it ends by itself, or with stop_playing" } else { "until stop_playing" };
                        done(name, vec![("started", s(play.name())), ("goes_on", s(until))])
                    }
                });
                self.running = None;
            }
            if let Some((number, name, running)) = &mut self.running {
                let Some(reply) = running.step(name, now, &mut self.looked, acts) else { return };
                self.replies[*number] = Some(reply);
                self.running = None;
            }
            let Some((number, call, session)) = self.queue.pop_front() else { return };
            let name = call.name();
            let unseen = self.trackers.misses(&call).map(Into::into);
            let away = (call.moves() && session != now.duck.session).then(|| AWAY.into());
            match refusal(&call, now).or(away).or(unseen) {
                Some(why) => self.replies[number] = Some(failed(name, why)),
                None => match Running::begin(call, now, self, acts) {
                    Ok(running) => self.running = Some((number, name, running)),
                    Err(reply) => self.replies[number] = Some(reply),
                },
            }
        }
    }
}

/// Whether the act lets go of the stick.
pub fn stands_still(act: &Act) -> bool {
    matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds == [0.; 3])
}

/// Lets go of the stick; that counts for whichever duck hears it.
pub fn stand_still() -> Act {
    Act::Send(UiCmd::Drive(Stick::now([0.; 3], 0)))
}

impl Running {
    /// Starts a call that is allowed. `Err` holds the answer of one that is done with that.
    fn begin(call: ToolCall, now: &Now, runner: &mut Runner, acts: &mut Vec<Act>) -> Result<Self, Reply> {
        let name = call.name();
        // Another robot, or this one after it was away, does not move for it.
        let scoped = |motion| UiCmd::Scoped(now.duck.session, motion);
        let (command, facts) = match call {
            ToolCall::Status => return Err(status(now, runner.playing)),
            ToolCall::Walk(speeds, seconds) => {
                let most = if now.duck.source == DuckSource::LiveLink { LIVE_WALK_MOST } else { WALK_MOST };
                let speeds = std::array::from_fn(|axis| speeds[axis].clamp(-most[axis], most[axis]));
                let (began, until) = (now.at, now.at + f64::from(seconds));
                return Ok(Self::Walk { speeds, began, until, due: began, from: now.duck.link_poses[0].pos, session: now.duck.session, stale: now.duck.notice });
            }
            // Pictures fill the conversation: they come one by one, with time for something to change.
            ToolCall::Look => return Ok(Self::Look { at: runner.looked.map_or(now.at, |last| now.at.max(last + LOOK_EVERY)), asked: false }),
            ToolCall::Emotion(emotion) => {
                acts.push(Act::Send(UiCmd::Express(emotion)));
                acts.extend(crate::EMOTIONS.iter().find(|(_, of, _)| *of == emotion).and_then(|(_, _, call)| *call).map(Act::Call));
                return Err(done(name, vec![("emotion", s(emotion.name()))]));
            }
            ToolCall::Sound(call) => {
                // The robot has its own voice; the simulator's is made here.
                acts.push(if now.duck.source == DuckSource::LiveLink { Act::Send(UiCmd::Quack) } else { Act::Call(call) });
                return Err(done(name, vec![]));
            }
            ToolCall::Say(text) => {
                acts.push(Act::Say(text));
                return Err(done(name, vec![]));
            }
            ToolCall::Play(play) => {
                (runner.asked, runner.ended) = (Some(Some(play)), None);
                return Ok(Self::Play(play, if play.ends_soon() { f64::INFINITY } else { now.at + BEGINS }));
            }
            ToolCall::Project(content) => {
                acts.push(Act::Project(content));
                return Ok(Self::Project { until: now.at + PROJECT });
            }
            ToolCall::ClearProjector => {
                acts.push(Act::ClearProjector);
                return Err(done(name, vec![]));
            }
            // These do not wait, see `Runner::call`.
            ToolCall::Stop | ToolCall::StopPlaying | ToolCall::EmergencyStop => return Err(done(name, vec![])),
            ToolCall::Head(head) => (scoped(Motion::Head(head)), vec![("neck_head_pitch_yaw_roll", numbers(&head))]),
            ToolCall::BodyPose(body) => (scoped(Motion::BodyPose(body)), vec![("height_roll_pitch", numbers(&body))]),
            ToolCall::Skill(skill) => (scoped(Motion::Skill(skill)), vec![("started", s(crate::skill_name(skill)))]),
            ToolCall::Lamp(rgb) => (UiCmd::Flashlight(rgb), vec![("rgb", Value::Arr(rgb.map(|v| Value::Int(v.into())).into()))]),
        };
        acts.push(Act::Send(command));
        Ok(Self::Settle { until: now.at + SETTLE, facts })
    }

    /// The answer, once it is over.
    fn step(&mut self, name: &str, now: &Now, looked: &mut Option<f64>, acts: &mut Vec<Act>) -> Option<Reply> {
        match self {
            Self::Walk { speeds, began, until, due, from, session, stale } => {
                let walked = number((now.at - *began) as f32);
                let call = ToolCall::Walk(*speeds, 0.);
                // The first command needs a moment to come back as an objection. Until then the notice may
                // be an older one.
                let notice = now.duck.notice;
                if notice != *stale {
                    *stale = Notice::None;
                }
                let away = (now.duck.session != *session).then(|| AWAY.into());
                let why = refusal(&call, now).or(away).or_else(|| objection(notice).filter(|_| notice != *stale || now.at - *began > SETTLE));
                if let Some(why) = why {
                    // Not while the operator drives: their stick has replaced this one.
                    if !now.hands && !now.stopped {
                        acts.push(stand_still());
                    }
                    return Some(failed(name, why));
                }
                if now.at >= *until {
                    acts.push(stand_still());
                    let mut facts = vec![("seconds", walked), ("vx_vy_yaw_rate", numbers(speeds))];
                    if now.duck.source == DuckSource::Sim {
                        let [x, y, _] = now.duck.link_poses[0].pos;
                        facts.push(("moved_m", number((x - from[0]).hypot(y - from[1]) as f32)));
                    }
                    // The duck may still object to a short one.
                    *self = Self::Settle { until: *began + SETTLE, facts };
                    return self.step(name, now, looked, acts);
                }
                if now.at >= *due {
                    *due = now.at + DRIVE_EVERY;
                    acts.push(Act::Send(UiCmd::Drive(Stick::now(*speeds, *session))));
                }
                None
            }
            // `Runner::tick` looks after it.
            Self::Play(..) => None,
            Self::Project { until } => (now.at > *until).then(|| failed(name, "the projector did not answer")),
            Self::Settle { until, .. } if now.at < *until => None,
            Self::Settle { facts, .. } => Some(match objection(now.duck.notice) {
                Some(why) => failed(name, why),
                None => done(name, std::mem::take(facts)),
            }),
            Self::Look { at, asked } => {
                if !*asked && now.at >= *at {
                    (*asked, *looked) = (true, Some(now.at));
                    *at = now.at;
                    acts.push(Act::Look);
                }
                (*asked && now.at > *at + LOOK).then(|| failed(name, "the camera gave no picture"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;
    use fab_microduck::behavior::DuckMode;

    fn args(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
    }

    fn read(name: &str, pairs: &[(&str, &str)]) -> Result<ToolCall, String> {
        ToolCall::read(name, &args(pairs))
    }

    fn standing(source: DuckSource) -> DuckSnapshot {
        let mut duck = DuckSnapshot::new(source);
        (duck.mode, duck.connected, duck.session) = (DuckMode::Stand, true, 3);
        duck
    }

    fn now(at: f64, duck: &DuckSnapshot) -> Now<'_> {
        Now { at, duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false }
    }

    /// One call, carried out until it is answered; what it did and the answer.
    fn run(name: &str, pairs: &[(&str, &str)], with: impl Fn(f64) -> Now<'static>) -> (Vec<Act>, Value, bool) {
        let (mut runner, mut acts, mut at) = (Runner::default(), vec![], 0.);
        runner.call(name, &args(pairs), &with(at), &mut acts);
        loop {
            runner.tick(&with(at), &mut acts);
            if let Some(replies) = runner.take_replies() {
                let [(json, is_error)] = &replies[..] else { panic!("{replies:?}") };
                let reply = parse(json.as_bytes()).unwrap();
                assert_eq!(reply.get("tool"), Some(&s(name)));
                assert_eq!(reply.get("ok"), Some(&Value::Bool(!is_error)));
                return (acts, reply, *is_error);
            }
            at += 0.01;
            assert!(at < 10.);
        }
    }

    fn leaked(duck: DuckSnapshot) -> &'static DuckSnapshot {
        Box::leak(Box::new(duck))
    }

    fn error(reply: &Value) -> &str {
        reply.get("error").and_then(Value::as_str).unwrap()
    }

    #[test]
    fn every_tool_is_described_and_read() {
        let calls = [
            ("duck_status", vec![], ToolCall::Status),
            ("look_camera", vec![], ToolCall::Look),
            ("walk", vec![("vx", "0.2"), ("yaw_rate", " -1 "), ("duration_s", "2")], ToolCall::Walk([0.2, 0., -1.], 2.)),
            ("stop", vec![], ToolCall::Stop),
            ("look_head", vec![("head_yaw", "0.5")], ToolCall::Head([0., 0., 0.5, 0.])),
            ("set_body_pose", vec![("height", "-0.01"), ("pitch", "0.05")], ToolCall::BodyPose([-0.01, 0., 0.05])),
            ("set_emotion", vec![("emotion", "sleepy")], ToolCall::Emotion(Emotion::Sleepy)),
            ("run_skill", vec![("skill", "kick_left")], ToolCall::Skill(SkillRequest::KickLeft)),
            ("set_lamp", vec![("r", "1"), ("g", "2"), ("b", "255")], ToolCall::Lamp([1, 2, 255])),
            ("sound_call", vec![("call", "trill")], ToolCall::Sound(Call::Trill)),
            ("say", vec![("text", " Hello, \"you\" ")], ToolCall::Say("Hello, \"you\"".into())),
            ("emergency_stop", vec![], ToolCall::EmergencyStop),
            ("come_over", vec![], ToolCall::Play(Play::ComeOver)),
            ("follow_me", vec![], ToolCall::Play(Play::FollowMe)),
            ("kick_ball", vec![], ToolCall::Play(Play::KickBall)),
            ("dance_party", vec![], ToolCall::Play(Play::Dance)),
            ("stop_playing", vec![], ToolCall::StopPlaying),
            ("project_motion", vec![("title", " Cube "), ("splash_code", "Motion{\n}"), ("caption", "It turns")], ToolCall::Project(ProjectorContent::Motion {
                title: "Cube".into(), splash_code: "Motion{\n}".into(), caption: "It turns".into(), duration_s: None, loop_mode: LoopMode::Loop,
            })),
            ("project_model_3d", vec![("title", "Cup"), ("splash_code", "object(cup)"), ("dialect", "fab")], ToolCall::Project(ProjectorContent::Model3d {
                title: "Cup".into(), dialect: ModelDialect::Fab, splash_code: "object(cup)".into(), caption: String::new(),
            })),
            ("play_synth", vec![("title", "Beep"), ("splash_score", "Score{}"), ("to_robot", "true")], ToolCall::Project(ProjectorContent::Synth {
                title: "Beep".into(), splash_score: "Score{}".into(), caption: String::new(), to_robot: true,
            })),
            ("project_web", vec![("title", "Ducks"), ("url", "https://example.com"), ("caption", "")], ToolCall::Project(ProjectorContent::Web {
                title: "Ducks".into(), url: "https://example.com".into(), caption: String::new(), typed: false,
            })),
            ("clear_projector", vec![], ToolCall::ClearProjector),
        ];
        let specs = specs();
        assert_eq!(specs.len(), calls.len());
        for (spec, (name, pairs, call)) in specs.iter().zip(&calls) {
            assert_eq!((spec.name.as_str(), call.name()), (*name, *name));
            assert_eq!(read(name, pairs).as_ref(), Ok(call));
            // Only what the schema names is taken, and what it requires is.
            let schema = parse(spec.parameters.as_bytes()).unwrap();
            let Some(Value::Obj(properties)) = schema.get("properties") else { panic!("{name}") };
            assert!(pairs.iter().all(|(key, _)| properties.iter().any(|(name, _)| name == key)));
            assert!(read(name, &[&pairs[..], &[("volume", "1")]].concat()).is_err(), "{name}");
            for required in schema.get("required").and_then(Value::as_arr).unwrap() {
                let without: Vec<_> = pairs.iter().copied().filter(|(key, _)| Some(*key) != required.as_str()).collect();
                assert!(read(name, &without).is_err(), "{name} without {required:?}");
            }
        }
        assert!(read("fly", &[]).is_err());
    }

    #[test]
    fn a_slide_is_answered_once_it_is_shown_or_refused() {
        let film = [("title", "x"), ("splash_code", "Motion{}")];
        // Neither a missing robot nor a stop keeps the projector dark, as long as nothing sounds.
        let duck = DuckSnapshot::new(DuckSource::LiveLink);
        let at = |at| Now { stopped: true, ..now(at, &duck) };
        for (shown, words) in [(Ok(()), "\"ok\":true"), (Err("3:7: no such layer".to_string()), "3:7: no such layer")] {
            let (mut runner, mut acts) = (Runner::default(), vec![]);
            runner.call("project_motion", &args(&film), &at(0.), &mut acts);
            runner.call("clear_projector", &[], &at(0.), &mut acts);
            (0..100).for_each(|i| runner.tick(&at(f64::from(i) * 0.01), &mut acts));
            assert!(matches!(&acts[..], [Act::Project(ProjectorContent::Motion { .. })]) && runner.projects(), "{acts:?}");
            assert!(runner.take_replies().is_none());
            let is_error = shown.is_err();
            runner.projected(shown);
            runner.tick(&at(1.1), &mut acts);
            let replies = runner.take_replies().unwrap();
            assert!(replies[0].0.contains(words) && replies[0].1 == is_error && !replies[1].1, "{replies:?}");
            assert_eq!(acts[1..], [Act::ClearProjector]);
            runner.projected(Ok(()));
            assert!(runner.take_replies().is_none(), "nobody asks any more");
        }
        let (mut runner, mut acts) = (Runner::default(), vec![]);
        runner.call("project_motion", &args(&film), &at(0.), &mut acts);
        runner.tick(&at(0.), &mut acts);
        runner.tick(&at(PROJECT + 1.), &mut acts);
        assert!(runner.take_replies().unwrap()[0].1, "it never answered");
    }

    #[test]
    fn nothing_sounds_while_the_duck_is_stopped() {
        let duck = DuckSnapshot::new(DuckSource::LiveLink);
        let calls: [(&str, &[(&str, &str)]); 3] = [
            ("play_synth", &[("title", "x"), ("splash_score", "x"), ("to_robot", "true")]), ("play_synth", &[("title", "x"), ("splash_score", "x")]),
            ("project_web", &[("title", "x"), ("url", "https://example.com/")]),
        ];
        for (name, arguments) in calls {
            for stopped in [true, false] {
                let (mut runner, mut acts) = (Runner::default(), vec![]);
                let now = Now { stopped, ..now(0., &duck) };
                runner.call(name, &args(arguments), &now, &mut acts);
                runner.tick(&now, &mut acts);
                assert_eq!((acts.is_empty(), runner.projects()), (stopped, !stopped), "{name}: {acts:?}");
                if stopped {
                    let replies = runner.take_replies().unwrap();
                    assert!(replies[0].1 && replies[0].0.contains("E-STOP"), "{replies:?}");
                }
            }
        }
    }

    #[test]
    fn a_slide_with_wrong_arguments_never_reaches_the_projector() {
        for url in ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "http://localhost/", "http://127.0.0.1:8080/", "example.com"] {
            assert!(read("project_web", &[("title", "x"), ("url", url)]).is_err(), "{url}");
        }
        assert!(read("project_model_3d", &[("title", "x"), ("splash_code", "x"), ("dialect", "stl")]).is_err());
        for to_robot in ["yes", "1", ""] {
            assert!(read("play_synth", &[("title", "x"), ("splash_score", "x"), ("to_robot", to_robot)]).is_err(), "{to_robot:?}");
        }
        let Ok(ToolCall::Project(content)) = read("play_synth", &[("title", &"x".repeat(500)), ("splash_score", "x")]) else { panic!() };
        assert_eq!((content.title().len(), content), (TITLE_CHARS, ProjectorContent::Synth { title: "x".repeat(TITLE_CHARS), splash_score: "x".into(), caption: String::new(), to_robot: false }));
    }

    #[test]
    fn the_examples_that_a_model_reads_are_the_ones_that_were_tried() {
        let specs = specs();
        for (name, program) in [("project_motion", presets::HINT_MOTION), ("project_model_3d", presets::HINT_SANDBOX), ("project_model_3d", presets::HINT_FAB), ("play_synth", presets::HINT_SCORE)] {
            assert!(specs.iter().any(|spec| spec.name == name && spec.description.contains(program)), "{name}");
        }
    }

    #[test]
    fn numbers_are_clamped_and_what_is_none_is_rejected() {
        assert_eq!(read("walk", &[("vx", "9"), ("vy", "-9"), ("yaw_rate", "1e30"), ("duration_s", "600")]), Ok(ToolCall::Walk([0.45, -0.25, 1.2], 4.)));
        assert_eq!(read("look_head", &[("neck_yaw", "-7"), ("head_pitch", "7"), ("head_yaw", "7"), ("head_roll", "-7")]), Ok(ToolCall::Head([-0.52, 0.52, 0.87, -0.43])));
        assert_eq!(read("set_body_pose", &[("height", "1"), ("roll", "-1"), ("pitch", "1")]), Ok(ToolCall::BodyPose([0.008, -0.08, 0.12])));
        assert_eq!(read("set_lamp", &[("r", "-5"), ("g", "256"), ("b", "0")]), Ok(ToolCall::Lamp([0, 255, 0])));
        for bad in ["NaN", "nan", "inf", "-Infinity", "1e999", "", "fast", "0.1 m/s", "\"0.1\"", "[1]", "{}", "null", "true", "0x1", "1,5"] {
            assert!(read("walk", &[("vx", bad), ("duration_s", "1")]).is_err(), "{bad}");
            assert!(read("look_head", &[("head_yaw", bad)]).is_err(), "{bad}");
            assert!(read("set_body_pose", &[("height", bad)]).is_err(), "{bad}");
            assert!(read("set_lamp", &[("r", bad), ("g", "0"), ("b", "0")]).is_err(), "{bad}");
        }
        for bad in [&[("vx", "0.1"), ("vx", "0.2"), ("duration_s", "1")][..], &[("duration_s", "0")], &[("duration_s", "-1")]] {
            assert!(read("walk", bad).is_err());
        }
        assert!(read("set_lamp", &[("r", "1.5"), ("g", "0"), ("b", "0")]).is_err());
        assert!(read("set_emotion", &[("emotion", "Happy!")]).is_err());
        assert!(read("say", &[("text", "  ")]).is_err());
        assert!(read("say", &[("text", &"é".repeat(400))]).is_ok());
        assert!(read("say", &[("text", &"é".repeat(401))]).is_err());
    }

    #[test]
    fn a_stop_refuses_all_that_moves_and_nothing_else() {
        let walk = [("vx", "0.2"), ("duration_s", "1")];
        let moves = [("walk", &walk[..]), ("look_head", &[("head_yaw", "0.2")]), ("set_body_pose", &[("roll", "0.1")]), ("run_skill", &[("skill", "stand_up")]), ("come_over", &[]), ("follow_me", &[]), ("kick_ball", &[]), ("dance_party", &[])];
        let duck = leaked(standing(DuckSource::Sim));
        let mut held = *duck;
        held.operator_stop = OperatorStop::Holds;
        let held = leaked(held);
        // Told by the button, before the snapshot knows; and the other way round.
        for (duck, stopped) in [(duck, true), (held, false), (held, true)] {
            let with = move |at| Now { stopped, ..now(at, duck) };
            for (name, pairs) in moves {
                let (acts, reply, is_error) = run(name, pairs, with);
                assert!(is_error && acts.is_empty(), "{name}: {acts:?}");
                assert_eq!(error(&reply), STOPPED);
            }
            for name in ["duck_status", "stop", "stop_playing", "emergency_stop"] {
                let (acts, _, is_error) = run(name, &[], with);
                assert!(!is_error, "{name}");
                assert!(acts.iter().all(|act| !matches!(act, Act::Send(command) if command.moves())));
            }
        }
    }

    #[test]
    fn what_was_asked_for_during_a_stop_never_moves_the_duck() {
        let duck = standing(DuckSource::Sim);
        let stopped = |at| Now { stopped: true, ..now(at, &duck) };
        let (mut runner, mut acts) = (Runner::default(), vec![]);
        runner.call("look_camera", &[], &stopped(0.), &mut acts);
        for (name, pairs) in [("walk", &[("vx", "0.2"), ("duration_s", "1")][..]), ("look_head", &[("head_yaw", "0.2")]), ("set_body_pose", &[]), ("run_skill", &[("skill", "roulade")])] {
            runner.call(name, &args(pairs), &stopped(0.), &mut acts);
        }
        runner.tick(&stopped(0.), &mut acts);
        // Init comes while the picture is still on its way.
        runner.tick(&now(1., &duck), &mut acts);
        runner.looked(Ok(()));
        (0..100).for_each(|i| runner.tick(&now(1. + f64::from(i) * 0.1, &duck), &mut acts));
        assert_eq!(acts, [Act::Look]);
        let replies = runner.take_replies().unwrap();
        assert!(!replies[0].1 && replies[1..].iter().all(|(json, is_error)| *is_error && json.contains(STOPPED)), "{replies:?}");
    }

    #[test]
    fn a_real_robot_walks_slowly_and_the_answer_says_so() {
        for (source, most) in [(DuckSource::Sim, [0.45, -0.25, 1.2]), (DuckSource::LiveLink, [0.15, -0.08, 0.8])] {
            let duck = leaked(standing(source));
            let (acts, reply, is_error) = run("walk", &[("vx", "9"), ("vy", "-9"), ("yaw_rate", "9"), ("duration_s", "1")], |at| now(at, duck));
            let (_, before) = acts.split_last().unwrap();
            assert!(!is_error && before.iter().all(|act| matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds == most)), "{before:?}");
            assert_eq!(reply.get("vx_vy_yaw_rate"), Some(&numbers(&most)));
        }
        let duck = leaked(standing(DuckSource::LiveLink));
        let (acts, ..) = run("walk", &[("vx", "-0.1"), ("duration_s", "1")], |at| now(at, duck));
        assert!(matches!(acts[0], Act::Send(UiCmd::Drive(stick)) if stick.speeds == [-0.1, 0., 0.]), "slower is left as it is");
    }

    #[test]
    fn a_walk_is_only_for_the_robot_that_was_there_when_it_was_asked_for() {
        let duck = standing(DuckSource::LiveLink);
        let mut again = duck;
        again.session += 1;
        let walk = args(&[("vx", "0.1"), ("duration_s", "4")]);
        let (mut runner, mut acts) = (Runner::default(), vec![]);
        (0..2).for_each(|_| runner.call("walk", &walk, &now(0., &duck), &mut acts));
        runner.tick(&now(0., &duck), &mut acts);
        acts.clear();
        // It was away for less than a frame. Neither the walk under way nor the one that waits goes on.
        (1..100).for_each(|i| runner.tick(&now(f64::from(i) * 0.1, &again), &mut acts));
        assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick))] if stick.speeds == [0.; 3]), "{acts:?}");
        assert!(runner.take_replies().unwrap().iter().all(|(json, is_error)| *is_error && json.contains(AWAY)));
        // Asked for anew, it walks.
        runner.call("walk", &walk, &now(10., &again), &mut acts);
        runner.tick(&now(10., &again), &mut acts);
        assert!(matches!(acts.last(), Some(Act::Send(UiCmd::Drive(stick))) if stick.speeds[0] == 0.1 && stick.session == again.session));
    }

    #[test]
    fn a_short_walk_waits_for_objections_and_the_beaks_are_nobodys() {
        let with = |notice| {
            let mut duck = standing(DuckSource::LiveLink);
            duck.notice = notice;
            leaked(duck)
        };
        let (free, driving, beak) = (with(Notice::None), with(Notice::Refused(kind::DRIVE)), with(Notice::Refused(kind::BEAK)));
        let short = [("vx", "0.1"), ("duration_s", "0.1")];
        // During the walk, and after its end.
        for from in [0.05, 0.2] {
            let (acts, reply, is_error) = run("walk", &short, |at| now(at, if at < from { free } else { driving }));
            assert!(is_error && error(&reply).contains("driving"), "{reply:?}");
            assert_eq!(acts.iter().filter(|act| matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds == [0.; 3])).count(), 1);
        }
        // One from before the walk is not its own.
        assert!(!run("walk", &short, |at| now(at, if at < 0.05 { driving } else { free })).2);
        for (name, pairs) in [("walk", &short[..]), ("run_skill", &[("skill", "stand_up")])] {
            assert!(!run(name, pairs, |at| now(at, beak)).2, "{name}");
        }
        // Meanwhile the speech leaves the beak alone.
        let (mut runner, mut acts) = (Runner::default(), vec![]);
        assert!(!runner.settles(0.));
        runner.call("walk", &args(&[("duration_s", "1")]), &now(0., free), &mut acts);
        runner.call("run_skill", &args(&[("skill", "stand_up")]), &now(0., free), &mut acts);
        for (at, settles) in [(0., true), (0.5, false), (1.1, true), (1.5, false)] {
            runner.tick(&now(at, free), &mut acts);
            assert_eq!(runner.settles(at), settles, "{at}");
        }
    }

    #[test]
    fn a_walk_is_repeated_and_ends_by_itself() {
        let duck = leaked(standing(DuckSource::Sim));
        let (acts, reply, is_error) = run("walk", &[("vx", "0.2"), ("duration_s", "2")], |at| now(at, duck));
        let Some((Act::Send(UiCmd::Drive(last)), before)) = acts.split_last() else { panic!("{acts:?}") };
        assert_eq!((last.speeds, is_error), ([0.; 3], false));
        assert!((35..=41).contains(&before.len()), "{}", before.len());
        assert!(before.iter().all(|act| matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds == [0.2, 0., 0.] && stick.session == 3)));
        assert!(matches!(reply.get("seconds"), Some(Value::F64(seconds)) if (2. ..2.02).contains(seconds)));
    }

    #[test]
    fn a_walk_ends_at_once_when_it_is_stopped_or_the_duck_cannot_go_on() {
        let duck = standing(DuckSource::Sim);
        let mut fallen = duck;
        fallen.mode = DuckMode::EmergencyStop;
        let walk = args(&[("vx", "0.2"), ("duration_s", "4")]);
        let started = |acts: &mut Vec<Act>| {
            let mut runner = Runner::default();
            runner.call("walk", &walk, &now(0., &duck), acts);
            runner.call("walk", &walk, &now(0., &duck), acts);
            runner.tick(&now(0., &duck), acts);
            assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick))] if stick.speeds[0] == 0.2));
            acts.clear();
            runner
        };
        let still = |acts: &[Act]| matches!(acts, [Act::Send(UiCmd::Drive(stick))] if stick.speeds == [0.; 3]);

        let (mut acts, later) = (vec![], now(1., &duck));
        let mut runner = started(&mut acts);
        runner.call("stop", &[], &later, &mut acts);
        assert!(still(&acts), "{acts:?}");
        let replies = runner.take_replies().unwrap();
        assert_eq!(replies.iter().map(|(_, is_error)| *is_error).collect::<Vec<_>>(), [true, true, false]);
        runner.tick(&later, &mut acts);
        assert!(still(&acts), "nothing walks on");

        // The operator's stop cuts the torque itself; a fall and hands on the keys end it too.
        for (now, sends) in [(Now { stopped: true, ..now(1., &duck) }, 0), (Now { hands: true, ..now(1., &duck) }, 0), (now(1., &fallen), 1)] {
            acts.clear();
            let mut runner = started(&mut acts);
            runner.tick(&now, &mut acts);
            assert_eq!(acts.len(), sends);
            assert!(sends == 0 || still(&acts));
            assert!(runner.take_replies().unwrap().iter().all(|(_, is_error)| *is_error));
        }
        acts.clear();
        assert!(started(&mut acts).clear(), "it walked");
        assert!(!Runner::default().clear());
    }

    #[test]
    fn the_duck_is_asked_and_its_objections_are_told() {
        let duck = leaked(standing(DuckSource::Sim));
        let (acts, reply, is_error) = run("run_skill", &[("skill", "kick_right")], |at| now(at, duck));
        assert_eq!((acts, is_error), (vec![Act::Send(UiCmd::Scoped(3, Motion::Skill(SkillRequest::KickRight)))], false));
        assert_eq!(reply.get("started"), Some(&s("right kick")));
        let mut refuses = *duck;
        refuses.notice = Notice::NeedsPolicy(SkillRequest::Roulade);
        let refuses = leaked(refuses);
        let (_, reply, is_error) = run("run_skill", &[("skill", "roulade")], |at| now(at, refuses));
        assert!(is_error && error(&reply).contains("roulade"), "{reply:?}");

        let with = |at| now(at, duck);
        assert_eq!(run("set_lamp", &[("r", "9"), ("g", "8"), ("b", "7")], with).0, [Act::Send(UiCmd::Flashlight([9, 8, 7]))]);
        assert_eq!(run("set_emotion", &[("emotion", "happy")], with).0, [Act::Send(UiCmd::Express(Emotion::Happy)), Act::Call(Call::Chirp)]);
        assert_eq!(run("sound_call", &[("call", "squawk")], with).0, [Act::Call(Call::Squawk)]);
        assert_eq!(run("say", &[("text", "Hi")], with).0, [Act::Say("Hi".into())]);
        assert_eq!(error(&run("say", &[("text", "Hi")], |at| Now { mute: Some("muted"), ..with(at) }).1), "muted");
        assert_eq!(run("emergency_stop", &[], with).0, [Act::EmergencyStop]);
        assert_eq!(run("look_head", &[], with).0, [Act::Send(UiCmd::Scoped(3, Motion::Head([0.; 4])))]);
        assert_eq!(run("set_body_pose", &[], with).0, [Act::Send(UiCmd::Scoped(3, Motion::BodyPose([0.; 3])))]);
        assert!(run("walk", &[("duration_s", "1")], |at| Now { paused: true, ..with(at) }).2);
        for (name, args) in [("walk", &[("vx", "0.1"), ("duration_s", "1")][..]), ("run_skill", &[("skill", "sit_toggle")]), ("set_body_pose", &[("height", "0.001")]), ("come_over", &[])] {
            assert_eq!(error(&run(name, args, |at| Now { docked: true, ..with(at) }).1), DOCKED, "{name}");
        }

        // A robot: what it cannot do, and what it can only do while it is there.
        let robot = leaked(standing(DuckSource::LiveLink));
        assert_eq!(run("sound_call", &[("call", "quack")], |at| now(at, robot)).0, [Act::Send(UiCmd::Quack)]);
        assert!(run("sound_call", &[("call", "chirp")], |at| now(at, robot)).2);
        assert!(run("set_emotion", &[("emotion", "happy")], |at| now(at, robot)).2);
        // One on its stock system moves its head, and is not even asked to lean.
        let bridge = leaked(DuckSnapshot { is_bridge: true, ..standing(DuckSource::LiveLink) });
        let (acts, reply, is_error) = run("set_body_pose", &[("height", "-0.01")], |at| now(at, bridge));
        assert!(acts.is_empty() && is_error && error(&reply).contains("look_head"), "{reply:?}");
        assert_eq!(run("look_head", &[], |at| now(at, bridge)).0.len(), 1);
        assert_eq!(run("set_body_pose", &[], |at| now(at, robot)).0.len(), 1);
        let gone = leaked(DuckSnapshot::new(DuckSource::LiveLink));
        for (name, pairs) in [("walk", &[("duration_s", "1")][..]), ("look_camera", &[]), ("set_lamp", &[("r", "1"), ("g", "1"), ("b", "1")])] {
            assert_eq!(error(&run(name, pairs, |at| now(at, gone)).1), "no robot is connected");
        }
    }

    #[test]
    fn pictures_come_one_by_one_and_answers_keep_their_order() {
        let duck = standing(DuckSource::Sim);
        let (mut runner, mut acts) = (Runner::default(), vec![]);
        for name in ["look_camera", "look_camera", "nonsense", "duck_status"] {
            runner.call(name, &[], &now(0., &duck), &mut acts);
        }
        runner.tick(&now(0., &duck), &mut acts);
        assert_eq!((&acts[..], runner.looks()), (&[Act::Look][..], true));
        runner.looked(Ok(()));
        runner.tick(&now(0.1, &duck), &mut acts);
        assert!(acts.len() == 1 && !runner.looks(), "the second waits a while");
        assert!(runner.take_replies().is_none());
        runner.tick(&now(1.6, &duck), &mut acts);
        assert_eq!(acts.len(), 2);
        // No picture comes this time.
        runner.tick(&now(4.7, &duck), &mut acts);
        let replies = runner.take_replies().unwrap();
        assert_eq!(replies.iter().map(|(_, is_error)| *is_error).collect::<Vec<_>>(), [false, true, true, false]);
        assert!(replies[3].0.contains("\"mode\":\"stand\""), "{}", replies[3].0);
        assert_eq!(error(&run("look_camera", &[], |at| Now { sees: false, ..now(at, leaked(duck)) }).1), "the operator has switched your vision off");
    }

    #[test]
    fn the_status_tells_what_is_known_and_no_more() {
        let mut duck = standing(DuckSource::Sim);
        (duck.battery_v, duck.body_imu.quat_wxyz) = (7.4, [0., 1., 0., 0.]);
        (duck.tof_dist_mm[5], duck.tof_status[5]) = (420, 5);
        (duck.servo_health[2].online, duck.servo_health[2].temp_c) = (true, 41.);
        let reply = parse(status(&now(0., &duck), None).0.as_bytes()).unwrap();
        for (name, value) in [("source", s("sim")), ("e_stop", Value::Bool(false)), ("battery_v", Value::F64(7.4)), ("gravity_z", Value::F64(1.)), ("nearest_obstacle_m", Value::F64(0.42)), ("servo_temp_c", Value::Arr(vec![Value::F64(41.); 2]))] {
            assert_eq!(reply.get(name), Some(&value), "{name}");
        }
        assert_eq!((reply.get("policy_model"), reply.get("policy_mode")), (Some(&Value::Null), Some(&Value::Null)));
        duck.telemetry.policy_model.set("velstand.onnx");
        duck.telemetry.policy_mode.set("held");
        // Of a real robot too.
        for source in [DuckSource::Sim, DuckSource::LiveLink] {
            (duck.source, duck.connected) = (source, true);
            let reply = parse(status(&now(0., &duck), None).0.as_bytes()).unwrap();
            assert_eq!((reply.get("policy_model"), reply.get("policy_mode")), (Some(&s("velstand.onnx")), Some(&s("held"))), "{source:?}");
        }
        let gone = DuckSnapshot::new(DuckSource::LiveLink);
        let reply = parse(status(&now(0., &gone), None).0.as_bytes()).unwrap();
        assert_eq!((reply.get("connected"), reply.get("mode")), (Some(&Value::Bool(false)), None));
    }

    #[test]
    fn a_game_is_begun_once_and_its_end_is_told_truthfully() {
        let duck = standing(DuckSource::Sim);
        let both = Trackers { person: true, ball: true };
        for (how, is_error) in [(Outcome::Done, false), (Outcome::Edge, true), (Outcome::NotFound, true)] {
            let (mut runner, mut acts) = (Runner { trackers: both, ..Runner::default() }, vec![]);
            ["come_over", "kick_ball", "dance_party"].into_iter().for_each(|name| runner.call(name, &[], &now(0., &duck), &mut acts));
            runner.tick(&now(0., &duck), &mut acts);
            assert_eq!(runner.asked.take(), Some(Some(Play::ComeOver)));
            // The end of another game is not its end.
            runner.ended = Some((Play::Dance, Outcome::Done));
            runner.tick(&now(1., &duck), &mut acts);
            assert_eq!(runner.asked, None, "the ball waits its turn");
            runner.ended = Some((Play::ComeOver, how));
            runner.tick(&now(2., &duck), &mut acts);
            assert_eq!(runner.asked.take(), Some(Some(Play::KickBall)));
            runner.ended = Some((Play::KickBall, how));
            runner.tick(&now(3., &duck), &mut acts);
            // The dance goes on without the turn, once it is known to have begun.
            assert_eq!(runner.asked.take(), Some(Some(Play::Dance)));
            runner.tick(&now(3.5, &duck), &mut acts);
            assert!(runner.take_replies().is_none());
            runner.tick(&now(3.7, &duck), &mut acts);
            let replies = runner.take_replies().unwrap();
            assert_eq!(replies.iter().map(|(_, is_error)| *is_error).collect::<Vec<_>>(), [is_error, is_error, false]);
            assert!(replies[0].0.contains(how.words()) && acts.is_empty(), "{replies:?} {acts:?}");
            // Nothing that was asked for before a stop begins after it.
            ["come_over", "follow_me", "stop_playing"].into_iter().for_each(|name| runner.call(name, &[], &now(4., &duck), &mut acts));
            runner.tick(&now(4., &duck), &mut acts);
            assert_eq!(runner.asked, Some(None));
        }
        // One that cannot begin is not said to have started.
        for (name, play) in [("follow_me", Play::FollowMe), ("dance_party", Play::Dance)] {
            let mut runner = Runner { trackers: both, ..Runner::default() };
            runner.call(name, &[], &now(0., &duck), &mut vec![]);
            runner.tick(&now(0., &duck), &mut vec![]);
            runner.ended = Some((play, Outcome::Refused));
            runner.tick(&now(0.02, &duck), &mut vec![]);
            assert!(matches!(&runner.take_replies().unwrap()[..], [(json, true)] if json.contains(Outcome::Refused.words())), "{name}");
        }
        // Without eyes for it, it says so and does not walk about.
        let mut runner = Runner::default();
        ["come_over", "follow_me", "kick_ball"].into_iter().for_each(|name| runner.call(name, &[], &now(0., &duck), &mut vec![]));
        runner.tick(&now(0., &duck), &mut vec![]);
        assert!(runner.asked.is_none() && runner.take_replies().unwrap().iter().all(|(json, is_error)| *is_error && json.contains("yet")));
    }

    #[test]
    fn waiting_and_walking_allocate_nothing() {
        let duck = standing(DuckSource::Sim);
        let (mut runner, mut acts) = (Runner::default(), Vec::with_capacity(4));
        assert_eq!(measured(|| runner.tick(&now(0., &duck), &mut acts)), 0);
        runner.call("walk", &args(&[("vx", "0.1"), ("duration_s", "4")]), &now(0., &duck), &mut acts);
        runner.tick(&now(0., &duck), &mut acts);
        let allocations = measured(|| {
            for frame in 1..200 {
                acts.clear();
                runner.tick(&now(f64::from(frame) / 60., &duck), &mut acts);
            }
        });
        assert_eq!(allocations, 0);
    }
}
