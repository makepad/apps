//! MicroDuck's remote: two thumb sticks, the camera of its head between them, and its moods, voice,
//! home and servos in a panel.
//!
//! The Duck app serves it to browsers on its network, and to a phone that scanned its code
//! (`makepad-wasm-remote`). Natively it shows a duck made up here, or the one behind `--ws`.
#![forbid(unsafe_code)]
pub use makepad_widgets;

mod camera;
mod chips;
mod control;
mod deck;
#[cfg(not(target_arch = "wasm32"))]
mod demo;
mod floor;
mod link;
mod servos;
mod stick;
mod ui;

use camera::{Hud, RemoteCameraWidgetRefExt};
use chips::RemoteChipsWidgetRefExt;
use control::{past_dead_zone, Control, Gear};
use floor::RemoteFloorWidgetRefExt;
use link::{Incoming, Link, LINES, LIVE};
use makepad_duck_remote_proto::{split_live, About, Command, Emote, Idle, Link as Duck, Map, Reply, Stance, Switch, Telemetry, MAPS, STICK_MS};
use makepad_widgets::*;
use servos::RemoteServosWidgetRefExt;
use std::collections::VecDeque;
use stick::RemoteStickWidgetRefExt;

app_main!(App);

/// With nothing heard for this long the picture is of the past.
const STALE: f64 = 1.0;
/// How often a line goes there and back, in seconds.
const PING: f64 = 1.0;
const STANCES: [Stance; 4] = [Stance::Stand, Stance::Sit, Stance::Relax, Stance::Wake];
const EMOTES: [Emote; 6] = [Emote::Quack, Emote::Wave, Emote::Happy, Emote::Curious, Emote::Nod, Emote::Shake];
const LAMPS: [[u8; 3]; 4] = [[0; 3], [255; 3], [255, 140, 20], [40, 90, 255]];
/// Each key, and which stick it pushes where.
const KEYS: [(KeyCode, bool, [f32; 2]); 10] = [
    (KeyCode::KeyW, false, [0., 1.]), (KeyCode::KeyS, false, [0., -1.]), (KeyCode::KeyA, false, [-1., 0.]), (KeyCode::KeyD, false, [1., 0.]),
    (KeyCode::KeyQ, true, [-1., 0.]), (KeyCode::KeyE, true, [1., 0.]),
    (KeyCode::ArrowUp, true, [0., 1.]), (KeyCode::ArrowDown, true, [0., -1.]), (KeyCode::ArrowLeft, true, [-1., 0.]), (KeyCode::ArrowRight, true, [1., 0.]),
];

/// Rounds to so many decimals, and never to a negative zero.
fn tidy(value: f32, decimals: i32) -> f32 {
    let scale = 10f32.powi(decimals);
    (value * scale).round() / scale + 0.
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live] ui: WidgetRef,
    #[rust] link: Link,
    #[rust] is_up: bool,
    #[rust] told: Telemetry,
    #[rust] about: About,
    #[rust] control: Control,
    /// Which of [`KEYS`] are held, a bit each.
    #[rust] keys: u16,
    #[rust] tick: Timer,
    /// When something was last heard, and when a picture came.
    #[rust] heard: f64,
    #[rust] pictures: VecDeque<f64>,
    #[rust] pinged: (u32, f64),
    /// How long a line goes there and back, in seconds.
    #[rust] trip: Option<f64>,
    /// The controller's emergency button was held already.
    #[rust] pad_stops: bool,
}

impl App {
    fn send(&mut self, cx: &mut Cx, command: Command) { self.link.send(cx, &command); }

    fn emergency_stop(&mut self, cx: &mut Cx) {
        self.control.stop();
        self.send(cx, Command::Estop);
    }

    fn is_live(&self, now: f64) -> bool { self.is_up && now - self.heard < STALE }

