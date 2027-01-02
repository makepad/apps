//! The link to a real duck, MakepadOS over UDP or the bridge on its stock system over TCP: a client that
//! speaks [`crate::link`], connects again by itself, and never leaves a robot walking.
//!
//! Commands count only while the link is up. What was asked for before it came up is forgotten, but
//! for an emergency stop: it is told first on every link until the robot says that it stopped, and
//! nothing that moves the robot goes out before Init has taken it back, or the operator has with
//! [`crate::daemon::Worker::clear_stop`].
//!
//! The socket never blocks, and looking the robot up and connecting, which do, have a thread of their
//! own. So a stop and the end of the link are seen within a few ms, whatever the network does.
//!
//! A datagram may get lost. So over UDP a stop is told again until the robot says that it stopped, the
//! last word is said more than once, and an empty datagram tells a silent operator's robot that the link
//! is there: without one it gives up its torque after 220 ms.
//!
//! MakepadOS may stream H.264. It is asked for that first, where this machine decodes it, and for single pictures if
//! it refuses or does not answer. A picture builds on the one before it, so after a lost one all are left out until the
//! next key frame.
use super::tof::HEAD_LINK;
use super::Ends;
use crate::link::{hear, kind, CameraFrame, CameraPose, FrameReader, FrameStamp, H264Frame, Heard, LinkError, Message, Outbox, RobotState, WireMode, HEADER, MAX_PAYLOAD, VERSION};
use crate::stream::video_router::{stamp_from, stock_camera, Arrived, FrameRouter};
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, Feed, Notice, OperatorStop, Stick, UiCmd, DEADMAN_MS};
use fab_microduck::alpha;
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::dynamixel::{xl330, ServoHealth};
use fab_microduck::imu::{normalized, tilt};
use fab_microduck::sim::{Physics, Simulator};
use fab_microduck::JOINTS;
use makepad_video::nv12::nv12_to_rgb8;
use makepad_video::{DecodedFrame, StreamVideoCodec, VideoStreamDecoder};
use makepad_widgets::log;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// A robot that cannot do what it was asked for says so in this time: the bridge gives up after 5 s.
const REFUSED_WITHIN: Duration = Duration::from_secs(6);
/// How long the thread rests when there is nothing to do.
const REST: Duration = Duration::from_millis(2);
/// A robot that tells no state for this long is gone, whatever else still comes from it.
const SILENCE: Duration = Duration::from_millis(1500);
/// Its last state is too old to drive by, though the link may only have stumbled.
const FRESH: Duration = Duration::from_millis(500);
/// The stick counts for less time here than at the robot, so that this side's stop comes first.
const STICK: Duration = Duration::from_millis(DEADMAN_MS * 3 / 5);
/// A picture that did not come by now was lost on the way.
const PICTURE: Duration = Duration::from_secs(1);
/// How long it is asked for none after it refused one: a camera that is off is not asked without a pause.
const REFUSED: Duration = Duration::from_millis(100);
/// How often H.264 is asked for while it comes; the robot goes on for 2 s. And while it does not.
const FILM_AGAIN: Duration = Duration::from_millis(500);
const FILM_RETRY: Duration = Duration::from_secs(5);
/// A robot that streams H.264 has begun by now. Until then it is asked for no single pictures.
const FILM_BEGINS: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 2000 });
/// How long a decoder that works on its own threads is asked for the last picture, and how often.
const DECODED_WITHIN: Duration = Duration::from_millis(500);
const DECODED_POLL: Duration = Duration::from_millis(5);
/// Key frames without any picture after which this machine is taken not to decode the stream.
const BLIND_KEYS: u32 = 4;
/// A small file can claim a huge picture. This is a 4K one.
const MOST_PIXELS: u64 = 3840 * 2160;
/// Samples of a frame of speech, 20 ms: a stop never has a longer one before it.
const SPOKEN: usize = 480;
const SPOKEN_TIME: Duration = Duration::from_millis(20);
/// How far speech runs ahead of its sound. A shaky network has this long to catch up.
const SPEECH_AHEAD: Duration = Duration::from_millis(120);
const RETRY_FIRST: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
const RETRY_MOST: Duration = Duration::from_secs(4);
/// The last word to a robot gets this long to leave.
const FAREWELL: Duration = Duration::from_millis(300);
/// Where a robot listens, unless its address says otherwise.
const DEFAULT_PORT: u16 = 7788;
/// The most that is sent in one datagram. What comes may be a little longer.
const UDP_DATAGRAM_MAX: usize = 1400;
/// How often a robot is asked over UDP whether it is there.
const PROBE_EVERY: Duration = Duration::from_millis(100);
/// Over UDP the robot hears something at least this often, and a stop that it has not confirmed.
const KEEP_ALIVE: Duration = Duration::from_millis(70);
const ESTOP_AGAIN: Duration = Duration::from_millis(60);
/// Over UDP the word for the microphone is said again this often while the robot does not do what it says.
const LISTEN_AGAIN: Duration = Duration::from_millis(500);
/// A microphone from which nothing came for this long is closed. What is still on its way takes less.
const MIC_RESTS: Duration = Duration::from_millis(250);
/// How many times the last word is said over UDP, and the time between them.
const LAST_WORDS: usize = 3;
const LAST_WORDS_APART: Duration = Duration::from_millis(15);

/// The frame of a command for the wire; `None` for what only the simulator does.
fn message(command: UiCmd) -> Option<Message> {
    Some(match command.unscoped() {
        UiCmd::Init => Message::Init,
        UiCmd::Enable => Message::Enable,
        UiCmd::Relax => Message::Relax,
        UiCmd::Drive(stick) => Message::Drive(stick.speeds),
        UiCmd::Head(head) => Message::Head(head),
        UiCmd::BodyPose(pose) => Message::BodyPose(pose),
        UiCmd::Beak(open) => Message::Beak(open),
        UiCmd::Skill(skill) => Message::Skill(skill),
        UiCmd::Flashlight(rgb) => Message::Flashlight(rgb),
        UiCmd::Quack => Message::Quack,
        UiCmd::Hush => Message::HushSpeaker,
        UiCmd::WakeScan => Message::WakeScan,
        UiCmd::Scoped(..) | UiCmd::Express(_) | UiCmd::WalkTo(_) | UiCmd::Shove | UiCmd::DropFront | UiCmd::DropBack | UiCmd::Reset | UiCmd::LoadModels | UiCmd::Speed(_) | UiCmd::DropPerMille(_) | UiCmd::ToggleServo(_) => return None,
    })
}

/// Puts the stock robot's body where the robot says it is. Its joints' axes and zeros are the robot's
/// own, so the angles pass as they come. The simulator's tree gives the links' places; its physics never
/// runs.
struct Twin(Simulator, f64);

impl Twin {
    fn new() -> Self {
        Self(alpha::init_sim(Physics::default()), alpha::body().beak.max_rad)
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

/// `now_us` is the time on this machine's clock.
fn take_state(state: &RobotState, now_us: u64, twin: &mut Twin, out: &mut DuckSnapshot) {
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
    let has_attitude = normalized(state.quat_wxyz).is_some();
    (out.body_imu.orientation_us, out.body_imu.gyro_us) = (has_attitude.then_some(now_us), Some(now_us));
    (out.telemetry, out.current_ma) = (state.telemetry, state.currents_ma);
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

/// By which way a robot is to be reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scheme {
    /// Whichever answers first.
    Any,
    Tcp,
    Udp,
}

/// Where a robot is, from what was typed: a name or an IP, with `udp://` or `tcp://` before it and a port
/// behind it where they matter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobotAddress {
    scheme: Scheme,
    /// Always with a port, so that it is the same for the same robot.
    pub host: String,
}

impl RobotAddress {
    /// `None` for what cannot be an address.
    pub fn parse(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        let (scheme, rest) = if let Some(rest) = typed.strip_prefix("udp://") {
            (Scheme::Udp, rest)
        } else if let Some(rest) = typed.strip_prefix("tcp://") {
            (Scheme::Tcp, rest)
        } else {
            (Scheme::Any, typed)
        };
        if let Ok(ip) = rest.parse::<Ipv6Addr>() {
            return Some(Self { scheme, host: SocketAddr::from((ip, DEFAULT_PORT)).to_string() });
        }
        // The colons in brackets are the address's own.
        let (name, port) = match rest.rsplit_once(':') {
            Some((name, port)) if !port.ends_with(']') => (name, port.parse().ok().filter(|port| *port != 0)?),
            _ => (rest, DEFAULT_PORT),
        };
        let is_name = match name.strip_prefix('[') {
            Some(ip) => ip.strip_suffix(']').is_some_and(|ip| ip.parse::<Ipv6Addr>().is_ok()),
            None => !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || matches!(c, ':' | '/' | ']')),
        };
        is_name.then(|| Self { scheme, host: format!("{name}:{port}") })
    }
}

/// How a whole frame begins, and a part of one that is longer than a datagram.
const FRAME: [u8; 3] = [b'D', b'K', VERSION];
const PART: [u8; 4] = [b'D', b'F', 1, 0];

/// The length of the frame at the front of `bytes`, or `None` if it is not all there.
fn frame_len(bytes: &[u8]) -> Option<usize> {
    let [_, _, _, _, a, b, c, d] = *bytes.first_chunk::<HEADER>()?;
    HEADER.checked_add(u32::from_le_bytes([a, b, c, d]) as usize).filter(|len| *len <= bytes.len())
}

/// Puts a message together that came in numbered parts: after [`PART`] the message's number, its whole
/// length and this part's place in it, each a little-endian `u32`, then the bytes. Parts come in order, and
/// a message that misses one is dropped whole.
#[derive(Default)]
struct Reassembler {
    /// As much of the message under way as is here. It keeps its room for the next one.
    bytes: Vec<u8>,
    /// Its number and whole length.
    current: Option<(u32, usize)>,
    /// The newest message that began, complete or not.
    newest: Option<u32>,
    /// The last complete one.
    done: Option<u32>,
    /// One is missing between two that were complete. Whoever looks at it clears it.
    has_gap: bool,
}

impl Reassembler {
    /// Takes a part, and returns the message that it completes.
    fn push(&mut self, datagram: &[u8]) -> Option<&[u8]> {
        let (header, part) = datagram.split_first_chunk::<16>()?;
        let word = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let (id, total, at) = (word(4), word(8) as usize, word(12) as usize);
        if part.is_empty() || total > HEADER + MAX_PAYLOAD {
            return None;
        }
        // The numbers wrap. A late first part must neither end a newer message nor follow one.
        let is_late = self.newest.is_some_and(|newest| (id.wrapping_sub(newest) as i32) < 0);
        if at == 0 && !is_late {
            self.bytes.clear();
            self.bytes.reserve(total);
            (self.current, self.newest) = (Some((id, total)), Some(id));
        }
        // A part of an older message changes nothing.
        self.current.filter(|(current, _)| *current == id)?;
        if self.current != Some((id, total)) || at != self.bytes.len() || part.len() > total - at {
            self.current = None;
            return None;
        }
        self.bytes.extend_from_slice(part);
        if self.bytes.len() < total {
            return None;
        }
        self.current = None;
        self.has_gap |= self.done.replace(id).is_some_and(|done| id != done.wrapping_add(1));
        Some(&self.bytes)
    }
}

/// A robot that answered over UDP. Writing to it sends whole frames, as many as fit in a datagram.
struct UdpTransport {
    socket: UdpSocket,
    /// What it answered first, until that is heard.
    first: Vec<u8>,
    parts: Reassembler,
    /// When anything was last sent.
    sent_at: Instant,
}

impl UdpTransport {
    fn new(socket: UdpSocket, first: Vec<u8>, sent_at: Instant) -> Self {
        Self { socket, first, parts: Reassembler::default(), sent_at }
    }

    /// Takes one datagram, by way of `input`.
    fn hear(&mut self, input: &mut [u8], reader: &mut FrameReader) -> std::io::Result<Heard> {
        if !self.first.is_empty() {
            let first = std::mem::take(&mut self.first);
            self.take_in(&first, reader);
            return Ok(Heard::Bytes);
        }
        match self.socket.recv(input) {
            Ok(len) => {
                self.take_in(&input[..len], reader);
                Ok(Heard::Bytes)
            }
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(Heard::Nothing),
            Err(error) => Err(error),
        }
    }

    /// The reader gets whole frames alone: the rest of a cut one never comes. But it sees what is none of this
    /// protocol, and says so.
    fn take_in(&mut self, datagram: &[u8], reader: &mut FrameReader) {
        let message = if datagram.starts_with(&PART) {
            let Some(message) = self.parts.push(datagram) else { return };
            message
        } else {
            datagram
        };
        if message.len() >= HEADER && !message.starts_with(&FRAME) {
            return reader.push(message);
        }
        let mut end = 0;
        while let Some(len) = frame_len(&message[end..]) {
            end += len;
        }
        reader.push(&message[..end]);
    }

    /// Says that this side is still there, if it has said nothing for a while.
    fn keep_alive(&mut self) -> std::io::Result<()> {
        if self.sent_at.elapsed() < KEEP_ALIVE {
            return Ok(());
        }
        match self.send(&[]) {
            Err(error) if !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Err(error),
            _ => Ok(()),
        }
    }

    fn send(&mut self, datagram: &[u8]) -> std::io::Result<usize> {
        let len = self.socket.send(datagram)?;
        self.sent_at = Instant::now();
        Ok(len)
    }
}

impl Write for UdpTransport {
    /// `frames` begins with a whole one. One that fits in no datagram counts as written, but is left out.
    fn write(&mut self, frames: &[u8]) -> std::io::Result<usize> {
        let (mut end, sent_at) = (0, self.sent_at);
        let mut is_later = false;
        while let Some(len) = frame_len(&frames[end..]) {
            if end == 0 && len > UDP_DATAGRAM_MAX {
                return Ok(len);
            }
            if end + len > UDP_DATAGRAM_MAX {
                break;
            }
            let of = frames[end + 3];
            end += len;
            // MakepadOS knows no later kinds, and drops what follows one in its datagram: that may be the word
            // to stand still.
            if of > kind::REQUEST_CAMERA {
                is_later = end == len;
                break;
            }
        }
        let sent = self.send(&frames[..end])?;
        if is_later {
            // Nor does it take such a one alone for a sign of life.
            self.sent_at = sent_at;
        }
        Ok(sent)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The way to a robot that is there. It never blocks.
enum Transport {
    Tcp(TcpStream),
    Udp(UdpTransport),
}

impl Transport {
    fn hear(&mut self, input: &mut [u8], reader: &mut FrameReader) -> std::io::Result<Heard> {
        match self {
            Self::Tcp(stream) => hear(stream, input, reader),
            Self::Udp(link) => link.hear(input, reader),
        }
    }
}

impl Write for Transport {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(bytes),
            Self::Udp(link) => link.write(bytes),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Tries every address once.
fn connect_tcp(addresses: &[SocketAddr]) -> Option<TcpStream> {
    let stream = addresses.iter().find_map(|address| TcpStream::connect_timeout(address, CONNECT_TIMEOUT).ok())?;
    stream.set_nodelay(true).ok()?;
    stream.set_nonblocking(true).ok()?;
    Some(stream)
}

/// A socket that hears that address alone.
fn open_udp(address: &SocketAddr) -> std::io::Result<UdpSocket> {
    let any = if address.is_ipv4() { SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)) } else { SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)) };
    let socket = UdpSocket::bind(any)?;
    socket.connect(address)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// The addresses to try over TCP, and who wants to know.
type Dial = (Vec<SocketAddr>, Sender<Option<TcpStream>>);

