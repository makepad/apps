//! A duck made up in this process, to see and try the remote without one.
use makepad_duck_remote_proto::{About, Command, Emote, Idle, Link, Map, Stance, Switch, Telemetry, DEADMAN_MS, SERVOS};

/// How often it tells how it is, per second.
pub const RATE: f64 = 20.;
const TOP: [f32; 3] = [0.4, 0.3, 1.2];
/// The picture's size.
pub const VIEW: [usize; 2] = [320, 200];

pub struct Demo {
    pub told: Telemetry,
    pub about: About,
    ticks: u64,
    drive: [f32; 3],
    /// Ticks until the drive is forgotten.
    holds: u64,
    head: [f32; 3],
    lamp: [u8; 3],
    pub pings: Vec<u32>,
    pub is_about_new: bool,
}

impl Default for Demo {
    fn default() -> Self {
        let names = ["L hip yaw", "L hip roll", "L hip pitch", "L knee", "L ankle", "Neck", "Head pitch", "Head yaw", "Head roll", "Beak", "R hip yaw", "R hip roll", "R hip pitch", "R knee", "R ankle"];
        Self {
            told: Telemetry {
                link: Link::Sim, can_drive: true, mode: "Standing".into(), battery_pct: Some(82.), volts: Some(7.9), soc_c: Some(51.), top: TOP,
                pose: Some([0., 0., 0.4]), head_lean: Some([0.; 2]), body_lean: Some([0.; 2]), idle: Idle::Full, ..Default::default()
            },
            about: About {
                servos: names.map(String::from).into(),
                rooms: [("Living room", true), ("Kitchen", false), ("Studio", true), ("Bedroom", false)].map(|(name, on)| (name.into(), on)).into(),
                scenes: ["Morning", "Cozy", "Movie Night", "Party"].map(String::from).into(),
            },
            ticks: 0, drive: [0.; 3], holds: 0, head: [0.; 3], lamp: [0; 3], pings: Vec::new(), is_about_new: true,
        }
    }
}

impl Demo {
    pub fn take(&mut self, command: &Command) {
        let told = &mut self.told;
        match command {
            Command::Drive(drive) if !told.stopped => (self.drive, self.holds) = (*drive, DEADMAN_MS * RATE as u64 / 1000),
            Command::Head(head) => self.head = *head,
            Command::Lamp(rgb) => self.lamp = *rgb,
            Command::Estop => {
                (self.drive, told.stopped, told.goal) = ([0.; 3], true, None);
                told.note = "Emergency stop. Wake lets the motors hold again.".into();
            }
            Command::Stance(to) => {
                if *to == Stance::Wake || !told.stopped {
                    (told.stopped, told.goal) = (false, None);
                    told.note.clear();
                    told.mode = match to { Stance::Stand | Stance::Wake => "Standing", Stance::Sit => "Sitting", Stance::Relax => "Relaxed" }.into();
                }
            }
            Command::Emote(emote) => told.note = match emote { Emote::Quack => "Quack!", _ => "" }.into(),
            Command::Idle(idle) => told.idle = *idle,
            Command::Goto(at) => told.goal = Some(*at),
            Command::Hue { room, switch } => {
                for (name, on) in &mut self.about.rooms {
                    if room.as_ref().is_none_or(|room| room == name) { *on = match switch { Switch::On => true, Switch::Off => false, Switch::Toggle => !*on }; }
                }
                self.is_about_new = true;
            }
            Command::Ping(id) => self.pings.push(*id),
            _ => {}
        }
    }

