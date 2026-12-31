//! The whole companion in a room of its own: what it sends moves a duck, and what that duck then
//! senses is all it knows.
use super::host::{Around, Companion, Trackers};
use super::play_modes::{BeatTracker, BALL_RADIUS_M, COME_M, FOLLOW_M};
use super::*;
use crate::ai::tools::{Act, Now};
use crate::daemon::sim::SimTransport;
use crate::daemon::tof::{direction, place, turn, HEAD_LINK, SENSOR_M};
use crate::daemon::world::{Block, SimWorld};
use crate::link::TOF_ZONES;
use crate::test_alloc::measured;
use crate::types::{DuckSnapshot, DuckSource, Motion, OperatorStop, UiCmd, TOF_NO_TARGET, TOF_VALID};
use fab_microduck::behavior::DuckMode;
use std::path::PathBuf;

const FAR_AWAY: Block = Block { min: [90.; 3], max: [91.; 3] };

fn times([a, b, c, d]: [f64; 4], [w, x, y, z]: [f64; 4]) -> [f64; 4] {
    [a * w - b * x - c * y - d * z, a * x + b * w + c * z - d * y, a * y - b * z + c * w + d * x, a * z + b * y - c * x + d * w]
}

fn about(axis: usize, angle: f32) -> [f64; 4] {
    let (sin, cos) = (f64::from(angle) / 2.).sin_cos();
    let mut quat = [cos, 0., 0., 0.];
    quat[axis + 1] = sin;
    quat
}

/// A room with a duck that goes exactly where it is told.
struct Room {
    companion: Companion,
    duck: DuckSnapshot,
    around: Around,
    world: SimWorld,
    /// The floor ends here, as on a table.
    floor_to: f64,
    person: Option<[f32; 3]>,
    at: [f32; 2],
    heading: f32,
    walk: [f32; 3],
    head: Head,
    time: f64,
    acts: Vec<Act>,
    cues: Vec<Cue>,
    skills: Vec<SkillRequest>,
}

impl Room {
    fn new() -> Self {
        let mut duck = DuckSnapshot::new(DuckSource::Sim);
        (duck.connected, duck.mode, duck.policy.loaded, duck.ball) = (true, DuckMode::Stand, 1, [-9., 0., BALL_RADIUS_M]);
        let world = SimWorld { blocks: [FAR_AWAY; 3], ball: [90.; 3], ball_velocity: [0.; 2] };
        let mut companion = Companion::default();
        companion.trackers = Trackers { person: true, ball: true };
        let mut room = Self {
            companion, duck, around: Around::default(), world, floor_to: f64::INFINITY, person: None, at: [0.; 2], heading: 0., walk: [0.; 3], head: [0.; 4],
            time: 0., acts: Vec::with_capacity(64), cues: Vec::with_capacity(64), skills: Vec::with_capacity(8),
        };
        room.sense();
        room
    }

    fn sense(&mut self) {
        let [neck, pitch, yaw, roll] = self.head;
        let torso = about(2, self.heading);
        self.duck.link_poses[0].pos = [self.at[0].into(), self.at[1].into(), 0.12];
        self.duck.link_poses[0].quat = torso;
        self.duck.body_imu.quat_wxyz = torso.map(|v| v as f32);
        self.duck.link_poses[HEAD_LINK].pos = place(&self.duck.link_poses[0], [0.02, 0., 0.1]);
        self.duck.link_poses[HEAD_LINK].quat = times(times(torso, about(1, neck + pitch)), times(about(2, yaw), about(0, roll)));
        for (i, corner) in self.duck.foot_contacts.iter_mut().enumerate() {
            let y = if i < 4 { 0.03 } else { -0.03 };
            corner.point = place(&self.duck.link_poses[0], [if i % 2 == 0 { 0.05 } else { -0.03 }, y + if i % 4 < 2 { 0.01 } else { -0.01 }, -0.12]);
        }
        let head = self.duck.link_poses[HEAD_LINK];
        self.world.ball = self.duck.ball.map(f64::from);
        let eye = place(&head, SENSOR_M);
        for zone in 0..TOF_ZONES {
            let ray = turn(head.quat, direction(zone));
            let far = self.world.cast(eye, ray);
            let is_there = far < 4. && !(eye[2] + ray[2] * far < 0.001 && eye[0] + ray[0] * far > self.floor_to);
            (self.duck.tof_dist_mm[zone], self.duck.tof_status[zone]) = if is_there { ((far * 1e3) as u16, TOF_VALID) } else { (0, TOF_NO_TARGET) };
        }
        if let Some(person) = self.person {
            let [w, x, y, z] = head.quat;
            let to = turn([w, -x, -y, -z], [0, 1, 2].map(|i| f64::from(person[i]) - eye[i]));
            if to[0] > 0. && to[1].atan2(to[0]).abs() < 0.6 {
                self.companion.person = Some(Sighting { at: person, age_s: 0. });
            }
        }
    }