/// Asks every address of the robot at once over UDP, while `dialer` tries them over TCP. The first that
/// answers is it.
fn connect(robot: &RobotAddress, dialer: &Sender<Dial>) -> Result<Transport, Notice> {
    let addresses: Vec<_> = robot.host.to_socket_addrs().map_err(|_| Notice::CannotReach)?.collect();
    let mut probes: Vec<_> = if robot.scheme == Scheme::Tcp { Vec::new() } else { addresses.iter().filter_map(|address| open_udp(address).ok()).collect() };
    let mut dialed = (robot.scheme != Scheme::Udp).then(|| {
        let (answer, answers) = channel();
        // If the dialer is gone so is `answer`, which ends the wait.
        let _ = dialer.send((addresses, answer));
        answers
    });
    let mut input = vec![0; 64 * 1024];
    let (began, mut asked_at, mut notice) = (Instant::now(), None::<Instant>, Notice::CannotReach);
    loop {
        match dialed.as_ref().map(Receiver::try_recv) {
            Some(Ok(Some(stream))) => return Ok(Transport::Tcp(stream)),
            Some(Ok(None) | Err(TryRecvError::Disconnected)) => dialed = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        if began.elapsed() > CONNECT_TIMEOUT {
            probes.clear();
        }
        if dialed.is_none() && probes.is_empty() {
            return Err(notice);
        }
        let now = Instant::now();
        let asks = asked_at.is_none_or(|at| now - at >= PROBE_EVERY);
        let sent_at = if asks { now } else { asked_at.unwrap_or(now) };
        asked_at = Some(sent_at);
        let mut i = 0;
        while i < probes.len() {
            let asked = if asks { probes[i].send(&[]) } else { Ok(0) };
            match asked.and_then(|_| probes[i].recv(&mut input)) {
                Ok(len) if input[..len].starts_with(&FRAME) || input[..len].starts_with(&PART) => {
                    return Ok(Transport::Udp(UdpTransport::new(probes.swap_remove(i), input[..len].to_vec(), sent_at)));
                }
                Ok(0) => {}
                Ok(_) => notice = Notice::WrongProtocol,
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                // Nobody listens there, or there is no way to it.
                Err(_) => {
                    probes.swap_remove(i);
                    continue;
                }
            }
            i += 1;
        }
        std::thread::sleep(REST);
    }
}

/// Connects on a thread of its own each time it is asked, until nobody can ask any more. Another one
/// waits for TCP, which blocks.
fn connector(robot: RobotAddress) -> std::io::Result<(Sender<()>, Receiver<Result<Transport, Notice>>)> {
    let (dialer, dials) = channel::<Dial>();
    std::thread::Builder::new().name("duck-dial".into()).spawn(move || {
        for (addresses, answer) in dials {
            // Nobody waits for it any more if the robot has answered over UDP.
            let _ = answer.send(connect_tcp(&addresses));
        }
    })?;
    let (ask, asked) = channel();
    let (answer, answers) = channel();
    std::thread::Builder::new().name("duck-connect".into()).spawn(move || {
        while asked.recv().is_ok() && answer.send(connect(&robot, &dialer)).is_ok() {}
    })?;
    Ok((ask, answers))
}

/// How long the robot says that many samples.
fn takes(samples: usize) -> Duration {
    SPOKEN_TIME.mul_f64(samples as f64 / SPOKEN as f64)
}

/// Whether a message of this kind makes the robot move or push.
fn is_motion(of: u8) -> bool {
    matches!(of, kind::INIT | kind::ENABLE | kind::DRIVE | kind::HEAD | kind::BODY_POSE | kind::BEAK | kind::SKILL | kind::WAKE_SCAN)
}

impl Outbox {
    /// Drops the waiting frames of the kinds that `drops` picks. The frame that the socket already
    /// took a part of stays, as the stream would be lost without its rest.
    fn withdraw(&mut self, drops: impl Fn(u8) -> bool) {
        let mut at = self.begun;
        while at < self.bytes.len() {
            let end = self.frame_end(at);
            if at >= self.sent && drops(self.bytes[at + 3]) {
                self.bytes.drain(at..end);
            } else {
                at = end;
            }
        }
    }

    /// How many bytes the waiting frames of this kind carry, one that has left in part among them.
    fn carries(&self, of: u8) -> usize {
        let (mut at, mut bytes) = (self.begun, 0);
        while at < self.bytes.len() {
            let end = self.frame_end(at);
            if self.bytes[at + 3] == of {
                bytes += end - at - HEADER;
            }
            at = end;
        }
        bytes
    }

    /// Whether the socket took a part of a movement, but not all of it. Init moves nothing by itself.
    fn has_cut_motion(&self) -> bool {
        self.begun < self.sent && is_motion(self.bytes[self.begun + 3]) && self.bytes[self.begun + 3] != kind::INIT
    }

    /// Puts the message before everything that waits, which is dropped.
    pub fn push_urgent(&mut self, message: &Message) {
        self.withdraw(|_| true);
        self.push(message);
    }

    /// Tells the robot to stand still, and takes back what waits of the kinds that `drops` picks: it
    /// must not move the robot when the socket has room again.
    fn push_still(&mut self, drops: impl Fn(u8) -> bool) {
        self.withdraw(drops);
        self.push(&Message::Drive([0.; 3]));
    }
}

/// What is on its way to the robot on one connection.
#[derive(Default)]
struct Going {
    out: Outbox,
    /// The [`DuckSnapshot::session`] in which `out` was last looked through.
    session: u32,
    /// Since when the stick is held, and when a picture was last asked for.
    stick: Option<Instant>,
    asked: Option<Instant>,
    /// Pictures asked for that have neither come nor been refused.
    due: u8,
    /// When one was last refused.
    refused: Option<Instant>,
    /// How many Inits that count for [`Link::inits`] wait in `out`.
    inits: u32,
    /// The stop waits in `out`, or the rest of it.
    estop: bool,
    /// When a stop last left.
    estop_at: Option<Instant>,
    voice: Voice,
    /// The [`crate::daemon::Control::sound_from`] up to which the tune was cut off.
    sound_from: u64,
    /// The robot was told to open its microphone, down to the last byte, and has not been told to close it.
    listens: bool,
    /// What the word for the microphone says that is on its way. A stop can take that back.
    opens: bool,
    /// When that word was last given, and whether the link may lose it.
    listen_at: Option<Instant>,
    is_udp: bool,
}

/// What the robot is given to say on one connection.
#[derive(Default)]
struct Voice {
    /// The speech that is on its way, from the first sample that the socket may still give back, and how
    /// far of it is in [`Going::out`]. Where only a tune sounds it is silent, so it may be longer than what
    /// is `said`.
    pcm: Vec<i16>,
    at: usize,
    said: usize,
    /// The tune that sounds under it, from the same sample on, as far as it was fetched.
    under: Vec<i16>,
    /// When the robot has played all that was sent, and when the last speech in it ends.
    until: Option<Instant>,
    talks: Option<Instant>,
    /// The [`crate::daemon::Control::hushes`] that the robot knows of.
    hushes: u32,
    /// Something was sent since then.
    spoke: bool,
}

impl Voice {
    /// Whether it has something to say or is just saying it. A tune does not count.
    fn speaks(&self, now: Instant) -> bool {
        self.at < self.said || self.talks.is_some_and(|talks| talks > now)
    }

    /// More to say after all there was. Only once that is on its way.
    fn take_in(&mut self, pcm: Vec<i16>) {
        self.pcm.truncate(self.at);
        self.pcm.extend(pcm);
        self.said = self.pcm.len();
    }

    /// Drops what left for good: all but the last samples that were handed over.
    fn forget_sent(&mut self, waits: usize) {
        let gone = self.at.saturating_sub(waits);
        self.pcm.drain(..gone);
        self.under.drain(..gone);
        (self.at, self.said) = (self.at - gone, self.said.saturating_sub(gone));
    }

    /// Nothing of what waits is to sound.
    fn skip(&mut self) {
        self.pcm.truncate(self.at);
        self.under.truncate(self.at);
        (self.said, self.until, self.talks) = (self.at, None, None);
    }

    /// Nothing of the tune that waits is to sound. What is said goes on.
    fn cut_tune(&mut self) {
        self.under.truncate(self.at);
        self.pcm.truncate(self.said.max(self.at));
    }

    /// The next samples to hand over, if there are any. `tune` puts in what comes next of it.
    fn next_frame(&mut self, now: Instant, tune: impl FnOnce(&mut [i16]) -> usize) -> Option<Vec<i16>> {
        let (most, had) = (self.at + SPOKEN, self.under.len());
        if had < most {
            self.under.resize(most, 0);
            let count = tune(&mut self.under[had..]);
            self.under.truncate(had + count);
        }
        let end = most.min(self.said.max(self.under.len()));
        if end <= self.at {
            return None;
        }
        self.pcm.resize(self.pcm.len().max(end), 0);
        self.under.resize(self.under.len().max(end), 0);
        let frame = self.pcm[self.at..end].iter().zip(&self.under[self.at..end]).map(|(said, under)| said.saturating_add(*under)).collect();
        self.until = Some(self.until.map_or(now, |until| until.max(now)) + takes(end - self.at));
        if self.at < self.said {
            self.talks = self.until;
        }
        (self.at, self.spoke) = (end, true);
        Some(frame)
    }
}

/// How the robot answered when it was asked for pictures.
#[derive(Default)]
struct Answers {
    pictures: u8,
    refused: u8,
}

impl Going {
    /// Puts the stop before everything that waits, unless it is on its way already.
    fn push_stop(&mut self) {
        if !self.estop {
            self.out.push_urgent(&Message::EStop);
            (self.stick, self.inits, self.estop) = (None, 0, true);
        }
    }

    /// The operator took the stop back: it is not told any more, unless a part of it has left.
    fn drop_stop(&mut self) {
        self.out.withdraw(|of| of == kind::ESTOP);
        self.estop = self.out.begun < self.out.sent && self.out.bytes[self.out.begun + 3] == kind::ESTOP;
        self.inits = 0;
    }

    /// Takes back the speech that the socket has not begun to take, to be handed over again later.
    fn take_speech_back(&mut self) {
        let waits = self.out.carries(kind::SPEAKER);
        if waits == 0 {
            return;
        }
        self.out.withdraw(|of| of == kind::SPEAKER);
        let samples = (waits - self.out.carries(kind::SPEAKER)) / 2;
        let voice = &mut self.voice;
        voice.at = voice.at.saturating_sub(samples);
        voice.until = voice.until.and_then(|until| until.checked_sub(takes(samples)));
    }
}

/// What the link hands to the thread that decodes.
pub enum Seen {
    Still(Arrived),
    /// An H.264 picture, and the [`DuckSnapshot::session`] it came in. `follows`: the one that it builds on was
    /// handed over right before it.
    Film { frame: H264Frame, stamp: FrameStamp, session: u32, follows: bool },
}

/// The H.264 stream on one connection, as the link sees it.
#[derive(Default)]
struct Film {
    /// The robot may know it: it is there over UDP, and has not refused.
    may_ask: bool,
    /// When it was first asked for, and last.
    began: Option<Instant>,
    asked: Option<Instant>,
    /// When a picture last came.
    came: Option<Instant>,
    /// The last picture that came was handed over, and none was lost since.
    is_whole: bool,
    /// Pictures since then, and a second's count of them.
    counted: Option<(Instant, u32)>,
    fps: f32,
}

impl Film {
    fn runs(&self) -> bool {
        self.came.is_some_and(|at| at.elapsed() < PICTURE)
    }

    /// It comes, or may still begin to.
    fn is_due(&self) -> bool {
        self.runs() || self.began.is_none_or(|at| at.elapsed() < FILM_BEGINS)
    }

    fn take_in(&mut self) {
        let now = Instant::now();
        let fresh = self.runs();
        self.came = Some(now);
        let (since, count) = self.counted.filter(|_| fresh).unwrap_or((now, 0));
        let time = now - since;
        self.counted = Some(if time >= Duration::from_secs(1) {
            self.fps = count as f32 / time.as_secs_f32();
            (now, 1)
        } else {
            (since, count + 1)
        });
    }
}

/// Decodes H.264 into one picture that is used again and again.
#[derive(Default)]
struct FilmDecoder {
    decoder: Option<VideoStreamDecoder>,
    /// It had a key frame and everything since.
    runs: bool,
    /// What came out of the decoder; empty between calls.
    decoded: Vec<DecodedFrame>,
    /// Pictures in the decoder, by their time there, oldest first.
    inside: VecDeque<(i64, FrameStamp)>,
    pushed_at: Option<Instant>,
    picture: CameraFrame,
    /// Key frames since the last picture came out.
    blind_keys: u32,
}

impl FilmDecoder {
    /// Far more than any decoder keeps. Only stamps of pictures that never come out are dropped.
    const INSIDE: usize = 32;

    fn push(&mut self, frame: &H264Frame, stamp: FrameStamp, follows: bool, router: &mut FrameRouter) -> Result<(), String> {
        let is_key = frame.flags & 1 != 0;
        self.runs = is_key || self.runs && follows;
        if !self.runs {
            return Ok(());
        }
        self.blind_keys += u32::from(is_key);
        let decoder = match &mut self.decoder {
            Some(decoder) => decoder,
            none => none.insert(VideoStreamDecoder::new_low_latency(StreamVideoCodec::H264).map_err(|e| format!("{e:?}"))?),
        };
        // In 100 ns.
        let time = i64::from(frame.pts_ms) * 10_000;
        if self.inside.len() == Self::INSIDE {
            self.inside.pop_front();
        }
        self.inside.push_back((time, stamp));
        self.pushed_at = Some(Instant::now());
        let pushed = decoder.push_packet_into(&frame.annex_b, time, &mut self.decoded);
        self.finish(pushed.map_err(|e| format!("{e:?}")), router)
    }

    /// Whether a picture may still come out by itself.
    fn is_busy(&self) -> bool {
        !self.inside.is_empty() && self.pushed_at.is_some_and(|at| at.elapsed() < DECODED_WITHIN)
    }

    fn poll(&mut self, router: &mut FrameRouter) -> Result<(), String> {
        let Some(decoder) = &mut self.decoder else { return Ok(()) };
        let ready = decoder.ready_into(&mut self.decoded);
        self.finish(ready.map_err(|e| format!("{e:?}")), router)
    }

    /// Shows what came out. After an error it begins anew with the next key frame.
    fn finish(&mut self, mut result: Result<(), String>, router: &mut FrameRouter) -> Result<(), String> {
        let Some(decoder) = &mut self.decoder else { return result };
        for frame in self.decoded.drain(..) {
            let mut stamp = None;
            while let Some((_, its)) = self.inside.pop_front_if(|(time, _)| *time <= frame.pts_100ns) {
                stamp = Some(its);
            }
            let shown = show(&frame, stamp.unwrap_or_default(), &mut self.picture, router);
            decoder.recycle(frame.nv12);
            match shown {
                Ok(()) => self.blind_keys = 0,
                Err(why) => result = Err(why),
            }
        }
        self.runs &= !decoder.take_restart();
        if result.is_err() {
            (self.decoder, self.runs) = (None, false);
            self.inside.clear();
        }
        result
    }
}

fn show(frame: &DecodedFrame, stamp: FrameStamp, picture: &mut CameraFrame, router: &mut FrameRouter) -> Result<(), String> {
    let (Ok(width), Ok(height)) = (u16::try_from(frame.width), u16::try_from(frame.height)) else { return Err("too large".into()) };
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err("too large".into());
    }
    if !nv12_to_rgb8(&frame.nv12, frame.width, frame.height, frame.color, &mut picture.rgb) {
        return Err(format!("{width}x{height} in {} bytes", frame.nv12.len()));
    }
    (picture.width, picture.height) = (width, height);
    router.publish_raw(picture, stamp).map_err(|e| format!("{e:?}"))
}

/// Decodes until the link is gone. Of single pictures that came while it was busy only the last counts; of H.264 each
/// is decoded, as the next builds on it. `films`: whether this machine decodes H.264, as far as it has shown.
pub fn watch(mut router: FrameRouter, arrivals: Receiver<Seen>, films: &AtomicBool) {
    films.store(VideoStreamDecoder::decodes(StreamVideoCodec::H264), Ordering::Release);
    let (mut film, mut fails) = (FilmDecoder::default(), false);
    loop {
        let wait = if film.is_busy() { DECODED_POLL } else { Duration::MAX };
        let first = match arrivals.recv_timeout(wait) {
            Ok(first) => Some(first),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let (mut still, mut result) = (None, Ok(()));
        if first.is_none() {
            result = film.poll(&mut router);
        }
        for seen in first.into_iter().chain(arrivals.try_iter()) {
            match seen {
                Seen::Still(Arrived::Gone) => {
                    router.forget();
                    (film, still) = (FilmDecoder::default(), None);
                }
                Seen::Still(picture) => still = Some(picture),
                Seen::Film { frame, stamp, session, follows } => {
                    router.session = session;
                    result = result.and(film.push(&frame, stamp, follows, &mut router));
                }
            }
        }
        let shown = match still {
            Some(Arrived::Video(video, session)) => {
                router.session = session;
                router.publish_video(video)
            }
            Some(Arrived::Raw(frame, stamp, session)) => {
                router.session = session;
                router.publish_raw(&frame, stamp)
            }
            Some(Arrived::Gone) | None => Ok(()),
        };
        if film.blind_keys >= BLIND_KEYS && films.swap(false, Ordering::AcqRel) {
            log!("duck: this machine does not decode the robot's H.264, so it is asked for single pictures");
        }
        let result = result.and(shown.map_err(|e| format!("{e:?}")));
        // Once, not 30 times a second.
        if let (Err(why), false) = (&result, fails) {
            log!("duck: a picture is left out: {why}");
        }
        fails = result.is_err();
    }
}

/// How far the operator's stop is with the robot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    None,
    /// The socket has not taken all of it, or there is no link. What the robot tells is no answer yet.
    Owed,
    /// The socket took it; the robot has not said that it stopped.
    Told,
    Holds,
    /// The socket took an Init; the robot has not said that it left the stop.
    Leaving,
}

struct Link {
    ends: Ends,
    twin: Twin,
    snapshot: DuckSnapshot,
    /// Where pictures go to be decoded, and whether H.264 is decoded there.
    video: SyncSender<Seen>,
    films: Arc<AtomicBool>,
    film: Film,
    /// There was no room yet to say there that the duck is gone.
    owes_gone: bool,
    /// The robot streams video.
    streams: bool,
    began: Instant,
    stop: Stop,
    /// The Inits sent since the last stop that the robot did not refuse, also after it looked as if
    /// it had left the stop. When it has refused them all, the stop is back.
    inits: u32,
    /// When the robot last told its state on this connection.
    state_at: Option<Instant>,
    /// When sound of its microphone last came on this connection, wanted or not.
    mic_at: Option<Instant>,
    /// For each lamp command that the robot may still refuse, oldest first: the colour before it, and
    /// when it was asked for. A refusal does not say which one it means, so it counts for the newest.
    lamps: Vec<([u8; 3], Instant)>,
    /// On this connection the robot said that it does not play sound, and that it hears nothing.
    is_mute: bool,
    is_deaf: bool,
    lifts: Lifts,
}

/// How far the torso of the twin, which stands on the floor, is above where odometry has it, m, in the robot's last
/// states, oldest first, each with where odometry has the camera. A picture comes later than the state it was taken
/// in, and its clock is the robot's: its own pose tells which one that was.
#[derive(Default)]
struct Lifts(VecDeque<(CameraPose, f32)>);

impl Lifts {
    /// Over a second of states, 50 of which come in one.
    const KEPT: usize = 64;
    /// A turn of the camera counts as much as a way of this length, m.
    const TURN_M: f32 = 0.1;

    fn push(&mut self, mut camera: CameraPose, lift_m: f32) {
        camera.position_m[2] -= lift_m;
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back((camera, lift_m));
    }

    /// The lift when the camera was there by odometry: between the two states that it passed there.
    fn of(&self, camera: &CameraPose) -> Option<f32> {
        // From the camera to where it was in a state.
        let way = |kept: &CameraPose| -> [f32; 7] {
            // A quaternion and its negative are the same turn.
            let sign = if (0..4).map(|i| camera.quat_wxyz[i] * kept.quat_wxyz[i]).sum::<f32>() < 0. { -1. } else { 1. };
            std::array::from_fn(|i| if i < 3 { kept.position_m[i] - camera.position_m[i] } else { (sign * kept.quat_wxyz[i - 3] - camera.quat_wxyz[i - 3]) * Self::TURN_M })
        };
        let dot = |a: &[f32; 7], b: &[f32; 7]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let (mut lift_m, mut least) = (self.0.back()?.1, f32::INFINITY);
        let mut newer = None;
        for (kept, lift) in self.0.iter().rev() {
            let here = way(kept);
            let (next, next_lift) = newer.replace((here, *lift)).unwrap_or((here, *lift));
            let step: [f32; 7] = std::array::from_fn(|i| next[i] - here[i]);
            let length = dot(&step, &step);
            let part = if length > 0. { (-dot(&here, &step) / length).clamp(0., 1.) } else { 0. };
            let off: [f32; 7] = std::array::from_fn(|i| here[i] + step[i] * part);
            let off = dot(&off, &off);
            // Of two that are as near, to a few hundredths of a mm, the newer one counts.
            if off + 1e-9 < least {
                (lift_m, least) = (lift + (next_lift - lift) * part, off);
            }
        }
        Some(lift_m)
    }
}

impl Link {
    fn new(ends: Ends, video: SyncSender<Seen>, films: Arc<AtomicBool>) -> Self {
        Self { ends, twin: Twin::new(), snapshot: DuckSnapshot::new(DuckSource::LiveLink), video, films, film: Film::default(), owes_gone: false, streams: false, began: Instant::now(), stop: Stop::None, inits: 0, state_at: None, mic_at: None, lamps: Vec::new(), is_mute: false, is_deaf: false, lifts: Lifts::default() }
    }

    fn publish(&mut self) {
        self.snapshot.step += 1;
        self.ends.snapshots.publish(self.snapshot);
    }

