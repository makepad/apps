//! `duck_bridge`: DuckLinkV1 for a duck on its stock system, until MakepadOS speaks it there.
//!
//! It runs on the robot and asks the robot's own `robotctl` for everything, which talks to the
//! daemons' sockets: the robot's fall guard, limits and policies stay in charge. What `robotctl` has
//! no command for (driving, the head, the body's pose, the beak, the speaker) is answered with
//! `Refused`, and nothing is guessed at a walking robot. The depth sensor's stream has no documented
//! form either and is not sent.
//!
//! It listens on this machine alone unless told otherwise, as anyone who reaches it moves the robot:
//! `ssh -L 7788:127.0.0.1:7788 <robot>` brings it to a desk.
//!
//! `std` alone, so it also builds without the workspace:
//! `rustc --edition 2021 -O --target aarch64-unknown-linux-musl src/bin/duck_bridge.rs`
#[path = "../link.rs"]
mod link;

use link::{kind, CameraFrame, FrameReader, Message, RobotState, SkillRequest, WireMode, SERVOS};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;

const PICTURE_WIDTH: usize = 320;
const HEALTH_EVERY: Duration = Duration::from_secs(5);

const USAGE: &str = "usage: duck_bridge [--listen 127.0.0.1:7788] [--robotctl robotctl]
                   [--robot-socket /run/robotd.sock] [--media-socket /run/mediad/media.sock]";

#[derive(Clone)]
struct Options {
    listen: String,
    robotctl: String,
    /// Passed on to `robotctl`, which has the usual places by itself.
    sockets: Vec<String>,
}

fn options(mut words: impl Iterator<Item = String>) -> Option<Options> {
    let mut out = Options { listen: "127.0.0.1:7788".into(), robotctl: "robotctl".into(), sockets: Vec::new() };
    while let Some(word) = words.next() {
        match word.as_str() {
            "--listen" => out.listen = words.next()?,
            "--robotctl" => out.robotctl = words.next()?,
            "--robot-socket" | "--media-socket" => out.sockets.extend([word, words.next()?]),
            _ => return None,
        }
    }
    Some(out)
}

impl Options {
    fn robotctl(&self, words: &[&str]) -> Command {
        let mut command = Command::new(&self.robotctl);
        command.args(words).args(&self.sockets).stdin(Stdio::null());
        command
    }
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

fn numbers<const N: usize>(json: Option<&str>) -> Option<[f32; N]> {
    let mut words = json?.strip_prefix('[')?.strip_suffix(']')?.split(',');
    let mut out = [0.; N];
    for value in &mut out {
        *value = words.next()?.trim().parse().ok().filter(|v: &f32| v.is_finite())?;
    }
    words.next().is_none().then_some(out)
}

/// The robot counts left leg, neck, head and mouth, right leg; the wire both legs, then the rest.
fn wire_order(robot: [f32; SERVOS]) -> [f32; SERVOS] {
    std::array::from_fn(|i| match i {
        0..5 => robot[i],
        5..10 => robot[i + 5],
        _ => robot[i - 5],
    })
}

/// What `robotctl health` tells that the state does not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Health {
    battery_v: f32,
    cpu_temp_c: f32,
}

fn read_health(text: &str) -> Health {
    let first = |name: &str| {
        text.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some(name)).then(|| words.next()?.parse().ok().filter(|v: &f32| v.is_finite())).flatten()
        })
    };
    Health { battery_v: first("battery").unwrap_or(0.), cpu_temp_c: first("cpu").unwrap_or(0.) }
}