    fn take(&mut self, cx: &mut Cx, incoming: Incoming, now: f64) {
        match incoming {
            Incoming::Up(is_up) => {
                self.is_up = is_up;
                self.trip = None;
                // A page that was away must not go on where it was.
                self.control.forget();
                self.show(cx, now);
            }
            Incoming::Message(LIVE, bytes) => {
                let Some((json, jpeg)) = split_live(bytes) else { return };
                let Some(told) = Telemetry::parse(json) else { return };
                if !jpeg.is_empty() {
                    if let Ok(picture) = image_cache::decode_image_from_data(jpeg) {
                        self.show_picture(cx, picture.width, picture.height, picture.data, now);
                    }
                }
                self.hear(cx, told, now);
            }
            Incoming::Message(LINES, line) => match Reply::parse(line) {
                Some(Reply::Pong(id)) => self.pong(id, now),
                Some(Reply::About(about)) => self.know(cx, about),
                Some(Reply::Answer(text)) => self.ui.label(cx, ids!(answer)).set_text(cx, &text),
                None => {}
            },
            Incoming::Message(MAPS, bytes) => if let Some(map) = Map::parse(bytes) { self.ui.remote_floor(cx, ids!(floor)).set_map(cx, &map); },
            Incoming::Message(..) => {}
            #[cfg(not(target_arch = "wasm32"))]
            Incoming::Demo(demo) => {
                demo.step();
                if !self.is_up {
                    self.is_up = true;
                    self.ui.remote_floor(cx, ids!(floor)).set_map(cx, &demo::Demo::map());
                }
                if std::mem::take(&mut demo.is_about_new) { self.know(cx, demo.about.clone()); }
                for id in std::mem::take(&mut demo.pings) { self.pong(id, now); }
                if demo.has_picture() { self.show_picture(cx, demo::VIEW[0], demo::VIEW[1], demo.picture(), now); }
                self.hear(cx, demo.told.clone(), now);
            }
        }
    }

    fn pong(&mut self, id: u32, now: f64) {
        if id == self.pinged.0 { self.trip = Some(now - self.pinged.1); }
    }

    fn hear(&mut self, cx: &mut Cx, told: Telemetry, now: f64) {
        // Whoever stopped the duck: what is held here must be let go too before it drives again.
        if told.stopped && !self.told.stopped { self.control.stop(); }
        self.told = told;
        self.heard = now;
        self.show(cx, now);
    }

    fn know(&mut self, cx: &mut Cx, about: About) {
        self.ui.remote_servos(cx, ids!(servos)).set_names(about.servos.clone());
        self.ui.remote_chips(cx, ids!(rooms)).set_words(cx, about.rooms.iter().map(|room| room.0.clone()).collect(), about.rooms.iter().map(|room| room.1).collect());
        self.ui.remote_chips(cx, ids!(scenes)).set_words(cx, about.scenes.clone(), Vec::new());
        self.ui.widget(cx, ids!(no_home)).set_visible(cx, about.rooms.is_empty() && about.scenes.is_empty());
        self.ui.widget(cx, ids!(home_all)).set_visible(cx, !about.rooms.is_empty());
        self.about = about;
    }

    fn show_picture(&mut self, cx: &mut Cx, width: usize, height: usize, pixels: Vec<u32>, now: f64) {
        self.ui.remote_camera(cx, ids!(camera)).set_picture(cx, width, height, pixels);
        self.pictures.push_back(now);
        while self.pictures.front().is_some_and(|at| now - at > 2.) { self.pictures.pop_front(); }
    }

    /// The pictures of the last seconds, per second.
    fn rate(&self, now: f64) -> f64 {
        let count = self.pictures.iter().filter(|at| now - **at <= 2.).count();
        match self.pictures.front() {
            Some(first) if count > 1 => (count - 1) as f64 / (self.pictures.back().unwrap_or(first) - first).max(0.05),
            _ => 0.,
        }
    }