    /// The robot does not answer, or not any more.
    fn tell(&mut self, notice: Notice) {
        let s = &mut self.snapshot;
        (s.notice, s.connected) = (notice, false);
        (s.body_imu.orientation_us, s.body_imu.gyro_us) = (None, None);
        s.forget_tof();
        s.face_reflex = None;
        (s.has_speaker, s.has_mic, s.mic_channels) = (false, false, 0);
        self.owes_gone = true;
        self.tell_gone();
        self.publish();
    }

    /// Says that the duck is gone, if that is still to be said. Returns whether pictures may follow.
    fn tell_gone(&mut self) -> bool {
        self.owes_gone = self.owes_gone && matches!(self.video.try_send(Seen::Still(Arrived::Gone)), Err(TrySendError::Full(_)));
        !self.owes_gone
    }

    /// If the last ones are still being decoded this one is left out; the next is newer anyway. Returns whether it
    /// was handed over.
    fn show(&mut self, picture: Seen) -> bool {
        self.tell_gone() && self.video.try_send(picture).is_ok()
    }

    fn hear(&mut self, pcm: Vec<i16>, channels: u8) {
        self.snapshot.mic_channels = channels;
        let _ = self.ends.feed.push(Feed::Mic { pcm, channels, at: Instant::now() });
    }

    fn set_stop(&mut self, stop: Stop) {
        self.stop = stop;
        if stop == Stop::Owed {
            self.inits = 0;
        }
        let shown = match stop {
            Stop::None => OperatorStop::None,
            Stop::Owed => OperatorStop::Unsent,
            Stop::Told => OperatorStop::Unconfirmed,
            Stop::Holds | Stop::Leaving => OperatorStop::Holds,
        };
        if self.snapshot.operator_stop != shown {
            self.snapshot.operator_stop = shown;
            self.snapshot.stop = (stop != Stop::None).then_some(StopCause::Requested);
            self.publish();
        }
    }

    /// Takes the stop that the operator asked for since the last look, or took back.
    fn take_stop(&mut self) {
        if self.ends.take_emergency_stop() {
            self.set_stop(Stop::Owed);
        }
        if self.ends.take_clear_stop() {
            // No Init that is refused later brings it back.
            self.inits = 0;
            self.set_stop(Stop::None);
        }
    }

    /// Whether the robot last told that it is stopped.
    fn is_stopped(&self) -> bool {
        self.snapshot.mode == DuckMode::EmergencyStop || self.snapshot.limp
    }

    fn is_fresh(&self) -> bool {
        self.state_at.is_some_and(|at| at.elapsed() < FRESH)
    }

    /// Whether the robot was never away since that session began.
    fn is_current(&self, session: u32) -> bool {
        session == self.snapshot.session && self.snapshot.connected && self.is_fresh()
    }

    /// Whether the stick may drive the robot now.
    fn drives(&self, stick: &Stick) -> bool {
        self.is_current(stick.session) && self.stop == Stop::None && stick.at.elapsed() < STICK
    }

    /// What goes out for a command, if anything does.
    fn command(&mut self, command: UiCmd) -> Option<Message> {
        // A bridge from before there was this message would end the connection.
        if command.unscoped() == UiCmd::WakeScan && self.snapshot.is_bridge {
            return None;
        }
        // Nor does Init count before the robot has the stop and says so.
        if self.stop != Stop::None && command.moves() || command == UiCmd::Init && matches!(self.stop, Stop::Owed | Stop::Told) {
            self.snapshot.notice = Notice::Stopped;
            self.publish();
            return None;
        }
        let message = message(command)?;
        self.snapshot.notice = Notice::None;
        if let UiCmd::Flashlight(rgb) = command {
            self.lamps.retain(|(_, at)| at.elapsed() <= REFUSED_WITHIN);
            self.lamps.push((std::mem::replace(&mut self.snapshot.flashlight_rgb, rgb), Instant::now()));
        }
        Some(message)
    }

    /// Drops what the robot shall not say any more, and tells it.
    fn hush(&mut self, going: &mut Going) {
        let hushes = self.ends.control.hushes.load(Ordering::Acquire);
        if going.voice.hushes != hushes {
            going.out.withdraw(|of| of == kind::SPEAKER);
            if going.voice.spoke {
                going.out.push(&Message::HushSpeaker);
            }
            going.voice = Voice { hushes, ..Voice::default() };
        }
        let sound_from = self.ends.control.sound_from.load(Ordering::Acquire);
        if going.sound_from != sound_from {
            going.sound_from = sound_from;
            going.take_speech_back();
            going.voice.cut_tune();
            let now = Instant::now();
            // Into what it says the last moment of a tune may sound.
            if going.voice.until.is_some_and(|until| until > now) && !going.voice.speaks(now) {
                going.out.push(&Message::HushSpeaker);
                (going.voice.until, going.voice.spoke) = (None, false);
            }
        }
    }

    /// Hands over as much speech as the robot needs for the next moment, and what sounds under it. `sings`: a
    /// tune may sound now.
    fn speak(&mut self, going: &mut Going, sings: bool) {
        let now = Instant::now();
        let can = self.snapshot.has_speaker && self.is_fresh() && self.stop != Stop::Owed;
        if !can {
            self.ends.forget_sound();
            going.voice.skip();
        }
        while !can || going.voice.until.is_none_or(|until| until < now + SPEECH_AHEAD) {
            if going.voice.at >= going.voice.said {
                // What has not left yet may still come back.
                let waits = going.out.carries(kind::SPEAKER) / 2;
                going.voice.forget_sent(waits);
                if let Some((hushes, pcm)) = self.ends.speech.pop() {
                    // It may be from after a hush that was not seen yet.
                    if hushes != going.voice.hushes {
                        self.hush(going);
                    }
                    if can && hushes == going.voice.hushes {
                        going.voice.take_in(pcm);
                    }
                    continue;
                }
            }
            if !can {
                break;
            }
            let Some(frame) = going.voice.next_frame(now, |room| if sings { self.ends.take_sound(room) } else { 0 }) else { break };
            going.out.push(&Message::Speaker24k(frame));
        }
        let speaks = going.voice.speaks(now);
        if speaks || self.ends.speech.is_empty() {
            self.ends.control.speaks.store(speaks, Ordering::Release);
        }
    }

    /// Whether the robot has had time to open its microphone, or to close it, and did not. The word may have been
    /// lost, or the robot closed the microphone by itself. To say it again changes nothing for one that obeyed.
    fn ignores_listen(&self, going: &Going, listens: bool) -> bool {
        let came_within = |time| self.mic_at.is_some_and(|at| at.elapsed() < time);
        self.snapshot.connected && self.snapshot.has_mic
            && going.listen_at.is_none_or(|at| at.elapsed() >= LISTEN_AGAIN)
            && if listens { !came_within(LISTEN_AGAIN) } else { came_within(MIC_RESTS) }
    }

    /// Opens or closes the robot's microphone when that is wanted. Call it while nothing waits in the socket.
    fn listen(&mut self, going: &mut Going) {
        // While the robot is silent nobody knows what it has, but one that was opened is open still.
        let has_mic = self.snapshot.has_mic || going.listens && !self.snapshot.connected;
        let listens = has_mic && self.ends.control.listens.load(Ordering::Acquire);
        if listens != going.listens || going.is_udp && self.ignores_listen(going, listens) {
            (going.opens, going.listen_at) = (listens, Some(Instant::now()));
            going.out.push(&Message::Listen(listens));
        }
        if !listens && self.snapshot.mic_channels != 0 {
            self.snapshot.mic_channels = 0;
            self.publish();
        }
    }

    /// Hands the socket what the operator asked for, a stop first. Returns whether it took any. An error
    /// ends the connection, also where only that keeps an old movement from the robot.
    fn send(&mut self, going: &mut Going, to: &mut impl Write) -> std::io::Result<bool> {
        self.take_stop();
        // Speech makes room when the socket is full: nothing waits for its frames.
        going.take_speech_back();
        match self.stop {
            Stop::Owed => going.push_stop(),
            Stop::None if going.estop => going.drop_stop(),
            _ => {}
        }
        self.hush(going);
        let has_room = going.out.bytes.len() == going.out.sent;
        // While the socket is full commands wait in their ring, where a drive grows old and a stop
        // can still overtake them. But a drive that waits here must hear that the stick was let go, and
        // what was asked of a robot that has gone silent must not wait there until it is back.
        // One that is back already was silent too: of what came before its new session nothing moves it.
        let same = self.is_fresh() && going.session == self.snapshot.session;
        if !same && self.stop == Stop::None && going.out.has_cut_motion() {
            return Err(ErrorKind::TimedOut.into());
        }
        if !same || self.stop != Stop::None {
            if going.stick.take().is_some() {
                going.out.push_still(|of| of == kind::DRIVE);
            }
            // Of the drives only the word to stand still is left. Init moves nothing by itself, and is counted.
            going.out.withdraw(|of| is_motion(of) && !matches!(of, kind::DRIVE | kind::INIT));
        }
        if self.is_fresh() {
            going.session = self.snapshot.session;
        }
        while going.out.is_empty() || going.stick.is_some() || !same {
            let Some(command) = self.ends.commands.pop() else { break };
            match command {
                UiCmd::Drive(held) if command.moves() => {
                    if !self.drives(&held) {
                        continue;
                    }
                    going.stick = Some(held.at);
                }
                UiCmd::Drive(_) => going.stick = None,
                // During a stop one of this session is refused below, where the operator is told why.
                UiCmd::Scoped(session, _) if self.is_current(session) => {}
                UiCmd::Scoped(..) => continue,
                // One without a session may be from before.
                _ if command.moves() && !same => continue,
                _ => {}
            }
            if let Some(message) = self.command(command) {
                // One that had no stop to take back brings none when it is refused.
                if message == Message::Init && (self.stop != Stop::None || self.inits > 0) {
                    going.inits += 1;
                }
                if message.kind() == kind::DRIVE {
                    going.out.withdraw(|of| of == kind::DRIVE);
                }
                going.out.push(&message);
            }
        }
        if going.stick.is_some_and(|since| since.elapsed() > STICK) {
            going.stick = None;
            // A skill or a pose that waits was asked for with a click of its own, and stays.
            going.out.push_still(|of| of == kind::DRIVE);
        }
        if going.asked.is_none_or(|at| at.elapsed() > PICTURE) {
            going.due = 0;
        }
        // Of a video the next picture is on its way while one arrives.
        let rests = going.refused.is_some_and(|at| at.elapsed() < REFUSED);
        let has_film = self.film.may_ask && !self.snapshot.is_bridge && self.films.load(Ordering::Acquire);
        let film_due = has_film && self.film.is_due();
        if self.snapshot.connected && going.out.is_empty() && has_film && self.film.asked.is_none_or(|at| at.elapsed() >= if film_due { FILM_AGAIN } else { FILM_RETRY }) {
            let now = Instant::now();
            self.film.asked = Some(now);
            self.film.began.get_or_insert(now);
            going.out.push(&Message::RequestH264);
        }
        if self.snapshot.connected && going.out.is_empty() && !film_due && !rests && going.due < if self.streams { 2 } else { 1 } {
            (going.asked, going.due) = (Some(Instant::now()), going.due + 1);
            going.out.push(&if self.streams { Message::RequestVideo } else { Message::RequestCamera });
        }
        // A tune does not go on by itself after a stop, or when the robot is back.
        let sings = same && self.stop == Stop::None;
        if !sings {
            self.ends.forget_sound();
            going.voice.cut_tune();
        }
        if has_room {
            self.listen(going);
            self.speak(going, sings);
        }
        // What has left whole can be answered, also while a frame behind it waits.
        let (mut told, mut inits) = (false, 0);
        let wrote = going.out.flush(to, |of| match of {
            kind::ESTOP => (going.estop, told) = (false, true),
            kind::LISTEN => going.listens = going.opens,
            kind::INIT if going.inits > 0 => (going.inits, inits) = (going.inits - 1, inits + 1),
            _ => {}
        });
        if told {
            going.estop_at = Some(Instant::now());
        }
        self.inits += inits;
        match self.stop {
            Stop::Owed if told => self.set_stop(Stop::Told),
            Stop::Holds if inits > 0 => self.set_stop(Stop::Leaving),
            _ => {}
        }
        wrote
    }

    /// One connection, from its first byte to its end, and what to say about that end.
    fn session(&mut self, mut stream: Transport) -> Notice {
        self.ends.forget_commands();
        (self.state_at, self.mic_at, self.inits) = (None, None, 0);
        // What an earlier connection was asked for is not refused on this one.
        self.lamps.clear();
        self.lifts.0.clear();
        (self.is_mute, self.is_deaf) = (false, false);
        self.film = Film { may_ask: matches!(stream, Transport::Udp(_)), ..Film::default() };
        while self.ends.speech.pop().is_some() {}
        let mut reader = FrameReader::default();
        let mut input = vec![0; 64 * 1024];
        let mut going = Going { is_udp: matches!(stream, Transport::Udp(_)), ..Going::default() };
        going.voice.hushes = self.ends.control.hushes.load(Ordering::Acquire);
        let began = Instant::now();
        let notice = loop {
            // Before anything more is sent: what waits must not move the robot now.
            if self.ends.must_quit() {
                break Notice::None;
            }
            if matches!(stream, Transport::Udp(_)) && self.stop == Stop::Told && going.estop_at.is_none_or(|at| at.elapsed() >= ESTOP_AGAIN) {
                going.push_stop();
            }
            let Ok(wrote) = self.send(&mut going, &mut stream) else { break Notice::LinkLost };
            if let Transport::Udp(link) = &mut stream {
                if link.keep_alive().is_err() {
                    break Notice::LinkLost;
                }
            }
            let heard = match stream.hear(&mut input, &mut reader) {
                Ok(Heard::End) | Err(_) => break Notice::LinkLost,
                Ok(heard) => heard == Heard::Bytes,
            };
            if let Transport::Udp(link) = &mut stream {
                self.film.is_whole &= !std::mem::take(&mut link.parts.has_gap);
            }
            match self.take_messages(&mut reader) {
                Ok(answers) => {
                    going.due = going.due.saturating_sub(answers.pictures).saturating_sub(answers.refused);
                    if answers.refused > 0 {
                        going.refused = Some(Instant::now());
                    }
                }
                Err(_) => break Notice::WrongProtocol,
            }
            self.tell_gone();
            if self.state_at.unwrap_or(began).elapsed() > SILENCE {
                break Notice::LinkLost;
            }
            if self.snapshot.connected && !self.is_fresh() {
                self.tell(Notice::NoState);
            }
            if !(wrote || heard) {
                std::thread::sleep(REST);
            }
        };
        self.ends.control.speaks.store(false, Ordering::Release);
        match stream {
            Transport::Tcp(stream) => self.farewell(stream, going),
            Transport::Udp(link) => self.farewell_udp(link, going),
        }
        // A stop without an answer may not have reached the robot. An Init may have: `Leaving` stays,
        // so that a robot found standing on the next link is not stopped for having obeyed it.
        if self.stop == Stop::Told {
            self.set_stop(Stop::Owed);
        }
        notice
    }

    /// What is still to be sent at the end, and the last word in it: to stand still, or to stop if that is
    /// what the robot was last asked. `None` if nothing may follow.
    fn last_words(&mut self, mut going: Going) -> Option<(Outbox, Message)> {
        self.take_stop();
        going.out.withdraw(|of| of == kind::SPEAKER);
        if matches!(self.stop, Stop::Owed | Stop::Told) {
            going.push_stop();
            return Some((going.out, Message::EStop));
        }
        if going.out.has_cut_motion() {
            // Any more bytes would complete it. The robot stops by itself when the link ends.
            return None;
        }
        going.out.push_still(is_motion);
        Some((going.out, Message::Drive([0.; 3])))
    }

    /// Says the last word a few times, as each may get lost. An error may be about an earlier datagram, so it
    /// ends nothing.
    fn farewell_udp(&mut self, mut link: UdpTransport, going: Going) {
        let Some((mut out, last)) = self.last_words(going) else { return };
        for i in 0..LAST_WORDS {
            if i > 0 {
                std::thread::sleep(LAST_WORDS_APART);
                if out.is_empty() {
                    out.push(&last);
                }
            }
            let _ = out.flush(&mut link, |_| {});
        }
    }

    /// Leaves the robot standing, or stopped if that is what it was last asked. It may still hear
    /// this when it is not heard any more.
    fn farewell(&mut self, mut stream: TcpStream, going: Going) {
        let Some((mut out, _)) = self.last_words(going) else { return };
        let since = Instant::now();
        let mut ended = false;
        let mut input = [0; 4096];
        while since.elapsed() < FAREWELL {
            if !out.is_empty() {
                if out.flush(&mut stream, |_| {}).is_err() {
                    return;
                }
                if out.is_empty() {
                    let _ = stream.shutdown(Shutdown::Write);
                }
            }
            // Closing a socket with something unread in it can take back what was sent last. So read
            // until the robot closes its end.
            while !ended && since.elapsed() < FAREWELL {
                let Ok(len) = stream.read(&mut input) else { break };
                ended = len == 0;
            }
            if ended && out.is_empty() {
                return;
            }
            std::thread::sleep(REST);
        }
    }