    /// One frame of 1/60 s.
    fn frame(&mut self) {
        const DT: f32 = 1. / 60.;
        self.time += f64::from(DT);
        self.acts.clear();
        let now = Now { at: self.time, duck: &self.duck, stopped: false, paused: false, hands: false, sees: true, mute: None };
        self.cues.extend(self.companion.tick(&now, &self.around, &mut self.acts));
        for act in &self.acts {
            match act {
                Act::Send(UiCmd::Drive(stick)) => self.walk = stick.speeds,
                Act::Send(UiCmd::Scoped(_, Motion::Head(head))) => self.head = *head,
                Act::Send(UiCmd::Scoped(_, Motion::Skill(skill))) => self.skills.push(*skill),
                Act::Send(UiCmd::Flashlight(rgb)) => self.duck.flashlight_rgb = *rgb,
                _ => {}
            }
        }
        let (sin, cos) = self.heading.sin_cos();
        self.at = [self.at[0] + self.walk[0] * cos * DT, self.at[1] + self.walk[0] * sin * DT];
        self.heading += self.walk[2] * DT;
        self.sense();
    }

    /// Runs until the game is over; how it ended.
    fn play(&mut self, play: Play, most_s: u32) -> Option<Outcome> {
        self.companion.begin(play);
        for _ in 0..most_s * 60 {
            self.frame();
            if let Some((ended, how)) = self.companion.ended.take() {
                assert_eq!(ended, play);
                return Some(how);
            }
        }
        None
    }

    fn far_from(&self, at: [f32; 3]) -> f32 {
        (at[0] - self.at[0]).hypot(at[1] - self.at[1])
    }
}

/// A duck that stands on a floor it sees, with nobody around.
fn inputs() -> CompanionInputs {
    CompanionInputs {
        e_stop: false, in_hand: false, fallen: false, rising: false, can_rise: true, balancing: true, is_busy: false, lean_rad: 0., place: [0.; 2], heading: 0.,
        torso: [1., 0., 0., 0.], head_at: [0.02, 0., 0.22], feet: [[0.05, 0.03], [0.05, -0.03]], is_stock_body: false,
        gait: Gait { cruise: 0.1, slow: 0.06, turn: 0.6 }, person: None, ball: None, ground: Ground { floor: true, ..Ground::default() }, listening: false,
        thinking: false, speech: None, shown: false, beat: None,
    }
}

fn seen(at: [f32; 3]) -> Option<Sighting> {
    Some(Sighting { at, age_s: 0. })
}

fn awake() -> CompanionEngine {
    let mut engine = CompanionEngine::default();
    engine.wake([0.; 4], false);
    engine
}

const FACE: [f32; 3] = [2., 0.3, 0.9];

#[test]
fn a_stop_wins_over_everything_in_that_step() {
    let busy = CompanionInputs { listening: true, thinking: true, speech: Some(1.), shown: true, person: seen(FACE), ball: seen([1., 0., 0.02]), ..inputs() };
    for play in [None, Some(Play::ComeOver), Some(Play::FollowMe), Some(Play::KickBall), Some(Play::Dance)] {
        let mut engine = awake();
        play.map(|play| engine.play(play));
        (0..50).for_each(|_| assert!(engine.step(STEP_S, &busy).moves));
        for others in [busy, CompanionInputs { in_hand: true, fallen: true, ..busy }] {
            let stopped = CompanionInputs { e_stop: true, ..others };
            let out = engine.step(STEP_S, &stopped);
            assert_eq!(CompanionOutput { ended: None, ..out }, CompanionOutput::STILL, "{play:?}");
        }
        // Nothing goes on by itself afterwards.
        assert!(!engine.is_awake() && engine.playing().is_none());
        assert_eq!(engine.step(STEP_S, &busy), CompanionOutput::STILL);
    }
}