/// The state in one line of `robotctl monitor --json`.
fn read_state(line: &str, health: Health) -> Option<RobotState> {
    if field(line, "method")? != "\"robot.state\"" {
        return None;
    }
    let state = field(line, "params")?;
    let (imu, safety, timing) = (field(state, "imu")?, field(state, "safety")?, field(state, "loop")?);
    let is = |name: &str| field(safety, name) == Some("true");
    let per_servo = |name: &str| numbers(field(state, name)).map(wire_order);
    let applied: [f32; 3] = numbers(field(state, "move").and_then(|moving| field(moving, "applied"))).unwrap_or_default();
    let mode = if is("limp") {
        WireMode::Limp
    } else if field(state, "policy") == Some("\"held\"") {
        WireMode::Idle
    } else if applied != [0.; 3] {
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
        loop_hz: field(timing, "hz")?.parse().ok().filter(|hz: &f32| hz.is_finite())?,
        missed_ticks: field(timing, "missed")?.parse().ok()?,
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

fn take_picture(options: &Options, file: &Path) -> Option<CameraFrame> {
    let output = options.robotctl(&["frame", "--output", file.to_str()?]).output().ok().filter(|output| output.status.success())?;
    let uyvy = std::fs::read(file).ok()?;
    let size = picture_size(&String::from_utf8_lossy(&output.stderr), uyvy.len())?;
    shrink_uyvy(&uyvy, size, PICTURE_WIDTH)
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

/// The words for `robotctl`, or `None` where it has none for this.
fn words(message: &Message) -> Option<Vec<String>> {
    let plain = |words: &[&str]| Some(words.iter().map(|word| word.to_string()).collect());
    match message {
        Message::Init => plain(&["robot", "init"]),
        // The robot's own policy is what gets it up.
        Message::Enable | Message::Skill(SkillRequest::StandUp) => plain(&["robot", "enable"]),
        Message::Relax | Message::EStop => plain(&["robot", "relax"]),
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

// ---- One connection ----

/// Tells the threads of a connection to end, whichever way it ends.
struct Ending(Arc<AtomicBool>, Child);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        let _ = self.1.kill();
        let _ = self.1.wait();
    }
}

fn watch(options: Options, monitor: impl Read, out: SyncSender<Message>, ended: Arc<AtomicBool>) {
    let (send, healths) = sync_channel(1);
    let stop = ended.clone();
    std::thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            if let Ok(output) = options.robotctl(&["health"]).output() {
                let _ = send.try_send(read_health(&String::from_utf8_lossy(&output.stdout)));
            }
            std::thread::sleep(HEALTH_EVERY);
        }
    });
    let mut health = Health::default();
    for line in BufReader::new(monitor).lines() {
        let Ok(line) = line else { break };
        health = healths.try_recv().unwrap_or(health);
        // A client that reads too slowly misses states; the next one is newer.
        if let Some(state) = read_state(&line, health) {
            let _ = out.try_send(Message::State(state));
        }
    }
    ended.store(true, Ordering::Release);
}

fn film(options: Options, file: PathBuf, asked: Receiver<()>, out: SyncSender<Message>) {
    while asked.recv().is_ok() {
        let answer = take_picture(&options, &file).map_or(Message::Refused(kind::REQUEST_CAMERA), Message::Camera);
        if out.send(answer).is_err() {
            break;
        }
    }
}

fn serve(options: &Options, file: &Path, mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut monitor = options.robotctl(&["monitor", "--json", "--hz", "50"]).stdout(Stdio::piped()).spawn()?;
    let lines = monitor.stdout.take();
    let ending = Ending(Arc::default(), monitor);
    let (send, messages) = sync_channel(8);
    let (ask, asked) = sync_channel(1);
    if let Some(lines) = lines {
        let (options, send, ended) = (options.clone(), send.clone(), ending.0.clone());
        std::thread::spawn(move || watch(options, lines, send, ended));
    }
    {
        let (options, file) = (options.clone(), file.to_owned());
        std::thread::spawn(move || film(options, file, asked, send));
    }
    let (mut reader, mut input, mut out) = (FrameReader::default(), vec![0; 64 * 1024], Vec::new());
    let mut running: Vec<(u8, Child)> = Vec::new();
    while !ending.0.load(Ordering::Acquire) {
        out.clear();
        while let Ok(message) = messages.try_recv() {
            message.encode_into(&mut out);
        }
        // A command that robotctl could not do is the driver's to know, a stop above all.
        running.retain_mut(|(kind, child)| match child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) if status.success() => false,
            _ => {
                Message::Refused(*kind).encode_into(&mut out);
                false
            }
        });
        stream.write_all(&out)?;
        match stream.read(&mut input) {
            Ok(0) => return Ok(()),
            Ok(len) => reader.push(&input[..len]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(error) => return Err(error),
        }
        out.clear();
        while let Some(message) = reader.next().map_err(|error| std::io::Error::other(error.to_string()))? {
            match (&message, words(&message)) {
                (Message::RequestCamera, _) => _ = ask.try_send(()),
                // Nothing drives, so it already stands still.
                (Message::Drive([0., 0., 0.]), _) => {}
                (_, Some(words)) => {
                    let words: Vec<&str> = words.iter().map(String::as_str).collect();
                    match options.robotctl(&words).spawn() {
                        Ok(child) => running.push((message.kind(), child)),
                        Err(_) => Message::Refused(message.kind()).encode_into(&mut out),
                    }
                }
                (_, None) => Message::Refused(message.kind()).encode_into(&mut out),
            }
        }
        stream.write_all(&out)?;
    }
    Err(std::io::Error::other("robotctl monitor ended"))
}

