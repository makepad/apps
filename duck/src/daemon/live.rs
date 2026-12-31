//! The link to a real duck, MakepadOS or the bridge on its stock system: a TCP client that speaks
//! [`crate::link`], connects again by itself, and never leaves a robot walking.
//!
//! Commands count only while the link is up. What was asked for before it came up is forgotten, but
//! for an emergency stop, which waits for the link.
use super::Ends;
use crate::link::{FrameReader, LinkError, Message, RobotState, WireMode};
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, Feed, Notice, UiCmd, DEADMAN_MS};
use fab_microduck::behavior::DuckMode;
use fab_microduck::cad::DuckDimensions;
use fab_microduck::dynamixel::{xl330, ServoHealth};
use fab_microduck::imu::{normalized, tilt};
use fab_microduck::sim::{Physics, Simulator};
use fab_microduck::JOINTS;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// A link that brings nothing for this long is dead, whatever TCP thinks.
const SILENCE: Duration = Duration::from_millis(1500);
/// The stick counts for less time here than at the robot, so that this side's stop comes first.
const STICK: Duration = Duration::from_millis(DEADMAN_MS * 3 / 5);
/// A picture that did not come by now was lost on the way.
const PICTURE: Duration = Duration::from_secs(1);
const RETRY_FIRST: Duration = Duration::from_millis(500);
const RETRY_MOST: Duration = Duration::from_secs(4);

/// The frame of a command for the wire; `None` for what only the simulator does.
fn message(command: UiCmd) -> Option<Message> {
    Some(match command {
        UiCmd::Init => Message::Init,
        UiCmd::Enable => Message::Enable,
        UiCmd::Relax => Message::Relax,
        UiCmd::Drive(drive) => Message::Drive(drive),
        UiCmd::Head(head) => Message::Head(head),
        UiCmd::BodyPose(pose) => Message::BodyPose(pose),
        UiCmd::Beak(open) => Message::Beak(open),
        UiCmd::Skill(skill) => Message::Skill(skill),
        UiCmd::Flashlight(rgb) => Message::Flashlight(rgb),
        UiCmd::Quack => Message::Quack,
        UiCmd::Express(_) | UiCmd::WalkTo(_) | UiCmd::Shove | UiCmd::DropFront | UiCmd::DropBack | UiCmd::Reset | UiCmd::Speed(_) | UiCmd::DropPerMille(_) | UiCmd::ToggleServo(_) => return None,
    })
}

/// Puts the drawn duck where the robot says it is. The simulator's tree gives the links' places;
/// its physics never runs.
struct Twin(Simulator, f64);

impl Twin {
    fn new() -> Self {
        let duck = DuckDimensions::default().build().expect("the default duck can be built");
        Self(Simulator::new(&duck, Physics::default()), duck.beak.max_rad)
    }

    fn place(&self, out: &mut DuckSnapshot) {
        (out.link_poses, out.foot_contacts, out.com_world) = (self.0.link_poses(), self.0.foot_contacts(), self.0.com_world());
    }

    fn show(&mut self, state: &RobotState, out: &mut DuckSnapshot) {
        let sim = &mut self.0;
        sim.quat_wxyz = normalized(state.quat_wxyz).unwrap_or([1., 0., 0., 0.]).map(f64::from);
        sim.angles = std::array::from_fn(|i| f64::from(state.joints_rad[i]));
        sim.beak.angle_rad = f64::from(state.joints_rad[JOINTS]).clamp(0., self.1);
        sim.position = [f64::from(state.position_m[0]), f64::from(state.position_m[1]), 0.];
        // Its lower foot on the floor, or, where it lies, the torso.
        let lowest = sim.foot_contacts().iter().fold(f64::MAX, |low, foot| low.min(foot.point[2]));
        sim.position[2] = (-lowest).max(0.045);
        self.place(out);
        out.beak_open = (self.0.beak.angle_rad / self.1) as f32;
    }
}