    fn show(&mut self, cx: &mut Cx, now: f64) {
        let (is_live, told) = (self.is_live(now), &self.told);
        let (word, color) = match told.link {
            _ if !is_live => ("Reconnecting", vec4(0.98, 0.76, 0.36, 1.)),
            Duck::Live => ("Live", vec4(0.37, 0.88, 0.5, 1.)),
            Duck::Sim => ("Sim", vec4(0.37, 0.88, 0.78, 1.)),
            Duck::Lost => ("Robot lost", vec4(0.98, 0.76, 0.36, 1.)),
            Duck::Off => ("No duck", vec4(0.6, 0.66, 0.68, 1.)),
        };
        let none = || "–".to_string();
        let set = |cx: &mut Cx, id: &[LiveId], text: &str, color: Vec4f| {
            let label = self.ui.label(cx, id);
            if label.text() != text { label.set_text(cx, text); }
            label.set_text_color(cx, color);
        };
        let plain = vec4(0.89, 0.95, 0.96, 1.);
        set(cx, ids!(link_word), word, color);
        let low = told.battery_pct.is_some_and(|share| share < 20.);
        let red = vec4(0.95, 0.45, 0.4, 1.);
        set(cx, ids!(battery), &told.battery_pct.map_or_else(none, |share| format!("{share:.0}%")), if low { red } else { plain });
        set(cx, ids!(volts), &told.volts.map_or_else(none, |volts| format!("{volts:.1} V")), plain);
        let hottest = told.hottest();
        set(cx, ids!(hottest), &hottest.map_or_else(none, |(_, celsius)| format!("{celsius:.0} °C")), hottest.map_or(plain, |(_, celsius)| if celsius >= 50. { servos::heat(celsius) } else { plain }));
        let mode = if told.stopped { "Stopped" } else if told.mode.is_empty() { "–" } else { &told.mode };
        set(cx, ids!(mode), mode, if told.stopped { red } else { plain });

        let can_drive = is_live && told.can_drive && !told.stopped;
        let ([x, y, w], looks) = (self.control.drive(), self.control.looks);
        let top = told.top;
        self.ui.remote_stick(cx, ids!(left_stick)).show(cx, "MOVE", &format!("{:+.2}  {:+.2} m/s", tidy(x * top[0], 2), tidy(y * top[1], 2)), false, can_drive);
        let [pitch, yaw, _] = self.control.head().map(f32::to_degrees);
        let right = if looks { format!("{:+.0}°  {:+.0}°", tidy(yaw, 0), tidy(-pitch, 0)) } else { format!("{:+.1} rad/s  {:+.0}°", tidy(w * top[2], 1), tidy(-pitch, 0)) };
        self.ui.remote_stick(cx, ids!(right_stick)).show(cx, if looks { "LOOK" } else { "TURN · TILT" }, &right, looks, is_live && !told.stopped);

        let servo = hottest.map_or_else(none, |(i, celsius)| format!("{} {celsius:.0} °C", self.about.servos.get(i).map_or("Servo", |name| name)));
        let lean = |lean: Option<[f32; 2]>| lean.map_or(String::new(), |[roll, pitch]| format!("R {:+.0}°  P {:+.0}°", tidy(roll.to_degrees(), 0), tidy(-pitch.to_degrees(), 0)));
        let hud = Hud {
            top: [format!("{word}  {}", lean(told.head_lean)), format!("{}  {:.0} FPS", self.trip.filter(|_| is_live).map_or_else(|| "– ms".into(), |trip| format!("{:.0} ms", trip * 1000.)), self.rate(now))],
            bottom: [format!("SoC {}  {servo}", told.soc_c.map_or_else(none, |soc| format!("{soc:.0} °C"))), format!("{}  {}", told.battery_pct.map_or_else(none, |share| format!("{share:.0}%")), told.volts.map_or_else(none, |volts| format!("{volts:.1} V")))],
            note: if is_live { told.note.clone() } else { "Looking for the Duck app…".into() }, lean: told.head_lean, is_stale: !is_live,
        };
        self.ui.remote_camera(cx, ids!(camera)).show(cx, hud);
        self.ui.remote_floor(cx, ids!(floor)).show(cx, told.pose, told.goal);
        self.ui.remote_servos(cx, ids!(servos)).show(cx, told);
        let idle = Idle::ALL.iter().position(|idle| *idle == told.idle);
        self.ui.segmented_control(cx, ids!(idle)).set_selected(cx, idle.unwrap_or(0));
        self.ui.segmented_control(cx, ids!(gear)).set_selected(cx, self.control.gear as usize);
        self.ui.segmented_control(cx, ids!(right_does)).set_selected(cx, looks as usize);
    }