#[test]
fn a_hand_a_fall_or_a_lean_stops_the_walk_in_that_step() {
    for (upset, why) in [
        (CompanionInputs { in_hand: true, ..inputs() }, Some(Outcome::PickedUp)),
        (CompanionInputs { fallen: true, ..inputs() }, Some(Outcome::Fell)),
        (CompanionInputs { lean_rad: 0.6, ..inputs() }, None),
        (CompanionInputs { balancing: false, ..inputs() }, None),
        (CompanionInputs { ground: Ground { edge: true, ..Ground::default() }, ..inputs() }, None),
    ] {
        let mut engine = awake();
        engine.play(Play::ComeOver);
        let walks = (0..100).map(|_| engine.step(STEP_S, &CompanionInputs { person: seen(FACE), ..inputs() }).walk[0]).last();
        assert_eq!(walks, Some(0.1));
        let out = engine.step(STEP_S, &CompanionInputs { person: seen(FACE), ..upset });
        assert_eq!((out.walk, out.ended), ([0.; 3], why.map(|why| (Play::ComeOver, why))));
    }
}

#[test]
fn in_a_hand_it_wiggles_and_on_its_side_it_asks_to_get_up_once() {
    let mut engine = awake();
    let held = CompanionInputs { in_hand: true, balancing: false, ..inputs() };
    let (mut cues, mut skills, mut most) = (vec![], vec![], 0f32);
    let mut run = |engine: &mut CompanionEngine, i: &CompanionInputs, steps: usize| {
        for _ in 0..steps {
            let out = engine.step(STEP_S, i);
            cues.extend(out.cue);
            skills.extend(out.skill);
            most = most.max(out.head[3].abs());
        }
        (std::mem::take(&mut cues), std::mem::take(&mut skills), std::mem::take(&mut most))
    };
    let (cues, skills, wiggle) = run(&mut engine, &held, 100);
    assert!(cues == [Cue::PickedUp] && skills.is_empty() && wiggle > 0.12, "{cues:?} {skills:?} {wiggle}");
    // It lies, in a hand first, and gets up only when it is let go.
    let lies = CompanionInputs { fallen: true, balancing: false, ..inputs() };
    assert_eq!(run(&mut engine, &CompanionInputs { in_hand: true, ..lies }, 200).1, []);
    assert_eq!(run(&mut engine, &CompanionInputs { can_rise: false, ..lies }, 200).1, []);
    assert_eq!(run(&mut engine, &lies, 400).1, [SkillRequest::StandUp]);
    assert_eq!(run(&mut engine, &CompanionInputs { rising: true, ..lies }, 100).0, []);
    assert_eq!(run(&mut engine, &inputs(), 100).0, [Cue::Recovered]);
}

#[test]
fn it_is_never_quite_still_and_comes_to_rest_only_when_it_may() {
    for never_rests in [true, false] {
        let mut engine = awake();
        engine.never_rests = never_rests;
        let (mut last, mut still, mut stillest, mut widest) = (None, 0, 0, 0f32);
        for step in 0..3000 {
            let out = engine.step(STEP_S, &inputs());
            if !out.moves {
                assert!(!never_rests && step as f32 * STEP_S > LINGERS_S && engine.head.iter().all(|v| v.abs() < 0.05), "{step}: {:?}", engine.head);
                break;
            }
            assert_eq!((out.walk, out.skill, out.cue, out.lamp), ([0.; 3], None, None, None));
            let now = (out.head, out.body);
            still = if last == Some(now) { still + 1 } else { 0 };
            (last, stillest, widest) = (Some(now), stillest.max(still), widest.max(out.head[2].abs()));
        }
        assert_eq!(engine.is_awake(), never_rests);
        assert!(stillest < 3 && widest > 0.2, "still for {stillest} steps, looked {widest} to the side");
    }
}