fn take_state(state: &RobotState, twin: &mut Twin, out: &mut DuckSnapshot) {
    twin.show(state, out);
    out.mode = match state.mode {
        WireMode::Idle => DuckMode::Idle,
        WireMode::Stand => DuckMode::Stand,
        WireMode::Walk => DuckMode::Walk,
        WireMode::Limp => DuckMode::Limp,
        WireMode::EmergencyStop => DuckMode::EmergencyStop,
    };
    (out.fallen, out.limp, out.picked_up) = (state.fallen, state.limp, state.picked_up);
    out.recovery = if state.limp { FallRecoveryBadge::Limp } else { FallRecoveryBadge::Armed };
    (out.body_imu.quat_wxyz, out.body_imu.gyro_rad_s) = (state.quat_wxyz, state.gyro_rad_s);
    (out.battery_v, out.cpu_temp_c, out.loop_hz, out.missed_ticks) = (state.battery_v, state.cpu_temp_c, state.loop_hz, state.missed_ticks);
    for (i, servo) in out.servo_health.iter_mut().enumerate() {
        let torque_nm = state.currents_ma[i] * 1e-3 * xl330::TORQUE_PER_AMP as f32;
        *servo = ServoHealth {
            id: i as u8 + 1,
            hw_error: 0,
            online: true,
            angle_rad: state.joints_rad[i],
            goal_rad: state.goals_rad[i],
            vel_rad_s: state.velocities_rad_s[i],
            torque_nm,
            load_pct: 100. * torque_nm.abs() / xl330::STALL_TORQUE_NM as f32,
            temp_c: state.temps_c[i],
            voltage_v: 0.,
        };
    }
    out.remember(normalized(state.quat_wxyz).map_or(0., tilt));
}

/// Tries every address of the host once.
fn connect(host: &str) -> Option<TcpStream> {
    let stream = host.to_socket_addrs().ok()?.find_map(|address| TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).ok())?;
    stream.set_nodelay(true).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(5))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(200))).ok()?;
    Some(stream)
}

struct Link {
    ends: Ends,
    twin: Twin,
    snapshot: DuckSnapshot,
}

impl Link {
    fn publish(&mut self) {
        self.snapshot.step += 1;
        self.ends.snapshots.publish(self.snapshot);
    }

    fn tell(&mut self, notice: Notice) {
        (self.snapshot.notice, self.snapshot.connected) = (notice, false);
        self.publish();
    }

    /// One connection, from its first byte to its end, and what to say about that end.
    fn session(&mut self, mut stream: TcpStream) -> Notice {
        self.ends.forget_commands();
        let mut reader = FrameReader::default();
        let mut input = vec![0; 64 * 1024];
        let mut out = Vec::new();
        let mut heard = Instant::now();
        // Since when the stick is held, and when a picture was asked for.
        let mut stick: Option<Instant> = None;
        let mut asked: Option<Instant> = None;
        let notice = loop {
            out.clear();
            if self.ends.take_emergency_stop() {
                stick = None;
                Message::EStop.encode_into(&mut out);
            }
            while let Some(command) = self.ends.commands.pop() {
                if let UiCmd::Drive(drive) = command {
                    stick = (drive != [0.; 3]).then(Instant::now);
                }
                if let Some(message) = message(command) {
                    self.snapshot.notice = Notice::None;
                    message.encode_into(&mut out);
                }
                if let UiCmd::Flashlight(rgb) = command {
                    self.snapshot.flashlight_rgb = rgb;
                }
            }
            let quits = self.ends.must_quit();
            if quits || stick.is_some_and(|since| since.elapsed() > STICK) {
                stick = None;
                Message::Drive([0.; 3]).encode_into(&mut out);
            }
            if self.snapshot.connected && asked.is_none_or(|at| at.elapsed() > PICTURE) {
                asked = Some(Instant::now());
                Message::RequestCamera.encode_into(&mut out);
            }
            // After half a frame the stream has no use any more, so a slow write ends it too.
            if stream.write_all(&out).is_err() {
                break Notice::LinkLost;
            }
            if quits {
                break Notice::None;
            }
            match stream.read(&mut input) {
                Ok(0) => break Notice::LinkLost,
                Ok(len) => {
                    heard = Instant::now();
                    reader.push(&input[..len]);
                }
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(_) => break Notice::LinkLost,
            }
            if heard.elapsed() > SILENCE {
                break Notice::LinkLost;
            }
            match self.take_messages(&mut reader) {
                Ok(true) => asked = None,
                Ok(false) => {}
                Err(_) => break Notice::WrongProtocol,
            }
        };
        if notice != Notice::None {
            // The robot may still hear this.
            out.clear();
            Message::Drive([0.; 3]).encode_into(&mut out);
            let _ = stream.write_all(&out);
        }
        notice
    }

