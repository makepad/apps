//! `duck_bridge`: DuckLinkV2 for a duck on its stock system, until MakepadOS speaks it there.
//!
//! It runs on the robot and asks the robot's own `robotctl` for everything, which talks to the
//! daemons' sockets: the robot's fall guard, limits and policies stay in charge. What `robotctl` has
//! no command for (driving, the body's pose, the beak) is answered with `Refused`, and nothing is guessed at a
//! walking robot. It tells so beforehand, by [`RobotState::is_bridge`]. The head goes by `robotctl robot look`,
//! which points the camera at a place before the torso: the way that a `Head` looks is kept, its roll is not. That is
//! a whole command for each look, so only the newest is sent, one after the other. The depth sensor's stream has no
//! documented form either and is not sent.
//!
//! The camera is only had as single raw pictures of 1.8 MB. On the robot they are made into small JPEG
//! pictures, each with the head's pose at its moment, for a driver that asks for video. One from
//! before there was video gets the small raw pictures that it asks for.
//!
//! The speaker and the microphones are ALSA's own `aplay` and `arecord`, where the robot has them. One of
//! each runs as long as it is needed: a sentence does not wait for a program to start.
//!
//! An emergency stop is `robotctl robot relax`, tried until it succeeds and the robot tells that it is
//! limp, and holds here until an Init succeeds, whoever drives by then. What moves the robot runs one command at a time, so that none
//! ends after a stop that came later.
//!
//! It listens on this machine alone unless told otherwise, as anyone who reaches it moves the robot:
//! `ssh -L 7788:127.0.0.1:7788 <robot>` brings it to a desk.
//!
//! `std` alone, so it also builds without the workspace:
//! `rustc --edition 2021 -O --target aarch64-unknown-linux-musl src/bin/duck_bridge.rs`
#[path = "../link.rs"]
mod link;

use link::{hear, kind, CameraFrame, CameraPose, FrameReader, FrameStamp, Heard, Message, Outbox, PolicySlotInfo, PoseSample, RobotState, ShortStr, SkillRequest, Telemetry, VideoFrame, WireMode, POLICY_SLOTS, SERVOS};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const PICTURE_WIDTH: usize = 320;
/// The same of a picture of the video, and its JPEG quality, 1 to 100.
const VIDEO_WIDTH: usize = 640;
const VIDEO_QUALITY: i32 = 80;
/// Where the robot's camera daemon keeps its frame rate.
const CAMERA_FILE: &str = "/run/mediad/camera.json";
const HEALTH_EVERY: Duration = Duration::from_secs(5);
/// How long a thread rests when there is nothing to do.
const REST: Duration = Duration::from_millis(2);
/// `robotctl` processes for a driver's commands at one time, and commands that wait for their turn.
const MOST_CHILDREN: usize = 8;
/// A stop that takes longer is tried again, as is one that failed, after a moment.
const STOP_TAKES: Duration = Duration::from_secs(2);
const STOP_AGAIN: Duration = Duration::from_millis(200);
/// Tries of a stop whose driver has left.
const LAST_TRIES: u32 = 3;
/// Looks begin no sooner after each other, and after so many that failed in a row the driver is told.
const LOOK_EVERY: Duration = Duration::from_millis(100);
const LOOK_TRIES: u32 = 3;
/// What only asks the robot something takes no longer, nor do the lamp and the voice.
const ANSWER_TAKES: Duration = Duration::from_secs(5);
/// A driver that takes nothing for this long is gone.
const STUCK: Duration = Duration::from_secs(2);

const USAGE: &str = "usage: duck_bridge [--listen 127.0.0.1:7788] [--robotctl robotctl]
                   [--robot-socket /run/robotd.sock] [--media-socket /run/mediad/media.sock]
                   [--speaker <ALSA device>] [--microphone <ALSA device>]";

#[derive(Clone)]
struct Options {
    listen: String,
    /// The program, and words that come before all others.
    robotctl: Vec<String>,
    /// Passed on to `robotctl`, which has the usual places by itself. Before its command: after a `--` they would be
    /// places to look at.
    sockets: Vec<String>,
    /// The programs that play and record, and the words for their devices.
    aplay: Vec<String>,
    arecord: Vec<String>,
}

fn options(mut words: impl Iterator<Item = String>) -> Option<Options> {
    let mut out = Options { listen: "127.0.0.1:7788".into(), robotctl: vec!["robotctl".into()], sockets: Vec::new(), aplay: vec!["aplay".into()], arecord: vec!["arecord".into()] };
    while let Some(word) = words.next() {
        match word.as_str() {
            "--listen" => out.listen = words.next()?,
            "--robotctl" => out.robotctl = vec![words.next()?],
            "--robot-socket" | "--media-socket" => out.sockets.extend([word, words.next()?]),
            "--speaker" => out.aplay.extend(["-D".into(), words.next()?]),
            "--microphone" => out.arecord.extend(["-D".into(), words.next()?]),
            _ => return None,
        }
    }
    Some(out)
}

impl Options {
    fn robotctl(&self, words: &[&str]) -> Command {
        let mut command = Command::new(&self.robotctl[0]);
        command.args(&self.robotctl[1..]).args(&self.sockets).args(words).stdin(Stdio::null());
        command
    }

    fn aplay(&self) -> Command {
        sound_command(&self.aplay, "1", "--buffer-time=40000")
    }

    /// It hands over 20 ms at a time.
    fn arecord(&self, channels: u8) -> Command {
        let mut command = sound_command(&self.arecord, if channels == 2 { "2" } else { "1" }, "--period-time=20000");
        // That there is no second microphone is nothing to tell.
        command.stderr(Stdio::null());
        command
    }
}

/// Raw samples at 16 kHz, mono or in pairs, on the program's pipe.
fn sound_command(program: &[String], channels: &str, timing: &str) -> Command {
    let mut command = Command::new(&program[0]);
    command.args(&program[1..]).args(["-q", "-r", "16000", "-f", "S16_LE", "-c", channels, "-t", "raw", timing]);
    command
}

/// Whether this machine has the program.
fn is_there(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// A child process that is ended and reaped with its owner, whichever way that ends.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A command that runs, and whose answer is short.
struct Asked {
    child: Reaped,
    since: Instant,
}

impl Asked {
    fn start(mut command: Command) -> Option<Self> {
        let child = Reaped(command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?);
        Some(Self { child, since: Instant::now() })
    }

    /// Waits for the answer, looking for it every `rest`, but no longer than it may take or `ended` allows.
    fn answer(mut self, rest: Duration, ended: &AtomicBool) -> Option<Output> {
        let child = &mut self.child.0;
        let status = loop {
            if let Some(status) = child.try_wait().ok()? {
                break status;
            }
            if ended.load(Ordering::Acquire) || self.since.elapsed() > ANSWER_TAKES {
                return None;
            }
            std::thread::sleep(rest);
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        child.stdout.take()?.read_to_end(&mut stdout).ok()?;
        child.stderr.take()?.read_to_end(&mut stderr).ok()?;
        Some(Output { status, stdout, stderr })
    }
}

fn ask(command: Command, ended: &AtomicBool) -> Option<Output> {
    Asked::start(command)?.answer(REST * 5, ended)
}

// ---- The robot's words ----

/// The end of the JSON value that `json` begins with.
fn value_end(json: &str) -> Option<usize> {
    let (mut depth, mut in_text, mut escaped) = (0, false, false);
    for (i, byte) in json.bytes().enumerate() {
        if in_text {
            (in_text, escaped) = (byte != b'"' || escaped, byte == b'\\' && !escaped);
            continue;
        }
        match byte {
            b'"' => in_text = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth == 0 => return Some(i),
            b'}' | b']' => depth -= 1,
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    (depth == 0 && !in_text).then_some(json.len())
}

/// The value of `key` in the JSON object `json`, not in those inside it.
fn field<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = json.trim_start().strip_prefix('{')?;
    loop {
        let (name, after) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
        let value = after.trim_start().strip_prefix(':')?.trim_start();
        let end = value_end(value)?;
        if name == key {
            return Some(value[..end].trim_end());
        }
        rest = value[end..].strip_prefix(',')?;
    }
}

/// An array of exactly `N` values, each read by `read`.
fn list<T: Copy + Default, const N: usize>(json: Option<&str>, read: fn(Option<&str>) -> Option<T>) -> Option<[T; N]> {
    let mut words = json?.strip_prefix('[')?.strip_suffix(']')?.split(',');
    let mut out = [T::default(); N];
    for value in &mut out {
        *value = read(words.next().map(str::trim))?;
    }
    words.next().is_none().then_some(out)
}

fn numbers<const N: usize>(json: Option<&str>) -> Option<[f32; N]> {
    list(json, number)
}

fn number(json: Option<&str>) -> Option<f32> {
    json?.parse().ok().filter(|v: &f32| v.is_finite())
}

/// A count, exact to its last digit.
fn count(json: Option<&str>) -> Option<u32> {
    json?.parse().ok()
}

/// A count in fewer bits; what is too large for them is their most.
fn small_count<T: TryFrom<u32> + From<u8> + std::ops::Not<Output = T>>(json: Option<&str>) -> Option<T> {
    count(json).map(|value| T::try_from(value).unwrap_or(!T::from(0)))
}

/// A text without its quotes. Names have nothing escaped in them.
fn text(json: Option<&str>) -> Option<&str> {
    json?.strip_prefix('"')?.strip_suffix('"')
}

/// The texts of an array, one behind the other.
fn texts<const N: usize>(json: Option<&str>) -> ShortStr<N> {
    let mut out = ShortStr::default();
    let mut rest = json.and_then(|json| json.strip_prefix('[')).unwrap_or_default();
    while let Some(end) = value_end(rest).filter(|end| *end > 0) {
        if let Some(word) = text(Some(rest[..end].trim())) {
            if !out.is_empty() {
                out.push(", ");
            }
            out.push(word);
        }
        let Some(after) = rest[end..].strip_prefix(',') else { break };
        rest = after;
    }
    out
}

/// The robot counts left leg, neck, head and mouth, right leg; the wire both legs, then the rest.
fn wire_order<T: Copy>(robot: [T; SERVOS]) -> [T; SERVOS] {
    std::array::from_fn(|i| match i {
        0..5 => robot[i],
        5..10 => robot[i + 5],
        _ => robot[i - 5],
    })
}

/// What `robotctl health` tells that the state does not. Zero is what it did not tell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Health {
    battery_v: f32,
    battery_pct: f32,
    cpu_temp_c: f32,
    cpu_khz: u32,
    motor_max_c: f32,
    motor_mean_c: f32,
    hottest_motor: ShortStr<16>,
    bus_consec_err: u16,
    imu_stale: u32,
    camera_fps: f32,
}

/// The answer of `robotctl health --json`; `None` where nothing measured is in it.
fn read_health_json(json: &str) -> Option<Health> {
    let robot = field(json, "robot").filter(|robot| robot.starts_with('{'))?;
    let at = |part: &str, name: &str| field(robot, part).and_then(|part| field(part, name));
    let value = |part: &str, name: &str| number(at(part, name)).unwrap_or_default();
    let health = Health {
        battery_v: value("battery", "volts"),
        battery_pct: value("battery", "percent"),
        cpu_temp_c: number(field(robot, "cpu_temp_c")).unwrap_or_default(),
        cpu_khz: count(at("cpu_throttle", "khz")).unwrap_or_default(),
        motor_max_c: value("motors", "max_c"),
        motor_mean_c: value("motors", "mean_c"),
        hottest_motor: ShortStr::of(text(at("motors", "hottest")).unwrap_or_default()),
        bus_consec_err: small_count(at("bus", "consecutive_errors")).unwrap_or_default(),
        imu_stale: count(at("imu", "stale_blocks")).unwrap_or_default(),
        camera_fps: number(field(json, "camera").and_then(|camera| field(camera, "fps"))).unwrap_or_default(),
    };
    (health.battery_v > 0. || health.cpu_temp_c > 0. || health.motor_max_c > 0.).then_some(health)
}

/// The same for people, from a `robotctl` that knows no `--json` there.
fn read_health(text: &str) -> Health {
    let line = |name: &str| text.lines().map(str::trim_start).find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).unwrap_or_default();
    let first = |text: &str| number(text.split_whitespace().next()).unwrap_or_default();
    let between = |text: &str| text.split_once('(').and_then(|(_, rest)| rest.split_once(')')).map_or(String::new(), |(inside, _)| inside.to_string());
    let (battery, motors, imu) = (line("battery"), line("motors"), line("imu"));
    Health {
        battery_v: first(battery),
        battery_pct: number(between(battery).strip_suffix('%')).unwrap_or_default(),
        cpu_temp_c: first(line("cpu")),
        motor_max_c: first(motors),
        motor_mean_c: motors.split_once('·').map_or(0., |(_, mean)| first(mean)),
        hottest_motor: ShortStr::of(&between(motors)),
        imu_stale: imu.split_once(',').and_then(|(_, stale)| count(stale.split_whitespace().next())).unwrap_or_default(),
        camera_fps: first(line("camera")),
        ..Default::default()
    }
}

/// What `robotctl policy list` tells: the file in each slot, and the slot that drives when nothing else
/// is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Policies {
    mode: ShortStr<24>,
    /// As long as the name of the running one, to be told apart from it. The wire has less room.
    models: [ShortStr<32>; POLICY_SLOTS.len()],
}

/// The file's name without its folders.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn read_policies(text: &str) -> Option<Policies> {
    let mut out = Policies::default();
    let mut rows = text.lines();
    loop {
        let line = rows.next()?.trim();
        if let Some(mode) = line.strip_prefix("mode:") {
            out.mode.set(mode.trim());
        }
        if line.starts_with("SLOT") {
            break;
        }
    }
    for row in rows {
        let mut words = row.split_whitespace();
        let slot = words.next().and_then(|name| POLICY_SLOTS.iter().position(|slot| *slot == name));
        if let (Some(slot), Some(model)) = (slot, words.nth(1).filter(|model| *model != "(none)")) {
            out.models[slot].set(file_name(model));
        }
    }
    Some(out)
}