    fn read_keys(&mut self) {
        let (mut left, mut right) = ([0f32; 2], [0f32; 2]);
        for (_, (_, is_right, push)) in KEYS.iter().enumerate().filter(|(i, _)| self.keys & 1 << i != 0) {
            let stick = if *is_right { &mut right } else { &mut left };
            for (at, push) in stick.iter_mut().zip(push) { *at = (*at + push).clamp(-1., 1.); }
        }
        (self.control.keys.left, self.control.keys.right) = (left, right);
    }

    /// A browser has no controllers to tell of yet: there this finds none.
    fn read_pad(&mut self, cx: &mut Cx) {
        let pad = cx.game_input_states().iter().find_map(|state| match state { GameInputState::Gamepad(pad) => Some((pad.left_stick, pad.right_stick, pad.b > 0.5)), _ => None });
        let (left, right, stops) = pad.unwrap_or_default();
        self.control.pad.left = past_dead_zone([left.x, left.y]);
        self.control.pad.right = past_dead_zone([right.x, right.y]);
        if stops && !self.pad_stops { self.emergency_stop(cx); }
        self.pad_stops = stops;
    }

    fn on_tick(&mut self, cx: &mut Cx) {
        let now = cx.seconds_since_app_start();
        self.read_pad(cx);
        self.drive(cx, now);
        if self.is_up && now - self.pinged.1 >= PING {
            self.pinged = (self.pinged.0.wrapping_add(1), now);
            self.send(cx, Command::Ping(self.pinged.0));
        }
        // Nothing heard is something to show too.
        if !self.is_live(now) { self.show(cx, now); }
    }

    fn drive(&mut self, cx: &mut Cx, now: f64) {
        if !self.is_up { return; }
        let link = &mut self.link;
        self.control.commands(now, |command| link.send(cx, &command));
    }