#[test]
fn whatever_happens_all_joints_stay_in_range_and_move_smoothly() {
    let mut engine = awake();
    engine.never_rests = true;
    let (mut head, mut body) = ([0f32; 4], [0f32; 3]);
    for step in 0..12_000u32 {
        let (part, t) = (step / 150, step as f32 * STEP_S);
        if step % 600 == 0 {
            engine.play([Play::Dance, Play::KickBall, Play::ComeOver, Play::FollowMe][(step / 600) as usize % 4]);
        }
        let i = CompanionInputs {
            in_hand: part % 11 == 3, fallen: part % 13 == 5, listening: part % 3 == 0, thinking: part % 5 == 1, shown: part % 7 == 2, is_stock_body: true,
            speech: (part % 4 == 2).then(|| (t * 30.).sin()),
            person: seen([(t * 0.9).cos() * 2., (t * 0.9).sin() * 2., if part % 17 == 4 { f32::NAN } else { 0.8 }]).filter(|_| part % 6 != 1),
            ball: seen([0.5, (t * 0.5).sin(), 0.02]),
            beat: Some(Beat { bpm: 60. + (part * 7 % 200) as f32, phase: (t * 2.) % 1. }),
            ..inputs()
        };
        let out = engine.step(STEP_S, &i);
        for k in 0..4 {
            assert!(out.head[k].abs() <= gaze::HEAD_MOST[k] && (out.head[k] - head[k]).abs() <= HEAD_FASTEST * STEP_S * 1.001, "step {step}, joint {k}: {:?}", out.head);
        }
        for k in 0..3 {
            assert!((BODY_LEAST[k]..=BODY_MOST[k]).contains(&out.body[k]) && (out.body[k] - body[k]).abs() <= BODY_SPEED[k] * STEP_S * 1.001, "step {step}: {:?}", out.body);
        }
        assert!((0. ..=1.).contains(&out.beak) && out.walk[0].abs() <= i.gait.cruise && out.walk[1] == 0. && out.walk[2].abs() <= i.gait.turn);
        (head, body) = (out.head, out.body);
    }
}

#[test]
fn its_beak_and_its_eyes_go_with_the_conversation() {
    let mut engine = awake();
    let talks = |level| CompanionInputs { speech: Some(level), person: seen([1., 0.6, 0.7]), ..inputs() };
    // It opens with a syllable within 40 ms, and closes after it within 200.
    engine.step(STEP_S, &talks(0.8));
    assert!(engine.step(STEP_S, &talks(0.8)).beak > 0.6);
    let out = (0..50).map(|_| engine.step(STEP_S, &talks(0.))).inspect(|out| assert_eq!(out.mode, CompanionMode::Speaking)).last().unwrap();
    assert!(out.beak < 0.1);
    assert!(out.head[2] > 0.4 && out.head[1] < -0.1, "at their face: {:?}", out.head);
    let out = (0..50).map(|_| engine.step(STEP_S, &CompanionInputs { shown: true, ..inputs() })).last().unwrap();
    assert!(out.mode == CompanionMode::ShowAndTell && out.body[2] > 0.05 && out.head[3] > 0.1, "it leans in: {out:?}");
    // The model moved the head: it stays there, but for its breath.
    engine = awake();
    engine.hold_head([0.1, 0.2, -0.5, 0.], false);
    let out = (0..100).map(|_| engine.step(STEP_S, &inputs())).last().unwrap();
    assert!((out.head[2] + 0.5).abs() < 0.08, "{:?}", out.head);
}

#[test]
fn it_comes_over_around_what_stands_in_the_way_and_looks_up() {
    for (blocks, person) in [
        ([FAR_AWAY; 3], [1.6, 0.4, 0.9]),
        // Behind it: it must look for them first.
        ([FAR_AWAY; 3], [-1.2, 0.8, 0.9]),
        ([Block { min: [0.6, -0.12, 0.], max: [0.7, 0.1, 0.3] }, FAR_AWAY, FAR_AWAY], [1.9, 0., 0.9]),
    ] {
        let mut room = Room::new();
        (room.world.blocks, room.person) = (blocks, Some(person));
        room.companion.begin(Play::ComeOver);
        let mut ended = None;
        for _ in 0..60 * 60 {
            room.frame();
            for block in &room.world.blocks {
                let gap = [0, 1].map(|i| (block.min[i] - f64::from(room.at[i])).max(f64::from(room.at[i]) - block.max[i]).max(0.));
                assert!(gap[0].hypot(gap[1]) > 0.05, "{person:?}: it ran into the block at {:?}", room.at);
            }
            ended = room.companion.ended.take();
            if ended.is_some() {
                break;
            }
        }
        assert_eq!(ended, Some((Play::ComeOver, Outcome::Done)), "{person:?}, at {:?}", room.at);
        assert!((COME_M - 0.06..COME_M + 0.02).contains(&room.far_from(person)), "{person:?}: {} m away", room.far_from(person));
        assert!(room.head[0] + room.head[1] < -0.5, "up at their face: {:?}", room.head);
        assert_eq!((room.walk, &room.cues[..]), ([0.; 3], &[Cue::Coming, Cue::Greets][..]));
    }
}