impl Policies {
    /// Writes down what `running`, the robot's word for it, means: a slot, a file, or `held`.
    fn resolve(&self, running: &str, limp: bool, out: &mut Telemetry) {
        out.policy_slots = self.models.map(|model| PolicySlotInfo { model: ShortStr::of(model.as_str()), active: false });
        let slot_of = |name: &str| POLICY_SLOTS.iter().position(|slot| *slot == name);
        let file = file_name(running);
        let is_file = file.ends_with(".onnx");
        let slot = if is_file { self.models.iter().position(|model| !model.is_empty() && *model == ShortStr::of(file)) } else { slot_of(running) };
        // Nothing drives while it is held or limp: shown is what will.
        let next = slot.or_else(|| (running == "held").then(|| slot_of(self.mode.as_str()).unwrap_or(0)));
        if is_file {
            out.policy_model.set(file);
        } else if let Some(slot) = next {
            out.policy_model.set(self.models[slot].as_str());
        }
        out.policy_mode.set(match slot {
            _ if limp => "limp",
            Some(slot) => POLICY_SLOTS[slot],
            None => file,
        });
        if let Some(slot) = slot.filter(|_| !limp) {
            out.policy_slots[slot].active = true;
        }
    }
}

/// What is asked for every few seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slow {
    health: Health,
    policies: Policies,
}

/// The state in one line of `robotctl monitor --json`.
fn read_state(line: &str, Slow { health, policies }: &Slow) -> Option<RobotState> {
    if field(line, "method")? != "\"robot.state\"" {
        return None;
    }
    let state = field(line, "params")?;
    let (imu, safety, timing) = (field(state, "imu")?, field(state, "safety")?, field(state, "loop")?);
    let is = |name: &str| field(safety, name) == Some("true");
    let per_servo = |name: &str| numbers(field(state, name)).map(wire_order);
    let moving = |name: &str| field(state, "move").and_then(|moving| field(moving, name));
    let running = text(field(state, "policy")).unwrap_or_default();
    let mut telemetry = Telemetry {
        move_requested: numbers(moving("requested")).unwrap_or_default(),
        move_applied: numbers(moving("applied")).unwrap_or_default(),
        limited_by: texts(moving("limited_by")),
        safety_gain: small_count(field(safety, "gain")).unwrap_or_default(),
        impact_guard: list(field(state, "impact_guard"), small_count).map(wire_order).unwrap_or_default(),
        battery_pct: health.battery_pct,
        motor_max_c: health.motor_max_c,
        motor_mean_c: health.motor_mean_c,
        hottest_motor: health.hottest_motor,
        cpu_khz: health.cpu_khz,
        bus_consec_err: health.bus_consec_err,
        imu_stale: health.imu_stale,
        camera_fps: health.camera_fps,
        ..Default::default()
    };
    if telemetry.limited_by.is_empty() {
        telemetry.limited_by.set("none");
    }
    policies.resolve(running, is("limp"), &mut telemetry);
    let mode = if is("limp") {
        WireMode::Limp
    } else if running == "held" {
        WireMode::Idle
    } else if telemetry.move_applied != [0.; 3] {
        WireMode::Walk
    } else {
        WireMode::Stand
    };
    let joints_rad = per_servo("joints")?;
    Some(RobotState {
        mode,
        fallen: is("fallen"),
        limp: is("limp"),
        picked_up: is("picked_up"),
        quat_wxyz: numbers(field(imu, "quat"))?,
        gyro_rad_s: numbers(field(imu, "gyro"))?,
        position_m: field(state, "odom").and_then(|odom| numbers(field(odom, "position"))).unwrap_or_default(),
        joints_rad,
        goals_rad: per_servo("targets").unwrap_or(joints_rad),
        velocities_rad_s: per_servo("velocities").unwrap_or_default(),
        currents_ma: per_servo("currents_ma").unwrap_or_default(),
        temps_c: [0.; SERVOS],
        battery_v: health.battery_v,
        cpu_temp_c: health.cpu_temp_c,
        loop_hz: number(field(timing, "hz"))?,
        missed_ticks: field(timing, "missed")?.parse().ok()?,
        streams_video: true,
        is_bridge: true,
        // Whoever sends it knows what else the machine has.
        offers_mic: false,
        has_speaker: false,
        telemetry,
    })
}

/// One turn after the other: `b`, then `a`. Both w first.
fn turned([aw, ax, ay, az]: [f32; 4], [bw, bx, by, bz]: [f32; 4]) -> [f32; 4] {
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

/// The same turn as a quaternion of length one. `None` for one that is no turn.
fn unit(quat: [f32; 4]) -> Option<[f32; 4]> {
    let length = quat.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length > 0.5 && length.is_finite()).then(|| quat.map(|v| v / length))
}

/// Where the camera is while the robot is in `state`, which came from the same line. The line has it as the
/// torso sees it, and the torso by odometry. `None` where it tells only one of them.
fn read_pose(line: &str, state: &RobotState) -> Option<PoseSample> {
    let told = field(line, "params")?;
    let camera = field(told, "frames").and_then(|frames| field(frames, "camera"))?;
    let position = field(told, "odom").and_then(|odom| numbers::<3>(field(odom, "position")))?;
    let (at, turn) = (numbers::<3>(field(camera, "pos"))?, numbers(field(camera, "quat")).and_then(unit)?);
    let torso @ [w, x, y, z] = unit(state.quat_wxyz)?;
    let [_, ahead, left, up] = turned(turned(torso, [0., at[0], at[1], at[2]]), [w, -x, -y, -z]);
    let position_m = [position[0] + ahead, position[1] + left, position[2] + up];
    // A driver takes a number that is none for the end of the link.
    position_m.iter().all(|v| v.is_finite()).then(|| PoseSample {
        camera: CameraPose { position_m, quat_wxyz: turned(torso, turn) },
        // Behind both legs in the wire's order.
        head_rad: std::array::from_fn(|i| state.joints_rad[10 + i]),
    })
}

// ---- The camera ----

/// The picture's size among the numbers that `robotctl frame` prints: the pair that fits the file.
fn picture_size(text: &str, bytes: usize) -> Option<(usize, usize)> {
    let numbers: Vec<usize> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|word| word.parse().ok()).collect();
    numbers.windows(2).map(|pair| (pair[0], pair[1])).find(|&(w, h)| w % 2 == 0 && w.checked_mul(h).and_then(|n| n.checked_mul(2)) == Some(bytes) && bytes > 0)
}

/// Shrinks a UYVY picture to `to_width` or less, as RGB (BT.601, video range). Each pixel is the mean
/// of two neighbours in two rows, which is where the time and most of the noise go.
fn shrink_uyvy(uyvy: &[u8], (width, height): (usize, usize), to_width: usize) -> Option<CameraFrame> {
    if width < 2 || height == 0 || uyvy.len() != width * height * 2 {
        return None;
    }
    let to_width = to_width.min(width);
    let to_height = (height * to_width / width).max(1);
    let mut rgb = Vec::with_capacity(to_width * to_height * 3);
    for y in 0..to_height {
        let first = y * height / to_height;
        let rows = [first, (first + 1).min(height - 1)].map(|row| &uyvy[row * width * 2..][..width * 2]);
        for x in 0..to_width {
            let at = (x * width / to_width & !1).min(width - 2) * 2;
            let [a, b] = rows.map(|row| &row[at..at + 4]);
            let mean = |i: usize| (i32::from(a[i]) + i32::from(b[i]) + 1) / 2;
            let (u, v) = (mean(0) - 128, mean(2) - 128);
            let light = 298 * ((mean(1) + mean(3) + 1) / 2 - 16) + 128;
            rgb.extend([light + 409 * v, light - 100 * u - 208 * v, light + 516 * u].map(|c| (c >> 8).clamp(0, 255) as u8));
        }
    }
    Some(CameraFrame { width: u16::try_from(to_width).ok()?, height: u16::try_from(to_height).ok()?, rgb })
}

// ---- JPEG ----

/// Which coefficient comes when: the zigzag through a block's rows of eight.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The standard's example tables (ITU-T T.81, annex K): the steps for light and for colour, row by row.
const STEPS: [[u8; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62,
        18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// How many codes there are of each length, 1 to 16 bits, and what they stand for, the shortest first. The
/// tables for light serve the colours too, which costs a few hundredths in size.
const DC_CODES: ([u8; 16], [u8; 12]) = ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
const AC_CODES: ([u8; 16], [u8; 162]) = (
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
    [
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1,
        0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37,
        0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a,
        0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3,
        0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
        0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);

/// The code and its length for each symbol.
type Codes = [(u16, u8); 256];

fn codes(counts: &[u8; 16], symbols: &[u8]) -> Codes {
    let (mut out, mut code, mut symbols) = ([(0, 0); 256], 0, symbols.iter());
    for (length, count) in (1..).zip(counts) {
        for symbol in symbols.by_ref().take(usize::from(*count)) {
            out[usize::from(*symbol)] = (code, length);
            code += 1;
        }
        code <<= 1;
    }
    out
}

type Block = [[f32; 8]; 8];

/// Bits on their way into a JPEG's bytes.
struct Bits<'a> {
    out: &'a mut Vec<u8>,
    waiting: u64,
    count: u32,
}

impl Bits<'_> {
    fn put(&mut self, bits: u32, count: u32) {
        self.waiting = self.waiting << count | u64::from(bits);
        self.count += count;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.waiting >> self.count) as u8;
            self.out.push(byte);
            // So that no marker appears within the picture.
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }

    /// A number behind the code for its length and `zeros` before it.
    fn put_number(&mut self, codes: &Codes, zeros: u32, value: i32) {
        let length = 32 - value.unsigned_abs().leading_zeros();
        let (code, bits) = codes[(zeros << 4 | length) as usize];
        self.put(code.into(), bits.into());
        // A negative one as its ones' complement.
        self.put((value - i32::from(value < 0)) as u32 & ((1 << length) - 1), length);
    }

    fn put_block(&mut self, dc: &Codes, ac: &Codes, block: &[i32; 64], last_dc: &mut i32) {
        self.put_number(dc, 0, block[0] - std::mem::replace(last_dc, block[0]));
        let mut zeros = 0;
        for &at in &ZIGZAG[1..] {
            // The most that the codes have room for.
            let value = block[usize::from(at)].clamp(-1023, 1023);
            if value == 0 {
                zeros += 1;
                continue;
            }
            while zeros > 15 {
                let (code, bits) = ac[0xf0];
                self.put(code.into(), bits.into());
                zeros -= 16;
            }
            self.put_number(ac, zeros, value);
            zeros = 0;
        }
        if zeros > 0 {
            let (code, bits) = ac[0];
            self.put(code.into(), bits.into());
        }
    }
}

/// One of a picture's three planes: whole blocks of eight by eight, filled up with the picture's edge.
#[derive(Default)]
struct Plane {
    width: usize,
    bytes: Vec<u8>,
}

impl Plane {
    /// Begins a plane with room for `width` by `height`, and `side` pixels to a whole number of blocks.
    fn begin(&mut self, width: usize, height: usize, side: usize) {
        self.width = width.next_multiple_of(side);
        self.bytes.clear();
        self.bytes.reserve(self.width * height.next_multiple_of(side));
    }

    /// Adds the row whose pixels are the means of `count` bytes each, given as their sums.
    fn push_row(&mut self, sums: &[u64], count: usize, tone: &[u8; 256]) {
        // One division a row. With 48 bits behind the point a sum of bytes never fills 64.
        let scale = (1 << 48) / count as u64;
        self.bytes.extend(sums.iter().map(|sum| tone[(sum * scale + (1 << 47) >> 48) as usize]));
        let last = self.bytes[self.bytes.len() - 1];
        self.bytes.resize(self.bytes.len().next_multiple_of(self.width), last);
    }

    /// Repeats the last row until there are whole blocks.
    fn finish(&mut self, side: usize) {
        while self.bytes.len() % (self.width * side) != 0 {
            self.bytes.extend_from_within(self.bytes.len() - self.width..);
        }
    }

    fn block(&self, column: usize, row: usize) -> Block {
        let rows = &self.bytes[row * 8 * self.width..];
        std::array::from_fn(|y| {
            let pixels: &[u8; 8] = rows[y * self.width + column * 8..].first_chunk().unwrap_or(&[128; 8]);
            pixels.map(|v| f32::from(v) - 128.)
        })
    }
}

/// Makes the camera's UYVY pictures into baseline JPEG, half as many colours as pixels each way. Its
/// buffers are used again for the next picture.
struct Jpeg {
    /// All that comes before the picture's size, and all between that and its bits.
    head: Vec<u8>,
    middle: Vec<u8>,
    /// One by the step of each coefficient, for light and colour.
    scales: [Block; 2],
    waves: Block,
    waves_across: Block,
    codes: [Codes; 2],
    /// The camera's light goes from 16 to 235 and its colours from 16 to 240, a JPEG's from 0 to 255.
    tones: [[u8; 256]; 2],
    planes: [Plane; 3],
    sums: [Vec<u64>; 2],
}