    fn say(&mut self, cx: &mut Cx, asks: bool) {
        let input = self.ui.text_input(cx, ids!(words));
        let text = input.text().trim().to_string();
        let command = if asks { Command::Ask(text) } else { Command::Say(text) };
        // What the other end would refuse stays in the field.
        if Command::parse(command.line().as_bytes()).is_err() { return; }
        self.send(cx, command);
        input.set_text(cx, "");
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        self.link.start(cx);
        self.tick = cx.start_interval(STICK_MS as f64 / 1000.);
        self.know(cx, About::default());
        self.show(cx, 0.);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let now = cx.seconds_since_app_start();
        let (left, right) = (self.ui.remote_stick(cx, ids!(left_stick)).moved(actions), self.ui.remote_stick(cx, ids!(right_stick)).moved(actions));
        if let Some(to) = left { self.control.touch.left = to; }
        if let Some(to) = right { self.control.touch.right = to; }
        if left.is_some() || right.is_some() {
            self.drive(cx, now);
            self.show(cx, now);
        }
        if self.ui.button(cx, ids!(estop)).pressed(actions) { self.emergency_stop(cx); }
        if let Some(gear) = self.ui.segmented_control(cx, ids!(gear)).selected(actions) { self.control.gear = Gear::ALL[gear.min(2)]; }
        if let Some(looks) = self.ui.segmented_control(cx, ids!(right_does)).selected(actions) {
            self.control.looks = looks == 1;
            self.show(cx, now);
        }
        if let Some(roll) = self.ui.slider(cx, ids!(roll)).slided(actions) {
            self.control.roll = (roll as f32).to_radians();
            self.control.looks = true;
            self.show(cx, now);
        }
        if self.ui.button(cx, ids!(center_head)).clicked(actions) {
            self.control.roll = 0.;
            self.ui.slider(cx, ids!(roll)).set_value(cx, 0.);
            self.send(cx, Command::Head([0.; 3]));
        }
        if let Some(i) = self.ui.remote_chips(cx, ids!(stances)).tapped(actions) { self.send(cx, Command::Stance(STANCES[i])); }
        if let Some(i) = self.ui.remote_chips(cx, ids!(emotes)).tapped(actions) { self.send(cx, Command::Emote(EMOTES[i])); }
        if let Some(i) = self.ui.segmented_control(cx, ids!(idle)).selected(actions) { self.send(cx, Command::Idle(Idle::ALL[i.min(2)])); }
        if let Some(i) = self.ui.segmented_control(cx, ids!(lamp)).selected(actions) { self.send(cx, Command::Lamp(LAMPS[i.min(3)])); }
        if let Some(open) = self.ui.slider(cx, ids!(beak)).slided(actions) { self.send(cx, Command::Beak(open as f32 / 100.)); }
        if let Some(i) = self.ui.remote_chips(cx, ids!(phrases)).tapped(actions) {
            let phrase = self.ui.remote_chips(cx, ids!(phrases)).word(i);
            if let Some(phrase) = phrase { self.send(cx, Command::Say(phrase)); }
        }
        if self.ui.button(cx, ids!(say)).clicked(actions) { self.say(cx, false); }
        if self.ui.button(cx, ids!(ask)).clicked(actions) || self.ui.text_input(cx, ids!(words)).returned(actions).is_some() { self.say(cx, true); }
        if let Some(i) = self.ui.remote_chips(cx, ids!(home_all)).tapped(actions) {
            self.send(cx, Command::Hue { room: None, switch: if i == 0 { Switch::On } else { Switch::Off } });
        }
        if let Some((name, _)) = self.ui.remote_chips(cx, ids!(rooms)).tapped(actions).and_then(|i| self.about.rooms.get(i).cloned()) {
            self.send(cx, Command::Hue { room: Some(name), switch: Switch::Toggle });
        }
        if let Some(name) = self.ui.remote_chips(cx, ids!(scenes)).tapped(actions).and_then(|i| self.about.scenes.get(i).cloned()) { self.send(cx, Command::Scene(name)); }
        if let Some(at) = self.ui.remote_floor(cx, ids!(floor)).tapped(actions) { self.send(cx, Command::Goto(at)); }
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        crate::makepad_widgets::script_mod(vm);
        deck::script_mod(vm);
        stick::script_mod(vm);
        camera::script_mod(vm);
        chips::script_mod(vm);
        floor::script_mod(vm);
        servos::script_mod(vm);
        ui::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        match event {
            Event::KeyDown(key) if key.key_code == KeyCode::Escape && !key.is_repeat => self.emergency_stop(cx),
            Event::KeyDown(key) if !key.is_repeat && !cx.text_input_has_focus() && !(key.modifiers.control || key.modifiers.logo || key.modifiers.alt) => {
                if let Some(i) = KEYS.iter().position(|(code, ..)| *code == key.key_code) { self.keys |= 1 << i; }
            }
            Event::KeyUp(key) => if let Some(i) = KEYS.iter().position(|(code, ..)| *code == key.key_code) { self.keys &= !(1 << i); },
            // The key-up would go to another page.
            Event::WindowLostFocus(_) | Event::Pause | Event::Background => self.keys = 0,
            _ => {}
        }
        let keys = self.control.keys;
        self.read_keys();
        let now = cx.seconds_since_app_start();
        if keys != self.control.keys {
            self.drive(cx, now);
            self.show(cx, now);
        }
        if self.tick.is_event(event).is_some() { self.on_tick(cx); }
        // Nothing is sent while the link hands over what came.
        let mut link = std::mem::take(&mut self.link);
        link.handle(cx, event, |cx, incoming| self.take(cx, incoming, now));
        self.link = link;
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}