    /// What was among them for the pictures that were asked for.
    fn take_messages(&mut self, reader: &mut FrameReader) -> Result<Answers, LinkError> {
        let (mut news, mut answers) = (false, Answers::default());
        while let Some(message) = reader.next()? {
            news = true;
            if matches!(message, Message::Mic16k(_) | Message::Mic { .. }) {
                self.mic_at = Some(Instant::now());
            }
            match message {
                Message::State(state) => {
                    // It may be back before anybody saw that it was silent.
                    let was_silent = self.state_at.is_some_and(|at| at.elapsed() >= FRESH);
                    (self.state_at, self.streams) = (Some(Instant::now()), state.streams_video);
                    if !self.snapshot.connected || was_silent {
                        self.snapshot.connected = true;
                        // Whoever held the stick before this has to press it again.
                        self.snapshot.session = self.snapshot.session.wrapping_add(1).max(1);
                        self.snapshot.forget_tof();
                        self.snapshot.face_reflex = None;
                    }
                    if matches!(self.snapshot.notice, Notice::Connecting | Notice::CannotReach | Notice::LinkLost | Notice::NoState) {
                        self.snapshot.notice = Notice::None;
                    }
                    take_state(&state, self.began.elapsed().as_micros() as u64, &mut self.twin, &mut self.snapshot);
                    // MakepadOS does not count them.
                    if state.telemetry.camera_fps == 0. && self.film.runs() {
                        self.snapshot.telemetry.camera_fps = self.film.fps;
                    }
                    self.lifts.push(stock_camera(&self.snapshot.link_poses[HEAD_LINK]), self.snapshot.link_poses[0].pos[2] as f32 - state.position_m[2]);
                    (self.snapshot.has_speaker, self.snapshot.has_mic) = (state.has_speaker && !self.is_mute, state.offers_mic && !self.is_deaf);
                    self.snapshot.is_bridge = state.is_bridge;
                    match self.stop {
                        Stop::Told if self.is_stopped() => self.set_stop(Stop::Holds),
                        // Somebody else got it up, so it is stopped again.
                        Stop::Holds if !self.is_stopped() => self.set_stop(Stop::Owed),
                        Stop::Leaving if !self.is_stopped() => self.set_stop(Stop::None),
                        _ => {}
                    }
                }
                Message::Tof(frame) => self.snapshot.set_tof(&frame, self.snapshot.link_poses[HEAD_LINK]),
                // One that comes late, after the robot fell silent, tells nothing of now.
                Message::FaceReflex(reflex) => if self.snapshot.connected { self.snapshot.face_reflex = Some(reflex) },
                Message::Video(mut frame) => {
                    answers.pictures = answers.pictures.saturating_add(1);
                    if frame.stamp.tof.is_none() {
                        frame.stamp.tof = stamp_from(&self.snapshot, 0).tof;
                    }
                    // Odometry's height drifts. The map's floor is where the twin's feet are.
                    if let Some(pose) = &mut frame.stamp.pose {
                        pose.camera.position_m[2] += self.lifts.of(&pose.camera).unwrap_or(0.);
                    }
                    self.show(Seen::Still(Arrived::Video(frame, self.snapshot.session)));
                }
                Message::Camera(frame) => {
                    answers.pictures = answers.pictures.saturating_add(1);
                    let stamp = stamp_from(&self.snapshot, self.began.elapsed().as_millis() as u64);
                    self.show(Seen::Still(Arrived::Raw(frame, stamp, self.snapshot.session)));
                }
                Message::H264(frame) => {
                    self.film.take_in();
                    let (stamp, follows) = (stamp_from(&self.snapshot, u64::from(frame.pts_ms)), self.film.is_whole);
                    self.film.is_whole = self.show(Seen::Film { frame, stamp, session: self.snapshot.session, follows });
                }
                Message::Mic16k(pcm) => self.hear(pcm, 1),
                // Some is still on its way when it is closed.
                Message::Mic { channels, pcm } if self.ends.control.listens.load(Ordering::Acquire) => self.hear(pcm, channels),
                // Nobody asked for that by hand. The sound then goes another way.
                Message::Refused(kind::SPEAKER) => (self.is_mute, self.snapshot.has_speaker) = (true, false),
                Message::Refused(kind::LISTEN) => (self.is_deaf, self.snapshot.has_mic, self.snapshot.mic_channels) = (true, false, 0),
                // Nor for these: a robot without a camera or encoder is well, and what it does object to must stay readable.
                Message::Refused(kind::REQUEST_CAMERA | kind::REQUEST_VIDEO) => answers.refused = answers.refused.saturating_add(1),
                // It is asked for single pictures instead.
                Message::Refused(kind::REQUEST_H264) => self.film.may_ask = false,
                // Nobody asked for that by hand either. It has no eyes yet, or something else to do.
                Message::Refused(kind::WAKE_SCAN) => {}
                Message::Refused(refused) => {
                    self.snapshot.notice = Notice::Refused(refused);
                    if let Some((before, _)) = self.lamps.pop_if(|_| refused == kind::FLASHLIGHT) {
                        self.snapshot.flashlight_rgb = before;
                    }
                    if refused == kind::INIT && self.inits > 0 {
                        self.inits -= 1;
                        // Another one may still take the stop back.
                        if self.inits == 0 {
                            self.set_stop(if self.is_stopped() { Stop::Holds } else { Stop::Owed });
                        }
                    }
                }
                // A driver's messages mean nothing from a duck.
                _ => {}
            }
        }
        if news {
            self.publish();
        }
        Ok(answers)
    }
}