impl Jpeg {
    fn new(quality: i32) -> Self {
        let percent = if quality < 50 { 5000 / quality.max(1) } else { 200 - 2 * quality.min(100) };
        let steps = STEPS.map(|table| table.map(|step| ((i32::from(step) * percent + 50) / 100).clamp(1, 255) as u8));
        let mut head = vec![0xff, 0xd8];
        head.extend_from_slice(b"\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00");
        for (i, table) in (0..).zip(&steps) {
            head.extend_from_slice(&[0xff, 0xdb, 0, 67, i]);
            head.extend(ZIGZAG.map(|at| table[usize::from(at)]));
        }
        head.extend_from_slice(&[0xff, 0xc0, 0, 17, 8]);
        // Three planes, the first with four blocks for each one of the others.
        let mut middle = vec![3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1];
        for (class, counts, symbols) in [(0, &DC_CODES.0, &DC_CODES.1[..]), (0x10, &AC_CODES.0, &AC_CODES.1[..])] {
            middle.extend_from_slice(&[0xff, 0xc4, 0, 19 + symbols.len() as u8, class]);
            middle.extend_from_slice(counts);
            middle.extend_from_slice(symbols);
        }
        middle.extend_from_slice(&[0xff, 0xda, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
        let wave = |u: usize, x: usize| {
            let height = if u == 0 { 0.5f32.sqrt() } else { 1. };
            0.5 * height * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.).cos()
        };
        let tone = |middle: f32, from: f32, range: f32| std::array::from_fn(|i| ((i as f32 - from) * 255. / range + middle).round().clamp(0., 255.) as u8);
        Self {
            head,
            middle,
            scales: steps.map(|table| std::array::from_fn(|v| std::array::from_fn(|u| 1. / f32::from(table[v * 8 + u])))),
            waves: std::array::from_fn(|u| std::array::from_fn(|x| wave(u, x))),
            waves_across: std::array::from_fn(|x| std::array::from_fn(|u| wave(u, x))),
            codes: [codes(&DC_CODES.0, &DC_CODES.1), codes(&AC_CODES.0, &AC_CODES.1)],
            tones: [tone(0., 16., 219.), tone(128., 128., 224.)],
            planes: Default::default(),
            sums: Default::default(),
        }
    }

    /// The block's waves, down and across, in whole steps.
    fn transform(&self, block: &Block, scales: &Block) -> [i32; 64] {
        let product = |a: &Block, b: &Block| -> Block {
            let mut out = [[0.; 8]; 8];
            for (out, a) in out.iter_mut().zip(a) {
                for (a, b) in a.iter().zip(b) {
                    (0..8).for_each(|i| out[i] += a * b[i]);
                }
            }
            out
        };
        let waves = product(&product(&self.waves, block), &self.waves_across);
        // Rounded to the nearest: a cast alone would round towards zero.
        std::array::from_fn(|i| (waves[i / 8][i % 8] * scales[i / 8][i % 8] + 32768.5) as i32 - 32768)
    }

    /// Shrinks the picture by the least whole number that makes it `to_width` or less, and splits it into its
    /// planes. Returns the size it has then.
    fn split(&mut self, uyvy: &[u8], (width, height): (usize, usize), to_width: usize) -> (usize, usize) {
        let by = width.div_ceil(to_width);
        let (to_width, to_height) = (width / by, (height / by).max(1));
        let row = |y: usize| &uyvy[y.min(height - 1) * width * 2..][..width * 2];
        let ([light, colour], [y_plane, u_plane, v_plane]) = (&mut self.sums, &mut self.planes);
        y_plane.begin(to_width, to_height, 16);
        for y in 0..to_height {
            light.clear();
            light.resize(to_width, 0);
            for from in 0..by {
                for (sum, pixels) in light.iter_mut().zip(row(y * by + from).chunks_exact(by * 2)) {
                    *sum += u64::from(pixels.as_chunks::<2>().0.iter().map(|[_, y]| u32::from(*y)).sum::<u32>());
                }
            }
            y_plane.push_row(light, by * by, &self.tones[0]);
        }
        y_plane.finish(16);
        // Each colour is that of two by two pixels, of which the camera has one for every two in a row.
        let across = width / 2 / by;
        for plane in [&mut *u_plane, &mut *v_plane] {
            plane.begin(to_width.div_ceil(2), to_height.div_ceil(2), 8);
        }
        for y in 0..to_height.div_ceil(2) {
            colour.clear();
            colour.resize(across * 2, 0);
            let (u_sums, v_sums) = colour.split_at_mut(across);
            for from in 0..by * 2 {
                for ((u, v), pixels) in u_sums.iter_mut().zip(&mut *v_sums).zip(row(y * by * 2 + from).chunks_exact(by * 4)) {
                    for pair in pixels.as_chunks::<4>().0 {
                        *u += u64::from(pair[0]);
                        *v += u64::from(pair[2]);
                    }
                }
            }
            u_plane.push_row(u_sums, by * by * 2, &self.tones[1]);
            v_plane.push_row(v_sums, by * by * 2, &self.tones[1]);
        }
        u_plane.finish(8);
        v_plane.finish(8);
        (to_width, to_height)
    }

    /// The picture as JPEG, `to_width` wide or less, and its size. `out` is emptied first.
    fn encode(&mut self, uyvy: &[u8], (width, height): (usize, usize), to_width: usize, out: &mut Vec<u8>) -> Option<(u16, u16)> {
        if width < 2 || width % 2 != 0 || height == 0 || uyvy.len() != width * height * 2 {
            return None;
        }
        let (to_width, to_height) = self.split(uyvy, (width, height), to_width.max(2));
        let size = (u16::try_from(to_width).ok()?, u16::try_from(to_height).ok()?);
        out.clear();
        out.extend_from_slice(&self.head);
        out.extend_from_slice(&size.1.to_be_bytes());
        out.extend_from_slice(&size.0.to_be_bytes());
        out.extend_from_slice(&self.middle);
        let mut bits = Bits { out, waiting: 0, count: 0 };
        let [dc, ac] = &self.codes;
        let mut last = [0; 3];
        for row in 0..to_height.div_ceil(16) {
            for column in 0..to_width.div_ceil(16) {
                for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let block = self.transform(&self.planes[0].block(column * 2 + x, row * 2 + y), &self.scales[0]);
                    bits.put_block(dc, ac, &block, &mut last[0]);
                }
                for plane in 1..3 {
                    let block = self.transform(&self.planes[plane].block(column, row), &self.scales[1]);
                    bits.put_block(dc, ac, &block, &mut last[plane]);
                }
            }
        }
        // Ones up to the end of the last byte.
        bits.put(0x7f, 7);
        out.extend_from_slice(&[0xff, 0xd9]);
        Some(size)
    }
}

// ---- The robot's commands ----

/// The colour the lamp knows that is nearest, and how bright.
fn lamp(rgb: [u8; 3]) -> Option<(&'static str, f32)> {
    let most = rgb.into_iter().max().filter(|&most| most > 0)?;
    let color = match rgb.map(|c| c > most / 2) {
        [true, true, true] => "white",
        [true, true, false] => "yellow",
        [true, false, true] => "magenta",
        [false, true, true] => "cyan",
        [true, ..] => "red",
        [_, true, _] => "green",
        _ => "blue",
    };
    Some((color, f32::from(most) / 255.))
}

/// A place 1 m away that a head in this pose looks at, forward, left and up. The stock robot's neck servo turns
/// the other way round than its head's, and the head yaws on top of both.
fn gaze([neck, pitch, yaw, _]: [f32; 4]) -> [f32; 3] {
    let ((down, ahead), (left, along)) = ((pitch - neck).sin_cos(), yaw.sin_cos());
    [ahead * along, left, -down * along]
}

/// The words for `robotctl`, or `None` where it has none for this.
fn words(message: &Message) -> Option<Vec<String>> {
    let plain = |words: &[&str]| Some(words.iter().map(|word| word.to_string()).collect());
    match message {
        Message::Init => plain(&["robot", "init"]),
        // The robot's own policy is what gets it up.
        Message::Enable | Message::Skill(SkillRequest::StandUp) => plain(&["robot", "enable"]),
        // Nobody is there to answer whether it may fall.
        Message::Relax | Message::EStop => plain(&["robot", "relax", "--yes"]),
        Message::Head(head) => {
            // Rounded first, and a zero has no sign. What is left of one would read as an option.
            let [x, y, z] = gaze(*head).map(|v| format!("{:.3}", (v * 1000.).round() / 1000. + 0.));
            plain(&["robot", "look", "--", &x, &y, &z])
        }
        Message::Skill(SkillRequest::SitToggle) => plain(&["robot", "do", "sit_toggle"]),
        Message::Skill(SkillRequest::GroundPick) => plain(&["robot", "do", "ground_pick"]),
        Message::Skill(SkillRequest::KickLeft) => plain(&["robot", "do", "kick_left"]),
        Message::Skill(SkillRequest::KickRight) => plain(&["robot", "do", "kick_right"]),
        Message::Skill(SkillRequest::Roulade) => plain(&["robot", "do", "roulade"]),
        Message::Quack => plain(&["quack"]),
        Message::Flashlight(rgb) => match lamp(*rgb) {
            Some((color, brightness)) => plain(&["flashlight", "on", "--color", color, "--brightness", &format!("{brightness:.2}")]),
            None => plain(&["flashlight", "off"]),
        },
        _ => None,
    }
}

/// Whether a command turns the servos on or off, or moves them. These run one at a time.
fn is_actuator(message: &Message) -> bool {
    matches!(message, Message::Init | Message::Enable | Message::Relax | Message::EStop | Message::Skill(_))
}

struct Job {
    message: Message,
    child: Reaped,
    since: Instant,
}

impl Job {
    /// `None` while it runs.
    fn result(&mut self) -> Option<bool> {
        match self.child.0.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(ExitStatus::success(&status)),
            Err(_) => Some(false),
        }
    }
}

/// What the robot is being told. It outlives the drivers, and with it the stop.
struct Commands {
    options: Options,
    /// An emergency stop holds: until an Init succeeds nothing else may move the robot.
    estopped: bool,
    /// The robot has not taken the stop yet; it is tried from the given moment on.
    owes_stop: Option<Instant>,
    /// When the last try succeeded. What the robot tells just after may be from before.
    relaxed: Instant,
    /// The one command to the servos that runs, and those after it.
    actuator: Option<Job>,
    waiting: VecDeque<Message>,
    /// The lamp and the voice.
    others: Vec<Job>,
    /// The look that runs, the newest one after it, when that may begin, and how many failed in a row.
    look: Option<Job>,
    next_look: Option<Message>,
    look_due: Instant,
    looks_failed: u32,
}

impl Commands {
    fn new(options: Options) -> Self {
        Self { options, estopped: false, owes_stop: None, relaxed: Instant::now(), actuator: None, waiting: VecDeque::new(), others: Vec::new(), look: None, next_look: None, look_due: Instant::now(), looks_failed: 0 }
    }

    fn start(&self, message: Message) -> Result<Job, Message> {
        let Some(words) = words(&message) else { return Err(message) };
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match self.options.robotctl(&words).stdout(Stdio::null()).spawn() {
            Ok(child) => Ok(Job { message, child: Reaped(child), since: Instant::now() }),
            Err(_) => Err(message),
        }
    }

    fn stop(&mut self, out: &mut Outbox) {
        self.estopped = true;
        self.give_way(out);
        if self.owes_stop.is_none() {
            self.owes_stop = Some(Instant::now());
        }
    }

    /// Ends what moves the robot or is about to, so that it cannot come after what follows. A stop
    /// that runs goes on.
    fn give_way(&mut self, out: &mut Outbox) {
        (self.look, self.next_look) = (None, None);
        for message in self.waiting.drain(..) {
            out.push(&Message::Refused(message.kind()));
        }
        if let Some(job) = self.actuator.take_if(|job| job.message != Message::EStop) {
            out.push(&Message::Refused(job.message.kind()));
        }
    }

    /// Takes a driver's command.
    fn take(&mut self, message: Message, out: &mut Outbox) {
        let refused = Message::Refused(message.kind());
        match message {
            Message::EStop => return self.stop(out),
            // Nothing drives, so it already stands still.
            Message::Drive([0., 0., 0.]) => return,
            Message::Enable | Message::Skill(_) | Message::Drive(_) if self.estopped => return out.push(&refused),
            // A head that is moved sends many: the newest counts. The driver knows of its stop.
            Message::Head(_) => {
                if !self.estopped {
                    self.next_look = Some(message);
                }
                return;
            }
            // Torque off waits for nothing either.
            Message::Relax if !self.estopped => self.give_way(out),
            _ => {}
        }
        // The last process is the servos' own, so that no hanging lamp or voice is in their way.
        let (is_actuator, room) = (is_actuator(&message), MOST_CHILDREN - 1);
        if words(&message).is_none() || if is_actuator { self.waiting.len() } else { self.others.len() } >= room {
            out.push(&refused);
        } else if is_actuator {
            self.waiting.push_back(message);
        } else {
            match self.start(message) {
                Ok(job) => self.others.push(job),
                Err(_) => out.push(&refused),
            }
        }
    }

    /// Follows what runs and starts what is next. What `robotctl` could not do is the driver's to
    /// know, a stop above all.
    fn turn(&mut self, out: &mut Outbox) {
        self.others.retain_mut(|job| {
            let result = job.result().or_else(|| (job.since.elapsed() > ANSWER_TAKES).then_some(false));
            if result == Some(false) {
                out.push(&Message::Refused(job.message.kind()));
            }
            result.is_none()
        });
        self.follow_look(out);
        if let Some(job) = &mut self.actuator {
            let is_stop = job.message == Message::EStop;
            let result = job.result().or_else(|| (is_stop && job.since.elapsed() > STOP_TAKES).then_some(false));
            let Some(done) = result else { return };
            if !done {
                out.push(&Message::Refused(job.message.kind()));
            }
            match job.message {
                Message::EStop if done => (self.owes_stop, self.relaxed) = (None, Instant::now()),
                Message::EStop => self.owes_stop = Some(Instant::now() + STOP_AGAIN),
                Message::Init if done => self.estopped = false,
                _ => {}
            }
            self.actuator = None;
        }
        let next = match self.owes_stop {
            Some(at) if at > Instant::now() => return,
            Some(_) => Message::EStop,
            None => match self.waiting.pop_front() {
                Some(message) => message,
                None => return self.begin_look(out),
            },
        };
        // One that ended after this would turn the head again.
        self.look = None;
        match self.start(next) {
            Ok(job) => self.actuator = Some(job),
            Err(message) => {
                out.push(&Message::Refused(message.kind()));
                if message == Message::EStop {
                    self.owes_stop = Some(Instant::now() + STOP_AGAIN);
                }
            }
        }
    }