    /// Goes on for one tick.
    pub fn step(&mut self) {
        self.ticks += 1;
        self.holds = self.holds.saturating_sub(1);
        if self.holds == 0 { self.drive = [0.; 3]; }
        let t = self.ticks as f32 / RATE as f32;
        let told = &mut self.told;
        let mut drive = self.drive;
        if let (Some([x, y, yaw]), Some(goal)) = (told.pose, told.goal.filter(|_| drive == [0.; 3] && !told.stopped)) {
            let (dx, dy) = (goal[0] - x, goal[1] - y);
            let off = (dy.atan2(dx) - yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            if dx.hypot(dy) < 0.08 { told.goal = None; } else { drive = [if off.abs() < 0.5 { 0.9 } else { 0. }, 0., (off * 2.).clamp(-1., 1.)]; }
        }
        told.velocity = std::array::from_fn(|i| drive[i] * TOP[i]);
        let walks = drive != [0.; 3];
        if let Some([x, y, yaw]) = &mut told.pose {
            let ([vx, vy, w], dt, (s, c)) = (told.velocity, 1. / RATE as f32, yaw.sin_cos());
            (*x, *y, *yaw) = ((*x + (c * vx - s * vy) * dt).clamp(-1.8, 2.8), (*y + (s * vx + c * vy) * dt).clamp(-1.3, 1.3), *yaw + w * dt);
        }
        if walks { told.mode = "Walking".into(); } else if told.mode == "Walking" { told.mode = "Standing".into(); }
        let swing = if walks { (t * 9.).sin() } else { 0. };
        let [pitch, yaw, roll] = self.head;
        told.head_lean = Some([roll + swing * 0.03 + (t * 0.7).sin() * 0.02, pitch + (t * 0.9).cos() * 0.015]);
        told.body_lean = Some([swing * 0.06, 0.02]);
        told.servos = std::array::from_fn(|i| {
            let side = if i < 5 { 1. } else if i >= 10 { -1. } else { 0. };
            let rest = [3., -4., -32., 62., -30., 8., 0., 0., 0., 0., -3., 4., -32., 62., -30.][i];
            let more = match i { 6 => pitch.to_degrees(), 7 => yaw.to_degrees(), 8 => roll.to_degrees(), _ => side * swing * 16. };
            [rest + more, 34. + (i * 7 % SERVOS) as f32 * 1.4]
        });
        told.volts = Some(7.9 - 0.05 * swing.abs());
    }

    /// Every other tick has a new picture.
    pub fn has_picture(&self) -> bool { self.ticks % 2 == 0 }

    /// A tiled floor and a wall with its light, seen from where the duck stands, as BGRA.
    pub fn picture(&self) -> Vec<u32> {
        let [width, height] = VIEW;
        let ([x, y, yaw], [pitch, turn, _]) = (self.told.pose.unwrap_or_default(), self.head);
        let (yaw, glow) = (yaw + turn, self.lamp.map(|v| v as f32 / 255. * 0.25));
        let mut out = Vec::with_capacity(width * height);
        for row in 0..height {
            let up = (height as f32 * 0.5 - row as f32) / width as f32 * 1.3 - pitch.tan();
            for column in 0..width {
                let side = (width as f32 * 0.5 - column as f32) / width as f32 * 1.3;
                let (s, c) = yaw.sin_cos();
                let (dx, dy) = (c - s * side, s + c * side);
                // The walls are three metres away from the middle, the eye 25 cm over the floor.
                let wall = ((3f32.copysign(dx) - x) / dx).min((3f32.copysign(dy) - y) / dy);
                let floor = if up < 0. { -0.25 / up } else { f32::INFINITY };
                let color = if floor < wall {
                    let (fx, fy) = (x + dx * floor, y + dy * floor);
                    let dark = ((fx * 2.).floor() as i64 + (fy * 2.).floor() as i64) & 1 == 0;
                    let far = 1. / (1. + floor * 0.35);
                    if dark { [0.36 * far, 0.27 * far, 0.2 * far] } else { [0.62 * far, 0.5 * far, 0.38 * far] }
                } else {
                    let (wx, wy, high) = (x + dx * wall, y + dy * wall, 0.25 + up * wall);
                    let along = if (wx.abs() - 3.).abs() < 0.01 { wy } else { wx };
                    let window = (along.rem_euclid(2.) - 1.).abs() < 0.45 && (0.9..1.7).contains(&high);
                    if high < 0.08 { [0.2, 0.19, 0.18] } else if window { [0.75, 0.86, 0.95] } else { [0.5 - high * 0.06, 0.52 - high * 0.06, 0.49 - high * 0.05] }
                };
                let [r, g, b] = std::array::from_fn(|i| ((color[i] + glow[i]).clamp(0., 1.) * 255.) as u32);
                out.push(0xff00_0000 | r << 16 | g << 8 | b);
            }
        }
        out
    }

    /// The same room as its map.
    pub fn map() -> Map {
        let (width, height, cell) = (100u16, 60u16, 0.05);
        let cells = (0..height as i32 * width as i32).map(|i| {
            let (x, y) = (i % width as i32, i / width as i32);
            let is_wall = x < 2 || y < 2 || x >= width as i32 - 2 || y >= height as i32 - 2;
            let table = (62..76).contains(&x) && (36..46).contains(&y);
            let unseen = x + y < 14 || (x - 76).pow(2) + (y - 52).pow(2) < 60;
            if unseen { 0 } else if is_wall { Map::color([196, 205, 200]) } else if table { Map::color([170, 120, 72]) } else { Map::color([66 + ((x * 7 + y * 13) % 9) as u8, 92, 96]) }
        }).collect();
        Map { width, height, origin: [-2., -1.5], cell, cells }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_walks_only_as_long_as_it_is_told() {
        let mut demo = Demo::default();
        demo.take(&Command::Drive([1., 0., 0.]));
        (0..30).for_each(|_| demo.step());
        let [x, y, _] = demo.told.pose.unwrap();
        let gone = x.hypot(y);
        assert!((0.1..0.3).contains(&gone) && demo.told.velocity == [0.; 3], "{gone}");
        demo.take(&Command::Estop);
        demo.take(&Command::Drive([1., 0., 0.]));
        demo.step();
        assert!(demo.told.stopped && demo.told.velocity == [0.; 3]);
        demo.take(&Command::Stance(Stance::Wake));
        demo.take(&Command::Goto([1., 0.]));
        (0..600).for_each(|_| demo.step());
        let [x, y, _] = demo.told.pose.unwrap();
        assert!((x - 1.).hypot(y) < 0.15 && demo.told.goal.is_none(), "{x} {y}");
        assert_eq!((demo.picture().len(), Map::parse(&Demo::map().bytes())), (VIEW[0] * VIEW[1], Some(Demo::map())));
        assert_eq!(Telemetry::parse(demo.told.json().as_bytes()).unwrap().mode, demo.told.mode);
    }
}
