//! The browsers' remote on the screen's thread: does what they ask for, tells them how the duck is, and
//! shows the sheet with the ways in.
use crate::companion::gaze::for_body;
use crate::companion::host::Idle;
use crate::daemon::tof::HEAD_LINK;
use crate::gauges::lean;
use crate::home::{Action, HomeOrder};
use crate::types::JOINT_NAMES;
use crate::web_remote::{Ports, Told, WebDrive, WebRemote, What, PICTURE_EVERY};
use crate::world::render_data::WorldOverlayMesh;
use crate::*;
use fab_microduck::SERVOS;
use makepad_duck_remote_proto::{self as proto, Command, Emote, Map, Stance, Switch, HEAD_LIMITS};
use makepad_wasm_remote::rtc::LinkPhase;
use std::time::{Duration, Instant};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.DuckQr = set_type_default() do #(DuckQr::register_widget(vm)){
        width: 216 height: 216
        draw_module +: {color: #fff}
    }

    let Words = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 10.5}}}
    let Title = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xf5f5e9 text_style: theme.font_bold{font_size: 12}}}
    let Row = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Action = ButtonFlat{
        width: Fit height: 32 margin: 0. padding: Inset{left: 12 right: 12}
        draw_bg +: {color_active: #x1d7c74}
        draw_text +: {color_active: #xffffff text_style.font_size: 11}
    }

    mod.widgets.DuckRemoteSheet = Modal{
        width: Fit height: Fit
        content +: {
            RoundedView{
                width: 520 height: Fit flow: Down spacing: 12 padding: Inset{left: 20 right: 20 top: 16 bottom: 18}
                draw_bg +: {color: #x20292e border_radius: 6.0}
                Row{
                    Title{text: "Remote in a browser" draw_text +: {text_style.font_size: 15}}
                    RoundedView{
                        width: Fit height: 26 align: Center padding: Inset{left: 12 right: 12} draw_bg +: {color: #x10181c border_radius: 13.0}
                        web_build := Words{width: Fit}
                    }
                    web_close := Action{text: "Close"}
                }
                Row{
                    Title{text: "This network"}
                    web_serve := Action{text: "Turn on"}
                }
                Row{
                    spacing: 16
                    web_lan_qr := DuckQr{visible: false width: 148 height: 148}
                    View{
                        width: Fill height: Fit flow: Down spacing: 10
                        web_at := Row{visible: false web_address := Action{text: ""} web_copied := Words{width: Fill}}
                        web_lan_note := Words{}
                    }
                }
                RectView{width: Fill height: 1 draw_bg.color: #x364047}
                Row{
                    Title{text: "Anywhere, by invitation"}
                    web_invite := Action{text: "New link"}
                    web_revoke := Action{visible: false text: "End link"}
                }
                web_link_note := Words{}
                web_codes := View{
                    visible: false width: Fill height: Fit flow: Down spacing: 8 align: Align{x: 0.5}
                    web_qr := DuckQr{}
                    web_copy_link := Action{text: "Copy link"}
                }
            }
        }
    }
}

/// How often the map is made again while it grows.
const MAP_EVERY: Duration = Duration::from_secs(1);
/// The map's cells; they get larger where the map does.
const CELL: f32 = 0.05;
const MOST_CELLS: f32 = 240.;
/// How long each pose of a gesture is held.
const BEAT: Duration = Duration::from_millis(280);
const DESK_MODE: &str = "Desk mode: only its head moves. Set Desk Idle in the Duck app to change that.";

/// The head's poses, in turn: neck, pitch, yaw and roll in radians.
const NOD: &[[f32; 4]] = &[[0., 0.3, 0., 0.], [0., -0.1, 0., 0.], [0., 0.3, 0., 0.], [0.; 4]];
const SHAKE: &[[f32; 4]] = &[[0., 0., 0.4, 0.], [0., 0., -0.4, 0.], [0., 0., 0.4, 0.], [0.; 4]];
/// It has no arm to wave with.
const WAVE: &[[f32; 4]] = &[[0., -0.15, 0.1, 0.35], [0., -0.15, -0.1, -0.35], [0., -0.15, 0.1, 0.35], [0., -0.15, -0.1, -0.35], [0.; 4]];
const TILT: &[[f32; 4]] = &[[0., -0.1, 0.2, 0.3], [0., -0.1, 0.2, 0.3], [0., -0.1, 0.2, 0.3], [0.; 4]];

/// What the screen keeps for the browsers.
#[derive(Default)]
pub struct Web {
    remote: Option<WebRemote>,
    drive: WebDrive,
    /// Its room is used again.
    asked: Vec<web_remote::Asked>,
    gesture: Option<(&'static [[f32; 4]], usize, Instant)>,
    about: proto::About,
    /// The map that was sent: its chunks' versions, and when that was.
    map: (u64, Option<Instant>),
    shot: Option<Instant>,
    /// The picture that the GPU was asked for is the browsers' as well.
    captures: bool,
    /// The question of a browser, and what of its answer was told.
    question: Option<(String, String)>,
    copied: &'static str,
}

impl Web {
    /// Ends what a browser drives and plays. Returns whether the duck was told to drive, and not yet to stand still.
    fn stop(&mut self) -> bool {
        self.gesture = None;
        self.drive.stop()
    }

    /// What to tell the duck now. Nothing while the operator drives or it may not be driven: the browser's sticks
    /// must then be let go first.
    fn step(&mut self, hands: &Hands, can_drive: bool, now: Instant) -> Option<([f32; 3], Instant)> {
        if hands.is_driving() || !can_drive {
            _ = self.drive.stop();
            return None;
        }
        self.drive.step(now)
    }
}

/// Whether browsers may drive this duck. `stopped`: as [`App::is_stopped`] has it, which is ahead of the snapshot.
fn can_drive(duck: &DuckSnapshot, stopped: bool, docked: bool) -> bool {
    (duck.source == DuckSource::Sim || duck.connected) && !duck.is_bridge && !stopped && !docked
}

/// Whether a browser may set that: it never sets a duck free that sits on a desk.
fn can_idle(docked: bool, to: Idle) -> bool { !docked || to == Idle::HeadOnly }

/// The head as this duck's body takes it. The stock system takes no roll.
fn head_for(duck: &DuckSnapshot, mut head: [f32; 4]) -> [f32; 4] {
    if duck.is_bridge { head[3] = 0.; }
    for (value, limit) in head[1..].iter_mut().zip(HEAD_LIMITS) { *value = value.clamp(-limit, limit); }
    for_body(head, duck.is_stock_body)
}

impl App {
    pub(crate) fn start_web(&mut self) {
        let args: Vec<String> = std::env::args().collect();
        let (ports, serves) = Ports::chosen(&args, |name| std::env::var(name).ok()).unwrap_or_else(|why| {
            self.own_notice = why;
            (Ports::USUAL, false)
        });
        match WebRemote::new(ports) {
            Ok(mut remote) => {
                if serves { remote.serve(); }
                self.web.remote = Some(remote);
            }
            Err(why) => error!("the remote for browsers cannot start: {why}"),
        }
    }

    /// The pictures of the robot that is linked now, or none.
    pub(crate) fn watch_web(&self) {
        let frames = self.eye.as_ref().map(|eye| eye.pictures.clone());
        if self.web.remote.as_ref().is_some_and(|remote| !remote.watch(frames)) { log!("duck remote: the robot's pictures were not handed over"); }
    }

    pub(crate) fn web_drives(&self) -> bool { self.web.drive.is_held() }

    /// Returns whether a browser drove: the duck is then still to be told to stand still.
    pub(crate) fn stop_web(&mut self) -> bool { self.web.stop() }

    /// Does what browsers asked for, and tells them how the duck is.
    pub(crate) fn run_web(&mut self, cx: &mut Cx) {
        let Some(mut remote) = self.web.remote.take() else { return };
        remote.poll();
        let mut asked = std::mem::take(&mut self.web.asked);
        let stopped = remote.take_stop();
        if stopped { self.emergency_stop(); }
        remote.take_asked(stopped, &mut asked);
        for asked in asked.drain(..) {
            match asked.what {
                What::Do(command) => self.obey_web(cx, asked.viewer, asked.at, command),
                What::Gone => self.web.drive.leave(asked.viewer),
            }
        }
        self.web.asked = asked;
        let now = Instant::now();
        self.drive_web(now);
        self.play_gesture(cx, now);
        if remote.viewers() > 0 { self.tell_web(cx, &remote_told(self), &mut remote, now); }
        self.web.remote = Some(remote);
    }

    fn drive_web(&mut self, now: Instant) {
        // Whoever stands here with the keys or a controller goes first. A word that is late by then is late for
        // the duck as well.
        let can_drive = self.can_web_drive();
        if let Some((shares, at)) = self.web.step(&self.hands, can_drive, now) {
            let top = self.web_speeds();
            self.send(UiCmd::Drive(Stick { speeds: std::array::from_fn(|i| shares[i] * top[i]), at, session: self.shown.session }));
        }
    }

    fn web_speeds(&self) -> [f32; 3] {
        match self.source { DuckSource::Sim => SIM_SPEEDS, DuckSource::LiveLink => LIVE_SPEEDS }
    }

    fn can_web_drive(&self) -> bool { can_drive(&self.shown, self.is_stopped(), self.ai.companion.is_docked()) }

    fn obey_web(&mut self, cx: &mut Cx, viewer: u32, at: Instant, command: Command) {
        let secs = self.clock.elapsed().as_secs_f64();
        match command {
            Command::Drive(shares) => if self.can_web_drive() {
                if !self.web.drive.hear(viewer, shares, at) { self.own_notice = "Somebody else drives already.".into(); }
            },
            Command::Head([pitch, yaw, roll]) => {
                self.web.gesture = None;
                self.pose_web(cx, [0., pitch, yaw, roll]);
            }
            Command::Beak(open) => if !self.shown.is_bridge {
                self.send(UiCmd::Beak(open));
                self.ui.slider(cx, ids!(beak)).set_value(cx, f64::from(open) * 100.);
            },
            Command::Lamp(rgb) => self.set_lamp(rgb),
            Command::Stance(to) => {
                self.ai.yield_walk(secs);
                let sits = self.shown.skill == Some(SkillRequest::SitToggle);
                match to {
                    Stance::Stand if self.shown.fallen => self.send(UiCmd::Skill(SkillRequest::StandUp)),
                    Stance::Stand if sits => self.send(UiCmd::Skill(SkillRequest::SitToggle)),
                    Stance::Stand => self.send(UiCmd::Enable),
                    Stance::Sit if sits => {}
                    Stance::Sit => self.send(UiCmd::Skill(SkillRequest::SitToggle)),
                    Stance::Relax => self.send(UiCmd::Relax),
                    Stance::Wake => self.send(UiCmd::Init),
                }
            }
            Command::Emote(emote) => self.feel_web(emote),
            // It came before all of these, see `run_web`.
            Command::Estop => {}
            Command::Say(text) => {
                let wake = self.ai.wake.clone();
                self.ai.mouth.say(&text, &wake);
            }
            Command::Ask(text) => {
                if self.ai.ask_at(secs, &text, false, self.voice.as_mut()) { self.send(UiCmd::Drive(Stick::now([0.; 3], 0))); }
                self.web.question = Some((text, String::new()));
            }
            Command::Hue { room, switch } => {
                let action = match switch { Switch::On => Action::On, Switch::Off => Action::Off, Switch::Toggle => Action::Toggle };
                self.order_web(HomeOrder::Set { target: room.unwrap_or_default(), action, level: None, color: None });
            }
            Command::Scene(name) => self.order_web(HomeOrder::Scene(name)),
            Command::Goto(at) => {
                if !self.may.goes[self.source as usize] {
                    self.own_notice = "Click to Go is off in the Duck app.".into();
                } else if let Some(shift) = self.ai.room.as_ref().filter(|room| room.knows_duck(&self.shown)).map(|room| room.shift(&self.shown)) {
                    self.go_to(shift.apply(at));
                } else {
                    self.own_notice = "It does not know yet where it is.".into();
                }
            }
            Command::Idle(idle) => {
                let idle = match idle { proto::Idle::HeadOnly => Idle::HeadOnly, proto::Idle::Full => Idle::Full, proto::Idle::Still => Idle::Still };
                if can_idle(self.ai.companion.is_docked(), idle) { self.set_idle(idle); } else { self.own_notice = DESK_MODE.into(); }
            }
            Command::Ping(_) => {}
        }
    }

    fn order_web(&mut self, order: HomeOrder) {
        let told = self.ai.home.as_mut().map_or_else(|| Err("The smart home did not start.".into()), |home| home.order(&order));
        self.own_notice = told.err().unwrap_or_default();
    }

    /// Turns the head, and lets its own life go on from there a little later.
    fn pose_web(&mut self, cx: &mut Cx, head: [f32; 4]) {
        let command = UiCmd::Head(head_for(&self.shown, head));
        self.send(command);
        self.show_pose(cx, command);
        self.ai.companion.heed(&Act::Send(command), self.shown.is_stock_body);
        self.ai.companion.hold_idle(self.clock.elapsed().as_secs_f64());
    }

    fn feel_web(&mut self, emote: Emote) {
        let sim = self.source == DuckSource::Sim;
        let (emotion, call, gesture) = match emote {
            Emote::Quack => {
                self.send(UiCmd::Quack);
                (None, Some(Call::Quack), None)
            }
            Emote::Wave => (None, Some(Call::Chirp), Some(WAVE)),
            Emote::Happy => (Some(Emotion::Happy), Some(Call::Chirp), Some(NOD)),
            Emote::Curious => (Some(Emotion::Curious), None, Some(TILT)),
            Emote::Nod => (None, None, Some(NOD)),
            Emote::Shake => (None, None, Some(SHAKE)),
        };
        // A robot has no moods of its own: it shows them with its head.
        match emotion.filter(|_| sim) {
            Some(emotion) => self.send(UiCmd::Express(emotion)),
            None => self.web.gesture = gesture.map(|poses| (poses, 0, Instant::now())).or(self.web.gesture),
        }
        if let (Some(voice), Some(call)) = (self.voice.as_mut().filter(|_| sim), call) { voice.say(call); }
    }

    fn play_gesture(&mut self, cx: &mut Cx, now: Instant) {
        let Some((poses, next, _)) = self.web.gesture.filter(|(_, _, due)| now >= *due) else { return };
        self.pose_web(cx, poses[next]);
        self.web.gesture = (next + 1 < poses.len()).then_some((poses, next + 1, now + BEAT));
    }

    /// What browsers see. Only called while there is one.
    fn tell_web(&mut self, cx: &mut Cx, told: &Told, remote: &mut WebRemote, now: Instant) {
        remote.tell(told.clone());
        let view = self.ai.home.as_ref().map(|home| home.view());
        let rooms = || view.iter().flat_map(|view| view.rooms.iter().map(|room| (room.name.as_str(), room.devices.iter().any(|i| view.devices[*i].is_on))));
        let scenes = || view.iter().flat_map(|view| view.scenes.iter().map(|scene| scene.name));
        let about = &self.web.about;
        let is_told = !about.servos.is_empty() && about.rooms.iter().map(|(name, on)| (name.as_str(), *on)).eq(rooms()) && about.scenes.iter().map(String::as_str).eq(scenes());
        if !is_told {
            let about = proto::About {
                servos: JOINT_NAMES.map(String::from).into(), rooms: rooms().map(|(name, on)| (name.into(), on)).collect(), scenes: scenes().map(String::from).collect(),
            };
            if remote.tell_about(&about) { self.web.about = about; }
        }
        if let Some((question, answer)) = &mut self.web.question {
            match self.ai.answer_to(question) {
                Some(text) if text != answer => if remote.answer(text) { *answer = text.into(); },
                Some(_) => {}
                // Somebody else asked something since: what follows is theirs.
                None => self.web.question = None,
            }
        }
        if self.web.map.1.is_none_or(|at| now.duration_since(at) >= MAP_EVERY) { self.map_web(remote, now); }
        if self.source == DuckSource::Sim && self.web.shot.is_none_or(|at| now.duration_since(at) >= PICTURE_EVERY) {
            // The model and an agent wait for theirs: they come first.
            let asks = self.scene(cx, |cx, scene| (!scene.is_capturing()).then(|| scene.capture_eye(cx)));
            match asks.flatten() {
                Some(Ok(Some(picture))) => {
                    self.web.shot = Some(now);
                    remote.show(picture);
                }
                Some(Ok(None)) => (self.web.shot, self.web.captures) = (Some(now), true),
                Some(Err(_)) | None => {}
            }
        }
    }

    fn map_web(&mut self, remote: &WebRemote, now: Instant) {
        let Some(room) = &mut self.ai.room else { return };
        self.web.map.1 = Some(now);
        let knows = room.knows_duck(&self.shown);
        let (mesh, ..) = room.drawing(&self.shown);
        // No map and another duck's map are the same to a browser: none.
        let print = if knows { fingerprint(mesh) } else { 0 };
        if print != self.web.map.0 && remote.tell_map(&if knows { map_of(mesh) } else { Map { cell: CELL, ..Default::default() } }) { self.web.map.0 = print; }
    }

    /// Hands a copy of the simulated duck's picture to the browsers if they wait for one.
    pub(crate) fn show_web(&mut self, picture: impl FnOnce() -> Picture) {
        if std::mem::take(&mut self.web.captures) {
            if let Some(remote) = &self.web.remote { remote.show(picture()); }
        }
    }

    pub(crate) fn handle_web(&mut self, cx: &mut Cx, actions: &Actions) {
        let ui = self.ui.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| ui.button(cx, id).clicked(actions);
        let sheet = ui.modal(cx, ids!(web_sheet));
        if clicked(cx, ids!(web_open)) {
            self.web.copied = "";
            sheet.open(cx);
        }
        if clicked(cx, ids!(web_close)) { sheet.close(cx); }
        let Some(remote) = &mut self.web.remote else { return };
        if clicked(cx, ids!(web_serve)) {
            if remote.is_served() { remote.stop_serving(); } else { remote.serve(); }
        }
        if clicked(cx, ids!(web_address)) {
            if let Some(address) = remote.address() {
                cx.copy_to_clipboard(&address);
                self.web.copied = "Copied";
            }
        }
        if clicked(cx, ids!(web_invite)) {
            if let Err(why) = remote.new_link() { remote.trouble = why; }
        }
        if clicked(cx, ids!(web_revoke)) { remote.end_link(); }
        if clicked(cx, ids!(web_copy_link)) {
            if let Some(url) = remote.link().and_then(|link| link.url) { cx.copy_to_clipboard(&url); }
        }
    }

    /// The button in the top bar, and the sheet while it is open.
    pub(crate) fn show_sheet(&mut self, cx: &mut Cx) {
        let Some(remote) = &mut self.web.remote else { return };
        let viewers = remote.viewers();
        let button = self.ui.button(cx, ids!(web_open));
        if viewers == 0 { button.set_text(cx, "Remote"); } else { button.set_text(cx, &format!("Remote ({viewers})")); }
        button.set_active(cx, viewers > 0);
        if !self.ui.modal(cx, ids!(web_sheet)).is_open() { return; }
        self.ui.label(cx, ids!(web_build)).set_text(cx, &remote.bundle());
        let (served, address) = (remote.is_served(), remote.address());
        self.ui.button(cx, ids!(web_serve)).set_text(cx, if served { "Turn off" } else { "Turn on" });
        self.ui.button(cx, ids!(web_serve)).set_enabled(cx, remote.ports.is_any());
        self.ui.widget(cx, ids!(web_at)).set_visible(cx, address.is_some());
        self.ui.button(cx, ids!(web_address)).set_text(cx, address.as_deref().unwrap_or_default());
        if let Some(mut code) = self.ui.widget(cx, ids!(web_lan_qr)).borrow_mut::<DuckQr>() { code.visible = address.is_some(); code.show(cx, address.as_deref().unwrap_or_default()); }
        self.ui.label(cx, ids!(web_copied)).set_text(cx, match (&address, self.web.copied) { (None, _) => "", (_, "") => "Click to copy", (_, copied) => copied });
        self.ui.label(cx, ids!(web_lan_note)).set_text(cx, match &address {
            _ if !remote.trouble.is_empty() => &remote.trouble,
            Some(_) => "Everybody on this network can open it, see through Elvis's camera and drive. The first time, the browser asks whether you trust this computer's own certificate.",
            None if served => "Starting…",
            None if !remote.ports.is_any() => "Turned off by --remote-port 0.",
            None => "Off. Turned on, everybody on this network can open the remote, see through Elvis's camera and drive.",
        });
        let link = remote.link();
        let phase = link.as_ref().map_or(&LinkPhase::Off, |link| &link.phase);
        let left = |until: &Instant| { let left = until.saturating_duration_since(Instant::now()).as_secs(); format!("{}:{:02}", left / 60, left % 60) };
        let words = match phase {
            LinkPhase::Off => "A link for one browser anywhere, encrypted from end to end. Scan its code with a phone.".into(),
            LinkPhase::Finding => "Making a link…".into(),
            LinkPhase::Waiting { until } => format!("Waits for its browser, for another {}.", left(until)),
            LinkPhase::Connected { browser } => format!("Connected: {browser}"),
            LinkPhase::Away { browser, until } => format!("{browser} left and can come back for another {}.", left(until)),
            LinkPhase::Expired => "The link ran out. Make a new one.".into(),
            LinkPhase::Failed(why) => (*why).into(),
        };
        self.ui.label(cx, ids!(web_link_note)).set_text(cx, &words);
        let is_on = !matches!(phase, LinkPhase::Off | LinkPhase::Expired | LinkPhase::Failed(_));
        self.ui.button(cx, ids!(web_revoke)).set_visible(cx, is_on);
        let url = link.as_ref().and_then(|link| link.url.as_deref());
        self.ui.widget(cx, ids!(web_codes)).set_visible(cx, url.is_some());
        if let Some(mut qr) = self.ui.widget(cx, ids!(web_qr)).borrow_mut::<DuckQr>() { qr.show(cx, url.unwrap_or_default()); }
    }
}

/// How the duck is, as its remote tells it.
fn remote_told(app: &App) -> Told {
    let duck = &app.shown;
    let sim = duck.source == DuckSource::Sim;
    let known = sim || duck.connected;
    let mut note = app.own_notice.clone();
    if note.is_empty() { notice_text(duck.notice, &app.models, &mut note); }
    let stopped = app.is_stopped();
    if note.is_empty() && known && stopped { note.push_str("Emergency stop. Wake lets the motors hold again."); }
    if note.is_empty() && known && app.ai.companion.is_docked() { note.push_str(DESK_MODE); }
    if note.is_empty() && known && duck.is_bridge { note.push_str("On its stock system this robot is not driven from here."); }
    let measured = |value: f32| Some(value).filter(|value| known && value.is_finite() && *value > 0.);
    let turned = |imu: &fab_microduck::imu::ImuSample| imu.orientation_us.filter(|_| known).map(|_| lean(imu.quat_wxyz));
    let room = app.ai.room.as_ref().filter(|room| room.knows_duck(duck));
    let stance = room.map(|room| room.world().stance);
    let telemetry = proto::Telemetry {
        link: if sim { proto::Link::Sim } else if duck.connected { proto::Link::Live } else if app.link.is_some() { proto::Link::Lost } else { proto::Link::Off },
        can_drive: app.can_web_drive(),
        stopped,
        mode: state_word(duck, app.link.is_some()).0.into(),
        note,
        battery_pct: measured(duck.telemetry.battery_pct), volts: measured(duck.battery_v), soc_c: measured(duck.cpu_temp_c),
        velocity: duck.telemetry.move_applied, top: app.web_speeds(),
        // The simulated head is where it is drawn.
        head_lean: if sim { Some(lean(duck.link_poses[HEAD_LINK].quat.map(|v| v as f32))) } else { turned(&duck.head_imu) },
        body_lean: turned(&duck.body_imu),
        servos: servos(duck),
        pose: stance.map(|stance| [stance.at[0], stance.at[1], stance.yaw]),
        goal: room.and_then(|room| room.goal),
        idle: match app.may.idle[app.source as usize] { Idle::HeadOnly => proto::Idle::HeadOnly, Idle::Full => proto::Idle::Full, Idle::Still => proto::Idle::Still },
    };
    Told { telemetry, session: (!sim && duck.connected).then_some(duck.session) }
}

fn servos(duck: &DuckSnapshot) -> [[f32; 2]; SERVOS] {
    std::array::from_fn(|i| {
        let servo = &duck.servo_health[i];
        [servo.angle_rad.to_degrees(), servo.temp_c]
    })
}

/// Tells one state of the map from another. Never 0, which is no map.
fn fingerprint(mesh: &WorldOverlayMesh) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    mesh.chunks.iter().for_each(|chunk| (chunk.key, chunk.version).hash(&mut hasher));
    hasher.finish().max(1)
}

/// The map from above: in each cell the highest of what was seen there.
fn map_of(mesh: &WorldOverlayMesh) -> Map {
    let squares = || mesh.chunks.iter().flat_map(|chunk| chunk.vertices.chunks_exact(4)).map(|corners| {
        let middle: [f32; 3] = std::array::from_fn(|i| corners.iter().map(|corner| corner.at[i]).sum::<f32>() * 0.25);
        (middle, corners[0].rgba)
    });
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for (at, _) in squares() {
        for i in 0..2 { (low[i], high[i]) = (low[i].min(at[i]), high[i].max(at[i])); }
    }
    if !low.iter().chain(&high).all(|v| v.is_finite()) { return Map { cell: CELL, ..Default::default() }; }
    let cell = CELL.max((high[0] - low[0]).max(high[1] - low[1]) / (MOST_CELLS - 1.));
    let [width, height] = [0, 1].map(|i| ((high[i] - low[i]) / cell) as usize + 1);
    let (mut cells, mut tops) = (vec![0u16; width * height], vec![f32::NEG_INFINITY; width * height]);
    for (at, [r, g, b, _]) in squares() {
        let [x, y] = [0, 1].map(|i| ((at[i] - low[i]) / cell) as usize);
        let i = y.min(height - 1) * width + x.min(width - 1);
        if at[2] > tops[i] { (tops[i], cells[i]) = (at[2], Map::color([r, g, b])); }
    }
    Map { width: width as u16, height: height as u16, origin: low, cell, cells }
}

/// A QR code, dark on white, with the margin of four modules that a camera needs. A module is a whole number of
/// points, so its edges are sharp.
#[derive(Script, ScriptHook, Widget)]
pub struct DuckQr {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[visible] #[live(true)] visible: bool,
    #[redraw] #[live] draw_module: DrawColor,
    #[rust] text: String,
    #[rust] modules: usize,
    /// Each run of dark modules: where it is, and how long.
    #[rust] runs: Vec<[usize; 3]>,
}

const MARGIN: usize = 4;

fn dark_runs(size: usize, is_dark: impl Fn(usize, usize) -> bool) -> Vec<[usize; 3]> {
    let mut runs: Vec<[usize; 3]> = Vec::new();
    for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))).filter(|(y, x)| is_dark(*x, *y)) {
        match runs.last_mut() {
            Some([from, row, long]) if *row == y && *from + *long == x => *long += 1,
            _ => runs.push([x, y, 1]),
        }
    }
    runs
}

impl DuckQr {
    fn show(&mut self, cx: &mut Cx, text: &str) {
        if self.text == text { return; }
        self.text = text.into();
        let code = makepad_qr::Qr::encode(text.as_bytes()).ok().filter(|_| !text.is_empty());
        (self.modules, self.runs) = code.map(|qr| (qr.size, dark_runs(qr.size, |x, y| qr.get(x, y)))).unwrap_or_default();
        self.draw_module.redraw(cx);
        cx.redraw_all();
    }
}

impl Widget for DuckQr {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.visible { return DrawStep::done(); }
        let rect = cx.walk_turtle(walk);
        if self.modules == 0 { return DrawStep::done(); }
        let cells = (self.modules + 2 * MARGIN) as f64;
        let pitch = (rect.size.x.min(rect.size.y) / cells).floor().max(1.);
        let at = rect.pos + (rect.size - dvec2(pitch * cells, pitch * cells)) * 0.5;
        let at = dvec2(at.x.floor(), at.y.floor());
        self.draw_module.color = vec4(1., 1., 1., 1.);
        self.draw_module.draw_abs(cx, rect);
        self.draw_module.color = vec4(0., 0., 0., 1.);
        for [x, y, long] in &self.runs {
            let pos = at + dvec2((x + MARGIN) as f64, (y + MARGIN) as f64) * pitch;
            self.draw_module.draw_abs(cx, Rect { pos, size: dvec2(*long as f64 * pitch, pitch) });
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{render_data::{ChunkMesh, SurfelVertex}, voxel_map::ChunkKey};

    fn square(at: [f32; 3], rgb: [u8; 3]) -> [SurfelVertex; 4] {
        [[-0.01, -0.01], [0.01, -0.01], [0.01, 0.01], [-0.01, 0.01]].map(|[x, y]| SurfelVertex { at: [at[0] + x, at[1] + y, at[2]], rgba: [rgb[0], rgb[1], rgb[2], 255], ..Default::default() })
    }

    #[test]
    fn the_map_shows_what_is_on_top() {
        let mut mesh = WorldOverlayMesh::default();
        assert_eq!(map_of(&mesh).cells.len(), 0);
        let vertices = [square([0., 0., 0.], [255, 0, 0]), square([0., 0., 0.4], [0, 255, 0]), square([1., 0.5, 0.], [0, 0, 255])].concat();
        mesh.chunks.push(ChunkMesh { key: ChunkKey(0, 0, 0), version: 1, vertices, indices: Vec::new() });
        let map = map_of(&mesh);
        assert_eq!((map.width, map.height, map.cells[0]), (21, 11, Map::color([0, 255, 0])));
        assert_eq!((map.cells.iter().filter(|cell| **cell != 0).count(), *map.cells.last().unwrap()), (2, Map::color([0, 0, 255])));
        let before = fingerprint(&mesh);
        mesh.chunks[0].version = 2;
        assert_ne!(before, fingerprint(&mesh));
        // A large one keeps its number of cells.
        mesh.chunks[0].vertices.extend(square([100., 3., 0.], [9; 3]));
        let map = map_of(&mesh);
        assert!(map.width <= 240 && map.cell > 0.4 && Map::parse(&map.bytes()).is_some());
    }

    #[test]
    fn gestures_stay_within_the_head_and_end_where_it_rests() {
        for poses in [NOD, SHAKE, WAVE, TILT] {
            assert_eq!(poses.last(), Some(&[0.; 4]));
            assert!(poses.iter().all(|pose| pose[1..].iter().zip(HEAD_LIMITS).all(|(value, limit)| value.abs() <= limit)));
        }
    }

    #[test]
    fn a_browser_drives_neither_a_stopped_duck_nor_one_on_a_desk_and_does_not_set_it_free() {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        assert!(!can_drive(&duck, false, false), "nobody is connected");
        duck.connected = true;
        assert!(can_drive(&duck, false, false) && !can_drive(&duck, false, true));
        // The snapshot is of before the stop.
        assert!(duck.operator_stop == OperatorStop::None && !can_drive(&duck, true, false));
        duck.is_bridge = true;
        assert!(!can_drive(&duck, false, false));
        assert_eq!(Idle::ALL.map(|to| can_idle(true, to)), Idle::ALL.map(|to| to == Idle::HeadOnly));
        assert!(Idle::ALL.into_iter().all(|to| can_idle(false, to)));
    }

    #[test]
    fn keys_and_a_controller_go_before_a_browser() {
        let now = Instant::now();
        for hands in [Hands { keys: 1, ..Hands::default() }, Hands { stick: [0.1, 0., 0.], ..Hands::default() }] {
            let mut web = Web::default();
            web.drive.hear(1, [1., 0., 0.], now);
            assert_eq!(web.step(&hands, true, now), None);
            web.drive.hear(1, [1., 0., 0.], now);
            assert_eq!(web.step(&Hands::default(), true, now), None, "its stick is still held");
        }
    }

    #[test]
    fn whoever_stops_a_browser_learns_once_whether_the_duck_still_walks() {
        let (mut web, now) = (Web::default(), Instant::now());
        assert!(!web.stop());
        web.drive.hear(1, [1., 0., 0.], now);
        web.gesture = Some((NOD, 0, now));
        assert_eq!(web.step(&Hands::default(), true, now), Some(([1., 0., 0.], now)));
        assert!(web.stop() && web.gesture.is_none() && !web.stop());
    }

    #[test]
    fn the_head_rolls_the_same_way_on_either_body() {
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        (duck.is_stock_body, duck.is_bridge) = (false, false);
        assert_eq!(head_for(&duck, [0., 0.1, 0.2, 0.3]), [0., 0.1, 0.2, 0.3]);
        duck.is_stock_body = true;
        assert_eq!(head_for(&duck, [0., 0.1, 0.2, 0.3]), [0., 0.1, 0.2, -0.3]);
        assert_eq!(head_for(&duck, [0., 9., 0., -9.]), [0., HEAD_LIMITS[0], 0., HEAD_LIMITS[2]]);
        duck.is_bridge = true;
        assert_eq!(head_for(&duck, [0., 0., 0., 0.3])[3], 0.);
    }

    #[test]
    fn a_code_is_drawn_whole() {
        let qr = makepad_qr::Qr::encode(b"https://makepad.nl/remote/?abcd#secret").unwrap();
        let runs = dark_runs(qr.size, |x, y| qr.get(x, y));
        let drawn: usize = runs.iter().map(|run| run[2]).sum();
        assert_eq!(drawn, (0..qr.size * qr.size).filter(|i| qr.get(i % qr.size, i / qr.size)).count());
    }
}