    /// Whether a picture was among them.
    fn take_messages(&mut self, reader: &mut FrameReader) -> Result<bool, LinkError> {
        let (mut news, mut picture) = (false, false);
        while let Some(message) = reader.next()? {
            news = true;
            match message {
                Message::State(state) => {
                    self.snapshot.connected = true;
                    if self.snapshot.notice == Notice::Connecting {
                        self.snapshot.notice = Notice::None;
                    }
                    take_state(&state, &mut self.twin, &mut self.snapshot);
                }
                Message::Tof(frame) => self.snapshot.set_tof(&frame),
                Message::Nfc(tag) => self.snapshot.nfc_tag_id = tag,
                // A screen that is not looking takes none, and the next is newer anyway.
                Message::Camera(frame) => {
                    picture = true;
                    let _ = self.ends.feed.push(Feed::Camera(frame));
                }
                Message::Mic16k(pcm) => _ = self.ends.feed.push(Feed::Mic(pcm)),
                Message::Refused(kind) => self.snapshot.notice = Notice::Refused(kind),
                // A driver's messages mean nothing from a duck.
                _ => {}
            }
        }
        if news {
            self.publish();
        }
        Ok(picture)
    }
}

pub fn run(host: String, ends: Ends) {
    let mut link = Link { ends, twin: Twin::new(), snapshot: DuckSnapshot::new(DuckSource::LiveLink) };
    // Standing, until the robot tells how it is.
    link.twin.place(&mut link.snapshot);
    let mut wait = RETRY_FIRST;
    link.tell(Notice::Connecting);
    while !link.ends.must_quit() {
        let notice = match connect(&host) {
            Some(stream) => {
                let notice = link.session(stream);
                if link.snapshot.connected {
                    wait = RETRY_FIRST;
                }
                notice
            }
            None => Notice::CannotReach,
        };
        link.tell(notice);
        let since = Instant::now();
        while since.elapsed() < wait && !link.ends.must_quit() {
            std::thread::sleep(Duration::from_millis(10));
        }
        wait = (wait * 2).min(RETRY_MOST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::{channels, Worker};
    use crate::link::{kind, CameraFrame, SERVOS};
    use std::net::TcpListener;

    /// The robot's end of a link on this machine.
    struct Robot {
        stream: TcpStream,
        reader: FrameReader,
    }

    impl Robot {
        fn meet(listener: &TcpListener) -> Self {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            Self { stream, reader: FrameReader::default() }
        }

        fn say(&mut self, message: Message) {
            let mut out = Vec::new();
            message.encode_into(&mut out);
            self.stream.write_all(&out).unwrap();
        }

        /// The next message for which `pick` has an answer.
        fn hear<T>(&mut self, mut pick: impl FnMut(&Message) -> Option<T>) -> T {
            let mut input = [0; 4096];
            loop {
                while let Some(message) = self.reader.next().unwrap() {
                    if let Some(answer) = pick(&message) {
                        return answer;
                    }
                }
                let len = self.stream.read(&mut input).unwrap();
                assert!(len > 0, "the link closed");
                self.reader.push(&input[..len]);
            }
        }
    }

    fn drive(message: &Message) -> Option<[f32; 3]> {
        if let Message::Drive(drive) = message { Some(*drive) } else { None }
    }

    fn wait_for(worker: &mut Worker, what: impl Fn(&DuckSnapshot) -> bool) -> DuckSnapshot {
        let since = Instant::now();
        loop {
            let snapshot = *worker.latest();
            if what(&snapshot) {
                return snapshot;
            }
            assert!(since.elapsed() < Duration::from_secs(5), "{:?}", snapshot.notice);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_robot_is_shown_and_never_left_walking() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (mut worker, ends) = channels(DuckSource::LiveLink);
        // Asked for before there was a link: only the stop may still count.
        worker.send(UiCmd::Enable);
        worker.emergency_stop();
        let thread = std::thread::spawn(move || run(host, ends));
        let mut robot = Robot::meet(&listener);
        let first = robot.hear(|message| Some(message.clone()));
        assert_eq!(first, Message::EStop);

        let mut state = RobotState { mode: WireMode::Stand, quat_wxyz: [1., 0., 0., 0.], battery_v: 7.2, ..Default::default() };
        state.joints_rad[..JOINTS].copy_from_slice(&fab_microduck::cad::DEFAULT_POSE);
        state.currents_ma = [100.; SERVOS];
        robot.say(Message::State(state));
        robot.say(Message::Refused(kind::HEAD));
        let shown = wait_for(&mut worker, |s| s.notice == Notice::Refused(kind::HEAD));
        assert!(shown.connected && shown.mode == DuckMode::Stand && shown.battery_v == 7.2);
        assert!((shown.servo_health[3].torque_nm - 0.0354).abs() < 1e-4);
        let sole = shown.foot_contacts.iter().map(|foot| foot.point[2]).fold(f64::MAX, f64::min);
        assert!(sole.abs() < 1e-6 && shown.link_poses[0].pos[2] > 0.08, "it stands on the floor");

        // One picture at a time.
        robot.hear(|message| (*message == Message::RequestCamera).then_some(()));
        robot.say(Message::Camera(CameraFrame { width: 1, height: 1, rgb: vec![1, 2, 3] }));
        robot.hear(|message| (*message == Message::RequestCamera).then_some(()));
        let since = Instant::now();
        let picture = loop {
            if let Some(Feed::Camera(frame)) = worker.take_feed() {
                break frame;
            }
            assert!(since.elapsed() < Duration::from_secs(5));
        };
        assert_eq!(picture.rgb, [1, 2, 3]);

        // The screen freezes with the stick held: the link lets go of it.
        worker.send(UiCmd::Drive([0.1, 0., 0.]));
        assert_eq!(robot.hear(drive), [0.1, 0., 0.]);
        let held = Instant::now();
        assert_eq!(robot.hear(drive), [0.; 3]);
        assert!(held.elapsed() < Duration::from_millis(DEADMAN_MS));
        // And quitting stops the robot at once.
        worker.send(UiCmd::Drive([0.1, 0., 0.]));
        assert_eq!(robot.hear(drive), [0.1, 0., 0.]);
        drop(worker);
        assert_eq!(robot.hear(drive), [0.; 3]);
        thread.join().unwrap();
    }

    #[test]
    fn it_comes_back_after_a_stranger_answered() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (mut worker, ends) = channels(DuckSource::LiveLink);
        let thread = std::thread::spawn(move || run(host, ends));
        let mut stranger = Robot::meet(&listener);
        stranger.stream.write_all(b"SSH-2.0").unwrap();
        wait_for(&mut worker, |s| s.notice == Notice::WrongProtocol && !s.connected);
        assert!(worker.latest().link_poses[0].pos[2] > 0.1, "a duck not heard from yet stands");
        let mut robot = Robot::meet(&listener);
        robot.say(Message::State(RobotState::default()));
        wait_for(&mut worker, |s| s.connected);
        drop(worker);
        thread.join().unwrap();
    }
}