#[test]
fn it_never_walks_over_an_edge_or_onto_what_it_does_not_see() {
    for play in [Play::ComeOver, Play::FollowMe] {
        let mut room = Room::new();
        (room.floor_to, room.person) = (0.7, Some([2., 0., 0.6]));
        assert_eq!(room.play(play, 30), Some(Outcome::Edge));
        assert!(room.at[0] > 0.1 && room.at[0] < 0.45 && room.walk == [0.; 3], "{:?}", room.at);
        assert_eq!(room.cues.last(), Some(&Cue::Edge));
    }
    // A sensor that says nothing at all is an edge everywhere.
    let mut room = Room::new();
    (room.floor_to, room.person) = (-9., Some([2., 0., 0.6]));
    assert_eq!((room.play(Play::ComeOver, 30), room.at), (Some(Outcome::Edge), [0.; 2]));
    // Walled in, it gives up.
    let mut room = Room::new();
    room.person = Some([2., 0., 0.9]);
    room.world.blocks = [Block { min: [0.4, -3., 0.], max: [0.5, 3., 0.3] }, Block { min: [-0.5, -3., 0.], max: [-0.4, 3., 0.3] }, FAR_AWAY];
    let how = room.play(Play::ComeOver, 90);
    assert!(how.is_some_and(|how| how != Outcome::Done) && room.at[0].abs() < 0.4, "{how:?} at {:?}", room.at);
}

#[test]
fn it_follows_waits_politely_and_looks_for_who_is_gone() {
    let mut room = Room::new();
    room.companion.begin(Play::FollowMe);
    // They walk a curve, slower than it can, and it stays behind them.
    for frame in 0..15 * 60 {
        let t = frame as f32 / 60. * 0.2;
        room.person = Some([1. + 1.5 * t.sin(), 1.5 * (1. - t.cos()), 0.9]);
        room.frame();
        let far = room.far_from(room.person.unwrap());
        assert!(frame < 180 || (0.6..1.15).contains(&far), "{far} m at frame {frame}");
    }
    // They stop, and so does it, looking up.
    (0..180).for_each(|_| room.frame());
    let (at, person) = (room.at, room.person.unwrap());
    (0..180).for_each(|_| room.frame());
    assert!(room.at == at && room.far_from(person) < FOLLOW_M + 0.14 && room.head[0] + room.head[1] < -0.4, "{:?}", room.head);
    assert_eq!(room.cues, [Cue::Follows]);
    // They leave its view: it stays there, looks to both sides, and finds them again.
    room.person = None;
    let (mut left, mut right) = (0f32, 0f32);
    for _ in 0..4 * 60 {
        room.frame();
        (left, right) = (left.max(room.head[2]), right.min(room.head[2]));
    }
    assert!(left > 0.6 && right < -0.6 && room.at == at, "{left} {right}");
    assert_eq!(room.cues.last(), Some(&Cue::LostYou));
    room.person = Some([room.at[0] - 1.5, room.at[1], 0.9]);
    (0..25 * 60).for_each(|_| room.frame());
    assert!(room.far_from(room.person.unwrap()) < FOLLOW_M + 0.14);
    // Gone for good, it says so and stops.
    room.person = None;
    let ended = (0..40 * 60).find_map(|_| { room.frame(); room.companion.ended.take() });
    assert_eq!((ended, room.walk), (Some((Play::FollowMe, Outcome::NotFound)), [0.; 3]));
}