    fn follow_look(&mut self, out: &mut Outbox) {
        let Some(job) = &mut self.look else { return };
        let Some(done) = job.result().or_else(|| (job.since.elapsed() > ANSWER_TAKES).then_some(false)) else { return };
        self.look = None;
        self.judge_look(done, out);
    }

    /// One look may fail for what passes; a robot that cannot do it is told of once.
    fn judge_look(&mut self, done: bool, out: &mut Outbox) {
        self.looks_failed = if done { 0 } else { self.looks_failed.saturating_add(1) };
        if self.looks_failed == LOOK_TRIES {
            out.push(&Message::Refused(kind::HEAD));
        }
    }

    fn begin_look(&mut self, out: &mut Outbox) {
        if self.look.is_some() || Instant::now() < self.look_due {
            return;
        }
        let Some(message) = self.next_look.take() else { return };
        self.look_due = Instant::now() + LOOK_EVERY;
        match self.start(message) {
            Ok(job) => self.look = Some(job),
            Err(_) => self.judge_look(false, out),
        }
    }

    /// Checks what the robot tells against the stop, and returns the mode to show. The robot does not
    /// know of a stop, only that it is limp; one that is not must not read as stopped, and is told again.
    fn check(&mut self, state: &RobotState) -> WireMode {
        if !self.estopped || self.owes_stop.is_some() {
            return state.mode;
        }
        // An Init brings the torque back before it succeeds.
        let begins = self.actuator.as_ref().is_some_and(|job| job.message == Message::Init);
        if state.limp || begins && state.mode != WireMode::Walk {
            return WireMode::EmergencyStop;
        }
        if self.actuator.is_none() && self.relaxed.elapsed() > STOP_AGAIN {
            self.owes_stop = Some(Instant::now());
        }
        state.mode
    }

    /// The driver left. What it asked for ends with it, but for torque off, which is seen through.
    fn leave(&mut self) {
        let mut out = Outbox::default();
        self.others.clear();
        (self.look, self.next_look, self.looks_failed) = (None, None, 0);
        self.waiting.retain(|message| *message == Message::Relax);
        self.actuator.take_if(|job| !matches!(job.message, Message::EStop | Message::Relax));
        let until = Instant::now() + (STOP_TAKES + STOP_AGAIN) * LAST_TRIES;
        while (self.owes_stop.is_some() || self.actuator.is_some() || !self.waiting.is_empty()) && Instant::now() < until {
            self.turn(&mut out);
            std::thread::sleep(REST);
        }
        self.waiting.clear();
        self.actuator = None;
    }
}

// ---- Sound ----

/// Frames that wait for the speaker. A driver sends hardly more than it can play, so there are this many
/// only while it hangs.
const SOUND_WAITS: usize = 64;
/// After this long without speech its end is pushed out of the buffer; and after this long the speaker is
/// free for others.
const SPEECH_ENDS: Duration = Duration::from_millis(60);
const SPEAKER_RESTS: Duration = Duration::from_secs(30);
/// A program that ends sooner than this did not work, and is tried again later and later.
const SOUND_LIVES: Duration = Duration::from_secs(1);
const SOUND_AGAIN: Duration = Duration::from_millis(50);
const SOUND_TRIES: u32 = 4;
const SPEAKER_RATE: usize = 16_000;
/// What a driver sends, and how much of it is one sample for the speaker.
const SPEECH_RATE: usize = 24_000;

/// A program that a thread of its own feeds or reads, and that another one ends at any moment without
/// waiting for either.
#[derive(Default)]
struct Sound(Mutex<Run>);

#[derive(Default)]
struct Run {
    /// Counts the ends. Whatever was meant for the program before the last one is not wanted any more.
    round: u32,
    /// The program shall run.
    is_wanted: bool,
    child: Option<Reaped>,
}

impl Sound {
    fn run(&self) -> std::sync::MutexGuard<'_, Run> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn round(&self) -> u32 {
        self.run().round
    }

    /// The round in which the program shall run now.
    fn wanted(&self) -> Option<u32> {
        let run = self.run();
        run.is_wanted.then_some(run.round)
    }

    fn want(&self) {
        self.run().is_wanted = true;
    }

    fn end(&self) {
        let mut run = self.run();
        (run.round, run.is_wanted) = (run.round.wrapping_add(1), false);
        if let Some(child) = &mut run.child {
            let _ = child.0.kill();
        }
    }

    /// Starts the program, unless its round is over. That may take a while, so nobody is kept from
    /// [`Self::end`] meanwhile; if that came the program goes again.
    fn start(&self, round: u32, spawn: impl FnOnce() -> std::io::Result<Child>) -> Option<(Option<ChildStdin>, Option<ChildStdout>)> {
        if self.round() != round {
            return None;
        }
        let mut child = Reaped(spawn().ok()?);
        let pipes = (child.0.stdin.take(), child.0.stdout.take());
        let mut run = self.run();
        // One that is over is waited for only after the lock is given back.
        let over = if run.round == round { run.child.replace(child) } else { Some(child) };
        let is_on = run.round == round;
        drop(run);
        drop(over);
        is_on.then_some(pipes)
    }

    fn has_ended(&self) -> bool {
        self.run().child.as_mut().is_none_or(|child| !matches!(child.0.try_wait(), Ok(None)))
    }

    /// Ends the program if it still runs, and waits for that without keeping others from [`Self::end`].
    fn reap(&self) {
        let child = self.run().child.take();
        drop(child);
    }
}

/// Ends the programs whichever way the connection ends; else their threads would never see that.
struct Silence<'a>([&'a Sound; 2]);

impl Drop for Silence<'_> {
    fn drop(&mut self) {
        self.0.iter().for_each(|sound| sound.end());
    }
}

/// Makes two samples out of three. A filter keeps what is too high for 16 kHz from sounding as something
/// else.
struct ToSpeaker {
    /// For a sample that falls on one of the input, and one halfway between two.
    taps: [[f32; Self::TAPS]; 2],
    /// The input that the next samples still need.
    kept: Vec<f32>,
    is_between: bool,
}

impl ToSpeaker {
    /// Samples of the input on each side.
    const HALF: usize = 16;
    const TAPS: usize = 2 * Self::HALF;

    fn new() -> Self {
        // Half the level at 6.9 kHz.
        let cut = 2. * 6900. / SPEECH_RATE as f32;
        let taps = [0., 0.5f32].map(|between| {
            let mut taps: [f32; Self::TAPS] = std::array::from_fn(|i| {
                let at = (i as f32 - (Self::HALF - 1) as f32 - between) * std::f32::consts::PI;
                let wave = if at == 0. { cut } else { (at * cut).sin() / at };
                wave * (0.5 + 0.5 * (at / Self::HALF as f32).cos())
            });
            let sum: f32 = taps.iter().sum();
            taps.iter_mut().for_each(|tap| *tap /= sum);
            taps
        });
        Self { taps, kept: vec![0.; Self::HALF - 1], is_between: false }
    }

    /// Adds what `pcm` makes to `out`, as bytes for the speaker.
    fn push(&mut self, pcm: &[i16], out: &mut Vec<u8>) {
        self.kept.extend(pcm.iter().map(|v| f32::from(*v)));
        let mut from = 0;
        while let Some(input) = self.kept.get(from..from + Self::TAPS) {
            let sample: f32 = input.iter().zip(&self.taps[usize::from(self.is_between)]).map(|(v, tap)| v * tap).sum();
            out.extend((sample.round() as i16).to_le_bytes());
            from += if self.is_between { 2 } else { 1 };
            self.is_between = !self.is_between;
        }
        self.kept.drain(..from);
    }
}

/// When a program that keeps failing is tried again.
#[derive(Default)]
struct Tries {
    count: u32,
    again: Option<Instant>,
}

impl Tries {
    fn may(&self) -> bool {
        self.again.is_none_or(|at| Instant::now() >= at)
    }

    /// It ended by itself after so long. Returns whether there is no point in going on.
    fn failed(&mut self, lived: Duration) -> bool {
        self.count = if lived < SOUND_LIVES { self.count + 1 } else { 1 };
        self.again = Some(Instant::now() + SOUND_AGAIN * (1 << self.count.min(5)));
        self.count >= SOUND_TRIES
    }
}