/// `host`: what [`RobotAddress::parse`] takes. `video` and `films`: see [`watch`].
pub fn run(host: String, ends: Ends, video: SyncSender<Seen>, films: Arc<AtomicBool>) {
    let mut link = Link::new(ends, video, films);
    // Standing, until the robot tells how it is.
    link.twin.place(&mut link.snapshot);
    let mut wait = RETRY_FIRST;
    link.tell(Notice::Connecting);
    let Some(Ok((ask, answers))) = RobotAddress::parse(&host).map(connector) else { return link.tell(Notice::CannotReach) };
    while !link.ends.must_quit() && ask.send(()).is_ok() {
        let stream = loop {
            match answers.try_recv() {
                Ok(stream) => break stream,
                Err(TryRecvError::Disconnected) => break Err(Notice::CannotReach),
                Err(TryRecvError::Empty) => {}
            }
            // The connector lets go of a connection that comes too late.
            if link.ends.must_quit() {
                return;
            }
            link.take_stop();
            std::thread::sleep(REST);
        };
        let notice = match stream {
            Ok(stream) => {
                let sessions = link.snapshot.session;
                let notice = link.session(stream);
                if link.snapshot.session != sessions {
                    wait = RETRY_FIRST;
                }
                notice
            }
            Err(notice) => notice,
        };
        link.tell(notice);
        let since = Instant::now();
        while since.elapsed() < wait && !link.ends.must_quit() {
            link.take_stop();
            link.tell_gone();
            std::thread::sleep(REST * 5);
        }
        wait = (wait * 2).min(RETRY_MOST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::tof::place;
    use crate::daemon::{channels, Worker};
    use crate::link::{FaceReflexState, PoseSample, ReflexPhase, SkillRequest, TofFrame, VideoFrame, SERVOS, TOF_ZONES};
    use crate::types::{Motion, TOF_NO_TARGET, TOF_VALID};
    use fab_microduck::sim::LinkPose;
    use std::net::TcpListener;
    use std::sync::mpsc::sync_channel;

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
            assert!(message.encode_into(&mut out));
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

    /// Tells its state every 10 ms while `check` has no answer for the messages it gets.
    fn converse<T>(robot: &mut Robot, state: RobotState, mut check: impl FnMut(&Message) -> Option<T>) -> T {
        let since = Instant::now();
        robot.stream.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
        let mut input = [0; 4096];
        let answer = loop {
            assert!(since.elapsed() < Duration::from_secs(5));
            robot.say(Message::State(state));
            if let Ok(len) = robot.stream.read(&mut input) {
                assert!(len > 0, "the link closed");
                robot.reader.push(&input[..len]);
            }
            if let Some(answer) = std::iter::from_fn(|| robot.reader.next().unwrap()).find_map(|message| check(&message)) {
                break answer;
            }
        };
        robot.stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        answer
    }

    fn speak(worker: &mut Worker, pcm: Vec<i16>) -> Result<(), Vec<i16>> {
        let duck = *worker.latest();
        worker.speak(pcm, &duck)
    }

    fn standing() -> RobotState {
        RobotState { mode: WireMode::Stand, quat_wxyz: [1., 0., 0., 0.], ..Default::default() }
    }

    fn stopped() -> RobotState {
        RobotState { mode: WireMode::EmergencyStop, limp: true, ..standing() }
    }

    fn stick(worker: &mut Worker) -> UiCmd {
        UiCmd::Drive(Stick::now([0.1, 0., 0.], worker.latest().session))
    }

    fn start() -> (TcpListener, Worker, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (worker, ends) = channels(DuckSource::LiveLink);
        (listener, worker, std::thread::spawn(move || run(host, ends, sync_channel(2).0, Arc::default())))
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
        let (video, arrivals) = sync_channel(2);
        let thread = std::thread::spawn(move || run(host, ends, video, Arc::default()));
        let mut robot = Robot::meet(&listener);
        let first = robot.hear(|message| Some(message.clone()));
        assert_eq!(first, Message::EStop);

        // It never says that it stopped, so the stop holds until Init, and Init until it says it left.
        robot.say(Message::State(standing()));
        assert_eq!(wait_for(&mut worker, |s| s.connected).operator_stop, OperatorStop::Unconfirmed);
        robot.say(Message::State(stopped()));
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::Holds);
        worker.send(UiCmd::Init);
        // One picture at a time is asked for, here or after this.
        let mut asked = false;
        robot.hear(|message| {
            asked |= *message == Message::RequestCamera;
            (*message == Message::Init).then_some(())
        });

        let mut state = RobotState { battery_v: 7.2, ..standing() };
        state.joints_rad[..JOINTS].copy_from_slice(&fab_microduck::policy_set::JointAxisMap::real_hardware().standing_pose());
        (state.velocities_rad_s[4], state.telemetry.impact_guard[7]) = (0.5, 2);
        state.telemetry.policy_mode.set("held");
        state.telemetry.policy_model.set("velstand.onnx");
        state.currents_ma = [100.; SERVOS];
        robot.say(Message::State(state));
        robot.say(Message::Refused(kind::HEAD));
        let shown = wait_for(&mut worker, |s| s.notice == Notice::Refused(kind::HEAD));
        assert!(shown.connected && shown.mode == DuckMode::Stand && shown.battery_v == 7.2);
        assert_eq!((shown.operator_stop, shown.stop), (OperatorStop::None, None));
        assert!(shown.body_imu.orientation_us.is_some() && shown.head_imu.orientation_us.is_none(), "the horizon shows what is measured");
        assert!((shown.servo_health[3].torque_nm - 0.0354).abs() < 1e-4);
        assert_eq!((shown.telemetry, shown.current_ma, shown.servo_health[4].vel_rad_s), (state.telemetry, state.currents_ma, 0.5));
        assert!(shown.is_stock_body);
        let sole = shown.foot_contacts.iter().map(|foot| foot.point[2]).fold(f64::MAX, f64::min);
        assert!(sole.abs() < 1e-6 && shown.link_poses[0].pos[2] > 0.08, "it stands on the floor");

        if !asked {
            converse(&mut robot, state, |message| (*message == Message::RequestCamera).then_some(()));
        }
        robot.say(Message::Camera(CameraFrame { width: 1, height: 1, rgb: vec![1, 2, 3] }));
        robot.hear(|message| (*message == Message::RequestCamera).then_some(()));
        let picture = std::iter::from_fn(|| arrivals.recv_timeout(Duration::from_secs(5)).ok()).find_map(|arrived| if let Seen::Still(Arrived::Raw(frame, stamp, _)) = arrived { Some((frame, stamp)) } else { None });
        let (frame, stamp) = picture.unwrap();
        assert!(frame.rgb == [1, 2, 3] && stamp.pose.is_some());

        // As soon as it says that it streams video it is asked for that, two at a time and no more.
        state.streams_video = true;
        let mut asked = 0;
        let since = Instant::now();
        converse(&mut robot, state, |message| {
            asked += u8::from(*message == Message::RequestVideo);
            (since.elapsed() > PICTURE / 4).then_some(())
        });
        assert!((1..=2).contains(&asked), "{asked}");
        let stamp = FrameStamp { timestamp_ms: 77, ..Default::default() };
        robot.say(Message::Video(VideoFrame { width: 1, height: 1, stamp, jpeg: vec![0xff, 0xd8, 0xff, 0xd9] }));
        let arrived = arrivals.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(arrived, Seen::Still(Arrived::Video(frame, 1)) if frame.stamp == stamp));
        converse(&mut robot, state, |message| (*message == Message::RequestVideo).then_some(()));
        // Refused ones are asked for again long before one that got no answer, but not at once.
        // First everything it has asked for so far is read, and it is quiet, as two are due.
        robot.stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut input = [0; 4096];
        while let Ok(len) = robot.stream.read(&mut input) {
            robot.reader.push(&input[..len]);
        }
        while robot.reader.next().unwrap().is_some() {}
        [Message::Refused(kind::REQUEST_VIDEO), Message::Refused(kind::REQUEST_VIDEO)].into_iter().for_each(|refused| robot.say(refused));
        let since = Instant::now();
        converse(&mut robot, state, |message| (*message == Message::RequestVideo).then_some(()));
        assert!((REFUSED..PICTURE * 3 / 4).contains(&since.elapsed()), "{:?}", since.elapsed());
        assert_eq!(worker.latest().notice, Notice::Refused(kind::HEAD), "that is no news to the operator");

        // The screen freezes with the stick held: the link lets go of it.
        converse(&mut robot, state, |_| Some(()));
        let command = stick(&mut worker);
        worker.send(command);
        assert_eq!(converse(&mut robot, state, drive), [0.1, 0., 0.]);
        let held = Instant::now();
        assert_eq!(converse(&mut robot, state, drive), [0.; 3]);
        assert!(held.elapsed() < Duration::from_millis(DEADMAN_MS));
        // And quitting stops the robot at once.
        let command = stick(&mut worker);
        worker.send(command);
        assert_eq!(converse(&mut robot, state, drive), [0.1, 0., 0.]);
        let asked = Instant::now();
        drop(worker);
        assert_eq!(robot.hear(drive), [0.; 3]);
        drop(robot);
        thread.join().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(1));
    }

    /// Link places in the torso's frame and the joint angles they belong to, as a robot told them.
    #[test]
    fn the_twin_has_the_robots_own_joints() {
        // Left leg, right leg, neck and head, beak.
        let joints_rad = [0.179476, -0.213223, -1.431204, 0.339010, -1.267068, -1.293146, -0.377359, 0.184078, -1.550855, -0.648874, 0.855961, 0.423379, -2.176719, 0.033748, 0.];
        let told = [(5, [69.466, 46.887, -57.038]), (10, [59.463, -23.688, -19.812]), (14, [-16.313, 13.052, 99.342])];
        let (mut twin, mut out) = (Twin::new(), DuckSnapshot::new(DuckSource::LiveLink));
        twin.show(&RobotState { joints_rad, ..standing() }, &mut out);
        for (link, at_mm) in told {
            let (torso, pos) = (out.link_poses[0].pos, out.link_poses[link].pos);
            for axis in 0..3 {
                assert!(((pos[axis] - torso[axis]) * 1e3 - at_mm[axis]).abs() < 0.05, "link {link}: {pos:?}");
            }
        }
        // And its camera, which it told in the same breath: where that is and how it is turned.
        let (camera, torso) = (stock_camera(&out.link_poses[HEAD_LINK]), out.link_poses[0].pos);
        let (told, quat) = ([-0.052652, -0.035252, 0.099735], [-0.071558, 0.338952, 0.710273, -0.612783f32]);
        assert!((0..3).all(|i| (f64::from(camera.position_m[i]) - torso[i] - told[i]).abs() < 2e-4), "{camera:?} {torso:?}");
        let along: f32 = camera.quat_wxyz.iter().zip(quat).map(|(a, b)| a * b).sum();
        assert!(along.abs() > 0.99999, "{camera:?}");
    }

    #[test]
    fn it_comes_back_after_a_stranger_answered() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (mut worker, ends) = channels(DuckSource::LiveLink);
        let thread = std::thread::spawn(move || run(host, ends, sync_channel(2).0, Arc::default()));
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

    #[test]
    fn a_stop_that_did_not_arrive_is_told_again_and_holds_until_init() {
        let (listener, mut worker, thread) = start();
        let mut robot = Robot::meet(&listener);
        converse(&mut robot, standing(), |message| (*message == Message::RequestCamera).then_some(()));
        // The robot goes in the moment of the stop, which gets lost with the link.
        worker.emergency_stop();
        drop(robot);
        wait_for(&mut worker, |s| !s.connected && s.operator_stop != OperatorStop::None && s.stop == Some(StopCause::Requested));
        // Told first on every link until the robot confirms it.
        let mut robot = Robot::meet(&listener);
        assert_eq!(robot.hear(|message| Some(message.clone())), Message::EStop);
        drop(robot);
        let mut robot = Robot::meet(&listener);
        assert_eq!(robot.hear(|message| Some(message.clone())), Message::EStop);
        converse(&mut robot, stopped(), |message| (*message == Message::RequestCamera).then_some(()));
        wait_for(&mut worker, |s| s.connected && s.operator_stop == OperatorStop::Holds);

        // Nothing that moves the robot passes; the lamp, sent last, does.
        let moves = [UiCmd::Enable, stick(&mut worker), UiCmd::Skill(crate::link::SkillRequest::StandUp), UiCmd::Head([0.1; 4]), UiCmd::BodyPose([0.; 3]), UiCmd::Beak(1.)];
        moves.into_iter().chain([UiCmd::Flashlight([1; 3])]).for_each(|command| worker.send(command));
        converse(&mut robot, stopped(), |message| match message {
            Message::RequestCamera => None,
            Message::Flashlight(_) => Some(()),
            other => panic!("{other:?} during a stop"),
        });

        // An Init that the robot refuses leaves the stop as it is.
        worker.send(UiCmd::Init);
        converse(&mut robot, stopped(), |message| (*message == Message::Init).then_some(()));
        robot.say(Message::Refused(kind::INIT));
        assert_eq!(wait_for(&mut worker, |s| s.notice == Notice::Refused(kind::INIT)).operator_stop, OperatorStop::Holds);
        // The next one it does.
        worker.send(UiCmd::Init);
        converse(&mut robot, stopped(), |message| (*message == Message::Init).then_some(()));
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::None && s.stop.is_none());
        worker.send(UiCmd::Enable);
        converse(&mut robot, standing(), |message| (*message == Message::Enable).then_some(()));

        // A stop just before the end is the last word, instead of standing still.
        worker.emergency_stop();
        drop(worker);
        robot.hear(|message| match message {
            Message::Drive(_) => panic!("not the stop"),
            message => (*message == Message::EStop).then_some(()),
        });
        drop(robot);
        thread.join().unwrap();
    }

    #[test]
    fn one_click_gets_a_robot_up_that_was_stopped_before_it_was_linked() {
        use crate::get_up::{GetUp, Goal, Turn};
        let (listener, mut worker, thread) = start();
        worker.emergency_stop();
        let mut robot = Robot::meet(&listener);
        assert_eq!(robot.hear(|message| Some(message.clone())), Message::EStop);
        let mut state = stopped();
        state.telemetry.limited_by.set("emergency_stop");
        robot.say(Message::State(state));
        let duck = wait_for(&mut worker, |s| s.operator_stop == OperatorStop::Holds);
        // The click.
        worker.clear_stop();
        let (began, mut up, mut taken) = (Instant::now(), GetUp::new(Goal::Stand, &duck, 0.), Vec::new());
        // The robot as `DuckController` is: it takes Init alone in a stop, and Enable once it holds itself.
        converse(&mut robot, state, |message| {
            if matches!(message, Message::Init | Message::Enable) {
                taken.push(message.clone());
            }
            match up.tick(began.elapsed().as_secs_f64(), worker.latest()) {
                Turn::Send(command) => worker.send(command.scoped(duck.session)),
                Turn::Wait => {}
                end => panic!("{end:?} while it still is stopped"),
            }
            (*message == Message::Init).then_some(())
        });
        state = RobotState { mode: WireMode::Idle, ..standing() };
        state.telemetry.limited_by.set("none");
        // It asks for pictures again and again, so there is always a message to go on with.
        converse(&mut robot, state, |message| {
            if *message == Message::RequestCamera {
                return match up.tick(began.elapsed().as_secs_f64(), worker.latest()) {
                    Turn::Send(command) => { worker.send(command.scoped(duck.session)); None }
                    Turn::Wait => None,
                    end => panic!("{end:?} before it stands"),
                };
            }
            (*message == Message::Enable).then(|| taken.push(message.clone()))
        });
        assert_eq!((taken.first(), taken.last()), (Some(&Message::Init), Some(&Message::Enable)));
        robot.say(Message::State(standing()));
        let duck = wait_for(&mut worker, |s| s.mode == DuckMode::Stand);
        assert_eq!((up.tick(began.elapsed().as_secs_f64(), &duck), duck.operator_stop), (Turn::Done(None), OperatorStop::None));
        drop((worker, robot));
        thread.join().unwrap();
    }

    #[test]
    fn a_stick_held_through_a_lost_link_does_not_drive_again() {
        let (listener, mut worker, thread) = start();
        let mut robot = Robot::meet(&listener);
        converse(&mut robot, standing(), |_| Some(()));
        wait_for(&mut worker, |s| s.connected);
        let held = stick(&mut worker);
        worker.send(held);
        assert_eq!(converse(&mut robot, standing(), drive), [0.1, 0., 0.]);
        drop(robot);
        // The same hand still holds it: its commands are new, but of the session before.
        let UiCmd::Drive(before) = held else { unreachable!() };
        let hold = |worker: &mut Worker| worker.send(UiCmd::Drive(Stick::now(before.speeds, before.session)));
        let mut robot = Robot::meet(&listener);
        hold(&mut worker);
        converse(&mut robot, standing(), |message| (*message == Message::RequestCamera).then_some(()));
        wait_for(&mut worker, |s| s.connected && s.session > before.session);
        // Nor does one that waited too long on its way.
        let late = Stick { at: Instant::now() - STICK, ..Stick::now([0.1, 0., 0.], worker.latest().session) };
        for _ in 0..5 {
            hold(&mut worker);
            worker.send(UiCmd::Drive(late));
        }
        worker.send(UiCmd::Quack);
        converse(&mut robot, standing(), |message| match message {
            Message::Drive(speeds) => panic!("it drives: {speeds:?}"),
            message => (*message == Message::Quack).then_some(()),
        });
        // A new press does.
        let pressed = stick(&mut worker);
        worker.send(pressed);
        assert_eq!(converse(&mut robot, standing(), drive), [0.1, 0., 0.]);

        // Pictures and sound alone do not count as an answer.
        let session = worker.latest().session;
        let since = Instant::now();
        while worker.latest().connected {
            assert!(since.elapsed() < SILENCE, "it is still taken for live");
            robot.say(Message::Mic16k(vec![0; 16]));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.latest().notice, Notice::NoState);
        assert_eq!(robot.hear(drive), [0.; 3], "it stopped by itself");
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.connected && s.session == session + 1 && s.notice == Notice::None);
        drop(worker);
        drop(robot);
        thread.join().unwrap();
    }

    #[test]
    fn a_stop_and_the_end_wait_for_no_robot() {
        // It does not read, nor close its end.
        let (listener, mut worker, thread) = start();
        let mut robot = Robot::meet(&listener);
        converse(&mut robot, standing(), |_| Some(()));
        wait_for(&mut worker, |s| s.connected);
        worker.emergency_stop();
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::Unconfirmed);
        let asked = Instant::now();
        drop(worker);
        thread.join().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());

        // There is none: an address without a port reaches nobody.
        let (mut worker, ends) = channels(DuckSource::LiveLink);
        let thread = std::thread::spawn(move || run("nobody".into(), ends, sync_channel(2).0, Arc::default()));
        worker.emergency_stop();
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::Unsent && s.notice == Notice::CannotReach);
        drop(worker);
        thread.join().unwrap();
    }

    /// Takes `room` bytes, then no more until it gets room again.
    struct Narrow {
        room: usize,
        got: Vec<u8>,
    }

    impl Write for Narrow {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let len = bytes.len().min(self.room);
            if len == 0 {
                return Err(ErrorKind::WouldBlock.into());
            }
            self.room -= len;
            self.got.extend_from_slice(&bytes[..len]);
            Ok(len)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_stop_overtakes_what_a_full_socket_did_not_take() {
        // Nothing taken yet, the first frame cut, the first one whole, and the second one cut.
        for (room, before) in [(0, 0), (5, 1), (HEADER + 12, 1), (HEADER + 13, 2)] {
            let (mut out, mut socket) = (Outbox::default(), Narrow { room, got: Vec::new() });
            let drives = [0.1, 0.2, 0.3].map(|x| Message::Drive([x, 0., 0.]));
            drives.iter().for_each(|drive| out.push(drive));
            assert_eq!(out.flush(&mut socket, |_| {}).unwrap(), room > 0);
            assert!(!out.is_empty());
            out.push_urgent(&Message::EStop);
            socket.room = usize::MAX;
            out.flush(&mut socket, |_| {}).unwrap();
            assert!(out.is_empty());
            let mut reader = FrameReader::default();
            reader.push(&socket.got);
            let got: Vec<_> = std::iter::from_fn(|| reader.next().unwrap()).collect();
            let wanted: Vec<_> = drives[..before].iter().cloned().chain([Message::EStop]).collect();
            assert_eq!(got, wanted, "{room} bytes taken");
        }
    }

    /// The messages the socket took since the last look, but for the pictures asked for.
    fn took(socket: &mut Narrow) -> Vec<Message> {
        let mut reader = FrameReader::default();
        reader.push(&std::mem::take(&mut socket.got));
        std::iter::from_fn(|| reader.next().unwrap()).filter(|message| *message != Message::RequestCamera).collect()
    }

    /// A link to a robot that stands, without its thread.
    fn linked(room: usize) -> (Worker, Link, Going, Narrow) {
        let (worker, ends) = channels(DuckSource::LiveLink);
        let mut link = Link::new(ends, sync_channel(2).0, Arc::default());
        tell(&mut link, Message::State(standing()));
        let going = Going { session: link.snapshot.session, asked: Some(Instant::now()), due: 1, ..Default::default() };
        (worker, link, going, Narrow { room, got: Vec::new() })
    }

    fn tell(link: &mut Link, message: Message) {
        let (mut reader, mut bytes) = (FrameReader::default(), Vec::new());
        assert!(message.encode_into(&mut bytes));
        reader.push(&bytes);
        link.take_messages(&mut reader).unwrap();
    }

    #[test]
    fn speech_leaves_in_short_frames_a_little_ahead_and_a_hush_drops_the_rest() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        link.publish();
        assert_eq!(speak(&mut worker, vec![1; 480]), Err(vec![1; 480]), "it has no speaker");
        let speaks = || Message::State(RobotState { has_speaker: true, offers_mic: true, ..standing() });
        tell(&mut link, speaks());
        assert!(speak(&mut worker, vec![1; 24_000]).is_ok() && worker.is_speaking());
        link.send(&mut going, &mut socket).unwrap();
        let sent = took(&mut socket);
        let is_short = |message: &Message| matches!(message, Message::Speaker24k(pcm) if pcm.len() == SPOKEN && pcm[0] == 1);
        assert!((6..=8).contains(&sent.len()) && sent.iter().all(is_short), "{} frames", sent.len());
        // What is given after the hush is said, however soon that was.
        worker.hush_speaker();
        speak(&mut worker, vec![2; 100]).unwrap();
        link.send(&mut going, &mut socket).unwrap();
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!(took(&mut socket), [Message::HushSpeaker, Message::Speaker24k(vec![2; 100])]);
        std::thread::sleep(Duration::from_millis(10));
        link.send(&mut going, &mut socket).unwrap();
        assert!(!worker.is_speaking());

        // In a full socket speech makes room for a movement; a stop is the next word, and nothing is said after it.
        speak(&mut worker, vec![3; 24_000]).unwrap();
        socket.room = HEADER + 3;
        link.send(&mut going, &mut socket).unwrap();
        let drive = UiCmd::Drive(Stick::now([0.1, 0., 0.], link.snapshot.session));
        worker.send(drive);
        worker.emergency_stop();
        socket.room = usize::MAX;
        (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        let sent = took(&mut socket);
        assert!(matches!(sent[..], [Message::Speaker24k(_), Message::EStop] | [Message::Speaker24k(_), Message::EStop, Message::HushSpeaker]), "{sent:?}");
        assert!(!worker.is_speaking());

        // It takes no more of it once it has refused some.
        tell(&mut link, Message::Refused(kind::SPEAKER));
        tell(&mut link, speaks());
        assert!(speak(&mut worker, vec![1; 480]).is_err() && worker.latest().notice == Notice::None);

        // While much waits the rest is given back whole, to be handed over later.
        let (mut worker, mut link, ..) = linked(0);
        tell(&mut link, speaks());
        let given = (0..1000).find_map(|i| speak(&mut worker, vec![i; 3]).err().map(|pcm| (i, pcm)));
        assert!(given.is_some_and(|(i, pcm)| i > 0 && pcm == [i; 3]));
    }

    #[test]
    fn the_microphone_is_opened_where_there_is_one_and_closed_again() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        worker.listen(true);
        link.send(&mut going, &mut socket).unwrap();
        assert!(took(&mut socket).is_empty(), "one from before there was sound would end the link");
        tell(&mut link, Message::State(RobotState { offers_mic: true, ..standing() }));
        (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!(took(&mut socket), [Message::Listen(true)]);
        let pairs = || Message::Mic { channels: 2, pcm: vec![4, 8, -3, -5] };
        tell(&mut link, pairs());
        assert_eq!(worker.latest().mic_channels, 2);
        let Some(Feed::Mic { pcm, channels, .. }) = worker.take_feed() else { panic!("no sound") };
        assert_eq!((crate::types::mono(pcm, channels), crate::types::mono(vec![7], 1)), (vec![6, -4], vec![7]));
        worker.listen(false);
        link.send(&mut going, &mut socket).unwrap();
        tell(&mut link, pairs());
        assert_eq!((took(&mut socket), worker.latest().mic_channels, worker.take_feed().is_none()), (vec![Message::Listen(false)], 0, true));
    }

    #[test]
    fn a_word_for_the_microphone_that_got_lost_is_said_again_over_udp_alone() {
        for is_udp in [true, false] {
            let (worker, mut link, mut going, mut socket) = linked(usize::MAX);
            going.is_udp = is_udp;
            tell(&mut link, Message::State(RobotState { offers_mic: true, ..standing() }));
            let mut say = |link: &mut Link, going: &mut Going| {
                (0..3).for_each(|_| _ = link.send(going, &mut socket).unwrap());
                took(&mut socket)
            };
            let again = |on| if is_udp { vec![Message::Listen(on)] } else { vec![] };
            let ago = |time| Instant::now().checked_sub(time);
            worker.listen(true);
            assert_eq!(say(&mut link, &mut going), [Message::Listen(true)], "once at first");
            // Nothing comes.
            going.listen_at = ago(LISTEN_AGAIN);
            assert_eq!(say(&mut link, &mut going), again(true));
            // It hears, until it closes the microphone by itself.
            going.listen_at = ago(LISTEN_AGAIN);
            tell(&mut link, Message::Mic16k(vec![1; 16]));
            assert_eq!(say(&mut link, &mut going), []);
            link.mic_at = ago(LISTEN_AGAIN);
            assert_eq!(say(&mut link, &mut going), again(true));

            worker.listen(false);
            assert_eq!(say(&mut link, &mut going), [Message::Listen(false)]);
            // Some is still on its way, and then it goes on and on.
            tell(&mut link, Message::Mic { channels: 1, pcm: vec![1; 16] });
            assert_eq!(say(&mut link, &mut going), []);
            going.listen_at = ago(LISTEN_AGAIN);
            assert_eq!(say(&mut link, &mut going), again(false));
            // It has closed it.
            (going.listen_at, link.mic_at) = (ago(LISTEN_AGAIN), ago(MIC_RESTS));
            assert_eq!(say(&mut link, &mut going), []);
        }
    }

    #[test]
    fn a_robot_that_is_back_takes_the_word_of_the_lost_link_away() {
        let (_worker, mut link, ..) = linked(0);
        for (notice, then) in [(Notice::CannotReach, Notice::None), (Notice::LinkLost, Notice::None), (Notice::Connecting, Notice::None), (Notice::WrongProtocol, Notice::WrongProtocol)] {
            link.tell(notice);
            assert_eq!((link.snapshot.notice, link.snapshot.connected), (notice, false));
            tell(&mut link, Message::State(standing()));
            assert_eq!((link.snapshot.notice, link.snapshot.connected), (then, true));
        }
    }

    #[test]
    fn a_microphone_that_a_stop_kept_open_is_closed_after_it() {
        for room in [0, 1] {
            let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
            tell(&mut link, Message::State(RobotState { offers_mic: true, ..standing() }));
            worker.listen(true);
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(took(&mut socket), [Message::Listen(true)]);
            // The word to close it waits in a full socket, where the stop comes before it.
            worker.listen(false);
            socket.room = room;
            link.send(&mut going, &mut socket).unwrap();
            assert!(going.listens, "nothing of it has left whole");
            worker.emergency_stop();
            socket.room = usize::MAX;
            (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
            let mut sent = took(&mut socket);
            assert_eq!((sent.len(), going.listens), (2, false), "{sent:?}");
            sent.retain(|message| *message != Message::EStop);
            assert_eq!(sent, [Message::Listen(false)], "once, {room} bytes taken");
        }
    }

    #[test]
    fn a_microphone_that_was_open_as_the_robot_fell_silent_is_closed_when_nobody_listens() {
        let hears = || Message::State(RobotState { offers_mic: true, ..standing() });
        let opened = || {
            let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
            tell(&mut link, hears());
            worker.listen(true);
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(took(&mut socket), [Message::Listen(true)]);
            // It tells no state for more than half a second, and the connection stays.
            link.state_at = link.state_at.map(|at| at - FRESH);
            link.tell(Notice::NoState);
            link.send(&mut going, &mut socket).unwrap();
            assert!(took(&mut socket).is_empty() && going.listens && !worker.latest().has_mic);
            (worker, link, going, socket)
        };
        // It is back, and then the user stops listening.
        let (worker, mut link, mut going, mut socket) = opened();
        tell(&mut link, hears());
        link.send(&mut going, &mut socket).unwrap();
        assert!(took(&mut socket).is_empty(), "it is open already");
        worker.listen(false);
        (0..2).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!((took(&mut socket), going.listens), (vec![Message::Listen(false)], false));

        // The user stops listening while it is silent, and the socket is full just then.
        let (worker, mut link, mut going, mut socket) = opened();
        worker.listen(false);
        socket.room = 1;
        link.send(&mut going, &mut socket).unwrap();
        assert!(going.listens, "it has not left whole");
        socket.room = usize::MAX;
        (0..2).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!((took(&mut socket), going.listens), (vec![Message::Listen(false)], false));

        // It is back without one.
        let (_worker, mut link, mut going, mut socket) = opened();
        tell(&mut link, Message::State(standing()));
        (0..2).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!((took(&mut socket), going.listens), (vec![Message::Listen(false)], false));
    }

    #[test]
    fn speech_that_a_full_socket_did_not_take_is_said_later_and_only_once() {
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        tell(&mut link, Message::State(RobotState { has_speaker: true, ..standing() }));
        let said: Vec<i16> = (0..2000).collect();
        // Shorter and longer than a frame, so that several are on their way at a time.
        for part in [&said[..100], &said[100..130], &said[130..900], &said[900..]] {
            speak(&mut worker, part.to_vec()).unwrap();
        }
        let mut heard = Vec::new();
        let since = Instant::now();
        // Nothing, then a few bytes at a time, which ends inside of a frame more often than not.
        for room in [0, 0, 5, 0, 300, 1].into_iter().chain(std::iter::repeat(217)) {
            socket.room = room;
            link.state_at = Some(Instant::now());
            link.send(&mut going, &mut socket).unwrap();
            if !worker.is_speaking() || since.elapsed() > Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        for message in took(&mut socket) {
            let Message::Speaker24k(pcm) = message else { panic!("{message:?}") };
            heard.extend(pcm);
        }
        assert!(heard == said, "{} of {} samples", heard.len(), said.len());
    }

    const SPEAKS: fn() -> Message = || Message::State(RobotState { has_speaker: true, ..standing() });

    /// Lets the link send until a second is over, and returns what the robot was given to play.
    fn plays(link: &mut Link, going: &mut Going, socket: &mut Narrow, samples: usize) -> Vec<i16> {
        let (mut heard, since) = (Vec::new(), Instant::now());
        while heard.len() < samples && since.elapsed() < Duration::from_secs(2) {
            link.state_at = Some(Instant::now());
            link.send(going, socket).unwrap();
            for message in took(socket) {
                let Message::Speaker24k(pcm) = message else { panic!("{message:?}") };
                assert!(!pcm.is_empty() && pcm.len() <= SPOKEN);
                heard.extend(pcm);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        heard
    }

    #[test]
    fn a_tune_reaches_the_robot_in_order_under_what_it_says() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        tell(&mut link, SPEAKS());
        let tune: Vec<i16> = (0..6000).collect();
        assert_eq!(worker.play(1, &tune), tune.len());
        let mut heard = plays(&mut link, &mut going, &mut socket, 480);
        assert!(!worker.is_speaking(), "the ears need not be covered for a tune");
        let from = heard.len();
        speak(&mut worker, vec![10_000; 1000]).unwrap();
        heard.extend(plays(&mut link, &mut going, &mut socket, tune.len() - from));
        assert_eq!(heard.len(), tune.len());
        let said: Vec<usize> = (0..tune.len()).filter(|i| heard[*i] != tune[*i]).collect();
        assert!(said.len() == 1000 && said[999] - said[0] == 999 && said.iter().all(|i| heard[*i] == tune[*i] + 10_000), "{} samples", said.len());
        // The loudest of both does not wrap around.
        worker.play(1, &[i16::MAX; 480]);
        speak(&mut worker, vec![i16::MAX; 480]).unwrap();
        assert!(plays(&mut link, &mut going, &mut socket, 480).iter().all(|v| *v == i16::MAX));
    }

    #[test]
    fn a_tune_that_ends_is_taken_from_the_socket_and_from_the_robot() {
        // It waits for the socket.
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        tell(&mut link, SPEAKS());
        worker.play(1, &[1; 2000]);
        link.send(&mut going, &mut socket).unwrap();
        assert!(!going.out.is_empty());
        worker.turn_to(2);
        worker.play(3, &[3; 200]);
        socket.room = usize::MAX;
        (0..2).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!(took(&mut socket), [Message::Speaker24k(vec![3; 200])], "the new one alone, and whole");

        // The robot has it, and plays it for another moment.
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        tell(&mut link, SPEAKS());
        worker.play(1, &[1; 9000]);
        link.send(&mut going, &mut socket).unwrap();
        let ahead = took(&mut socket).len();
        assert!((2..10).contains(&ahead), "{ahead} frames");
        worker.turn_to(2);
        (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!(took(&mut socket), [Message::HushSpeaker]);

        // What it says meanwhile is said whole.
        worker.play(2, &[1; 9000]);
        speak(&mut worker, vec![100; 4000]).unwrap();
        let mut heard = plays(&mut link, &mut going, &mut socket, 480);
        worker.turn_to(3);
        let rest = 4000 - heard.len();
        heard.extend(plays(&mut link, &mut going, &mut socket, rest));
        assert!(heard.len() == 4000 && heard.iter().all(|v| (100..=101).contains(v)) && heard[3999] == 100);
    }

    #[test]
    fn a_stop_ends_a_tune_for_good() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        tell(&mut link, SPEAKS());
        worker.play(1, &[1; 9000]);
        link.send(&mut going, &mut socket).unwrap();
        took(&mut socket);
        worker.emergency_stop();
        worker.play(1, &[2; 9000]);
        (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!(took(&mut socket), [Message::EStop, Message::HushSpeaker]);
        assert_eq!(link.ends.take_sound(&mut [0; 480]), 0, "nothing is left for later");
    }

    /// A robot whose odometry has sunk or climbed: a picture's own pose, and the pose that is taken for a
    /// picture without one, are the same place over the same floor.
    #[test]
    fn a_picture_is_taken_from_the_same_height_whoever_says_where_the_camera_is() {
        let joints_rad = [0.179476, -0.213223, -1.431204, 0.339010, -1.267068, -1.293146, -0.377359, 0.184078, -1.550855, -0.648874, 0.855961, 0.423379, -2.176719, 0.033748, 0.];
        for (z, quat_wxyz) in [(0.0587, [1., 0., 0., 0.]), (-0.4, [0.9238795, 0., 0., 0.3826834]), (0.9, [0.9689124, 0.1, 0.2, 0.1]), (0.05, [0.28757340, 0.80517578, 0.175537109, -0.488037109])] {
            let (_worker, ends) = channels(DuckSource::LiveLink);
            let (video, arrivals) = sync_channel(2);
            let mut link = Link::new(ends, video, Arc::default());
            let state = RobotState { joints_rad, quat_wxyz, position_m: [1.5, -2., z], ..standing() };
            tell(&mut link, Message::State(state));
            // The robot places its camera where that is in its torso, as it told for these joints, and its torso by
            // its attitude and its odometry.
            let fallback = stamp_from(&link.snapshot, 0).pose.unwrap();
            let torso = LinkPose { pos: [1.5, -2., f64::from(z)], quat: link.snapshot.link_poses[0].quat };
            let mut told = fallback;
            told.camera.position_m = place(&torso, [-0.052652, -0.035252, 0.099735]).map(|v| v as f32);
            let stamp = FrameStamp { timestamp_ms: 1, pose: Some(told), tof: None };
            tell(&mut link, Message::Video(VideoFrame { width: 1, height: 1, stamp, jpeg: vec![0xff, 0xd8, 0xff, 0xd9] }));
            let Ok(Seen::Still(Arrived::Video(frame, _))) = arrivals.try_recv() else { panic!("no picture") };
            let got = frame.stamp.pose.unwrap();
            let seen = |pose: &PoseSample| crate::world::Pose::of_camera(&pose.camera).unwrap();
            let sensed = crate::world::Sensed::of(&link.snapshot, 0, 0.).odom_from_cam;
            // A point half a metre before the camera lies at the same place in the world for all three.
            let point = |pose: crate::world::Pose| -> [f32; 3] { std::array::from_fn(|i| pose.pos[i] + 0.5 * pose.rot[i][2]) };
            let want = point(sensed);
            for (who, pose) in [("its own", seen(&got)), ("none", seen(&fallback))] {
                let at = point(pose);
                assert!((0..3).all(|i| (at[i] - want[i]).abs() < 5e-4), "{who}, odometry at {z}: {at:?} {want:?}");
            }
        }
    }

    /// States go on while a picture is on its way: odometry jumps, and then the duck crouches.
    #[test]
    fn a_picture_is_lifted_by_what_odometry_was_off_when_it_was_taken() {
        let (_worker, ends) = channels(DuckSource::LiveLink);
        let (video, arrivals) = sync_channel(2);
        let mut link = Link::new(ends, video, Arc::default());
        let mut joints_rad = standing().joints_rad;
        // Where odometry has the camera, as the robot stamps it, and where it is over the floor.
        let state = |link: &mut Link, z: f32, joints_rad| {
            tell(link, Message::State(RobotState { joints_rad, quat_wxyz: [1., 0., 0., 0.], position_m: [1.5, -2., z], ..standing() }));
            let real = stamp_from(&link.snapshot, 0).pose.unwrap();
            let mut told = real;
            told.camera.position_m[2] += z - link.snapshot.link_poses[0].pos[2] as f32;
            (told, real.camera.position_m)
        };
        let lifted = |link: &mut Link, pose: PoseSample| {
            let stamp = FrameStamp { timestamp_ms: 1, pose: Some(pose), tof: None };
            tell(link, Message::Video(VideoFrame { width: 1, height: 1, stamp, jpeg: vec![0xff, 0xd8, 0xff, 0xd9] }));
            let Ok(Seen::Still(Arrived::Video(frame, _))) = arrivals.try_recv() else { panic!("no picture") };
            frame.stamp.pose.unwrap().camera.position_m
        };
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4);
        let (before, real) = state(&mut link, 0.05, joints_rad);
        let (jumped, still) = state(&mut link, 0.10, joints_rad);
        assert!(near(real, still), "only odometry has moved");
        // Both knees give way.
        (joints_rad[3], joints_rad[8]) = (joints_rad[3] + 0.5, joints_rad[8] - 0.5);
        let (crouched, low) = state(&mut link, 0.12, joints_rad);
        assert!((low[2] - still[2]).abs() > 2e-3, "{low:?} {still:?}");
        for (pose, want) in [(before, real), (jumped, still), (crouched, low), (before, real)] {
            let got = lifted(&mut link, pose);
            assert!(near(got, want), "{got:?} {want:?}");
        }
        // Taken between two states.
        let mut between = before;
        between.camera.position_m[2] = (before.camera.position_m[2] + jumped.camera.position_m[2]) / 2.;
        let got = lifted(&mut link, between);
        assert!(near(got, real), "{got:?} {real:?}");
        (0..200).for_each(|_| _ = state(&mut link, 0.3, joints_rad));
        assert_eq!(link.lifts.0.len(), Lifts::KEPT);
    }

    #[test]
    fn no_picture_overtakes_the_word_that_the_duck_is_gone() {
        let (_worker, ends) = channels(DuckSource::LiveLink);
        let (video, arrivals) = sync_channel(1);
        let mut link = Link::new(ends, video, Arc::default());
        let picture = |shade| Message::Camera(CameraFrame { width: 1, height: 1, rgb: vec![shade; 3] });
        tell(&mut link, picture(1));
        // The decoder is behind, so there is no room for it.
        link.tell(Notice::LinkLost);
        tell(&mut link, picture(2));
        assert!(matches!(arrivals.try_recv(), Ok(Seen::Still(Arrived::Raw(frame, ..))) if frame.rgb == [1; 3]));
        assert!(link.tell_gone());
        assert!(matches!(arrivals.try_recv(), Ok(Seen::Still(Arrived::Gone))));
        assert!(link.tell_gone() && arrivals.try_recv().is_err(), "once");
        tell(&mut link, picture(3));
        assert!(matches!(arrivals.try_recv(), Ok(Seen::Still(Arrived::Raw(frame, ..))) if frame.rgb == [3; 3]));
    }

    #[test]
    fn a_stop_is_told_only_when_it_left_whole_and_init_waits_for_its_answer() {
        let limp = || Message::State(RobotState { mode: WireMode::Limp, limp: true, ..standing() });
        // Nothing of the stop's frame has left, and a part of it.
        for room in [0, HEADER - 1] {
            let (mut worker, mut link, mut going, mut socket) = linked(room);
            worker.emergency_stop();
            for _ in 0..3 {
                link.send(&mut going, &mut socket).unwrap();
                // It was limp already, which is no answer.
                tell(&mut link, limp());
                assert_eq!((link.stop, worker.latest().operator_stop), (Stop::Owed, OperatorStop::Unsent), "{room} bytes taken");
            }
            socket.room = usize::MAX;
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(link.stop, Stop::Told);
            assert!(took(&mut socket).iter().all(|message| *message == Message::EStop));

            // Init does not overtake the robot's answer.
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!((took(&mut socket), link.stop, link.snapshot.notice), (vec![], Stop::Told, Notice::Stopped));
            tell(&mut link, limp());
            assert_eq!(link.stop, Stop::Holds);

            // The stop holds while Init waits, and another stop takes that Init back.
            socket.room = 0;
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            tell(&mut link, limp());
            assert_eq!(link.stop, Stop::Holds);
            worker.emergency_stop();
            socket.room = usize::MAX;
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!((took(&mut socket), link.stop), (vec![Message::EStop], Stop::Told));
            tell(&mut link, limp());

            // Limp is stopped after Init as well, and a refused Init changes nothing.
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!((took(&mut socket), link.stop), (vec![Message::Init], Stop::Leaving));
            tell(&mut link, limp());
            assert_eq!(link.stop, Stop::Leaving);
            tell(&mut link, Message::Refused(kind::INIT));
            assert_eq!(link.stop, Stop::Holds);
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            tell(&mut link, Message::State(standing()));
            assert_eq!(link.stop, Stop::None);
        }
    }

    #[test]
    fn a_drive_that_waited_too_long_is_taken_back() {
        let still = Message::Drive([0.; 3]);
        // The stick grows old, and so does what the robot told last.
        for silent in [false, true] {
            let (mut worker, mut link, mut going, mut socket) = linked(0);
            let held = stick(&mut worker);
            worker.send(held);
            link.send(&mut going, &mut socket).unwrap();
            assert!(going.stick.is_some() && !going.out.is_empty());
            if silent {
                link.state_at = link.state_at.map(|at| at - FRESH);
            } else {
                going.stick = going.stick.map(|at| at - STICK);
            }
            link.send(&mut going, &mut socket).unwrap();
            socket.room = usize::MAX;
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(took(&mut socket), [still.clone()]);
        }
        // Other commands keep their place; at the end nothing that moves the robot does.
        for (at_the_end, wanted) in [(false, vec![Message::Enable, Message::Quack, still.clone()]), (true, vec![Message::Quack, still.clone()])] {
            let (mut out, mut socket) = (Outbox::default(), Narrow { room: usize::MAX, got: Vec::new() });
            [Message::Drive([0.1, 0., 0.]), Message::Enable, Message::Drive([0.2, 0., 0.]), Message::Quack].iter().for_each(|message| out.push(message));
            out.push_still(|of| if at_the_end { is_motion(of) } else { of == kind::DRIVE });
            out.flush(&mut socket, |_| {}).unwrap();
            assert_eq!(took(&mut socket), wanted);
        }
    }

    const MOTIONS: [Motion; 6] = [Motion::Head([0.1; 4]), Motion::BodyPose([0.; 3]), Motion::Beak(1.), Motion::Skill(SkillRequest::StandUp), Motion::WakeScan, Motion::Enable];

    #[test]
    fn a_movement_is_only_for_the_session_it_was_asked_for_in() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        let session = link.snapshot.session;
        let mut hears = |link: &mut Link, session: u32| {
            MOTIONS.into_iter().for_each(|motion| worker.send(UiCmd::Scoped(session, motion)));
            // The socket gets one at a time.
            MOTIONS.iter().for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
            took(&mut socket)
        };
        assert_eq!(hears(&mut link, session), [Message::Head([0.1; 4]), Message::BodyPose([0.; 3]), Message::Beak(1.), Message::Skill(SkillRequest::StandUp), Message::WakeScan, Message::Enable]);
        link.tell(Notice::NoState);
        assert_eq!(hears(&mut link, session), [], "it is away");
        tell(&mut link, Message::State(standing()));
        assert_eq!(link.snapshot.session, session + 1);
        assert_eq!((hears(&mut link, session), hears(&mut link, 0)), (vec![], vec![]));
        assert_eq!(hears(&mut link, session + 1).len(), MOTIONS.len());
        link.set_stop(Stop::Holds);
        assert_eq!(hears(&mut link, session + 1), []);
        assert_eq!(link.snapshot.notice, Notice::Stopped, "the operator is told why");
        for motion in MOTIONS {
            let scoped = UiCmd::Scoped(7, motion);
            assert_eq!((scoped.unscoped().scoped(7), scoped.scoped(8)), (scoped, scoped));
        }
        assert_eq!([UiCmd::Init, UiCmd::Relax, UiCmd::Quack].map(|command| command.scoped(7)), [UiCmd::Init, UiCmd::Relax, UiCmd::Quack]);
    }

    #[test]
    fn what_the_depth_sensor_saw_ends_with_the_session() {
        let (_worker, mut link, ..) = linked(usize::MAX);
        let seen = Message::Tof(TofFrame { dist_mm: [300; TOF_ZONES], status: [TOF_VALID; TOF_ZONES] });
        for is_noticed in [true, false] {
            tell(&mut link, seen.clone());
            assert_eq!((link.snapshot.tof_dist_mm[0], link.snapshot.tof_status[0]), (300, TOF_VALID));
            let session = link.snapshot.session;
            if is_noticed {
                link.tell(Notice::LinkLost);
                assert_eq!(link.snapshot.tof_status, [TOF_NO_TARGET; TOF_ZONES]);
                // It still measures before it tells its state again.
                tell(&mut link, seen.clone());
            } else {
                link.state_at = link.state_at.map(|at| at - FRESH);
            }
            tell(&mut link, Message::State(standing()));
            let s = &link.snapshot;
            assert_eq!((s.session, s.tof_dist_mm, s.tof_status), (session + 1, [0; TOF_ZONES], [TOF_NO_TARGET; TOF_ZONES]), "{is_noticed}");
        }
    }

    #[test]
    fn a_call_by_its_name_goes_to_the_robot_and_what_its_eyes_see_comes_back() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        let mut call = |link: &mut Link| {
            // The first look finds a new session.
            link.send(&mut going, &mut socket).unwrap();
            worker.send(UiCmd::WakeScan.scoped(link.snapshot.session));
            link.send(&mut going, &mut socket).unwrap();
            took(&mut socket).contains(&Message::WakeScan)
        };
        assert!(call(&mut link) && link.snapshot.face_reflex.is_none());
        let seen = FaceReflexState { phase: ReflexPhase::Tracking, faces: 1, yaw_mrad: -300, ..Default::default() };
        tell(&mut link, Message::FaceReflex(seen));
        assert_eq!(link.snapshot.face_reflex, Some(seen));
        tell(&mut link, Message::Refused(kind::WAKE_SCAN));
        assert_eq!(link.snapshot.notice, Notice::None, "nobody asked for that by hand");
        // What it saw before it was away is not what it sees now.
        link.state_at = link.state_at.map(|at| at - FRESH);
        tell(&mut link, Message::State(standing()));
        assert_eq!(link.snapshot.face_reflex, None);
        for away in [Notice::NoState, Notice::LinkLost] {
            tell(&mut link, Message::State(standing()));
            tell(&mut link, Message::FaceReflex(seen));
            assert_eq!(link.snapshot.face_reflex, Some(seen));
            link.tell(away);
            assert_eq!(link.snapshot.face_reflex, None);
            tell(&mut link, Message::FaceReflex(seen));
            assert_eq!(link.snapshot.face_reflex, None, "it was late");
        }
        // A bridge may be too old to know the message, and a stopped robot keeps its head still.
        tell(&mut link, Message::State(RobotState { is_bridge: true, ..standing() }));
        assert!(!call(&mut link));
        tell(&mut link, Message::State(standing()));
        assert!(call(&mut link));
        link.set_stop(Stop::Holds);
        assert!(!call(&mut link));
    }

    #[test]
    fn a_click_that_found_the_ring_full_does_not_move_the_robot_that_came_back() {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        while worker.waiting.is_empty() {
            worker.send(UiCmd::Quack);
        }
        [UiCmd::Enable, UiCmd::Skill(SkillRequest::StandUp), UiCmd::WakeScan].into_iter().for_each(|command| worker.send(command.scoped(1)));
        assert_eq!(worker.waiting.len(), 4);
        link.state_at = link.state_at.map(|at| at - FRESH);
        tell(&mut link, Message::State(standing()));
        // The link has emptied the ring for the new session before the next click fills it with what waited.
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((going.session, took(&mut socket).len()), (2, 64));
        [UiCmd::Quack, UiCmd::Enable.scoped(2)].into_iter().for_each(|command| worker.send(command));
        assert!(worker.waiting.is_empty());
        (0..3).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
        assert_eq!(took(&mut socket), [Message::Quack, Message::Quack, Message::Enable]);
    }

    #[test]
    fn what_is_asked_for_as_a_new_session_begins_counts_at_once() {
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        // One waits for the socket, the other in the ring.
        worker.send(UiCmd::Enable.scoped(1));
        link.send(&mut going, &mut socket).unwrap();
        assert!(!going.out.is_empty());
        worker.send(UiCmd::Scoped(1, MOTIONS[0]));
        link.state_at = link.state_at.map(|at| at - FRESH);
        tell(&mut link, Message::State(standing()));
        let pressed = stick(&mut worker);
        [UiCmd::Skill(SkillRequest::StandUp).scoped(2), pressed].into_iter().for_each(|command| worker.send(command));
        // The socket is still full in the pass that sees the new session.
        link.send(&mut going, &mut socket).unwrap();
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!(took(&mut socket), [Message::Skill(SkillRequest::StandUp), Message::Drive([0.1, 0., 0.])]);
    }

    #[test]
    fn no_movement_waits_for_a_silent_robot_to_come_back() {
        for motion in MOTIONS {
            for command in [UiCmd::Scoped(1, motion), UiCmd::Scoped(1, motion).unscoped()] {
                let (mut worker, mut link, mut going, mut socket) = linked(0);
                assert_eq!(link.snapshot.session, 1);
                // One waits for the socket, the others in their ring.
                worker.send(command);
                link.send(&mut going, &mut socket).unwrap();
                assert!(!going.out.is_empty());
                [command, UiCmd::Quack].into_iter().for_each(|command| worker.send(command));
                link.send(&mut going, &mut socket).unwrap();
                link.state_at = link.state_at.map(|at| at - FRESH);
                link.send(&mut going, &mut socket).unwrap();
                link.tell(Notice::NoState);
                // It tells its state again, and the socket has room.
                tell(&mut link, Message::State(standing()));
                socket.room = usize::MAX;
                (0..2).for_each(|_| _ = link.send(&mut going, &mut socket).unwrap());
                assert_eq!(took(&mut socket), [Message::Quack], "{command:?}");
            }
        }
    }

    #[test]
    fn what_was_near_before_the_robot_was_away_is_on_no_later_picture() {
        let (_worker, ends) = channels(DuckSource::LiveLink);
        let (video, arrivals) = sync_channel(1);
        let mut link = Link::new(ends, video, Arc::default());
        let near = TofFrame { dist_mm: [300; TOF_ZONES], status: [TOF_VALID; TOF_ZONES] };
        // The session and the depths of the next picture, small or raw.
        let look = |link: &mut Link, small: bool| {
            tell(link, match small {
                true => Message::Video(VideoFrame { width: 1, height: 1, stamp: FrameStamp::default(), jpeg: vec![0xff, 0xd8, 0xff, 0xd9] }),
                false => Message::Camera(CameraFrame { width: 1, height: 1, rgb: vec![1; 3] }),
            });
            std::iter::from_fn(|| arrivals.try_recv().ok()).find_map(|arrived| match arrived {
                Seen::Still(Arrived::Video(frame, session)) => Some((session, frame.stamp.tof)),
                Seen::Still(Arrived::Raw(_, stamp, session)) => Some((session, stamp.tof)),
                _ => None,
            }).unwrap()
        };
        for small in [true, false] {
            tell(&mut link, Message::State(standing()));
            let session = link.snapshot.session;
            tell(&mut link, Message::Tof(near));
            assert_eq!(look(&mut link, small), (session, Some(near)));
            tell(&mut link, Message::State(standing()));
            assert_eq!(look(&mut link, small), (session, Some(near)), "it was not away");
            // Back before anybody saw that it was silent.
            link.state_at = link.state_at.map(|at| at - FRESH);
            tell(&mut link, Message::State(standing()));
            assert_eq!(look(&mut link, small), (session + 1, None));
            tell(&mut link, Message::Tof(near));
            link.tell(Notice::LinkLost);
            assert!(matches!(arrivals.try_recv(), Ok(Seen::Still(Arrived::Gone))));
            assert_eq!(link.snapshot.tof_status, [TOF_NO_TARGET; TOF_ZONES]);
            // Told on the new link before its first state, so nobody knows from when it is.
            tell(&mut link, Message::Tof(near));
            tell(&mut link, Message::State(standing()));
            assert_eq!(look(&mut link, small), (session + 2, None));
        }
    }

    #[test]
    fn a_robot_back_before_its_silence_was_seen_begins_a_new_session() {
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        tell(&mut link, Message::State(standing()));
        assert_eq!(link.snapshot.session, 1, "it was never silent");
        // One waits for the socket, the others in their ring.
        worker.send(UiCmd::Enable);
        link.send(&mut going, &mut socket).unwrap();
        assert!(!going.out.is_empty());
        let held = stick(&mut worker);
        [UiCmd::Skill(SkillRequest::StandUp), held, UiCmd::Scoped(1, MOTIONS[0]), UiCmd::Quack].into_iter().for_each(|command| worker.send(command));
        link.state_at = link.state_at.map(|at| at - FRESH);
        tell(&mut link, Message::State(standing()));
        assert!(link.snapshot.connected && link.is_fresh());
        assert_eq!(worker.latest().session, 2);
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!(took(&mut socket), [Message::Quack]);
        // What is asked for from now on counts.
        worker.send(UiCmd::Enable);
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!(took(&mut socket), [Message::Enable]);
    }

    #[test]
    fn a_cut_movement_is_never_completed_after_a_silence() {
        for mut motion in MOTIONS.map(|motion| UiCmd::Scoped(1, motion)).into_iter().chain([UiCmd::Drive(Stick::now([0.1, 0., 0.], 1))]) {
            // Still silent, back already, and stopped by the operator meanwhile.
            for (back, stops) in [(false, false), (true, false), (false, true), (true, true)] {
                let (mut worker, mut link, mut going, mut socket) = linked(1);
                if let UiCmd::Drive(stick) = &mut motion {
                    stick.at = Instant::now();
                }
                worker.send(motion);
                link.send(&mut going, &mut socket).unwrap();
                assert!(going.out.has_cut_motion(), "{motion:?}");
                link.state_at = link.state_at.map(|at| at - FRESH);
                if back {
                    tell(&mut link, Message::State(standing()));
                }
                socket.room = usize::MAX;
                if stops {
                    worker.emergency_stop();
                    link.send(&mut going, &mut socket).unwrap();
                    assert_eq!((took(&mut socket).last(), link.stop), (Some(&Message::EStop), Stop::Told), "{motion:?}");
                } else {
                    assert!(link.send(&mut going, &mut socket).is_err(), "{motion:?}");
                    assert_eq!(socket.got.len(), 1);
                    assert_eq!(last_words(&mut link, going), [], "nor at the end");
                }
            }
        }
    }

    /// A link whose robot has confirmed the stop.
    fn held() -> (Worker, Link, Going, Narrow) {
        let (mut worker, mut link, mut going, mut socket) = linked(usize::MAX);
        stop(&mut worker, &mut link, &mut going, &mut socket);
        tell(&mut link, Message::State(stopped()));
        assert_eq!(link.stop, Stop::Holds);
        (worker, link, going, socket)
    }

    fn stop(worker: &mut Worker, link: &mut Link, going: &mut Going, socket: &mut Narrow) {
        worker.emergency_stop();
        link.send(going, socket).unwrap();
        assert_eq!((took(socket), link.stop), (vec![Message::EStop], Stop::Told));
    }

    #[test]
    fn a_released_stick_takes_back_the_drive_that_waits() {
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        let held = stick(&mut worker);
        worker.send(held);
        link.send(&mut going, &mut socket).unwrap();
        assert!(!going.out.is_empty());
        worker.send(UiCmd::Quack);
        worker.send(UiCmd::Drive(Stick::now([0.; 3], link.snapshot.session)));
        link.send(&mut going, &mut socket).unwrap();
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!(took(&mut socket), [Message::Quack, Message::Drive([0.; 3])]);
    }

    /// What the robot still hears when the link ends with `going` on its way.
    fn last_words(link: &mut Link, going: Going) -> Vec<Message> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        stream.set_nonblocking(true).unwrap();
        let mut robot = Robot::meet(&listener);
        let robot = std::thread::spawn(move || {
            let mut all = Vec::new();
            robot.stream.read_to_end(&mut all).unwrap();
            all
        });
        link.farewell(stream, going);
        took(&mut Narrow { room: 0, got: robot.join().unwrap() })
    }

    #[test]
    fn nothing_that_waits_moves_the_robot_at_the_end() {
        let (mut worker, mut link, mut going, mut socket) = linked(0);
        // One waits for the socket, the others in their ring.
        worker.send(UiCmd::Enable);
        link.send(&mut going, &mut socket).unwrap();
        let held = stick(&mut worker);
        [held, UiCmd::Skill(crate::link::SkillRequest::StandUp)].into_iter().for_each(|command| worker.send(command));
        drop(worker);
        assert!(link.ends.must_quit());
        assert_eq!(last_words(&mut link, going), [Message::Drive([0.; 3])]);
    }

    #[test]
    fn an_init_that_waits_does_not_take_the_stop_back_at_the_end() {
        let (mut worker, mut link, mut going, mut socket) = held();
        socket.room = 0;
        worker.send(UiCmd::Init);
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((going.inits, going.out.is_empty()), (1, false));
        drop(worker);
        assert_eq!(last_words(&mut link, going), [Message::Drive([0.; 3])]);
        assert_eq!(link.stop, Stop::Holds);
    }

    #[test]
    fn a_robot_that_gets_up_during_a_stop_is_stopped_again() {
        let (mut worker, mut link, mut going, mut socket) = held();
        tell(&mut link, Message::State(RobotState { mode: WireMode::Walk, ..standing() }));
        assert_eq!(link.stop, Stop::Owed);
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((took(&mut socket), worker.latest().operator_stop), (vec![Message::EStop], OperatorStop::Unconfirmed));
        tell(&mut link, Message::State(stopped()));
        assert_eq!(worker.latest().operator_stop, OperatorStop::Holds);
    }

    #[test]
    fn a_late_refusal_of_init_brings_the_stop_back() {
        for (state, wanted) in [(stopped(), Stop::Holds), (standing(), Stop::Owed)] {
            let (mut worker, mut link, mut going, mut socket) = held();
            // Of two Inits the first refusal leaves one that may still count.
            for _ in 0..2 {
                worker.send(UiCmd::Init);
                link.send(&mut going, &mut socket).unwrap();
            }
            tell(&mut link, Message::Refused(kind::INIT));
            assert_eq!(link.stop, Stop::Leaving);
            tell(&mut link, Message::State(standing()));
            assert_eq!(link.stop, Stop::None);
            tell(&mut link, Message::State(state));
            tell(&mut link, Message::Refused(kind::INIT));
            assert_eq!(link.stop, wanted);
        }
        // An Init that had no stop to take back brings none.
        let (mut worker, mut link, mut going, mut socket) = held();
        worker.send(UiCmd::Init);
        link.send(&mut going, &mut socket).unwrap();
        tell(&mut link, Message::State(standing()));
        worker.send(UiCmd::Init);
        link.send(&mut going, &mut socket).unwrap();
        tell(&mut link, Message::Refused(kind::INIT));
        assert_eq!(link.stop, Stop::None);
    }

    #[test]
    fn pictures_that_are_refused_hide_nothing_else() {
        let (mut worker, mut link, _going, _socket) = linked(0);
        let mut state = RobotState { mode: WireMode::Limp, limp: true, ..standing() };
        state.telemetry.limited_by.set("out_of_range: head_yaw");
        tell(&mut link, Message::State(state));
        for notice in [Notice::None, Notice::Refused(kind::INIT)] {
            if let Notice::Refused(of) = notice {
                tell(&mut link, Message::Refused(of));
            }
            [kind::REQUEST_CAMERA, kind::REQUEST_VIDEO, kind::REQUEST_H264].into_iter().for_each(|of| tell(&mut link, Message::Refused(of)));
            let shown = worker.latest();
            assert_eq!((shown.notice, shown.telemetry.limited_by.as_str()), (notice, "out_of_range: head_yaw"));
        }
    }

    #[test]
    fn a_stop_is_taken_back_by_the_operator_wherever_it_is() {
        // Nobody was ever there to tell.
        let (mut worker, ends) = channels(DuckSource::LiveLink);
        let mut link = Link::new(ends, sync_channel(2).0, Arc::default());
        worker.emergency_stop();
        link.take_stop();
        assert_eq!((link.stop, worker.latest().operator_stop), (Stop::Owed, OperatorStop::Unsent));
        worker.clear_stop();
        link.take_stop();
        assert_eq!((link.stop, worker.latest().operator_stop, worker.is_stopped()), (Stop::None, OperatorStop::None, false));
        // The last word counts.
        (worker.emergency_stop(), worker.clear_stop(), link.take_stop());
        assert_eq!(link.stop, Stop::None);
        (worker.clear_stop(), worker.emergency_stop(), link.take_stop());
        assert_eq!(link.stop, Stop::Owed);

        // A robot that has stopped hears of it by the Init that follows, whose refusal brings no stop back.
        let (mut worker, mut link, mut going, mut socket) = held();
        worker.clear_stop();
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((took(&mut socket), link.stop), (vec![], Stop::None));
        tell(&mut link, Message::State(stopped()));
        worker.send(UiCmd::Init);
        link.send(&mut going, &mut socket).unwrap();
        tell(&mut link, Message::Refused(kind::INIT));
        assert_eq!((took(&mut socket), link.stop), (vec![Message::Init], Stop::None));

        // One that waits for the socket is not told any more; one that has left in part is finished.
        for (room, told) in [(0, vec![]), (HEADER - 1, vec![Message::EStop])] {
            let (mut worker, mut link, mut going, mut socket) = linked(room);
            worker.emergency_stop();
            link.send(&mut going, &mut socket).unwrap();
            worker.clear_stop();
            socket.room = usize::MAX;
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!((took(&mut socket), link.stop), (told, Stop::None));
            // A later stop is a new one.
            stop(&mut worker, &mut link, &mut going, &mut socket);
        }
    }

    #[test]
    fn a_lamp_that_the_robot_refused_is_not_shown_as_lit() {
        let (mut worker, mut link, mut going, mut socket) = held();
        let mut ask = |link: &mut Link, rgb: [u8; 3]| {
            worker.send(UiCmd::Flashlight(rgb));
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(link.snapshot.flashlight_rgb, rgb);
        };
        // Two in a row, neither of which it can do.
        (ask(&mut link, [255; 3]), ask(&mut link, [9; 3]));
        // A third refusal has no command left that it could mean.
        for shown in [[255; 3], [0; 3], [0; 3]] {
            tell(&mut link, Message::Refused(kind::FLASHLIGHT));
            assert_eq!(link.snapshot.flashlight_rgb, shown);
        }
        // White it can do, and blue, asked for right after or long after, it cannot.
        for since in [Duration::ZERO, REFUSED_WITHIN * 2] {
            ask(&mut link, [255; 3]);
            link.lamps[0].1 -= since;
            ask(&mut link, [0, 0, 255]);
            assert_eq!(link.lamps.len(), if since.is_zero() { 2 } else { 1 });
            tell(&mut link, Message::Refused(kind::FLASHLIGHT));
            assert_eq!(link.snapshot.flashlight_rgb, [255; 3]);
            link.lamps.clear();
        }
    }

    #[test]
    fn a_second_init_does_not_hide_that_the_first_was_refused() {
        // The second one still waits when the first is refused, or has left.
        for room in [0, usize::MAX] {
            let (mut worker, mut link, mut going, mut socket) = held();
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            tell(&mut link, Message::State(standing()));
            assert_eq!((took(&mut socket), link.stop), (vec![Message::Init], Stop::None));
            socket.room = room;
            worker.send(UiCmd::Init);
            link.send(&mut going, &mut socket).unwrap();
            tell(&mut link, Message::Refused(kind::INIT));
            if room > 0 {
                assert_eq!((took(&mut socket), link.stop), (vec![Message::Init], Stop::None), "the second may still count");
                tell(&mut link, Message::Refused(kind::INIT));
            }
            assert_eq!(link.stop, Stop::Owed);
            socket.room = usize::MAX;
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!((took(&mut socket), link.stop), (vec![Message::EStop], Stop::Told));
        }
    }

    #[test]
    fn what_left_whole_counts_while_a_frame_behind_it_waits() {
        let (mut worker, mut link, mut going, mut socket) = held();
        let cut_behind = |link: &mut Link, going: &mut Going, socket: &mut Narrow| {
            socket.room = 0;
            link.send(going, socket).unwrap();
            // The first frame whole, and a part of the one behind it.
            socket.room = going.out.bytes.len() + HEADER - 1;
            going.out.push(&Message::Quack);
            link.send(going, socket).unwrap();
            assert!(!going.out.is_empty());
        };
        worker.send(UiCmd::Init);
        cut_behind(&mut link, &mut going, &mut socket);
        assert_eq!((link.stop, link.inits, going.inits), (Stop::Leaving, 1, 0));
        tell(&mut link, Message::Refused(kind::INIT));
        assert_eq!((link.stop, link.inits), (Stop::Holds, 0));
        // The rest counts nothing again.
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((took(&mut socket), link.stop, link.inits), (vec![Message::Init, Message::Quack], Stop::Holds, 0));

        // A stop is told as soon, and a later one is a new one.
        worker.emergency_stop();
        cut_behind(&mut link, &mut going, &mut socket);
        assert_eq!((link.stop, going.estop), (Stop::Told, false));
        socket.room = usize::MAX;
        worker.emergency_stop();
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((took(&mut socket), link.stop), (vec![Message::EStop, Message::Quack, Message::EStop], Stop::Told));
    }

    #[test]
    fn a_stop_cut_on_its_way_is_finished_and_not_told_twice() {
        let (mut worker, mut link, mut going, mut socket) = linked(HEADER - 1);
        worker.emergency_stop();
        for _ in 0..3 {
            link.send(&mut going, &mut socket).unwrap();
            assert_eq!(link.stop, Stop::Owed);
        }
        socket.room = usize::MAX;
        link.send(&mut going, &mut socket).unwrap();
        assert_eq!((took(&mut socket), link.stop), (vec![Message::EStop], Stop::Told));
        // A later stop is a new one.
        stop(&mut worker, &mut link, &mut going, &mut socket);
    }

    #[test]
    fn a_bare_ip_or_name_is_an_address() {
        for (typed, scheme, host) in [
            ("192.0.2.2", Scheme::Any, "192.0.2.2:7788"),
            (" 192.0.2.2:9000 ", Scheme::Any, "192.0.2.2:9000"),
            ("duck.local", Scheme::Any, "duck.local:7788"),
            ("[::1]", Scheme::Any, "[::1]:7788"),
            ("::1", Scheme::Any, "[::1]:7788"),
            ("udp://[::1]:9000", Scheme::Udp, "[::1]:9000"),
            ("udp://192.0.2.2", Scheme::Udp, "192.0.2.2:7788"),
            ("tcp://192.0.2.2:7788", Scheme::Tcp, "192.0.2.2:7788"),
        ] {
            assert_eq!(RobotAddress::parse(typed), Some(RobotAddress { scheme, host: host.into() }), "{typed}");
        }
        for typed in ["", "udp://", ":7788", "duck:", "duck:0", "duck:70000", "http://duck", "a duck", "duck/7788", "[::1", "[duck]", "1:2:3"] {
            assert_eq!(RobotAddress::parse(typed), None, "{typed}");
        }
    }

    /// MakepadOS's end of a link on this machine.
    struct UdpRobot {
        socket: UdpSocket,
        heard_at: Instant,
        /// The longest time without a datagram.
        silence: Duration,
    }

    impl UdpRobot {
        /// Binds it, and starts a link to it that is told no scheme. It is there once the link asks for it.
        fn start(pictures: usize) -> (Self, Worker, Receiver<Seen>, std::thread::JoinHandle<()>) {
            Self::start_with(pictures, false)
        }

        /// `films`: this machine is taken to decode H.264.
        fn start_with(pictures: usize, films: bool) -> (Self, Worker, Receiver<Seen>, std::thread::JoinHandle<()>) {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let host = socket.local_addr().unwrap().to_string();
            let (worker, ends) = channels(DuckSource::LiveLink);
            let (video, arrivals) = sync_channel(pictures);
            let thread = std::thread::spawn(move || run(host, ends, video, Arc::new(films.into())));
            let (len, operator) = socket.recv_from(&mut [0; 8]).unwrap();
            assert_eq!(len, 0, "it is asked with nothing that it could obey");
            socket.connect(operator).unwrap();
            (Self { socket, heard_at: Instant::now(), silence: Duration::ZERO }, worker, arrivals, thread)
        }

        fn say(&self, message: Message) {
            self.socket.send(&frame(&message)).unwrap();
        }

        /// The messages of the next datagram, or `None` if none comes for so long.
        fn next(&mut self, within: Duration) -> Option<Vec<Message>> {
            let mut input = [0; 2048];
            self.socket.set_read_timeout(Some(within)).unwrap();
            let len = self.socket.recv(&mut input).ok()?;
            self.silence = self.silence.max(self.heard_at.elapsed());
            self.heard_at = Instant::now();
            let mut reader = FrameReader::default();
            reader.push(&input[..len]);
            let messages: Vec<_> = std::iter::from_fn(|| reader.next().unwrap()).collect();
            assert_eq!(messages.iter().map(|message| frame(message).len()).sum::<usize>(), len, "whole frames alone");
            Some(messages)
        }

        /// Tells its state for so long, and returns what it heard.
        fn converse(&mut self, state: RobotState, time: Duration) -> Vec<Message> {
            let (since, mut heard) = (Instant::now(), Vec::new());
            while since.elapsed() < time {
                self.say(Message::State(state));
                heard.extend(self.next(Duration::from_millis(10)).into_iter().flatten());
            }
            heard
        }

        /// The same until it hears that message.
        fn wait_for(&mut self, state: RobotState, message: &Message) {
            let since = Instant::now();
            while !self.converse(state, Duration::from_millis(1)).contains(message) {
                assert!(since.elapsed() < Duration::from_secs(5), "no {message:?}");
            }
        }

        /// What it hears until nothing has come for twice as long as the link may be silent.
        fn hear_the_end(&mut self) -> Vec<Message> {
            std::iter::from_fn(|| self.next(KEEP_ALIVE * 2)).flatten().collect()
        }
    }

    fn frame(message: &Message) -> Vec<u8> {
        let mut out = Vec::new();
        assert!(message.encode_into(&mut out));
        out
    }

    #[test]
    fn a_robot_over_udp_is_found_kept_and_stopped_though_datagrams_get_lost() {
        let (mut robot, mut worker, _arrivals, thread) = UdpRobot::start(2);
        // Its first answer is not lost on the way from looking for it.
        robot.say(Message::State(RobotState { battery_v: 7.2, ..standing() }));
        assert_eq!(wait_for(&mut worker, |s| s.connected).battery_v, 7.2);

        // Nobody does anything, and it still hears that somebody is there.
        robot.silence = Duration::ZERO;
        let heard = robot.converse(standing(), Duration::from_millis(250));
        assert!(heard.iter().all(|message| *message == Message::RequestCamera), "{heard:?}");
        assert!(robot.silence < Duration::from_millis(120), "{:?}", robot.silence);

        let command = stick(&mut worker);
        worker.send(command);
        robot.wait_for(standing(), &Message::Drive([0.1, 0., 0.]));

        // It misses the stop, so it goes on telling that it stands, and is told again until it stops.
        worker.emergency_stop();
        let stops = robot.converse(standing(), ESTOP_AGAIN * 4).iter().filter(|message| **message == Message::EStop).count();
        assert!((2..=5).contains(&stops), "{stops}");
        robot.say(Message::State(stopped()));
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::Holds);
        // What was sent before that is read, then no more come.
        robot.converse(stopped(), Duration::from_millis(20));
        assert!(!robot.converse(stopped(), ESTOP_AGAIN * 2).contains(&Message::EStop));
        worker.send(UiCmd::Init);
        robot.wait_for(stopped(), &Message::Init);
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.operator_stop == OperatorStop::None);

        let command = stick(&mut worker);
        worker.send(command);
        robot.wait_for(standing(), &Message::Drive([0.1, 0., 0.]));
        drop(worker);
        let heard = robot.hear_the_end();
        assert!(heard.ends_with(&vec![Message::Drive([0.; 3]); LAST_WORDS]), "{heard:?}");
        thread.join().unwrap();
    }

    #[test]
    fn a_stop_is_the_last_word_over_udp() {
        let (mut robot, mut worker, _arrivals, thread) = UdpRobot::start(2);
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.connected);
        worker.emergency_stop();
        drop(worker);
        let heard = robot.hear_the_end();
        assert!(heard.ends_with(&vec![Message::EStop; LAST_WORDS]), "{heard:?}");
        thread.join().unwrap();
    }

    /// A message in parts as long as MakepadOS's.
    fn parts(id: u32, message: &Message) -> Vec<Vec<u8>> {
        let whole = frame(message);
        let part = |(i, bytes): (usize, &[u8])| [&PART[..], &id.to_le_bytes(), &(whole.len() as u32).to_le_bytes(), &((i * 1456) as u32).to_le_bytes(), bytes].concat();
        whole.chunks(1456).enumerate().map(part).collect()
    }

    #[test]
    fn pictures_in_parts_arrive_whole_or_not_at_all_over_udp() {
        let (robot, mut worker, arrivals, thread) = UdpRobot::start(8);
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.connected);
        let picture = |shade| Message::Camera(CameraFrame { width: 40, height: 40, rgb: vec![shade; 4800] });
        let jpeg = [vec![0xff, 0xd8], vec![7; 5000], vec![0xff, 0xd9]].concat();
        let video = Message::Video(VideoFrame { width: 40, height: 40, stamp: FrameStamp { timestamp_ms: 77, ..Default::default() }, jpeg: jpeg.clone() });
        let (mut cut, late) = (parts(8, &picture(1)), parts(7, &picture(2)));
        cut.remove(1);
        let (mut whole, video) = (parts(9, &picture(3)), parts(10, &video));
        assert!(whole.len() > 2 && video.len() > 2);
        // One of an older picture comes between, and one of this picture twice at its end.
        whole.insert(1, late[0].clone());
        whole.push(whole[whole.len() - 1].clone());
        // A frame that is cut by the end of its datagram takes nothing with it.
        let torn = frame(&Message::State(standing()))[..100].to_vec();
        cut.iter().chain([&torn]).chain(&whole).chain(&video).for_each(|datagram| _ = robot.socket.send(datagram).unwrap());
        let mut pictures = std::iter::from_fn(|| arrivals.recv_timeout(Duration::from_secs(5)).ok()).filter(|arrived| !matches!(arrived, Seen::Still(Arrived::Gone)));
        assert!(matches!(pictures.next(), Some(Seen::Still(Arrived::Raw(frame, ..))) if frame.rgb == [3; 4800]));
        assert!(matches!(pictures.next(), Some(Seen::Still(Arrived::Video(frame, _))) if frame.jpeg == jpeg));
        assert!(worker.latest().connected);
        // Another protocol ends the link.
        robot.socket.send(b"HTTP/1.1 400 Bad Request").unwrap();
        wait_for(&mut worker, |s| s.notice == Notice::WrongProtocol);
        drop(worker);
        thread.join().unwrap();
    }

    #[test]
    fn datagrams_hold_whole_frames_and_cost_no_allocation() {
        let robot = UdpSocket::bind("127.0.0.1:0").unwrap();
        robot.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let socket = open_udp(&robot.local_addr().unwrap()).unwrap();
        robot.connect(socket.local_addr().unwrap()).unwrap();
        socket.set_nonblocking(false).unwrap();
        let mut link = UdpTransport::new(socket, Vec::new(), Instant::now());
        let (speech, hush, drive) = (Message::Speaker24k(vec![1; SPOKEN]), Message::HushSpeaker, Message::Drive([0.; 3]));
        let too_long = Message::Speaker24k(vec![1; 700]);
        let sent = [frame(&speech), [frame(&speech), frame(&hush)].concat(), [frame(&drive), frame(&drive)].concat()];
        let (mut out, mut input, mut reader) = (Outbox::default(), vec![0; 2048], FrameReader::default());
        let picture = parts(1, &Message::Camera(CameraFrame { width: 40, height: 40, rgb: vec![1; 4800] }));
        for round in 0..3 {
            [&speech, &speech, &hush, &too_long, &drive, &drive].into_iter().for_each(|message| out.push(message));
            let (mut left, mut heard) = (0, 0);
            let allocated = crate::test_alloc::measured(|| _ = out.flush(&mut link, |_| left += 1).unwrap());
            assert_eq!(left, 6);
            for datagram in &sent {
                let len = robot.recv(&mut input).unwrap();
                assert_eq!(input[..len], datagram[..]);
            }
            for part in &picture {
                // Each time it is a newer one.
                let mut part = part.clone();
                part[4] = round;
                robot.send(&part).unwrap();
                heard += crate::test_alloc::measured(|| _ = link.hear(&mut input, &mut reader).unwrap());
            }
            assert!(matches!(reader.next(), Ok(Some(Message::Camera(_)))) && matches!(reader.next(), Ok(None)));
            assert!(round == 0 || (allocated, heard) == (0, 0), "{allocated} {heard}");
        }
    }
    #[test]
    fn what_makepad_os_may_not_know_takes_no_stop_with_it_and_is_no_sign_of_life() {
        let robot = UdpSocket::bind("127.0.0.1:0").unwrap();
        robot.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let socket = open_udp(&robot.local_addr().unwrap()).unwrap();
        robot.connect(socket.local_addr().unwrap()).unwrap();
        let long_ago = Instant::now() - KEEP_ALIVE;
        let mut link = UdpTransport::new(socket, Vec::new(), long_ago);
        let (mut out, mut input) = (Outbox::default(), [0; 2048]);
        let (ask, stop, still) = (Message::RequestH264, Message::EStop, Message::Drive([0.; 3]));
        out.push(&ask);
        out.flush(&mut link, |_| {}).unwrap();
        assert_eq!(link.sent_at, long_ago);
        [&ask, &stop, &still, &ask, &still].into_iter().for_each(|message| out.push(message));
        out.flush(&mut link, |_| {}).unwrap();
        assert!(link.sent_at > long_ago);
        for datagram in [frame(&ask), frame(&ask), [frame(&stop), frame(&still), frame(&ask)].concat(), frame(&still)] {
            let len = robot.recv(&mut input).unwrap();
            assert_eq!(input[..len], datagram);
        }
    }

    #[test]
    fn a_robot_without_h264_is_asked_for_single_pictures() {
        // One refuses, and an older one does not answer. Neither is anything to tell the operator.
        for refuses in [true, false] {
            let (mut robot, mut worker, arrivals, thread) = UdpRobot::start_with(8, true);
            robot.say(Message::State(standing()));
            wait_for(&mut worker, |s| s.connected);
            let heard = robot.converse(standing(), FILM_BEGINS / 4);
            assert!(heard == [Message::RequestH264], "{heard:?}");
            let since = Instant::now();
            if refuses {
                robot.say(Message::Refused(kind::REQUEST_H264));
            }
            robot.wait_for(standing(), &Message::RequestCamera);
            assert_eq!(since.elapsed() < FILM_BEGINS / 2, refuses);
            robot.say(Message::Camera(CameraFrame { width: 1, height: 1, rgb: vec![1, 2, 3] }));
            let picture = std::iter::from_fn(|| arrivals.recv_timeout(Duration::from_secs(5)).ok()).find(|seen| !matches!(seen, Seen::Still(Arrived::Gone)));
            assert!(matches!(picture, Some(Seen::Still(Arrived::Raw(frame, ..))) if frame.rgb == [1, 2, 3]));
            assert!(!robot.converse(standing(), FILM_BEGINS).contains(&Message::RequestH264));
            assert_eq!(worker.latest().notice, Notice::None);
            drop(worker);
            thread.join().unwrap();
        }
    }

    /// A bit at a time, as H.264 has it.
    #[derive(Default)]
    struct Bits {
        bytes: Vec<u8>,
        free: u32,
    }

    impl Bits {
        fn put(&mut self, value: u32, count: u32) -> &mut Self {
            for i in (0..count).rev() {
                if self.free == 0 {
                    self.bytes.push(0);
                    self.free = 8;
                }
                self.free -= 1;
                *self.bytes.last_mut().unwrap() |= ((value >> i & 1) as u8) << self.free;
            }
            self
        }

        /// Exp-Golomb.
        fn ue(&mut self, value: u32) -> &mut Self {
            self.put(value + 1, (value + 1).ilog2() * 2 + 1)
        }

        /// The unit with its start code. Nothing in these tests needs bytes put between zeros.
        fn unit(&mut self, header: u8) -> Vec<u8> {
            self.put(1, 1);
            assert!(!self.bytes.windows(3).any(|bytes| bytes[..2] == [0, 0] && bytes[2] < 4));
            [&[0, 0, 0, 1, header][..], &self.bytes].concat()
        }
    }

    /// A key frame of 64x64 pixels that are not compressed: grey, the left half of luma `left`, the right of `right`.
    fn key_frame(left: u8, right: u8) -> Vec<u8> {
        let (mut sps, mut pps, mut slice) = (Bits::default(), Bits::default(), Bits::default());
        // Constrained baseline, level 3, pictures in order, one to build on, 4x4 macroblocks.
        sps.put(66, 8).put(0xc0, 8).put(30, 8).ue(0).ue(0).ue(2).ue(1).put(0, 1).ue(3).ue(3).put(0b1100, 4);
        pps.ue(0).ue(0).put(0, 2).ue(0).ue(0).ue(0).put(0, 3).ue(0).ue(0).ue(0).put(0, 3);
        slice.ue(0).ue(7).ue(0).put(0, 4).ue(0).put(0, 2).ue(0);
        for block in 0..16 {
            // I_PCM, from a whole byte on.
            slice.ue(25).free = 0;
            slice.bytes.extend([if block % 4 < 2 { left } else { right }; 256]);
            slice.bytes.extend([128; 128]);
        }
        [sps.unit(0x67), pps.unit(0x68), slice.unit(0x65)].concat()
    }

    /// The same picture as before, the `number`th after a key frame.
    fn same_again(number: u32) -> Vec<u8> {
        Bits::default().ue(0).ue(5).ue(0).put(number, 4).put(0, 3).ue(0).ue(16).unit(0x41)
    }

    #[test]
    fn h264_over_udp_is_decoded_from_a_key_frame_on_and_after_a_lost_picture_from_the_next() {
        let (mut robot, mut worker, arrivals, thread) = UdpRobot::start_with(8, true);
        robot.say(Message::State(standing()));
        wait_for(&mut worker, |s| s.connected);
        robot.wait_for(standing(), &Message::RequestH264);
        let shot = |pts_ms, flags, annex_b| Message::H264(H264Frame { width: 64, height: 64, flags, pts_ms, annex_b });
        // It joins in the middle. Of the picture 50 one part gets lost, and 60 builds on it.
        let film = [
            shot(10, 0, same_again(3)), shot(20, 1, key_frame(200, 60)), shot(30, 0, same_again(1)),
            shot(50, 1, key_frame(90, 90)), shot(60, 0, same_again(1)), shot(70, 1, key_frame(60, 200)),
        ];
        let (mut seen, mut count) = (Vec::new(), 0);
        for (message, id) in film.iter().zip(u32::MAX - 1..=u32::MAX).chain(film[2..].iter().zip(0..)) {
            let mut parts = parts(id, message);
            if id == 1 {
                assert_eq!(parts.len(), 5);
                parts.remove(2);
            }
            parts.iter().for_each(|part| _ = robot.socket.send(part).unwrap());
            count += usize::from(id != 1);
            while seen.len() < count {
                let arrived = arrivals.recv_timeout(Duration::from_secs(5)).unwrap();
                if let Seen::Film { frame, stamp, follows, .. } = &arrived {
                    assert!(film.contains(&Message::H264(frame.clone())) && stamp.timestamp_ms == u64::from(frame.pts_ms));
                    seen.push((follows.then_some(frame.pts_ms), arrived));
                }
            }
        }
        // The key frame after the one that came first builds on nothing, but nothing was lost between them.
        assert_eq!(seen.iter().map(|(follows, _)| *follows).collect::<Vec<_>>(), [None, Some(20), Some(30), None, Some(70)]);
        // While it comes it is asked for again, and nothing else is.
        let heard = robot.converse(standing(), Duration::from_millis(20));
        assert!(heard.iter().all(|message| *message == Message::RequestH264), "{heard:?}");
        drop(worker);
        thread.join().unwrap();

        if !VideoStreamDecoder::decodes(StreamVideoCodec::H264) {
            eprintln!("no H.264 decoder here");
            return;
        }
        let (send, arrivals) = sync_channel(8);
        let router = FrameRouter::default();
        let mut screen = router.subscribe();
        let films = Arc::new(AtomicBool::new(false));
        let decodes = films.clone();
        let thread = std::thread::spawn(move || watch(router, arrivals, &decodes));
        let mut shown = Vec::new();
        for (_, arrived) in seen {
            let Seen::Film { frame: H264Frame { pts_ms, .. }, .. } = &arrived else { unreachable!() };
            let waits_for = (![10, 60].contains(pts_ms)).then_some(u64::from(*pts_ms));
            send.send(arrived).unwrap();
            let since = Instant::now();
            while waits_for.is_some() && shown.last().map(|(ms, _)| *ms) != waits_for {
                assert!(since.elapsed() < Duration::from_secs(5), "no picture {waits_for:?} after {shown:?}");
                if let Some(picture) = screen.take() {
                    assert_eq!((picture.width, picture.height, picture.rgb.len()), (64, 64, 64 * 64 * 3));
                    shown.push((picture.stamp.timestamp_ms, [8, 56].map(|x| picture.rgb[(32 * 64 + x) * 3..][..3].to_vec())));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        // Luma 200 and 60 within 16 to 235.
        let (light, dark) = (214u8, 51u8);
        let want = [(20, [light, dark]), (30, [light, dark]), (70, [dark, light])];
        assert_eq!(shown.len(), want.len(), "{shown:?}");
        for ((ms, sides), (wanted_ms, wanted)) in shown.iter().zip(want) {
            assert!(*ms == wanted_ms && sides.iter().zip(wanted).all(|(rgb, wanted)| rgb.iter().all(|v| v.abs_diff(wanted) <= 3)), "{shown:?}");
        }
        assert!(films.load(Ordering::Acquire));
        // With the robot gone so is its last picture. Single ones go the same way as ever.
        send.send(Seen::Still(Arrived::Gone)).unwrap();
        send.send(Seen::Still(Arrived::Raw(CameraFrame { width: 1, height: 1, rgb: vec![1, 2, 3] }, FrameStamp::default(), 2))).unwrap();
        let since = Instant::now();
        let picture = loop {
            if let Some(picture) = screen.take() { break picture; }
            assert!(since.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!((&picture.rgb[..], picture.session), (&[1, 2, 3][..], 2));
        // What is no H.264 at all shows soon that single pictures are needed.
        for i in 0..BLIND_KEYS {
            let frame = H264Frame { width: 64, height: 64, flags: 1, pts_ms: i, annex_b: vec![9; 40] };
            send.send(Seen::Film { frame, stamp: FrameStamp::default(), session: 2, follows: false }).unwrap();
        }
        drop(send);
        thread.join().unwrap();
        assert!(!films.load(Ordering::Acquire) && screen.take().is_none());
    }
}