#[test]
fn it_finds_the_ball_kicks_it_with_the_nearer_foot_and_cheers() {
    for (ball, foot) in [([0.8, 0.25], SkillRequest::KickLeft), ([0.6, -0.3], SkillRequest::KickRight), ([-0.7, 0.4], SkillRequest::KickLeft)] {
        let mut room = Room::new();
        room.duck.ball = [ball[0], ball[1], BALL_RADIUS_M];
        room.companion.begin(Play::KickBall);
        let mut ended = None;
        for _ in 0..60 * 60 {
            room.frame();
            if room.skills.len() == 1 && room.duck.ball[0] == ball[0] {
                let (far, bearing) = CompanionInputs { place: room.at, heading: room.heading, ..inputs() }.to(room.duck.ball);
                let (ahead, left) = (far * bearing.cos(), far * bearing.sin());
                let side = if room.skills[0] == SkillRequest::KickLeft { 0.03 } else { -0.03 };
                assert!((ahead - 0.05 - BALL_RADIUS_M).abs() < 0.05 && (left - side).abs() < 0.03, "{ball:?}: {ahead} ahead, {left} left");
                let (sin, cos) = room.heading.sin_cos();
                (room.duck.ball[0], room.duck.ball[1]) = (ball[0] + 0.5 * cos, ball[1] + 0.5 * sin);
            }
            ended = room.companion.ended.take();
            if ended.is_some() {
                break;
            }
        }
        assert_eq!(ended, Some((Play::KickBall, Outcome::Done)), "{ball:?}, at {:?}", room.at);
        assert_eq!(room.cues, [Cue::SeesBall, Cue::Goal]);
        assert!(room.skills.len() == 1 && (ball[0] < 0. || room.skills[0] == foot), "{ball:?}: {:?}", room.skills);
    }
    // One that does not move is tried three times, and one that is not there is not kicked.
    let mut room = Room::new();
    room.duck.ball = [0.5, 0., BALL_RADIUS_M];
    assert_eq!((room.play(Play::KickBall, 60), room.skills.len()), (Some(Outcome::Missed), 3));
    let mut room = Room::new();
    room.duck.ball = [40., 0., 0.];
    assert_eq!((room.play(Play::KickBall, 40), room.skills.len()), (Some(Outcome::NotFound), 0));
}

#[test]
fn the_simulated_duck_really_hits_the_ball() {
    let mut sim = SimTransport::new(Default::default(), PathBuf::new()).unwrap();
    let mut companion = Companion::default();
    companion.begin(Play::KickBall);
    let (mut acts, mut ended, was) = (vec![], None, sim.snapshot.ball);
    for step in 0..3000 {
        let now = Now { at: f64::from(step) * f64::from(STEP_S), duck: &sim.snapshot, stopped: false, paused: false, hands: false, sees: true, mute: None };
        companion.tick(&now, &Around::default(), &mut acts);
        for act in acts.drain(..) {
            if let Act::Send(command) = act {
                sim.command(command);
            }
        }
        sim.step();
        ended = companion.ended.take();
        if ended.is_some() {
            break;
        }
    }
    let moved = (sim.snapshot.ball[0] - was[0]).hypot(sim.snapshot.ball[1] - was[1]);
    assert_eq!((ended, sim.snapshot.stop), (Some((Play::KickBall, Outcome::Done)), None), "the ball moved {moved} m");
    assert!(moved > 0.06 && !sim.snapshot.fallen);
}

#[test]
fn it_dances_on_the_beat_and_gives_the_lamp_back() {
    let mut room = Room::new();
    room.duck.flashlight_rgb = [1, 2, 3];
    room.companion.begin(Play::Dance);
    (0..5 * 60).for_each(|_| room.frame());
    assert_ne!(room.duck.flashlight_rgb, [1, 2, 3]);
    assert!(room.companion.stop() || room.walk == [0.; 3]);
    room.frame();
    room.frame();
    assert_eq!((room.duck.flashlight_rgb, &room.cues[..]), ([1, 2, 3], &[Cue::Dances][..]));

    // With music: the head is lowest on the beat, whatever the tempo, and the lamp stays under 3 flashes a second.
    for bpm in [70f32, 120., 200.] {
        let mut engine = awake();
        engine.play(Play::Dance);
        let (mut heads, mut lamps) = (vec![], vec![]);
        for step in 0..1000 {
            let beats = step as f32 * STEP_S * bpm / 60. + 0.4;
            let out = engine.step(STEP_S, &CompanionInputs { beat: Some(Beat { bpm, phase: beats.fract() }), ..inputs() });
            if step >= 500 {
                heads.push((out.head[1], beats.fract()));
                lamps.push(out.lamp.unwrap().map(u32::from).iter().sum::<u32>());
            }
        }
        let low: Vec<_> = heads.windows(3).filter(|w| w[1].0 > w[0].0 && w[1].0 >= w[2].0 && w[1].0 > 0.05).map(|w| w[1].1).collect();
        assert!(low.len() >= 10 && low.iter().all(|phase| *phase < 0.2 || *phase > 0.8), "{bpm}: {low:?}");
        let flashes = lamps.windows(2).filter(|w| w[1] > w[0] + 40).count();
        assert!(flashes <= 30, "{bpm}: {flashes} in 10 s");
    }
    let mut engine = awake();
    engine.play(Play::Dance);
    let ended = (0..2000).find_map(|_| engine.step(STEP_S, &inputs()).ended);
    assert_eq!(ended, Some((Play::Dance, Outcome::Done)));
}