/// Plays what a driver sends, each with the round of the speaker in which it came.
fn play(options: &Options, speaker: &Sound, speech: Receiver<(u32, Vec<i16>)>, out: SyncSender<Message>, ended: &AtomicBool) {
    let (mut pipe, mut round, mut since) = (None::<ChildStdin>, 0, Instant::now());
    let (mut filter, mut tries, mut bytes) = (ToSpeaker::new(), Tries::default(), Vec::new());
    // The end of the last speech is still in the filter and in the program's buffer.
    let (mut owes_end, mut spoke) = (false, Instant::now());
    // Of each program it is told once that it takes nothing.
    let mut is_told = false;
    while !ended.load(Ordering::Acquire) {
        bytes.clear();
        match speech.recv_timeout(SPEECH_ENDS) {
            Ok((of, _)) if of != speaker.round() => continue,
            Ok((of, pcm)) => {
                if of != round {
                    (pipe, round, filter) = (None, of, ToSpeaker::new());
                    speaker.reap();
                }
                filter.push(&pcm, &mut bytes);
                (owes_end, spoke) = (true, Instant::now());
            }
            Err(RecvTimeoutError::Timeout) if owes_end => {
                filter.push(&[0; SPEECH_RATE / 16], &mut bytes);
                owes_end = false;
            }
            Err(RecvTimeoutError::Timeout) => {
                if pipe.is_some() && (spoke.elapsed() > SPEAKER_RESTS || speaker.round() != round) {
                    pipe = None;
                    speaker.reap();
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if pipe.is_some() && speaker.has_ended() {
            pipe = None;
            speaker.reap();
            if speaker.round() == round && tries.failed(since.elapsed()) {
                let _ = out.send(Message::Refused(kind::SPEAKER));
                tries = Tries::default();
            }
        }
        if pipe.is_none() && tries.may() {
            (since, is_told) = (Instant::now(), false);
            let spawn = || options.aplay().stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
            match speaker.start(round, || spawn().inspect_err(|e| eprintln!("duck_bridge: {} does not start: {e}", options.aplay.join(" ")))) {
                Some((stdin, _)) => pipe = stdin,
                None if speaker.round() == round && tries.failed(Duration::ZERO) => _ = out.send(Message::Refused(kind::SPEAKER)),
                None => {}
            }
        }
        // It waits while the program has enough; its end breaks the pipe, which is seen the next time.
        if let Some(pipe) = &mut pipe {
            if let Err(e) = pipe.write_all(&bytes) {
                // One that was ended on purpose takes nothing either.
                if speaker.round() == round && !std::mem::replace(&mut is_told, true) {
                    eprintln!("duck_bridge: {} takes no sound: {e}", options.aplay.join(" "));
                }
            }
        }
    }
    drop(pipe);
    speaker.reap();
}

/// Tells what the robot hears while a driver wants that.
fn record(options: &Options, microphone: &Sound, out: SyncSender<Message>, refuse: SyncSender<Message>, ended: &AtomicBool) {
    // Two for a direction; not every robot has them.
    let (mut channels, mut tries) = (2, Tries::default());
    while !ended.load(Ordering::Acquire) {
        let Some(round) = microphone.wanted().filter(|_| tries.may()) else {
            std::thread::sleep(REST * 10);
            continue;
        };
        let since = Instant::now();
        let pipes = microphone.start(round, || options.arecord(channels).stdin(Stdio::null()).stdout(Stdio::piped()).spawn());
        let mut heard = false;
        if let Some((_, Some(mut sound))) = pipes {
            // 20 ms.
            let mut bytes = vec![0; SPEAKER_RATE / 50 * 2 * usize::from(channels)];
            while sound.read_exact(&mut bytes).is_ok() {
                heard = true;
                let pcm = bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                // A driver that is behind misses some.
                let _ = out.try_send(Message::Mic { channels, pcm });
            }
        }
        microphone.reap();
        if microphone.wanted() != Some(round) {
            tries = Tries::default();
        } else if !heard && channels == 2 {
            channels = 1;
        } else if tries.failed(since.elapsed()) {
            microphone.end();
            let _ = refuse.send(Message::Refused(kind::LISTEN));
            (channels, tries) = (2, Tries::default());
        }
    }
}

// ---- One connection ----

/// Where Linux keeps files in memory alone. 55 MB of pictures a second would wear out a robot's flash.
const MEMORY: &str = "/dev/shm";

/// A folder of its own for the pictures: nobody else can have put a file or a link there, or look at what
/// the robot sees. It goes with the driver.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> std::io::Result<Self> {
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder
        };
        let create = |parent: PathBuf| {
            let path = parent.join(name);
            builder.create(&path).map(|()| Self(path))
        };
        create(MEMORY.into()).or_else(|_| create(std::env::temp_dir()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Raises the flag that ends the threads of a connection, whichever way the connection ends.
struct Ending<'a>(&'a AtomicBool);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn ask_health(options: &Options, ended: &AtomicBool) -> Option<Health> {
    let told = |words: &[&str]| ask(options.robotctl(words), ended).map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    // It ends with an error where something is wrong with the robot, and tells what all the same.
    let mut health = match told(&["health", "--json"]).and_then(|json| read_health_json(&json)) {
        Some(health) => health,
        None => read_health(&told(&["health"])?),
    };
    if health.camera_fps == 0. {
        let camera = std::fs::read_to_string(CAMERA_FILE).unwrap_or_default();
        health.camera_fps = number(field(&camera, "fps")).unwrap_or_default();
    }
    Some(health)
}

/// Tells anew what is only asked for now and then. What the robot does not answer stays as it was.
fn check_health(options: &Options, tell: SyncSender<Slow>, ended: &AtomicBool) {
    let mut slow = Slow::default();
    while !ended.load(Ordering::Acquire) {
        let policies = ask(options.robotctl(&["policy", "list"]), ended).and_then(|output| read_policies(&String::from_utf8_lossy(&output.stdout)));
        slow.policies = policies.unwrap_or(slow.policies);
        slow.health = ask_health(options, ended).unwrap_or(slow.health);
        let _ = tell.try_send(slow);
        let since = Instant::now();
        while since.elapsed() < HEALTH_EVERY && !ended.load(Ordering::Acquire) {
            std::thread::sleep(REST * 10);
        }
    }
}

/// The poses of the last moments, to find the one that belongs to a picture.
#[derive(Default)]
struct PoseTrack(VecDeque<(u64, PoseSample)>);

impl PoseTrack {
    /// 0.64 s of a state that comes 50 times a second.
    const KEPT: usize = 32;
    /// Over a longer pause nobody knows how the head moved.
    const GAP_MS: u64 = 100;

    fn push(&mut self, at_ms: u64, pose: PoseSample) {
        if self.0.back().is_some_and(|(last, _)| *last > at_ms) {
            self.0.clear();
        }
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back((at_ms, pose));
    }

    /// The pose at that moment, between the two around it. A moment that has only just passed the last
    /// one gets that; for any other there is none.
    fn at(&self, at_ms: u64) -> Option<PoseSample> {
        let after = self.0.partition_point(|(ms, _)| *ms < at_ms);
        let Some(&(next_ms, next)) = self.0.get(after) else {
            return self.0.back().filter(|(last, _)| at_ms - last <= Self::GAP_MS).map(|(_, pose)| *pose);
        };
        if next_ms == at_ms {
            return Some(next);
        }
        let (before_ms, before) = *self.0.get(after.checked_sub(1)?)?;
        if next_ms - before_ms > Self::GAP_MS {
            return None;
        }
        let part = (at_ms - before_ms) as f64 / (next_ms - before_ms) as f64;
        let (a, b) = (before.camera.quat_wxyz, next.camera.quat_wxyz);
        // A quaternion and its negative are the same turn: the short way round.
        let sign = if (0..4).map(|i| a[i] * b[i]).sum::<f32>() < 0. { -1. } else { 1. };
        let quat = between(a, b.map(|v| v * sign), part);
        let length = quat.iter().map(|v| v * v).sum::<f32>().sqrt();
        let pose = PoseSample {
            camera: CameraPose { position_m: between(before.camera.position_m, next.camera.position_m, part), quat_wxyz: quat.map(|v| v / length) },
            head_rad: between(before.head_rad, next.head_rad, part),
        };
        // A driver takes a number that is none for the end of the link.
        let CameraPose { position_m, quat_wxyz } = &pose.camera;
        position_m.iter().chain(quat_wxyz).chain(&pose.head_rad).all(|v| v.is_finite()).then_some(pose)
    }
}

fn between<const N: usize>(a: [f32; N], b: [f32; N], part: f64) -> [f32; N] {
    // The difference of two `f32` can be too large for one.
    std::array::from_fn(|i| (f64::from(a[i]) * (1. - part) + f64::from(b[i]) * part) as f32)
}

/// The poses of the last moments, on the clock that began with the connection.
struct Poses {
    began: Instant,
    /// Held for the time of a push or a look, by two threads that may both wait.
    track: Mutex<PoseTrack>,
}

impl Poses {
    fn now_ms(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn push(&self, pose: PoseSample) {
        self.track.lock().unwrap_or_else(PoisonError::into_inner).push(self.now_ms(), pose);
    }

    fn stamp(&self, timestamp_ms: u64) -> FrameStamp {
        FrameStamp { timestamp_ms, pose: self.track.lock().unwrap_or_else(PoisonError::into_inner).at(timestamp_ms), tof: None }
    }
}

fn watch(monitor: impl Read, news: Receiver<Slow>, poses: &Poses, out: SyncSender<Message>, ended: &AtomicBool) {
    let _ending = Ending(ended);
    let mut slow = Slow::default();
    for line in BufReader::new(monitor).lines() {
        let Ok(line) = line else { break };
        slow = news.try_recv().unwrap_or(slow);
        // A client that reads too slowly misses states; the next one is newer.
        if let Some(state) = read_state(&line, &slow) {
            if let Some(pose) = read_pose(&line, &state) {
                poses.push(pose);
            }
            let _ = out.try_send(Message::State(state));
        }
    }
}

/// What a driver asks the camera for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// A small picture without compression.
    Raw,
    Video,
}

/// Answers each wish with one picture. While one is made into JPEG, `robotctl` fetches the next, if that is
/// asked for already.
fn film(options: &Options, folder: &Path, poses: &Poses, asked: Receiver<Want>, out: SyncSender<Message>, ended: &AtomicBool) {
    let files = ["a.uyvy", "b.uyvy"].map(|name| folder.join(name));
    let mut turn = 0;
    let mut fetch = |want: Want| {
        turn ^= 1;
        let file = &files[turn];
        let answer = file.to_str().and_then(|name| Asked::start(options.robotctl(&["frame", "--output", name])));
        (want, answer, file)
    };
    let (mut uyvy, mut jpeg, mut encoder) = (Vec::new(), Vec::new(), Jpeg::new(VIDEO_QUALITY));
    let mut next = None;
    while let Some((want, answer, file)) = next.take().or_else(|| asked.recv().ok().map(&mut fetch)) {
        let answer = answer.and_then(|answer| answer.answer(REST, ended)).filter(|output| output.status.success());
        // The camera's own time is not told; this is a few ms after it.
        let taken_ms = poses.now_ms();
        let size = answer.and_then(|output| {
            uyvy.clear();
            File::open(file).and_then(|mut file| file.read_to_end(&mut uyvy)).ok()?;
            picture_size(&String::from_utf8_lossy(&output.stderr), uyvy.len())
        });
        next = asked.try_recv().ok().map(&mut fetch);
        let message = match want {
            Want::Raw => size.and_then(|size| shrink_uyvy(&uyvy, size, PICTURE_WIDTH)).map_or(Message::Refused(kind::REQUEST_CAMERA), Message::Camera),
            // Its pose is looked up last, when the states on both sides of its moment are here.
            Want::Video => size.and_then(|size| encoder.encode(&uyvy, size, VIDEO_WIDTH, &mut jpeg)).map_or(Message::Refused(kind::REQUEST_VIDEO), |(width, height)| {
                Message::Video(VideoFrame { width, height, stamp: poses.stamp(taken_ms), jpeg: jpeg.clone() })
            }),
        };
        if out.send(message).is_err() {
            break;
        }
    }
}

/// Serves one driver. When this returns, its threads, processes and files are gone.
fn serve(commands: &mut Commands, folder: &str, stream: TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_nonblocking(true)?;
    let options = commands.options.clone();
    let folder = Folder::new(folder)?;
    let poses = Poses { began: Instant::now(), track: Mutex::default() };
    let ended = AtomicBool::new(false);
    let (speaker, microphone) = (Sound::default(), Sound::default());
    let result = std::thread::scope(|scope| {
        let _silence = Silence([&speaker, &microphone]);
        let _ending = Ending(&ended);
        let mut monitor = Reaped(options.robotctl(&["monitor", "--json", "--hz", "50"]).stdout(Stdio::piped()).spawn()?);
        let (send, messages) = sync_channel(8);
        // As many as a driver may ask for at a time.
        let (ask, asked) = sync_channel(2);
        let (tell, news) = sync_channel(1);
        let ((speak, speech), (hear, sounds)) = (sync_channel(SOUND_WAITS), sync_channel(SOUND_WAITS / 2));
        let (options, folder, poses, ended, speaker, microphone) = (&options, &folder.0, &poses, &ended, &speaker, &microphone);
        let [plays, records] = [&options.aplay, &options.arecord].map(|program| is_there(&program[0]));
        if plays {
            let send = send.clone();
            scope.spawn(move || play(options, speaker, speech, send, ended));
        }
        if records {
            let send = send.clone();
            scope.spawn(move || record(options, microphone, hear, send, ended));
        }
        if let Some(lines) = monitor.0.stdout.take() {
            let send = send.clone();
            scope.spawn(move || watch(lines, news, poses, send, ended));
        }
        scope.spawn(move || check_health(options, tell, ended));
        scope.spawn(move || film(options, folder, poses, asked, send, ended));
        // What it took goes before the threads are waited for: that is what ends them.
        talk(commands, stream, Wires { messages, sounds, ask, speak, speaker, microphone, plays, records }, ended)
    });
    commands.leave();
    result
}

/// Sends the message. For a picture that is too large to send the driver gets a refusal, as it waits for
/// an answer.
fn answer(out: &mut Outbox, message: &Message) {
    if !message.encode_into(&mut out.bytes) {
        match message {
            Message::Video(_) => out.push(&Message::Refused(kind::REQUEST_VIDEO)),
            Message::Camera(_) => out.push(&Message::Refused(kind::REQUEST_CAMERA)),
            _ => {}
        }
    }
}

/// Between a connection and its threads.
struct Wires<'a> {
    messages: Receiver<Message>,
    sounds: Receiver<Message>,
    ask: SyncSender<Want>,
    speak: SyncSender<(u32, Vec<i16>)>,
    speaker: &'a Sound,
    microphone: &'a Sound,
    plays: bool,
    records: bool,
}

fn talk(commands: &mut Commands, mut stream: TcpStream, wires: Wires, ended: &AtomicBool) -> std::io::Result<()> {
    let Wires { messages, sounds, ask, speak, speaker, microphone, plays, records } = wires;
    let (mut reader, mut input, mut out) = (FrameReader::default(), vec![0; 64 * 1024], Outbox::default());
    let mut taken = Instant::now();
    while !ended.load(Ordering::Acquire) {
        let heard = match hear(&mut stream, &mut input, &mut reader)? {
            Heard::End => return Ok(()),
            heard => heard == Heard::Bytes,
        };
        while let Some(message) = reader.next().map_err(|error| std::io::Error::other(error.to_string()))? {
            match message {
                Message::RequestCamera => _ = ask.try_send(Want::Raw),
                Message::RequestVideo => _ = ask.try_send(Want::Video),
                // What finds no room is dropped: late speech is worth nothing.
                Message::Speaker24k(pcm) if plays => _ = speak.try_send((speaker.round(), pcm)),
                Message::HushSpeaker => speaker.end(),
                Message::Listen(true) if records => microphone.want(),
                Message::Listen(true) => out.push(&Message::Refused(kind::LISTEN)),
                Message::Listen(false) => microphone.end(),
                message => {
                    let stops = message == Message::EStop;
                    commands.take(message, &mut out);
                    if stops {
                        speaker.end();
                    }
                }
            }
        }
        commands.turn(&mut out);
        // States wait here only while the driver keeps up; else they are left out where they are made.
        while out.is_empty() {
            // What the microphones hear never keeps a state waiting.
            let Ok(mut message) = messages.try_recv().or_else(|_| sounds.try_recv()) else { break };
            if let Message::State(state) = &mut message {
                state.mode = commands.check(state);
                (state.has_speaker, state.offers_mic) = (plays, records);
            }
            answer(&mut out, &message);
        }
        let wrote = out.flush(&mut stream, |_| {})?;
        if wrote || out.is_empty() {
            taken = Instant::now();
        } else if taken.elapsed() > STUCK {
            return Err(std::io::Error::other("the driver takes no more"));
        }
        if !(heard || wrote) {
            std::thread::sleep(REST);
        }
    }
    Err(std::io::Error::other("robotctl monitor ended"))
}

fn main() {
    let Some(options) = options(std::env::args().skip(1)) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let listener = TcpListener::bind(&options.listen).unwrap_or_else(|error| {
        eprintln!("duck_bridge: {error}");
        std::process::exit(1);
    });
    eprintln!("duck_bridge: listening on {}", options.listen);
    let mut commands = Commands::new(options);
    let folder = format!("duck-bridge-{}", std::process::id());
    // One driver at a time; the next waits until this one leaves.
    for stream in listener.incoming().flatten() {
        eprintln!("duck_bridge: a driver came");
        if let Err(error) = serve(&mut commands, &folder, stream) {
            eprintln!("duck_bridge: {error}");
        }
        eprintln!("duck_bridge: the driver left");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEALTH: &str = "robot     healthy
  loop      49.9 of 50.0 Hz · 666179 ticks · 671 missed · last 14 ms ago
  bus       ok
  imu       ready, 194 stale reads — 1 in 3433
  battery   7.21 V (38%)
  motors    36 °C max (mouth) · 29 °C mean
  cpu       59 °C
board     face-board-v1
camera    29.9 fps, 1280x720 UYVY, 11 dropped — no viewer
";

    #[test]
    fn health_reads_alike_from_json_and_from_the_page() {
        let json = r#"{
  "robot": {
    "battery": {"volts": 7.21, "percent": 38.2},
    "bus": {"consecutive_errors": 2, "startup_failures": 0},
    "control_loop": {"target_hz": 50.0, "achieved_hz": 49.9, "ticks": 666179, "missed": 671, "last_tick_age_ms": 14},
    "cpu_temp_c": 59.4,
    "cpu_throttle": {"level": 0, "max_level": 4, "khz": 1800000, "max_khz": 1800000},
    "imu": {"ready": true, "stale_blocks": 194, "consecutive_stale_blocks": 0},
    "motors": {"hottest": "mouth", "max_c": 36.0, "mean_c": 28.5}
  }
}
"#;
        let health = read_health_json(json).unwrap();
        let mouth = ShortStr::of("mouth");
        assert_eq!(health, Health {
            battery_v: 7.21, battery_pct: 38.2, cpu_temp_c: 59.4, cpu_khz: 1_800_000, motor_max_c: 36., motor_mean_c: 28.5,
            hottest_motor: mouth, bus_consec_err: 2, imu_stale: 194, camera_fps: 0.,
        });
        assert_eq!(read_health(HEALTH), Health {
            battery_v: 7.21, battery_pct: 38., cpu_temp_c: 59., motor_max_c: 36., motor_mean_c: 29., hottest_motor: mouth, imu_stale: 194, camera_fps: 29.9,
            ..Default::default()
        });
        for none in ["", "error: unexpected argument '--json'", "{\"robot\": null}", "{}", "{\"robot\":{}}", "{\"robot\":{\"bus\":{\"consecutive_errors\":0}}}"] {
            assert_eq!(read_health_json(none), None, "{none}");
        }
        assert_eq!(read_health("error"), Health::default());
        // More digits than an f32 has, and more than the wire has room for.
        let large = read_health_json(&json.replace("1800000,", "1800000123,").replace("194", "16777217").replace("errors\": 2", "errors\": 70000")).unwrap();
        assert_eq!((large.cpu_khz, large.imu_stale, large.bus_consec_err), (1_800_000_123, 16_777_217, u16::MAX));
    }

    const POLICIES: &str = "mode: walk

   SLOT         ORIGIN     POLICY
   walk         official   velstand.onnx
   stand        -          (none)
   sitstand     official   alpha_sitstand.onnx
   ground_pick  official   alpha_ground_pick.onnx
   kick_left    official   ball_kick_left.onnx
   kick_right   local      /var/lib/robot/ball_kick_right.onnx
   roulade      -          (none)
";

    #[test]
    fn the_robots_word_for_its_policy_names_the_file() {
        let policies = read_policies(POLICIES).unwrap();
        assert_eq!(policies.models.map(|model| model.as_str().len()), [13, 0, 19, 22, 19, 20, 0]);
        assert_eq!(read_policies("error: no such socket"), None);
        let resolve = |running: &str, limp: bool| {
            let mut out = Telemetry::default();
            policies.resolve(running, limp, &mut out);
            let active = out.policy_slots.iter().position(|slot| slot.active).map(|slot| POLICY_SLOTS[slot]);
            (out.policy_mode.as_str().to_string(), out.policy_model.as_str().to_string(), active)
        };
        let told = |mode: &str, model: &str, active| (mode.to_string(), model.to_string(), active);
        assert_eq!(resolve("walk", false), told("walk", "velstand.onnx", Some("walk")));
        assert_eq!(resolve("held", false), told("held", "velstand.onnx", None), "it will drive, and does not yet");
        assert_eq!(resolve("walk", true), told("limp", "velstand.onnx", None));
        assert_eq!(resolve("ball_kick_right.onnx", false), told("kick_right", "ball_kick_right.onnx", Some("kick_right")));
        // A skill of the owner's own, by its name and by its file, and a slot whose file is not known.
        assert_eq!(resolve("dance", false), told("dance", "", None));
        assert_eq!(resolve("/tmp/dance.onnx", false), told("dance.onnx", "dance.onnx", None));
        assert_eq!(resolve("stand", false), told("stand", "", Some("stand")));
        // Names of 32 characters, longer than the wire's slots have room for.
        let [first, second] = ["walk_experiment_of_the_day_1.onnx", "walk_experiment_of_the_day_2.onnx"].map(|name| &name[1..]);
        let policies = read_policies(&POLICIES.replace("velstand.onnx", first).replace("alpha_sitstand.onnx", second)).unwrap();
        let mut out = Telemetry::default();
        policies.resolve(second, false, &mut out);
        assert_eq!((out.policy_mode.as_str(), out.policy_model.as_str()), ("sitstand", second));
        assert!(out.policy_slots[2].active && !out.policy_slots[0].active);
        policies.resolve("walk", false, &mut out);
        assert_eq!(out.policy_model.as_str(), first, "with its ending");
    }

    #[test]
    fn a_state_tells_all_that_the_robot_does() {
        // A line of a robot, without its skeleton; the numbers are made easy to tell apart.
        let line = r#"{"jsonrpc":"2.0","method":"robot.state","params":{"currents_ma":[0.0,10.0,20.0,30.0,40.0,50.0,60.0,70.0,80.0,90.0,100.0,110.0,120.0,130.0,140.0],"frames":{"head_imu":{"pos":[-0.04,-0.04,0.08],"quat":[0.45,0.18,-0.08,-0.86]}},"head":[0.0,0.0,0.0,0.0],"impact_guard":[0,0,0,2,0,0,0,0,0,1,0,0,0,0,3],"imu":{"gyro":[-0.006,0.005,0.002],"quat":[0.28,0.8,0.17,-0.48]},"joints":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"loop":{"hz":50.01550956434183,"missed":4},"move":{"applied":[0.1,0.0,-0.2],"limited_by":["deadman","accel"],"requested":[0.4,0.0,-1.2]},"odom":{"position":[-0.04,-0.04,0.05],"yaw":0.004},"policy":"held","safety":{"fallen":true,"gain":200,"gravity":[0.8,-0.2,0.3],"limp":false,"picked_up":false},"t":610.3,"t_ns":618436556734,"targets":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"velocities":[0.0,0.5,0,0,0,0,0,0,0,0,-0.5,0,0,0,0]}}"#;
        let slow = Slow { health: read_health(HEALTH), policies: read_policies(POLICIES).unwrap() };
        let state = read_state(line, &slow).unwrap();
        let t = &state.telemetry;
        assert_eq!((t.policy_mode.as_str(), t.policy_model.as_str(), t.limited_by.as_str()), ("held", "velstand.onnx", "deadman, accel"));
        assert_eq!((t.move_requested, t.move_applied, t.safety_gain), ([0.4, 0., -1.2], [0.1, 0., -0.2], 200));
        assert_eq!((t.impact_guard[3], t.impact_guard[14], t.impact_guard[9]), (2, 1, 3), "in the wire's order");
        assert_eq!((state.velocities_rad_s[1], state.velocities_rad_s[5], state.currents_ma[14]), (0.5, -0.5, 90.));
        assert_eq!((t.battery_pct, t.motor_max_c, t.hottest_motor.as_str(), t.imu_stale, t.camera_fps), (38., 36., "mouth", 194, 29.9));
        // Free to go, nothing holds it back.
        let free = read_state(&line.replace(r#"["deadman","accel"]"#, "[]"), &slow).unwrap();
        assert_eq!(free.telemetry.limited_by.as_str(), "none");
    }

    #[test]
    fn a_state_line_becomes_a_state() {
        let line = r#"{"jsonrpc":"2.0","method":"robot.state","params":{"currents_ma":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"frames":{"imu":{"quat":[9,9,9,9]}},"imu":{"gyro":[-0.5,0.25,0.125],"quat":[0.5,0.5,-0.5,0.5]},"joints":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"loop":{"hz":50.0,"missed":4},"move":{"applied":[0.1,0.0,0.0],"limited_by":["a \"b\" ]"]},"odom":{"position":[1,2,3],"yaw":0.0},"policy":"walk","safety":{"fallen":true,"limp":false,"picked_up":true}}}"#;
        let slow = Slow { health: read_health(HEALTH), ..Default::default() };
        let state = read_state(line, &slow).unwrap();
        // Left leg, right leg, neck and head, beak.
        assert_eq!(state.joints_rad, [0., 1., 2., 3., 4., 10., 11., 12., 13., 14., 5., 6., 7., 8., 9.]);
        assert_eq!((state.currents_ma, state.goals_rad), (state.joints_rad, state.joints_rad));
        assert_eq!((state.quat_wxyz, state.gyro_rad_s, state.position_m), ([0.5, 0.5, -0.5, 0.5], [-0.5, 0.25, 0.125], [1., 2., 3.]));
        assert_eq!((state.mode, state.fallen, state.limp, state.picked_up), (WireMode::Walk, true, false, true));
        assert_eq!((state.battery_v, state.loop_hz, state.missed_ticks), (7.21, 50., 4));
        let held = line.replace("\"walk\"", "\"held\"");
        assert_eq!(read_state(&held, &slow).unwrap().mode, WireMode::Idle);
        for broken in ["", "{", "{\"method\":", &line[..line.len() - 40], &line.replace("[0,1,2", "[1e99,1,2"), &line.replace("robot.state", "robot.other")] {
            assert_eq!(read_state(broken, &slow), None, "{broken}");
        }
    }

    #[test]
    fn a_picture_is_shrunk_and_coloured() {
        // Four quarters of 1280x720: black, white, red and blue.
        let (width, height) = (1280, 720);
        let mut uyvy = Vec::new();
        for y in 0..height {
            for x in (0..width).step_by(2) {
                uyvy.extend_from_slice(match (y < height / 2, x < width / 2) {
                    (true, true) => &[128, 16, 128, 16],
                    (true, false) => &[128, 235, 128, 235],
                    (false, true) => &[90, 82, 240, 82],
                    (false, false) => &[240, 41, 110, 41],
                });
            }
        }
        assert_eq!(picture_size("1280x720 UYVY, stride 2560", uyvy.len()), Some((1280, 720)));
        assert_eq!(picture_size("640x480", uyvy.len()), None);
        let picture = shrink_uyvy(&uyvy, (width, height), PICTURE_WIDTH).unwrap();
        assert_eq!((picture.width, picture.height), (320, 180));
        assert!(picture.is_whole());
        for (x, y, want) in [(0, 0, [0, 0, 0]), (319, 0, [255, 255, 255]), (0, 179, [255, 0, 0]), (319, 179, [0, 0, 255]), (159, 89, [0, 0, 0]), (160, 90, [0, 0, 255])] {
            let at = (y * 320 + x) * 3;
            let got = &picture.rgb[at..at + 3];
            assert!(got.iter().zip(want).all(|(&got, want): (&u8, i32)| (i32::from(got) - want).abs() <= 2), "{x},{y}: {got:?}");
        }
        assert_eq!(shrink_uyvy(&uyvy[1..], (width, height), 320), None);
        assert_eq!(shrink_uyvy(&[128, 16, 128, 235], (2, 1), 320).unwrap().width, 2);
    }

    /// The picture that a JPEG holds, as RGB.
    fn decoded(jpeg: &[u8], size: (u16, u16)) -> Vec<u8> {
        use makepad_widgets::makepad_zune_jpeg::{makepad_zune_core::bytestream::ZCursor, JpegDecoder};
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        let rgb = decoder.decode().unwrap();
        assert_eq!(decoder.dimensions(), Some((size.0.into(), size.1.into())));
        rgb
    }

    #[test]
    fn a_picture_of_the_video_is_small_and_looks_the_same() {
        // Soft light and colours over a fine grain, as a camera sees them.
        let (width, height) = (1280, 720);
        let mut seed = 1u32;
        let mut uyvy = Vec::with_capacity(width * height * 2);
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let (across, down) = (x as f32 / 90., y as f32 / 70.);
                let colour = if x % 2 == 0 { across.sin() * 60. } else { down.cos() * 60. };
                let light = 120. + 60. * (across + down).sin() + if (x / 160 + y / 120) % 2 == 0 { 25. } else { 0. } + (seed >> 24) as f32 / 32.;
                uyvy.extend([(128. + colour) as u8, light as u8]);
            }
        }
        let (mut encoder, mut jpeg) = (Jpeg::new(VIDEO_QUALITY), Vec::new());
        let size = encoder.encode(&uyvy, (width, height), VIDEO_WIDTH, &mut jpeg).unwrap();
        assert_eq!(size, (640, 360));
        assert!((10_000..80_000).contains(&jpeg.len()), "{} bytes", jpeg.len());
        let (got, want) = (decoded(&jpeg, size), shrink_uyvy(&uyvy, (width, height), VIDEO_WIDTH).unwrap().rgb);
        let square: f64 = got.iter().zip(&want).map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
        let noise = (square / want.len() as f64).sqrt();
        assert!(noise < 4., "off by {noise} of 255");
        // The buffers are used again, for the same bytes.
        let (first, room) = (jpeg.clone(), jpeg.capacity());
        encoder.encode(&uyvy, (width, height), VIDEO_WIDTH, &mut jpeg).unwrap();
        assert!(jpeg == first && jpeg.capacity() == room);
    }

    #[test]
    fn any_size_and_any_noise_is_a_whole_jpeg() {
        let mut encoder = Jpeg::new(100);
        let mut jpeg = Vec::new();
        for (width, height, to_width, want) in [(2, 1, 640, (2, 1)), (18, 17, 640, (18, 17)), (1282, 3, 640, (427, 1)), (640, 480, 640, (640, 480)), (64, 48, 33, (32, 24)), (1300, 1, 640, (433, 1))] {
            // The hardest there is: every byte at one end or the other.
            let mut seed = 7u32;
            let uyvy: Vec<u8> = (0..width * height * 2).map(|_| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); if seed >> 31 == 0 { 0 } else { 255 } }).collect();
            assert_eq!(encoder.encode(&uyvy, (width, height), to_width, &mut jpeg), Some(want));
            assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
            decoded(&jpeg, want);
        }
        // Shrunk by thousands, white is still white.
        encoder.encode(&[128, 235].repeat(60_000), (60_000, 1), 2, &mut jpeg).unwrap();
        assert!(decoded(&jpeg, (2, 1)).iter().all(|v| *v > 250));
        // One colour is that colour to the last corner.
        let red = [90, 82, 240, 82].repeat(9 * 35);
        encoder.encode(&red, (18, 35), 640, &mut jpeg).unwrap();
        assert!(decoded(&jpeg, (18, 35)).as_chunks::<3>().0.iter().all(|[r, g, b]| *r > 250 && *g < 5 && *b < 5));
        for (bytes, size) in [(4, (2, 2)), (0, (0, 0)), (6, (3, 1)), (0, (2, 0))] {
            assert_eq!(encoder.encode(&vec![0; bytes], size, 640, &mut jpeg), None, "{size:?}");
        }
    }

    #[test]
    fn the_camera_is_placed_by_the_torso_and_odometry() {
        // It lies on its left side, turned a quarter to the left; the camera is 0.1 m over the torso and looks ahead.
        let half = 0.5f32.sqrt();
        let state = RobotState { quat_wxyz: turned([half, 0., 0., half], [half, -half, 0., 0.]), position_m: [1., 2., 0.05], joints_rad: std::array::from_fn(|i| i as f32), ..Default::default() };
        let line = r#"{"params":{"frames":{"camera":{"pos":[0,0,0.1],"quat":[1,0,0,0]}},"odom":{"position":[1,2,0.05]}}}"#;
        let pose = read_pose(line, &state).unwrap();
        // Its up is the torso's left, which after the quarter points back along x.
        let near = |got: &[f32], want: &[f32]| got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(&pose.camera.position_m, &[0.9, 2., 0.05]), "{pose:?}");
        assert!(near(&pose.camera.quat_wxyz, &state.quat_wxyz));
        assert_eq!(pose.head_rad, [10., 11., 12., 13.]);
        for broken in ["{}", &line.replace("camera", "eye"), &line.replace("odom", "o"), &line.replace("[1,0,0,0]", "[0,0,0,0]"), &line.replace("[1,2,0.05]", "[1,null,0.05]"), &line.replace("[1,2,0.05]", "[1,2]"), &line.replace("0.1]", "3e38]").replace("[1,2,0.05]", "[-3e38,2,3e38]")] {
            assert_eq!(read_pose(broken, &state), None, "{broken}");
        }
        // An orientation that is not quite one turns the camera's place no further; one that is none places nothing.
        let long = read_pose(line, &RobotState { quat_wxyz: state.quat_wxyz.map(|v| v * 1.5), ..state }).unwrap();
        assert!(near(&long.camera.position_m, &[0.9, 2., 0.05]) && near(&long.camera.quat_wxyz, &state.quat_wxyz), "{long:?}");
        for quat_wxyz in [[0.; 4], [0.5, 0., 0., 0.], [1e30; 4]] {
            assert_eq!(read_pose(line, &RobotState { quat_wxyz, ..state }), None, "{quat_wxyz:?}");
        }
    }

    /// The camera at `x`, turned by `yaw`.
    fn sample(x: f32, yaw: f32) -> PoseSample {
        PoseSample { camera: CameraPose { position_m: [x, 0., 0.2], quat_wxyz: [(yaw / 2.).cos(), 0., 0., (yaw / 2.).sin()] }, head_rad: [0., 0., yaw, 0.] }
    }

    #[test]
    fn a_picture_gets_the_pose_of_its_own_moment() {
        let mut track = PoseTrack::default();
        assert_eq!(track.at(0), None);
        for i in 0..100u64 {
            // Turning by 3 rad/s. The quaternion changes its sign now and then, which means nothing.
            let mut pose = sample(i as f32 * 0.01, i as f32 * 0.06);
            if i % 3 == 0 {
                pose.camera.quat_wxyz = pose.camera.quat_wxyz.map(|v| -v);
            }
            track.push(1000 + i * 20, pose);
        }
        for (at, step) in [(2980, 99.), (2950, 97.5), (2965, 98.25), (2985, 99.)] {
            let (got, want) = (track.at(at).unwrap(), sample(step * 0.01, step * 0.06));
            let same = (0..4).map(|i| got.camera.quat_wxyz[i] * want.camera.quat_wxyz[i]).sum::<f32>().abs();
            assert!((same - 1.).abs() < 1e-5, "{at}: {got:?}");
            assert!((got.camera.position_m[0] - want.camera.position_m[0]).abs() < 1e-5 && (got.head_rad[2] - want.head_rad[2]).abs() < 1e-4, "{at}");
        }
        assert_eq!([track.at(1000), track.at(2340 - 1), track.at(2980 + 101)], [None; 3], "forgotten, and not yet known");
        // The robot told nothing for a while, and then its clock began anew.
        track.push(4000, sample(0., 0.));
        assert_eq!((track.at(3500), track.at(4000)), (None, Some(sample(0., 0.))));
        track.push(10, sample(1., 0.));
        assert_eq!((track.at(4000), track.at(10)), (None, Some(sample(1., 0.))));
    }

    #[test]
    fn between_two_poses_far_apart_is_a_pose_that_a_driver_takes() {
        let mut track = PoseTrack::default();
        track.push(0, PoseSample { head_rad: [-3e38; 4], ..sample(-3e38, 0.) });
        track.push(20, PoseSample { head_rad: [3e38; 4], ..sample(3e38, 0.) });
        assert_eq!(between([-3e38], [3e38], 0.5), [0.]);
        for (at, x) in [(5, -1.5e38f32), (10, 0.), (15, 1.5e38)] {
            let pose = track.at(at).unwrap();
            assert!([pose.camera.position_m[0], pose.head_rad[3]].iter().all(|v| (v - x).abs() <= 1e32), "{at}: {pose:?}");
            let sent = Message::Video(VideoFrame { width: 2, height: 1, stamp: FrameStamp { timestamp_ms: at, pose: Some(pose), tof: None }, jpeg: vec![0xff, 0xd8, 0xff, 0xd9] });
            let (mut out, mut reader) = (Vec::new(), FrameReader::default());
            assert!(sent.encode_into(&mut out));
            reader.push(&out);
            assert_eq!(reader.next().unwrap(), Some(sent));
        }
        // Where one of them is none, there is none between.
        track.push(40, sample(f32::NAN, 0.));
        assert_eq!(track.at(30), None);
    }

    #[test]
    fn a_picture_too_large_to_send_is_refused() {
        let jpeg = [vec![0xff, 0xd8], vec![0; link::MAX_PAYLOAD], vec![0xff, 0xd9]].concat();
        let large = Message::Video(VideoFrame { width: 2, height: 1, stamp: FrameStamp::default(), jpeg });
        let (mut out, mut reader) = (Outbox::default(), FrameReader::default());
        answer(&mut out, &large);
        answer(&mut out, &Message::Camera(CameraFrame { width: 1024, height: 1024, rgb: vec![0; 3 << 20] }));
        reader.push(&out.bytes);
        let mut next = || reader.next().unwrap();
        assert_eq!([next(), next(), next()], [Some(Message::Refused(kind::REQUEST_VIDEO)), Some(Message::Refused(kind::REQUEST_CAMERA)), None]);
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_may_look_into_the_pictures_folder() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new(&format!("duck-bridge-test-{}-private", std::process::id())).unwrap();
        assert_eq!(std::fs::metadata(&folder.0).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn only_what_robotctl_can_do_is_passed_on() {
        for off in [Message::Relax, Message::EStop] {
            assert_eq!(words(&off).unwrap(), ["robot", "relax", "--yes"], "it asks nobody");
        }
        assert_eq!(words(&Message::Skill(SkillRequest::KickLeft)).unwrap(), ["robot", "do", "kick_left"]);
        assert_eq!(words(&Message::Flashlight([0, 128, 128])).unwrap(), ["flashlight", "on", "--color", "cyan", "--brightness", "0.50"]);
        assert_eq!(words(&Message::Flashlight([0; 3])).unwrap(), ["flashlight", "off"]);
        for refused in [Message::Drive([0.1, 0., 0.]), Message::Beak(1.), Message::BodyPose([0.; 3]), Message::Speaker24k(vec![])] {
            assert_eq!(words(&refused), None);
        }
        let given = options(["--listen", "[::1]:9", "--media-socket", "/m"].map(String::from).into_iter()).unwrap();
        assert_eq!((given.listen.as_str(), given.sockets.len()), ("[::1]:9", 2));
        assert!(options(["--listen"].map(String::from).into_iter()).is_none());
        let sound = options(["--speaker", "plughw:0", "--microphone", "plughw:1"].map(String::from).into_iter()).unwrap();
        assert_eq!((sound.aplay, sound.arecord), (["aplay", "-D", "plughw:0"].map(String::from).into(), ["arecord", "-D", "plughw:1"].map(String::from).into()));
    }

    #[test]
    fn a_pose_of_the_head_is_a_look_at_a_place_before_it() {
        let look = |head| words(&Message::Head(head)).unwrap();
        assert_eq!(look([0., 0., 0., 0.3]), ["robot", "look", "--", "1.000", "0.000", "0.000"]);
        // Down by either servo, which turn against each other, and to the left.
        assert_eq!(look([0., 0.5, 0., 0.]), ["robot", "look", "--", "0.878", "0.000", "-0.479"]);
        assert_eq!(look([-0.25, 0.25, 0., 0.]), look([0., 0.5, 0., 0.]));
        assert_eq!(look([0., 0., 0.5, 0.]), ["robot", "look", "--", "0.878", "0.479", "0.000"]);
        // Also what is only rounded to zero has no sign.
        assert_eq!(look([0., 1e-4, -1e-4, 0.]), ["robot", "look", "--", "1.000", "0.000", "0.000"]);
        let given = options(["--robot-socket", "/r"].map(String::from).into_iter()).unwrap();
        let command = given.robotctl(&["robot", "look", "--", "1.000", "-0.200", "-0.300"]);
        assert!(command.get_args().eq(["--robot-socket", "/r", "robot", "look", "--", "1.000", "-0.200", "-0.300"]));
        let [x, y, z] = gaze([0.2, -0.3, -0.7, 0.]);
        assert!((x * x + y * y + z * z - 1.).abs() < 1e-5 && y < 0. && z > 0.);
    }

    #[cfg(unix)]
    #[test]
    fn a_head_that_is_moved_fast_goes_where_it_was_sent_last_and_nowhere_after_a_stop() {
        let (stand, mut commands) = Stand::new("look");
        let write = |name: &str| std::fs::write(stand.folder.0.join(name), "").unwrap();
        stand.serve(&mut commands, |driver| {
            driver.hear_mode(WireMode::Stand);
            (0..=100).for_each(|i| driver.say(Message::Head([0., 0., i as f32 / 100., 0.])));
            stand.wait_asked("look 0.540 0.841 0.000 ");
            assert!(stand.asked().matches("look").count() < 10, "{}", stand.asked());
            // A robot that cannot do it is told of once, however often it is asked.
            write("blind");
            let mut refused = 0;
            for _ in 0..LOOK_TRIES + 2 {
                let before = stand.asked().len();
                driver.say(Message::Head([0.; 4]));
                driver.hear(|message| {
                    refused += u32::from(*message == Message::Refused(kind::HEAD));
                    stand.asked().len() > before
                });
            }
            driver.say(Message::EStop);
            driver.say(Message::Head([0., 0., 0.2, 0.]));
            driver.hear(|message| {
                refused += u32::from(*message == Message::Refused(kind::HEAD));
                matches!(message, Message::State(state) if state.mode == WireMode::EmergencyStop)
            });
            assert_eq!(refused, 1);
        });
        assert!(stand.asked().ends_with("relax "), "{}", stand.asked());
    }

    /// A `robotctl` that writes down its number and what it was asked, and a bridge that uses it.
    #[cfg(unix)]
    struct Stand {
        folder: Folder,
        pictures: String,
        listener: TcpListener,
    }

    #[cfg(unix)]
    impl Stand {
        fn new(name: &str) -> (Self, Commands) {
            let name = format!("duck-bridge-test-{}-{name}", std::process::id());
            let folder = Folder::new(&name).unwrap();
            let script = folder.0.join("robotctl");
            // `init` fails while there is a file `broken`, and `relax` the first time it finds `once`. The
            // first time it finds `deaf` it succeeds, but the robot goes on, walking if there is `walks`.
            std::fs::write(&script, r#"cd "${0%/*}"
echo $$ >> pids
case "$1 $2" in
"monitor --json") while :; do
    limp=false; if [ -e limp ]; then limp=true; fi
    speed=0; if [ -e walks ]; then speed=0.1; fi
    echo '{"method":"robot.state","params":{"imu":{"gyro":[0,0,0],"quat":[1,0,0,0]},"joints":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"loop":{"hz":50,"missed":0},"move":{"applied":['$speed',0,0]},"frames":{"camera":{"pos":[0,0,0.1],"quat":[1,0,0,0]}},"odom":{"position":[1,2,0]},"policy":"stand","safety":{"limp":'$limp'}}}'
    sleep 0.02
done;;
"robot enable") echo enable >> asked; exec sleep 20;;
"robot relax") echo relax >> asked; if rm once 2>/dev/null; then exit 1; fi; if rm deaf 2>/dev/null; then exit 0; fi; : > limp;;
"robot init") echo init >> asked; if [ -e broken ]; then exit 1; fi; rm -f limp;;
"robot look") echo "look $4 $5 $6" >> asked; if [ -e blind ]; then exit 1; fi;;
"frame --output") printf 'xxxx' > "$3"; echo 2x1 >&2;;
quack*) exec sleep 20;;
esac
"#).unwrap();
            let mut options = options(std::iter::empty()).unwrap();
            options.robotctl = vec!["/bin/sh".into(), script.to_str().unwrap().into()];
            // They write down their numbers too. The first keeps what it plays, unless there is `dumb`; the other
            // hears a second of threes, but no pairs of them while there is `mono`.
            for (program, name, script) in [
                (&mut options.aplay, "aplay", "cd \"${0%/*}\"; echo $$ >> pids; echo >> plays; [ -e dumb ] && exit 1; exec cat >> played\n"),
                (&mut options.arecord, "arecord", r#"cd "${0%/*}"; echo $$ >> pids; echo "$*" >> records; case "$*" in *"-c 2"*) [ -e mono ] && exit 1;; esac
[ -e deaf ] && exit 1; head -c 64000 /dev/zero | tr '\0' '\3'; exec sleep 20
"#),
            ] {
                let path = folder.0.join(name);
                std::fs::write(&path, script).unwrap();
                *program = vec!["/bin/sh".into(), path.to_str().unwrap().into()];
            }
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            (Self { folder, pictures: format!("{name}-pictures"), listener }, Commands::new(options))
        }

        fn asked(&self) -> String {
            std::fs::read_to_string(self.folder.0.join("asked")).unwrap_or_default().replace('\n', " ")
        }

        fn wait_asked(&self, what: &str) {
            let since = Instant::now();
            while !self.asked().ends_with(what) {
                assert!(since.elapsed() < Duration::from_secs(5), "{} is not {what}", self.asked());
                std::thread::sleep(REST);
            }
        }

        /// Runs `drive` against a served connection, which it then breaks off.
        fn serve(&self, commands: &mut Commands, drive: impl FnOnce(&mut Driver) + Send) {
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let stream = TcpStream::connect(self.listener.local_addr().unwrap()).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    drive(&mut Driver { stream, reader: FrameReader::default() });
                });
                let (stream, _) = self.listener.accept().unwrap();
                let _ = serve(commands, &self.pictures, stream);
            });
            // Neither running nor waiting to be reaped: a zombie would still have its number.
            for pid in std::fs::read_to_string(self.folder.0.join("pids")).unwrap().lines() {
                let found = Command::new("/bin/sh").args(["-c", &format!("kill -0 {pid}")]).stderr(Stdio::null()).status().unwrap();
                assert!(!found.success(), "process {pid} is left");
            }
            assert!([MEMORY.into(), std::env::temp_dir()].iter().all(|parent: &PathBuf| !parent.join(&self.pictures).exists()));
        }
    }

    #[cfg(unix)]
    struct Driver {
        stream: TcpStream,
        reader: FrameReader,
    }

    #[cfg(unix)]
    impl Driver {
        fn say(&mut self, message: Message) {
            let mut out = Vec::new();
            message.encode_into(&mut out);
            std::io::Write::write_all(&mut self.stream, &out).unwrap();
        }

        fn hear(&mut self, mut wanted: impl FnMut(&Message) -> bool) {
            let mut input = [0; 4096];
            loop {
                while let Some(message) = self.reader.next().unwrap() {
                    if wanted(&message) {
                        return;
                    }
                }
                assert_eq!(hear(&mut self.stream, &mut input, &mut self.reader).unwrap(), Heard::Bytes);
            }
        }

        fn hear_mode(&mut self, mode: WireMode) {
            self.hear(|message| matches!(message, Message::State(state) if state.mode == mode));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_is_ended_while_it_starts_does_not_run_on() {
        let (sound, mut pid) = (Sound::default(), 0);
        let mut start = |ends: bool| {
            let pipes = sound.start(sound.round(), || {
                let child = Command::new("/bin/sh").args(["-c", "exec sleep 20"]).stdin(Stdio::null()).stdout(Stdio::null()).spawn()?;
                pid = child.id();
                // From another thread it would come just so: nothing is locked here.
                if ends {
                    sound.end();
                }
                Ok(child)
            });
            let runs = Command::new("/bin/sh").args(["-c", &format!("kill -0 {pid}")]).stderr(Stdio::null()).status().unwrap().success();
            (pipes.is_some(), runs, sound.has_ended())
        };
        assert_eq!(start(true), (false, false, true), "it is neither kept nor left behind");
        assert_eq!(start(false), (true, true, false));
        sound.end();
        sound.reap();
        assert!(sound.has_ended() && sound.start(sound.round().wrapping_sub(1), || panic!("its round is over")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn speech_is_played_by_one_program_until_a_hush() {
        let (stand, mut commands) = Stand::new("speech");
        let len = |name: &str| std::fs::metadata(stand.folder.0.join(name)).map_or(0, |file| file.len());
        let wait = |what: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !what() {
                assert!(since.elapsed() < Duration::from_secs(5), "{} bytes played by {}", len("played"), len("plays"));
                std::thread::sleep(REST);
            }
        };
        stand.serve(&mut commands, |driver| {
            driver.hear(|message| matches!(message, Message::State(state) if state.has_speaker && state.offers_mic && state.is_bridge));
            // Two sentences, with a pause that is longer than the program's buffer.
            for sentence in 1..=2 {
                (0..10).for_each(|_| driver.say(Message::Speaker24k(vec![1000; 480])));
                // Two bytes for each of two in three samples, and what pushes the end out.
                wait(&|| len("played") >= sentence * (4800 * 2 / 3 * 2 + 1900));
            }
            assert_eq!(len("plays"), 1);
            driver.say(Message::HushSpeaker);
            driver.say(Message::Speaker24k(vec![1000; 480]));
            wait(&|| len("plays") == 2);
        });
        let played = std::fs::read(stand.folder.0.join("played")).unwrap();
        assert!(played.as_chunks::<2>().0.iter().any(|b| (999..=1001).contains(&i16::from_le_bytes(*b))));
        // A speaker that never works is given up, and the driver told.
        std::fs::write(stand.folder.0.join("dumb"), "").unwrap();
        stand.serve(&mut commands, |driver| {
            let since = Instant::now();
            driver.stream.set_nonblocking(false).unwrap();
            let mut refused = false;
            while !refused {
                assert!(since.elapsed() < Duration::from_secs(5));
                driver.say(Message::Speaker24k(vec![1000; 480]));
                driver.hear(|message| {
                    refused |= *message == Message::Refused(kind::SPEAKER);
                    refused || matches!(message, Message::State(_))
                });
            }
        });
    }

    #[cfg(unix)]
    #[test]
    fn the_microphones_are_open_while_a_driver_listens() {
        let (stand, mut commands) = Stand::new("mic");
        let records = || std::fs::read_to_string(stand.folder.0.join("records")).unwrap_or_default();
        for (channels, file) in [(2, "both"), (1, "mono")] {
            std::fs::write(stand.folder.0.join(file), "").unwrap();
            stand.serve(&mut commands, |driver| {
                driver.hear_mode(WireMode::Stand);
                let before = records();
                driver.say(Message::Listen(true));
                driver.hear(|message| match message {
                    Message::Mic { channels: of, pcm } => {
                        assert_eq!((*of, pcm.len(), pcm[0]), (channels, 320 * usize::from(channels), 0x303));
                        true
                    }
                    _ => false,
                });
                assert_eq!(records().lines().count() - before.lines().count(), if channels == 2 { 1 } else { 2 });
                driver.say(Message::Listen(false));
            });
        }
        assert!(records().starts_with("-q -r 16000 -f S16_LE -c 2 -t raw"));
        std::fs::write(stand.folder.0.join("deaf"), "").unwrap();
        stand.serve(&mut commands, |driver| {
            driver.say(Message::Listen(true));
            driver.hear(|message| *message == Message::Refused(kind::LISTEN));
        });
    }

    #[test]
    fn speech_keeps_its_pitch_and_what_is_too_high_is_silent() {
        // However it is cut, a tone keeps its level and its frequency.
        for (hz, level) in [(300., 1.), (3000., 1.), (5000., 1.), (8800., 0.), (11_000., 0.)] {
            let input: Vec<i16> = (0..SPEECH_RATE / 2).map(|i| ((i as f64 * hz * std::f64::consts::TAU / SPEECH_RATE as f64).sin() * 10_000.) as i16).collect();
            let (mut filter, mut out) = (ToSpeaker::new(), Vec::new());
            input.chunks(481).for_each(|pcm| filter.push(pcm, &mut out));
            let out: Vec<f64> = out.as_chunks::<2>().0.iter().map(|b| f64::from(i16::from_le_bytes(*b)) / 10_000.).collect();
            assert!(out.len().abs_diff(SPEAKER_RATE / 2) <= ToSpeaker::TAPS, "{}", out.len());
            let off = out.iter().enumerate().skip(100).map(|(i, v)| (v - level * (i as f64 * hz * std::f64::consts::TAU / SPEAKER_RATE as f64).sin()).abs()).fold(0., f64::max);
            assert!(off < 0.03, "{hz} Hz is off by {off}");
        }
        // The loudest there is does not turn over.
        let (mut filter, mut out) = (ToSpeaker::new(), Vec::new());
        filter.push(&[i16::MAX; 99], &mut out);
        assert!(out.as_chunks::<2>().0[40..].iter().all(|b| i16::from_le_bytes(*b) > 32_000));
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_overtakes_and_holds_until_init_whoever_drives() {
        let (stand, mut commands) = Stand::new("stop");
        let write = |name: &str| std::fs::write(stand.folder.0.join(name), "").unwrap();
        stand.serve(&mut commands, |driver| {
            driver.hear_mode(WireMode::Stand);
            driver.say(Message::RequestCamera);
            driver.hear(|message| matches!(message, Message::Camera(_)));
            driver.say(Message::Enable);
            driver.say(Message::Skill(SkillRequest::KickLeft));
            stand.wait_asked("enable ");
            // The first try fails, which is told, and is made up for.
            write("once");
            driver.say(Message::EStop);
            for kind in [kind::SKILL, kind::ENABLE, kind::ESTOP] {
                driver.hear(|message| *message == Message::Refused(kind));
            }
            driver.hear_mode(WireMode::EmergencyStop);
            for message in [Message::Enable, Message::Skill(SkillRequest::StandUp), Message::Drive([0.1, 0., 0.])] {
                let kind = message.kind();
                driver.say(message);
                driver.hear(|message| *message == Message::Refused(kind));
            }
        });
        assert_eq!(stand.asked(), "enable relax relax ");
        // The next driver finds it stopped, and an Init that fails changes nothing.
        write("broken");
        stand.serve(&mut commands, |driver| {
            driver.hear_mode(WireMode::EmergencyStop);
            driver.say(Message::Init);
            driver.hear(|message| *message == Message::Refused(kind::INIT));
            driver.say(Message::Enable);
            driver.hear(|message| *message == Message::Refused(kind::ENABLE));
            std::fs::remove_file(stand.folder.0.join("broken")).unwrap();
            driver.say(Message::Init);
            driver.hear_mode(WireMode::Stand);
            driver.say(Message::Enable);
            stand.wait_asked("init init enable ");
        });
        assert!(!commands.estopped);
    }

    #[cfg(unix)]
    #[test]
    fn a_driver_gets_video_or_raw_pictures_from_the_same_robotctl() {
        let (stand, mut commands) = Stand::new("video");
        stand.serve(&mut commands, |driver| {
            driver.hear(|message| matches!(message, Message::State(state) if state.streams_video));
            // Two at a time, as a driver keeps them on their way, and one of the old kind between.
            let mut last = 0;
            for _ in 0..3 {
                [Message::RequestVideo, Message::RequestVideo].into_iter().for_each(|message| driver.say(message));
                for _ in 0..2 {
                    driver.hear(|message| {
                        let Message::Video(frame) = message else { return false };
                        assert_eq!((frame.width, frame.height), (2, 1));
                        decoded(&frame.jpeg, (2, 1));
                        let pose = frame.stamp.pose.unwrap();
                        assert_eq!((pose.camera.position_m, pose.camera.quat_wxyz), ([1., 2., 0.1], [1., 0., 0., 0.]));
                        assert!(frame.stamp.timestamp_ms >= last, "the newer one comes later");
                        last = frame.stamp.timestamp_ms;
                        true
                    });
                }
                driver.say(Message::RequestCamera);
                driver.hear(|message| matches!(message, Message::Camera(frame) if (frame.width, frame.height) == (2, 1)));
            }
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_that_changed_nothing_is_told_again_and_not_shown_as_one() {
        let (stand, mut commands) = Stand::new("deaf");
        let write = |name: &str| std::fs::write(stand.folder.0.join(name), "").unwrap();
        stand.serve(&mut commands, |driver| {
            // It walks on, and then only stands on, though `robot relax` succeeded.
            for (mode, asked) in [(WireMode::Walk, "relax relax "), (WireMode::Stand, "relax relax init relax relax ")] {
                write("deaf");
                if mode == WireMode::Walk {
                    write("walks");
                }
                driver.hear_mode(mode);
                driver.say(Message::EStop);
                driver.hear(|message| match message {
                    Message::State(state) if state.limp => state.mode == WireMode::EmergencyStop,
                    Message::State(state) => {
                        assert_eq!(state.mode, mode, "it has not stopped");
                        false
                    }
                    _ => false,
                });
                assert_eq!(stand.asked(), asked);
                if mode == WireMode::Walk {
                    std::fs::remove_file(stand.folder.0.join("walks")).unwrap();
                    driver.say(Message::Init);
                }
            }
        });
        assert!(commands.estopped && commands.owes_stop.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_driver_that_breaks_off_leaves_nothing_but_its_stop() {
        let (stand, mut commands) = Stand::new("leave");
        stand.serve(&mut commands, |driver| {
            driver.hear_mode(WireMode::Stand);
            // More than may run at once.
            (0..20).for_each(|_| driver.say(Message::Quack));
            driver.hear(|message| *message == Message::Refused(kind::QUACK));
            driver.say(Message::Enable);
            stand.wait_asked("enable ");
        });
        assert_eq!(stand.asked(), "enable ");
        stand.serve(&mut commands, |driver| {
            (0..20).for_each(|_| driver.say(Message::Quack));
            driver.say(Message::Enable);
            // The stop passes a full house, and is seen through though its driver has gone.
            driver.say(Message::EStop);
            driver.stream.shutdown(std::net::Shutdown::Write).unwrap();
            while hear(&mut driver.stream, &mut [0; 4096], &mut driver.reader).is_ok_and(|heard| heard == Heard::Bytes) {}
        });
        assert!(stand.asked().ends_with("relax "), "{}", stand.asked());
        assert!(commands.estopped && commands.owes_stop.is_none());
        let children = std::fs::read_to_string(stand.folder.0.join("pids")).unwrap().lines().count();
        assert!(children <= 2 * (MOST_CHILDREN + 4), "{children} processes for two drivers");
    }
}