fn main() {
    let Some(options) = options(std::env::args().skip(1)) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    // A directory of its own: nobody else can have put a file or a link there.
    let folder = std::env::temp_dir().join(format!("duck-bridge-{}", std::process::id()));
    let listener = std::fs::create_dir(&folder).and_then(|()| TcpListener::bind(&options.listen)).unwrap_or_else(|error| {
        eprintln!("duck_bridge: {error}");
        std::process::exit(1);
    });
    eprintln!("duck_bridge: listening on {}", options.listen);
    // One driver at a time; the next waits until this one leaves.
    for stream in listener.incoming().flatten() {
        eprintln!("duck_bridge: a driver came");
        if let Err(error) = serve(&options, &folder.join("frame.uyvy"), stream) {
            eprintln!("duck_bridge: {error}");
        }
        eprintln!("duck_bridge: the driver left");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_line_becomes_a_state() {
        let line = r#"{"jsonrpc":"2.0","method":"robot.state","params":{"currents_ma":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"frames":{"imu":{"quat":[9,9,9,9]}},"imu":{"gyro":[-0.5,0.25,0.125],"quat":[0.5,0.5,-0.5,0.5]},"joints":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14],"loop":{"hz":50.0,"missed":4},"move":{"applied":[0.1,0.0,0.0],"limited_by":["a \"b\" ]"]},"odom":{"position":[1,2,3],"yaw":0.0},"policy":"walk","safety":{"fallen":true,"limp":false,"picked_up":true}}}"#;
        let health = read_health("robot     healthy\n  battery   7.15 V (34%)\n  cpu       56 °C\n");
        assert_eq!(health, Health { battery_v: 7.15, cpu_temp_c: 56. });
        let state = read_state(line, health).unwrap();
        // Left leg, right leg, neck and head, beak.
        assert_eq!(state.joints_rad, [0., 1., 2., 3., 4., 10., 11., 12., 13., 14., 5., 6., 7., 8., 9.]);
        assert_eq!((state.currents_ma, state.goals_rad), (state.joints_rad, state.joints_rad));
        assert_eq!((state.quat_wxyz, state.gyro_rad_s, state.position_m), ([0.5, 0.5, -0.5, 0.5], [-0.5, 0.25, 0.125], [1., 2., 3.]));
        assert_eq!((state.mode, state.fallen, state.limp, state.picked_up), (WireMode::Walk, true, false, true));
        assert_eq!((state.battery_v, state.loop_hz, state.missed_ticks), (7.15, 50., 4));
        let held = line.replace("\"walk\"", "\"held\"");
        assert_eq!(read_state(&held, health).unwrap().mode, WireMode::Idle);
        for broken in ["", "{", "{\"method\":", &line[..line.len() - 40], &line.replace("[0,1,2", "[1e99,1,2"), &line.replace("robot.state", "robot.other")] {
            assert_eq!(read_state(broken, health), None, "{broken}");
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

    #[test]
    fn only_what_robotctl_can_do_is_passed_on() {
        assert_eq!(words(&Message::EStop).unwrap(), ["robot", "relax"]);
        assert_eq!(words(&Message::Skill(SkillRequest::KickLeft)).unwrap(), ["robot", "do", "kick_left"]);
        assert_eq!(words(&Message::Flashlight([0, 128, 128])).unwrap(), ["flashlight", "on", "--color", "cyan", "--brightness", "0.50"]);
        assert_eq!(words(&Message::Flashlight([0; 3])).unwrap(), ["flashlight", "off"]);
        for refused in [Message::Drive([0.1, 0., 0.]), Message::Head([0.; 4]), Message::Beak(1.), Message::BodyPose([0.; 3]), Message::Speaker24k(vec![])] {
            assert_eq!(words(&refused), None);
        }
        let given = options(["--listen", "[::1]:9", "--media-socket", "/m"].map(String::from).into_iter()).unwrap();
        assert_eq!((given.listen.as_str(), given.sockets.len()), ("[::1]:9", 2));
        assert!(options(["--listen"].map(String::from).into_iter()).is_none());
    }
}