#[test]
fn it_hears_the_beat_of_a_drum_and_none_in_talk() {
    for bpm in [80f32, 120., 150.] {
        let mut ear = BeatTracker::default();
        let mut worst = 0f32;
        for step in 0..1000 {
            // A drum that dies away, as the meter shows it.
            let beats = step as f32 * STEP_S * bpm / 60.;
            ear.hear(0.02 + 0.3 * (-beats.fract() * 60. / bpm / 0.15).exp(), STEP_S);
            if step > 500 {
                let beat = ear.beat().expect("it was heard for ten seconds");
                assert!((beat.bpm - bpm).abs() < 5., "{} for {bpm}", beat.bpm);
                worst = worst.max(((beat.phase - beats + 0.5).rem_euclid(1.) - 0.5).abs());
            }
        }
        assert!(worst < 0.12, "{bpm}: {worst}");
    }
    let mut ear = BeatTracker::default();
    (0..1000).for_each(|_| ear.hear(0.05, STEP_S));
    assert_eq!(ear.beat(), None);
}

#[test]
fn a_frame_allocates_nothing_whatever_it_plays() {
    let mut room = Room::new();
    (room.person, room.duck.ball) = (Some([1.5, 0.3, 0.9]), [0.6, 0.1, BALL_RADIUS_M]);
    for play in [Play::ComeOver, Play::FollowMe, Play::KickBall, Play::Dance] {
        let allocations = measured(|| {
            room.companion.begin(play);
            for frame in 0..600 {
                room.around = Around { listening: frame % 200 < 50, speech: (frame % 200 > 120).then_some(0.5), shown: frame % 300 > 280, loudness: Some(0.1), ..room.around };
                room.frame();
            }
        });
        assert_eq!(allocations, 0, "{play:?}");
    }
    let mut engine = awake();
    let i = CompanionInputs { person: seen(FACE), listening: true, ..inputs() };
    assert_eq!(measured(|| (0..500).for_each(|_| _ = engine.step(STEP_S, &i))), 0);
}

#[test]
fn a_robot_that_is_stopped_or_gone_is_sent_nothing() {
    let mut room = Room::new();
    (room.person, room.duck.source) = (Some([1.5, 0., 0.9]), DuckSource::LiveLink);
    room.companion.begin(Play::ComeOver);
    (0..120).for_each(|_| room.frame());
    assert!(room.walk[0] > 0. && room.walk[0] <= crate::ai::tools::LIVE_WALK_MOST[0]);
    for is_gone in [false, true] {
        let mut room = Room::new();
        (room.person, room.duck.source) = (Some([1.5, 0., 0.9]), DuckSource::LiveLink);
        room.companion.begin(Play::ComeOver);
        (0..120).for_each(|_| room.frame());
        if is_gone { room.duck.connected = false } else { room.duck.operator_stop = OperatorStop::Unsent }
        for _ in 0..120 {
            room.frame();
            assert!(room.acts.is_empty(), "{:?}", room.acts);
        }
        // Nor does it go on once it may.
        (room.duck.connected, room.duck.operator_stop) = (true, OperatorStop::None);
        (0..60).for_each(|_| room.frame());
        assert!(room.acts.is_empty() && room.companion.engine.playing().is_none());
    }
}
